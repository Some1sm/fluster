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
//! What there is to see of calls: who is in them, their pictures, and the buttons.

use rust_i18n::t;
use uing::{
	UiContext, WidgetDim, WidgetId, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::{Vec2, Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{Action, View, composer, details, messages, sidebar::user_avatar};
use crate::gui::components::label::Label;
use crate::{
	call::{Call, Phase, Problem},
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon},
		},
		text,
		theme::*,
		videos::Picture,
	},
	net::types::{Channel, VoiceState},
	voice::{Quality, Rating, Route, StreamId},
};

const GAP: f32 = SPACING_2;
/// How much of the page a call in a private conversation takes, above its messages.
const STRIP_HEIGHT: f32 = 360.0;

pub fn explain(problem: Problem) -> String {
	match problem {
		Problem::Refused(code) => match code.as_str() {
			"VOICE_PERMISSION_DENIED" => t!("call.refused.permission"),
			"VOICE_MEMBER_TIMED_OUT" => t!("call.refused.timed_out"),
			"VOICE_CHANNEL_FULL" => t!("call.refused.full"),
			"VOICE_CONNECTION_LIMIT_REACHED" => t!("call.refused.connections"),
			"VOICE_CAMERA_USER_LIMIT" => t!("call.refused.cameras"),
			"VOICE_UNCLAIMED_ACCOUNT" | "VOICE_ACCOUNT_VERIFICATION_REQUIRED" => t!("call.refused.unverified"),
			"VOICE_AGE_RESTRICTED" => t!("call.refused.age"),
			"VOICE_NOT_CONFIGURED" | "VOICE_TOKEN_FAILED" => t!("call.refused.no_server"),
			"VOICE_E2EE_REQUIRED" | "STAGE_CLIENT_UNSUPPORTED" => t!("call.unsupported"),
			_ => t!("call.refused.other", code => code),
		}
		.into_owned(),
		Problem::Unsupported => t!("call.unsupported").into_owned(),
		Problem::Ended(reason) => t!("call.ended", reason => reason).into_owned(),
		Problem::Camera(error) => t!("call.camera_failed", error => error).into_owned(),
		Problem::Screen(error) => t!("call.screen_failed", error => error).into_owned(),
		Problem::Other(problem) => problem,
	}
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
	Normal,
	/// Something is on that isn't always on.
	On,
	/// Something is off that is usually on, or it ends the call.
	Red,
}

fn round_button(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	icon: PhosphorIcon,
	look: Look,
	size: f32,
) -> WidgetReaction {
	let theme = view.theme;
	let (fill, hovered, color) = match look {
		Look::Normal => (
			theme.background_tertiary,
			theme.background_tertiary_hover,
			theme.text_primary,
		),
		Look::On => (theme.brand_primary, theme.brand_secondary, WHITE),
		Look::Red => (theme.button_danger_fill, theme.button_danger_active_fill, WHITE),
	};
	let colors = ButtonColors {
		regular: (fill, TRANSPARENT_BLACK),
		hovered: (hovered, TRANSPARENT_BLACK),
		pressed: (hovered, TRANSPARENT_BLACK),
	};
	let button = (ui.btn_box(key, colors))
		.size_fixed(size, size)
		.border_radius(Vec4::splat(size / 2.0))
		.build();
	let icon = (phosphor_icon(ui, wk!([key]), icon, (size * 0.5).round(), color))
		.center()
		.build();
	ui.add_child(button, icon);
	button
}

