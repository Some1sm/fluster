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

//! What Fluster knows about the account: its communities, channels and messages.
//!
//! [`Store::apply`] keeps it up to date with what the gateway says. Nothing in here draws or talks to a server.

use std::{
	cmp::Reverse,
	collections::HashMap,
	time::{Duration, Instant},
};

use crate::net::{
	api::PAGE_SIZE,
	types::{
		Channel, Emoji, GuildReady, Id, Member, Message, RELATIONSHIP_FRIEND, Reaction, Ready, Relationship, Role,
		Update, User, UserSettings, channel_type,
	},
};

/// Servers repeat "is typing" about this often while it goes on.
pub const TYPING_TIMEOUT: Duration = Duration::from_secs(10);

/// How much of a channel is kept when nobody is looking at it.
const IDLE_LOG_LENGTH: usize = PAGE_SIZE;
/// How many channels are kept in memory.
const MAX_LOGS: usize = 12;

#[derive(Debug, Default)]
pub struct Guild {
	pub id: Id,
	pub name: String,
	pub icon: Option<String>,
	pub channels: Vec<Channel>,
	pub roles: Vec<Role>,
	/// Only the members that something needed so far.
	pub members: HashMap<Id, Member>,
	pub unavailable: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct ReadMark {
	last_read: Option<Id>,
	mentions: u32,
}

/// The messages of one channel, oldest first.
#[derive(Debug, Default)]
pub struct Log {
	pub messages: Vec<Message>,
	pub pending: Vec<Pending>,
	pub has_older: bool,
	pub loading: bool,
	pub loaded: bool,
	pub error: Option<String>,
	last_used: u64,
}

/// A message of ours that the server hasn't confirmed yet.
#[derive(Debug, Clone)]
pub struct Pending {
	pub nonce: String,
	pub content: String,
	pub reply_to: Option<Id>,
	pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct Store {
	pub me: User,
	pub is_ready: bool,
	/// In the order that the server gave.
	pub guilds: Vec<Guild>,
	/// How the person sorted them.
	guild_order: Vec<Id>,
	pub dms: Vec<Channel>,
	pub friends: Vec<Id>,
	pub users: HashMap<Id, User>,
	read_marks: HashMap<Id, ReadMark>,
	logs: HashMap<Id, Log>,
	log_clock: u64,
	typing: HashMap<Id, Vec<(Id, Instant)>>,
}

impl Store {
	pub fn guild(&self, id: Id) -> Option<&Guild> {
		self.guilds.iter().find(|g| g.id == id)
	}

	fn guild_mut(&mut self, id: Id) -> Option<&mut Guild> {
		self.guilds.iter_mut().find(|g| g.id == id)
	}

	pub fn channel(&self, id: Id) -> Option<&Channel> {
		(self.dms.iter())
			.chain(self.guilds.iter().flat_map(|g| &g.channels))
			.find(|c| c.id == id)
	}

	fn channel_mut(&mut self, id: Id) -> Option<&mut Channel> {
		(self.dms.iter_mut())
			.chain(self.guilds.iter_mut().flat_map(|g| &mut g.channels))
			.find(|c| c.id == id)
	}

	pub fn log(&self, channel: Id) -> Option<&Log> {
		self.logs.get(&channel)
	}

	/// The log of the channel that is on the screen.
	pub fn open_log(&mut self, channel: Id) -> &mut Log {
		self.log_clock += 1;
		let clock = self.log_clock;

		if !self.logs.contains_key(&channel) && self.logs.len() >= MAX_LOGS {
			// Never one with something that wasn't sent, because that only exists here.
			let oldest = (self.logs.iter())
				.filter(|(_, log)| log.pending.is_empty())
				.min_by_key(|(_, log)| log.last_used)
				.map(|(id, _)| *id);
			if let Some(oldest) = oldest {
				self.logs.remove(&oldest);
			}
		}

		let log = self.logs.entry(channel).or_default();
		log.last_used = clock;
		log
	}

	/// Drop the part of a channel that was only needed for scrolling back.
	pub fn trim_log(&mut self, channel: Id) {
		if let Some(log) = self.logs.get_mut(&channel)
			&& log.messages.len() > IDLE_LOG_LENGTH
		{
			log.messages.drain(..log.messages.len() - IDLE_LOG_LENGTH);
			log.has_older = true;
		}
	}

