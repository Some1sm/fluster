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
//! What is new, what was put aside for later, and where someone mentioned us.

use std::collections::HashSet;

use jiff::Zoned;
use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetId, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::{Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{Action, ChatState, View, details::channel_icon, has_hash, sidebar};
use crate::{
	files::read_place,
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon},
			label::Label,
		},
		text,
		theme::*,
	},
	net::{
		Command, NetHandle,
		types::{Channel, Id, Message, Saved},
	},
};

const WIDTH: f32 = 440.0;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Tab {
	#[default]
	Unread,
	Saved,
	Mentions,
}

/// Something that is loaded when it's needed.
#[derive(Debug, Default)]
enum Load<T> {
	#[default]
	Wanted,
	Loading,
	Ready(T),
	Failed(String),
}

#[derive(Debug, Default)]
pub struct Inbox {
	pub is_open: bool,
	tab: Tab,
	saved: Load<Vec<Saved>>,
	/// Their numbers, for the menu of a message.
	saved_ids: HashSet<Id>,
	mentions: Load<Vec<Message>>,
}

#[derive(Debug)]
pub enum InboxAction {
	Toggle,
	Show(Tab),
	Reload,
	MarkAllRead,
}

impl ChatState {
	pub fn is_saved(&self, message: Id) -> bool {
		self.inbox.saved_ids.contains(&message)
	}

	/// Which messages are saved has to be known early, because their menus say it.
	pub(super) fn load_inbox(&mut self, net: &NetHandle) {
		let inbox = &mut self.inbox;
		if matches!(inbox.saved, Load::Wanted) {
			inbox.saved = Load::Loading;
			net.send(Command::LoadSaved);
		}
		if inbox.is_open && inbox.tab == Tab::Mentions && matches!(inbox.mentions, Load::Wanted) {
			inbox.mentions = Load::Loading;
			net.send(Command::LoadMentions);
		}
	}

	pub fn on_saved(&mut self, result: Result<Vec<Saved>, String>) {
		self.inbox.saved = match result {
			Ok(saved) => {
				self.inbox.saved_ids = saved.iter().map(|saved| saved.message_id).collect();
				Load::Ready(saved)
			}
			Err(e) => Load::Failed(e),
		};
	}

	pub fn on_saved_one(&mut self, message: Id, is_saved: bool, net: &NetHandle) {
		if is_saved {
			self.inbox.saved_ids.insert(message);
			// The answer didn't have the message in it.
			self.inbox.saved = Load::Wanted;
			self.show_toast(t!("inbox.was_saved").into_owned(), net);
		} else {
			self.inbox.saved_ids.remove(&message);
			if let Load::Ready(saved) = &mut self.inbox.saved {
				saved.retain(|saved| saved.message_id != message);
			}
		}
	}

	pub fn on_mentions(&mut self, result: Result<Vec<Message>, String>) {
		self.inbox.mentions = result.map_or_else(Load::Failed, Load::Ready);
	}

	/// Returns whether everything is meant to be read.
	pub(super) fn act_on_inbox(&mut self, action: InboxAction) -> bool {
		let inbox = &mut self.inbox;
		match action {
			InboxAction::Toggle => {
				inbox.is_open = !inbox.is_open;
				inbox.mentions = Load::Wanted;
			}
			InboxAction::Show(tab) => inbox.tab = tab,
			InboxAction::Reload => {
				inbox.mentions = Load::Wanted;
				inbox.saved = Load::Wanted;
			}
			InboxAction::MarkAllRead => return true,
		}
		false
	}

	pub(super) fn forget_inbox(&mut self) {
		self.inbox.saved = Load::Wanted;
		self.inbox.mentions = Load::Wanted;
	}
}

