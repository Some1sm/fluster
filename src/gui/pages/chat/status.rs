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
//! The line at the bottom of the window, and the list of transfers that belongs to it.

use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetKey, WidgetReaction,
	glam::{Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{Action, Connection, View, composer::shorten};
use crate::{
	call::Phase,
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon},
			label::Label,
		},
		text,
		theme::*,
	},
	net::{
		Command,
		transfers::{Direction, State, Transfer, TransferCommand, summary},
	},
};

pub const HEIGHT: f32 = 24.0;
const WIDTH: f32 = 420.0;

fn part(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	icon: Option<(PhosphorIcon, u32)>,
	text: &str,
) -> WidgetReaction {
	let theme = view.theme;
	let part = (ui.build_widget(key))
		.size_wh(HUG_ROUND, FILL)
		.flex_row(SPACING_1_5)
		.clickable()
		.build();
	if let Some((icon, color)) = icon {
		let icon = phosphor_icon(ui, wk!([key]), icon, 12.0, color).center().build();
		ui.add_child(part, icon);
	}
	let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
	let text = ui.label(wk!([key]), text, &tp).not_selectable().center().build();
	ui.add_child(part, text);
	part
}

pub fn bar(view: &View, ui: &mut UiContext) -> WidgetReaction {
	let theme = view.theme;
	let bar = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(HEIGHT))
		.pad_hv(SPACING_3, 0.0)
		.color(theme.background_primary)
		.border(
			theme.background_modifier_accent,
			Vec4::new(1.0, 0.0, 0.0, 0.0),
			Vec4::ZERO,
		)
		.clip_content()
		.build();

	let left = (ui.build_widget(wk!()))
		.size_wh(HUG_ROUND, FILL)
		.flex_row(SPACING_4)
		.build();
	let (text, color) = match view.chat.connection {
		Connection::Online => (t!("status.online"), theme.status_online),
		Connection::Connecting => (t!("chat.connecting"), theme.status_idle),
		Connection::Reconnecting => (t!("chat.reconnecting"), theme.status_idle),
		Connection::Offline => (t!("status.offline"), theme.status_danger),
	};
	let text = match view.chat.ping {
		Some(ping) if view.chat.connection == Connection::Online => format!("{text}  ·  {} ms", ping.as_millis()),
		_ => text.into_owned(),
	};
	let connection = part(view, ui, wk!(), Some((PhosphorIcon::Gauge, color)), &text);
	ui.add_child(left, connection);
	ui.add_child(bar, left);

	let right = (ui.build_widget(wk!()))
		.size_wh(HUG_ROUND, FILL)
		.flex_row(SPACING_4)
		.anchorigin(Anchor::CENTER_RIGHT)
		.build();
	if !view.chat.transfers.is_empty() {
		let (count, up, down) = summary(&view.chat.transfers);
		let failed = view
			.chat
			.transfers
			.iter()
			.filter(|t| matches!(t.state, State::Failed(_)))
			.count();
		let mut text = match count {
			0 => t!("status.no_transfers").into_owned(),
			1 => t!("status.one_transfer").into_owned(),
			_ => t!("status.transfers", count => count).into_owned(),
		};
		if up > 0.0 {
			text += &format!("  ↑ {}", text::speed(up));
		}
		if down > 0.0 {
			text += &format!("  ↓ {}", text::speed(down));
		}
		if failed > 0 {
			text += &format!("  ·  {}", t!("status.failed", count => failed));
		}
		let color = match () {
			_ if failed > 0 => theme.status_danger,
			_ if count > 0 => theme.brand_primary,
			_ => theme.text_tertiary,
		};
		let transfers = part(view, ui, wk!(), Some((PhosphorIcon::Swap, color)), &text);
		if transfers.l_clicked() {
			view.act(Action::ToggleTransfers);
		}
		ui.add_child(right, transfers);
	}
	if let Some(call) = &view.chat.calls.current {
		let name = view
			.store
			.channel(call.channel)
			.map(|channel| view.store.channel_name(channel));
		let (state, color) = match call.phase {
			Phase::Joining | Phase::Connecting => (t!("chat.connecting"), theme.status_idle),
			Phase::Connected => (t!("call.connected"), theme.status_online),
			Phase::Reconnecting => (t!("chat.reconnecting"), theme.status_idle),
		};
		let text = format!("{}  ·  {state}", name.unwrap_or_default());
		let call_part = part(view, ui, wk!(), Some((PhosphorIcon::SpeakerHigh, color)), &text);
		if call_part.l_clicked() {
			view.act(Action::GoTo(call.channel));
		}
		ui.add_child(right, call_part);
	}
	ui.add_child(bar, right);
	bar
}

