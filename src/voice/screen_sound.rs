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
//! What other programs play, to go along with the picture of the screen.
//!
//! Recording the speakers would be easier, but then everyone in the call would hear themselves. So this records the
//! programs one by one, never this one, and mixes them. Nothing changes for the programs, and they still play what they
//! play.

use std::collections::BTreeMap;

use livekit::webrtc::audio_source::{AudioSourceOptions, native::NativeAudioSource};

use super::{
	audio::{RATE, VOICE_CHANNELS},
	processing::gain,
};

/// What the others get to hear.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
	pub which: Which,
	/// Of everything together, in percent.
	pub volume: u32,
	/// Of single programs, in percent. The others have 100.
	pub volumes: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Which {
	/// The programs with these names.
	Only(Vec<String>),
	/// All programs without these, but never the call itself.
	Except(Vec<String>),
}

impl Wanted {
	pub fn is_heard(&self, name: &str) -> bool {
		let is_named = |names: &[String]| names.iter().any(|other| other == name);
		match &self.which {
			Which::Only(names) => is_named(names),
			Which::Except(names) => !is_named(names),
		}
	}

	fn gain(&self, name: &str) -> f32 {
		gain(self.volume) * gain(self.volumes.get(name).copied().unwrap_or(100))
	}
}

/// Something for the sound of a screen. Like the one for the microphone, it doesn't wait for anything.
pub fn new_source() -> NativeAudioSource {
	NativeAudioSource::new(AudioSourceOptions::default(), RATE, VOICE_CHANNELS.into(), 0)
}

#[cfg(target_os = "linux")]
pub use linux::{Programs, ScreenSound};

#[cfg(target_os = "linux")]
mod linux {
	use std::{
		collections::{BTreeMap, BTreeSet, HashMap},
		ffi::{CStr, CString},
		io::{BufReader, Read},
		net::Shutdown,
		os::unix::net::UnixStream,
		sync::{
			Arc, Mutex,
			atomic::{AtomicBool, Ordering},
		},
		time::{Duration, Instant},
	};

	use futures_util::FutureExt;
	use livekit::webrtc::{audio_frame::AudioFrame, audio_source::native::NativeAudioSource};
	use pulseaudio::protocol::{
		self, AuthParams, AuthReply, ChannelMap, ChannelVolume, ClientInfo, ClientInfoList, Command,
		CreateRecordStreamReply, Prop, Props, ProtocolError, RecordStreamParams, SampleFormat, SampleSpec,
		SetClientNameReply, SinkInputInfo, SinkInputInfoList, SubscriptionEventType, SubscriptionMask,
		stream::{BufferAttr, StreamFlags},
	};

	use super::super::audio::{BLOCK, Mixer, RATE, VOICE_CHANNELS, Voice, to_i16};
	use super::Wanted;

	/// How long the sound server has for its first answers.
	const PATIENCE: Duration = Duration::from_secs(3);
	const COOKIE_SIZE: usize = 256;
	/// Usually the server says when a program starts to play. This is for the ones that didn't work the first time.
	const LOOK_AGAIN_AFTER: usize = 100;

	/// Numbers of the questions, which come back with the answers. Each recording has its own, starting with the last
	/// one.
	const LIST: u32 = 10;
	const DOES_NOT_MATTER: u32 = 11;
	const LIST_CLIENTS: u32 = 12;
	const FIRST_RECORDING: u32 = 100;

	/// Collects sound until it's dropped.
	pub struct ScreenSound {
		server: Arc<Server>,
		is_stopped: Arc<AtomicBool>,
		wanted: Arc<Mutex<Wanted>>,
	}

