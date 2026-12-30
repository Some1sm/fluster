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
//! Shows files without saving them: pictures, texts, PDFs, sounds and videos.

use std::{sync::Arc, time::Duration};

use rust_i18n::t;
use uing::{
	Anchor, TextProps, TextSpan, UiContext, WidgetFlags, WidgetId, WidgetKey, WidgetReaction,
	glam::{Vec2, Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{Action, ChatState, View, composer::shorten, files::file_icon, markup, messages::pictures};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon},
			label::Label,
			slider::slider,
		},
		highlight::Highlighter,
		images::{fit, thumbnail_url},
		text,
		theme::*,
	},
	net::{
		Command, NetHandle,
		transfers::TransferCommand,
		types::Id,
		viewer::{Content, Kind, Look},
	},
	settings::MAX_VOLUME,
	store::Store,
	voice::{Frames, MediaPlayer},
};

const LINE_HEIGHT: f32 = 20.0;
/// How wide a character of code is.
const CHARACTER: f32 = 8.45;
/// Longer lines are cut off. Nobody reads them, and they take forever to draw.
const LONGEST_LINE: usize = 2000;
/// The server doesn't make bigger pictures than this.
const LARGEST_PICTURE: f64 = 2048.0;
const MAX_ZOOM: f32 = 10.0;
const PAGE_WIDTH: f32 = 900.0;
const READING_WIDTH: f32 = 760.0;
/// How far the arrow keys go in a sound or a video.
const JUMP: Duration = Duration::from_secs(5);

/// Where a file is, and what it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
	pub channel: Id,
	pub message: Id,
	/// Nothing means the first one.
	pub attachment: Option<Id>,
	/// If it isn't one of the files, but something that a link in the message leads to.
	pub link: Option<Link>,
	pub name: String,
	pub size: u64,
	/// If it can be shown at all.
	pub kind: Option<Kind>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
	pub url: String,
	pub width: f64,
	pub height: f64,
}

enum Shown {
	Loading,
	Failed(String),
	Image {
		proxy_url: String,
		width: f64,
		height: f64,
		zoom: Zoom,
	},
	Text {
		text: String,
		lines: Vec<(String, Vec<TextSpan>)>,
		is_cut: bool,
		/// Markdown can be shown the way it's meant, or the way it was written.
		is_formatted: bool,
	},
	Pdf {
		pdf: Arc<Vec<u8>>,
		pages: u32,
		page: u32,
	},
	Media(Box<MediaPlayer>),
}

pub struct Viewer {
	/// Answers to earlier questions don't matter anymore.
	id: u64,
	source: Source,
	shown: Shown,
	/// Where the knob is while someone holds it, in tenths of a second.
	seeking: Option<u32>,
}

#[derive(Debug)]
pub enum ViewerAction {
	Close,
	Download,
	ToggleFormatted,
	CopyText,
	CopyPicture,
	/// Go this many pages forward.
	Turn(i32),
	/// To the next picture of the channel, or to the one before.
	Next(bool),
	Zoom(Zoom),
	Toggle,
	HoldKnob(u32),
	LetGo,
	Volume(u32),
}

/// The pictures of pages have addresses too, although nobody can download them.
const PAGE_ADDRESS: &str = "page:";

pub fn is_page(url: &str) -> bool {
	url.starts_with(PAGE_ADDRESS)
}

fn is_markdown(name: &str) -> bool {
	let name = name.to_lowercase();
	name.ends_with(".md") || name.ends_with(".markdown")
}

impl Viewer {
	fn page_url(&self, page: u32, width: u32) -> String {
		format!("{PAGE_ADDRESS}{}:{page}:{width}", self.id)
	}
}

impl ChatState {
	pub(super) fn look(&mut self, source: Source, net: &NetHandle) {
		let Some(kind) = source.kind else { return };
		self.last_look += 1;
		let id = self.last_look;
		let look = match &source.link {
			// There's nothing left to ask.
			Some(link) if kind == Kind::Image => {
				let shown = Shown::Image {
					proxy_url: link.url.clone(),
					width: link.width,
					height: link.height,
					zoom: Zoom::default(),
				};
				net.send(Command::StopLooking);
				self.viewer = Some(Viewer {
					id,
					source,
					shown,
					seeking: None,
				});
				return;
			}
			Some(link) => Look::Link { url: link.url.clone() },
			None => Look::File {
				channel: source.channel,
				message: source.message,
				attachment: source.attachment,
				kind,
			},
		};
		net.send(Command::Look(id, look));
		self.viewer = Some(Viewer {
			id,
			source,
			shown: Shown::Loading,
			seeking: None,
		});
	}

