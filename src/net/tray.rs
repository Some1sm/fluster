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
//! The icon in the tray, with its menu.
//!
//! Desktops have two interfaces for this: `StatusNotifierItem` for the icon, and `dbusmenu` for the menu. KDE Plasma has
//! both, and so do most others. GNOME only has them with an extension.

use std::{
	collections::HashMap,
	sync::{Arc, Mutex},
};

use futures_util::StreamExt;
use image::{RgbaImage, imageops::FilterType};
use rust_i18n::t;
use tokio::{
	sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
	task::JoinHandle,
};
use zbus::{
	fdo,
	object_server::SignalEmitter,
	zvariant::{ObjectPath, OwnedValue, Structure, Value},
};

use super::{Event, Events};

/// Everything that the icon and its menu show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrayState {
	pub is_window_shown: bool,
	pub has_unread: bool,
	pub mentions: u32,
	/// The name of the channel whose call we're in.
	pub call: Option<String>,
	pub is_muted: bool,
	pub is_deaf: bool,
	/// The others hear us right now.
	pub is_speaking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayAction {
	/// Show the window, or hide it if someone looks at it.
	Toggle,
	Show,
	Hide,
	Mute,
	Deafen,
	Leave,
	Quit,
}

/// It's there until this is dropped.
pub struct Tray {
	states: UnboundedSender<TrayState>,
	task: JoinHandle<()>,
}

impl Tray {
	pub fn new(state: TrayState, events: Events) -> Self {
		let (states, receiver) = unbounded_channel();
		let task = tokio::spawn(async move {
			if let Err(e) = run(state, receiver, &events).await {
				tracing::warn!("There is no icon in the tray: {e}");
			}
			events.send(Event::TrayReady(false));
		});
		Self { states, task }
	}

	pub fn change(&self, state: TrayState) {
		let _ = self.states.send(state);
	}
}

impl Drop for Tray {
	fn drop(&mut self) {
		self.task.abort();
	}
}

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";

#[zbus::proxy(
	interface = "org.kde.StatusNotifierWatcher",
	default_service = "org.kde.StatusNotifierWatcher",
	default_path = "/StatusNotifierWatcher"
)]
trait Watcher {
	fn register_status_notifier_item(&self, service: &str) -> zbus::Result<()>;
	#[zbus(property(emits_changed_signal = "false"))]
	fn is_status_notifier_host_registered(&self) -> zbus::Result<bool>;
	#[zbus(signal)]
	fn status_notifier_host_registered(&self) -> zbus::Result<()>;
}

async fn run(state: TrayState, mut states: UnboundedReceiver<TrayState>, events: &Events) -> zbus::Result<()> {
	let shared = Shared {
		state: Arc::new(Mutex::new((state, 1))),
		token: Arc::default(),
		events: events.clone(),
	};
	let connection = zbus::connection::Builder::session()?
		.serve_at(ITEM_PATH, Item(shared.clone()))?
		.serve_at(MENU_PATH, Menu(shared.clone()))?
		.build()
		.await?;
	let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
	connection.request_name(name.as_str()).await?;

	// Who shows the icons can come later than us, or start over.
	let bus = fdo::DBusProxy::new(&connection).await?;
	let mut owners = bus.receive_name_owner_changed_with_args(&[(0, WATCHER)]).await?;
	let watcher = WatcherProxy::new(&connection).await?;
	let mut hosts = watcher.receive_status_notifier_host_registered().await?;
	let register = async || {
		let result = watcher.register_status_notifier_item(&name).await;
		let is_ready = result.is_ok() && watcher.is_status_notifier_host_registered().await.unwrap_or(false);
		events.send(Event::TrayReady(is_ready));
	};
	register().await;

	loop {
		tokio::select! {
			state = states.recv() => {
				let Some(state) = state else { return Ok(()) };
				shared.change(&connection, state).await?;
			}
			Some(change) = owners.next() => {
				if change.args()?.new_owner.is_some() {
					register().await;
				}
			}
			Some(_) = hosts.next() => events.send(Event::TrayReady(true)),
		}
	}
}

