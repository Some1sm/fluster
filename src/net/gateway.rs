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

//! The gateway: a WebSocket where the server tells us about everything that happens.

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
	net::TcpStream,
	sync::mpsc::UnboundedReceiver,
	time::{Instant, sleep, sleep_until, timeout},
};
use tokio_tungstenite::{
	MaybeTlsStream, WebSocketStream, connect_async,
	tungstenite::{self, Message as WsMessage, client::IntoClientRequest, http::HeaderValue},
};

use super::{
	Event, Events,
	api::{Api, USER_AGENT},
	types::{IGNORED_EVENTS, Id, Update, parse_dispatch},
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

mod op {
	pub const DISPATCH: u64 = 0;
	pub const HEARTBEAT: u64 = 1;
	pub const IDENTIFY: u64 = 2;
	pub const VOICE_STATE_UPDATE: u64 = 4;
	pub const RESUME: u64 = 6;
	pub const RECONNECT: u64 = 7;
	pub const REQUEST_GUILD_MEMBERS: u64 = 8;
	pub const INVALID_SESSION: u64 = 9;
	pub const HELLO: u64 = 10;
	pub const HEARTBEAT_ACK: u64 = 11;
	pub const ERROR: u64 = 12;
	pub const LAZY_REQUEST: u64 = 14;
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// The heartbeats that the server wants are too far apart to say how good the connection is right now.
const PING_INTERVAL: Duration = Duration::from_secs(10);
/// The server doesn't tell us about threads without this.
const UNDERSTANDS_THREADS: u32 = 1 << 2;

/// Measures how long it takes until the server answers.
struct Ping {
	sent: Option<Instant>,
	events: Events,
}

impl Ping {
	fn answered(&mut self) {
		if let Some(sent) = self.sent.take() {
			self.events.send(Event::Ping(sent.elapsed()));
		}
	}
}

#[derive(Debug, Deserialize)]
struct Payload {
	op: u64,
	#[serde(default)]
	d: Value,
	#[serde(default)]
	s: Option<u64>,
	#[serde(default)]
	t: Option<String>,
}

/// Something to tell the gateway.
#[derive(Debug, Clone)]
pub enum GatewayCommand {
	/// Get everything that happens in this guild. Large guilds only send the essentials otherwise.
	Subscribe(Id),
	RequestMembers {
		guild: Id,
		users: Vec<Id>,
	},
	/// Keep us up to date about these places of the member list of a channel. Only one list at a time.
	WatchMembers {
		guild: Id,
		channel: Id,
		ranges: Vec<(u32, u32)>,
	},
	Voice(OwnVoiceState),
}

/// What the others should know about our side of a call.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OwnVoiceState {
	pub guild_id: Option<Id>,
	/// `None` to leave.
	pub channel_id: Option<Id>,
	/// The server gives us one when we join.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub connection_id: Option<String>,
	pub self_mute: bool,
	pub self_deaf: bool,
	pub self_video: bool,
	pub self_stream: bool,
	/// The screens that we're watching.
	pub viewer_stream_keys: Vec<String>,
}

impl GatewayCommand {
	fn into_payload(self) -> Value {
		match self {
			Self::Subscribe(guild) => json!({
				"op": op::LAZY_REQUEST,
				"d": {"subscriptions": {guild.to_string(): {"active": true, "typing": true, "threads": true}}},
			}),
			Self::RequestMembers { guild, users } => json!({
				"op": op::REQUEST_GUILD_MEMBERS,
				"d": {"guild_id": guild, "user_ids": users},
			}),
			Self::WatchMembers { guild, channel, ranges } => json!({
				"op": op::LAZY_REQUEST,
				"d": {"subscriptions": {guild.to_string(): {
					"active": true, "typing": true, "threads": true, "member_list_channels": {channel.to_string(): ranges},
				}}},
			}),
			Self::Voice(state) => json!({"op": op::VOICE_STATE_UPDATE, "d": state}),
		}
	}
}

/// What it takes to pick up a session where it was left.
struct Resume {
	session_id: String,
	seq: u64,
}

enum Disconnect {
	/// Try again. The session is kept if there is one.
	Lost(String),
	/// The token is no good anymore.
	SignedOut,
	/// Trying again won't help.
	Fatal(String),
	/// The rest of the app doesn't want a gateway anymore.
	Closed,
}

impl From<tungstenite::Error> for Disconnect {
	fn from(e: tungstenite::Error) -> Self {
		Self::Lost(e.to_string())
	}
}

/// Stay connected until the token stops working or `commands` is closed.
pub async fn run(api: Arc<Api>, mut commands: UnboundedReceiver<GatewayCommand>, events: Events) {
	let mut resume: Option<Resume> = None;
	let mut failures = 0;

	loop {
		let mut was_connected = false;
		let result = connect(&api, &mut commands, &events, &mut resume, &mut was_connected).await;
		if was_connected {
			failures = 0;
		}

		match result {
			Disconnect::Closed => return,
			Disconnect::SignedOut => {
				events.send(Event::SessionExpired);
				return;
			}
			Disconnect::Fatal(reason) => {
				tracing::error!("Gateway: {reason}");
				events.send(Event::Disconnected {
					reason,
					retrying: false,
				});
				return;
			}
			Disconnect::Lost(reason) => {
				tracing::warn!("Gateway connection lost: {reason}");
				events.send(Event::Disconnected { reason, retrying: true });
			}
		}

		sleep(backoff(failures)).await;
		failures += 1;
		if commands.is_closed() {
			return;
		}
	}
}

fn backoff(failures: u32) -> Duration {
	let base = Duration::from_secs(1 << failures.min(5)).min(MAX_BACKOFF);
	// Up to half as much on top, so that everyone doesn't come back at once after a server restart.
	base + base.mul_f64(jitter() / 2.0)
}

/// A random-enough number from 0 to 1.
fn jitter() -> f64 {
	use std::hash::{BuildHasher, RandomState};
	RandomState::new().hash_one(()) as f64 / u64::MAX as f64
}

async fn connect(
	api: &Api,
	commands: &mut UnboundedReceiver<GatewayCommand>,
	events: &Events,
	resume: &mut Option<Resume>,
	was_connected: &mut bool,
) -> Disconnect {
	match drive(api, commands, events, resume, was_connected).await {
		Ok(disconnect) | Err(disconnect) => disconnect,
	}
}

/// Connect, and read how often the server wants to hear from us.
async fn open(api: &Api, resume: &mut Option<Resume>) -> Result<(Socket, Duration), Disconnect> {
	let url = format!("{}?v=1&encoding=json", api.discovery.endpoints.gateway);
	let mut request = url.into_client_request()?;
	(request.headers_mut()).insert("User-Agent", HeaderValue::from_static(USER_AGENT));

	let timed_out = |_| Disconnect::Lost("the server took too long to answer".into());
	let (mut socket, _) = timeout(CONNECT_TIMEOUT, connect_async(request))
		.await
		.map_err(timed_out)??;

	let hello = timeout(CONNECT_TIMEOUT, receive(&mut socket, resume, None))
		.await
		.map_err(timed_out)??;
	match (hello.op, hello.d["heartbeat_interval"].as_u64()) {
		(op::HELLO, Some(ms)) if ms > 0 => Ok((socket, Duration::from_millis(ms))),
		_ => Err(Disconnect::Lost("the server didn't say hello".into())),
	}
}

async fn drive(
	api: &Api,
	commands: &mut UnboundedReceiver<GatewayCommand>,
	events: &Events,
	resume: &mut Option<Resume>,
	was_connected: &mut bool,
) -> Result<Disconnect, Disconnect> {
	let (mut socket, heartbeat_interval) = open(api, resume).await?;

	greet(&mut socket, api, resume.as_ref()).await?;

	let mut next_heartbeat = Instant::now() + heartbeat_interval.mul_f64(jitter());
	let mut acknowledged = true;
	let mut next_ping = Instant::now();
	let mut ping = Ping {
		sent: None,
		events: events.clone(),
	};
	// The server closes the connection if it gets other commands before it knows who we are.
	let mut is_ready = false;

	loop {
		tokio::select! {
			payload = receive(&mut socket, resume, Some(&mut ping)) => {
				let payload = payload?;
				match payload.op {
					op::DISPATCH => {
						let event = payload.t.unwrap_or_default();
						if event == "RESUMED" {
							is_ready = true;
							*was_connected = true;
							events.send(Event::Resumed);
						}

						match parse_dispatch(&event, payload.d) {
							Ok(Some(update)) => {
								if let Update::Ready(ready) = &update {
									is_ready = true;
									*was_connected = true;
									*resume = Some(Resume {
										session_id: ready.session_id.clone(),
										seq: payload.s.unwrap_or(1),
									});
								}
								events.send(Event::Update(update));
							}
							Ok(None) => {}
							Err(e) if event == "READY" => {
								return Err(Disconnect::Fatal(format!("Fluster can't read this server's data ({e})")));
							}
							Err(e) => tracing::warn!("Could not read a {event}: {e}"),
						}

						// After it's handled: a resume must not skip what we didn't get to.
						if let (Some(resume), Some(seq)) = (resume.as_mut(), payload.s) {
							resume.seq = seq;
						}
					}
					op::HEARTBEAT => heartbeat(&mut socket, resume.as_ref()).await?,
					op::HEARTBEAT_ACK => acknowledged = true,
					op::ERROR => {
						tracing::warn!("The gateway refused something: {}", payload.d);
						let code = payload.d["code"].as_str().unwrap_or_default().to_owned();
						events.send(Event::Update(Update::VoiceRefused { code }));
					}
					op::RECONNECT => return Err(Disconnect::Lost("the server asked to reconnect".into())),
					op::INVALID_SESSION => {
						*resume = None;
						is_ready = false;
						sleep(Duration::from_secs_f64(1.0 + 4.0 * jitter())).await;
						greet(&mut socket, api, None).await?;
					}
					_ => {}
				}
			}

			_ = sleep_until(next_heartbeat) => {
				if !acknowledged {
					return Err(Disconnect::Lost("the server stopped answering".into()));
				}
				heartbeat(&mut socket, resume.as_ref()).await?;
				acknowledged = false;
				next_heartbeat = Instant::now() + heartbeat_interval;
			}

			_ = sleep_until(next_ping) => {
				next_ping = Instant::now() + PING_INTERVAL;
				// The answer to an old one would look like a very fast answer to a new one.
				if ping.sent.is_none() {
					ping.sent = Some(Instant::now());
					socket.send(WsMessage::Ping(Default::default())).await?;
				}
			}

			command = commands.recv(), if is_ready => {
				let Some(command) = command else {
					let _ = socket.close(None).await;
					return Ok(Disconnect::Closed);
				};
				send(&mut socket, command.into_payload()).await?;
			}
		}
	}
}

/// Identify, or resume the session that was interrupted.
async fn greet(socket: &mut Socket, api: &Api, resume: Option<&Resume>) -> Result<(), Disconnect> {
	let payload = match resume {
		Some(Resume { session_id, seq }) => json!({
			"op": op::RESUME,
			"d": {"token": api.token(), "session_id": session_id, "seq": seq},
		}),
		None => json!({
			"op": op::IDENTIFY,
			"d": {
				"token": api.token(),
				"properties": {
					"os": std::env::consts::OS, "browser": "Fluster", "device": "Fluster",
					// Without this, encrypted calls don't let us in.
					"e2ee_capable": true,
				},
				"ignored_events": IGNORED_EVENTS,
				"flags": UNDERSTANDS_THREADS,
			},
		}),
	};
	send(socket, payload).await
}

async fn heartbeat(socket: &mut Socket, resume: Option<&Resume>) -> Result<(), Disconnect> {
	send(socket, json!({"op": op::HEARTBEAT, "d": resume.map(|r| r.seq)})).await
}

async fn send(socket: &mut Socket, payload: Value) -> Result<(), Disconnect> {
	Ok(socket.send(WsMessage::text(payload.to_string())).await?)
}

async fn receive(
	socket: &mut Socket,
	resume: &mut Option<Resume>,
	mut ping: Option<&mut Ping>,
) -> Result<Payload, Disconnect> {
	loop {
		match socket.next().await {
			None => return Err(Disconnect::Lost("the connection was closed".into())),
			Some(message) => match message? {
				WsMessage::Text(text) => {
					return serde_json::from_str(&text).map_err(|e| Disconnect::Lost(format!("unreadable data: {e}")));
				}
				WsMessage::Close(frame) => {
					let (code, reason) = frame.map_or((1005, String::new()), |f| (f.code.into(), f.reason.to_string()));
					return Err(on_close(code, reason, resume));
				}
				WsMessage::Pong(_) => {
					if let Some(ping) = &mut ping {
						ping.answered();
					}
				}
				_ => {}
			},
		}
	}
}

fn on_close(code: u16, reason: String, resume: &mut Option<Resume>) -> Disconnect {
	match code {
		4004 => Disconnect::SignedOut,
		4012 => Disconnect::Fatal("this server is too new or too old for Fluster".into()),
		_ => {
			// Bad sequence, or the session is gone: it can only start over.
			if matches!(code, 4007 | 4009) {
				*resume = None;
			}
			Disconnect::Lost(format!("closed by the server: {code} {reason}"))
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Encrypted connections, up to the point where one would sign in. To run it:
	/// `FLUSTER_TEST_TLS_SERVER=https://fluxer.example cargo test -- --ignored encrypted`
	#[tokio::test]
	#[ignore = "needs a server"]
	async fn encrypted_greeting() {
		let Ok(server) = std::env::var("FLUSTER_TEST_TLS_SERVER") else {
			return;
		};
		let http = Api::new_http_client().unwrap();
		let api = Api::discover(http, &server).await.unwrap();
		assert!(api.discovery.endpoints.gateway.starts_with("wss://"));
		assert!(open(&api, &mut None).await.is_ok());
	}

	#[test]
	fn backoff_grows_and_stops_growing() {
		for (failures, seconds) in [(0, 1), (1, 2), (3, 8), (5, 30), (4_000_000, 30)] {
			let base = Duration::from_secs(seconds);
			let wait = backoff(failures);
			assert!(wait >= base && wait <= base.mul_f64(1.5), "{failures}: {wait:?}");
		}
	}

	#[test]
	fn closing_codes() {
		let session = || {
			Some(Resume {
				session_id: "a".into(),
				seq: 4,
			})
		};

		let mut resume = session();
		assert!(matches!(
			on_close(4004, String::new(), &mut resume),
			Disconnect::SignedOut
		));
		assert!(matches!(
			on_close(4000, String::new(), &mut resume),
			Disconnect::Lost(_)
		));
		assert!(resume.is_some());
		assert!(matches!(
			on_close(4009, String::new(), &mut resume),
			Disconnect::Lost(_)
		));
		assert!(resume.is_none());
	}
}
