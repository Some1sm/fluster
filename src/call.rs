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
//! The call that we're in, or that we're about to join.
//!
//! It takes two connections: the gateway lets us into a voice channel and tells everyone about it, and gives us
//! the address of the voice server that has the sound and the pictures. This only decides what has to happen. The
//! results are [`Effect`]s for the interface to carry out.

use crate::{
	net::{
		Command,
		gateway::OwnVoiceState,
		types::{Id, Update, VoiceServer},
	},
	voice::{Grant, Quality, StreamId, VoiceCommand, VoiceEvent},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
	/// The gateway hasn't let us in yet.
	Joining,
	/// Waiting for the voice server.
	Connecting,
	Connected,
	Reconnecting,
}

pub struct Call {
	pub guild: Option<Id>,
	pub channel: Id,
	pub phase: Phase,
	/// How the server calls our side of it.
	pub connection: Option<String>,
	pub camera: bool,
	pub screen: bool,
	/// The connections that are talking right now.
	pub speaking: Vec<String>,
	/// Of the connection to the voice server.
	pub quality: Quality,
	/// Everything that has pictures to show.
	pub streams: Vec<StreamId>,
	/// The screens of others that we look at.
	pub watching: Vec<StreamId>,
}

pub enum Effect {
	Send(Command),
	/// Start with the voice server. The number is for its events.
	Connect(u64, Grant),
	HangUp,
	Engine(VoiceCommand),
	Problem(Problem),
}

#[derive(Debug, PartialEq)]
pub enum Problem {
	/// The gateway said no, with this code.
	Refused(String),
	/// It uses a kind of voice that Fluster doesn't have.
	Unsupported,
	/// It was connected, or almost, and now it's over.
	Ended(String),
	Camera(String),
	Screen(String),
	Other(String),
}

#[derive(Default)]
pub struct Calls {
	pub current: Option<Call>,
	/// These stay the same from one call to the next.
	is_muted: bool,
	is_deaf: bool,
	/// Counts the connections, so that nothing from an old one gets mixed up with the current one.
	session: u64,
}

impl Calls {
	/// Someone who doesn't hear anything doesn't want to be heard either.
	pub fn is_muted(&self) -> bool {
		self.is_muted || self.is_deaf
	}

	pub fn is_deaf(&self) -> bool {
		self.is_deaf
	}

	pub fn is_in(&self, channel: Id) -> bool {
		self.current.as_ref().is_some_and(|call| call.channel == channel)
	}

	/// Whether the others hear us right now.
	pub fn is_speaking(&self) -> bool {
		(self.current.as_ref()).is_some_and(|call| {
			let ours = call.connection.as_ref();
			ours.is_some_and(|connection| call.speaking.contains(connection))
		})
	}

	/// For the start. Later, there are others who have to know about it.
	pub fn start_with(&mut self, is_muted: bool, is_deaf: bool) {
		(self.is_muted, self.is_deaf) = (is_muted, is_deaf);
	}

	/// Enter a voice channel or a call. With `ring`, everyone else in the conversation is called too.
	pub fn join(&mut self, guild: Option<Id>, channel: Id, ring: bool) -> Vec<Effect> {
		if self.is_in(channel) {
			return Vec::new();
		}
		let mut effects = self.leave(&[]);
		self.current = Some(Call {
			guild,
			channel,
			phase: Phase::Joining,
			connection: None,
			camera: false,
			screen: false,
			speaking: Vec::new(),
			quality: Quality::default(),
			streams: Vec::new(),
			watching: Vec::new(),
		});
		effects.extend(self.tell_gateway());
		if ring {
			effects.push(Effect::Send(Command::Ring(channel)));
		}
		effects
	}

	/// The people in the list don't have to be called anymore.
	pub fn leave(&mut self, ringing: &[Id]) -> Vec<Effect> {
		let Some(call) = self.current.take() else {
			return Vec::new();
		};
		let mut effects = vec![
			Effect::HangUp,
			Effect::Send(Command::Voice(OwnVoiceState {
				guild_id: call.guild,
				channel_id: None,
				connection_id: call.connection,
				..OwnVoiceState::default()
			})),
		];
		if !ringing.is_empty() {
			effects.push(Effect::Send(Command::StopRinging {
				channel: call.channel,
				who: ringing.to_vec(),
			}));
		}
		effects
	}

	pub fn toggle_mute(&mut self) -> Vec<Effect> {
		(self.is_muted, self.is_deaf) = (!self.is_muted(), false);
		self.after_mute()
	}

	pub fn toggle_deaf(&mut self) -> Vec<Effect> {
		self.is_deaf = !self.is_deaf;
		self.after_mute()
	}

