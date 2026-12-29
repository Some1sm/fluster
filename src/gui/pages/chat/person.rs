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

//! What shows up after a right click on someone.

use std::time::Duration;

use rust_i18n::t;
use uing::{
	UiContext,
	prelude::{FILL, HUG_ROUND},
	wk,
};

use super::{
	Action,
	channel_menu::permissions,
	menu::{Card, Page, Serious, menu_input_key},
	sidebar::user_avatar,
};
use crate::{
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize},
			icon::PhosphorIcon,
			input_field::InputFieldBuilder,
		},
		theme::*,
	},
	net::{
		Friendship, Moderation, Person,
		types::{Channel, Id, Overwrite, VoiceState, permission, relationship},
	},
	settings::PersonSound,
};

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// A menu about someone.
struct About<'a> {
	id: Id,
	name: &'a str,
	/// The community that is open, if they are in it.
	guild: Option<Id>,
	/// The channel that is open.
	channel: Option<&'a Channel>,
}

impl About<'_> {
	fn person(&self) -> Person {
		Person {
			id: self.id,
			name: self.name.to_owned(),
		}
	}

	/// Whether we can do this to them.
	fn can(&self, card: &Card, what: u64) -> bool {
		let store = card.view.store;
		self.guild.is_some_and(|guild| {
			store.is_above(guild, self.id) && store.permissions_of(store.me.id, guild, None) & what == what
		})
	}

	fn moderate(&self, card: &Card, what: Moderation) {
		if let Some(guild) = self.guild {
			card.view.act(Action::Moderate {
				guild,
				who: self.person(),
				what,
			});
		}
	}
}

pub fn menu(card: &Card, ui: &mut UiContext, user: Id) {
	let view = card.view;
	let guild = view.chat.guild;
	let about = About {
		id: user,
		name: view.store.user_name(guild, user),
		guild: guild.filter(|id| (view.store.guild(*id)).is_some_and(|guild| guild.members.contains_key(&user))),
		channel: view.chat.channel.and_then(|id| view.store.channel(id)),
	};
	match card.menu.page {
		Page::Poke => poke(card, ui, &about),
		Page::Moderate => moderate(card, ui, &about),
		Page::Roles => roles(card, ui, &about),
		Page::Timeout => timeout(card, ui, &about),
		Page::Move => move_to(card, ui, &about),
		Page::Permissions(_) => {
			if let Some(channel) = about.channel {
				let title = t!("permissions.of", name => about.name, channel => view.store.channel_name(channel));
				card.title(ui, &title, Page::First);
				permissions(card, ui, channel, user, Overwrite::MEMBER);
			}
		}
		_ => first(card, ui, &about),
	}
}

fn first(card: &Card, ui: &mut UiContext, about: &About) {
	let view = card.view;
	let store = view.store;
	let user = about.id;
	let known = store.users.get(&user);
	let username = known.map_or("", |user| &user.username);
	let picture = user_avatar(view, ui, wk!(), user, about.name, 32.0);
	card.head(
		ui,
		picture,
		about.name,
		if username == about.name { "" } else { username },
	);

	sound(card, ui, user);

	let kind = store.relationships.get(&user).copied();
	let is_blocked = kind == Some(relationship::BLOCKED);
	let is_bot = known.is_some_and(|user| user.bot);
	// Nobody reads what is written to a bot, and it can't answer a request.
	if !is_bot && !is_blocked {
		if card.item(ui, wk!(), PhosphorIcon::ChatCircle, &t!("person.write")) {
			card.finish(Action::OpenDm(user));
		}
		card.page(ui, wk!(), PhosphorIcon::BellRinging, &t!("poke.poke"), Page::Poke);
	}

	let change = |change| card.finish(Action::ChangeFriendship(user, change));
	match kind {
		Some(relationship::FRIEND) => {
			let label = t!("person.remove");
			if card.serious(ui, wk!(), PhosphorIcon::UserMinus, &label, Serious::RemoveFriend) {
				change(Friendship::Remove);
			}
		}
		Some(relationship::INCOMING) => {
			if card.item(ui, wk!(), PhosphorIcon::UserPlus, &t!("person.accept")) {
				change(Friendship::Accept);
			}
			if card.item(ui, wk!(), PhosphorIcon::UserMinus, &t!("person.decline")) {
				change(Friendship::Remove);
			}
		}
		Some(relationship::OUTGOING) => {
			if card.item(ui, wk!(), PhosphorIcon::UserMinus, &t!("person.cancel")) {
				change(Friendship::Remove);
			}
		}
		_ if is_bot || is_blocked => {}
		_ => {
			if card.item(ui, wk!(), PhosphorIcon::UserPlus, &t!("person.add")) {
				change(Friendship::Ask);
			}
		}
	}
	if is_blocked {
		if card.item(ui, wk!(), PhosphorIcon::Prohibit, &t!("person.unblock")) {
			change(Friendship::Remove);
		}
	} else if card.serious(ui, wk!(), PhosphorIcon::Prohibit, &t!("person.block"), Serious::Block) {
		change(Friendship::Block);
	}

	let voice = voice_state(card, about);
	let can_moderate = [
		permission::KICK_MEMBERS,
		permission::BAN_MEMBERS,
		permission::MODERATE_MEMBERS,
	]
	.into_iter()
	.chain(voice.map(|_| permission::MOVE_MEMBERS))
	.chain(voice.map(|_| permission::MUTE_MEMBERS))
	.chain(voice.map(|_| permission::DEAFEN_MEMBERS))
	.any(|what| about.can(card, what));
	let can_give_roles =
		about.can(card, permission::MANAGE_ROLES) && about.guild.is_some_and(|id| !store.roles_below(id).is_empty());
	let can_change_channel = about.channel.is_some_and(|channel| {
		!channel.is_thread() && about.guild.is_some() && store.is_allowed(channel, permission::MANAGE_ROLES)
	});
	if can_moderate || can_give_roles || can_change_channel {
		card.line(ui, wk!());
	}
	if can_moderate {
		card.page(ui, wk!(), PhosphorIcon::Shield, &t!("moderate.title"), Page::Moderate);
	}
	if can_give_roles {
		card.page(ui, wk!(), PhosphorIcon::Crown, &t!("moderate.roles"), Page::Roles);
	}
	if can_change_channel {
		let label = t!("permissions.here");
		card.page(ui, wk!(), PhosphorIcon::Key, &label, Page::Permissions(user));
	}

	if !username.is_empty() {
		card.line(ui, wk!());
		if card.item(ui, wk!(), PhosphorIcon::Copy, &t!("person.copy")) {
			card.finish(Action::Copy(username.to_owned()));
		}
	}
}

