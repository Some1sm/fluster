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

//! The messages of the open channel.
//!
//! The list is anchored to its bottom: scroll position 0 is the newest message, and loading older ones
//! doesn't move anything. Messages far outside of the screen are only drawn as empty space of the same
//! size, which keeps long histories cheap.

use std::{
	collections::{HashMap, HashSet},
	time::Duration,
};

use jiff::Zoned;
use rust_i18n::t;
use uing::{
	UiContext, WidgetId, WidgetKey, WidgetReaction, WidgetRect,
	components::ButtonColors,
	glam::{Vec2, Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{
	Action, Side, View,
	composer::shorten,
	files::file_icon,
	has_hash,
	markup::{self, link},
	menu::About,
	sidebar::user_avatar,
	viewer::{Link, Source, clock, download},
};
use crate::gui::components::label::Label;
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon},
		},
		images::{fit, thumbnail_url},
		text,
		theme::*,
	},
	net::{
		types::{Attachment, Channel, Embed, EmbedMedia, Emoji, Id, Message, channel_type, message_type},
		viewer::Kind,
	},
	store::{Log, Pending},
};

const AVATAR_SIZE: f32 = 40.0;
/// Everything in a message is lined up at this distance from the left.
const TEXT_INDENT: f32 = SPACING_4 + AVATAR_SIZE + SPACING_4;
const MAX_IMAGE_SIZE: (f64, f64) = (400.0, 300.0);
/// How far outside of the screen messages are still drawn, so that they are there when scrolling.
const OVERDRAW: f32 = 600.0;
/// Consecutive messages of the same person share a header if they aren't further apart than this.
const GROUP_SECONDS: i64 = 7 * 60;

const QUICK_REACTIONS: [&str; 3] = ["👍", "❤️", "😂"];

/// What decides the height of a message, apart from its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct RowShape {
	id: Id,
	has_header: bool,
	has_date: bool,
}

#[derive(Debug, Default)]
pub struct ListState {
	width: f32,
	heights: HashMap<RowShape, f32>,
	/// The ones that were really drawn in the last frame, so that their sizes can be trusted.
	drawn: HashSet<RowShape>,
	/// While reading older messages, newer ones wait so that nothing moves.
	frozen_at: Option<Id>,
}

impl ListState {
	pub fn forget_size(&mut self, id: Id) {
		self.heights.retain(|shape, _| shape.id != id);
		self.drawn.retain(|shape| shape.id != id);
	}

	/// Show some of the newer messages that wait, but not so many that the place gets lost. Returns whether
	/// there are no more after that.
	pub fn show_newer(&mut self, log: &Log) -> bool {
		const STEP: usize = 8;

		let shown = match self.frozen_at {
			Some(id) => log.messages.partition_point(|m| m.id <= id),
			None => log.messages.len(),
		};
		let shown = (shown + STEP).min(log.messages.len());
		self.frozen_at = shown.checked_sub(1).map(|last| log.messages[last].id);
		shown == log.messages.len()
	}
}

fn solved_rect(ui: &UiContext, key: WidgetKey) -> Option<WidgetRect> {
	let rect = ui.widgets.get_from_key_hash(key.hash())?.solved_rect();
	(rect.size.x > 0.0).then_some(rect)
}

pub fn header(view: &View, ui: &mut UiContext, channel: &Channel) -> WidgetReaction {
	let theme = view.theme;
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
		let row = ui
			.build_widget(wk!())
			.size_hug_round()
			.flex_row(SPACING_2)
			.center_left()
			.build();
		if has_hash(channel.kind) || channel.is_voice() || channel.is_thread() || channel.is_forum() {
			let icon = match () {
				_ if channel.is_voice() => PhosphorIcon::SpeakerHigh,
				_ if has_hash(channel.kind) => PhosphorIcon::Hash,
				_ => PhosphorIcon::Chats,
			};
			let icon = phosphor_icon(ui, wk!(), icon, 20.0, theme.text_tertiary)
				.center()
				.build();
			ui.add_child(row, icon);
		}

		let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
		let name = ui.label(wk!(), &view.store.channel_name(channel), &tp).center().build();
		ui.add_child(row, name);

		let parent = channel.parent_id.filter(|_| channel.is_thread());
		if let Some(parent) = parent.and_then(|id| view.store.channel(id)) {
			let hash = if has_hash(parent.kind) { "#" } else { "" };
			let label = t!("threads.in", name => format!("{hash}{}", view.store.channel_name(parent)));
			let back = (ButtonBuilder::new())
				.style(ButtonStyle::GhostMuted)
				.size(ButtonSize::Small)
				.label(Some(&label))
				.build(ui, theme, wk!());
			if back.l_clicked() {
				view.act(Action::OpenChannel(parent.id));
			}
			ui.add_child(row, back);
		}

		if let Some(topic) = channel.topic.as_ref().filter(|topic| !topic.is_empty()) {
			let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
			let topic = format!("  {}", text::preview(topic, &view.names()));
			let topic = ui.label(wk!(), &topic, &tp).center().build();
			ui.add_child(row, topic);
		}
		ui.add_child(header, row);

		// Long topics go behind the buttons.
		let buttons = (ui.build_widget(wk!()))
			.size_hug_round()
			.flex_row(SPACING_2)
			.color(theme.background_secondary_lighter)
			.center_right()
			.build();
		if channel.is_thread() {
			let is_in = channel.member.is_some();
			let label = if is_in { t!("threads.leave") } else { t!("threads.join") };
			let button = (ButtonBuilder::new())
				.style(if is_in {
					ButtonStyle::Secondary
				} else {
					ButtonStyle::Primary
				})
				.size(ButtonSize::Small)
				.label(Some(&label))
				.anchorigin(uing::Anchor::CENTER)
				.build(ui, theme, wk!());
			if button.l_clicked() {
				view.act(Action::JoinThread(channel.id, !is_in));
			}
			// Nobody can join an archived one, but writing something in it brings it back.
			if is_in || !channel.is_archived() {
				ui.add_child(buttons, button);
			}
		}
		let tool = |ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, style: ButtonStyle, action: Action| {
			let button = (ButtonBuilder::new())
				.style(style)
				.size(ButtonSize::Small)
				.icon_start(Some(icon))
				.build(ui, theme, key);
			if button.l_clicked() {
				view.act(action);
			}
			ui.add_child(buttons, button);
		};
		let idle = ButtonStyle::GhostMuted;
		let can_be_called = matches!(channel.kind, channel_type::DM | channel_type::GROUP_DM);
		if can_be_called && !view.chat.calls.is_in(channel.id) {
			tool(ui, wk!(), PhosphorIcon::Phone, idle, Action::StartCall(channel.id));
		}
		if channel.is_voice() {
			let style = match () {
				_ if view.chat.shows_messages(channel) => ButtonStyle::Secondary,
				_ if view.store.is_unread(channel) => ButtonStyle::Primary,
				_ => idle,
			};
			tool(ui, wk!(), PhosphorIcon::ChatCircle, style, Action::ToggleVoiceChat);
		}
		let with_threads = match channel.can_have_threads() {
			true => Some(channel.id),
			false => parent,
		};
		if let Some(with_threads) = with_threads {
			let style = match view.shown_threads() {
				Some(_) if view.chat.search.is_none() => ButtonStyle::Secondary,
				_ => idle,
			};
			tool(
				ui,
				wk!(),
				PhosphorIcon::Chats,
				style,
				Action::ToggleThreads(with_threads),
			);
		}
		if channel.has_messages() {
			let action = match view.chat.search {
				Some(_) => Action::CloseSearch,
				None => Action::OpenSearch,
			};
			tool(ui, wk!(), PhosphorIcon::MagnifyingGlass, idle, action);
			let style = match view.shown_side() {
				Some(Side::Files) => ButtonStyle::Secondary,
				_ => idle,
			};
			tool(
				ui,
				wk!(),
				PhosphorIcon::FolderOpen,
				style,
				Action::ToggleSide(Side::Files),
			);
		}
		if channel.guild_id.is_some() {
			let style = match view.shown_side() {
				Some(Side::Details) => ButtonStyle::Secondary,
				_ => idle,
			};
			tool(ui, wk!(), PhosphorIcon::Info, style, Action::ToggleSide(Side::Details));
		}
		if channel.guild_id.is_some() && !channel.is_thread() {
			tool(ui, wk!(), PhosphorIcon::Users, idle, Action::ToggleMembers);
		}
		ui.add_child(header, buttons);
	}
	header
}