	impl ScreenSound {
		/// Send what these programs play to the source, from now on.
		pub fn start(source: NativeAudioSource, wanted: Wanted) -> Result<Self, String> {
			Self::start_with(wanted, move |samples| {
				let frame = AudioFrame {
					data: samples.into(),
					sample_rate: RATE,
					num_channels: VOICE_CHANNELS.into(),
					samples_per_channel: BLOCK as u32,
				};
				// Without a buffer this never waits.
				let _ = source.capture_frame(&frame).now_or_never();
			})
		}

		/// The function gets blocks of 10 milliseconds. Samples for left and right take turns.
		fn start_with(wanted: Wanted, mut take: impl FnMut(&[i16]) + Send + 'static) -> Result<Self, String> {
			let (server, mut reader) = Server::connect().map_err(|e| e.to_string())?;
			server.watch(&mut reader).map_err(|e| e.to_string())?;
			let server = Arc::new(server);
			let wanted = Arc::new(Mutex::new(wanted));
			let is_stopped = Arc::new(AtomicBool::new(false));
			let mixer = Arc::<Mutex<Mixer>>::default();

			let mut listener = Listener {
				server: Arc::clone(&server),
				mixer: Arc::clone(&mixer),
				wanted: Arc::clone(&wanted),
				clients: HashMap::new(),
				programs: HashMap::new(),
				last_question: FIRST_RECORDING,
			};
			let this = Self {
				server: Arc::clone(&server),
				is_stopped: Arc::clone(&is_stopped),
				wanted,
			};

			let is_over = Arc::clone(&is_stopped);
			let listen = move || {
				let result = listener.run(reader);
				if let Err(e) = result
					&& !is_over.load(Ordering::Relaxed)
				{
					tracing::warn!("The sound of the screen is gone: {e}");
				}
			};
			let mix = move || {
				let mut next = Instant::now();
				let mut block = [[0.0; 2]; BLOCK];
				let mut samples = Vec::with_capacity(2 * BLOCK);
				for count in 0_usize.. {
					if is_stopped.load(Ordering::Relaxed) {
						break;
					}
					if count % LOOK_AGAIN_AFTER == 0 {
						// If it's gone, the other thread knows.
						let _ = server.ask_who_plays();
					}
					mixer.lock().unwrap().mix(&mut block, false);
					samples.clear();
					samples.extend(block.as_flattened().iter().map(|sample| to_i16(*sample)));
					take(&samples);

					next += Duration::from_millis(10);
					std::thread::sleep(next.saturating_duration_since(Instant::now()));
					// Don't try to catch up after the computer was asleep.
					next = next.max(Instant::now() - Duration::from_millis(100));
				}
			};
			let thread = |name: &str| std::thread::Builder::new().name(name.into());
			(thread("screen-sound").spawn(listen)).map_err(|e| e.to_string())?;
			(thread("screen-mixer").spawn(mix)).map_err(|e| e.to_string())?;
			Ok(this)
		}

		/// Go on with other programs.
		pub fn change(&self, wanted: Wanted) {
			let is_new = std::mem::replace(&mut *self.wanted.lock().unwrap(), wanted.clone()) != wanted;
			if is_new {
				let _ = self.server.ask_who_plays();
			}
		}
	}

	impl Drop for ScreenSound {
		fn drop(&mut self) {
			self.is_stopped.store(true, Ordering::Relaxed);
			self.server.close();
		}
	}

	/// PulseAudio, or PipeWire, which speaks the same language.
	struct Server {
		socket: Mutex<UnixStream>,
		version: u16,
	}