	/// After a new session, everything that was loaded before may have a gap.
	pub fn forget_logs(&mut self) {
		self.logs.retain(|_, log| !log.pending.is_empty());
		for log in self.logs.values_mut() {
			*log = Log {
				pending: std::mem::take(&mut log.pending),
				last_used: log.last_used,
				..Log::default()
			};
		}
	}

	pub fn user_name(&self, guild: Option<Id>, user: Id) -> &str {
		let nick = guild
			.and_then(|g| self.guild(g)?.members.get(&user)?.nick.as_deref())
			.filter(|nick| !nick.is_empty());
		nick.or_else(|| Some(self.users.get(&user)?.display_name()))
			.unwrap_or("Unknown user")
	}

	/// The color of the highest role that has one.
	pub fn user_color(&self, guild: Option<Id>, user: Id) -> Option<u32> {
		let guild = self.guild(guild?)?;
		let member = guild.members.get(&user)?;
		(guild.roles.iter())
			.filter(|role| role.color != 0 && member.roles.contains(&role.id))
			.max_by_key(|role| role.position)
			.map(|role| role.color)
	}

	pub fn channel_name(&self, channel: &Channel) -> String {
		if let Some(name) = channel.name.as_ref().filter(|name| !name.is_empty()) {
			return name.clone();
		}
		if channel.kind == channel_type::DM_PERSONAL_NOTES {
			return "Personal notes".into();
		}
		let names: Vec<&str> = (channel.recipients.iter())
			.filter(|user| user.id != self.me.id)
			.map(|user| self.users.get(&user.id).unwrap_or(user).display_name())
			.collect();
		match names.is_empty() {
			true => "Unnamed group".into(),
			false => names.join(", "),
		}
	}

	/// Number of unread mentions. Every message in a private conversation counts as one.
	pub fn mentions(&self, channel: Id) -> u32 {
		self.read_marks.get(&channel).map_or(0, |mark| mark.mentions)
	}

	pub fn is_unread(&self, channel: &Channel) -> bool {
		// Without a mark, nothing says that there is anything new.
		let Some(mark) = self.read_marks.get(&channel.id) else {
			return false;
		};
		mark.mentions > 0 || channel.last_message_id > mark.last_read
	}

	pub fn guild_unread(&self, guild: &Guild) -> (bool, u32) {
		let text_channels = || guild.channels.iter().filter(|c| c.is_text());
		(
			text_channels().any(|c| self.is_unread(c)),
			text_channels().map(|c| self.mentions(c.id)).sum(),
		)
	}

	pub fn dm_mentions(&self) -> u32 {
		self.dms.iter().map(|c| self.mentions(c.id)).sum()
	}

	/// Mark everything in a channel as read. Returns what to tell the server, if anything changed.
	pub fn mark_read(&mut self, channel: Id) -> Option<Id> {
		let last_message = self.channel(channel)?.last_message_id?;
		let mark = self.read_marks.entry(channel).or_default();
		if mark.mentions == 0 && mark.last_read >= Some(last_message) {
			return None;
		}
		*mark = ReadMark {
			last_read: Some(last_message),
			mentions: 0,
		};
		Some(last_message)
	}

	/// Who else is typing in a channel right now.
	pub fn typing(&self, channel: Id) -> Vec<Id> {
		let now = Instant::now();
		(self.typing.get(&channel).into_iter().flatten())
			.filter(|(_, until)| *until > now)
			.map(|(user, _)| *user)
			.collect()
	}

	fn is_mentioned(&self, message: &Message) -> bool {
		if message.author.id == self.me.id {
			return false;
		}
		message.guild_id.is_none()
			|| message.mention_everyone
			|| message.mentions.iter().any(|user| user.id == self.me.id)
			|| (message.guild_id)
				.and_then(|id| self.guild(id)?.members.get(&self.me.id))
				.is_some_and(|me| me.roles.iter().any(|role| message.mention_roles.contains(role)))
	}

	fn remember_user(&mut self, user: &User) {
		// Some payloads only have the ID.
		if !user.username.is_empty() {
			self.users.insert(user.id, user.clone());
		}
	}

	fn remember_members(&mut self, guild_id: Id, members: Vec<Member>) {
		for member in members {
			let Some(user) = &member.user else { continue };
			self.remember_user(user);
			let id = user.id;
			if let Some(guild) = self.guild_mut(guild_id) {
				guild.members.insert(id, member);
			}
		}
	}