	fn after_mute(&self) -> Vec<Effect> {
		if self.current.is_none() {
			return Vec::new();
		}
		let mut effects = vec![
			Effect::Engine(VoiceCommand::Mute(self.is_muted())),
			Effect::Engine(VoiceCommand::Deafen(self.is_deaf)),
		];
		effects.extend(self.tell_gateway());
		effects
	}

	pub fn toggle_camera(&mut self) -> Vec<Effect> {
		let Some(call) = self.connected() else {
			return Vec::new();
		};
		call.camera = !call.camera;
		let command = VoiceCommand::Camera(call.camera);
		self.changed(command)
	}

	pub fn toggle_screen(&mut self) -> Vec<Effect> {
		let Some(call) = self.connected() else {
			return Vec::new();
		};
		call.screen = !call.screen;
		let command = VoiceCommand::Screen(call.screen);
		self.changed(command)
	}

	/// Start or stop to look at someone's screen.
	pub fn toggle_watching(&mut self, stream: StreamId) -> Vec<Effect> {
		let Some(call) = self.connected() else {
			return Vec::new();
		};
		let is_new = !call.watching.contains(&stream);
		match is_new {
			true => call.watching.push(stream.clone()),
			false => call.watching.retain(|watched| *watched != stream),
		}
		self.changed(VoiceCommand::Watch(stream, is_new))
	}

	fn connected(&mut self) -> Option<&mut Call> {
		self.current.as_mut().filter(|call| call.phase == Phase::Connected)
	}

	fn changed(&self, command: VoiceCommand) -> Vec<Effect> {
		let mut effects = vec![Effect::Engine(command)];
		effects.extend(self.tell_gateway());
		effects
	}

	fn tell_gateway(&self) -> Option<Effect> {
		let call = self.current.as_ref()?;
		let place = match call.guild {
			Some(guild) => guild.to_string(),
			None => "dm".to_owned(),
		};
		let stream_key = |stream: &StreamId| format!("{place}:{}:{}", call.channel, stream.connection);
		Some(Effect::Send(Command::Voice(OwnVoiceState {
			guild_id: call.guild,
			channel_id: Some(call.channel),
			connection_id: call.connection.clone(),
			self_mute: self.is_muted(),
			self_deaf: self.is_deaf,
			self_video: call.camera,
			self_stream: call.screen,
			viewer_stream_keys: call.watching.iter().map(stream_key).collect(),
		})))
	}

	pub fn on_update(&mut self, update: &Update) -> Vec<Effect> {
		let Some(call) = &mut self.current else {
			return Vec::new();
		};
		match update {
			// The gateway forgot about us, so ask again. Whoever was called before knows about it already.
			Update::Ready(_) => {
				let (guild, channel) = (call.guild, call.channel);
				self.current = None;
				let mut effects = vec![Effect::HangUp];
				effects.extend(self.join(guild, channel, false));
				effects
			}
			Update::VoiceServer(server) => self.on_voice_server(server),
			Update::VoiceRefused { code } => {
				let problem = Effect::Problem(Problem::Refused(code.clone()));
				match call.phase {
					Phase::Joining => {
						self.current = None;
						vec![problem]
					}
					// Something else was refused, and that can only be the camera.
					_ if call.camera => {
						call.camera = false;
						vec![problem, Effect::Engine(VoiceCommand::Camera(false))]
					}
					_ => vec![problem],
				}
			}
			Update::VoiceStatesSet(states) => {
				for state in states {
					if call.connection.as_ref() == Some(&state.connection_id) && state.channel_id.is_none() {
						self.current = None;
						return vec![Effect::HangUp];
					}
					// The gateway only accepts screens that are still there.
					if !state.self_stream || state.channel_id != Some(call.channel) {
						(call.watching).retain(|stream| stream.connection != state.connection_id);
					}
				}
				Vec::new()
			}
			Update::ChannelDelete(channel) if channel.id == call.channel => {
				self.current = None;
				vec![Effect::HangUp]
			}
			Update::GuildDelete { id, unavailable: false } if Some(*id) == call.guild => {
				self.current = None;
				vec![Effect::HangUp]
			}
			_ => Vec::new(),
		}
	}

