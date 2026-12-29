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

use rust_i18n::t;
use uing::{
	UiContext, WidgetId, WidgetKey, WidgetReaction,
	frienderer::Renderer,
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use crate::gui::components::label::Label;
use crate::{
	gui::{
		SceneState,
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, loading_anim},
			input_field::InputFieldBuilder,
			login_card::login_card,
		},
		set_text_input,
		theme::{FONT_SIZE_SM, LAYOUT_GAP, LAYOUT_GAP_SM, Theme},
	},
	net::{Command, open_in_browser},
};

#[derive(Debug, Default, PartialEq)]
pub enum LoginPhase {
	#[default]
	Idle,
	Busy,
	/// Waiting for the person to finish in their browser.
	Browser {
		code: String,
		url: String,
	},
	Totp,
}

#[derive(Debug, Default)]
pub struct LoginState {
	pub phase: LoginPhase,
	pub error: Option<String>,
	/// Goes into the server field when the page is shown.
	pub server: Option<String>,
	/// Enter was pressed.
	pub submit: bool,
}

pub fn login(state: &mut SceneState, ui: &mut UiContext, renderer: &mut Renderer) -> WidgetReaction {
	let submit = std::mem::take(&mut state.login.submit);

	let window_frame = (ui.build_widget(wk!()))
		.color(state.theme.brand_primary)
		.size_fill()
		.build();
	{
		let login_box = login_card(state, ui, renderer);
		match &state.login.phase {
			LoginPhase::Idle => credentials(state, ui, login_box.form.id(), submit),
			LoginPhase::Busy => busy(state, ui, login_box.form.id()),
			LoginPhase::Browser { code, url } => browser(state, ui, login_box.form.id(), code, url),
			LoginPhase::Totp => totp(state, ui, login_box.form.id(), submit),
		}
		ui.add_child(window_frame, login_box.card);
	}
	window_frame
}

fn title(ui: &mut UiContext, theme: &Theme, form: WidgetId, text: &str) {
	let tp = theme.tp_regular(20.0).font_weight(FontWeight::SEMI_BOLD);
	let title = ui.label(wk!(), text, &tp).center().build();
	ui.add_child(form, title);
}

fn error(ui: &mut UiContext, theme: &Theme, form: WidgetId, error: Option<&str>) {
	if let Some(error) = error {
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.accent_danger).multiline();
		let label = ui.label(wk!(), error, &tp).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(form, label);
	}
}

fn cancel(state: &SceneState, ui: &mut UiContext, form: WidgetId) {
	let cancel_btn = ButtonBuilder::new()
		.style(ButtonStyle::Secondary)
		.label(Some(&t!("login.cancel")))
		.width(FILL)
		.build(ui, &state.theme, wk!());
	if cancel_btn.l_clicked() {
		state.net.send(Command::CancelLogin);
	}
	ui.add_child(form, cancel_btn);
}

fn text_of(ui: &UiContext, key: WidgetKey) -> String {
	ui.get_text_input_content(key.hash()).unwrap_or_default().to_owned()
}

fn credentials(state: &mut SceneState, ui: &mut UiContext, form: WidgetId, submit: bool) {
	title(ui, &state.theme, form, &t!("login.welcome_back"));

	let server_key = wk!();
	let server_field = InputFieldBuilder::new()
		.label(Some(&t!("login.server")))
		.build(ui, &state.theme, server_key);
	ui.add_child(form, server_field);
	if let Some(server) = state.login.server.take() {
		set_text_input(ui, server_key, &server);
	}

	let login_key = wk!();
	let login_field = InputFieldBuilder::new()
		.label(Some(&t!("login.username")))
		.build(ui, &state.theme, login_key);
	ui.add_child(form, login_field);

	let password_key = wk!();
	let password_field = InputFieldBuilder::new()
		.label(Some(&t!("login.password")))
		.password(true)
		.build(ui, &state.theme, password_key);
	ui.add_child(form, password_field);

	error(ui, &state.theme, form, state.login.error.as_deref());

	let server = text_of(ui, server_key);

	let login_btn = ButtonBuilder::new()
		.label(Some(&t!("login.log_in")))
		.width(FILL)
		.build(ui, &state.theme, wk!());
	if login_btn.l_clicked() || submit {
		let login = text_of(ui, login_key).trim().to_owned();
		let password = text_of(ui, password_key);
		if login.is_empty() || password.is_empty() {
			state.login.error = Some(t!("login.missing_fields").into_owned());
			ui.request_next_frame();
		} else {
			state.login.error = None;
			// Don't keep it around longer than needed.
			set_text_input(ui, password_key, "");
			let server = server.clone();
			state.net.send(Command::LoginPassword {
				server,
				login,
				password,
			});
		}
	}
	ui.add_child(form, login_btn);

	let divider = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_row(LAYOUT_GAP)
		.build();
	{
		let line = (ui.build_widget(wk!()))
			.size_wh(FILL, fixed(1.0))
			.color(state.theme.background_modifier_accent)
			.center()
			.build();
		ui.add_child(divider, line);

		let tp = state.theme.tp_regular(FONT_SIZE_SM).color(state.theme.text_tertiary);
		let label_or = ui.label(wk!(), &t!("login.or"), &tp).build();
		ui.add_child(divider, label_or);

		let line = (ui.build_widget(wk!()))
			.size_wh(FILL, fixed(1.0))
			.color(state.theme.background_modifier_accent)
			.center()
			.build();
		ui.add_child(divider, line);
	}
	ui.add_child(form, divider);

	let other_options = (ui.build_widget(wk!()))
		.flex_col(LAYOUT_GAP)
		.size_wh(FILL, HUG_ROUND)
		.build();
	{
		let browser_btn = ButtonBuilder::new()
			.style(ButtonStyle::Secondary)
			.icon_start(Some(PhosphorIcon::Browser))
			.label(Some(&t!("login.log_in_via_browser")))
			.width(FILL)
			.build(ui, &state.theme, wk!());
		if browser_btn.l_clicked() {
			state.login.error = None;
			let server = server.clone();
			state.net.send(Command::LoginBrowser { server });
		}
		ui.add_child(other_options, browser_btn);

		let need_account = (ui.build_widget(wk!())).size_hug_round().flex_row(6.0).build();
		{
			let tp = state.theme.tp_regular(FONT_SIZE_SM).color(state.theme.text_tertiary);
			let label = ui.label(wk!(), &t!("login.need_account"), &tp).center().build();
			ui.add_child(need_account, label);

			let register_btn = ButtonBuilder::new()
				.style(ButtonStyle::Link)
				.size(ButtonSize::Text)
				.label(Some(&t!("login.register")))
				.build(ui, &state.theme, wk!());
			if register_btn.l_clicked() {
				state.net.send(Command::OpenRegister { server });
			}
			ui.add_child(need_account, register_btn);
		}
		ui.add_child(other_options, need_account);
	}
	ui.add_child(form, other_options);
}

