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
//! What Fluster asks from the desktop: notifications, the dialog that picks files, and a key that works everywhere.
//!
//! Only Linux desktops are supported so far. On others there is none of it.

use tokio::sync::mpsc::UnboundedReceiver;

use super::{Events, types::Id};
use crate::voice::TalkKey;

/// What someone did with a notification.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NotificationAction {
	Open,
	AnswerCall,
	DeclineCall,
}

#[derive(Debug)]
pub struct Notification {
	/// Each channel has at most one notification, and a new one replaces the old one.
	pub channel: Id,
	pub title: String,
	pub body: String,
	pub is_call: bool,
	pub has_sound: bool,
}

/// The key for push to talk, as far as the desktop is concerned.
#[derive(Debug, Clone, PartialEq)]
pub enum TalkShortcut {
	/// The desktop may be asking the person.
	Waiting,
	/// It works, and this is what the desktop calls the key. There may be none.
	Ready(String),
	Failed(String),
}

/// What it takes to listen for that key.
#[derive(Debug)]
pub struct ListenForKey {
	pub key: TalkKey,
	/// The key that we would like, in the words of the XDG shortcuts specification.
	pub wish: Option<String>,
}

#[cfg(target_os = "linux")]
pub use linux::{Desktop, listen_for_key, pick_files};

#[cfg(target_os = "linux")]
mod linux {
	use std::{
		collections::HashMap,
		path::PathBuf,
		sync::{
			Arc, Mutex,
			atomic::{AtomicU32, Ordering},
		},
	};

	use futures_util::StreamExt;
	use tokio::sync::OnceCell;
	use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

	use super::*;
	use crate::{net::Event, voice::KeySource};

