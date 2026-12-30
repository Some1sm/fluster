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

//! Flowcharts in the words of Mermaid: who is there, and who points to whom. Other kinds of diagrams stay code.

use std::collections::HashMap;

/// Bigger ones are only drawn when someone asks for it.
const SIMPLE: usize = 16;
/// And nobody could read these anymore.
const MOST: usize = 150;

const CHARACTER_WIDTH: f32 = 7.6;
const LINE_HEIGHT: f32 = 20.0;
const NODE_WIDTHS: (f32, f32) = (56.0, 210.0);
pub const NODE_PADDING: f32 = 12.0;
/// Between boxes next to each other, and between one step and the next one.
const GAP: f32 = 24.0;
const STEP: f32 = 46.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
	#[default]
	Box,
	Round,
	/// For questions.
	Diamond,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
	name: String,
	pub text: String,
	pub shape: Shape,
	pub x: f32,
	pub y: f32,
	pub width: f32,
	pub height: f32,
	step: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
	pub from: usize,
	pub to: usize,
	pub label: String,
	pub has_arrow: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Diagram {
	/// From left to right instead of from top to bottom.
	pub is_sideways: bool,
	is_reversed: bool,
	pub nodes: Vec<Node>,
	pub edges: Vec<Edge>,
	pub width: f32,
	pub height: f32,
}

impl Diagram {
	pub fn parse(code: &str) -> Option<Self> {
		let lines = code.split(['\n', ';']).map(str::trim);
		let mut lines = lines.filter(|line| !line.is_empty() && !line.starts_with("%%"));
		let mut head = lines.next()?.split_whitespace();
		if !matches!(head.next()?, "graph" | "flowchart") {
			return None;
		}
		let direction = head.next().unwrap_or("TD");
		let mut diagram = Self {
			is_sideways: matches!(direction, "LR" | "RL"),
			is_reversed: matches!(direction, "RL" | "BT"),
			..Self::default()
		};
		let mut names = HashMap::new();
		for line in lines {
			let word = line.split_whitespace().next().unwrap_or_default();
			// They're about colors, and about groups that aren't drawn.
			if matches!(
				word,
				"subgraph" | "end" | "style" | "class" | "classDef" | "linkStyle" | "click" | "direction"
			) {
				continue;
			}
			diagram.read_line(line, &mut names)?;
			if diagram.nodes.len() > MOST {
				return None;
			}
		}
		if diagram.nodes.is_empty() {
			return None;
		}
		diagram.arrange();
		Some(diagram)
	}

	pub fn is_simple(&self) -> bool {
		self.nodes.len() <= SIMPLE
	}

	/// Something like `A[Start] --> B & C -->|yes| D`.
	fn read_line(&mut self, line: &str, names: &mut HashMap<String, usize>) -> Option<()> {
		let mut rest = line;
		let mut before: Vec<usize> = Vec::new();
		let mut link: Option<(String, bool)> = None;
		loop {
			let mut group = Vec::new();
			loop {
				let (node, after) = self.read_node(rest, names)?;
				group.push(node);
				rest = after.trim_start();
				match rest.strip_prefix('&') {
					Some(after) => rest = after.trim_start(),
					None => break,
				}
			}
			if let Some((label, has_arrow)) = link.take() {
				for from in before {
					for to in &group {
						self.edges.push(Edge {
							from,
							to: *to,
							label: label.clone(),
							has_arrow,
						});
					}
				}
			}
			if rest.is_empty() {
				return Some(());
			}
			let (label, has_arrow, after) = read_link(rest)?;
			link = Some((label, has_arrow));
			rest = after.trim_start();
			before = group;
		}
	}