fn busy(state: &SceneState, ui: &mut UiContext, form: WidgetId) {
	title(ui, &state.theme, form, &t!("login.signing_in"));

	let row = ui.build_widget(wk!()).size_wh(FILL, fixed(96.0)).build();
	{
		let loading = loading_anim(ui, wk!(), 64.0, state.theme.text_primary).center().build();
		ui.add_child(row, loading);
	}
	ui.add_child(form, row);

	error(ui, &state.theme, form, state.login.error.as_deref());
	cancel(state, ui, form);
}

fn browser(state: &SceneState, ui: &mut UiContext, form: WidgetId, code: &str, url: &str) {
	title(ui, &state.theme, form, &t!("login.browser_title"));

	let tp = state
		.theme
		.tp_regular(FONT_SIZE_SM)
		.color(state.theme.text_secondary)
		.multiline();
	let steps = (ui.label(wk!(), &t!("login.browser_steps"), &tp))
		.size_wh(FILL, HUG_ROUND)
		.build();
	ui.add_child(form, steps);

	let tp = state
		.theme
		.tp_regular(40.0)
		.font_weight(FontWeight::BOLD)
		.letter_spacing(2.0);
	let code = ui.label(wk!(), code, &tp).center().build();
	ui.add_child(form, code);

	let buttons = (ui.build_widget(wk!()))
		.flex_col(LAYOUT_GAP_SM)
		.size_wh(FILL, HUG_ROUND)
		.build();
	{
		let open_btn = ButtonBuilder::new()
			.icon_start(Some(PhosphorIcon::Browser))
			.label(Some(&t!("login.open_again")))
			.width(FILL)
			.build(ui, &state.theme, wk!());
		if open_btn.l_clicked() {
			open_in_browser(url);
		}
		ui.add_child(buttons, open_btn);
		cancel(state, ui, buttons.id());
	}
	ui.add_child(form, buttons);
}

fn totp(state: &SceneState, ui: &mut UiContext, form: WidgetId, submit: bool) {
	title(ui, &state.theme, form, &t!("login.totp_title"));

	let code_key = wk!();
	let is_new = ui.widgets.get_id_from_key_hash(code_key.hash()).is_none();
	let code_field = InputFieldBuilder::new()
		.label(Some(&t!("login.totp_code")))
		.build(ui, &state.theme, code_key);
	ui.add_child(form, code_field);
	if is_new && let Some(id) = ui.widgets.get_id_from_key_hash(code_key.hash()) {
		ui.focus_on(Some(id));
	}

	error(ui, &state.theme, form, state.login.error.as_deref());

	let login_btn = ButtonBuilder::new()
		.label(Some(&t!("login.log_in")))
		.width(FILL)
		.build(ui, &state.theme, wk!());
	if login_btn.l_clicked() || submit {
		let code = text_of(ui, code_key).replace(' ', "");
		if !code.is_empty() {
			set_text_input(ui, code_key, "");
			state.net.send(Command::LoginTotp { code });
		}
	}
	ui.add_child(form, login_btn);

	cancel(state, ui, form);
}
