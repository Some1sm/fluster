/*
 * Copyright (C) 2026 Some1sm
 *
 * This file is part of Fluster.
 *
 * Fluster is free software: you can redistribute it and/or modify it under the
 * terms of the GNU Affero General Public License as published by the Free
 * Software Foundation, either version 3 of the License, or (at your option) any
 * later version.
 *
 * Fluster is distributed in the hope that it will be useful, but WITHOUT ANY
 * WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR
 * A PARTICULAR PURPOSE. See the GNU Affero General Public License for more
 * details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with Fluster. If not, see <https://www.gnu.org/licenses/>.
 */
//! The media side of a call: connects to the voice server, and moves sound and pictures.
//!
//! Each connection has a thread of its own, which is gone when its [`Engine`] is dropped. Who is in a call, and
//! whether they are muted, comes from the gateway and isn't known here.

use std::{
	collections::{BTreeMap, BTreeSet, HashMap, HashSet},
	sync::{Arc, Mutex},
	time::{Duration, Instant},
};

use futures_util::StreamExt;
use livekit::{
	ConnectionState, DisconnectReason, Room, RoomEvent, RoomOptions,
	e2ee::{
		E2eeOptions, EncryptionType,
		key_provider::{KeyProvider, KeyProviderOptions},
	},
	options::{TrackPublishOptions, VideoCodec, VideoEncoding, audio::MUSIC_HIGH_QUALITY_STEREO},
	participant::RemoteParticipant,
	prelude::{ParticipantIdentity, TrackSid},
	publication::RemoteTrackPublication,
	track::{LocalAudioTrack, LocalTrack, LocalVideoTrack, RemoteTrack, TrackSource},
	webrtc::{
		audio_source::RtcAudioSource,
		audio_stream::native::NativeAudioStream,
		video_frame::{BoxVideoFrame, VideoBuffer, VideoFormatType, VideoRotation, native::VideoFrameBufferExt},
		video_source::RtcVideoSource,
		video_stream::native::NativeVideoStream,
	},
};
use tokio::{
	sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
	task::JoinHandle,
	time::timeout,
};

use crate::{
	net::{Event, Events, Image, types::Id},
	settings::{Codec, PersonSound, Settings, SoundEvent},
};
use audio::Audio;
pub use audio::{SoundDevice, SoundTest, TestPhase};
use capture::{Capture, CaptureEvent, Source};
use processing::Listener;
pub use processing::{KeySource, TalkKey};
use quality::Meter;
pub use quality::{Quality, Rating, Route};
use screen_sound::ScreenSound;
pub use screen_sound::{Programs, Wanted, Which};

mod audio;
mod camera;
mod capture;
mod media;
pub use media::MediaPlayer;
mod processing;
mod quality;
mod screen;
mod screen_sound;
pub mod sounds;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Sound normally comes every 10 ms.
const SILENCE: Duration = Duration::from_millis(300);

/// A picture that someone sends.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StreamId {
	/// The voice connection of the person.
	pub connection: String,
	pub is_screen: bool,
}

/// The permission to join, from the gateway.
pub struct Grant {
	pub url: String,
	pub token: String,
	pub key: Option<String>,
	/// Our own connection.
	pub connection: String,
}

