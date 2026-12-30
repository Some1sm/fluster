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

//! The two columns on the left: communities, and the channels of the open one.

use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::Vec4,
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{
	Action, Connection, Section, View,
	details::channel_icon,
	inbox::InboxAction,
	menu::About,
	settings::{status_color, status_name},
	voice,
};
use crate::gui::components::label::Label;
use crate::{
	gui::{
		components::{
			avatar::avatar,
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon},
		},
		images::{avatar_url, guild_icon_url},
		theme::*,
	},
	net::types::{Channel, Id, channel_type, relationship},
	store::{Guild, Store},
};

pub fn guild_list(view: &View, ui: &mut UiContext) -> WidgetReaction {
	let list = (ui.build_widget(wk!()))
		.size_wh(fixed(LAYOUT_GUILD_LIST_WIDTH), FILL)
		.flex_col(GUILD_ICON_GAP)
		.pad_hv(0.0, SPACING_3)
		.clip_content()
		.scrollable()
		.build();
	{
		let is_open = view.chat.guild.is_none();
		// Someone waits for an answer there.
		let requests = view.store.related(relationship::INCOMING).len() as u32;
		let mentions = view.store.dm_mentions() + requests;
		let home = guild_button(view, ui, wk!(), is_open, false, mentions, |ui, key| {
			let theme = view.theme;
			let icon = (ui.build_widget(wk!([key])))
				.size_fixed(GUILD_ICON_SIZE, GUILD_ICON_SIZE)
				.border_radius(Vec4::splat(RADIUS_XL))
				.color(if is_open {
					theme.brand_primary
				} else {
					theme.background_tertiary
				})
				.build();
			let glyph = phosphor_icon(ui, wk!([key]), PhosphorIcon::ChatCircle, 22.0, WHITE)
				.center()
				.build();
			ui.add_child(icon, glyph);
			icon
		});
		if home.l_clicked() {
			view.act(Action::OpenGuild(None));
		}
		ui.add_child(list, home);
		let is_open = view.chat.inbox.is_open;
		let inbox = guild_button(view, ui, wk!(), is_open, false, 0, |ui, key| {
			let theme = view.theme;
			let icon = (ui.build_widget(wk!([key])))
				.size_fixed(GUILD_ICON_SIZE, GUILD_ICON_SIZE)
				.border_radius(Vec4::splat(RADIUS_XL))
				.color(theme.background_tertiary)
				.build();
			let glyph = phosphor_icon(ui, wk!([key]), PhosphorIcon::Tray, 22.0, WHITE)
				.center()
				.build();
			ui.add_child(icon, glyph);
			icon
		});
		if inbox.l_clicked() {
			view.act(Action::Inbox(InboxAction::Toggle));
		}
		ui.add_child(list, inbox);

		for guild in &view.store.guilds {
			let is_open = view.chat.guild == Some(guild.id);
			let (is_unread, mentions) = view.store.guild_unread(guild);
			let key = wk!(guild.id.0);
			let button = guild_button(view, ui, key, is_open, is_unread, mentions, |ui, key| {
				let image = (guild.icon.as_deref())
					.and_then(|hash| view.images.get(&guild_icon_url(&view.chat.media, guild.id, hash)));
				let radius = if is_open { RADIUS_XL } else { GUILD_ICON_SIZE / 2.0 };
				avatar(
					ui,
					view.theme,
					wk!([key]),
					guild.id,
					&guild.name,
					image,
					GUILD_ICON_SIZE,
					radius,
				)
			});
			if button.l_clicked() && !is_open {
				view.act(Action::OpenGuild(Some(guild.id)));
			}
			ui.add_child(list, button);
		}
	}
	list
}