/// Everything that can be switched on and off in a call, and the button that ends it.
fn controls(view: &View, ui: &mut UiContext, key: WidgetKey, call: &Call, size: f32) -> WidgetReaction {
	let row = (ui.build_widget(key)).size_hug_round().flex_row(GAP).center().build();
	let calls = &view.chat.calls;
	let on = |is_on: bool| if is_on { Look::On } else { Look::Normal };
	let off = |is_off: bool| if is_off { Look::Red } else { Look::Normal };

	let microphone = match calls.is_muted() {
		true => PhosphorIcon::MicrophoneSlash,
		false => PhosphorIcon::Microphone,
	};
	let ear = match calls.is_deaf() {
		true => PhosphorIcon::EarSlash,
		false => PhosphorIcon::Ear,
	};
	let camera = match call.camera {
		true => PhosphorIcon::VideoCamera,
		false => PhosphorIcon::VideoCameraSlash,
	};
	let screen = match call.screen {
		true => Action::ToggleScreen,
		false => Action::OpenShare,
	};
	let buttons = [
		(microphone, off(calls.is_muted()), Action::ToggleMute),
		(ear, off(calls.is_deaf()), Action::ToggleDeaf),
		(camera, on(call.camera), Action::ToggleCamera),
		(PhosphorIcon::Monitor, on(call.screen), screen),
		(PhosphorIcon::PhoneDisconnect, Look::Red, Action::LeaveCall),
	];
	for (i, (icon, look, action)) in buttons.into_iter().enumerate() {
		let button = round_button(view, ui, wk!([key], i), icon, look, size);
		if button.l_clicked() {
			view.act(action);
		}
		ui.add_child(row, button);
	}
	row
}

/// The part of the sidebar that says that we're in a call, wherever we're looking.
pub fn panel(view: &View, ui: &mut UiContext) -> Option<WidgetReaction> {
	let theme = view.theme;
	let call = view.chat.calls.current.as_ref()?;

	let panel = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_2)
		.pad_hv(SPACING_4, SPACING_3)
		.border(
			theme.background_modifier_accent,
			Vec4::new(1.0, 0.0, 0.0, 0.0),
			Vec4::ZERO,
		)
		.clip_content()
		.build();
	{
		let place = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.flex_col(0.0)
			.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
			.clickable()
			.build();
		{
			let (status, color) = match call.phase {
				Phase::Joining | Phase::Connecting => (t!("chat.connecting"), theme.text_tertiary),
				Phase::Connected => (t!("call.connected"), theme.status_online),
				Phase::Reconnecting => (t!("chat.reconnecting"), theme.status_warning),
			};
			let tp = (theme.tp_regular(FONT_SIZE_SM))
				.color(color)
				.font_weight(FontWeight::SEMI_BOLD);
			let status = ui.label(wk!(), &status, &tp).not_selectable().build();
			ui.add_child(place, status);

			let name = (view.store.channel(call.channel)).map_or_else(String::new, |c| view.store.channel_name(c));
			let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
			let name = ui.label(wk!(), &name, &tp).not_selectable().build();
			ui.add_child(place, name);

			let sound = &view.chat.settings.sound;
			if sound.push_to_talk && !view.chat.calls.is_muted() {
				let (text, color) = match (view.chat.talk_key.is_held(), view.chat.talk_key_name()) {
					(true, _) => (t!("call.key_held"), theme.status_online),
					(false, Some(key)) => (t!("call.hold_key", key => key), theme.text_tertiary),
					(false, None) => (t!("call.no_key"), theme.text_tertiary),
				};
				let tp = theme.tp_regular(FONT_SIZE_XS).color(color);
				let text = ui.label(wk!(), &text, &tp).not_selectable().build();
				ui.add_child(place, text);
			}
		}
		// Next to other messages, the call can stay visible.
		if view.chat.channel != Some(call.channel) {
			let is_on = view.chat.settings.show_call_everywhere;
			let button = (ButtonBuilder::new())
				.style(match is_on {
					true => ButtonStyle::Secondary,
					false => ButtonStyle::GhostMuted,
				})
				.size(ButtonSize::Small)
				.icon_start(Some(PhosphorIcon::PictureInPicture))
				.anchorigin(uing::Anchor::TOP_RIGHT)
				.build(ui, theme, wk!());
			if button.l_clicked() {
				let mut settings = view.chat.settings.clone();
				settings.show_call_everywhere = !is_on;
				view.act(Action::ChangeSettings(Box::new(settings)));
			} else if place.l_clicked() {
				view.act(Action::OpenChannel(call.channel));
			}
			let head = ui.build_widget(wk!()).size_wh(FILL, HUG_ROUND).build();
			ui.add_child(head, place);
			ui.add_child(head, button);
			ui.add_child(panel, head);
		} else {
			ui.add_child(panel, place);
		}
		if call.phase == Phase::Connected {
			connection(view, ui, panel.id(), &call.quality);
		}

		let controls = controls(view, ui, wk!(), call, 34.0);
		ui.add_child(panel, controls);
	}
	Some(panel)
}

