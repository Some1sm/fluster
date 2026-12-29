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

//! What shows up after a right click on someone.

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

use super::{Action, View, sidebar::user_avatar};
use crate::{
	gui::{
		components::{
			icon::{PhosphorIcon, phosphor_icon},
			label::Label,
			slider::{idle_slider, slider},
		},
		theme::*,
	},
	net::{
		Friendship,
		types::{Id, relationship},
	},
	settings::{MAX_VOLUME, PersonSound},
};

const WIDTH: f32 = 248.0;
const ROW_HEIGHT: f32 = 32.0;
/// Between the menu and the edge of the window.
const MARGIN: f32 = 8.0;

/// The menu of one person.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Menu {
	pub user: Id,
	/// Where the mouse was.
	pub at: Vec2,
	/// This was clicked, and has to be clicked again.
	pub sure: Option<Friendship>,
}

impl View<'_> {
	/// Open the menu of this person when the widget is clicked with the right button. It has to be clickable.
	pub(super) fn offer_menu(&self, ui: &UiContext, widget: &WidgetReaction, user: Id) {
		if widget.r_clicked() && user != self.store.me.id {
			let at = ui.mouse().pos;
			self.act(Action::OpenMenu(Menu { user, at, sure: None }));
		}
	}
}

/// In front of everything else. A click next to it closes it.
pub fn menu(view: &View, ui: &mut UiContext, menu: &Menu) -> WidgetReaction {
	let theme = view.theme;
	let user = menu.user;
	let known = view.store.users.get(&user);
	let name = view.store.user_name(view.chat.guild, user);

	let cover_key = wk!();
	let cover = ui.build_widget(cover_key).size_fill().clickable().build();
	let key = wk!(user.0);
	// Its size is only known once it was there.
	let size = |key: WidgetKey| Some(ui.widgets.get_from_key_hash(key.hash())?.solved_rect().size);
	let space = size(cover_key).unwrap_or(Vec2::INFINITY);
	let card_size = size(key).unwrap_or(vec2(WIDTH, 0.0));
	let place = menu.at.min(space - card_size - MARGIN).max(Vec2::splat(MARGIN)).round();

	let card = (ui.build_widget(key))
		.size_wh(fixed(WIDTH), HUG_ROUND)
		.flex_col(2.0)
		.pad_all(SPACING_2)
		.color(theme.background_secondary)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
		.clickable()
		.top_left()
		.pos(place)
		.build();
	if (cover.l_clicked() && !card.l_clicked()) || (cover.r_clicked() && !card.r_clicked()) {
		view.act(Action::CloseMenu);
	}

	let head = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(44.0))
		.clip_content()
		.build();
	let person = (ui.build_widget(wk!()))
		.size_hug_round()
		.flex_row(SPACING_2_5)
		.center_left()
		.pos(vec2(SPACING_2, 0.0))
		.build();
	let picture = user_avatar(view, ui, wk!(), user, name, 32.0);
	ui.add_child(person, picture);
	let labels = (ui.build_widget(wk!())).size_hug_round().flex_col(0.0).center().build();
	let tp = (theme.tp_regular(FONT_SIZE_SM)).font_weight(FontWeight::SEMI_BOLD);
	let label = ui.label(wk!(), name, &tp).not_selectable().build();
	ui.add_child(labels, label);
	let username = known.map_or("", |user| &user.username);
	if !username.is_empty() && username != name {
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let label = ui.label(wk!(), username, &tp).not_selectable().build();
		ui.add_child(labels, label);
	}
	ui.add_child(person, labels);
	ui.add_child(head, person);
	ui.add_child(card, head);
	line(view, ui, card.id(), wk!());

	sound(view, ui, card.id(), user);

	let kind = view.store.relationships.get(&user).copied();
	let is_blocked = kind == Some(relationship::BLOCKED);
	let is_bot = known.is_some_and(|user| user.bot);
	// Nobody reads what is written to a bot, and it can't answer a request.
	if !is_bot && !is_blocked {
		if item(
			view,
			ui,
			card.id(),
			wk!(),
			PhosphorIcon::ChatCircle,
			&t!("person.write"),
			false,
		) {
			view.act(Action::OpenDm(user));
			view.act(Action::CloseMenu);
		}
	}

	let mut changes = Vec::new();
	match kind {
		Some(relationship::FRIEND) => {
			changes.push((Friendship::Remove, PhosphorIcon::UserMinus, t!("person.remove"), true));
		}
		Some(relationship::INCOMING) => {
			changes.push((Friendship::Accept, PhosphorIcon::UserPlus, t!("person.accept"), false));
			changes.push((Friendship::Remove, PhosphorIcon::UserMinus, t!("person.decline"), false));
		}
		Some(relationship::OUTGOING) => {
			changes.push((Friendship::Remove, PhosphorIcon::UserMinus, t!("person.cancel"), false));
		}
		_ if is_bot || is_blocked => {}
		_ => changes.push((Friendship::Ask, PhosphorIcon::UserPlus, t!("person.add"), false)),
	}
	changes.push(match is_blocked {
		true => (Friendship::Remove, PhosphorIcon::Prohibit, t!("person.unblock"), false),
		false => (Friendship::Block, PhosphorIcon::Prohibit, t!("person.block"), true),
	});
	for (i, (change, icon, label, is_serious)) in changes.into_iter().enumerate() {
		let is_asking = menu.sure == Some(change);
		let label = if is_asking { t!("person.sure") } else { label };
		if item(view, ui, card.id(), wk!(i), icon, &label, is_serious) {
			if is_serious && !is_asking {
				view.act(Action::OpenMenu(Menu {
					sure: Some(change),
					..*menu
				}));
			} else {
				view.act(Action::ChangeFriendship(user, change));
				view.act(Action::CloseMenu);
			}
		}
	}

	if !username.is_empty() {
		line(view, ui, card.id(), wk!());
		if item(
			view,
			ui,
			card.id(),
			wk!(),
			PhosphorIcon::Copy,
			&t!("person.copy"),
			false,
		) {
			view.act(Action::CopyName(username.to_owned()));
			view.act(Action::CloseMenu);
		}
	}
	ui.add_child(cover, card);
	cover
}

