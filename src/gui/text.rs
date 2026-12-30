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

//! Turns the text of messages into something that can be drawn.
//!
//! What messages look like: names instead of IDs, styles, code, quotes, links and spoilers. Other markup stays the
//! way it was typed.

use jiff::{Timestamp, Zoned, tz::TimeZone};

use uing::TextSpan;

use super::format;
use crate::{
	net::types::{Id, Message},
	store::Store,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
	Text(String, Vec<TextSpan>),
	Quote(String, Vec<TextSpan>),
	Code(String),
	Link(String),
	/// Something behind it is hidden until the person asks for it.
	Spoiler,
}

/// Names of the things that can be mentioned.
pub trait Names {
	fn user(&self, id: Id) -> String;
	fn role(&self, id: Id) -> String;
	fn channel(&self, id: Id) -> String;
}

pub struct StoreNames<'a> {
	pub store: &'a Store,
	pub guild: Option<Id>,
}

impl Names for StoreNames<'_> {
	fn user(&self, id: Id) -> String {
		self.store.user_name(self.guild, id).to_owned()
	}

	fn role(&self, id: Id) -> String {
		(self.guild.and_then(|g| self.store.guild(g)))
			.and_then(|g| g.roles.iter().find(|r| r.id == id))
			.map_or("deleted-role".into(), |r| r.name.clone())
	}

	fn channel(&self, id: Id) -> String {
		(self.store.channel(id)).map_or("unknown-channel".into(), |c| self.store.channel_name(c))
	}
}

pub fn blocks(content: &str, names: &impl Names, reveal: bool) -> Vec<Block> {
	let mut blocks = Vec::new();

	for (i, part) in content.split("```").enumerate() {
		// An opening ``` without a closing one is just text.
		let is_code = i % 2 == 1;
		if is_code && content.split("```").count() > i + 1 {
			let code = match part.split_once('\n') {
				// The first line is the language, if it looks like one.
				Some((language, code)) if !language.contains(char::is_whitespace) => code,
				_ => part,
			};
			let code = code.trim_end().trim_start_matches('\n');
			if !code.is_empty() {
				blocks.push(Block::Code(code.to_owned()));
			}
			continue;
		}
		let part = if is_code { format!("```{part}") } else { part.to_owned() };
		text_blocks(&part, names, reveal, &mut blocks);
	}

	blocks
}

fn text_blocks(text: &str, names: &impl Names, reveal: bool, blocks: &mut Vec<Block>) {
	let (text, has_spoiler) = hide_spoilers(text, reveal);
	let text = replace_tags(&text, names);

	let mut lines: Vec<&str> = Vec::new();
	let mut links: Vec<String> = Vec::new();

	let mut is_quote = false;
	let mut flush = |lines: &mut Vec<&str>, links: &mut Vec<String>, is_quote: bool| {
		let text = lines.join("\n");
		if !text.trim().is_empty() {
			let (text, spans) = format::read(text.trim_matches('\n'));
			blocks.push(match is_quote {
				true => Block::Quote(text, spans),
				false => Block::Text(text, spans),
			});
		}
		lines.clear();
		blocks.extend(links.drain(..).map(Block::Link));
	};

	for line in text.split('\n') {
		let quoted = line.strip_prefix("> ");
		if quoted.is_some() != is_quote {
			flush(&mut lines, &mut links, is_quote);
			is_quote = quoted.is_some();
		}
		let line = quoted.unwrap_or(line);
		let found = find_links(line);
		if let [link] = &found[..]
			&& line.trim().trim_matches(['<', '>']) == link
		{
			flush(&mut lines, &mut links, is_quote);
			links.push(link.clone());
			flush(&mut lines, &mut links, is_quote);
		} else {
			lines.push(line);
			links.extend(found);
		}
	}
	flush(&mut lines, &mut links, is_quote);

	if has_spoiler && !reveal {
		blocks.push(Block::Spoiler);
	}
}

/// Returns the text and whether it has spoilers.
fn hide_spoilers(text: &str, reveal: bool) -> (String, bool) {
	let parts: Vec<&str> = text.split("||").collect();
	if parts.len() < 3 {
		return (text.to_owned(), false);
	}

	let mut out = String::new();
	for (i, part) in parts.iter().enumerate() {
		let is_hidden = i % 2 == 1;
		match (is_hidden, i + 1 == parts.len()) {
			(true, true) => out += &format!("||{part}"), // never closed
			(true, false) if !reveal => {
				out.extend(part.chars().map(|c| if c.is_whitespace() { c } else { '█' }));
			}
			_ => out += part,
		}
	}
	(out, true)
}

