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

//! The bottom of the page, where messages are written.

use rust_i18n::t;
use uing::{
	UiContext, WidgetId, WidgetKey, WidgetReaction,
	glam::Vec4,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{Action, View, has_hash, last_own_message};
use crate::gui::components::label::Label;
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon},
		},
		format::Format,
		text,
		theme::*,
	},
	net::types::Channel,
};

const MAX_HEIGHT: f32 = 220.0;

/// Returns the whole footer, and the text input in it.
pub fn composer(view: &View, ui: &mut UiContext, channel: &Channel) -> (WidgetReaction, (WidgetKey, WidgetId)) {
	let theme = view.theme;

	let footer = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(0.0)
		.pad_hv(SPACING_4, 0.0)
		.build();

	compose_banner(view, ui, footer.id());
	let hint = match () {
		_ if channel.is_locked() => Some(t!("threads.locked")),
		_ if channel.is_archived() => Some(t!("threads.archived")),
		_ => None,
	};
	if let Some(hint) = hint {
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary).multiline();
		let hint = ui
			.label(wk!(), &hint, &tp)
			.size_wh(FILL, HUG_ROUND)
			.pad_trbl(0.0, 0.0, SPACING_2, 0.0)
			.build();
		ui.add_child(footer, hint);
	}
	let key = wk!();
	let has_selection =
		(ui.get_text_input(key.hash())).is_some_and(|input| !input.editor.raw_selection().is_collapsed());
	if view.chat.show_formats || has_selection {
		format_buttons(view, ui, footer.id());
	}
	if let Some(format) = view.chat.format {
		view.act(Action::Format(format));
	}
	if view.chat.editing.is_none() {
		chosen_files(view, ui, footer.id());
	}

	let text_height = (ui.get_text_input(key.hash()))
		.and_then(|input| input.editor.try_layout())
		.map_or(0.0, |layout| layout.height() / ui.scale_factor());
	let height = (text_height + 2.0 * SPACING_3).clamp(46.0, MAX_HEIGHT);

	let name = view.store.channel_name(channel);
	let name = if has_hash(channel.kind) {
		format!("#{name}")
	} else {
		name
	};
	let old_length = ui.get_text_input_content(key.hash()).map_or(0, str::len);

	let row = ui
		.build_widget(wk!())
		.size_wh(FILL, HUG_ROUND)
		.flex_row(SPACING_2)
		.build();
	if view.chat.editing.is_none() {
		let attach = ButtonBuilder::new()
			.style(ButtonStyle::GhostMuted)
			.icon_start(Some(PhosphorIcon::Paperclip))
			.anchorigin(uing::Anchor::BOTTOM_LEFT)
			.build(ui, theme, wk!());
		if attach.l_clicked() {
			view.act(Action::PickFiles);
		}
		ui.add_child(row, attach);
	}
	let formats = ButtonBuilder::new()
		.style(match view.chat.show_formats {
			true => ButtonStyle::Secondary,
			false => ButtonStyle::GhostMuted,
		})
		.icon_start(Some(PhosphorIcon::Code))
		.anchorigin(uing::Anchor::BOTTOM_LEFT)
		.build(ui, theme, wk!());
	if formats.l_clicked() {
		view.act(Action::ToggleFormats);
	}
	ui.add_child(row, formats);
	let border = match view.chat.is_dragging {
		true => theme.brand_primary,
		false => theme.background_modifier_accent,
	};
	let input = ui.text_input(
		key,
		|b| {
			b.pad_hv(SPACING_4, SPACING_3)
				.color(theme.background_textarea)
				.border(border, Vec4::ONE, Vec4::splat(RADIUS_LG))
				.flex_row(0.0)
				.size_wh(FILL, fixed(height))
		},
		&theme.tp_regular(FONT_SIZE_MD).multiline(),
		&t!("chat.message_placeholder", name => name),
		theme.text_tertiary,
	);
	ui.add_child(row, input);

	let send = ButtonBuilder::new()
		.style(ButtonStyle::Primary)
		.icon_start(Some(PhosphorIcon::PaperPlaneRight))
		.anchorigin(uing::Anchor::BOTTOM_RIGHT)
		.build(ui, theme, wk!());
	ui.add_child(row, send);
	ui.add_child(footer, row);

	if send.l_clicked() || view.chat.submit {
		view.act(Action::Submit);
	} else if view.chat.cancel {
		view.act(Action::CancelCompose);
	} else if view.chat.edit_last
		&& old_length == 0
		&& let Some(message) = last_own_message(view)
	{
		view.act(Action::Edit(message));
	} else if view.chat.typed && old_length > 0 {
		view.act(Action::Typed);
	}

	let typing = ui.build_widget(wk!()).size_wh(FILL, fixed(24.0)).clip_content().build();
	let hint = match () {
		_ if view.chat.is_dragging => Some(t!("chat.drop_files").into_owned()),
		_ => view.chat.is_writing_code(ui).then(|| t!("format.in_code").into_owned()),
	};
	if let Some(who) = hint.or_else(|| typing_text(view, channel)) {
		let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
		let who = ui.label(wk!(), &who, &tp).center_left().build();
		ui.add_child(typing, who);
	}
	ui.add_child(footer, typing);

	(footer, (key, input.id()))
}

