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

//! What shows up after a right click on a channel.

use std::time::Duration;

use rust_i18n::t;
use uing::{UiContext, wk};

use super::{
	Action, Side,
	details::channel_icon,
	menu::{Card, Page, Serious},
};
use crate::{
	gui::{
		components::icon::{PhosphorIcon, phosphor_icon},
		theme::Theme,
	},
	net::{
		Invite, Person,
		types::{Channel, Id, Overwrite, Quiet, channel_type, notify_about, permission, relationship, thread_flags},
	},
};

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;

pub fn menu(card: &Card, ui: &mut UiContext, channel: &Channel) {
	match card.menu.page {
		Page::Invite => invite(card, ui, channel),
		Page::Friends => friends(card, ui, channel),
		Page::Notifications => notifications(card, ui, channel),
		Page::RolesOfChannel => roles(card, ui, channel),
		Page::Permissions(role) => {
			let guild = channel.guild_id.and_then(|id| card.view.store.guild(id));
			let role = guild.and_then(|guild| guild.roles.iter().find(|r| r.id == role));
			if let Some(role) = role {
				card.title(ui, &role.name, Page::RolesOfChannel);
				permissions(card, ui, channel, role.id, Overwrite::ROLE);
			}
		}
		_ => first(card, ui, channel),
	}
}

fn first(card: &Card, ui: &mut UiContext, channel: &Channel) {
	let view = card.view;
	let (store, theme): (_, &Theme) = (view.store, view.theme);
	let is_category = channel.kind == channel_type::GUILD_CATEGORY;
	let icon = phosphor_icon(ui, wk!(), channel_icon(channel), 20.0, theme.text_tertiary)
		.center()
		.build();
	let below = match store.is_muted(channel) {
		true => t!("channel.muted"),
		false => "".into(),
	};
	card.head(ui, icon, &store.channel_name(channel), &below);

	if channel.has_messages() && store.has_unread(channel) {
		if card.item(ui, wk!(), PhosphorIcon::Check, &t!("channel.mark_read")) {
			card.finish(Action::MarkChannelRead(channel.id));
		}
	}
	if !is_category && channel.guild_id.is_some() {
		if card.item(ui, wk!(), PhosphorIcon::Info, &t!("channel.details")) {
			card.finish(Action::ShowSide(channel.id, Side::Details));
		}
	}
	if channel.has_messages() && card.item(ui, wk!(), PhosphorIcon::FolderOpen, &t!("files.browse")) {
		card.finish(Action::ShowSide(channel.id, Side::Files));
	}
	if can_invite(card, channel) {
		card.page(ui, wk!(), PhosphorIcon::UserPlus, &t!("channel.invite"), Page::Invite);
	}
	if channel.is_thread() {
		let is_in = channel.member.is_some();
		let label = if is_in { t!("threads.leave") } else { t!("threads.join") };
		if (is_in || !channel.is_archived()) && card.item(ui, wk!(), PhosphorIcon::Chats, &label) {
			card.finish(Action::JoinThread(channel.id, !is_in));
		}
	}
	if !channel.is_thread() || channel.member.is_some() {
		let icon = match store.is_muted(channel) {
			true => PhosphorIcon::BellSlash,
			false => PhosphorIcon::Bell,
		};
		card.page(ui, wk!(), icon, &t!("channel.notifications"), Page::Notifications);
	}
	if !is_category {
		let place = channel.guild_id.map_or("@me".to_owned(), |id| id.to_string());
		if card.item(ui, wk!(), PhosphorIcon::Link, &t!("channel.copy_link")) {
			card.finish(Action::Copy(format!(
				"{}/channels/{place}/{}",
				view.chat.webapp, channel.id
			)));
		}
	}

	if channel.kind == channel_type::GUILD_VOICE {
		let (label, wanted) = match view.chat.settings.start.join == Some(channel.id) {
			true => (t!("channel.no_join_at_start"), None),
			false => (t!("channel.join_at_start"), Some(channel.id)),
		};
		if card.item(ui, wk!(), PhosphorIcon::SpeakerHigh, &label) {
			card.finish(Action::JoinAtStart(wanted));
		}
	}

	if channel.is_thread() {
		return;
	}
	let can_manage = store.is_allowed(channel, permission::MANAGE_CHANNELS);
	let can_permit = store.is_allowed(channel, permission::MANAGE_ROLES);
	if can_manage || can_permit {
		card.line(ui, wk!());
	}
	let (edit, delete) = match is_category {
		true => (t!("channel.edit_category"), t!("channel.delete_category")),
		false => (t!("channel.edit"), t!("channel.delete")),
	};
	if can_manage && card.item(ui, wk!(), PhosphorIcon::PencilSimple, &edit) {
		card.finish(Action::EditChannel(channel.id));
	}
	if can_permit {
		card.page(
			ui,
			wk!(),
			PhosphorIcon::Key,
			&t!("permissions.title"),
			Page::RolesOfChannel,
		);
	}
	if can_manage && card.serious(ui, wk!(), PhosphorIcon::Trash, &delete, Serious::DeleteChannel) {
		card.finish(Action::DeleteChannel(channel.id));
	}
}

