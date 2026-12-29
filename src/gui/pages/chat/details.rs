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

//! What there is to know about a channel, next to it.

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
	menu::{About, Menu, Page},
	sidebar::user_avatar,
};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::PhosphorIcon,
			label::Label,
		},
		text,
		theme::*,
	},
	net::types::{Channel, Id, channel_type, notify_about, permission},
};

const WIDTH: f32 = 340.0;

pub fn channel_icon(channel: &Channel) -> PhosphorIcon {
	match channel.kind {
		_ if channel.is_voice() => PhosphorIcon::SpeakerHigh,
		_ if channel.is_thread() || channel.is_forum() => PhosphorIcon::Chats,
		channel_type::GUILD_ANNOUNCEMENT => PhosphorIcon::Megaphone,
		channel_type::GUILD_LINK => PhosphorIcon::Browser,
		channel_type::GUILD_CATEGORY => PhosphorIcon::Folder,
		channel_type::GROUP_DM => PhosphorIcon::Users,
		_ => PhosphorIcon::Hash,
	}
}

/// Voice channels have their details and their messages in the same place, so there's a way to go from one to the other.
pub fn tabs(view: &View, ui: &mut UiContext, panel: WidgetId, is_chat: bool) {
	let theme = view.theme;
	let row = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(LAYOUT_HEADER_HEIGHT))
		.pad_hv(SPACING_2, 0.0)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 1.0, 0.0),
			Vec4::ZERO,
		)
		.build();
	let buttons = (ui.build_widget(wk!()))
		.size_hug_round()
		.flex_row(SPACING_1)
		.center_left()
		.build();
	let tabs = [
		(PhosphorIcon::Info, t!("details.title"), false),
		(PhosphorIcon::ChatCircle, t!("details.chat"), true),
	];
	for (i, (icon, label, is_for_chat)) in tabs.into_iter().enumerate() {
		let is_open = is_for_chat == is_chat;
		let button = (ButtonBuilder::new())
			.style(if is_open {
				ButtonStyle::Secondary
			} else {
				ButtonStyle::GhostMuted
			})
			.size(ButtonSize::Small)
			.icon_start(Some(icon))
			.label(Some(&label))
			.build(ui, theme, wk!(i));
		if button.l_clicked() && !is_open {
			view.act(Action::ToggleDetails);
		}
		ui.add_child(buttons, button);
	}
	ui.add_child(row, buttons);
	let close = (ButtonBuilder::new())
		.style(ButtonStyle::GhostMuted)
		.size(ButtonSize::Small)
		.icon_start(Some(PhosphorIcon::X))
		.anchorigin(Anchor::CENTER_RIGHT)
		.build(ui, theme, wk!());
	if close.l_clicked() {
		view.act(if is_chat {
			Action::ToggleVoiceChat
		} else {
			Action::CloseDetails
		});
	}
	ui.add_child(row, close);
	ui.add_child(panel, row);
}