pub fn message_list(view: &View, ui: &mut UiContext, channel: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let area = ui.build_widget(wk!()).size_fill().build();
	// Set while looking at a place in the history.
	let context = (view.store.context.as_ref()).filter(|context| context.channel == channel.id);
	let Some(log) = view.store.shown_log(channel.id) else {
		return area;
	};

	if let Some(error) = &log.error {
		let holder = ui
			.build_widget(wk!())
			.size_hug_round()
			.flex_col(SPACING_3)
			.center()
			.build();
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary);
		let text = ui
			.label(wk!(), &t!("chat.load_failed", error => error), &tp)
			.center()
			.build();
		ui.add_child(holder, text);
		let retry = ButtonBuilder::new()
			.label(Some(&t!("chat.retry")))
			.anchorigin(uing::Anchor::CENTER)
			.build(ui, theme, wk!());
		if retry.l_clicked() {
			view.act(Action::Reload);
		}
		ui.add_child(holder, retry);
		ui.add_child(area, holder);
		return area;
	}
	if !log.loaded {
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
		let text = ui.label(wk!(), &t!("chat.loading"), &tp).center().build();
		ui.add_child(area, text);
		return area;
	}

	// A new key starts at the bottom again.
	let list_key = wk!([wk!(channel.id.0)], view.chat.generation);
	let end_key = wk!([list_key]);
	let viewport = solved_rect(ui, list_key);
	let is_at_bottom = match (viewport, solved_rect(ui, end_key)) {
		(Some(viewport), Some(end)) => end.pos.y <= viewport.pos.y + viewport.size.y + 40.0,
		_ => true,
	};

	let mut list_state = view.chat.list.borrow_mut();
	let list_state = &mut *list_state;
	if let Some(viewport) = viewport
		&& viewport.size.x != list_state.width
	{
		list_state.width = viewport.size.x;
		list_state.heights.clear();
		list_state.drawn.clear();
	}

	list_state.frozen_at = match is_at_bottom && context.is_none() {
		true => None,
		false => list_state.frozen_at.or(log.messages.last().map(|m| m.id)),
	};
	let shown = match list_state.frozen_at {
		Some(id) => log.messages.partition_point(|m| m.id <= id),
		None => log.messages.len(),
	};

	let list = (ui.build_widget(list_key))
		.size_fill()
		.flex_col(0.0)
		.pad_trbl(SPACING_4, 0.0, 0.0, 0.0)
		.bottom_left()
		.clip_content()
		.scrollable()
		.build();
	{
		let start_key = wk!([list_key]);
		let start = list_start(view, ui, start_key, channel, log);
		ui.add_child(list, start);
		if let (Some(viewport), Some(start)) = (viewport, solved_rect(ui, start_key))
			&& log.has_older
			&& !log.loading
			&& start.pos.y + start.size.y > viewport.pos.y - OVERDRAW
		{
			view.act(Action::LoadOlder);
		}

		let now = Zoned::now();
		let mut previous: Option<(&Message, Zoned)> = None;
		let mut drawn = HashSet::new();
		for message in &log.messages[..shown] {
			let time = text::local(message.timestamp);
			let has_date = previous
				.as_ref()
				.is_none_or(|(_, previous)| previous.date() != time.date());
			let shape = RowShape {
				id: message.id,
				has_header: has_date
					|| previous
						.as_ref()
						.is_none_or(|(previous, _)| !continues(previous, message)),
				has_date,
			};

			let key = wk!([list_key], message.id.0);
			let rect = solved_rect(ui, key);
			if let Some(rect) = rect
				&& list_state.drawn.contains(&shape)
			{
				list_state.heights.insert(shape, rect.size.y);
			}
			let far_away = match (viewport, rect, list_state.heights.get(&shape)) {
				(Some(viewport), Some(rect), Some(height)) => {
					let is_above = rect.pos.y + rect.size.y < viewport.pos.y - OVERDRAW;
					let is_below = rect.pos.y > viewport.pos.y + viewport.size.y + OVERDRAW;
					(is_above || is_below).then_some(*height)
				}
				_ => None,
			};

			let row = match far_away {
				Some(height) => ui.build_widget(key).size_wh(FILL, fixed(height)).build(),
				None => {
					drawn.insert(shape);
					message_row(view, ui, key, message, &shape, &time, &now)
				}
			};
			ui.add_child(list, row);
			previous = Some((message, time));
		}
		list_state.drawn = drawn;

		let is_target_missing = context.is_some_and(|c| log.messages.iter().all(|m| m.id != c.target));
		if is_target_missing {
			note(view, ui, wk!([list_key]), list.id(), &t!("search.message_gone"));
		}
		if context.is_some_and(|context| context.has_newer) || (context.is_some() && shown < log.messages.len()) {
			let holder = (ui.build_widget(wk!([list_key])))
				.size_hug_round()
				.pad_trbl(SPACING_3, 0.0, 0.0, TEXT_INDENT)
				.build();
			let newer = (ButtonBuilder::new())
				.style(ButtonStyle::Secondary)
				.size(ButtonSize::Small)
				.label(Some(&t!("chat.show_newer")))
				.build(ui, theme, wk!([list_key]));
			if newer.l_clicked() {
				view.act(Action::ShowNewer);
			}
			ui.add_child(holder, newer);
			ui.add_child(list, holder);
		}

		if shown == log.messages.len() && context.is_none() {
			for pending in &log.pending {
				let row = pending_row(view, ui, list_key, pending);
				ui.add_child(list, row);
			}
		}

		let end = ui.build_widget(end_key).size_wh(FILL, fixed(SPACING_4)).build();
		ui.add_child(list, end);
	}
	ui.add_child(area, list);

	if is_at_bottom && context.is_none() {
		let is_kept = view.chat.kept_unread == Some(channel.id);
		if view.is_window_focused && view.store.has_unread(channel) && !is_kept {
			view.act(Action::MarkRead);
		}
	} else {
		let waiting = match context {
			Some(_) => 0,
			None => log.messages.len() - shown + log.pending.len(),
		};
		let label = match waiting {
			0 => t!("chat.jump_to_latest"),
			_ => t!("chat.new_messages", count => waiting),
		};
		let holder = ui
			.build_widget(wk!())
			.size_hug_round()
			.pad_all(SPACING_3)
			// The button for newer messages is below the last one, on the left.
			.anchorigin(match context {
				Some(_) => uing::Anchor::BOTTOM_RIGHT,
				None => uing::Anchor::BOTTOM_CENTER,
			})
			.build();
		let jump = ButtonBuilder::new()
			.style(if waiting > 0 {
				ButtonStyle::Primary
			} else {
				ButtonStyle::Secondary
			})
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::CaretDown))
			.label(Some(&label))
			.build(ui, theme, wk!());
		if jump.l_clicked() {
			view.act(Action::JumpToLatest);
		}
		ui.add_child(holder, jump);
		ui.add_child(area, holder);
	}

	area
}

