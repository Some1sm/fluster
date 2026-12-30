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
//! The notifications of the desktop.

use std::{
	collections::HashMap,
	sync::{Arc, Mutex},
	time::Duration,
};

use futures_util::StreamExt;
use rust_i18n::t;
use tokio::{
	sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
	time::timeout,
};
use zbus::zvariant::{StructureBuilder, Value};

use super::{Event, Events, Image, fetch_image, types::Id};

/// What someone did with a notification.
#[derive(Debug, Clone, PartialEq)]
pub enum NotificationAction {
	Open,
	AnswerCall,
	DeclineCall,
	MarkRead,
	/// No more of them from this channel for a while.
	Mute,
	/// They answered without opening the window.
	Reply(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NotificationKind {
	/// It can only be answered where we may write something.
	Message {
		can_reply: bool,
	},
	/// It stays there until someone looks at it.
	Poke,
	Call,
	/// Something about Fluster itself.
	Info,
}

/// None of them make a sound, because we play our own.
#[derive(Debug)]
pub struct Notification {
	pub channel: Id,
	/// What an answer is for.
	pub message: Option<Id>,
	pub title: String,
	pub body: String,
	/// The address of a picture of who it's from.
	pub picture: Option<String>,
	pub kind: NotificationKind,
}

/// How long a notification waits for its picture.
const PICTURE_TIMEOUT: Duration = Duration::from_secs(2);

enum Job {
	Show(Box<Notification>),
	Close(Id),
}

/// The desktop's notifications. They are shown one after another, so that a newer one never loses against an older one
/// that still waits for its picture.
pub struct Desktop {
	jobs: UnboundedSender<Job>,
}

impl Desktop {
	pub fn new(http: reqwest::Client, events: Events) -> Self {
		let (jobs, receiver) = unbounded_channel();
		tokio::spawn(run(http, events, receiver));
		Self { jobs }
	}

	pub fn notify(&self, notification: Notification) {
		let _ = self.jobs.send(Job::Show(Box::new(notification)));
	}

	/// Take away the notifications of a channel, because it isn't news anymore.
	pub fn close(&self, channel: Id) {
		let _ = self.jobs.send(Job::Close(channel));
	}
}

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
	/// KDE Plasma says here whether the person doesn't want to be disturbed.
	#[zbus(property)]
	fn inhibited(&self) -> zbus::Result<bool>;
}

struct Server {
	proxy: NotificationsProxy<'static>,
	capabilities: Vec<String>,
	/// The latest ones come last.
	shown: Arc<Mutex<Vec<Shown>>>,
}

/// A notification that the desktop still has.
#[derive(Debug, Clone, Copy)]
struct Shown {
	id: u32,
	channel: Id,
	message: Option<Id>,
}

/// Older ones of the same channel are taken away. The new one can't replace the old one, because KDE doesn't show it
/// then, and someone may be writing an answer into the old one.
const MOST_IN_CHANNEL: usize = 4;

async fn run(http: reqwest::Client, events: Events, mut jobs: UnboundedReceiver<Job>) {
	// This is also how we find out whether we should be quiet, so it can't wait for the first notification.
	let mut server = connect(&events).await;
	// The same person usually writes more than once.
	let mut picture: Option<(String, Image)> = None;
	while let Some(job) = jobs.recv().await {
		if server.is_err() {
			server = connect(&events).await;
		}
		let server = match &server {
			Ok(server) => server,
			Err(e) => {
				tracing::warn!("There are no notifications: {e}");
				continue;
			}
		};
		match job {
			Job::Show(notification) => {
				if let Some(url) = &notification.picture
					&& picture.as_ref().is_none_or(|(known, _)| known != url)
				{
					let image = timeout(PICTURE_TIMEOUT, fetch_image(&http, url)).await;
					let image = image.ok().flatten().map(round);
					// It gets another chance the next time.
					picture = image.map(|image| (url.clone(), image));
				}
				let picture = (picture.as_ref())
					.filter(|(url, _)| notification.picture.as_ref() == Some(url))
					.map(|(_, image)| image);
				if let Err(e) = server.show(&notification, picture).await {
					tracing::warn!("Could not show a notification: {e}");
				}
			}
			Job::Close(channel) => {
				let gone = server.take(channel, 0);
				server.close(gone).await;
			}
		}
	}
}

async fn connect(events: &Events) -> zbus::Result<Server> {
	let connection = zbus::Connection::session().await?;
	let proxy = NotificationsProxy::new(&connection).await?;
	let server = Server {
		capabilities: proxy.get_capabilities().await?,
		shown: Arc::default(),
		proxy,
	};

	// A click and the end of the notification come right after each other. With one stream for all signals, they can't
	// be mixed up.
	let mut signals = server.proxy.inner().receive_all_signals().await?;
	let (shown, answers) = (Arc::clone(&server.shown), events.clone());
	tokio::spawn(async move {
		let find = |id: u32| (shown.lock().unwrap().iter()).find(|shown| shown.id == id).copied();
		// Lets the window come to the front. It's for the click that comes after it.
		let mut token = None;
		while let Some(signal) = signals.next().await {
			let (id, action) = match signal.header().member().map_or("", |member| member.as_str()) {
				"ActivationToken" => {
					token = signal.body().deserialize::<(u32, String)>().ok();
					continue;
				}
				"ActionInvoked" => match signal.body().deserialize::<(u32, String)>() {
					Ok((id, key)) => (id, action_for(&key)),
					Err(_) => continue,
				},
				"NotificationReplied" => match signal.body().deserialize::<(u32, String)>() {
					Ok((id, text)) => (id, NotificationAction::Reply(text)),
					Err(_) => continue,
				},
				"NotificationClosed" => {
					if let Ok((id, _reason)) = signal.body().deserialize::<(u32, u32)>() {
						shown.lock().unwrap().retain(|shown| shown.id != id);
					}
					continue;
				}
				_ => continue,
			};
			if let Some(Shown { channel, message, .. }) = find(id) {
				let token = token.take().filter(|(other, _)| *other == id).map(|(_, token)| token);
				answers.send(Event::NotificationUsed {
					channel,
					message,
					action,
					token,
				});
			}
		}
	});

	let mut changes = server.proxy.receive_inhibited_changed().await;
	let events = events.clone();
	tokio::spawn(async move {
		// It starts with how it is right now. Desktops without this never say anything.
		while let Some(change) = changes.next().await {
			if let Ok(is_quiet) = change.get().await {
				events.send(Event::DesktopQuiet(is_quiet));
			}
		}
	});
	Ok(server)
}

fn action_for(key: &str) -> NotificationAction {
	match key {
		"answer" => NotificationAction::AnswerCall,
		"decline" => NotificationAction::DeclineCall,
		"read" => NotificationAction::MarkRead,
		"mute" => NotificationAction::Mute,
		_ => NotificationAction::Open,
	}
}

impl Server {
	fn can(&self, what: &str) -> bool {
		self.capabilities.iter().any(|capability| capability == what)
	}

