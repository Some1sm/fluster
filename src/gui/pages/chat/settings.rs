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
//! The settings page. It covers everything next to the list of communities.

use std::time::Duration;

use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetId, WidgetKey, WidgetReaction,
	components::{ButtonColors, ToggleSwitchColors},
	glam::{Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{Action, View, sidebar, voice};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon, phosphor_icon_bold},
			label::Label,
			slider::{loudness, slider},
		},
		keys,
		theme::*,
	},
	net::{
		desktop::DesktopKeys,
		types::{Id, Status, channel_type},
	},
	settings::{
		Codec, KeyAction, MAX_BITRATE, MAX_NOISE_STRENGTH, MAX_TALK_RELEASE, MAX_VOLUME, MAX_ZOOM, MIN_BITRATE,
		MIN_ZOOM, NoiseFilter, Settings, SharedSound, SoundEvent, SoundSettings, VoiceMode,
	},
	voice::{CameraTest, Devices, SoundTest, StreamId, TestPhase, sounds::Player},
};

mod bots;
mod transfers;
mod writing;
pub use bots::{BotAction, Bots};

const NAVIGATION_WIDTH: f32 = 240.0;
const MAX_CONTENT_WIDTH: f32 = 640.0;
const ZOOM_STEP: u32 = 10;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Section {
	#[default]
	Account,
	Voice,
	Screen,
	Keys,
	Notifications,
	Sounds,
	Writing,
	Transfers,
	Appearance,
	Start,
	Bots,
}

/// A list that can be opened to pick something.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Picker {
	Microphone,
	Speakers,
	Camera,
	Community,
	MusicChannel,
	MusicRole,
	StartChannel,
}

impl Picker {
	pub fn is_device(self) -> bool {
		matches!(self, Self::Microphone | Self::Speakers | Self::Camera)
	}
}

/// Everything here stops when the page is closed.
#[derive(Default)]
pub struct SettingsPage {
	pub section: Section,
	/// Unknown until the answer is there.
	pub devices: Option<Devices>,
	pub open_picker: Option<Picker>,
	pub sound_test: SoundTest,
	/// The next key is going to do this.
	pub choosing_key: Option<KeyAction>,
	pub speaker_test: Option<Player>,
	pub speaker_problem: Option<String>,
	pub camera_test: Option<CameraTest>,
	pub camera_problem: Option<String>,
	/// Whether there's a file for that. It's looked up when a section is opened.
	pub starts_with_desktop: bool,
}

impl SettingsPage {
	/// Turn off everything that listens, looks or makes noise.
	pub fn stop_tests(&mut self) {
		self.sound_test = SoundTest::default();
		self.choosing_key = None;
		self.speaker_test = None;
		self.speaker_problem = None;
		self.camera_test = None;
		self.camera_problem = None;
	}

	/// Go on with the tests, and end the ones that are over.
	pub fn start_frame(&mut self, settings: &Settings) {
		if self.section == Section::Voice {
			self.sound_test.update(&settings.sound);
		}
		self.speaker_test.take_if(|player| player.is_over());
	}
}

pub fn settings(view: &View, ui: &mut UiContext, page: &SettingsPage) -> WidgetReaction {
	let theme = view.theme;
	let frame = (ui.build_widget(wk!())).size_fill().flex_row(0.0).build();

	let navigation = (ui.build_widget(wk!()))
		.size_wh(fixed(NAVIGATION_WIDTH), FILL)
		.flex_col(SPACING_1)
		.pad_all(SPACING_3)
		.build();
	{
		let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
		let title = ui.build_widget(wk!()).size_hug_round().pad_all(SPACING_2_5).build();
		let text = ui.label(wk!(), &t!("settings.title"), &tp).build();
		ui.add_child(title, text);
		ui.add_child(navigation, title);

		let sections = [
			(Section::Account, PhosphorIcon::User, t!("settings.account")),
			(Section::Voice, PhosphorIcon::Microphone, t!("settings.voice")),
			(Section::Screen, PhosphorIcon::Monitor, t!("settings.screen")),
			(Section::Keys, PhosphorIcon::Keyboard, t!("keys.title")),
			(Section::Notifications, PhosphorIcon::Bell, t!("settings.notifications")),
			(Section::Sounds, PhosphorIcon::SpeakerHigh, t!("sounds.title")),
			(Section::Writing, PhosphorIcon::TextAa, t!("writing.title")),
			(Section::Transfers, PhosphorIcon::Swap, t!("transfers.title")),
			(Section::Appearance, PhosphorIcon::Palette, t!("settings.appearance")),
			(Section::Start, PhosphorIcon::Browser, t!("start.title")),
			(Section::Bots, PhosphorIcon::Robot, t!("bots.title")),
		];
		for (i, (section, icon, name)) in sections.into_iter().enumerate() {
			let is_open = page.section == section;
			let row = choice_row(view, ui, wk!(i), Mark::Icon(icon), &name, is_open);
			if row.l_clicked() && !is_open {
				view.act(Action::OpenSettings(section));
			}
			ui.add_child(navigation, row);
		}

		let version = concat!("Fluster ", env!("CARGO_PKG_VERSION"));
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let holder = ui.build_widget(wk!()).size_hug_round().pad_all(SPACING_2_5).build();
		let version = ui.label(wk!(), version, &tp).build();
		ui.add_child(holder, version);
		ui.add_child(navigation, holder);

		if let Some(panel) = voice::panel(view, ui) {
			let space = ui.build_widget(wk!()).size_fill().build();
			ui.add_child(navigation, space);
			ui.add_child(navigation, panel);
		}
	}
	ui.add_child(frame, navigation);

	let main = (ui.build_widget(wk!()))
		.color(theme.background_secondary_lighter)
		.size_fill()
		.flex_col(0.0)
		.clip_content()
		.build();
	{
		super::banners(view, ui, main.id());
		if let Some(incoming) = voice::incoming(view, ui) {
			ui.add_child(main, incoming);
		}

		// Each section has a place of its own, so that it starts at its top.
		let key = wk!(page.section as usize);
		let width = (ui.widgets.get_from_key_hash(key.hash())).map(|widget| widget.solved_rect().size.x);
		let area = (ui.build_widget(key))
			.size_fill()
			.pad_hv(SPACING_8, SPACING_6)
			.clip_content()
			.scrollable()
			.build();
		match width.filter(|width| *width > 0.0) {
			Some(width) => {
				let width = (width - 2.0 * SPACING_8 - SPACING_10).clamp(200.0, MAX_CONTENT_WIDTH);
				let column = (ui.build_widget(wk!(page.section as usize)))
					.size_wh(fixed(width), HUG_ROUND)
					.flex_col(SPACING_4)
					.build();
				let content = Content {
					view,
					page,
					width,
					column: column.id(),
				};
				match page.section {
					Section::Account => content.account(ui),
					Section::Voice => content.voice(ui),
					Section::Screen => content.screen(ui),
					Section::Keys => content.keys(ui),
					Section::Notifications => content.notifications(ui),
					Section::Sounds => content.sounds(ui),
					Section::Writing => content.writing(ui),
					Section::Transfers => content.transfers(ui),
					Section::Appearance => content.appearance(ui),
					Section::Start => content.start(ui),
					Section::Bots => content.bots(ui),
				}
				ui.add_child(area, column);
			}
			// It's known in the next frame.
			None => ui.request_next_frame(),
		}

		// It stays in the corner while the rest scrolls.
		let holder = ui.build_widget(wk!()).size_fill().build();
		ui.add_child(holder, area);
		let corner = (ui.build_widget(wk!()))
			.size_hug_round()
			.pad_all(SPACING_4)
			.anchorigin(Anchor::TOP_RIGHT)
			.build();
		let close = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::X))
			.build(ui, theme, wk!());
		if close.l_clicked() {
			view.act(Action::CloseSettings);
		}
		ui.add_child(corner, close);
		ui.add_child(holder, corner);
		ui.add_child(main, holder);
	}
	ui.add_child(frame, main);
	frame
}

