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

//! The parts of the Fluxer API objects that Fluster uses.
//!
//! Everything here is lenient on purpose: servers of different versions add and
//! drop fields all the time, and one odd field must not make a channel unreadable.

use std::{collections::HashMap, fmt, time::Duration};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;

/// A snowflake. They are decimal strings on the wire, because they don't fit in a JavaScript number.
#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(pub u64);

impl fmt::Display for Id {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		self.0.fmt(f)
	}
}

impl fmt::Debug for Id {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		self.0.fmt(f)
	}
}

impl Serialize for Id {
	fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
		s.collect_str(&self.0)
	}
}

impl<'de> Deserialize<'de> for Id {
	fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
		#[derive(Deserialize)]
		#[serde(untagged)]
		enum Raw {
			Text(String),
			Number(u64),
		}

		match Raw::deserialize(d)? {
			Raw::Text(s) => s.parse().map(Id).map_err(serde::de::Error::custom),
			Raw::Number(n) => Ok(Id(n)),
		}
	}
}

/// `null` counts as the default value, like a missing field does.
fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
	Ok(Option::deserialize(d)?.unwrap_or_default())
}

/// Permissions are more bits than some languages have in a number, so they come as text.
fn bits<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
	Ok(match Value::deserialize(d)? {
		Value::String(text) => text.parse().unwrap_or_default(),
		value => value.as_u64().unwrap_or_default(),
	})
}

/// Read a list, and skip the items that can't be read instead of losing the whole list.
fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
	let items: Option<Vec<Value>> = Option::deserialize(d)?;
	Ok(parse_list(items.unwrap_or_default()))
}

pub fn parse_list<T: DeserializeOwned>(items: Vec<Value>) -> Vec<T> {
	(items.into_iter())
		.filter_map(|item| match serde_json::from_value(item) {
			Ok(item) => Some(item),
			Err(e) => {
				tracing::warn!("Skipped a {}: {e}", std::any::type_name::<T>());
				None
			}
		})
		.collect()
}

#[derive(Debug, Clone, Deserialize)]
pub struct Discovery {
	pub endpoints: Endpoints,
	#[serde(default, deserialize_with = "nullable")]
	pub features: Features,
	#[serde(default)]
	pub limits: Value,
}

