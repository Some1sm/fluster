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

//! The dialog that changes a channel.

use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetId, WidgetKey, WidgetReaction,
	glam::Vec4,
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{Action, View};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonStyle},
			input_field::InputFieldBuilder,
			label::Label,
			slider::slider,
		},
		theme::*,
	},
	net::{
		ChannelChanges,
		types::{Channel, Id, channel_type},
	},
};

const WIDTH: f32 = 460.0;
/// In kilobits per second. More is only for communities with an upgrade, and the server says so if it matters.
const BITRATES: (u32, u32) = (8, 384);
const MAX_PEOPLE: u32 = 99;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Editor {
	pub channel: Id,
	/// The text fields don't have the old texts yet.
	pub is_new: bool,
	bitrate: u32,
	user_limit: u32,
}

impl Editor {
	pub fn new(channel: &Channel) -> Self {
		Self {
			channel: channel.id,
			is_new: true,
			bitrate: channel.bitrate.unwrap_or(64_000) / 1000,
			user_limit: channel.user_limit,
		}
	}

	/// What is different from the channel.
	fn changes(&self, channel: &Channel, name: &str, topic: Option<&str>) -> ChannelChanges {
		let (name, topic) = (name.trim(), topic.map(str::trim));
		let is_new_topic = |topic: &&str| *topic != channel.topic.as_deref().unwrap_or_default();
		let (bitrate, limit) = (self.bitrate * 1000, self.user_limit);
		ChannelChanges {
			name: (!name.is_empty() && Some(name) != channel.name.as_deref()).then(|| name.to_owned()),
			topic: topic.filter(is_new_topic).map(str::to_owned),
			bitrate: (channel.bitrate.is_some_and(|old| old / 1000 != self.bitrate)).then_some(bitrate),
			user_limit: (channel.is_voice() && channel.user_limit != limit).then_some(limit),
		}
	}
}

pub fn name_key() -> WidgetKey {
	wk!()
}

pub fn topic_key() -> WidgetKey {
	wk!()
}

fn has_topic(channel: &Channel) -> bool {
	!matches!(channel.kind, channel_type::GUILD_CATEGORY | channel_type::GUILD_LINK)
}

/// In front of everything else.
pub fn dialog(view: &View, ui: &mut UiContext, editor: &Editor, channel: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let cover = (ui.build_widget(wk!()))
		.size_fill()
		.color(0x000000a0)
		.clickable()
		.build();
	let card = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), HUG_ROUND)
		.flex_col(SPACING_4)
		.pad_all(SPACING_6)
		.color(theme.background_secondary_lighter)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
		// So that a click on it isn't one on the cover.
		.clickable()
		.center()
		.build();
	let tp = theme.tp_regular(20.0).font_weight(FontWeight::SEMI_BOLD);
	let title = t!("edit.title", name => view.store.channel_name(channel));
	let title = ui.label(wk!(), &title, &tp).build();
	ui.add_child(card, title);

	let name = (InputFieldBuilder::new())
		.label(Some(&t!("edit.name")))
		.build(ui, theme, name_key());
	ui.add_child(card, name);
	if has_topic(channel) {
		let topic = (InputFieldBuilder::new())
			.label(Some(&t!("details.topic")))
			.placeholder(Some(&t!("edit.topic_hint")))
			.build(ui, theme, topic_key());
		ui.add_child(card, topic);
	}

	let mut new = *editor;
	if channel.is_voice() {
		let text = t!("details.kilobits", number => new.bitrate);
		number(
			view,
			ui,
			card.id(),
			wk!(),
			&t!("details.quality"),
			&text,
			&mut new.bitrate,
			BITRATES,
			8,
		);
		let text = match new.user_limit {
			0 => t!("edit.no_limit").into_owned(),
			limit => limit.to_string(),
		};
		let range = (0, MAX_PEOPLE);
		number(
			view,
			ui,
			card.id(),
			wk!(),
			&t!("edit.limit"),
			&text,
			&mut new.user_limit,
			range,
			1,
		);
	}
	if new != *editor {
		view.act(Action::ChangeEditor(new));
	}

	let buttons = (ui.build_widget(wk!()))
		.size_hug_round()
		.flex_row(SPACING_2)
		.anchorigin(Anchor::CENTER_RIGHT)
		.build();
	let cancel = (ButtonBuilder::new())
		.style(ButtonStyle::Secondary)
		.label(Some(&t!("share.cancel")))
		.build(ui, theme, wk!());
	if cancel.l_clicked() {
		view.act(Action::CloseEditor);
	}
	ui.add_child(buttons, cancel);
	let save = (ButtonBuilder::new())
		.label(Some(&t!("edit.save")))
		.build(ui, theme, wk!());
	if save.l_clicked() || view.chat.submit_menu {
		let content = |key: WidgetKey| ui.get_text_input_content(key.hash()).unwrap_or_default();
		let topic = has_topic(channel).then(|| content(topic_key()));
		let changes = editor.changes(channel, content(name_key()), topic);
		if changes != ChannelChanges::default() {
			view.act(Action::ChangeChannel(channel.id, changes));
		}
		view.act(Action::CloseEditor);
	}
	ui.add_child(buttons, save);
	ui.add_child(card, buttons);
	ui.add_child(cover, card);
	cover
}

#[allow(clippy::too_many_arguments)]
fn number(
	view: &View,
	ui: &mut UiContext,
	card: WidgetId,
	key: WidgetKey,
	name: &str,
	text: &str,
	value: &mut u32,
	range: (u32, u32),
	step: u32,
) {
	let theme = view.theme;
	let group = (ui.build_widget(key))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_1)
		.build();
	let labels = ui.build_widget(wk!([key])).size_wh(FILL, HUG_ROUND).build();
	let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM);
	let name = ui.label(wk!([key]), name, &tp).not_selectable().build();
	ui.add_child(labels, name);
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary);
	let text = (ui.label(wk!([key]), text, &tp))
		.not_selectable()
		.anchorigin(Anchor::CENTER_RIGHT)
		.build();
	ui.add_child(labels, text);
	ui.add_child(group, labels);
	let slider = slider(ui, theme, wk!([key]), WIDTH - 2.0 * SPACING_6, value, range, step);
	ui.add_child(group, slider);
	ui.add_child(card, group);
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn only_what_changed() {
		let channel = json!({"id": "1", "type": 2, "name": "Talk", "topic": null, "bitrate": 64000, "user_limit": 5});
		let channel: Channel = serde_json::from_value(channel).unwrap();
		let mut editor = Editor::new(&channel);
		assert_eq!(editor.changes(&channel, " Talk ", Some("")), ChannelChanges::default());
		// Channels always have a name.
		assert_eq!(editor.changes(&channel, "  ", None), ChannelChanges::default());

		editor.bitrate = 96;
		editor.user_limit = 0;
		let changes = editor.changes(&channel, "Chat", Some("Hello"));
		let wanted = json!({"name": "Chat", "topic": "Hello", "bitrate": 96000, "user_limit": 0});
		assert_eq!(serde_json::to_value(changes).unwrap(), wanted);
	}
}
