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
//! Everyone who can see the open channel, on the right.

use rust_i18n::t;
use uing::{
	UiContext, WidgetReaction,
	glam::Vec4,
	parley::FontWeight,
	prelude::{FILL, fixed},
	wk,
};

use super::{Action, View, settings::status_color, sidebar::user_avatar};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::PhosphorIcon,
			label::Label,
		},
		theme::*,
	},
	net::types::Id,
	store::{Guild, Listed, MemberList},
};

const WIDTH: f32 = 240.0;
const GROUP_HEIGHT: f32 = 40.0;
const PERSON_HEIGHT: f32 = 44.0;
const AVATAR_SIZE: f32 = 32.0;
/// What is drawn above and below the part that can be seen.
const OVERDRAW: f32 = 300.0;
/// The server sends this many places at a time.
const PAGE: u32 = 100;
/// It doesn't accept more pages at once than this.
const MAX_PAGES: u32 = 10;

/// Something in the list, and where.
#[derive(Debug, PartialEq)]
struct Row {
	place: u32,
	top: f32,
	/// The number of a group if this is its title.
	group: Option<usize>,
}

impl Row {
	fn height(&self) -> f32 {
		match self.group {
			Some(_) => GROUP_HEIGHT,
			None => PERSON_HEIGHT,
		}
	}
}

/// Everything between two heights. There can be thousands of people, so the others aren't even looked at.
fn rows_between(list: &MemberList, from: f32, to: f32) -> Vec<Row> {
	let mut rows = Vec::new();
	let (mut place, mut top) = (0, 0.0);
	for (number, group) in list.groups.iter().enumerate() {
		if top + GROUP_HEIGHT > from && top < to {
			rows.push(Row {
				place,
				top,
				group: Some(number),
			});
		}
		top += GROUP_HEIGHT;
		let first = (((from - top) / PERSON_HEIGHT).floor().max(0.0) as u32).min(group.count);
		let last = (((to - top) / PERSON_HEIGHT).ceil().max(0.0) as u32).min(group.count);
		rows.extend((first..last).map(|i| Row {
			place: place + 1 + i,
			top: top + i as f32 * PERSON_HEIGHT,
			group: None,
		}));
		place += 1 + group.count;
		top += group.count as f32 * PERSON_HEIGHT;
	}
	rows
}

fn height(list: &MemberList) -> f32 {
	(list.groups.iter())
		.map(|group| GROUP_HEIGHT + group.count as f32 * PERSON_HEIGHT)
		.sum()
}

/// The pages that these places are on.
fn pages(rows: &[Row]) -> Vec<(u32, u32)> {
	let first = rows.first().map_or(0, |row| row.place / PAGE);
	let last = rows.last().map_or(0, |row| row.place / PAGE);
	(first..=last.min(first + MAX_PAGES - 1))
		.map(|page| (page * PAGE, page * PAGE + PAGE - 1))
		.collect()
}

