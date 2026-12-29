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

use uing::{TextProps, UiContext, WidgetBuilder, WidgetKey};

pub trait Label {
	/// Like [`UiContext::text`], for text that can show up more than once in different colors.
	///
	/// uing prepares equal texts of the same font only once, and gives them all the color that was asked for
	/// last. The list of fonts is a part of what it compares, so a font that doesn't exist, named after the
	/// color and at the end of the list, keeps them apart.
	fn label(&mut self, key: WidgetKey, text: &str, text_props: &TextProps) -> WidgetBuilder<'_>;
}

impl Label for UiContext {
	fn label(&mut self, key: WidgetKey, text: &str, text_props: &TextProps) -> WidgetBuilder<'_> {
		let font_stack = format!("{}, color-{:08x}", text_props.font_stack, text_props.color);
		let text_props = TextProps {
			font_stack: &font_stack,
			..*text_props
		};
		self.text(key, text, &text_props)
	}
}