/// Next to the communities, in front of the channels. A click somewhere else closes it.
pub fn overlay(view: &View, ui: &mut UiContext) -> WidgetReaction {
	let theme = view.theme;
	let inbox = &view.chat.inbox;
	let act = |action: InboxAction| view.act(Action::Inbox(action));
	let cover = ui.build_widget(wk!()).size_fill().clickable().build();
	let height = (ui.viewport_size().y - 2.0 * SPACING_10).clamp(240.0, 640.0);
	let card = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), fixed(height))
		.flex_col(0.0)
		.color(theme.background_secondary)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
		.pos(vec2(LAYOUT_GUILD_LIST_WIDTH, SPACING_3))
		.clip_content()
		.clickable()
		.build();
	if cover.l_clicked() && !card.l_clicked() {
		act(InboxAction::Toggle);
	}

	let head = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(LAYOUT_HEADER_HEIGHT))
		.pad_hv(SPACING_4, 0.0)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 1.0, 0.0),
			Vec4::ZERO,
		)
		.build();
	let title = match inbox.tab {
		Tab::Unread => t!("inbox.unread"),
		Tab::Saved => t!("inbox.saved"),
		Tab::Mentions => t!("inbox.mentions"),
	};
	let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
	let title = ui.label(wk!(), &title, &tp).center_left().build();
	ui.add_child(head, title);
	let unread: Vec<&Channel> = (sidebar::all_channels(view.store).into_iter())
		.filter(|channel| channel.has_messages() && view.store.is_unread(channel))
		.collect();
	let tools = ui
		.build_widget(wk!())
		.size_hug_round()
		.flex_row(SPACING_1)
		.center_right()
		.build();
	if inbox.tab == Tab::Unread && !unread.is_empty() {
		let all = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::Check))
			.label(Some(&t!("inbox.read_all")))
			.build(ui, theme, wk!());
		if all.l_clicked() {
			act(InboxAction::MarkAllRead);
		}
		ui.add_child(tools, all);
	}
	ui.add_child(head, tools);
	ui.add_child(card, head);

	let row = ui.build_widget(wk!()).size_fill().flex_row(0.0).build();
	let tabs = (ui.build_widget(wk!()))
		.size_wh(fixed(52.0), FILL)
		.flex_col(SPACING_1)
		.pad_all(SPACING_2)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 1.0, 0.0, 0.0),
			Vec4::ZERO,
		)
		.build();
	let all = [
		(Tab::Unread, PhosphorIcon::Bell),
		(Tab::Saved, PhosphorIcon::BookmarkSimple),
		(Tab::Mentions, PhosphorIcon::At),
	];
	for (i, (tab, icon)) in all.into_iter().enumerate() {
		let button = (ButtonBuilder::new())
			.style(match inbox.tab == tab {
				true => ButtonStyle::Secondary,
				false => ButtonStyle::GhostMuted,
			})
			.icon_start(Some(icon))
			.width(fixed(36.0))
			.build(ui, theme, wk!(i));
		if button.l_clicked() {
			act(InboxAction::Show(tab));
		}
		ui.add_child(tabs, button);
	}
	ui.add_child(row, tabs);

	// Each one has its own place, so that it starts at its top.
	let list = (ui.build_widget(wk!(inbox.tab as usize)))
		.size_fill()
		.flex_col(SPACING_2)
		.pad_all(SPACING_3)
		.clip_content()
		.scrollable()
		.build();
	match inbox.tab {
		Tab::Unread if unread.is_empty() => {
			let (icon, title) = (PhosphorIcon::Tray, t!("inbox.no_unread"));
			empty(view, ui, list.id(), icon, &title, &t!("inbox.no_unread_about"));
		}
		Tab::Unread => {
			for channel in unread {
				let row = unread_row(view, ui, channel);
				ui.add_child(list, row);
			}
		}
		Tab::Saved => match &inbox.saved {
			Load::Ready(saved) if saved.is_empty() => {
				let (icon, title) = (PhosphorIcon::BookmarkSimple, t!("inbox.no_saved"));
				empty(view, ui, list.id(), icon, &title, &t!("inbox.no_saved_about"));
			}
			Load::Ready(saved) => {
				for saved in saved {
					let row = saved_row(view, ui, saved);
					ui.add_child(list, row);
				}
			}
			other => state(view, ui, list.id(), other),
		},
		Tab::Mentions => match &inbox.mentions {
			Load::Ready(mentions) if mentions.is_empty() => {
				let (icon, title) = (PhosphorIcon::At, t!("inbox.no_mentions"));
				empty(view, ui, list.id(), icon, &title, &t!("inbox.no_mentions_about"));
			}
			Load::Ready(mentions) => {
				for message in mentions {
					let row = message_row(view, ui, wk!(message.id.0), message, message.channel_id);
					if row.l_clicked() {
						open(view, message.channel_id, message.id);
					}
					ui.add_child(list, row);
				}
			}
			other => state(view, ui, list.id(), other),
		},
	}
	ui.add_child(row, list);
	ui.add_child(card, row);
	ui.add_child(cover, card);
	cover
}