pub fn panel(view: &View, ui: &mut UiContext, guild: &Guild, channel: Id) -> WidgetReaction {
	let theme = view.theme;
	let panel = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), FILL)
		.color(theme.background_secondary)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 0.0, 1.0),
			Vec4::ZERO,
		)
		.clip_content()
		.build();

	let nobody = MemberList::default();
	let list = match view.store.member_list.channel == channel {
		true => &view.store.member_list,
		false => &nobody,
	};

	// Each channel has its own scroll position.
	let scroll_key = wk!(channel.0);
	let content_key = wk!([scroll_key]);
	let rect = |key: uing::WidgetKey| Some(ui.widgets.get_from_key_hash(key.hash())?.solved_rect());
	let (scrolled, visible) = match (rect(scroll_key), rect(content_key)) {
		(Some(area), Some(content)) if area.size.y > 0.0 => (area.pos.y - content.pos.y, area.size.y),
		_ => (0.0, 1000.0),
	};
	let rows = rows_between(list, scrolled - OVERDRAW, scrolled + visible + OVERDRAW);
	view.act_if_new_members(guild.id, channel, pages(&rows));

	let area = (ui.build_widget(scroll_key))
		.size_fill()
		.flex_col(0.0)
		.pad_hv(SPACING_2, 0.0)
		.clip_content()
		.scrollable()
		.build();
	let content = (ui.build_widget(content_key))
		.size_wh(FILL, fixed(height(list) + SPACING_3))
		.flex_col(0.0)
		.top_left()
		.build();
	let space = (ui.build_widget(wk!([content_key])))
		.size_wh(FILL, fixed(rows.first().map_or(0.0, |row| row.top)))
		.build();
	ui.add_child(content, space);
	for row in &rows {
		let widget = match row.group {
			Some(number) => group_title(view, ui, guild, list, number),
			None => person(view, ui, guild, row, list.people.get(&row.place)),
		};
		ui.add_child(content, widget);
	}
	// Whatever is left, so that the rows stay at the top.
	let end = rows.last().map_or(0.0, |row| row.top + row.height());
	let rest = (ui.build_widget(wk!([content_key])))
		.size_wh(FILL, fixed((height(list) + SPACING_3 - end).max(0.0)))
		.build();
	ui.add_child(content, rest);
	ui.add_child(area, content);
	ui.add_child(panel, area);
	panel
}

fn group_title(view: &View, ui: &mut UiContext, guild: &Guild, list: &MemberList, number: usize) -> WidgetReaction {
	let theme = view.theme;
	let group = &list.groups[number];
	let name = match group.id.as_str() {
		"online" => t!("members.online").into_owned(),
		"offline" => t!("members.offline").into_owned(),
		role => (guild.roles.iter())
			.find(|known| known.id.to_string() == role)
			.map_or_else(|| t!("members.role").into_owned(), |role| role.name.clone()),
	};
	let row = (ui.build_widget(wk!(number)))
		.size_wh(FILL, fixed(GROUP_HEIGHT))
		.pad_trbl(0.0, SPACING_2, SPACING_1_5, SPACING_2)
		.clip_content()
		.build();
	let tp = (theme.tp_regular(FONT_SIZE_XS))
		.color(theme.text_tertiary)
		.font_weight(FontWeight::SEMI_BOLD);
	let text = format!("{name} — {}", group.count);
	let text = (ui.label(wk!(number), &text, &tp))
		.not_selectable()
		.anchorigin(uing::Anchor::BOTTOM_LEFT)
		.build();
	ui.add_child(row, text);
	row
}

