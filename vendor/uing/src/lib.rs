//! `uing` is an immediate-mode GUI framework that takes inspiration from
//! [Ryan Fleury's UI series](https://www.rfleury.com/p/ui-series-table-of-contents),
//! [Figma](https://www.figma.com/) and [osu!framework](https://github.com/ppy/osu-framework)
//! for different aspects.
//!
//! ## Example of component
//!
//! Here's a simple slider:
//!
//! ```
//! use uing::prelude::*;
//! use uing::{UiContext, WidgetKey, WidgetReaction, wk};
//!
//! fn slider(ui: &mut UiContext, key: WidgetKey, value: &mut f32, start: f32, end: f32) -> WidgetReaction {
//!     let slider_width = 200.0;
//!     let slider = ui.build_widget(key).clickable().color(0x112233ff).size_fixed(30.0, slider_width).build();
//!     {
//!         if slider.l_clicked() {
//!             let rel_mouse_pos = ui.mouse().pos - ui.widget(slider.id()).solved_rect().pos;
//!             *value = start + (start - end) * (rel_mouse_pos.x / slider_width).clamp(0.0, 1.0);
//!         }
//!
//!         let value_width = slider_width * (*value) / (end - start);
//!         let value_rect = ui.build_widget(wk!([key])).color(0x32ff32ff).size_wh(fixed(value_width), FILL).build();
//!         ui.add_child(slider, value_rect);
//!     }
//!     slider
//! }
//! ```
//!
//! ## Design
//!
//! While `uing` is immediate-mode, it retains a tree of widgets under the hood. The goal is to give
//! you an immediate-mode API without some of the caveats of a fully immediate-mode UI architecture.
//! Each widget is identified by a user-defined widget key ([`WidgetKey`]) so that we can refer to the same state
//! from one frame to the next. It lets us write stuff like `if my_widget.clicked() { ... }` to
//! handle widget interactions, while also having declarative layouts. Beware that this means
//! interactions have a one-frame delay, though this is usually not noticeable.
//!
//! There is only one type of widget: [`Widget`], just a fat struct. The various core features like
//! box drawing, text, image, scrolling etc. are implemented with bitflags ([`WidgetFlags`] type),
//! and any component you want to create will be a composition of one or multiple widgets.
//!
//! Everything about the style of widgets (background color, border color/radius/width, padding,
//! box shadows, etc.) as well as layouting (flex row/col, table row/col, gap...) is customizable.
//! As such, interface code can look really verbose. In the future I plan to come up with some kind
//! of theming system to avoid having to specify these properties all the time.
//!
//! Animations are achieved using second-order dynamics, basically spring physics, inspired from the
//! video [Giving Personality to Procedural Animations using Math](https://youtu.be/KPoeNZZ6H4s).
//! That way we describe animations as a specific pattern of response to a value change rather than
//! a set of keyframes, meaning we never run into an edge case where unexpected value jumps happen.
//!
//! ## Windowing & Rendering
//!
//! `uing` is windowing-agnostic. It does not depend on [`winit`](https://crates.io/crates/winit),
//! [`miniquad`](https://crates.io/crates/miniquad) or any other windowing library out there. You
//! are responsible for integrating `uing` with your windowing library of choice. I've used
//! [`winit`](https://crates.io/crates/winit) for all of my testing, as can be seen in the
//! [`playground`](https://git.speykious.dev/Speykious/uing/examples/playground.rs) example.
//!
//! If you want your app to support multiple windows, make sure to have a separate [`UiContext`]
//! dedicated for each window.
//!
//! The UI is rendered using [`frienderer`](https://crates.io/crates/frienderer). It is not
//! renderer-agnostic, so you cannot swap it out for something else unfortunately, and it's not
//! something I really have in plans for this framework, at least right now. So if you want to do
//! custom rendering, you will have to use `frienderer`'s draw commands.

use std::collections::VecDeque;
use std::fmt;
use std::hash::Hash;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime};

use cursor_icon::CursorIcon;
use frienderer::glam::Vec2;
use frienderer::parley::PlainEditor;

use frienderer::{Color, TextBrush};

mod context;
mod layout;
mod state;
mod widget;
mod widget_tree;

pub mod anime;
pub mod components;
pub mod prelude;
pub mod theme;
pub mod windowing;

