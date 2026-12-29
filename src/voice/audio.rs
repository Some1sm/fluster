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
//! The microphone and the speakers.
//!
//! Voices are mixed right before they are played. What is played is also what the echo canceller has to remove
//! from the microphone.

use std::{
	collections::{HashMap, VecDeque},
	f32::consts::TAU,
	fmt::Display,
	sync::{
		Arc, Mutex,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
	time::{Duration, Instant},
};

use cpal::{
	BufferSize, Device, FromSample, Host, Sample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedBufferSize,
	SupportedStreamConfig, SupportedStreamConfigRange,
	traits::{DeviceTrait, HostTrait, StreamTrait},
};
use futures_util::FutureExt;
use livekit::webrtc::{
	audio_frame::AudioFrame,
	audio_source::{AudioSourceOptions, native::NativeAudioSource},
};

use super::{
	number_names,
	processing::{Chain, ComfortNoise, Ducker, Heard, Leveler, Listener, Meter, TalkKey, WebRtc, gain},
};
use crate::settings::SoundSettings;

/// What WebRTC works with.
pub const RATE: u32 = 48_000;
/// Screens can have sound, and that can be stereo.
pub const VOICE_CHANNELS: u16 = 2;
/// WebRTC wants 10 milliseconds at a time.
pub const BLOCK: usize = RATE as usize / 100;

/// Start to play someone once this much is there, so that small delays can't be heard.
const START_AT: usize = 3 * BLOCK;
/// More than this is a delay that would never go away, so the oldest part is dropped.
const TOO_MUCH: usize = 12 * BLOCK;

/// Left and right.
pub type Frame = [f32; 2];

/// The sound of a call.
pub struct Audio {
	/// Devices that don't work. The rest does.
	pub problems: Vec<String>,
	source: NativeAudioSource,
	mixer: Arc<Mutex<Mixer>>,
	knobs: Arc<Knobs>,
	streams: Vec<Stream>,
}

/// What can change without starting over.
struct Knobs {
	settings: Mutex<Arc<SoundSettings>>,
	is_muted: AtomicBool,
	is_deaf: AtomicBool,
	talk_key: TalkKey,
	meter: Meter,
	chimes: Mutex<Chimes>,
	/// Is told whether the others can hear us, after every block.
	on_talking: OnTalking,
}

type OnTalking = Box<dyn Fn(bool) + Send + Sync>;

impl Knobs {
	fn settings(&self) -> Arc<SoundSettings> {
		Arc::clone(&self.settings.lock().unwrap())
	}
}

impl Audio {
	/// What the microphone hears goes to the source, except while it's muted.
	pub fn new(settings: &SoundSettings, source: NativeAudioSource, talk_key: TalkKey, on_talking: OnTalking) -> Self {
		let mut audio = Self {
			problems: Vec::new(),
			source,
			mixer: Arc::default(),
			knobs: Arc::new(Knobs {
				settings: Mutex::new(Arc::new(settings.clone())),
				is_muted: AtomicBool::new(false),
				is_deaf: AtomicBool::new(false),
				talk_key,
				meter: Meter::default(),
				chimes: Mutex::default(),
				on_talking,
			}),
			streams: Vec::new(),
		};
		audio.open_devices();
		audio
	}

	/// Something for the microphone of a call. It has no buffer, so the sound goes out the moment that a block is
	/// complete.
	pub fn new_source() -> NativeAudioSource {
		NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0)
	}

	fn open_devices(&mut self) {
		// The old ones have to be gone first, because some devices can't be used twice.
		self.streams.clear();
		self.problems.clear();

		let processor = Arc::new(Mutex::new(WebRtc::new()));
		for stream in [self.play_voices(Arc::clone(&processor)), self.record(processor)] {
			match stream {
				Ok(stream) => self.streams.push(stream),
				Err(e) => self.problems.push(e),
			}
		}
	}

	/// Use other settings from now on. New problems are in [`Self::problems`].
	pub fn change(&mut self, settings: &SoundSettings) {
		let new = Arc::new(settings.clone());
		let old = std::mem::replace(&mut *self.knobs.settings.lock().unwrap(), new);
		self.problems.clear();
		if (&old.microphone, &old.speakers) != (&settings.microphone, &settings.speakers) {
			self.open_devices();
		}
	}

	pub fn mute(&self, is_muted: bool) {
		self.knobs.is_muted.store(is_muted, Ordering::Relaxed);
	}

	pub fn deafen(&self, is_deaf: bool) {
		self.knobs.is_deaf.store(is_deaf, Ordering::Relaxed);
	}

	/// Tell us that someone came or left.
	pub fn chime(&self, chime: Chime) {
		self.knobs.chimes.lock().unwrap().add(chime);
	}

	/// Something else that can be heard, until the result is dropped. The volume of people can be evened out.
	pub fn add_voice(&self, is_person: bool) -> Voice {
		Voice::new(Arc::clone(&self.mixer), is_person)
	}

	fn play_voices(&self, processor: Arc<Mutex<WebRtc>>) -> Result<Stream, String> {
		let (mixer, knobs) = (Arc::clone(&self.mixer), Arc::clone(&self.knobs));
		let (mut ducker, mut noise) = (Ducker::default(), ComfortNoise::default());
		let mut far_end = Vec::with_capacity(BLOCK);
		play(knobs.settings().speakers.as_deref(), move |block| {
			let settings = knobs.settings();
			mixer.lock().unwrap().mix(block, settings.level_others);
			ducker.process(block, settings.ducking, knobs.meter.get().is_talking);
			if settings.comfort_noise {
				noise.add_to(block);
			}
			// Not any quieter while we speak, or we would miss it.
			knobs.chimes.lock().unwrap().add_to(block);
			let volume = match knobs.is_deaf.load(Ordering::Relaxed) {
				true => 0.0,
				false => gain(settings.speaker_volume),
			};
			for sample in block.as_flattened_mut() {
				*sample = (*sample * volume).clamp(-1.0, 1.0);
			}

			far_end.clear();
			far_end.extend(block.iter().map(|[left, right]| to_i16((left + right) / 2.0)));
			processor.lock().unwrap().play(&mut far_end);
		})
	}

	fn record(&self, processor: Arc<Mutex<WebRtc>>) -> Result<Stream, String> {
		let (source, knobs) = (self.source.clone(), Arc::clone(&self.knobs));
		let (mut chain, mut listener) = (Chain::default(), Listener::default());
		record(knobs.settings().microphone.as_deref(), move |block| {
			if knobs.is_muted.load(Ordering::Relaxed) {
				knobs.meter.set(Default::default());
				(knobs.on_talking)(false);
				return;
			}
			let settings = knobs.settings();
			processor.lock().unwrap().process(block, &settings);
			(knobs.meter).set(chain.process(block, &settings, knobs.talk_key.is_held()));
			(knobs.on_talking)(listener.hear(block));

			let frame = AudioFrame {
				data: (&*block).into(),
				sample_rate: RATE,
				num_channels: 1,
				samples_per_channel: BLOCK as u32,
			};
			// Without a buffer this never waits.
			let _ = source.capture_frame(&frame).now_or_never();
		})
	}
}