	pub fn close_viewer(&mut self, net: &NetHandle) {
		if self.viewer.take().is_some() {
			net.send(Command::StopLooking);
		}
	}

	/// Returns the picture of a page and its address, if it's one.
	pub fn on_looked(
		&mut self,
		id: u64,
		result: Result<Content, String>,
		net: &NetHandle,
	) -> Option<(String, crate::net::Image)> {
		let volume = self.settings.media_volume;
		let viewer = self.viewer.as_mut().filter(|viewer| viewer.id == id)?;
		viewer.shown = match result {
			Err(e) => Shown::Failed(e),
			Ok(Content::Image {
				proxy_url,
				width,
				height,
			}) => Shown::Image {
				proxy_url,
				width,
				height,
				zoom: Zoom::default(),
			},
			Ok(Content::Text { text, is_cut }) => {
				let name = viewer.source.name.to_lowercase();
				let language = name.rsplit_once('.').map_or(name.as_str(), |(_, end)| end);
				let mut highlighter = Highlighter::new(language);
				let lines = text.lines().map(|line| {
					let line: String = line.replace('\t', "    ").chars().take(LONGEST_LINE).collect();
					let spans = highlighter.line(&line);
					(line, spans)
				});
				Shown::Text {
					lines: lines.collect(),
					text,
					is_cut,
					is_formatted: is_markdown(&name),
				}
			}
			Ok(Content::Pdf { pdf, pages }) => Shown::Pdf { pdf, pages, page: 1 },
			Ok(Content::Page { page, image }) => {
				let url = viewer.page_url(page, image.width);
				return Some((url, image));
			}
			Ok(Content::Media(media)) => {
				let sound = self.settings.sound.clone();
				Shown::Media(Box::new(MediaPlayer::start(media, sound, volume, net.event_sender())))
			}
		};
		None
	}

	/// Something wanted to draw the page with this address.
	pub(super) fn draw_page(&self, url: &str, net: &NetHandle) {
		let numbers: Vec<u32> = url.split(':').skip(1).filter_map(|part| part.parse().ok()).collect();
		if let (Some(viewer), [id, page, width]) = (&self.viewer, &numbers[..])
			&& let Shown::Pdf { pdf, .. } = &viewer.shown
			&& u64::from(*id) == viewer.id
		{
			let (pdf, page, width) = (Arc::clone(pdf), *page, *width);
			net.send(Command::Look(viewer.id, Look::Page { pdf, page, width }));
		}
	}

	pub(super) fn viewer_frames(&self) -> Option<&Frames> {
		match &self.viewer.as_ref()?.shown {
			Shown::Media(player) => Some(&player.frames),
			_ => None,
		}
	}

	/// The arrow keys, and the ones that are next to each other on most keyboards.
	pub fn move_in_viewer(&mut self, is_forward: bool, store: &Store, net: &NetHandle) {
		let Some(viewer) = &mut self.viewer else { return };
		match &mut viewer.shown {
			Shown::Pdf { pages, page, .. } => {
				*page = match is_forward {
					true => (*page + 1).min(*pages),
					false => (*page - 1).max(1),
				};
			}
			Shown::Media(player) => {
				let now = player.position();
				let to = match is_forward {
					true => (now + JUMP).min(player.media.length),
					false => now.saturating_sub(JUMP),
				};
				player.seek(to);
			}
			Shown::Text { .. } => {}
			Shown::Image { .. } | Shown::Loading | Shown::Failed(_) => {
				if let Some(next) = neighbour(viewer, store, is_forward) {
					self.look(next, net);
				}
			}
		}
	}

	/// Copy the picture that is open. Returns whether there is one.
	pub fn copy_from_viewer(&self, net: &NetHandle) -> bool {
		let viewer = self.viewer.as_ref();
		let Some(viewer) = viewer.filter(|viewer| matches!(viewer.shown, Shown::Image { .. })) else {
			return false;
		};
		net.send(copy_picture(&viewer.source));
		true
	}

