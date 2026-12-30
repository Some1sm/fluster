use std::{
	fmt,
	hash::{Hash, Hasher},
	num::NonZeroU32,
	ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Deref, DerefMut, Not},
};

use cursor_icon::CursorIcon;
use frienderer::parley::{
	Alignment, FontFamily, FontStyle, LineHeight, OverflowWrap, StyleProperty, TextWrapMode, WordBreak,
};
use frienderer::{Color, Renderer, TextBrush, TextureHandle};
use frienderer::{
	glam::{Vec2, Vec4, vec2, vec4},
	parley::FontWeight,
};
use rustc_hash::FxHasher;

use crate::{
	ReactionEvents, UiContext, anime::{AnimFlags, AnimSodProps}, prelude::Wf, theme::forgejo_dark
};

/// ID of a widget.
///
/// The root of all widgets has an ID of 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
// Uses NonZeroU32 to enable null pointer optimization with Option<...>. All accesses are offset by one.
#[repr(transparent)]
pub struct WidgetId(pub(crate) NonZeroU32);

/// Hash of a [`WidgetKey`]'s information (seed, module path and discriminator).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct WidgetKeyHash(pub(crate) u32);

impl WidgetKeyHash {
	/// Whether this is the default key hash (0).
	#[inline(always)]
	pub fn is_null(&self) -> bool {
		self.0 == 0
	}
}

/// A key that uniquely identifies a widget.
///
/// When you build a widget, it is mainly identified by where it was created in
/// the source code (module path + line + column, though technically could be
/// any static string), and optionally a seed (other widget key's hash) and a
/// discriminator. This is what a widget key contains, along with a hash of all
/// of them.
///
/// A widget key can also be used to identify UI state. It is also possible to
/// use it for persistent UI state even if it doesn't have a corresponding
/// widget. See [`UiContext::use_state_persist`].
///
/// # Example
///
/// ```
/// let my_widget_key = uing::WidgetKey::new(
///     uing::WidgetKeyHash::default(),
///     "path::to::some::module:123:45",
///     0,
/// );
/// ```
///
/// Note that you usually want to create a widget key using the [`wk`](crate::wk) macro.
#[derive(Debug, Clone, Copy, Default)]
#[repr(C, align(32))]
pub struct WidgetKey {
	hash: WidgetKeyHash,
	seed: WidgetKeyHash,
	src_path: &'static str,
	discriminator: u64,
}

impl fmt::Display for WidgetKey {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		// Doing surgery on the module path to be able to click on it directly
		let mut path = self.src_path.replace("uing::", "src/").replace("::", "/");
		let colon = path[..path.rfind(':').unwrap()].rfind(':').unwrap();
		path.insert_str(colon, ".rs");

		write!(
			f,
			"S[{}] {:?} ({}) H[{}]",
			self.seed.0, path, self.discriminator, self.hash.0
		)
	}
}

impl WidgetKey {
	/// Create a new widget key.
	///
	/// Note that you usually want to create a widget key using the [`wk`](crate::wk) macro.
	pub fn new(seed: WidgetKeyHash, src_path: &'static str, discriminator: u64) -> Self {
		let mut hasher = FxHasher::with_seed(seed.0 as usize);
		src_path.hash(&mut hasher);
		discriminator.hash(&mut hasher);
		let hash = WidgetKeyHash((hasher.finish() & u32::MAX as u64) as u32);

		Self {
			seed,
			hash,
			src_path,
			discriminator,
		}
	}

	/// Create a new widget key, using a hashable object to compute the discriminator.
	///
	/// Note that you usually want to create a widget key using the [`wk`](crate::wk) macro.
	#[inline(always)]
	pub fn with_hash(seed: WidgetKeyHash, src_path: &'static str, discriminator: impl Hash) -> Self {
		let mut hasher = FxHasher::default();
		discriminator.hash(&mut hasher);
		Self::new(seed, src_path, hasher.finish())
	}

	/// The seed of the widget key. Usually either the default hash (zero) or
	/// the key hash of a widget that is higher in the interface hierarchy.
	pub const fn seed(&self) -> WidgetKeyHash {
		self.seed
	}

	/// Source path of the widget key. Usually it contains the module path, line
	/// and column where it was instantiated (if it was created with [`wk`](crate::wk)),
	/// but it could be anything.
	pub const fn src_path(&self) -> &'static str {
		self.src_path
	}

	/// Discriminator of the widget key. Used notably to differentiate between
	/// widgets created inside a loop.
	pub const fn discriminator(&self) -> u64 {
		self.discriminator
	}

	/// Hash of the widget key.
	pub const fn hash(&self) -> WidgetKeyHash {
		self.hash
	}
}

impl Eq for WidgetKey {}

impl PartialEq for WidgetKey {
	fn eq(&self, other: &Self) -> bool {
		self.hash == other.hash
	}
}

impl Ord for WidgetKey {
	fn cmp(&self, other: &Self) -> std::cmp::Ordering {
		self.hash.cmp(&other.hash)
	}
}

impl PartialOrd for WidgetKey {
	fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
		Some(self.cmp(other))
	}
}

impl Hash for WidgetKey {
	fn hash<H: Hasher>(&self, state: &mut H) {
		self.hash.hash(state);
	}
}