/// Someone who can be heard.
pub struct Voice {
	id: u64,
	mixer: Arc<Mutex<Mixer>>,
}

impl Voice {
	pub fn new(mixer: Arc<Mutex<Mixer>>, is_person: bool) -> Self {
		static COUNTER: AtomicU64 = AtomicU64::new(0);
		let id = COUNTER.fetch_add(1, Ordering::Relaxed);
		let queue = Queue {
			leveler: is_person.then(Leveler::default),
			..Queue::default()
		};
		mixer.lock().unwrap().voices.insert(id, queue);
		Self { id, mixer }
	}

	/// Samples for left and right take turns. The gain says how much louder or quieter they are for us.
	pub fn play(&self, samples: &[i16], gain: f32) {
		let mut mixer = self.mixer.lock().unwrap();
		let queue = mixer.voices.entry(self.id).or_default();
		queue.gain = gain;
		let frames = samples.chunks_exact(usize::from(VOICE_CHANNELS));
		(queue.frames).extend(frames.map(|frame| [frame[0].to_sample(), frame[1].to_sample()]));
		if queue.frames.len() > TOO_MUCH {
			let excess = queue.frames.len() - START_AT;
			queue.frames.drain(..excess);
		}
	}
}

impl Drop for Voice {
	fn drop(&mut self) {
		self.mixer.lock().unwrap().voices.remove(&self.id);
	}
}

#[derive(Default)]
pub struct Mixer {
	voices: HashMap<u64, Queue>,
}

#[derive(Default)]
struct Queue {
	frames: VecDeque<Frame>,
	is_playing: bool,
	/// Whoever listens chose this, so it comes after making everyone equally loud.
	gain: f32,
	/// Only people have one.
	leveler: Option<Leveler>,
}