#[derive(Clone)]
struct Shared {
	/// With a number that goes up when the menu changes.
	state: Arc<Mutex<(TrayState, u32)>>,
	/// Lets the window come to the front. The desktop gives it to us right before the click.
	token: Arc<Mutex<Option<String>>>,
	events: Events,
}

impl Shared {
	fn state(&self) -> TrayState {
		self.state.lock().unwrap().0.clone()
	}

	fn act(&self, action: TrayAction) {
		let token = self.token.lock().unwrap().take();
		self.events.send(Event::Tray(action, token));
	}

	async fn change(&self, connection: &zbus::Connection, state: TrayState) -> zbus::Result<()> {
		let (old, revision) = {
			let mut now = self.state.lock().unwrap();
			now.1 += 1;
			(std::mem::replace(&mut now.0, state.clone()), now.1)
		};
		let item = SignalEmitter::new(connection, ITEM_PATH)?;
		if (badge(&old), old.is_speaking) != (badge(&state), state.is_speaking) {
			Item::new_icon(&item).await?;
		}
		if about(&old) != about(&state) {
			Item::new_tool_tip(&item).await?;
		}
		if entries(&old) != entries(&state) {
			Menu::layout_updated(&SignalEmitter::new(connection, MENU_PATH)?, revision, 0).await?;
		}
		Ok(())
	}
}

/// What there is to say about it all in one line.
fn about(state: &TrayState) -> String {
	let mut parts = Vec::new();
	if let Some(call) = &state.call {
		parts.push(t!("tray.in_call", name => call).into_owned());
		if state.is_deaf {
			parts.push(t!("tray.is_deaf").into_owned());
		} else if state.is_muted {
			parts.push(t!("tray.is_muted").into_owned());
		}
	}
	match (state.mentions, state.has_unread) {
		(0, false) => {}
		(0, true) => parts.push(t!("tray.unread").into_owned()),
		(1, _) => parts.push(t!("tray.mention").into_owned()),
		(count, _) => parts.push(t!("tray.mentions", count => count).into_owned()),
	}
	parts.join("\n")
}

/// The width, the height, and the pixels as ARGB.
type Pixmap = (i32, i32, Vec<u8>);

struct Item(Shared);

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
	fn activate(&self, _x: i32, _y: i32) {
		self.0.act(TrayAction::Toggle);
	}

	/// The middle mouse button.
	fn secondary_activate(&self, _x: i32, _y: i32) {
		self.0.act(TrayAction::Mute);
	}

	/// Desktops show the menu by themselves.
	fn context_menu(&self, _x: i32, _y: i32) {}

	fn scroll(&self, _delta: i32, _orientation: &str) {}

	fn provide_xdg_activation_token(&self, token: String) {
		*self.0.token.lock().unwrap() = Some(token);
	}

	#[zbus(property)]
	fn category(&self) -> &str {
		"Communications"
	}

	#[zbus(property)]
	fn id(&self) -> &str {
		"fluster"
	}

	#[zbus(property)]
	fn title(&self) -> &str {
		"Fluster"
	}

	#[zbus(property)]
	fn status(&self) -> &str {
		"Active"
	}

	#[zbus(property)]
	fn window_id(&self) -> i32 {
		0
	}

	#[zbus(property)]
	fn item_is_menu(&self) -> bool {
		false
	}

	#[zbus(property)]
	fn menu(&self) -> ObjectPath<'_> {
		ObjectPath::from_static_str_unchecked(MENU_PATH)
	}

	/// With a name, some desktops would ignore the picture and what is drawn on it.
	#[zbus(property)]
	fn icon_name(&self) -> &str {
		""
	}

	#[zbus(property)]
	fn icon_pixmap(&self) -> Vec<Pixmap> {
		let state = self.0.state();
		draw(&badge(&state), state.is_speaking)
	}

	#[zbus(property)]
	fn overlay_icon_name(&self) -> &str {
		""
	}

	#[zbus(property)]
	fn attention_icon_name(&self) -> &str {
		""
	}

	#[zbus(property)]
	fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
		(String::new(), Vec::new(), "Fluster".into(), about(&self.0.state()))
	}

	#[zbus(signal)]
	async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

	#[zbus(signal)]
	async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
	id: i32,
	/// A line, if there's nothing in here.
	label: String,
	/// Whether it has a check mark, for the ones that can have one.
	is_on: Option<bool>,
	action: Option<TrayAction>,
}

