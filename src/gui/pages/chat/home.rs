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

//! What is shown when no channel is open.

use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetId, WidgetKey, WidgetReaction,
	glam::{Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{
	Action, View,
	sidebar::{person_row, user_avatar},
};
use crate::gui::components::label::Label;
use crate::gui::{
	components::{
		button::{ButtonBuilder, ButtonSize, ButtonStyle},
		input_field::InputFieldBuilder,
	},
	theme::*,
};
use crate::net::{
	Friendship,
	types::{Id, relationship},
};

pub fn home(view: &View, ui: &mut UiContext) -> WidgetReaction {
	let theme = view.theme;
	let tp_title = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
	let tp_note = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary).multiline();

	let page = (ui.build_widget(wk!()))
		.size_fill()
		.flex_col(SPACING_6)
		.pad_all(SPACING_8)
		.clip_content()
		.scrollable()
		.build();

	let note = match view.chat.guild.and_then(|id| view.store.guild(id)) {
		_ if !view.store.is_ready => Some(t!("chat.connecting")),
		Some(guild) if guild.unavailable => Some(t!("chat.unavailable")),
		Some(_) => Some(t!("chat.no_channel")),
		None => None,
	};
	if let Some(note) = note {
		let note = ui.label(wk!(), &note, &tp_note).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(page, note);
		return page;
	}

	let join = ui
		.build_widget(wk!())
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_2)
		.build();
	{
		let title = ui.label(wk!(), &t!("chat.join_title"), &tp_title).build();
		ui.add_child(join, title);

		let row = ui
			.build_widget(wk!())
			.size_wh(fixed(480.0), HUG_ROUND)
			.flex_row(SPACING_3)
			.build();
		{
			let input = (InputFieldBuilder::new())
				.placeholder(Some(&t!("chat.join_placeholder")))
				.build(ui, theme, invite_key());
			ui.add_child(row, input);

			let button = ButtonBuilder::new()
				.label(Some(&t!("chat.join")))
				.build(ui, theme, wk!());
			if button.l_clicked() || view.chat.submit_invite {
				view.act(Action::AcceptInvite);
			}
			ui.add_child(row, button);
		}
		ui.add_child(join, row);
	}
	ui.add_child(page, join);

	let friends = ui
		.build_widget(wk!())
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_1)
		.build();
	{
		let title = ui.label(wk!(), &t!("chat.friends"), &tp_title).build();
		ui.add_child(friends, title);

		for id in view.store.related(relationship::INCOMING) {
			request(view, ui, friends.id(), id, true);
		}
		for id in view.store.related(relationship::OUTGOING) {
			request(view, ui, friends.id(), id, false);
		}

		let ids = view.store.related(relationship::FRIEND);
		if ids.is_empty() {
			let note = ui
				.label(wk!(), &t!("chat.no_friends"), &tp_note)
				.size_wh(FILL, HUG_ROUND)
				.build();
			ui.add_child(friends, note);
		}

		for id in ids {
			let row = person_row(view, ui, wk!(id.0), id, view.store.user_name(None, id), false, false, 0);
			if row.l_clicked() {
				view.act(Action::OpenDm(id));
			}
			view.offer_menu(ui, &row, id);
			ui.add_child(friends, row);
		}
	}
	ui.add_child(page, friends);

	page
}

/// Someone who wants to be our friend, or the other way around.
fn request(view: &View, ui: &mut UiContext, list: WidgetId, user: Id, is_incoming: bool) {
	let theme = view.theme;
	let key = wk!(user.0);
	let row = (ui.build_widget(key))
		.size_wh(FILL, fixed(52.0))
		.color(theme.background_secondary)
		.border_radius(Vec4::splat(RADIUS_MD))
		.clickable()
		.build();
	view.offer_menu(ui, &row, user);
	let name = view.store.user_name(None, user);
	let person = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_3)
		.center_left()
		.pos(vec2(SPACING_2, 0.0))
		.build();
	let picture = user_avatar(view, ui, wk!([key]), user, name, 32.0);
	ui.add_child(person, picture);
	let labels = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_col(0.0)
		.center()
		.build();
	let title = match is_incoming {
		true => t!("chat.request", name => name).into_owned(),
		false => name.to_owned(),
	};
	let tp = theme.tp_regular(FONT_SIZE_SM);
	let title = ui.label(wk!([key]), &title, &tp).not_selectable().build();
	ui.add_child(labels, title);
	if !is_incoming {
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let about = ui.label(wk!([key]), &t!("chat.waiting"), &tp).not_selectable().build();
		ui.add_child(labels, about);
	}
	ui.add_child(person, labels);
	ui.add_child(row, person);

	let buttons = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_2)
		.anchorigin(Anchor::CENTER_RIGHT)
		.pos(vec2(-SPACING_2, 0.0))
		.build();
	let choices = match is_incoming {
		true => vec![
			(Friendship::Accept, t!("chat.accept"), ButtonStyle::Primary),
			(Friendship::Remove, t!("chat.decline"), ButtonStyle::Secondary),
		],
		false => vec![(Friendship::Remove, t!("chat.cancel_request"), ButtonStyle::Secondary)],
	};
	for (i, (change, label, style)) in choices.into_iter().enumerate() {
		let button = (ButtonBuilder::new())
			.style(style)
			.size(ButtonSize::Small)
			.label(Some(&label))
			.build(ui, theme, wk!([key], i));
		if button.l_clicked() {
			view.act(Action::ChangeFriendship(user, change));
		}
		ui.add_child(buttons, button);
	}
	ui.add_child(row, buttons);
	ui.add_child(list, row);
}

pub fn invite_key() -> WidgetKey {
	wk!()
}

/// The code from an invite link, or from just the code.
pub fn invite_code(text: &str) -> Option<String> {
	let text = text.trim().trim_end_matches('/');
	let code = text.rsplit('/').next()?.split(['?', '#']).next()?;
	let is_code = !code.is_empty()
		&& code
			.chars()
			.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
	is_code.then(|| code.to_owned())
}

#[cfg(test)]
mod tests {
	use super::invite_code;

	#[test]
	fn invite_codes() {
		for text in [
			"abC-12",
			" https://chat.example.com/invite/abC-12/ ",
			"fluxer.gg/abC-12?x=y",
		] {
			assert_eq!(invite_code(text).as_deref(), Some("abC-12"), "{text}");
		}
		for text in ["", "  ", "/", "hello there", "https://chat.example.com"] {
			assert_eq!(invite_code(text), None, "{text}");
		}
	}
}