impl Mixer {
	pub fn mix(&mut self, block: &mut [Frame], is_level: bool) {
		block.fill([0.0; 2]);
		for queue in self.voices.values_mut() {
			if !queue.is_playing && queue.frames.len() < START_AT {
				continue;
			}
			let count = queue.frames.len().min(block.len());
			let frames = &mut queue.frames.make_contiguous()[..count];
			match &mut queue.leveler {
				Some(leveler) if is_level => leveler.process(frames),
				Some(leveler) => *leveler = Leveler::default(),
				None => {}
			}
			for (sum, [left, right]) in block.iter_mut().zip(queue.frames.drain(..count)) {
				sum[0] += queue.gain * left;
				sum[1] += queue.gain * right;
			}
			// After a gap, it needs some time in advance again.
			queue.is_playing = count == block.len();
		}
	}
}

/// A sound that isn't part of a call, until it's dropped.
pub struct Ringtone {
	_stream: Stream,
}

impl Ringtone {
	/// How long it takes until it starts over.
	const PERIOD: u32 = 3;
	/// After this time, it was heard once.
	pub const ONCE: Duration = Duration::from_millis(1500);

	/// Someone calls us.
	pub fn start(settings: &SoundSettings) -> Result<Self, String> {
		Self::play(settings, ring, Self::PERIOD * RATE)
	}

	/// Someone pokes us. It's only heard once.
	pub fn poke(settings: &SoundSettings) -> Result<Self, String> {
		Self::play(settings, poke, u32::MAX)
	}

	/// The tune gets the time in seconds. It starts over after this many samples.
	fn play(settings: &SoundSettings, tune: fn(f32) -> f32, period: u32) -> Result<Self, String> {
		let mut position = 0;
		let volume = gain(settings.speaker_volume);
		let stream = play(settings.speakers.as_deref(), move |block| {
			for frame in block {
				let sample = volume * tune(position as f32 / RATE as f32);
				position = (position + 1) % period;
				*frame = [sample, sample];
			}
		})?;
		Ok(Self { _stream: stream })
	}
}

/// What happened in a call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Chime {
	Joined,
	Left,
}

/// The ones that are still to be heard, one after another.
#[derive(Default)]
struct Chimes {
	waiting: VecDeque<Chime>,
	/// How many samples of the first one were played.
	position: usize,
}

impl Chimes {
	/// When many people come at once, once is enough.
	fn add(&mut self, chime: Chime) {
		if self.waiting.back() != Some(&chime) {
			self.waiting.push_back(chime);
		}
	}

	fn add_to(&mut self, block: &mut [Frame]) {
		for frame in block {
			let Some(chime) = self.waiting.front() else {
				return;
			};
			// Up is someone who comes, and down is someone who leaves.
			let notes = match chime {
				Chime::Joined => [587.3, 880.0],
				Chime::Left => [587.3, 392.0],
			};
			match play_notes(&notes, 0.16, self.position as f32 / RATE as f32) {
				Some(sample) => {
					self.position += 1;
					*frame = frame.map(|other| other + sample);
				}
				None => {
					self.waiting.pop_front();
					self.position = 0;
				}
			}
		}
	}
}

/// Four short notes that fade out, then silence. The time is in seconds and starts over after three of them.
fn ring(time: f32) -> f32 {
	const NOTES: [f32; 4] = [659.3, 880.0, 659.3, 880.0];
	play_notes(&NOTES, 0.22, time).unwrap_or_default()
}

/// Twice up, quick and high, so that nobody takes it for something else.
fn poke(time: f32) -> f32 {
	const NOTES: [f32; 7] = [1046.5, 1318.5, 1568.0, 0.0, 1046.5, 1318.5, 1568.0];
	1.6 * play_notes(&NOTES, 0.1, time).unwrap_or_default()
}

/// Notes that fade out, one after another. Nothing means that they are over. The times are in seconds.
fn play_notes(notes: &[f32], length: f32, time: f32) -> Option<f32> {
	let note = notes.get((time / length) as usize)?;
	let time = time % length;
	let volume = 0.12 * (time / 0.005).min(1.0) * (1.0 - time / length);
	Some(volume * (TAU * note * time).sin())
}

/// Shows how loud the microphone is, records what you say, and plays it the way that others would hear it.
///
/// Nothing of it leaves the computer. The microphone is only open while there is something to show or to record.
#[derive(Default)]
pub struct SoundTest {
	inner: Arc<Mutex<Recorder>>,
	/// The microphone, and since when it's open.
	microphone: Option<(Stream, Instant)>,
	speakers: Option<Stream>,
	problem: Option<String>,
}

