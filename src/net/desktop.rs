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
//! What Fluster asks from the desktop: the dialogs that pick files and folders, its file manager, and keys that work everywhere.
//!
//! Only Linux desktops are supported so far. On others there is none of it.

use std::collections::HashMap;

use tokio::sync::mpsc::UnboundedReceiver;

use super::Events;
use crate::{settings::KeyAction, voice::TalkKey};

/// What the dialog for files is for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
	/// Any number of them.
	Files,
	/// A single one that can be played.
	Sound,
	/// A single folder.
	Folder,
}

/// The keys for calls, as far as the desktop is concerned.
#[derive(Debug, Clone, PartialEq)]
pub enum DesktopKeys {
	/// The desktop may be asking the person.
	Waiting,
	/// It works, and this is what the desktop calls the keys. Not everything has to have one.
	Ready(HashMap<KeyAction, String>),
	Failed(String),
}

/// What it takes to listen for them.
#[derive(Debug)]
pub struct ListenForKeys {
	pub talk_key: TalkKey,
	pub hush_key: TalkKey,
	/// The keys that we would like, in the words of the XDG shortcuts specification.
	pub wishes: HashMap<KeyAction, String>,
}

#[cfg(target_os = "linux")]
pub use linux::{listen_for_keys, pick_files, save_file, show_in_folder};

#[cfg(target_os = "linux")]
mod linux {
	use std::{
		os::unix::ffi::OsStrExt,
		path::{Path, PathBuf},
		sync::atomic::{AtomicU32, Ordering},
	};

	use futures_util::StreamExt;
	use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