/// How good the connection is. A click shows all of it.
fn connection(view: &View, ui: &mut UiContext, panel: WidgetId, quality: &Quality) {
	let theme = view.theme;
	let ping = |ping: Option<f64>| match ping {
		Some(ping) => t!("connection.milliseconds", number => format!("{:.0}", ping.max(1.0))).into_owned(),
		None => "–".to_owned(),
	};
	let percent = |lost: Option<f64>| lost.map_or("–".to_owned(), |lost| format!("{lost:.1} %"));

	let (icon, color) = match quality.rating() {
		Rating::Good => (PhosphorIcon::CellSignalFull, theme.status_online),
		Rating::Medium => (PhosphorIcon::CellSignalMedium, theme.status_warning),
		Rating::Bad => (PhosphorIcon::CellSignalLow, theme.status_danger),
	};
	let row = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(20.0))
		.flex_row(SPACING_1_5)
		.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
		.clickable()
		.build();
	let icon = phosphor_icon(ui, wk!(), icon, 16.0, color).center().build();
	ui.add_child(row, icon);
	let summary = match quality.ping {
		Some(_) if quality.lost().is_none() => ping(quality.ping).into(),
		Some(_) => t!("connection.summary", ping => ping(quality.ping), lost => percent(quality.lost())),
		None => t!("connection.measuring"),
	};
	let color = if row.hovered() {
		theme.text_primary
	} else {
		theme.text_secondary
	};
	let tp = theme.tp_regular(FONT_SIZE_XS).color(color);
	let summary = ui.label(wk!(), &summary, &tp).not_selectable().center().build();
	ui.add_child(row, summary);
	let arrow = match view.chat.show_connection {
		true => PhosphorIcon::CaretUp,
		false => PhosphorIcon::CaretDown,
	};
	let arrow = phosphor_icon(ui, wk!(), arrow, 10.0, color).center().build();
	ui.add_child(row, arrow);
	if row.l_clicked() {
		view.act(Action::ToggleConnection);
	}
	ui.add_child(panel, row);
	if !view.chat.show_connection {
		return;
	}

	let route = match quality.route {
		Some(Route::Udp) => "UDP".into(),
		Some(Route::Tcp) => "TCP".into(),
		Some(Route::Relay) => t!("connection.relay"),
		None => "–".into(),
	};
	let details = [
		(t!("connection.ping"), ping(quality.ping)),
		(t!("connection.lost_in"), percent(quality.lost_in)),
		(t!("connection.lost_out"), percent(quality.lost_out)),
		(t!("connection.jitter"), ping(quality.jitter)),
		(t!("connection.download"), text::speed(quality.download)),
		(t!("connection.upload"), text::speed(quality.upload)),
		(t!("connection.route"), route.into_owned()),
		(
			t!("connection.chat_server"),
			ping(view.chat.ping.map(|ping| ping.as_secs_f64() * 1000.0)),
		),
	];
	let table = (ui.build_widget(wk!())).size_wh(FILL, HUG_ROUND).flex_col(2.0).build();
	for (i, (name, value)) in details.into_iter().enumerate() {
		let line = (ui.build_widget(wk!(i))).size_wh(FILL, fixed(18.0)).build();
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let name = ui.label(wk!(i), &name, &tp).center_left().build();
		ui.add_child(line, name);
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_primary);
		let value = ui.label(wk!(i), &value, &tp).center_right().build();
		ui.add_child(line, value);
		ui.add_child(table, line);
	}
	ui.add_child(panel, table);
}