#[derive(Default)]
struct Recorder {
	settings: SoundSettings,
	phase: TestPhase,
	/// The way it comes from the device, so that the settings can still change while it plays.
	recording: Vec<i16>,
	/// How much of it was played.
	played: usize,
	/// The loudest thing in it.
	loudest: i16,
	heard: Heard,
	has_heard_something: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum TestPhase {
	#[default]
	Idle,
	Recording,
	Playing,
}

/// What a [`SoundTest`] has to say.
#[derive(Debug, Clone, PartialEq)]
pub struct TestState {
	pub phase: TestPhase,
	pub heard: Heard,
	pub length: Duration,
	pub played: Duration,
	/// There is a recording, but nothing can be heard in it.
	pub is_silent: bool,
	/// The microphone is open, but nothing comes out of it. Not even silence.
	pub is_stuck: bool,
}

impl SoundTest {
	/// It stops recording after this.
	pub const MAX_LENGTH: Duration = Duration::from_secs(60);
	/// Below this, it was only noise.
	const SILENCE: i16 = 300;
	/// A microphone should have said something by then.
	const PATIENCE: Duration = Duration::from_secs(3);

	/// Call this often: it opens and closes the devices.
	pub fn update(&mut self, settings: &SoundSettings) {
		let (has_new_microphone, has_new_speakers, phase) = {
			let mut inner = self.inner.lock().unwrap();
			let old = &inner.settings;
			let has_new_microphone = old.microphone != settings.microphone;
			let has_new_speakers = old.speakers != settings.speakers;
			if old != settings {
				inner.settings = settings.clone();
			}
			(has_new_microphone, has_new_speakers, inner.phase)
		};

		if has_new_microphone {
			self.microphone = None;
			self.problem = None;
		}
		if !settings.voice_activation && phase != TestPhase::Recording {
			self.microphone = None;
		} else if self.microphone.is_none() && self.problem.is_none() {
			self.open_microphone(settings);
		}

		if has_new_speakers {
			self.speakers = None;
			self.problem = None;
		}
		if phase != TestPhase::Playing {
			self.speakers = None;
		} else if self.speakers.is_none() && self.problem.is_none() {
			self.open_speakers(settings);
		}
	}

	fn open_microphone(&mut self, settings: &SoundSettings) {
		let inner = Arc::clone(&self.inner);
		let (mut processor, mut chain) = (WebRtc::new(), Chain::default());
		inner.lock().unwrap().has_heard_something = false;
		let stream = record(settings.microphone.as_deref(), move |block| {
			inner.lock().unwrap().record(block, &mut processor, &mut chain);
		});
		match stream {
			Ok(stream) => self.microphone = Some((stream, Instant::now())),
			Err(e) => self.fail(e),
		}
	}

	fn open_speakers(&mut self, settings: &SoundSettings) {
		let inner = Arc::clone(&self.inner);
		let (mut processor, mut chain) = (WebRtc::new(), Chain::default());
		let stream = play(settings.speakers.as_deref(), move |block| {
			inner.lock().unwrap().play(block, &mut processor, &mut chain);
		});
		match stream {
			Ok(stream) => self.speakers = Some(stream),
			Err(e) => self.fail(e),
		}
	}

	fn fail(&mut self, problem: String) {
		self.problem = Some(problem);
		self.inner.lock().unwrap().phase = TestPhase::Idle;
	}

	/// Forget the last recording and start a new one.
	pub fn record(&mut self) {
		self.problem = None;
		self.speakers = None;
		self.inner.lock().unwrap().start_recording();
	}

	pub fn play(&mut self) {
		self.problem = None;
		self.inner.lock().unwrap().start_playing();
	}

	/// Stop to record or to play.
	pub fn stop(&mut self) {
		self.inner.lock().unwrap().phase = TestPhase::Idle;
	}

	pub fn problem(&self) -> Option<&str> {
		self.problem.as_deref()
	}

	pub fn state(&self) -> TestState {
		let inner = self.inner.lock().unwrap();
		let time = |samples: usize| Duration::from_millis(samples as u64 * 1000 / u64::from(RATE));
		TestState {
			phase: inner.phase,
			heard: inner.heard,
			length: time(inner.recording.len()),
			played: time(inner.played),
			is_silent: inner.phase == TestPhase::Idle && !inner.recording.is_empty() && inner.loudest < Self::SILENCE,
			is_stuck: !inner.has_heard_something
				&& (self.microphone.as_ref()).is_some_and(|(_, since)| since.elapsed() > Self::PATIENCE),
		}
	}
}

impl Recorder {
	const MAX_SAMPLES: usize = SoundTest::MAX_LENGTH.as_secs() as usize * RATE as usize;