	fn remember_people_of(&mut self, message: &Message) {
		self.remember_user(&message.author);
		for user in &message.mentions {
			self.remember_user(user);
		}
		if let Some(referenced) = &message.referenced_message {
			self.remember_user(&referenced.author);
		}
		if let (Some(guild), Some(member)) = (message.guild_id, &message.member) {
			let member = Member {
				user: Some(message.author.clone()),
				..member.clone()
			};
			self.remember_members(guild, vec![member]);
		}
	}

	/// Authors whose nickname and color aren't known yet.
	pub fn unknown_members(&self, guild: Id, messages: &[Message]) -> Vec<Id> {
		let Some(guild) = self.guild(guild) else {
			return Vec::new();
		};
		let mut ids: Vec<Id> = (messages.iter())
			.map(|m| m.author.id)
			.filter(|id| !guild.members.contains_key(id))
			.collect();
		ids.sort();
		ids.dedup();
		ids.truncate(100); // the most that the gateway takes
		ids
	}

	pub fn dm_with(&self, user: Id) -> Option<Id> {
		(self.dms.iter())
			.find(|c| c.kind == channel_type::DM && c.recipients.iter().any(|r| r.id == user))
			.map(|c| c.id)
	}

	/// A page of messages from the server, which has the newest one first.
	pub fn add_page(&mut self, channel: Id, before: Option<Id>, page: Result<Vec<Message>, String>) {
		let page = match page {
			Ok(page) => page,
			Err(e) => {
				if let Some(log) = self.logs.get_mut(&channel) {
					log.loading = false;
					log.error = Some(e);
				}
				return;
			}
		};

		for message in &page {
			self.remember_people_of(message);
		}

		let newest = page.first().map(|m| m.id);
		let Some(log) = self.logs.get_mut(&channel) else {
			return;
		};
		log.loading = false;
		log.loaded = true;
		log.error = None;

		// Only the page at the old end says whether there is more behind it.
		let is_oldest =
			(page.last().map(|m| m.id)).is_none_or(|oldest| log.messages.first().is_none_or(|first| oldest < first.id));
		if before.is_some() || is_oldest {
			log.has_older = page.len() >= PAGE_SIZE;
		}
		for message in page {
			log.insert(message);
		}

		if before.is_none()
			&& let Some(channel) = self.channel_mut(channel)
		{
			channel.last_message_id = channel.last_message_id.max(newest);
		}
	}

	/// Our own message, confirmed or refused.
	pub fn finish_sending(&mut self, channel: Id, nonce: &str, result: Result<Box<Message>, String>) {
		match result {
			Ok(message) => {
				if let Some(log) = self.logs.get_mut(&channel) {
					log.pending.retain(|p| p.nonce != nonce);
				}
				// The gateway usually says the same, in either order.
				self.add_message(*message);
			}
			Err(e) => {
				let log = self.logs.get_mut(&channel);
				if let Some(pending) = log.and_then(|log| log.pending.iter_mut().find(|p| p.nonce == nonce)) {
					pending.error = Some(e);
				}
			}
		}
	}

	fn add_message(&mut self, message: Message) {
		self.remember_people_of(&message);
		let (channel_id, message_id) = (message.channel_id, message.id);

		if let Some(typing) = self.typing.get_mut(&channel_id) {
			typing.retain(|(user, _)| *user != message.author.id);
		}

		let is_mine = message.author.id == self.me.id;
		let is_mentioned = self.is_mentioned(&message);

		let mark = self.read_marks.get(&channel_id).copied().unwrap_or_default();
		let Some(channel) = self.channel_mut(channel_id) else {
			return;
		};
		// When someone writes to us for the first time, the channel is announced just before the message, and
		// already names it as the last one.
		let is_first = channel.last_message_id == Some(message_id)
			&& channel.guild_id.is_none()
			&& mark.last_read < Some(message_id)
			&& mark.mentions == 0;
		let is_new = channel.last_message_id < Some(message_id) || is_first;
		if is_new {
			let previous = channel.last_message_id.replace(message_id).filter(|_| !is_first);
			let mark = self.read_marks.entry(channel_id).or_insert(ReadMark {
				last_read: previous,
				mentions: 0,
			});
			if is_mine {
				*mark = ReadMark {
					last_read: Some(message_id),
					mentions: 0,
				};
			} else if is_mentioned {
				mark.mentions += 1;
			}
		}

		// While the first page is on its way, the message comes with it or is put next to it.
		if let Some(log) = self.logs.get_mut(&channel_id) {
			log.insert(message);
		}
	}