	impl Server {
		fn connect() -> Result<(Self, BufReader<UnixStream>), ProtocolError> {
			let nothing = || std::io::Error::other("there is no sound server");
			let socket = UnixStream::connect(pulseaudio::socket_path_from_env().ok_or_else(nothing)?)?;
			let mut reader = BufReader::new(socket.try_clone()?);
			reader.get_ref().set_read_timeout(Some(PATIENCE))?;

			let mut server = Self {
				socket: Mutex::new(socket),
				version: protocol::MAX_VERSION,
			};
			// PipeWire doesn't care what is in it, but it has to have the right size. Not everyone has one.
			let cookie = pulseaudio::cookie_path_from_env().and_then(|path| std::fs::read(path).ok());
			let cookie = cookie.unwrap_or_else(|| vec![0; COOKIE_SIZE]);
			let auth = Command::Auth(AuthParams {
				version: protocol::MAX_VERSION,
				supports_shm: false,
				supports_memfd: false,
				cookie,
			});
			server.send(0, &auth)?;
			let (_, reply) = protocol::read_reply_message::<AuthReply>(&mut reader, server.version)?;
			server.version = server.version.min(reply.version);

			let mut about = Props::new();
			about.set(Prop::ApplicationName, c"Fluster");
			let us = CString::new(std::process::id().to_string()).unwrap_or_default();
			about.set(Prop::ApplicationProcessId, us);
			server.send(1, &Command::SetClientName(about))?;
			protocol::read_reply_message::<SetClientNameReply>(&mut reader, server.version)?;
			Ok((server, reader))
		}

		/// From now on, it says when a program starts or stops to play.
		fn watch(&self, reader: &mut BufReader<UnixStream>) -> Result<(), ProtocolError> {
			self.send(DOES_NOT_MATTER, &Command::Subscribe(SubscriptionMask::SINK_INPUT))?;
			protocol::read_ack_message(reader)?;
			reader.get_ref().set_read_timeout(None)?;
			Ok(())
		}

		/// The answers come in the same order. What is played only makes sense if it's known who plays it.
		fn ask_who_plays(&self) -> Result<(), ProtocolError> {
			self.send(LIST_CLIENTS, &Command::GetClientInfoList)?;
			self.send(LIST, &Command::GetSinkInputInfoList)
		}

		fn send(&self, question: u32, command: &Command) -> Result<(), ProtocolError> {
			let mut socket = self.socket.lock().unwrap();
			protocol::write_command_message(&mut *socket, question, command, self.version)
		}

		fn close(&self) {
			let _ = self.socket.lock().unwrap().shutdown(Shutdown::Both);
		}
	}

	struct Program {
		name: String,
		recording: Recording,
	}

	/// How far we are with recording a program.
	enum Recording {
		/// The question with this number was asked.
		Asked(u32),
		/// It comes on this channel.
		Running(u32, Voice),
	}

	/// The programs that play something right now, for the person to choose from. It's kept up to date until it's dropped.
	pub struct Programs {
		names: Arc<Mutex<Vec<String>>>,
		has_changed: Arc<AtomicBool>,
		is_stopped: Arc<AtomicBool>,
	}

	impl Programs {
		/// Whenever something changes, `wake` is called.
		pub fn watch(wake: impl Fn() + Send + 'static) -> Self {
			let this = Self {
				names: Arc::default(),
				has_changed: Arc::default(),
				is_stopped: Arc::default(),
			};
			let (names, is_stopped) = (Arc::clone(&this.names), Arc::clone(&this.is_stopped));
			let has_changed = Arc::clone(&this.has_changed);
			let look = move || -> Result<(), ProtocolError> {
				let (server, mut reader) = Server::connect()?;
				while !is_stopped.load(Ordering::Relaxed) {
					server.ask_who_plays()?;
					let (_, clients) = protocol::read_reply_message::<ClientInfoList>(&mut reader, server.version)?;
					let (_, inputs) = protocol::read_reply_message::<SinkInputInfoList>(&mut reader, server.version)?;
					let clients = by_number(clients);
					let playing: BTreeSet<String> = (inputs.iter())
						.filter_map(|input| name_of_program(input, &clients, std::process::id()))
						.collect();
					let playing = Vec::from_iter(playing);
					if *names.lock().unwrap() != playing {
						*names.lock().unwrap() = playing;
						has_changed.store(true, Ordering::Relaxed);
						wake();
					}
					std::thread::sleep(Duration::from_millis(500));
				}
				Ok(())
			};
			let look = move || {
				if let Err(e) = look() {
					tracing::warn!("Cannot find out what is playing: {e}");
				}
			};
			if let Err(e) = std::thread::Builder::new().name("programs".into()).spawn(look) {
				tracing::warn!("Cannot find out what is playing: {e}");
			}
			this
		}