/// Generate a widget key to identify a widget.
///
/// # Example
///
/// ```
/// use uing::{UiContext, WidgetKey, WidgetReaction, wk};
///
/// fn widget_keys(ui: &mut UiContext) {
///     let simple_widget = ui.build_widget(wk!()).build();
///
///     // Make sure components take a widget key as a parameter
///     let simple_component = my_component(ui, wk!());
///
///     for i in 0..10 {
///         // Use a discriminator when building widgets in a loop
///         let widget_in_a_loop = ui.build_widget(wk!(i)).build();
///         ui.add_child(simple_widget, widget_in_a_loop);
///
///         let component_in_a_loop = my_component(ui, wk!(i));
///         ui.add_child(simple_widget, component_in_a_loop);
///     }
/// }
///
/// // Since this component is going to be called multiple times, we need to
/// // take a widget key as parameter to distinguish all the instances.
/// fn my_component(ui: &mut UiContext, key: WidgetKey) -> WidgetReaction {
///     // Single container takes the key directly
///     let component_container = ui.build_widget(key).build();
///     {
///         // Child elements get a new key with the component key as a seed
///         let subelement = ui.build_widget(wk!([key])).build();
///         ui.add_child(component_container, subelement);
///
///         for i in 0..4 {
///             // Seed + discriminator
///             let subelement_in_a_loop = ui.build_widget(wk!([key], i)).build();
///             ui.add_child(component_container, subelement_in_a_loop);
///         }
///     }
///     component_container
/// }
/// ```
#[macro_export]
macro_rules! wk {
	() => {
		$crate::WidgetKey::new(
			$crate::WidgetKeyHash::default(),
			concat!(module_path!(), ':', line!(), ':', column!()),
			0,
		)
	};
	( [ $seed:expr ], [ $discr:expr ] ) => {
		$crate::WidgetKey::with_hash(
			$seed.hash(),
			concat!(module_path!(), ':', line!(), ':', column!()),
			($discr),
		)
	};
	( [ $seed:expr ], $discr:expr ) => {
		$crate::WidgetKey::new(
			$seed.hash(),
			concat!(module_path!(), ':', line!(), ':', column!()),
			($discr) as u64,
		)
	};
	( [ $seed:expr ] ) => {
		$crate::WidgetKey::new($seed.hash(), concat!(module_path!(), ':', line!(), ':', column!()), 0)
	};
	( $idx:expr ) => {
		$crate::WidgetKey::new(
			$crate::WidgetKeyHash::default(),
			concat!(module_path!(), ':', line!(), ':', column!()),
			($idx) as u64,
		)
	};
}

/// A widget rectangle, with a position and size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WidgetRect {
	/// Position (X, Y).
	pub pos: Vec2,
	/// Size (Width, Height).
	pub size: Vec2,
}

impl WidgetRect {
	/// Create a widget rectangle using X, Y, Width, Height.
	pub fn xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
		Self {
			pos: vec2(x, y),
			size: vec2(w, h),
		}
	}

	/// Move the edges to whole pixels of the screen.
	///
	/// The layout uses whole numbers, but with a scale factor like 1.25 those are between two pixels. Everything
	/// would get blurry edges.
	pub fn snap_to_pixels(self, scale_factor: f32) -> Self {
		if scale_factor.fract() == 0.0 {
			return self;
		}

		let start = (self.pos * scale_factor).round();
		let end = ((self.pos + self.size) * scale_factor).round();
		let size = self.size * scale_factor;

		// Lines have the same thickness everywhere, and never disappear.
		let snap_size = |size: f32, between_edges: f32| match size {
			..=0.0 => size,
			..4.0 => size.round().max(1.0),
			_ => between_edges,
		};
		let size = vec2(snap_size(size.x, end.x - start.x), snap_size(size.y, end.y - start.y));

		Self {
			pos: start / scale_factor,
			size: size / scale_factor,
		}
	}

	/// Whether this pixel is inside the widget rectangle.
	pub fn contains(&self, point: Vec2) -> bool {
		(self.pos.x <= point.x && point.x < self.pos.x + self.size.x) && (self.pos.y <= point.y && point.y < self.pos.y + self.size.y)
	}

	pub fn distance(&self, point: Vec2) -> f32 {
		(point - self.pos).abs().min((point - (self.pos + self.size)).abs()).length()
	}

	/// Whether the widget rectangles overlap.
	pub fn overlap(self, other: Self) -> Self {
		let a_beg = self.pos;
		let b_beg = other.pos;
		let a_end = self.pos + self.size;
		let b_end = other.pos + other.size;

		let c_beg = a_beg.max(b_beg);
		let c_end = a_end.min(b_end);

		Self {
			pos: c_beg,
			size: c_end - c_beg,
		}
	}

	/// pos.xy, size.xy
	pub fn to_vec4(self) -> Vec4 {
		vec4(self.pos.x, self.pos.y, self.size.x, self.size.y)
	}
}

/// An individual widget, node in the widget tree.
#[derive(Debug, Clone, Default)]
#[repr(C)]
pub struct Widget {
	// tree links
	// note: `next` and `prev` get reused as an intrusive free list when the widget is "freed".
	pub(crate) parent: Option<WidgetId>,
	pub(crate) prev: Option<WidgetId>,
	pub(crate) next: Option<WidgetId>,
	pub(crate) first_child: Option<WidgetId>,
	pub(crate) last_child: Option<WidgetId>,
	pub(crate) children_count: u32,

	// focus links
	pub(crate) focus_prev: Option<WidgetId>,
	pub(crate) focus_next: Option<WidgetId>,

	// selectable text links
	pub(crate) selectable_text_prev: Option<WidgetId>,
	pub(crate) selectable_text_next: Option<WidgetId>,

	// any userland properties
	/// Key of the widget.
	pub key: WidgetKey,
	/// Userland properties of the widget, reset every frame.
	pub props: WidgetProps,