	fn start_recording(&mut self) {
		self.recording.clear();
		self.played = 0;
		self.loudest = 0;
		self.phase = TestPhase::Recording;
	}

	fn start_playing(&mut self) {
		self.played = 0;
		if !self.recording.is_empty() {
			self.phase = TestPhase::Playing;
		}
	}

	/// Take what the microphone hears.
	fn record(&mut self, block: &mut [i16], processor: &mut WebRtc, chain: &mut Chain) {
		self.has_heard_something = true;
		if self.phase == TestPhase::Recording {
			self.recording.extend(&*block);
			let loudest = block.iter().map(|sample| sample.saturating_abs()).max();
			self.loudest = self.loudest.max(loudest.unwrap_or(0));
			if self.recording.len() >= Self::MAX_SAMPLES {
				self.phase = TestPhase::Idle;
			}
		}
		processor.process(block, &self.settings);
		let heard = chain.process(block, &self.settings, true);
		// While something plays, that is what the meter shows.
		if self.phase != TestPhase::Playing {
			self.heard = heard;
		}
	}

	/// Make the next part of what is played.
	fn play(&mut self, block: &mut [Frame], processor: &mut WebRtc, chain: &mut Chain) {
		block.fill([0.0; 2]);
		if self.phase != TestPhase::Playing {
			return;
		}
		let rest = &self.recording[self.played.min(self.recording.len())..];
		if rest.is_empty() {
			self.phase = TestPhase::Idle;
			self.heard = Heard::default();
			return;
		}
		let mut samples = [0; BLOCK];
		let count = rest.len().min(BLOCK);
		samples[..count].copy_from_slice(&rest[..count]);
		self.played += count;

		processor.process(&mut samples, &self.settings);
		// As if the key was held the whole time.
		self.heard = chain.process(&mut samples, &self.settings, true);
		let volume = gain(self.settings.speaker_volume);
		for (frame, sample) in block.iter_mut().zip(samples) {
			*frame = [f32::from_sample(sample) * volume; 2];
		}
	}
}

/// Something that sound can come from or go to.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundDevice {
	/// For the settings.
	pub id: String,
	/// For people.
	pub name: String,
}

/// All microphones and all speakers. This asks the sound server, so it can take a moment.
pub fn list_devices() -> (Vec<SoundDevice>, Vec<SoundDevice>) {
	let Some(host) = host_with_names() else {
		return Default::default();
	};
	let describe = |devices: Vec<Device>| {
		let devices = devices.into_iter().filter_map(|device| {
			let name = device.description().ok()?.name().to_owned();
			let id = device.id().ok()?.id().to_owned();
			// Everything that is played can be recorded too, but that isn't a microphone.
			(!id.ends_with(".monitor")).then_some((name, id))
		});
		(number_names(devices.collect()).into_iter())
			.map(|(name, id)| SoundDevice { id, name })
			.collect()
	};
	(describe(microphones(&host)), describe(speakers(&host)))
}

fn microphones(host: &Host) -> Vec<Device> {
	host.input_devices().map(Iterator::collect).unwrap_or_default()
}

fn speakers(host: &Host) -> Vec<Device> {
	host.output_devices().map(Iterator::collect).unwrap_or_default()
}

/// The sound system that knows what devices are called. On Linux that's the sound server.
fn host_with_names() -> Option<Host> {
	#[cfg(target_os = "linux")]
	return cpal::host_from_id(cpal::HostId::PulseAudio)
		.inspect_err(|e| tracing::warn!("Sound: {e}"))
		.ok();
	#[cfg(not(target_os = "linux"))]
	Some(cpal::default_host())
}

/// The sound system whose default device moves along when the person picks another one on the desktop. With the sound
/// server, cpal would stay with the one that was the default at the start.
fn host_with_default() -> Option<Host> {
	#[cfg(target_os = "linux")]
	return cpal::host_from_id(cpal::HostId::Alsa).ok();
	#[cfg(not(target_os = "linux"))]
	Some(cpal::default_host())
}

/// The device with this name. If it isn't there right now, or if there is no name, it's the default one.
fn find_device(
	id: Option<&str>,
	list: impl FnOnce(&Host) -> Vec<Device>,
	default: impl FnOnce(&Host) -> Option<Device>,
) -> Option<Device> {
	let is_it = |device: &Device| device.id().is_ok_and(|found| Some(found.id()) == id);
	let chosen = id.and_then(|_| list(&host_with_names()?).into_iter().find(is_it));
	if chosen.is_none()
		&& let Some(id) = id
	{
		tracing::info!("Sound: {id} is not there, so it's the default device");
	}
	chosen.or_else(|| default(&host_with_default()?))
}