		/// Sorted, and without this one.
		pub fn names(&self) -> Vec<String> {
			self.names.lock().unwrap().clone()
		}

		/// Whether there are other names than when this was last called.
		pub fn has_changed(&self) -> bool {
			self.has_changed.swap(false, Ordering::Relaxed)
		}
	}

	impl Drop for Programs {
		fn drop(&mut self) {
			self.is_stopped.store(true, Ordering::Relaxed);
		}
	}

	struct Listener {
		server: Arc<Server>,
		mixer: Arc<Mutex<Mixer>>,
		wanted: Arc<Mutex<Wanted>>,
		/// Whoever is connected to the sound server.
		clients: HashMap<u32, ClientInfo>,
		/// By the number that the server gave them. Programs that play several things have several.
		programs: HashMap<u32, Program>,
		last_question: u32,
	}

	impl Listener {
		/// Only returns when the connection is over.
		fn run(&mut self, mut reader: impl Read) -> Result<(), ProtocolError> {
			loop {
				let mut message = vec![0; protocol::DESCRIPTOR_SIZE];
				reader.read_exact(&mut message)?;
				let head = protocol::read_descriptor(&mut &message[..])?;
				message.resize(protocol::DESCRIPTOR_SIZE + head.length as usize, 0);
				reader.read_exact(&mut message[protocol::DESCRIPTOR_SIZE..])?;

				if head.channel != u32::MAX {
					self.on_sound(head.channel, &message[protocol::DESCRIPTOR_SIZE..]);
					continue;
				}
				match protocol::read_command_message(&mut &message[..], self.server.version) {
					Ok((question, command)) => self.on_command(question, command, &message)?,
					// Something that has nothing to do with us.
					Err(e) => tracing::debug!("The sound server said something odd: {e}"),
				}
			}
		}

		fn on_sound(&self, channel: u32, bytes: &[u8]) {
			for Program { name, recording } in self.programs.values() {
				if let Recording::Running(theirs, voice) = recording
					&& *theirs == channel
				{
					let samples = bytes.as_chunks().0.iter().map(|sample| i16::from_le_bytes(*sample));
					let gain = self.wanted.lock().unwrap().gain(name);
					voice.play_at(&samples.collect::<Vec<_>>(), gain);
				}
			}
		}

		fn on_command(&mut self, question: u32, command: Command, message: &[u8]) -> Result<(), ProtocolError> {
			let version = self.server.version;
			match command {
				Command::Reply if question == LIST_CLIENTS => {
					let (_, clients) = protocol::read_reply_message::<ClientInfoList>(&mut &message[..], version)?;
					self.clients = by_number(clients);
					Ok(())
				}
				Command::Reply if question == LIST => {
					let (_, inputs) = protocol::read_reply_message::<SinkInputInfoList>(&mut &message[..], version)?;
					self.on_list(&inputs)
				}
				Command::Reply if question > FIRST_RECORDING => {
					let (_, stream) =
						protocol::read_reply_message::<CreateRecordStreamReply>(&mut &message[..], version)?;
					self.on_recording(question, &stream)
				}
				// The program may be gone already.
				Command::Error(_) => {
					self.programs.retain(
						|_, program| !matches!(program.recording, Recording::Asked(asked) if asked == question),
					);
					Ok(())
				}
				Command::RecordStreamKilled(channel) => {
					self.programs.retain(
						|_, program| !matches!(program.recording, Recording::Running(theirs, _) if theirs == channel),
					);
					Ok(())
				}
				Command::SubscribeEvent(event) if event.event_type != SubscriptionEventType::Changed => {
					self.server.ask_who_plays()
				}
				_ => Ok(()),
			}
		}

