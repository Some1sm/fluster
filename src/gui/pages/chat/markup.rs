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
//! Draws what someone wrote: paragraphs, headings, lists, tables, code, formulas and diagrams.

use rust_i18n::t;
use uing::{
	TextProps, TextSpan, UiContext, WidgetFlags, WidgetId, WidgetKey,
	glam::{Vec2, Vec4, vec2},
	parley::{Alignment, FontWeight},
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{Action, View};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon, phosphor_icon_bold, phosphor_icon_fill},
			label::Label,
		},
		diagram::{Diagram, NODE_PADDING, Shape},
		format,
		highlight::highlight,
		text::{self, Align, Block, Mark, Styled},
		theme::*,
	},
	net::types::Id,
	settings::Diagrams,
};

/// Lists in lists are moved by this much.
const INDENT: f32 = 22.0;
/// How wide a character of a table is, more or less.
const CHARACTER: f32 = 7.8;
const COLUMN_WIDTHS: (f32, f32) = (48.0, 320.0);

/// `message` is the one to remember what was clicked for. Without one, everything is visible already.
pub fn draw(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, content: &str, message: Option<Id>) {
	let reveal = message.is_none_or(|id| view.chat.revealed.contains(&id));
	for (i, block) in text::blocks(content, &view.names(), reveal).into_iter().enumerate() {
		draw_block(view, ui, wk!([key], i), parent, block, message);
	}
}

/// Whether a text looks different from what was typed.
pub fn has_markup(view: &View, content: &str) -> bool {
	match &text::blocks(content, &view.names(), true)[..] {
		[] => false,
		[Block::Text(text, spans)] => !spans.is_empty() || text.trim() != content.trim(),
		[Block::Link(_)] => false,
		_ => true,
	}
}

/// Links have the color of the theme.
fn colored(view: &View, spans: &[TextSpan]) -> Vec<TextSpan> {
	let color = |color| match color {
		Some(format::LINK) => Some(view.theme.text_link),
		color => color,
	};
	(spans.iter())
		.map(|span| TextSpan {
			color: color(span.color),
			..span.clone()
		})
		.collect()
}

/// At least as wide as most characters of a link are.
const LINK_CHARACTER: f32 = 9.0;