/// Play what the function makes, one block after another.
fn play(id: Option<&str>, mut make: impl FnMut(&mut [Frame]) + Send + 'static) -> Result<Stream, String> {
	let device = find_device(id, speakers, Host::default_output_device);
	let device = device.ok_or("there are no speakers")?;
	let ranges = device.supported_output_configs().map_err(|e| e.to_string())?.collect();
	let config = choose_config(ranges, 2, || device.default_output_config())?;

	let mut resampler = Resampler::new(RATE, config.sample_rate());
	let mut block = [[0.0; 2]; BLOCK];
	let mut ready = VecDeque::new();
	let next = Arc::new(Mutex::new(move || {
		while ready.is_empty() {
			make(&mut block);
			for frame in block {
				resampler.push(frame, |frame| ready.push_back(frame));
			}
		}
		ready.pop_front().unwrap_or_default()
	}));

	fn callback<T: SizedSample + FromSample<f32>>(
		channels: usize,
		next: Arc<Mutex<impl FnMut() -> Frame>>,
	) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) {
		move |data, _| {
			let mut next = next.lock().unwrap();
			for frame in data.chunks_mut(channels) {
				let [left, right] = next().map(|sample| sample.clamp(-1.0, 1.0));
				match frame {
					[mono] => *mono = T::from_sample((left + right) / 2.0),
					[a, b, rest @ ..] => {
						*a = T::from_sample(left);
						*b = T::from_sample(right);
						rest.fill(T::EQUILIBRIUM);
					}
					[] => {}
				}
			}
		}
	}

	let channels = usize::from(config.channels());
	open(&config, |config, format| {
		let next = Arc::clone(&next);
		match format {
			SampleFormat::F32 => {
				device.build_output_stream(config, callback::<f32>(channels, next), log_errors(), None)
			}
			SampleFormat::I32 => {
				device.build_output_stream(config, callback::<i32>(channels, next), log_errors(), None)
			}
			_ => device.build_output_stream(config, callback::<i16>(channels, next), log_errors(), None),
		}
	})
}

/// Give what the microphone hears to the function, one block after another.
fn record(id: Option<&str>, mut take: impl FnMut(&mut [i16]) + Send + 'static) -> Result<Stream, String> {
	let device = find_device(id, microphones, Host::default_input_device);
	let device = device.ok_or("there is no microphone")?;
	let ranges = device.supported_input_configs().map_err(|e| e.to_string())?.collect();
	let config = choose_config(ranges, 1, || device.default_input_config())?;

	let mut resampler = Resampler::new(config.sample_rate(), RATE);
	let mut block = Vec::with_capacity(BLOCK);
	let put = Arc::new(Mutex::new(move |sample: f32| {
		resampler.push([sample; 2], |[sample, _]| {
			block.push(to_i16(sample));
			if block.len() == BLOCK {
				take(&mut block);
				block.clear();
			}
		});
	}));

	fn callback<T: SizedSample>(
		channels: usize,
		put: Arc<Mutex<impl FnMut(f32)>>,
	) -> impl FnMut(&[T], &cpal::InputCallbackInfo)
	where
		f32: FromSample<T>,
	{
		move |data, _| {
			let mut put = put.lock().unwrap();
			for frame in data.chunks_exact(channels) {
				let sum: f32 = frame.iter().map(|sample| f32::from_sample(*sample)).sum();
				put(sum / channels as f32);
			}
		}
	}

	let channels = usize::from(config.channels());
	open(&config, |config, format| {
		let put = Arc::clone(&put);
		match format {
			SampleFormat::F32 => device.build_input_stream(config, callback::<f32>(channels, put), log_errors(), None),
			SampleFormat::I32 => device.build_input_stream(config, callback::<i32>(channels, put), log_errors(), None),
			_ => device.build_input_stream(config, callback::<i16>(channels, put), log_errors(), None),
		}
	})
}

/// Says it once when the same thing goes wrong many times in a row, as it does until a new stream is ready.
fn log_errors() -> impl FnMut(cpal::Error) {
	let mut last = String::new();
	move |error| {
		let error = error.to_string();
		if error != last {
			tracing::warn!("Sound: {error}");
			last = error;
		}
	}
}