/// How loud they are for us.
fn sound(card: &Card, ui: &mut UiContext, user: Id) {
	let view = card.view;
	let settings = &view.chat.settings;
	let sound = settings.person(user);
	let mut states = view.store.voice_states_of(user);
	let is_sharing = states.clone().any(|state| state.self_stream);
	let has_camera = states.clone().any(|state| state.self_video);
	// Without a call it's only there to undo something.
	if states.next().is_none() && sound == PersonSound::default() {
		return;
	}

	let mut new = sound;
	card.volume(ui, wk!(), &t!("person.volume"), &mut new.volume, !sound.is_muted);
	if is_sharing || sound.screen_volume != 100 {
		card.volume(ui, wk!(), &t!("person.screen_volume"), &mut new.screen_volume, true);
	}
	let (icon, label) = match sound.is_muted {
		true => (PhosphorIcon::SpeakerHigh, t!("person.unmute")),
		false => (PhosphorIcon::SpeakerSlash, t!("person.mute")),
	};
	if card.item(ui, wk!(), icon, &label) {
		new.is_muted = !sound.is_muted;
	}
	if has_camera || sound.is_hidden {
		let (icon, label) = match sound.is_hidden {
			true => (PhosphorIcon::VideoCamera, t!("person.show_camera")),
			false => (PhosphorIcon::VideoCameraSlash, t!("person.hide_camera")),
		};
		if card.item(ui, wk!(), icon, &label) {
			new.is_hidden = !sound.is_hidden;
		}
	}
	card.line(ui, wk!());

	if new != sound {
		let mut settings = settings.clone();
		match new == PersonSound::default() {
			true => settings.people.remove(&user),
			false => settings.people.insert(user, new),
		};
		view.act(Action::ChangeSettings(Box::new(settings)));
	}
}

fn poke(card: &Card, ui: &mut UiContext, about: &About) {
	let theme = card.view.theme;
	card.title(ui, &t!("poke.title", name => about.name), Page::First);
	let holder = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_2)
		.pad_all(SPACING_1)
		.build();
	let input = (InputFieldBuilder::new())
		.placeholder(Some(&t!("poke.text")))
		.build(ui, theme, menu_input_key());
	ui.add_child(holder, input);
	let send = (ButtonBuilder::new())
		.size(ButtonSize::Small)
		.width(FILL)
		.icon_start(Some(PhosphorIcon::BellRinging))
		.label(Some(&t!("poke.poke")))
		.build(ui, theme, wk!());
	if send.l_clicked() || card.view.chat.submit_menu {
		card.finish(Action::Poke(about.person()));
	}
	ui.add_child(holder, send);
	card.add(ui, holder);
	card.note(ui, wk!(), &t!("poke.about"));
}

/// Where they are talking in the community that is open.
fn voice_state<'a>(card: &Card<'a, '_>, about: &About) -> Option<&'a VoiceState> {
	about.guild?;
	(card.view.store.voice_states_of(about.id)).find(|state| state.guild_id == about.guild)
}