/// What is in front of a line.
enum Mark {
	None,
	Icon(PhosphorIcon),
	Dot(u32),
}

/// A line that can be picked.
fn choice_row(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	mark: Mark,
	name: &str,
	is_chosen: bool,
) -> WidgetReaction {
	let theme = view.theme;
	let regular = match is_chosen {
		true => theme.background_modifier_selected,
		false => TRANSPARENT_BLACK,
	};
	let colors = ButtonColors {
		regular: (regular, TRANSPARENT_BLACK),
		hovered: (theme.background_modifier_hover, TRANSPARENT_BLACK),
		pressed: (theme.background_modifier_selected, TRANSPARENT_BLACK),
	};
	let row = (ui.btn_box(key, colors))
		.size_wh(FILL, HUG_ROUND)
		.pad_hv(SPACING_2_5, SPACING_2)
		.border_radius(Vec4::splat(RADIUS_MD))
		.flex_row(SPACING_2_5)
		.clip_content()
		.focusable()
		.build();
	let color = match is_chosen {
		true => theme.text_primary,
		false => theme.text_secondary,
	};
	match mark {
		Mark::None => {}
		Mark::Icon(icon) => {
			let icon = phosphor_icon(ui, wk!([key]), icon, 18.0, color).center().build();
			ui.add_child(row, icon);
		}
		Mark::Dot(color) => {
			let dot = (ui.build_widget(wk!([key])))
				.size_fixed(10.0, 10.0)
				.border_radius(Vec4::splat(5.0))
				.color(color)
				.center()
				.build();
			ui.add_child(row, dot);
		}
	}
	let name = (ui.label(wk!([key]), name, &theme.tp_regular(FONT_SIZE_SM).color(color)))
		.not_selectable()
		.center()
		.build();
	ui.add_child(row, name);
	row
}

/// The right side of the page, from top to bottom.
struct Content<'a> {
	view: &'a View<'a>,
	page: &'a SettingsPage,
	width: f32,
	column: WidgetId,
}