/// Start with a small delay, or with the one that the device wants if that doesn't work.
fn open<E: Display>(
	supported: &SupportedStreamConfig,
	mut build: impl FnMut(StreamConfig, SampleFormat) -> Result<Stream, E>,
) -> Result<Stream, String> {
	let mut config = supported.config();
	if let SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
		config.buffer_size = BufferSize::Fixed((supported.sample_rate() / 100).clamp(min, max.max(min)));
	}

	let stream = build(config, supported.sample_format()).or_else(|e| {
		tracing::info!("Sound: trying the default buffer, because of this: {e}");
		config.buffer_size = BufferSize::Default;
		build(config, supported.sample_format())
	});
	let stream = stream.map_err(|e| e.to_string())?;
	stream.play().map_err(|e| e.to_string())?;
	Ok(stream)
}

/// Prefer what needs the least conversion.
fn choose_config<E: Display>(
	ranges: Vec<SupportedStreamConfigRange>,
	channels: u16,
	default: impl FnOnce() -> Result<SupportedStreamConfig, E>,
) -> Result<SupportedStreamConfig, String> {
	let format_cost = |format| match format {
		SampleFormat::F32 => Some(0),
		SampleFormat::I16 => Some(1),
		SampleFormat::I32 => Some(2),
		_ => None,
	};
	let best = (ranges.into_iter())
		.filter_map(|range| {
			let cost = (range.channels().abs_diff(channels), format_cost(range.sample_format())?);
			Some((cost, range.try_with_sample_rate(RATE)?))
		})
		.min_by_key(|(cost, _)| *cost);
	if let Some((_, config)) = best {
		return Ok(config);
	}

	let config = default().map_err(|e| e.to_string())?;
	match format_cost(config.sample_format()) {
		Some(_) => Ok(config),
		None => Err(format!("{} sound is not supported", config.sample_format())),
	}
}

