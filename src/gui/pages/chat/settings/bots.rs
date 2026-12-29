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
//! The page that sets up a bot: make one, get its token, add it to a community, and write its settings file.

use std::collections::HashMap;

use rust_i18n::t;
use uing::{
	UiContext, WidgetKey,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};

use super::{Action, Content, Mark, Picker, choice_row};
use crate::{
	bots::{
		Bot, MAX_BOT_VOLUME, MAX_LEAVE_AFTER, MIN_LEAVE_AFTER, MUSIC_BOT_PERMISSIONS, MusicBotSettings, PREFIXES,
		Proof, ProofKind, Token,
	},
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::PhosphorIcon,
			input_field::InputFieldBuilder,
		},
		pages::chat::sidebar::ordered_channels,
		set_text_input,
		theme::{SPACING_1, SPACING_3},
	},
	net::{BotAnswer, Command, NetHandle, types::Id},
	store::Store,
};

/// Everything about bots that outlives the page, so that closing it doesn't lose a token. Nothing here is saved.
#[derive(Default)]
pub struct Bots {
	/// Unknown until the answer is there.
	list: Option<Result<Vec<Bot>, String>>,
	chosen: Option<Id>,
	/// The server only says them once.
	tokens: HashMap<Id, Token>,
	question: Option<Question>,
	/// The server is working on this. There's only one thing at a time.
	busy: Option<Step>,
	/// How the last thing went, and whether that's good.
	verdict: Option<(Step, bool, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
	Create,
	Token,
	Add,
	File,
}

/// What to ask before there is a new token.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Question {
	Sure,
	Proof(ProofKind),
}

#[derive(Debug)]
pub enum BotAction {
	Load,
	Choose(Id),
	Create,
	AskForToken,
	NoToken,
	ResetToken,
	CopyToken,
	Add,
	CopyFile,
}

impl Bots {
	/// The list is there, and it isn't empty.
	fn chosen(&self) -> Option<&Bot> {
		let list = self.list.as_ref()?.as_ref().ok()?;
		(list.iter().find(|bot| Some(bot.application) == self.chosen)).or(list.first())
	}

	/// The page was opened.
	pub fn open(&mut self, net: &NetHandle) {
		self.question = None;
		self.verdict = None;
		net.send(Command::LoadBots);
	}

	fn finish(&mut self, step: Step, is_good: bool, text: impl Into<String>) {
		self.verdict = Some((step, is_good, text.into()));
	}

	pub fn act(
		&mut self,
		action: BotAction,
		settings: &MusicBotSettings,
		server: &str,
		store: &Store,
		net: &NetHandle,
		ui: &mut UiContext,
	) {
		if self.busy.is_some() && !matches!(action, BotAction::CopyToken | BotAction::CopyFile) {
			return;
		}
		self.verdict = None;
		let bot = self.chosen().map(|bot| bot.application);
		match action {
			BotAction::Load => {
				self.list = None;
				net.send(Command::LoadBots);
			}
			BotAction::Choose(bot) => {
				self.chosen = Some(bot);
				self.question = None;
			}
			BotAction::Create => {
				let name = text_of(ui, name_key());
				if name.is_empty() {
					return self.finish(Step::Create, false, t!("bots.no_name"));
				}
				self.busy = Some(Step::Create);
				net.send(Command::CreateBot(name));
			}
			BotAction::AskForToken => self.question = Some(Question::Sure),
			BotAction::NoToken => {
				self.question = None;
				set_text_input(ui, proof_key(), "");
			}
			BotAction::ResetToken => {
				let Some(bot) = bot else { return };
				let proof = match self.question {
					Some(Question::Proof(kind)) => {
						let secret = (ui.get_text_input_content(proof_key().hash())).unwrap_or_default();
						// Codes are shown in groups. Passwords can have spaces.
						let secret = match kind {
							ProofKind::Code => secret.split_whitespace().collect(),
							_ => secret.to_owned(),
						};
						if secret.is_empty() {
							return;
						}
						// Don't keep it around longer than needed.
						set_text_input(ui, proof_key(), "");
						Some(Proof { kind, secret })
					}
					_ => None,
				};
				self.busy = Some(Step::Token);
				net.send(Command::ResetBotToken { bot, proof });
			}
			BotAction::CopyToken => {
				if let Some(token) = bot.and_then(|bot| self.tokens.get(&bot)) {
					let is_copied = ui.copy_to_clipboard(&token.0, true);
					self.finish(Step::Token, is_copied, copied(is_copied));
				}
			}
			BotAction::Add => {
				let guild = settings.guild.filter(|guild| store.guild(*guild).is_some());
				let Some((bot, guild)) = bot.zip(guild) else {
					return self.finish(Step::Add, false, t!("bots.no_community"));
				};
				self.busy = Some(Step::Add);
				net.send(Command::AddBot {
					bot,
					guild,
					permissions: MUSIC_BOT_PERMISSIONS,
				});
			}
			BotAction::CopyFile => {
				let token = bot.and_then(|bot| self.tokens.get(&bot));
				let has_token = token.is_some();
				let (channel, role) = still_there(settings, store);
				let file = settings.file(server, token, channel, role);
				let is_copied = ui.copy_to_clipboard(&file, true);
				match is_copied && !has_token {
					true => self.finish(Step::File, false, t!("bots.copied_without_token")),
					false => self.finish(Step::File, is_copied, copied(is_copied)),
				}
			}
		}
	}

