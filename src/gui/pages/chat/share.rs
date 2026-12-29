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
//! What the others hear while they see our screen. It's asked before each time, and can be changed while sharing.

use std::hash::{DefaultHasher, Hash, Hasher};

use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetId, WidgetReaction,
	glam::Vec4,
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{Action, View};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			checkbox::checkbox,
			icon::PhosphorIcon,
			label::Label,
		},
		theme::*,
	},
	settings::{Settings, SharedSound},
	voice::Programs,
};

const WIDTH: f32 = 440.0;
const ROW_HEIGHT: f32 = 36.0;
/// With more programs than this, the list scrolls.
const MAX_ROWS: usize = 5;
/// About as high as it gets.
const MAX_HEIGHT: f32 = 440.0;

/// In front of everything else.
pub fn dialog(view: &View, ui: &mut UiContext, programs: &Programs) -> WidgetReaction {
	let theme = view.theme;
	let is_sharing = (view.chat.calls.current.as_ref()).is_some_and(|call| call.screen);
	let cover = (ui.build_widget(wk!()))
		.size_fill()
		.color(0x000000a0)
		.clickable()
		.build();
	// It hangs from the top of this, so that the buttons stay where they are when it grows or shrinks.
	let place = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), fixed(MAX_HEIGHT))
		.center()
		.build();
	let card = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), HUG_ROUND)
		.flex_col(SPACING_4)
		.pad_all(SPACING_6)
		.color(theme.background_secondary_lighter)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
		// So that a click on it isn't one on the cover.
		.clickable()
		.anchorigin(Anchor::TOP_CENTER)
		.build();

	let title = match is_sharing {
		true => t!("share.title_sharing"),
		false => t!("share.title"),
	};
	let tp = theme.tp_regular(20.0).font_weight(FontWeight::SEMI_BOLD);
	let title = ui.label(wk!(), &title, &tp).build();
	ui.add_child(card, title);
	let about = ui
		.label(wk!(), &t!("share.about"), &theme.tp_regular(FONT_SIZE_SM).multiline())
		.size_wh(FILL, HUG_ROUND)
		.build();
	ui.add_child(card, about);

	let settings = &view.chat.settings;
	let change = |change: &dyn Fn(&mut Settings)| {
		let mut settings = settings.clone();
		change(&mut settings);
		view.act(Action::ChangeSettings(Box::new(settings)));
	};

	let choices = [
		(SharedSound::Nothing, t!("share.nothing")),
		(SharedSound::Chosen, t!("share.chosen")),
		(SharedSound::Everything, t!("share.everything")),
	];
	let row = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_row(SPACING_2)
		.build();
	let width = ((WIDTH - 2.0 * SPACING_6 - 2.0 * SPACING_2) / 3.0).floor() - 1.0;
	for (i, (choice, label)) in choices.into_iter().enumerate() {
		let button = (ButtonBuilder::new())
			.style(match choice == settings.shared_sound {
				true => ButtonStyle::Primary,
				false => ButtonStyle::Secondary,
			})
			.size(ButtonSize::Small)
			.width(fixed(width))
			.label(Some(&label))
			.build(ui, theme, wk!(i));
		if button.l_clicked() {
			change(&|settings| settings.shared_sound = choice);
		}
		ui.add_child(row, button);
	}
	ui.add_child(card, row);

	match settings.shared_sound {
		SharedSound::Nothing => note(view, ui, card.id(), &t!("share.nothing_about")),
		SharedSound::Everything => note(view, ui, card.id(), &t!("share.everything_about")),
		SharedSound::Chosen => {
			let playing = programs.names();
			// The ones from the last time are there too, so that it's clear what is going to be heard.
			let mut names: Vec<&String> = playing.iter().chain(&settings.shared_programs).collect();
			names.sort_by_key(|name| name.to_lowercase());
			names.dedup();

			if !names.is_empty() {
				let height = names.len().min(MAX_ROWS) as f32 * ROW_HEIGHT;
				let list = (ui.build_widget(wk!()))
					.size_wh(FILL, fixed(height))
					.flex_col(0.0)
					.clip_content()
					.scrollable()
					.build();
				for name in names {
					let is_chosen = settings.shared_programs.contains(name);
					if program(view, ui, list.id(), name, is_chosen, playing.contains(name)) {
						change(&|settings| match is_chosen {
							true => settings.shared_programs.retain(|chosen| chosen != name),
							false => settings.shared_programs.push(name.clone()),
						});
					}
				}
				ui.add_child(card, list);
			}
			note(view, ui, card.id(), &t!("share.chosen_about"));
		}
	}

	let buttons = (ui.build_widget(wk!()))
		.size_hug_round()
		.flex_row(SPACING_2)
		.anchorigin(Anchor::CENTER_RIGHT)
		.build();
	if is_sharing {
		let done = (ButtonBuilder::new())
			.label(Some(&t!("share.done")))
			.build(ui, theme, wk!());
		if done.l_clicked() {
			view.act(Action::CloseShare);
		}
		ui.add_child(buttons, done);
	} else {
		let cancel = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.label(Some(&t!("share.cancel")))
			.build(ui, theme, wk!());
		if cancel.l_clicked() {
			view.act(Action::CloseShare);
		}
		ui.add_child(buttons, cancel);
		let start = (ButtonBuilder::new())
			.icon_start(Some(PhosphorIcon::Monitor))
			.label(Some(&t!("share.start")))
			.build(ui, theme, wk!());
		if start.l_clicked() {
			view.act(Action::StartSharing);
		}
		ui.add_child(buttons, start);
	}
	ui.add_child(card, buttons);
	ui.add_child(place, card);
	ui.add_child(cover, place);
	cover
}

fn note(view: &View, ui: &mut UiContext, card: WidgetId, text: &str) {
	let tp = (view.theme.tp_regular(FONT_SIZE_XS))
		.color(view.theme.text_tertiary)
		.multiline();
	let note = ui.label(wk!(), text, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(card, note);
}

/// Returns whether it was clicked.
fn program(view: &View, ui: &mut UiContext, list: WidgetId, name: &str, is_chosen: bool, is_playing: bool) -> bool {
	let theme = view.theme;
	let mut hasher = DefaultHasher::new();
	name.hash(&mut hasher);
	let key = wk!(hasher.finish());
	let row = (ui.build_widget(key))
		.size_wh(FILL, fixed(ROW_HEIGHT))
		.clickable()
		.build();
	let content = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_2_5)
		.center_left()
		.build();
	let mut is_checked = is_chosen;
	let mark = checkbox(ui, theme, wk!([key]), &mut is_checked);
	ui.add_child(content, mark);
	let tp = theme.tp_regular(FONT_SIZE_SM);
	let label = ui.label(wk!([key]), name, &tp).not_selectable().center().build();
	ui.add_child(content, label);
	if !is_playing {
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let quiet = ui
			.label(wk!([key]), &t!("share.quiet"), &tp)
			.not_selectable()
			.center()
			.build();
		ui.add_child(content, quiet);
	}
	ui.add_child(row, content);
	ui.add_child(list, row);
	is_checked != is_chosen || (row.l_clicked() && !mark.l_clicked())
}
