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
//! Bots that belong to the person, and the settings file of the music bot.

use std::fmt::{self, Write};

use serde::{Deserialize, Serialize};

use crate::net::types::Id;

/// In minutes.
pub const MIN_LEAVE_AFTER: u32 = 1;
pub const MAX_LEAVE_AFTER: u32 = 60;
pub const MAX_BOT_VOLUME: u32 = 100;
/// What commands can start with. Fluxer uses the slash itself.
pub const PREFIXES: [char; 4] = ['%', '!', '?', '.'];

/// What a music bot needs in a community: see the channels, write (with embeds), read what was written before, and
/// connect and speak in voice channels.
pub const MUSIC_BOT_PERMISSIONS: u64 = 1 << 10 | 1 << 11 | 1 << 14 | 1 << 16 | 1 << 20 | 1 << 21;

#[derive(Debug, Clone, PartialEq)]
pub struct Bot {
	pub application: Id,
	pub name: String,
}

/// Whoever has it can do everything that the bot can. It stays in memory, and out of the logs.
#[derive(Clone, PartialEq)]
pub struct Token(pub String);

impl fmt::Debug for Token {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str("Token(…)")
	}
}

/// What the server wants to see before it gives out a new token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProofKind {
	Password,
	/// From an authenticator app.
	Code,
	/// Something that only the website can do.
	Other,
}

#[derive(Clone)]
pub struct Proof {
	pub kind: ProofKind,
	pub secret: String,
}

impl fmt::Debug for Proof {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "Proof({:?})", self.kind)
	}
}

/// What the music bot does. These are the choices for its settings file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicBotSettings {
	pub guild: Option<Id>,
	/// Its voice channel. Without one, it goes to whoever asks for music.
	pub channel: Option<Id>,
	/// Never leave that channel.
	pub stay: bool,
	/// Minutes without music until it leaves.
	pub leave_after: u32,
	/// Whether everyone can play something, or only the ones below and who manages the community.
	pub for_everyone: bool,
	pub role: Option<Id>,
	/// Usernames with commas in between.
	pub people: String,
	/// In percent.
	pub volume: u32,
	pub prefix: char,
	pub spotify_connect: bool,
	/// The server's certificate comes from an authority that only its owner knows.
	pub own_authority: bool,
}

impl Default for MusicBotSettings {
	fn default() -> Self {
		Self {
			guild: None,
			channel: None,
			stay: false,
			leave_after: 5,
			for_everyone: true,
			role: None,
			people: String::new(),
			volume: 90,
			prefix: PREFIXES[0],
			spotify_connect: false,
			own_authority: false,
		}
	}
}

impl MusicBotSettings {
	/// Someone may have written them by hand.
	pub fn clamp(&mut self) {
		self.leave_after = self.leave_after.clamp(MIN_LEAVE_AFTER, MAX_LEAVE_AFTER);
		self.volume = self.volume.min(MAX_BOT_VOLUME);
		if !PREFIXES.contains(&self.prefix) {
			self.prefix = PREFIXES[0];
		}
	}

	/// The content of `ts3-musicbot.toml`. The channel and the role are the ones that still exist, with their names.
	pub fn file(
		&self,
		server: &str,
		token: Option<&Token>,
		channel: Option<(Id, &str)>,
		role: Option<(Id, &str)>,
	) -> String {
		let mut file = String::new();
		// Writing to a string can't fail.
		let mut line = |line: fmt::Arguments| writeln!(file, "{line}").unwrap();

		line(format_args!("[core]"));
		line(format_args!("command_prefix = {}", quote(&self.prefix.to_string())));
		line(format_args!("volume = {}", self.volume));
		line(format_args!("\n[fluxer]"));
		line(format_args!("server = {}", quote(server)));
		line(format_args!(
			"token = {}",
			quote(token.map_or("", |token| token.0.as_str()))
		));
		if self.own_authority {
			line(format_args!("ca_file = \"/tsbot/ca.pem\""));
		}
		if let Some((id, name)) = channel {
			line(format_args!("channel = \"{id}\" # {}", comment(name)));
			line(format_args!("stay = {}", self.stay));
		}
		line(format_args!("leave_after = {}", self.leave_after * 60));
		line(format_args!("everyone_can_play = {}", self.for_everyone));
		if !self.for_everyone {
			if let Some((id, name)) = role {
				line(format_args!("admin_roles = [\"{id}\"] # {}", comment(name)));
			}
			let people: Vec<_> = (self.people.split(|c: char| c == ',' || c.is_whitespace()))
				.map(|name| name.trim_start_matches('@'))
				.filter(|name| !name.is_empty())
				.map(quote)
				.collect();
			if !people.is_empty() {
				line(format_args!("admin_users = [{}]", people.join(", ")));
			}
		}
		line(format_args!("\n[spotify]"));
		let player = if self.spotify_connect { "spotifyd" } else { "none" };
		line(format_args!("player = \"{player}\""));
		file
	}
}

/// A string for TOML. It has the same rules as JSON, except for one more character that has to be escaped.
fn quote(text: &str) -> String {
	serde_json::Value::from(text).to_string().replace('\u{7f}', "\\u007F")
}

/// Names come from other people, and must not be able to start a new line.
fn comment(name: &str) -> String {
	name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn music_bot_file() {
		let mut settings = MusicBotSettings::default();
		let file = settings.file("https://chat.example", None, None, None);
		assert_eq!(
			file,
			"[core]\ncommand_prefix = \"%\"\nvolume = 90\n\n[fluxer]\nserver = \"https://chat.example\"\ntoken = \"\"\n\
			leave_after = 300\neveryone_can_play = true\n\n[spotify]\nplayer = \"none\"\n"
		);

		settings.stay = true;
		settings.own_authority = true;
		settings.spotify_connect = true;
		settings.for_everyone = false;
		settings.people = " @alice,, b\"ob\\ ,".into();
		let token = Token("12.ab-c".into());
		let (channel, role) = ((Id(5), "Music\n[core]"), (Id(6), "DJ"));
		let file = settings.file("https://chat.example", Some(&token), Some(channel), Some(role));
		for line in [
			"token = \"12.ab-c\"",
			"ca_file = \"/tsbot/ca.pem\"",
			"channel = \"5\" # Music [core]",
			"stay = true",
			"everyone_can_play = false",
			"admin_roles = [\"6\"] # DJ",
			r#"admin_users = ["alice", "b\"ob\\"]"#,
			"player = \"spotifyd\"",
		] {
			assert!(file.lines().any(|found| found == line), "{line} is not in\n{file}");
		}

		// These have no meaning when everyone can play.
		settings.for_everyone = true;
		assert!(!settings.file("", None, None, Some(role)).contains("admin"));
	}

	#[test]
	fn quoting() {
		assert_eq!(quote("a\"b\\c\nd\u{7f}é"), r#""a\"b\\c\nd\u007Fé""#);
	}

	#[test]
	fn secrets_stay_out_of_logs() {
		let proof = Proof {
			kind: ProofKind::Password,
			secret: "hunter2".into(),
		};
		assert!(!format!("{proof:?} {:?}", Token("hunter2".into())).contains("hunter2"));
	}
}
