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
//! The column on the right that finds old messages.

use jiff::Zoned;
use rust_i18n::t;
use uing::{
	UiContext, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::Vec4,
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{Action, View, has_hash};
use crate::gui::components::label::Label;
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::PhosphorIcon,
			input_field::InputFieldBuilder,
		},
		text,
		theme::*,
	},
	net::{
		api::{SEARCH_PAGE_SIZE, SearchQuery, SearchResults},
		types::{Id, Message},
	},
	store::Store,
};

const WIDTH: f32 = 360.0;

#[derive(Debug, Default)]
pub struct Search {
	/// Only look in the open channel, instead of the whole community.
	pub only_channel: bool,
	/// The one that the results belong to, or will belong to.
	pub id: u64,
	pub query: Option<SearchQuery>,
	pub result: Option<Result<SearchResults, String>>,
}

pub fn search_key() -> WidgetKey {
	wk!()
}

/// The words of a search, without the filters that were between them.
#[derive(Debug, Default, PartialEq)]
struct Words {
	text: String,
	authors: Vec<String>,
	has: Vec<String>,
}

/// Understand filters like `from:someone` and `has:image`.
fn parse(input: &str) -> Words {
	let mut words = Words::default();
	let mut text = Vec::new();
	let mut rest = input.trim_start();
	while !rest.is_empty() {
		// Names with spaces can be in quotes.
		let end = match rest
			.find(":\"")
			.filter(|colon| !rest[..*colon].contains(char::is_whitespace))
		{
			Some(colon) => (rest[colon + 2..].find('"')).map_or(rest.len(), |quote| colon + 2 + quote + 1),
			None => rest.find(char::is_whitespace).unwrap_or(rest.len()),
		};
		let (word, after) = rest.split_at(end);
		rest = after.trim_start();

		match word.split_once(':') {
			Some(("from", name)) if !name.is_empty() => {
				words
					.authors
					.push(name.trim_matches('"').trim_start_matches('@').to_owned());
			}
			Some(("has", kind)) if has_kind(kind).is_some() => {
				words.has.extend(has_kind(kind).map(str::to_owned));
			}
			_ => text.push(word),
		}
	}
	words.text = text.join(" ");
	words
}

fn has_kind(word: &str) -> Option<&'static str> {
	Some(match word.to_lowercase().trim_end_matches('s') {
		"image" | "picture" | "photo" => "image",
		"video" => "video",
		"sound" | "audio" => "sound",
		"file" => "file",
		"link" => "link",
		"embed" => "embed",
		"sticker" => "sticker",
		"poll" => "poll",
		_ => return None,
	})
}

/// Turn what was typed into a query. `None` if there's nothing to look for, and an error if it can't work.
pub fn make_query(
	input: &str,
	store: &Store,
	guild: Option<Id>,
	channel: Option<Id>,
) -> Result<Option<SearchQuery>, String> {
	let words = parse(input);
	if words == Words::default() {
		return Ok(None);
	}

	let mut authors = Vec::new();
	for name in &words.authors {
		let found = match name.as_str() {
			"me" => vec![store.me.id],
			_ => store.people_called(guild, name),
		};
		if found.is_empty() {
			return Err(t!("search.unknown_person", name => name).into_owned());
		}
		authors.extend(found);
	}
	Ok(Some(SearchQuery {
		guild,
		channel,
		text: words.text,
		authors,
		has: words.has,
		page: 1,
	}))
}