fn entries(state: &TrayState) -> Vec<Entry> {
	let entry = |id, label: std::borrow::Cow<str>, is_on, action| Entry {
		id,
		// One would be the key to press for it.
		label: label.replace('_', "__"),
		is_on,
		action: Some(action),
	};
	let line = |id| Entry {
		id,
		label: String::new(),
		is_on: None,
		action: None,
	};
	let (window, show_or_hide) = match state.is_window_shown {
		true => (t!("tray.hide"), TrayAction::Hide),
		false => (t!("tray.show"), TrayAction::Show),
	};
	let mut entries = vec![
		entry(1, window, None, show_or_hide),
		line(2),
		entry(3, t!("tray.mute"), Some(state.is_muted), TrayAction::Mute),
		entry(4, t!("tray.deafen"), Some(state.is_deaf), TrayAction::Deafen),
	];
	if let Some(name) = &state.call {
		entries.push(entry(5, t!("tray.leave", name => name), None, TrayAction::Leave));
	}
	entries.extend([line(6), entry(7, t!("tray.quit"), None, TrayAction::Quit)]);
	entries
}

type Properties = HashMap<String, OwnedValue>;

fn properties(entry: &Entry) -> Properties {
	let mut properties: Vec<(&str, Value)> = vec![("enabled", true.into()), ("visible", true.into())];
	match entry.action {
		None => properties.push(("type", "separator".into())),
		Some(_) => properties.push(("label", entry.label.as_str().into())),
	}
	if let Some(is_on) = entry.is_on {
		properties.push(("toggle-type", "checkmark".into()));
		properties.push(("toggle-state", i32::from(is_on).into()));
	}
	(properties.into_iter())
		.filter_map(|(name, value)| Some((name.to_owned(), value.try_to_owned().ok()?)))
		.collect()
}

fn root_properties() -> Properties {
	let value = Value::from("submenu").try_to_owned();
	value
		.map(|value| HashMap::from([("children-display".to_owned(), value)]))
		.unwrap_or_default()
}

/// An entry with the ones inside of it.
type Layout = (i32, Properties, Vec<OwnedValue>);

struct Menu(Shared);

impl Menu {
	fn click(&self, id: i32, what: &str) {
		if what == "clicked"
			&& let Some(entry) = entries(&self.0.state()).into_iter().find(|entry| entry.id == id)
			&& let Some(action) = entry.action
		{
			self.0.act(action);
		}
	}
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
	fn get_layout(&self, parent: i32, depth: i32, _names: Vec<String>) -> fdo::Result<(u32, Layout)> {
		let (state, revision) = self.0.state.lock().unwrap().clone();
		let entries = entries(&state);
		if parent != 0 {
			let entry = entries.iter().find(|entry| entry.id == parent);
			let entry = entry.ok_or_else(|| fdo::Error::InvalidArgs("there is no such entry".into()))?;
			return Ok((revision, (parent, properties(entry), Vec::new())));
		}
		let children = entries.iter().filter(|_| depth != 0).map(|entry| {
			let layout = Structure::from((entry.id, properties(entry), Vec::<OwnedValue>::new()));
			Value::from(layout).try_to_owned()
		});
		let children = children.collect::<Result<_, _>>().map_err(zbus::Error::from)?;
		Ok((revision, (0, root_properties(), children)))
	}

	fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
		let entries = entries(&self.0.state());
		(entries.iter())
			.filter(|entry| ids.is_empty() || ids.contains(&entry.id))
			.map(|entry| (entry.id, properties(entry)))
			.collect()
	}

	fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedValue> {
		(entries(&self.0.state()).iter())
			.find(|entry| entry.id == id)
			.and_then(|entry| properties(entry).remove(name))
			.ok_or_else(|| fdo::Error::InvalidArgs("there is no such property".into()))
	}

	fn event(&self, id: i32, what: &str, _data: Value<'_>, _time: u32) {
		self.click(id, what);
	}

	fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
		for (id, what, ..) in events {
			self.click(id, &what);
		}
		Vec::new()
	}

	/// It's always up to date.
	fn about_to_show(&self, _id: i32) -> bool {
		false
	}

	fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
		Default::default()
	}

	#[zbus(property)]
	fn version(&self) -> u32 {
		3
	}

	#[zbus(property)]
	fn status(&self) -> &str {
		"normal"
	}

	#[zbus(property)]
	fn text_direction(&self) -> &str {
		"ltr"
	}

	#[zbus(property)]
	fn icon_theme_path(&self) -> Vec<String> {
		Vec::new()
	}

	#[zbus(signal)]
	async fn layout_updated(emitter: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;
}

/// What is drawn on the icon.
#[derive(Debug, PartialEq)]
enum Badge {
	Nothing,
	Dot,
	Text(String),
}

fn badge(state: &TrayState) -> Badge {
	match state.mentions {
		0 if state.has_unread => Badge::Dot,
		0 => Badge::Nothing,
		// It's too small for more.
		count @ 1..=9 => Badge::Text(count.to_string()),
		_ => Badge::Text("9+".into()),
	}
}

/// Three by five dots each, from top to bottom.
fn glyph(c: char) -> [u8; 5] {
	match c {
		'1' => [0b010, 0b110, 0b010, 0b010, 0b111],
		'2' => [0b111, 0b001, 0b111, 0b100, 0b111],
		'3' => [0b111, 0b001, 0b011, 0b001, 0b111],
		'4' => [0b101, 0b101, 0b111, 0b001, 0b001],
		'5' => [0b111, 0b100, 0b111, 0b001, 0b111],
		'6' => [0b111, 0b100, 0b111, 0b101, 0b111],
		'7' => [0b111, 0b001, 0b010, 0b010, 0b010],
		'8' => [0b111, 0b101, 0b111, 0b101, 0b111],
		'9' => [0b111, 0b101, 0b111, 0b001, 0b111],
		'+' => [0b000, 0b010, 0b111, 0b010, 0b000],
		_ => [0b111, 0b101, 0b101, 0b101, 0b111],
	}
}

