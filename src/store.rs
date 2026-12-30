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
		Call, Channel, Emoji, GuildReady, GuildSettings, Id, ListedMember, Member, MemberGroup, MemberListUpdate,
		Message, NotificationLevel, Overwrite, Reaction, Ready, Relationship, Role, Status, ThreadMember, Update, User,
		UserSettings, VoiceState, channel_type, message_type, notify_about, permission,
	},
	upload::Upload,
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
	pub owner: Option<Id>,
	/// What members are told about if they didn't choose anything.
	default_notifications: u32,
}

/// Everyone who can see a channel, as far as the server told us.
#[derive(Debug, Default)]
pub struct MemberList {
	pub channel: Id,
	/// In the order that they are shown. In the list, each one has a place for itself, followed by its members.
	pub groups: Vec<MemberGroup>,
	/// By their place in the list.
	pub people: HashMap<u32, Listed>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
	pub user: Id,
	/// Nothing for people who aren't there.
	pub status: Option<Status>,
	/// What they say about themselves.
	pub text: String,
}

impl MemberList {
	fn apply(&mut self, groups: Vec<MemberGroup>, ops: Vec<(u32, u32, Vec<Option<Listed>>)>) {
		self.groups = groups;
		for (start, end, items) in ops {
			self.people.retain(|place, _| !(start..=end).contains(place));
			let items = (start..=end).zip(items);
			(self.people).extend(items.filter_map(|(place, person)| Some((place, person?))));
		}
		let length = self.length();
		self.people.retain(|place, _| *place < length);
	}

	pub fn length(&self) -> u32 {
		self.groups.iter().map(|group| group.count + 1).sum()
	}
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
#[derive(Debug, Clone, Default)]
pub struct Pending {
	pub nonce: String,
	pub content: String,
	pub reply_to: Option<Id>,
	pub files: Vec<Upload>,
	/// Bytes of the files that the server has so far, and that there are.
	pub progress: (u64, u64),
	pub error: Option<String>,
}

/// A place in the history of a channel, away from its newest messages.
#[derive(Debug)]
pub struct Context {
	pub channel: Id,
	/// The message that this is about.
	pub target: Id,
	pub log: Log,
	/// Whether there are newer messages than the ones in the log.
	pub has_newer: bool,
}

/// Which messages of a channel to get.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
	Latest,
	Before(Id),
	After(Id),
	Around(Id),
}

#[derive(Debug, Default)]
pub struct Store {
	pub me: User,
	pub is_ready: bool,
	/// Of the last channel that we asked about.
	pub member_list: MemberList,
	/// In the order that the server gave.
	pub guilds: Vec<Guild>,
	/// How the person sorted them.
	guild_order: Vec<Id>,
	pub dms: Vec<Channel>,
	/// How we stand to others, see [`crate::net::types::relationship`].
	pub relationships: HashMap<Id, u32>,
	pub users: HashMap<Id, User>,
	read_marks: HashMap<Id, ReadMark>,
	logs: HashMap<Id, Log>,
	log_clock: u64,
	/// Only for the channel that is on the screen.
	pub context: Option<Context>,
	guild_settings: HashMap<Option<Id>, GuildSettings>,
	/// What we want others to see.
	pub status: Status,
	/// Everyone in a voice channel or a call, by connection.
	voice_states: HashMap<String, VoiceState>,
	/// The calls that are going on in private conversations, with the people whose devices ring.
	calls: HashMap<Id, Vec<Id>>,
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

	/// The threads of a channel that we know about, the ones where something happened last first.
	pub fn threads_of(&self, parent: &Channel) -> Vec<&Channel> {
		let guild = parent.guild_id.and_then(|id| self.guild(id));
		let mut threads: Vec<&Channel> = (guild.into_iter().flat_map(|guild| &guild.channels))
			.filter(|c| c.is_thread() && c.parent_id == Some(parent.id))
			.collect();
		threads.sort_by_key(|c| Reverse(c.last_message_id.unwrap_or(c.id).max(c.id)));
		threads
	}

	/// The thread that a message is about: the one that was started from it, or the one that it announces.
	pub fn thread_at<'a>(&'a self, message: &'a Message) -> Option<&'a Channel> {
		let id = match message.kind {
			message_type::THREAD_CREATED => message.message_reference.as_ref()?.channel_id?,
			message_type::THREAD_STARTER => return None,
			// They have the same number.
			_ => message.id,
		};
		// A thread knows more about itself than an old message does.
		(self.channel(id).filter(|c| c.is_thread())).or(message.thread.as_deref())
	}

	pub fn log(&self, channel: Id) -> Option<&Log> {
		self.logs.get(&channel)
	}

