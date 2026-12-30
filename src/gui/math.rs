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

//! Formulas in TeX, written with ordinary characters. That doesn't look like a book, but it can be read.

/// The ones that people really use in a chat.
const SYMBOLS: &[(&str, &str)] = &[
	("alpha", "α"),
	("beta", "β"),
	("gamma", "γ"),
	("delta", "δ"),
	("epsilon", "ε"),
	("varepsilon", "ε"),
	("zeta", "ζ"),
	("eta", "η"),
	("theta", "θ"),
	("iota", "ι"),
	("kappa", "κ"),
	("lambda", "λ"),
	("mu", "μ"),
	("nu", "ν"),
	("xi", "ξ"),
	("pi", "π"),
	("rho", "ρ"),
	("sigma", "σ"),
	("tau", "τ"),
	("phi", "φ"),
	("varphi", "φ"),
	("chi", "χ"),
	("psi", "ψ"),
	("omega", "ω"),
	("Gamma", "Γ"),
	("Delta", "Δ"),
	("Theta", "Θ"),
	("Lambda", "Λ"),
	("Xi", "Ξ"),
	("Pi", "Π"),
	("Sigma", "Σ"),
	("Phi", "Φ"),
	("Psi", "Ψ"),
	("Omega", "Ω"),
	("sum", "∑"),
	("prod", "∏"),
	("int", "∫"),
	("oint", "∮"),
	("infty", "∞"),
	("partial", "∂"),
	("nabla", "∇"),
	("times", "×"),
	("cdot", "·"),
	("div", "÷"),
	("pm", "±"),
	("mp", "∓"),
	("leq", "≤"),
	("le", "≤"),
	("geq", "≥"),
	("ge", "≥"),
	("neq", "≠"),
	("ne", "≠"),
	("approx", "≈"),
	("equiv", "≡"),
	("sim", "∼"),
	("propto", "∝"),
	("in", "∈"),
	("notin", "∉"),
	("subset", "⊂"),
	("subseteq", "⊆"),
	("supset", "⊃"),
	("cup", "∪"),
	("cap", "∩"),
	("emptyset", "∅"),
	("forall", "∀"),
	("exists", "∃"),
	("neg", "¬"),
	("land", "∧"),
	("lor", "∨"),
	("to", "→"),
	("rightarrow", "→"),
	("leftarrow", "←"),
	("Rightarrow", "⇒"),
	("implies", "⇒"),
	("Leftarrow", "⇐"),
	("Leftrightarrow", "⇔"),
	("iff", "⇔"),
	("mapsto", "↦"),
	("ldots", "…"),
	("dots", "…"),
	("cdots", "⋯"),
	("circ", "∘"),
	("degree", "°"),
	("hbar", "ℏ"),
	("ell", "ℓ"),
	("angle", "∠"),
	("perp", "⊥"),
	("parallel", "∥"),
	("star", "⋆"),
	("prime", "′"),
	("langle", "⟨"),
	("rangle", "⟩"),
	("lfloor", "⌊"),
	("rfloor", "⌋"),
	("lceil", "⌈"),
	("rceil", "⌉"),
	("quad", "  "),
	("qquad", "    "),
	("left", ""),
	("right", ""),
	("displaystyle", ""),
];
const SETS: &[(&str, &str)] = &[("R", "ℝ"), ("N", "ℕ"), ("Z", "ℤ"), ("Q", "ℚ"), ("C", "ℂ"), ("P", "ℙ")];
const LOW: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₌₍₎ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ";
const LOW_FROM: &str = "0123456789+-=()aehijklmnoprstuvx";
const HIGH: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁼⁽⁾ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻᵀ";
const HIGH_FROM: &str = "0123456789+-=()abcdefghijklmnoprstuvwxyzT";

/// Above the line, if there are characters for all of it.
pub fn superscript(text: &str) -> Option<String> {
	shift(text, HIGH_FROM, HIGH)
}

fn shift(text: &str, from: &str, to: &str) -> Option<String> {
	(text.chars())
		.map(|c| to.chars().nth(from.chars().position(|other| other == c)?))
		.collect()
}