/// An icon with a mark on its left when there is something new, and a number when we're mentioned.
fn guild_button(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	is_open: bool,
	is_unread: bool,
	mentions: u32,
	make_icon: impl FnOnce(&mut UiContext, WidgetKey) -> WidgetReaction,
) -> WidgetReaction {
	let button = (ui.build_widget(key))
		.size_wh(FILL, fixed(GUILD_ICON_SIZE))
		.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
		.focusable()
		.clickable()
		.build();
	{
		let mark_height = match (is_open, button.hovered(), is_unread || mentions > 0) {
			(true, ..) => Some(36.0),
			(_, true, _) => Some(20.0),
			(.., true) => Some(8.0),
			_ => None,
		};
		if let Some(height) = mark_height {
			let mark = (ui.build_widget(wk!([key])))
				.size_fixed(4.0, height)
				.color(view.theme.text_primary)
				.border_radius(Vec4::new(4.0, 4.0, 0.0, 0.0))
				.center_left()
				.build();
			ui.add_child(button, mark);
		}

		let holder = (ui.build_widget(wk!([key])))
			.size_fixed(GUILD_ICON_SIZE, GUILD_ICON_SIZE)
			.center()
			.build();
		{
			let icon = make_icon(ui, key);
			ui.add_child(holder, icon);
			if mentions > 0 {
				let badge = mention_badge(view, ui, wk!([key]), mentions, true);
				ui.add_child(holder, badge);
			}
		}
		ui.add_child(button, holder);
	}
	button
}

pub fn mention_badge(view: &View, ui: &mut UiContext, key: WidgetKey, count: u32, on_icon: bool) -> WidgetReaction {
	let badge = (ui.build_widget(key))
		.size_wh(HUG_ROUND, fixed(18.0))
		.pad_hv(SPACING_1_5, 0.0)
		.color(view.theme.status_danger)
		.border_radius(Vec4::splat(9.0));
	let badge = if on_icon {
		badge.bottom_right()
	} else {
		badge.center_right()
	}
	.build();

	let tp = view
		.theme
		.tp_regular(FONT_SIZE_XS)
		.color(WHITE)
		.font_weight(FontWeight::BOLD);
	let count = if count > 99 {
		"99+".to_owned()
	} else {
		count.to_string()
	};
	let text = ui.label(wk!([key]), &count, &tp).not_selectable().center().build();
	ui.add_child(badge, text);
	badge
}

pub fn channel_list(view: &View, ui: &mut UiContext) -> WidgetReaction {
	let theme = view.theme;
	let guild = view.chat.guild.and_then(|id| view.store.guild(id));

	let sidebar = (ui.build_widget(wk!()))
		.size_wh(fixed(LAYOUT_SIDEBAR_WIDTH), FILL)
		.flex_col(0.0)
		.clip_content()
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 1.0, 0.0, 1.0),
			Vec4::ZERO,
		)
		.build();
	{
		let header = (ui.build_widget(wk!()))
			.size_wh(FILL, fixed(LAYOUT_HEADER_HEIGHT))
			.pad_hv(SPACING_4, 0.0)
			.border(
				theme.background_modifier_accent,
				Vec4::new(0.0, 0.0, 1.0, 0.0),
				Vec4::ZERO,
			)
			.clip_content()
			.build();
		{
			let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
			let name = guild.map_or_else(|| t!("chat.home"), |g| g.name.as_str().into());
			let name = ui.label(wk!(), &name, &tp).center_left().build();
			ui.add_child(header, name);
		}
		ui.add_child(sidebar, header);

		// A list for each community, so that every one keeps its own scroll position.
		let list = (ui.build_widget(wk!(view.chat.guild.unwrap_or_default().0)))
			.size_fill()
			.flex_col(2.0)
			.pad_hv(SPACING_2, SPACING_3)
			.clip_content()
			.scrollable()
			.build();
		match guild {
			Some(guild) => {
				for channel in ordered_channels(guild) {
					let row = channel_row(view, ui, channel);
					ui.add_child(list, row);
					for thread in shown_threads(view, channel) {
						let row = channel_row(view, ui, thread);
						ui.add_child(list, row);
					}
					if channel.is_voice() {
						for state in view.store.in_voice(channel.id) {
							let key = wk!([wk!()], [&state.connection_id]);
							let row = voice::participant_row(view, ui, key, state);
							ui.add_child(list, row);
						}
					}
				}
			}
			None => {
				let dms = ordered_dms(view.store);
				for channel in &dms {
					let row = dm_row(view, ui, channel);
					ui.add_child(list, row);
				}
				if dms.is_empty() && view.store.is_ready {
					let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
					let note = ui.label(wk!(), &t!("chat.no_dms"), &tp).build();
					ui.add_child(list, note);
				}
			}
		}
		ui.add_child(sidebar, list);

		if let Some(panel) = voice::panel(view, ui) {
			ui.add_child(sidebar, panel);
		}
		let user_area = user_area(view, ui);
		ui.add_child(sidebar, user_area);
	}
	sidebar
}