	/// Forget the notifications of a channel, except for the latest ones.
	fn take(&self, channel: Id, keep: usize) -> Vec<u32> {
		let mut shown = self.shown.lock().unwrap();
		let count = shown.iter().filter(|shown| shown.channel == channel).count();
		let mut left = count.saturating_sub(keep);
		let gone = shown.extract_if(.., |shown| {
			let is_gone = shown.channel == channel && left > 0;
			left -= usize::from(is_gone);
			is_gone
		});
		gone.map(|shown| shown.id).collect()
	}

	async fn close(&self, ids: Vec<u32>) {
		for id in ids {
			let _ = self.proxy.close_notification(id).await;
		}
	}

	async fn show(&self, notification: &Notification, picture: Option<&Image>) -> zbus::Result<()> {
		let Notification {
			channel,
			message,
			title,
			body,
			..
		} = notification;
		let kind = notification.kind;

		let body = match self.can("body-markup") {
			true => escape_markup(body),
			false => body.clone(),
		};
		let mut actions = vec![("default", t!("notification.open"))];
		let can_reply = matches!(
			kind,
			NotificationKind::Poke | NotificationKind::Message { can_reply: true }
		);
		if can_reply && self.can("inline-reply") {
			actions.push(("inline-reply", t!("notification.reply")));
		}
		match kind {
			NotificationKind::Message { .. } => {
				actions.push(("read", t!("notification.mark_read")));
				actions.push(("mute", t!("notification.mute")));
			}
			NotificationKind::Poke => actions.push(("read", t!("notification.mark_read"))),
			NotificationKind::Call => {
				actions.push(("answer", t!("call.answer")));
				actions.push(("decline", t!("call.decline")));
			}
			NotificationKind::Info => {}
		}
		let actions: Vec<&str> = actions.iter().flat_map(|(key, name)| [*key, &**name]).collect();

		let category = match kind {
			NotificationKind::Call => "call.incoming",
			NotificationKind::Info => "",
			_ => "im.received",
		};
		let mut hints = HashMap::from([
			("desktop-entry", Value::from("fluster")),
			("suppress-sound", Value::from(true)),
			(
				"x-kde-reply-placeholder-text",
				Value::from(t!("notification.reply_hint").into_owned()),
			),
		]);
		if !category.is_empty() {
			hints.insert("category", Value::from(category));
		}
		// It stays there until someone does something about it, unless they asked the desktop to leave them alone.
		// Something urgent would be shown anyway.
		let is_quiet = self.proxy.inhibited().await.unwrap_or(false);
		let is_urgent = matches!(kind, NotificationKind::Call | NotificationKind::Poke) && !is_quiet;
		if is_urgent {
			hints.insert("urgency", Value::from(2_u8));
		}
		if let Some(picture) = picture {
			hints.insert("image-data", picture_hint(picture)?);
		}

		let timeout = if is_urgent { 0 } else { -1 };
		let id = (self.proxy)
			.notify("Fluster", 0, "fluster", title, &body, &actions, hints, timeout)
			.await?;
		self.shown.lock().unwrap().push(Shown {
			id,
			channel: *channel,
			message: *message,
		});
		self.close(self.take(*channel, MOST_IN_CHANNEL)).await;
		Ok(())
	}
}

/// Notifications can have some HTML in them, and messages must not be taken for that.
fn escape_markup(text: &str) -> String {
	text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The way that the specification wants to have pictures.
fn picture_hint(picture: &Image) -> zbus::Result<Value<'static>> {
	let (width, height) = (picture.width as i32, picture.height as i32);
	let hint = StructureBuilder::new()
		.add_field(width)
		.add_field(height)
		.add_field(width * 4)
		.add_field(true)
		.add_field(8_i32)
		.add_field(4_i32)
		.add_field(picture.rgba.clone())
		.build()?;
	Ok(hint.into())
}

/// Cut off the corners, because that's how people look everywhere else.
fn round(mut picture: Image) -> Image {
	let (width, height) = (picture.width as f32, picture.height as f32);
	let radius = width.min(height) / 2.0;
	for (i, pixel) in picture.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
		let (x, y) = (i as u32 % picture.width, i as u32 / picture.width);
		let distance = (x as f32 + 0.5 - width / 2.0).hypot(y as f32 + 0.5 - height / 2.0);
		let share = (radius - distance + 0.5).clamp(0.0, 1.0);
		pixel[3] = (f32::from(pixel[3]) * share) as u8;
	}
	picture
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn messages_are_not_markup() {
		assert_eq!(escape_markup("<b>1 & 2</b>"), "&lt;b&gt;1 &amp; 2&lt;/b&gt;");
	}

	#[test]
	fn pictures() {
		let picture = round(Image {
			width: 20,
			height: 20,
			rgba: vec![255; 1600],
		});
		let alpha = |x: usize, y: usize| picture.rgba[(y * 20 + x) * 4 + 3];
		assert_eq!(
			(alpha(0, 0), alpha(19, 19), alpha(10, 10), alpha(10, 1)),
			(0, 0, 255, 255)
		);
		let hint = picture_hint(&picture).unwrap();
		assert_eq!(hint.value_signature().to_string(), "(iiibiiay)");
	}
}