	pub fn toggle_media(&mut self) {
		if let Some(Viewer {
			shown: Shown::Media(player),
			..
		}) = &mut self.viewer
		{
			player.toggle();
		}
	}

	pub(super) fn act_on_viewer(&mut self, action: ViewerAction, store: &Store, net: &NetHandle, ui: &mut UiContext) {
		if let ViewerAction::Close = action {
			return self.close_viewer(net);
		}
		let Some(viewer) = &mut self.viewer else { return };
		if let ViewerAction::Next(is_forward) = action {
			if let Some(next) = neighbour(viewer, store, is_forward) {
				self.look(next, net);
			}
			return;
		}
		match (action, &mut viewer.shown) {
			(ViewerAction::Zoom(new), Shown::Image { zoom, .. }) => *zoom = new,
			(ViewerAction::Download, _) => net.send(download(&viewer.source)),
			(ViewerAction::ToggleFormatted, Shown::Text { is_formatted, .. }) => *is_formatted = !*is_formatted,
			(ViewerAction::CopyText, Shown::Text { text, .. }) => {
				if ui.copy_to_clipboard(text, false) {
					self.show_toast(t!("person.copied").into_owned(), net);
				}
			}
			(ViewerAction::CopyPicture, Shown::Image { .. }) => net.send(copy_picture(&viewer.source)),
			(ViewerAction::Turn(by), Shown::Pdf { pages, page, .. }) => {
				*page = page.saturating_add_signed(by).clamp(1, *pages);
			}
			(ViewerAction::Toggle, Shown::Media(player)) => player.toggle(),
			(ViewerAction::HoldKnob(place), _) => viewer.seeking = Some(place),
			(ViewerAction::LetGo, Shown::Media(player)) => {
				if let Some(place) = viewer.seeking.take() {
					player.seek(Duration::from_millis(u64::from(place) * 100));
				}
			}
			(ViewerAction::Volume(percent), Shown::Media(player)) => {
				player.set_volume(percent);
				let mut settings = self.settings.clone();
				settings.media_volume = percent;
				self.change_settings(settings);
			}
			_ => {}
		}
	}
}

/// The next picture or video of the same channel, from what is loaded of its messages.
fn neighbour(viewer: &Viewer, store: &Store, is_forward: bool) -> Option<Source> {
	let source = &viewer.source;
	let log = store.shown_log(source.channel)?;
	let all: Vec<Source> = log.messages.iter().flat_map(pictures).collect();
	let is_it = |other: &Source| {
		// The list of files doesn't know the number of the attachment.
		let is_same_file = source.attachment.is_none() || source.attachment == other.attachment;
		other.message == source.message && other.link == source.link && is_same_file
	};
	let at = all.iter().position(is_it)?;
	let to = if is_forward { at + 1 } else { at.checked_sub(1)? };
	all.into_iter().nth(to)
}

pub fn copy_picture(source: &Source) -> Command {
	Command::CopyPicture {
		channel: source.channel,
		message: source.message,
		attachment: source.attachment,
		link: source.link.as_ref().map(|link| link.url.clone()),
	}
}

pub fn download(source: &Source) -> Command {
	Command::Transfer(TransferCommand::Download {
		channel: source.channel,
		message: source.message,
		attachment: source.attachment,
		link: source.link.as_ref().map(|link| link.url.clone()),
		name: source.name.clone(),
		size: source.size,
	})
}