	fn read_node<'a>(&mut self, text: &'a str, names: &mut HashMap<String, usize>) -> Option<(usize, &'a str)> {
		let is_part = |(at, c): (usize, char)| {
			// A dash can be the start of an arrow.
			let is_dash = c == '-' && !text[at..].starts_with("--") && !text[at..].starts_with("-.");
			c.is_alphanumeric() || c == '_' || (is_dash && at > 0)
		};
		let end = text
			.char_indices()
			.find(|c| !is_part(*c))
			.map_or(text.len(), |(at, _)| at);
		if end == 0 {
			return None;
		}
		let (name, mut rest) = text.split_at(end);
		let id = *names.entry(name.to_owned()).or_insert_with(|| {
			self.nodes.push(Node {
				name: name.to_owned(),
				text: name.to_owned(),
				..Node::default()
			});
			self.nodes.len() - 1
		});
		const SHAPES: [(&str, &str, Shape); 10] = [
			("((", "))", Shape::Round),
			("([", "])", Shape::Round),
			("[[", "]]", Shape::Box),
			("[(", ")]", Shape::Round),
			("[/", "/]", Shape::Box),
			("{{", "}}", Shape::Diamond),
			("[", "]", Shape::Box),
			("(", ")", Shape::Round),
			("{", "}", Shape::Diamond),
			(">", "]", Shape::Box),
		];
		if let Some((open, close, shape)) = SHAPES.into_iter().find(|(open, ..)| rest.starts_with(open)) {
			let inner = &rest[open.len()..];
			let end = match inner.starts_with('"') {
				// There can be anything in quotes.
				true => inner[1..].find('"')? + 2,
				false => 0,
			};
			let end = end + inner[end..].find(close)?;
			let text = inner[..end].trim().trim_matches('"');
			let text = text.replace("<br/>", "\n").replace("<br>", "\n").replace("\\n", "\n");
			(self.nodes[id].text, self.nodes[id].shape) = (text, shape);
			rest = &inner[end + close.len()..];
		}
		// The name of a style.
		if let Some(after) = rest.strip_prefix(":::") {
			let end = after.find(|c: char| !c.is_alphanumeric()).unwrap_or(after.len());
			rest = &after[end..];
		}
		Some((id, rest))
	}

	/// Give everything a place: each box goes one step further than the last one that points to it.
	fn arrange(&mut self) {
		let count = self.nodes.len();
		// Arrows that go back to an earlier one don't move it.
		let mut is_back = vec![false; self.edges.len()];
		let mut seen = vec![0_u8; count];
		for start in 0..count {
			let mut stack = vec![(start, 0)];
			while let Some((node, next)) = stack.pop() {
				seen[node] = 1.max(seen[node]);
				let edge = (self.edges.iter().enumerate())
					.skip(next)
					.find(|(_, edge)| edge.from == node);
				match edge {
					Some((i, edge)) => {
						stack.push((node, i + 1));
						match seen[edge.to] {
							0 => stack.push((edge.to, 0)),
							1 => is_back[i] = true,
							_ => {}
						}
					}
					None => seen[node] = 2,
				}
			}
		}
		for _ in 0..count {
			let mut is_changed = false;
			for (edge, _) in self.edges.iter().zip(&is_back).filter(|(_, is_back)| !**is_back) {
				let step = self.nodes[edge.from].step + 1;
				if self.nodes[edge.to].step < step {
					self.nodes[edge.to].step = step;
					is_changed = true;
				}
			}
			if !is_changed {
				break;
			}
		}

		for node in &mut self.nodes {
			let longest = node.text.lines().map(|line| line.chars().count()).max().unwrap_or(0);
			let extra = if node.shape == Shape::Diamond { 3.0 } else { 2.0 } * NODE_PADDING;
			node.width = (longest as f32 * CHARACTER_WIDTH + extra).clamp(NODE_WIDTHS.0, NODE_WIDTHS.1);
			let per_line = ((node.width - extra) / CHARACTER_WIDTH).max(1.0);
			let lines: f32 = (node.text.lines())
				.map(|line| (line.chars().count() as f32 / per_line).ceil().max(1.0))
				.sum();
			node.height = lines.max(1.0) * LINE_HEIGHT + 2.0 * 8.0;
		}

		let last = self.nodes.iter().map(|node| node.step).max().unwrap_or(0);
		let mut steps: Vec<Vec<usize>> = vec![Vec::new(); last + 1];
		for (i, node) in self.nodes.iter().enumerate() {
			steps[node.step].push(i);
		}
		// Next to where the arrows come from, so that fewer of them cross.
		let mut place = vec![0.0_f32; count];
		for step in &mut steps {
			let wanted = |node: usize, place: &[f32]| {
				let from = self
					.edges
					.iter()
					.zip(&is_back)
					.filter(|(edge, back)| edge.to == node && !**back);
				let (sum, count) = from.fold((0.0, 0.0), |(sum, count), (edge, _)| {
					(sum + place[edge.from], count + 1.0)
				});
				if count > 0.0 { sum / count } else { 0.0 }
			};
			step.sort_by(|a, b| wanted(*a, &place).total_cmp(&wanted(*b, &place)));
			for (i, node) in step.iter().enumerate() {
				place[*node] = (i as f32 + 0.5) / step.len() as f32;
			}
		}
		if self.is_reversed {
			steps.reverse();
		}

		let has_labels = self.edges.iter().any(|edge| !edge.label.is_empty());
		// How much a box needs along the arrows and across them.
		let size = |node: &Node| match self.is_sideways {
			true => (node.width, node.height),
			false => (node.height, node.width),
		};
		let across = |step: &[usize]| {
			step.iter().map(|node| size(&self.nodes[*node]).1).sum::<f32>() + GAP * step.len().saturating_sub(1) as f32
		};
		let widest = steps.iter().map(|step| across(step)).fold(0.0, f32::max);
		let label_width = match self.is_sideways && has_labels {
			true => (self.edges.iter())
				.map(|edge| edge.label.chars().count() as f32 * 7.0 + 12.0)
				.fold(0.0, f32::max),
			false => 0.0,
		};
		let gap = STEP.max(label_width + 26.0);
		let mut along = 0.0;
		let mut places = Vec::new();
		for step in &steps {
			let deepest = step.iter().map(|node| size(&self.nodes[*node]).0).fold(0.0, f32::max);
			let mut at = (widest - across(step)) / 2.0;
			for node in step {
				let (depth, breadth) = size(&self.nodes[*node]);
				places.push((*node, along + (deepest - depth) / 2.0, at));
				at += breadth + GAP;
			}
			along += deepest + gap;
		}
		let along = (along - gap).max(0.0);
		for (node, a, b) in places {
			let node = &mut self.nodes[node];
			(node.x, node.y) = if self.is_sideways { (a, b) } else { (b, a) };
		}
		(self.width, self.height) = if self.is_sideways {
			(along, widest)
		} else {
			(widest, along)
		};
	}

	/// The corners of the line for an arrow. It leaves from the side that looks to the next step.
	pub fn path(&self, edge: &Edge) -> [(f32, f32); 4] {
		let (from, to) = (&self.nodes[edge.from], &self.nodes[edge.to]);
		let middle = |node: &Node| (node.x + node.width / 2.0, node.y + node.height / 2.0);
		let ((from_x, from_y), (to_x, to_y)) = (middle(from), middle(to));
		if self.is_sideways {
			let is_forward = to_x >= from_x;
			let start = if is_forward { from.x + from.width } else { from.x };
			let end = if is_forward { to.x } else { to.x + to.width };
			let turn = (start + end) / 2.0;
			[(start, from_y), (turn, from_y), (turn, to_y), (end, to_y)]
		} else {
			let is_forward = to_y >= from_y;
			let start = if is_forward { from.y + from.height } else { from.y };
			let end = if is_forward { to.y } else { to.y + to.height };
			let turn = (start + end) / 2.0;
			[(from_x, start), (from_x, turn), (to_x, turn), (to_x, end)]
		}
	}
}

