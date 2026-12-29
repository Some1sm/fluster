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

//! The main page: communities, channels and messages.
//!
//! The functions that draw things only read the state. What the person does is collected as
//! [`Action`]s, and carried out in [`ChatState::act`] after everything is drawn.

use std::{
	cell::RefCell,
	collections::{HashMap, HashSet},
	time::{Duration, Instant},
};

use rust_i18n::t;
use uing::{
	TextInputAction, UiContext, WidgetId, WidgetKeyHash, WidgetReaction,
	glam::Vec4,
	prelude::{FILL, HUG_ROUND},
	wk,
};

use crate::gui::components::label::Label;
use crate::{
	gui::{
		SceneState,
		images::Images,
		set_text_input,
		text::StoreNames,
		theme::{FONT_SIZE_SM, SPACING_1_5, SPACING_4, Theme},
	},
	net::{
		Command, NetHandle, new_nonce, open_in_browser,
		types::{Emoji, Id, Message, Update, channel_type},
	},
	store::{Pending, Store},
};

mod composer;
mod home;
pub use home::invite_key;
mod messages;
mod sidebar;

/// The server shows "is typing" for 10 seconds.
const TYPING_INTERVAL: Duration = Duration::from_secs(8);
const TOAST_DURATION: Duration = Duration::from_secs(8);

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Connection {
	#[default]
	Connecting,
	Online,
	Reconnecting,
	Offline,
}

#[derive(Debug)]
pub enum Action {
	/// `None` for the direct messages.
	OpenGuild(Option<Id>),
	OpenChannel(Id),
	OpenDm(Id),
	OpenUrl(String),
	Toast(String),
	AcceptInvite,
	AskToSignOut,
	SignOut,

	LoadOlder,
	Reload,
	JumpToLatest,
	MarkRead,
	Reply(Id),
	Edit(Id),
	AskToDelete(Id),
	Delete(Id),
	React(Id, Emoji),
	RevealSpoilers(Id),

	Submit,
	CancelCompose,
	Typed,
	RetrySending(String),
	DiscardUnsent(String),
}

#[derive(Default)]
pub struct ChatState {
	pub connection: Connection,
	/// Base URLs of the server.
	pub media: String,
	pub webapp: String,

	guild: Option<Id>,
	pub channel: Option<Id>,
	/// Where to go back to in each community, and in the direct messages.
	last_channels: HashMap<Option<Id>, Id>,
	/// What was typed but not sent.
	drafts: HashMap<Id, String>,

	reply_to: Option<Id>,
	editing: Option<Id>,
	confirm_delete: Option<Id>,
	confirm_sign_out: bool,
	revealed: HashSet<Id>,
	toast: Option<(String, Instant)>,
	last_typing: Option<Instant>,
	/// Members that the gateway was already asked about.
	requested_members: HashSet<(Id, Id)>,

	pub composer_key: Option<WidgetKeyHash>,
	pub invite_key: Option<WidgetKeyHash>,
	pub submit: bool,
	pub submit_invite: bool,
	pub cancel: bool,
	pub edit_last: bool,
	pub typed: bool,
	/// Put this into the composer and move the cursor there.
	compose: Option<String>,

	/// Changes to start over at the bottom of the message list.
	generation: u64,
	list: RefCell<messages::ListState>,
}

/// Everything that is needed to draw something.
pub struct View<'a> {
	pub theme: &'a Theme,
	pub store: &'a Store,
	pub chat: &'a ChatState,
	pub images: &'a Images,
	pub is_window_focused: bool,
	actions: RefCell<Vec<Action>>,
}

impl<'a> View<'a> {
	fn act(&self, action: Action) {
		self.actions.borrow_mut().push(action);
	}

	fn names(&self) -> StoreNames<'a> {
		StoreNames {
			store: self.store,
			guild: self.chat.guild,
		}
	}
}