impl Content<'_> {
	fn theme(&self) -> &Theme {
		self.view.theme
	}

	fn settings(&self) -> &Settings {
		&self.view.chat.settings
	}

	/// Apply a change. It's ignored if it doesn't change anything.
	fn change(&self, change: impl FnOnce(&mut Settings)) {
		let mut settings = self.settings().clone();
		change(&mut settings);
		if settings != *self.settings() {
			self.view.act(Action::ChangeSettings(Box::new(settings)));
		}
	}

	fn title(&self, ui: &mut UiContext, key: WidgetKey, text: &str) {
		let tp = (self.theme().tp_regular(20.0)).font_weight(FontWeight::SEMI_BOLD);
		let text = ui.label(key, text, &tp).build();
		ui.add_child(self.column, text);
	}

	fn heading(&self, ui: &mut UiContext, key: WidgetKey, text: &str) {
		let tp = (self.theme().tp_regular(FONT_SIZE_SM)).font_weight(FontWeight::SEMI_BOLD);
		let text = ui.label(key, text, &tp).build();
		ui.add_child(self.column, text);
	}

	fn note(&self, ui: &mut UiContext, key: WidgetKey, text: &str, color: u32) {
		let tp = self.theme().tp_regular(FONT_SIZE_SM).color(color).multiline();
		let text = ui.label(key, text, &tp).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(self.column, text);
	}

	/// A line between two groups.
	fn divider(&self, ui: &mut UiContext, key: WidgetKey) {
		let line = (ui.build_widget(key))
			.size_wh(FILL, fixed(1.0))
			.color(self.theme().background_modifier_accent)
			.build();
		ui.add_child(self.column, line);
	}

	/// Something that is on or off. Clicking anywhere on it switches it.
	fn switch(&self, ui: &mut UiContext, key: WidgetKey, name: &str, about: &str, is_on: bool) -> bool {
		let theme = self.theme();
		let row = (ui.build_widget(key))
			.size_wh(FILL, HUG_ROUND)
			.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
			.clickable()
			.build();
		let labels = (ui.build_widget(wk!([key])))
			.size_wh(fixed(self.width - 60.0), HUG_ROUND)
			.flex_col(SPACING_1)
			.build();
		let name = (ui.label(wk!([key]), name, &theme.tp_regular(FONT_SIZE_SM)))
			.not_selectable()
			.build();
		ui.add_child(labels, name);
		if !about.is_empty() {
			let tp = (theme.tp_regular(FONT_SIZE_XS)).color(theme.text_tertiary).multiline();
			let about = (ui.label(wk!([key]), about, &tp))
				.not_selectable()
				.size_wh(FILL, HUG_ROUND)
				.build();
			ui.add_child(labels, about);
		}
		ui.add_child(row, labels);

		let background = match is_on {
			true => theme.brand_primary,
			false => theme.background_tertiary_hover,
		};
		let colors = ToggleSwitchColors {
			border: background,
			bg: background,
			off: theme.text_tertiary,
			on: WHITE,
		};
		let mut is_on = is_on;
		let holder = (ui.build_widget(wk!([key])))
			.size_fixed(32.0, 16.0)
			.anchorigin(Anchor::CENTER_RIGHT)
			.build();
		let switch = ui.toggle_switch(wk!([key]), colors, &mut is_on);
		ui.add_child(holder, switch);
		ui.add_child(row, holder);
		ui.add_child(self.column, row);
		is_on != (row.l_clicked() && !switch.l_clicked())
	}

	fn volume(&self, ui: &mut UiContext, key: WidgetKey, name: &str, value: u32) -> u32 {
		self.number(ui, key, name, value, (0, MAX_VOLUME), 5, |value| format!("{value} %"))
	}

	/// A number that can be dragged.
	#[allow(clippy::too_many_arguments)]
	fn number(
		&self,
		ui: &mut UiContext,
		key: WidgetKey,
		name: &str,
		value: u32,
		range: (u32, u32),
		step: u32,
		show: impl Fn(u32) -> String,
	) -> u32 {
		let theme = self.theme();
		let mut value = value;
		let group = (ui.build_widget(key))
			.size_wh(FILL, HUG_ROUND)
			.flex_col(SPACING_1)
			.build();
		let slider = slider(ui, theme, wk!([key]), self.width, &mut value, range, step);
		let labels = ui.build_widget(wk!([key])).size_wh(FILL, HUG_ROUND).build();
		let tp = theme.tp_regular(FONT_SIZE_SM);
		let name = ui.label(wk!([key]), name, &tp).build();
		ui.add_child(labels, name);
		let number = (ui.label(wk!([key]), &show(value), &tp.color(theme.text_tertiary)))
			.anchorigin(Anchor::CENTER_RIGHT)
			.build();
		ui.add_child(labels, number);
		ui.add_child(group, labels);
		ui.add_child(group, slider);
		ui.add_child(self.column, group);
		value
	}

	/// A few choices next to each other. Returns the chosen one.
	fn choices<T: Copy + PartialEq>(
		&self,
		ui: &mut UiContext,
		key: WidgetKey,
		name: &str,
		choices: &[(T, &str)],
		chosen: T,
	) -> T {
		let mut chosen = chosen;
		let row = (ui.build_widget(key))
			.size_wh(FILL, HUG_ROUND)
			.flex_row(SPACING_2)
			.build();
		let count = choices.len() as f32;
		let width = ((self.width - (count - 1.0) * SPACING_2) / count).floor();
		let before = chosen;
		for (i, (choice, label)) in choices.iter().enumerate() {
			let style = match *choice == before {
				true => ButtonStyle::Primary,
				false => ButtonStyle::Secondary,
			};
			let button = (ButtonBuilder::new())
				.style(style)
				.size(ButtonSize::Small)
				.width(fixed(width))
				.label(Some(label))
				.build(ui, self.theme(), wk!([key], i));
			if button.l_clicked() {
				chosen = *choice;
			}
			ui.add_child(row, button);
		}
		self.heading(ui, wk!([key]), name);
		ui.add_child(self.column, row);
		chosen
	}

	/// A list with the chosen one on top. The choices show up below it. Returns the one that was picked.
	///
	/// The first choice always is `None`: to leave it to the computer, for example. There has to be a community, so that
	/// list only has the ones that exist.
	fn picker(
		&self,
		ui: &mut UiContext,
		key: WidgetKey,
		picker: Picker,
		automatic: &str,
		choices: &[(&str, &str)],
		chosen: Option<&str>,
	) -> Option<Option<String>> {
		let theme = self.theme();
		let is_open = self.page.open_picker == Some(picker);
		let group = (ui.build_widget(key))
			.size_wh(FILL, HUG_ROUND)
			.flex_col(0.0)
			.color(theme.form_surface_background)
			.border(
				theme.background_modifier_accent,
				Vec4::splat(1.0),
				Vec4::splat(RADIUS_LG),
			)
			.build();

		let found = choices.iter().find(|(id, _)| Some(*id) == chosen);
		let missing = match picker.is_device() {
			true => t!("settings.device_missing"),
			false => t!("settings.choice_missing"),
		};
		let shown = match (chosen, found) {
			(None, _) => automatic,
			(_, Some((_, name))) => name,
			// Until the list is there, nobody knows.
			_ if picker.is_device() && self.page.devices.is_none() => "…",
			_ => &missing,
		};
		let colors = ButtonColors {
			regular: (TRANSPARENT_BLACK, TRANSPARENT_BLACK),
			hovered: (theme.background_modifier_hover, TRANSPARENT_BLACK),
			pressed: (theme.background_modifier_hover, TRANSPARENT_BLACK),
		};
		let head = (ui.btn_box(wk!([key]), colors))
			.size_wh(FILL, HUG_ROUND)
			.pad_hv(SPACING_4, SPACING_2_5)
			.border_radius(Vec4::splat(RADIUS_LG))
			.clip_content()
			.focusable()
			.build();
		let name = (ui.label(wk!([key]), shown, &theme.tp_regular(FONT_SIZE_SM)))
			.not_selectable()
			.center_left()
			.build();
		ui.add_child(head, name);
		let caret = (phosphor_icon(ui, wk!([key]), PhosphorIcon::CaretDown, 14.0, theme.text_tertiary))
			.anchorigin(Anchor::CENTER_RIGHT)
			.build();
		ui.add_child(head, caret);
		if head.l_clicked() {
			self.view.act(Action::OpenPicker((!is_open).then_some(picker)));
		}
		ui.add_child(group, head);
		ui.add_child(self.column, group);
		if !is_open {
			return None;
		}

		let mut picked = None;
		let list = (ui.build_widget(wk!([key])))
			.size_wh(FILL, HUG_ROUND)
			.flex_col(0.0)
			.pad_all(SPACING_1)
			.build();
		let all = std::iter::once((None, automatic)).chain(choices.iter().map(|(id, name)| (Some(*id), *name)));
		for (i, (id, name)) in all.skip(usize::from(picker == Picker::Community)).enumerate() {
			let row = choice_row(self.view, ui, wk!([key], i), Mark::None, name, id == chosen);
			if id == chosen {
				let check = (phosphor_icon_bold(ui, wk!([key], i), PhosphorIcon::Check, 16.0, theme.text_primary))
					.center()
					.build();
				ui.add_child(row, check);
			}
			if row.l_clicked() {
				picked = Some(id.map(str::to_owned));
				self.view.act(Action::OpenPicker(None));
			}
			ui.add_child(list, row);
		}
		ui.add_child(group, list);
		picked
	}

	fn button(&self, ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, label: &str, action: Action) {
		let button = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.size(ButtonSize::Small)
			.icon_start(Some(icon))
			.label(Some(label))
			.build(ui, self.theme(), key);
		if button.l_clicked() {
			self.view.act(action);
		}
		ui.add_child(self.column, button);
	}

	fn account(&self, ui: &mut UiContext) {
		let (view, theme) = (self.view, self.theme());
		let me = &view.store.me;
		self.title(ui, wk!(), &t!("settings.account"));

		let person = ui.build_widget(wk!()).size_hug_round().flex_row(SPACING_4).build();
		{
			let picture = sidebar::user_avatar(view, ui, wk!(), me.id, me.display_name(), 64.0);
			ui.add_child(person, picture);
			let labels = ui.build_widget(wk!()).size_hug_round().flex_col(0.0).center().build();
			let tp = theme.tp_regular(18.0).font_weight(FontWeight::SEMI_BOLD);
			let name = ui.label(wk!(), me.display_name(), &tp).build();
			ui.add_child(labels, name);
			let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
			let username = ui.label(wk!(), &me.username, &tp).build();
			ui.add_child(labels, username);
			ui.add_child(person, labels);
		}
		ui.add_child(self.column, person);

		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("settings.status"));
		let list = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.flex_col(SPACING_1)
			.build();
		for (i, status) in Status::ALL.into_iter().enumerate() {
			let is_chosen = view.store.status == status;
			let mark = Mark::Dot(status_color(theme, status));
			let row = choice_row(view, ui, wk!(i), mark, &status_name(status), is_chosen);
			if row.l_clicked() && !is_chosen {
				view.act(Action::SetStatus(status));
			}
			ui.add_child(list, row);
		}
		ui.add_child(self.column, list);
		if view.store.status == Status::DoNotDisturb {
			self.note(ui, wk!(), &t!("settings.busy_about"), theme.text_tertiary);
		}

		self.divider(ui, wk!());
		self.note(ui, wk!(), &t!("settings.website_about"), theme.text_tertiary);
		let (label, url) = (t!("settings.website"), view.chat.webapp.clone());
		self.button(ui, wk!(), PhosphorIcon::Browser, &label, Action::OpenUrl(url));

		if let Some((in_wallet, problem)) = &view.chat.login_place {
			self.divider(ui, wk!());
			self.heading(ui, wk!(), &t!("login.place"));
			let (about, label) = match in_wallet {
				true => (t!("login.in_wallet"), t!("login.use_file")),
				false => (t!("login.in_file"), t!("login.use_wallet")),
			};
			self.note(ui, wk!(), &about, theme.text_tertiary);
			if let Some(problem) = problem {
				self.note(ui, wk!(), problem, theme.status_danger);
			}
			let action = Action::KeepLogin { in_wallet: !in_wallet };
			self.button(ui, wk!(), PhosphorIcon::Key, &label, action);
		}

		self.divider(ui, wk!());
		// The first click only asks.
		let (label, action) = match view.chat.confirm_sign_out {
			true => (t!("chat.sign_out_confirm"), Action::SignOut),
			false => (t!("chat.sign_out"), Action::AskToSignOut),
		};
		self.button(ui, wk!(), PhosphorIcon::SignOut, &label, action);
	}

	fn voice(&self, ui: &mut UiContext) {
		let theme = self.theme();
		let sound = &self.settings().sound;
		let nothing = Devices::default();
		let devices = self.page.devices.as_ref().unwrap_or(&nothing);
		self.title(ui, wk!(), &t!("settings.voice"));

		self.heading(ui, wk!(), &t!("settings.microphone"));
		let choices: Vec<_> = (devices.microphones.iter())
			.map(|device| (device.id.as_str(), device.name.as_str()))
			.collect();
		let (automatic, chosen) = (t!("settings.default_device"), sound.microphone.as_deref());
		if let Some(id) = self.picker(ui, wk!(), Picker::Microphone, &automatic, &choices, chosen) {
			self.change(|settings| settings.use_microphone(id));
		}
		if !choices.is_empty() {
			self.note(ui, wk!(), &t!("settings.each_device"), theme.text_tertiary);
		}
		let label = t!("settings.microphone_volume");
		let volume = self.volume(ui, wk!(), &label, sound.microphone_volume);
		self.change(|settings| settings.sound.microphone_volume = volume);

		self.activation(ui, sound);
		self.sound_test(ui);

		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("settings.speakers"));
		let choices: Vec<_> = (devices.speakers.iter())
			.map(|device| (device.id.as_str(), device.name.as_str()))
			.collect();
		let chosen = sound.speakers.as_deref();
		if let Some(id) = self.picker(ui, wk!(), Picker::Speakers, &automatic, &choices, chosen) {
			self.change(|settings| settings.use_speakers(id));
		}
		let volume = self.volume(ui, wk!(), &t!("settings.speaker_volume"), sound.speaker_volume);
		self.change(|settings| settings.sound.speaker_volume = volume);
		let label = t!("settings.test_speakers");
		self.button(ui, wk!(), PhosphorIcon::SpeakerHigh, &label, Action::TestSpeakers);
		if let Some(problem) = &self.page.speaker_problem {
			self.note(ui, wk!(), problem, theme.status_danger);
		}

		let (name, about) = (t!("settings.level_others"), t!("settings.level_others_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, sound.level_others);
		self.change(|settings| settings.sound.level_others = is_on);
		let show = |percent| match percent {
			0 => t!("settings.ducking_off").into_owned(),
			_ => format!("−{percent} %"),
		};
		let name = t!("settings.ducking");
		let ducking = self.number(ui, wk!(), &name, sound.ducking, (0, 100), 5, show);
		self.change(|settings| settings.sound.ducking = ducking);
		let (name, about) = (t!("settings.comfort_noise"), t!("settings.comfort_noise_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, sound.comfort_noise);
		self.change(|settings| settings.sound.comfort_noise = is_on);

		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("settings.processing"));
		self.noise(ui, sound);
		let (name, about) = (t!("settings.echo"), t!("settings.echo_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, sound.echo_cancellation);
		self.change(|settings| settings.sound.echo_cancellation = is_on);
		let (name, about) = (t!("settings.gain"), t!("settings.gain_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, sound.automatic_gain);
		self.change(|settings| settings.sound.automatic_gain = is_on);
		let (name, about) = (t!("settings.typing"), t!("settings.typing_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, sound.typing_attenuation);
		self.change(|settings| settings.sound.typing_attenuation = is_on);

		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("settings.camera"));
		let choices: Vec<_> = devices
			.cameras
			.iter()
			.map(|name| (name.as_str(), name.as_str()))
			.collect();
		let chosen = self.settings().camera.as_deref();
		let automatic = t!("settings.default_camera");
		if let Some(name) = self.picker(ui, wk!(), Picker::Camera, &automatic, &choices, chosen) {
			self.change(|settings| settings.camera = name);
		}
		self.camera_test(ui);
	}

	/// When the microphone is open.
	fn activation(&self, ui: &mut UiContext, sound: &SoundSettings) {
		let color = self.theme().text_tertiary;
		let has_key = self.view.chat.talk_key_name().is_some();
		let key = self.view.chat.talk_key_name().unwrap_or_else(|| "…".to_owned());
		let about = match (sound.push_to_talk, sound.voice_activation) {
			(false, false) => t!("settings.heard_always"),
			(false, true) => t!("settings.heard_when_speaking"),
			(true, false) => t!("settings.heard_with_key", key => key),
			(true, true) => t!("settings.heard_with_both", key => key),
		};
		self.note(ui, wk!(), &about, self.theme().text_primary);

		let (name, about) = (t!("settings.push_to_talk"), t!("settings.push_to_talk_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, sound.push_to_talk);
		self.change(|settings| settings.sound.push_to_talk = is_on);
		if sound.push_to_talk {
			let is_choosing = self.page.choosing_key == Some(KeyAction::Talk);
			let label = match (&sound.talk_key, is_choosing) {
				(_, true) => t!("settings.press_key"),
				(Some(name), false) => t!("settings.other_key", key => keys::describe(name)),
				(None, false) => t!("settings.choose_key"),
			};
			let action = Action::ChooseKey((!is_choosing).then_some(KeyAction::Talk));
			self.button(ui, wk!(), PhosphorIcon::Microphone, &label, action);
			if !has_key && !is_choosing {
				self.note(ui, wk!(), &t!("settings.no_key"), self.theme().text_warning);
			}
			let show = |time| match time {
				0 => t!("settings.release_at_once").into_owned(),
				_ => format!("{time} ms"),
			};
			let (name, range) = (t!("settings.release"), (0, MAX_TALK_RELEASE));
			let release = self.number(ui, wk!(), &name, sound.talk_release, range, 50, show);
			self.change(|settings| settings.sound.talk_release = release);
			self.keys_everywhere(ui, wk!());
			if self.is_desktop_ready() {
				let text = match self.view.chat.desktop_key_name(KeyAction::Talk) {
					Some(name) => t!("keys.elsewhere", key => name),
					None => t!("keys.none_elsewhere"),
				};
				self.note(ui, wk!(), &text, self.theme().text_tertiary);
			}
		}

		let (name, about) = (t!("settings.voice_activation"), t!("settings.voice_activation_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, sound.voice_activation);
		self.change(|settings| settings.sound.voice_activation = is_on);
		if sound.voice_activation {
			let (automatic, volume, hybrid) = (
				t!("settings.mode_automatic"),
				t!("settings.mode_volume"),
				t!("settings.mode_hybrid"),
			);
			let choices = [
				(VoiceMode::Automatic, &*automatic),
				(VoiceMode::Volume, &*volume),
				(VoiceMode::Hybrid, &*hybrid),
			];
			let mode = self.choices(ui, wk!(), &t!("settings.mode"), &choices, sound.voice_mode);
			self.change(|settings| settings.sound.voice_mode = mode);

			// The bar has to move.
			ui.request_next_frame();
			let heard = self.page.sound_test.state().heard;
			let mut threshold = sound.threshold;
			let knob = (sound.voice_mode != VoiceMode::Automatic).then_some(&mut threshold);
			let bar = loudness(ui, self.theme(), wk!(), self.width, (heard.level, heard.is_sent), knob);
			ui.add_child(self.column, bar);
			self.change(|settings| settings.sound.threshold = threshold);
			let about = match sound.voice_mode {
				VoiceMode::Automatic => t!("settings.mode_automatic_about"),
				VoiceMode::Volume => t!("settings.mode_volume_about"),
				VoiceMode::Hybrid => t!("settings.mode_hybrid_about"),
			};
			self.note(ui, wk!(), &about, color);
		}
	}

	/// Whether the desktop watches the keys, and lets people change them.
	fn is_desktop_ready(&self) -> bool {
		matches!(self.view.chat.desktop_keys, Some(DesktopKeys::Ready(_)))
	}

	/// The keys that the desktop watches.
	fn keys_everywhere(&self, ui: &mut UiContext, key: WidgetKey) {
		let theme = self.theme();
		let (name, about) = (t!("keys.everywhere"), t!("keys.everywhere_about"));
		let is_on = self.switch(ui, key, &name, &about, self.settings().keys.everywhere);
		self.change(|settings| settings.keys.everywhere = is_on);
		match &self.view.chat.desktop_keys {
			None => {}
			Some(DesktopKeys::Waiting) => self.note(ui, wk!([key]), &t!("keys.waiting"), theme.text_tertiary),
			Some(DesktopKeys::Ready(_)) => {
				let label = t!("keys.change");
				(self).button(
					ui,
					wk!([key]),
					PhosphorIcon::Keyboard,
					&label,
					Action::ChangeDesktopKeys,
				);
			}
			Some(DesktopKeys::Failed(problem)) => {
				let text = t!("keys.failed", error => problem);
				self.note(ui, wk!([key]), &text, theme.status_danger);
			}
		}
	}

	fn keys(&self, ui: &mut UiContext) {
		let theme = self.theme();
		self.title(ui, wk!(), &t!("keys.title"));
		let about = match self.is_desktop_ready() {
			true => t!("keys.about_desktop"),
			false => t!("keys.about"),
		};
		self.note(ui, wk!(), &about, theme.text_tertiary);

		let keys = [
			(KeyAction::Mute, t!("keys.mute")),
			(KeyAction::Deafen, t!("keys.deafen")),
			(KeyAction::Camera, t!("keys.camera")),
			(KeyAction::Screen, t!("keys.screen")),
			(KeyAction::Leave, t!("keys.leave")),
			(KeyAction::Hush, t!("keys.hush")),
			(KeyAction::Window, t!("keys.window")),
			(KeyAction::Switcher, t!("keys.switcher")),
			(KeyAction::NextUnread, t!("keys.next_unread")),
			(KeyAction::PreviousUnread, t!("keys.previous_unread")),
		];
		for (i, (action, name)) in keys.into_iter().enumerate() {
			self.key(ui, wk!(i), action, &name);
		}
		self.divider(ui, wk!());
		self.keys_everywhere(ui, wk!());
		self.divider(ui, wk!());
		self.note(ui, wk!(), &t!("keys.talk_about"), theme.text_tertiary);
	}

	/// What something is called, and the key for it.
	fn key(&self, ui: &mut UiContext, key: WidgetKey, action: KeyAction, name: &str) {
		let theme = self.theme();
		let row = ui.build_widget(key).size_wh(FILL, fixed(38.0)).build();
		let labels = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.flex_col(0.0)
			.center_left()
			.build();
		let name = ui.label(wk!([key]), name, &theme.tp_regular(FONT_SIZE_SM)).build();
		ui.add_child(labels, name);
		let from_desktop = self.view.chat.desktop_key_name(action);
		let ours = self.settings().key(action).filter(|_| from_desktop.is_none());
		let is_desktop_ready = self.is_desktop_ready() && action.is_for_desktop();
		if is_desktop_ready && let Some(name) = ours {
			let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
			let text = t!("keys.only_here", key => keys::describe(name));
			let name = ui.label(wk!([key]), &text, &tp).build();
			ui.add_child(labels, name);
		}
		ui.add_child(row, labels);

		let is_choosing = self.page.choosing_key == Some(action);
		let label = match (from_desktop, ours) {
			_ if is_choosing => t!("keys.press"),
			(Some(name), _) => name.into(),
			(None, Some(name)) if !is_desktop_ready => keys::describe(name).into(),
			_ => t!("settings.choose_key"),
		};
		let buttons = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.flex_row(SPACING_2)
			.anchorigin(Anchor::CENTER_RIGHT)
			.build();
		if ours.is_some() && !is_choosing {
			let remove = (ButtonBuilder::new())
				.style(ButtonStyle::GhostMuted)
				.size(ButtonSize::Small)
				.icon_start(Some(PhosphorIcon::X))
				.build(ui, theme, wk!([key]));
			if remove.l_clicked() {
				self.view.act(Action::RemoveKey(action));
			}
			ui.add_child(buttons, remove);
		}
		let choose = (ButtonBuilder::new())
			.style(match is_choosing {
				true => ButtonStyle::Primary,
				false => ButtonStyle::Secondary,
			})
			.size(ButtonSize::Small)
			.width(fixed(200.0))
			.label(Some(&label))
			.build(ui, theme, wk!([key]));
		if choose.l_clicked() {
			// The desktop doesn't take keys from us once it has asked for them. They can only be changed there.
			self.view.act(match is_desktop_ready {
				true => Action::ChangeDesktopKeys,
				false => Action::ChooseKey((!is_choosing).then_some(action)),
			});
		}
		ui.add_child(buttons, choose);
		ui.add_child(row, buttons);
		ui.add_child(self.column, row);
	}

	fn noise(&self, ui: &mut UiContext, sound: &SoundSettings) {
		let (name, about) = (t!("settings.noise"), t!("settings.noise_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, sound.noise_suppression);
		self.change(|settings| settings.sound.noise_suppression = is_on);
		if !sound.noise_suppression {
			return;
		}
		let show = |strength| match strength {
			0 | 1 => t!("settings.strength_low").into_owned(),
			2 => t!("settings.strength_medium").into_owned(),
			3 => t!("settings.strength_high").into_owned(),
			_ => t!("settings.strength_highest").into_owned(),
		};
		let (name, range) = (t!("settings.strength"), (1, MAX_NOISE_STRENGTH));
		let strength = self.number(ui, wk!(), &name, sound.noise_strength, range, 1, show);
		self.change(|settings| settings.sound.noise_strength = strength);

		let (standard, neural) = (t!("settings.noise_standard"), t!("settings.noise_neural"));
		let choices = [(NoiseFilter::Standard, &*standard), (NoiseFilter::Neural, &*neural)];
		let filter = self.choices(ui, wk!(), &t!("settings.noise_filter"), &choices, sound.noise_filter);
		self.change(|settings| settings.sound.noise_filter = filter);
		let about = match sound.noise_filter {
			NoiseFilter::Standard => t!("settings.noise_standard_about"),
			NoiseFilter::Neural => t!("settings.noise_neural_about"),
		};
		self.note(ui, wk!(), &about, self.theme().text_tertiary);
	}

	/// Record something and listen to it.
	fn sound_test(&self, ui: &mut UiContext) {
		let theme = self.theme();
		let state = self.page.sound_test.state();
		if state.phase != TestPhase::Idle {
			ui.request_next_frame();
		}

		self.heading(ui, wk!(), &t!("settings.test_microphone"));
		let buttons = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.flex_row(SPACING_2)
			.build();
		let record = match state.phase {
			TestPhase::Recording => (PhosphorIcon::Stop, t!("settings.stop"), Action::StopTest),
			_ => (PhosphorIcon::Microphone, t!("settings.record"), Action::RecordTest),
		};
		let listen = match state.phase {
			TestPhase::Playing => (PhosphorIcon::Stop, t!("settings.stop"), Action::StopTest),
			_ => (PhosphorIcon::Play, t!("settings.listen"), Action::PlayTest),
		};
		let has_recording = !state.length.is_zero() && state.phase != TestPhase::Recording;
		let shown = std::iter::once(record).chain(has_recording.then_some(listen));
		for (i, (icon, label, action)) in shown.enumerate() {
			let button = (ButtonBuilder::new())
				.style(ButtonStyle::Secondary)
				.size(ButtonSize::Small)
				.icon_start(Some(icon))
				.label(Some(&label))
				.build(ui, theme, wk!(i));
			if button.l_clicked() {
				self.view.act(action);
			}
			ui.add_child(buttons, button);
		}
		ui.add_child(self.column, buttons);

		let color = theme.text_tertiary;
		if let Some(problem) = self.page.sound_test.problem() {
			let text = t!("settings.sound_problem", error => problem);
			self.note(ui, wk!(), &text, theme.status_danger);
		} else if state.is_stuck || state.is_silent {
			self.note(ui, wk!(), &t!("settings.microphone_silent"), theme.text_warning);
		}
		if state.phase == TestPhase::Idle && !has_recording {
			return self.note(ui, wk!(), &t!("settings.test_microphone_about"), color);
		}

		let (start, end, share) = match state.phase {
			TestPhase::Recording => {
				let share = state.length.as_secs_f32() / SoundTest::MAX_LENGTH.as_secs_f32();
				(state.length, SoundTest::MAX_LENGTH, share)
			}
			_ => {
				let share = state.played.as_secs_f32() / state.length.as_secs_f32();
				(state.played, state.length, share)
			}
		};
		const TIME_WIDTH: f32 = 44.0;
		let row = (ui.build_widget(wk!())).size_wh(FILL, HUG_ROUND).build();
		let tp = theme.tp_regular(FONT_SIZE_SM);
		let start = ui.label(wk!(), &clock(start), &tp).center_left().build();
		let end = (ui.label(wk!(), &clock(end), &tp))
			.anchorigin(Anchor::CENTER_RIGHT)
			.build();
		let width = self.width - 2.0 * TIME_WIDTH;
		let bar = (ui.build_widget(wk!()))
			.size_fixed(width, 6.0)
			.color(theme.background_tertiary_hover)
			.border_radius(Vec4::splat(3.0))
			.center()
			.build();
		let filled = (ui.build_widget(wk!()))
			.size_fixed(width * share.clamp(0.0, 1.0), 6.0)
			.color(match state.phase {
				TestPhase::Recording => theme.status_danger,
				_ => theme.brand_primary,
			})
			.border_radius(Vec4::splat(3.0))
			.build();
		ui.add_child(bar, filled);
		ui.add_child(row, start);
		ui.add_child(row, bar);
		ui.add_child(row, end);
		ui.add_child(self.column, row);
		let about = match state.phase {
			TestPhase::Recording => t!("settings.say_something"),
			_ => t!("settings.hear_yourself"),
		};
		self.note(ui, wk!(), &about, color);
	}

	fn camera_test(&self, ui: &mut UiContext) {
		let (view, theme) = (self.view, self.theme());
		let call = view.chat.calls.current.as_ref();
		// Only one program can use the camera, and that includes us.
		let in_call = (call.filter(|call| call.camera)).and_then(|call| {
			let connection = call.connection.clone()?;
			Some(StreamId {
				connection,
				is_screen: false,
			})
		});
		let stream = match (in_call, &self.page.camera_test) {
			(Some(stream), _) => Some(stream),
			(None, Some(_)) => {
				let label = t!("settings.stop");
				self.button(ui, wk!(), PhosphorIcon::Stop, &label, Action::TestCamera(false));
				Some(CameraTest::stream())
			}
			(None, None) => {
				let label = t!("settings.test_camera");
				self.button(ui, wk!(), PhosphorIcon::VideoCamera, &label, Action::TestCamera(true));
				None
			}
		};
		if let Some(problem) = &self.page.camera_problem {
			self.note(ui, wk!(), problem, theme.status_danger);
		}

		let Some(stream) = stream else { return };
		let (max_width, max_height) = (self.width.min(480.0), 270.0);
		let area = (ui.build_widget(wk!()))
			.size_fixed(max_width, max_height)
			.color(theme.background_primary)
			.border_radius(Vec4::splat(RADIUS_LG))
			.clip_content()
			.build();
		match view
			.videos
			.get(&stream, vec2(max_width, max_height) * ui.scale_factor())
		{
			Some(picture) => {
				let (width, height) = (picture.width as f32, picture.height as f32);
				let factor = (max_width / width).min(max_height / height);
				let picture = (ui.build_widget(wk!()))
					.size_fixed((width * factor).round(), (height * factor).round())
					.image(picture.texture)
					.border_radius(Vec4::splat(RADIUS_LG))
					.center()
					.build();
				ui.add_child(area, picture);
			}
			None => {
				let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
				let text = ui.label(wk!(), &t!("chat.loading"), &tp).center().build();
				ui.add_child(area, text);
			}
		}
		ui.add_child(self.column, area);
	}

	fn screen(&self, ui: &mut UiContext) {
		let color = self.theme().text_tertiary;
		let screen = &self.settings().screen;
		self.title(ui, wk!(), &t!("settings.screen"));
		self.note(ui, wk!(), &t!("settings.screen_about"), color);

		let choices = [
			(Codec::Vp8, "VP8"),
			(Codec::Vp9, "VP9"),
			(Codec::H264, "H.264"),
			(Codec::Av1, "AV1"),
		];
		let codec = self.choices(ui, wk!(), &t!("settings.codec"), &choices, screen.codec);
		self.change(|settings| settings.screen.codec = codec);
		let about = match screen.codec {
			Codec::Vp8 => t!("settings.vp8_about"),
			Codec::Vp9 => t!("settings.vp9_about"),
			Codec::H264 => t!("settings.h264_about"),
			Codec::Av1 => t!("settings.av1_about"),
		};
		self.note(ui, wk!(), &about, color);

		let original = t!("settings.original_size");
		let choices = [
			(Some(720), "720p"),
			(Some(1080), "1080p"),
			(Some(1440), "1440p"),
			(None, &*original),
		];
		let max_height = self.choices(ui, wk!(), &t!("settings.resolution"), &choices, screen.max_height);
		self.change(|settings| settings.screen.max_height = max_height);

		let choices = [(5, "5"), (15, "15"), (30, "30"), (60, "60")];
		let name = t!("settings.frame_rate");
		let frames = self.choices(ui, wk!(), &name, &choices, screen.frames_per_second);
		self.change(|settings| settings.screen.frames_per_second = frames);

		let (text, motion) = (t!("settings.prefer_text"), t!("settings.prefer_motion"));
		let choices = [(false, &*text), (true, &*motion)];
		let is_motion = self.choices(ui, wk!(), &t!("settings.prefer"), &choices, screen.prefer_motion);
		self.change(|settings| settings.screen.prefer_motion = is_motion);
		self.note(ui, wk!(), &t!("settings.prefer_about"), color);

		self.divider(ui, wk!());
		let (range, show) = ((MIN_BITRATE, MAX_BITRATE), |kbits: u32| {
			format!("{:.1} Mbit/s", f64::from(kbits) / 1000.0)
		});
		let bitrate = self.number(ui, wk!(), &t!("settings.bitrate"), screen.bitrate, range, 500, show);
		self.change(|settings| settings.screen.bitrate = bitrate);
		self.note(ui, wk!(), &t!("settings.bitrate_about"), color);

		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("settings.screen_sound"));
		let settings = self.settings();
		let about = match settings.shared_sound {
			SharedSound::Everything => t!("settings.sound_everything"),
			_ if settings.wanted_sound().is_none() => t!("settings.sound_nothing"),
			SharedSound::Except if settings.shared_programs.is_empty() => t!("settings.sound_everything"),
			SharedSound::Except => t!("settings.sound_except", names => settings.shared_programs.join(", ")),
			_ => t!("settings.sound_chosen", names => settings.shared_programs.join(", ")),
		};
		self.note(ui, wk!(), &about, color);
		self.button(ui, wk!(), PhosphorIcon::Monitor, &t!("share.change"), Action::OpenShare);
	}

	fn notifications(&self, ui: &mut UiContext) {
		let chosen = &self.settings().notifications;
		self.title(ui, wk!(), &t!("settings.notifications"));
		if self.view.store.is_busy() {
			let color = self.theme().text_warning;
			self.note(ui, wk!(), &t!("settings.busy"), color);
		} else if self.view.chat.is_desktop_quiet {
			let color = self.theme().text_warning;
			self.note(ui, wk!(), &t!("settings.desktop_quiet"), color);
		}

		let (name, about) = (t!("settings.messages"), t!("settings.messages_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, chosen.messages);
		self.change(|settings| settings.notifications.messages = is_on);
		if chosen.messages {
			let (name, about) = (t!("settings.show_text"), t!("settings.show_text_about"));
			let is_on = self.switch(ui, wk!(), &name, &about, chosen.show_text);
			self.change(|settings| settings.notifications.show_text = is_on);
			let (name, about) = (t!("settings.pins"), t!("settings.pins_about"));
			let is_on = self.switch(ui, wk!(), &name, &about, chosen.pins);
			self.change(|settings| settings.notifications.pins = is_on);
		}
		let (name, about) = (t!("settings.pokes"), t!("settings.pokes_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, chosen.pokes);
		self.change(|settings| settings.notifications.pokes = is_on);
		self.divider(ui, wk!());
		let label = t!("settings.test_notification");
		self.button(ui, wk!(), PhosphorIcon::Bell, &label, Action::TestNotification);
		self.note(
			ui,
			wk!(),
			&t!("settings.notification_sounds"),
			self.theme().text_tertiary,
		);
	}

	fn sounds(&self, ui: &mut UiContext) {
		let sounds = &self.settings().sounds;
		self.title(ui, wk!(), &t!("sounds.title"));
		self.note(ui, wk!(), &t!("sounds.about"), self.theme().text_tertiary);
		let volume = self.volume(ui, wk!(), &t!("sounds.volume"), sounds.volume);
		self.change(|settings| settings.sounds.volume = volume);
		for (i, event) in SoundEvent::ALL.into_iter().enumerate() {
			self.divider(ui, wk!(i));
			self.sound(ui, wk!(i), event);
		}
	}

	/// One thing that makes a sound.
	fn sound(&self, ui: &mut UiContext, key: WidgetKey, event: SoundEvent) {
		let theme = self.theme();
		let sound = self.settings().sounds.get(event);
		let (name, about) = match event {
			SoundEvent::Message => (t!("sounds.message"), t!("sounds.message_about")),
			SoundEvent::Mention => (t!("sounds.mention"), t!("sounds.mention_about")),
			SoundEvent::Poke => (t!("sounds.poke"), t!("sounds.poke_about")),
			SoundEvent::Call => (t!("sounds.call"), t!("sounds.call_about")),
			SoundEvent::Joined => (t!("sounds.joined"), "".into()),
			SoundEvent::Left => (t!("sounds.left"), "".into()),
			SoundEvent::MicrophoneOn => (t!("sounds.microphone_on"), "".into()),
			SoundEvent::MicrophoneOff => (t!("sounds.microphone_off"), "".into()),
		};
		let is_on = self.switch(ui, key, &name, &about, sound.is_on);
		if is_on != sound.is_on {
			self.change(|settings| settings.sounds.change(event, |sound| sound.is_on = is_on));
		}
		if !sound.is_on {
			return;
		}

		let row = (ui.build_widget(wk!([key])))
			.size_wh(FILL, HUG_ROUND)
			.flex_row(SPACING_2)
			.build();
		let play = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::Play))
			.build(ui, theme, wk!([key]));
		if play.l_clicked() {
			self.view.act(Action::TestSound(event));
		}
		ui.add_child(row, play);
		const FILE_WIDTH: f32 = 200.0;
		let file = sound.file.as_ref().map(|file| file.name.as_str());
		let pick = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.size(ButtonSize::Small)
			.width(fixed(FILE_WIDTH))
			.icon_start(Some(PhosphorIcon::File))
			.label(Some(&match file {
				Some(name) => shorten(name, 20).into(),
				None => t!("sounds.choose"),
			}))
			.build(ui, theme, wk!([key]));
		if pick.l_clicked() {
			self.view.act(Action::PickSound(event));
		}
		ui.add_child(row, pick);
		if file.is_some() {
			let reset = (ButtonBuilder::new())
				.style(ButtonStyle::GhostMuted)
				.size(ButtonSize::Small)
				.icon_start(Some(PhosphorIcon::X))
				.build(ui, theme, wk!([key]));
			if reset.l_clicked() {
				self.change(|settings| settings.sounds.change(event, |sound| sound.file = None));
			}
			ui.add_child(row, reset);
		}
		let mut volume = sound.volume;
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
		let number = (ui.label(wk!([key]), &format!("{volume} %"), &tp))
			.anchorigin(Anchor::CENTER_RIGHT)
			.build();
		// Buttons on the left, the number on the right.
		let width = (self.width - FILE_WIDTH - 170.0).max(60.0);
		let bar = slider(ui, theme, wk!([key]), width, &mut volume, (0, MAX_VOLUME), 5);
		let holder = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.anchorigin(Anchor::CENTER_RIGHT)
			.pad_trbl(0.0, 56.0, 0.0, 0.0)
			.build();
		ui.add_child(holder, bar);
		let line = ui.build_widget(wk!([key])).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(line, row);
		ui.add_child(line, holder);
		ui.add_child(line, number);
		ui.add_child(self.column, line);
		if volume != sound.volume {
			self.change(|settings| settings.sounds.change(event, |sound| sound.volume = volume));
		}
	}

	/// What happens when Fluster starts, and when its window is closed.
	fn start(&self, ui: &mut UiContext) {
		let start = &self.settings().start;
		self.title(ui, wk!(), &t!("start.title"));
		let was_on = self.page.starts_with_desktop;
		let is_on = self.switch(ui, wk!(), &t!("start.with_desktop"), "", was_on);
		if is_on != was_on {
			self.view.act(Action::StartWithDesktop(is_on));
		}
		if start.tray {
			let (name, about) = (t!("start.hidden"), t!("start.hidden_about"));
			let is_on = self.switch(ui, wk!(), &name, &about, start.is_hidden);
			self.change(|settings| settings.start.is_hidden = is_on);
		}
		let (name, about) = (t!("start.restore"), t!("start.restore_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, start.restore_channel);
		self.change(|settings| settings.start.restore_channel = is_on);

		self.divider(ui, wk!());
		let (name, about) = (t!("start.tray"), t!("start.tray_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, start.tray);
		self.change(|settings| settings.start.tray = is_on);
		if start.tray {
			let (name, about) = (t!("start.close"), t!("start.close_about"));
			let is_on = self.switch(ui, wk!(), &name, &about, start.close_to_tray);
			self.change(|settings| settings.start.close_to_tray = is_on);
		}

		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("start.join"));
		self.note(ui, wk!(), &t!("start.join_about"), self.theme().text_tertiary);
		let store = self.view.store;
		let channels: Vec<_> = (store.guilds.iter())
			.flat_map(|guild| {
				(sidebar::ordered_channels(guild).into_iter())
					.filter(|channel| channel.kind == channel_type::GUILD_VOICE)
					.map(|channel| {
						let name = format!("{} — {}", store.channel_name(channel), guild.name);
						(channel.id.to_string(), name)
					})
			})
			.collect();
		let choices: Vec<_> = channels.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect();
		let chosen = start.join.map(|id| id.to_string());
		let nothing = t!("start.join_nothing");
		let picked = self.picker(ui, wk!(), Picker::StartChannel, &nothing, &choices, chosen.as_deref());
		if let Some(id) = picked {
			let id = id.and_then(|id| id.parse().ok()).map(Id);
			self.view.act(Action::JoinAtStart(id));
		}
		if start.join.is_some() {
			let is_on = self.switch(ui, wk!(), &t!("start.muted"), "", start.is_muted || start.is_deaf);
			if !start.is_deaf {
				self.change(|settings| settings.start.is_muted = is_on);
			}
			let is_on = self.switch(ui, wk!(), &t!("start.deaf"), "", start.is_deaf);
			self.change(|settings| settings.start.is_deaf = is_on);
		}
	}

	fn appearance(&self, ui: &mut UiContext) {
		let theme = self.theme();
		let zoom = self.settings().zoom;
		self.title(ui, wk!(), &t!("settings.appearance"));
		self.heading(ui, wk!(), &t!("settings.zoom"));
		let row = ui.build_widget(wk!()).size_hug_round().flex_row(SPACING_3).build();
		let steps = [("−", zoom_out(zoom)), ("100 %", 100), ("+", zoom_in(zoom))];
		for (i, (label, to)) in steps.into_iter().enumerate() {
			let current = format!("{zoom} %");
			let label = if i == 1 { &current } else { label };
			let button = (ButtonBuilder::new())
				.style(ButtonStyle::Secondary)
				.size(ButtonSize::Small)
				.width(fixed(if i == 1 { 80.0 } else { 40.0 }))
				.label(Some(label))
				.build(ui, theme, wk!(i));
			if button.l_clicked() {
				self.change(|settings| settings.zoom = to);
			}
			ui.add_child(row, button);
		}
		ui.add_child(self.column, row);
		self.note(ui, wk!(), &t!("settings.zoom_about"), theme.text_tertiary);
		self.divider(ui, wk!());
		let (name, about) = (t!("status.show"), t!("status.show_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, self.settings().show_status_bar);
		self.change(|settings| settings.show_status_bar = is_on);
		let (name, about) = (t!("call.everywhere"), t!("call.everywhere_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, self.settings().show_call_everywhere);
		self.change(|settings| settings.show_call_everywhere = is_on);
	}
}

pub fn zoom_in(zoom: u32) -> u32 {
	(zoom + ZOOM_STEP).min(MAX_ZOOM)
}

pub fn zoom_out(zoom: u32) -> u32 {
	(zoom - ZOOM_STEP.min(zoom)).max(MIN_ZOOM)
}

/// Long names lose their end.
fn shorten(name: &str, most: usize) -> String {
	match name.char_indices().nth(most) {
		Some((end, _)) => format!("{}…", name[..end].trim_end()),
		None => name.to_owned(),
	}
}

/// Minutes and seconds.
fn clock(time: Duration) -> String {
	let seconds = time.as_secs();
	format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

pub fn status_name(status: Status) -> String {
	match status {
		Status::Online => t!("settings.online"),
		Status::Idle => t!("settings.idle"),
		Status::DoNotDisturb => t!("settings.do_not_disturb"),
		Status::Invisible => t!("settings.invisible"),
	}
	.into_owned()
}

pub fn status_color(theme: &Theme, status: Status) -> u32 {
	match status {
		Status::Online => theme.status_online,
		Status::Idle => theme.status_idle,
		Status::DoNotDisturb => theme.status_dnd,
		Status::Invisible => theme.status_offline,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn zooming() {
		assert_eq!((zoom_in(100), zoom_out(100)), (110, 90));
		assert_eq!((zoom_in(MAX_ZOOM), zoom_out(MIN_ZOOM)), (MAX_ZOOM, MIN_ZOOM));
	}

	#[test]
	fn clocks() {
		let shown = [0, 9_999, 60_000, 605_000].map(|time| clock(Duration::from_millis(time)));
		assert_eq!(shown, ["00:00", "00:09", "01:00", "10:05"]);
	}
}