/// In front of everything else.
pub fn overlay(view: &View, ui: &mut UiContext, viewer: &Viewer) -> WidgetReaction {
	let theme = view.theme;
	let act = |action: ViewerAction| view.act(Action::Viewer(action));
	let cover = (ui.build_widget(wk!()))
		.size_fill()
		.color(0x08090be8)
		.flex_col(0.0)
		.clickable()
		.build();

	let bar = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(LAYOUT_HEADER_HEIGHT))
		.pad_hv(SPACING_4, 0.0)
		.color(theme.background_secondary)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 1.0, 0.0),
			Vec4::ZERO,
		)
		.clickable()
		.build();
	let title = ui
		.build_widget(wk!())
		.size_hug_round()
		.flex_row(SPACING_2_5)
		.center_left()
		.build();
	let icon = file_icon(&viewer.source.name, None);
	let icon = phosphor_icon(ui, wk!(), icon, 20.0, theme.text_secondary)
		.center()
		.build();
	ui.add_child(title, icon);
	let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
	let name = ui.label(wk!(), &shorten(&viewer.source.name), &tp).center().build();
	ui.add_child(title, name);
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
	if viewer.source.size > 0 {
		let size = ui
			.label(wk!(), &text::file_size(viewer.source.size), &tp)
			.center()
			.build();
		ui.add_child(title, size);
	}
	ui.add_child(bar, title);

	let buttons = ui
		.build_widget(wk!())
		.size_hug_round()
		.flex_row(SPACING_2)
		.center_right()
		.build();
	let tool = |ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, label: Option<&str>| {
		let button = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(icon))
			.label(label)
			.build(ui, theme, key);
		ui.add_child(buttons, button);
		button.l_clicked()
	};
	if let Shown::Text { is_formatted, .. } = &viewer.shown {
		if is_markdown(&viewer.source.name) {
			let (icon, label) = match is_formatted {
				true => (PhosphorIcon::Code, t!("viewer.as_written")),
				false => (PhosphorIcon::TextAa, t!("viewer.formatted")),
			};
			if tool(ui, wk!(), icon, Some(&label)) {
				act(ViewerAction::ToggleFormatted);
			}
		}
		if tool(ui, wk!(), PhosphorIcon::Copy, Some(&t!("viewer.copy"))) {
			act(ViewerAction::CopyText);
		}
	}
	if let Shown::Image { .. } = &viewer.shown
		&& tool(ui, wk!(), PhosphorIcon::Copy, Some(&t!("viewer.copy_picture")))
	{
		act(ViewerAction::CopyPicture);
	}
	if let Shown::Pdf { pages, page, .. } = &viewer.shown {
		if tool(ui, wk!(), PhosphorIcon::CaretLeft, None) {
			act(ViewerAction::Turn(-1));
		}
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary);
		let place = ui.label(wk!(), &format!("{page} / {pages}"), &tp).center().build();
		ui.add_child(buttons, place);
		if tool(ui, wk!(), PhosphorIcon::CaretRight, None) {
			act(ViewerAction::Turn(1));
		}
	}
	if matches!(viewer.source.kind, Some(Kind::Image | Kind::Media)) {
		for (i, icon) in [PhosphorIcon::CaretLeft, PhosphorIcon::CaretRight]
			.into_iter()
			.enumerate()
		{
			let is_forward = i == 1;
			if neighbour(viewer, view.store, is_forward).is_some() && tool(ui, wk!(i), icon, None) {
				act(ViewerAction::Next(is_forward));
			}
		}
	}
	if tool(ui, wk!(), PhosphorIcon::DownloadSimple, Some(&t!("files.download"))) {
		act(ViewerAction::Download);
	}
	if tool(ui, wk!(), PhosphorIcon::X, None) {
		act(ViewerAction::Close);
	}
	ui.add_child(bar, buttons);
	ui.add_child(cover, bar);
	// The usual place for it is behind this.
	super::toast(view, ui, wk!(), cover.id());

	let area_key = wk!();
	let space = (ui.widgets.get_from_key_hash(area_key.hash()))
		.map(|widget| widget.solved_rect().size)
		.filter(|size| size.x > 0.0 && size.y > 0.0);
	let area = (ui.build_widget(area_key)).size_fill().clip_content().build();
	let mut is_on_picture = false;
	if let Some(space) = space {
		is_on_picture = content(view, ui, viewer, area.id(), space);
	} else {
		ui.request_next_frame();
	}
	ui.add_child(cover, area);

	// A click next to a picture closes it, but not one on something that belongs to it.
	let is_picture = matches!(viewer.shown, Shown::Image { .. } | Shown::Failed(_));
	if cover.l_clicked() && !bar.l_clicked() && !is_on_picture && is_picture {
		act(ViewerAction::Close);
	}
	cover
}