pub fn render(tex: &str) -> String {
	let mut out = String::with_capacity(tex.len());
	let mut rest = tex.trim();
	while let Some(next) = rest.chars().next() {
		match next {
			'\\' => {
				let (text, after) = command(&rest[1..]);
				out += &text;
				rest = after;
			}
			'^' | '_' => {
				let (inner, after) = argument(&rest[1..]);
				let shifted = match next {
					'^' => superscript(&inner),
					_ => shift(&inner, LOW_FROM, LOW),
				};
				match shifted {
					Some(text) => out += &text,
					None if inner.chars().count() == 1 => out.extend([next.to_string(), inner]),
					None => out += &format!("{next}({inner})"),
				}
				rest = after;
			}
			'{' | '}' => rest = &rest[1..],
			'&' => rest = &rest[1..],
			_ => {
				out.push(next);
				rest = &rest[next.len_utf8()..];
			}
		}
	}
	out.trim().to_owned()
}

/// What a command stands for, and what comes after it.
fn command(text: &str) -> (String, &str) {
	let length = text.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(text.len());
	let (name, after) = text.split_at(length);
	match name {
		"" => {
			let next = text.chars().next().unwrap_or('\\');
			let rest = text.get(next.len_utf8()..).unwrap_or_default();
			match next {
				'\\' => ("\n".into(), rest),
				',' | ';' | ':' | ' ' => (" ".into(), rest),
				'!' => (String::new(), rest),
				_ => (next.into(), rest),
			}
		}
		"frac" | "dfrac" | "tfrac" => {
			let (above, after) = argument(after);
			let (below, after) = argument(after);
			(format!("{}/{}", in_brackets(&above), in_brackets(&below)), after)
		}
		"sqrt" => {
			let (inner, after) = argument(after);
			(format!("√{}", in_brackets(&inner)), after)
		}
		"text" | "mathrm" | "textbf" | "mathbf" | "mathit" | "operatorname" | "mathcal" => argument(after),
		"mathbb" => {
			let (inner, after) = argument(after);
			let set = SETS.iter().find(|(name, _)| *name == inner);
			(set.map_or(inner, |(_, set)| (*set).to_owned()), after)
		}
		_ => match SYMBOLS.iter().find(|(symbol, _)| *symbol == name) {
			// One space only ends the name.
			Some((_, symbol)) => ((*symbol).to_owned(), after),
			// Things like \sin and \log.
			None => (name.to_owned(), after),
		},
	}
}

/// What a command is about: something in braces, or only one character.
fn argument(text: &str) -> (String, &str) {
	let text = text.trim_start();
	if let Some(inner) = text.strip_prefix('{') {
		let mut depth = 1;
		for (at, c) in inner.char_indices() {
			depth += match c {
				'{' => 1,
				'}' => -1,
				_ => 0,
			};
			if depth == 0 {
				return (render(&inner[..at]), &inner[at + 1..]);
			}
		}
		return (render(inner), "");
	}
	match text.chars().next() {
		Some('\\') => command(&text[1..]),
		Some(c) => (c.into(), &text[c.len_utf8()..]),
		None => (String::new(), text),
	}
}

/// Only where it would mean something else without them.
fn in_brackets(text: &str) -> String {
	match text
		.chars()
		.all(|c| c.is_alphanumeric() || "⁰¹²³⁴⁵⁶⁷⁸⁹₀₁₂₃₄₅₆₇₈₉√".contains(c))
	{
		true => text.to_owned(),
		false => format!("({text})"),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn formulas() {
		assert_eq!(render(r"E = mc^2"), "E = mc²");
		assert_eq!(render(r"\frac{a+b}{2} \leq \sqrt{x_1}"), "(a+b)/2 ≤ √x₁");
		assert_eq!(render(r"\sum_{i=1}^{n} x_i"), "∑ᵢ₌₁ⁿ xᵢ");
		assert_eq!(render(r"e^{i\pi} + 1 = 0"), "e^(iπ) + 1 = 0");
		assert_eq!(render(r"x \in \mathbb{R}, \text{for all}"), "x ∈ ℝ, for all");
		for broken in [r"\", r"\frac", r"\frac{", "^", "{", r"\sqrt{\frac{1"] {
			render(broken);
		}
	}
}