	// persistent state
	/// Value of the scroll position at the start of a mouse drag.
	pub(crate) scroll_pos_start: Vec2,
	/// Target value of the scroll position (it is animated).
	pub(crate) scroll_pos_target: Vec2,
	/// Real value of the scroll position (animated).
	pub(crate) scroll_pos: Vec2,
	/// Velocity of the scroll position.
	pub(crate) scroll_vel: Vec2,
	/// Target of the scroll view (child of this widget). If the scroll position is 0, this widget is visible.
	pub(crate) scroll_target: Option<WidgetId>,
	pub(crate) was_scrolling_mouse: bool,
	pub(crate) is_scrolling_mouse: bool,
	/// If a widget hasn't been touched in the current frame,
	/// we "free" it (using a free list)
	pub(crate) last_frame_touched: u64,
	pub(crate) freed: bool,

	pub(crate) reaction: ReactionEvents,

	// Layout state calculated each frame
	pub(crate) rel_pos: Vec2,
	pub(crate) solved_rect: WidgetRect,
	pub(crate) solved_min_size: Vec2,
	// Only necessary for scrollables, and only used by the inspector
	pub(crate) inner_size: Vec2,
}

impl Widget {
	/// Whether this widget node is free (unoccupied).
	pub fn is_free(&self) -> bool {
		self.freed
	}

	/// Get the position and size of the widget that was solved last frame.
	pub fn solved_rect(&self) -> WidgetRect {
		self.solved_rect
	}

	/// Get the minimum size of the widget that was solved last frame.
	pub fn solved_min_size(&self) -> Vec2 {
		self.solved_min_size
	}

	/// Get the number of children of the widget.
	pub fn children_count(&self) -> u32 {
		self.children_count
	}

	/// Get this widget's reaction of last frame.
	pub fn reaction(&self) -> ReactionEvents {
		self.reaction
	}

	/// Whether this widget was hovered last frame.
	#[deprecated = "Use `widget.reaction.hovered()` instead."]
	pub fn hovered(&self) -> bool {
		self.reaction.hovered()
	}

	/// Whether this widget was pressed last frame.
	#[deprecated = "Use `widget.reaction.l_held()` instead."]
	pub fn pressed(&self) -> bool {
		self.reaction.l_held()
	}

	/// Whether this widget was start-pressed last frame.
	#[deprecated = "Use `widget.reaction.l_pressed()` instead."]
	pub fn start_pressed(&self) -> bool {
		self.reaction.l_pressed()
	}

	/// Whether this widget was clicked last frame.
	#[deprecated = "Use `widget.reaction.l_clicked()` instead."]
	pub fn clicked(&self) -> bool {
		self.reaction.l_clicked()
	}

	pub(crate) fn clamp_scroll_pos_target_default(&mut self) {
		let scroll_len = self.inner_size + self.props.padding.sum_hv() - self.solved_rect.size;
		let scroll_len = scroll_len.max(Vec2::ZERO);
		let scroll_start = Vec2::ZERO - self.props.origin.as_vec2() * scroll_len;
		let scroll_end = scroll_len + scroll_start;
		self.clamp_scroll_pos_target(scroll_start, scroll_end);
	}

	pub(crate) fn clamp_scroll_pos_target(&mut self, scroll_start: Vec2, scroll_end: Vec2) {
		if self.props.flags.has(Wf::SCROLLABLE_Y) {
			if self.scroll_pos.y < scroll_start.y {
				self.scroll_pos_target.y = scroll_start.y;
			} else if self.scroll_pos.y > scroll_end.y {
				self.scroll_pos_target.y = scroll_end.y;
			}
		}

		if self.props.flags.has(Wf::SCROLLABLE_X) {
			if self.scroll_pos.x < scroll_start.x {
				self.scroll_pos_target.x = scroll_start.x;
			} else if self.scroll_pos.x > scroll_end.x {
				self.scroll_pos_target.x = scroll_end.x;
			}
		}
	}
}

/// Widget builder, returned by [`UiContext::build_widget`] to customize a
/// widget's properties with a builder pattern.
pub struct WidgetBuilder<'a> {
	pub(crate) id: WidgetId,
	pub(crate) widget: &'a mut Widget,
}

impl<'a> WidgetBuilder<'a> {
	pub const fn widget(&self) -> &Widget {
		self.widget
	}

	pub const fn id(&self) -> WidgetId {
		self.id
	}

	/// Get the properties of the widget being built.
	pub const fn props(&self) -> &WidgetProps {
		&self.widget.props
	}

	/// Get the properties of the widget being built.
	pub const fn props_mut(&mut self) -> &mut WidgetProps {
		&mut self.widget.props
	}

	/// Whether the widget being built was hovered last frame.
	#[deprecated = "Use `builder.reaction().hovered()` instead."]
	pub const fn hovered(&self) -> bool {
		self.widget.reaction.hovered()
	}

	/// Whether the widget being built was pressed last frame.
	#[deprecated = "Use `builder.reaction().l_held()` instead."]
	pub const fn pressed(&self) -> bool {
		self.widget.reaction.l_held()
	}

	/// Whether the widget being built was start-pressed last frame.
	#[deprecated = "Use `builder.reaction().l_pressed()` instead."]
	pub const fn start_pressed(&self) -> bool {
		self.widget.reaction.l_pressed()
	}

	/// Whether the widget being built was clicked last frame.
	#[deprecated = "Use `builder.reaction().l_clicked()` instead."]
	pub const fn clicked(&self) -> bool {
		self.widget.reaction.l_clicked()
	}

	/// Reaction events of this widget.
	pub const fn reaction(&self) -> ReactionEvents {
		self.widget.reaction
	}

	/// Build the widget. In practice it basically just drops the exclusive
	/// reference to the widget.
	pub const fn build(self) -> WidgetReaction {
		WidgetReaction {
			id: self.id,
			reaction: self.widget.reaction,
		}
	}
}

impl<'a> Deref for WidgetBuilder<'a> {
	type Target = WidgetProps;