/// Returns whether the mouse is on a picture.
fn content(view: &View, ui: &mut UiContext, viewer: &Viewer, area: WidgetId, space: Vec2) -> bool {
	let theme = view.theme;
	let note = |ui: &mut UiContext, text: &str| {
		let tp = theme.tp_regular(FONT_SIZE_MD).color(theme.text_secondary);
		let note = ui.label(wk!(), text, &tp).center().build();
		ui.add_child(area, note);
	};
	match &viewer.shown {
		Shown::Loading => note(ui, &t!("chat.loading")),
		Shown::Failed(problem) => note(ui, problem),
		Shown::Image {
			proxy_url,
			width,
			height,
			zoom,
		} => {
			let margin = 2.0 * SPACING_4;
			let most = space - margin;
			let full = (*width, *height);
			let Some(fitting) = fit(full.0, full.1, most.x.into(), most.y.into()) else {
				return false;
			};
			let address = |(width, height): (f32, f32)| {
				let scale = ui.scale_factor().min(LARGEST_PICTURE as f32 / width.max(height));
				thumbnail_url(proxy_url, (width * scale).round(), (height * scale).round())
			};
			let small = view.images.get(&address(fitting));
			// Until the better one is there, the small one is good enough.
			let image = match zoom.scale > 1.0 {
				true => view.images.get(&address((full.0 as f32, full.1 as f32))).or(small),
				false => small,
			};
			let Some(image) = image else {
				note(ui, &t!("chat.loading"));
				return false;
			};

			let fitting = vec2(fitting.0, fitting.1);
			let size = fitting * zoom.scale;
			let cursor = match zoom.scale > 1.0 {
				true => CursorIcon::ZoomOut,
				false => CursorIcon::ZoomIn,
			};
			let picture = (ui.build_widget(wk!()))
				.size_fixed(size.x, size.y)
				.center()
				.pos(zoom.offset)
				.image(image)
				.cursor_icons(cursor, CursorIcon::Grabbing)
				// Dragging it isn't a click.
				.add_flags(WidgetFlags::BYPASS_ACT_ON_PRESS)
				.clickable()
				.build();
			ui.add_child(area, picture);

			let mouse = ui.mouse();
			let rect = ui.widgets[area].solved_rect();
			let place = mouse.pos - rect.pos - rect.size / 2.0;
			let act = |zoom: Zoom| view.act(Action::Viewer(ViewerAction::Zoom(zoom)));
			if picture.l_clicked() {
				act(match zoom.scale > 1.0 {
					true => Zoom::default(),
					false => zoom.to(enlarged(full.0 as f32, fitting.x), place, fitting, space),
				});
			} else if mouse.is_scrolling() && place.abs().cmplt(rect.size / 2.0).all() {
				let step = (mouse.scroll_delta.0.y / 200.0).clamp(-0.3, 0.3).exp();
				act(zoom.to(zoom.scale * step, place, fitting, space));
			} else if picture.l_pressed() {
				act(Zoom {
					grabbed_at: zoom.offset,
					..*zoom
				});
			} else if picture.l_held() {
				let offset = zoom.grabbed_at + mouse.offset_from_start_press_pos();
				let offset = within(offset, size, space);
				if offset != zoom.offset {
					act(Zoom { offset, ..*zoom });
				}
			}
			return picture.hovered();
		}
		Shown::Text {
			text,
			lines,
			is_cut,
			is_formatted,
		} => {
			if *is_formatted {
				formatted(view, ui, viewer, area, text, space);
			} else {
				code(view, ui, viewer, area, lines, space);
			}
			if *is_cut {
				let chip = (ui.build_widget(wk!()))
					.size_hug_round()
					.pad_hv(SPACING_3, SPACING_1)
					.color(theme.background_tertiary)
					.border_radius(Vec4::splat(RADIUS_LG))
					.anchorigin(Anchor::BOTTOM_CENTER)
					.build();
				let tp = theme.tp_regular(FONT_SIZE_SM);
				let text = ui.label(wk!(), &t!("viewer.cut"), &tp).build();
				ui.add_child(chip, text);
				ui.add_child(area, chip);
			}
		}
		Shown::Pdf { page, .. } => {
			let width = PAGE_WIDTH.min(space.x - 2.0 * SPACING_4);
			// Not every small change of the window needs a new picture.
			let pixels = ((width * ui.scale_factor()) / 100.0).round().clamp(4.0, 20.0) as u32 * 100;
			// Another page starts at its top.
			let key = wk!([wk!(viewer.id)], *page);
			match view.images.get(&viewer.page_url(*page, pixels)) {
				Some(image) => {
					let size = ui.image_size(image).as_vec2();
					let list = (ui.build_widget(key)).size_fill().clip_content().scrollable().build();
					let holder = (ui.build_widget(wk!([key])))
						.size_wh(FILL, HUG_ROUND)
						.pad_hv(0.0, SPACING_4)
						.build();
					let picture = (ui.build_widget(wk!([key])))
						.size_fixed(width, width * size.y / size.x.max(1.0))
						.anchorigin(Anchor::TOP_CENTER)
						.image(image)
						.build();
					ui.add_child(holder, picture);
					ui.add_child(list, holder);
					ui.add_child(area, list);
				}
				None => note(ui, &t!("chat.loading")),
			}
		}
		Shown::Media(player) => media(view, ui, viewer, player, area, space),
	}
	false
}

