/*
 * Copyright (C) 2026 Speykious <speykious.dev>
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

use std::{
	path::PathBuf,
	sync::Arc,
	time::{Duration, Instant},
};

use dioxus_devtools::subsecond;
use uing::{
	TextInputAction, UiContext, WidgetKey, WidgetKeyHash, WidgetReaction,
	frienderer::{Renderer, TextureHandle},
	glam::Vec2,
	windowing::{Modifiers, MouseButton, UingApp, winit::WinitPlatformInteractions},
};
use winit::{
	event::{ElementState, KeyEvent},
	event_loop::EventLoopProxy,
	keyboard::{Key, NamedKey},
	window::{Fullscreen, Window},
};

use crate::{
	gui::{
		format::Format,
		images::Images,
		pages::{
			chat::{ChatState, Connection, zoom_in, zoom_out},
			login::{LoginPhase, LoginState},
		},
		theme::{Theme, theme_dark},
		videos::Videos,
		window_name::WindowName,
	},
	net::{
		self, Event, NetHandle,
		notifications::NotificationAction,
		tray::{TrayAction, TrayState},
	},
	session,
	settings::{KeyAction, Settings},
	store::{Page, Store},
	voice::{KeySource, Programs},
};
pub use context::*;
pub use presence::Visibility;
use presence::WindowRequest;

mod context;
mod diagram;
#[cfg(target_os = "linux")]
mod file_drop;
mod format;
mod highlight;
mod images;
mod keys;
mod math;
mod presence;
mod text;
mod theme;
mod videos;
mod window_name;

#[allow(unused)]
#[warn(unused_imports)]
mod components {
	pub mod avatar;
	pub mod button;
	pub mod checkbox;
	pub mod icon;
	pub mod input_field;
	pub mod label;
	pub mod login_card;
	pub mod select;
	pub mod slider;
}

mod pages {
	pub mod chat;
	pub mod login;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum PageId {
	Login,
	Chat,
}

/// New widgets only know their size and place in the frame after they show up, so a change needs a few
/// frames until everything is where it belongs.
const SETTLE_FRAMES: u8 = 3;

/// After logging in, it can take a while until the desktop has a tray.
const TRAY_PATIENCE: Duration = Duration::from_secs(20);

static FLUSTER_LOGO_128_PNG: &[u8] = include_bytes!("../assets/images/fluster-logo-nocircle-128x128.png");

struct SceneState {
	window: Arc<Window>,
	/// Dialogs of the desktop belong to it.
	_window_name: WindowName,
	/// Frames left to draw even if nothing else happens.
	settle_frames: u8,
	/// A key like Shift that is held, as long as nothing else was pressed at the same time.
	lone_modifier: Option<String>,
	is_fullscreen: bool,
	is_mouse_hidden: bool,
	visibility: Visibility,
	request: Option<WindowRequest>,
	start: Instant,
	/// What the icon in the tray shows. There's none without this.
	tray: Option<TrayState>,
	is_tray_ready: bool,
	had_tray: bool,
	/// The person told the desktop that they don't want to be disturbed.
	is_desktop_quiet: bool,
	/// The first time that we're online is the start of everything, and later ones are not.
	was_online: bool,
	viewport: Vec2,
	theme: Theme,

	logo_128: Option<TextureHandle>,
	page_id: PageId,

	net: NetHandle,
	store: Store,
	images: Images,
	videos: Videos,
	login: LoginState,
	chat: ChatState,
}

pub struct MainScene {
	ui: UiContext,
	state: SceneState,
}

impl MainScene {
	pub fn new(
		window: Arc<Window>,
		wake: EventLoopProxy<()>,
		visibility: Visibility,
		scale_factor: f32,
		viewport: Vec2,
	) -> Self {
		rust_i18n::set_locale("en");

		let theme = theme_dark();

		let window_name = WindowName::new(&window);
		let net = net::spawn(window_name.as_str().to_owned(), {
			let (window, visibility) = (Arc::clone(&window), visibility.clone());
			move || {
				if visibility.is_shown() {
					window.request_redraw();
				}
				let _ = wake.send_event(());
			}
		});

		#[cfg(target_os = "linux")]
		file_drop::watch(&window, net.event_sender());

		let mut ui = UiContext::new(
			Box::new(WinitPlatformInteractions::new(Arc::clone(&window))),
			scale_factor,
			viewport,
		);
		ui.color_text_cursor = theme.text_primary;
		ui.color_focus = theme.brand_primary;
		ui.color_text_select = theme.border_color_focus;

		// Ok let's try this as an experiment
		ui.act_on_press = true;

		const TWEMOJI_COLR: &[u8] = include_bytes!("../assets/fonts/TwemojiCOLRv0.trimmed.ttf");
		// const NOTO_COLOR_EMOJI: &[u8] = include_bytes!("../assets/fonts/NotoColorEmoji.trimmed.ttf");
		const IBM_PLEX_SANS: &[u8] = include_bytes!("../assets/fonts/IBMPlexSans-VariableFont_wdth,wght.ttf");
		const IBM_PLEX_SANS_ITALIC: &[u8] =
			include_bytes!("../assets/fonts/IBMPlexSans-Italic-VariableFont_wdth,wght.ttf");
		const BRICOLAGE_GROTESQUE: &[u8] = include_bytes!("../assets/fonts/BricolageGrotesque-ExtraBold.trimmed.ttf");
		const PHOSPHOR_FILL_ICONS: &[u8] = include_bytes!("../assets/fonts/Phosphor-Fill.trimmed.ttf");
		const PHOSPHOR_BOLD_ICONS: &[u8] = include_bytes!("../assets/fonts/Phosphor-Bold.trimmed.ttf");
		ui.register_font(Arc::new(TWEMOJI_COLR));
		// ui.register_font(Arc::new(NOTO_COLOR_EMOJI));
		ui.register_font(Arc::new(IBM_PLEX_SANS));
		ui.register_font(Arc::new(IBM_PLEX_SANS_ITALIC));
		ui.register_font(Arc::new(BRICOLAGE_GROTESQUE));
		ui.register_font(Arc::new(PHOSPHOR_FILL_ICONS));
		ui.register_font(Arc::new(PHOSPHOR_BOLD_ICONS));

		Self {
			ui,
			state: SceneState {
				window,
				_window_name: window_name,
				settle_frames: SETTLE_FRAMES,
				lone_modifier: None,
				is_fullscreen: false,
				is_mouse_hidden: false,
				visibility,
				request: None,
				start: Instant::now(),
				tray: None,
				is_tray_ready: false,
				had_tray: false,
				is_desktop_quiet: false,
				was_online: false,
				viewport,
				theme,
				logo_128: None,
				page_id: PageId::Login,

				net,
				store: Store::default(),
				images: Images::default(),
				videos: Videos::default(),
				login: LoginState {
					server: Some(initial_server()),
					..LoginState::default()
				},
				chat: ChatState::new(Settings::load()),
			},
		}
	}

	fn interface(state: &mut SceneState, ui: &mut UiContext, renderer: &mut Renderer) -> WidgetReaction {
		state.images.start_frame(ui, renderer);
		while let Some(event) = state.net.next_event() {
			state.settle_frames = SETTLE_FRAMES;
			state.on_event(event, ui, renderer);
		}
		(state.videos).start_frame(ui, renderer, &state.chat.frames());
		if (state.chat.share.as_ref()).is_some_and(Programs::has_changed) {
			state.settle_frames = SETTLE_FRAMES;
		}
		if state.settle_frames > 0 {
			state.settle_frames -= 1;
			ui.request_next_frame();
		}

		let page = match state.page_id {
			PageId::Login => pages::login::login(state, ui, renderer),
			PageId::Chat => pages::chat::chat(state, ui),
		};
		state.update_window();
		state.update_tray();
		page
	}
}

impl Scene for MainScene {
	fn zoom(&self) -> f32 {
		self.state.chat.settings.zoom as f32 / 100.0
	}

	fn on_dropped_file(&mut self, path: PathBuf) {
		self.state.drop_files(&[path]);
	}

	fn on_dragged_file(&mut self, is_there: bool) {
		self.state.chat.is_dragging = is_there;
	}

	fn on_focus(&mut self, is_focused: bool) {
		if !is_focused {
			// Nobody will tell us when it's released.
			self.state.chat.talk_key.press(KeySource::Window, false);
			self.state.chat.hush_key.press(KeySource::Window, false);
			self.state.lone_modifier = None;
		}
	}

	fn on_wake(&mut self, renderer: &mut Renderer) {
		let (state, ui) = (&mut self.state, &mut self.ui);
		while let Some((action, token)) = state.net.next_press() {
			state.use_key(action, KeySource::Desktop, token, ui);
		}
		// Otherwise, that happens when the window is drawn.
		if !state.visibility.is_shown() {
			while let Some(event) = state.net.next_event() {
				state.on_event(event, ui, renderer);
			}
			state.chat.tidy_up();
			state.chat.save_settings();
			state.update_tray();
			state.show_if_needed();
		}
	}

	fn on_close(&mut self) -> bool {
		let state = &mut self.state;
		let start = &state.chat.settings.start;
		if state.page_id == PageId::Chat && state.is_tray_ready && start.tray && start.close_to_tray {
			state.chat.explain_tray(&state.net);
			state.hide();
			return false;
		}
		state.chat.quit(&state.store, &state.net);
		true
	}

	fn take_request(&mut self) -> Option<WindowRequest> {
		self.state.request.take()
	}
}

impl UingApp<KeyEvent> for MainScene {
	fn ui_mut(&mut self) -> &mut UiContext {
		&mut self.ui
	}

	fn on_mouse_button(&mut self, pressed: bool, button: MouseButton) {
		if let Some(name) = keys::name_of_button(button)
			&& self.state.on_button(&mut self.ui, &name, (pressed, false), false)
		{
			return;
		}
		self.state.lone_modifier = None;
		self.ui.on_mouse_button(pressed, button);
	}

	fn on_key_input(&mut self, key_event: &winit::event::KeyEvent) -> bool {
		if self.state.on_key(&mut self.ui, key_event) {
			return true;
		}
		if self.state.on_shortcut(&self.ui, key_event) {
			return true;
		}

		let ui = &mut self.ui;

		'text_input: {
			let text = key_event.text.as_ref().map(|s| s.as_str()).unwrap_or_default();

			let action = match (key_event.state, key_event.logical_key.as_ref()) {
				(ElementState::Pressed, Key::Named(NamedKey::Backspace)) => match ui.modifier_ctrl() {
					true => TextInputAction::DeleteLeftWord,
					false => TextInputAction::DeleteLeftChar,
				},
				(ElementState::Pressed, Key::Named(NamedKey::Delete)) => match ui.modifier_ctrl() {
					true => TextInputAction::DeleteRightWord,
					false => TextInputAction::DeleteRightChar,
				},
				(ElementState::Pressed, Key::Named(NamedKey::ArrowLeft)) => match ui.modifier_ctrl() {
					true => TextInputAction::MoveLeftWord,
					false => TextInputAction::MoveLeftChar,
				},
				(ElementState::Pressed, Key::Named(NamedKey::ArrowRight)) => match ui.modifier_ctrl() {
					true => TextInputAction::MoveRightWord,
					false => TextInputAction::MoveRightChar,
				},
				(ElementState::Pressed, Key::Named(NamedKey::ArrowUp)) => match ui.modifier_ctrl() {
					true => TextInputAction::MoveUpParagraph,
					false => TextInputAction::MoveUpLine,
				},
				(ElementState::Pressed, Key::Named(NamedKey::ArrowDown)) => match ui.modifier_ctrl() {
					true => TextInputAction::MoveDownParagraph,
					false => TextInputAction::MoveDownLine,
				},
				(ElementState::Pressed, Key::Named(NamedKey::Home)) => match ui.modifier_ctrl() {
					true => TextInputAction::MoveTextStart,
					false => TextInputAction::MoveLineStart,
				},
				(ElementState::Pressed, Key::Named(NamedKey::End)) => match ui.modifier_ctrl() {
					true => TextInputAction::MoveTextEnd,
					false => TextInputAction::MoveLineEnd,
				},
				(ElementState::Pressed, Key::Named(NamedKey::Enter)) if ui.modifier_shift() => TextInputAction::NewLine,
				(ElementState::Pressed, Key::Named(NamedKey::Enter)) => TextInputAction::SubmitPress,
				(ElementState::Released, Key::Named(NamedKey::Enter)) => TextInputAction::SubmitRelease,
				(ElementState::Pressed, Key::Named(NamedKey::Tab)) => break 'text_input,
				(ElementState::Pressed, key) => match ui.modifier_ctrl() {
					true => match key {
						Key::Character("a") => TextInputAction::SelectAll,
						Key::Character("c") => TextInputAction::Copy,
						Key::Character("x") => TextInputAction::Cut,
						Key::Character("v") => TextInputAction::Paste,
						_ => break 'text_input,
					},
					// Escape has a text, too, but nobody can see it.
					false if text.chars().all(char::is_control) => break 'text_input,
					false => TextInputAction::Commit,
				},

				_ => break 'text_input,
			};

			if ui.on_text_input_action(action, ui.modifier_shift(), text, None) {
				return true;
			}
		};

		match (key_event.state, key_event.logical_key.as_ref()) {
			(ElementState::Released, Key::Named(NamedKey::Tab)) => {
				if ui.modifier_shift() {
					ui.focus_on_prev();
				} else {
					ui.focus_on_next();
				}
			}
			(state, Key::Named(NamedKey::Enter | NamedKey::Space)) => {
				ui.set_focus_pressed(state == ElementState::Pressed);
			}
			(ElementState::Released, Key::Named(NamedKey::Escape)) => {
				ui.focus_on(None);
			}
			(ElementState::Pressed, Key::Character("c")) if ui.modifier_ctrl() => {
				ui.copy_global_selected_text_to_clipboard();
			}
			(ElementState::Released, Key::Named(NamedKey::F12)) => {
				ui.inspector.toggle();
			}
			_ => return false,
		}

		true
	}

	fn on_redraw(&mut self, renderer: &mut Renderer, viewport: Vec2, scale_factor: f32) {
		subsecond::call(|| {
			self.ui.start_frame();
			{
				self.ui.resize(viewport);

				let state = &mut self.state;
				if state.viewport != viewport {
					state.viewport = viewport;
					state.settle_frames = SETTLE_FRAMES;
				}
				(self.ui).build_interface(renderer, |ui, renderer| Self::interface(state, ui, renderer));

				self.ui.solve_layout(scale_factor);
				self.ui.react();

				self.ui.draw_widgets(renderer, scale_factor);
				self.ui.make_renderer_draw(renderer);
			}
			self.ui.end_frame();
		});
	}
}

/// What to put into the server field: the last one, or the one that was asked for, or the official one.
fn initial_server() -> String {
	let asked_for = std::env::args().nth(1).or_else(|| std::env::var("FLUSTER_SERVER").ok());
	let last = Some(session::load().server).filter(|server| !server.is_empty());
	let server = last.or(asked_for).unwrap_or_else(|| session::DEFAULT_SERVER.to_owned());
	server.trim_start_matches("https://").to_owned()
}

/// Replace what is in a text input. The cursor stays in front of the new text.
fn set_text_input(ui: &mut UiContext, key: WidgetKey, text: &str) {
	if let Some(input) = ui.get_text_input_mut(key.hash()) {
		input.editor.set_text(text);
	}
	ui.request_next_frame();
}

/// The usual keys for the looks of a text.
fn format_for_key(key: &str, ui: &UiContext) -> Option<Format> {
	if !ui.modifier_ctrl() || ui.modifier_alt() {
		return None;
	}
	Some(match (key.to_lowercase().as_str(), ui.modifier_shift()) {
		("b", false) => Format::Bold,
		("i", false) => Format::Italic,
		("u", false) => Format::Underline,
		("e", false) => Format::Code,
		("e", true) => Format::CodeBlock,
		("x", true) => Format::Strikethrough,
		_ => return None,
	})
}

impl SceneState {
	/// Keys that do something in calls, or that are going to.
	fn on_key(&mut self, ui: &mut UiContext, key_event: &KeyEvent) -> bool {
		let is_pressed = key_event.state == ElementState::Pressed;
		let is_escape = key_event.logical_key == Key::Named(NamedKey::Escape);
		if is_escape && is_pressed && self.chat.choosing_key().is_some() {
			self.chat.choose_key(None);
			self.settle_frames = SETTLE_FRAMES;
			return true;
		}
		let is_text = (key_event.text.as_ref()).is_some_and(|text| !text.chars().any(char::is_control));
		let is_plain = !ui.modifier_ctrl() && !ui.modifier_alt() && !ui.modifier_super();
		let is_writing = is_text && is_plain && ui.is_focus_text();
		let name = keys::name_of_key(key_event.physical_key);
		self.on_button(ui, &name, (is_pressed, key_event.repeat), is_writing)
	}

	/// Cover the whole screen if something wants that, and hide the mouse if it's in the way.
	fn update_window(&mut self) {
		let is_fullscreen = self.page_id == PageId::Chat && self.chat.fullscreen.is_some();
		let is_mouse_hidden = is_fullscreen && self.chat.is_mouse_idle();
		if is_fullscreen != self.is_fullscreen {
			self.is_fullscreen = is_fullscreen;
			(self.window).set_fullscreen(is_fullscreen.then_some(Fullscreen::Borderless(None)));
		}
		if is_mouse_hidden != self.is_mouse_hidden {
			self.is_mouse_hidden = is_mouse_hidden;
			self.window.set_cursor_visible(!is_mouse_hidden);
		}
	}

	/// Returns whether this was all it means.
	fn on_button(
		&mut self,
		ui: &mut UiContext,
		name: &str,
		(is_pressed, is_repeat): (bool, bool),
		is_writing: bool,
	) -> bool {
		if self.page_id != PageId::Chat {
			return false;
		}
		let held = Modifiers {
			shift: ui.modifier_shift(),
			ctrl: ui.modifier_ctrl(),
			alt: ui.modifier_alt(),
			meta: ui.modifier_super(),
		};
		let full_name = keys::with_modifiers(name, held);

		// On its own, something like Shift only counts when it's released. Before that, it could still become a capital
		// letter or another shortcut.
		let is_modifier = keys::is_modifier(name);
		let was_alone = is_modifier && !is_pressed && self.lone_modifier.as_deref() == Some(name);
		if !is_repeat {
			let is_alone = is_modifier && is_pressed && self.lone_modifier.is_none();
			self.lone_modifier = is_alone.then(|| name.to_owned());
		}
		let is_used = match is_modifier {
			true => was_alone,
			false => is_pressed && !is_repeat,
		};

		if let Some(action) = self.chat.choosing_key() {
			let chosen = match action {
				_ if action.is_held() => (is_pressed && !is_repeat).then_some(name),
				_ => is_used.then_some(&*full_name),
			};
			if let Some(name) = chosen {
				self.chat.choose_key(Some(name.to_owned()));
				self.settle_frames = SETTLE_FRAMES;
			}
			return is_pressed;
		}

		let toggles = KeyAction::ALL.into_iter().filter(|action| !action.is_held());
		// If the desktop has a key for it, that's the only one.
		let toggles = toggles.filter(|action| self.chat.desktop_key_name(*action).is_none());
		let mut toggles = toggles.filter(|action| self.chat.settings.key(*action) == Some(&full_name));
		if let Some(action) = toggles.next()
			&& (self.chat.calls.current.is_some() || !action.is_for_calls())
			&& !is_writing
		{
			if is_used {
				self.use_key(action, KeySource::Window, None, ui);
			}
			return true;
		}

		if self.chat.settings.key(KeyAction::Hush) == Some(name) && self.chat.calls.current.is_some() {
			(self.chat.hush_key).press(KeySource::Window, is_pressed && !is_writing);
			return !is_writing;
		}
		let sound = &self.chat.settings.sound;
		if !sound.push_to_talk || sound.talk_key.as_deref() != Some(name) {
			return false;
		}
		// Letting go always counts, in case something else got the focus in the meantime.
		(self.chat.talk_key).press(KeySource::Window, is_pressed && !is_writing);
		!is_writing
	}

	/// Do what a key is for. Most of them are for nothing if there is no call.
	fn use_key(&mut self, action: KeyAction, source: KeySource, token: Option<String>, ui: &mut UiContext) {
		if self.page_id == PageId::Chat {
			let is_new = (self.chat).use_key(action, source, &mut self.store, &self.net, ui);
			if is_new && action == KeyAction::Window {
				self.toggle_window(token);
			}
			self.settle_frames = SETTLE_FRAMES;
			if self.visibility.is_shown() {
				self.window.request_redraw();
			}
		}
	}

	fn hide(&mut self) {
		self.chat.fullscreen = None;
		self.chat.save_settings();
		self.request = Some(WindowRequest::Hide);
	}

	/// Hide the window if someone looks at it, and bring it to the front otherwise.
	fn toggle_window(&mut self, token: Option<String>) {
		let is_in_front = self.visibility.is_shown() && self.window.has_focus();
		if !is_in_front {
			self.request = Some(WindowRequest::Show(token));
		} else if self.is_tray_ready {
			self.hide();
		} else {
			self.window.set_minimized(true);
		}
	}

	/// Without a tray, nobody would find the hidden window. Once there was one, it's going to come back.
	fn show_if_needed(&mut self) {
		if self.request.is_none() && !self.had_tray && self.start.elapsed() >= TRAY_PATIENCE {
			self.request = Some(WindowRequest::Show(None));
		}
	}

	fn update_tray(&mut self) {
		let start = &self.chat.settings.start;
		let state = start.tray.then(|| {
			let store = &self.store;
			let guilds = store.guilds.iter().map(|guild| store.guild_unread(guild));
			let (has_unread, mentions) = guilds.fold((false, store.dm_mentions()), |sum, guild| {
				(sum.0 || guild.0, sum.1 + guild.1)
			});
			TrayState {
				is_window_shown: self.visibility.is_shown(),
				has_unread,
				mentions,
				call: (self.chat.calls.current.as_ref())
					.map(|call| (store.channel(call.channel)).map_or(String::new(), |c| store.channel_name(c))),
				is_muted: self.chat.calls.is_muted(),
				is_deaf: self.chat.calls.is_deaf(),
				is_speaking: self.chat.calls.is_speaking(),
			}
		});
		if state != self.tray {
			self.is_tray_ready &= state.is_some();
			self.net.send(net::Command::Tray(state.clone()));
			self.tray = state;
		}
	}

	fn on_tray(&mut self, action: TrayAction, token: Option<String>, ui: &mut UiContext) {
		let action = match action {
			TrayAction::Toggle => return self.toggle_window(token),
			TrayAction::Show => {
				self.request = Some(WindowRequest::Show(token));
				return;
			}
			TrayAction::Hide => return self.hide(),
			TrayAction::Quit => {
				self.chat.quit(&self.store, &self.net);
				self.request = Some(WindowRequest::Quit);
				return;
			}
			TrayAction::Mute => KeyAction::Mute,
			TrayAction::Deafen => KeyAction::Deafen,
			TrayAction::Leave => KeyAction::Leave,
		};
		self.chat.switch(action, &mut self.store, &self.net, ui);
	}

	/// Keys that mean something else here than in other text inputs.
	fn on_shortcut(&mut self, ui: &UiContext, key_event: &KeyEvent) -> bool {
		if key_event.state != ElementState::Pressed {
			return false;
		}
		let is_focused = |key: Option<WidgetKeyHash>| {
			(key.and_then(|key| ui.widgets.get_id_from_key_hash(key))).is_some_and(|id| ui.is_focus_current(id))
		};
		let is_enter = key_event.logical_key == Key::Named(NamedKey::Enter) && !ui.modifier_shift();

		if ui.modifier_ctrl()
			&& let Key::Character(key) = &key_event.logical_key
		{
			let zoom = self.chat.settings.zoom;
			let zoom = match key.as_str() {
				"+" | "=" => zoom_in(zoom),
				"-" => zoom_out(zoom),
				"0" => 100,
				_ => zoom,
			};
			if zoom != self.chat.settings.zoom {
				self.settle_frames = SETTLE_FRAMES;
				self.chat.change_settings(Settings {
					zoom,
					..self.chat.settings.clone()
				});
				return true;
			}
		}

		if self.page_id == PageId::Login {
			if is_enter && ui.is_focus_text() {
				self.login.submit = !key_event.repeat;
				return true;
			}
			return false;
		}

		let chat = &mut self.chat;
		if chat.switcher.is_some() {
			match key_event.logical_key {
				Key::Named(NamedKey::Escape) => {
					chat.switcher = None;
					self.settle_frames = SETTLE_FRAMES;
				}
				Key::Named(NamedKey::ArrowDown) => chat.move_in_switcher(true),
				Key::Named(NamedKey::ArrowUp) => chat.move_in_switcher(false),
				_ if is_enter => {
					if let Some(switcher) = &mut chat.switcher {
						switcher.submit = !key_event.repeat;
					}
				}
				_ => return false,
			}
			return true;
		}
		let is_escape = key_event.logical_key == Key::Named(NamedKey::Escape);
		if is_escape && chat.menu.is_none() && chat.close_file_dialog(&self.net) {
			self.settle_frames = SETTLE_FRAMES;
			return true;
		}
		if chat.has_viewer() && chat.menu.is_none() {
			match key_event.logical_key {
				Key::Named(NamedKey::Escape) => chat.close_viewer(&self.net),
				Key::Named(NamedKey::Space) => chat.toggle_media(),
				Key::Named(NamedKey::ArrowRight | NamedKey::PageDown) => {
					chat.move_in_viewer(true, &self.store, &self.net)
				}
				Key::Named(NamedKey::ArrowLeft | NamedKey::PageUp) => {
					chat.move_in_viewer(false, &self.store, &self.net)
				}
				Key::Character(ref key) if ui.modifier_ctrl() && key == "c" => {
					return !key_event.repeat && chat.copy_from_viewer(&self.net);
				}
				_ => return false,
			}
			self.settle_frames = SETTLE_FRAMES;
			return true;
		}
		if chat.share.is_some() && key_event.logical_key == Key::Named(NamedKey::Escape) {
			chat.share = None;
			self.settle_frames = SETTLE_FRAMES;
			return true;
		}
		if chat.editor.is_some() && key_event.logical_key == Key::Named(NamedKey::Escape) {
			chat.editor = None;
			self.settle_frames = SETTLE_FRAMES;
			return true;
		}
		if chat.has_menu_input() && is_enter {
			chat.submit_menu = !key_event.repeat;
			return true;
		}
		if chat.menu.is_some() && key_event.logical_key == Key::Named(NamedKey::Escape) {
			chat.menu = None;
			self.settle_frames = SETTLE_FRAMES;
			return true;
		}
		if chat.fullscreen.is_some() && key_event.logical_key == Key::Named(NamedKey::Escape) {
			chat.fullscreen = None;
			self.settle_frames = SETTLE_FRAMES;
			return true;
		}
		if chat.settings_page.is_some() && key_event.logical_key == Key::Named(NamedKey::Escape) {
			chat.close_settings();
			return true;
		}
		if chat.settings_page.is_some() && is_enter && ui.is_focus_text() {
			// Whoever has the focus knows what it means.
			chat.submit_setting = !key_event.repeat;
			return true;
		}
		if ui.modifier_ctrl() && key_event.logical_key == Key::Character("f".into()) {
			if chat.channel.is_some() {
				chat.close_settings();
				chat.open_search();
			}
			return true;
		}
		if is_focused(chat.search_key) {
			match key_event.logical_key {
				_ if is_enter => chat.submit_search = !key_event.repeat,
				Key::Named(NamedKey::Escape) => chat.cancel_search = true,
				_ => return false,
			}
			return true;
		}
		if is_escape && is_focused(Some(pages::chat::file_search_key().hash())) {
			chat.stop_file_search();
			self.settle_frames = SETTLE_FRAMES;
			return true;
		}
		if is_enter && is_focused(Some(pages::chat::path_key().hash())) {
			chat.submit_path = !key_event.repeat;
			return true;
		}
		if is_focused(chat.composer_key) {
			match &key_event.logical_key {
				Key::Character(key) if key == "v" && ui.modifier_ctrl() => return self.paste_files(),
				Key::Character(key) if let Some(format) = format_for_key(key, ui) => chat.format = Some(format),
				// A block of code has more than one line.
				_ if is_enter && !ui.modifier_ctrl() && chat.is_writing_code(ui) => return false,
				// Holding the key down must not send the same thing over and over.
				_ if is_enter => chat.submit = !key_event.repeat,
				Key::Named(NamedKey::Escape) => chat.cancel = true,
				Key::Named(NamedKey::ArrowUp) => {
					let content = chat.composer_key.and_then(|key| ui.get_text_input_content(key));
					if content.is_some_and(|text| !text.is_empty()) {
						return false;
					}
					chat.edit_last = true;
				}
				_ => {
					chat.typed = key_event.text.is_some() && !ui.modifier_ctrl();
					return false;
				}
			}
			return true;
		}
		if is_enter && is_focused(chat.invite_key) {
			chat.submit_invite = !key_event.repeat;
			return true;
		}
		if is_enter && is_focused(chat.thread_key) {
			chat.submit_thread = !key_event.repeat;
			return true;
		}
		if !ui.is_focus_text() && key_event.logical_key == Key::Named(NamedKey::Escape) {
			chat.cancel_search = true;
		}
		false
	}

	/// Take files or a picture from the clipboard. Returns whether there was something other than text.
	fn paste_files(&self) -> bool {
		let Some(channel) = self.chat.channel else { return false };
		let Ok(mut clipboard) = arboard::Clipboard::new() else {
			return false;
		};
		// File managers also give the names of the files as text, so this comes first.
		if let Ok(paths) = clipboard.get().file_list()
			&& !paths.is_empty()
		{
			// The lines of the list end with \r\n, and arboard leaves the \r there.
			let paths = (paths.into_iter())
				.map(|path| match path.to_str().and_then(|path| path.strip_suffix('\r')) {
					Some(path) => path.into(),
					None => path,
				})
				.collect::<Vec<PathBuf>>();
			net::add_files(channel, None, &paths, &self.net.event_sender());
			return true;
		}
		if clipboard.get_text().is_ok_and(|text| !text.is_empty()) {
			return false;
		}
		let Ok(image) = clipboard.get_image() else {
			return false;
		};
		self.net.send(net::Command::EncodeImage {
			channel,
			image: net::Image {
				width: image.width as u32,
				height: image.height as u32,
				rgba: image.bytes.into_owned(),
			},
		});
		true
	}

	fn sign_out(&mut self, ui: &mut UiContext) {
		self.page_id = PageId::Login;
		self.store = Store::default();
		self.chat.save_settings();
		self.net.send(net::Command::ListenForKeys(None));
		self.chat = ChatState::new(std::mem::take(&mut self.chat.settings));
		self.chat.is_desktop_quiet = self.is_desktop_quiet;
		ui.focus_on(None);
	}

	/// Put them into the message that is being written.
	fn drop_files(&mut self, paths: &[PathBuf]) {
		self.chat.is_dragging = false;
		if let Some(channel) = self.chat.channel {
			if let Some(folder) = self.chat.open_folder() {
				net::add_files(channel, Some(folder.to_owned()), paths, &self.net.event_sender());
				return;
			}
			// Next to a call, they would be nowhere to be seen without it.
			self.chat.settings.show_voice_chat = true;
			net::add_files(channel, None, paths, &self.net.event_sender());
		}
	}

	fn on_event(&mut self, event: Event, ui: &mut UiContext, renderer: &mut Renderer) {
		match event {
			Event::SignedOut { error } => {
				self.sign_out(ui);
				if !self.visibility.is_shown() {
					// Nothing works until someone signs in again.
					self.request = Some(WindowRequest::Show(None));
				}
				self.login.phase = LoginPhase::Idle;
				self.login.error = error;
			}
			Event::SigningIn => {
				self.login.phase = LoginPhase::Busy;
				self.login.error = None;
			}
			Event::LoginCode { code, url } => self.login.phase = LoginPhase::Browser { code, url },
			Event::LoginNeedsTotp { error } => {
				self.login.phase = LoginPhase::Totp;
				self.login.error = error;
			}
			Event::SignedIn {
				media,
				webapp,
				max_file_size,
			} => {
				self.sign_out(ui);
				self.login.phase = LoginPhase::Idle;
				self.login.error = None;
				self.page_id = PageId::Chat;
				self.chat.media = media;
				self.chat.webapp = webapp;
				self.chat.max_file_size = max_file_size;
				self.chat.search_key = Some(pages::chat::search_key().hash());
				self.chat.invite_key = Some(pages::chat::invite_key().hash());
				self.chat.thread_key = Some(pages::chat::thread_key().hash());
				self.chat.listen_for_keys(&self.net);
				self.chat.send_transfer_settings(&self.net);
			}
			// The network thread turns this one into a SignedOut.
			Event::SessionExpired => {}

			Event::Devices(devices) => {
				if let Some(page) = &mut self.chat.settings_page {
					page.devices = Some(devices);
				}
			}
			Event::CameraTestFailed(error) => self.chat.on_camera_test_failed(&error),
			Event::DesktopKeys(keys) => self.chat.desktop_keys = Some(keys),
			Event::DesktopQuiet(is_quiet) => {
				self.is_desktop_quiet = is_quiet;
				self.chat.is_desktop_quiet = is_quiet;
			}
			Event::TrayReady(is_ready) => {
				self.is_tray_ready = is_ready && self.tray.is_some();
				self.had_tray |= self.is_tray_ready;
				if !is_ready {
					// Look again when it should be there.
					(self.net).send(net::Command::TickIn(TRAY_PATIENCE.saturating_sub(self.start.elapsed())));
				}
			}
			Event::Tray(action, token) => self.on_tray(action, token, ui),
			Event::ShowWindow(token) => self.request = Some(WindowRequest::Show(token)),
			Event::SoundPicked(event, result) => self.chat.on_sound_picked(event, result, &self.net),
			Event::LoginPlace { in_wallet, error } => self.chat.login_place = Some((in_wallet, error)),
			Event::Bots(answer) => self.chat.bots.on_answer(answer, ui),

			Event::Ping(time) => self.chat.ping = Some(time),
			Event::Resumed => {
				self.chat.connection = Connection::Online;
				self.images.retry_failed();
			}
			Event::Disconnected { reason, retrying } => match self.page_id {
				PageId::Login => {
					self.login.error = Some(format!("{}\n({reason})", rust_i18n::t!("login.unreachable")));
				}
				PageId::Chat if retrying => self.chat.connection = Connection::Reconnecting,
				PageId::Chat => {
					self.chat.connection = Connection::Offline;
					self.chat.show_toast(reason, &self.net);
				}
			},
			Event::Update(update) => {
				self.chat.before_update(&update, &self.store, &self.net);
				if matches!(update, net::types::Update::Ready(_)) {
					self.images.retry_failed();
				}
				let is_ready = matches!(update, net::types::Update::Ready(_));
				let message = match &update {
					net::types::Update::MessageCreate(message) => Some(message.clone()),
					_ => None,
				};
				self.store.apply(update);
				if let Some(message) = message {
					let is_focused = self.visibility.is_shown() && self.window.has_focus();
					(self.chat).notify(&message, &self.store, &self.net, is_focused);
				}
				self.chat.after_update(&self.store, &self.net);
				self.chat.go_on_with_start(&mut self.store, &self.net, ui);
				if is_ready && !std::mem::replace(&mut self.was_online, true) {
					self.chat.start(&mut self.store, &self.net, ui);
				}
			}

			Event::Messages { channel, page, result } => {
				self.store.add_page(channel, page, result);
				if matches!(page, Page::After(_)) {
					self.chat.on_newer_messages(&self.store);
				}
			}
			Event::SendProgress {
				channel,
				nonce,
				sent,
				total,
			} => self.store.set_progress(channel, &nonce, (sent, total)),
			Event::SearchResults { id, mut result } => {
				if let Ok(results) = &mut result {
					self.store.add_threads(None, std::mem::take(&mut results.threads));
				}
				self.chat.on_search_results(id, result);
			}
			Event::Dragging(is_there) => self.chat.is_dragging = is_there,
			Event::Dropped(paths) => self.drop_files(&paths),
			Event::Files { channel, folder, files } => match folder {
				Some(folder) => self.chat.add_uploads(channel, &folder, files, &self.net),
				None => self.chat.add_files(channel, files, &self.net),
			},
			Event::ChannelFiles {
				channel,
				is_change,
				result,
			} => self.chat.on_channel_files(channel, is_change, result, &self.net),
			Event::Transfers(transfers) => self.chat.on_transfers(transfers, &self.net),
			Event::Uploaded {
				channel,
				is_last,
				replaced,
			} => (self.chat).on_uploaded(channel, is_last, replaced, &self.store, &self.net),
			Event::FileGone { channel, message } => self.chat.on_file_missing(channel, message, &self.store, &self.net),
			Event::FolderPicked(folder) => {
				let mut settings = self.chat.settings.clone();
				settings.transfers.folder = Some(folder);
				self.chat.change_settings(settings);
				self.chat.send_transfer_settings(&self.net);
			}
			Event::Looked(id, result) => {
				if let Some((url, page)) = self.chat.on_looked(id, result, &self.net) {
					self.images.add(ui, renderer, url, Some(page));
				}
			}
			Event::Saved(result) => self.chat.on_saved(result),
			Event::SavedOne { message, is_saved } => self.chat.on_saved_one(message, is_saved, &self.net),
			Event::Mentions(result) => self.chat.on_mentions(result),
			Event::NotificationUsed {
				channel,
				message,
				action,
				token,
			} => {
				if matches!(action, NotificationAction::Open | NotificationAction::AnswerCall) {
					self.request = Some(WindowRequest::Show(token));
				}
				(self.chat).on_notification(channel, message, action, &mut self.store, &self.net, ui);
			}
			Event::Voice(session, event) => self.chat.on_voice(session, event, &self.net),
			Event::Sent { channel, nonce, result } => {
				self.chat.on_sent(channel, &nonce, &result, &self.store, &self.net);
				self.store.finish_sending(channel, &nonce, result);
			}
			Event::DmOpened(channel) => {
				let id = channel.id;
				self.store.add_dm(channel);
				self.chat.open_channel(id, &mut self.store, ui);
			}
			Event::ThreadCreated(result) => self.chat.on_thread_created(result, &mut self.store, &self.net, ui),
			Event::OldThreads { parent, result } => self.chat.on_old_threads(parent, result, &mut self.store),
			Event::InviteAccepted => self.chat.joined_community(&self.net),
			Event::Image { url, image } => self.images.add(ui, renderer, url, image),
			Event::InviteReady(code) => self.chat.on_invite(&code, &self.net, ui),
			Event::Error(message) | Event::Done(message) => self.chat.show_toast(message, &self.net),
			Event::Tick => {}
		}
	}
}