/// The threads that we follow, and the one that is open. The oldest ones come first, so that nothing jumps around while
/// people write in them.
fn shown_threads<'a>(view: &View<'a>, channel: &Channel) -> Vec<&'a Channel> {
	if !channel.can_have_threads() && !channel.is_forum() {
		return Vec::new();
	}
	let mut threads = view.store.threads_of(channel);
	threads.retain(|c| view.chat.channel == Some(c.id) || (c.member.is_some() && !c.is_archived()));
	threads.sort_by_key(|c| c.id);
	threads
}

/// In the order that they are shown: loose channels first, then each category with what is in it.
/// Voice channels go below the others.
pub fn ordered_channels(guild: &Guild) -> Vec<&Channel> {
	let is_category = |c: &Channel| c.kind == channel_type::GUILD_CATEGORY;
	let category_exists = |id: Id| guild.channels.iter().any(|c| c.id == id && is_category(c));

	let children = |parent: Option<Id>| {
		let mut children: Vec<&Channel> = (guild.channels.iter())
			.filter(|c| !is_category(c) && !c.is_thread() && c.parent_id.filter(|id| category_exists(*id)) == parent)
			.collect();
		children.sort_by_key(|c| (c.is_voice(), c.position, c.id));
		children
	};

	let mut categories: Vec<&Channel> = guild.channels.iter().filter(|c| is_category(c)).collect();
	categories.sort_by_key(|c| (c.position, c.id));

	let mut ordered = children(None);
	for category in categories {
		ordered.push(category);
		ordered.extend(children(Some(category.id)));
	}
	ordered
}

/// The latest first.
fn ordered_dms(store: &Store) -> Vec<&Channel> {
	let mut dms: Vec<&Channel> = store.dms.iter().collect();
	dms.sort_by_key(|c| std::cmp::Reverse(c.last_message_id.unwrap_or(c.id)));
	dms
}

/// Everything that is on the left, in the order from top to bottom: private conversations first, then one community after
/// another. Threads come after their channel.
pub fn all_channels(store: &Store) -> Vec<&Channel> {
	let mut all = ordered_dms(store);
	for channel in store.guilds.iter().flat_map(ordered_channels) {
		all.push(channel);
		all.extend(store.threads_of(channel));
	}
	all
}

fn row_colors(view: &View, is_open: bool) -> ButtonColors {
	let theme = view.theme;
	let regular = match is_open {
		true => theme.surface_interactive_selected_bg,
		false => TRANSPARENT_BLACK,
	};
	let hovered = match is_open {
		true => theme.surface_interactive_selected_bg,
		false => theme.surface_interactive_hover_bg,
	};
	ButtonColors {
		regular: (regular, TRANSPARENT_BLACK),
		hovered: (hovered, TRANSPARENT_BLACK),
		pressed: (theme.surface_interactive_selected_bg, TRANSPARENT_BLACK),
	}
}

