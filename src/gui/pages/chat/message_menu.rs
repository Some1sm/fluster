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

//! What shows up after a right click on a message.

use rust_i18n::t;
use uing::{
	UiContext, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::Vec4,
	prelude::{FILL, HUG_ROUND},
	wk,
};
use winit::window::CursorIcon;

use super::{
	Action,
	files::save_label,
	menu::{Card, Page, Serious},
	messages::{pictures, replace_names, source},
	viewer::{copy_picture, download},
};
use crate::{
	gui::{
		components::{
			icon::{PhosphorIcon, phosphor_icon},
			label::Label,
		},
		text::{self, Block},
		theme::*,
	},
	net::{
		types::{Channel, Emoji, Message, permission},
		viewer::Kind,
	},
};

const PER_ROW: usize = 6;
/// The first ones are always there. The last place of their row leads to the others.
const EMOJIS: [&str; 41] = [
	"👍", "❤️", "😂", "🎉", "👀", "👎", "😮", "😢", "😡", "😭", "😅", "🙂", "😉", "😍", "😎", "🤔", "🙄", "😴", "🤯",
	"😱", "🥳", "🤡", "💀", "👋", "👏", "🙏", "💪", "👌", "🤝", "🤷", "🔥", "✨", "⭐", "💯", "✅", "❌", "❓", "🚀",
	"☕", "🍕", "🎮",
];

/// `selected` is the text that was selected when the menu opened.
pub fn menu(card: &Card, ui: &mut UiContext, channel: &Channel, message: &Message, selected: &str) {
	match card.menu.page {
		Page::Emojis => {
			card.title(ui, &t!("message.react"), Page::First);
			for (i, emojis) in EMOJIS.chunks(PER_ROW).enumerate() {
				emoji_row(card, ui, wk!(i), message, emojis, false);
			}
		}
		_ => first(card, ui, channel, message, selected),
	}
}

fn first(card: &Card, ui: &mut UiContext, channel: &Channel, message: &Message, selected: &str) {
	let view = card.view;
	let store = view.store;
	let id = message.id;
	let is_mine = message.author.id == store.me.id;
	// There are no permissions outside of communities.
	let may = |what: u64| channel.guild_id.is_none() || store.is_allowed(channel, what);

	emoji_row(card, ui, wk!(), message, &EMOJIS[..PER_ROW - 1], true);
	card.line(ui, wk!());

	if !selected.is_empty() && card.item(ui, wk!(), PhosphorIcon::Copy, &t!("message.copy_selected")) {
		card.finish(Action::Copy(selected.to_owned()));
	}
	let mut images = pictures(message).filter(|source| source.kind == Some(Kind::Image));
	let picture = match (&view.chat.menu_picture, images.next(), images.next()) {
		(Some(clicked), ..) => Some(clicked.clone()),
		(None, Some(only), None) => Some(only),
		_ => None,
	};
	if let Some(picture) = picture
		&& card.item(ui, wk!(), PhosphorIcon::Image, &t!("message.copy_picture"))
	{
		card.finish(Action::Tell(Box::new(copy_picture(&picture))));
	}
	let snapshot = message.message_snapshots.first();
	let content = match snapshot {
		Some(snapshot) if message.content.is_empty() => &snapshot.content,
		_ => &message.content,
	};
	if !content.is_empty() {
		if card.item(ui, wk!(), PhosphorIcon::Copy, &t!("message.copy")) {
			card.finish(Action::Copy(replace_names(view, content)));
		}
		let mut code = Vec::new();
		let mut links = Vec::new();
		for block in text::blocks(content, &view.names(), true) {
			match block {
				Block::Code(_, text) | Block::Diagram(_, text) => code.push(text),
				Block::Link(url) => links.push(url),
				_ => {}
			}
		}
		if !code.is_empty() && card.item(ui, wk!(), PhosphorIcon::Code, &t!("message.copy_code")) {
			card.finish(Action::Copy(code.join("\n\n")));
		}
		// With several, nobody would know which one it is.
		if let [link] = &links[..]
			&& card.item(ui, wk!(), PhosphorIcon::Link, &t!("message.copy_url"))
		{
			card.finish(Action::Copy(link.clone()));
		}
	}

	if card.item(ui, wk!(), PhosphorIcon::ArrowBendUpLeft, &t!("message.reply")) {
		card.finish(Action::Reply(id));
	}
	if channel.can_have_threads()
		&& store.thread_at(message).is_none()
		&& card.item(ui, wk!(), PhosphorIcon::Chats, &t!("message.thread"))
	{
		card.finish(Action::NewThread(channel.id, Some(id)));
	}
	if store.has_message_before(channel.id, id)
		&& card.item(ui, wk!(), PhosphorIcon::ChatCircle, &t!("message.mark_unread"))
	{
		card.finish(Action::MarkUnread(id));
	}
	if may(permission::PIN_MESSAGES) {
		let label = match message.pinned {
			true => t!("message.unpin"),
			false => t!("message.pin"),
		};
		if card.item(ui, wk!(), PhosphorIcon::PushPin, &label) {
			card.finish(Action::Pin(id, !message.pinned));
		}
	}
	if card.item(ui, wk!(), PhosphorIcon::Link, &t!("message.copy_link")) {
		let place = channel.guild_id.map_or("@me".to_owned(), |id| id.to_string());
		card.finish(Action::Copy(format!(
			"{}/channels/{place}/{}/{id}",
			view.chat.webapp, channel.id
		)));
	}

	let is_saved = view.chat.is_saved(id);
	if card.item(ui, wk!(), PhosphorIcon::BookmarkSimple, &save_label(is_saved)) {
		card.finish(Action::Save(channel.id, id, !is_saved));
	}
	let forwarded = snapshot.map_or(&[][..], |snapshot| &snapshot.attachments);
	let files: Vec<_> = message.attachments.iter().chain(forwarded).collect();
	if !files.is_empty() {
		let label = match files.len() {
			1 => t!("files.download"),
			count => t!("message.download_all", count => count),
		};
		if card.item(ui, wk!(), PhosphorIcon::DownloadSimple, &label) {
			for file in files {
				view.act(Action::Tell(Box::new(download(&source(message, file)))));
			}
			view.act(Action::CloseMenu);
		}
	}

	let may_delete = is_mine || store.is_allowed(channel, permission::MANAGE_MESSAGES);
	if may_delete {
		card.line(ui, wk!());
	}
	if is_mine && card.item(ui, wk!(), PhosphorIcon::PencilSimple, &t!("message.edit")) {
		card.finish(Action::Edit(id));
	}
	if may_delete
		&& card.serious(
			ui,
			wk!(),
			PhosphorIcon::Trash,
			&t!("message.delete"),
			Serious::DeleteMessage,
		) {
		card.finish(Action::Delete(id));
	}
}