/// Markdown the way it's meant.
fn formatted(view: &View, ui: &mut UiContext, viewer: &Viewer, area: WidgetId, text: &str, space: Vec2) {
	let theme = view.theme;
	let list = (ui.build_widget(wk!(viewer.id)))
		.size_fill()
		.pad_all(SPACING_4)
		.clip_content()
		.scrollable()
		.build();
	let page = (ui.build_widget(wk!()))
		.size_wh(fixed(READING_WIDTH.min(space.x - 2.0 * SPACING_4)), HUG_ROUND)
		.flex_col(SPACING_2)
		.pad_all(SPACING_8)
		.color(theme.background_secondary_lighter)
		.border_radius(Vec4::splat(RADIUS_LG))
		.anchorigin(Anchor::TOP_CENTER)
		.build();
	markup::draw(view, ui, wk!(), page.id(), text, None);
	ui.add_child(list, page);
	ui.add_child(area, list);
}

/// Only the lines on the screen are really there.
fn code(
	view: &View,
	ui: &mut UiContext,
	viewer: &Viewer,
	area: WidgetId,
	lines: &[(String, Vec<TextSpan>)],
	space: Vec2,
) {
	let theme = view.theme;
	let list_key = wk!(viewer.id);
	let content_key = wk!([list_key]);
	let rect = |key: WidgetKey| Some(ui.widgets.get_from_key_hash(key.hash())?.solved_rect().pos.y);
	let first = match (rect(list_key), rect(content_key)) {
		(Some(list), Some(content)) => ((list - content) / LINE_HEIGHT).max(0.0) as usize,
		_ => 0,
	};
	let count = (space.y / LINE_HEIGHT) as usize + 2;
	let numbers = lines.len().to_string().len() as f32 * CHARACTER + SPACING_4;
	let longest = lines.iter().map(|(line, _)| line.chars().count()).max().unwrap_or(0) as f32;
	let width = (numbers + longest * CHARACTER + SPACING_8).max(space.x - 2.0 * SPACING_4);

	let list = (ui.build_widget(list_key))
		.size_fill()
		.color(theme.bg_code_block)
		.pad_all(SPACING_4)
		.clip_content()
		.scrollable()
		.build();
	let content = (ui.build_widget(content_key))
		.size_fixed(width, lines.len() as f32 * LINE_HEIGHT)
		.build();
	let tp = TextProps::default_mono(FONT_SIZE_SM);
	let shown = lines.iter().enumerate().skip(first.saturating_sub(2)).take(count + 4);
	for (i, (line, spans)) in shown {
		let row = (ui.build_widget(wk!([content_key], i)))
			.size_fixed(width, LINE_HEIGHT)
			.pos(vec2(0.0, i as f32 * LINE_HEIGHT))
			.build();
		let number = (ui.label(
			wk!([content_key], i),
			&(i + 1).to_string(),
			&tp.clone().color(theme.text_tertiary_muted),
		))
		.not_selectable()
		.build();
		ui.add_child(row, number);
		if !line.is_empty() {
			let mut tp = tp.clone().color(theme.text_code);
			tp.spans = spans;
			let line = (ui.label(wk!([content_key], i), line, &tp))
				.pos(vec2(numbers, 0.0))
				.build();
			ui.add_child(row, line);
		}
		ui.add_child(content, row);
	}
	ui.add_child(list, content);
	ui.add_child(area, list);
}