	#[zbus::proxy(
		interface = "org.freedesktop.Notifications",
		default_service = "org.freedesktop.Notifications",
		default_path = "/org/freedesktop/Notifications"
	)]
	trait Notifications {
		fn get_capabilities(&self) -> zbus::Result<Vec<String>>;
		fn notify(
			&self,
			app_name: &str,
			replaces_id: u32,
			app_icon: &str,
			summary: &str,
			body: &str,
			actions: &[&str],
			hints: HashMap<&str, Value<'_>>,
			expire_timeout: i32,
		) -> zbus::Result<u32>;
		fn close_notification(&self, id: u32) -> zbus::Result<()>;
	}

	#[zbus::proxy(
		interface = "org.freedesktop.portal.FileChooser",
		default_service = "org.freedesktop.portal.Desktop",
		default_path = "/org/freedesktop/portal/desktop"
	)]
	trait FileChooser {
		fn open_file(
			&self,
			parent_window: &str,
			title: &str,
			options: HashMap<&str, Value<'_>>,
		) -> zbus::Result<OwnedObjectPath>;
	}

	#[zbus::proxy(
		interface = "org.freedesktop.portal.Request",
		default_service = "org.freedesktop.portal.Desktop"
	)]
	trait Request {
		#[zbus(signal)]
		fn response(&self, response: u32, results: HashMap<String, OwnedValue>) -> zbus::Result<()>;
	}

	/// A name, and what there is to know about it.
	type Shortcut = (String, HashMap<String, OwnedValue>);

	#[zbus::proxy(
		interface = "org.freedesktop.portal.GlobalShortcuts",
		default_service = "org.freedesktop.portal.Desktop",
		default_path = "/org/freedesktop/portal/desktop"
	)]
	trait GlobalShortcuts {
		fn create_session(&self, options: HashMap<&str, Value<'_>>) -> zbus::Result<OwnedObjectPath>;
		fn bind_shortcuts(
			&self,
			session: &ObjectPath<'_>,
			shortcuts: &[(&str, HashMap<&str, Value<'_>>)],
			parent_window: &str,
			options: HashMap<&str, Value<'_>>,
		) -> zbus::Result<OwnedObjectPath>;
		fn configure_shortcuts(
			&self,
			session: &ObjectPath<'_>,
			parent_window: &str,
			options: HashMap<&str, Value<'_>>,
		) -> zbus::Result<()>;
	}

	#[zbus::proxy(
		interface = "org.freedesktop.portal.Session",
		default_service = "org.freedesktop.portal.Desktop"
	)]
	trait Session {
		#[zbus(signal)]
		fn closed(&self) -> zbus::Result<()>;
	}

	/// Programs outside of a sandbox have to say who they are.
	#[zbus::proxy(
		interface = "org.freedesktop.host.portal.Registry",
		default_service = "org.freedesktop.portal.Desktop",
		default_path = "/org/freedesktop/portal/desktop"
	)]
	trait Registry {
		fn register(&self, app_id: &str, options: HashMap<&str, Value<'_>>) -> zbus::Result<()>;
	}

	struct Server {
		proxy: NotificationsProxy<'static>,
		has_markup: bool,
	}

	/// The desktop's notifications. It's connected to when there is something to show for the first time.
	#[derive(Clone)]
	pub struct Desktop {
		events: Events,
		server: Arc<OnceCell<Server>>,
		/// The notifications on the screen, by their channel.
		shown: Arc<Mutex<HashMap<Id, u32>>>,
	}

	impl Desktop {
		pub fn new(events: Events) -> Self {
			Self {
				events,
				server: Arc::default(),
				shown: Arc::default(),
			}
		}

		async fn connect(&self) -> zbus::Result<Server> {
			let connection = zbus::Connection::session().await?;
			let proxy = NotificationsProxy::new(&connection).await?;
			let has_markup = proxy.get_capabilities().await?.iter().any(|c| c == "body-markup");

			// A click and the end of the notification come right after each other. With one stream for all signals, they
			// can't be mixed up.
			let mut signals = proxy.inner().receive_all_signals().await?;
			let this = self.clone();
			tokio::spawn(async move {
				while let Some(signal) = signals.next().await {
					match signal.header().member().map_or("", |member| member.as_str()) {
						"ActionInvoked" => {
							let Ok((id, key)) = signal.body().deserialize::<(u32, String)>() else {
								continue;
							};
							let Some(channel) = this.channel_of(id) else {
								continue;
							};
							let action = match key.as_str() {
								"answer" => NotificationAction::AnswerCall,
								"decline" => NotificationAction::DeclineCall,
								_ => NotificationAction::Open,
							};
							this.events.send(Event::NotificationUsed { channel, action });
						}
						"NotificationClosed" => {
							if let Ok((id, _reason)) = signal.body().deserialize::<(u32, u32)>() {
								this.shown.lock().unwrap().retain(|_, shown| *shown != id);
							}
						}
						_ => {}
					}
				}
			});

			Ok(Server { proxy, has_markup })
		}

		fn channel_of(&self, id: u32) -> Option<Id> {
			let shown = self.shown.lock().unwrap();
			shown
				.iter()
				.find(|(_, shown)| **shown == id)
				.map(|(channel, _)| *channel)
		}

		pub async fn notify(&self, notification: Notification) {
			if let Err(e) = self.try_notify(notification).await {
				tracing::warn!("Could not show a notification: {e}");
			}
		}

		async fn try_notify(&self, notification: Notification) -> zbus::Result<()> {
			let Notification {
				channel,
				title,
				body,
				is_call,
				has_sound,
			} = notification;
			let server = self.server.get_or_try_init(|| self.connect()).await?;

			let body = match server.has_markup {
				true => escape_markup(&body),
				false => body,
			};
			let (open, answer, decline) = (
				rust_i18n::t!("notification.open"),
				rust_i18n::t!("call.answer"),
				rust_i18n::t!("call.decline"),
			);
			let actions = match is_call {
				true => vec!["default", &*open, "answer", &*answer, "decline", &*decline],
				false => vec!["default", &*open],
			};
			let mut hints = HashMap::from([
				("desktop-entry", Value::from("fluster")),
				(
					"category",
					Value::from(if is_call { "call.incoming" } else { "im.received" }),
				),
			]);
			if is_call {
				// It stays there while it rings.
				hints.insert("urgency", Value::from(2_u8));
			}
			match has_sound {
				true => hints.insert("sound-name", Value::from("message-new-instant")),
				false => hints.insert("suppress-sound", Value::from(true)),
			};

			let previous = self.shown.lock().unwrap().get(&channel).copied().unwrap_or(0);
			let timeout = if is_call { 0 } else { -1 };
			let id = (server.proxy)
				.notify("Fluster", previous, "fluster", &title, &body, &actions, hints, timeout)
				.await?;
			self.shown.lock().unwrap().insert(channel, id);
			Ok(())
		}

		/// Take away the notification of a channel, because it isn't news anymore.
		pub async fn close(&self, channel: Id) {
			let id = self.shown.lock().unwrap().remove(&channel);
			if let (Some(id), Some(server)) = (id, self.server.get()) {
				let _ = server.proxy.close_notification(id).await;
			}
		}
	}

	/// Notifications can have some HTML in them, and messages must not be taken for that.
	fn escape_markup(text: &str) -> String {
		text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
	}

	/// The answer to a question that the desktop asks the person.
	struct Answer {
		/// This has to go along with the question.
		token: String,
		responses: ResponseStream,
	}

	impl Answer {
		/// Listen before the question is asked, so that a quick answer isn't missed.
		async fn expect(connection: &zbus::Connection) -> zbus::Result<Self> {
			static COUNTER: AtomicU32 = AtomicU32::new(0);

			let token = format!("fluster{}", COUNTER.fetch_add(1, Ordering::Relaxed));
			let sender = connection.unique_name().map(|name| name.replace('.', "_"));
			let sender = sender.unwrap_or_default();
			let path = format!(
				"/org/freedesktop/portal/desktop/request/{}/{token}",
				sender.trim_start_matches(':')
			);
			let request = RequestProxy::builder(connection).path(path)?.build().await?;
			let responses = request.receive_response().await?;
			Ok(Self { token, responses })
		}

		/// Nothing if the person said no.
		async fn get(mut self) -> zbus::Result<Option<HashMap<String, OwnedValue>>> {
			let Some(response) = self.responses.next().await else {
				return Ok(None);
			};
			let args = response.args()?;
			Ok((args.response == 0).then_some(args.results))
		}
	}

	/// Ask for files. The list is empty if nothing was picked.
	pub async fn pick_files(title: &str) -> zbus::Result<Vec<PathBuf>> {
		let connection = zbus::Connection::session().await?;
		let answer = Answer::expect(&connection).await?;
		let options = HashMap::from([
			("handle_token", Value::from(answer.token.as_str())),
			("multiple", Value::from(true)),
		]);
		let chooser = FileChooserProxy::new(&connection).await?;
		chooser.open_file("", title, options).await?;

		let mut results = answer.get().await?.unwrap_or_default();
		let uris = results.remove("uris").map(Vec::<String>::try_from);
		Ok((uris.transpose()?.into_iter().flatten())
			.filter_map(|uri| reqwest::Url::parse(&uri).ok()?.to_file_path().ok())
			.collect())
	}

	/// Whatever happens, nobody should go on talking because of a key that isn't watched anymore.
	struct Release(TalkKey);

	impl Drop for Release {
		fn drop(&mut self) {
			self.0.press(KeySource::Desktop, false);
		}
	}

	/// Watch a key even while another window has the keyboard. It goes on until it's dropped. Whenever there is something
	/// in `change`, the desktop lets the person choose another key.
	pub async fn listen_for_key(wanted: ListenForKey, mut change: UnboundedReceiver<()>, events: Events) {
		let release = Release(wanted.key.clone());
		let result = try_listen_for_key(wanted, &mut change, &events).await;
		drop(release);
		let problem = match result {
			Ok(problem) => problem,
			Err(e) => e.to_string(),
		};
		tracing::warn!("There is no key for push to talk: {problem}");
		events.send(Event::TalkShortcut(TalkShortcut::Failed(problem)));
	}

	/// Returns why it's over.
	async fn try_listen_for_key(
		wanted: ListenForKey,
		change: &mut UnboundedReceiver<()>,
		events: &Events,
	) -> zbus::Result<String> {
		const NAME: &str = "push-to-talk";

		let connection = zbus::Connection::session().await?;
		let registry = RegistryProxy::new(&connection).await?;
		if let Err(e) = registry.register("fluster", HashMap::new()).await {
			// Older desktops don't have this.
			tracing::info!("The desktop doesn't know Fluster: {e}");
		}

		let shortcuts = GlobalShortcutsProxy::new(&connection).await?;
		// With one stream for all signals, they stay in order.
		let mut signals = shortcuts.inner().receive_all_signals().await?;

		let answer = Answer::expect(&connection).await?;
		let options = HashMap::from([
			("handle_token", Value::from(answer.token.as_str())),
			("session_handle_token", Value::from("fluster")),
		]);
		shortcuts.create_session(options).await?;
		let handle = answer
			.get()
			.await?
			.and_then(|mut results| results.remove("session_handle"));
		let Some(Ok(session)) = handle.map(String::try_from) else {
			return Ok(rust_i18n::t!("settings.shortcut_refused").into_owned());
		};
		let session = ObjectPath::try_from(session)?;
		let proxy = SessionProxy::builder(&connection).path(&session)?.build().await?;
		let mut closed = proxy.receive_closed().await?;

		let description = rust_i18n::t!("settings.push_to_talk");
		let mut about = HashMap::from([("description", Value::from(&*description))]);
		if let Some(wish) = &wanted.wish {
			about.insert("preferred_trigger", Value::from(wish.as_str()));
		}
		let answer = Answer::expect(&connection).await?;
		let options = HashMap::from([("handle_token", Value::from(answer.token.as_str()))]);
		shortcuts
			.bind_shortcuts(&session, &[(NAME, about)], "", options)
			.await?;
		let Some(mut results) = answer.get().await? else {
			return Ok(rust_i18n::t!("settings.shortcut_refused").into_owned());
		};
		let name_of = |shortcuts: Vec<Shortcut>| {
			let ours = shortcuts.into_iter().find(|(name, _)| name == NAME);
			let name = ours.and_then(|(_, mut about)| about.remove("trigger_description"));
			TalkShortcut::Ready(name.and_then(|name| String::try_from(name).ok()).unwrap_or_default())
		};
		let bound = results.remove("shortcuts").map(Vec::<Shortcut>::try_from);
		events.send(Event::TalkShortcut(name_of(bound.transpose()?.unwrap_or_default())));

		loop {
			tokio::select! {
				signal = signals.next() => {
					let Some(signal) = signal else { break };
					let member = signal.header().member().map(ToString::to_string).unwrap_or_default();
					match member.as_str() {
						"Activated" | "Deactivated" => {
							type Args = (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>);
							let (from, name, ..) = signal.body().deserialize::<Args>()?;
							if from.as_str() == session.as_str() && name == NAME {
								wanted.key.press(KeySource::Desktop, member == "Activated");
								events.wake();
							}
						}
						"ShortcutsChanged" => {
							let (from, shortcuts) = signal.body().deserialize::<(OwnedObjectPath, Vec<Shortcut>)>()?;
							if from.as_str() == session.as_str() {
								events.send(Event::TalkShortcut(name_of(shortcuts)));
							}
						}
						_ => {}
					}
				}
				Some(()) = change.recv() => {
					if let Err(e) = shortcuts.configure_shortcuts(&session, "", HashMap::new()).await {
						tracing::warn!("Cannot change the key: {e}");
						events.send(Event::Error(rust_i18n::t!("settings.shortcut_elsewhere").into_owned()));
					}
				}
				_ = closed.next() => break,
			}
		}
		Ok(rust_i18n::t!("settings.shortcut_over").into_owned())
	}

	#[cfg(test)]
	mod tests {
		#[test]
		fn messages_are_not_markup() {
			assert_eq!(super::escape_markup("<b>1 & 2</b>"), "&lt;b&gt;1 &amp; 2&lt;/b&gt;");
		}
	}
}

#[cfg(not(target_os = "linux"))]
pub use other::{Desktop, listen_for_key, pick_files};

#[cfg(not(target_os = "linux"))]
mod other {
	use std::path::PathBuf;

	use super::*;

	#[derive(Clone)]
	pub struct Desktop;

	impl Desktop {
		pub fn new(_events: Events) -> Self {
			Self
		}

		pub async fn notify(&self, _notification: Notification) {}

		pub async fn close(&self, _channel: Id) {}
	}

	pub async fn pick_files(_title: &str) -> Result<Vec<PathBuf>, &'static str> {
		Err("not on this system yet, drop the files on the window instead")
	}

	pub async fn listen_for_key(_wanted: ListenForKey, _change: UnboundedReceiver<()>, events: Events) {
		let problem = "not on this system yet".to_owned();
		events.send(super::super::Event::TalkShortcut(TalkShortcut::Failed(problem)));
	}
}
