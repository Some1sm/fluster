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
use uing::{UiContext, WidgetKey, WidgetReaction, components::ButtonColors, glam::Vec4, prelude::fixed, wk};

use crate::gui::theme::{TRANSPARENT_BLACK, Theme, WHITE};

const HEIGHT: f32 = 24.0;
const TRACK_HEIGHT: f32 = 6.0;
const METER_HEIGHT: f32 = 10.0;
const THUMB_SIZE: f32 = 16.0;

/// What the line shows, next to the knob.
#[derive(Clone, Copy)]
enum Line {
	/// Everything up to the knob belongs to the number. Without a purpose right now, it has no color.
	Number(bool),
	/// How loud the microphone is, from 0 to 1, and whether the others hear it.
	Loudness(f32, bool),
}

/// A line with a knob on it, for a number between two others. It snaps to multiples of the step.
pub fn slider(
	ui: &mut UiContext,
	theme: &Theme,
	key: WidgetKey,
	width: f32,
	value: &mut u32,
	range: (u32, u32),
	step: u32,
) -> WidgetReaction {
	line(ui, theme, key, width, Some(value), range, step, Line::Number(true))
}

/// The same for a number that doesn't matter right now. It can still be changed.
pub fn idle_slider(
	ui: &mut UiContext,
	theme: &Theme,
	key: WidgetKey,
	width: f32,
	value: &mut u32,
	range: (u32, u32),
	step: u32,
) -> WidgetReaction {
	line(ui, theme, key, width, Some(value), range, step, Line::Number(false))
}

/// Shows how loud something is. The number is how loud it has to be, in percent, if that matters.
pub fn loudness(
	ui: &mut UiContext,
	theme: &Theme,
	key: WidgetKey,
	width: f32,
	(level, is_open): (f32, bool),
	threshold: Option<&mut u32>,
) -> WidgetReaction {
	let line_kind = Line::Loudness(level, is_open);
	line(ui, theme, key, width, threshold, (0, 100), 1, line_kind)
}

fn line(
	ui: &mut UiContext,
	theme: &Theme,
	key: WidgetKey,
	width: f32,
	value: Option<&mut u32>,
	(start, end): (u32, u32),
	step: u32,
	line: Line,
) -> WidgetReaction {
	let colors = ButtonColors {
		regular: (TRANSPARENT_BLACK, TRANSPARENT_BLACK),
		hovered: (TRANSPARENT_BLACK, TRANSPARENT_BLACK),
		pressed: (TRANSPARENT_BLACK, TRANSPARENT_BLACK),
	};
	let left = (ui.widgets.get_from_key_hash(key.hash())).map(|widget| widget.solved_rect().pos.x);
	let mouse = ui.mouse().pos.x;
	let area = match value.is_some() {
		true => ui.btn_box(key, colors).size_fixed(width, HEIGHT).build(),
		false => ui.build_widget(key).size_fixed(width, HEIGHT).build(),
	};
	let place_of = |share: f32| share.clamp(0.0, 1.0) * (width - THUMB_SIZE);
	let knob = value.map(|value| {
		if area.l_held()
			&& let Some(left) = left
		{
			*value = value_at(
				(mouse - left - THUMB_SIZE / 2.0) / (width - THUMB_SIZE),
				(start, end),
				step,
			);
		}
		place_of((value.saturating_sub(start)) as f32 / (end - start) as f32)
	});

	let (height, filled, color) = match line {
		Line::Number(true) => (TRACK_HEIGHT, knob.unwrap_or(0.0), theme.brand_primary),
		Line::Number(false) => (TRACK_HEIGHT, knob.unwrap_or(0.0), theme.text_tertiary_muted),
		Line::Loudness(level, true) => (METER_HEIGHT, place_of(level), theme.status_online),
		Line::Loudness(level, false) => (METER_HEIGHT, place_of(level), theme.text_tertiary),
	};
	let lines = [
		(width, theme.background_tertiary_hover),
		(filled + THUMB_SIZE / 2.0, color),
	];
	for (i, (length, color)) in lines.into_iter().enumerate() {
		let line = (ui.build_widget(wk!([key], i)))
			.size_wh(fixed(length), fixed(height))
			.border_radius(Vec4::splat(height / 2.0))
			.color(color)
			.center_left()
			.build();
		ui.add_child(area, line);
	}
	if let Some(knob) = knob {
		let color = match line {
			Line::Number(false) => theme.text_tertiary,
			_ => WHITE,
		};
		let knob = (ui.build_widget(wk!([key])))
			.size_fixed(THUMB_SIZE, THUMB_SIZE)
			.border_radius(Vec4::splat(THUMB_SIZE / 2.0))
			.color(color)
			.center_left()
			.pos((knob, 0.0).into())
			.build();
		ui.add_child(area, knob);
	}
	area
}

fn value_at(share: f32, (start, end): (u32, u32), step: u32) -> u32 {
	let value = start as f32 + share.clamp(0.0, 1.0) * (end - start) as f32;
	((value / step as f32).round() as u32 * step).clamp(start, end)
}

#[cfg(test)]
mod tests {
	use super::value_at;

	#[test]
	fn values() {
		let at = |share| value_at(share, (0, 200), 5);
		assert_eq!([-1.0, 0.0, 0.26, 0.5, 2.0].map(at), [0, 0, 50, 100, 200]);
		assert_eq!(value_at(0.01, (70, 160), 20), 80);
	}
}