/// The icon in the sizes that panels usually have. Its lines are blue while we speak.
fn draw(badge: &Badge, is_speaking: bool) -> Vec<Pixmap> {
	static LOGO: &[u8] = include_bytes!("../../assets/images/fluster-logo-nocircle-128x128.png");
	const SIZES: [u32; 5] = [22, 24, 32, 48, 64];
	const CENTER: f32 = 90.0;
	/// Panels can be bright or dark, so the logo needs its own background.
	const GREEN: [u8; 3] = [0x52, 0x92, 0x8b];
	const BLUE: [u8; 3] = [0x1e, 0x40, 0xff];
	const EDGE: f32 = 4.0;
	const ROUND: f32 = 28.0;

	let Ok(logo) = image::load_from_memory(LOGO) else {
		return Vec::new();
	};
	// Everything is drawn big first, so that it's smooth in the end.
	let mut icon: RgbaImage = logo.into_rgba8();
	let (middle, straight) = (icon.width() as f32 / 2.0, icon.width() as f32 / 2.0 - EDGE - ROUND);
	for (x, y, pixel) in icon.enumerate_pixels_mut() {
		let from_edge = |at: u32| ((at as f32 + 0.5 - middle).abs() - straight).max(0.0);
		if from_edge(x).hypot(from_edge(y)) <= ROUND {
			let [r, g, b, a] = pixel.0;
			let [r, g, b] = if is_speaking { BLUE } else { [r, g, b] };
			let mix = |front: u8, back: u8| {
				((u32::from(front) * u32::from(a) + u32::from(back) * (255 - u32::from(a))) / 255) as u8
			};
			pixel.0 = [mix(r, GREEN[0]), mix(g, GREEN[1]), mix(b, GREEN[2]), 0xff];
		}
	}
	let mut circle = |radius: f32, color: [u8; 4]| {
		for (x, y, pixel) in icon.enumerate_pixels_mut() {
			if (x as f32 - CENTER).hypot(y as f32 - CENTER) <= radius {
				pixel.0 = color;
			}
		}
	};
	const RED: [u8; 4] = [0xe0, 0x2b, 0x3c, 0xff];
	const ORANGE: [u8; 4] = [0xff, 0xa7, 0x26, 0xff];
	const WHITE: [u8; 4] = [0xff; 4];
	// With a gap around it, it can be seen on every color.
	match badge {
		Badge::Nothing => {}
		Badge::Dot => {
			circle(35.0, [0; 4]);
			circle(27.0, ORANGE);
		}
		Badge::Text(text) => {
			circle(45.0, [0; 4]);
			circle(39.0, RED);
			let dot = if text.len() == 1 { 10 } else { 7 };
			let count = text.len() as i32;
			let width = (3 * count + count - 1) * dot;
			let (left, top) = (CENTER as i32 - width / 2, CENTER as i32 - 5 * dot / 2);
			for (i, c) in text.chars().enumerate() {
				for (row, line) in glyph(c).into_iter().enumerate() {
					for column in (0..3).filter(|column| line >> (2 - column) & 1 == 1) {
						let x = left + (4 * i as i32 + column) * dot;
						let y = top + row as i32 * dot;
						for (x, y) in (0..dot * dot).map(|k| (x + k % dot, y + k / dot)) {
							if let Some(pixel) = icon.get_pixel_mut_checked(x as u32, y as u32) {
								pixel.0 = WHITE;
							}
						}
					}
				}
			}
		}
	}
	SIZES
		.map(|size| {
			let small = image::imageops::resize(&icon, size, size, FilterType::CatmullRom);
			let pixels = small.pixels().flat_map(|pixel| {
				let [r, g, b, a] = pixel.0;
				[a, r, g, b]
			});
			(size as i32, size as i32, pixels.collect())
		})
		.into()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn menus() {
		let mut state = TrayState::default();
		let ids = |state: &TrayState| entries(state).iter().map(|entry| entry.id).collect::<Vec<_>>();
		assert_eq!(ids(&state), [1, 2, 3, 4, 6, 7]);
		state.call = Some("voice_1".into());
		assert_eq!(ids(&state), [1, 2, 3, 4, 5, 6, 7]);
		assert!(entries(&state)[4].label.contains("voice__1"));

		state.is_muted = true;
		let entries = entries(&state);
		let mute = properties(&entries[2]);
		assert_eq!(i32::try_from(&mute["toggle-state"]).unwrap(), 1);
		assert_eq!(<&str>::try_from(&mute["toggle-type"]).unwrap(), "checkmark");
		assert!(!properties(&entries[1]).contains_key("label"));
		assert!(about(&state).contains("voice_1"));
	}

	#[test]
	fn icons() {
		let badges = [(0, false), (0, true), (3, true), (120, true)].map(|(mentions, has_unread)| {
			badge(&TrayState {
				mentions,
				has_unread,
				..TrayState::default()
			})
		});
		assert_eq!(badges[2..], [Badge::Text("3".into()), Badge::Text("9+".into())]);
		let icons = badges.each_ref().map(|badge| draw(badge, false));
		assert_ne!(draw(&Badge::Nothing, true), icons[0]);
		for icon in &icons {
			assert_eq!(icon.len(), 5);
			for (width, height, pixels) in icon {
				assert_eq!(pixels.len() as i32, width * height * 4);
			}
		}
		assert!(icons[0] != icons[1] && icons[1] != icons[2] && icons[2] != icons[3]);

		// To look at them.
		if let Some(folder) = std::env::var_os("FLUSTER_TEST_PICTURES") {
			for (i, icon) in icons.iter().enumerate() {
				for (width, height, pixels) in icon {
					let rgba = pixels.chunks_exact(4).flat_map(|p| [p[1], p[2], p[3], p[0]]);
					let picture = RgbaImage::from_raw(*width as u32, *height as u32, rgba.collect()).unwrap();
					let name = format!("tray-{i}-{width}.png");
					picture.save(std::path::Path::new(&folder).join(name)).unwrap();
				}
			}
		}
	}
}