#[cfg(feature = "inspector")]
mod inspector;
#[cfg(feature = "inspector")]
pub use inspector::*;

pub use context::*;
pub use widget::*;

// re-exports
pub use cursor_icon;
pub use frienderer;
pub use frienderer::glam;
pub use frienderer::parley;

#[cfg(feature = "subsecond")]
static HOT_RELOAD_PATCH_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(feature = "subsecond")]
pub fn request_hot_reload_patch() {
	HOT_RELOAD_PATCH_REQUESTED.store(true, Ordering::Relaxed);
}

#[cfg(feature = "subsecond")]
/// If there was a hot reload request, consume it and run the specified function.
pub fn handle_hot_reload_patch_request(mut f: impl FnMut()) {
	if HOT_RELOAD_PATCH_REQUESTED.swap(false, Ordering::Relaxed) {
		f();
	}
}

/// Things the [`UiContext`] will call into when it needs to communicate with the underlying platform.
pub trait PlatformInteractions {
	/// Disable the input method editor. Called when the user loses focus on a text input.
	fn disable_ime(&mut self);

	/// Configure the input method editor at that rectangle's location. Called when the user focuses on a text input.
	fn enable_ime(&mut self, passwd: bool, rect: WidgetRect);

	/// Change the cursor icon. Only called once per frame at maximum.
	fn change_cursor(&mut self, cursor_icon: CursorIcon);
}

/// A platform interactions implementation that does nothing. Used in tests.
pub struct EmptyPlatformInteractions;

impl PlatformInteractions for EmptyPlatformInteractions {
	fn disable_ime(&mut self) {}
	fn enable_ime(&mut self, _passwd: bool, _rect: WidgetRect) {}
	fn change_cursor(&mut self, _cursor_icon: CursorIcon) {}
}

/// A text editing action for text inputs ― moving the caret, inserting, deleting, selecting, copy/pasting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextInputAction {
	/// Move the caret one character to the right.
	MoveRightChar,
	/// Move the caret one character to the left.
	MoveLeftChar,
	/// Move the caret one line up.
	MoveUpLine,
	/// Move the caret one line down.
	MoveDownLine,
	/// Move the caret one word to the right.
	MoveRightWord,
	/// Move the caret one word to the left.
	MoveLeftWord,
	/// Move the caret one paragraph up.
	MoveUpParagraph,
	/// Move the caret one paragraph down.
	MoveDownParagraph,
	/// Move the caret to the start of the line.
	MoveLineStart,
	/// Move the caret to the end of the line.
	MoveLineEnd,
	/// Move the caret to the start of the text.
	MoveTextStart,
	/// Move the caret to the end of the text.
	MoveTextEnd,
	/// Delete one character to the left.
	DeleteLeftChar,
	/// Delete one character to the right.
	DeleteRightChar,
	/// Delete one word to the left.
	DeleteLeftWord,
	/// Delete one word to the right.
	DeleteRightWord,
	/// Select all the text.
	SelectAll,
	/// Insert a newline if it's multiline.
	NewLine,
	/// Insert a newline if it's multiline.
	SubmitPress,
	/// Click the text input if it's not multiline.
	SubmitRelease,
	/// IME text preedit.
	Preedit,
	/// Insert some text.
	Commit,
	/// Copy the selected text to the clipboard.
	Copy,
	/// Cut the selected text to the clipboard.
	Cut,
	/// Paste the clipboard into the text.
	Paste,
}

/// State of a text input.
#[derive(Clone)]
pub struct TextInputState {
	pub editor: PlainEditor<TextBrush>,
	pub color: Color,
	pub multiline: bool,
	pub italic: bool,
	pub underline: bool,
	pub strikethrough: bool,
}

impl TextInputState {
	/// Create a new text input state using these text properties.
	fn new(text_props: &TextProps) -> Self {
		let mut editor = PlainEditor::<TextBrush>::new(text_props.font_size);
		editor.set_alignment(text_props.align);
		editor.set_quantize(true);
		let style_set = editor.edit_styles();

		for style_property in text_props.into_style_properties() {
			style_set.insert(style_property);
		}

		Self {
			editor,
			color: text_props.color,
			multiline: text_props.multiline,
			italic: text_props.italic,
			underline: text_props.underline,
			strikethrough: text_props.strikethrough,
		}
	}
}

