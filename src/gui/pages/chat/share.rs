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
	Anchor, UiContext, WidgetId, WidgetKey, WidgetReaction,
	components::ToggleSwitchColors,
	glam::{Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{Action, View};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonStyle},
			checkbox::checkbox,
			icon::{PhosphorIcon, phosphor_icon},
			label::Label,
			slider::{idle_slider, slider},
		},
		theme::*,
	},
	settings::{MAX_VOLUME, Settings, SharedSound},
	voice::Programs,
};

const WIDTH: f32 = 520.0;
const ROW_HEIGHT: f32 = 40.0;
const ROW_PADDING: f32 = SPACING_3;
const SLIDER_WIDTH: f32 = 120.0;
/// Up to where the number begins.
const NAME_WIDTH: f32 = 270.0;
/// With more programs than this, the list scrolls.
const MAX_ROWS: usize = 5;
/// About as high as it gets.
const MAX_HEIGHT: f32 = 530.0;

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

	let settings = &view.chat.settings;
	let change = |change: &dyn Fn(&mut Settings)| {
		let mut settings = settings.clone();
		change(&mut settings);
		view.act(Action::ChangeSettings(Box::new(settings)));
	};

	let is_on = settings.shared_sound != SharedSound::Nothing;
	if switch(view, ui, card.id(), is_on) != is_on {
		change(&|settings| {
			if is_on {
				settings.last_shared_sound = settings.shared_sound;
				settings.shared_sound = SharedSound::Nothing;
			} else {
				settings.shared_sound = match settings.last_shared_sound {
					SharedSound::Nothing => SharedSound::Chosen,
					last => last,
				};
			}
		});
	}

	if is_on {
		if let Some(choice) = choices(view, ui, card.id()) {
			change(&|settings| settings.shared_sound = choice);
		}

		let list = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.flex_col(0.0)
			.color(theme.background_secondary)
			.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
			.build();
		let master = (ui.build_widget(wk!())).size_wh(FILL, fixed(ROW_HEIGHT + 4.0)).build();
		let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(FontWeight::SEMI_BOLD);
		let label = (ui.label(wk!(), &t!("share.volume"), &tp))
			.not_selectable()
			.center_left()
			.pos(vec2(ROW_PADDING, 0.0))
			.build();
		ui.add_child(master, label);
		let (volume, _) = volume(view, ui, master.id(), wk!(), settings.shared_volume, true);
		if volume != settings.shared_volume {
			change(&|settings| settings.shared_volume = volume);
		}
		ui.add_child(list, master);

		let playing = programs.names();
		// The ones from the last time are there too, so that it's clear what is going to be heard.
		let ticked: &[String] = match settings.shared_sound {
			SharedSound::Everything => &[],
			_ => &settings.shared_programs,
		};
		let mut names: Vec<&String> = playing.iter().chain(ticked).collect();
		names.sort_by_key(|name| name.to_lowercase());
		names.dedup();
		if !names.is_empty() {
			let line = (ui.build_widget(wk!()))
				.size_wh(FILL, fixed(1.0))
				.color(theme.background_modifier_accent)
				.build();
			ui.add_child(list, line);
			let rows = (ui.build_widget(wk!()))
				.size_wh(FILL, fixed(names.len().min(MAX_ROWS) as f32 * ROW_HEIGHT))
				.flex_col(0.0)
				.clip_content()
				.scrollable()
				.build();
			for name in names {
				match program(view, ui, rows.id(), name, playing.contains(name)) {
					Some(Change::Tick(true)) => change(&|settings| settings.shared_programs.push(name.clone())),
					Some(Change::Tick(false)) => {
						change(&|settings| settings.shared_programs.retain(|other| other != name));
					}
					Some(Change::Volume(volume)) => change(&|settings| {
						match volume {
							100 => settings.shared_volumes.remove(name),
							_ => settings.shared_volumes.insert(name.clone(), volume),
						};
					}),
					None => {}
				}
			}
			ui.add_child(list, rows);
		}
		ui.add_child(card, list);
	}

	let about = match settings.shared_sound {
		SharedSound::Nothing => t!("share.nothing_about"),
		SharedSound::Chosen => t!("share.chosen_about"),
		SharedSound::Except => t!("share.except_about"),
		SharedSound::Everything => t!("share.everything_about"),
	};
	note(view, ui, card.id(), &about);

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

/// The name of the whole thing, and whether it's on.
fn switch(view: &View, ui: &mut UiContext, card: WidgetId, is_on: bool) -> bool {
	let theme = view.theme;
	let row = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(24.0))
		.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
		.clickable()
		.build();
	let tp = theme.tp_regular(FONT_SIZE_SM);
	let label = ui
		.label(wk!(), &t!("share.sound"), &tp)
		.not_selectable()
		.center_left()
		.build();
	ui.add_child(row, label);
	let background = match is_on {
		true => theme.brand_primary,
		false => theme.background_tertiary_hover,
	};
	let colors = ToggleSwitchColors {
		border: background,
		bg: background,
		off: theme.text_tertiary,
		on: WHITE,
	};
	let holder = (ui.build_widget(wk!()))
		.size_fixed(32.0, 16.0)
		.anchorigin(Anchor::CENTER_RIGHT)
		.build();
	let mut is_on = is_on;
	let switch = ui.toggle_switch(wk!(), colors, &mut is_on);
	ui.add_child(holder, switch);
	ui.add_child(row, holder);
	ui.add_child(card, row);
	is_on != (row.l_clicked() && !switch.l_clicked())
}