/// How loud they are for us.
fn sound(view: &View, ui: &mut UiContext, card: WidgetId, user: Id) {
	let settings = &view.chat.settings;
	let sound = settings.person(user);
	let mut states = view.store.voice_states_of(user);
	let is_sharing = states.clone().any(|state| state.self_stream);
	// Without a call it's only there to undo something.
	if states.next().is_none() && sound == PersonSound::default() {
		return;
	}

	let mut new = sound;
	number(
		view,
		ui,
		card,
		wk!(),
		&t!("person.volume"),
		&mut new.volume,
		!sound.is_muted,
	);
	if is_sharing || sound.screen_volume != 100 {
		let name = t!("person.screen_volume");
		number(view, ui, card, wk!(), &name, &mut new.screen_volume, true);
	}
	let (icon, label) = match sound.is_muted {
		true => (PhosphorIcon::SpeakerHigh, t!("person.unmute")),
		false => (PhosphorIcon::SpeakerSlash, t!("person.mute")),
	};
	if item(view, ui, card, wk!(), icon, &label, false) {
		new.is_muted = !sound.is_muted;
	}
	line(view, ui, card, wk!());

	if new != sound {
		let mut settings = settings.clone();
		match new == PersonSound::default() {
			true => settings.people.remove(&user),
			false => settings.people.insert(user, new),
		};
		view.act(Action::ChangeSettings(Box::new(settings)));
	}
}

fn number(
	view: &View,
	ui: &mut UiContext,
	card: WidgetId,
	key: WidgetKey,
	name: &str,
	percent: &mut u32,
	is_heard: bool,
) {
	let theme = view.theme;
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
	ui.add_child(card, group);
}

/// Returns whether it was clicked.
fn item(
	view: &View,
	ui: &mut UiContext,
	card: WidgetId,
	key: WidgetKey,
	icon: PhosphorIcon,
	label: &str,
	is_serious: bool,
) -> bool {
	let theme = view.theme;
	let colors = ButtonColors {
		regular: (TRANSPARENT_BLACK, TRANSPARENT_BLACK),
		hovered: (theme.background_modifier_hover, TRANSPARENT_BLACK),
		pressed: (theme.background_modifier_selected, TRANSPARENT_BLACK),
	};
	let row = (ui.btn_box(key, colors))
		.size_wh(FILL, fixed(ROW_HEIGHT))
		.border_radius(Vec4::splat(RADIUS_MD))
		.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
		.build();
	let color = match is_serious {
		true => theme.status_danger,
		false => theme.text_secondary,
	};
	let content = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_2_5)
		.center_left()
		.pos(vec2(SPACING_2, 0.0))
		.build();
	let icon = phosphor_icon(ui, wk!([key]), icon, 16.0, color).center().build();
	ui.add_child(content, icon);
	let tp = theme.tp_regular(FONT_SIZE_SM).color(color);
	let label = ui.label(wk!([key]), label, &tp).not_selectable().center().build();
	ui.add_child(content, label);
	ui.add_child(row, content);
	ui.add_child(card, row);
	row.l_clicked()
}

fn line(view: &View, ui: &mut UiContext, card: WidgetId, key: WidgetKey) {
	let line = (ui.build_widget(key))
		.size_wh(FILL, fixed(1.0))
		.color(view.theme.background_modifier_accent)
		.build();
	ui.add_child(card, line);
}
