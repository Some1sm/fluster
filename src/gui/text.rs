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
//! What messages look like: names instead of IDs, styles, headings, lists, tables, code, quotes, links and spoilers.

use jiff::{Timestamp, Zoned, tz::TimeZone};

use uing::TextSpan;

use super::{diagram::Diagram, format, math};
use crate::{
	net::types::{Id, Message},
	store::Store,
};

/// A text without its markers, and what they were for.
pub type Styled = (String, Vec<TextSpan>);

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
	Text(String, Vec<TextSpan>),
	Quote(String, Vec<TextSpan>),
	/// The first one says which language it is, if someone wrote that.
	Code(String, String),
	Link(String),
	/// From 1, which is the biggest one, to 3.
	Heading(u8, Styled),
	/// The number says how many other lists it's in.
	Item(usize, Mark, Styled),
	Small(Styled),
	Aligned(Align, Styled),
	/// The first line is the header.
	Table(Vec<Align>, Vec<Vec<Styled>>),
	Rule,
	/// A formula on a line of its own.
	Math(String),
	/// With the code that it was made from.
	Diagram(Box<Diagram>, String),
	/// Something behind it is hidden until the person asks for it.
	Spoiler,
}

/// What is in front of something in a list.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
	Bullet,
	Number(String),
	/// Whether it's done.
	Task(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
	Left,
	Center,
	Right,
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
			let (language, code) = match part.split_once('\n') {
				// The first line is the language, if it looks like one.
				Some((language, code)) if !language.contains(char::is_whitespace) => (language, code),
				_ => ("", part),
			};
			let code = code.trim_end().trim_start_matches('\n');
			let diagram = (language == "mermaid").then(|| Diagram::parse(code)).flatten();
			match diagram {
				Some(diagram) => blocks.push(Block::Diagram(Box::new(diagram), code.to_owned())),
				None if !code.is_empty() => blocks.push(Block::Code(language.to_owned(), code.to_owned())),
				None => {}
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
	let all: Vec<&str> = text.split('\n').collect();
	let mut at = 0;
	while let Some(line) = all.get(at) {
		if let Some((block, count)) = special(&all[at..]) {
			flush(blocks, &mut lines, &mut links, is_quote);
			is_quote = false;
			// Formulas and the like can't have links in them, but the others can.
			let found = all[at..at + count].iter().flat_map(|line| find_links(line));
			links.extend(found);
			blocks.push(block);
			blocks.extend(links.drain(..).map(Block::Link));
			at += count;
			continue;
		}
		at += 1;
		let quoted = line.strip_prefix("> ");
		if quoted.is_some() != is_quote {
			flush(blocks, &mut lines, &mut links, is_quote);
			is_quote = quoted.is_some();
		}
		let line = quoted.unwrap_or(line);
		let found = find_links(line);
		if let [link] = &found[..]
			&& line.trim().trim_matches(['<', '>']) == link
		{
			flush(blocks, &mut lines, &mut links, is_quote);
			links.push(link.clone());
			flush(blocks, &mut lines, &mut links, is_quote);
		} else {
			lines.push(line);
			links.extend(found);
		}
	}
	flush(blocks, &mut lines, &mut links, is_quote);

	if has_spoiler && !reveal {
		blocks.push(Block::Spoiler);
	}
}

/// What was collected until here is a paragraph, with its links below it.
fn flush(blocks: &mut Vec<Block>, lines: &mut Vec<&str>, links: &mut Vec<String>, is_quote: bool) {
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
}

/// What the first of these lines is, if it's more than a part of a paragraph. Also returns how many lines belong to it.
fn special(lines: &[&str]) -> Option<(Block, usize)> {
	let line = lines[0].trim_end();
	let text = line.trim_start();

	for (level, marker) in [(1, "# "), (2, "## "), (3, "### ")] {
		if let Some(title) = line.strip_prefix(marker).filter(|title| !title.trim().is_empty()) {
			return Some((Block::Heading(level, format::read(title.trim())), 1));
		}
	}
	if let Some(small) = line.strip_prefix("-# ").filter(|small| !small.trim().is_empty()) {
		return Some((Block::Small(format::read(small.trim())), 1));
	}
	let is_rule = |mark: char| line.len() >= 3 && line.chars().all(|c| c == mark);
	if is_rule('-') || is_rule('*') || is_rule('_') {
		return Some((Block::Rule, 1));
	}
	if let Some((mark, item)) = list_item(text) {
		let indent: usize = (line[..line.len() - text.len()].chars())
			.map(|c| if c == '\t' { 4 } else { 1 })
			.sum();
		return Some((Block::Item((indent / 2).min(6), mark, format::read(item.trim())), 1));
	}
	if let Some((name, note)) = line.strip_prefix("[^").and_then(|line| line.split_once("]: "))
		&& !name.is_empty()
		&& !name.contains(char::is_whitespace)
	{
		let (mut shown, mut spans) = format::read(&format!("[^{name}] "));
		let (note, note_spans) = format::read(note);
		let start = shown.len();
		spans.extend(note_spans.into_iter().map(|span| TextSpan {
			range: span.range.start + start..span.range.end + start,
			..span
		}));
		shown += &note;
		return Some((Block::Small((shown, spans)), 1));
	}
	if let Some(formula) = text.strip_prefix("$$") {
		let mut inner = formula.to_owned();
		for (i, next) in lines.iter().enumerate() {
			if i > 0 {
				inner = format!("{inner}\n{next}");
			}
			if let Some(formula) = inner.trim_end().strip_suffix("$$") {
				let formula = math::render(formula);
				return (!formula.is_empty()).then_some((Block::Math(formula), i + 1));
			}
		}
		return None;
	}
	aligned(lines).or_else(|| table(lines))
}

fn list_item(text: &str) -> Option<(Mark, &str)> {
	let bullet = ["- ", "* ", "+ "].iter().find_map(|mark| text.strip_prefix(mark));
	if let Some(item) = bullet {
		let task = [("[ ] ", false), ("[x] ", true), ("[X] ", true)];
		let task = (task.into_iter()).find_map(|(box_, is_done)| Some((Mark::Task(is_done), item.strip_prefix(box_)?)));
		let (mark, item) = task.unwrap_or((Mark::Bullet, item));
		return (!item.trim().is_empty()).then_some((mark, item));
	}
	let (number, item) = text.split_once(". ").or_else(|| text.split_once(") "))?;
	let is_number = (1..=3).contains(&number.len()) && number.bytes().all(|c| c.is_ascii_digit());
	(is_number && !item.trim().is_empty()).then(|| (Mark::Number(format!("{number}.")), item))
}

/// Something like `<p align="center">text</p>`, which can have more than one line.
fn aligned(lines: &[&str]) -> Option<(Block, usize)> {
	const TAGS: [(&str, &str, Align); 6] = [
		("<p align=\"center\">", "</p>", Align::Center),
		("<p align=\"right\">", "</p>", Align::Right),
		("<p align=\"left\">", "</p>", Align::Left),
		("<div align=\"center\">", "</div>", Align::Center),
		("<div align=\"right\">", "</div>", Align::Right),
		("<center>", "</center>", Align::Center),
	];
	let (start, end, align) = TAGS.into_iter().find(|(start, ..)| lines[0].starts_with(start))?;
	let last = lines.iter().position(|line| line.trim_end().ends_with(end))?;
	let all = lines[..=last].join("\n");
	let inner = all.trim_end().strip_prefix(start)?.strip_suffix(end)?.trim();
	(!inner.is_empty()).then(|| (Block::Aligned(align, format::read(inner)), last + 1))
}

fn table(lines: &[&str]) -> Option<(Block, usize)> {
	fn cells(line: &str) -> Vec<&str> {
		let line = line.trim();
		let line = line.strip_prefix('|').unwrap_or(line);
		let line = line.strip_suffix('|').unwrap_or(line);
		line.split('|').map(str::trim).collect()
	}

	let rule = lines.get(1).filter(|_| lines[0].contains('|'))?;
	let aligns = cells(rule).into_iter().map(|cell| {
		let is_rule = cell.contains('-') && cell.trim_matches(':').chars().all(|c| c == '-');
		is_rule.then(|| match (cell.starts_with(':'), cell.ends_with(':')) {
			(true, true) => Align::Center,
			(false, true) => Align::Right,
			_ => Align::Left,
		})
	});
	let aligns: Vec<Align> = aligns.collect::<Option<_>>()?;
	if cells(lines[0]).len() != aligns.len() {
		return None;
	}
	let more = lines[2..].iter().take_while(|line| line.contains('|')).count();
	let rows = std::iter::once(&lines[0]).chain(&lines[2..2 + more]).map(|line| {
		let mut row: Vec<Styled> = cells(line).into_iter().map(format::read).collect();
		row.resize_with(aligns.len(), Styled::default);
		row
	});
	let rows = rows.collect();
	Some((Block::Table(aligns, rows), 2 + more))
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
	let text = replace_tags(&text, names);
	let text = text.trim_start_matches(['#', '-']).strip_prefix(' ').unwrap_or(&text);
	let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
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
			[
				text("look:"),
				Block::Code("rust".into(), "fn main() {}\n\t<@1>".into()),
				text("nice")
			]
		);
		assert_eq!(parse("```one two```"), [Block::Code(String::new(), "one two".into())]);
		assert_eq!(parse("```never closed"), [text("```never closed")]);
		assert_eq!(parse("``````"), []);
	}

	#[test]
	fn structure() {
		let plain = |s: &str| (s.to_owned(), Vec::new());
		assert_eq!(
			parse("# Big\ntext\n### small\n#tag\n-# tiny\n---"),
			[
				Block::Heading(1, plain("Big")),
				text("text"),
				Block::Heading(3, plain("small")),
				text("#tag"),
				Block::Small(plain("tiny")),
				Block::Rule
			]
		);
		assert_eq!(
			parse("- a\n  - b\n3. c\n- [x] d\n-5 degrees"),
			[
				Block::Item(0, Mark::Bullet, plain("a")),
				Block::Item(1, Mark::Bullet, plain("b")),
				Block::Item(0, Mark::Number("3.".into()), plain("c")),
				Block::Item(0, Mark::Task(true), plain("d")),
				text("-5 degrees")
			]
		);
		assert_eq!(
			parse("| a | b |\n|---|--:|\n| 1 |\nend"),
			[
				Block::Table(
					vec![Align::Left, Align::Right],
					vec![vec![plain("a"), plain("b")], vec![plain("1"), plain("")]]
				),
				text("end")
			]
		);
		assert_eq!(parse("a | b\nc"), [text("a | b\nc")]);
		assert_eq!(
			parse("<p align=\"center\">a\nb</p>\n$$x^2$$"),
			[Block::Aligned(Align::Center, plain("a\nb")), Block::Math("x²".into())]
		);
		assert!(matches!(
			&parse("```mermaid\ngraph TD\nA-->B\n```")[..],
			[Block::Diagram(..)]
		));
		assert!(matches!(&parse("```mermaid\npie\n```")[..], [Block::Code(..)]));
		assert!(matches!(
			&parse("a[^1]\n[^1]: note")[..],
			[Block::Text(..), Block::Small(..)]
		));
		assert_eq!(parse("$$ never closed"), [text("$$ never closed")]);
		assert_eq!(preview("# Title", &TestNames), "Title");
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