#[derive(Debug)]
pub enum VoiceCommand {
	Mute(bool),
	Deafen(bool),
	Camera(bool),
	Screen(bool),
	/// Screens are only received while someone looks at them.
	Watch(StreamId, bool),
	/// Go on with these.
	Change(Box<Settings>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum VoiceEvent {
	Connected,
	Reconnecting,
	/// It's over, and this is why.
	Ended(String),
	/// Everyone who is talking right now, by connection.
	Speaking(Vec<String>),
	/// Everything that has a picture to show.
	Streams(Vec<StreamId>),
	/// The camera or the screen isn't sent anymore, for example because the person closed the dialog.
	CaptureStopped {
		is_screen: bool,
		error: Option<String>,
	},
	/// The call goes on, but something is missing.
	Problem(String),
	Quality(Quality),
}

/// The newest picture of each stream.
#[derive(Clone, Default)]
pub struct Frames(Arc<Mutex<FramesInner>>);

enum Frame {
	/// Something from a call or a camera.
	Video(BoxVideoFrame),
	/// This one already has the right size.
	Image(Image),
}

#[derive(Default)]
struct FramesInner {
	newest: HashMap<StreamId, Option<Frame>>,
	/// The ones that are on the screen.
	shown: HashSet<StreamId>,
}

impl Frames {
	/// Returns whether it has to be drawn.
	fn put(&self, id: &StreamId, frame: BoxVideoFrame) -> bool {
		self.put_frame(id, Frame::Video(frame))
	}

	fn put_image(&self, id: &StreamId, image: Image) -> bool {
		self.put_frame(id, Frame::Image(image))
	}

	fn put_frame(&self, id: &StreamId, frame: Frame) -> bool {
		let mut inner = self.0.lock().unwrap();
		inner.newest.insert(id.clone(), Some(frame));
		inner.shown.contains(id)
	}

	fn remove(&self, id: &StreamId) {
		self.0.lock().unwrap().newest.remove(id);
	}

	fn ids(&self) -> Vec<StreamId> {
		self.0.lock().unwrap().newest.keys().cloned().collect()
	}

	/// Say which ones are on the screen. Nobody is told about new pictures of the others.
	pub fn set_shown(&self, ids: impl Iterator<Item = StreamId>) {
		let mut inner = self.0.lock().unwrap();
		inner.shown.clear();
		inner.shown.extend(ids);
	}

	/// The newest picture, if there is one that wasn't taken yet. It's never bigger than it has to be.
	pub fn take(&self, id: &StreamId, max_width: u32, max_height: u32) -> Option<Image> {
		let frame = self.0.lock().unwrap().newest.get_mut(id)?.take()?;
		Some(match frame {
			Frame::Video(frame) => to_image(&frame, max_width, max_height),
			Frame::Image(image) => image,
		})
	}
}

fn to_image(frame: &BoxVideoFrame, max_width: u32, max_height: u32) -> Image {
	let is_sideways = matches!(
		frame.rotation,
		VideoRotation::VideoRotation90 | VideoRotation::VideoRotation270
	);
	let (max_width, max_height) = match is_sideways {
		true => (max_height, max_width),
		false => (max_width, max_height),
	};

	let mut buffer = frame.buffer.to_i420();
	let (width, height) = fit(buffer.width(), buffer.height(), max_width, max_height);
	if (width, height) != (buffer.width(), buffer.height()) {
		buffer = buffer.scale(width as i32, height as i32);
	}

	let mut rgba = vec![0; (width * height * 4) as usize];
	// The order of the letters is for the number that a pixel makes, so in memory this is RGBA.
	let format = VideoFormatType::ABGR;
	buffer.to_argb(format, &mut rgba, width * 4, width as i32, height as i32);
	rotate(Image { width, height, rgba }, frame.rotation)
}

/// The biggest size with the same shape that fits, without making it bigger. The sides are even numbers, because
/// the colors in a video only have half of its resolution.
fn fit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
	let scale = (f64::from(max_width) / f64::from(width)).min(f64::from(max_height) / f64::from(height));
	if scale >= 1.0 {
		return (width, height);
	}
	let side = |length: u32| ((f64::from(length) * scale / 2.0).round() as u32 * 2).max(2);
	(side(width), side(height))
}

/// Phones send pictures the way their sensor sees them, and say how to turn them.
fn rotate(image: Image, rotation: VideoRotation) -> Image {
	let Image { width, height, rgba } = image;
	let (new_width, new_height) = match rotation {
		VideoRotation::VideoRotation0 => return Image { width, height, rgba },
		VideoRotation::VideoRotation180 => (width, height),
		VideoRotation::VideoRotation90 | VideoRotation::VideoRotation270 => (height, width),
	};

	let mut rotated = Vec::with_capacity(rgba.len());
	for y in 0..new_height {
		for x in 0..new_width {
			let (from_x, from_y) = match rotation {
				VideoRotation::VideoRotation90 => (y, height - 1 - x),
				VideoRotation::VideoRotation180 => (width - 1 - x, height - 1 - y),
				_ => (width - 1 - y, x),
			};
			let index = ((from_y * width + from_x) * 4) as usize;
			rotated.extend_from_slice(&rgba[index..index + 4]);
		}
	}
	Image {
		width: new_width,
		height: new_height,
		rgba: rotated,
	}
}

/// The devices that the person can choose from.
#[derive(Debug, Default)]
pub struct Devices {
	pub microphones: Vec<SoundDevice>,
	pub speakers: Vec<SoundDevice>,
	pub cameras: Vec<String>,
}

/// The same model twice needs different names.
fn number_names<T>(devices: Vec<(String, T)>) -> Vec<(String, T)> {
	let mut named: Vec<(String, T)> = Vec::new();
	for (name, device) in devices {
		let is_new = |name: &String| named.iter().all(|(other, _)| other != name);
		let numbered = (2..).map(|number| format!("{name} ({number})"));
		let name = std::iter::once(name.clone()).chain(numbered).find(is_new);
		named.push((name.unwrap_or_default(), device));
	}
	named
}

/// Find out which devices there are. They come as an event, because that can take a moment.
pub fn list_devices(events: Events) {
	let run = move || {
		let (microphones, speakers) = audio::list_devices();
		events.send(Event::Devices(Devices {
			microphones,
			speakers,
			cameras: camera::list(),
		}));
	};
	(std::thread::Builder::new().name("devices".into()).spawn(run)).expect("cannot start a thread for the devices");
}

/// Shows what the camera sees, without sending it anywhere. Dropping it turns the camera off.
pub struct CameraTest {
	pub frames: Frames,
	_capture: Capture,
}

impl CameraTest {
	/// Under this name, the picture is in the frames.
	pub fn stream() -> StreamId {
		StreamId {
			connection: "camera test".into(),
			is_screen: false,
		}
	}