	fn deref(&self) -> &Self::Target {
		&self.widget.props
	}
}

impl<'a> DerefMut for WidgetBuilder<'a> {
	fn deref_mut(&mut self) -> &mut Self::Target {
		&mut self.widget.props
	}
}

/// A widget's ID along with information about whether it was hovered, pressed,
/// start-pressed or clicked, returned after building a widget (using
/// [`WidgetBuilder::build`]).
#[derive(Debug, Clone, Copy)]
pub struct WidgetReaction {
	pub(crate) id: WidgetId,
	pub(crate) reaction: ReactionEvents,
}

impl From<WidgetReaction> for WidgetId {
	fn from(value: WidgetReaction) -> Self {
		value.id
	}
}

impl Deref for WidgetReaction {
    type Target = ReactionEvents;

    fn deref(&self) -> &Self::Target {
        &self.reaction
    }
}

impl WidgetReaction {
	/// The ID of the widget.
	#[inline]
	pub const fn id(&self) -> WidgetId {
		self.id
	}
}

/// A relative position with coordinages from 0 to 1.
///
/// It is inspired from [osu!framework's layout system](https://github.com/ppy/osu-framework/wiki/Coordinate-and-Layout-System).
/// osu!framework uses an *anchor* (origin's position relative to the parent container)
/// and an *origin* (relative offset from the container's top-left corner).
///
/// ![Illustration of anchors](https://puu.sh/F6BMJ/23b52dcfcf.jpg)
/// > *Illustration from the osu!framework wiki.*
#[derive(Debug, Clone, Copy, Default)]
#[repr(C)]
pub struct Anchor {
	pub x: f32,
	pub y: f32,
}

#[rustfmt::skip]
impl Anchor {
	pub const TOP_LEFT:      Self = Self { x: 0.0, y: 0.0 };
	pub const TOP_CENTER:    Self = Self { x: 0.5, y: 0.0 };
	pub const TOP_RIGHT:     Self = Self { x: 1.0, y: 0.0 };
	pub const CENTER_LEFT:   Self = Self { x: 0.0, y: 0.5 };
	pub const CENTER:        Self = Self { x: 0.5, y: 0.5 };
	pub const CENTER_RIGHT:  Self = Self { x: 1.0, y: 0.5 };
	pub const BOTTOM_LEFT:   Self = Self { x: 0.0, y: 1.0 };
	pub const BOTTOM_CENTER: Self = Self { x: 0.5, y: 1.0 };
	pub const BOTTOM_RIGHT:  Self = Self { x: 1.0, y: 1.0 };

	pub const fn as_vec2(self) -> Vec2 {
		vec2(self.x, self.y)
	}
}

/// Declarative widget size on one axis.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
#[repr(C)]
pub enum WidgetDim {
	/// Fixed size in pixels.
	Fixed(f32),
	/// Hug the children's size, taking into account the widget's layout type
	/// and padding.
	Hug { round: bool },
	/// Fill the parent's inner size (final size without the padding).
	Fill { respect_hug: bool, fraction: f32 },
}

impl Default for WidgetDim {
	fn default() -> Self {
		Self::Fixed(0.0)
	}
}

impl WidgetDim {
	/// Hug the children's size, taking into account the widget's layout type
	/// and padding, without rounding the final size.
	pub const fn hug() -> Self {
		Self::Hug { round: false }
	}

	/// Hug the children's size, taking into account the widget's layout type
	/// and padding, rounding the final size up.
	pub const fn hug_round() -> Self {
		Self::Hug { round: true }
	}

	/// Fill the parent's size, without any restriction on how much it can shrink.
	pub const fn fill() -> Self {
		Self::Fill {
			respect_hug: false,
			fraction: 1.0,
		}
	}

	/// Fill the parent's size, without any restriction on how much it can shrink, and specify a fraction
	/// for how much space it should take compared to other fill elements. By default the fraction is 1.
	pub const fn fill_frac(fraction: f32) -> Self {
		Self::Fill {
			respect_hug: false,
			fraction,
		}
	}

	/// Fill the parent's size, while respecting the element's minimum size determined with hug.
	pub const fn fill_respect_hug() -> Self {
		Self::Fill {
			respect_hug: true,
			fraction: 1.0,
		}
	}

	/// Fill the parent's size, while respecting the element's minimum size determined with hug, and specify a
	/// fraction for how much space it should take compared to other fill elements. By default the fraction is 1.
	pub const fn fill_respect_hug_frac(fraction: f32) -> Self {
		Self::Fill {
			respect_hug: true,
			fraction,
		}
	}
}

/// Declarative size of a widget, specified when building it.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
#[repr(C, align(8))]
pub struct WidgetSize {
	/// Declarative width of the widget.
	pub w: WidgetDim,
	/// Declarative height of the widget.
	pub h: WidgetDim,
}

impl WidgetSize {
	/// Create a new widget size.
	pub const fn new(w: WidgetDim, h: WidgetDim) -> Self {
		Self { w, h }
	}

	/// Returns a widget size that is fixed on the direction corresponding to
	/// the `direction` parameter, with the `other` dimension for the other
	/// coordinate.
	///
	/// # Example
	///
	/// ```
	/// use uing::{FlexDirection, WidgetDim, WidgetSize};
	/// use uing::prelude::*;
	///
	/// let size_a = WidgetSize::fixed_from_direction(5.0, HUG, FlexDirection::Horizontal);
	/// let size_b = WidgetSize::fixed_from_direction(28.0, FILL, FlexDirection::Vertical);
	///
	/// assert_eq!(size_a.w, fixed(5.0));
	/// assert_eq!(size_a.h, HUG);
	/// assert_eq!(size_b.w, FILL);
	/// assert_eq!(size_b.h, fixed(28.0));
	/// ```
	pub const fn fixed_from_direction(v: f32, other: WidgetDim, direction: FlexDirection) -> Self {
		match direction {
			FlexDirection::Horizontal => WidgetSize::new(WidgetDim::Fixed(v), other),
			FlexDirection::Vertical => WidgetSize::new(other, WidgetDim::Fixed(v)),
		}
	}