fn paragraph(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, text: &Styled, tp: TextProps) {
	let spans = colored(view, &text.1);
	let tp = TextProps {
		spans: &spans,
		multiline: true,
		..tp
	};
	let label = ui.label(key, &text.0, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(parent, label);
}

fn draw_block(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, block: Block, message: Option<Id>) {
	let theme = view.theme;
	let regular = theme.tp_regular(FONT_SIZE_MD).color(theme.text_chat);
	match block {
		Block::Text(text, spans) => {
			let tp = theme.tp_regular(font_size(&text)).color(theme.text_chat);
			paragraph(view, ui, key, parent, &(text, spans), tp);
		}
		Block::Quote(text, spans) => {
			let holder = (ui.build_widget(key))
				.size_wh(FILL, HUG_ROUND)
				.pad_trbl(0.0, 0.0, 0.0, SPACING_3)
				.border(theme.text_tertiary, Vec4::new(0.0, 0.0, 0.0, 3.0), Vec4::ZERO)
				.build();
			let tp = regular.color(theme.text_secondary);
			paragraph(view, ui, wk!([key]), holder.id(), &(text, spans), tp);
			ui.add_child(parent, holder);
		}
		Block::Heading(level, text) => {
			let size = match level {
				1 => 24.0,
				2 => 20.0,
				_ => 17.0,
			};
			let tp = theme.tp_regular(size).font_weight(FontWeight::BOLD);
			paragraph(view, ui, key, parent, &text, tp);
		}
		Block::Small(text) => {
			let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
			paragraph(view, ui, key, parent, &text, tp);
		}
		Block::Aligned(align, text) => paragraph(view, ui, key, parent, &text, regular.align(alignment(align))),
		Block::Item(depth, mark, text) => {
			let row = (ui.build_widget(key))
				.size_wh(FILL, HUG_ROUND)
				.flex_row(SPACING_2)
				.pad_trbl(0.0, 0.0, 0.0, depth as f32 * INDENT + SPACING_1)
				.build();
			match mark {
				Mark::Bullet => {
					let dot = ["•", "◦", "▪"][depth % 3];
					let tp = regular.clone().color(theme.text_tertiary);
					let dot = ui.label(wk!([key]), dot, &tp).not_selectable().build();
					ui.add_child(row, dot);
				}
				Mark::Number(number) => {
					let tp = regular.clone().color(theme.text_tertiary);
					let number = ui.label(wk!([key]), &number, &tp).build();
					ui.add_child(row, number);
				}
				Mark::Task(is_done) => {
					let (fill, border) = match is_done {
						true => (theme.brand_primary, theme.brand_primary),
						false => (TRANSPARENT_BLACK, theme.text_tertiary),
					};
					let holder = ui.build_widget(wk!([key])).size_fixed(16.0, 21.0).build();
					let tick = (ui.build_widget(wk!([key])))
						.size_fixed(16.0, 16.0)
						.color(fill)
						.border(border, Vec4::ONE, Vec4::splat(RADIUS_SM))
						.center()
						.build();
					if is_done {
						let check = phosphor_icon_bold(ui, wk!([key]), PhosphorIcon::Check, 12.0, WHITE);
						let check = check.center().build();
						ui.add_child(tick, check);
					}
					ui.add_child(holder, tick);
					ui.add_child(row, holder);
				}
			}
			paragraph(view, ui, wk!([key]), row.id(), &text, regular);
			ui.add_child(parent, row);
		}
		Block::Rule => {
			let holder = (ui.build_widget(key))
				.size_wh(FILL, HUG_ROUND)
				.pad_hv(0.0, SPACING_2)
				.build();
			let line = (ui.build_widget(wk!([key])))
				.size_wh(FILL, fixed(1.0))
				.color(theme.background_modifier_accent)
				.build();
			ui.add_child(holder, line);
			ui.add_child(parent, holder);
		}
		Block::Table(aligns, rows) => table(view, ui, key, parent, &aligns, &rows),
		Block::Math(formula) => {
			let tp = theme.tp_regular(18.0).align(Alignment::Center);
			let tp = TextProps { italic: true, ..tp };
			paragraph(view, ui, key, parent, &(formula, Vec::new()), tp);
		}
		Block::Code(language, code) => code_block(view, ui, key, parent, &language, &code),
		Block::Diagram(diagram, code) => {
			let is_drawn = match (view.chat.settings.writing.diagrams, message) {
				(_, None) => true,
				(Diagrams::Simple, _) if diagram.is_simple() => true,
				(_, Some(message)) => view.chat.drawn_diagrams.contains(&message),
			};
			if is_drawn {
				draw_diagram(view, ui, key, parent, &diagram);
				return;
			}
			code_block(view, ui, wk!([key]), parent, "mermaid", &code);
			let button = (ButtonBuilder::new())
				.style(ButtonStyle::Secondary)
				.size(ButtonSize::Small)
				.icon_start(Some(PhosphorIcon::TreeStructure))
				.label(Some(&t!("format.show_diagram")))
				.build(ui, theme, key);
			if let Some(message) = message.filter(|_| button.l_clicked()) {
				view.act(Action::DrawDiagrams(message));
			}
			ui.add_child(parent, button);
		}
		Block::Link(url) => link(view, ui, key, parent, &url, &url),
		Block::Spoiler => {
			let Some(message) = message else { return };
			let button = ButtonBuilder::new()
				.style(ButtonStyle::Secondary)
				.size(ButtonSize::Small)
				.icon_start(Some(PhosphorIcon::Eye))
				.label(Some(&t!("chat.show_spoiler")))
				.build(ui, theme, key);
			if button.l_clicked() {
				view.act(Action::RevealSpoilers(message));
			}
			ui.add_child(parent, button);
		}
	}
}

fn alignment(align: Align) -> Alignment {
	match align {
		Align::Left => Alignment::Left,
		Align::Center => Alignment::Center,
		Align::Right => Alignment::Right,
	}
}

/// A few emojis on their own are shown bigger.
fn font_size(text: &str) -> f32 {
	let is_emoji = |c: char| matches!(c, '\u{2190}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}' | '\u{200d}' | '\u{fe0f}');
	let is_jumbo = text.chars().count() <= 12 && text.chars().all(|c| is_emoji(c) || c == ' ');
	if is_jumbo { 32.0 } else { FONT_SIZE_MD }
}

pub fn link(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, label: &str, url: &str) {
	let holder = (ui.build_widget(key)).size_wh(FILL, HUG_ROUND).clip_content().build();
	let mut tp = view.theme.tp_regular(FONT_SIZE_MD).color(view.theme.text_link);
	let text_key = wk!([key]);
	tp.underline = ui
		.widgets
		.get_from_key_hash(text_key.hash())
		.is_some_and(|w| w.reaction().hovered());
	// Long ones need several lines, and then they take up all of the width.
	let is_long = label.chars().count() as f32 * LINK_CHARACTER > width_of(ui, key);
	tp.multiline = is_long;
	let text = ui.label(text_key, label, &tp);
	let text = match is_long {
		true => text.size_wh(FILL, HUG_ROUND),
		false => text,
	};
	let text = text
		// It can be selected too, so only letting go in the same place opens it.
		.add_flags(WidgetFlags::BYPASS_ACT_ON_PRESS)
		.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
		.clickable()
		.build();
	if text.l_clicked() {
		view.act(Action::OpenUrl(url.to_owned()));
	}
	ui.add_child(holder, text);
	ui.add_child(parent, holder);
}

fn code_block(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, language: &str, code: &str) {
	let theme = view.theme;
	let shown = code.replace('\t', "    ");
	let spans = highlight(language, &shown);
	let holder = (ui.build_widget(key))
		.size_wh(FILL, HUG_ROUND)
		.pad_all(SPACING_3)
		.color(theme.bg_code_block)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_MD))
		.hoverable()
		.clip_content()
		.build();
	let mut tp = TextProps::default_mono(FONT_SIZE_SM).color(theme.text_code).multiline();
	tp.spans = &spans;
	let text = ui.label(wk!([key]), &shown, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(holder, text);
	if holder.hovered() {
		let copy = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::Copy))
			.anchorigin(uing::Anchor::TOP_RIGHT)
			.build(ui, theme, wk!([key]));
		if copy.l_clicked() {
			view.act(Action::Copy(code.to_owned()));
		}
		ui.add_child(holder, copy);
	}
	ui.add_child(parent, holder);
}