		/// Record the programs that are new, and forget the ones that are gone.
		fn on_list(&mut self, inputs: &[SinkInputInfo]) -> Result<(), ProtocolError> {
			let us = std::process::id();
			let wanted = self.wanted.lock().unwrap().clone();
			let wanted: BTreeMap<u32, String> = (inputs.iter())
				.filter_map(|input| Some((input.index, name_of_program(input, &self.clients, us)?)))
				.filter(|(_, name)| wanted.is_heard(name))
				.collect();
			let gone: Vec<u32> = (self.programs.keys().copied())
				.filter(|index| !wanted.contains_key(index))
				.collect();
			for index in gone {
				if let Some(Recording::Running(channel, _)) = self.programs.remove(&index).map(|p| p.recording) {
					self.server
						.send(DOES_NOT_MATTER, &Command::DeleteRecordStream(channel))?;
				}
			}
			for (index, name) in wanted {
				if !self.programs.contains_key(&index) {
					self.last_question += 1;
					let recording = Recording::Asked(self.last_question);
					self.programs.insert(index, Program { name, recording });
					(self.server).send(self.last_question, &Command::CreateRecordStream(how_to_record(index)))?;
				}
			}
			Ok(())
		}

		fn on_recording(&mut self, question: u32, stream: &CreateRecordStreamReply) -> Result<(), ProtocolError> {
			let program = (self.programs.values_mut())
				.find(|program| matches!(program.recording, Recording::Asked(asked) if asked == question));
			// Whatever a sound server does, this must never be a microphone.
			let is_played = (stream.sink_name.as_ref()).is_none_or(|name| name.to_bytes().ends_with(b".monitor"));
			match program {
				Some(program) if is_played => {
					let voice = Voice::new(Arc::clone(&self.mixer), false);
					program.recording = Recording::Running(stream.channel, voice);
					Ok(())
				}
				_ => self
					.server
					.send(DOES_NOT_MATTER, &Command::DeleteRecordStream(stream.channel)),
			}
		}
	}

	fn by_number(clients: ClientInfoList) -> HashMap<u32, ClientInfo> {
		clients.into_iter().map(|client| (client.index, client)).collect()
	}