	/// Returns a widget size that is [`FILL`](crate::prelude::FILL) on both dimensions.
	pub const fn fill() -> Self {
		Self {
			w: WidgetDim::fill(),
			h: WidgetDim::fill(),
		}
	}

	/// Returns a widget size that is [`FILL_RESPECT_HUG`](crate::prelude::FILL_RESPECT_HUG) on both dimensions.
	pub const fn fill_respect_hug() -> Self {
		Self {
			w: WidgetDim::fill_respect_hug(),
			h: WidgetDim::fill_respect_hug(),
		}
	}

	/// Returns a widget size that is fixed to specified pixels on both dimensions.
	pub const fn fixed(w: f32, h: f32) -> Self {
		Self {
			w: WidgetDim::Fixed(w),
			h: WidgetDim::Fixed(h),
		}
	}

	/// Returns a widget size that is [`HUG`](crate::prelude::HUG) on both dimensions.
	pub const fn hug() -> Self {
		Self {
			w: WidgetDim::hug(),
			h: WidgetDim::hug(),
		}
	}

	/// Returns a widget size that is [`HUG_ROUND`](crate::prelude::HUG_ROUND) on both dimensions.
	pub const fn hug_round() -> Self {
		Self {
			w: WidgetDim::hug_round(),
			h: WidgetDim::hug_round(),
		}
	}
}

/// Padding property of a widget.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
#[repr(C)]
pub struct WidgetPadding {
	/// Top-side padding.
	pub t: f32,
	/// Right-side padding.
	pub r: f32,
	/// Bottom-side padding.
	pub b: f32,
	/// Left-side padding.
	pub l: f32,
}

impl WidgetPadding {
	/// Create a widget padding with top, right, bottom, left parameters.
	#[inline]
	pub const fn trbl(t: f32, r: f32, b: f32, l: f32) -> Self {
		Self { t, r, b, l }
	}

	/// Create a widget padding with the same value on all sides.
	#[inline]
	pub const fn all(x: f32) -> Self {
		Self { t: x, r: x, b: x, l: x }
	}

	/// Create a widget padding with a separate value for horizontal (left,
	/// right) and vertical (top, bottom) sides.
	#[inline]
	pub const fn hv(h: f32, v: f32) -> Self {
		Self { t: v, r: h, b: v, l: h }
	}

	/// Return the sum of padding sides on each axis
	/// (X = left + right, Y = top + bottom).
	#[inline]
	pub const fn sum_hv(&self) -> Vec2 {
		vec2(self.l + self.r, self.t + self.b)
	}

	/// Return the padding as a vec4 (top, right, bottom, left).
	#[inline]
	pub const fn as_vec4(&self) -> Vec4 {
		vec4(self.t, self.r, self.b, self.l)
	}

	/// Create a widget padding from a vec4 (top, right, bottom, left).
	#[inline]
	pub fn from_vec4(v: Vec4) -> Self {
		Self::trbl(v.x, v.y, v.z, v.w)
	}
}

/// Widget feature flags, like various drawing or interaction capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(transparent)]
pub struct WidgetFlags(pub(crate) u32);

#[rustfmt::skip]
impl WidgetFlags {
	/// No features.
	pub const NONE:                             Self = Self(0);
	/// Neither the widget nor its children can be interacted with.
	pub const DISABLED:                         Self = Self(1 << 0);
	/// The widget can be focused on (by using Tab and Shift+Tab).
	pub const FOCUSABLE:                        Self = Self(1 << 1);
	/// The widget can be hovered with the mouse.
	pub const HOVERABLE:                        Self = Self(1 << 2);
	/// The widget can be pressed and clicked on with the mouse.
	pub const CLICKABLE:                        Self = Self(1 << 3);
	/// The widget clips its content when rendering.
	pub const CLIP_CONTENT:                     Self = Self(1 << 4);
	/// The widget captures hover: it is still considered hovered even if a child is hovered.
	/// This is typically relevant for scroll views.
	pub const CAPTURE_HOVER:                    Self = Self(1 << 5);
	/// The widget can be scrolled on the X axis.
	pub const SCROLLABLE_X:                     Self = Self(1 << 6);
	/// The widget can be scrolled on the Y axis.
	pub const SCROLLABLE_Y:                     Self = Self(1 << 7);
	/// The widget draws some text. This requires specifying text properties in the [`WidgetProps`].
	pub const DRAW_TEXT:                        Self = Self(1 << 8);
	/// The widget draws a solid border.
	pub const DRAW_BORDER:                      Self = Self(1 << 9);
	/// The widget draws a solid background color.
	pub const DRAW_BACKGROUND:                  Self = Self(1 << 10);
	/// The widget draws an image.
	pub const DRAW_IMAGE:                       Self = Self(1 << 11);
	/// The image drawn by the widget fills the widget's space.
	/// This only makes sense in combination with the [`DRAW_IMAGE`](Self::DRAW_IMAGE)
	/// and [`IMAGE_KEEP_RATIO`](Self::IMAGE_KEEP_RATIO) flags.
	pub const IMAGE_FILL:                       Self = Self(1 << 12);
	/// The image drawn by the widget preserves its ratio.
	/// If the [`IMAGE_FILL`](Self::IMAGE_FILL) flag is specified, it *fills*
	/// the space of the widget, otherwise it *fits* it.
	pub const IMAGE_KEEP_RATIO:                 Self = Self(1 << 13);
	/// The widget draws a box shadow.
	pub const DRAW_BOX_SHADOW:                  Self = Self(1 << 14);
	/// The widget takes text input.
	pub const TEXT_INPUT:                       Self = Self(1 << 15);
	/// The widget takes sensitive text input.
	/// The [`TEXT_INPUT`](Self::TEXT_INPUT) flag has to be specified for this to be handled.
	pub const PASSWD_INPUT:                     Self = Self(1 << 16);
	/// Whether the widget disables style overrides for itself (they are enabled by default).
	pub const DISABLE_STYLE_OVERRIDES_SELF:     Self = Self(1 << 17);
	/// Whether the widget disables style overrides for its children (they are enabled by default).
	pub const DISABLE_STYLE_OVERRIDES_CHILDREN: Self = Self(1 << 18);
	/// When activated, the widget is unaffected by the UI context's act-on-press setting, and clicks will trigger on mouse click releases instead of presses no matter what.
	pub const BYPASS_ACT_ON_PRESS:              Self = Self(1 << 19);
	/// The widget can be scrolled by dragging the mouse.
	/// This has no effect if the widget itself is not scrollable on at least one axis.
	/// See [`SCROLLABLE_X`](Self::SCROLLABLE_X) and [`SCROLLABLE_Y`](Self::SCROLLABLE_Y).
	pub const DRAG_SCROLLABLE:                  Self = Self(1 << 20);
	/// The widget can be selected (if it is a plain text element).
	pub const SELECTABLE:                       Self = Self(1 << 21);