/// Someone who is in a voice channel, below its name in the sidebar.
pub fn participant_row(view: &View, ui: &mut UiContext, key: WidgetKey, state: &VoiceState) -> WidgetReaction {
	let theme = view.theme;
	let name = view.store.user_name(state.guild_id, state.user_id);
	let is_speaking = is_speaking(view, state);

	let row = (ui.build_widget(key))
		.size_wh(FILL, fixed(28.0))
		.pad_trbl(0.0, SPACING_2, 0.0, SPACING_8)
		.clip_content()
		.clickable()
		.build();
	view.offer_menu(ui, &row, state.user_id);
	{
		let label = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.flex_row(SPACING_2)
			.center_left()
			.build();
		{
			let ring = (ui.build_widget(wk!([key])))
				.size_fixed(24.0, 24.0)
				.border_radius(Vec4::splat(12.0));
			let ring = match is_speaking {
				true => ring.color(theme.status_online).build(),
				false => ring.build(),
			};
			let picture = (ui.build_widget(wk!([key]))).size_fixed(20.0, 20.0).center().build();
			let avatar = user_avatar(view, ui, wk!([key]), state.user_id, name, 20.0);
			ui.add_child(picture, avatar);
			ui.add_child(ring, picture);
			ui.add_child(label, ring);

			let color = match is_speaking {
				true => theme.text_primary,
				false => theme.text_tertiary,
			};
			let tp = theme.tp_regular(FONT_SIZE_SM).color(color);
			let name = ui.label(wk!([key]), name, &tp).not_selectable().center().build();
			ui.add_child(label, name);
		}
		ui.add_child(row, label);

		let icons = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.flex_row(SPACING_1)
			.color(theme.background_secondary)
			.center_right()
			.build();
		let is_quiet = view.chat.settings.person(state.user_id).is_muted;
		let muted = is_quiet.then_some(PhosphorIcon::SpeakerSlash);
		for (i, icon) in muted.into_iter().chain(state_icons(state)).enumerate() {
			let icon = phosphor_icon(ui, wk!([key], i), icon, 14.0, theme.text_tertiary)
				.center()
				.build();
			ui.add_child(icons, icon);
		}
		ui.add_child(row, icons);
	}
	row
}

fn state_icons(state: &VoiceState) -> Vec<PhosphorIcon> {
	[
		(state.self_stream, PhosphorIcon::Monitor),
		(state.self_video, PhosphorIcon::VideoCamera),
		(state.mute || state.self_mute, PhosphorIcon::MicrophoneSlash),
		(state.deaf || state.self_deaf, PhosphorIcon::EarSlash),
	]
	.into_iter()
	.filter_map(|(is_shown, icon)| is_shown.then_some(icon))
	.collect()
}

fn is_speaking(view: &View, state: &VoiceState) -> bool {
	(view.chat.calls.current.as_ref()).is_some_and(|call| call.speaking.contains(&state.connection_id))
}

/// Above everything else while someone calls us.
pub fn incoming(view: &View, ui: &mut UiContext) -> Option<WidgetReaction> {
	let theme = view.theme;
	let channel = view.store.channel(view.store.incoming_call()?)?;
	if view.chat.calls.is_in(channel.id) {
		return None;
	}

	let banner = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.pad_hv(SPACING_4, SPACING_3)
		.color(theme.background_tertiary)
		.border(theme.status_online, Vec4::new(0.0, 0.0, 2.0, 0.0), Vec4::ZERO)
		.build();
	let row = (ui.build_widget(wk!()))
		.size_hug_round()
		.flex_row(SPACING_3)
		.center()
		.build();
	{
		let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
		let text = t!("call.incoming", name => view.store.channel_name(channel));
		let text = ui.label(wk!(), &text, &tp).center().build();
		ui.add_child(row, text);

		let answer = round_button(view, ui, wk!(), PhosphorIcon::Phone, Look::On, 36.0);
		if answer.l_clicked() {
			view.act(Action::Answer(channel.id));
		}
		ui.add_child(row, answer);

		let decline = round_button(view, ui, wk!(), PhosphorIcon::PhoneDisconnect, Look::Red, 36.0);
		if decline.l_clicked() {
			view.act(Action::Decline(channel.id));
		}
		ui.add_child(row, decline);
	}
	ui.add_child(banner, row);
	Some(banner)
}