	pub fn on_answer(&mut self, answer: BotAnswer, ui: &mut UiContext) {
		let step = match &answer {
			BotAnswer::List(_) => None,
			BotAnswer::Created(_) => Some(Step::Create),
			BotAnswer::NewToken { .. } | BotAnswer::NeedsProof(_) => Some(Step::Token),
			BotAnswer::Added(_) => Some(Step::Add),
		};
		if let Some(step) = step {
			// It can still come from before signing out.
			if self.busy != Some(step) {
				return;
			}
			self.busy = None;
		}

		match answer {
			BotAnswer::List(list) => {
				// An old list is better than none.
				if list.is_ok() || !matches!(self.list, Some(Ok(_))) {
					self.list = Some(list);
				}
			}
			BotAnswer::Created(Ok((bot, token))) => {
				set_text_input(ui, name_key(), "");
				self.tokens.insert(bot.application, token);
				self.chosen = Some(bot.application);
				self.question = None;
				self.finish(Step::Create, true, t!("bots.created", name => bot.name));
				match &mut self.list {
					Some(Ok(list)) => list.push(bot),
					list => *list = Some(Ok(vec![bot])),
				}
			}
			BotAnswer::Created(Err(e)) => self.finish(Step::Create, false, e),
			BotAnswer::NewToken { bot, result: Ok(token) } => {
				self.tokens.insert(bot, token);
				self.question = None;
				self.finish(Step::Token, true, t!("bots.new_token"));
			}
			BotAnswer::NewToken { result: Err(e), .. } => self.finish(Step::Token, false, e),
			BotAnswer::NeedsProof(kind) => self.question = Some(Question::Proof(kind)),
			BotAnswer::Added(Ok(())) => self.finish(Step::Add, true, t!("bots.added")),
			BotAnswer::Added(Err(e)) => self.finish(Step::Add, false, e),
		}
	}
}

fn name_key() -> WidgetKey {
	wk!()
}

fn proof_key() -> WidgetKey {
	wk!()
}

fn people_key() -> WidgetKey {
	wk!()
}

fn text_of(ui: &UiContext, key: WidgetKey) -> String {
	let text = ui.get_text_input_content(key.hash());
	text.unwrap_or_default().trim().to_owned()
}

fn copied(is_copied: bool) -> String {
	match is_copied {
		true => t!("bots.copied"),
		false => t!("bots.not_copied"),
	}
	.into_owned()
}

type Named<'a> = Option<(Id, &'a str)>;

/// The channel and the role that were chosen, unless they are gone.
fn still_there<'a>(settings: &MusicBotSettings, store: &'a Store) -> (Named<'a>, Named<'a>) {
	let Some(guild) = settings.guild.and_then(|id| store.guild(id)) else {
		return (None, None);
	};
	let channel = (guild.channels.iter()).find(|channel| Some(channel.id) == settings.channel && channel.is_voice());
	let role = guild.roles.iter().find(|role| Some(role.id) == settings.role);
	(
		channel.map(|channel| (channel.id, channel.name.as_deref().unwrap_or_default())),
		role.map(|role| (role.id, role.name.as_str())),
	)
}