	fn on_voice_server(&mut self, server: &VoiceServer) -> Vec<Effect> {
		let Some(call) = &mut self.current else {
			return Vec::new();
		};
		// Moderators can move us to another channel.
		let is_ours = match &call.connection {
			Some(connection) => *connection == server.connection_id,
			None => call.channel == server.channel_id,
		};
		if !is_ours {
			return Vec::new();
		}
		if server.p2p || server.fluxer_voice {
			call.connection = Some(server.connection_id.clone());
			let mut effects = self.leave(&[]);
			effects.push(Effect::Problem(Problem::Unsupported));
			return effects;
		}

		// The pictures belong to the old connection.
		let had_pictures = call.camera || call.screen || !call.watching.is_empty();
		call.connection = Some(server.connection_id.clone());
		call.channel = server.channel_id;
		call.camera = false;
		call.screen = false;
		call.watching.clear();
		call.streams.clear();
		call.speaking.clear();

		let mut effects = vec![Effect::HangUp];
		if server.endpoint.is_empty() {
			// The voice server is gone, and there will be another one.
			call.phase = Phase::Reconnecting;
		} else {
			call.phase = Phase::Connecting;
			self.session += 1;
			effects.push(Effect::Connect(
				self.session,
				Grant {
					url: server.endpoint.clone(),
					token: server.token.clone(),
					key: server.e2ee_key.clone(),
					connection: server.connection_id.clone(),
				},
			));
		}
		if had_pictures {
			effects.extend(self.tell_gateway());
		}
		effects
	}

	pub fn on_voice(&mut self, session: u64, event: VoiceEvent) -> Vec<Effect> {
		let Some(call) = self.current.as_mut().filter(|_| session == self.session) else {
			return Vec::new();
		};
		match event {
			VoiceEvent::Connected => call.phase = Phase::Connected,
			VoiceEvent::Reconnecting => call.phase = Phase::Reconnecting,
			VoiceEvent::Speaking(speaking) => call.speaking = speaking,
			VoiceEvent::Streams(streams) => call.streams = streams,
			VoiceEvent::Quality(quality) => call.quality = quality,
			VoiceEvent::Problem(problem) => return vec![Effect::Problem(Problem::Other(problem))],
			VoiceEvent::Ended(reason) => {
				let mut effects = self.leave(&[]);
				effects.push(Effect::Problem(Problem::Ended(reason)));
				return effects;
			}
			VoiceEvent::CaptureStopped { is_screen, error } => {
				match is_screen {
					true => call.screen = false,
					false => call.camera = false,
				}
				let problem = error.map(|error| match is_screen {
					true => Problem::Screen(error),
					false => Problem::Camera(error),
				});
				let mut effects: Vec<Effect> = self.tell_gateway().into_iter().collect();
				effects.extend(problem.map(Effect::Problem));
				return effects;
			}
		}
		Vec::new()
	}
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;
	use crate::net::types::parse_dispatch;

	/// What happened, short enough to compare.
	fn summary(effects: Vec<Effect>) -> Vec<String> {
		(effects.into_iter())
			.map(|effect| match effect {
				Effect::Send(Command::Voice(state)) => {
					let flags = [
						(state.self_mute, "mute"),
						(state.self_deaf, "deaf"),
						(state.self_video, "camera"),
						(state.self_stream, "screen"),
					];
					let flags = flags.iter().filter(|(is_on, _)| *is_on).map(|(_, name)| *name);
					let mut parts = vec![
						"voice".to_owned(),
						state.channel_id.map_or("none".into(), |id| id.to_string()),
						state.connection_id.unwrap_or("new".into()),
					];
					parts.extend(flags.map(str::to_owned));
					parts.extend(state.viewer_stream_keys);
					parts.join(" ")
				}
				Effect::Send(Command::Ring(channel)) => format!("ring {channel}"),
				Effect::Send(Command::StopRinging { channel, who }) => format!("stop ringing {channel} {who:?}"),
				Effect::Send(other) => format!("{other:?}"),
				Effect::Connect(session, grant) => format!("connect {session} {}", grant.url),
				Effect::HangUp => "hang up".into(),
				Effect::Engine(command) => format!("{command:?}"),
				Effect::Problem(problem) => format!("{problem:?}"),
			})
			.collect()
	}

	fn server(channel: u64, connection: &str, endpoint: &str) -> Update {
		let update = json!({
			"token": "t", "endpoint": endpoint, "connection_id": connection, "channel_id": channel.to_string(),
			"guild_id": null,
		});
		parse_dispatch("VOICE_SERVER_UPDATE", update).unwrap().unwrap()
	}

	fn state(channel: Option<u64>, connection: &str, is_streaming: bool) -> Update {
		let update = json!({
			"channel_id": channel.map(|id| id.to_string()), "user_id": "9", "connection_id": connection,
			"self_stream": is_streaming,
		});
		parse_dispatch("VOICE_STATE_UPDATE", update).unwrap().unwrap()
	}

