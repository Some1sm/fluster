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
//! Goes to any channel, conversation, community or file after typing a part of its name.

use rust_i18n::t;
use uing::{
	UiContext, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::Vec4,
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{Action, View, details::channel_icon, files, sidebar};
use crate::{
	gui::{
		components::{
			icon::{PhosphorIcon, phosphor_icon},
			input_field::InputFieldBuilder,
			label::Label,
		},
		theme::*,
	},
	net::types::{Id, channel_type},
};

const WIDTH: f32 = 560.0;
const ROW_HEIGHT: f32 = 44.0;
/// More than this is a reason to type more.
const MOST: usize = 9;

#[derive(Debug, Default)]
pub struct Switcher {
	/// The line that Enter opens.
	pub chosen: usize,
	/// What was typed in the last frame. Another text starts at the first line again.
	pub typed: String,
	pub is_new: bool,
	pub submit: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Target {
	Channel(Id),
	Voice(Id),
	Guild(Id),
	/// The channel, and the message with the file.
	File(Id, Id),
}

struct Hit {
	target: Target,
	icon: PhosphorIcon,
	name: String,
	place: String,
	score: i32,
}

pub fn switcher_key() -> WidgetKey {
	wk!()
}

/// How well a name fits to what was typed. Its letters have to be in the name, in the same order.
fn fits(typed: &str, name: &str) -> Option<i32> {
	let name: Vec<char> = name.chars().collect();
	let lower: Vec<char> = name.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
	let typed: Vec<char> = typed.chars().flat_map(char::to_lowercase).collect();
	let mut best = None;
	// The first letter can be in several places, and the first one isn't always the best.
	for start in (0..lower.len()).filter(|at| typed.first() == Some(&lower[*at])) {
		let mut score = 0;
		let mut last = None;
		let mut letters = typed.iter().peekable();
		for at in start..lower.len() {
			let Some(letter) = letters.peek() else { break };
			if lower[at] != **letter {
				continue;
			}
			letters.next();
			let is_word_start =
				at == 0 || !name[at - 1].is_alphanumeric() || (name[at].is_uppercase() && name[at - 1].is_lowercase());
			score += match last {
				_ if is_word_start => 10,
				Some(last) if last + 1 == at => 8,
				_ => 1,
			};
			last = Some(at);
		}
		if letters.peek().is_none() {
			// A short name that fits is more likely than a long one.
			score = score * 10 - lower.len().min(100) as i32 - start.min(20) as i32;
			best = best.max(Some(score));
		}
	}
	best
}

/// Every word has to be somewhere. In the name, it counts for more than in the place.
fn score(typed: &str, name: &str, place: &str) -> Option<i32> {
	(typed.split_whitespace())
		.map(|word| match (fits(word, name), fits(word, place)) {
			(Some(name), _) => Some(name + 100),
			(None, place) => place,
		})
		.sum()
}

fn hits(view: &View, typed: &str) -> Vec<Hit> {
	let store = view.store;
	let mut hits = Vec::new();
	let mut add = |target, icon, name: String, place: String, bonus| {
		if let Some(score) = score(typed, &name, &place) {
			hits.push(Hit {
				target,
				icon,
				name,
				place,
				score: score + bonus,
			});
		}
	};
	let channels = sidebar::all_channels(store);
	for channel in channels
		.into_iter()
		.filter(|channel| channel.kind != channel_type::GUILD_CATEGORY)
	{
		let is_open = view.chat.channel == Some(channel.id);
		let bonus = match () {
			_ if is_open => -200,
			_ if store.mentions(channel.id) > 0 => 40,
			_ if channel.has_messages() && store.is_unread(channel) => 20,
			_ => 0,
		};
		let guild = channel.guild_id.and_then(|id| store.guild(id));
		let mut place = guild.map_or_else(|| t!("chat.home").into_owned(), |guild| guild.name.clone());
		if let Some(parent) = channel.parent_id.and_then(|id| store.channel(id)) {
			place = format!("{place} / {}", store.channel_name(parent));
		}
		let target = match channel.is_voice() {
			true => Target::Voice(channel.id),
			false => Target::Channel(channel.id),
		};
		let icon = match channel.guild_id {
			None => PhosphorIcon::User,
			Some(_) => channel_icon(channel),
		};
		add(target, icon, store.channel_name(channel), place, bonus);
	}
	for guild in &store.guilds {
		let place = t!("switcher.community").into_owned();
		add(
			Target::Guild(guild.id),
			PhosphorIcon::Users,
			guild.name.clone(),
			place,
			0,
		);
	}
	// There can be a lot of them, so they only show up when someone looks for something.
	if !typed.trim().is_empty() {
		for (channel, id, file) in view.chat.library.all_files() {
			let name = store.channel(channel).map(|channel| store.channel_name(channel));
			let place = format!("{}{}", name.unwrap_or_default(), file.path());
			let icon = files::file_icon(&file.name, file.content_type.as_deref());
			add(Target::File(channel, id), icon, file.name.clone(), place, -10);
		}
	}
	// The order stays for the ones that are equally good.
	hits.sort_by_key(|hit| std::cmp::Reverse(hit.score));
	hits.truncate(MOST);
	hits
}

/// In front of everything else.
pub fn overlay(view: &View, ui: &mut UiContext, switcher: &Switcher) -> WidgetReaction {
	let theme = view.theme;
	let cover = (ui.build_widget(wk!()))
		.size_fill()
		.color(0x000000a0)
		.clickable()
		.build();
	let holder = (ui.build_widget(wk!()))
		.size_hug_round()
		.pad_trbl(SPACING_24, 0.0, 0.0, 0.0)
		.anchorigin(uing::Anchor::TOP_CENTER)
		.build();
	let card = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), HUG_ROUND)
		.flex_col(SPACING_1)
		.pad_all(SPACING_3)
		.color(theme.background_secondary_lighter)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
		.clickable()
		.build();
	if cover.l_clicked() && !card.l_clicked() {
		view.act(Action::CloseSwitcher);
	}
	let field = (InputFieldBuilder::new())
		.icon_start(Some(PhosphorIcon::MagnifyingGlass))
		.placeholder(Some(&t!("switcher.hint")))
		.build(ui, theme, switcher_key());
	ui.add_child(card, field);

	let typed = ui
		.get_text_input_content(switcher_key().hash())
		.unwrap_or_default()
		.to_owned();
	let hits = hits(view, &typed);
	let is_new = typed != switcher.typed;
	let chosen = match is_new {
		true => 0,
		false => switcher.chosen.min(hits.len().saturating_sub(1)),
	};
	if is_new || chosen != switcher.chosen {
		view.act(Action::ChangeSwitcher(chosen, typed));
	}
	if hits.is_empty() {
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
		let holder = ui.build_widget(wk!()).size_hug_round().pad_all(SPACING_3).build();
		let text = ui.label(wk!(), &t!("search.nothing"), &tp).build();
		ui.add_child(holder, text);
		ui.add_child(card, holder);
	}
	for (i, hit) in hits.iter().enumerate() {
		let is_chosen = i == chosen;
		let fill = match is_chosen {
			true => theme.surface_interactive_selected_bg,
			false => TRANSPARENT_BLACK,
		};
		let colors = ButtonColors {
			regular: (fill, TRANSPARENT_BLACK),
			hovered: (theme.background_modifier_hover, TRANSPARENT_BLACK),
			pressed: (theme.background_modifier_selected, TRANSPARENT_BLACK),
		};
		let row = (ui.btn_box(wk!(i), colors))
			.size_wh(FILL, fixed(ROW_HEIGHT))
			.pad_hv(SPACING_3, 0.0)
			.border_radius(Vec4::splat(RADIUS_MD))
			.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
			.clip_content()
			.build();
		let left = ui
			.build_widget(wk!(i))
			.size_hug_round()
			.flex_row(SPACING_3)
			.center_left()
			.build();
		let icon = phosphor_icon(ui, wk!(i), hit.icon, 18.0, theme.text_secondary)
			.center()
			.build();
		ui.add_child(left, icon);
		let labels = ui.build_widget(wk!(i)).size_hug_round().flex_col(0.0).center().build();
		let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::MEDIUM);
		let name = ui.label(wk!(i), &hit.name, &tp).not_selectable().build();
		ui.add_child(labels, name);
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let place = ui.label(wk!(i), &hit.place, &tp).not_selectable().build();
		ui.add_child(labels, place);
		ui.add_child(left, labels);
		ui.add_child(row, left);
		ui.add_child(card, row);
		if row.l_clicked() || (switcher.submit && is_chosen && !is_new) {
			view.act(Action::CloseSwitcher);
			view.act(match hit.target {
				Target::Channel(id) => Action::GoTo(id),
				// Only looking at it isn't joining.
				Target::Voice(id) => Action::GoTo(id),
				Target::Guild(id) => Action::OpenGuild(Some(id)),
				Target::File(channel, id) => {
					let mut files = view.chat.library.all_files();
					match files.find(|(_, other, _)| *other == id) {
						Some((_, _, file)) => match files::source(channel, id, file) {
							source if source.kind.is_some() => Action::Look(source),
							_ => Action::OpenMessage(channel, id),
						},
						None => Action::OpenMessage(channel, id),
					}
				}
			});
		}
	}
	ui.add_child(holder, card);
	ui.add_child(cover, holder);
	cover
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn fitting() {
		assert_eq!(fits("xyz", "general"), None);
		assert_eq!(fits("lg", "general"), None);
		assert!(fits("gen", "general") > fits("gen", "going then"));
		assert!(fits("sg", "secret garden") > fits("sg", "messaging"));
		assert!(fits("Ä", "ärger").is_some());
		// The first "a" isn't the one that fits best.
		assert!(fits("ab", "xa ab") > fits("ab", "xa xb"));
	}

	#[test]
	fn words() {
		assert!(score("gen bg3", "general", "BG3 friends").is_some());
		assert_eq!(score("gen cs", "general", "BG3 friends"), None);
		assert_eq!(score("  ", "general", ""), Some(0));
		assert!(score("bg", "bg3", "x") > score("bg", "x", "bg3"));
	}
}