/// Which apps. Returns what was clicked.
fn choices(view: &View, ui: &mut UiContext, card: WidgetId) -> Option<SharedSound> {
	const GAP: f32 = 3.0;
	let theme = view.theme;
	let choices = [
		(SharedSound::Chosen, t!("share.chosen")),
		(SharedSound::Except, t!("share.except")),
		(SharedSound::Everything, t!("share.everything")),
	];
	let row = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_row(GAP)
		.pad_all(GAP)
		.color(theme.background_secondary)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_XL))
		.build();
	let width = ((WIDTH - 2.0 * SPACING_6 - 4.0 * GAP) / 3.0).floor();
	let mut clicked = None;
	for (i, (choice, label)) in choices.into_iter().enumerate() {
		let is_chosen = choice == view.chat.settings.shared_sound;
		let key = wk!(i);
		let is_hovered = ui
			.widgets
			.get_from_key_hash(key.hash())
			.is_some_and(|widget| widget.reaction().hovered());
		let color = match (is_chosen, is_hovered) {
			(true, _) => theme.brand_primary,
			(false, true) => theme.background_modifier_hover,
			(false, false) => TRANSPARENT_BLACK,
		};
		let part = (ui.build_widget(key))
			.size_wh(fixed(width), fixed(28.0))
			.color(color)
			.border_radius(Vec4::splat(RADIUS_XL - GAP))
			.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
			.clickable()
			.build();
		let tp = (theme.tp_regular(FONT_SIZE_SM)).color(match is_chosen {
			true => theme.text_on_brand_primary,
			false => theme.text_secondary,
		});
		let label = ui.label(wk!(i), &label, &tp).not_selectable().center().build();
		ui.add_child(part, label);
		ui.add_child(row, part);
		if part.l_clicked() && !is_chosen {
			clicked = Some(choice);
		}
	}
	ui.add_child(card, row);
	clicked
}

/// At the right end of a row. Returns the new number, and whether the mouse is busy with it.
fn volume(view: &View, ui: &mut UiContext, row: WidgetId, key: WidgetKey, percent: u32, is_heard: bool) -> (u32, bool) {
	let theme = view.theme;
	let mut percent = percent;
	let group = (ui.build_widget(key))
		.size_hug_round()
		.flex_row(SPACING_2)
		.anchorigin(Anchor::CENTER_RIGHT)
		.pos(vec2(-ROW_PADDING, 0.0))
		.build();
	let slider = match is_heard {
		true => slider(ui, theme, wk!([key]), SLIDER_WIDTH, &mut percent, (0, MAX_VOLUME), 5),
		false => idle_slider(ui, theme, wk!([key]), SLIDER_WIDTH, &mut percent, (0, MAX_VOLUME), 5),
	};
	let number = ui.build_widget(wk!([key])).size_fixed(44.0, 24.0).build();
	let tp = theme.tp_regular(FONT_SIZE_XS).color(match is_heard {
		true => theme.text_secondary,
		false => theme.text_tertiary,
	});
	let label = (ui.label(wk!([key]), &format!("{percent} %"), &tp))
		.not_selectable()
		.anchorigin(Anchor::CENTER_RIGHT)
		.build();
	ui.add_child(number, label);
	ui.add_child(group, number);
	ui.add_child(group, slider);
	ui.add_child(row, group);
	(percent, slider.l_clicked() || slider.l_held())
}

enum Change {
	Tick(bool),
	Volume(u32),
}

/// Returns what the person did with it.
fn program(view: &View, ui: &mut UiContext, list: WidgetId, name: &str, is_playing: bool) -> Option<Change> {
	let theme = view.theme;
	let settings = &view.chat.settings;
	let is_ticked = settings.shared_programs.iter().any(|other| other == name);
	let has_tick = settings.shared_sound != SharedSound::Everything;
	let is_heard = settings.wanted_sound().is_some_and(|wanted| wanted.is_heard(name));

	let mut hasher = DefaultHasher::new();
	name.hash(&mut hasher);
	let key = wk!(hasher.finish());
	let mut row = ui.build_widget(key).size_wh(FILL, fixed(ROW_HEIGHT));
	if has_tick {
		row = row.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer).clickable();
	}
	let row = row.build();
	let content = (ui.build_widget(wk!([key])))
		.size_wh(fixed(NAME_WIDTH), FILL)
		.flex_row(SPACING_2_5)
		.center_left()
		.pos(vec2(ROW_PADDING, 0.0))
		.clip_content()
		.build();
	let mut is_checked = is_ticked;
	let mut is_mark_clicked = false;
	if has_tick {
		let mark = checkbox(ui, theme, wk!([key]), &mut is_checked);
		is_mark_clicked = mark.l_clicked();
		// The box is lower than the row.
		let holder = ui.build_widget(wk!([key])).size_wh(fixed(24.0), FILL).build();
		let middle = ui.build_widget(wk!([key])).size_fixed(24.0, 24.0).center().build();
		ui.add_child(middle, mark);
		ui.add_child(holder, middle);
		ui.add_child(content, holder);
	}
	let color = match is_heard {
		true => theme.text_primary,
		false => theme.text_tertiary,
	};
	let icon = phosphor_icon(ui, wk!([key]), PhosphorIcon::SpeakerHigh, 16.0, color)
		.center()
		.build();
	ui.add_child(content, icon);
	let tp = theme.tp_regular(FONT_SIZE_SM).color(color);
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
	let before = settings.shared_volumes.get(name).copied().unwrap_or(100);
	let (volume, is_busy) = volume(view, ui, row.id(), wk!([key]), before, is_heard);
	ui.add_child(list, row);

	if volume != before {
		return Some(Change::Volume(volume));
	}
	let is_clicked = is_mark_clicked || (row.l_clicked() && !is_busy);
	(has_tick && is_clicked).then_some(Change::Tick(!is_ticked))
}