fn open(view: &View, channel: Id, message: Id) {
	view.act(Action::Inbox(InboxAction::Toggle));
	match view.store.channel(channel) {
		Some(_) => view.act(Action::OpenMessage(channel, message)),
		None => view.act(Action::Toast(t!("inbox.no_channel").into_owned())),
	}
}

/// It isn't there yet, or it never will be.
fn state<T>(view: &View, ui: &mut UiContext, list: WidgetId, load: &Load<T>) {
	let theme = view.theme;
	let text = match load {
		Load::Failed(e) => e.as_str().into(),
		_ => t!("chat.loading"),
	};
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary).multiline();
	let text = ui.label(wk!(), &text, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(list, text);
	if matches!(load, Load::Failed(_)) {
		let retry = (ButtonBuilder::new())
			.size(ButtonSize::Small)
			.label(Some(&t!("chat.retry")))
			.build(ui, theme, wk!());
		if retry.l_clicked() {
			view.act(Action::Inbox(InboxAction::Reload));
		}
		ui.add_child(list, retry);
	}
}

fn empty(view: &View, ui: &mut UiContext, list: WidgetId, icon: PhosphorIcon, title: &str, about: &str) {
	let theme = view.theme;
	let holder = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_2)
		.pad_hv(SPACING_4, SPACING_16)
		.build();
	let icon = phosphor_icon(ui, wk!(), icon, 48.0, theme.text_tertiary_muted);
	let icon = icon.anchorigin(Anchor::CENTER).build();
	ui.add_child(holder, icon);
	let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
	let title = ui.label(wk!(), title, &tp).anchorigin(Anchor::CENTER).build();
	ui.add_child(holder, title);
	let tp = (theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary))
		.align(uing::parley::Alignment::Center)
		.multiline();
	let about = ui.label(wk!(), about, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(holder, about);
	ui.add_child(list, holder);
}

fn place_name(view: &View, channel: &Channel) -> String {
	let hash = if has_hash(channel.kind) { "#" } else { "" };
	let name = format!("{hash}{}", view.store.channel_name(channel));
	match channel.guild_id.and_then(|id| view.store.guild(id)) {
		Some(guild) => format!("{name}, {}", guild.name),
		None => name,
	}
}

fn row_box(view: &View, ui: &mut UiContext, key: WidgetKey) -> WidgetReaction {
	let theme = view.theme;
	let colors = ButtonColors {
		regular: (theme.background_tertiary, TRANSPARENT_BLACK),
		hovered: (theme.background_tertiary_hover, TRANSPARENT_BLACK),
		pressed: (theme.surface_interactive_selected_bg, TRANSPARENT_BLACK),
	};
	(ui.btn_box(key, colors))
		.size_wh(FILL, HUG_ROUND)
		.pad_all(SPACING_3)
		.border_radius(Vec4::splat(RADIUS_LG))
		.clip_content()
		.build()
}