impl Discovery {
	/// How big a file can be, if the server says so. Communities can have higher limits than this one.
	pub fn max_file_size(&self) -> Option<u64> {
		let rules = self.limits["rules"].as_array()?;
		(rules.iter())
			.find(|rule| rule["id"] == "default")
			.and_then(|rule| rule["overrides"]["max_attachment_file_size"].as_u64())
	}
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Features {
	/// Files go to the storage directly, instead of through the API.
	#[serde(default, deserialize_with = "nullable")]
	pub presigned_attachment_uploads: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Endpoints {
	pub api_client: String,
	pub gateway: String,
	pub media: String,
	pub webapp: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct User {
	pub id: Id,
	#[serde(default, deserialize_with = "nullable")]
	pub username: String,
	#[serde(default)]
	pub global_name: Option<String>,
	#[serde(default)]
	pub avatar: Option<String>,
	#[serde(default, deserialize_with = "nullable")]
	pub bot: bool,
}

impl User {
	pub fn display_name(&self) -> &str {
		match &self.global_name {
			Some(name) if !name.is_empty() => name,
			_ if self.username.is_empty() => "Unknown user",
			_ => &self.username,
		}
	}
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Member {
	/// Absent on messages, where the author is next to it.
	#[serde(default)]
	pub user: Option<User>,
	#[serde(default)]
	pub nick: Option<String>,
	#[serde(default, deserialize_with = "nullable")]
	pub roles: Vec<Id>,
	/// They can't say anything before this.
	#[serde(default)]
	pub communication_disabled_until: Option<jiff::Timestamp>,
}

impl Member {
	pub fn is_timed_out(&self) -> bool {
		(self.communication_disabled_until).is_some_and(|until| until > jiff::Timestamp::now())
	}
}

#[derive(Debug, Clone, Deserialize)]
pub struct Role {
	pub id: Id,
	#[serde(default, deserialize_with = "nullable")]
	pub name: String,
	#[serde(default, deserialize_with = "nullable")]
	pub color: u32,
	#[serde(default, deserialize_with = "nullable")]
	pub position: i32,
	/// See [`permission`].
	#[serde(default, deserialize_with = "bits")]
	pub permissions: u64,
}

/// What people can be allowed to do. Each one is a bit.
pub mod permission {
	pub const CREATE_INVITE: u64 = 1;
	pub const KICK_MEMBERS: u64 = 1 << 1;
	pub const BAN_MEMBERS: u64 = 1 << 2;
	pub const ADMINISTRATOR: u64 = 1 << 3;
	pub const MANAGE_CHANNELS: u64 = 1 << 4;
	pub const ADD_REACTIONS: u64 = 1 << 6;
	pub const STREAM: u64 = 1 << 9;
	pub const VIEW_CHANNEL: u64 = 1 << 10;
	pub const SEND_MESSAGES: u64 = 1 << 11;
	pub const MANAGE_MESSAGES: u64 = 1 << 13;
	pub const ATTACH_FILES: u64 = 1 << 15;
	pub const READ_HISTORY: u64 = 1 << 16;
	pub const CONNECT: u64 = 1 << 20;
	pub const SPEAK: u64 = 1 << 21;
	pub const MUTE_MEMBERS: u64 = 1 << 22;
	pub const DEAFEN_MEMBERS: u64 = 1 << 23;
	pub const MOVE_MEMBERS: u64 = 1 << 24;
	pub const MANAGE_ROLES: u64 = 1 << 28;
	pub const MODERATE_MEMBERS: u64 = 1 << 40;
	pub const PIN_MESSAGES: u64 = 1 << 51;
}

/// What is different in one channel, for a role or for one person.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Overwrite {
	pub id: Id,
	/// One of these two.
	#[serde(rename = "type", default, deserialize_with = "nullable")]
	pub kind: u32,
	#[serde(default, deserialize_with = "bits")]
	pub allow: u64,
	#[serde(default, deserialize_with = "bits")]
	pub deny: u64,
}

impl Overwrite {
	pub const ROLE: u32 = 0;
	pub const MEMBER: u32 = 1;

	/// Whether it allows or denies something. Nothing means that it doesn't say.
	pub fn get(&self, permission: u64) -> Option<bool> {
		match () {
			_ if self.allow & permission != 0 => Some(true),
			_ if self.deny & permission != 0 => Some(false),
			_ => None,
		}
	}

	pub fn set(&mut self, permission: u64, is_allowed: Option<bool>) {
		self.allow &= !permission;
		self.deny &= !permission;
		match is_allowed {
			Some(true) => self.allow |= permission,
			Some(false) => self.deny |= permission,
			None => {}
		}
	}
}

pub mod channel_type {
	pub const GUILD_TEXT: u32 = 0;
	pub const DM: u32 = 1;
	pub const GUILD_VOICE: u32 = 2;
	pub const GROUP_DM: u32 = 3;
	pub const GUILD_CATEGORY: u32 = 4;
	pub const GUILD_ANNOUNCEMENT: u32 = 5;
	pub const ANNOUNCEMENT_THREAD: u32 = 10;
	pub const PUBLIC_THREAD: u32 = 11;
	pub const PRIVATE_THREAD: u32 = 12;
	pub const GUILD_STAGE_VOICE: u32 = 13;
	pub const GUILD_FORUM: u32 = 15;
	/// A forum where the pictures are what matters.
	pub const GUILD_MEDIA: u32 = 16;
	pub const GUILD_LINK: u32 = 998;
	pub const DM_PERSONAL_NOTES: u32 = 999;
}

#[derive(Debug, Clone, Deserialize)]
pub struct Channel {
	pub id: Id,
	#[serde(rename = "type")]
	pub kind: u32,
	#[serde(default)]
	pub guild_id: Option<Id>,
	#[serde(default)]
	pub name: Option<String>,
	#[serde(default)]
	pub topic: Option<String>,
	#[serde(default)]
	pub url: Option<String>,
	#[serde(default, deserialize_with = "nullable")]
	pub position: i32,
	#[serde(default)]
	pub parent_id: Option<Id>,
	#[serde(default)]
	pub last_message_id: Option<Id>,
	#[serde(default, deserialize_with = "lenient")]
	pub recipients: Vec<User>,
	#[serde(default, deserialize_with = "lenient")]
	pub permission_overwrites: Vec<Overwrite>,

	/// Of voice, in bits per second.
	#[serde(default)]
	pub bitrate: Option<u32>,
	/// How many people can be in there. With 0, it doesn't matter.
	#[serde(default, deserialize_with = "nullable")]
	pub user_limit: u32,

	/// Only threads have these three.
	#[serde(default)]
	pub thread_metadata: Option<ThreadMetadata>,
	#[serde(default, deserialize_with = "nullable")]
	pub message_count: u32,
	/// Nothing if we didn't join it.
	#[serde(default)]
	pub member: Option<ThreadMember>,
}

/// Threads are channels inside of other channels.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ThreadMetadata {
	/// Nobody wrote anything in a while. Writing something brings it back.
	#[serde(default, deserialize_with = "nullable")]
	pub archived: bool,
	#[serde(default)]
	pub archive_timestamp: Option<jiff::Timestamp>,
	/// Only moderators can write in it.
	#[serde(default, deserialize_with = "nullable")]
	pub locked: bool,
}

/// Someone in a thread. Everything but the ID of the user is about our own membership.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ThreadMember {
	/// The thread.
	#[serde(default)]
	pub id: Option<Id>,
	#[serde(default)]
	pub user_id: Option<Id>,
	/// What we want to be told about, see [`thread_flags`].
	#[serde(default, deserialize_with = "nullable")]
	pub flags: u32,
	#[serde(default, deserialize_with = "nullable")]
	muted: bool,
	#[serde(default)]
	mute_config: Option<MuteConfig>,
}

pub mod thread_flags {
	pub const ALL_MESSAGES: u32 = 1 << 1;
	pub const ONLY_MENTIONS: u32 = 1 << 2;
	pub const NO_MESSAGES: u32 = 1 << 3;
}

impl ThreadMember {
	pub fn is_muted(&self) -> bool {
		is_muted(self.muted, self.mute_config.as_ref())
	}