	pub fn start(camera: Option<String>, events: Events) -> Self {
		let frames = Frames::default();
		let show = {
			let (frames, events) = (frames.clone(), events.clone());
			let stream = Self::stream();
			move |frame| {
				if frames.put(&stream, frame) {
					events.wake();
				}
			}
		};
		let on_stop = move |error| {
			if let Some(error) = error {
				events.send(Event::CameraTestFailed(error));
			}
		};
		Self {
			frames,
			_capture: Capture::preview(Source::Camera(camera), on_stop, show),
		}
	}
}

/// A connection to a voice server. Dropping it hangs up.
pub struct Engine {
	commands: UnboundedSender<VoiceCommand>,
	pub frames: Frames,
}

/// Where the thread of an [`Engine`] sends what it has to say.
#[derive(Clone)]
struct Output {
	session: u64,
	events: Events,
	frames: Frames,
}

impl Output {
	fn send(&self, event: VoiceEvent) {
		self.events.send(Event::Voice(self.session, event));
	}

	fn problem(&self, what: &str, error: impl std::fmt::Display) {
		tracing::warn!("Voice: {what}: {error}");
		self.send(VoiceEvent::Problem(format!("{what} ({error})")));
	}

	fn show(&self, id: &StreamId, frame: BoxVideoFrame) {
		if self.frames.put(id, frame) {
			self.events.wake();
		}
	}

	fn announce_streams(&self) {
		self.send(VoiceEvent::Streams(self.frames.ids()));
	}
}

/// Who can be heard right now.
#[derive(Clone)]
struct Speakers {
	connections: Arc<Mutex<BTreeSet<String>>>,
	output: Output,
}

impl Speakers {
	fn new(output: Output) -> Self {
		Self {
			connections: Arc::default(),
			output,
		}
	}

	/// The interface only hears about changes.
	fn set(&self, connection: &str, is_talking: bool) {
		let mut connections = self.connections.lock().unwrap();
		let is_new = match is_talking {
			true => !connections.contains(connection) && connections.insert(connection.to_owned()),
			false => connections.remove(connection),
		};
		if is_new {
			tracing::debug!("Voice: {connection} {}", if is_talking { "talks" } else { "is silent" });
			(self.output).send(VoiceEvent::Speaking(connections.iter().cloned().collect()));
		}
	}
}

/// One of the others. Nobody talks anymore after their sound is gone.
struct RemoteSpeaker {
	speakers: Speakers,
	connection: String,
	listener: Listener,
}

impl RemoteSpeaker {
	fn hear(&mut self, block: &[i16]) {
		let is_talking = self.listener.hear(block);
		self.speakers.set(&self.connection, is_talking);
	}

	fn go_silent(&mut self) {
		self.listener = Listener::default();
		self.speakers.set(&self.connection, false);
	}
}

impl Drop for RemoteSpeaker {
	fn drop(&mut self) {
		self.speakers.set(&self.connection, false);
	}
}

impl Engine {
	/// The events come with the number of the session, because an old one can still say something after the next
	/// one was started.
	pub fn start(
		session: u64,
		grant: Grant,
		is_muted: bool,
		is_deaf: bool,
		settings: Settings,
		keys: (TalkKey, TalkKey),
		events: Events,
	) -> Self {
		let (commands, receiver) = unbounded_channel();
		let frames = Frames::default();
		let output = Output {
			session,
			events,
			frames: frames.clone(),
		};

		let run = move || {
			let runtime = tokio::runtime::Builder::new_multi_thread()
				.worker_threads(2)
				.max_blocking_threads(2)
				.thread_name("voice-worker")
				.enable_all()
				.build();
			match runtime {
				Ok(runtime) => runtime.block_on(run(grant, is_muted, is_deaf, settings, keys, receiver, output)),
				Err(e) => output.send(VoiceEvent::Ended(e.to_string())),
			}
		};
		(std::thread::Builder::new().name("voice".into()).spawn(run)).expect("cannot start the voice thread");

		Self { commands, frames }
	}