fn channel_row(view: &View, ui: &mut UiContext, channel: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let key = wk!(channel.id.0);
	let name = view.store.channel_name(channel);

	if channel.kind == channel_type::GUILD_CATEGORY {
		let row = (ui.build_widget(key))
			.size_wh(FILL, HUG_ROUND)
			.clickable()
			.pad_trbl(SPACING_4, SPACING_2, SPACING_1, SPACING_2)
			.clip_content()
			.build();
		let tp = (theme.tp_regular(FONT_SIZE_XS))
			.color(theme.text_tertiary)
			.font_weight(FontWeight::SEMI_BOLD);
		let text = ui.label(wk!([key]), &name, &tp).not_selectable().build();
		ui.add_child(row, text);
		view.offer_menu_about(ui, &row, About::Channel(channel.id));
		return row;
	}

	let is_open = view.chat.channel == Some(channel.id);
	let is_unread = channel.has_messages() && !is_open && view.store.is_unread(channel);
	let is_thread = channel.is_thread();
	let row = (ui.btn_box(key, row_colors(view, is_open)))
		.size_wh(FILL, fixed(if is_thread { 30.0 } else { 34.0 }))
		.pad_trbl(0.0, SPACING_2, 0.0, if is_thread { SPACING_8 } else { SPACING_2 })
		.border_radius(Vec4::splat(RADIUS_MD))
		.clip_content()
		.build();
	{
		let color = match () {
			_ if is_open => theme.surface_interactive_selected_color,
			_ if is_unread || row.hovered() => theme.text_primary,
			_ => theme.text_tertiary,
		};
		let label = ui
			.build_widget(wk!([key]))
			.size_hug_round()
			.flex_row(SPACING_2)
			.center_left()
			.build();
		{
			let (icon_size, font_size) = match is_thread {
				true => (15.0, FONT_SIZE_SM),
				false => (18.0, FONT_SIZE_MD),
			};
			let icon = phosphor_icon(ui, wk!([key]), channel_icon(channel), icon_size, color)
				.center()
				.build();
			ui.add_child(label, icon);

			let weight = if is_unread {
				FontWeight::SEMI_BOLD
			} else {
				FontWeight::MEDIUM
			};
			let tp = theme.tp_regular(font_size).color(color).font_weight(weight);
			let text = ui.label(wk!([key]), &name, &tp).not_selectable().center().build();
			ui.add_child(label, text);
		}
		ui.add_child(row, label);

		let mentions = view.store.mentions(channel.id);
		if mentions > 0 && !is_open {
			let badge = mention_badge(view, ui, wk!([key]), mentions, false);
			ui.add_child(row, badge);
		}
	}

	if row.l_clicked() {
		view.act(match channel.kind {
			_ if channel.is_text() || channel.is_forum() => Action::OpenChannel(channel.id),
			// The first click joins, unless we're in another call. Then it only shows who is there.
			channel_type::GUILD_VOICE => Action::OpenVoice(channel.id),
			channel_type::GUILD_LINK if channel.url.is_some() => {
				Action::OpenUrl(channel.url.clone().unwrap_or_default())
			}
			_ => Action::Toast(t!("chat.kind_unsupported").into_owned()),
		});
	}
	view.offer_menu_about(ui, &row, About::Channel(channel.id));
	row
}

fn dm_row(view: &View, ui: &mut UiContext, channel: &Channel) -> WidgetReaction {
	let is_open = view.chat.channel == Some(channel.id);
	let is_unread = !is_open && view.store.is_unread(channel);
	let mentions = if is_open { 0 } else { view.store.mentions(channel.id) };
	let name = view.store.channel_name(channel);
	// A group has no single face.
	let person = match (channel.kind, &channel.recipients[..]) {
		(channel_type::DM, [user, ..]) => user.id,
		_ => channel.id,
	};

	let row = person_row(view, ui, wk!(channel.id.0), person, &name, is_open, is_unread, mentions);
	if row.l_clicked() {
		view.act(Action::OpenChannel(channel.id));
	}
	match person == channel.id {
		true => view.offer_menu_about(ui, &row, About::Channel(channel.id)),
		false => view.offer_menu(ui, &row, person),
	}
	row
}

pub fn person_row(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	id: Id,
	name: &str,
	is_open: bool,
	is_unread: bool,
	mentions: u32,
) -> WidgetReaction {
	let theme = view.theme;
	let row = (ui.btn_box(key, row_colors(view, is_open)))
		.size_wh(FILL, fixed(44.0))
		.pad_hv(SPACING_2, 0.0)
		.border_radius(Vec4::splat(RADIUS_MD))
		.clip_content()
		.build();
	{
		let label = ui
			.build_widget(wk!([key]))
			.size_hug_round()
			.flex_row(SPACING_3)
			.center_left()
			.build();
		{
			let picture = user_avatar(view, ui, wk!([key]), id, name, 32.0);
			ui.add_child(label, picture);

			let (color, weight) = match is_open || is_unread || row.hovered() {
				true => (theme.text_primary, FontWeight::SEMI_BOLD),
				false => (theme.text_tertiary, FontWeight::MEDIUM),
			};
			let tp = theme.tp_regular(FONT_SIZE_MD).color(color).font_weight(weight);
			let text = ui.label(wk!([key]), name, &tp).not_selectable().center().build();
			ui.add_child(label, text);
		}
		ui.add_child(row, label);

		if mentions > 0 {
			let badge = mention_badge(view, ui, wk!([key]), mentions, false);
			ui.add_child(row, badge);
		}
	}
	row
}

