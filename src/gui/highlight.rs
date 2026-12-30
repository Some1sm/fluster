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

//! Colors for code. It doesn't understand any language, but it knows what words, texts and comments look like in most of
//! them, which is good enough for reading.

use uing::TextSpan;

const KEYWORD: u32 = 0xc792eaff;
const TEXT: u32 = 0xa5d6a7ff;
const COMMENT: u32 = 0x8b93a7ff;
const NUMBER: u32 = 0xf7a878ff;
const NAME: u32 = 0x82aaffff;
const ADDED: u32 = 0x7ee787ff;
const REMOVED: u32 = 0xff8f86ff;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Family {
	/// Comments start with two slashes.
	Slashes,
	/// Comments start with #.
	Hash,
	/// Comments start with two dashes.
	Dashes,
	/// Tags, and comments around them.
	Markup,
	Styles,
	Data,
	Diff,
	Markdown,
	/// What programs tell while they run. Only how bad a line is matters there.
	Log,
	Plain,
}

const KEYWORDS: &str = " abstract alias and any as assert async await bool boolean break byte case catch char class const \
	continue crate debugger declare def default defer del delete do double dyn elif else elsif end endif enum esac except \
	export extends extern false fi final finally float fn for foreach from func function global go goto if impl implements \
	import in include inherit instanceof int interface internal is lambda let local long loop match mod module move mut \
	namespace new nil None not null of operator or override package pass private protected pub public raise readonly rec ref \
	repeat require return self Self short signed sizeof static str string struct super switch template then this throw throws \
	trait True False true try type typedef typeof undefined union unless unsafe unsigned until use using val var virtual void \
	volatile when where while with yield ";
const SQL: &str = " select insert update delete from where and or not null into values set create table drop alter join left \
	right inner outer on group by order limit as distinct having union index primary key references default if exists begin \
	commit view with case when then else end like in is asc desc ";

/// Goes through a text line by line, because some comments are longer than that.
#[derive(Debug, Clone)]
pub struct Highlighter {
	family: Family,
	is_sql: bool,
	is_in_comment: bool,
}

impl Highlighter {
	/// The language is the word after ```, or the end of a file name.
	pub fn new(language: &str) -> Self {
		let language = language.trim().to_lowercase();
		let family = match language.as_str() {
			"" | "txt" | "text" | "plain" | "plaintext" | "csv" | "tsv" | "srt" | "vtt" | "license" => Family::Plain,
			"log" | "logs" => Family::Log,
			"md" | "markdown" | "readme" => Family::Markdown,
			"diff" | "patch" => Family::Diff,
			"json" | "json5" | "jsonl" | "jsonc" => Family::Data,
			"css" | "scss" | "less" => Family::Styles,
			"html" | "htm" | "xml" | "svg" | "vue" | "svelte" | "xhtml" => Family::Markup,
			"sql" | "lua" | "hs" | "haskell" | "elm" | "ada" | "vhdl" => Family::Dashes,
			"py" | "python" | "rb" | "ruby" | "sh" | "bash" | "zsh" | "fish" | "shell" | "console" | "yml" | "yaml"
			| "toml" | "ini" | "conf" | "cfg" | "nix" | "pl" | "perl" | "r" | "ex" | "exs" | "elixir" | "jl"
			| "julia" | "ps1" | "powershell" | "cmake" | "make" | "makefile" | "dockerfile" | "docker" | "env"
			| "properties" | "service" | "graphql" | "tcl" | "justfile" | "nim" | ".gitignore" | ".editorconfig" => Family::Hash,
			_ => Family::Slashes,
		};
		Self {
			family,
			is_sql: language == "sql",
			is_in_comment: false,
		}
	}

