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
//! Markdown, in both directions: putting it around what was typed, and turning it into styles.

use std::ops::Range;

use uing::TextSpan;

/// What the buttons above the text field do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
	CodeBlock,
	Code,
	Bold,
	Italic,
	Underline,
	Strikethrough,
	Spoiler,
	Quote,
}

impl Format {
	pub const ALL: [Self; 8] = [
		Self::CodeBlock,
		Self::Code,
		Self::Bold,
		Self::Italic,
		Self::Underline,
		Self::Strikethrough,
		Self::Spoiler,
		Self::Quote,
	];

	fn marker(self) -> &'static str {
		match self {
			Self::CodeBlock => "```",
			Self::Code => "`",
			Self::Bold => "**",
			Self::Italic => "*",
			Self::Underline => "__",
			Self::Strikethrough => "~~",
			Self::Spoiler => "||",
			Self::Quote => "> ",
		}
	}
}

/// What a button does to a text.
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
	/// The part that goes away.
	pub replaced: Range<usize>,
	/// What comes there.
	pub new: String,
	/// What is selected afterwards, or where the cursor is if it's empty.
	pub selection: Range<usize>,
}

pub fn apply(format: Format, text: &str, selection: Range<usize>) -> Change {
	let (before, selected, after) = (
		&text[..selection.start],
		&text[selection.clone()],
		&text[selection.end..],
	);
	let marker = format.marker();
	let at = selection.start;
	let is_new_line = before.is_empty() || before.ends_with('\n');
	let break_before = if is_new_line { "" } else { "\n" };

	match format {
		Format::Quote => {
			let lines: Vec<String> = selected.split('\n').map(|line| format!("{marker}{line}")).collect();
			let new = format!("{break_before}{}", lines.join("\n"));
			let end = at + new.len();
			Change {
				replaced: selection,
				new,
				selection: end..end,
			}
		}
		Format::CodeBlock => {
			let is_line_end = after.is_empty() || after.starts_with('\n');
			let break_after = if is_line_end { "" } else { "\n" };
			let code = selected.trim_matches('\n');
			let new = format!("{break_before}```\n{code}\n```{break_after}");
			let cursor = match code.is_empty() {
				true => at + break_before.len() + "```\n".len(),
				false => at + new.len(),
			};
			Change {
				replaced: selection,
				new,
				selection: cursor..cursor,
			}
		}
		// These only work within a line.
		Format::Code if selected.contains('\n') => apply(Format::CodeBlock, text, selection),
		_ => {
			let size = marker.len();
			// The second time takes it away again, whether the markers are selected too or not.
			if is_marked(format, before.chars().rev(), after.chars()) {
				return Change {
					replaced: selection.start - size..selection.end + size,
					new: selected.to_owned(),
					selection: at - size..selection.end - size,
				};
			}
			let is_only_markers = selected.chars().all(|c| marker.starts_with(c));
			if !is_only_markers && is_marked(format, selected.chars(), selected.chars().rev()) {
				let inner = &selected[size..selected.len() - size];
				return Change {
					new: inner.to_owned(),
					selection: at..at + inner.len(),
					replaced: selection,
				};
			}
			// Spaces next to a marker would make it a normal character, so they stay outside.
			let start = selected.len() - selected.trim_start().len();
			let end = selected.trim_end().len().max(start);
			let inner = &selected[start..end];
			let replaced = at + start..at + end;
			Change {
				selection: replaced.start + size..replaced.end + size,
				replaced,
				new: format!("{marker}{inner}{marker}"),
			}
		}
	}
}

/// Whether a text between two others already has this format, because the first one ends with its marker and the other
/// one starts with it.
fn is_marked(format: Format, before: impl Iterator<Item = char>, after: impl Iterator<Item = char>) -> bool {
	let marker = format.marker();
	let count = before
		.zip(after)
		.take_while(|(a, b)| marker.starts_with(*a) && a == b)
		.count();
	match format {
		// Two stars are bold, and three are both.
		Format::Italic => count % 2 == 1,
		_ => count >= marker.len(),
	}
}

/// Whether the cursor is in a block of code that was opened before it.
pub fn is_in_code(before_cursor: &str) -> bool {
	before_cursor.matches("```").count() % 2 == 1
}