pub fn to_i16(sample: f32) -> i16 {
	(sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
}

/// Changes the sample rate, by drawing straight lines between the samples. Only odd devices need this.
struct Resampler {
	/// How far the input moves per frame of the output.
	step: f64,
	/// Where the next frame of the output is, counted from the last frame of the input.
	position: f64,
	last: Frame,
}

impl Resampler {
	fn new(from: u32, to: u32) -> Self {
		Self {
			step: f64::from(from) / f64::from(to),
			position: 1.0,
			last: [0.0; 2],
		}
	}

	fn push(&mut self, frame: Frame, mut out: impl FnMut(Frame)) {
		while self.position <= 1.0 {
			let position = self.position as f32;
			out(std::array::from_fn(|i| {
				self.last[i] + (frame[i] - self.last[i]) * position
			}));
			self.position += self.step;
		}
		self.position -= 1.0;
		self.last = frame;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn mixing() {
		let mixer = Arc::new(Mutex::new(Mixer::default()));
		let voice = || Voice::new(Arc::clone(&mixer), true);
		let mixed = || {
			let mut block = [[9.0; 2]; BLOCK];
			mixer.lock().unwrap().mix(&mut block, false);
			block[BLOCK - 1].map(|sample| (sample * 100.0).round() as i32)
		};
		let samples = |blocks: usize| vec![i16::MAX / 4; 2 * blocks * BLOCK];

		let (a, b) = (voice(), voice());
		a.play(&samples(2), 1.0);
		assert_eq!(mixed(), [0, 0], "it waits until there is enough");
		a.play(&samples(1), 1.0);
		b.play(&samples(3), 1.0);
		assert_eq!(mixed(), [50, 50]);
		drop(b);
		assert_eq!(mixed(), [25, 25]);
		assert_eq!(mixed(), [25, 25]);
		assert_eq!(mixed(), [0, 0]);

		// A delay doesn't stay.
		a.play(&samples(100), 1.0);
		assert_eq!(mixer.lock().unwrap().voices[&a.id].frames.len(), START_AT);
	}

	#[test]
	fn volumes_of_people() {
		let mixer = Arc::new(Mutex::new(Mixer::default()));
		let voice = Voice::new(Arc::clone(&mixer), true);
		// Making everyone equally loud must not undo what was chosen.
		let loudness = |gain: f32| {
			let mut block = [[0.0; 2]; BLOCK];
			for _ in 0..300 {
				voice.play(&vec![i16::MAX / 4; 2 * BLOCK], gain);
				mixer.lock().unwrap().mix(&mut block, true);
			}
			block[BLOCK - 1][0]
		};
		let normal = loudness(1.0);
		assert!(normal > 0.01);
		assert!((loudness(0.25) / normal - 0.25).abs() < 0.01);
		assert_eq!(loudness(0.0), 0.0);
	}

	#[test]
	fn sample_rates() {
		let resample = |from, to| {
			let mut resampler = Resampler::new(from, to);
			let mut result = Vec::new();
			for i in 0..from / 100 {
				resampler.push([i as f32; 2], |[sample, _]| result.push(sample));
			}
			result
		};
		let same = resample(48_000, 48_000);
		assert_eq!(same, (0..480).map(|i| i as f32).collect::<Vec<_>>());

		let more = resample(24_000, 48_000);
		assert!(more.len().abs_diff(480) <= 1, "{}", more.len());
		assert_eq!(more[..4], [0.0, 0.5, 1.0, 1.5]);

		let less = resample(96_000, 48_000);
		assert!(less.len().abs_diff(480) <= 1, "{}", less.len());
		assert_eq!(less[..3], [0.0, 2.0, 4.0]);
	}

	#[test]
	fn ringing() {
		let loudest = |from: f32, to: f32| {
			let samples = (0..1000).map(|i| ring(from + (to - from) * i as f32 / 1000.0).abs());
			samples.fold(0.0, f32::max)
		};
		assert!(loudest(0.0, 0.2) > 0.05);
		assert!(loudest(0.0, 0.88) < 0.2);
		assert_eq!(loudest(0.9, 3.0), 0.0);
	}

	#[test]
	fn chimes() {
		let mut chimes = Chimes::default();
		let mut second = |added: &[Chime]| {
			added.iter().for_each(|chime| chimes.add(*chime));
			let mut block = vec![[0.0; 2]; RATE as usize];
			chimes.add_to(&mut block);
			// How long there is something to hear.
			block.iter().rposition(|frame| frame[0].abs() > 0.001).unwrap_or(0) as f32 / RATE as f32
		};
		assert_eq!(second(&[]), 0.0);
		let once = second(&[Chime::Joined]);
		assert!((0.25..0.33).contains(&once), "{once}");
		assert_eq!(second(&[Chime::Joined, Chime::Joined, Chime::Joined]), once);
		assert!(second(&[Chime::Joined, Chime::Left]) > 1.8 * once);
		assert_eq!(second(&[]), 0.0);
	}

	#[test]
	fn hearing_yourself() {
		let nothing_on = SoundSettings {
			noise_suppression: false,
			automatic_gain: false,
			echo_cancellation: false,
			..SoundSettings::default()
		};
		let mut recorder = Recorder {
			settings: nothing_on,
			..Recorder::default()
		};
		let (mut processor, mut chain) = (WebRtc::new(), Chain::default());
		let hum = |i: usize, volume: f32| to_i16(volume * (TAU * 440.0 * i as f32 / RATE as f32).sin());
		let mut hear = |recorder: &mut Recorder, block: usize| {
			let mut block: Vec<i16> = (0..BLOCK).map(|i| hum(block * BLOCK + i, 0.5)).collect();
			recorder.record(&mut block, &mut processor, &mut chain);
		};

		// Nothing is kept unless someone asks for it.
		hear(&mut recorder, 0);
		assert!(recorder.recording.is_empty());
		recorder.start_playing();
		assert_eq!(recorder.phase, TestPhase::Idle);

		recorder.start_recording();
		(0..100).for_each(|block| hear(&mut recorder, block));
		recorder.phase = TestPhase::Idle;
		hear(&mut recorder, 100);
		assert_eq!(recorder.recording.len(), RATE as usize);
		assert!(recorder.loudest.abs_diff(16384) < 100, "{}", recorder.loudest);

		recorder.start_playing();
		let (mut processor, mut chain) = (WebRtc::new(), Chain::default());
		let mut loudest = Vec::new();
		while recorder.phase == TestPhase::Playing {
			if recorder.played == 50 * BLOCK {
				recorder.settings.microphone_volume = 50;
			}
			let mut block = [[9.0; 2]; BLOCK];
			recorder.play(&mut block, &mut processor, &mut chain);
			loudest.push(block.iter().fold(0.0_f32, |loudest, frame| loudest.max(frame[0])));
		}
		assert_eq!(loudest.len(), 101);
		assert!((loudest[40] - 0.5).abs() < 0.05, "{}", loudest[40]);
		assert!(
			(loudest[90] - 0.125).abs() < 0.02,
			"changes count at once: {}",
			loudest[90]
		);
		assert_eq!(loudest[100], 0.0);

		// It doesn't go on forever.
		recorder.start_recording();
		recorder.recording = vec![0; Recorder::MAX_SAMPLES - 1];
		(0..3).for_each(|block| hear(&mut recorder, block));
		assert_eq!(recorder.phase, TestPhase::Idle);
	}
}