fn list_start(view: &View, ui: &mut UiContext, key: WidgetKey, channel: &Channel, log: &Log) -> WidgetReaction {
	let start = (ui.build_widget(key))
		.size_wh(FILL, fixed(48.0))
		.pad_hv(SPACING_4, 0.0)
		.build();
	let text = match log.has_older {
		true => t!("chat.loading_older"),
		false => t!("chat.beginning", name => view.store.channel_name(channel)),
	};
	let tp = view.theme.tp_regular(FONT_SIZE_SM).color(view.theme.text_tertiary);
	let text = ui.label(wk!([key]), &text, &tp).center_left().build();
	ui.add_child(start, text);
	start
}

/// Whether someone wrote it, as opposed to the server announcing something.
pub fn is_written(message: &Message) -> bool {
	matches!(message.kind, message_type::DEFAULT | message_type::REPLY)
}

/// Whether a message can go below the previous one without a header of its own.
fn continues(previous: &Message, message: &Message) -> bool {
	is_written(previous)
		&& message.kind == message_type::DEFAULT
		&& previous.author.id == message.author.id
		// Webhooks and bots can use another name for each message.
		&& previous.author.username == message.author.username
		&& message.timestamp.as_second() - previous.timestamp.as_second() < GROUP_SECONDS
}