	pub fn send(&self, command: VoiceCommand) {
		let _ = self.commands.send(command);
	}
}

async fn run(
	grant: Grant,
	is_muted: bool,
	is_deaf: bool,
	settings: Settings,
	keys: (TalkKey, TalkKey),
	mut commands: UnboundedReceiver<VoiceCommand>,
	output: Output,
) {
	let mut options = RoomOptions::default();
	options.auto_subscribe = false;
	options.dynacast = true;
	options.encryption = grant.key.map(|key| E2eeOptions {
		encryption_type: EncryptionType::Gcm,
		key_provider: KeyProvider::with_shared_key(KeyProviderOptions::default(), key.into_bytes()),
	});
	let is_encrypted = options.encryption.is_some();

	let connect = timeout(CONNECT_TIMEOUT, Room::connect(&grant.url, &grant.token, options));
	tokio::pin!(connect);
	let mut early_commands = Vec::new();
	let connected = loop {
		tokio::select! {
			result = &mut connect => break result,
			command = commands.recv() => match command {
				Some(command) => early_commands.push(command),
				None => return, // hung up already
			},
		}
	};
	let (room, mut events) = match connected {
		Ok(Ok(connected)) => connected,
		Ok(Err(e)) => return output.send(VoiceEvent::Ended(e.to_string())),
		Err(_) => return output.send(VoiceEvent::Ended("the voice server took too long to answer".into())),
	};
	if is_encrypted {
		room.e2ee_manager().set_enabled(true);
	}

	let (captured, mut capture_events) = unbounded_channel();
	let people = Arc::new(Mutex::new(settings.people.clone()));
	let mut call = Call {
		room,
		speakers: Speakers::new(output.clone()),
		output,
		connection: grant.connection,
		audio: None,
		microphone: None,
		is_muted,
		settings,
		captures: [None, None],
		captured,
		watching: HashSet::new(),
		receiving: HashMap::new(),
		meter: Meter::default(),
		people,
	};
	call.start_audio(is_deaf, keys).await;
	call.subscribe();
	call.output.send(VoiceEvent::Connected);
	for command in early_commands {
		call.on_command(command).await;
	}

	let mut next_measurement = tokio::time::interval(quality::INTERVAL);
	next_measurement.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
	loop {
		tokio::select! {
			command = commands.recv() => match command {
				Some(command) => call.on_command(command).await,
				None => break,
			},
			event = events.recv() => match event {
				Some(event) => {
					if let Some(reason) = call.on_event(event) {
						call.output.send(VoiceEvent::Ended(reason));
						break;
					}
				}
				None => break,
			},
			Some(event) = capture_events.recv() => call.on_capture(event).await,
			_ = next_measurement.tick() => call.measure().await,
		}
	}

	let _ = timeout(Duration::from_secs(3), call.room.close()).await;
}

struct Call {
	room: Room,
	output: Output,
	speakers: Speakers,
	connection: String,

	audio: Option<Audio>,
	microphone: Option<LocalAudioTrack>,
	is_muted: bool,
	settings: Settings,

	/// The camera and the screen.
	captures: [Option<Sending>; 2],
	captured: UnboundedSender<CaptureEvent>,

	watching: HashSet<StreamId>,
	/// The tasks that read what comes in. Pictures also have a stream that they belong to.
	receiving: HashMap<TrackSid, (JoinHandle<()>, Option<StreamId>)>,
	meter: Meter,
	/// What was changed about how we hear others.
	people: Arc<Mutex<BTreeMap<Id, PersonSound>>>,
}

/// A camera or a screen that is being sent.
struct Sending {
	capture: Capture,
	/// Known once the first picture is there.
	track: Option<TrackSid>,
	/// What the computer plays. Only for screens.
	sound: Option<(ScreenSound, TrackSid)>,
}

impl Call {
	async fn start_audio(&mut self, is_deaf: bool, keys: (TalkKey, TalkKey)) {
		let source = Audio::new_source();
		let track = LocalAudioTrack::create_audio_track("microphone", RtcAudioSource::Native(source.clone()));
		let (speakers, connection) = (self.speakers.clone(), self.connection.clone());
		let on_talking = Box::new(move |is_talking| speakers.set(&connection, is_talking));
		let audio = Audio::new(&self.settings.sound, source, keys, on_talking);
		audio.mute(self.is_muted);
		audio.deafen(is_deaf);
		self.report_problems(&audio);
		self.audio = Some(audio);
		if self.is_muted {
			track.mute();
		}
		let options = TrackPublishOptions {
			source: TrackSource::Microphone,
			..Default::default()
		};
		let us = self.room.local_participant();
		match us.publish_track(LocalTrack::Audio(track.clone()), options).await {
			Ok(_) => self.microphone = Some(track),
			Err(e) => self.output.problem("The others can't hear you", e),
		}
	}