	use super::*;
	use crate::{
		net::Event,
		voice::{KeySource, sounds::FILE_TYPES},
	};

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
		fn save_file(
			&self,
			parent_window: &str,
			title: &str,
			options: HashMap<&str, Value<'_>>,
		) -> zbus::Result<OwnedObjectPath>;
	}

	#[zbus::proxy(
		interface = "org.freedesktop.FileManager1",
		default_service = "org.freedesktop.FileManager1",
		default_path = "/org/freedesktop/FileManager1"
	)]
	trait FileManager {
		fn show_items(&self, uris: &[&str], startup_id: &str) -> zbus::Result<()>;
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

		/// The same for the dialogs about files.
		async fn get_paths(self) -> zbus::Result<Vec<PathBuf>> {
			let mut results = self.get().await?.unwrap_or_default();
			let uris = results.remove("uris").map(Vec::<String>::try_from);
			Ok((uris.transpose()?.into_iter().flatten())
				.filter_map(|uri| reqwest::Url::parse(&uri).ok()?.to_file_path().ok())
				.collect())
		}
	}

	/// Ask for files. The list is empty if nothing was picked.
	pub async fn pick_files(window: &str, title: &str, choice: Choice) -> zbus::Result<Vec<PathBuf>> {
		let connection = zbus::Connection::session().await?;
		let answer = Answer::expect(&connection).await?;
		let mut options = HashMap::from([
			("handle_token", Value::from(answer.token.as_str())),
			("multiple", Value::from(choice == Choice::Files)),
			("directory", Value::from(choice == Choice::Folder)),
		]);
		if choice == Choice::Sound {
			let types: Vec<(u32, &str)> = FILE_TYPES.map(|name| (0, name)).into();
			let name = rust_i18n::t!("sounds.files");
			options.insert("filters", Value::from(vec![(name.into_owned(), types)]));
		}
		let chooser = FileChooserProxy::new(&connection).await?;
		chooser.open_file(window, title, options).await?;

		answer.get_paths().await
	}

	/// Ask where a file should go. Nothing means that it shouldn't be saved after all.
	pub async fn save_file(window: &str, title: &str, folder: &Path, name: &str) -> zbus::Result<Option<PathBuf>> {
		let connection = zbus::Connection::session().await?;
		let answer = Answer::expect(&connection).await?;
		// It has to end with a zero.
		let mut place = folder.as_os_str().as_bytes().to_vec();
		place.push(0);
		let options = HashMap::from([
			("handle_token", Value::from(answer.token.as_str())),
			("current_name", Value::from(name)),
			("current_folder", Value::from(place)),
		]);
		let chooser = FileChooserProxy::new(&connection).await?;
		chooser.save_file(window, title, options).await?;
		Ok(answer.get_paths().await?.into_iter().next())
	}

	/// Open the file manager where this file is. Not every desktop can also select it there.
	pub async fn show_in_folder(path: &Path) {
		let shown = async {
			let connection = zbus::Connection::session().await?;
			let url = reqwest::Url::from_file_path(path).map_err(|()| zbus::Error::Unsupported)?;
			(FileManagerProxy::new(&connection)
				.await?
				.show_items(&[url.as_str()], ""))
			.await
		};
		if let Err(e) = shown.await {
			tracing::info!("The file manager can't show a file: {e}");
			if let Err(e) = open::that_detached(path.parent().unwrap_or(path)) {
				tracing::error!("Could not open a folder: {e}");
			}
		}
	}

	/// Whatever happens, nobody should go on talking because of a key that isn't watched anymore.
	struct Release([TalkKey; 2]);

	impl Drop for Release {
		fn drop(&mut self) {
			(self.0.iter()).for_each(|key| key.press(KeySource::Desktop, false));
		}
	}

	/// What a key does, for the settings of the desktop.
	fn describe(action: KeyAction) -> String {
		match action {
			KeyAction::Talk => rust_i18n::t!("settings.push_to_talk"),
			KeyAction::Mute => rust_i18n::t!("keys.mute"),
			KeyAction::Deafen => rust_i18n::t!("keys.deafen"),
			KeyAction::Camera => rust_i18n::t!("keys.camera"),
			KeyAction::Screen => rust_i18n::t!("keys.screen"),
			KeyAction::Leave => rust_i18n::t!("keys.leave"),
			KeyAction::Hush => rust_i18n::t!("keys.hush"),
			KeyAction::Window => rust_i18n::t!("keys.window"),
			KeyAction::NextUnread => rust_i18n::t!("keys.next_unread"),
			KeyAction::PreviousUnread => rust_i18n::t!("keys.previous_unread"),
			KeyAction::Switcher => rust_i18n::t!("keys.switcher"),
		}
		.into_owned()
	}

	/// Watch keys even while another window has the keyboard. It goes on until it's dropped. Whenever there is something
	/// in `change`, the desktop lets the person choose other keys.
	pub async fn listen_for_keys(
		window: String,
		wanted: ListenForKeys,
		mut change: UnboundedReceiver<()>,
		events: Events,
	) {
		let release = Release([wanted.talk_key.clone(), wanted.hush_key.clone()]);
		let result = try_listen_for_keys(&window, wanted, &mut change, &events).await;
		drop(release);
		let problem = match result {
			Ok(problem) => problem,
			Err(e) => e.to_string(),
		};
		tracing::warn!("There are no keys for other windows: {problem}");
		events.send(Event::DesktopKeys(DesktopKeys::Failed(problem)));
	}

	/// Returns why it's over.
	async fn try_listen_for_keys(
		window: &str,
		wanted: ListenForKeys,
		change: &mut UnboundedReceiver<()>,
		events: &Events,
	) -> zbus::Result<String> {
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

		// All of them, so that each one can get a key later, in the settings of the desktop.
		let actions = KeyAction::ALL.into_iter().filter(|action| action.is_for_desktop());
		let about = actions.map(|action| {
			let mut about = HashMap::from([("description", Value::from(describe(action)))]);
			if let Some(wish) = wanted.wishes.get(&action) {
				about.insert("preferred_trigger", Value::from(wish.as_str()));
			}
			(action.id(), about)
		});
		let about: Vec<_> = about.collect();
		let answer = Answer::expect(&connection).await?;
		let options = HashMap::from([("handle_token", Value::from(answer.token.as_str()))]);
		shortcuts.bind_shortcuts(&session, &about, window, options).await?;
		let Some(mut results) = answer.get().await? else {
			return Ok(rust_i18n::t!("settings.shortcut_refused").into_owned());
		};
		let action_of = |id: &str| KeyAction::ALL.into_iter().find(|action| action.id() == id);
		let names_of = |shortcuts: Vec<Shortcut>| {
			let names = shortcuts.into_iter().filter_map(|(id, mut about)| {
				let name = String::try_from(about.remove("trigger_description")?).ok()?;
				Some((action_of(&id)?, name)).filter(|(_, name)| !name.is_empty())
			});
			Event::DesktopKeys(DesktopKeys::Ready(names.collect()))
		};
		let bound = results.remove("shortcuts").map(Vec::<Shortcut>::try_from);
		events.send(names_of(bound.transpose()?.unwrap_or_default()));

		loop {
			tokio::select! {
				signal = signals.next() => {
					let Some(signal) = signal else { break };
					let member = signal.header().member().map(ToString::to_string).unwrap_or_default();
					match member.as_str() {
						"Activated" | "Deactivated" => {
							type Args = (OwnedObjectPath, String, u64, HashMap<String, OwnedValue>);
							let (from, id, _, mut options) = signal.body().deserialize::<Args>()?;
							let action = action_of(&id).filter(|_| from.as_str() == session.as_str());
							let is_pressed = member == "Activated";
							match action {
								Some(action) if action.is_held() => {
									let key = match action {
										KeyAction::Talk => &wanted.talk_key,
										_ => &wanted.hush_key,
									};
									key.press(KeySource::Desktop, is_pressed);
									events.wake();
								}
								Some(action) if is_pressed => {
									let token = options.remove("activation_token");
									events.press(action, token.and_then(|token| String::try_from(token).ok()));
								}
								_ => {}
							}
						}
						"ShortcutsChanged" => {
							let (from, shortcuts) = signal.body().deserialize::<(OwnedObjectPath, Vec<Shortcut>)>()?;
							if from.as_str() == session.as_str() {
								events.send(names_of(shortcuts));
							}
						}
						_ => {}
					}
				}
				Some(()) = change.recv() => {
					if let Err(e) = shortcuts.configure_shortcuts(&session, window, HashMap::new()).await {
						tracing::warn!("Cannot change the keys: {e}");
						events.send(Event::Error(rust_i18n::t!("settings.shortcut_elsewhere").into_owned()));
					}
				}
				_ = closed.next() => break,
			}
		}
		Ok(rust_i18n::t!("settings.shortcut_over").into_owned())
	}
}

#[cfg(not(target_os = "linux"))]
pub use other::{listen_for_keys, pick_files, save_file, show_in_folder};

#[cfg(not(target_os = "linux"))]
mod other {
	use std::path::{Path, PathBuf};

	use super::*;

	pub async fn save_file(
		_window: &str,
		_title: &str,
		_folder: &Path,
		_name: &str,
	) -> Result<Option<PathBuf>, &'static str> {
		Err("not on this system yet, turn off the question about the folder instead")
	}

	pub async fn show_in_folder(path: &Path) {
		if let Err(e) = open::that_detached(path.parent().unwrap_or(path)) {
			tracing::error!("Could not open a folder: {e}");
		}
	}

	pub async fn pick_files(_window: &str, _title: &str, _choice: Choice) -> Result<Vec<PathBuf>, &'static str> {
		Err("not on this system yet, drop the files on the window instead")
	}

	pub async fn listen_for_keys(
		_window: String,
		_wanted: ListenForKeys,
		_change: UnboundedReceiver<()>,
		events: Events,
	) {
		let problem = "not on this system yet".to_owned();
		events.send(super::super::Event::DesktopKeys(DesktopKeys::Failed(problem)));
	}
}