/// What is between two boxes: its label, whether it has an arrow, and what comes after it.
fn read_link(text: &str) -> Option<(String, bool, &str)> {
	let is_line = |c: char| matches!(c, '-' | '=' | '.' | '<' | '>' | 'x' | 'o');
	// The first two are never letters.
	if !text.starts_with(['-', '=', '<']) {
		return None;
	}
	let first = text
		.find(|c: char| !matches!(c, '-' | '=' | '.' | '<'))
		.unwrap_or(text.len());
	let (start, after) = text.split_at(first);
	if after.starts_with('>') || after.starts_with("x ") || after.starts_with("o ") {
		let (label, rest) = label_in_bars(&after[1..]);
		return Some((label, true, rest));
	}
	if start.len() >= 3 && (after.starts_with([' ', '|']) || after.starts_with(char::is_alphanumeric)) {
		let (label, rest) = label_in_bars(after);
		return Some((label, false, rest));
	}
	// The label is in the middle of the arrow: -- yes -->
	let end = ["--", "==", ".-"].iter().filter_map(|mark| after.find(mark)).min()?;
	let label = after[..end].trim().trim_matches('"').to_owned();
	let after = &after[end..];
	let end = after.find(|c| !is_line(c)).unwrap_or(after.len());
	Some((label, after[..end].contains('>'), &after[end..]))
}