/// Replace things like `<@123>` with what they stand for.
pub fn replace_tags(text: &str, names: &impl Names) -> String {
	let mut out = String::with_capacity(text.len());
	let mut rest = text;

	while let Some(start) = rest.find('<') {
		out += &rest[..start];
		rest = &rest[start..];

		let replaced = rest
			.find('>')
			.and_then(|end| Some((tag(&rest[1..end], names)?, end + 1)));
		match replaced {
			Some((replacement, length)) => {
				out += &replacement;
				rest = &rest[length..];
			}
			None => {
				out.push('<');
				rest = &rest[1..];
			}
		}
	}
	out + rest
}

fn tag(tag: &str, names: &impl Names) -> Option<String> {
	let id = |s: &str| s.parse().ok().map(Id);

	if let Some(role) = tag.strip_prefix("@&") {
		return Some(format!("@{}", names.role(id(role)?)));
	}
	if let Some(user) = tag.strip_prefix('@') {
		return Some(format!("@{}", names.user(id(user.trim_start_matches('!'))?)));
	}
	if let Some(channel) = tag.strip_prefix('#') {
		return Some(format!("#{}", names.channel(id(channel)?)));
	}
	if let Some(time) = tag.strip_prefix("t:") {
		let (seconds, style) = time.split_once(':').unwrap_or((time, "f"));
		return format_tag_time(Timestamp::from_second(seconds.parse().ok()?).ok()?, style);
	}

	// Custom emoji: <:name:id> or <a:name:id>
	let (name, emoji) = (tag.strip_prefix("a:").or(tag.strip_prefix(':'))?).split_once(':')?;
	id(emoji)?;
	Some(format!(":{name}:"))
}

fn find_links(line: &str) -> Vec<String> {
	let mut links = Vec::new();
	let mut rest = line;
	while let Some(start) = rest.find("http") {
		rest = &rest[start..];
		if !(rest.starts_with("https://") || rest.starts_with("http://")) {
			rest = &rest[4..];
			continue;
		}

		let end = rest
			.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '█'))
			.unwrap_or(rest.len());
		let mut link = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '_', '`']);
		// "(see https://example.com)", but not "https://example.com/a_(b)"
		while link.ends_with(')') && link.matches(')').count() > link.matches('(').count() {
			link = &link[..link.len() - 1];
		}
		if link.len() > "https://".len() {
			links.push(link.to_owned());
		}
		rest = &rest[end..];
	}
	links
}

fn format_tag_time(time: Timestamp, style: &str) -> Option<String> {
	let time = time.to_zoned(TimeZone::system());
	let format = match style {
		"t" => "%H:%M",
		"T" => "%H:%M:%S",
		"d" => "%d/%m/%Y",
		"D" => "%-d %B %Y",
		"F" => "%A, %-d %B %Y %H:%M",
		_ => "%-d %B %Y %H:%M",
	};
	Some(time.strftime(format).to_string())
}

pub fn local(time: Timestamp) -> Zoned {
	time.to_zoned(TimeZone::system())
}

/// When a message was sent, next to its author.
pub fn message_time(time: &Zoned, now: &Zoned) -> String {
	let clock = time.strftime("%H:%M");
	if time.date() == now.date() {
		return clock.to_string();
	}
	if now.date().yesterday().is_ok_and(|yesterday| yesterday == time.date()) {
		return format!("Yesterday at {clock}");
	}
	time.strftime("%d/%m/%Y %H:%M").to_string()
}

pub fn file_size(bytes: u64) -> String {
	match bytes {
		0..1024 => format!("{bytes} B"),
		1024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1024.0),
		_ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
	}
}

/// Of a connection. Calls without video are only a few KB/s, so those have a decimal too.
pub fn speed(bytes_per_second: f64) -> String {
	let kilobytes = bytes_per_second / 1024.0;
	match kilobytes {
		1024.0.. => format!("{:.1} MB/s", kilobytes / 1024.0),
		100.0.. => format!("{kilobytes:.0} KB/s"),
		_ => format!("{kilobytes:.1} KB/s"),
	}
}

/// What a message says in one line, even if it only has files.
pub fn describe(message: &Message, names: &impl Names) -> String {
	let text = preview(&message.content, names);
	if !text.is_empty() {
		return text;
	}
	let snapshot = message.message_snapshots.first();
	let forwarded = snapshot
		.map(|snapshot| preview(&snapshot.content, names))
		.unwrap_or_default();
	let mut attachments = (message.attachments.iter()).chain(snapshot.iter().flat_map(|s| &s.attachments));
	match attachments.next() {
		_ if !forwarded.is_empty() => forwarded,
		Some(file) => format!("\u{1f4ce} {}", file.filename),
		None => match message.stickers.first() {
			Some(sticker) => rust_i18n::t!("chat.sticker", name => sticker.name).into_owned(),
			None => "…".into(),
		},
	}
}

/// All of a text without its markup.
pub fn plain(content: &str, names: &impl Names) -> String {
	let (text, _) = hide_spoilers(content, false);
	format::read(&replace_tags(&text, names)).0
}