	#[test]
	fn a_call() {
		let mut calls = Calls::default();
		assert_eq!(summary(calls.join(None, Id(1), true)), ["voice 1 new", "ring 1"]);
		assert!(calls.join(None, Id(1), true).is_empty(), "we're already there");
		assert!(
			calls.on_update(&server(2, "x", "wss://x")).is_empty(),
			"that's another call"
		);

		assert_eq!(
			summary(calls.on_update(&server(1, "me", "wss://a"))),
			["hang up", "connect 1 wss://a"]
		);
		assert!(calls.toggle_camera().is_empty(), "too early");
		calls.on_voice(1, VoiceEvent::Connected);
		assert_eq!(calls.current.as_ref().unwrap().phase, Phase::Connected);

		assert_eq!(summary(calls.toggle_camera()), ["Camera(true)", "voice 1 me camera"]);
		assert_eq!(
			summary(calls.toggle_screen()),
			["Screen(true)", "voice 1 me camera screen"]
		);
		let stopped = VoiceEvent::CaptureStopped {
			is_screen: true,
			error: None,
		};
		assert_eq!(summary(calls.on_voice(1, stopped)), ["voice 1 me camera"]);

		// The gateway doesn't let us use the camera.
		let refused = Update::VoiceRefused { code: "FULL".into() };
		assert_eq!(
			summary(calls.on_update(&refused)),
			["Refused(\"FULL\")", "Camera(false)"]
		);

		assert_eq!(
			summary(calls.leave(&[Id(5)])),
			["hang up", "voice none me", "stop ringing 1 [5]"]
		);
		assert!(calls.leave(&[]).is_empty());
		assert!(calls.on_voice(1, VoiceEvent::Ended("late".into())).is_empty());
	}

	#[test]
	fn muting() {
		let mut calls = Calls::default();
		assert!(calls.toggle_deaf().is_empty());
		assert!(calls.is_muted() && calls.is_deaf());
		assert_eq!(summary(calls.join(None, Id(1), false)), ["voice 1 new mute deaf"]);
		// Unmuting means to take part again.
		assert_eq!(
			summary(calls.toggle_mute()),
			["Mute(false)", "Deafen(false)", "voice 1 new"]
		);
		calls.toggle_mute();
		calls.toggle_deaf();
		calls.toggle_deaf();
		assert!(calls.is_muted() && !calls.is_deaf(), "the microphone stays off");
	}

	#[test]
	fn watching() {
		let mut calls = Calls::default();
		calls.join(None, Id(1), false);
		calls.on_update(&server(1, "me", "wss://a"));
		calls.on_voice(1, VoiceEvent::Connected);

		let screen = StreamId {
			connection: "them".into(),
			is_screen: true,
		};
		assert_eq!(
			summary(calls.toggle_watching(screen.clone()))[1],
			"voice 1 me dm:1:them"
		);
		calls.on_update(&state(Some(1), "them", true));
		assert_eq!(calls.current.as_ref().unwrap().watching, [screen]);
		// Now it's gone, and the gateway wouldn't accept it anymore.
		calls.on_update(&state(Some(1), "them", false));
		assert_eq!(summary(calls.toggle_mute())[2], "voice 1 me mute");
	}

	#[test]
	fn interruptions() {
		let mut calls = Calls::default();
		calls.join(None, Id(1), false);
		calls.on_update(&server(1, "me", "wss://a"));
		calls.on_voice(1, VoiceEvent::Connected);

		// Another voice server.
		assert_eq!(summary(calls.on_update(&server(1, "me", ""))), ["hang up"]);
		assert_eq!(calls.current.as_ref().unwrap().phase, Phase::Reconnecting);
		assert_eq!(
			summary(calls.on_update(&server(1, "me", "wss://b"))),
			["hang up", "connect 2 wss://b"]
		);
		assert!(calls.on_voice(1, VoiceEvent::Ended("old".into())).is_empty());

		// Moved by a moderator, then a new session, then kicked out.
		calls.on_update(&server(2, "me", "wss://b"));
		assert!(calls.is_in(Id(2)));
		let ready = json!({"session_id": "s", "user": {"id": "9"}});
		let ready = parse_dispatch("READY", ready).unwrap().unwrap();
		assert_eq!(summary(calls.on_update(&ready)), ["hang up", "voice 2 new"]);
		calls.on_update(&server(2, "me2", "wss://b"));
		assert!(
			calls.on_update(&state(None, "me", false)).is_empty(),
			"that was the old one"
		);
		assert_eq!(summary(calls.on_update(&state(None, "me2", false))), ["hang up"]);
		assert!(calls.current.is_none());

		// Not allowed in.
		calls.join(None, Id(1), false);
		let refused = Update::VoiceRefused { code: "FULL".into() };
		assert_eq!(summary(calls.on_update(&refused)), ["Refused(\"FULL\")"]);
		assert!(calls.current.is_none());
	}
}