	pub fn muted_until(&self) -> Option<jiff::Timestamp> {
		self.mute_config.as_ref()?.end_time
	}

	/// One of [`notify_about`], or [`None`] for mentions.
	pub fn wanted(&self) -> Option<u32> {
		match self.flags {
			flags if flags & thread_flags::ALL_MESSAGES != 0 => Some(notify_about::EVERYTHING),
			flags if flags & thread_flags::NO_MESSAGES != 0 => Some(notify_about::NOTHING),
			flags if flags & thread_flags::ONLY_MENTIONS != 0 => None,
			_ => Some(notify_about::INHERIT),
		}
	}
}

impl Channel {
	/// Whether it's mostly there for its messages.
	pub fn is_text(&self) -> bool {
		use channel_type::*;
		matches!(
			self.kind,
			GUILD_TEXT | DM | GROUP_DM | GUILD_ANNOUNCEMENT | DM_PERSONAL_NOTES
		) || self.is_thread()
	}

	/// People can write in voice channels too.
	pub fn has_messages(&self) -> bool {
		self.is_text() || self.is_voice()
	}

	pub fn is_thread(&self) -> bool {
		use channel_type::*;
		matches!(self.kind, ANNOUNCEMENT_THREAD | PUBLIC_THREAD | PRIVATE_THREAD)
	}

	/// Forums have nothing but threads.
	pub fn is_forum(&self) -> bool {
		matches!(self.kind, channel_type::GUILD_FORUM | channel_type::GUILD_MEDIA)
	}

	/// Whether people can start threads from its messages.
	pub fn can_have_threads(&self) -> bool {
		matches!(self.kind, channel_type::GUILD_TEXT | channel_type::GUILD_ANNOUNCEMENT)
	}

	pub fn is_archived(&self) -> bool {
		self.thread_metadata.as_ref().is_some_and(|thread| thread.archived)
	}

	pub fn is_locked(&self) -> bool {
		self.thread_metadata.as_ref().is_some_and(|thread| thread.locked)
	}