fn moderate(card: &Card, ui: &mut UiContext, about: &About) {
	card.title(ui, about.name, Page::First);
	if let Some(voice) = voice_state(card, about) {
		if about.can(card, permission::MOVE_MEMBERS) {
			card.page(
				ui,
				wk!(),
				PhosphorIcon::ArrowSquareOut,
				&t!("moderate.move"),
				Page::Move,
			);
		}
		if about.can(card, permission::MUTE_MEMBERS) {
			let (icon, label) = match voice.mute {
				true => (PhosphorIcon::Microphone, t!("moderate.unmute")),
				false => (PhosphorIcon::MicrophoneSlash, t!("moderate.mute")),
			};
			if card.item(ui, wk!(), icon, &label) {
				about.moderate(card, Moderation::Mute(!voice.mute));
			}
		}
		if about.can(card, permission::DEAFEN_MEMBERS) {
			let (icon, label) = match voice.deaf {
				true => (PhosphorIcon::Ear, t!("moderate.undeafen")),
				false => (PhosphorIcon::EarSlash, t!("moderate.deafen")),
			};
			if card.item(ui, wk!(), icon, &label) {
				about.moderate(card, Moderation::Deafen(!voice.deaf));
			}
		}
		if about.can(card, permission::MOVE_MEMBERS) {
			let label = t!("moderate.disconnect");
			if card.item(ui, wk!(), PhosphorIcon::PhoneDisconnect, &label) {
				about.moderate(card, Moderation::Move(None));
			}
		}
	}

	if about.can(card, permission::MODERATE_MEMBERS) {
		let member =
			(about.guild.and_then(|id| card.view.store.guild(id))).and_then(|guild| guild.members.get(&about.id));
		if member.is_some_and(|member| member.is_timed_out()) {
			if card.item(ui, wk!(), PhosphorIcon::Clock, &t!("moderate.end_timeout")) {
				about.moderate(card, Moderation::Timeout(None));
			}
		} else {
			card.page(ui, wk!(), PhosphorIcon::Clock, &t!("moderate.timeout"), Page::Timeout);
		}
	}
	if about.can(card, permission::KICK_MEMBERS)
		&& card.serious(ui, wk!(), PhosphorIcon::Boot, &t!("moderate.kick"), Serious::Kick)
	{
		about.moderate(card, Moderation::Kick);
		card.view.act(Action::CloseMenu);
	}
	if about.can(card, permission::BAN_MEMBERS)
		&& card.serious(ui, wk!(), PhosphorIcon::Prohibit, &t!("moderate.ban"), Serious::Ban)
	{
		about.moderate(card, Moderation::Ban);
		card.view.act(Action::CloseMenu);
	}
}

fn timeout(card: &Card, ui: &mut UiContext, about: &About) {
	card.title(ui, &t!("moderate.timeout"), Page::Moderate);
	let times = [
		(MINUTE, t!("time.minute")),
		(5 * MINUTE, t!("time.minutes", count => 5)),
		(HOUR, t!("time.hour")),
		(DAY, t!("time.day")),
		(7 * DAY, t!("time.week")),
	];
	for (i, (seconds, label)) in times.into_iter().enumerate() {
		if card.choice(ui, wk!(i), &label, false) {
			about.moderate(card, Moderation::Timeout(Some(Duration::from_secs(seconds))));
			card.view.act(Action::CloseMenu);
		}
	}
	card.note(ui, wk!(), &t!("moderate.timeout_about"));
}

fn move_to(card: &Card, ui: &mut UiContext, about: &About) {
	card.title(ui, &t!("moderate.move"), Page::Moderate);
	let here = voice_state(card, about).and_then(|state| state.channel_id);
	let guild = about.guild.and_then(|id| card.view.store.guild(id));
	let channels: Vec<&Channel> = (guild.into_iter())
		.flat_map(super::sidebar::ordered_channels)
		.filter(|channel| channel.is_voice())
		.collect();
	let list = card.list(ui, wk!(), channels.len());
	for channel in channels {
		let name = card.view.store.channel_name(channel);
		let is_here = here == Some(channel.id);
		if list.choice(ui, wk!(channel.id.0), &name, is_here) && !is_here {
			about.moderate(card, Moderation::Move(Some(channel.id)));
		}
	}
}

fn roles(card: &Card, ui: &mut UiContext, about: &About) {
	card.title(ui, &t!("moderate.roles_of", name => about.name), Page::First);
	let Some(guild) = about.guild.and_then(|id| card.view.store.guild(id)) else {
		return;
	};
	let has = guild.members.get(&about.id).map_or(&[][..], |member| &member.roles);
	let roles = card.view.store.roles_below(guild.id);
	let list = card.list(ui, wk!(), roles.len());
	for role in roles {
		let has_it = has.contains(&role.id);
		if list.choice(ui, wk!(role.id.0), &role.name, has_it) {
			about.moderate(card, Moderation::Role(role.id, !has_it));
		}
	}
}
