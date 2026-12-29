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

//! The list of threads next to a channel, and the posts of a forum, which are the same thing.

use rust_i18n::t;
use uing::{
	UiContext, WidgetId, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::Vec4,
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{Action, View};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::PhosphorIcon,
			input_field::InputFieldBuilder,
			label::Label,
		},
		text,
		theme::*,
	},
	net::types::{Channel, Id},
};

const WIDTH: f32 = 320.0;

/// The ones that nobody wrote in for a while. The server only tells us about them if we ask.
#[derive(Debug, PartialEq)]
pub enum Old {
	Wanted {
		before: Option<jiff::Timestamp>,
	},
	Loading,
	/// With where to go on if there are more.
	Loaded {
		before: Option<jiff::Timestamp>,
	},
	Failed(String),
}

#[derive(Debug)]
pub struct Threads {
	/// The channel that they are in.
	pub parent: Id,
	/// The message that a new one is going to be about.
	pub about: Option<Id>,
	pub is_creating: bool,
	pub old: Old,
}

impl Threads {
	pub fn new(parent: Id) -> Self {
		Self {
			parent,
			about: None,
			is_creating: false,
			old: Old::Wanted { before: None },
		}
	}

	pub fn load_more(&mut self) {
		self.old = match self.old {
			Old::Loaded { before: Some(before) } => Old::Wanted { before: Some(before) },
			Old::Failed(_) => Old::Wanted { before: None },
			_ => return,
		};
	}
}

/// Where the name of a new thread is typed.
pub fn thread_key() -> WidgetKey {
	wk!()
}

pub fn count(thread: &Channel) -> String {
	match thread.message_count {
		0 => t!("threads.no_messages").into_owned(),
		1 => t!("threads.one_message").into_owned(),
		count => t!("threads.messages", count => count).into_owned(),
	}
}

pub fn panel(view: &View, ui: &mut UiContext, threads: &Threads, parent: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let panel = (ui.build_widget(wk!()))
		.size_wh(fixed(WIDTH), FILL)
		.flex_col(SPACING_3)
		.pad_all(SPACING_3)
		.color(theme.background_secondary)
		.border(
			theme.background_modifier_accent,
			Vec4::new(0.0, 0.0, 0.0, 1.0),
			Vec4::ZERO,
		)
		.clip_content()
		.build();

	let top = (ui.build_widget(wk!())).size_wh(FILL, HUG_ROUND).build();
	{
		let tp = theme.tp_regular(FONT_SIZE_MD).font_weight(FontWeight::SEMI_BOLD);
		let title = ui.label(wk!(), &t!("threads.title"), &tp).center_left().build();
		ui.add_child(top, title);
		let close = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::X))
			.anchorigin(uing::Anchor::CENTER_RIGHT)
			.build(ui, theme, wk!());
		if close.l_clicked() {
			view.act(Action::ToggleThreads(parent.id));
		}
		ui.add_child(top, close);
	}
	ui.add_child(panel, top);

	if parent.can_have_threads() {
		new_thread(view, ui, panel.id(), threads, parent);
	}
	let list = list(view, ui, threads, parent);
	ui.add_child(panel, list);
	panel
}

/// The posts, where other channels have their messages.
pub fn forum(view: &View, ui: &mut UiContext, channel: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let area = (ui.build_widget(wk!()))
		.size_fill()
		.flex_col(SPACING_3)
		.pad_all(SPACING_4)
		.build();
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
	let hint = ui.label(wk!(), &t!("threads.forum_hint"), &tp).build();
	ui.add_child(area, hint);
	if let Some(threads) = (view.chat.threads.as_ref()).filter(|threads| threads.parent == channel.id) {
		let list = list(view, ui, threads, channel);
		ui.add_child(area, list);
	}
	area
}

fn new_thread(view: &View, ui: &mut UiContext, panel: WidgetId, threads: &Threads, parent: &Channel) {
	let theme = view.theme;
	if let Some(message) = threads.about.and_then(|id| view.store.message(parent.id, id)) {
		let row = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.flex_row(SPACING_2)
			.clip_content()
			.build();
		let about = text::preview(&text::describe(message, &view.names()), &view.names());
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary).multiline();
		let about = ui
			.label(wk!(), &t!("threads.about", text => about), &tp)
			.size_wh(FILL, HUG_ROUND)
			.center()
			.build();
		ui.add_child(row, about);
		let cancel = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::X))
			.build(ui, theme, wk!());
		if cancel.l_clicked() {
			view.act(Action::NewThread(parent.id, None));
		}
		ui.add_child(row, cancel);
		ui.add_child(panel, row);
	}

	let input = (InputFieldBuilder::new())
		.placeholder(Some(&t!("threads.name")))
		.build(ui, theme, thread_key());
	ui.add_child(panel, input);
	let label = match threads.is_creating {
		true => t!("threads.creating"),
		false => t!("threads.create"),
	};
	let create = (ButtonBuilder::new())
		.size(ButtonSize::Small)
		.icon_start(Some(PhosphorIcon::Plus))
		.label(Some(&label))
		.build(ui, theme, wk!());
	if create.l_clicked() || view.chat.submit_thread {
		view.act(Action::CreateThread);
	}
	ui.add_child(panel, create);
}

