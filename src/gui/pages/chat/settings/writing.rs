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
//! How messages are written, and what can be in them.

use rust_i18n::t;
use uing::{
	TextProps, UiContext,
	glam::Vec4,
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::Content;
use crate::{
	gui::{components::label::Label, pages::chat::markup, theme::*},
	settings::{Diagrams, Toolbar},
};

/// What was typed. What it becomes is next to it.
const EXAMPLES: [&str; 13] = [
	"**bold**, *italic*, __underlined__, ~~crossed out~~, ==marked==",
	"||spoiler||",
	"[a link](https://example.org)",
	"> a quote",
	"`code`",
	"```rust\nlet answer = 42;\n```",
	"# Big\n## Medium\n### Small\n-# tiny",
	"- one\n  - and in it\n1. first\n- [x] done\n- [ ] not done",
	"| Name | Points |\n| --- | --: |\n| Ada | 12 |\n| Bo | 7 |",
	"$x^2 + \\sqrt{y}$\n$$\\frac{a}{b} \\leq \\pi$$",
	"```mermaid\ngraph TD\nA[Start] --> B{OK?}\nB -->|yes| C(Done)\n```",
	"Something[^1]\n[^1]: More about it",
	"<p align=\"center\">centered</p>\n---",
];

impl Content<'_> {
	pub(super) fn writing(&self, ui: &mut UiContext) {
		let writing = &self.settings().writing;
		self.title(ui, wk!(), &t!("writing.title"));

		let (name, about) = (t!("writing.preview"), t!("writing.preview_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, writing.shows_preview);
		self.change(|settings| settings.writing.shows_preview = is_on);

		self.divider(ui, wk!());
		let (hidden, dynamic, always) = (t!("writing.hidden"), t!("writing.dynamic"), t!("writing.always"));
		let choices = [
			(Toolbar::Hidden, &*hidden),
			(Toolbar::Dynamic, &*dynamic),
			(Toolbar::Always, &*always),
		];
		let toolbar = self.choices(ui, wk!(), &t!("writing.toolbar"), &choices, writing.toolbar);
		self.change(|settings| settings.writing.toolbar = toolbar);
		self.note(ui, wk!(), &t!("writing.toolbar_about"), self.theme().text_tertiary);

		self.divider(ui, wk!());
		let (never, simple) = (t!("writing.never"), t!("writing.simple"));
		let choices = [(Diagrams::Never, &*never), (Diagrams::Simple, &*simple)];
		let diagrams = self.choices(ui, wk!(), &t!("writing.diagrams"), &choices, writing.diagrams);
		self.change(|settings| settings.writing.diagrams = diagrams);
		self.note(ui, wk!(), &t!("writing.diagrams_about"), self.theme().text_tertiary);

		self.divider(ui, wk!());
		self.markdown_help(ui);
	}

	fn markdown_help(&self, ui: &mut UiContext) {
		let theme = self.theme();
		let width = (self.width - SPACING_4) / 2.0;
		self.heading(ui, wk!(), &t!("writing.help"));
		let head = ui.build_widget(wk!()).size_hug_round().flex_row(SPACING_4).build();
		for (i, title) in [t!("writing.typed"), t!("writing.shown")].into_iter().enumerate() {
			let holder = ui.build_widget(wk!(i)).size_wh(fixed(width), HUG_ROUND).build();
			let tp = (theme.tp_regular(FONT_SIZE_XS))
				.color(theme.text_tertiary)
				.font_weight(FontWeight::SEMI_BOLD);
			let title = ui.label(wk!(i), &title, &tp).build();
			ui.add_child(holder, title);
			ui.add_child(head, holder);
		}
		ui.add_child(self.column, head);
		for (i, example) in EXAMPLES.into_iter().enumerate() {
			let row = (ui.build_widget(wk!(i)))
				.size_wh(FILL, HUG_ROUND)
				.flex_row(SPACING_4)
				.pad_trbl(0.0, 0.0, SPACING_3, 0.0)
				.border(
					theme.background_modifier_accent,
					Vec4::new(0.0, 0.0, 1.0, 0.0),
					Vec4::ZERO,
				)
				.build();
			let typed = ui.build_widget(wk!(i)).size_wh(fixed(width), HUG_ROUND).build();
			let tp = TextProps::default_mono(FONT_SIZE_XS)
				.color(theme.text_secondary)
				.multiline();
			let text = ui.label(wk!(i), example, &tp).size_wh(FILL, HUG_ROUND).build();
			ui.add_child(typed, text);
			ui.add_child(row, typed);
			let shown = (ui.build_widget(wk!(i)))
				.size_wh(fixed(width), HUG_ROUND)
				.flex_col(SPACING_1)
				.build();
			markup::draw(self.view, ui, wk!(i), shown.id(), example, None);
			ui.add_child(row, shown);
			ui.add_child(self.column, row);
		}
	}
}