/// For the selected text, or for what is typed next.
fn format_buttons(view: &View, ui: &mut UiContext, footer: WidgetId) {
	let row = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_row_wrap(SPACING_1)
		.pad_hv(0.0, SPACING_1)
		.build();
	for (i, format) in Format::ALL.into_iter().enumerate() {
		let (icon, label) = match format {
			Format::CodeBlock => (PhosphorIcon::CodeBlock, Some(t!("format.code_block"))),
			Format::Code => (PhosphorIcon::Code, Some(t!("format.code"))),
			Format::Bold => (PhosphorIcon::TextB, None),
			Format::Italic => (PhosphorIcon::TextItalic, None),
			Format::Underline => (PhosphorIcon::TextUnderline, None),
			Format::Strikethrough => (PhosphorIcon::TextStrikethrough, None),
			Format::Spoiler => (PhosphorIcon::EyeSlash, Some(t!("format.spoiler"))),
			Format::Quote => (PhosphorIcon::Quotes, Some(t!("format.quote"))),
		};
		let button = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(icon))
			.label(label.as_deref())
			.build(ui, view.theme, wk!(i));
		if button.l_clicked() {
			view.act(Action::Format(format));
		}
		ui.add_child(row, button);
	}
	ui.add_child(footer, row);
}

/// The files that the next message is going to have.
fn chosen_files(view: &View, ui: &mut UiContext, footer: WidgetId) {
	let theme = view.theme;
	let files = view.chat.channel.and_then(|channel| view.chat.files.get(&channel));
	let Some(files) = files.filter(|files| !files.is_empty()) else {
		return;
	};

	let row = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_row_wrap(SPACING_2)
		.pad_hv(0.0, SPACING_2)
		.build();
	for (i, file) in files.iter().enumerate() {
		let chip = (ui.build_widget(wk!(i)))
			.size_hug_round()
			.flex_row(SPACING_2)
			.pad_trbl(SPACING_1, SPACING_1, SPACING_1, SPACING_3)
			.color(theme.background_tertiary)
			.border_radius(Vec4::splat(RADIUS_LG))
			.build();
		let icon = phosphor_icon(ui, wk!(i), PhosphorIcon::File, 16.0, theme.text_secondary)
			.center()
			.build();
		ui.add_child(chip, icon);
		let label = format!("{} ({})", shorten(&file.name), text::file_size(file.size));
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary);
		let label = ui.label(wk!(i), &label, &tp).not_selectable().center().build();
		ui.add_child(chip, label);
		let remove = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::X))
			.build(ui, theme, wk!(i));
		if remove.l_clicked() {
			view.act(Action::RemoveFile(i));
		}
		ui.add_child(chip, remove);
		ui.add_child(row, chip);
	}
	ui.add_child(footer, row);
}

/// Leave out the middle of long names, because the end says what kind of file it is.
fn shorten(name: &str) -> String {
	const START: usize = 24;
	const END: usize = 12;

	let characters: Vec<char> = name.chars().collect();
	if characters.len() <= START + END + 1 {
		return name.to_owned();
	}
	let (start, end) = (&characters[..START], &characters[characters.len() - END..]);
	format!("{}…{}", String::from_iter(start), String::from_iter(end))
}

fn typing_text(view: &View, channel: &Channel) -> Option<String> {
	let typing = view.store.typing(channel.id);
	let name = |i: usize| view.store.user_name(view.chat.guild, typing[i]);
	Some(match typing.len() {
		0 => return None,
		1 => t!("chat.typing_one", name => name(0)).into_owned(),
		2 => t!("chat.typing_two", first => name(0), second => name(1)).into_owned(),
		_ => t!("chat.typing_many").into_owned(),
	})
}

/// Says what the text is going to be, if it isn't simply a new message.
fn compose_banner(view: &View, ui: &mut UiContext, footer: WidgetId) {
	let theme = view.theme;

	let text = if view.chat.editing.is_some() {
		t!("chat.editing").into_owned()
	} else if let Some(message) = view.chat.reply_to {
		match view.store.message(view.chat.channel.unwrap_or_default(), message) {
			Some(message) => {
				let name = view.store.user_name(view.chat.guild, message.author.id);
				let preview = text::preview(&message.content, &view.names());
				format!("{}  {preview}", t!("chat.replying_to", name => name))
			}
			None => return,
		}
	} else {
		return;
	};

	let banner = ui
		.build_widget(wk!())
		.size_wh(FILL, fixed(32.0))
		.flex_row(SPACING_2)
		.build();
	{
		let clip = ui.build_widget(wk!()).size_fill().clip_content().build();
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary);
		let text = ui.label(wk!(), &text, &tp).center_left().build();
		ui.add_child(clip, text);
		ui.add_child(banner, clip);

		let cancel = ButtonBuilder::new()
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::X))
			.build(ui, theme, wk!());
		if cancel.l_clicked() {
			view.act(Action::CancelCompose);
		}
		ui.add_child(banner, cancel);
	}
	ui.add_child(footer, banner);
}

#[cfg(test)]
mod tests {
	use super::shorten;

	#[test]
	fn long_names() {
		assert_eq!(shorten("photo.jpg"), "photo.jpg");
		let name = format!("{}.tar.gz", "ä".repeat(60));
		assert_eq!(shorten(&name), format!("{}…{}.tar.gz", "ä".repeat(24), "ä".repeat(5)));
	}
}