	/// Nothing is said while there's no connection.
	async fn measure(&mut self) {
		if let Ok(Ok(stats)) = timeout(quality::INTERVAL, self.room.get_stats()).await {
			let quality = (self.meter).measure(&stats.publisher_stats, &stats.subscriber_stats, Instant::now());
			self.output.send(VoiceEvent::Quality(quality));
		}
	}

	fn report_problems(&self, audio: &Audio) {
		for problem in &audio.problems {
			self.output
				.problem("Something is wrong with your sound devices", problem);
		}
	}

	async fn change(&mut self, settings: Settings) {
		let is_new_camera = settings.camera != self.settings.camera;
		if let Some(sending) = &self.captures[1]
			&& settings.screen != self.settings.screen
		{
			sending.capture.change(settings.screen.clone());
		}
		self.people.lock().unwrap().clone_from(&settings.people);
		self.settings = settings;
		self.subscribe();
		if let Some(mut audio) = self.audio.take() {
			audio.change(&self.settings.sound);
			self.report_problems(&audio);
			self.audio = Some(audio);
		}
		if is_new_camera && self.captures[0].is_some() {
			self.set_capture(false, true).await;
		}
		self.update_screen_sound().await;
	}

	/// Start or stop to send what the computer plays, whatever fits to the settings.
	async fn update_screen_sound(&mut self) {
		let wanted = self.settings.wanted_sound();
		// It starts when the picture does, and not while the person still looks for the right window.
		let Some(sending) = self.captures[1].as_mut().filter(|sending| sending.track.is_some()) else {
			return;
		};
		let wanted = match (wanted, sending.sound.take()) {
			(None, None) => return,
			(Some(wanted), Some((sound, track))) => {
				sound.change(wanted);
				sending.sound = Some((sound, track));
				return;
			}
			(None, Some((sound, track))) => {
				drop(sound);
				return self.unpublish(Some(track)).await;
			}
			(Some(wanted), None) => wanted,
		};

		let source = screen_sound::new_source();
		let problem = match ScreenSound::start(source.clone(), wanted) {
			Ok(sound) => {
				let track = LocalAudioTrack::create_audio_track("screen sound", RtcAudioSource::Native(source));
				let options = TrackPublishOptions {
					source: TrackSource::ScreenshareAudio,
					// This is music as much as it's speech, so it shouldn't be treated like a phone call.
					audio_encoding: Some(MUSIC_HIGH_QUALITY_STEREO.encoding),
					stereo: true,
					dtx: false,
					red: false,
					..Default::default()
				};
				let us = self.room.local_participant();
				match us.publish_track(LocalTrack::Audio(track), options).await {
					Ok(publication) => {
						if let Some(sending) = &mut self.captures[1] {
							sending.sound = Some((sound, publication.sid()));
						}
						return;
					}
					Err(e) => e.to_string(),
				}
			}
			Err(e) => e,
		};
		(self.output).problem(
			"The others see your screen, but can't hear what your computer plays",
			problem,
		);
	}

	async fn on_command(&mut self, command: VoiceCommand) {
		match command {
			VoiceCommand::Mute(is_muted) => {
				self.is_muted = is_muted;
				if let Some(audio) = &self.audio {
					audio.mute(is_muted);
				}
				if let Some(track) = &self.microphone {
					match is_muted {
						true => track.mute(),
						false => track.unmute(),
					}
				}
			}
			VoiceCommand::Deafen(is_deaf) => {
				if let Some(audio) = &self.audio {
					audio.deafen(is_deaf);
				}
			}
			VoiceCommand::Camera(is_on) => self.set_capture(false, is_on).await,
			VoiceCommand::Screen(is_on) => self.set_capture(true, is_on).await,
			VoiceCommand::Watch(stream, is_on) => {
				match is_on {
					true => self.watching.insert(stream),
					false => self.watching.remove(&stream),
				};
				self.subscribe();
			}
			VoiceCommand::Change(settings) => self.change(*settings).await,
		}
	}