	/// What to call the program that plays this. There is no name for what nobody can share:
	///
	/// - The call itself.
	/// - What only passes on the sound of others. That would be there twice, and it could have the call in it.
	/// - Something from someone unknown, because that could be the call too. It's only unknown for a moment.
	fn name_of_program(input: &SinkInputInfo, clients: &HashMap<u32, ClientInfo>, us: u32) -> Option<String> {
		fn text<'a>(props: &'a Props, name: &CStr) -> Option<&'a str> {
			let value = CStr::from_bytes_until_nul(props.get_bytes(name)?).ok()?;
			value.to_str().ok().filter(|value| !value.is_empty())
		}
		// In PulseAudio, everything has a module, but the ones that pass on something have nothing else.
		let client = clients.get(&input.client_index?)?;
		if text(&input.props, c"node.link-group").is_some() {
			return None;
		}
		// With PipeWire, what is played through ALSA doesn't say which process it is. We do that too. But whoever is
		// connected always has to say it.
		let both = [&input.props, &client.props];
		let us = us.to_string();
		if both
			.iter()
			.any(|props| text(props, c"application.process.id") == Some(&us))
		{
			return None;
		}

		let find = |name| both.iter().find_map(|props| text(props, name));
		let program = find(c"application.process.binary").map(clean_name);
		let names = [
			find(c"application.name").map(clean_name).filter(|name| !is_vague(name)),
			program,
			find(c"node.name").map(clean_name),
			find(c"media.name").map(clean_name),
		];
		names.into_iter().flatten().find(|name| !name.is_empty())
	}

	/// Some say what they are made with, and not what they are.
	fn is_vague(name: &str) -> bool {
		["WEBRTC VoiceEngine", "Chromium", "libcanberra", "ringrtc"].contains(&name)
	}

	/// Names have to stay the same the next time, and they are for people: "PipeWire ALSA [.game-wrapped]" is "game".
	fn clean_name(name: &str) -> String {
		let inside = ["PipeWire ALSA [", "ALSA plug-in ["]
			.iter()
			.find_map(|start| name.strip_prefix(start));
		let name = inside.map_or(name, |name| name.trim_end_matches(']'));
		// The number of the process, like in "TeamSpeak [1234]".
		let name = match name.rsplit_once(" [") {
			Some((name, number)) if number.trim_end_matches(']').parse::<u32>().is_ok() => name,
			_ => name,
		};
		let unwrapped = name.strip_prefix('.').and_then(|name| name.split_once("-wrap"));
		unwrapped.map_or(name, |(name, _)| name).trim().to_owned()
	}

	fn how_to_record(program: u32) -> RecordStreamParams {
		let channels = VOICE_CHANNELS as u8;
		let mut about = Props::new();
		about.set(Prop::MediaName, c"Screen sharing");
		// When the program is gone, PipeWire would go on with something else: the microphone.
		about.set_bytes(c"node.dont-fallback", c"true".to_bytes_with_nul());
		RecordStreamParams {
			sample_spec: SampleSpec {
				format: SampleFormat::S16Le,
				channels,
				sample_rate: RATE,
			},
			channel_map: ChannelMap::stereo(),
			buffer_attr: BufferAttr {
				fragment_size: (BLOCK * 2 * usize::from(channels)) as u32,
				..BufferAttr::default()
			},
			flags: StreamFlags {
				no_move: true,
				adjust_latency: true,
				..StreamFlags::default()
			},
			direct_on_input_index: Some(program),
			cvolume: Some(ChannelVolume::norm(channels)),
			props: about,
			..RecordStreamParams::default()
		}
	}

	#[cfg(test)]
	mod tests {
		use super::{super::Which, *};

		fn props(all: &[(&CStr, &CStr)]) -> Props {
			let mut props = Props::new();
			for (name, value) in all {
				props.set_bytes(*name, value.to_bytes_with_nul());
			}
			props
		}

		/// The name of a program that says this about what it plays, and that about itself.
		fn name(input: &[(&CStr, &CStr)], client: &[(&CStr, &CStr)]) -> Option<String> {
			let client = ClientInfo {
				index: 3,
				props: props(client),
				..ClientInfo::default()
			};
			let input = SinkInputInfo {
				props: props(input),
				owner_module_index: Some(0),
				client_index: Some(3),
				..SinkInputInfo::default()
			};
			name_of_program(&input, &by_number(vec![client]), 12)
		}

		#[test]
		fn what_is_heard() {
			let names = || vec!["game".to_owned()];
			let wanted = |which| Wanted {
				which,
				volume: 50,
				volumes: [("game".to_owned(), 0)].into(),
			};
			let (only, except) = (wanted(Which::Only(names())), wanted(Which::Except(names())));
			assert_eq!(["game", "music"].map(|name| only.is_heard(name)), [true, false]);
			assert_eq!(["game", "music"].map(|name| except.is_heard(name)), [false, true]);
			assert_eq!(only.gain("game"), 0.0);
			assert!(only.gain("music") > 0.0 && only.gain("music") < 1.0);
		}

		const NAME: &CStr = c"application.name";
		const BINARY: &CStr = c"application.process.binary";
		const PROCESS: &CStr = c"application.process.id";

		#[test]
		fn the_call_is_never_shared() {
			assert_eq!(name(&[(NAME, c"Fluster"), (PROCESS, c"12")], &[]), None);
			// That's how PipeWire shows what goes through ALSA.
			let input = [
				(NAME, c"PipeWire ALSA [.fluster-wrapped]"),
				(c"media.name", c"ALSA Playback"),
			];
			assert_eq!(name(&input, &[(PROCESS, c"12"), (BINARY, c".fluster-wrapped")]), None);
			assert_eq!(name(&[(NAME, c"A"), (c"node.link-group", c"loopback-1")], &[]), None);

			let nobody = |client_index| SinkInputInfo {
				props: props(&[(NAME, c"A")]),
				client_index,
				..SinkInputInfo::default()
			};
			assert_eq!(name_of_program(&nobody(None), &HashMap::new(), 12), None, "a loopback");
			assert_eq!(
				name_of_program(&nobody(Some(5)), &HashMap::new(), 12),
				None,
				"it could be us"
			);
		}

		#[test]
		fn names_of_programs() {
			let is =
				|input: &[_], client: &[_], expected: &str| assert_eq!(name(input, client).as_deref(), Some(expected));
			is(&[(NAME, c"TeamSpeak [586713]"), (PROCESS, c"586713")], &[], "TeamSpeak");
			is(&[(NAME, c"Google Chrome"), (BINARY, c"chrome")], &[], "Google Chrome");
			is(
				&[(NAME, c"WEBRTC VoiceEngine"), (BINARY, c".DiscordCanary-wrapped")],
				&[],
				"DiscordCanary",
			);
			is(
				&[(c"node.name", c"pengvin-audio")],
				&[(NAME, c".pengvin-wrapped")],
				"pengvin",
			);
			is(&[(NAME, c"PipeWire ALSA [game]")], &[(PROCESS, c"5")], "game");
			is(&[(c"node.name", c"something")], &[], "something");
		}

		/// Prints how loud the left and the right side of everything else on this computer are.
		#[test]
		#[ignore = "needs a sound server, and something that plays"]
		fn everything_else() {
			let everything = Wanted {
				which: Which::Except(Vec::new()),
				volume: 100,
				volumes: BTreeMap::new(),
			};
			let loudest = Arc::new(Mutex::new(Vec::<[i16; 2]>::new()));
			let sound = ScreenSound::start_with(everything, {
				let loudest = Arc::clone(&loudest);
				move |samples| {
					let side = |side| samples.iter().skip(side).step_by(2).map(|s| s.saturating_abs()).max();
					let peaks = [0, 1].map(|i| side(i).unwrap_or_default());
					loudest.lock().unwrap().push(peaks);
				}
			});
			let sound = sound.unwrap();
			std::thread::sleep(Duration::from_secs(6));
			drop(sound);
			std::thread::sleep(Duration::from_millis(50));

			let peaks = loudest.lock().unwrap();
			assert!(peaks.len().abs_diff(600) < 20, "{}", peaks.len());
			for second in peaks.chunks(50) {
				let silent = second.iter().filter(|sides| **sides == [0, 0]).count();
				let loudest = [0, 1].map(|i| second.iter().map(|sides| sides[i]).max().unwrap_or_default());
				println!("loudest {loudest:?}, {silent} silent blocks");
			}
		}
	}
}

#[cfg(not(target_os = "linux"))]
pub struct ScreenSound;

#[cfg(not(target_os = "linux"))]
impl ScreenSound {
	pub fn start(_source: NativeAudioSource, _wanted: Wanted) -> Result<Self, String> {
		Err("this only works on Linux so far".into())
	}

	pub fn change(&self, _wanted: Wanted) {}
}

#[cfg(not(target_os = "linux"))]
pub struct Programs;

#[cfg(not(target_os = "linux"))]
impl Programs {
	pub fn watch(_wake: impl Fn() + Send + 'static) -> Self {
		Self
	}

	pub fn names(&self) -> Vec<String> {
		Vec::new()
	}

	pub fn has_changed(&self) -> bool {
		false
	}
}
