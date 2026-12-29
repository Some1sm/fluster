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
//! Recording the speakers would be easier, but then everyone in the call would hear themselves. So this records every
//! program on its own, except for this one, and mixes them. Nothing changes for the programs, and they still play what
//! they play.

use livekit::webrtc::audio_source::{AudioSourceOptions, native::NativeAudioSource};

use super::audio::{RATE, VOICE_CHANNELS};

/// Something for the sound of a screen. Like the one for the microphone, it doesn't wait for anything.
pub fn new_source() -> NativeAudioSource {
	NativeAudioSource::new(AudioSourceOptions::default(), RATE, VOICE_CHANNELS.into(), 0)
}

#[cfg(target_os = "linux")]
pub use linux::ScreenSound;

#[cfg(target_os = "linux")]
mod linux {
	use std::{
		collections::HashMap,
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
		self, AuthParams, AuthReply, ChannelMap, ChannelVolume, Command, CreateRecordStreamReply, Prop, Props,
		ProtocolError, RecordStreamParams, SampleFormat, SampleSpec, SetClientNameReply, SinkInputInfo,
		SinkInputInfoList, SubscriptionEventType, SubscriptionMask,
		stream::{BufferAttr, StreamFlags},
	};

	use super::super::audio::{BLOCK, Mixer, RATE, VOICE_CHANNELS, Voice, to_i16};

	/// How long the sound server has for its first answers.
	const PATIENCE: Duration = Duration::from_secs(3);
	const COOKIE_SIZE: usize = 256;
	/// Usually the server says when a program starts to play. This is for the ones that didn't work the first time.
	const LOOK_AGAIN_AFTER: usize = 100;

	/// Numbers of the questions, which come back with the answers. Each recording has its own, starting with the last
	/// one.
	const LIST: u32 = 10;
	const DOES_NOT_MATTER: u32 = 11;
	const FIRST_RECORDING: u32 = 100;

	/// Collects sound until it's dropped.
	pub struct ScreenSound {
		server: Arc<Server>,
		is_stopped: Arc<AtomicBool>,
	}