pub type Re = ReactionEvents;

#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct ReactionEvents(u8);

#[rustfmt::skip]
impl ReactionEvents {
	/// No reaction.
	pub const NONE:        Self = Self(0);

	/// The widget is hovered.
	pub const HOVERED:     Self = Self(1 << 0);

	/// The widget is pressed (mouse button state went from released to pressed).
	pub const PRESSED:     Self = Self(1 << 1);
	/// The widget is held (mouse button state is pressed).
	pub const HELD:        Self = Self(1 << 2);
	/// The widget is released (mouse button state went from pressed to released).
	pub const RELEASED:    Self = Self(1 << 3);
	/// The widget is clicked.
	pub const CLICKED:     Self = Self(1 << 4);

	/// The widget is pressed/held/released/clicked with the mouse's left button.
	pub const MOUSE_BTN_L: Self = Self(1 << 5);
	/// The widget is pressed/held/released/clicked with the mouse's middle button.
	pub const MOUSE_BTN_M: Self = Self(1 << 6);
	/// The widget is pressed/held/released/clicked with the mouse's right button.
	pub const MOUSE_BTN_R: Self = Self(1 << 7);

	// Bit mask for all public flags. 1 if public, 0 if private.
	const MASK_PUBLIC: u8 = 0b11111111;
}

impl ReactionEvents {
	/// Whether this contains all the provided flags.
	#[inline(always)]
	pub const fn has(&self, flags: Self) -> bool {
		self.0 & flags.0 == flags.0
	}

	/// Whether this contains one of the provided flags.
	#[inline(always)]
	pub const fn has_one_of(&self, flags: Self) -> bool {
		self.0 & flags.0 > 0
	}

	/// Create a [`ReactionEvents`] from a raw [`u8`].
	/// This is useful if you need to use FFI.
	#[inline(always)]
	pub const fn from_raw(v: u8) -> Self {
		Self(v & Self::MASK_PUBLIC)
	}

	/// Get the flags as a raw [`u8`].
	/// This is useful if you need to use FFI.
	#[inline(always)]
	pub const fn into_raw(self) -> u8 {
		self.0
	}
}

impl ReactionEvents {
	/// The widget is hovered.
	pub const fn hovered(&self) -> bool {
		self.has(Self::HOVERED)
	}

	/// The widget is pressed (mouse button state went from released to pressed) with the mouse's left button.
	pub const fn l_pressed(&self) -> bool {
		self.has(Self::MOUSE_BTN_L) && self.has(Self::PRESSED)
	}

	/// The widget is held (mouse button state is pressed) with the mouse's left button.
	pub const fn l_held(&self) -> bool {
		self.has(Self::MOUSE_BTN_L) && self.has(Self::HELD)
	}

	/// The widget is released (mouse button state went from pressed to released) with the mouse's left button.
	pub const fn l_released(&self) -> bool {
		self.has(Self::MOUSE_BTN_L) && self.has(Self::RELEASED)
	}

	/// The widget is clicked with the mouse's left button.
	pub const fn l_clicked(&self) -> bool {
		self.has(Self::MOUSE_BTN_L) && self.has(Self::CLICKED)
	}

	/// The widget is pressed (mouse button state went from released to pressed) with the mouse's middle button.
	pub const fn m_pressed(&self) -> bool {
		self.has(Self::MOUSE_BTN_M) && self.has(Self::PRESSED)
	}

	/// The widget is held (mouse button state is pressed) with the mouse's middle button.
	pub const fn m_held(&self) -> bool {
		self.has(Self::MOUSE_BTN_M) && self.has(Self::HELD)
	}

	/// The widget is released (mouse button state went from pressed to released) with the mouse's middle button.
	pub const fn m_released(&self) -> bool {
		self.has(Self::MOUSE_BTN_M) && self.has(Self::RELEASED)
	}

	/// The widget is clicked with the mouse's middle button.
	pub const fn m_clicked(&self) -> bool {
		self.has(Self::MOUSE_BTN_M) && self.has(Self::CLICKED)
	}

	/// The widget is pressed (mouse button state went from released to pressed) with the mouse's right button.
	pub const fn r_pressed(&self) -> bool {
		self.has(Self::MOUSE_BTN_R) && self.has(Self::PRESSED)
	}