	/// The colors of the next line.
	pub fn line(&mut self, line: &str) -> Vec<TextSpan> {
		let mut spans = Vec::new();
		let mut color = |start: usize, end: usize, color: u32| {
			if start < end {
				spans.push(TextSpan {
					range: start..end,
					color: Some(color),
					..plain_span()
				});
			}
		};
		match self.family {
			Family::Plain => return spans,
			Family::Diff => {
				let shade = match () {
					_ if line.starts_with("+++") || line.starts_with("---") || line.starts_with("@@") => Some(NAME),
					_ if line.starts_with('+') => Some(ADDED),
					_ if line.starts_with('-') => Some(REMOVED),
					_ => None,
				};
				if let Some(shade) = shade {
					color(0, line.len(), shade);
				}
				return spans;
			}
			Family::Log => {
				let is_time = |c: char| {
					c.is_ascii_digit() || matches!(c, '-' | ':' | '.' | ',' | '/' | '[' | ']' | 'T' | 'Z' | '+')
				};
				let time: usize = (line.split_inclusive(' '))
					.take_while(|word| word.trim_end().chars().all(is_time))
					.map(str::len)
					.sum();
				color(0, time, COMMENT);
				let mut at = time;
				for word in line[time..].split_inclusive(|c: char| !c.is_alphanumeric()) {
					let name = word.trim_end_matches(|c: char| !c.is_alphanumeric());
					let shade = match name {
						"ERROR" | "Error" | "error" | "ERR" | "FATAL" | "fatal" | "CRITICAL" | "CRIT" | "PANIC"
						| "panic" | "panicked" | "SEVERE" | "FAILED" | "failed" => Some(REMOVED),
						"WARN" | "WARNING" | "Warning" | "warning" | "warn" => Some(NUMBER),
						"INFO" | "info" | "NOTICE" => Some(NAME),
						"DEBUG" | "debug" | "TRACE" | "trace" | "VERBOSE" => Some(COMMENT),
						_ => None,
					};
					if let Some(shade) = shade {
						color(at, at + name.len(), shade);
					}
					at += word.len();
				}
				return spans;
			}
			Family::Markdown => {
				let start = line.trim_start();
				if start.starts_with('#') {
					color(0, line.len(), KEYWORD);
				} else if start.starts_with('>') {
					color(0, line.len(), COMMENT);
				} else if start.starts_with("```") {
					color(0, line.len(), NUMBER);
				}
				return spans;
			}
			_ => {}
		}

		let (open, close) = match self.family {
			Family::Markup => ("<!--", "-->"),
			Family::Dashes => ("--[[", "]]"),
			Family::Hash | Family::Data => ("\0", "\0"),
			_ => ("/*", "*/"),
		};
		let line_comment = match self.family {
			Family::Slashes | Family::Data => "//",
			Family::Hash => "#",
			Family::Dashes => "--",
			_ => "\0",
		};
		let mut at = 0;
		while at < line.len() {
			let rest = &line[at..];
			if self.is_in_comment {
				let end = rest.find(close).map(|end| at + end + close.len());
				self.is_in_comment = end.is_none();
				let end = end.unwrap_or(line.len());
				color(at, end, COMMENT);
				at = end;
				continue;
			}
			if rest.starts_with(open) {
				self.is_in_comment = true;
				color(at, at + open.len(), COMMENT);
				at += open.len();
				continue;
			}
			// In a shell, "$#" isn't a comment, and neither is the color #fff.
			let is_after_space = line[..at].chars().next_back().is_none_or(char::is_whitespace);
			if rest.starts_with(line_comment) && (self.family != Family::Hash || is_after_space) {
				color(at, line.len(), COMMENT);
				break;
			}
			let Some(next) = rest.chars().next() else { break };
			match next {
				'"' | '`' | '\'' => {
					let end = at + text_end(rest, next);
					// A single one is also in words like "don't", and it starts the lifetimes of Rust.
					let is_closed = end > at + 1 && line[..end].ends_with(next);
					if next == '\'' && !is_closed {
						at += 1;
						continue;
					}
					let is_key = matches!(self.family, Family::Data) && line[end..].trim_start().starts_with(':');
					color(at, end, if is_key { NAME } else { TEXT });
					at = end;
				}
				_ if next.is_ascii_digit() => {
					let end = rest
						.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_')))
						.unwrap_or(rest.len());
					color(at, at + end, NUMBER);
					at += end;
				}
				_ if next.is_alphabetic() || matches!(next, '_' | '@' | '$') => {
					let is_dashed = matches!(self.family, Family::Styles | Family::Markup | Family::Hash);
					let is_part = |c: char| c.is_alphanumeric() || c == '_' || (is_dashed && c == '-');
					let end = rest[next.len_utf8()..].find(|c| !is_part(c));
					let end = at + end.map_or(rest.len(), |end| end + next.len_utf8());
					let (word, after) = (&line[at..end], &line[end..]);
					let is_keyword = match self.family {
						_ if self.is_sql => SQL.contains(&format!(" {} ", word.to_lowercase())),
						Family::Markup => line[..at].ends_with('<') || line[..at].ends_with("</"),
						Family::Styles => next == '@',
						_ => KEYWORDS.contains(&format!(" {word} ")),
					};
					let is_name = match self.family {
						Family::Markup => after.starts_with('='),
						Family::Styles => after.starts_with(':'),
						Family::Hash if line[..at].trim_start().trim_start_matches("- ").is_empty() => {
							after.starts_with(':') || after.trim_start().starts_with('=') || after.starts_with('(')
						}
						_ => after.starts_with('(') || after.starts_with("!("),
					};
					if is_keyword {
						color(at, end, KEYWORD);
					} else if is_name {
						color(at, end, NAME);
					}
					at = end;
				}
				_ => at += next.len_utf8(),
			}
		}
		spans
	}
}

