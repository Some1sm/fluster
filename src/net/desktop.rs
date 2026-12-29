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
//! What Fluster asks from the desktop: notifications, and the dialog that picks files.
//!
//! Only Linux desktops are supported so far. On others there are no notifications and there is no dialog.

use super::{Events, types::Id};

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

#[cfg(target_os = "linux")]
pub use linux::{Desktop, pick_files};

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
	use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

	use super::*;
	use crate::net::Event;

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

	/// Ask for files. The list is empty if nothing was picked.
	pub async fn pick_files(title: &str) -> zbus::Result<Vec<PathBuf>> {
		static COUNTER: AtomicU32 = AtomicU32::new(0);

		let connection = zbus::Connection::session().await?;
		let token = format!("fluster{}", COUNTER.fetch_add(1, Ordering::Relaxed));
		let sender = connection.unique_name().map(|name| name.replace('.', "_"));
		let sender = sender.unwrap_or_default();
		let path = format!(
			"/org/freedesktop/portal/desktop/request/{}/{token}",
			sender.trim_start_matches(':')
		);

		// Listen first, so that a quick answer isn't missed.
		let request = RequestProxy::builder(&connection).path(path)?.build().await?;
		let mut responses = request.receive_response().await?;

		let options = HashMap::from([
			("handle_token", Value::from(token.as_str())),
			("multiple", Value::from(true)),
		]);
		let chooser = FileChooserProxy::new(&connection).await?;
		chooser.open_file("", title, options).await?;

		let Some(response) = responses.next().await else {
			return Ok(Vec::new());
		};
		let mut args = response.args()?;
		let uris = args.results.remove("uris").map(Vec::<String>::try_from);
		Ok((uris.transpose()?.into_iter().flatten())
			.filter_map(|uri| reqwest::Url::parse(&uri).ok()?.to_file_path().ok())
			.collect())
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
pub use other::{Desktop, pick_files};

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
}
