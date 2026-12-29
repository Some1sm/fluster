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

use std::fmt;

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
}

pub mod channel_type {
	pub const GUILD_TEXT: u32 = 0;
	pub const DM: u32 = 1;
	pub const GUILD_VOICE: u32 = 2;
	pub const GROUP_DM: u32 = 3;
	pub const GUILD_CATEGORY: u32 = 4;
	pub const GUILD_ANNOUNCEMENT: u32 = 5;
	pub const GUILD_STAGE_VOICE: u32 = 13;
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
}

impl Channel {
	/// Whether it has a message list that Fluster can show.
	pub fn is_text(&self) -> bool {
		use channel_type::*;
		matches!(
			self.kind,
			GUILD_TEXT | DM | GROUP_DM | GUILD_ANNOUNCEMENT | DM_PERSONAL_NOTES
		)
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
	#[serde(default, deserialize_with = "lenient")]
	pub members: Vec<Member>,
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

pub const RELATIONSHIP_FRIEND: u32 = 1;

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
}

/// The settings of the account that are used here.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct UserSettings {
	/// These also hold the communities that aren't in any folder, all in the order that the person wants.
	#[serde(default, deserialize_with = "lenient")]
	pub guild_folders: Vec<GuildFolder>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GuildFolder {
	#[serde(default, deserialize_with = "lenient")]
	pub guild_ids: Vec<Id>,
}

pub mod message_type {
	pub const DEFAULT: u32 = 0;
	pub const REPLY: u32 = 19;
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
}

#[derive(Debug, Clone, Deserialize)]
pub struct EmbedMedia {
	#[serde(default)]
	pub proxy_url: Option<String>,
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
	#[serde(default)]
	pub poll: Option<Value>,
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
	ChannelsSet(Vec<Channel>),
	ChannelDelete(Channel),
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
	"USER_GUILD_SETTINGS_UPDATE",
	"USER_NOTE_UPDATE",
	"VOICE_STATE_UPDATE",
	"GUILD_MEMBER_LIST_UPDATE",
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
		"CHANNEL_CREATE" | "CHANNEL_UPDATE" => Update::ChannelsSet(vec![from_value(d)?]),
		"CHANNEL_UPDATE_BULK" => Update::ChannelsSet(from_value::<ChannelsBulk>(d)?.channels),
		"CHANNEL_DELETE" => Update::ChannelDelete(from_value(d)?),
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
		_ => return Ok(None),
	}))
}
