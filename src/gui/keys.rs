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
//! Names of keys, for push to talk.
//!
//! What counts is where the key is on the keyboard, and not what is written on it. That's why another layout doesn't
//! change which key it is.

use uing::windowing::{Modifiers, MouseButton};
use winit::keyboard::{NativeKeyCode, PhysicalKey};

/// For the settings.
pub fn name_of_key(key: PhysicalKey) -> String {
	match key {
		PhysicalKey::Code(code) => format!("{code:?}"),
		PhysicalKey::Unidentified(NativeKeyCode::Xkb(number)) => format!("Key{number}"),
		PhysicalKey::Unidentified(other) => format!("{other:?}"),
	}
}

/// The left and the right one are for clicking.
pub fn name_of_button(button: MouseButton) -> Option<String> {
	match button {
		MouseButton::Left | MouseButton::Right => None,
		MouseButton::Middle => Some("MouseMiddle".into()),
		MouseButton::Back => Some("MouseBack".into()),
		MouseButton::Forward => Some("MouseForward".into()),
		MouseButton::Other(number) => Some(format!("Mouse{number}")),
	}
}

/// Whether it's one of the keys that are usually held together with another one.
pub fn is_modifier(name: &str) -> bool {
	let name = name.strip_suffix("Left").or(name.strip_suffix("Right"));
	matches!(name, Some("Control" | "Shift" | "Alt" | "Super"))
}

/// The key together with what is held at the same time, like "Ctrl+Shift+KeyM".
pub fn with_modifiers(name: &str, held: Modifiers) -> String {
	// While one of them is pressed, it's already held, or it isn't yet. That depends on the window system.
	if is_modifier(name) {
		return name.to_owned();
	}
	let all = [
		(held.ctrl, "Ctrl"),
		(held.alt, "Alt"),
		(held.shift, "Shift"),
		(held.meta, "Meta"),
	];
	let held = all.into_iter().filter(|(is_held, _)| *is_held).map(|(_, name)| name);
	held.chain([name]).collect::<Vec<_>>().join("+")
}

/// For people: "ControlLeft" is "Left Control".
pub fn describe(name: &str) -> String {
	if let Some((held, name)) = name.rsplit_once('+') {
		return format!("{held}+{}", describe(name));
	}
	let plain = [
		("Key", ""),
		("Digit", ""),
		("Arrow", "Arrow "),
		("Numpad", "Numpad "),
		("Mouse", "Mouse "),
	];
	for (start, shown) in plain {
		if let Some(rest) = name.strip_prefix(start).filter(|rest| !rest.is_empty()) {
			return format!("{shown}{}", split_words(rest));
		}
	}
	for side in ["Left", "Right"] {
		if let Some(rest) = name.strip_suffix(side).filter(|rest| !rest.is_empty()) {
			return format!("{side} {}", split_words(rest));
		}
	}
	split_words(name)
}

/// "PageDown" is "Page Down", but "F12" stays.
fn split_words(name: &str) -> String {
	let mut words = String::new();
	for c in name.chars() {
		if c.is_uppercase() && words.ends_with(char::is_lowercase) {
			words.push(' ');
		}
		words.push(c);
	}
	words
}