	fn set_channel(&mut self, mut channel: Channel) {
		for user in &channel.recipients {
			if !user.username.is_empty() {
				self.users.insert(user.id, user.clone());
			}
		}

		let list = match channel.guild_id {
			Some(guild) => match self.guild_mut(guild) {
				Some(guild) => &mut guild.channels,
				None => return,
			},
			None => &mut self.dms,
		};
		match list.iter_mut().find(|c| c.id == channel.id) {
			Some(existing) => {
				channel.last_message_id = channel.last_message_id.max(existing.last_message_id);
				*existing = channel;
			}
			None => list.push(channel),
		}
	}

	pub fn add_dm(&mut self, channel: Channel) {
		self.set_channel(channel);
	}

	fn set_guild(&mut self, ready: GuildReady) {
		let GuildReady {
			id,
			unavailable,
			properties,
			roles,
			mut channels,
			members,
		} = ready;

		let index = match self.guilds.iter().position(|g| g.id == id) {
			Some(index) => index,
			None => {
				self.guilds.push(Guild { id, ..Guild::default() });
				self.sort_guilds();
				(self.guilds.iter().position(|g| g.id == id)).expect("it was just added")
			}
		};
		let guild = &mut self.guilds[index];
		guild.unavailable = unavailable;

		if let Some(properties) = properties {
			guild.name = properties.name;
			guild.icon = properties.icon;
		}
		if !unavailable {
			for channel in &mut channels {
				channel.guild_id = Some(id);
				if let Some(existing) = guild.channels.iter().find(|c| c.id == channel.id) {
					channel.last_message_id = channel.last_message_id.max(existing.last_message_id);
				}
			}
			guild.roles = roles;
			guild.channels = channels;
		}
		self.remember_members(id, members);
	}

	/// The ones that the person didn't sort yet come first, newest first, like on the website.
	fn sort_guilds(&mut self) {
		let order = &self.guild_order;
		self.guilds.sort_by_key(|guild| {
			let place = order.iter().position(|id| *id == guild.id);
			(place.map_or(0, |place| place + 1), Reverse(guild.id))
		});
	}

	fn set_settings(&mut self, settings: UserSettings) {
		self.guild_order = (settings.guild_folders.into_iter())
			.flat_map(|folder| folder.guild_ids)
			.collect();
		self.sort_guilds();
	}

	fn set_relationship(&mut self, relationship: Relationship) {
		let Relationship { id, kind, user } = relationship;
		if let Some(user) = user {
			self.remember_user(&user);
		}
		self.friends.retain(|friend| *friend != id);
		if kind == RELATIONSHIP_FRIEND {
			self.friends.push(id);
		}
	}

	fn on_ready(&mut self, ready: Ready) {
		self.guilds.clear();
		self.dms.clear();
		self.friends.clear();
		self.read_marks.clear();
		self.typing.clear();
		self.forget_logs();
		self.is_ready = true;

		for user in &ready.users {
			self.remember_user(user);
		}
		self.remember_user(&ready.user);
		self.me = ready.user;

		self.read_marks = (ready.read_states.into_iter())
			.map(|state| {
				let mark = ReadMark {
					last_read: state.last_message_id,
					mentions: state.mention_count,
				};
				(state.id, mark)
			})
			.collect();

		self.set_settings(ready.user_settings.unwrap_or_default());
		for guild in ready.guilds {
			self.set_guild(guild);
		}
		for channel in ready.private_channels {
			self.set_channel(channel);
		}
		for relationship in ready.relationships {
			self.set_relationship(relationship);
		}
	}