	pub fn is_voice(&self) -> bool {
		matches!(self.kind, channel_type::GUILD_VOICE | channel_type::GUILD_STAGE_VOICE)
	}
}

#[derive(Debug, Clone, Deserialize)]
pub struct GuildProperties {
	#[serde(default, deserialize_with = "nullable")]
	pub name: String,
	#[serde(default)]
	pub icon: Option<String>,
	/// They can do everything.
	#[serde(default)]
	pub owner_id: Option<Id>,
	/// What members are notified about if they didn't choose anything. One of [`notify_about`].
	#[serde(default, deserialize_with = "nullable")]
	pub default_message_notifications: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GuildReady {
	pub id: Id,
	#[serde(default, deserialize_with = "nullable")]
	pub unavailable: bool,
	#[serde(default)]
	pub properties: Option<GuildProperties>,
	#[serde(default, deserialize_with = "lenient")]
	pub roles: Vec<Role>,
	#[serde(default, deserialize_with = "lenient")]
	pub channels: Vec<Channel>,
	/// Only the ones that we joined.
	#[serde(default, deserialize_with = "lenient")]
	pub threads: Vec<Channel>,
	#[serde(default, deserialize_with = "lenient")]
	pub members: Vec<Member>,
	#[serde(default, deserialize_with = "lenient")]
	pub voice_states: Vec<VoiceState>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GuildUpdate {
	pub id: Id,
	#[serde(flatten)]
	pub properties: GuildProperties,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReadState {
	/// ID of the channel.
	pub id: Id,
	#[serde(default, deserialize_with = "nullable")]
	pub mention_count: u32,
	#[serde(default)]
	pub last_message_id: Option<Id>,
}

/// How we stand to someone else.
pub mod relationship {
	pub const FRIEND: u32 = 1;
	pub const BLOCKED: u32 = 2;
	/// They want to be our friend.
	pub const INCOMING: u32 = 3;
	/// We want to be their friend.
	pub const OUTGOING: u32 = 4;
}

#[derive(Debug, Clone, Deserialize)]
pub struct Relationship {
	/// ID of the other user.
	pub id: Id,
	#[serde(rename = "type")]
	pub kind: u32,
	/// Absent in Ready, where the users are in their own list.
	#[serde(default)]
	pub user: Option<User>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Ready {
	pub session_id: String,
	pub user: User,
	#[serde(default, deserialize_with = "lenient")]
	pub guilds: Vec<GuildReady>,
	#[serde(default, deserialize_with = "lenient")]
	pub private_channels: Vec<Channel>,
	#[serde(default, deserialize_with = "lenient")]
	pub relationships: Vec<Relationship>,
	#[serde(default, deserialize_with = "lenient")]
	pub users: Vec<User>,
	#[serde(default, deserialize_with = "lenient")]
	pub read_states: Vec<ReadState>,
	#[serde(default)]
	pub user_settings: Option<UserSettings>,
	#[serde(default, deserialize_with = "lenient")]
	pub user_guild_settings: Vec<GuildSettings>,
}

/// What the others see next to the name.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Status {
	#[default]
	Online,
	Idle,
	DoNotDisturb,
	Invisible,
}

impl Status {
	pub const ALL: [Self; 4] = [Self::Online, Self::Idle, Self::DoNotDisturb, Self::Invisible];

	/// How the server calls it.
	pub fn name(self) -> &'static str {
		match self {
			Self::Online => "online",
			Self::Idle => "idle",
			Self::DoNotDisturb => "dnd",
			Self::Invisible => "invisible",
		}
	}

	pub fn from_name(name: &str) -> Option<Self> {
		Self::ALL.into_iter().find(|status| status.name() == name)
	}
}

/// A part of the list of everyone who can see a channel. The server sorts it, and only sends what we asked for.
#[derive(Debug, Clone, Deserialize)]
pub struct MemberListUpdate {
	pub guild_id: Id,
	pub channel_id: Id,
	#[serde(default, deserialize_with = "lenient")]
	pub groups: Vec<MemberGroup>,
	#[serde(default, deserialize_with = "lenient")]
	pub ops: Vec<MemberListChange>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MemberGroup {
	/// A role, `online` or `offline`.
	pub id: String,
	#[serde(default, deserialize_with = "nullable")]
	pub count: u32,
}

/// These items are now at these places.
#[derive(Debug, Clone, Deserialize)]
pub struct MemberListChange {
	/// Both ends belong to it.
	pub range: (u32, u32),
	#[serde(default, deserialize_with = "nullable")]
	pub items: Vec<MemberListItem>,
}

/// The titles of the groups are items too. They have no member, and are the same as in the list of groups.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct MemberListItem {
	#[serde(default)]
	pub member: Option<ListedMember>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ListedMember {
	#[serde(flatten)]
	pub member: Member,
	#[serde(default)]
	pub presence: Option<Presence>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Presence {
	#[serde(default, deserialize_with = "nullable")]
	pub status: String,
	#[serde(default)]
	pub custom_status: Option<CustomStatus>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct CustomStatus {
	#[serde(default, deserialize_with = "nullable")]
	pub text: String,
	/// An emoji, or the name of a custom one.
	#[serde(default, deserialize_with = "nullable")]
	pub emoji_name: String,
	#[serde(default)]
	pub emoji_id: Option<Id>,
}

/// The settings of the account that are used here.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UserSettings {
	/// These also hold the communities that aren't in any folder, all in the order that the person wants.
	#[serde(default, deserialize_with = "lenient")]
	pub guild_folders: Vec<GuildFolder>,
	#[serde(default)]
	pub status: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GuildFolder {
	#[serde(default, deserialize_with = "lenient")]
	pub guild_ids: Vec<Id>,
}

pub mod notify_about {
	pub const EVERYTHING: u32 = 0;
	pub const ONLY_MENTIONS: u32 = 1;
	pub const NOTHING: u32 = 2;
	/// Whatever applies to what this is a part of.
	pub const INHERIT: u32 = 3;
}

fn inherit() -> u32 {
	notify_about::INHERIT
}

/// What the person wants to be told about, in one community or in all direct messages.
#[derive(Debug, Clone, Deserialize)]
pub struct GuildSettings {
	/// `None` for the direct messages.
	#[serde(default)]
	pub guild_id: Option<Id>,
	#[serde(default, deserialize_with = "nullable")]
	pub suppress_everyone: bool,
	#[serde(default, deserialize_with = "nullable")]
	pub suppress_roles: bool,
	#[serde(flatten)]
	pub level: NotificationLevel,
	#[serde(default, deserialize_with = "nullable")]
	pub channel_overrides: HashMap<Id, NotificationLevel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotificationLevel {
	#[serde(default = "inherit")]
	pub message_notifications: u32,
	#[serde(default, deserialize_with = "nullable")]
	muted: bool,
	#[serde(default)]
	mute_config: Option<MuteConfig>,
	/// The rest isn't used here. The server forgets it if it isn't sent back.
	#[serde(default, deserialize_with = "nullable")]
	collapsed: bool,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	unread_badges: Option<u32>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	flags: Option<u32>,
}

impl Default for NotificationLevel {
	fn default() -> Self {
		Self {
			message_notifications: notify_about::INHERIT,
			muted: false,
			mute_config: None,
			collapsed: false,
			unread_badges: None,
			flags: None,
		}
	}
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuteConfig {
	#[serde(default)]
	end_time: Option<jiff::Timestamp>,
	/// How long it was going to be, in seconds. The website shows it, and has -1 for things without an end.
	#[serde(default, deserialize_with = "nullable")]
	selected_time_window: i64,
}

/// For how long something should stay quiet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Quiet {
	No,
	For(Duration),
	Always,
}

impl Quiet {
	pub fn is_on(self) -> bool {
		self != Self::No
	}

	pub fn config(self) -> Option<MuteConfig> {
		let Self::For(time) = self else { return None };
		Some(MuteConfig {
			end_time: Some(jiff::Timestamp::now() + time),
			selected_time_window: time.as_secs() as i64,
		})
	}
}

impl NotificationLevel {
	pub fn is_muted(&self) -> bool {
		is_muted(self.muted, self.mute_config.as_ref())
	}

	pub fn mute(&mut self, quiet: Quiet) {
		self.muted = quiet.is_on();
		self.mute_config = quiet.config();
	}

	/// When it stops being quiet. Nothing if that isn't known.
	pub fn muted_until(&self) -> Option<jiff::Timestamp> {
		self.mute_config.as_ref()?.end_time
	}
}

fn is_muted(muted: bool, config: Option<&MuteConfig>) -> bool {
	let end = config.and_then(|config| config.end_time);
	muted && end.is_none_or(|end| end > jiff::Timestamp::now())
}

/// Someone in a voice channel or a call.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct VoiceState {
	#[serde(default)]
	pub guild_id: Option<Id>,
	/// `None` when they left.
	#[serde(default)]
	pub channel_id: Option<Id>,
	pub user_id: Id,
	/// The same person can be in a call with two devices.
	#[serde(default, deserialize_with = "nullable")]
	pub connection_id: String,
	#[serde(default)]
	pub member: Option<Member>,
	/// Silenced by a moderator.
	#[serde(default, deserialize_with = "nullable")]
	pub mute: bool,
	#[serde(default, deserialize_with = "nullable")]
	pub deaf: bool,
	#[serde(default, deserialize_with = "nullable")]
	pub self_mute: bool,
	#[serde(default, deserialize_with = "nullable")]
	pub self_deaf: bool,
	#[serde(default, deserialize_with = "nullable")]
	pub self_video: bool,
	#[serde(default, deserialize_with = "nullable")]
	pub self_stream: bool,
}

/// Where to connect to for the voice channel that we asked for.
#[derive(Clone, Deserialize)]
pub struct VoiceServer {
	#[serde(default, deserialize_with = "nullable")]
	pub token: String,
	#[serde(default, deserialize_with = "nullable")]
	pub endpoint: String,
	pub connection_id: String,
	pub channel_id: Id,
	#[serde(default)]
	pub e2ee_key: Option<String>,
	/// The two other kinds of voice that Fluxer has. We never ask for them.
	#[serde(default, deserialize_with = "nullable")]
	pub p2p: bool,
	#[serde(default, deserialize_with = "nullable")]
	pub fluxer_voice: bool,
}

/// The token and the key stay out of the logs.
impl fmt::Debug for VoiceServer {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "VoiceServer({}, {})", self.channel_id, self.endpoint)
	}
}

/// A call in a private conversation.
#[derive(Debug, Clone, Deserialize)]
pub struct Call {
	pub channel_id: Id,
	/// The people whose devices are ringing.
	#[serde(default, deserialize_with = "nullable")]
	pub ringing: Vec<Id>,
	#[serde(default, deserialize_with = "lenient")]
	pub voice_states: Vec<VoiceState>,
}

pub mod message_type {
	pub const DEFAULT: u32 = 0;
	pub const CALL: u32 = 3;
	pub const PINNED: u32 = 6;
	pub const THREAD_CREATED: u32 = 18;
	pub const REPLY: u32 = 19;
	/// The first one in a thread, with a copy of the message that it's about.
	pub const THREAD_STARTER: u32 = 21;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
pub struct Emoji {
	#[serde(default)]
	pub id: Option<Id>,
	#[serde(default, deserialize_with = "nullable")]
	pub name: String,
}

impl Emoji {
	/// How the API wants to see it in a path, before percent-encoding.
	pub fn api_name(&self) -> String {
		match self.id {
			Some(id) => format!("{}:{id}", self.name),
			None => self.name.clone(),
		}
	}
}

#[derive(Debug, Clone, Deserialize)]
pub struct Reaction {
	pub emoji: Emoji,
	#[serde(default, deserialize_with = "nullable")]
	pub count: u32,
	#[serde(default, deserialize_with = "nullable")]
	pub me: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Attachment {
	#[serde(default)]
	pub id: Option<Id>,
	#[serde(default, deserialize_with = "nullable")]
	pub filename: String,
	#[serde(default, deserialize_with = "nullable")]
	pub size: u64,
	#[serde(default)]
	pub content_type: Option<String>,
	#[serde(default)]
	pub url: Option<String>,
	#[serde(default)]
	pub proxy_url: Option<String>,
	#[serde(default)]
	pub width: Option<f64>,
	#[serde(default)]
	pub height: Option<f64>,
	#[serde(default)]
	pub nsfw: Option<bool>,
	/// In seconds, for videos and sounds.
	#[serde(default)]
	pub duration: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EmbedMedia {
	#[serde(default)]
	pub url: Option<String>,
	#[serde(default)]
	pub proxy_url: Option<String>,
	#[serde(default)]
	pub content_type: Option<String>,
	#[serde(default)]
	pub duration: Option<f64>,
	#[serde(default)]
	pub width: Option<f64>,
	#[serde(default)]
	pub height: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EmbedNamed {
	#[serde(default, deserialize_with = "nullable")]
	pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EmbedField {
	#[serde(default, deserialize_with = "nullable")]
	pub name: String,
	#[serde(default, deserialize_with = "nullable")]
	pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Embed {
	#[serde(default)]
	pub url: Option<String>,
	#[serde(default)]
	pub title: Option<String>,
	#[serde(default)]
	pub description: Option<String>,
	#[serde(default)]
	pub color: Option<u32>,
	#[serde(default)]
	pub provider: Option<EmbedNamed>,
	#[serde(default)]
	pub author: Option<EmbedNamed>,
	#[serde(default, deserialize_with = "lenient")]
	pub fields: Vec<EmbedField>,
	#[serde(default)]
	pub image: Option<EmbedMedia>,
	#[serde(default)]
	pub thumbnail: Option<EmbedMedia>,
	#[serde(default)]
	pub video: Option<EmbedMedia>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Sticker {
	#[serde(default, deserialize_with = "nullable")]
	pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageSnapshot {
	#[serde(default, deserialize_with = "nullable")]
	pub content: String,
	#[serde(default, deserialize_with = "lenient")]
	pub attachments: Vec<Attachment>,
	#[serde(default, deserialize_with = "lenient")]
	pub embeds: Vec<Embed>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReferencedMessage {
	pub author: User,
	#[serde(default, deserialize_with = "nullable")]
	pub content: String,
	#[serde(default, deserialize_with = "lenient")]
	pub attachments: Vec<Attachment>,
	#[serde(default, deserialize_with = "lenient")]
	pub embeds: Vec<Embed>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageReference {
	#[serde(default)]
	pub channel_id: Option<Id>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Message {
	pub id: Id,
	pub channel_id: Id,
	#[serde(default)]
	pub guild_id: Option<Id>,
	pub author: User,
	#[serde(default)]
	pub member: Option<Member>,
	#[serde(rename = "type", default, deserialize_with = "nullable")]
	pub kind: u32,
	#[serde(default, deserialize_with = "nullable")]
	pub content: String,
	pub timestamp: jiff::Timestamp,
	#[serde(default)]
	pub edited_timestamp: Option<jiff::Timestamp>,
	#[serde(default, deserialize_with = "nullable")]
	pub mention_everyone: bool,
	#[serde(default, deserialize_with = "nullable")]
	pub pinned: bool,
	#[serde(default, deserialize_with = "lenient")]
	pub mentions: Vec<User>,
	#[serde(default, deserialize_with = "nullable")]
	pub mention_roles: Vec<Id>,
	#[serde(default, deserialize_with = "lenient")]
	pub attachments: Vec<Attachment>,
	#[serde(default, deserialize_with = "lenient")]
	pub embeds: Vec<Embed>,
	#[serde(default, deserialize_with = "lenient")]
	pub stickers: Vec<Sticker>,
	#[serde(default, deserialize_with = "lenient")]
	pub reactions: Vec<Reaction>,
	#[serde(default, deserialize_with = "lenient")]
	pub message_snapshots: Vec<MessageSnapshot>,
	#[serde(default)]
	pub referenced_message: Option<ReferencedMessage>,
	/// Where the other message is, or the thread that this one announces.
	#[serde(default)]
	pub message_reference: Option<MessageReference>,
	/// The thread that was started from this message.
	#[serde(default)]
	pub thread: Option<Box<Channel>>,
	#[serde(default)]
	pub poll: Option<Value>,
}

/// A message that was put aside for later. It can be gone in the meantime, or somewhere where we aren't anymore.
#[derive(Debug, Clone, Deserialize)]
pub struct Saved {
	pub channel_id: Id,
	pub message_id: Id,
	#[serde(default)]
	pub message: Option<Box<Message>>,
}

/// Threads, with our memberships next to them.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ThreadList {
	#[serde(default, deserialize_with = "lenient")]
	threads: Vec<Channel>,
	#[serde(default, deserialize_with = "lenient")]
	members: Vec<ThreadMember>,
}

impl ThreadList {
	/// Every thread with the membership that belongs to it.
	pub fn into_threads(mut self) -> Vec<Channel> {
		for thread in &mut self.threads {
			let member = self.members.iter().find(|member| member.id == Some(thread.id));
			thread.member = member.cloned().or(thread.member.take());
		}
		self.threads
	}
}

/// A change that the gateway told us about.
#[derive(Debug, Clone)]
pub enum Update {
	Ready(Box<Ready>),
	UserSet(User),
	SettingsSet(UserSettings),
	RelationshipSet(Relationship),
	RelationshipRemove(Id),
	GuildCreate(Box<GuildReady>),
	GuildUpdate(GuildUpdate),
	GuildDelete {
		id: Id,
		unavailable: bool,
	},
	RolesSet {
		guild_id: Id,
		roles: Vec<Role>,
	},
	RoleDelete {
		guild_id: Id,
		role_id: Id,
	},
	MembersSet {
		guild_id: Id,
		members: Vec<Member>,
	},
	MemberRemove {
		guild_id: Id,
		user_id: Id,
	},
	MemberList(Box<MemberListUpdate>),
	/// Threads are in here too.
	ChannelsSet(Vec<Channel>),
	ChannelDelete(Channel),
	/// All the threads that aren't archived, in these channels or everywhere.
	ThreadsSync {
		guild_id: Id,
		parents: Option<Vec<Id>>,
		threads: Vec<Channel>,
	},
	/// Our own membership.
	ThreadMemberSet {
		thread: Id,
		member: ThreadMember,
	},
	ThreadMembersRemove {
		thread: Id,
		users: Vec<Id>,
	},
	RecipientAdd {
		channel_id: Id,
		user: User,
	},
	RecipientRemove {
		channel_id: Id,
		user_id: Id,
	},
	MessageCreate(Box<Message>),
	MessageSet(Box<Message>),
	MessagesDelete {
		channel_id: Id,
		ids: Vec<Id>,
	},
	MessageAck(MessageAck),
	ReactionAdd {
		channel_id: Id,
		message_id: Id,
		user_id: Id,
		emoji: Emoji,
	},
	ReactionRemove {
		channel_id: Id,
		message_id: Id,
		user_id: Id,
		emoji: Emoji,
	},
	ReactionsClear {
		channel_id: Id,
		message_id: Id,
		emoji: Option<Emoji>,
	},
	Typing {
		channel_id: Id,
		user_id: Id,
	},
	GuildSettingsSet(GuildSettings),
	VoiceStatesSet(Vec<VoiceState>),
	VoiceServer(VoiceServer),
	/// The gateway didn't let us into a voice channel.
	VoiceRefused {
		code: String,
	},
	CallSet(Call),
	CallEnd(Id),
}

#[derive(Debug, Clone, Deserialize)]
pub struct MessageAck {
	pub channel_id: Id,
	pub message_id: Id,
	#[serde(default, deserialize_with = "nullable")]
	pub mention_count: u32,
}

/// Dispatches that Fluster has no use for. The gateway doesn't send them if we say so.
pub const IGNORED_EVENTS: &[&str] = &[
	"PRESENCE_UPDATE",
	"SESSIONS_REPLACE",
	"USER_NOTE_UPDATE",
	"GUILD_EMOJIS_UPDATE",
	"GUILD_STICKERS_UPDATE",
	"GUILD_AUDIT_LOG_ENTRY_CREATE",
];

/// Make sense of a dispatch. `Ok(None)` is for the ones that Fluster doesn't use.
pub fn parse_dispatch(event: &str, d: Value) -> serde_json::Result<Option<Update>> {
	use serde_json::from_value;

	#[derive(Deserialize)]
	struct GuildDelete {
		id: Id,
		#[serde(default, deserialize_with = "nullable")]
		unavailable: bool,
	}
	#[derive(Deserialize)]
	struct OnlyId {
		id: Id,
	}
	#[derive(Deserialize)]
	struct RoleSet {
		guild_id: Id,
		role: Role,
	}
	#[derive(Deserialize)]
	struct RoleSetBulk {
		guild_id: Id,
		#[serde(default, deserialize_with = "lenient")]
		roles: Vec<Role>,
	}
	#[derive(Deserialize)]
	struct RoleDelete {
		guild_id: Id,
		role_id: Id,
	}
	#[derive(Deserialize)]
	struct MemberSet {
		guild_id: Id,
		#[serde(flatten)]
		member: Member,
	}
	#[derive(Deserialize)]
	struct MemberRemove {
		guild_id: Id,
		user: OnlyId,
	}
	#[derive(Deserialize)]
	struct MembersChunk {
		guild_id: Id,
		#[serde(default, deserialize_with = "lenient")]
		members: Vec<Member>,
	}
	#[derive(Deserialize)]
	struct ChannelsBulk {
		#[serde(default, deserialize_with = "lenient")]
		channels: Vec<Channel>,
	}
	#[derive(Deserialize)]
	struct ThreadsSync {
		guild_id: Id,
		#[serde(default)]
		channel_ids: Option<Vec<Id>>,
		#[serde(flatten)]
		list: ThreadList,
	}
	#[derive(Deserialize)]
	struct ThreadMembers {
		id: Id,
		#[serde(default, deserialize_with = "nullable")]
		removed_member_ids: Vec<Id>,
	}
	#[derive(Deserialize)]
	struct Recipient {
		channel_id: Id,
		user: User,
	}
	#[derive(Deserialize)]
	struct MessageDelete {
		channel_id: Id,
		id: Id,
	}
	#[derive(Deserialize)]
	struct MessageDeleteBulk {
		channel_id: Id,
		ids: Vec<Id>,
	}
	#[derive(Deserialize)]
	struct ReactionEvent {
		channel_id: Id,
		message_id: Id,
		#[serde(default)]
		user_id: Option<Id>,
		#[serde(default)]
		emoji: Option<Emoji>,
	}
	#[derive(Deserialize)]
	struct Typing {
		channel_id: Id,
		user_id: Id,
	}
	#[derive(Deserialize)]
	struct PassiveUpdates {
		#[serde(default, deserialize_with = "lenient")]
		voice_states: Vec<VoiceState>,
	}
	#[derive(Deserialize)]
	struct OnlyChannelId {
		channel_id: Id,
	}

	Ok(Some(match event {
		"READY" => Update::Ready(from_value(d)?),
		"USER_SETTINGS_UPDATE" => Update::SettingsSet(from_value(d)?),
		"USER_UPDATE" => Update::UserSet(from_value(d)?),
		"RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => Update::RelationshipSet(from_value(d)?),
		"RELATIONSHIP_REMOVE" => Update::RelationshipRemove(from_value::<OnlyId>(d)?.id),
		"GUILD_CREATE" | "GUILD_SYNC" => Update::GuildCreate(from_value(d)?),
		"GUILD_UPDATE" => Update::GuildUpdate(from_value(d)?),
		"GUILD_DELETE" => {
			let GuildDelete { id, unavailable } = from_value(d)?;
			Update::GuildDelete { id, unavailable }
		}
		"GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" => {
			let RoleSet { guild_id, role } = from_value(d)?;
			Update::RolesSet {
				guild_id,
				roles: vec![role],
			}
		}
		"GUILD_ROLE_UPDATE_BULK" => {
			let RoleSetBulk { guild_id, roles } = from_value(d)?;
			Update::RolesSet { guild_id, roles }
		}
		"GUILD_ROLE_DELETE" => {
			let RoleDelete { guild_id, role_id } = from_value(d)?;
			Update::RoleDelete { guild_id, role_id }
		}
		"GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" => {
			let MemberSet { guild_id, member } = from_value(d)?;
			Update::MembersSet {
				guild_id,
				members: vec![member],
			}
		}
		"GUILD_MEMBERS_CHUNK" => {
			let MembersChunk { guild_id, members } = from_value(d)?;
			Update::MembersSet { guild_id, members }
		}
		"GUILD_MEMBER_REMOVE" => {
			let MemberRemove { guild_id, user } = from_value(d)?;
			Update::MemberRemove {
				guild_id,
				user_id: user.id,
			}
		}
		"GUILD_MEMBER_LIST_UPDATE" => Update::MemberList(from_value(d)?),
		"CHANNEL_CREATE" | "CHANNEL_UPDATE" | "THREAD_CREATE" | "THREAD_UPDATE" => {
			Update::ChannelsSet(vec![from_value(d)?])
		}
		"CHANNEL_UPDATE_BULK" => Update::ChannelsSet(from_value::<ChannelsBulk>(d)?.channels),
		"CHANNEL_DELETE" | "THREAD_DELETE" => Update::ChannelDelete(from_value(d)?),
		"THREAD_LIST_SYNC" => {
			let sync: ThreadsSync = from_value(d)?;
			Update::ThreadsSync {
				guild_id: sync.guild_id,
				parents: sync.channel_ids,
				threads: sync.list.into_threads(),
			}
		}
		"THREAD_MEMBER_UPDATE" => {
			let member: ThreadMember = from_value(d)?;
			let Some(thread) = member.id else { return Ok(None) };
			Update::ThreadMemberSet { thread, member }
		}
		// The ones who joined aren't shown anywhere, and we hear about ourselves in another way.
		"THREAD_MEMBERS_UPDATE" => {
			let ThreadMembers { id, removed_member_ids } = from_value(d)?;
			Update::ThreadMembersRemove {
				thread: id,
				users: removed_member_ids,
			}
		}
		"CHANNEL_RECIPIENT_ADD" => {
			let Recipient { channel_id, user } = from_value(d)?;
			Update::RecipientAdd { channel_id, user }
		}
		"CHANNEL_RECIPIENT_REMOVE" => {
			let Recipient { channel_id, user } = from_value(d)?;
			Update::RecipientRemove {
				channel_id,
				user_id: user.id,
			}
		}
		"MESSAGE_CREATE" => Update::MessageCreate(from_value(d)?),
		"MESSAGE_UPDATE" => Update::MessageSet(from_value(d)?),
		"MESSAGE_DELETE" => {
			let MessageDelete { channel_id, id } = from_value(d)?;
			Update::MessagesDelete {
				channel_id,
				ids: vec![id],
			}
		}
		"MESSAGE_DELETE_BULK" => {
			let MessageDeleteBulk { channel_id, ids } = from_value(d)?;
			Update::MessagesDelete { channel_id, ids }
		}
		"MESSAGE_ACK" => Update::MessageAck(from_value(d)?),
		"MESSAGE_REACTION_ADD" | "MESSAGE_REACTION_REMOVE" => {
			let ReactionEvent {
				channel_id,
				message_id,
				user_id: Some(user_id),
				emoji: Some(emoji),
			} = from_value(d)?
			else {
				return Ok(None);
			};
			match event {
				"MESSAGE_REACTION_ADD" => Update::ReactionAdd {
					channel_id,
					message_id,
					user_id,
					emoji,
				},
				_ => Update::ReactionRemove {
					channel_id,
					message_id,
					user_id,
					emoji,
				},
			}
		}
		"MESSAGE_REACTION_REMOVE_ALL" | "MESSAGE_REACTION_REMOVE_EMOJI" => {
			let event: ReactionEvent = from_value(d)?;
			Update::ReactionsClear {
				channel_id: event.channel_id,
				message_id: event.message_id,
				emoji: event.emoji,
			}
		}
		"TYPING_START" => {
			let Typing { channel_id, user_id } = from_value(d)?;
			Update::Typing { channel_id, user_id }
		}
		"USER_GUILD_SETTINGS_UPDATE" => Update::GuildSettingsSet(from_value(d)?),
		"VOICE_STATE_UPDATE" => Update::VoiceStatesSet(vec![from_value(d)?]),
		"PASSIVE_UPDATES" => Update::VoiceStatesSet(from_value::<PassiveUpdates>(d)?.voice_states),
		"VOICE_SERVER_UPDATE" => Update::VoiceServer(from_value(d)?),
		"CALL_CREATE" | "CALL_UPDATE" => Update::CallSet(from_value(d)?),
		"CALL_DELETE" => Update::CallEnd(from_value::<OnlyChannelId>(d)?.channel_id),
		_ => return Ok(None),
	}))
}