/// Emojis to react with. The ones that we reacted with already have a background, and a click takes them back.
fn emoji_row(card: &Card, ui: &mut UiContext, key: WidgetKey, message: &Message, emojis: &[&str], has_more: bool) {
	let theme = card.view.theme;
	let row = (ui.build_widget(key))
		.size_wh(FILL, HUG_ROUND)
		.flex_row(SPACING_1)
		.build();
	let button = |ui: &mut UiContext, key: WidgetKey, is_on: bool| -> WidgetReaction {
		let fill = if is_on {
			theme.markup_mention_fill
		} else {
			TRANSPARENT_BLACK
		};
		let colors = ButtonColors {
			regular: (fill, TRANSPARENT_BLACK),
			hovered: (theme.background_modifier_hover, TRANSPARENT_BLACK),
			pressed: (theme.background_modifier_selected, TRANSPARENT_BLACK),
		};
		(ui.btn_box(key, colors))
			.size_fixed(36.0, 34.0)
			.border_radius(Vec4::splat(RADIUS_MD))
			.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
			.build()
	};
	for (i, emoji) in emojis.iter().enumerate() {
		let key = wk!([key], i);
		let is_on = (message.reactions.iter()).any(|r| r.me && r.emoji.id.is_none() && r.emoji.name == *emoji);
		let place = button(ui, key, is_on);
		let tp = theme.tp_regular(20.0);
		let text = ui.label(wk!([key]), emoji, &tp).not_selectable().center().build();
		ui.add_child(place, text);
		if place.l_clicked() {
			let name = (*emoji).to_owned();
			card.finish(Action::React(message.id, Emoji { id: None, name }));
		}
		ui.add_child(row, place);
	}
	if has_more {
		let place = button(ui, wk!([key]), false);
		let icon = phosphor_icon(ui, wk!([key]), PhosphorIcon::Plus, 16.0, theme.text_secondary)
			.center()
			.build();
		ui.add_child(place, icon);
		if place.l_clicked() {
			card.open(Page::Emojis);
		}
		ui.add_child(row, place);
	}
	card.add(ui, row);
}