	/// What to show for a channel: the place that was asked for, or its newest messages.
	pub fn shown_log(&self, channel: Id) -> Option<&Log> {
		match &self.context {
			Some(context) if context.channel == channel => Some(&context.log),
			_ => self.log(channel),
		}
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

	/// What [`Self::shown_log`] gives, to change it.
	pub fn shown_log_mut(&mut self, channel: Id) -> &mut Log {
		if self.context.as_ref().is_some_and(|context| context.channel == channel) {
			return &mut self.context.as_mut().expect("it is there").log;
		}
		self.open_log(channel)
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

	/// Everyone with exactly this name, no matter which of their names it is.
	pub fn people_called(&self, guild: Option<Id>, name: &str) -> Vec<Id> {
		let name = name.to_lowercase();
		let is_called = |user: &User| {
			let names = [Some(user.username.as_str()), user.global_name.as_deref()];
			let nick = self.user_name(guild, user.id);
			(names.into_iter().flatten().chain([nick])).any(|n| n.to_lowercase() == name)
		};
		let mut ids: Vec<Id> = (self.users.values())
			.filter(|user| is_called(user))
			.map(|user| user.id)
			.collect();
		ids.sort();
		ids
	}

	/// What someone is allowed to do in a channel, or in the whole community. See [`permission`].
	pub fn permissions_of(&self, user: Id, guild: Id, channel: Option<&Channel>) -> u64 {
		let Some(guild) = self.guild(guild) else { return 0 };
		if guild.owner == Some(user) {
			return u64::MAX;
		}
		let roles = guild.members.get(&user).map_or(&[][..], |member| &member.roles);
		// Everyone has the role with the number of the community.
		let has_role = |id: Id| id == guild.id || roles.contains(&id);
		let mut allowed = (guild.roles.iter())
			.filter(|role| has_role(role.id))
			.fold(0, |all, role| all | role.permissions);
		if allowed & permission::ADMINISTRATOR != 0 {
			return u64::MAX;
		}
		// Threads have what the channel has that they are in.
		let channel = match channel {
			Some(channel) if channel.is_thread() => channel.parent_id.and_then(|id| self.channel(id)),
			channel => channel,
		};
		let overwrites = channel.map_or(&[][..], |channel| &channel.permission_overwrites);
		let mut change = |applies: &dyn Fn(&Overwrite) -> bool| {
			let (mut allow, mut deny) = (0, 0);
			for overwrite in overwrites.iter().filter(|overwrite| applies(overwrite)) {
				allow |= overwrite.allow;
				deny |= overwrite.deny;
			}
			allowed = (allowed & !deny) | allow;
		};
		// The more it is about the person, the more it counts.
		change(&|o| o.kind == Overwrite::ROLE && o.id == guild.id);
		change(&|o| o.kind == Overwrite::ROLE && o.id != guild.id && has_role(o.id));
		change(&|o| o.kind == Overwrite::MEMBER && o.id == user);
		allowed
	}

	/// Whether we are allowed to do something. Outside of communities, there's nothing like that.
	pub fn is_allowed(&self, channel: &Channel, what: u64) -> bool {
		(channel.guild_id).is_some_and(|guild| self.permissions_of(self.me.id, guild, Some(channel)) & what == what)
	}

	/// The position of the highest role that someone has.
	fn rank(&self, guild: &Guild, user: Id) -> i32 {
		if guild.owner == Some(user) {
			return i32::MAX;
		}
		let roles = guild.members.get(&user).map_or(&[][..], |member| &member.roles);
		(guild.roles.iter())
			.filter(|role| roles.contains(&role.id))
			.map(|role| role.position)
			.max()
			.unwrap_or(0)
	}

	/// Moderators can only do something about people below them.
	pub fn is_above(&self, guild: Id, user: Id) -> bool {
		(self.guild(guild))
			.is_some_and(|guild| user != self.me.id && self.rank(guild, self.me.id) > self.rank(guild, user))
	}

	/// The roles that we can give and take, the highest ones first.
	pub fn roles_below(&self, guild: Id) -> Vec<&Role> {
		let Some(guild) = self.guild(guild) else {
			return Vec::new();
		};
		let rank = self.rank(guild, self.me.id);
		let mut roles: Vec<&Role> = (guild.roles.iter())
			.filter(|role| role.id != guild.id && role.position < rank)
			.collect();
		roles.sort_by_key(|role| (Reverse(role.position), role.id));
		roles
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

	/// Whether there is something new. Muted channels only have something new when we're mentioned.
	pub fn is_unread(&self, channel: &Channel) -> bool {
		self.mentions(channel.id) > 0 || (self.has_unread(channel) && !self.is_muted(channel))
	}

	pub fn has_unread(&self, channel: &Channel) -> bool {
		// Everyone gets the messages of public threads, but only those who joined follow them.
		if channel.is_thread() && channel.member.is_none() && self.mentions(channel.id) == 0 {
			return false;
		}
		// Without a mark, nothing says that there is anything new.
		(self.read_marks.get(&channel.id))
			.is_some_and(|mark| mark.mentions > 0 || channel.last_message_id > mark.last_read)
	}

	/// The settings of a channel, then the ones of what it's in, then the ones of the community.
	fn notification_levels(&self, channel: &Channel) -> impl Iterator<Item = &NotificationLevel> {
		let settings = self.guild_settings.get(&channel.guild_id);
		let overrides = settings.map(|settings| &settings.channel_overrides);
		// Threads are in a channel, which can be in a category.
		let grandparent =
			(channel.parent_id.filter(|_| channel.is_thread())).and_then(|id| self.channel(id)?.parent_id);
		let places = [Some(channel.id), channel.parent_id, grandparent];
		(places.into_iter().flatten())
			.filter_map(move |id| overrides?.get(&id))
			.chain(settings.map(|settings| &settings.level))
	}

	/// What the person chose for exactly this channel.
	pub fn notification_level(&self, channel: &Channel) -> NotificationLevel {
		(self.guild_settings.get(&channel.guild_id))
			.and_then(|settings| settings.channel_overrides.get(&channel.id).cloned())
			.unwrap_or_default()
	}

	/// Everything that the person chose for the channels in one place, with this change. The server only takes all of it.
	pub fn notification_levels_with(
		&self,
		channel: &Channel,
		level: NotificationLevel,
	) -> HashMap<Id, NotificationLevel> {
		let settings = self.guild_settings.get(&channel.guild_id);
		let mut levels = settings
			.map(|settings| settings.channel_overrides.clone())
			.unwrap_or_default();
		levels.insert(channel.id, level);
		levels
	}

	pub fn is_muted(&self, channel: &Channel) -> bool {
		channel.member.as_ref().is_some_and(ThreadMember::is_muted)
			|| self.notification_levels(channel).any(NotificationLevel::is_muted)
	}

	/// Whether to show a notification for a message that just arrived.
	pub fn should_notify(&self, message: &Message) -> bool {
		let Some(channel) = self.channel(message.channel_id) else {
			return false;
		};
		if message.author.id == self.me.id || self.is_busy() {
			return false;
		}
		let wanted = match &channel.member {
			Some(member) => member.wanted(),
			None if channel.is_thread() => None,
			None => Some(notify_about::INHERIT),
		};
		let Some(wanted) = wanted else {
			return self.is_named_in(message);
		};

		let levels = (self.notification_levels(channel)).map(|level| level.message_notifications);
		let level = ([wanted].into_iter().chain(levels))
			.find(|level| *level != notify_about::INHERIT)
			.or_else(|| Some(self.guild(channel.guild_id?)?.default_notifications))
			.unwrap_or(notify_about::EVERYTHING);
		match level {
			notify_about::NOTHING => false,
			notify_about::EVERYTHING if !self.is_muted(channel) => true,
			_ => self.is_named_in(message),
		}
	}

	/// The connections in a voice channel or a call.
	pub fn in_voice(&self, channel: Id) -> Vec<&VoiceState> {
		let mut states: Vec<&VoiceState> = (self.voice_states.values())
			.filter(|state| state.channel_id == Some(channel))
			.collect();
		states.sort_by_cached_key(|state| {
			let name = self.user_name(state.guild_id, state.user_id).to_lowercase();
			(name, state.connection_id.clone())
		});
		states
	}

	/// Where this person is in a call right now, with each of their devices.
	pub fn voice_states_of(&self, user: Id) -> impl Iterator<Item = &VoiceState> + Clone {
		self.voice_states.values().filter(move |state| state.user_id == user)
	}

	/// Whether the person doesn't want to be disturbed.
	pub fn is_busy(&self) -> bool {
		self.status == Status::DoNotDisturb
	}

	/// Whether there are people to talk with in the call of this conversation. We could still be in there ourselves for
	/// a while after Fluster stopped unexpectedly, and calling someone should make their devices ring even then.
	pub fn has_call(&self, channel: Id) -> bool {
		self.calls.contains_key(&channel) && self.in_voice(channel).iter().any(|state| state.user_id != self.me.id)
	}

	/// The people that are being called.
	pub fn ringing(&self, channel: Id) -> &[Id] {
		self.calls.get(&channel).map_or(&[], Vec::as_slice)
	}

	/// The conversation where someone is calling us.
	pub fn incoming_call(&self) -> Option<Id> {
		(self.calls.iter())
			.filter(|(_, ringing)| ringing.contains(&self.me.id))
			.map(|(channel, _)| *channel)
			.min()
	}

	fn set_voice_state(&mut self, state: VoiceState) {
		// Whoever leaves the call because they left the community isn't a member anymore, and this comes after that.
		if state.channel_id.is_some()
			&& let (Some(guild), Some(member)) = (state.guild_id, &state.member)
		{
			self.remember_members(guild, vec![member.clone()]);
		}
		match state.channel_id {
			Some(_) => self.voice_states.insert(state.connection_id.clone(), state),
			None => self.voice_states.remove(&state.connection_id),
		};
	}

	fn set_call(&mut self, call: Call) {
		self.voice_states
			.retain(|_, state| state.channel_id != Some(call.channel_id));
		for mut state in call.voice_states {
			state.channel_id = Some(call.channel_id);
			self.set_voice_state(state);
		}
		self.calls.insert(call.channel_id, call.ringing);
	}

	pub fn guild_unread(&self, guild: &Guild) -> (bool, u32) {
		let channels = || guild.channels.iter().filter(|c| c.has_messages());
		(
			channels().any(|c| self.is_unread(c)),
			channels().map(|c| self.mentions(c.id)).sum(),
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

	/// Whether we have the message in front of this one. The server only takes real messages as the last one that was read.
	pub fn has_message_before(&self, channel: Id, message: Id) -> bool {
		self.message_before(channel, message).is_some()
	}

	fn message_before(&self, channel: Id, message: Id) -> Option<Id> {
		let messages = &self.shown_log(channel)?.messages;
		let index = messages.partition_point(|m| m.id < message);
		Some(messages[index.checked_sub(1)?].id)
	}

	/// Make this message and everything after it unread. Returns the last one that still is read, and how many of
	/// the others mention us.
	pub fn mark_unread(&mut self, channel: Id, message: Id) -> Option<(Id, u32)> {
		let last_read = self.message_before(channel, message)?;
		let messages = &self.shown_log(channel)?.messages;
		let mentions = (messages.iter())
			.filter(|m| m.id >= message && self.is_mentioned(m))
			.count() as u32;
		self.read_marks.insert(
			channel,
			ReadMark {
				last_read: Some(last_read),
				mentions,
			},
		);
		Some((last_read, mentions))
	}

	/// Who else is typing in a channel right now.
	pub fn typing(&self, channel: Id) -> Vec<Id> {
		let now = Instant::now();
		(self.typing.get(&channel).into_iter().flatten())
			.filter(|(_, until)| *until > now)
			.map(|(user, _)| *user)
			.collect()
	}

	/// Messages from the history don't say it themselves.
	fn guild_of(&self, message: &Message) -> Option<Id> {
		(message.guild_id).or_else(|| self.channel(message.channel_id)?.guild_id)
	}

	fn is_mentioned(&self, message: &Message) -> bool {
		if message.author.id == self.me.id {
			return false;
		}
		match self.guild_of(message) {
			Some(_) => self.is_named_in(message),
			None => {
				(self.channel(message.channel_id)).is_none_or(|channel| !self.is_muted(channel))
					|| self.is_named_in(message)
			}
		}
	}

	/// Whether a message is addressed at us, as far as we want that.
	pub fn is_named_in(&self, message: &Message) -> bool {
		let guild = self.guild_of(message);
		let settings = self.guild_settings.get(&guild);
		let minds_everyone = !settings.is_some_and(|settings| settings.suppress_everyone);
		let minds_roles = !settings.is_some_and(|settings| settings.suppress_roles);

		message.mentions.iter().any(|user| user.id == self.me.id)
			|| (message.mention_everyone && minds_everyone)
			|| (minds_roles
				&& guild
					.and_then(|id| self.guild(id)?.members.get(&self.me.id))
					.is_some_and(|me| me.roles.iter().any(|role| message.mention_roles.contains(role))))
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

	fn set_member_list(&mut self, update: MemberListUpdate) {
		let mut members = Vec::new();
		let mut ops = Vec::new();
		for op in update.ops {
			let mut people = Vec::new();
			for item in op.items {
				people.push(item.member.and_then(|ListedMember { member, presence }| {
					let user = member.user.as_ref()?.id;
					members.push(member);
					let presence = presence.unwrap_or_default();
					let text = presence.custom_status.map(|custom| match custom.emoji_id {
						None => format!("{} {}", custom.emoji_name, custom.text),
						Some(_) => custom.text,
					});
					Some(Listed {
						user,
						status: Status::from_name(&presence.status).filter(|status| *status != Status::Invisible),
						text: text.unwrap_or_default().trim().to_owned(),
					})
				}));
			}
			ops.push((op.range.0, op.range.1, people));
		}
		self.remember_members(update.guild_id, members);

		if self.member_list.channel != update.channel_id {
			self.member_list = MemberList {
				channel: update.channel_id,
				..MemberList::default()
			};
		}
		self.member_list.apply(update.groups, ops);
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

	/// Everyone that we have this relationship with, by name.
	pub fn related(&self, kind: u32) -> Vec<Id> {
		let mut users: Vec<Id> = (self.relationships.iter())
			.filter(|(_, theirs)| **theirs == kind)
			.map(|(user, _)| *user)
			.collect();
		users.sort_by_cached_key(|user| (self.user_name(None, *user).to_lowercase(), *user));
		users
	}

	pub fn dm_with(&self, user: Id) -> Option<Id> {
		(self.dms.iter())
			.find(|c| c.kind == channel_type::DM && c.recipients.iter().any(|r| r.id == user))
			.map(|c| c.id)
	}

	/// Go to a message that may be anywhere in the history. Its surroundings come with [`Page::Around`].
	pub fn open_context(&mut self, channel: Id, target: Id) {
		self.context = Some(Context {
			channel,
			target,
			log: Log {
				loading: true,
				..Log::default()
			},
			has_newer: false,
		});
	}

	/// Take in a page if it's for the place that is being shown. Gives it back if it isn't.
	fn add_to_context(
		&mut self,
		channel: Id,
		which: Page,
		page: Result<Vec<Message>, String>,
	) -> Option<Result<Vec<Message>, String>> {
		/// How much of what came after the message is shown at first. The list starts at its end, so with
		/// more than this the message itself would be out of sight.
		const SHOWN_AFTER: usize = 4;

		let context = self.context.as_mut().filter(|context| context.channel == channel);
		let is_for_it = |context: &&mut Context| match which {
			Page::Latest => false,
			Page::Around(id) => context.target == id && !context.log.loaded,
			Page::Before(id) => context.log.messages.first().is_some_and(|m| m.id == id),
			Page::After(id) => context.log.messages.last().is_some_and(|m| m.id == id),
		};
		let Some(context) = context.filter(is_for_it) else {
			return match which {
				// Nobody is waiting for these anymore.
				Page::Around(_) | Page::After(_) => None,
				_ => Some(page),
			};
		};

		let log = &mut context.log;
		log.loading = false;
		let mut page = match page {
			Ok(page) => page,
			Err(e) => {
				log.error = Some(e);
				return None;
			}
		};
		log.loaded = true;
		page.sort_by_key(|message| message.id);
		match which {
			Page::Around(target) => {
				let end = page.partition_point(|m| m.id <= target) + SHOWN_AFTER;
				context.has_newer = end < page.len();
				log.has_older = true;
				page.truncate(end);
			}
			Page::After(_) => context.has_newer = page.len() >= PAGE_SIZE,
			_ => log.has_older = page.len() >= PAGE_SIZE,
		}
		for message in page {
			log.insert(message);
		}
		None
	}

	/// A page of messages from the server, which has the newest one first.
	pub fn add_page(&mut self, channel: Id, which: Page, page: Result<Vec<Message>, String>) {
		for message in page.iter().flatten() {
			self.remember_people_of(message);
		}
		// Archived threads aren't announced in any other way.
		let threads = page.iter().flatten().filter_map(|message| message.thread.as_deref());
		let threads = threads.cloned().collect();
		self.add_threads(self.channel(channel).and_then(|c| c.guild_id), threads);
		let Some(page) = self.add_to_context(channel, which, page) else {
			return;
		};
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
		if which != Page::Latest || is_oldest {
			log.has_older = page.len() >= PAGE_SIZE;
		}
		for message in page {
			log.insert(message);
		}

		if which == Page::Latest
			&& let Some(channel) = self.channel_mut(channel)
		{
			channel.last_message_id = channel.last_message_id.max(newest);
		}
	}

	pub fn set_progress(&mut self, channel: Id, nonce: &str, progress: (u64, u64)) {
		let log = self.logs.get_mut(&channel);
		if let Some(pending) = log.and_then(|log| log.pending.iter_mut().find(|p| p.nonce == nonce)) {
			pending.progress = progress;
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
			channel.message_count += u32::from(message.kind != message_type::THREAD_STARTER);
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
				// Only updates about ourselves say that we aren't in a thread anymore.
				channel.member = channel.member.or(existing.member.take());
				*existing = channel;
			}
			None => list.push(channel),
		}
	}

	pub fn add_dm(&mut self, channel: Channel) {
		self.set_channel(channel);
	}

	/// Not every list of threads repeats which community it's about. Without one, a thread is of no use.
	pub fn add_threads(&mut self, guild: Option<Id>, threads: Vec<Channel>) {
		for mut thread in threads {
			thread.guild_id = thread.guild_id.or(guild);
			if thread.is_thread() && thread.guild_id.is_some() {
				self.set_channel(thread);
			}
		}
	}

	/// These are all the threads in some channels that aren't archived.
	fn sync_threads(&mut self, guild: Id, parents: Option<&[Id]>, threads: Vec<Channel>) {
		let Some(guild) = self.guild_mut(guild) else { return };
		for channel in &mut guild.channels {
			let is_in = parents.is_none_or(|parents| channel.parent_id.is_some_and(|id| parents.contains(&id)));
			if channel.is_thread() && is_in && !channel.is_archived() {
				// If we're still in there, that comes with the thread. Archived ones aren't in this list,
				// so it says nothing about them.
				channel.member = None;
			}
		}
		guild.channels.retain(|c| {
			let is_in = parents.is_none_or(|parents| c.parent_id.is_some_and(|id| parents.contains(&id)));
			!c.is_thread() || !is_in || c.is_archived() || threads.iter().any(|thread| thread.id == c.id)
		});
		let id = guild.id;
		self.add_threads(Some(id), threads);
	}

	fn set_guild(&mut self, ready: GuildReady) {
		let GuildReady {
			id,
			unavailable,
			properties,
			roles,
			mut channels,
			threads,
			members,
			voice_states,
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
			guild.owner = properties.owner_id;
			guild.default_notifications = properties.default_message_notifications;
		}
		if !unavailable {
			for channel in &mut channels {
				channel.guild_id = Some(id);
				if let Some(existing) = guild.channels.iter().find(|c| c.id == channel.id) {
					channel.last_message_id = channel.last_message_id.max(existing.last_message_id);
				}
			}
			guild.roles = roles;
			// This only has the threads that we joined, but we can know more of them.
			for mut thread in std::mem::take(&mut guild.channels) {
				if thread.is_thread() && channels.iter().any(|c| Some(c.id) == thread.parent_id) {
					thread.member = None;
					channels.push(thread);
				}
			}
			guild.channels = channels;
			self.add_threads(Some(id), threads);
		}
		self.remember_members(id, members);

		self.voice_states.retain(|_, state| state.guild_id != Some(id));
		for mut state in voice_states {
			state.guild_id = Some(id);
			self.set_voice_state(state);
		}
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
		self.status = (settings.status.as_deref().and_then(Status::from_name)).unwrap_or_default();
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
		self.relationships.insert(id, kind);
	}

	fn on_ready(&mut self, ready: Ready) {
		self.guilds.clear();
		self.dms.clear();
		self.relationships.clear();
		self.read_marks.clear();
		self.typing.clear();
		self.voice_states.clear();
		self.calls.clear();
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
		self.guild_settings = (ready.user_guild_settings.into_iter())
			.map(|settings| (settings.guild_id, settings))
			.collect();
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
			Update::RelationshipRemove(id) => {
				self.relationships.remove(&id);
			}

			Update::GuildCreate(guild) => self.set_guild(*guild),
			Update::GuildUpdate(update) => {
				if let Some(guild) = self.guild_mut(update.id) {
					guild.name = update.properties.name;
					guild.icon = update.properties.icon;
					guild.owner = update.properties.owner_id.or(guild.owner);
					guild.default_notifications = update.properties.default_message_notifications;
				}
			}
			Update::GuildDelete { id, unavailable: true } => {
				if let Some(guild) = self.guild_mut(id) {
					guild.unavailable = true;
				}
			}
			Update::GuildDelete { id, .. } => {
				self.guilds.retain(|g| g.id != id);
				self.voice_states.retain(|_, state| state.guild_id != Some(id));
			}
			Update::GuildSettingsSet(settings) => {
				self.guild_settings.insert(settings.guild_id, settings);
			}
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
			Update::MemberRemove { guild_id, user_id } => {
				if let Some(guild) = self.guild_mut(guild_id) {
					guild.members.remove(&user_id);
				}
			}
			Update::MemberList(update) => self.set_member_list(*update),

			Update::ChannelsSet(channels) => channels.into_iter().for_each(|c| self.set_channel(c)),
			Update::ChannelDelete(channel) => self.remove_channel(&channel),
			Update::ThreadsSync {
				guild_id,
				parents,
				threads,
			} => self.sync_threads(guild_id, parents.as_deref(), threads),
			Update::ThreadMemberSet { thread, member } => {
				let me = self.me.id;
				if let Some(thread) = self.channel_mut(thread)
					&& member.user_id.is_none_or(|user| user == me)
				{
					thread.member = Some(member);
				}
			}
			Update::ThreadMembersRemove { thread, users } => {
				let me = self.me.id;
				if users.contains(&me)
					&& let Some(thread) = self.channel_mut(thread)
				{
					thread.member = None;
				}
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
				for existing in self.copies_mut(message.channel_id, message.id) {
					let mut message = (*message).clone();
					// The server counts reactions for everyone here, and can't say which ones are ours.
					for reaction in &mut message.reactions {
						reaction.me = (existing.reactions.iter()).any(|r| r.me && r.emoji.is_same(&reaction.emoji));
					}
					*existing = message;
				}
			}
			Update::MessagesDelete { channel_id, ids } => {
				for log in self.logs_mut(channel_id) {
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
				for message in self.copies_mut(channel_id, message_id) {
					match message.reactions.iter_mut().find(|r| r.emoji.is_same(&emoji)) {
						// The interface already counted ours when it was clicked.
						Some(reaction) if is_me && reaction.me => {}
						Some(reaction) => {
							reaction.count += 1;
							reaction.me |= is_me;
						}
						None => message.reactions.push(Reaction {
							emoji: emoji.clone(),
							count: 1,
							me: is_me,
						}),
					}
				}
			}
			Update::ReactionRemove {
				channel_id,
				message_id,
				user_id,
				emoji,
			} => {
				let is_me = user_id == self.me.id;
				for message in self.copies_mut(channel_id, message_id) {
					if let Some(reaction) = message.reactions.iter_mut().find(|r| r.emoji.is_same(&emoji))
						&& (!is_me || reaction.me)
					{
						reaction.count = reaction.count.saturating_sub(1);
						reaction.me &= !is_me;
					}
					message.reactions.retain(|r| r.count > 0);
				}
			}
			Update::ReactionsClear {
				channel_id,
				message_id,
				emoji,
			} => {
				for message in self.copies_mut(channel_id, message_id) {
					match &emoji {
						Some(emoji) => message.reactions.retain(|r| !r.emoji.is_same(emoji)),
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

			Update::VoiceStatesSet(states) => states.into_iter().for_each(|state| self.set_voice_state(state)),
			Update::CallSet(call) => self.set_call(call),
			Update::CallEnd(channel) => {
				self.calls.remove(&channel);
				self.voice_states.retain(|_, state| state.channel_id != Some(channel));
			}
			// These are about our own connection, which isn't kept here.
			Update::VoiceServer(_) | Update::VoiceRefused { .. } => {}
		}
	}

	fn remove_channel(&mut self, channel: &Channel) {
		self.dms.retain(|c| c.id != channel.id);
		for guild in &mut self.guilds {
			// The threads in it are gone too. Channels stay when their category is deleted.
			(guild.channels).retain(|c| c.id != channel.id && (!c.is_thread() || c.parent_id != Some(channel.id)));
		}
		self.logs.remove(&channel.id);
		self.read_marks.remove(&channel.id);
		self.calls.remove(&channel.id);
		self.voice_states
			.retain(|_, state| state.channel_id != Some(channel.id));
		if let Some(parent) = channel.parent_id {
			for message in self.copies_mut(parent, channel.id) {
				message.thread = None;
			}
		}
	}

	pub fn message(&self, channel: Id, message: Id) -> Option<&Message> {
		let context = self.context.as_ref().filter(|context| context.channel == channel);
		let logs = [self.logs.get(&channel), context.map(|context| &context.log)];
		logs.into_iter().flatten().find_map(|log| {
			let index = log.messages.binary_search_by_key(&message, |m| m.id).ok()?;
			Some(&log.messages[index])
		})
	}

	fn logs_mut(&mut self, channel: Id) -> impl Iterator<Item = &mut Log> {
		let context = self.context.as_mut().filter(|context| context.channel == channel);
		(self.logs.get_mut(&channel).into_iter()).chain(context.map(|context| &mut context.log))
	}

	/// The same message can be in the newest ones and in the place that is being shown.
	fn copies_mut(&mut self, channel: Id, message: Id) -> impl Iterator<Item = &mut Message> {
		self.logs_mut(channel).filter_map(move |log| {
			let index = log.messages.binary_search_by_key(&message, |m| m.id).ok()?;
			Some(&mut log.messages[index])
		})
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
	use crate::net::types::{Quiet, parse_dispatch};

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

	fn thread(id: u64, parent: u64, joined: bool) -> Value {
		let member = json!({"id": id.to_string(), "user_id": ME.to_string(), "flags": 1, "muted": false});
		json!({
			"id": id.to_string(), "type": 11, "guild_id": "10", "parent_id": parent.to_string(), "name": "talk",
			"message_count": 2, "last_message_id": null, "member": if joined { member } else { Value::Null },
			"thread_metadata": {"archived": false, "locked": false, "archive_timestamp": "2026-12-29T22:05:09.850Z"},
		})
	}

	fn store_with_threads() -> Store {
		let mut store = Store::default();
		let guild = json!({
			"id": "10", "properties": {"name": "Guild"}, "threads": [thread(200, 20, true)],
			"channels": [{"id": "20", "type": 0, "name": "general"}, {"id": "21", "type": 2, "name": "Voice"}],
		});
		let ready = json!({"session_id": "s", "user": {"id": ME.to_string(), "username": "me"}, "guilds": [guild]});
		apply(&mut store, "READY", ready);
		store
	}

	#[test]
	fn threads_of_a_channel() {
		let mut store = store_with_threads();
		let ids = |store: &Store| {
			let threads = store.threads_of(store.channel(Id(20)).unwrap());
			threads.iter().map(|c| (c.id.0, c.member.is_some())).collect::<Vec<_>>()
		};
		assert_eq!(ids(&store), [(200, true)]);

		// The other ones come later, with the memberships next to them.
		let member = json!({"id": "200", "user_id": ME.to_string(), "flags": 1});
		let sync = json!({"guild_id": "10", "threads": [thread(200, 20, false), thread(201, 20, false)],
			"members": [member]});
		apply(&mut store, "THREAD_LIST_SYNC", sync);
		assert_eq!(ids(&store), [(201, false), (200, true)]);

		// Changes don't repeat our membership.
		apply(&mut store, "THREAD_UPDATE", thread(200, 20, false));
		assert_eq!(ids(&store), [(201, false), (200, true)]);
		let left = |user: u64| json!({"id": "200", "guild_id": "10", "removed_member_ids": [user.to_string()]});
		apply(&mut store, "THREAD_MEMBERS_UPDATE", left(BOB));
		assert_eq!(ids(&store), [(201, false), (200, true)]);
		apply(&mut store, "THREAD_MEMBERS_UPDATE", left(ME));
		assert_eq!(ids(&store), [(201, false), (200, false)]);

		// Archived ones aren't in that list, so being in one of them stays as it was.
		let mut archived = thread(202, 20, true);
		archived["thread_metadata"]["archived"] = json!(true);
		apply(&mut store, "THREAD_CREATE", archived);
		let sync = json!({"guild_id": "10", "threads": [thread(200, 20, false), thread(201, 20, false)],
			"members": []});
		apply(&mut store, "THREAD_LIST_SYNC", sync);
		assert_eq!(ids(&store), [(202, true), (201, false), (200, false)]);
		apply(
			&mut store,
			"THREAD_DELETE",
			json!({"id": "202", "guild_id": "10", "parent_id": "20", "type": 11}),
		);

		// Only about another channel.
		let sync = json!({"guild_id": "10", "channel_ids": ["99"], "threads": [], "members": []});
		apply(&mut store, "THREAD_LIST_SYNC", sync);
		assert_eq!(ids(&store).len(), 2);
		apply(
			&mut store,
			"THREAD_DELETE",
			json!({"id": "201", "guild_id": "10", "parent_id": "20", "type": 11}),
		);
		assert_eq!(ids(&store), [(200, false)]);
		// Without its channel, there's no way to get to it.
		apply(
			&mut store,
			"CHANNEL_DELETE",
			json!({"id": "20", "type": 0, "guild_id": "10"}),
		);
		assert!(store.channel(Id(200)).is_none());
	}

	#[test]
	fn threads_are_new_only_for_those_in_them() {
		let mut store = store_with_threads();
		apply(&mut store, "THREAD_CREATE", thread(201, 20, false));
		for id in [200, 201] {
			let mut message = message(id + 100, BOB);
			message["channel_id"] = json!(id.to_string());
			let update = parse_dispatch("MESSAGE_CREATE", message.clone()).unwrap().unwrap();
			let Update::MessageCreate(parsed) = &update else {
				panic!()
			};
			assert_eq!(store.should_notify(parsed), id == 200);
			store.apply(update);
			// The first one makes a mark, so nothing is known before the second one.
			message["id"] = json!((id + 110).to_string());
			apply(&mut store, "MESSAGE_CREATE", message);
			assert_eq!(store.is_unread(store.channel(Id(id)).unwrap()), id == 200, "{id}");
		}
		assert_eq!(store.channel(Id(200)).unwrap().message_count, 4);

		// Someone can turn off a single thread.
		let quiet = json!({"id": "200", "user_id": ME.to_string(), "guild_id": "10", "flags": 1, "muted": true});
		apply(&mut store, "THREAD_MEMBER_UPDATE", quiet);
		assert!(!store.is_unread(store.channel(Id(200)).unwrap()));
	}

	#[test]
	fn thread_of_a_message() {
		let mut store = store_with_threads();
		store.open_log(Id(20));
		let mut plain = message(200, BOB);
		plain["thread"] = thread(200, 20, false);
		let mut announcement = message(300, BOB);
		announcement["type"] = json!(18);
		announcement["message_reference"] = json!({"channel_id": "200", "type": 0});
		apply(&mut store, "MESSAGE_CREATE", plain);
		apply(&mut store, "MESSAGE_CREATE", announcement);
		for id in [200, 300] {
			let message = store.message(Id(20), Id(id)).unwrap();
			assert_eq!(store.thread_at(message).map(|c| c.id), Some(Id(200)));
		}
		apply(
			&mut store,
			"THREAD_DELETE",
			json!({"id": "200", "guild_id": "10", "parent_id": "20", "type": 11}),
		);
		for id in [200, 300] {
			assert!(store.thread_at(store.message(Id(20), Id(id)).unwrap()).is_none());
		}
	}

	#[test]
	fn member_list() {
		let person = |id: u64, status: &str| {
			json!({"member": {
				"user": {"id": id.to_string(), "username": format!("user{id}")}, "nick": null, "roles": [],
				"presence": {"status": status, "mobile": false, "afk": false,
					"custom_status": {"text": "busy", "emoji_id": null, "emoji_name": "🔥"}},
			}})
		};
		let group = |id: &str, count: u32| json!({"id": id, "count": count});
		let title = |id: &str, count: u32| json!({"group": group(id, count)});
		let update = |store: &mut Store, channel: &str, groups: Value, range: [u32; 2], items: Value| {
			let ops = json!([{"op": "SYNC", "range": range, "items": items}]);
			let update = json!({
				"guild_id": "10", "id": channel, "channel_id": channel, "member_count": 3, "online_count": 2,
				"groups": groups, "ops": ops,
			});
			apply(store, "GUILD_MEMBER_LIST_UPDATE", update);
		};
		let mut store = store();
		let shown = |store: &Store| {
			let mut people: Vec<_> = (store.member_list.people.iter())
				.map(|(place, person)| (*place, person.user.0, person.status))
				.collect();
			people.sort_by_key(|(place, ..)| *place);
			people
		};

		let groups = json!([group("online", 2), group("offline", 1)]);
		let items = json!([
			title("online", 2),
			person(1, "online"),
			person(2, "dnd"),
			title("offline", 1),
			person(3, "offline")
		]);
		update(&mut store, "20", groups, [0, 99], items);
		let expected = [
			(1, 1, Some(Status::Online)),
			(2, 2, Some(Status::DoNotDisturb)),
			(4, 3, None),
		];
		assert_eq!(shown(&store), expected);
		assert_eq!(store.member_list.people[&1].text, "🔥 busy");
		assert_eq!(store.user_name(Some(Id(10)), Id(3)), "user3");

		// Someone left, so everything moves up.
		let groups = json!([group("online", 1), group("offline", 1)]);
		let items = json!([
			title("online", 1),
			person(2, "idle"),
			title("offline", 1),
			person(3, "offline")
		]);
		update(&mut store, "20", groups, [0, 99], items);
		assert_eq!(shown(&store), [(1, 2, Some(Status::Idle)), (3, 3, None)]);
		assert_eq!(store.member_list.length(), 4);

		// Another channel starts over.
		update(
			&mut store,
			"21",
			json!([group("online", 1)]),
			[0, 99],
			json!([title("online", 1), person(1, "online")]),
		);
		assert_eq!(shown(&store), [(1, 1, Some(Status::Online))]);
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
		assert_eq!(store.related(crate::net::types::relationship::FRIEND), [Id(BOB)]);
		assert_eq!(store.related(crate::net::types::relationship::BLOCKED), [Id(3)]);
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
		apply(&mut store, "GUILD_MEMBER_UPDATE", member.clone());
		assert_eq!(store.user_name(guild, Id(BOB)), "Bobby");
		assert_eq!(store.user_name(None, Id(BOB)), "bob");
		assert_eq!(store.user_color(guild, Id(BOB)), Some(255));

		// They leave the community in the middle of a call.
		apply(
			&mut store,
			"GUILD_MEMBER_REMOVE",
			json!({"guild_id": "10", "user": {"id": "2"}}),
		);
		let left =
			json!({"guild_id": "10", "user_id": "2", "channel_id": null, "connection_id": "x", "member": member});
		apply(&mut store, "VOICE_STATE_UPDATE", left);
		assert!(!store.guilds[0].members.contains_key(&Id(BOB)));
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
		store.add_page(Id(20), Page::Latest, page((152..202).rev()));
		assert_eq!(ids(&store), (152..=202).collect::<Vec<_>>());
		assert!(store.log(Id(20)).unwrap().has_older);

		store.add_page(Id(20), Page::Before(Id(152)), page((149..152).rev()));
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
		store.add_page(Id(20), Page::Latest, Ok(Vec::new()));
		let log = store.log(Id(20)).unwrap();
		assert!(log.loaded && !log.loading && !log.has_older);
	}

	#[test]
	fn sending() {
		let mut store = store();
		let pending = |nonce: &str| Pending {
			nonce: nonce.into(),
			content: "hi".into(),
			..Pending::default()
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
		store.add_page(Id(20), Page::Latest, page([200]));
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
	fn unread_from_here() {
		let mut store = store();
		store.open_log(Id(20));
		// Messages from the history don't have this.
		let mut history = page((900..950).rev()).unwrap();
		history.iter_mut().for_each(|message| message.guild_id = None);
		store.add_page(Id(20), Page::Latest, Ok(history));
		store.mark_read(Id(20));

		assert_eq!(store.mark_unread(Id(20), Id(940)), Some((Id(939), 0)));
		assert_eq!(store.read_marks[&Id(20)].last_read, Some(Id(939)));

		// Only what is for us counts, which is everything in a direct message.
		let mention = |id: u64| {
			let mut message = message(id, BOB);
			message["mentions"] = json!([{"id": "1", "username": "me"}]);
			serde_json::from_value(message).unwrap()
		};
		store.add_page(Id(20), Page::Latest, Ok(vec![mention(951), mention(950)]));
		assert_eq!(store.mark_unread(Id(20), Id(951)), Some((Id(950), 1)));
		store.open_log(Id(30));
		let mut direct = page((900..950).rev()).unwrap();
		for message in &mut direct {
			(message.channel_id, message.guild_id) = (Id(30), None);
		}
		store.add_page(Id(30), Page::Latest, Ok(direct));
		assert_eq!(store.mark_unread(Id(30), Id(947)), Some((Id(946), 3)));
		assert_eq!(store.dm_mentions(), 3);

		// Nobody knows what's in front of the oldest one.
		assert!(!store.has_message_before(Id(20), Id(900)));
		assert_eq!(store.mark_unread(Id(20), Id(900)), None);
		assert_eq!(store.read_marks[&Id(20)].last_read, Some(Id(950)));
	}

	#[test]
	fn a_place_in_the_history() {
		let mut store = store();
		let shown = |store: &Store| -> Vec<u64> {
			store
				.shown_log(Id(20))
				.unwrap()
				.messages
				.iter()
				.map(|m| m.id.0)
				.collect()
		};
		store.open_log(Id(20));
		store.add_page(Id(20), Page::Latest, page((900..950).rev()));

		store.open_context(Id(20), Id(100));
		assert!(shown(&store).is_empty());
		// Something else that was still on its way.
		store.add_page(Id(20), Page::Around(Id(700)), page((680..720).rev()));
		assert!(shown(&store).is_empty());

		store.add_page(Id(20), Page::Around(Id(100)), page((75..125).rev()));
		assert_eq!(shown(&store), (75..=104).collect::<Vec<_>>());
		assert!(store.context.as_ref().unwrap().has_newer);

		store.add_page(Id(20), Page::Before(Id(75)), page((70..75).rev()));
		store.add_page(Id(20), Page::After(Id(104)), page((105..110).rev()));
		assert_eq!(shown(&store), (70..110).collect::<Vec<_>>());
		assert!(!store.context.as_ref().unwrap().has_newer);
		assert!(!store.context.as_ref().unwrap().log.has_older);

		// Changes reach both.
		assert!(store.message(Id(20), Id(100)).is_some() && store.message(Id(20), Id(900)).is_some());
		let gone = json!({"ids": ["100", "900"], "channel_id": "20"});
		apply(&mut store, "MESSAGE_DELETE_BULK", gone);
		assert!(store.message(Id(20), Id(100)).is_none() && store.message(Id(20), Id(900)).is_none());

		store.context = None;
		assert_eq!(shown(&store).len(), 49);
	}

	#[test]
	fn notifications() {
		let mut store = store();
		let parse = |value: Value| -> Message { serde_json::from_value(value).unwrap() };
		let plain = parse(message(300, BOB));
		let mut mention = message(301, BOB);
		mention["mentions"] = json!([{"id": "1", "username": "me"}]);
		let mention = parse(mention);
		let mut everyone = message(302, BOB);
		everyone["mention_everyone"] = json!(true);
		let everyone = parse(everyone);

		let decide = |store: &Store| [&plain, &mention, &everyone].map(|m| store.should_notify(m));
		assert_eq!(decide(&store), [true, true, true]);
		assert!(!store.should_notify(&parse(message(303, ME))));

		let update = json!({"id": "10", "name": "Guild", "default_message_notifications": 1});
		apply(&mut store, "GUILD_UPDATE", update);
		assert_eq!(decide(&store), [false, true, true]);

		let set = |store: &mut Store, settings: Value| {
			let mut all =
				json!({"guild_id": "10", "message_notifications": 3, "muted": false, "channel_overrides": null});
			for (key, value) in settings.as_object().unwrap() {
				all[key] = value.clone();
			}
			apply(store, "USER_GUILD_SETTINGS_UPDATE", all);
		};
		set(&mut store, json!({"suppress_everyone": true}));
		assert_eq!(decide(&store), [false, true, false]);
		set(&mut store, json!({"message_notifications": 2}));
		assert_eq!(decide(&store), [false, false, false]);
		set(
			&mut store,
			json!({"message_notifications": 2, "channel_overrides": {"20": {"message_notifications": 0}}}),
		);
		assert_eq!(decide(&store), [true, true, true]);

		// A muted channel isn't unread, unless there is a mention.
		set(
			&mut store,
			json!({"channel_overrides": {"20": {"message_notifications": 3, "muted": true}}}),
		);
		assert_eq!(decide(&store), [false, true, true]);
		apply(&mut store, "MESSAGE_CREATE", message(300, BOB));
		assert!(!store.is_unread(store.channel(Id(20)).unwrap()));
		assert_eq!(store.guild_unread(&store.guilds[0]), (false, 0));
		assert_eq!(store.mark_read(Id(20)), Some(Id(300)));
		store.add_message(mention.clone());
		assert_eq!(store.guild_unread(&store.guilds[0]), (true, 1));

		// Muting can end by itself.
		let muted_until =
			|time: &str| json!({"muted": true, "mute_config": {"end_time": time}, "message_notifications": 0});
		set(&mut store, muted_until("2020-01-01T00:00:00Z"));
		assert_eq!(decide(&store), [true, true, true]);
		set(&mut store, muted_until("2920-01-01T00:00:00Z"));
		assert_eq!(decide(&store), [false, true, true]);

		apply(&mut store, "USER_SETTINGS_UPDATE", json!({"status": "dnd"}));
		assert_eq!(decide(&store), [false, false, false]);
	}

	#[test]
	fn voice_channels_and_calls() {
		let mut store = store();
		let people = |store: &Store, channel: u64| -> Vec<u64> {
			store
				.in_voice(Id(channel))
				.iter()
				.map(|state| state.user_id.0)
				.collect()
		};
		let state = |user: u64, channel: Value| json!({"guild_id": "10", "user_id": user.to_string(), "connection_id": format!("c{user}"), "channel_id": channel});

		apply(&mut store, "VOICE_STATE_UPDATE", state(1, json!("21")));
		apply(&mut store, "VOICE_STATE_UPDATE", state(2, json!("21")));
		assert_eq!(people(&store, 21), [2, 1]); // Bob, me
		apply(&mut store, "VOICE_STATE_UPDATE", state(2, json!("22")));
		assert_eq!((people(&store, 21), people(&store, 22)), (vec![1], vec![2]));
		apply(&mut store, "VOICE_STATE_UPDATE", state(2, Value::Null));
		assert!(people(&store, 22).is_empty());

		let call =
			json!({"channel_id": "30", "ringing": ["1"], "voice_states": [{"user_id": "2", "connection_id": "c9"}]});
		apply(&mut store, "CALL_CREATE", call);
		assert_eq!(store.incoming_call(), Some(Id(30)));
		assert_eq!(people(&store, 30), [2]);
		assert!(store.has_call(Id(30)));
		apply(
			&mut store,
			"CALL_UPDATE",
			json!({"channel_id": "30", "ringing": [], "voice_states": [{"user_id": "1", "connection_id": "c8"}]}),
		);
		assert_eq!(store.incoming_call(), None);
		// We are only in there ourselves.
		assert_eq!(people(&store, 30), [1]);
		assert!(!store.has_call(Id(30)));
		apply(&mut store, "CALL_DELETE", json!({"channel_id": "30"}));
		assert!(!store.calls.contains_key(&Id(30)));
	}

	#[test]
	fn permissions() {
		use permission::*;

		let role = |id: &str, position: i32, permissions: u64| json!({"id": id, "name": id, "position": position, "permissions": permissions.to_string()});
		let overwrite = |id: &str, kind: u32, allow: u64, deny: u64| json!({"id": id, "type": kind, "allow": allow.to_string(), "deny": deny.to_string()});
		let member = |id: u64, roles: &[&str]| json!({"user": {"id": id.to_string(), "username": "x"}, "roles": roles});
		let guild = json!({
			"id": "10", "properties": {"name": "Guild", "owner_id": "3"},
			"roles": [
				role("10", 0, VIEW_CHANNEL | CONNECT), role("11", 1, MOVE_MEMBERS), role("12", 2, 0),
				role("13", 3, ADMINISTRATOR),
			],
			"members": [member(ME, &["11", "12"]), member(BOB, &["11"]), member(3, &[]), member(4, &["13"])],
			"channels": [
				{"id": "20", "type": 2, "name": "voice", "permission_overwrites": [
					overwrite("10", 0, SPEAK, VIEW_CHANNEL | CONNECT), overwrite("11", 0, VIEW_CHANNEL, SPEAK),
					overwrite("12", 0, SPEAK, 0), overwrite("2", 1, CONNECT, MOVE_MEMBERS),
				]},
				{"id": "21", "type": 11, "name": "thread", "parent_id": "20"},
			],
		});
		let mut store = Store::default();
		let ready = json!({"session_id": "s", "user": {"id": ME.to_string(), "username": "me"}, "guilds": [guild]});
		apply(&mut store, "READY", ready);

		let of = |user: u64, channel: u64| store.permissions_of(Id(user), Id(10), store.channel(Id(channel)));
		assert_eq!(of(ME, 0), VIEW_CHANNEL | CONNECT | MOVE_MEMBERS);
		// One role says no and the other one yes, so it's yes.
		assert_eq!(of(ME, 20), VIEW_CHANNEL | SPEAK | MOVE_MEMBERS);
		assert_eq!(of(ME, 21), of(ME, 20));
		assert_eq!(of(BOB, 20), VIEW_CHANNEL | CONNECT);
		assert_eq!((of(3, 20), of(4, 20)), (u64::MAX, u64::MAX));
		// Someone that we know nothing about.
		assert_eq!(of(99, 0), VIEW_CHANNEL | CONNECT);
		assert!(store.is_allowed(store.channel(Id(20)).unwrap(), SPEAK | MOVE_MEMBERS));
		assert!(!store.is_allowed(store.channel(Id(20)).unwrap(), SPEAK | CONNECT));

		let above = [ME, BOB, 3, 4].map(|user| store.is_above(Id(10), Id(user)));
		assert_eq!(above, [false, true, false, false]);
		let below: Vec<u64> = store.roles_below(Id(10)).iter().map(|role| role.id.0).collect();
		assert_eq!(below, [11]);
	}

	#[test]
	fn changing_notifications_keeps_the_others() {
		let mut store = store_with_threads();
		let other = json!({"collapsed": true, "message_notifications": 1, "muted": false, "flags": 4});
		let settings = json!({"guild_id": "10", "message_notifications": 3, "channel_overrides": {"21": other}});
		apply(&mut store, "USER_GUILD_SETTINGS_UPDATE", settings);
		let channel = store.channel(Id(20)).unwrap();
		let mut level = store.notification_level(channel);
		assert!(!level.is_muted());
		level.message_notifications = notify_about::NOTHING;
		level.mute(Quiet::For(Duration::from_secs(900)));
		let sent = serde_json::to_value(store.notification_levels_with(channel, level)).unwrap();
		assert_eq!(sent["21"]["collapsed"], true);
		assert_eq!(sent["21"]["flags"], 4);
		assert_eq!(sent["20"]["message_notifications"], 2);
		assert_eq!(sent["20"]["mute_config"]["selected_time_window"], 900);

		// It comes back the way that it was sent.
		apply(
			&mut store,
			"USER_GUILD_SETTINGS_UPDATE",
			json!({"guild_id": "10", "channel_overrides": sent}),
		);
		let level = store.notification_level(store.channel(Id(20)).unwrap());
		assert!(level.is_muted() && level.muted_until().is_some());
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
			..Pending::default()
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