	async fn set_capture(&mut self, is_screen: bool, is_on: bool) {
		let slot = usize::from(is_screen);
		if let Some(Sending { capture, track, sound }) = self.captures[slot].take() {
			drop(capture);
			if let Some((sound, track)) = sound {
				drop(sound);
				self.unpublish(Some(track)).await;
			}
			self.unpublish(track).await;
			self.output.frames.remove(&self.own_stream(is_screen));
			self.output.announce_streams();
		}
		if !is_on {
			return;
		}

		let preview = {
			let (output, stream) = (self.output.clone(), self.own_stream(is_screen));
			move |frame| output.show(&stream, frame)
		};
		let from = match is_screen {
			true => Source::Screen(self.settings.screen.clone()),
			false => Source::Camera(self.settings.camera.clone()),
		};
		let capture = Capture::start(from, self.captured.clone(), preview);
		self.captures[slot] = Some(Sending {
			capture,
			track: None,
			sound: None,
		});
	}

	async fn unpublish(&self, track: Option<TrackSid>) {
		if let Some(track) = track
			&& let Err(e) = self.room.local_participant().unpublish_track(&track).await
		{
			tracing::warn!("Voice: could not take something back: {e}");
		}
	}

	fn own_stream(&self, is_screen: bool) -> StreamId {
		StreamId {
			connection: self.connection.clone(),
			is_screen,
		}
	}

	async fn on_capture(&mut self, event: CaptureEvent) {
		// Ones that were stopped in the meantime don't matter.
		let is_current = |sending: &Option<Sending>, id: u64| sending.as_ref().is_some_and(|s| s.capture.id == id);

		match event {
			CaptureEvent::Started { id, screen, source } => {
				let is_screen = screen.is_some();
				let slot = usize::from(is_screen);
				if !is_current(&self.captures[slot], id) {
					return;
				}
				// The one with the old settings.
				let old = self.captures[slot].as_mut().and_then(|sending| sending.track.take());
				self.unpublish(old).await;
				let name = if is_screen { "screen" } else { "camera" };
				let is_encrypted = self.room.e2ee_manager().enabled();
				let track = LocalVideoTrack::create_video_track(name, RtcVideoSource::Native(source));
				let options = TrackPublishOptions {
					source: match is_screen {
						true => TrackSource::Screenshare,
						false => TrackSource::Camera,
					},
					video_codec: match screen.as_ref().map(|settings| settings.codec) {
						Some(Codec::Vp8) | None => VideoCodec::VP8,
						Some(Codec::Vp9) => VideoCodec::VP9,
						// Encrypted, H.264 freezes every few seconds, and AV1 doesn't arrive at all.
						Some(Codec::H264) if is_encrypted => VideoCodec::VP8,
						Some(Codec::Av1) if is_encrypted => VideoCodec::VP9,
						Some(Codec::H264) => VideoCodec::H264,
						Some(Codec::Av1) => VideoCodec::AV1,
					},
					video_encoding: screen.map(|settings| VideoEncoding {
						max_bitrate: u64::from(settings.bitrate) * 1000,
						max_framerate: settings.frames_per_second.into(),
					}),
					simulcast: !is_screen,
					..Default::default()
				};
				match (self
					.room
					.local_participant()
					.publish_track(LocalTrack::Video(track), options))
				.await
				{
					Ok(publication) => {
						if let Some(sending) = &mut self.captures[slot] {
							sending.track = Some(publication.sid());
						}
						self.output.announce_streams();
						self.update_screen_sound().await;
					}
					Err(e) => {
						self.set_capture(is_screen, false).await;
						let error = Some(e.to_string());
						self.output.send(VoiceEvent::CaptureStopped { is_screen, error });
					}
				}
			}
			CaptureEvent::Stopped { id, is_screen, error } => {
				if is_current(&self.captures[usize::from(is_screen)], id) {
					self.set_capture(is_screen, false).await;
					self.output.send(VoiceEvent::CaptureStopped { is_screen, error });
				}
			}
		}
	}

	/// Whether we want to receive something.
	fn wants(&self, participant: &RemoteParticipant, publication: &RemoteTrackPublication) -> bool {
		match publication.source() {
			TrackSource::Screenshare | TrackSource::ScreenshareAudio => self.watching.contains(&StreamId {
				connection: connection_of(&participant.identity()),
				is_screen: true,
			}),
			TrackSource::Camera => {
				let user = user_of(&participant.identity());
				!user.is_some_and(|user| self.settings.person(user).is_hidden)
			}
			_ => true,
		}
	}