/// The call of the open conversation, above its messages.
pub fn strip(view: &View, ui: &mut UiContext, channel: &Channel) -> Option<WidgetReaction> {
	if view.chat.calls.is_in(channel.id) {
		return Some(stage(view, ui, channel, fixed(STRIP_HEIGHT)));
	}
	if !view.store.has_call(channel.id) || view.store.incoming_call() == Some(channel.id) {
		return None;
	}

	let theme = view.theme;
	let banner = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.pad_hv(SPACING_4, SPACING_2)
		.color(theme.background_secondary)
		.build();
	let row = (ui.build_widget(wk!()))
		.size_hug_round()
		.flex_row(SPACING_3)
		.center_left()
		.build();
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary);
	let text = ui.label(wk!(), &t!("call.going_on"), &tp).center().build();
	ui.add_child(row, text);
	let join = (ButtonBuilder::new())
		.size(ButtonSize::Small)
		.icon_start(Some(PhosphorIcon::Phone))
		.label(Some(&t!("call.join")))
		.build(ui, theme, wk!());
	if join.l_clicked() {
		view.act(Action::Answer(channel.id));
	}
	ui.add_child(row, join);
	ui.add_child(banner, row);
	Some(banner)
}

/// The call that we're in, above the messages of another channel.
pub fn elsewhere(view: &View, ui: &mut UiContext) -> Option<WidgetReaction> {
	let call = view.chat.calls.current.as_ref()?;
	let channel = view.store.channel(call.channel)?;
	view.chat
		.settings
		.show_call_everywhere
		.then(|| stage(view, ui, channel, fixed(STRIP_HEIGHT)))
}

/// One of the boxes on the stage.
struct Tile<'a> {
	state: &'a VoiceState,
	stream: StreamId,
}

/// How wide the messages next to a call are.
pub const CHAT_WIDTH: f32 = 400.0;

/// What people write in a voice channel. Also returns the text input in it, like [`composer::composer`].
pub fn chat_panel(view: &View, ui: &mut UiContext, channel: &Channel) -> (WidgetReaction, (WidgetKey, uing::WidgetId)) {
	let theme = view.theme;
	let panel = (ui.build_widget(wk!()))
		.size_wh(fixed(CHAT_WIDTH), FILL)
		.flex_col(0.0)
		.color(theme.background_secondary_lighter)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 0.0, 1.0),
			Vec4::ZERO,
		)
		.clip_content()
		.build();
	details::tabs(view, ui, panel.id(), channel, None);
	let list = messages::message_list(view, ui, channel);
	ui.add_child(panel, list);
	let (footer, input) = composer::composer(view, ui, channel);
	ui.add_child(panel, footer);
	(panel, input)
}

