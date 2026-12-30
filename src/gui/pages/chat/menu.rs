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

//! The menus that show up after a right click, and what they are made of.
//!
//! A menu has a first page, and some of its items lead to another page in the same place.

use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetId, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::{Vec2, Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{Action, View, channel_menu, composer, files, message_menu, person};
use crate::{
	gui::{
		components::{
			icon::{PhosphorIcon, phosphor_icon},
			label::Label,
			slider::{idle_slider, slider},
		},
		theme::*,
	},
	net::types::Id,
	settings::MAX_VOLUME,
};

pub const WIDTH: f32 = 256.0;
const ROW_HEIGHT: f32 = 32.0;
/// Between the menu and the edge of the window.
const MARGIN: f32 = 8.0;
/// Longer lists scroll.
const MAX_LIST_HEIGHT: f32 = 8.0 * (ROW_HEIGHT + 2.0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Menu {
	pub about: About,
	pub page: Page,
	/// Where the mouse was.
	pub at: Vec2,
	/// This was clicked, and has to be clicked again.
	pub sure: Option<Serious>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum About {
	Person(Id),
	Channel(Id),
	/// One in the channel that is open.
	Message(Id),
	/// The same for a file.
	File(Id),
	/// The one that the list of files knows.
	Folder,
	/// More of the buttons above the text field.
	Formats,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
	First,
	// About people.
	Poke,
	Moderate,
	Roles,
	Timeout,
	Move,
	// About channels.
	Invite,
	Friends,
	Notifications,
	RolesOfChannel,
	/// What a role or a person can do in a channel.
	Permissions(Id),
	// About messages.
	Emojis,
	// About the text that is written.
	Headings,
	Lists,
	Others,
}

/// Things that nobody should do by accident.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Serious {
	RemoveFriend,
	Block,
	Kick,
	Ban,
	DeleteChannel,
	DeleteMessage,
	DeleteFile,
}

impl View<'_> {
	/// Open the menu of this person when the widget is clicked with the right button. It has to be clickable.
	pub(super) fn offer_menu(&self, ui: &UiContext, widget: &WidgetReaction, user: Id) {
		if user != self.store.me.id {
			self.offer_menu_about(ui, widget, About::Person(user));
		}
	}

	pub(super) fn offer_menu_about(&self, ui: &UiContext, widget: &WidgetReaction, about: About) {
		if widget.r_clicked() {
			self.act(Action::OpenMenu(Menu {
				about,
				page: Page::First,
				at: ui.mouse().pos,
				sure: None,
			}));
		}
	}
}

/// Where something is typed in a menu.
pub fn menu_input_key() -> WidgetKey {
	wk!()
}

/// In front of everything else. A click next to it closes it.
pub fn menu(view: &View, ui: &mut UiContext, menu: &Menu) -> WidgetReaction {
	let theme = view.theme;
	let cover_key = wk!();
	let cover = ui.build_widget(cover_key).size_fill().clickable().build();
	let key = match menu.about {
		About::Person(id) | About::Channel(id) | About::Message(id) | About::File(id) => wk!(id.0),
		About::Folder | About::Formats => wk!(),
	};
	// Its size is only known once it was there.
	let size = |key: WidgetKey| Some(ui.widgets.get_from_key_hash(key.hash())?.solved_rect().size);
	let space = size(cover_key).unwrap_or(Vec2::INFINITY);
	let card_size = size(key).unwrap_or(vec2(WIDTH, 0.0));
	let place = menu.at.min(space - card_size - MARGIN).max(Vec2::splat(MARGIN)).round();

	let widget = (ui.build_widget(key))
		.size_wh(fixed(WIDTH), HUG_ROUND)
		.flex_col(2.0)
		.pad_all(SPACING_2)
		.color(theme.background_secondary)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
		.clickable()
		.top_left()
		.pos(place)
		.build();
	if (cover.l_clicked() && !widget.l_clicked()) || (cover.r_clicked() && !widget.r_clicked()) {
		view.act(Action::CloseMenu);
	}
	let card = Card {
		view,
		menu: *menu,
		id: widget.id(),
	};
	match menu.about {
		About::Person(user) => person::menu(&card, ui, user),
		About::Channel(channel) => match view.store.channel(channel) {
			Some(channel) => channel_menu::menu(&card, ui, channel),
			// It was deleted just now.
			None => view.act(Action::CloseMenu),
		},
		About::File(_) | About::Folder => {
			let channel = view.chat.channel.and_then(|id| view.store.channel(id));
			match (channel, menu.about) {
				(Some(channel), About::File(file)) => files::file_menu(&card, ui, channel, file),
				(Some(channel), _) => files::folder_menu(&card, ui, channel),
				(None, _) => view.act(Action::CloseMenu),
			}
		}
		About::Formats => composer::format_menu(&card, ui),
		About::Message(message) => {
			let channel = view.chat.channel.and_then(|id| view.store.channel(id));
			match channel.and_then(|channel| Some((channel, view.store.message(channel.id, message)?))) {
				Some((channel, message)) => message_menu::menu(&card, ui, channel, message, &view.chat.menu_text),
				None => view.act(Action::CloseMenu),
			}
		}
	}
	ui.add_child(cover, widget);
	cover
}

/// What an item looks like.
#[derive(Clone, Copy, PartialEq)]
enum Look {
	Plain,
	/// It leads to another page.
	Page,
	Serious,
	Ticked,
	Title,
	/// Yes, no, or nothing.
	Answer(Option<bool>),
}

/// The place where a menu is drawn, or a list in it.
#[derive(Clone, Copy)]
pub struct Card<'a, 'b> {
	pub view: &'a View<'b>,
	pub menu: Menu,
	id: WidgetId,
}

impl Card<'_, '_> {
	/// Do something, and that's it.
	pub fn finish(&self, action: Action) {
		self.view.act(action);
		self.view.act(Action::CloseMenu);
	}

	pub fn open(&self, page: Page) {
		self.view.act(Action::OpenMenu(Menu {
			page,
			sure: None,
			..self.menu
		}));
	}

	/// Returns whether it was clicked.
	pub fn item(&self, ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, label: &str) -> bool {
		self.row(ui, key, Some(icon), label, Look::Plain)
	}

	/// An item that leads to another page.
	pub fn page(&self, ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, label: &str, page: Page) {
		if self.row(ui, key, Some(icon), label, Look::Page) {
			self.open(page);
		}
	}

	/// Something that has to be clicked twice.
	pub fn serious(&self, ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, label: &str, what: Serious) -> bool {
		let is_asking = self.menu.sure == Some(what);
		let sure = t!("person.sure");
		let label = if is_asking { &sure } else { label };
		let is_clicked = self.row(ui, key, Some(icon), label, Look::Serious);
		if is_clicked && !is_asking {
			self.view.act(Action::OpenMenu(Menu {
				sure: Some(what),
				..self.menu
			}));
		}
		is_clicked && is_asking
	}

	/// One of several things that can be on.
	pub fn choice(&self, ui: &mut UiContext, key: WidgetKey, label: &str, is_on: bool) -> bool {
		let look = if is_on { Look::Ticked } else { Look::Plain };
		self.row(ui, key, None, label, look)
	}

	/// Something that can be allowed, forbidden, or left to something else.
	pub fn answer(&self, ui: &mut UiContext, key: WidgetKey, label: &str, answer: Option<bool>) -> bool {
		self.row(ui, key, None, label, Look::Answer(answer))
	}

	fn row(&self, ui: &mut UiContext, key: WidgetKey, icon: Option<PhosphorIcon>, label: &str, look: Look) -> bool {
		let theme = self.view.theme;
		let colors = ButtonColors {
			regular: (TRANSPARENT_BLACK, TRANSPARENT_BLACK),
			hovered: (theme.background_modifier_hover, TRANSPARENT_BLACK),
			pressed: (theme.background_modifier_selected, TRANSPARENT_BLACK),
		};
		let row = (ui.btn_box(key, colors))
			.size_wh(FILL, fixed(ROW_HEIGHT))
			.border_radius(Vec4::splat(RADIUS_MD))
			.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
			.clip_content()
			.build();
		let color = match look {
			Look::Serious => theme.status_danger,
			Look::Ticked | Look::Title => theme.text_primary,
			_ => theme.text_secondary,
		};
		let content = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.flex_row(SPACING_2_5)
			.center_left()
			.pos(vec2(SPACING_2, 0.0))
			.build();
		if let Some(icon) = icon {
			let icon = phosphor_icon(ui, wk!([key]), icon, 16.0, color).center().build();
			ui.add_child(content, icon);
		}
		let tp = theme.tp_regular(FONT_SIZE_SM).color(color);
		let label = ui.label(wk!([key]), label, &tp).not_selectable().center().build();
		ui.add_child(content, label);
		ui.add_child(row, content);

		let end = match look {
			Look::Page => Some((PhosphorIcon::CaretRight, theme.text_tertiary)),
			Look::Ticked => Some((PhosphorIcon::Check, theme.brand_primary)),
			Look::Answer(Some(true)) => Some((PhosphorIcon::Check, theme.status_online)),
			Look::Answer(Some(false)) => Some((PhosphorIcon::X, theme.status_danger)),
			_ => None,
		};
		if let Some((icon, color)) = end {
			let end = phosphor_icon(ui, wk!([key]), icon, 14.0, color);
			let end = end.anchorigin(Anchor::CENTER_RIGHT).pos(vec2(-SPACING_2, 0.0)).build();
			ui.add_child(row, end);
		}
		ui.add_child(self.id, row);
		row.l_clicked()
	}

	/// The top of the first page: a picture, a name, and something below it.
	pub fn head(&self, ui: &mut UiContext, picture: WidgetReaction, name: &str, below: &str) {
		let theme = self.view.theme;
		let head = (ui.build_widget(wk!()))
			.size_wh(FILL, fixed(44.0))
			.clip_content()
			.build();
		let content = (ui.build_widget(wk!()))
			.size_hug_round()
			.flex_row(SPACING_2_5)
			.center_left()
			.pos(vec2(SPACING_2, 0.0))
			.build();
		ui.add_child(content, picture);
		let labels = (ui.build_widget(wk!())).size_hug_round().flex_col(0.0).center().build();
		let tp = (theme.tp_regular(FONT_SIZE_SM)).font_weight(FontWeight::SEMI_BOLD);
		let label = ui.label(wk!(), name, &tp).not_selectable().build();
		ui.add_child(labels, label);
		if !below.is_empty() {
			let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
			let label = ui.label(wk!(), below, &tp).not_selectable().build();
			ui.add_child(labels, label);
		}
		ui.add_child(content, labels);
		ui.add_child(head, content);
		ui.add_child(self.id, head);
		self.line(ui, wk!());
	}

	/// The top of the other pages. A click on it goes back.
	pub fn title(&self, ui: &mut UiContext, title: &str, back: Page) {
		if self.row(ui, wk!(), Some(PhosphorIcon::CaretLeft), title, Look::Title) {
			self.open(back);
		}
		self.line(ui, wk!());
	}

	pub fn line(&self, ui: &mut UiContext, key: WidgetKey) {
		let line = (ui.build_widget(key))
			.size_wh(FILL, fixed(1.0))
			.color(self.view.theme.background_modifier_accent)
			.build();
		ui.add_child(self.id, line);
	}

	pub fn note(&self, ui: &mut UiContext, key: WidgetKey, text: &str) {
		let theme = self.view.theme;
		let holder = (ui.build_widget(wk!([key])))
			.size_wh(FILL, HUG_ROUND)
			.pad_hv(SPACING_2, SPACING_1)
			.build();
		let tp = (theme.tp_regular(FONT_SIZE_XS)).color(theme.text_tertiary).multiline();
		let note = ui.label(key, text, &tp).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(holder, note);
		ui.add_child(self.id, holder);
	}

	/// A part for this many items, which scrolls if they don't fit.
	pub fn list(&self, ui: &mut UiContext, key: WidgetKey, count: usize) -> Self {
		let height = count as f32 * (ROW_HEIGHT + 2.0);
		let list = (ui.build_widget(key))
			.size_wh(FILL, fixed(height.min(MAX_LIST_HEIGHT)))
			.flex_col(2.0)
			.clip_content()
			.scrollable()
			.build();
		ui.add_child(self.id, list);
		Self { id: list.id(), ..*self }
	}

	pub fn add(&self, ui: &mut UiContext, widget: WidgetReaction) {
		ui.add_child(self.id, widget);
	}

	/// A volume in percent. The slider is gray if nobody hears it anyway.
	pub fn volume(&self, ui: &mut UiContext, key: WidgetKey, name: &str, percent: &mut u32, is_heard: bool) {
		let theme = self.view.theme;
		let width = WIDTH - 4.0 * SPACING_2;
		let group = (ui.build_widget(key))
			.size_wh(FILL, HUG_ROUND)
			.flex_col(0.0)
			.pad_hv(SPACING_2, SPACING_1)
			.build();
		let range = (0, MAX_VOLUME);
		let slider = match is_heard {
			true => slider(ui, theme, wk!([key]), width, percent, range, 5),
			false => idle_slider(ui, theme, wk!([key]), width, percent, range, 5),
		};
		let labels = ui.build_widget(wk!([key])).size_wh(FILL, HUG_ROUND).build();
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_secondary);
		let name = ui.label(wk!([key]), name, &tp).not_selectable().build();
		ui.add_child(labels, name);
		let number = (ui.label(wk!([key]), &format!("{percent} %"), &tp))
			.not_selectable()
			.anchorigin(Anchor::CENTER_RIGHT)
			.build();
		ui.add_child(labels, number);
		ui.add_child(group, labels);
		ui.add_child(group, slider);
		ui.add_child(self.id, group);
	}
}