/// For the desktop, which wants the names that X11 uses. It has none for mouse buttons, and doesn't take keys like
/// Shift on their own.
pub fn for_desktop(name: &str) -> Option<String> {
	if let Some((held, name)) = name.rsplit_once('+') {
		let held = held.to_uppercase().replace("META", "LOGO");
		return Some(format!("{held}+{}", for_desktop(name)?));
	}
	if let Some(letter) = name
		.strip_prefix("Key")
		.filter(|rest| rest.starts_with(|c: char| c.is_ascii_uppercase()))
	{
		return Some(letter.to_ascii_lowercase());
	}
	if let Some(digit) = name.strip_prefix("Digit") {
		return Some(digit.into());
	}
	if let Some(digit) = name.strip_prefix("Numpad").filter(|rest| rest.parse::<u8>().is_ok()) {
		return Some(format!("KP_{digit}"));
	}
	if name.strip_prefix('F').is_some_and(|rest| rest.parse::<u8>().is_ok()) {
		return Some(name.into());
	}
	let name = match name {
		"Backquote" => "grave",
		"Backslash" => "backslash",
		"BracketLeft" => "bracketleft",
		"BracketRight" => "bracketright",
		"Comma" => "comma",
		"Equal" => "equal",
		"IntlBackslash" => "less",
		"Minus" => "minus",
		"Period" => "period",
		"Quote" => "apostrophe",
		"Semicolon" => "semicolon",
		"Slash" => "slash",
		"Space" => "space",
		"Tab" => "Tab",
		"CapsLock" => "Caps_Lock",
		"Insert" | "Delete" | "Home" | "End" | "Pause" | "Escape" => name,
		"PageUp" => "Page_Up",
		"PageDown" => "Page_Down",
		"PrintScreen" => "Print",
		"ScrollLock" => "Scroll_Lock",
		"ArrowUp" => "Up",
		"ArrowDown" => "Down",
		"ArrowLeft" => "Left",
		"ArrowRight" => "Right",
		"NumpadAdd" => "KP_Add",
		"NumpadSubtract" => "KP_Subtract",
		"NumpadMultiply" => "KP_Multiply",
		"NumpadDivide" => "KP_Divide",
		"NumpadDecimal" => "KP_Decimal",
		"NumpadEnter" => "KP_Enter",
		_ => return None,
	};
	Some(name.into())
}

#[cfg(test)]
mod tests {
	use winit::keyboard::KeyCode;

	use super::*;

	#[test]
	fn names() {
		let all = |code| {
			let name = name_of_key(PhysicalKey::Code(code));
			(describe(&name), for_desktop(&name))
		};
		let some = |a: &str, b: &str| (a.to_owned(), Some(b.to_owned()));
		assert_eq!(all(KeyCode::KeyV), some("V", "v"));
		assert_eq!(all(KeyCode::Digit4), some("4", "4"));
		assert_eq!(all(KeyCode::F13), some("F13", "F13"));
		assert_eq!(all(KeyCode::Numpad0), some("Numpad 0", "KP_0"));
		assert_eq!(all(KeyCode::PageDown), some("Page Down", "Page_Down"));
		assert_eq!(all(KeyCode::ArrowLeft), some("Arrow Left", "Left"));
		assert_eq!(all(KeyCode::ControlLeft), ("Left Control".into(), None));

		let unknown = name_of_key(PhysicalKey::Unidentified(NativeKeyCode::Xkb(193)));
		assert_eq!((describe(&unknown), for_desktop(&unknown)), ("193".into(), None));
		assert_eq!(name_of_button(MouseButton::Left), None);
		let button = name_of_button(MouseButton::Back).unwrap();
		assert_eq!((describe(&button), for_desktop(&button)), ("Mouse Back".into(), None));
	}

	#[test]
	fn together() {
		let held = Modifiers {
			ctrl: true,
			shift: true,
			alt: false,
			meta: false,
		};
		let name = with_modifiers("KeyM", held);
		assert_eq!(name, "Ctrl+Shift+KeyM");
		assert_eq!(describe(&name), "Ctrl+Shift+M");
		assert_eq!(for_desktop(&name).as_deref(), Some("CTRL+SHIFT+m"));
		assert_eq!(for_desktop("Meta+F8").as_deref(), Some("LOGO+F8"));
		assert_eq!(for_desktop(&with_modifiers("MouseBack", held)), None);

		assert_eq!(with_modifiers("ControlLeft", held), "ControlLeft");
		assert!(!is_modifier("ArrowLeft") && !is_modifier("KeyM"));
	}
}