/// Close a block of code that was forgotten, or it would only be text.
pub fn close_code(text: String) -> String {
	let is_open = is_in_code(&text)
		&& text
			.rfind("```")
			.is_some_and(|at| at == 0 || text[..at].ends_with('\n'));
	let has_code = text.rsplit("```").next().is_some_and(|code| !code.trim().is_empty());
	match is_open && has_code {
		true => format!("{text}\n```"),
		false => text,
	}
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Style {
	bold: bool,
	italic: bool,
	underline: bool,
	strikethrough: bool,
	monospace: bool,
}

/// Take the markers out of a text, and say what they were for.
pub fn read(text: &str) -> (String, Vec<TextSpan>) {
	let mut reader = Reader::default();
	reader.read(text, None, Style::default());
	(reader.text, reader.spans)
}

#[derive(Default)]
struct Reader {
	text: String,
	spans: Vec<TextSpan>,
}

/// The longest ones first.
const MARKERS: [&str; 6] = ["***", "**", "__", "~~", "*", "_"];

impl Reader {
	fn push(&mut self, text: &str, style: Style) {
		if text.is_empty() {
			return;
		}
		let start = self.text.len();
		self.text += text;
		if style != Style::default() {
			self.spans.push(TextSpan {
				range: start..self.text.len(),
				bold: style.bold,
				italic: style.italic,
				underline: style.underline,
				strikethrough: style.strikethrough,
				monospace: style.monospace,
			});
		}
	}

	/// `before` is the character in front of the text.
	fn read(&mut self, text: &str, before: Option<char>, style: Style) {
		// Everything until here was dealt with.
		let mut done = 0;
		let mut at = 0;
		while let Some(next) = text[at..].chars().next() {
			let rest = &text[at..];
			let previous = text[..at].chars().next_back().or(before);

			if next == '\\' && rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) {
				self.push(&text[done..at], style);
				done = at + 1;
				at += 2;
			} else if next == '`' {
				let length = run(rest, '`');
				let after = at + length;
				match find_code_end(&text[after..], length) {
					Some(end) => {
						self.push(&text[done..at], style);
						let code = &text[after..after + end];
						let code = if code.trim().is_empty() { code } else { code.trim() };
						let monospace = Style {
							monospace: true,
							..style
						};
						self.push(code, monospace);
						at = after + end + length;
						done = at;
					}
					None => at = after,
				}
			} else if rest.starts_with("https://") || rest.starts_with("http://") {
				// Addresses can have any of the markers in them.
				let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
				at += rest[..end].trim_end_matches(['*', '_', '~', '`']).len();
			} else if let Some((marker, end)) = find_marked(rest, previous) {
				self.push(&text[done..at], style);
				let inner = &rest[marker.len()..end];
				let inner_style = Style {
					bold: style.bold || marker.starts_with("**"),
					italic: style.italic || matches!(marker, "***" | "*" | "_"),
					underline: style.underline || marker == "__",
					strikethrough: style.strikethrough || marker == "~~",
					..style
				};
				self.read(inner, marker.chars().next(), inner_style);
				at += end + marker.len();
				done = at;
			} else if matches!(next, '*' | '_' | '~') {
				// The rest of the same ones can't start anything either.
				at += run(rest, next);
			} else {
				at += next.len_utf8();
			}
		}
		self.push(&text[done..], style);
	}
}

/// How often a character is repeated at the start of a text.
fn run(text: &str, character: char) -> usize {
	text.len() - text.trim_start_matches(character).len()
}

fn find_code_end(text: &str, length: usize) -> Option<usize> {
	let mut at = 0;
	while let Some(start) = text[at..].find('`') {
		let found = run(&text[at + start..], '`');
		if found == length {
			return Some(at + start);
		}
		at += start + found;
	}
	None
}

/// If a text starts with a marker that is closed later, returns it and where the closing one is.
fn find_marked(text: &str, previous: Option<char>) -> Option<(&'static str, usize)> {
	let marker = MARKERS.into_iter().find(|marker| text.starts_with(marker))?;
	let character = marker.chars().next()?;
	let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
	let inner = &text[marker.len()..];
	// Things like 2 * 3 and some_long_name aren't about looks.
	if inner.starts_with(char::is_whitespace) || (character == '_' && is_word(previous)) {
		return None;
	}

	let mut at = 0;
	while let Some(next) = inner[at..].chars().next() {
		let rest = &inner[at..];
		if next == '\\' {
			at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
			continue;
		}
		if next == '`' {
			let length = run(rest, '`');
			at += length + find_code_end(&rest[length..], length).map_or(0, |end| end + length);
			continue;
		}
		if next != character {
			at += next.len_utf8();
			continue;
		}

		let length = run(rest, character);
		// Three of them close both kinds, and the inner one comes first.
		let fits = match marker.len() {
			1 => length != 2,
			wanted => length >= wanted,
		};
		let end = at + length.saturating_sub(marker.len());
		let has_space = inner[..at].ends_with(char::is_whitespace);
		let ends_word = character != '_' || !is_word(rest[length..].chars().next());
		if at > 0 && fits && !has_space && ends_word {
			return Some((marker, marker.len() + end));
		}
		at += length;
	}
	None
}

#[cfg(test)]
mod tests {
	use super::*;

	/// The text, and each span with letters for what it is.
	fn shown(text: &str) -> (String, Vec<(String, String)>) {
		let (text, spans) = read(text);
		let spans = (spans.iter())
			.map(|span| {
				let letters = [
					(span.bold, 'b'),
					(span.italic, 'i'),
					(span.underline, 'u'),
					(span.strikethrough, 's'),
					(span.monospace, 'm'),
				];
				let letters = letters
					.into_iter()
					.filter(|(is_on, _)| *is_on)
					.map(|(_, letter)| letter);
				(text[span.range.clone()].to_owned(), letters.collect())
			})
			.collect();
		(text, spans)
	}