fn message_row(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	message: &Message,
	shape: &RowShape,
	time: &Zoned,
	now: &Zoned,
) -> WidgetReaction {
	let theme = view.theme;
	let me = view.store.me.id;
	let is_mine = message.author.id == me;
	let copy = starter_copy(message);
	let is_copy = copy.is_some();
	let message = copy.as_ref().unwrap_or(message);
	let thread = view.store.thread_at(message).filter(|_| !is_copy);

	let row = ui.build_widget(key).size_wh(FILL, HUG_ROUND).flex_col(0.0).build();

	if shape.has_date {
		let divider = date_divider(view, ui, wk!([key]), time);
		ui.add_child(row, divider);
	}

	let is_mention = !is_mine
		&& message.guild_id.or(view.chat.guild).is_some()
		&& (message.mention_everyone || message.mentions.iter().any(|user| user.id == me));
	let is_target = [view.chat.reply_to, view.chat.editing].contains(&Some(message.id))
		|| (view.chat.menu).is_some_and(|menu| menu.about == About::Message(message.id))
		|| (view.store.context.as_ref()).is_some_and(|context| context.target == message.id);
	let body_key = wk!([key]);
	let body = (ui.build_widget(body_key))
		.size_wh(FILL, HUG_ROUND)
		.pad_trbl(if shape.has_header { SPACING_3 } else { 2.0 }, 0.0, 2.0, 0.0)
		.clickable();
	let is_hovered = body.reaction().hovered();
	let body = match () {
		_ if is_target => body.color(theme.background_modifier_selected),
		_ if is_mention => body.color(theme.markup_mention_fill),
		_ if is_hovered => body.color(theme.background_modifier_hover),
		_ => body,
	};
	let body = body.build();

	if !is_written(message) {
		let line = (ui.build_widget(wk!([key])))
			.size_wh(FILL, HUG_ROUND)
			.pad_trbl(0.0, SPACING_4, 0.0, TEXT_INDENT)
			.flex_col(SPACING_1)
			.build();
		let name = view.store.user_name(view.chat.guild, message.author.id);
		let text = format!("{}  ·  {}", system_text(message, name), text::message_time(time, now));
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary).multiline();
		let text = ui.label(wk!([key]), &text, &tp).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(line, text);
		if let Some(thread) = thread {
			let chip = thread_chip(view, ui, wk!([key]), thread);
			ui.add_child(line, chip);
		}
		ui.add_child(body, line);
		ui.add_child(row, body);
		return row;
	}

	// Before the menus of what is inside of it, so that those win.
	if !is_copy {
		view.offer_menu_about(ui, &body, About::Message(message.id));
	}

	if shape.has_header {
		let holder = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.pad_trbl(
				if message.kind == message_type::REPLY { 24.0 } else { 2.0 },
				0.0,
				0.0,
				SPACING_4,
			)
			.clickable()
			.build();
		view.offer_menu(ui, &holder, message.author.id);
		let name = message.author.display_name();
		let picture = user_avatar(view, ui, wk!([key]), message.author.id, name, AVATAR_SIZE);
		ui.add_child(holder, picture);
		ui.add_child(body, holder);
	}

	let content = (ui.build_widget(wk!([key])))
		.size_wh(FILL, HUG_ROUND)
		.pad_trbl(0.0, SPACING_4, 0.0, TEXT_INDENT)
		.flex_col(SPACING_1)
		.build();
	{
		if message.kind == message_type::REPLY {
			let quote = quoted_message(view, ui, wk!([key]), message);
			ui.add_child(content, quote);
		}
		if shape.has_header {
			let header = message_header(view, ui, wk!([key]), message, &text::message_time(time, now));
			ui.add_child(content, header);
		}

		let parent = content.id();
		let snapshot = message.message_snapshots.first();
		if snapshot.is_some() {
			note(view, ui, wk!([key]), parent, &t!("chat.forwarded"));
		}
		markup::draw(view, ui, wk!([key]), parent, &message.content, Some(message.id));
		if message.edited_timestamp.is_some() {
			note(view, ui, wk!([key]), parent, &t!("chat.edited"));
		}
		attachments(view, ui, wk!([key]), parent, message, &message.attachments);
		embeds(view, ui, wk!([key]), parent, message, &message.embeds);
		if let Some(snapshot) = snapshot {
			markup::draw(view, ui, wk!([key]), parent, &snapshot.content, Some(message.id));
			attachments(view, ui, wk!([key]), parent, message, &snapshot.attachments);
			embeds(view, ui, wk!([key]), parent, message, &snapshot.embeds);
		}
		for (i, sticker) in message.stickers.iter().enumerate() {
			note(
				view,
				ui,
				wk!([key], i),
				parent,
				&t!("chat.sticker", name => sticker.name),
			);
		}
		if message.poll.is_some() {
			note(view, ui, wk!([key]), parent, &t!("chat.poll"));
		}
		if !message.reactions.is_empty() {
			let reactions = reactions(view, ui, wk!([key]), message);
			ui.add_child(content, reactions);
		}
		if let Some(thread) = thread {
			let chip = thread_chip(view, ui, wk!([key]), thread);
			ui.add_child(content, chip);
		}
	}
	ui.add_child(body, content);

	if (is_hovered || view.chat.confirm_delete == Some(message.id)) && !is_copy {
		let toolbar = toolbar(view, ui, wk!([key]), message, is_mine, thread.is_none());
		ui.add_child(body, toolbar);
	}

	ui.add_child(row, body);
	row
}

/// A thread starts with the message that it's about. The real one is somewhere else, so nothing can be done with this.
fn starter_copy(message: &Message) -> Option<Message> {
	let original = (message.referenced_message.as_ref()).filter(|_| message.kind == message_type::THREAD_STARTER)?;
	Some(Message {
		kind: message_type::DEFAULT,
		author: original.author.clone(),
		content: original.content.clone(),
		attachments: original.attachments.clone(),
		embeds: original.embeds.clone(),
		..message.clone()
	})
}

/// Opens the thread that belongs to a message.
fn thread_chip(view: &View, ui: &mut UiContext, key: WidgetKey, thread: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let colors = ButtonColors {
		regular: (theme.background_secondary, theme.background_modifier_accent),
		hovered: (theme.background_tertiary, theme.text_tertiary),
		pressed: (theme.background_tertiary, theme.brand_primary),
	};
	let chip = (ui.btn_box(key, colors))
		.size_wh(HUG_ROUND, fixed(30.0))
		.pad_hv(SPACING_3, 0.0)
		.flex_row(SPACING_2)
		.border_width(Vec4::ONE)
		.border_radius(Vec4::splat(RADIUS_MD))
		.clip_content()
		.build();
	let icon = phosphor_icon(ui, wk!([key]), PhosphorIcon::Chats, 15.0, theme.text_secondary)
		.center()
		.build();
	ui.add_child(chip, icon);
	let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::SEMI_BOLD);
	let name = view.store.channel_name(thread);
	let name = ui.label(wk!([key]), &name, &tp).not_selectable().center().build();
	ui.add_child(chip, name);
	let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
	let count = super::threads::count(thread);
	let count = ui.label(wk!([key]), &count, &tp).not_selectable().center().build();
	ui.add_child(chip, count);
	if chip.l_clicked() {
		view.act(Action::OpenChannel(thread.id));
	}
	chip
}

fn date_divider(view: &View, ui: &mut UiContext, key: WidgetKey, time: &Zoned) -> WidgetReaction {
	let theme = view.theme;
	let divider = (ui.build_widget(key))
		.size_wh(FILL, fixed(36.0))
		.pad_hv(SPACING_4, 0.0)
		.flex_row(SPACING_3)
		.build();
	for i in 0..2 {
		let line = (ui.build_widget(wk!([key], i)))
			.size_wh(FILL, fixed(1.0))
			.color(theme.background_modifier_accent)
			.center()
			.build();
		ui.add_child(divider, line);
		if i == 0 {
			let tp = (theme.tp_regular(FONT_SIZE_XS))
				.color(theme.text_tertiary)
				.font_weight(FontWeight::SEMI_BOLD);
			let date = time.strftime("%-d %B %Y").to_string();
			let date = ui.label(wk!([key]), &date, &tp).not_selectable().center().build();
			ui.add_child(divider, date);
		}
	}
	divider
}

