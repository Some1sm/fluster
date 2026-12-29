use frienderer::Renderer;
use frienderer::glam::Vec2;

use crate::{TextInputAction, UiContext};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Modifiers {
	pub shift: bool,
	pub ctrl: bool,
	pub alt: bool,
	pub meta: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TouchPhase {
	Started,
	Moved,
	Ended,
	Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ImeEvent {
	Enabled,
	Preedit(String, Option<(usize, usize)>),
	Commit(String),
	Disabled,
}

/// Mouse button ― left, right, middle, etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MouseButton {
	Left,
	Right,
	Middle,
	Back,
	Forward,
	Other(u16),
}

pub trait UingApp<K> {
	fn ui_mut(&mut self) -> &mut UiContext;

	fn on_modifiers_changed(&mut self, modifiers: Modifiers) {
		self.ui_mut()
			.on_modifiers_changed(modifiers.meta, modifiers.shift, modifiers.ctrl, modifiers.alt);
	}

	fn on_ime(&mut self, ime_event: &ImeEvent) {
		match ime_event {
			ImeEvent::Preedit(text, cursor) => {
				self.ui_mut()
					.on_text_input_action(TextInputAction::Preedit, false, text, *cursor);
			}
			ImeEvent::Commit(text) => {
				self.ui_mut()
					.on_text_input_action(TextInputAction::Commit, false, text, None);
			}
			_ => {}
		}
	}

	fn on_key_input(&mut self, key_event: &K) -> bool;

	fn on_cursor_moved(&mut self, position: Vec2) {
		self.ui_mut().on_cursor_moved(position);
	}

	fn on_mouse_wheel(&mut self, delta: Vec2, phase: TouchPhase) {
		let mut is_touch_scrolling = false;
		let mut is_wheel_scrolling = false;

		match phase {
			TouchPhase::Started => is_touch_scrolling = true,
			TouchPhase::Moved => is_wheel_scrolling = true,
			TouchPhase::Ended | TouchPhase::Cancelled => is_touch_scrolling = false,
		}

		self.ui_mut()
			.on_mouse_wheel(delta, is_touch_scrolling, is_wheel_scrolling);
	}

	fn on_mouse_button(&mut self, pressed: bool, button: MouseButton) {
		self.ui_mut().on_mouse_button(pressed, button);
	}

	fn on_redraw(&mut self, renderer: &mut Renderer, viewport: Vec2, scale_factor: f32);
}

#[cfg(feature = "winit")]
pub mod winit;