	pub fn apply(&mut self, update: Update) {
		match update {
			Update::Ready(ready) => self.on_ready(*ready),

			Update::UserSet(user) => {
				self.remember_user(&user);
				if user.id == self.me.id {
					self.me = user;
				}
			}
			Update::SettingsSet(settings) => self.set_settings(settings),
			Update::RelationshipSet(relationship) => self.set_relationship(relationship),
			Update::RelationshipRemove(id) => self.friends.retain(|friend| *friend != id),

			Update::GuildCreate(guild) => self.set_guild(*guild),
			Update::GuildUpdate(update) => {
				if let Some(guild) = self.guild_mut(update.id) {
					guild.name = update.properties.name;
					guild.icon = update.properties.icon;
				}
			}
			Update::GuildDelete { id, unavailable: true } => {
				if let Some(guild) = self.guild_mut(id) {
					guild.unavailable = true;
				}
			}
			Update::GuildDelete { id, .. } => self.guilds.retain(|g| g.id != id),
			Update::RolesSet { guild_id, roles } => {
				if let Some(guild) = self.guild_mut(guild_id) {
					for role in roles {
						guild.roles.retain(|r| r.id != role.id);
						guild.roles.push(role);
					}
				}
			}
			Update::RoleDelete { guild_id, role_id } => {
				if let Some(guild) = self.guild_mut(guild_id) {
					guild.roles.retain(|r| r.id != role_id);
				}
			}
			Update::MembersSet { guild_id, members } => self.remember_members(guild_id, members),

			Update::ChannelsSet(channels) => channels.into_iter().for_each(|c| self.set_channel(c)),
			Update::ChannelDelete(channel) => {
				self.dms.retain(|c| c.id != channel.id);
				for guild in &mut self.guilds {
					guild.channels.retain(|c| c.id != channel.id);
				}
				self.logs.remove(&channel.id);
				self.read_marks.remove(&channel.id);
			}
			Update::RecipientAdd { channel_id, user } => {
				self.remember_user(&user);
				if let Some(channel) = self.channel_mut(channel_id)
					&& channel.recipients.iter().all(|r| r.id != user.id)
				{
					channel.recipients.push(user);
				}
			}
			Update::RecipientRemove { channel_id, user_id } => {
				if let Some(channel) = self.channel_mut(channel_id) {
					channel.recipients.retain(|r| r.id != user_id);
				}
			}

			Update::MessageCreate(message) => self.add_message(*message),
			Update::MessageSet(message) => {
				self.remember_people_of(&message);
				if let Some(existing) = self.message_mut(message.channel_id, message.id) {
					let mut message = *message;
					// The server counts reactions for everyone here, and can't say which ones are ours.
					for reaction in &mut message.reactions {
						reaction.me = (existing.reactions.iter()).any(|r| r.me && r.emoji.is_same(&reaction.emoji));
					}
					*existing = message;
				}
			}
			Update::MessagesDelete { channel_id, ids } => {
				if let Some(log) = self.logs.get_mut(&channel_id) {
					log.messages.retain(|m| !ids.contains(&m.id));
				}
			}
			Update::MessageAck(ack) => {
				let mark = self.read_marks.entry(ack.channel_id).or_default();
				*mark = ReadMark {
					last_read: Some(ack.message_id),
					mentions: ack.mention_count,
				};
			}

			Update::ReactionAdd {
				channel_id,
				message_id,
				user_id,
				emoji,
			} => {
				let is_me = user_id == self.me.id;
				let Some(message) = self.message_mut(channel_id, message_id) else {
					return;
				};
				match message.reactions.iter_mut().find(|r| r.emoji.is_same(&emoji)) {
					// The interface already counted ours when it was clicked.
					Some(reaction) if is_me && reaction.me => {}
					Some(reaction) => {
						reaction.count += 1;
						reaction.me |= is_me;
					}
					None => message.reactions.push(Reaction {
						emoji,
						count: 1,
						me: is_me,
					}),
				}
			}
			Update::ReactionRemove {
				channel_id,
				message_id,
				user_id,
				emoji,
			} => {
				let is_me = user_id == self.me.id;
				let Some(message) = self.message_mut(channel_id, message_id) else {
					return;
				};
				if let Some(reaction) = message.reactions.iter_mut().find(|r| r.emoji.is_same(&emoji))
					&& (!is_me || reaction.me)
				{
					reaction.count = reaction.count.saturating_sub(1);
					reaction.me &= !is_me;
				}
				message.reactions.retain(|r| r.count > 0);
			}
			Update::ReactionsClear {
				channel_id,
				message_id,
				emoji,
			} => {
				if let Some(message) = self.message_mut(channel_id, message_id) {
					match emoji {
						Some(emoji) => message.reactions.retain(|r| !r.emoji.is_same(&emoji)),
						None => message.reactions.clear(),
					}
				}
			}

			Update::Typing { channel_id, user_id } => {
				if user_id != self.me.id {
					let typing = self.typing.entry(channel_id).or_default();
					typing.retain(|(user, _)| *user != user_id);
					typing.push((user_id, Instant::now() + TYPING_TIMEOUT));
				}
			}
		}
	}

	pub fn message(&self, channel: Id, message: Id) -> Option<&Message> {
		let messages = &self.logs.get(&channel)?.messages;
		let index = messages.binary_search_by_key(&message, |m| m.id).ok()?;
		Some(&messages[index])
	}

	fn message_mut(&mut self, channel: Id, message: Id) -> Option<&mut Message> {
		let messages = &mut self.logs.get_mut(&channel)?.messages;
		let index = messages.binary_search_by_key(&message, |m| m.id).ok()?;
		Some(&mut messages[index])
	}