	// This flag is not strictly necessary to integrate the quadlas debugging visualization.
	// I could've exposed the data structures of the quadlas, or recreated the visualization with widgets.
	// I decided to do it with a flag instead because it was easier, and that I already had the visualization implemented in the renderer.
	pub(crate) const DRAW_ATLAS_DEBUG:          Self = Self(1 << 31);

	// Bit mask for all public flags. 1 if public, 0 if private.
	const MASK_PUBLIC: u32 = 0b00000000_00000111_11111111_11111111;
}

impl WidgetFlags {
	/// Whether this contains all the provided flags.
	#[inline(always)]
	pub fn has(&self, flags: Self) -> bool {
		self.0 & flags.0 == flags.0
	}

	/// Whether this contains one of the provided flags.
	#[inline(always)]
	pub fn has_one_of(&self, flags: Self) -> bool {
		self.0 & flags.0 > 0
	}

	/// Create a [`WidgetFlags`] from a raw [`u32`].
	/// This is useful if you need to use FFI.
	#[inline(always)]
	pub fn from_raw(v: u32) -> Self {
		Self(v & Self::MASK_PUBLIC)
	}

	/// Get the flags as a raw [`u32`].
	/// This is useful if you need to use FFI.
	#[inline(always)]
	pub fn into_raw(self) -> u32 {
		self.0
	}
}

impl Not for WidgetFlags {
	type Output = Self;

	fn not(self) -> Self::Output {
		Self(!self.0)
	}
}

impl BitAnd for WidgetFlags {
	type Output = Self;

	fn bitand(self, rhs: Self) -> Self::Output {
		Self(self.0 & rhs.0)
	}
}

impl BitAnd<bool> for WidgetFlags {
	type Output = Self;

	fn bitand(self, rhs: bool) -> Self::Output {
		if rhs { self } else { Self::NONE }
	}
}

impl BitAndAssign for WidgetFlags {
	fn bitand_assign(&mut self, rhs: Self) {
		self.0 &= rhs.0;
	}
}

impl BitOr for WidgetFlags {
	type Output = Self;

	fn bitor(self, rhs: Self) -> Self::Output {
		Self(self.0 | rhs.0)
	}
}

impl BitOrAssign for WidgetFlags {
	fn bitor_assign(&mut self, rhs: Self) {
		self.0 |= rhs.0;
	}
}

/// Direction of the flex layout. See [`WidgetLayout::Flex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum FlexDirection {
	/// Horizontal ― The next widget goes to the right of the previous one.
	#[default]
	Horizontal,
	/// Vertical ― The next widget goes below the previous one.
	Vertical,
}

/// Layout of a widget, dictating how to position and size its children.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum WidgetLayout {
	/// Every child is overlayed on top of one another inside the widget.
	#[default]
	Stacked,
	/// A subset of [CSS flexbox](https://developer.mozilla.org/en-US/docs/Learn_web_development/Core/CSS_layout/Flexbox).
	/// Children are organized in a list-like fashion with a gap in-between.
	Flex {
		direction: FlexDirection,
		gap: f32,
		wrap: bool,
	},
	/// Children are organized in a table-like fashion, with a fixed stride
	/// (number of rows or columns depending on the direction), with gaps
	/// in-between.
	Table {
		direction: FlexDirection,
		stride: u32,
		gap: Vec2,
	},
}

impl WidgetLayout {
	/// Construct a [`WidgetLayout::Flex`].
	#[inline]
	pub const fn flex(direction: FlexDirection, gap: f32, wrap: bool) -> Self {
		Self::Flex { direction, gap, wrap }
	}

	/// Construct a [`WidgetLayout::Table`].
	#[inline]
	pub const fn table(direction: FlexDirection, stride: u32, gap: Vec2) -> Self {
		Self::Table { direction, stride, gap }
	}
}

/// Key to identify a widget's cached text layout inside of the UI context.
/// See [`UiContext::insert_text_layout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(transparent)]
pub struct WidgetTextKey(pub(crate) u64);