/// The beginning of a text in one line, for places that only have room for that.
pub fn preview(content: &str, names: &impl Names) -> String {
	let (text, _) = hide_spoilers(content, false);
	let line = replace_tags(&text, names)
		.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ");
	let (line, _) = format::read(&line);
	match line.char_indices().nth(120) {
		Some((end, _)) => format!("{}…", &line[..end]),
		None => line,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	struct TestNames;

	impl Names for TestNames {
		fn user(&self, id: Id) -> String {
			format!("user{id}")
		}
		fn role(&self, id: Id) -> String {
			format!("role{id}")
		}
		fn channel(&self, id: Id) -> String {
			format!("channel{id}")
		}
	}

	fn parse(content: &str) -> Vec<Block> {
		blocks(content, &TestNames, false)
	}

	fn text(s: &str) -> Block {
		Block::Text(s.into(), Vec::new())
	}

	fn link(s: &str) -> Block {
		Block::Link(s.into())
	}

	#[test]
	fn speeds() {
		assert_eq!(speed(0.0), "0.0 KB/s");
		assert_eq!(speed(5_300.0), "5.2 KB/s");
		assert_eq!(speed(512_000.0), "500 KB/s");
		assert_eq!(speed(2_621_440.0), "2.5 MB/s");
	}

	#[test]
	fn quotes() {
		let quote = |s: &str| Block::Quote(s.into(), Vec::new());
		assert_eq!(parse("> a\n> b\nc\n> d"), [quote("a\nb"), text("c"), quote("d")]);
		assert_eq!(parse(">a > b"), [text(">a > b")]);
		assert_eq!(preview("**a** `b`", &TestNames), "a b");
	}

	#[test]
	fn mentions() {
		let content = "<@1> <@!2> <@&3> <#4> <:blob:5> <a:wave:6>";
		assert_eq!(parse(content), [text("@user1 @user2 @role3 #channel4 :blob: :wave:")]);
		for same in ["a < b > c", "<@x>", "<", "<<@>", "<t:x>", "1 <3"] {
			assert_eq!(parse(same), [text(same)]);
		}
	}

	#[test]
	fn code() {
		assert_eq!(
			parse("look:\n```rust\nfn main() {}\n\t<@1>\n```\nnice"),
			[text("look:"), Block::Code("fn main() {}\n\t<@1>".into()), text("nice")]
		);
		assert_eq!(parse("```one two```"), [Block::Code("one two".into())]);
		assert_eq!(parse("```never closed"), [text("```never closed")]);
		assert_eq!(parse("``````"), []);
	}

	#[test]
	fn links() {
		assert_eq!(parse("https://a.example/b?c=d#e"), [link("https://a.example/b?c=d#e")]);
		assert_eq!(parse("<https://a.example>"), [link("https://a.example")]);
		assert_eq!(
			parse("see (https://a.example/x), or https://b.example/y_(z)."),
			[
				text("see (https://a.example/x), or https://b.example/y_(z)."),
				link("https://a.example/x"),
				link("https://b.example/y_(z)")
			]
		);
		assert_eq!(
			parse("one\nhttps://a.example\ntwo"),
			[text("one"), link("https://a.example"), text("two")]
		);
		assert_eq!(
			parse("http is a protocol, https:// too"),
			[text("http is a protocol, https:// too")]
		);
		assert_eq!(
			parse("javascript:alert(1) file:///etc"),
			[text("javascript:alert(1) file:///etc")]
		);
	}

	#[test]
	fn spoilers() {
		assert_eq!(parse("he ||dies ok|| yes"), [text("he ████ ██ yes"), Block::Spoiler]);
		assert_eq!(blocks("he ||dies|| yes", &TestNames, true), [text("he dies yes")]);
		assert_eq!(parse("a || b"), [text("a || b")]);
		assert_eq!(parse("a ||b|| c ||d"), [text("a █ c ||d"), Block::Spoiler]);
		// Hidden links must not show up below the message.
		assert_eq!(parse("||https://a.example||"), [text(&"█".repeat(17)), Block::Spoiler]);
	}

	#[test]
	fn empty() {
		assert_eq!(parse(""), []);
		assert_eq!(parse("\n \n"), []);
	}

	#[test]
	fn times() {
		let zone = |s: &str| s.parse::<Zoned>().unwrap();
		let now = zone("2026-12-29T10:00+01:00[+01:00]");
		assert_eq!(message_time(&zone("2026-12-29T09:05+01:00[+01:00]"), &now), "09:05");
		assert_eq!(
			message_time(&zone("2026-12-28T23:59+01:00[+01:00]"), &now),
			"Yesterday at 23:59"
		);
		assert_eq!(
			message_time(&zone("2025-12-29T09:05+01:00[+01:00]"), &now),
			"29/12/2025 09:05"
		);
	}

	#[test]
	fn previews() {
		assert_eq!(preview("a\n\n b <@1> ||c||", &TestNames), "a b @user1 █");
		let long = preview(&"é".repeat(500), &TestNames);
		assert_eq!(long.chars().count(), 121);
	}
}