pub fn chat(state: &mut SceneState, ui: &mut UiContext) -> WidgetReaction {
	state.chat.start_frame(&state.store);

	let view = View {
		theme: &state.theme,
		store: &state.store,
		chat: &state.chat,
		images: &state.images,
		is_window_focused: state.window.has_focus(),
		actions: RefCell::new(Vec::new()),
	};

	let mut composer = None;
	let window_frame = (ui.build_widget(wk!()))
		.color(view.theme.background_secondary)
		.size_fill()
		.flex_row(0.0)
		.build();
	{
		let guilds = sidebar::guild_list(&view, ui);
		ui.add_child(window_frame, guilds);

		let channels = sidebar::channel_list(&view, ui);
		ui.add_child(window_frame, channels);

		let main = (ui.build_widget(wk!()))
			.color(view.theme.background_secondary_lighter)
			.size_fill()
			.flex_col(0.0)
			.clip_content()
			.build();
		{
			banners(&view, ui, main.id());
			match view.chat.channel.and_then(|id| view.store.channel(id)) {
				Some(channel) => {
					let header = messages::header(&view, ui, channel);
					ui.add_child(main, header);
					let list = messages::message_list(&view, ui, channel);
					ui.add_child(main, list);
					let (footer, input) = composer::composer(&view, ui, channel);
					ui.add_child(main, footer);
					composer = Some(input);
				}
				None => {
					let home = home::home(&view, ui);
					ui.add_child(main, home);
				}
			}
		}
		ui.add_child(window_frame, main);
	}

	let actions = view.actions.into_inner();
	let SceneState { store, chat, net, .. } = state;
	// Keys only count once.
	chat.submit = false;
	chat.submit_invite = false;
	chat.cancel = false;
	chat.edit_last = false;
	chat.typed = false;
	chat.composer_key = composer.map(|(key, _)| key.hash());
	if let (Some((key, id)), Some(text)) = (composer, &chat.compose) {
		set_text_input(ui, key, "");
		ui.focus_on(Some(id));
		if !text.is_empty() {
			// Like typing it, so that the cursor ends up behind it.
			ui.on_text_input_action(TextInputAction::Commit, false, text, None);
		}
		chat.compose = None;
	}

	if !actions.is_empty() {
		state.settle_frames = super::super::SETTLE_FRAMES;
		ui.request_next_frame();
	}
	for action in actions {
		chat.act(action, store, net, ui);
	}
	chat.load_what_is_shown(store, net);
	for url in state.images.take_wanted() {
		net.send(Command::FetchImage(url));
	}

	window_frame
}

/// Bad news goes above everything else.
fn banners(view: &View, ui: &mut UiContext, main: WidgetId) {
	let theme = view.theme;

	let connection = match view.chat.connection {
		Connection::Reconnecting => Some(t!("chat.reconnecting")),
		_ => None,
	};
	if let Some(text) = connection {
		let banner = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.pad_hv(SPACING_4, SPACING_1_5)
			.color(theme.accent_warning)
			.build();
		let tp = theme.tp_regular(FONT_SIZE_SM).color(0x000000ff);
		let text = ui.label(wk!(), &text, &tp).center().build();
		ui.add_child(banner, text);
		ui.add_child(main, banner);
	}

	if let Some((text, until)) = &view.chat.toast
		&& *until > Instant::now()
	{
		let banner = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.pad_hv(SPACING_4, SPACING_1_5)
			.color(theme.background_tertiary)
			.border(theme.brand_primary, Vec4::new(0.0, 0.0, 2.0, 0.0), Vec4::ZERO)
			.build();
		let tp = theme.tp_regular(FONT_SIZE_SM).multiline();
		let text = ui.label(wk!(), text, &tp).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(banner, text);
		ui.add_child(main, banner);
	}
}

impl ChatState {
	/// Leave places that are gone, for example after being removed from a community.
	fn start_frame(&mut self, store: &Store) {
		if self.guild.is_some_and(|id| store.guild(id).is_none()) {
			self.guild = None;
			self.channel = None;
		}
		if self.channel.is_some_and(|id| store.channel(id).is_none()) {
			self.channel = None;
		}
	}

	pub fn show_toast(&mut self, text: String, net: &NetHandle) {
		self.toast = Some((text, Instant::now() + TOAST_DURATION));
		net.send(Command::TickIn(TOAST_DURATION));
	}

	pub fn joined_community(&mut self, net: &NetHandle) {
		self.show_toast(t!("chat.joined").into_owned(), net);
	}

	/// Something about a message changed, so it may have another size now.
	fn forget_size(&self, message: Id) {
		self.list.borrow_mut().forget_size(message);
	}

	/// The store is about to take in this update.
	pub fn before_update(&mut self, update: &Update, net: &NetHandle) {
		match update {
			Update::Ready(_) => {
				self.connection = Connection::Online;
				self.requested_members.clear();
				// The new session doesn't know what the old one was subscribed to.
				if let Some(guild) = self.guild {
					net.send(Command::Subscribe(guild));
				}
			}
			Update::MessageSet(message) => self.forget_size(message.id),
			Update::ReactionAdd { message_id, .. }
			| Update::ReactionRemove { message_id, .. }
			| Update::ReactionsClear { message_id, .. } => self.forget_size(*message_id),
			Update::Typing { channel_id, .. } if self.channel == Some(*channel_id) => {
				net.send(Command::TickIn(crate::store::TYPING_TIMEOUT));
			}
			_ => {}
		}
	}