/// All lines of a piece of code at once.
pub fn highlight(language: &str, code: &str) -> Vec<TextSpan> {
	let mut highlighter = Highlighter::new(language);
	let mut start = 0;
	let mut all = Vec::new();
	for line in code.split('\n') {
		for mut span in highlighter.line(line) {
			span.range = span.range.start + start..span.range.end + start;
			all.push(span);
		}
		start += line.len() + 1;
	}
	all
}

pub fn plain_span() -> TextSpan {
	TextSpan {
		range: 0..0,
		bold: false,
		italic: false,
		underline: false,
		strikethrough: false,
		monospace: false,
		color: None,
	}
}

/// Where a text in quotes ends, or the line if it doesn't.
fn text_end(text: &str, quote: char) -> usize {
	let mut is_escaped = false;
	for (at, c) in text.char_indices().skip(1) {
		match c {
			_ if is_escaped => is_escaped = false,
			'\\' => is_escaped = true,
			_ if c == quote => return at + c.len_utf8(),
			_ => {}
		}
	}
	text.len()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn colors<'a>(language: &str, code: &'a str) -> Vec<(&'a str, u32)> {
		(highlight(language, code).into_iter())
			.map(|span| (&code[span.range.clone()], span.color.unwrap()))
			.collect()
	}

	#[test]
	fn code() {
		assert_eq!(
			colors("rust", "let a = \"x\\\"//\"; // é\ncall(0x1f)"),
			[
				("let", KEYWORD),
				("\"x\\\"//\"", TEXT),
				("// é", COMMENT),
				("call", NAME),
				("0x1f", NUMBER)
			]
		);
		assert_eq!(colors("rust", "fn a<'a>()"), [("fn", KEYWORD)]);
		assert_eq!(
			colors("c", "a /* b\nif */ c"),
			[("/*", COMMENT), (" b", COMMENT), ("if */", COMMENT)]
		);
		assert_eq!(
			colors("py", "# if\nx = 'a#b'"),
			[("# if", COMMENT), ("x", NAME), ("'a#b'", TEXT)]
		);
		assert_eq!(colors("json", "{\"a\": \"b\"}"), [("\"a\"", NAME), ("\"b\"", TEXT)]);
		assert_eq!(
			colors("html", "<b id=\"x\">if</b>"),
			[("b", KEYWORD), ("id", NAME), ("\"x\"", TEXT), ("b", KEYWORD)]
		);
		assert_eq!(colors("diff", "+a\n b\n-c"), [("+a", ADDED), ("-c", REMOVED)]);
		assert_eq!(colors("", "let a = 1"), []);
		assert_eq!(colors("sql", "SELECT a"), [("SELECT", KEYWORD)]);
		assert_eq!(
			colors("log", "2026-12-30 12:00:01 [ERROR] é failed: 12\nINFO ok"),
			[
				("2026-12-30 12:00:01 ", COMMENT),
				("ERROR", REMOVED),
				("failed", REMOVED),
				("INFO", NAME)
			]
		);
	}
}