/// `listed` is missing while the server hasn't sent that part of the list.
fn person(view: &View, ui: &mut UiContext, guild: &Guild, row: &Row, listed: Option<&Listed>) -> WidgetReaction {
	let theme = view.theme;
	let key = wk!(row.place);
	let widget = (ui.build_widget(key))
		.size_wh(FILL, fixed(PERSON_HEIGHT))
		.pad_hv(SPACING_2, 0.0)
		.border_radius(Vec4::splat(RADIUS_MD))
		.clip_content()
		.clickable()
		.build();
	let Some(listed) = listed else {
		let circle = (ui.build_widget(wk!([key])))
			.size_wh(fixed(AVATAR_SIZE), fixed(AVATAR_SIZE))
			.color(theme.background_tertiary)
			.border_radius(Vec4::splat(AVATAR_SIZE / 2.0))
			.center_left()
			.build();
		ui.add_child(widget, circle);
		return widget;
	};
	view.offer_menu(ui, &widget, listed.user);
	let is_here = listed.status.is_some();
	let name = view.store.user_name(Some(guild.id), listed.user);

	let content = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_3)
		.center_left()
		.build();
	{
		let picture = (ui.build_widget(wk!([key])))
			.size_wh(fixed(AVATAR_SIZE), fixed(AVATAR_SIZE))
			.build();
		let avatar = user_avatar(view, ui, wk!([key]), listed.user, name, AVATAR_SIZE);
		ui.add_child(picture, avatar);
		if let Some(status) = listed.status {
			let dot = (ui.build_widget(wk!([key])))
				.size_wh(fixed(14.0), fixed(14.0))
				.color(status_color(theme, status))
				.border(theme.background_secondary, Vec4::splat(3.0), Vec4::splat(7.0))
				.anchorigin(uing::Anchor::BOTTOM_RIGHT)
				.build();
			ui.add_child(picture, dot);
		}
		ui.add_child(content, picture);

		let labels = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.flex_col(0.0)
			.center()
			.build();
		let color = match is_here {
			true => (view.store.user_color(Some(guild.id), listed.user))
				.map_or(theme.text_secondary, |rgb| (rgb << 8) | 0xff),
			false => theme.text_tertiary,
		};
		let tp = (theme.tp_regular(FONT_SIZE_SM))
			.color(color)
			.font_weight(FontWeight::MEDIUM);
		let name = ui.label(wk!([key]), name, &tp).not_selectable().build();
		ui.add_child(labels, name);
		if !listed.text.is_empty() {
			let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
			let text = ui.label(wk!([key]), &listed.text, &tp).not_selectable().build();
			ui.add_child(labels, text);
		}
		ui.add_child(content, labels);
	}
	ui.add_child(widget, content);

	// A bot doesn't read what people write to it.
	let is_bot = view.store.users.get(&listed.user).is_some_and(|user| user.bot);
	if widget.hovered() && listed.user != view.store.me.id && !is_bot {
		let write = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::ChatCircle))
			.anchorigin(uing::Anchor::CENTER_RIGHT)
			.build(ui, theme, wk!([key]));
		if write.l_clicked() {
			view.act(Action::OpenDm(listed.user));
		}
		ui.add_child(widget, write);
	}
	widget
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::net::types::MemberGroup;

	fn list(groups: &[u32]) -> MemberList {
		MemberList {
			groups: (groups.iter())
				.map(|count| MemberGroup {
					id: "online".into(),
					count: *count,
				})
				.collect(),
			..MemberList::default()
		}
	}

	#[test]
	fn visible_rows() {
		let places = |list: &MemberList, from: f32, to: f32| -> Vec<u32> {
			rows_between(list, from, to).iter().map(|row| row.place).collect()
		};
		let small = list(&[2, 1]);
		assert_eq!(height(&small), 2.0 * GROUP_HEIGHT + 3.0 * PERSON_HEIGHT);
		assert_eq!(places(&small, -100.0, 5000.0), [0, 1, 2, 3, 4]);
		assert_eq!(places(&small, 0.0, 10.0), [0]);
		assert_eq!(places(&small, GROUP_HEIGHT, GROUP_HEIGHT + 1.0), [1]);
		assert!(places(&list(&[]), 0.0, 100.0).is_empty());

		// They have to be right behind each other, wherever one looks.
		let big = list(&[3, 5000, 7]);
		for from in [0.0, 170.0, 100_000.0, height(&big) - 300.0] {
			let rows = rows_between(&big, from, from + 300.0);
			assert!(rows[0].top <= from && rows.len() <= 10);
			for pair in rows.windows(2) {
				assert_eq!(pair[1].place, pair[0].place + 1);
				assert_eq!(pair[1].top, pair[0].top + pair[0].height());
			}
		}
	}

	#[test]
	fn what_to_ask_for() {
		let row = |place| Row {
			place,
			top: 0.0,
			group: None,
		};
		assert_eq!(pages(&[]), [(0, 99)]);
		assert_eq!(pages(&[row(0), row(20)]), [(0, 99)]);
		assert_eq!(pages(&[row(195), row(210)]), [(100, 199), (200, 299)]);
	}
}