pub fn can_invite(card: &Card, channel: &Channel) -> bool {
	let is_place = channel.kind != channel_type::GUILD_CATEGORY && !channel.is_thread();
	is_place && card.view.store.is_allowed(channel, permission::CREATE_INVITE)
}

fn invite(card: &Card, ui: &mut UiContext, channel: &Channel) {
	card.title(ui, &t!("channel.invite"), Page::First);
	let day = Some(Duration::from_secs(DAY));
	let kinds = [
		(day, true, t!("invite.once")),
		(day, false, t!("invite.day")),
		(Some(Duration::from_secs(7 * DAY)), false, t!("invite.week")),
		(None, false, t!("invite.forever")),
	];
	for (i, (lasts, is_for_one, label)) in kinds.into_iter().enumerate() {
		if card.item(ui, wk!(i), PhosphorIcon::Link, &label) {
			let invite = Invite { lasts, is_for_one };
			card.finish(Action::Invite(channel.id, invite, None));
		}
	}
	card.note(ui, wk!(), &t!("invite.about"));
	if !friend_list(card, channel).is_empty() {
		card.line(ui, wk!());
		card.page(ui, wk!(), PhosphorIcon::Users, &t!("invite.friend"), Page::Friends);
	}
}

/// The friends that aren't in the community, as far as we know.
fn friend_list(card: &Card, channel: &Channel) -> Vec<Person> {
	let store = card.view.store;
	let guild = channel.guild_id.and_then(|id| store.guild(id));
	let mut friends: Vec<Person> = (store.relationships.iter())
		.filter(|(id, kind)| {
			**kind == relationship::FRIEND && !guild.is_some_and(|guild| guild.members.contains_key(id))
		})
		.map(|(id, _)| Person {
			id: *id,
			name: store.user_name(None, *id).to_owned(),
		})
		.collect();
	friends.sort_by_key(|friend| friend.name.to_lowercase());
	friends
}

fn friends(card: &Card, ui: &mut UiContext, channel: &Channel) {
	card.title(ui, &t!("invite.friend"), Page::Invite);
	let friends = friend_list(card, channel);
	let list = card.list(ui, wk!(), friends.len());
	for friend in friends {
		if list.item(ui, wk!(friend.id.0), PhosphorIcon::User, &friend.name) {
			let invite = Invite {
				lasts: Some(Duration::from_secs(7 * DAY)),
				is_for_one: true,
			};
			card.finish(Action::Invite(channel.id, invite, Some(friend)));
		}
	}
	card.note(ui, wk!(), &t!("invite.friend_about"));
}