	/// Add or take back our reaction before the server confirms it. Returns whether it was added.
	pub fn toggle_reaction(&mut self, channel_id: Id, message_id: Id, emoji: &Emoji) -> bool {
		let user_id = self.me.id;
		let has_it = (self.message(channel_id, message_id))
			.is_some_and(|m| m.reactions.iter().any(|r| r.me && r.emoji.is_same(emoji)));
		let emoji = emoji.clone();
		self.apply(match has_it {
			true => Update::ReactionRemove {
				channel_id,
				message_id,
				user_id,
				emoji,
			},
			false => Update::ReactionAdd {
				channel_id,
				message_id,
				user_id,
				emoji,
			},
		});
		!has_it
	}
}

impl Log {
	/// Put a message where it belongs. A newer copy of one that is already there replaces it.
	fn insert(&mut self, message: Message) {
		match self.messages.binary_search_by_key(&message.id, |m| m.id) {
			Ok(index) => self.messages[index] = message,
			Err(index) => self.messages.insert(index, message),
		}
	}
}

impl Emoji {
	pub fn is_same(&self, other: &Self) -> bool {
		match (self.id, other.id) {
			(None, None) => self.name == other.name,
			(a, b) => a == b,
		}
	}
}

#[cfg(test)]
mod tests {
	use serde_json::{Value, json};

	use super::*;
	use crate::net::types::parse_dispatch;

	const ME: u64 = 1;
	const BOB: u64 = 2;

	fn apply(store: &mut Store, event: &str, d: Value) {
		store.apply(parse_dispatch(event, d).unwrap().unwrap());
	}

	fn message(id: u64, author: u64) -> Value {
		json!({
			"id": id.to_string(), "channel_id": "20", "guild_id": "10", "type": 0, "content": format!("message {id}"),
			"timestamp": "2026-12-29T10:00:00.000Z",
			"author": {"id": author.to_string(), "username": format!("user{author}"), "global_name": null},
		})
	}

	fn page(ids: impl IntoIterator<Item = u64>) -> Result<Vec<Message>, String> {
		Ok(ids
			.into_iter()
			.map(|id| serde_json::from_value(message(id, BOB)).unwrap())
			.collect())
	}

	fn store() -> Store {
		let mut store = Store::default();
		let ready = json!({
			"session_id": "s", "user": {"id": "1", "username": "me"},
			"users": [{"id": "2", "username": "bob", "global_name": "Bob"}],
			"relationships": [{"id": "2", "type": 1}, {"id": "3", "type": 2}],
			"read_states": [{"id": "20", "mention_count": 0, "last_message_id": "100"}],
			"private_channels": [{"id": "30", "type": 1, "recipients": [{"id": "2", "username": "bob", "global_name": "Bob"}]}],
			"user_settings": {"guild_folders": [{"id": -1, "guild_ids": ["10"]}, {"id": 1, "guild_ids": ["11"]}]},
			"guilds": [
				{
					"id": "10", "properties": {"id": "10", "name": "Guild", "icon": null},
					"roles": [
						{"id": "5", "name": "red", "color": 0xff0000, "position": 1},
						{"id": "6", "name": "blue", "color": 255, "position": 2},
						{"id": "7", "name": "plain", "color": 0, "position": 3},
					],
					"channels": [
						{"id": "20", "type": 0, "name": "general", "position": 1, "last_message_id": "100"},
						{"id": "not a number", "type": 0},
					],
					"members": [{"user": {"id": "1"}, "roles": ["7"], "nick": null}],
				},
				{"id": "11", "unavailable": true},
			],
		});
		apply(&mut store, "READY", ready);
		store
	}

	#[test]
	fn first_message_of_someone() {
		let mut store = store();
		let channel =
			json!({"id": "40", "type": 1, "last_message_id": "500", "recipients": [{"id": "9", "username": "new"}]});
		let message = json!({"id": "500", "channel_id": "40", "type": 0, "content": "hi", "author": {"id": "9", "username": "new"}, "timestamp": "2026-01-01T00:00:00Z"});
		apply(&mut store, "CHANNEL_CREATE", channel);
		assert_eq!(store.dm_mentions(), 0);
		apply(&mut store, "MESSAGE_CREATE", message.clone());
		apply(&mut store, "MESSAGE_CREATE", message);
		assert_eq!(store.dm_mentions(), 1);
		assert!(store.is_unread(store.channel(Id(40)).unwrap()));
		assert_eq!(store.mark_read(Id(40)), Some(Id(500)));
		assert_eq!(store.dm_mentions(), 0);
	}