	fn subscribe(&self) {
		for participant in self.room.remote_participants().values() {
			for publication in participant.track_publications().values() {
				let is_wanted = self.wants(participant, publication);
				if publication.is_desired() != is_wanted {
					publication.set_subscribed(is_wanted);
				}
			}
		}
	}

	/// Returns why the call is over, if it is.
	fn on_event(&mut self, event: RoomEvent) -> Option<String> {
		match event {
			RoomEvent::Connected { .. } => self.subscribe(),
			RoomEvent::ParticipantConnected(_) => {
				self.subscribe();
				self.chime(SoundEvent::Joined);
			}
			RoomEvent::ParticipantDisconnected(_) => self.chime(SoundEvent::Left),
			RoomEvent::TrackPublished {
				publication,
				participant,
			} => {
				if self.wants(&participant, &publication) {
					publication.set_subscribed(true);
				}
			}
			RoomEvent::TrackSubscribed {
				track,
				publication,
				participant,
			} => self.receive(track, &publication, &participant),
			RoomEvent::TrackUnsubscribed { publication, .. } => self.stop_receiving(&publication.sid()),
			RoomEvent::TrackSubscriptionFailed { error, .. } => {
				tracing::warn!("Voice: could not receive something: {error}");
			}
			RoomEvent::ConnectionStateChanged(ConnectionState::Reconnecting) => {
				self.output.send(VoiceEvent::Reconnecting);
			}
			RoomEvent::Reconnected => {
				self.subscribe();
				self.output.send(VoiceEvent::Connected);
			}
			RoomEvent::Disconnected { reason } => return Some(explain(reason).into()),
			_ => {}
		}
		None
	}

	fn chime(&self, event: SoundEvent) {
		// When we lose the connection, it only looks like everyone leaves and comes back.
		let is_connected = self.room.connection_state() == ConnectionState::Connected;
		if let Some(audio) = &self.audio
			&& is_connected
			&& let Some(samples) = sounds::samples(event, &self.settings.sounds)
		{
			audio.chime(event, samples);
		}
	}

	fn receive(&mut self, track: RemoteTrack, publication: &RemoteTrackPublication, participant: &RemoteParticipant) {
		let sid = publication.sid();
		self.stop_receiving(&sid);

		let received = match track {
			RemoteTrack::Audio(track) => {
				let is_person = publication.source() == TrackSource::Microphone;
				let Some(speaker) = self.audio.as_ref().map(|audio| audio.add_voice(is_person)) else {
					return;
				};
				let mut frames =
					NativeAudioStream::new(track.rtc_track(), audio::RATE as i32, i32::from(audio::VOICE_CHANNELS));
				let (user, people) = (user_of(&participant.identity()), Arc::clone(&self.people));
				// What a computer plays isn't someone who talks.
				let mut person = is_person.then(|| RemoteSpeaker {
					speakers: self.speakers.clone(),
					connection: connection_of(&participant.identity()),
					listener: Listener::default(),
				});
				let task = async move {
					loop {
						let Ok(frame) = timeout(SILENCE, frames.next()).await else {
							// While someone is muted, nothing arrives at all.
							if let Some(person) = &mut person {
								person.go_silent();
							}
							continue;
						};
						let Some(frame) = frame else { break };
						if let Some(person) = &mut person {
							person.hear(&frame.data);
						}
						let sound = user.and_then(|user| people.lock().unwrap().get(&user).copied());
						let volume = match (sound.unwrap_or_default(), is_person) {
							(sound, true) if sound.is_muted => 0,
							(sound, true) => sound.volume,
							(sound, false) => sound.screen_volume,
						};
						speaker.play(&frame.data, processing::gain(volume));
					}
				};
				(tokio::spawn(task), None)
			}
			RemoteTrack::Video(track) => {
				let stream = StreamId {
					connection: connection_of(&participant.identity()),
					is_screen: publication.source() == TrackSource::Screenshare,
				};
				let mut frames = NativeVideoStream::new(track.rtc_track());
				let (output, id) = (self.output.clone(), stream.clone());
				let task = async move {
					let mut is_first = true;
					while let Some(frame) = frames.next().await {
						output.show(&id, frame);
						if is_first {
							is_first = false;
							output.announce_streams();
						}
					}
				};
				(tokio::spawn(task), Some(stream))
			}
		};
		self.receiving.insert(sid, received);
	}