fn table(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, aligns: &[Align], rows: &[Vec<Styled>]) {
	let theme = view.theme;
	let longest = |column: usize| {
		let cells = rows.iter().filter_map(|row| row.get(column));
		cells.map(|cell| cell.0.chars().count()).max().unwrap_or(0)
	};
	let wanted = |column| (longest(column) as f32 * CHARACTER).clamp(COLUMN_WIDTHS.0, COLUMN_WIDTHS.1);
	let mut widths: Vec<f32> = (0..aligns.len()).map(wanted).collect();
	let padding = 2.0 * SPACING_3;
	let all: f32 = widths.iter().sum();
	let space = width_of(ui, key) - 2.0 - padding * widths.len() as f32;
	if all > space {
		for width in &mut widths {
			*width = (*width * space / all).max(COLUMN_WIDTHS.0);
		}
	}

	// Its width is that of the message, so that it's known how much space there is.
	let holder = (ui.build_widget(key)).size_wh(FILL, HUG_ROUND).clip_content().build();
	let table = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_col(0.0)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_MD))
		.clip_content()
		.build();
	for (i, cells) in rows.iter().enumerate() {
		let key = wk!([key], i);
		let is_head = i == 0;
		let line = if i + 1 < rows.len() { 1.0 } else { 0.0 };
		let row = (ui.build_widget(key))
			.size_hug_round()
			.flex_row(0.0)
			.color(match () {
				_ if is_head => theme.background_tertiary,
				_ if i % 2 == 0 => theme.background_modifier_hover,
				_ => TRANSPARENT_BLACK,
			})
			.border(
				theme.background_modifier_accent,
				Vec4::new(0.0, 0.0, line, 0.0),
				Vec4::ZERO,
			)
			.build();
		for (column, cell) in cells.iter().enumerate().take(widths.len()) {
			let holder = (ui.build_widget(wk!([key], column)))
				.size_wh(fixed(widths[column] + padding), HUG_ROUND)
				.pad_hv(SPACING_3, SPACING_1_5)
				.build();
			let tp = (theme.tp_regular(FONT_SIZE_SM)).align(alignment(aligns[column]));
			let tp = match is_head {
				true => tp.font_weight(FontWeight::SEMI_BOLD),
				false => tp.color(theme.text_chat),
			};
			paragraph(view, ui, wk!([key], column), holder.id(), cell, tp);
			ui.add_child(row, holder);
		}
		ui.add_child(table, row);
	}
	ui.add_child(holder, table);
	ui.add_child(parent, holder);
}

/// How wide something was in the last frame.
fn width_of(ui: &UiContext, key: WidgetKey) -> f32 {
	const UNKNOWN: f32 = 600.0;
	let width = (ui.widgets.get_from_key_hash(key.hash())).map(|widget| widget.solved_rect().size.x);
	width.filter(|width| *width > 0.0).unwrap_or(UNKNOWN)
}

