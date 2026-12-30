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

use super::math;

/// It's replaced with the color of the theme.
pub const LINK: u32 = 0x5ac8faff;
const HIGHLIGHT: u32 = 0xffd866ff;
const MATH: u32 = 0xc3e88dff;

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
	Link,
	Bullets,
	Numbers,
	Tasks,
	/// From 1 to 3.
	Heading(u8),
	Small,
	Highlight,
	Math,
	Footnote,
	Center,
	Right,
	Diagram,
	Table,
	Rule,
}

impl Format {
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
			Self::Highlight => "==",
			Self::Math => "$",
			Self::Bullets => "- ",
			Self::Tasks => "- [ ] ",
			Self::Heading(1) => "# ",
			Self::Heading(2) => "## ",
			Self::Heading(_) => "### ",
			Self::Small => "-# ",
			Self::Link | Self::Numbers | Self::Footnote | Self::Center | Self::Right => "",
			Self::Diagram | Self::Table | Self::Rule => "",
		}
	}

	/// Whether it's about whole lines.
	fn is_for_lines(self) -> bool {
		matches!(
			self,
			Self::Quote | Self::Bullets | Self::Numbers | Self::Tasks | Self::Heading(_) | Self::Small
		)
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

	// Something on lines of its own. The part in the middle is selected, so that it can be typed over.
	let insert = |start: &str, middle: &str, end: &str| {
		let is_line_end = after.is_empty() || after.starts_with('\n');
		let break_after = if is_line_end { "" } else { "\n" };
		let from = at + break_before.len() + start.len();
		Change {
			replaced: selection.clone(),
			new: format!("{break_before}{start}{middle}{end}{break_after}"),
			selection: from..from + middle.len(),
		}
	};
	let selected_or = |other: &'static str| match selected.trim().is_empty() {
		true => other.to_owned(),
		false => selected.trim_matches('\n').to_owned(),
	};

	match format {
		_ if format.is_for_lines() => {
			let mark = |(i, line)| match format {
				Format::Numbers => format!("{}. {line}", i + 1),
				_ => format!("{marker}{line}"),
			};
			let lines: Vec<String> = selected.split('\n').enumerate().map(mark).collect();
			// With nothing selected, it's about the line with the cursor.
			let start = match selected.is_empty() {
				true => before.rfind('\n').map_or(0, |end| end + 1),
				false => at,
			};
			let (break_before, line) = match selected.is_empty() {
				true => ("", &before[start..]),
				false => (break_before, ""),
			};
			let new = format!("{break_before}{}{line}", lines.join("\n"));
			let end = start + new.len();
			Change {
				replaced: start..selection.end,
				new,
				selection: end..end,
			}
		}
		Format::Link => {
			let is_address = selected.starts_with("https://") || selected.starts_with("http://");
			let (text, address) = match is_address {
				true => ("", selected),
				false => (selected, "https://"),
			};
			let new = format!("[{text}]({address})");
			let cursor = match is_address || text.is_empty() {
				true => at + 1..at + 1,
				false => at + text.len() + 3..at + new.len() - 1,
			};
			Change {
				replaced: selection,
				new,
				selection: cursor,
			}
		}
		Format::Footnote => {
			let number = (1..).find(|n| !text.contains(&format!("[^{n}]"))).unwrap_or(1);
			let new = format!("{selected}[^{number}]{after}\n[^{number}]: ");
			let end = at + new.len();
			Change {
				replaced: selection.start..text.len(),
				new,
				selection: end..end,
			}
		}
		Format::Center => insert("<p align=\"center\">", &selected_or("text"), "</p>"),
		Format::Right => insert("<p align=\"right\">", &selected_or("text"), "</p>"),
		Format::Diagram => insert(
			"```mermaid\ngraph TD\n",
			&selected_or("A[Start] --> B{Question?}\nB -->|Yes| C[Good]\nB -->|No| D[Try again]"),
			"\n```",
		),
		Format::Table => insert("| ", "Name", " | Value |\n| --- | --- |\n| a | 1 |\n| b | 2 |"),
		Format::Rule => {
			let new = format!("{selected}{break_before}---\n");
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
	color: Option<u32>,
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
const MARKERS: [&str; 7] = ["***", "**", "__", "~~", "==", "*", "_"];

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
				color: style.color,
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
			} else if let Some((number, length)) = find_footnote(rest) {
				self.push(&text[done..at], style);
				let color = Some(LINK);
				self.push(&number, Style { color, ..style });
				at += length;
				done = at;
			} else if let Some((label, length)) = find_link(rest) {
				self.push(&text[done..at], style);
				let color = Some(LINK);
				self.read(label, Some('['), Style { color, ..style });
				at += length;
				done = at;
			} else if next == '$'
				&& !previous.is_some_and(char::is_alphanumeric)
				&& let Some(length) = find_math(&rest[1..])
			{
				self.push(&text[done..at], style);
				let math = Style {
					color: Some(MATH),
					italic: true,
					..style
				};
				self.push(&math::render(&rest[1..=length]), math);
				at += length + 2;
				done = at;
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
					color: if marker == "==" { Some(HIGHLIGHT) } else { style.color },
					..style
				};
				self.read(inner, marker.chars().next(), inner_style);
				at += end + marker.len();
				done = at;
			} else if matches!(next, '*' | '_' | '~' | '=') {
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

/// Something like [^1]. Returns what to show, and how long it is.
fn find_footnote(text: &str) -> Option<(String, usize)> {
	let (name, _) = text.strip_prefix("[^")?.split_once(']')?;
	let is_name = !name.is_empty() && name.len() <= 20 && !name.contains(char::is_whitespace);
	is_name.then(|| (math::superscript(name).unwrap_or(format!("[{name}]")), name.len() + 3))
}

/// The text of a link like \[this](https://example.com), and how long all of it is.
fn find_link(text: &str) -> Option<(&str, usize)> {
	let label_end = text.strip_prefix('[')?.find("](")? + 1;
	let label = &text[1..label_end];
	let address = &text[label_end + 2..];
	let is_address = address.starts_with("https://") || address.starts_with("http://");
	if !is_address || label.trim().is_empty() || label.contains(['\n', '[']) {
		return None;
	}
	let mut depth = 0;
	for (at, c) in address.char_indices() {
		match c {
			'(' => depth += 1,
			')' if depth == 0 => return Some((label, label_end + 2 + at + 1)),
			')' => depth -= 1,
			_ if c.is_whitespace() => return None,
			_ => {}
		}
	}
	None
}

/// How long a formula is, if it's one and not about money.
fn find_math(text: &str) -> Option<usize> {
	let end = text.find(['$', '\n']).filter(|end| text[*end..].starts_with('$'))?;
	let (formula, after) = (&text[..end], &text[end + 1..]);
	let is_letter = formula.chars().count() == 1 && formula.starts_with(char::is_alphabetic);
	let is_formula = is_letter || formula.contains(['\\', '^', '_', '=', '{', '+', '<', '>']);
	let is_tight = !formula.starts_with(char::is_whitespace) && !formula.ends_with(char::is_whitespace);
	(is_formula && is_tight && !after.starts_with(char::is_alphanumeric)).then_some(end)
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
	let is_careful = matches!(character, '_' | '=');
	if inner.starts_with(char::is_whitespace) || (is_careful && is_word(previous)) {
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
		let ends_word = !is_careful || !is_word(rest[length..].chars().next());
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
			"a ==b== [c **d**](https://e.example/(f)) g",
			"a b c d g",
			&[("b", ""), ("c ", ""), ("d", "b")],
		);
		check("$x^2$ and [^1]", "x² and ¹", &[("x²", "i"), ("¹", "")]);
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
			"a == b == c and a==b==c",
			"$5 to $10, or 5$ and 6$, $HOME/$USER",
			"[not a link](file:///etc) [x]( [y]",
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
		let pieces = [
			"*",
			"**",
			"_",
			"`",
			"~~",
			"\\",
			"ä",
			" ",
			"a",
			"http://",
			"\n",
			"==",
			"$",
			"[^1]",
			"[",
			"](http://b",
			")",
			"^",
			"{",
		];
		for number in 0..pieces.len().pow(4) {
			let mut rest = number;
			let mut text = String::new();
			for _ in 0..4 {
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
		assert_eq!(applied(Format::Numbers, "x\n[a\nb]"), "x\n1. a\n2. b[]");
		assert_eq!(applied(Format::Heading(2), "x\nab[]c"), "x\n## ab[]c");
		assert_eq!(applied(Format::Link, "see [it]"), "see [it]([https://])");
		assert_eq!(applied(Format::Link, "[https://a.example]"), "[[]](https://a.example)");
		// These have the same brackets as the selection above.
		let mut text = "a[^1] b c".to_owned();
		let change = apply(Format::Footnote, &text, 7..7);
		text.replace_range(change.replaced, &change.new);
		assert_eq!(text, "a[^1] b[^2] c\n[^2]: ");
		assert_eq!(change.selection, text.len()..text.len());
		assert_eq!(applied(Format::Table, "[]").matches('\n').count(), 3);
		assert_eq!(applied(Format::Center, "[a]"), "<p align=\"center\">[a]</p>");
		assert_eq!(applied(Format::Rule, "a[]"), "a\n---\n[]");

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