	pub fn open_channel(&mut self, channel: Id, store: &mut Store, ui: &UiContext) {
		if self.channel == Some(channel) {
			return;
		}
		self.leave_channel(store, ui);
		let guild = store.channel(channel).and_then(|c| c.guild_id);
		self.guild = guild;
		self.channel = Some(channel);
		self.last_channels.insert(guild, channel);
		self.compose = Some(self.drafts.remove(&channel).unwrap_or_default());
	}

	fn leave_channel(&mut self, store: &mut Store, ui: &UiContext) {
		let Some(channel) = self.channel.take() else { return };
		// The text of an edit makes no sense as a draft.
		if self.editing.is_none()
			&& let Some(text) = self.composer_text(ui)
			&& !text.trim().is_empty()
		{
			self.drafts.insert(channel, text.to_owned());
		}
		store.trim_log(channel);
		self.reply_to = None;
		self.editing = None;
		self.confirm_delete = None;
		self.last_typing = None;
		self.revealed.clear();
		self.generation += 1;
		self.list.take();
	}

	fn composer_text<'a>(&self, ui: &'a UiContext) -> Option<&'a str> {
		ui.get_text_input_content(self.composer_key?)
	}

	/// Load the messages of the open channel, and the members that wrote them.
	fn load_what_is_shown(&mut self, store: &mut Store, net: &NetHandle) {
		let Some(channel) = self.channel else { return };
		if !store.is_ready {
			return;
		}

		let log = store.open_log(channel);
		if !log.loaded && !log.loading && log.error.is_none() {
			log.loading = true;
			net.send(Command::LoadMessages { channel, before: None });
		}

		if let Some(guild) = self.guild
			&& let Some(log) = store.log(channel)
		{
			let mut users = store.unknown_members(guild, &log.messages);
			users.retain(|user| self.requested_members.insert((guild, *user)));
			if !users.is_empty() {
				net.send(Command::RequestMembers { guild, users });
			}
		}
	}

	fn act(&mut self, action: Action, store: &mut Store, net: &NetHandle, ui: &mut UiContext) {
		// Asking twice is only for things that are about to happen.
		if !matches!(action, Action::AskToDelete(_) | Action::MarkRead | Action::LoadOlder) {
			self.confirm_delete = None;
		}
		if !matches!(action, Action::AskToSignOut | Action::MarkRead | Action::LoadOlder) {
			self.confirm_sign_out = false;
		}

		match action {
			Action::OpenGuild(guild) => {
				self.leave_channel(store, ui);
				self.guild = guild;
				if let Some(guild) = guild {
					net.send(Command::Subscribe(guild));
				}
				let last_channel = (self.last_channels.get(&guild).copied())
					.filter(|channel| store.channel(*channel).is_some())
					.or_else(|| {
						// The first one that is shown.
						let guild = store.guild(guild?)?;
						let channels = sidebar::ordered_channels(guild);
						channels.iter().find(|c| c.is_text()).map(|c| c.id)
					});
				if let Some(channel) = last_channel {
					self.open_channel(channel, store, ui);
				}
			}
			Action::OpenChannel(channel) => self.open_channel(channel, store, ui),
			Action::OpenDm(user) => match store.dm_with(user) {
				Some(channel) => self.open_channel(channel, store, ui),
				None => net.send(Command::OpenDm(user)),
			},
			Action::OpenUrl(url) => open_in_browser(&url),
			Action::Toast(text) => self.show_toast(text, net),
			Action::AcceptInvite => {
				let text = self.invite_key.and_then(|key| ui.get_text_input_content(key));
				if let Some(code) = home::invite_code(text.unwrap_or_default()) {
					net.send(Command::AcceptInvite(code));
				}
			}
			Action::AskToSignOut => self.confirm_sign_out = true,
			Action::SignOut => net.send(Command::Logout),

			Action::LoadOlder => {
				let Some(channel) = self.channel else { return };
				let log = store.open_log(channel);
				if let Some(first) = log.messages.first()
					&& !log.loading
				{
					// It may not be the first one of its group anymore, and then it loses its header.
					self.forget_size(first.id);
					log.loading = true;
					let before = Some(first.id);
					net.send(Command::LoadMessages { channel, before });
				}
			}
			Action::Reload => {
				if let Some(channel) = self.channel {
					store.open_log(channel).error = None;
				}
			}
			Action::JumpToLatest => self.jump_to_latest(),
			Action::MarkRead => {
				if let Some(channel) = self.channel
					&& let Some(message) = store.mark_read(channel)
				{
					net.send(Command::Ack { channel, message });
				}
			}
			Action::Reply(message) => {
				if self.editing.take().is_some() {
					self.compose = Some(String::new());
				} else {
					self.compose = self.composer_text(ui).map(str::to_owned);
				}
				self.reply_to = Some(message);
			}
			Action::Edit(message) => {
				let Some(channel) = self.channel else { return };
				if let Some(message) = store.message(channel, message) {
					self.compose = Some(message.content.clone());
					self.editing = Some(message.id);
					self.reply_to = None;
				}
			}
			Action::AskToDelete(message) => self.confirm_delete = Some(message),
			Action::Delete(message) => {
				if let Some(channel) = self.channel {
					net.send(Command::Delete { channel, message });
				}
			}
			Action::React(message, emoji) => {
				let Some(channel) = self.channel else { return };
				self.forget_size(message);
				let add = store.toggle_reaction(channel, message, &emoji);
				net.send(Command::React {
					channel,
					message,
					emoji,
					add,
				});
			}
			Action::RevealSpoilers(message) => {
				self.revealed.insert(message);
				self.forget_size(message);
			}

			Action::Submit => self.submit(store, net, ui),
			Action::CancelCompose => {
				if self.editing.take().is_some() {
					self.compose = Some(String::new());
				}
				self.reply_to = None;
			}
			Action::Typed => {
				let is_due = self.last_typing.is_none_or(|last| last.elapsed() >= TYPING_INTERVAL);
				if let Some(channel) = self.channel
					&& self.editing.is_none()
					&& is_due
				{
					self.last_typing = Some(Instant::now());
					net.send(Command::Typing(channel));
				}
			}
			Action::RetrySending(nonce) => {
				let Some(channel) = self.channel else { return };
				let pending = &mut store.open_log(channel).pending;
				if let Some(pending) = pending.iter_mut().find(|p| p.nonce == nonce) {
					// The same nonce: if the message did arrive the first time, it isn't sent twice.
					pending.error = None;
					send(pending, channel, net);
				}
			}
			Action::DiscardUnsent(nonce) => {
				if let Some(channel) = self.channel {
					store.open_log(channel).pending.retain(|p| p.nonce != nonce);
				}
			}
		}
	}

	fn jump_to_latest(&mut self) {
		self.generation += 1;
		self.list.take();
	}

	fn submit(&mut self, store: &mut Store, net: &NetHandle, ui: &UiContext) {
		let Some(channel) = self.channel else { return };
		let content = self.composer_text(ui).unwrap_or_default().trim().to_owned();
		let is_empty = content.is_empty();

		if let Some(message) = self.editing.take() {
			self.compose = Some(String::new());
			let is_changed = store.message(channel, message).is_none_or(|m| m.content != content);
			if !is_empty && is_changed {
				net.send(Command::Edit {
					channel,
					message,
					content,
				});
			}
			return;
		}
		if is_empty {
			return;
		}

		let pending = Pending {
			nonce: new_nonce(),
			content,
			reply_to: self.reply_to.take(),
			error: None,
		};
		send(&pending, channel, net);
		store.open_log(channel).pending.push(pending);
		self.compose = Some(String::new());
		self.last_typing = None;
		self.jump_to_latest();
	}
}

fn send(pending: &Pending, channel: Id, net: &NetHandle) {
	net.send(Command::Send {
		channel,
		content: pending.content.clone(),
		reply_to: pending.reply_to,
		nonce: pending.nonce.clone(),
	});
}

/// Our own last message, for the shortcut that edits it.
fn last_own_message(view: &View) -> Option<Id> {
	let log = view.store.log(view.chat.channel?)?;
	let is_own = |m: &&Message| m.author.id == view.store.me.id && messages::is_written(m);
	log.messages.iter().rev().find(is_own).map(|m| m.id)
}

/// Whether a channel has a name that starts with "#".
fn has_hash(kind: u32) -> bool {
	matches!(kind, channel_type::GUILD_TEXT | channel_type::GUILD_ANNOUNCEMENT)
}