pub fn stage(view: &View, ui: &mut UiContext, channel: &Channel, height: WidgetDim) -> WidgetReaction {
	let theme = view.theme;
	let call = (view.chat.calls.current.as_ref()).filter(|call| call.channel == channel.id);
	let stage = (ui.build_widget(wk!()))
		.size_wh(FILL, height)
		.flex_col(SPACING_3)
		.pad_all(SPACING_3)
		.color(theme.background_primary)
		.clip_content()
		.build();

	let states = view.store.in_voice(channel.id);
	let mut tiles = Vec::new();
	for state in &states {
		for is_screen in [true, false] {
			if is_screen && !state.self_stream {
				continue;
			}
			tiles.push(Tile {
				state,
				stream: StreamId {
					connection: state.connection_id.clone(),
					is_screen,
				},
			});
		}
	}
	// Screens first, because that's what everyone looks at.
	tiles.sort_by_key(|tile| !tile.stream.is_screen);
	if let Some(focused) = &view.chat.focused_tile
		&& call.is_some()
		&& tiles.iter().any(|tile| tile.stream == *focused)
	{
		tiles.retain(|tile| tile.stream == *focused);
	}

	let area_key = wk!();
	let area_size = (ui.widgets.get_from_key_hash(area_key.hash())).map(|widget| widget.solved_rect().size);
	let area = ui.build_widget(area_key).size_fill().clip_content().build();
	if tiles.is_empty() {
		let text = match call {
			Some(_) => t!("chat.connecting"),
			None => t!("call.nobody"),
		};
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
		let text = ui.label(wk!(), &text, &tp).center().build();
		ui.add_child(area, text);
	} else if let Some(size) = area_size.filter(|size| size.x > 0.0 && size.y > 0.0) {
		let (columns, width, height) = grid(tiles.len(), size.x, size.y);
		let rows = (ui.build_widget(wk!())).size_hug_round().flex_col(GAP).center().build();
		for (i, line) in tiles.chunks(columns).enumerate() {
			let row = (ui.build_widget(wk!(i)))
				.size_hug_round()
				.flex_row(GAP)
				.center()
				.build();
			for tile in line {
				let tile = tile_box(view, ui, tile, call, width, height);
				ui.add_child(row, tile);
			}
			ui.add_child(rows, row);
		}
		ui.add_child(area, rows);
	} else {
		// The size is known in the next frame.
		ui.request_next_frame();
	}
	ui.add_child(stage, area);

	let footer = match call {
		Some(call) => controls(view, ui, wk!(), call, 44.0),
		None => {
			let join = (ButtonBuilder::new())
				.icon_start(Some(PhosphorIcon::Phone))
				.label(Some(&t!("call.join")))
				.anchorigin(uing::Anchor::CENTER)
				.build(ui, theme, wk!());
			if join.l_clicked() {
				view.act(Action::JoinVoice(channel.id));
			}
			join
		}
	};
	ui.add_child(stage, footer);
	stage
}

/// How to fill a space with boxes that are as big as possible: the number of columns, and the size of each box.
fn grid(count: usize, width: f32, height: f32) -> (usize, f32, f32) {
	const SHAPE: f32 = 16.0 / 9.0;

	let size = |columns: usize| {
		let rows = count.div_ceil(columns);
		let max_width = (width - GAP * (columns - 1) as f32) / columns as f32;
		let max_height = (height - GAP * (rows - 1) as f32) / rows as f32;
		max_width.min(max_height * SHAPE).max(0.0)
	};
	let columns = (1..=count.max(1))
		.max_by(|a, b| size(*a).total_cmp(&size(*b)))
		.unwrap_or(1);
	let width = size(columns).floor();
	(columns, width, (width / SHAPE).floor())
}