	impl ScreenSound {
		/// Send what the computer plays to the source, from now on.
		pub fn start(source: NativeAudioSource) -> Result<Self, String> {
			Self::start_with(move |samples| {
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
		fn start_with(mut take: impl FnMut(&[i16]) + Send + 'static) -> Result<Self, String> {
			let (server, reader) = Server::connect().map_err(|e| e.to_string())?;
			let server = Arc::new(server);
			let is_stopped = Arc::new(AtomicBool::new(false));
			let mixer = Arc::<Mutex<Mixer>>::default();

			let mut listener = Listener {
				server: Arc::clone(&server),
				mixer: Arc::clone(&mixer),
				programs: HashMap::new(),
				last_question: FIRST_RECORDING,
			};
			let this = Self {
				server: Arc::clone(&server),
				is_stopped: Arc::clone(&is_stopped),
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
						let _ = server.send(LIST, &Command::GetSinkInputInfoList);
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
			server.send(DOES_NOT_MATTER, &Command::Subscribe(SubscriptionMask::SINK_INPUT))?;
			protocol::read_ack_message(&mut reader)?;

			reader.get_ref().set_read_timeout(None)?;
			Ok((server, reader))
		}

		fn send(&self, question: u32, command: &Command) -> Result<(), ProtocolError> {
			let mut socket = self.socket.lock().unwrap();
			protocol::write_command_message(&mut *socket, question, command, self.version)
		}

		fn close(&self) {
			let _ = self.socket.lock().unwrap().shutdown(Shutdown::Both);
		}
	}

	/// How far we are with recording a program.
	enum Recording {
		/// The question with this number was asked.
		Asked(u32),
		/// It comes on this channel.
		Running(u32, Voice),
	}

	struct Listener {
		server: Arc<Server>,
		mixer: Arc<Mutex<Mixer>>,
		/// By the number that the server gave them. Programs that play several things have several.
		programs: HashMap<u32, Recording>,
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
			let voice = self.programs.values().find_map(|program| match program {
				Recording::Running(theirs, voice) if *theirs == channel => Some(voice),
				_ => None,
			});
			if let Some(voice) = voice {
				let samples = bytes.as_chunks().0.iter().map(|sample| i16::from_le_bytes(*sample));
				voice.play(&samples.collect::<Vec<_>>());
			}
		}

		fn on_command(&mut self, question: u32, command: Command, message: &[u8]) -> Result<(), ProtocolError> {
			let version = self.server.version;
			match command {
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
					self.programs
						.retain(|_, program| !matches!(program, Recording::Asked(asked) if *asked == question));
					Ok(())
				}
				Command::RecordStreamKilled(channel) => {
					self.programs
						.retain(|_, program| !matches!(program, Recording::Running(theirs, _) if *theirs == channel));
					Ok(())
				}
				Command::SubscribeEvent(event) if event.event_type != SubscriptionEventType::Changed => {
					self.server.send(LIST, &Command::GetSinkInputInfoList)
				}
				_ => Ok(()),
			}
		}

		/// Record the programs that are new, and forget the ones that are gone.
		fn on_list(&mut self, inputs: &[SinkInputInfo]) -> Result<(), ProtocolError> {
			let us = std::process::id();
			let wanted: Vec<u32> = (inputs.iter().filter(|input| is_wanted(input, us)))
				.map(|input| input.index)
				.collect();
			let gone: Vec<u32> = (self.programs.keys().copied())
				.filter(|index| !wanted.contains(index))
				.collect();
			for index in gone {
				if let Some(Recording::Running(channel, _)) = self.programs.remove(&index) {
					self.server
						.send(DOES_NOT_MATTER, &Command::DeleteRecordStream(channel))?;
				}
			}
			for index in wanted {
				if !self.programs.contains_key(&index) {
					self.last_question += 1;
					self.programs.insert(index, Recording::Asked(self.last_question));
					(self.server).send(self.last_question, &Command::CreateRecordStream(how_to_record(index)))?;
				}
			}
			Ok(())
		}

		fn on_recording(&mut self, question: u32, stream: &CreateRecordStreamReply) -> Result<(), ProtocolError> {
			let program = (self.programs.values_mut())
				.find(|program| matches!(program, Recording::Asked(asked) if *asked == question));
			// Whatever a sound server does, this must never be a microphone.
			let is_played = (stream.sink_name.as_ref()).is_none_or(|name| name.to_bytes().ends_with(b".monitor"));
			match program {
				Some(program) if is_played => {
					let voice = Voice::new(Arc::clone(&self.mixer), false);
					*program = Recording::Running(stream.channel, voice);
					Ok(())
				}
				_ => self
					.server
					.send(DOES_NOT_MATTER, &Command::DeleteRecordStream(stream.channel)),
			}
		}
	}

	/// Everything but the call itself, and but what only passes on the sound of others: that would be there twice, and
	/// it could have the call in it.
	fn is_wanted(input: &SinkInputInfo, us: u32) -> bool {
		let text = |name: &CStr| {
			let value = CStr::from_bytes_until_nul(input.props.get_bytes(name)?).ok()?;
			value.to_str().ok()
		};
		let is_ours = text(c"application.process.id").is_some_and(|id| id == us.to_string());
		// In PulseAudio, everything has a module, but these have nothing else.
		let is_module = input.owner_module_index.is_some() && input.client_index.is_none();
		let is_passed_on = is_module || text(c"node.link-group").is_some();
		!is_ours && !is_passed_on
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
		use super::*;

		#[test]
		fn who_is_recorded() {
			let program = |props: &[(&CStr, &CStr)], client| {
				let mut about = Props::new();
				for (name, value) in props {
					about.set_bytes(*name, value.to_bytes_with_nul());
				}
				SinkInputInfo {
					props: about,
					owner_module_index: Some(0),
					client_index: client,
					..SinkInputInfo::default()
				}
			};
			let player = [(c"application.process.id", c"12")];
			assert!(is_wanted(&program(&player, Some(3)), 1));
			assert!(is_wanted(&program(&[], Some(3)), 1), "not all of them say who they are");
			assert!(!is_wanted(&program(&player, Some(3)), 12), "that's the call");
			assert!(!is_wanted(&program(&[], None), 1), "a loopback");
			assert!(!is_wanted(&program(&[(c"node.link-group", c"loopback-1")], Some(3)), 1));
		}

		/// Prints how loud the left and the right side of everything else on this computer are.
		#[test]
		#[ignore = "needs a sound server, and something that plays"]
		fn everything_else() {
			let loudest = Arc::new(Mutex::new(Vec::<[i16; 2]>::new()));
			let sound = ScreenSound::start_with({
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
	pub fn start(_source: NativeAudioSource) -> Result<Self, String> {
		Err("this only works on Linux so far".into())
	}
}