impl Content<'_> {
	fn bot_button(&self, ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, label: &str, action: BotAction) {
		self.button(ui, key, icon, label, Action::Bots(action));
	}

	fn verdict(&self, ui: &mut UiContext, key: WidgetKey, step: Step) {
		let (bots, theme) = (&self.view.chat.bots, self.theme());
		if bots.busy == Some(step) {
			self.note(ui, key, &t!("bots.busy"), theme.text_tertiary);
		} else if let Some((_, is_good, text)) = bots.verdict.as_ref().filter(|verdict| verdict.0 == step) {
			let color = match is_good {
				true => theme.status_online,
				false => theme.text_warning,
			};
			self.note(ui, key, text, color);
		}
	}

	/// A text field with a button next to it. Returns whether the button or Enter was pressed.
	fn field(
		&self,
		ui: &mut UiContext,
		key: WidgetKey,
		input: WidgetKey,
		placeholder: &str,
		is_password: bool,
		label: &str,
	) -> bool {
		let theme = self.theme();
		let row = (ui.build_widget(key))
			.size_wh(FILL, HUG_ROUND)
			.flex_row(SPACING_3)
			.build();
		let field = (InputFieldBuilder::new())
			.placeholder(Some(placeholder))
			.password(is_password)
			.build(ui, theme, input);
		ui.add_child(row, field);
		let button = (ButtonBuilder::new()).label(Some(label)).build(ui, theme, wk!([key]));
		ui.add_child(row, button);
		ui.add_child(self.column, row);

		let input = ui.widgets.get_id_from_key_hash(input.hash());
		let is_enter = self.view.chat.submit_setting && input.is_some_and(|id| ui.is_focus_current(id));
		button.l_clicked() || is_enter
	}

	pub(super) fn bots(&self, ui: &mut UiContext) {
		let (bots, theme) = (&self.view.chat.bots, self.theme());
		let color = theme.text_tertiary;
		self.title(ui, wk!(), &t!("bots.title"));
		self.note(ui, wk!(), &t!("bots.about"), color);

		self.heading(ui, wk!(), &t!("bots.yours"));
		let chosen = bots.chosen();
		match &bots.list {
			None => self.note(ui, wk!(), &t!("chat.loading"), color),
			Some(Err(e)) => {
				self.note(ui, wk!(), e, theme.text_warning);
				let label = t!("bots.retry");
				self.bot_button(ui, wk!(), PhosphorIcon::Robot, &label, BotAction::Load);
				return;
			}
			Some(Ok(list)) if list.is_empty() => self.note(ui, wk!(), &t!("bots.none"), color),
			Some(Ok(list)) => {
				let rows = (ui.build_widget(wk!()))
					.size_wh(FILL, HUG_ROUND)
					.flex_col(SPACING_1)
					.build();
				for bot in list {
					let is_chosen = chosen.is_some_and(|chosen| chosen.application == bot.application);
					let mark = Mark::Icon(PhosphorIcon::Robot);
					let row = choice_row(self.view, ui, wk!(bot.application.0), mark, &bot.name, is_chosen);
					if row.l_clicked() && !is_chosen {
						self.view.act(Action::Bots(BotAction::Choose(bot.application)));
					}
					ui.add_child(rows, row);
				}
				ui.add_child(self.column, rows);
			}
		}
		let (placeholder, label) = (t!("bots.name"), t!("bots.create"));
		if self.field(ui, wk!(), name_key(), &placeholder, false, &label) {
			self.view.act(Action::Bots(BotAction::Create));
		}
		self.verdict(ui, wk!(), Step::Create);

		let Some(bot) = chosen else { return };
		self.divider(ui, wk!());
		self.token(ui, bot);
		self.divider(ui, wk!());
		self.community(ui, bot);
		self.divider(ui, wk!());
		self.music_bot(ui);
		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("bots.file"));
		self.note(ui, wk!(), &t!("bots.file_about"), color);
		if self.settings().music_bot.own_authority {
			self.note(ui, wk!(), &t!("bots.file_authority"), color);
		}
		if !bots.tokens.contains_key(&bot.application) {
			self.note(ui, wk!(), &t!("bots.file_no_token"), theme.text_warning);
		}
		let label = t!("bots.copy_file");
		self.bot_button(ui, wk!(), PhosphorIcon::Copy, &label, BotAction::CopyFile);
		self.verdict(ui, wk!(), Step::File);
	}

	fn token(&self, ui: &mut UiContext, bot: &Bot) {
		let (bots, color) = (&self.view.chat.bots, self.theme().text_tertiary);
		self.heading(ui, wk!(), &t!("bots.token", name => bot.name));
		// It's never shown, because someone may be watching.
		let has_token = bots.tokens.contains_key(&bot.application);
		if has_token {
			self.note(ui, wk!(), &t!("bots.token_ready"), color);
			let label = t!("bots.copy_token");
			self.bot_button(ui, wk!(), PhosphorIcon::Copy, &label, BotAction::CopyToken);
		} else if bots.question.is_none() {
			self.note(ui, wk!(), &t!("bots.token_unknown"), color);
		}

		match bots.question {
			None if has_token => {}
			None => {
				let label = t!("bots.make_token");
				self.bot_button(ui, wk!(), PhosphorIcon::Key, &label, BotAction::AskForToken);
			}
			Some(Question::Sure) => {
				self.note(ui, wk!(), &t!("bots.sure"), self.theme().text_warning);
				let row = ui.build_widget(wk!()).size_hug_round().flex_row(SPACING_3).build();
				let buttons = [
					(ButtonStyle::Primary, t!("bots.make_token"), BotAction::ResetToken),
					(ButtonStyle::Secondary, t!("login.cancel"), BotAction::NoToken),
				];
				for (i, (style, label, action)) in buttons.into_iter().enumerate() {
					let button = (ButtonBuilder::new())
						.style(style)
						.size(ButtonSize::Small)
						.label(Some(&label))
						.build(ui, self.theme(), wk!(i));
					if button.l_clicked() {
						self.view.act(Action::Bots(action));
					}
					ui.add_child(row, button);
				}
				ui.add_child(self.column, row);
			}
			Some(Question::Proof(ProofKind::Other)) => {
				self.note(ui, wk!(), &t!("bots.proof_website"), self.theme().text_warning);
				let (label, url) = (t!("settings.website"), self.view.chat.webapp.clone());
				self.button(ui, wk!(), PhosphorIcon::Browser, &label, Action::OpenUrl(url));
			}
			Some(Question::Proof(kind)) => {
				let is_password = kind == ProofKind::Password;
				let (about, placeholder) = match is_password {
					true => (t!("bots.proof_password"), t!("login.password")),
					false => (t!("bots.proof_code"), t!("bots.code")),
				};
				self.note(ui, wk!(), &about, color);
				let label = t!("bots.confirm");
				if self.field(ui, wk!(), proof_key(), &placeholder, is_password, &label) {
					self.view.act(Action::Bots(BotAction::ResetToken));
				}
				let label = t!("login.cancel");
				self.bot_button(ui, wk!(), PhosphorIcon::X, &label, BotAction::NoToken);
			}
		}
		self.verdict(ui, wk!(), Step::Token);
	}

	fn community(&self, ui: &mut UiContext, bot: &Bot) {
		let store = self.view.store;
		self.heading(ui, wk!(), &t!("bots.community"));
		self.note(ui, wk!(), &t!("bots.community_about"), self.theme().text_tertiary);
		let ids: Vec<_> = store.guilds.iter().map(|guild| guild.id.to_string()).collect();
		let choices: Vec<_> = (ids.iter().zip(&store.guilds))
			.map(|(id, guild)| (id.as_str(), guild.name.as_str()))
			.collect();
		let chosen = self.settings().music_bot.guild.map(|id| id.to_string());
		let nothing = t!("bots.choose_community");
		let picked = self.picker(ui, wk!(), Picker::Community, &nothing, &choices, chosen.as_deref());
		if let Some(guild) = picked.map(parse_id) {
			self.change(|settings| {
				let settings = &mut settings.music_bot;
				if settings.guild != guild {
					// These belong to the old one.
					(settings.channel, settings.role, settings.stay) = (None, None, false);
				}
				settings.guild = guild;
			});
		}
		let label = t!("bots.add", name => bot.name);
		self.bot_button(ui, wk!(), PhosphorIcon::Plus, &label, BotAction::Add);
		self.verdict(ui, wk!(), Step::Add);
	}

	/// The choices for the file.
	fn music_bot(&self, ui: &mut UiContext) {
		let (store, color) = (self.view.store, self.theme().text_tertiary);
		let chosen = &self.settings().music_bot;
		let guild = chosen.guild.and_then(|id| store.guild(id));
		self.heading(ui, wk!(), &t!("bots.music"));
		self.note(ui, wk!(), &t!("bots.music_about"), color);

		self.heading(ui, wk!(), &t!("bots.channel"));
		match guild {
			None => self.note(ui, wk!(), &t!("bots.channel_later"), color),
			Some(guild) => {
				let channels: Vec<_> = (ordered_channels(guild).into_iter())
					.filter(|channel| channel.is_voice())
					.map(|channel| (channel.id.to_string(), store.channel_name(channel)))
					.collect();
				let choices: Vec<_> = channels.iter().map(|(id, name)| (id.as_str(), name.as_str())).collect();
				let channel = chosen.channel.map(|id| id.to_string());
				let nothing = t!("bots.any_channel");
				let picked = self.picker(ui, wk!(), Picker::MusicChannel, &nothing, &choices, channel.as_deref());
				if let Some(channel) = picked.map(parse_id) {
					self.change(|settings| settings.music_bot.channel = channel);
				}
			}
		}
		let (channel, _) = still_there(chosen, store);
		if channel.is_some() {
			let (name, about) = (t!("bots.stay"), t!("bots.stay_about"));
			let is_on = self.switch(ui, wk!(), &name, &about, chosen.stay);
			self.change(|settings| settings.music_bot.stay = is_on);
		}
		if channel.is_none() || !chosen.stay {
			let (name, range) = (t!("bots.leave_after"), (MIN_LEAVE_AFTER, MAX_LEAVE_AFTER));
			let show = |minutes: u32| t!("bots.minutes", count => minutes).into_owned();
			let minutes = self.number(ui, wk!(), &name, chosen.leave_after, range, 1, show);
			self.change(|settings| settings.music_bot.leave_after = minutes);
		}

		let (everyone, some) = (t!("bots.everyone"), t!("bots.only_some"));
		let choices = [(true, &*everyone), (false, &*some)];
		let for_everyone = self.choices(ui, wk!(), &t!("bots.who"), &choices, chosen.for_everyone);
		self.change(|settings| settings.music_bot.for_everyone = for_everyone);
		if !chosen.for_everyone {
			self.who(ui, chosen);
		}

		let volume = {
			let show = |volume| format!("{volume} %");
			let name = t!("bots.volume");
			self.number(ui, wk!(), &name, chosen.volume, (0, MAX_BOT_VOLUME), 5, show)
		};
		self.change(|settings| settings.music_bot.volume = volume);

		let labels = PREFIXES.map(|prefix| format!("{prefix}play"));
		let choices: Vec<_> = PREFIXES.into_iter().zip(labels.iter().map(String::as_str)).collect();
		let prefix = self.choices(ui, wk!(), &t!("bots.prefix"), &choices, chosen.prefix);
		self.change(|settings| settings.music_bot.prefix = prefix);

		let (name, about) = (t!("bots.spotify"), t!("bots.spotify_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, chosen.spotify_connect);
		self.change(|settings| settings.music_bot.spotify_connect = is_on);
		let (name, about) = (t!("bots.authority"), t!("bots.authority_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, chosen.own_authority);
		self.change(|settings| settings.music_bot.own_authority = is_on);
	}

	/// The ones who can play something if not everyone can.
	fn who(&self, ui: &mut UiContext, chosen: &MusicBotSettings) {
		let (store, color) = (self.view.store, self.theme().text_tertiary);
		self.note(ui, wk!(), &t!("bots.only_some_about"), color);
		if let Some(guild) = chosen.guild.and_then(|id| store.guild(id)) {
			self.heading(ui, wk!(), &t!("bots.role"));
			let mut roles: Vec<_> = (guild.roles.iter())
				// The one that everybody has.
				.filter(|role| role.id != guild.id)
				.collect();
			roles.sort_by_key(|role| (-role.position, role.id));
			let ids: Vec<_> = roles.iter().map(|role| role.id.to_string()).collect();
			let choices: Vec<_> = (ids.iter().zip(&roles))
				.map(|(id, role)| (id.as_str(), role.name.as_str()))
				.collect();
			let role = chosen.role.map(|id| id.to_string());
			let nothing = t!("bots.no_role");
			let picked = self.picker(ui, wk!(), Picker::MusicRole, &nothing, &choices, role.as_deref());
			if let Some(role) = picked.map(parse_id) {
				self.change(|settings| settings.music_bot.role = role);
			}
		}

		self.heading(ui, wk!(), &t!("bots.people"));
		let is_new = ui.get_text_input_content(people_key().hash()).is_none();
		let holder = (ui.build_widget(wk!())).size_wh(fixed(self.width), HUG_ROUND).build();
		let field = (InputFieldBuilder::new())
			.placeholder(Some(&t!("bots.people_example")))
			.build(ui, self.theme(), people_key());
		ui.add_child(holder, field);
		ui.add_child(self.column, holder);
		if is_new {
			set_text_input(ui, people_key(), &chosen.people);
		} else if let Some(text) = ui.get_text_input_content(people_key().hash()) {
			self.change(|settings| text.clone_into(&mut settings.music_bot.people));
		}
	}
}

fn parse_id(id: Option<String>) -> Option<Id> {
	id?.parse().ok().map(Id)
}