fn list(view: &View, ui: &mut UiContext, threads: &Threads, parent: &Channel) -> WidgetReaction {
	let theme = view.theme;
	// Each channel has its own scroll position.
	let list = (ui.build_widget(wk!(parent.id.0)))
		.size_fill()
		.flex_col(SPACING_1_5)
		.clip_content()
		.scrollable()
		.build();

	let (old, active): (Vec<&Channel>, Vec<&Channel>) =
		(view.store.threads_of(parent).into_iter()).partition(|thread| thread.is_archived());
	let is_empty = old.is_empty() && active.is_empty();
	for (title, threads) in [(t!("threads.active"), active), (t!("threads.old"), old)] {
		if threads.is_empty() {
			continue;
		}
		let tp = (theme.tp_regular(FONT_SIZE_XS))
			.color(theme.text_tertiary)
			.font_weight(FontWeight::SEMI_BOLD);
		let title = ui.label(wk!([wk!()], [&*title]), &title, &tp).not_selectable().build();
		ui.add_child(list, title);
		for thread in threads {
			let row = row(view, ui, thread);
			ui.add_child(list, row);
		}
	}

	let note = match &threads.old {
		Old::Wanted { .. } | Old::Loading => Some(t!("threads.loading")),
		Old::Failed(error) => Some(t!("threads.failed", error => error)),
		Old::Loaded { .. } if is_empty && parent.is_forum() => Some(t!("threads.forum_nothing")),
		Old::Loaded { .. } if is_empty => Some(t!("threads.nothing")),
		Old::Loaded { .. } => None,
	};
	if let Some(note) = note {
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary).multiline();
		let note = ui.label(wk!(), &note, &tp).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(list, note);
	}
	let button = match &threads.old {
		Old::Loaded { before: Some(_) } => Some(t!("threads.more")),
		Old::Failed(_) => Some(t!("chat.retry")),
		_ => None,
	};
	if let Some(label) = button {
		let more = (ButtonBuilder::new())
			.style(ButtonStyle::Secondary)
			.size(ButtonSize::Small)
			.label(Some(&label))
			.build(ui, theme, wk!());
		if more.l_clicked() {
			view.act(Action::LoadOldThreads);
		}
		ui.add_child(list, more);
	}
	list
}

fn row(view: &View, ui: &mut UiContext, thread: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let key = wk!(thread.id.0);
	let is_open = view.chat.channel == Some(thread.id);
	let is_unread = !is_open && view.store.is_unread(thread);
	let fill = match is_open {
		true => theme.surface_interactive_selected_bg,
		false => theme.background_tertiary,
	};
	let colors = ButtonColors {
		regular: (fill, TRANSPARENT_BLACK),
		hovered: (theme.background_tertiary_hover, TRANSPARENT_BLACK),
		pressed: (theme.surface_interactive_selected_bg, TRANSPARENT_BLACK),
	};
	let row = (ui.btn_box(key, colors))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_1)
		.pad_hv(SPACING_3, SPACING_2)
		.border_radius(Vec4::splat(RADIUS_LG))
		.clip_content()
		.build();
	{
		let weight = if is_unread {
			FontWeight::BOLD
		} else {
			FontWeight::MEDIUM
		};
		let tp = theme.tp_regular(FONT_SIZE_SM).font_weight(weight);
		let name = view.store.channel_name(thread);
		let name = ui.label(wk!([key]), &name, &tp).not_selectable().build();
		ui.add_child(row, name);

		let mut about = count(thread);
		if thread.member.is_some() {
			about = format!("{about}  ·  {}", t!("threads.joined"));
		}
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let about = ui.label(wk!([key]), &about, &tp).not_selectable().build();
		ui.add_child(row, about);
	}
	if row.l_clicked() {
		view.act(Action::OpenChannel(thread.id));
	}
	row
}