pub fn panel(view: &View, ui: &mut UiContext, channel: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let store = view.store;
	// In the same width as the messages of a voice channel, nothing moves when going from one to the other.
	let width = if channel.is_voice() {
		super::voice::CHAT_WIDTH
	} else {
		WIDTH
	};
	let panel = (ui.build_widget(wk!()))
		.size_wh(fixed(width), FILL)
		.flex_col(0.0)
		.color(theme.background_secondary)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 0.0, 1.0),
			Vec4::ZERO,
		)
		.clip_content()
		.build();
	if channel.is_voice() {
		tabs(view, ui, panel.id(), false);
	} else {
		let top = (ui.build_widget(wk!()))
			.size_wh(FILL, fixed(LAYOUT_HEADER_HEIGHT))
			.pad_hv(SPACING_4, 0.0)
			.build();
		let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
		let title = ui.label(wk!(), &t!("details.title"), &tp).center_left().build();
		ui.add_child(top, title);
		let close = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::X))
			.anchorigin(Anchor::CENTER_RIGHT)
			.build(ui, theme, wk!());
		if close.l_clicked() {
			view.act(Action::CloseDetails);
		}
		ui.add_child(top, close);
		ui.add_child(panel, top);
	}

	let column = (ui.build_widget(wk!(channel.id.0)))
		.size_fill()
		.flex_col(SPACING_4)
		.pad_all(SPACING_4)
		.clip_content()
		.scrollable()
		.build();
	let id = column.id();

	let topic = channel.topic.as_deref().unwrap_or_default().trim();
	let (topic, color) = match topic.is_empty() {
		true => (t!("details.no_topic"), theme.text_tertiary),
		false => (text::plain(topic, &view.names()).into(), theme.text_primary),
	};
	fact(view, ui, id, wk!(), &t!("details.topic"), &topic, color);

	let category = channel.parent_id.and_then(|id| store.channel(id));
	if let Some(category) = category {
		let name = store.channel_name(category);
		let label = match channel.is_thread() {
			true => t!("details.channel"),
			false => t!("details.category"),
		};
		fact(view, ui, id, wk!(), &label, &name, theme.text_primary);
	}
	if let Some(created) = created_at(channel.id) {
		let created = created.strftime("%-d %b %Y").to_string();
		fact(
			view,
			ui,
			id,
			wk!(),
			&t!("details.created"),
			&created,
			theme.text_primary,
		);
	}
	if channel.is_voice() {
		if let Some(bitrate) = channel.bitrate {
			let quality = t!("details.kilobits", number => bitrate / 1000);
			fact(
				view,
				ui,
				id,
				wk!(),
				&t!("details.quality"),
				&quality,
				theme.text_primary,
			);
		}
		let count = store.in_voice(channel.id).len();
		let people = match channel.user_limit {
			0 => t!("details.no_limit", count => count),
			limit => t!("details.limit", count => count, limit => limit),
		};
		fact(view, ui, id, wk!(), &t!("details.people"), &people, theme.text_primary);
		people_in(view, ui, id, channel);
	}
	if !channel.is_thread() {
		let level = store.notification_level(channel).message_notifications;
		let level = match level {
			_ if store.is_muted(channel) => t!("channel.muted"),
			notify_about::EVERYTHING => t!("notify.everything"),
			notify_about::ONLY_MENTIONS => t!("notify.mentions"),
			notify_about::NOTHING => t!("notify.nothing"),
			_ if channel.guild_id.is_none() => t!("notify.usual"),
			_ if channel.parent_id.is_some() => t!("notify.same_category"),
			_ => t!("notify.same_community"),
		};
		fact(
			view,
			ui,
			id,
			wk!(),
			&t!("channel.notifications"),
			&level,
			theme.text_primary,
		);
	}

	let buttons = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_2)
		.build();
	let button = |ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, label: &str| {
		let button = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.size(ButtonSize::Small)
			.width(FILL)
			.icon_start(Some(icon))
			.label(Some(label))
			.build(ui, theme, key);
		ui.add_child(buttons, button);
		button.l_clicked()
	};
	let open = |ui: &UiContext, page: Page| {
		view.act(Action::OpenMenu(Menu {
			about: About::Channel(channel.id),
			page,
			at: ui.mouse().pos,
			sure: None,
		}));
	};
	if !channel.is_thread() {
		if store.is_allowed(channel, permission::CREATE_INVITE)
			&& button(ui, wk!(), PhosphorIcon::UserPlus, &t!("channel.invite"))
		{
			open(ui, Page::Invite);
		}
		if button(ui, wk!(), PhosphorIcon::Bell, &t!("channel.notifications")) {
			open(ui, Page::Notifications);
		}
		if store.is_allowed(channel, permission::MANAGE_CHANNELS)
			&& button(ui, wk!(), PhosphorIcon::PencilSimple, &t!("channel.edit"))
		{
			view.act(Action::EditChannel(channel.id));
		}
	}
	ui.add_child(column, buttons);
	ui.add_child(panel, column);
	panel
}

/// A small title, with something below it.
fn fact(view: &View, ui: &mut UiContext, column: WidgetId, key: WidgetKey, title: &str, text: &str, color: u32) {
	let theme = view.theme;
	let group = (ui.build_widget(key)).size_wh(FILL, HUG_ROUND).flex_col(2.0).build();
	let tp = (theme.tp_regular(FONT_SIZE_XS))
		.color(theme.text_tertiary)
		.font_weight(FontWeight::SEMI_BOLD);
	let title = ui.label(wk!([key]), title, &tp).build();
	ui.add_child(group, title);
	let tp = theme.tp_regular(FONT_SIZE_SM).color(color).multiline();
	let text = ui.label(wk!([key]), text, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(group, text);
	ui.add_child(column, group);
}

fn people_in(view: &View, ui: &mut UiContext, column: WidgetId, channel: &Channel) {
	let theme = view.theme;
	let states = view.store.in_voice(channel.id);
	if states.is_empty() {
		return;
	}
	let list = (ui.build_widget(wk!())).size_wh(FILL, HUG_ROUND).flex_col(2.0).build();
	for state in states {
		let key = wk!([wk!()], [&state.connection_id]);
		let name = view.store.user_name(channel.guild_id, state.user_id);
		let row = (ui.build_widget(key))
			.size_wh(FILL, fixed(32.0))
			.clip_content()
			.clickable()
			.build();
		view.offer_menu(ui, &row, state.user_id);
		let content = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.flex_row(SPACING_2_5)
			.center_left()
			.pos(vec2(0.0, 0.0))
			.build();
		let picture = user_avatar(view, ui, wk!([key]), state.user_id, name, 24.0);
		ui.add_child(content, picture);
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary);
		let name = ui.label(wk!([key]), name, &tp).not_selectable().center().build();
		ui.add_child(content, name);
		ui.add_child(row, content);
		ui.add_child(list, row);
	}
	ui.add_child(column, list);
}

/// The numbers of things say when they were made.
fn created_at(id: Id) -> Option<jiff::Zoned> {
	// Milliseconds since the start of 2015.
	let time = (id.0 >> 22) as i64 + 1_420_070_400_000;
	let time = jiff::Timestamp::from_millisecond(time).ok()?;
	Some(time.to_zoned(jiff::tz::TimeZone::system()))
}
