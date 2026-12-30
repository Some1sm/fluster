/*
 * Copyright (C) 2026 Speykious <speykious.dev>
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

use std::{cell::Cell, f32::consts::TAU};

use uing::{
	TextProps, UiContext, Widget, WidgetBuilder, WidgetKey,
	frienderer::{Color, DrawCommand, HyperQuad, Renderer},
	glam::{Vec2, Vec4, vec2},
};

use super::label::Label;
use crate::gui::theme::BLACK;

/// Subset of Phosphor Icons, only ones used within Fluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PhosphorIcon {
	ArrowBendUpLeft = 0xe024,
	ArrowClockwise = 0xe036,
	ArrowCounterClockwise = 0xe038,
	ArrowDown = 0xe03e,
	ArrowLeft = 0xe058,
	ArrowSquareOut = 0xe5de,
	ArrowUp = 0xe08e,
	Asterisk = 0xe0aa,
	At = 0xe0ac,
	Bell = 0xe0ce,
	BellRinging = 0xe5e8,
	BellSlash = 0xe0d4,
	BookmarkSimple = 0xe0ea,
	Boot = 0xecca,
	Browser = 0xe0f4,
	CaretDown = 0xe136,
	CaretLeft = 0xe138,
	CaretRight = 0xe13a,
	CaretUp = 0xe13c,
	CellSignalFull = 0xe142,
	CellSignalLow = 0xe146,
	CellSignalMedium = 0xe148,
	ChatCircle = 0xe168,
	Chats = 0xe17c,
	Check = 0xe182,
	Clock = 0xe19a,
	Code = 0xe1bc,
	CodeBlock = 0xeafe,
	Control = 0xeca6,
	Copy = 0xe1ca,
	CornersIn = 0xe1ce,
	CornersOut = 0xe1d0,
	Crown = 0xe614,
	DotsThree = 0xe1fe,
	DownloadSimple = 0xe20c,
	Ear = 0xe70c,
	EarSlash = 0xe70e,
	Eye = 0xe220,
	EyeSlash = 0xe224,
	File = 0xe230,
	FileCode = 0xe914,
	FilePdf = 0xe702,
	FileText = 0xe23a,
	FilmStrip = 0xe792,
	Folder = 0xe24a,
	FolderOpen = 0xe256,
	FolderPlus = 0xe258,
	Function = 0xebe4,
	FunnelSimple = 0xe268,
	Gauge = 0xe628,
	GearSix = 0xe272,
	Hash = 0xe2a2,
	Highlighter = 0xec76,
	Image = 0xe2ca,
	Info = 0xe2ce,
	Key = 0xe2d6,
	Keyboard = 0xe2d8,
	Link = 0xe2e2,
	List = 0xe2f0,
	ListBullets = 0xe2f2,
	ListChecks = 0xeadc,
	ListNumbers = 0xe2f6,
	MagnifyingGlass = 0xe30c,
	Megaphone = 0xe324,
	Microphone = 0xe326,
	MicrophoneSlash = 0xe328,
	Minus = 0xe32a,
	Monitor = 0xe32e,
	MusicNotes = 0xe340,
	Palette = 0xe6c8,
	PaperPlaneRight = 0xe396,
	Paperclip = 0xe39a,
	Pause = 0xe39e,
	PencilSimple = 0xe3b4,
	Phone = 0xe3b8,
	PhoneDisconnect = 0xe3bc,
	PictureInPicture = 0xe64c,
	Play = 0xe3d0,
	Plus = 0xe3d4,
	Prohibit = 0xe3de,
	PushPin = 0xe3e2,
	Question = 0xe3e8,
	Quotes = 0xe660,
	Robot = 0xe762,
	Shield = 0xe40a,
	SignOut = 0xe42a,
	SlidersHorizontal = 0xe434,
	SpeakerHigh = 0xe44a,
	SpeakerSlash = 0xe45a,
	Stop = 0xe46c,
	Swap = 0xe83c,
	Table = 0xe476,
	TextAa = 0xe6ee,
	TextAlignCenter = 0xe480,
	TextAlignRight = 0xe486,
	TextB = 0xe5be,
	TextH = 0xe6ba,
	TextItalic = 0xe5c0,
	TextStrikethrough = 0xe5c2,
	TextUnderline = 0xe5c4,
	Trash = 0xe4a6,
	Tray = 0xe4aa,
	TreeStructure = 0xe67c,
	UploadSimple = 0xe4c0,
	User = 0xe4c2,
	UserMinus = 0xe4ce,
	UserPlus = 0xe4d0,
	Users = 0xe4d6,
	VideoCamera = 0xe4da,
	VideoCameraSlash = 0xe4dc,
	WarningCircle = 0xe4e2,
	X = 0xe4f6,
}

/// An icon in the style that is easiest to recognise.
pub fn phosphor_icon(
	ui: &mut UiContext,
	key: WidgetKey,
	icon: PhosphorIcon,
	font_size: f32,
	color: Color,
) -> WidgetBuilder<'_> {
	match icon {
		// Filled, these are only a disc with a few lines in it.
		PhosphorIcon::MagnifyingGlass
		| PhosphorIcon::Check
		| PhosphorIcon::ArrowClockwise
		| PhosphorIcon::ArrowCounterClockwise
		| PhosphorIcon::ArrowDown
		| PhosphorIcon::ArrowLeft
		| PhosphorIcon::ArrowUp
		| PhosphorIcon::Asterisk
		| PhosphorIcon::At
		| PhosphorIcon::DotsThree
		| PhosphorIcon::Function
		| PhosphorIcon::Highlighter
		| PhosphorIcon::ListBullets
		| PhosphorIcon::ListChecks
		| PhosphorIcon::ListNumbers
		| PhosphorIcon::Minus
		| PhosphorIcon::Question
		| PhosphorIcon::Swap
		| PhosphorIcon::Table
		| PhosphorIcon::TextAa
		| PhosphorIcon::TextAlignCenter
		| PhosphorIcon::TextAlignRight
		| PhosphorIcon::TextH
		| PhosphorIcon::TreeStructure
		| PhosphorIcon::Paperclip
		| PhosphorIcon::Code
		| PhosphorIcon::CodeBlock
		| PhosphorIcon::Quotes
		| PhosphorIcon::TextB
		| PhosphorIcon::TextItalic
		| PhosphorIcon::TextStrikethrough
		| PhosphorIcon::TextUnderline => phosphor_icon_bold(ui, key, icon, font_size, color),
		_ => phosphor_icon_fill(ui, key, icon, font_size, color),
	}
}

pub fn phosphor_icon_fill(
	ui: &mut UiContext,
	key: WidgetKey,
	icon: PhosphorIcon,
	font_size: f32,
	color: Color,
) -> WidgetBuilder<'_> {
	let s = char::from_u32(icon as u32).unwrap().to_string();
	ui.label(key, &s, &tp_icon_fill(font_size).color(color))
		.not_selectable()
}

pub fn phosphor_icon_bold(
	ui: &mut UiContext,
	key: WidgetKey,
	icon: PhosphorIcon,
	font_size: f32,
	color: Color,
) -> WidgetBuilder<'_> {
	let s = char::from_u32(icon as u32).unwrap().to_string();
	ui.label(key, &s, &tp_icon_bold(font_size).color(color))
		.not_selectable()
}

pub const fn tp_icon_fill(font_size: f32) -> TextProps<'static> {
	TextProps {
		font_stack: "Phosphor-Fill",
		font_size,
		color: BLACK,
		..TextProps::new()
	}
}

pub const fn tp_icon_bold(font_size: f32) -> TextProps<'static> {
	TextProps {
		font_stack: "Phosphor-Bold",
		font_size,
		color: BLACK,
		..TextProps::new()
	}
}

pub fn loading_anim(ui: &mut UiContext, key: WidgetKey, size: f32, color: Color) -> WidgetBuilder<'_> {
	let anim_state = ui.use_state(key, || Cell::new(0_f32));
	anim_state.set((anim_state.get() + ui.dt()) % TAU);
	ui.request_next_frame(); // this element is constantly animated

	fn render_loading(ui: &UiContext, renderer: &mut Renderer, widget: &Widget) {
		let rect = widget.solved_rect();
		let center = rect.pos + 0.5 * rect.size;

		let circle_gap = rect.size.x / 20.0;
		let circle_size = (rect.size.x - 4.0 * circle_gap) / 3.0;
		let radius = Vec4::splat(circle_size / 2.0);
		let color = widget.props.color;

		let anim_state = ui.get_state::<Cell<f32>>(widget.key).unwrap();
		let t = anim_state.get() * 6.0;

		let amplitude = 4.0;
		let sin_offset = 0.4;

		let y = center.y - 0.5 * circle_size;
		let y1 = y - amplitude * ((1.0 + sin_offset) * t.sin() - sin_offset).max(0.0);
		let y2 = y - amplitude * ((1.0 + sin_offset) * t.cos() - sin_offset).max(0.0);
		let y3 = y - amplitude * ((1.0 + sin_offset) * -t.cos() - sin_offset).max(0.0);

		let x1 = center.x - 0.5 * circle_size;
		let x2 = x1 - (circle_gap + circle_size);
		let x3 = x1 + (circle_gap + circle_size);

		renderer.push_draw_commands(&[
			DrawCommand::Quad(HyperQuad {
				pos: vec2(x1, y1),
				size: Vec2::splat(circle_size),
				radius,
				color,
				..Default::default()
			}),
			DrawCommand::Quad(HyperQuad {
				pos: vec2(x2, y2),
				size: Vec2::splat(circle_size),
				radius,
				color,
				..Default::default()
			}),
			DrawCommand::Quad(HyperQuad {
				pos: vec2(x3, y3),
				size: Vec2::splat(circle_size),
				radius,
				color,
				..Default::default()
			}),
		]);
	}

	let mut element = (ui.build_widget(key))
		.size_fixed(size, size)
		.custom_render(render_loading);

	// Set color without activating the DRAW_BACKGROUND flag
	element.props_mut().color = color;

	element
}