	/// The widget is held (mouse button state is pressed) with the mouse's right button.
	pub const fn r_held(&self) -> bool {
		self.has(Self::MOUSE_BTN_R) && self.has(Self::HELD)
	}

	/// The widget is released (mouse button state went from pressed to released) with the mouse's right button.
	pub const fn r_released(&self) -> bool {
		self.has(Self::MOUSE_BTN_R) && self.has(Self::RELEASED)
	}

	/// The widget is clicked with the mouse's right button.
	pub const fn r_clicked(&self) -> bool {
		self.has(Self::MOUSE_BTN_R) && self.has(Self::CLICKED)
	}

	/// The widget is pressed (mouse button state went from released to pressed) with any mouse button.
	pub const fn any_pressed(&self) -> bool {
		self.has(Self::PRESSED)
	}

	/// The widget is held (mouse button state is pressed) with any mouse button.
	pub const fn any_held(&self) -> bool {
		self.has(Self::HELD)
	}

	/// The widget is released (mouse button state went from pressed to released) with any mouse button.
	pub const fn any_released(&self) -> bool {
		self.has(Self::RELEASED)
	}

	/// The widget is clicked with any mouse button.
	pub const fn any_clicked(&self) -> bool {
		self.has(Self::CLICKED)
	}
}

impl fmt::Debug for ReactionEvents {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		let hov = if self.has(Self::HOVERED) { 'H' } else { '_' };

		let p = if self.has(Self::PRESSED) { 'P' } else { '_' };
		let h = if self.has(Self::HELD) { 'H' } else { '_' };
		let r = if self.has(Self::RELEASED) { 'R' } else { '_' };
		let c = if self.has(Self::CLICKED) { 'C' } else { '_' };

		let bl = if self.has(Self::MOUSE_BTN_L) { 'L' } else { '_' };
		let bm = if self.has(Self::MOUSE_BTN_M) { 'M' } else { '_' };
		let br = if self.has(Self::MOUSE_BTN_R) { 'R' } else { '_' };

		write!(f, "ReactionEvents[{hov} {p}{h}{r}{c} {bl}{bm}{br}]")
	}
}

impl Not for ReactionEvents {
	type Output = Self;

	fn not(self) -> Self::Output {
		Self(!self.0)
	}
}

impl BitAnd for ReactionEvents {
	type Output = Self;

	fn bitand(self, rhs: Self) -> Self::Output {
		Self(self.0 & rhs.0)
	}
}

impl BitAnd<bool> for ReactionEvents {
	type Output = Self;

	fn bitand(self, rhs: bool) -> Self::Output {
		if rhs { self } else { Self::NONE }
	}
}

impl BitAndAssign for ReactionEvents {
	fn bitand_assign(&mut self, rhs: Self) {
		self.0 &= rhs.0;
	}
}

impl BitOr for ReactionEvents {
	type Output = Self;

	fn bitor(self, rhs: Self) -> Self::Output {
		Self(self.0 | rhs.0)
	}
}

impl BitOrAssign for ReactionEvents {
	fn bitor_assign(&mut self, rhs: Self) {
		self.0 |= rhs.0;
	}
}

/// Internal mouse state of the UI context.
#[derive(Debug, Clone, Default)]
pub struct Mouse {
	/// Position of the mouse relative to the window.
	pub pos: Vec2,
	/// Position of the mouse in the previous frame.
	pub prev_pos: Vec2,
	/// Position of the mouse when it started pressing.
	pub start_press_pos: Vec2,
	/// When the mouse was last start-pressed.
	pub start_press_instant: Option<Instant>,
	/// Number of start-presses in roughly the same place in a row (double- or triple-clicks, but on start-press instead of end-press).
	pub start_press_count: u8,
	/// Whether the user is scrolling with the mouse wheel.
	pub is_wheel_scrolling: bool,
	/// Whether the user is scrolling with the touchpad.
	pub is_touch_scrolling: bool,
	/// Whether the user was scrolling in the previous frame.
	pub was_scrolling: bool,
	/// Scroll speed of the current and previous frame.
	pub scroll_delta: (Vec2, Vec2),
	/// Whether the left button was pressed in the current and previous frame.
	pub l_pressed: (bool, bool),
	/// Whether the right button was pressed in the current and previous frame.
	pub r_pressed: (bool, bool),
	/// Whether the middle button was pressed in the current and previous frame.
	pub m_pressed: (bool, bool),
}

