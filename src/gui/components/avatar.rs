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

use uing::{UiContext, WidgetKey, WidgetReaction, frienderer::TextureHandle, glam::Vec4, parley::FontWeight, wk};

use super::label::Label;
use crate::{
	gui::theme::{Theme, WHITE},
	net::types::Id,
};

/// The colors that Fluxer gives to people without a picture.
const COLORS: [u32; 6] = [0x4641d9ff, 0xf0b100ff, 0x00bba7ff, 0x2b7fffff, 0xad46ffff, 0x6a7282ff];

/// A round or rounded picture, with the initials on a color when there is no picture.
pub fn avatar(
	ui: &mut UiContext,
	theme: &Theme,
	key: WidgetKey,
	id: Id,
	name: &str,
	image: Option<TextureHandle>,
	size: f32,
	radius: f32,
) -> WidgetReaction {
	let circle = ui
		.build_widget(key)
		.size_fixed(size, size)
		.border_radius(Vec4::splat(radius));
	if let Some(image) = image {
		return circle.image(image).build();
	}

	let circle = circle.color(COLORS[(id.0 % COLORS.len() as u64) as usize]).build();
	let tp = theme
		.tp_regular((size * 0.4).round())
		.color(WHITE)
		.font_weight(FontWeight::SEMI_BOLD);
	let initials = ui
		.label(wk!([key]), &initials(name), &tp)
		.not_selectable()
		.center()
		.build();
	ui.add_child(circle, initials);
	circle
}

fn initials(name: &str) -> String {
	(name.split_whitespace())
		.filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
		.take(2)
		.flat_map(char::to_uppercase)
		.collect()
}

#[cfg(test)]
mod tests {
	use super::initials;

	#[test]
	fn makes_initials() {
		assert_eq!(initials("fluster test server"), "FT");
		assert_eq!(initials("(élan) 👋"), "É");
		assert_eq!(initials("👋"), "");
	}
}