fn draw_diagram(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, diagram: &Diagram) {
	const LINE: f32 = 1.5;
	const ARROW: f32 = 12.0;

	let theme = view.theme;
	let padding = SPACING_4;
	let holder = (ui.build_widget(key)).size_wh(FILL, HUG_ROUND).clip_content().build();
	// Bigger ones are made smaller until they fit, but not so small that nobody can read them.
	let space = width_of(ui, key) - 2.0 * padding;
	let scale = (space / diagram.width.max(1.0)).clamp(0.45, 1.0);
	let size = Vec2::new(diagram.width, diagram.height) * scale;
	let card = (ui.build_widget(wk!([key])))
		.size_fixed(size.x + 2.0 * padding, size.y + 2.0 * padding)
		.pad_all(padding)
		.color(theme.bg_code_block)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_MD))
		.clip_content()
		.build();

	let color = theme.text_tertiary;
	for (i, edge) in diagram.edges.iter().enumerate() {
		let key = wk!([key], i);
		let corners = diagram.path(edge).map(|(x, y)| vec2(x, y) * scale);
		for (part, ends) in corners.windows(2).enumerate() {
			let (from, to) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
			let line = (ui.build_widget(wk!([key], part)))
				.size_fixed(to.x - from.x + LINE, to.y - from.y + LINE)
				.pos((from - LINE / 2.0).round())
				.color(color)
				.build();
			ui.add_child(card, line);
		}
		if edge.has_arrow {
			let (before, end) = (corners[2], corners[3]);
			let (icon, way) = match end - before {
				way if way.x.abs() > way.y.abs() && way.x > 0.0 => (PhosphorIcon::CaretRight, vec2(-1.0, 0.0)),
				way if way.x.abs() > way.y.abs() => (PhosphorIcon::CaretLeft, vec2(1.0, 0.0)),
				way if way.y >= 0.0 => (PhosphorIcon::CaretDown, vec2(0.0, -1.0)),
				_ => (PhosphorIcon::CaretUp, vec2(0.0, 1.0)),
			};
			let place = end + way * (ARROW / 2.0 - 2.0) - ARROW / 2.0;
			let holder = (ui.build_widget(wk!([key])))
				.size_fixed(ARROW, ARROW)
				.pos(place)
				.build();
			let arrow = phosphor_icon_fill(ui, wk!([key]), icon, ARROW, color).center().build();
			ui.add_child(holder, arrow);
			ui.add_child(card, holder);
		}
		if !edge.label.is_empty() {
			let middle = (corners[1] + corners[2]) / 2.0;
			// Something without a size, so that the label can be in the middle of it.
			let point = ui.build_widget(wk!([key])).size_fixed(0.0, 0.0).pos(middle).build();
			let chip = (ui.build_widget(wk!([key])))
				.size_hug_round()
				.pad_hv(SPACING_1, 0.0)
				.color(theme.bg_code_block)
				.center()
				.build();
			let tp = theme
				.tp_regular(FONT_SIZE_XS * scale.max(0.8))
				.color(theme.text_secondary);
			let label = ui.label(wk!([key]), &edge.label, &tp).center().build();
			ui.add_child(chip, label);
			ui.add_child(point, chip);
			ui.add_child(card, point);
		}
	}
	for (i, node) in diagram.nodes.iter().enumerate() {
		let key = wk!([key], i);
		let (border, radius) = match node.shape {
			Shape::Box => (theme.text_tertiary, RADIUS_SM),
			Shape::Round => (theme.text_tertiary, node.height * scale / 2.0),
			Shape::Diamond => (theme.status_idle, RADIUS_SM),
		};
		let shape = (ui.build_widget(key))
			.size_fixed(node.width * scale, node.height * scale)
			.pos(vec2(node.x, node.y) * scale)
			.color(theme.background_tertiary)
			.border(border, Vec4::splat(1.5), Vec4::splat(radius))
			.clip_content()
			.build();
		let tp = (theme.tp_regular(FONT_SIZE_SM * scale))
			.align(Alignment::Center)
			.multiline();
		let text = ui
			.label(wk!([key]), &node.text, &tp)
			.size_wh(fixed((node.width - NODE_PADDING) * scale), HUG_ROUND)
			// The lines are already in the middle of the label.
			.center_left()
			.pos(vec2(NODE_PADDING / 2.0 * scale, 0.0))
			.build();
		ui.add_child(shape, text);
		ui.add_child(card, shape);
	}
	ui.add_child(holder, card);
	ui.add_child(parent, holder);
}

/// A small gray symbol with a text next to it, for example above a formula that is being typed.
pub fn caption(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId, icon: PhosphorIcon, text: &str) {
	let theme = view.theme;
	let row = ui.build_widget(key).size_hug_round().flex_row(SPACING_1).build();
	let icon = phosphor_icon(ui, wk!([key]), icon, 12.0, theme.text_tertiary)
		.center()
		.build();
	ui.add_child(row, icon);
	let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
	let text = ui.label(wk!([key]), text, &tp).not_selectable().center().build();
	ui.add_child(row, text);
	ui.add_child(parent, row);
}