/// All transfers, above the end of the line that they belong to.
pub fn transfers(view: &View, ui: &mut UiContext) -> WidgetReaction {
	let theme = view.theme;
	let all = &view.chat.transfers;
	let tell = |command: TransferCommand| view.act(Action::Tell(Box::new(Command::Transfer(command))));
	let height = (ui.viewport_size().y - 120.0).clamp(200.0, 460.0);
	let card = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), fixed(height))
		.flex_col(0.0)
		.color(theme.background_secondary)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
		.anchorigin(Anchor::BOTTOM_RIGHT)
		.pos(vec2(-SPACING_3, -HEIGHT - SPACING_2))
		.clip_content()
		.clickable()
		.build();
	let head = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(48.0))
		.pad_hv(SPACING_4, 0.0)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 1.0, 0.0),
			Vec4::ZERO,
		)
		.build();
	let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
	let title = ui.label(wk!(), &t!("transfers.title"), &tp).center_left().build();
	ui.add_child(head, title);
	let buttons = ui
		.build_widget(wk!())
		.size_hug_round()
		.flex_row(SPACING_1)
		.center_right()
		.build();
	let tool = |ui: &mut UiContext, key: WidgetKey, icon: Option<PhosphorIcon>, label: Option<&str>| {
		let button = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(icon)
			.label(label)
			.build(ui, theme, key);
		ui.add_child(buttons, button);
		button.l_clicked()
	};
	let is_busy = all.iter().any(|t| matches!(t.state, State::Waiting | State::Running));
	let is_paused = all.iter().any(|t| t.state == State::Paused);
	if is_busy && tool(ui, wk!(), Some(PhosphorIcon::Pause), None) {
		tell(TransferCommand::PauseAll(true));
	} else if !is_busy && is_paused && tool(ui, wk!(), Some(PhosphorIcon::Play), None) {
		tell(TransferCommand::PauseAll(false));
	}
	let has_old = all.iter().any(|t| t.state.is_over());
	if has_old && tool(ui, wk!(), None, Some(&t!("transfers.clear"))) {
		tell(TransferCommand::Clear);
	}
	if tool(ui, wk!(), Some(PhosphorIcon::X), None) {
		view.act(Action::ToggleTransfers);
	}
	ui.add_child(head, buttons);
	ui.add_child(card, head);

	let list = (ui.build_widget(wk!()))
		.size_fill()
		.flex_col(SPACING_1)
		.pad_all(SPACING_2)
		.clip_content()
		.scrollable()
		.build();
	if all.is_empty() {
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary).multiline();
		let holder = ui
			.build_widget(wk!())
			.size_wh(FILL, HUG_ROUND)
			.pad_all(SPACING_3)
			.build();
		let text = ui
			.label(wk!(), &t!("transfers.nothing"), &tp)
			.size_wh(FILL, HUG_ROUND)
			.build();
		ui.add_child(holder, text);
		ui.add_child(list, holder);
	}
	for transfer in all.iter().rev() {
		let row = transfer_row(view, ui, transfer);
		ui.add_child(list, row);
	}
	ui.add_child(card, list);
	card
}