fn message_header(view: &View, ui: &mut UiContext, key: WidgetKey, message: &Message, time: &str) -> WidgetReaction {
	let theme = view.theme;
	let author = message.author.id;
	let color = (view.store.user_color(view.chat.guild, author)).map_or(theme.text_primary, |rgb| (rgb << 8) | 0xff);

	let header = ui.build_widget(key).size_hug_round().flex_row(SPACING_2).build();
	let tp = theme
		.tp_regular(FONT_SIZE_MD)
		.color(color)
		.font_weight(FontWeight::SEMI_BOLD);
	// Bots can write under another name than their own, and nicknames are for people.
	let name = match message.author.bot {
		true => message.author.display_name(),
		false => view.store.user_name(view.chat.guild, author),
	};
	let holder = (ui.build_widget(wk!([key]))).size_hug_round().clickable().build();
	view.offer_menu(ui, &holder, author);
	let name = ui.label(wk!([key]), name, &tp).build();
	ui.add_child(holder, name);
	ui.add_child(header, holder);

	if message.author.bot {
		let badge = (ui.build_widget(wk!([key])))
			.size_wh(HUG_ROUND, fixed(16.0))
			.pad_hv(SPACING_1, 0.0)
			.color(theme.brand_primary)
			.border_radius(Vec4::splat(RADIUS_SM))
			.center()
			.build();
		let tp = theme.tp_regular(10.0).color(WHITE).font_weight(FontWeight::BOLD);
		let text = ui.label(wk!([key]), "BOT", &tp).not_selectable().center().build();
		ui.add_child(badge, text);
		ui.add_child(header, badge);
	}

	let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
	let time = ui.label(wk!([key]), time, &tp).not_selectable().center().build();
	ui.add_child(header, time);
	header
}

/// The first line of what a message answers to.
fn quoted_message(view: &View, ui: &mut UiContext, key: WidgetKey, message: &Message) -> WidgetReaction {
	let theme = view.theme;
	let quote = (ui.build_widget(key))
		.size_wh(FILL, fixed(20.0))
		.flex_row(SPACING_2)
		.clip_content()
		.build();
	let icon = phosphor_icon(ui, wk!([key]), PhosphorIcon::ArrowBendUpLeft, 14.0, theme.text_tertiary)
		.center()
		.build();
	ui.add_child(quote, icon);

	let text = match &message.referenced_message {
		Some(original) => {
			let name = view.store.user_name(view.chat.guild, original.author.id);
			format!("{name}  {}", text::preview(&original.content, &view.names()))
		}
		None => t!("chat.original_deleted").into_owned(),
	};
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
	let text = ui.label(wk!([key]), &text, &tp).not_selectable().center().build();
	ui.add_child(quote, text);
	quote
}

fn note(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, text: &str) {
	let tp = view.theme.tp_regular(FONT_SIZE_XS).color(view.theme.text_tertiary);
	let note = ui.label(key, text, &tp).not_selectable().build();
	ui.add_child(parent, note);
}

fn attachments(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	parent: WidgetId,
	message: &Message,
	attachments: &[Attachment],
) {
	for (i, attachment) in attachments.iter().enumerate() {
		let key = wk!([key], i);
		let is_kind = |kind| attachment.content_type.as_deref().is_some_and(|t| t.starts_with(kind));
		let (is_image, is_video) = (is_kind("image/"), is_kind("video/"));
		let source = source(message, attachment);

		if (is_image || is_video) && attachment.nsfw != Some(true) {
			let size = (
				attachment.width.unwrap_or_default(),
				attachment.height.unwrap_or_default(),
			);
			if let Some(proxy_url) = &attachment.proxy_url
				&& let Some(picture) = picture(view, ui, key, proxy_url, size)
			{
				if is_video {
					play_mark(ui, wk!([key]), &picture, attachment.duration, view);
				}
				point_at(view, &picture, &source);
				let is_saving = save_button(view, ui, wk!([key]), &picture, &source);
				if picture.l_clicked() && !is_saving {
					view.act(open_file(source));
				}
				ui.add_child(parent, picture);
				continue;
			}
		}

		if (is_image || is_video) && attachment.nsfw == Some(true) {
			note(view, ui, wk!([key]), parent, &t!("chat.attachment_nsfw"));
		}
		let chip = attachment_chip(view, ui, key, source, attachment);
		ui.add_child(parent, chip);
	}
}

pub fn source(message: &Message, attachment: &Attachment) -> Source {
	Source {
		channel: message.channel_id,
		message: message.id,
		attachment: attachment.id,
		link: None,
		name: attachment.filename.clone(),
		size: attachment.size,
		kind: Kind::of(&attachment.filename, attachment.content_type.as_deref()),
	}
}

/// The picture or the video of a preview, if Fluster can show it. Videos of websites like YouTube only play there.
fn embed_source(message: &Message, embed: &Embed) -> Option<Source> {
	let is_media = |media: &&EmbedMedia| {
		let content_type = media.content_type.as_deref().unwrap_or_default();
		content_type.starts_with("video/") || content_type.starts_with("audio/")
	};
	let (media, kind) = match &embed.video {
		Some(video) => (Some(video).filter(is_media)?, Kind::Media),
		None => (embed.image.as_ref().or(embed.thumbnail.as_ref())?, Kind::Image),
	};
	let url = media.proxy_url.clone()?;
	let address = media.url.as_deref().unwrap_or(&url);
	Some(Source {
		channel: message.channel_id,
		message: message.id,
		attachment: None,
		name: file_name(address, media.content_type.as_deref()),
		size: 0,
		kind: Some(kind),
		link: Some(Link {
			url,
			width: media.width.unwrap_or_default(),
			height: media.height.unwrap_or_default(),
		}),
	})
}

/// A name for what is at an address.
fn file_name(address: &str, content_type: Option<&str>) -> String {
	let path = address.split(['?', '#']).next().unwrap_or_default();
	let name = path
		.rsplit('/')
		.next()
		.filter(|name| !name.is_empty())
		.unwrap_or("file");
	// This is meant for something else that looks the same, apart from plus signs.
	let name = name.replace('+', "%2B").replace('=', "%3D").replace('&', "%26");
	let (name, _) = (url::form_urlencoded::parse(name.as_bytes()).next()).unwrap_or_default();
	if Kind::of(&name, None).is_some() {
		return name.into_owned();
	}
	let end = content_type.and_then(|content_type| content_type.split(['/', ';', '+']).nth(1));
	match end {
		Some("jpeg") => format!("{name}.jpg"),
		Some(end) => format!("{name}.{end}"),
		None => name.into_owned(),
	}
}

/// The pictures and videos in a message, for going from one to the next.
pub fn pictures(message: &Message) -> impl Iterator<Item = Source> {
	let forwarded = message.message_snapshots.iter();
	let attachments = message
		.attachments
		.iter()
		.chain(forwarded.clone().flat_map(|s| &s.attachments));
	let files = attachments
		.filter(|file| file.nsfw != Some(true) && file.width.is_some())
		.map(|file| source(message, file));
	let embeds = message.embeds.iter().chain(forwarded.flat_map(|s| &s.embeds));
	let links = embeds.filter_map(|embed| embed_source(message, embed));
	(files.filter(|source| matches!(source.kind, Some(Kind::Image | Kind::Media)))).chain(links)
}