	fn check(input: &str, text: &str, spans: &[(&str, &str)]) {
		let spans: Vec<_> = (spans.iter())
			.map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
			.collect();
		assert_eq!(shown(input), (text.to_owned(), spans), "{input}");
	}

	#[test]
	fn styles() {
		check("a **b** c", "a b c", &[("b", "b")]);
		check("*b* _c_", "b c", &[("b", "i"), ("c", "i")]);
		check("__b__ ~~ä~~", "b ä", &[("b", "u"), ("ä", "s")]);
		check("***b***", "b", &[("b", "bi")]);
		check("**a *b***", "a b", &[("a ", "b"), ("b", "bi")]);
		check("**a *b* c**", "a b c", &[("a ", "b"), ("b", "bi"), (" c", "b")]);
		check("*a **b** c*", "a b c", &[("a ", "i"), ("b", "bi"), (" c", "i")]);
		check("run `**x**` now", "run **x** now", &[("**x**", "m")]);
		check("``a`b`` c", "a`b c", &[("a`b", "m")]);
		check("**a `*` b**", "a * b", &[("a ", "b"), ("*", "bm"), (" b", "b")]);
		check(
			r"\*not\* **a\*\*b**",
			"*not* a**b",
			&[("a", "b"), ("*", "b"), ("*b", "b")],
		);
	}

	#[test]
	fn not_styles() {
		for same in [
			"2 * 3 * 4",
			"some_long_name and __init",
			"snake_case_name",
			"**",
			"****",
			"a ** b ** c",
			"**never closed",
			"`never closed",
			"* a list",
			"~ about ~ this",
			"https://example.com/a_b_c*d*e **",
			"C:\\folder",
			"",
		] {
			check(same, same, &[]);
		}
		check(
			"**https://example.com/a_b_**",
			"https://example.com/a_b_",
			&[("https://example.com/a_b_", "b")],
		);
	}

	/// Whatever people write, it must not crash.
	#[test]
	fn odd_texts() {
		let pieces = ["*", "**", "_", "`", "~~", "\\", "ä", " ", "a", "http://", "\n"];
		for number in 0..pieces.len().pow(5) {
			let mut rest = number;
			let mut text = String::new();
			for _ in 0..5 {
				text += pieces[rest % pieces.len()];
				rest /= pieces.len();
			}
			let (shown, spans) = read(&text);
			assert!(
				spans.iter().all(|span| shown.get(span.range.clone()).is_some()),
				"{text:?}"
			);
		}
	}

	#[test]
	fn applying() {
		// The selection is between "[" and "]" before and after it.
		let applied = |format, text: &str| {
			let (start, end) = (text.find('[').unwrap(), text.find(']').unwrap() - 1);
			let mut text = text.replace(['[', ']'], "");
			let change = apply(format, &text, start..end);
			text.replace_range(change.replaced, &change.new);
			text.insert(change.selection.end, ']');
			text.insert(change.selection.start, '[');
			text
		};
		assert_eq!(applied(Format::Bold, "say [it] loud"), "say **[it]** loud");
		assert_eq!(applied(Format::Bold, "say[ it ]loud"), "say **[it]** loud");
		assert_eq!(applied(Format::Bold, "say [**it**] loud"), "say [it] loud");
		assert_eq!(applied(Format::Bold, "say **[it]** loud"), "say [it] loud");
		assert_eq!(applied(Format::Italic, "**[it]**"), "***[it]***");
		assert_eq!(applied(Format::Italic, "***[it]***"), "**[it]**");
		assert_eq!(applied(Format::Italic, "[***it***]"), "[**it**]");
		assert_eq!(applied(Format::Italic, "[**it**]"), "*[**it**]*");
		assert_eq!(applied(Format::Bold, "***[ä]***"), "*[ä]*");
		assert_eq!(applied(Format::Underline, "[it]"), "__[it]__");
		assert_eq!(applied(Format::Code, "run [ls] now"), "run `[ls]` now");
		assert_eq!(applied(Format::Code, "[a\nb]"), "```\na\nb\n```[]");
		assert_eq!(
			applied(Format::CodeBlock, "look: [a\nb] ok"),
			"look: \n```\na\nb\n```\n[] ok"
		);
		assert_eq!(applied(Format::Quote, "[a\nb]"), "> a\n> b[]");

		assert_eq!(applied(Format::Bold, "[]"), "**[]**");
		assert_eq!(applied(Format::Bold, "**[]**"), "[]");
		assert_eq!(applied(Format::Bold, "[**]"), "**[**]**");
		assert_eq!(applied(Format::CodeBlock, "[]"), "```\n[]\n```");
		assert_eq!(applied(Format::CodeBlock, "hi[]"), "hi\n```\n[]\n```");
	}

	#[test]
	fn code_blocks() {
		assert!(!is_in_code("text"));
		assert!(is_in_code("```\nfn"));
		assert!(!is_in_code("```\nfn\n```"));
		assert_eq!(close_code("```rust\nfn".into()), "```rust\nfn\n```");
		assert_eq!(close_code("```\nfn\n```".into()), "```\nfn\n```");
		assert_eq!(close_code("what does ``` do".into()), "what does ``` do");
		assert_eq!(close_code("```".into()), "```");
	}
}