/// Properties of an image that the widget draws.
#[derive(Debug, Clone, Copy)]
pub struct ImageProps {
	/// Texture handle of the corresponding image.
	pub handle: TextureHandle,
	/// UV position of the image slice (usually `(0, 0)`).
	pub uv_pos: Vec2,
	/// UV size of the image slice (usually `(1, 1)`).
	pub uv_size: Vec2,
}

impl ImageProps {
	/// Create an [`ImageProps`] with full UV coordinates using this handle.
	pub const fn new(handle: TextureHandle) -> Self {
		Self {
			handle,
			uv_pos: Vec2::ZERO,
			uv_size: Vec2::ONE,
		}
	}
}

/// Text property of a widget.
///
/// You would usually not specify it youself; instead you should use
/// [`UiContext::text`] to build a text widget or [`UiContext::text_input`] to
/// build a text input widget.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WidgetTextProp {
	/// No text.
	#[default]
	None,
	/// Text coming from an inserted text layout.
	Text(WidgetTextKey),
	/// Text coming from a text input.
	Input(WidgetKeyHash),
}

impl WidgetTextProp {
	/// Whether there is no text.
	#[inline(always)]
	pub const fn is_none(&self) -> bool {
		matches!(self, Self::None)
	}

	/// Whether there is text.
	#[inline(always)]
	pub const fn is_some(&self) -> bool {
		!self.is_none()
	}
}

/// Custom rendering function for a widget.
pub type CustomRenderFn = fn(&UiContext, &mut Renderer, &Widget);

/// Userland widget properties.
#[derive(Debug, Clone, Default)]
pub struct WidgetProps {
	/// Tag of a widget. It acts like a HTML tag, and shows up first in the inspector.
	pub tag: &'static str,
	/// Classes of a widget. Similar to HTML classes.
	///
	/// It simplifies the process for runtime style overrides.
	///
	/// Please don't use it to build some kind of tailwind on top of it, that would be stupid and slow for no reason.
	/// My framework has something that completely does the job: utility functions in the prelude. If you need more
	/// utility functions, just create an extension trait for [`WidgetBuilder`].
	pub classes: &'static [&'static str],
	/// Z-index of the widget, to signify on which drawing layer the widget is.
	pub z_index: i32,

	/// The reaction firewall designates reaction flags that shouldn't be propagated to their parent.
	/// - A flag at 0 means it gets propagated.
	/// - A flag at 1 means it does not get propagated.
	pub reaction_firewall: ReactionEvents,

	/// Feature flags.
	pub flags: WidgetFlags,
	/// Background color.
	pub color: Color,
	/// Text properties.
	pub text: WidgetTextProp,
	/// Rotation angle of the widget. Depends on its [`origin`](Self::origin).
	pub rotation: f32,
	/// Border color.
	pub border_color: Color,
	/// Border width in pixels.
	pub border_width: Vec4,
	/// Border corner radius in pixels (top-right, bottom-right, bottom-left, top-left).
	pub border_radius: Vec4,
	/// Box shadow color.
	pub box_shadow_color: Color,
	/// Box shadow corner radius in pixels.
	pub box_shadow_radius: f32,
	/// Box shadow offset in pixels.
	pub box_shadow_offset: Vec2,
	/// Image properties.
	pub image: Option<ImageProps>,
	/// Custom rendering function.
	pub custom_render: Option<CustomRenderFn>,

	/// Cursor icon for when the widget is hovered.
	pub cursor_icon_on_hover: CursorIcon,
	/// Cursor icon for when the widget is pressed.
	pub cursor_icon_on_press: CursorIcon,

	// animations
	/// Which properties are getting animated.
	pub anim_flags: AnimFlags,
	/// Second-Order-Dynamics animation parameters for position properties.
	pub anim_pos_curve: Option<AnimSodProps>,
	/// Second-Order-Dynamics animation parameters for color properties.
	pub anim_col_curve: Option<AnimSodProps>,

	/// Integer used to determine whether a widget is part of the actual widget tree, an inspector, or something above that (like an inspector inspector).
	pub(crate) debug_layer: u32,

	// declarative layout data
	/// The origin's position relative to the parent widget.
	pub anchor: Anchor,
	/// The relative offset from the widget's top-left corner.
	pub origin: Anchor,
	/// Relative pixel position offset.
	pub pos: Vec2,
	/// Relative pixel drawing offset (does not affect the widget's actual position).
	pub draw_offset: Vec2,
	/// Size of the widget.
	pub size: WidgetSize,
	/// Widget padding in pixels (top, right, bottom, left).
	pub padding: WidgetPadding,
	/// Layout algorithm for the widget's children.
	pub layout: WidgetLayout,
}

impl WidgetProps {
	/// Create a new [`WidgetProps`].
	#[inline(always)]
	pub fn new() -> Self {
		Self::default()
	}

	/// Reset all the properties to default (zero).
	pub fn reset(&mut self) {
		*self = Self::default();
	}
}

/// A part of a text that looks different from the rest of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TextSpan {
	/// The bytes of the text that this is about.
	pub range: std::ops::Range<usize>,
	pub bold: bool,
	pub italic: bool,
	pub underline: bool,
	pub strikethrough: bool,
	pub monospace: bool,
	/// Another color than the rest.
	pub color: Option<Color>,
}

/// Text properties.
#[derive(Debug, Clone)]
pub struct TextProps<'a> {
	/// Font family list in CSS format. See [`parley::FontStack`].
	pub font_stack: &'a str,
	/// Font size in pixels.
	pub font_size: f32,
	/// Font weight.
	pub font_weight: FontWeight,
	/// Line height, specified as a multiple of the font size.
	pub line_height: f32,
	/// Extra spacing between letters.
	pub letter_spacing: f32,
	/// Text color.
	pub color: Color,
	/// Text alignment.
	pub align: Alignment,
	/// Whether the text is multiline.
	pub multiline: bool,
	/// Whether the text is italic.
	pub italic: bool,
	/// Whether the text is underlined.
	pub underline: bool,
	/// Whether the text is strikethroughed.
	pub strikethrough: bool,
	/// The parts that look different.
	pub spans: &'a [TextSpan],
}