impl Mouse {
	/// Mouse position relative to the position it had when it started pressing.
	pub fn offset_from_start_press_pos(&self) -> Vec2 {
		self.pos - self.start_press_pos
	}

	/// Whether the user is scrolling, whether by using the mouse wheel or the touchpad.
	pub fn is_scrolling(&self) -> bool {
		self.is_wheel_scrolling || self.is_touch_scrolling
	}

	/// Whether the user stopped scrolling in the current frame.
	pub fn is_scrolling_end(&self) -> bool {
		!self.is_scrolling() && self.was_scrolling
	}

	/// Set all buttons to not-pressed.
	pub const fn reset_pressed(&mut self) {
		self.l_pressed = (false, false);
		self.r_pressed = (false, false);
		self.m_pressed = (false, false);
	}

	/// Whether the left button is pressed in the current frame.
	#[inline]
	pub const fn l_pressed(&self) -> bool {
		self.l_pressed.0
	}

	/// Whether the left button started being pressed in the current frame.
	#[inline]
	pub const fn l_pressed_start(&self) -> bool {
		self.l_pressed.0 && !self.l_pressed.1
	}

	/// Whether the left button stopped being pressed in the current frame.
	#[inline]
	pub const fn l_pressed_end(&self) -> bool {
		!self.l_pressed.0 && self.l_pressed.1
	}

	/// Whether the right button is pressed in the current frame.
	#[inline]
	pub const fn r_pressed(&self) -> bool {
		self.r_pressed.0
	}

	/// Whether the right button started being pressed in the current frame.
	#[inline]
	pub const fn r_pressed_start(&self) -> bool {
		self.r_pressed.0 && !self.r_pressed.1
	}

	/// Whether the right button stopped being pressed in the current frame.
	#[inline]
	pub const fn r_pressed_end(&self) -> bool {
		!self.r_pressed.0 && self.r_pressed.1
	}

	/// Whether the middle button is pressed in the current frame.
	#[inline]
	pub const fn m_pressed(&self) -> bool {
		self.m_pressed.0
	}

	/// Whether the middle button started being pressed in the current frame.
	#[inline]
	pub const fn m_pressed_start(&self) -> bool {
		self.m_pressed.0 && !self.m_pressed.1
	}

	/// Whether the middle button stopped being pressed in the current frame.
	#[inline]
	pub const fn m_pressed_end(&self) -> bool {
		!self.m_pressed.0 && self.m_pressed.1
	}
}

#[derive(Clone)]
struct StableIshPerfCounter {
	name: &'static str,
	elapsed_secs: VecDeque<f64>,
	max_count: usize,
	curr_start: SystemTime,
}

impl Default for StableIshPerfCounter {
	fn default() -> Self {
		Self {
			name: Default::default(),
			elapsed_secs: Default::default(),
			max_count: Default::default(),
			curr_start: SystemTime::UNIX_EPOCH,
		}
	}
}

impl StableIshPerfCounter {
	pub fn new(name: &'static str, max_count: usize) -> Self {
		Self {
			name,
			elapsed_secs: VecDeque::with_capacity(max_count),
			max_count,
			curr_start: SystemTime::now(),
		}
	}

	pub fn measure_start(&mut self) {
		self.curr_start = SystemTime::now();
	}

	pub fn measure_end(&mut self) -> f32 {
		let elapsed = self.curr_start.elapsed().unwrap().as_secs_f64();

		if self.elapsed_secs.len() == self.max_count {
			self.elapsed_secs.pop_front();
		}

		self.elapsed_secs.push_back(elapsed);

		elapsed as f32
	}

	pub fn average_period_millis(&self) -> f64 {
		let elapseds_sum = self.elapsed_secs.iter().sum::<f64>();
		let elapseds_count = self.elapsed_secs.len() as f64;
		elapseds_sum * 1000.0 / elapseds_count
	}

	pub fn average_fps(&self) -> f64 {
		let elapseds_sum = self.elapsed_secs.iter().sum::<f64>();
		let elapseds_count = self.elapsed_secs.len() as f64;
		elapseds_count / elapseds_sum
	}
}