pub fn clock(time: Duration) -> String {
	let seconds = time.as_secs();
	match seconds / 3600 {
		0 => format!("{}:{:02}", seconds / 60, seconds % 60),
		hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
	}
}

fn media(view: &View, ui: &mut UiContext, viewer: &Viewer, player: &MediaPlayer, area: WidgetId, space: Vec2) {
	const CONTROLS: f32 = 72.0;
	const VOLUME_WIDTH: f32 = 110.0;

	let theme = view.theme;
	let act = |action: ViewerAction| view.act(Action::Viewer(action));
	let stage = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(space.y - CONTROLS))
		.clickable()
		.clip_content()
		.build();
	if player.media.picture.is_some() {
		let most = space - vec2(2.0 * SPACING_4, CONTROLS + 2.0 * SPACING_4);
		if let Some(picture) = view.videos.get(&MediaPlayer::stream(), most * ui.scale_factor())
			&& let Some((width, height)) = fit_up(vec2(picture.width as f32, picture.height as f32), most)
		{
			let image = (ui.build_widget(wk!()))
				.size_fixed(width, height)
				.center()
				.image(picture.texture)
				.build();
			ui.add_child(stage, image);
		}
	} else {
		let column = ui
			.build_widget(wk!())
			.size_hug_round()
			.flex_col(SPACING_4)
			.center()
			.build();
		let icon = phosphor_icon(ui, wk!(), PhosphorIcon::MusicNotes, 96.0, theme.brand_primary);
		let icon = icon.anchorigin(Anchor::CENTER).build();
		ui.add_child(column, icon);
		let tp = theme.tp_regular(18.0);
		let name = (ui.label(wk!(), &viewer.source.name, &tp))
			.anchorigin(Anchor::CENTER)
			.build();
		ui.add_child(column, name);
		ui.add_child(stage, column);
	}
	if let Some(problem) = player.problem() {
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.status_danger);
		let text = (ui.label(wk!(), &problem, &tp))
			.anchorigin(Anchor::BOTTOM_CENTER)
			.build();
		ui.add_child(stage, text);
	}
	if stage.l_clicked() {
		act(ViewerAction::Toggle);
	}
	ui.add_child(area, stage);

	let bar = (ui.build_widget(wk!()))
		.size_wh(FILL, fixed(CONTROLS))
		.color(theme.background_secondary)
		.clickable()
		.anchorigin(Anchor::BOTTOM_LEFT)
		.build();
	let row = ui
		.build_widget(wk!())
		.size_hug_round()
		.flex_row(SPACING_4)
		.center()
		.build();
	let toggle = (ButtonBuilder::new())
		.icon_start(Some(match player.is_playing() {
			true => PhosphorIcon::Pause,
			false => PhosphorIcon::Play,
		}))
		.anchorigin(Anchor::CENTER)
		.build(ui, theme, wk!());
	if toggle.l_clicked() {
		act(ViewerAction::Toggle);
	}
	ui.add_child(row, toggle);

	let length = (player.media.length.as_millis() / 100).clamp(1, 1 << 24) as u32;
	let now = (player.position().as_millis() / 100).min(length.into()) as u32;
	let mut place = viewer.seeking.unwrap_or(now);
	let shown = Duration::from_millis(u64::from(place) * 100);
	let tp = TextProps::default_mono(FONT_SIZE_XS).color(theme.text_secondary);
	let label = ui.label(wk!(), &clock(shown), &tp).not_selectable().center().build();
	ui.add_child(row, label);
	let width = (space.x - 420.0).clamp(80.0, 900.0);
	let holder = ui.build_widget(wk!()).size_hug_round().center().build();
	let knob = slider(ui, theme, wk!(), width, &mut place, (0, length), 1);
	ui.add_child(holder, knob);
	ui.add_child(row, holder);
	if knob.l_held() {
		act(ViewerAction::HoldKnob(place));
	} else if viewer.seeking.is_some() {
		act(ViewerAction::LetGo);
	}
	let label = ui
		.label(wk!(), &clock(player.media.length), &tp)
		.not_selectable()
		.center()
		.build();
	ui.add_child(row, label);

	if player.media.has_sound {
		let volume = view.chat.settings.media_volume;
		let icon = match volume {
			0 => PhosphorIcon::SpeakerSlash,
			_ => PhosphorIcon::SpeakerHigh,
		};
		let icon = phosphor_icon(ui, wk!(), icon, 18.0, theme.text_secondary)
			.center()
			.build();
		ui.add_child(row, icon);
		let mut new = volume;
		let holder = ui.build_widget(wk!()).size_hug_round().center().build();
		let knob = slider(ui, theme, wk!(), VOLUME_WIDTH, &mut new, (0, MAX_VOLUME), 5);
		ui.add_child(holder, knob);
		ui.add_child(row, holder);
		if new != volume {
			act(ViewerAction::Volume(new));
		}
	}
	ui.add_child(bar, row);
	ui.add_child(area, bar);
}