/// Show it if that's possible, and download it otherwise.
fn open_file(source: Source) -> Action {
	match source.kind {
		Some(_) => Action::Look(source),
		None => Action::Tell(Box::new(download(&source))),
	}
}

/// A file that isn't a picture. A click on it opens it.
fn attachment_chip(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	source: Source,
	attachment: &Attachment,
) -> WidgetReaction {
	let theme = view.theme;
	let colors = ButtonColors {
		regular: (theme.background_secondary, theme.background_modifier_accent),
		hovered: (theme.background_tertiary, theme.text_tertiary),
		pressed: (theme.background_tertiary, theme.brand_primary),
	};
	let chip = (ui.btn_box(key, colors))
		.size_wh(HUG_ROUND, fixed(44.0))
		.pad_trbl(0.0, SPACING_1_5, 0.0, SPACING_3)
		.flex_row(SPACING_3)
		.border_width(Vec4::ONE)
		.border_radius(Vec4::splat(RADIUS_MD))
		.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
		.clip_content()
		.build();
	let icon = file_icon(&attachment.filename, attachment.content_type.as_deref());
	let icon = phosphor_icon(ui, wk!([key]), icon, 22.0, theme.text_secondary)
		.center()
		.build();
	ui.add_child(chip, icon);
	let labels = ui
		.build_widget(wk!([key]))
		.size_hug_round()
		.flex_col(0.0)
		.center()
		.build();
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_link);
	let name = shorten(&attachment.filename);
	let name = ui.label(wk!([key]), &name, &tp).not_selectable().build();
	ui.add_child(labels, name);
	let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
	let size = ui
		.label(wk!([key]), &text::file_size(attachment.size), &tp)
		.not_selectable()
		.build();
	ui.add_child(labels, size);
	ui.add_child(chip, labels);
	let save = (ButtonBuilder::new())
		.style(ButtonStyle::GhostMuted)
		.size(ButtonSize::Small)
		.icon_start(Some(PhosphorIcon::DownloadSimple))
		.anchorigin(uing::Anchor::CENTER)
		.build(ui, theme, wk!([key]));
	ui.add_child(chip, save);
	if save.l_clicked() {
		view.act(Action::Tell(Box::new(download(&source))));
	} else if chip.l_clicked() {
		view.act(open_file(source));
	}
	chip
}

/// A clickable picture. Its space is reserved while it loads, so that nothing jumps around.
fn picture(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	proxy_url: &str,
	(width, height): (f64, f64),
) -> Option<WidgetReaction> {
	let max_width = MAX_IMAGE_SIZE.0.min(max_width(view).into());
	let (width, height) = fit(width, height, max_width, MAX_IMAGE_SIZE.1)?;
	let scale = ui.scale_factor().clamp(1.0, 2.0);
	let url = thumbnail_url(proxy_url, (width * scale).round(), (height * scale).round());

	let picture = (ui.build_widget(key))
		.size_fixed(width, height)
		.border_radius(Vec4::splat(RADIUS_MD))
		.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
		.clickable();
	Some(match view.images.get(&url) {
		Some(image) => picture.image(image).build(),
		None => picture.color(view.theme.background_tertiary).build(),
	})
}

/// Says that a picture is the beginning of a video.
fn play_mark(ui: &mut UiContext, key: WidgetKey, picture: &WidgetReaction, seconds: Option<f64>, view: &View) {
	const SIZE: f32 = 48.0;
	let circle = (ui.build_widget(key))
		.size_fixed(SIZE, SIZE)
		.color(0x000000a0)
		.border_radius(Vec4::splat(SIZE / 2.0))
		.center()
		.build();
	let icon = phosphor_icon(ui, wk!([key]), PhosphorIcon::Play, 22.0, WHITE)
		.center()
		.build();
	ui.add_child(circle, icon);
	ui.add_child(picture.id(), circle);
	let Some(length) = seconds.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok()) else {
		return;
	};
	let chip = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.pad_hv(SPACING_1_5, 1.0)
		.color(0x000000a0)
		.border_radius(Vec4::splat(RADIUS_SM))
		.anchorigin(uing::Anchor::BOTTOM_LEFT)
		.pos(vec2(SPACING_2, -SPACING_2))
		.build();
	let tp = view.theme.tp_regular(FONT_SIZE_XS).color(WHITE);
	let text = ui.label(wk!([key]), &clock(length), &tp).not_selectable().build();
	ui.add_child(chip, text);
	ui.add_child(picture.id(), chip);
}

/// A message can have several pictures, so its menu has to know which one it's for.
fn point_at(view: &View, picture: &WidgetReaction, source: &Source) {
	if picture.r_clicked() && source.kind == Some(Kind::Image) {
		view.act(Action::PointAt(source.clone()));
	}
}

/// Shown while the mouse is on a picture. Returns whether it was clicked, because the picture is, too, then.
fn save_button(view: &View, ui: &mut UiContext, key: WidgetKey, picture: &WidgetReaction, source: &Source) -> bool {
	const SIZE: f32 = 32.0;
	if !picture.hovered() {
		return false;
	}
	let colors = ButtonColors {
		regular: (0x000000a0, TRANSPARENT_BLACK),
		hovered: (0x000000e0, TRANSPARENT_BLACK),
		pressed: (view.theme.brand_primary, TRANSPARENT_BLACK),
	};
	// At the bottom, because the buttons of the message are at the top.
	let button = (ui.btn_box(key, colors))
		.size_fixed(SIZE, SIZE)
		.border_radius(Vec4::splat(RADIUS_MD))
		.anchorigin(uing::Anchor::BOTTOM_RIGHT)
		.pos(Vec2::splat(-SPACING_2))
		.build();
	let icon = phosphor_icon(ui, wk!([key]), PhosphorIcon::DownloadSimple, 18.0, WHITE)
		.center()
		.build();
	ui.add_child(button, icon);
	ui.add_child(picture.id(), button);
	if button.l_clicked() {
		view.act(Action::Tell(Box::new(download(source))));
	}
	button.hovered()
}