	#[test]
	fn order_of_communities() {
		let mut store = store();
		let order = |store: &Store| store.guilds.iter().map(|g| g.id.0).collect::<Vec<_>>();
		assert_eq!(order(&store), [10, 11]);

		apply(&mut store, "GUILD_CREATE", json!({"id": "12", "unavailable": true}));
		apply(&mut store, "GUILD_CREATE", json!({"id": "13", "unavailable": true}));
		assert_eq!(order(&store), [13, 12, 10, 11]);

		let settings =
			json!({"guild_folders": [{"id": 1, "guild_ids": ["11", "13"]}, {"id": -1, "guild_ids": ["10", "12"]}]});
		apply(&mut store, "USER_SETTINGS_UPDATE", settings);
		assert_eq!(order(&store), [11, 13, 10, 12]);
	}

	#[test]
	fn reads_ready() {
		let store = store();
		assert_eq!(store.me.username, "me");
		assert_eq!(store.friends, [Id(BOB)]);
		assert_eq!(store.guilds.len(), 2);
		// The odd channel is skipped and the rest survives.
		assert_eq!(store.guilds[0].channels.len(), 1);
		assert!(store.guilds[1].unavailable);
		assert_eq!(store.channel_name(&store.dms[0]), "Bob");
		assert_eq!(store.dm_with(Id(BOB)), Some(Id(30)));
		assert!(!store.is_unread(store.channel(Id(20)).unwrap()));
	}

	#[test]
	fn names_and_colors() {
		let mut store = store();
		let guild = Some(Id(10));
		assert_eq!(store.user_name(guild, Id(BOB)), "Bob");
		assert_eq!(store.user_name(guild, Id(99)), "Unknown user");
		assert_eq!(store.user_color(guild, Id(BOB)), None);

		let member = json!({"guild_id": "10", "user": {"id": "2", "username": "bob"}, "nick": "Bobby", "roles": ["5", "6", "7"]});
		apply(&mut store, "GUILD_MEMBER_UPDATE", member);
		assert_eq!(store.user_name(guild, Id(BOB)), "Bobby");
		assert_eq!(store.user_name(None, Id(BOB)), "bob");
		assert_eq!(store.user_color(guild, Id(BOB)), Some(255));
	}

	#[test]
	fn unread_and_mentions() {
		let mut store = store();
		let unread = |store: &Store| store.guild_unread(&store.guilds[0]);
		assert_eq!(unread(&store), (false, 0));

		apply(&mut store, "MESSAGE_CREATE", message(101, BOB));
		assert_eq!(unread(&store), (true, 0));

		for (key, value) in [
			("mentions", json!([{"id": "1", "username": "me"}])),
			("mention_everyone", json!(true)),
			("mention_roles", json!(["7"])),
		] {
			let before = unread(&store).1;
			let mut mention = message(102 + before as u64, BOB);
			mention[key] = value;
			apply(&mut store, "MESSAGE_CREATE", mention.clone());
			assert_eq!(unread(&store), (true, before + 1), "{key}");
			// The same message twice, like after resuming, only counts once.
			apply(&mut store, "MESSAGE_CREATE", mention);
			assert_eq!(unread(&store), (true, before + 1), "{key}");
		}

		assert_eq!(store.mark_read(Id(20)), Some(Id(104)));
		assert_eq!(store.mark_read(Id(20)), None);
		assert_eq!(unread(&store), (false, 0));

		// What we write ourselves is never unread.
		apply(&mut store, "MESSAGE_CREATE", message(110, ME));
		assert_eq!(unread(&store), (false, 0));
	}

	#[test]
	fn pages_join_live_messages() {
		let mut store = store();
		let ids = |store: &Store| -> Vec<u64> { store.log(Id(20)).unwrap().messages.iter().map(|m| m.id.0).collect() };

		store.open_log(Id(20)).loading = true;
		apply(&mut store, "MESSAGE_CREATE", message(202, BOB));
		store.add_page(Id(20), None, page((152..202).rev()));
		assert_eq!(ids(&store), (152..=202).collect::<Vec<_>>());
		assert!(store.log(Id(20)).unwrap().has_older);

		store.add_page(Id(20), Some(Id(152)), page((149..152).rev()));
		assert_eq!(ids(&store), (149..=202).collect::<Vec<_>>());
		assert!(!store.log(Id(20)).unwrap().has_older);

		apply(&mut store, "MESSAGE_DELETE", json!({"id": "150", "channel_id": "20"}));
		apply(
			&mut store,
			"MESSAGE_DELETE_BULK",
			json!({"ids": ["151", "152"], "channel_id": "20"}),
		);
		assert_eq!(ids(&store)[..2], [149, 153]);

		store.trim_log(Id(20));
		assert_eq!(ids(&store).len(), PAGE_SIZE);
		assert!(store.log(Id(20)).unwrap().has_older);
	}