/// How a picture is looked at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
	/// 1 if it fits into the window.
	scale: f32,
	/// How far its middle is from the middle of the window.
	offset: Vec2,
	/// Where that was when the mouse took it.
	grabbed_at: Vec2,
}

impl Default for Zoom {
	fn default() -> Self {
		Self {
			scale: 1.0,
			offset: Vec2::ZERO,
			grabbed_at: Vec2::ZERO,
		}
	}
}

impl Zoom {
	/// Make the picture bigger or smaller, while what is at a place stays there.
	fn to(self, scale: f32, place: Vec2, fitting: Vec2, space: Vec2) -> Self {
		let scale = scale.clamp(1.0, MAX_ZOOM);
		let offset = place - (place - self.offset) * (scale / self.scale);
		let offset = within(offset, fitting * scale, space);
		Self {
			scale,
			offset,
			grabbed_at: offset,
		}
	}
}

/// Pictures that are bigger than the window can be moved until their edge is there, and others stay in the middle.
fn within(offset: Vec2, size: Vec2, space: Vec2) -> Vec2 {
	let most = ((size - space) / 2.0).max(Vec2::ZERO);
	offset.clamp(-most, most)
}

/// How much bigger a click makes it: all of its pixels, or twice as big if that isn't much more than what fits.
fn enlarged(full: f32, fitting: f32) -> f32 {
	let scale = full / fitting;
	if scale > 1.5 { scale } else { 2.0 }
}

/// Small videos are made bigger, but not so much that there's nothing but blocks.
fn fit_up(picture: Vec2, space: Vec2) -> Option<(f32, f32)> {
	let scale = (space / picture).min_element().min(3.0);
	(picture.min_element() > 0.0 && scale > 0.0).then(|| (picture.x * scale, picture.y * scale))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn clocks() {
		assert_eq!(clock(Duration::from_secs(65)), "1:05");
		assert_eq!(clock(Duration::from_secs(3 * 3600 + 7)), "3:00:07");
	}

	#[test]
	fn zooming() {
		assert_eq!(enlarged(1600.0, 800.0), 2.0);
		assert_eq!(enlarged(8000.0, 800.0), 10.0);
		assert_eq!(enlarged(100.0, 100.0), 2.0);

		let (fitting, space) = (vec2(400.0, 200.0), vec2(500.0, 300.0));
		let zoom = Zoom::default().to(2.0, vec2(100.0, 0.0), fitting, space);
		assert_eq!((zoom.scale, zoom.offset), (2.0, vec2(-100.0, 0.0)));
		// It can't go further than its edges.
		let zoom = Zoom::default().to(2.0, vec2(200.0, 100.0), fitting, space);
		assert_eq!(zoom.offset, vec2(-150.0, -50.0));
		assert_eq!(zoom.to(0.1, Vec2::ZERO, fitting, space), Zoom::default());
	}

	#[test]
	fn sizes() {
		assert_eq!(fit_up(vec2(320.0, 180.0), vec2(640.0, 1000.0)), Some((640.0, 360.0)));
		assert_eq!(fit_up(vec2(10.0, 10.0), vec2(640.0, 1000.0)), Some((30.0, 30.0)));
		assert_eq!(fit_up(vec2(0.0, 0.0), vec2(640.0, 1000.0)), None);
	}
}