fn label_in_bars(text: &str) -> (String, &str) {
	let inner = text.trim_start().strip_prefix('|');
	match inner.and_then(|inner| inner.split_once('|')) {
		Some((label, rest)) => (label.trim().trim_matches('"').to_owned(), rest),
		None => (String::new(), text),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn arrows(code: &str) -> Vec<String> {
		let diagram = Diagram::parse(code).unwrap();
		let name = |i: usize| diagram.nodes[i].name.clone();
		(diagram.edges.iter())
			.map(|e| {
				format!(
					"{}{}{}:{}",
					name(e.from),
					if e.has_arrow { ">" } else { "-" },
					name(e.to),
					e.label
				)
			})
			.collect()
	}

	#[test]
	fn reading() {
		let code =
			"graph TD\n  A[Start here] --> B{Is it?}\n B -->|Yes| C(ok)\n B -- no --> D\n C --- D;D-.->A\n A ==> E & F";
		assert_eq!(
			arrows(code),
			["A>B:", "B>C:Yes", "B>D:no", "C-D:", "D>A:", "A>E:", "A>F:"]
		);
		let diagram = Diagram::parse(code).unwrap();
		assert_eq!(diagram.nodes[0].text, "Start here");
		assert_eq!(
			(diagram.nodes[1].shape, diagram.nodes[2].shape),
			(Shape::Diamond, Shape::Round)
		);
		assert!(!diagram.is_sideways && diagram.is_simple());

		assert_eq!(arrows("flowchart LR\nsome-name --> b --> c"), ["some-name>b:", "b>c:"]);
		assert_eq!(Diagram::parse("graph LR\nA[\"a [b]\"]").unwrap().nodes[0].text, "a [b]");
		for other in ["sequenceDiagram\nA->>B: hi", "", "graph TD", "graph TD\n%$ --> ("] {
			assert_eq!(Diagram::parse(other), None, "{other}");
		}
	}

	#[test]
	fn places() {
		let diagram = Diagram::parse("graph TD\nA-->B\nA-->C\nB-->D\nC-->D\nD-->A").unwrap();
		let steps: Vec<usize> = diagram.nodes.iter().map(|node| node.step).collect();
		assert_eq!(steps, [0, 1, 1, 2]);
		for (i, a) in diagram.nodes.iter().enumerate() {
			assert!(a.x >= 0.0 && a.x + a.width <= diagram.width + 0.1);
			assert!(a.y >= 0.0 && a.y + a.height <= diagram.height + 0.1);
			for b in &diagram.nodes[i + 1..] {
				let is_apart =
					a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
				assert!(is_apart, "{a:?} {b:?}");
			}
		}
		assert!(Diagram::parse("graph LR\nA-->A").is_some());
	}
}