fn notifications(card: &Card, ui: &mut UiContext, channel: &Channel) {
	let store = card.view.store;
	card.title(ui, &t!("channel.notifications"), Page::First);

	let level = store.notification_level(channel);
	let (chosen, is_muted, until) = match &channel.member {
		Some(member) => (
			member.wanted().unwrap_or(notify_about::ONLY_MENTIONS),
			member.is_muted(),
			member.muted_until(),
		),
		None => (level.message_notifications, level.is_muted(), level.muted_until()),
	};
	let same = match () {
		_ if channel.is_thread() => t!("notify.same_channel"),
		_ if channel.guild_id.is_none() => t!("notify.usual"),
		_ if channel.parent_id.is_some() => t!("notify.same_category"),
		_ => t!("notify.same_community"),
	};
	let choices = [
		(notify_about::INHERIT, same),
		(notify_about::EVERYTHING, t!("notify.everything")),
		(notify_about::ONLY_MENTIONS, t!("notify.mentions")),
		(notify_about::NOTHING, t!("notify.nothing")),
	];
	for (i, (choice, label)) in choices.into_iter().enumerate() {
		if card.choice(ui, wk!(i), &label, choice == chosen) && choice != chosen {
			card.view.act(match &channel.member {
				Some(member) => {
					use thread_flags::*;
					let flag = match choice {
						notify_about::EVERYTHING => ALL_MESSAGES,
						notify_about::ONLY_MENTIONS => ONLY_MENTIONS,
						notify_about::NOTHING => NO_MESSAGES,
						_ => 0,
					};
					let others = member.flags & !(ALL_MESSAGES | ONLY_MENTIONS | NO_MESSAGES);
					Action::NotifyAboutThread(channel.id, others | flag)
				}
				None => Action::NotifyAbout(channel.id, choice),
			});
		}
	}

	card.line(ui, wk!());
	if is_muted {
		if card.item(ui, wk!(), PhosphorIcon::Bell, &t!("notify.unmute")) {
			card.view.act(Action::MuteChannel(channel.id, Quiet::No));
		}
		if let Some(until) = until {
			let until = until.to_zoned(jiff::tz::TimeZone::system());
			let is_today = until.date() == jiff::Zoned::now().date();
			let until = until.strftime(if is_today { "%H:%M" } else { "%a %H:%M" });
			card.note(ui, wk!(), &t!("notify.until", time => until));
		}
		return;
	}
	let quiet = |minutes: u64| Quiet::For(Duration::from_secs(minutes * 60));
	let times = [
		(quiet(15), t!("notify.mute_minutes", count => 15)),
		(quiet(60), t!("notify.mute_hour")),
		(quiet(8 * 60), t!("notify.mute_hours", count => 8)),
		(quiet(24 * 60), t!("notify.mute_day")),
		(Quiet::Always, t!("notify.mute_always")),
	];
	for (i, (quiet, label)) in times.into_iter().enumerate() {
		if card.item(ui, wk!(i), PhosphorIcon::BellSlash, &label) {
			card.finish(Action::MuteChannel(channel.id, quiet));
		}
	}
}

/// Choose the role whose permissions are changed.
fn roles(card: &Card, ui: &mut UiContext, channel: &Channel) {
	let store = card.view.store;
	card.title(ui, &t!("permissions.title"), Page::First);
	let Some(guild) = channel.guild_id.and_then(|id| store.guild(id)) else {
		return;
	};
	let everyone = guild.roles.iter().find(|role| role.id == guild.id);
	let roles: Vec<_> = everyone.into_iter().chain(store.roles_below(guild.id)).collect();
	let list = card.list(ui, wk!(), roles.len());
	for role in roles {
		let page = Page::Permissions(role.id);
		list.page(ui, wk!(role.id.0), PhosphorIcon::Users, &role.name, page);
	}
	card.note(ui, wk!(), &t!("permissions.about"));
}

/// What a role or a person can do here. Each click goes to the next of the three: not said, yes, and no.
pub fn permissions(card: &Card, ui: &mut UiContext, channel: &Channel, who: Id, kind: u32) {
	let overwrite = (channel.permission_overwrites.iter())
		.find(|overwrite| overwrite.id == who && overwrite.kind == kind)
		.copied();
	let overwrite = overwrite.unwrap_or(Overwrite {
		id: who,
		kind,
		allow: 0,
		deny: 0,
	});
	let mut items = vec![(permission::VIEW_CHANNEL, t!("permissions.view"))];
	if channel.is_voice() {
		items.push((permission::CONNECT, t!("permissions.connect")));
		items.push((permission::SPEAK, t!("permissions.speak")));
		items.push((permission::STREAM, t!("permissions.stream")));
	}
	items.push((permission::SEND_MESSAGES, t!("permissions.write")));
	items.push((permission::READ_HISTORY, t!("permissions.history")));
	items.push((permission::ATTACH_FILES, t!("permissions.files")));
	items.push((permission::ADD_REACTIONS, t!("permissions.react")));

	let is_owner =
		(channel.guild_id.and_then(|id| card.view.store.guild(id))).is_some_and(|guild| guild.owner == Some(who));
	if is_owner {
		return card.note(ui, wk!(), &t!("permissions.owner"));
	}
	for (what, label) in items {
		let now = overwrite.get(what);
		if card.answer(ui, wk!(what), &label, now) {
			let mut new = overwrite;
			new.set(
				what,
				match now {
					None => Some(true),
					Some(true) => Some(false),
					Some(false) => None,
				},
			);
			card.view.act(Action::SetOverwrite(channel.id, new));
		}
	}
	card.note(ui, wk!(), &t!("permissions.three"));
}