pub fn panel(view: &View, ui: &mut UiContext, search: &Search) -> WidgetReaction {
	let theme = view.theme;
	let tp_note = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary).multiline();

	let panel = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), FILL)
		.flex_col(SPACING_3)
		.pad_all(SPACING_3)
		.color(theme.background_secondary)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 0.0, 1.0),
			Vec4::ZERO,
		)
		.clip_content()
		.build();

	let top = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_row(SPACING_2)
		.build();
	{
		let input = (InputFieldBuilder::new())
			.icon_start(Some(PhosphorIcon::MagnifyingGlass))
			.placeholder(Some(&t!("search.placeholder")))
			.build(ui, theme, search_key());
		ui.add_child(top, input);
		let close = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.icon_start(Some(PhosphorIcon::X))
			.build(ui, theme, wk!());
		if close.l_clicked() || view.chat.cancel_search {
			view.act(Action::CloseSearch);
		} else if view.chat.submit_search {
			view.act(Action::SubmitSearch);
		}
		ui.add_child(top, close);
	}
	ui.add_child(panel, top);

	// A private conversation isn't part of anything bigger.
	if view.chat.guild.is_some() {
		let scopes = (ui.build_widget(wk!())).size_hug_round().flex_row(SPACING_2).build();
		for (i, (label, only_channel)) in [(t!("search.everywhere"), false), (t!("search.here"), true)]
			.into_iter()
			.enumerate()
		{
			let is_chosen = search.only_channel == only_channel;
			let button = (ButtonBuilder::new())
				.size(ButtonSize::Small)
				.style(if is_chosen {
					ButtonStyle::Primary
				} else {
					ButtonStyle::Secondary
				})
				.label(Some(&label))
				.build(ui, theme, wk!(i));
			if button.l_clicked() && !is_chosen {
				view.act(Action::SearchOnlyHere(only_channel));
			}
			ui.add_child(scopes, button);
		}
		ui.add_child(panel, scopes);
	}

	let note = match (&search.query, &search.result) {
		(_, Some(Err(e))) => Some(e.as_str().into()),
		(None, _) => Some(t!("search.help")),
		(_, None) => Some(t!("search.searching")),
		(_, Some(Ok(results))) if results.indexing => Some(t!("search.indexing")),
		(_, Some(Ok(results))) => Some(match results.total {
			0 => t!("search.nothing"),
			1 => t!("search.one_result"),
			total => t!("search.results", count => total),
		}),
	};
	if let Some(note) = note {
		let note = ui.label(wk!(), &note, &tp_note).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(panel, note);
	}

	if let (Some(query), Some(Ok(results))) = (&search.query, &search.result) {
		// A new key starts at the top again.
		let list = (ui.build_widget(wk!(search.id)))
			.size_fill()
			.flex_col(SPACING_2)
			.clip_content()
			.scrollable()
			.build();
		let now = Zoned::now();
		for message in &results.messages {
			let row = result_row(view, ui, message, query.channel.is_none(), &now);
			ui.add_child(list, row);
		}
		ui.add_child(panel, list);

		let pages = results.total.div_ceil(SEARCH_PAGE_SIZE).max(1);
		if pages > 1 {
			let bar = (ui.build_widget(wk!()))
				.size_hug_round()
				.flex_row(SPACING_3)
				.center()
				.build();
			for (i, (label, page)) in [
				(t!("search.newer"), query.page.saturating_sub(1)),
				(t!("search.older"), query.page + 1),
			]
			.into_iter()
			.enumerate()
			{
				if i == 1 {
					let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
					let place = ui
						.label(wk!(), &format!("{} / {pages}", query.page), &tp)
						.center()
						.build();
					ui.add_child(bar, place);
				}
				let is_there = (1..=pages).contains(&page);
				let button = (ButtonBuilder::new())
					.size(ButtonSize::Small)
					.style(if is_there {
						ButtonStyle::Secondary
					} else {
						ButtonStyle::GhostMuted
					})
					.label(Some(&label))
					.build(ui, theme, wk!(i));
				if button.l_clicked() && is_there {
					view.act(Action::SearchPage(page));
				}
				ui.add_child(bar, button);
			}
			ui.add_child(panel, bar);
		}
	}
	panel
}

fn result_row(view: &View, ui: &mut UiContext, message: &Message, with_channel: bool, now: &Zoned) -> WidgetReaction {
	let theme = view.theme;
	let key = wk!(message.id.0);
	let is_open = (view.store.context.as_ref()).is_some_and(|context| context.target == message.id);
	let fill = match is_open {
		true => theme.surface_interactive_selected_bg,
		false => theme.background_tertiary,
	};
	let colors = ButtonColors {
		regular: (fill, TRANSPARENT_BLACK),
		hovered: (theme.background_tertiary_hover, TRANSPARENT_BLACK),
		pressed: (theme.surface_interactive_selected_bg, TRANSPARENT_BLACK),
	};
	let row = (ui.btn_box(key, colors))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_1)
		.pad_all(SPACING_3)
		.border_radius(Vec4::splat(RADIUS_LG))
		.clip_content()
		.build();
	{
		let guild = view.chat.guild;
		let name = match message.author.bot {
			true => message.author.display_name(),
			false if view.store.users.contains_key(&message.author.id) => {
				view.store.user_name(guild, message.author.id)
			}
			false => message.author.display_name(),
		};
		let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::SEMI_BOLD);
		let name = ui.label(wk!([key]), name, &tp).not_selectable().build();
		ui.add_child(row, name);

		let mut place = text::message_time(&text::local(message.timestamp), now);
		if with_channel && let Some(channel) = view.store.channel(message.channel_id) {
			let hash = if has_hash(channel.kind) { "#" } else { "" };
			place = format!("{hash}{}  ·  {place}", view.store.channel_name(channel));
		}
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let place = ui.label(wk!([key]), &place, &tp).not_selectable().build();
		ui.add_child(row, place);

		let content = text::describe(message, &view.names());
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_chat).multiline();
		let content = (ui.label(wk!([key]), &content, &tp))
			.not_selectable()
			.size_wh(FILL, HUG_ROUND)
			.build();
		ui.add_child(row, content);
	}
	if row.l_clicked() {
		view.act(Action::OpenMessage(message.channel_id, message.id));
	}
	row
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn filters() {
		let words = |text: &str, authors: &[&str], has: &[&str]| Words {
			text: text.into(),
			authors: authors.iter().map(|&s| s.into()).collect(),
			has: has.iter().map(|&s| s.into()).collect(),
		};
		assert_eq!(parse("  hello   there "), words("hello there", &[], &[]));
		assert_eq!(
			parse("cats from:bob has:pictures has:link"),
			words("cats", &["bob"], &["image", "link"])
		);
		assert_eq!(
			parse("from:\"Alice B\" pie from:@bob"),
			words("pie", &["Alice B", "bob"], &[])
		);
		assert_eq!(parse("from:\"Alice"), words("", &["Alice"], &[]));
		// These aren't filters.
		assert_eq!(
			parse("has:nonsense from: https://x.example 12:30"),
			words("has:nonsense from: https://x.example 12:30", &[], &[])
		);
	}
}