/// There's less space next to a call.
fn max_width(view: &View) -> f32 {
	const REGULAR: f32 = 440.0;
	match view.chat.channel.and_then(|id| view.store.channel(id)) {
		Some(channel) if channel.is_voice() => super::voice::CHAT_WIDTH - TEXT_INDENT - 2.0 * SPACING_4,
		_ => REGULAR,
	}
}

fn embeds(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, message: &Message, embeds: &[Embed]) {
	let theme = view.theme;
	for (i, embed) in embeds.iter().enumerate() {
		let key = wk!([key], i);
		// A link to a video has nothing else, but the server can make a picture of its beginning.
		let media = (embed.image.as_ref())
			.or(embed.thumbnail.as_ref())
			.or(embed.video.as_ref());
		let media = media.and_then(|m| Some((m.proxy_url.as_ref()?, m.width?, m.height?)));

		let provider = embed.provider.as_ref().or(embed.author.as_ref());
		let provider = provider.map(|p| p.name.as_str()).filter(|name| !name.is_empty());
		let title = embed.title.as_deref().filter(|title| !title.is_empty());
		let description = embed.description.as_deref().filter(|text| !text.is_empty());
		let is_only_picture = provider.is_none() && title.is_none() && description.is_none() && embed.fields.is_empty();
		if is_only_picture && media.is_none() {
			continue;
		}

		let accent = embed
			.color
			.map_or(theme.background_modifier_accent, |rgb| (rgb << 8) | 0xff);
		let card = ui.build_widget(key).flex_col(SPACING_1_5);
		let card = match is_only_picture {
			true => card.size_hug_round(),
			false => (card.size_wh(fixed(max_width(view)), HUG_ROUND))
				.pad_hv(SPACING_4, SPACING_3)
				.color(theme.background_secondary)
				.border(accent, Vec4::new(0.0, 0.0, 0.0, 4.0), Vec4::splat(RADIUS_SM))
				.clip_content(),
		};
		let card = card.build();
		let card_id = card.id();

		if let Some(provider) = provider {
			note(view, ui, wk!([key]), card_id, provider);
		}
		match (title, &embed.url) {
			(Some(title), Some(url)) => link(view, ui, wk!([key]), card_id, title, url),
			(Some(title), None) => {
				let tp = theme
					.tp_regular(FONT_SIZE_MD)
					.font_weight(FontWeight::SEMI_BOLD)
					.multiline();
				let title = ui.label(wk!([key]), title, &tp).size_wh(FILL, HUG_ROUND).build();
				ui.add_child(card, title);
			}
			_ => {}
		}
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_chat).multiline();
		if let Some(description) = description {
			let description = replace_names(view, description);
			let description = ui.label(wk!([key]), &description, &tp).size_wh(FILL, HUG_ROUND).build();
			ui.add_child(card, description);
		}
		for (i, field) in embed.fields.iter().enumerate() {
			let tp_name = theme
				.tp_regular(FONT_SIZE_SM)
				.font_weight(FontWeight::SEMI_BOLD)
				.multiline();
			let name = ui
				.label(wk!([key], i), &field.name, &tp_name)
				.size_wh(FILL, HUG_ROUND)
				.build();
			ui.add_child(card, name);
			let value = replace_names(view, &field.value);
			let value = ui.label(wk!([key], i), &value, &tp).size_wh(FILL, HUG_ROUND).build();
			ui.add_child(card, value);
		}
		if let Some((proxy_url, width, height)) = media
			&& let Some(picture) = picture(view, ui, wk!([key]), proxy_url, (width, height))
		{
			if let Some(video) = &embed.video {
				play_mark(ui, wk!([key]), &picture, video.duration, view);
			}
			let source = embed_source(message, embed);
			if let Some(source) = &source {
				point_at(view, &picture, source);
			}
			let is_saving = (source.as_ref()).is_some_and(|source| save_button(view, ui, wk!([key]), &picture, source));
			if picture.l_clicked() && !is_saving {
				match (source, &embed.url) {
					(Some(source), _) => view.act(open_file(source)),
					(None, Some(url)) => view.act(Action::OpenUrl(url.clone())),
					(None, None) => {}
				}
			}
			ui.add_child(card, picture);
		}
		ui.add_child(parent, card);
	}
}

pub fn replace_names(view: &View, text: &str) -> String {
	text::replace_tags(text, &view.names())
}

fn emoji_text(emoji: &Emoji) -> String {
	match emoji.id {
		Some(_) => format!(":{}:", emoji.name),
		None => emoji.name.clone(),
	}
}

fn reactions(view: &View, ui: &mut UiContext, key: WidgetKey, message: &Message) -> WidgetReaction {
	let theme = view.theme;
	let row = ui
		.build_widget(key)
		.size_wh(FILL, HUG_ROUND)
		.flex_row_wrap(SPACING_1)
		.build();
	for (i, reaction) in message.reactions.iter().enumerate() {
		let key = wk!([key], i);
		let (fill, border) = match reaction.me {
			true => (theme.markup_mention_fill, theme.brand_primary),
			false => (theme.background_tertiary, TRANSPARENT_BLACK),
		};
		let colors = ButtonColors {
			regular: (fill, border),
			hovered: (fill, theme.text_tertiary),
			pressed: (fill, theme.brand_primary),
		};
		let button = (ui.btn_box(key, colors))
			.size_wh(HUG_ROUND, fixed(26.0))
			.pad_hv(SPACING_2, 0.0)
			.border_width(Vec4::ONE)
			.border_radius(Vec4::splat(RADIUS_LG))
			.build();
		let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM);
		let text = format!("{} {}", emoji_text(&reaction.emoji), reaction.count);
		let text = ui.label(wk!([key]), &text, &tp).not_selectable().center().build();
		ui.add_child(button, text);
		if button.l_clicked() {
			view.act(Action::React(message.id, reaction.emoji.clone()));
		}
		ui.add_child(row, button);
	}
	row
}