	#[test]
	fn an_empty_channel_has_nothing_older() {
		let mut store = store();
		store.open_log(Id(20)).loading = true;
		store.add_page(Id(20), None, Ok(Vec::new()));
		let log = store.log(Id(20)).unwrap();
		assert!(log.loaded && !log.loading && !log.has_older);
	}

	#[test]
	fn sending() {
		let mut store = store();
		let pending = |nonce: &str| Pending {
			nonce: nonce.into(),
			content: "hi".into(),
			reply_to: None,
			error: None,
		};
		store.open_log(Id(20)).pending = vec![pending("a"), pending("b")];

		let mine: Message = serde_json::from_value(message(300, ME)).unwrap();
		apply(&mut store, "MESSAGE_CREATE", message(300, ME));
		store.finish_sending(Id(20), "a", Ok(Box::new(mine)));
		store.finish_sending(Id(20), "b", Err("no".into()));

		let log = store.log(Id(20)).unwrap();
		assert_eq!(log.messages.len(), 1);
		assert_eq!(log.pending.len(), 1);
		assert_eq!(log.pending[0].error.as_deref(), Some("no"));

		// A message that wasn't sent survives a new session, and everything else is loaded again.
		store.forget_logs();
		let log = store.log(Id(20)).unwrap();
		assert!(log.messages.is_empty() && !log.loaded && log.pending.len() == 1);
	}

	#[test]
	fn reactions() {
		let mut store = store();
		store.open_log(Id(20));
		store.add_page(Id(20), None, page([200]));
		let thumb = Emoji {
			id: None,
			name: "👍".into(),
		};
		let event = |user: u64| json!({"channel_id": "20", "message_id": "200", "user_id": user.to_string(), "emoji": {"name": "👍"}});
		let state = |store: &Store| -> Vec<(u32, bool)> {
			let message = store.message(Id(20), Id(200)).unwrap();
			message.reactions.iter().map(|r| (r.count, r.me)).collect()
		};

		apply(&mut store, "MESSAGE_REACTION_ADD", event(BOB));
		assert_eq!(state(&store), [(1, false)]);

		// Ours is counted right away, and not again when the server repeats it.
		assert!(store.toggle_reaction(Id(20), Id(200), &thumb));
		apply(&mut store, "MESSAGE_REACTION_ADD", event(ME));
		assert_eq!(state(&store), [(2, true)]);

		let mut edited = message(200, BOB);
		edited["reactions"] = json!([{"emoji": {"name": "👍"}, "count": 2, "me": false}]);
		apply(&mut store, "MESSAGE_UPDATE", edited);
		assert_eq!(state(&store), [(2, true)]);

		assert!(!store.toggle_reaction(Id(20), Id(200), &thumb));
		apply(&mut store, "MESSAGE_REACTION_REMOVE", event(ME));
		assert_eq!(state(&store), [(1, false)]);
		apply(&mut store, "MESSAGE_REACTION_REMOVE", event(BOB));
		assert_eq!(state(&store), []);
	}

	#[test]
	fn typing_stops_with_a_message() {
		let mut store = store();
		for user in ["1", "2"] {
			apply(&mut store, "TYPING_START", json!({"channel_id": "20", "user_id": user}));
		}
		assert_eq!(store.typing(Id(20)), [Id(BOB)]);
		apply(&mut store, "MESSAGE_CREATE", message(400, BOB));
		assert!(store.typing(Id(20)).is_empty());
	}

	#[test]
	fn keeps_few_logs_but_never_drops_unsent_messages() {
		let mut store = store();
		store.open_log(Id(1000)).pending.push(Pending {
			nonce: "n".into(),
			content: "unsent".into(),
			reply_to: None,
			error: None,
		});
		for id in 0..50 {
			store.open_log(Id(id));
		}
		assert_eq!(store.logs.len(), MAX_LOGS);
		assert!(store.log(Id(1000)).is_some());
		assert!(store.log(Id(0)).is_none());
		assert!(store.log(Id(49)).is_some());
	}
}