impl<'a> Default for TextProps<'a> {
	fn default() -> Self {
		Self::new()
	}
}

impl<'a> TextProps<'a> {
	pub const fn new() -> Self {
		Self {
			font_stack: "system-ui",
			font_size: 16.0,
			font_weight: FontWeight::NORMAL,
			line_height: 1.3,
			letter_spacing: 0.0,
			color: forgejo_dark::TEXT_FG,
			align: Alignment::Left,
			multiline: false,
			italic: false,
			underline: false,
			strikethrough: false,
			spans: &[],
		}
	}

	pub fn into_style_properties(&self) -> [StyleProperty<'static, TextBrush>; 11] {
		[
			StyleProperty::FontFamily(FontFamily::Source(self.font_stack.to_owned().into())),
			StyleProperty::FontSize(self.font_size),
			StyleProperty::FontWeight(self.font_weight),
			StyleProperty::LineHeight(LineHeight::FontSizeRelative(self.line_height)),
			StyleProperty::LetterSpacing(self.letter_spacing),
			StyleProperty::FontStyle(if self.italic {
				FontStyle::Italic
			} else {
				FontStyle::Normal
			}),
			StyleProperty::Underline(self.underline),
			StyleProperty::Strikethrough(self.strikethrough),
			StyleProperty::TextWrapMode(if self.multiline {
				TextWrapMode::Wrap
			} else {
				TextWrapMode::NoWrap
			}),
			StyleProperty::OverflowWrap(OverflowWrap::BreakWord),
			StyleProperty::WordBreak(WordBreak::Normal),
		]
	}

	/// Create default text properties using Roboto with fallback to sans-serif.
	#[inline(always)]
	pub const fn default_sans(font_size: f32) -> Self {
		TextProps {
			font_stack: "Roboto, sans-serif",
			font_size,
			..Self::new()
		}
	}

	/// Create default text properties using JetBrains Mono with fallback to monospace.
	#[inline(always)]
	pub const fn default_mono(font_size: f32) -> Self {
		TextProps {
			font_stack: "'JetBrainsMono Nerd Font', 'JetBrains Mono', monospace",
			font_size,
			..Self::new()
		}
	}

	#[inline(always)]
	pub(crate) const fn default_icon_internal(font_size: f32) -> Self {
		TextProps {
			font_stack: "uing-icons",
			font_size,
			..Self::new()
		}
	}

	/// Change the font stack of the text properties.
	#[inline(always)]
	pub const fn font_stack(self, font_stack: &'a str) -> Self {
		Self { font_stack, ..self }
	}

	/// Change the font size of the text properties.
	#[inline(always)]
	pub const fn font_size(self, font_size: f32) -> Self {
		Self { font_size, ..self }
	}

	/// Change the font weight of the text properties.
	#[inline(always)]
	pub const fn font_weight(self, font_weight: FontWeight) -> Self {
		Self { font_weight, ..self }
	}

	/// Change the line height of the text properties.
	#[inline(always)]
	pub const fn line_height(self, line_height: f32) -> Self {
		Self { line_height, ..self }
	}

	/// Change the letter spacing of the text properties.
	#[inline(always)]
	pub const fn letter_spacing(self, letter_spacing: f32) -> Self {
		Self { letter_spacing, ..self }
	}

	/// Change the color of the text properties.
	#[inline(always)]
	pub const fn color(self, color: u32) -> Self {
		Self { color, ..self }
	}

	/// Change the text alignment of the text properties.
	#[inline(always)]
	pub const fn align(self, align: Alignment) -> Self {
		Self { align, ..self }
	}

	/// Change whether the text is multiline in the text properties.
	#[inline(always)]
	pub const fn multiline(self) -> Self {
		Self {
			multiline: true,
			..self
		}
	}

	/// Change whether the text is italic in the text properties.
	#[inline(always)]
	pub const fn italic(self) -> Self {
		Self { italic: true, ..self }
	}

	/// Change whether the text is underlined in the text properties.
	#[inline(always)]
	pub const fn underline(self) -> Self {
		Self {
			underline: true,
			..self
		}
	}

	/// Change whether the text is strikethroughed in the text properties.
	#[inline(always)]
	pub const fn strikethrough(self) -> Self {
		Self {
			strikethrough: true,
			..self
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn edges_on_pixels() {
		let rect = |x, y, w, h| WidgetRect::xywh(x, y, w, h).snap_to_pixels(1.25);
		let pixels = |rect: WidgetRect| ((rect.pos * 1.25).to_array(), (rect.size * 1.25).to_array());

		// Neighbours still touch each other.
		assert_eq!(pixels(rect(1.0, 0.0, 10.0, 10.0)), ([1.0, 0.0], [13.0, 13.0]));
		assert_eq!(pixels(rect(11.0, 0.0, 10.0, 10.0)), ([14.0, 0.0], [12.0, 13.0]));

		// Lines are equally thick everywhere.
		for y in 0..20 {
			assert_eq!(pixels(rect(0.0, y as f32, 100.0, 1.0)).1, [125.0, 1.0]);
		}
		assert_eq!(rect(3.0, 3.0, 0.0, 0.0).size, Vec2::ZERO);
	}

	#[test]
	fn nothing_changes_without_fractions() {
		let rect = WidgetRect::xywh(1.5, 2.25, 3.0, 4.5);
		assert_eq!(rect.snap_to_pixels(1.0), rect);
		assert_eq!(rect.snap_to_pixels(2.0), rect);
	}
}