fn tile_box(
	view: &View,
	ui: &mut UiContext,
	tile: &Tile,
	call: Option<&Call>,
	width: f32,
	height: f32,
) -> WidgetReaction {
	let theme = view.theme;
	let Tile { state, stream } = tile;
	let key = wk!([wk!(u8::from(stream.is_screen))], [&stream.connection]);
	let name = view.store.user_name(state.guild_id, state.user_id);
	let is_ours = call.is_some_and(|call| call.connection.as_ref() == Some(&stream.connection));
	let is_watching = call.is_some_and(|call| call.watching.contains(stream));

	// Inside of the border. In fullscreen it's already somewhere else.
	let inner = vec2(width - 4.0, height - 4.0);
	let picture = (call.filter(|call| call.streams.contains(stream) && !(is_ours && stream.is_screen)))
		.filter(|_| view.chat.fullscreen.as_ref() != Some(stream))
		.and_then(|_| view.videos.get(stream, inner * ui.scale_factor()));

	let speaking = !stream.is_screen && is_speaking(view, state);
	let border = if speaking {
		theme.status_online
	} else {
		TRANSPARENT_BLACK
	};
	let tile = (ui.build_widget(key))
		.size_fixed(width, height)
		.color(theme.background_tertiary)
		.border(border, Vec4::splat(2.0), Vec4::splat(RADIUS_LG))
		.clip_content()
		.clickable();
	let tile = match picture.is_some() {
		true => tile.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer).build(),
		false => tile.build(),
	};
	view.offer_menu(ui, &tile, state.user_id);
	if tile.l_clicked() && picture.is_some() {
		view.act(Action::FocusTile(stream.clone()));
	}

	if let Some(picture) = picture {
		let image = image(ui, wk!([key]), picture, inner);
		ui.add_child(tile, image);
	} else if stream.is_screen {
		let holder = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.flex_col(SPACING_2)
			.center()
			.build();
		let text = match (is_ours, is_watching) {
			(true, _) => t!("call.sharing"),
			(_, true) => t!("chat.loading"),
			_ => t!("call.shares_screen", name => name),
		};
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary);
		let text = ui.label(wk!([key]), &text, &tp).center().build();
		ui.add_child(holder, text);
		if is_ours {
			let sound = (ButtonBuilder::new())
				.style(ButtonStyle::Secondary)
				.size(ButtonSize::Small)
				.label(Some(&t!("share.change")))
				.anchorigin(uing::Anchor::CENTER)
				.build(ui, theme, wk!([key]));
			if sound.l_clicked() {
				view.act(Action::OpenShare);
			}
			ui.add_child(holder, sound);
		}
		if call.is_some() && !is_ours && !is_watching {
			let watch = (ButtonBuilder::new())
				.size(ButtonSize::Small)
				.icon_start(Some(PhosphorIcon::Eye))
				.label(Some(&t!("call.watch")))
				.anchorigin(uing::Anchor::CENTER)
				.build(ui, theme, wk!([key]));
			if watch.l_clicked() {
				view.act(Action::Watch(stream.clone()));
			}
			ui.add_child(holder, watch);
		}
		ui.add_child(tile, holder);
	} else {
		let size = (height * 0.45).clamp(16.0, 96.0).round();
		let holder = (ui.build_widget(wk!([key]))).size_fixed(size, size).center().build();
		let avatar = user_avatar(view, ui, wk!([key]), state.user_id, name, size);
		ui.add_child(holder, avatar);
		ui.add_child(tile, holder);
	}

	let corner = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.pad_all(SPACING_2)
		.bottom_left()
		.build();
	let label = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_1)
		.pad_hv(SPACING_2, 2.0)
		.color(0x000000a0)
		.border_radius(Vec4::splat(RADIUS_SM))
		.build();
	{
		let tp = theme.tp_regular(FONT_SIZE_XS).color(WHITE);
		let text = ui.label(wk!([key]), name, &tp).not_selectable().center().build();
		ui.add_child(label, text);
		let icons = match stream.is_screen {
			true => vec![PhosphorIcon::Monitor],
			false => state_icons(state),
		};
		let icons = icons
			.into_iter()
			.filter(|icon| stream.is_screen || !matches!(icon, PhosphorIcon::Monitor | PhosphorIcon::VideoCamera));
		for (i, icon) in icons.enumerate() {
			let icon = phosphor_icon(ui, wk!([key], i), icon, 12.0, WHITE).center().build();
			ui.add_child(label, icon);
		}
	}
	ui.add_child(corner, label);
	ui.add_child(tile, corner);

	if is_watching {
		let corner = (ui.build_widget(wk!([key])))
			.size_hug_round()
			.pad_all(SPACING_2)
			.flex_row(SPACING_2)
			.top_right()
			.build();
		if picture.is_some() {
			let bigger = (ButtonBuilder::new())
				.style(ButtonStyle::Secondary)
				.size(ButtonSize::Small)
				.icon_start(Some(PhosphorIcon::CornersOut))
				.build(ui, theme, wk!([key]));
			if bigger.l_clicked() {
				view.act(Action::Fullscreen(Some(stream.clone())));
			}
			ui.add_child(corner, bigger);
		}
		let stop = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::X))
			.build(ui, theme, wk!([key]));
		if stop.l_clicked() {
			view.act(Action::Watch(stream.clone()));
		}
		ui.add_child(corner, stop);
		ui.add_child(tile, corner);
	}
	tile
}

/// A picture that is as big as possible. The space is in units of the interface.
fn image(ui: &mut UiContext, key: WidgetKey, picture: Picture, space: Vec2) -> WidgetReaction {
	let scale = ui.scale_factor();
	let size = shown_size(vec2(picture.width as f32, picture.height as f32), space * scale) / scale;
	(ui.build_widget(key))
		.size_fixed(size.x, size.y)
		.center()
		.image(picture.texture)
		.build()
}