	fn stop_receiving(&mut self, sid: &TrackSid) {
		if let Some((task, stream)) = self.receiving.remove(sid) {
			task.abort();
			// When someone switches to another camera, that one can be here before the old one is gone.
			let is_replaced =
				|stream: &StreamId| self.receiving.values().any(|(_, other)| other.as_ref() == Some(stream));
			if let Some(stream) = stream.filter(|stream| !is_replaced(stream)) {
				self.output.frames.remove(&stream);
				self.output.announce_streams();
			}
		}
	}
}

/// Participants are called `user_{user}_{connection}`.
fn connection_of(identity: &ParticipantIdentity) -> String {
	let identity = identity.as_str();
	identity.splitn(3, '_').nth(2).unwrap_or(identity).to_owned()
}

fn user_of(identity: &ParticipantIdentity) -> Option<Id> {
	identity.as_str().split('_').nth(1)?.parse().ok().map(Id)
}

fn explain(reason: DisconnectReason) -> &'static str {
	match reason {
		DisconnectReason::DuplicateIdentity => "you joined from somewhere else",
		DisconnectReason::ParticipantRemoved => "you were disconnected",
		DisconnectReason::ServerShutdown => "the voice server is shutting down",
		DisconnectReason::RoomDeleted | DisconnectReason::RoomClosed => "the call has ended",
		_ => "the connection to the voice server was lost",
	}
}

#[cfg(test)]
mod tests {
	use livekit::webrtc::video_frame::I420Buffer;

	use super::*;

	#[test]
	fn connections() {
		let connection = |identity: &str| connection_of(&identity.to_owned().into());
		assert_eq!(connection("user_123_ab_c-d"), "ab_c-d");
		assert_eq!(connection("someone"), "someone");
		let user = |identity: &str| user_of(&identity.to_owned().into());
		assert_eq!((user("user_123_ab_c-d"), user("someone")), (Some(Id(123)), None));
	}

	#[test]
	fn names() {
		let devices = ["Webcam", "Other", "Webcam", "Webcam"].map(|name| (name.to_owned(), ()));
		let names: Vec<_> = number_names(devices.into()).into_iter().map(|(name, _)| name).collect();
		assert_eq!(names, ["Webcam", "Other", "Webcam (2)", "Webcam (3)"]);
	}

	#[test]
	fn sizes() {
		assert_eq!(fit(1280, 720, 1920, 1080), (1280, 720));
		assert_eq!(fit(1920, 1080, 960, 1000), (960, 540));
		assert_eq!(fit(1000, 1, 100, 100), (100, 2));
	}

	#[test]
	fn turned_pictures() {
		// 1 2 3
		// 4 5 6
		let picture = || Image {
			width: 3,
			height: 2,
			rgba: (1..=6).flat_map(|i| [i; 4]).collect(),
		};
		let turned = |rotation| {
			let image = rotate(picture(), rotation);
			let pixels: Vec<u8> = image.rgba.iter().copied().step_by(4).collect();
			(image.width, image.height, pixels)
		};
		assert_eq!(turned(VideoRotation::VideoRotation0), (3, 2, vec![1, 2, 3, 4, 5, 6]));
		assert_eq!(turned(VideoRotation::VideoRotation90), (2, 3, vec![4, 1, 5, 2, 6, 3]));
		assert_eq!(turned(VideoRotation::VideoRotation180), (3, 2, vec![6, 5, 4, 3, 2, 1]));
		assert_eq!(turned(VideoRotation::VideoRotation270), (2, 3, vec![3, 6, 2, 5, 1, 4]));
	}

	#[test]
	fn colors() {
		let mut buffer = I420Buffer::new(64, 32);
		let (y, u, v) = buffer.data_mut();
		// Red.
		y.fill(81);
		u.fill(90);
		v.fill(240);
		let frame = BoxVideoFrame {
			rotation: VideoRotation::VideoRotation0,
			timestamp_us: 0,
			buffer: Box::new(buffer),
		};

		let frames = Frames::default();
		let id = StreamId {
			connection: "a".into(),
			is_screen: false,
		};
		assert!(frames.take(&id, 32, 32).is_none());
		assert!(!frames.put(&id, frame), "nobody looks at it");
		frames.set_shown([id.clone()].into_iter());
		let image = frames.take(&id, 32, 32).unwrap();
		assert_eq!((image.width, image.height, image.rgba.len()), (32, 16, 32 * 16 * 4));
		let [red, green, blue, alpha] = image.rgba[..4] else {
			unreachable!()
		};
		assert!(
			red > 230 && green < 25 && blue < 25 && alpha == 255,
			"{:?}",
			&image.rgba[..4]
		);
		// It's only new once.
		assert!(frames.take(&id, 32, 32).is_none());
	}
}