fn transfer_row(view: &View, ui: &mut UiContext, transfer: &Transfer) -> WidgetReaction {
	let theme = view.theme;
	let key = wk!(transfer.id);
	let tell = |command: Command| view.act(Action::Tell(Box::new(command)));
	let row = (ui.build_widget(key))
		.size_wh(FILL, HUG_ROUND)
		.flex_row(SPACING_2_5)
		.pad_all(SPACING_2)
		.build();
	let icon = match transfer.direction {
		Direction::Up => PhosphorIcon::ArrowUp,
		Direction::Down => PhosphorIcon::ArrowDown,
	};
	let color = match transfer.state {
		State::Done => theme.status_online,
		State::Failed(_) => theme.status_danger,
		State::Running => theme.brand_primary,
		_ => theme.text_tertiary,
	};
	let icon = phosphor_icon(ui, wk!([key]), icon, 18.0, color).center().build();
	ui.add_child(row, icon);

	let column = (ui.build_widget(wk!([key])))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_1)
		.clip_content()
		.build();
	let tp = theme.tp_regular(FONT_SIZE_SM);
	let name = ui
		.label(wk!([key]), &shorten(&transfer.name), &tp)
		.not_selectable()
		.build();
	ui.add_child(column, name);
	let share = match transfer.size {
		0 => 0.0,
		size => (transfer.done as f64 / size as f64).clamp(0.0, 1.0) as f32,
	};
	if !transfer.state.is_over() {
		let track = (ui.build_widget(wk!([key])))
			.size_wh(FILL, fixed(4.0))
			.flex_row(0.0)
			.color(theme.background_tertiary_hover)
			.border_radius(Vec4::splat(2.0))
			.build();
		let filled = (ui.build_widget(wk!([key])))
			.size_wh(uing::prelude::fill_frac(share.max(0.001)), fixed(4.0))
			.color(color)
			.border_radius(Vec4::splat(2.0))
			.build();
		ui.add_child(track, filled);
		// The sizes are parts of all that share the line, so the rest needs something, too.
		let rest = (ui.build_widget(wk!([key])))
			.size_wh(uing::prelude::fill_frac((1.0 - share).max(0.001)), fixed(4.0))
			.build();
		ui.add_child(track, rest);
		ui.add_child(column, track);
	}
	let (done, size) = (text::file_size(transfer.done), text::file_size(transfer.size));
	let about = match &transfer.state {
		State::Running if transfer.size == 0 => done,
		State::Waiting => t!("transfers.waiting").into_owned(),
		State::Running if transfer.speed > 0.0 => {
			let left = transfer.size.saturating_sub(transfer.done) as f64 / transfer.speed;
			let left = match left as u64 {
				seconds @ 0..60 => format!("{seconds} s"),
				seconds @ 60..3600 => format!("{} min", seconds / 60),
				seconds => format!("{} h {} min", seconds / 3600, seconds / 60 % 60),
			};
			format!("{done} / {size}  ·  {}  ·  {left}", text::speed(transfer.speed))
		}
		State::Running => format!("{done} / {size}"),
		State::Paused => format!("{}  ·  {done} / {size}", t!("transfers.paused")),
		State::Done => format!("{}  ·  {size}", t!("transfers.done")),
		State::Failed(e) => e.clone(),
	};
	let tp = (theme.tp_regular(FONT_SIZE_XS))
		.color(match transfer.state {
			State::Failed(_) => theme.status_danger,
			_ => theme.text_tertiary,
		})
		.multiline();
	let about = ui.label(wk!([key]), &about, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(column, about);
	ui.add_child(row, column);

	let mut buttons = Vec::new();
	match &transfer.state {
		State::Waiting | State::Running => {
			buttons.push((
				PhosphorIcon::Pause,
				Command::Transfer(TransferCommand::Pause(transfer.id)),
			));
		}
		State::Paused => {
			buttons.push((
				PhosphorIcon::Play,
				Command::Transfer(TransferCommand::Resume(transfer.id)),
			));
		}
		State::Failed(_) => buttons.push((
			PhosphorIcon::ArrowClockwise,
			Command::Transfer(TransferCommand::Resume(transfer.id)),
		)),
		State::Done => {
			if let Some(path) = &transfer.path {
				buttons.push((PhosphorIcon::FolderOpen, Command::ShowInFolder(path.clone())));
			}
		}
	}
	buttons.push((PhosphorIcon::X, Command::Transfer(TransferCommand::Cancel(transfer.id))));
	for (i, (icon, command)) in buttons.into_iter().enumerate() {
		let button = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(icon))
			.anchorigin(Anchor::CENTER)
			.build(ui, theme, wk!([key], i));
		if button.l_clicked() {
			tell(command);
		}
		ui.add_child(row, button);
	}
	row
}