/// How many pixels to use for a picture. Making it just a bit bigger or smaller only makes text blurry, so then it stays
/// as it is.
fn shown_size(picture: Vec2, space: Vec2) -> Vec2 {
	let scale = (space / picture).min_element();
	match (1.0..1.1).contains(&scale) {
		true => picture,
		false => picture * scale,
	}
}

/// What the buttons on a stream are on. Otherwise they look like they're a part of the picture. The border is for
/// pictures that are as dark as this.
fn backdrop(ui: &mut UiContext, key: WidgetKey, radius: f32) -> WidgetReaction {
	(ui.build_widget(key))
		.size_hug_round()
		.pad_all(SPACING_2)
		.color(0x08090bb0)
		.border(0xffffff38, Vec4::splat(1.0), Vec4::splat(radius))
		.clickable()
		.build()
}

/// One stream that covers everything else.
pub fn fullscreen(view: &View, ui: &mut UiContext, stream: &StreamId) -> WidgetReaction {
	let cover = (ui.build_widget(wk!()))
		.size_fill()
		.color(0x000000ff)
		.clickable()
		.clip_content()
		.build();
	let space = ui.viewport_size();
	if let Some(picture) = view.videos.get(stream, space * ui.scale_factor()) {
		let image = image(ui, wk!(), picture, space);
		ui.add_child(cover, image);
	} else {
		let tp = view.theme.tp_regular(FONT_SIZE_SM).color(WHITE);
		let text = ui.label(wk!(), &t!("chat.loading"), &tp).center().build();
		ui.add_child(cover, text);
	}
	if view.chat.is_mouse_idle() {
		return cover;
	}
	// The buttons go away after a while, also if the picture stands still and nothing else would draw the window.
	ui.request_next_frame();

	let corner = (ui.build_widget(wk!()))
		.size_hug_round()
		.pad_all(SPACING_3)
		.top_right()
		.build();
	let smaller = (ButtonBuilder::new())
		.style(ButtonStyle::Secondary)
		.size(ButtonSize::Small)
		.icon_start(Some(PhosphorIcon::CornersIn))
		.build(ui, view.theme, wk!());
	if smaller.l_clicked() {
		view.act(Action::Fullscreen(None));
	}
	let back = backdrop(ui, wk!(), RADIUS_LG);
	ui.add_child(back, smaller);
	ui.add_child(corner, back);
	ui.add_child(cover, corner);

	if let Some(call) = &view.chat.calls.current {
		let bottom = (ui.build_widget(wk!()))
			.size_hug_round()
			.pad_all(SPACING_3)
			.anchorigin(uing::Anchor::BOTTOM_CENTER)
			.build();
		let controls = controls(view, ui, wk!(), call, 44.0);
		let back = backdrop(ui, wk!(), 44.0 / 2.0 + SPACING_2);
		ui.add_child(back, controls);
		ui.add_child(bottom, back);
		ui.add_child(cover, bottom);
	}
	cover
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn sizes() {
		let screen = vec2(2560.0, 1440.0);
		assert_eq!(shown_size(screen, screen), screen);
		assert_eq!(shown_size(screen, vec2(2700.0, 1500.0)), screen);
		assert_eq!(shown_size(screen, vec2(1280.0, 1000.0)), vec2(1280.0, 720.0));
		assert_eq!(shown_size(vec2(1280.0, 720.0), screen), screen);
	}

	#[test]
	fn grids() {
		assert_eq!(grid(1, 1600.0, 900.0), (1, 1600.0, 900.0));
		assert_eq!(grid(2, 1600.0, 450.0).0, 2);
		assert_eq!(grid(2, 400.0, 900.0).0, 1);
		assert_eq!(grid(4, 1600.0, 900.0).0, 2);
		for count in 1..30 {
			let (columns, width, height) = grid(count, 800.0, 500.0);
			let rows = count.div_ceil(columns) as f32;
			assert!(columns as f32 * (width + GAP) - GAP <= 800.0, "{count}");
			assert!(rows * (height + GAP) - GAP <= 500.0, "{count}");
			assert!(width > 50.0, "{count}");
		}
	}
}