pub fn user_avatar(view: &View, ui: &mut UiContext, key: WidgetKey, user: Id, name: &str, size: f32) -> WidgetReaction {
	let hash = view.store.users.get(&user).and_then(|u| u.avatar.as_deref());
	let image = hash.and_then(|hash| view.images.get(&avatar_url(&view.chat.media, user, hash)));
	avatar(ui, view.theme, key, user, name, image, size, size / 2.0)
}

fn user_area(view: &View, ui: &mut UiContext) -> WidgetReaction {
	let theme = view.theme;
	let me = &view.store.me;

	let area = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(LAYOUT_USER_AREA_HEIGHT))
		.pad_hv(USER_AREA_PADDING_X, 0.0)
		.border(
			theme.background_modifier_accent,
			Vec4::new(1.0, 0.0, 0.0, 0.0),
			Vec4::ZERO,
		)
		.clip_content()
		.build();
	{
		let person = ui
			.build_widget(wk!())
			.size_hug_round()
			.flex_row(SPACING_3)
			.center_left()
			.build();
		{
			let picture = user_avatar(view, ui, wk!(), me.id, me.display_name(), USER_AREA_CONTENT_HEIGHT);
			ui.add_child(person, picture);

			let labels = ui.build_widget(wk!()).size_hug_round().flex_col(0.0).center().build();
			{
				if view.store.is_ready {
					let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::SEMI_BOLD);
					let name = ui.label(wk!(), me.display_name(), &tp).build();
					ui.add_child(labels, name);
				}
				let (status, color) = match view.chat.connection {
					Connection::Connecting => (t!("chat.connecting"), theme.text_tertiary),
					Connection::Online => {
						let status = view.store.status;
						(status_name(status).into(), status_color(theme, status))
					}
					Connection::Reconnecting => (t!("chat.connecting"), theme.status_warning),
					Connection::Offline => (t!("chat.offline"), theme.status_danger),
				};
				let line = (ui.build_widget(wk!())).size_hug_round().flex_row(SPACING_1_5).build();
				let status = ui
					.label(wk!(), &status, &theme.tp_regular(FONT_SIZE_XS).color(color))
					.build();
				ui.add_child(line, status);
				if let Some(ping) = view.chat.ping.filter(|_| view.chat.connection == Connection::Online) {
					let ping = t!("connection.milliseconds", number => ping.as_millis().max(1));
					let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
					let ping = ui.label(wk!(), &ping, &tp).build();
					ui.add_child(line, ping);
				}
				ui.add_child(labels, line);
			}
			ui.add_child(person, labels);
		}
		ui.add_child(area, person);

		let button = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.icon_start(Some(PhosphorIcon::GearSix))
			.size(ButtonSize::Small)
			.anchorigin(Anchor::CENTER_RIGHT)
			.build(ui, theme, wk!());
		if button.l_clicked() {
			view.act(Action::OpenSettings(Section::Account));
		}
		ui.add_child(area, button);
	}
	area
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn channel_order() {
		let channels = json!([
			{"id": "1", "type": 2, "name": "voice", "position": 0},
			{"id": "2", "type": 0, "name": "loose", "position": 5},
			{"id": "3", "type": 4, "name": "second category", "position": 2},
			{"id": "4", "type": 4, "name": "first category", "position": 1},
			{"id": "5", "type": 0, "name": "in second", "position": 0, "parent_id": "3"},
			{"id": "6", "type": 0, "name": "in first, b", "position": 1, "parent_id": "4"},
			{"id": "7", "type": 0, "name": "in first, a", "position": 0, "parent_id": "4"},
			{"id": "8", "type": 0, "name": "in a hidden category", "position": 9, "parent_id": "99"},
		]);
		let mut guild = Guild::default();
		guild.channels = serde_json::from_value(channels).unwrap();
		let ids: Vec<u64> = ordered_channels(&guild).iter().map(|c| c.id.0).collect();
		assert_eq!(ids, [2, 8, 1, 4, 7, 6, 3, 5]);
	}
}