fn unread_row(view: &View, ui: &mut UiContext, channel: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let key = wk!(channel.id.0);
	let row = row_box(view, ui, key);
	let left = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_2)
		.center_left()
		.build();
	let icon = match channel.guild_id {
		Some(_) => channel_icon(channel),
		None => PhosphorIcon::User,
	};
	let icon = phosphor_icon(ui, wk!([key]), icon, 16.0, theme.text_tertiary)
		.center()
		.build();
	ui.add_child(left, icon);
	let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM);
	let name = ui
		.label(wk!([key]), &place_name(view, channel), &tp)
		.not_selectable()
		.center()
		.build();
	ui.add_child(left, name);
	ui.add_child(row, left);
	let mentions = view.store.mentions(channel.id);
	let right = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_2)
		.center_right()
		.build();
	if mentions > 0 {
		let badge = sidebar::mention_badge(view, ui, wk!([key]), mentions, false);
		let holder = ui.build_widget(wk!([key])).size_hug_round().center().build();
		ui.add_child(holder, badge);
		ui.add_child(right, holder);
	}
	let read = (ButtonBuilder::new())
		.style(ButtonStyle::GhostMuted)
		.size(ButtonSize::Small)
		.icon_start(Some(PhosphorIcon::Check))
		.build(ui, theme, wk!([key]));
	ui.add_child(right, read);
	ui.add_child(row, right);
	if read.l_clicked() {
		view.act(Action::MarkChannelRead(channel.id));
	} else if row.l_clicked() {
		view.act(Action::Inbox(InboxAction::Toggle));
		view.act(Action::GoTo(channel.id));
	}
	row
}

fn message_row(view: &View, ui: &mut UiContext, key: WidgetKey, message: &Message, channel: Id) -> WidgetReaction {
	let theme = view.theme;
	let row = row_box(view, ui, key);
	let column = (ui.build_widget(wk!([key])))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_1)
		.build();
	let time = text::message_time(&text::local(message.timestamp), &Zoned::now());
	let place = view.store.channel(channel).map(|channel| place_name(view, channel));
	let head = format!("{}  ·  {time}", message.author.display_name());
	let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::SEMI_BOLD);
	let head = ui.label(wk!([key]), &head, &tp).not_selectable().build();
	ui.add_child(column, head);
	if let Some(place) = place {
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let place = ui.label(wk!([key]), &place, &tp).not_selectable().build();
		ui.add_child(column, place);
	}
	let content = match read_place(&message.content) {
		// It's about the file, and not about what the message says.
		Some((folder, name)) if !folder.is_empty() => format!("📁 {name}  (/{folder})"),
		Some((_, name)) => format!("📁 {name}"),
		None => text::describe(message, &view.names()),
	};
	let content: String = content.chars().take(300).collect();
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_chat).multiline();
	let content = (ui.label(wk!([key]), &content, &tp))
		.not_selectable()
		.size_wh(FILL, HUG_ROUND)
		.build();
	ui.add_child(column, content);
	ui.add_child(row, column);
	row
}

fn saved_row(view: &View, ui: &mut UiContext, saved: &Saved) -> WidgetReaction {
	let theme = view.theme;
	let key = wk!(saved.message_id.0);
	let row = match &saved.message {
		Some(message) => message_row(view, ui, key, message, saved.channel_id),
		None => {
			let row = row_box(view, ui, key);
			let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
			let gone = ui
				.label(wk!(saved.message_id.0), &t!("search.message_gone"), &tp)
				.build();
			ui.add_child(row, gone);
			row
		}
	};
	let remove = (ButtonBuilder::new())
		.style(ButtonStyle::GhostMuted)
		.size(ButtonSize::Small)
		.icon_start(Some(PhosphorIcon::X))
		.anchorigin(Anchor::TOP_RIGHT)
		.build(ui, theme, wk!([key]));
	ui.add_child(row, remove);
	if remove.l_clicked() {
		view.act(Action::Save(saved.channel_id, saved.message_id, false));
	} else if row.l_clicked() && saved.message.is_some() {
		open(view, saved.channel_id, saved.message_id);
	}
	row
}