/// What can be done with a message, shown while the mouse is on it.
fn toolbar(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	message: &Message,
	is_mine: bool,
	has_no_thread: bool,
) -> WidgetReaction {
	let theme = view.theme;
	let holder = ui
		.build_widget(key)
		// Short messages are lower than the tools, and shouldn't grow when the mouse gets there.
		.size_wh(HUG_ROUND, fixed(0.0))
		.pad_hv(SPACING_4, 0.0)
		.top_right()
		.build();
	let bar = (ui.build_widget(wk!([key])))
		.size_wh(HUG_ROUND, fixed(24.0))
		.flex_row(0.0)
		.color(theme.background_secondary)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_MD))
		.build();

	let tool = |ui: &mut UiContext, key: WidgetKey, icon: Option<PhosphorIcon>, label: Option<&str>, action| {
		let colors = ButtonColors {
			regular: (TRANSPARENT_BLACK, TRANSPARENT_BLACK),
			hovered: (theme.background_modifier_accent, TRANSPARENT_BLACK),
			pressed: (theme.background_modifier_accent, TRANSPARENT_BLACK),
		};
		let button = (ui.btn_box(key, colors))
			.size_wh(HUG_ROUND, FILL)
			.pad_hv(SPACING_2, 0.0)
			.border_radius(Vec4::splat(RADIUS_MD))
			.build();
		if let Some(icon) = icon {
			let icon = phosphor_icon(ui, wk!([key]), icon, 14.0, theme.text_secondary)
				.center()
				.build();
			ui.add_child(button, icon);
		}
		if let Some(label) = label {
			let tp = theme.tp_regular(FONT_SIZE_SM);
			let text = ui.label(wk!([key]), label, &tp).not_selectable().center().build();
			ui.add_child(button, text);
		}
		if button.l_clicked() {
			view.act(action);
		}
		ui.add_child(bar, button);
	};

	let id = message.id;
	for (i, emoji) in QUICK_REACTIONS.into_iter().enumerate() {
		let name = emoji.to_owned();
		tool(
			ui,
			wk!([key], i),
			None,
			Some(emoji),
			Action::React(id, Emoji { id: None, name }),
		);
	}
	tool(
		ui,
		wk!([key]),
		Some(PhosphorIcon::ArrowBendUpLeft),
		None,
		Action::Reply(id),
	);
	let can_have_threads = (view.store.channel(message.channel_id)).is_some_and(Channel::can_have_threads);
	if can_have_threads && has_no_thread {
		let action = Action::NewThread(message.channel_id, Some(id));
		tool(ui, wk!([key]), Some(PhosphorIcon::Chats), None, action);
	}
	if is_mine {
		tool(ui, wk!([key]), Some(PhosphorIcon::PencilSimple), None, Action::Edit(id));
		match view.chat.confirm_delete == Some(id) {
			true => tool(
				ui,
				wk!([key]),
				None,
				Some(&t!("chat.delete_confirm")),
				Action::Delete(id),
			),
			false => tool(ui, wk!([key]), Some(PhosphorIcon::Trash), None, Action::AskToDelete(id)),
		}
	}

	ui.add_child(holder, bar);
	holder
}

/// A message of ours that isn't confirmed yet.
fn pending_row(view: &View, ui: &mut UiContext, list_key: WidgetKey, pending: &Pending) -> WidgetReaction {
	let theme = view.theme;
	let key = wk!([list_key], [&pending.nonce]);
	let row = (ui.build_widget(key))
		.size_wh(FILL, HUG_ROUND)
		.pad_trbl(SPACING_1, SPACING_4, SPACING_1, TEXT_INDENT)
		.flex_col(SPACING_1)
		.build();

	let tp = theme.tp_regular(FONT_SIZE_MD).color(theme.text_tertiary).multiline();
	if !pending.content.is_empty() {
		let text = ui
			.label(wk!([key]), &pending.content, &tp)
			.size_wh(FILL, HUG_ROUND)
			.build();
		ui.add_child(row, text);
	}
	for (i, file) in pending.files.iter().enumerate() {
		let label = format!("{} ({})", file.name, text::file_size(file.size));
		let label = ui.label(wk!([key], i), &label, &tp).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(row, label);
	}

	let Some(error) = &pending.error else {
		let status = match pending.progress {
			(sent, total) if total > 0 && sent < total => {
				t!("chat.uploading", percent => sent * 100 / total, total => text::file_size(total))
			}
			_ => t!("chat.sending"),
		};
		note(view, ui, wk!([key]), row.id(), &status);
		return row;
	};
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.accent_danger).multiline();
	let error = t!("chat.not_sent", error => error);
	let error = ui.label(wk!([key]), &error, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(row, error);

	let buttons = ui.build_widget(wk!([key])).size_hug_round().flex_row(SPACING_2).build();
	{
		let retry = ButtonBuilder::new()
			.size(ButtonSize::Small)
			.label(Some(&t!("chat.retry")))
			.build(ui, theme, wk!([key]));
		if retry.l_clicked() {
			view.act(Action::RetrySending(pending.nonce.clone()));
		}
		ui.add_child(buttons, retry);

		let discard = ButtonBuilder::new()
			.size(ButtonSize::Small)
			.style(ButtonStyle::Secondary)
			.label(Some(&t!("chat.discard")))
			.build(ui, theme, wk!([key]));
		if discard.l_clicked() {
			view.act(Action::DiscardUnsent(pending.nonce.clone()));
		}
		ui.add_child(buttons, discard);
	}
	ui.add_child(row, buttons);
	row
}

/// What happened, for messages that nobody wrote.
pub fn system_text(message: &Message, name: &str) -> String {
	let what = match message.kind {
		1 => t!("chat.system.recipient_add"),
		2 => t!("chat.system.recipient_remove"),
		3 => t!("chat.system.call"),
		4 => t!("chat.system.channel_name_change"),
		5 => t!("chat.system.channel_icon_change"),
		6 => t!("chat.system.channel_pinned_message"),
		7 => t!("chat.system.user_join"),
		12 => t!("chat.system.channel_follow_add"),
		message_type::THREAD_CREATED if !message.content.is_empty() => {
			t!("chat.system.thread_named", name => message.content)
		}
		message_type::THREAD_CREATED => t!("chat.system.thread_created"),
		message_type::THREAD_STARTER => return t!("chat.system.thread_starter_gone").into_owned(),
		27..=31 => t!("chat.system.stage"),
		46 => return format!("{name}{}", t!("chat.system.poll_result")),
		_ => t!("chat.system.unknown"),
	};
	format!("{name} {what}")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_of_links() {
		let name = |address, content_type| file_name(address, content_type);
		assert_eq!(name("https://a.example/b/My%20cat+1.jpg?size=2", None), "My cat+1.jpg");
		assert_eq!(name("https://a.example/b/42", Some("image/jpeg")), "42.jpg");
		assert_eq!(name("https://a.example/b/42", Some("image/svg+xml")), "42.svg");
		assert_eq!(name("https://a.example/", Some("video/mp4")), "file.mp4");
	}
}
