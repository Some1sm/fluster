//! Animation of widgets through second-order dynamics.
//!
//! Inspired from the video [Giving Personality to Procedural Animations using Math](https://youtu.be/KPoeNZZ6H4s).

use std::{
	f32::consts::{PI, TAU},
	ops::{Add, BitAnd, BitAndAssign, BitOr, BitOrAssign, Div, Mul, Not, Sub},
};

use frienderer::Color;
use frienderer::glam::{U8Vec4, Vec2, Vec4};

/// Small value representing a change in pixel unit below which we don't request the next frame.
pub const PX_EPSILON: f32 = 0.0001;

/// Dynamics constants to control the animation's physical response shape.
#[derive(Default, Debug, Clone, Copy)]
pub struct AnimSodProps {
	k1: f32,      // dynamics constants
	k2: f32,      // dynamics constants
	k3: f32,      // dynamics constants
	dt_crit: f32, // critical stable time step
}

impl AnimSodProps {
	/// Calculate dynamics constants using a specified frequency, damp and resonance.
	///
	/// They correspond to the variables ***f***, ***ζ*** and ***r*** respectively in
	/// [the formula described in the video at 4:09](https://youtu.be/KPoeNZZ6H4s?t=249).
	pub fn new(freq: f32, damp: f32, resonance: f32) -> Self {
		let k1 = damp / (PI * freq);
		let k2 = 1.0 / (TAU * freq).powi(2);
		let k3 = resonance * damp / (TAU * freq);

		// multiply by 0.8 to be safe
		let dt_crit = 0.8 * ((4.0 * k2 + k1 * k1).sqrt() - k1);

		Self { k1, k2, k3, dt_crit }
	}
}

/// Physics state of an animated value (previous input, output, output velocity).
#[derive(Default, Debug, Clone, Copy)]
pub struct SecondOrderDynamics<T> {
	pub(crate) prev_x: T, // previous input
	pub(crate) y: T,      // final output
	pub(crate) vy: T,     // final output's velocity
}

impl<T> SecondOrderDynamics<T>
where
	T: Default + Copy + Add<T, Output = T> + Sub<T, Output = T> + Mul<f32, Output = T> + Div<f32, Output = T>,
{
	/// Create a new physics state for this value.
	pub fn new(x0: T) -> Self {
		Self {
			prev_x: x0,
			y: x0,
			vy: T::default(),
		}
	}

	/// Update the physical response.
	///
	/// Returns a tuple containing the output value and the output acceleration respectively.
	/// The acceleration is useful to check for idle optimizations. If it is
	/// close to zero, then it won't move much next time, so we can stop
	/// requesting new frames.
	pub fn update(&mut self, dt: f32, x: T, props: &AnimSodProps) -> (T, T) {
		let dx = (x - self.prev_x) / dt; // estimate velocity
		self.prev_x = x;

		let mut fy = T::default();

		let iterations = (dt / props.dt_crit).ceil() as i32;
		let dt = dt / iterations as f32;
		for _ in 0..iterations {
			// integrate position by velocity
			self.y = self.y + self.vy * dt;

			// integrate velocity by acceleration
			fy = (x + dx * props.k3 - self.y - self.vy * props.k1) / props.k2;
			self.vy = self.vy + fy * dt;
		}

		(self.y, fy)
	}

	/// Reset the physics state.
	pub fn reset_state(&mut self, v: T) {
		self.prev_x = v;
		self.y = v;
		self.vy = T::default();
	}
}

/// Flags for which properties of the widget get animated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(transparent)]
pub struct AnimFlags(pub(crate) u32);

#[rustfmt::skip]
impl AnimFlags {
	/// No properties to animate.
	pub const NONE:              Self = Self(0);
	/// Animate the widget's background color.
	pub const COLOR:             Self = Self(1 << 0);
	/// Animate the widget's border color.
	pub const BORDER_COLOR:      Self = Self(1 << 1);
	/// Animate the widget's border width.
	pub const BORDER_WIDTH:      Self = Self(1 << 2);
	/// Animate the widget's border radius.
	pub const BORDER_RADIUS:     Self = Self(1 << 3);
	/// Animate the widget's box shadow color.
	pub const BOX_SHADOW_COLOR:  Self = Self(1 << 4);
	/// Animate the widget's box shadow radius.
	pub const BOX_SHADOW_RADIUS: Self = Self(1 << 5);
	/// Animate the widget's box shadow offset.
	pub const BOX_SHADOW_OFFSET: Self = Self(1 << 6);
	/// Animate the widget's draw offset.
	pub const DRAW_OFFSET:       Self = Self(1 << 7);
	/// Animate the widget's padding.
	pub const PADDING:           Self = Self(1 << 8);
	/// Animate the widget's scroll position.
	pub const SCROLL_POS:        Self = Self(1 << 9);
	/// Animate the widget's relative position.
	pub const SOLVED_REL_POS:    Self = Self(1 << 10);
	/// Animate the widget's solved size.
	pub const SOLVED_SIZE:       Self = Self(1 << 11);
	/// Animate the widget's rotation.
	pub const ROTATION:          Self = Self(1 << 12);

	// combinations
	/// Animate all color properties (background color, border color, box shadow color).
	///
	/// They are all affected by the color animation curve of a widget.
	/// See [`WidgetProps::anim_col_curve`](crate::WidgetProps::anim_col_curve).
	pub const COLORS:      Self = Self(Self::COLOR.0 | Self::BORDER_COLOR.0 | Self::BOX_SHADOW_COLOR.0);
	/// Animate all border properties (border color, border width, border radius).
	pub const BORDER:      Self = Self(Self::BORDER_COLOR.0 | Self::BORDER_WIDTH.0 | Self::BORDER_RADIUS.0);
	/// Animate all box shadow properties (box shadow color, box shadow radius, box shadow offset).
	pub const BOX_SHADOW:  Self = Self(Self::BOX_SHADOW_COLOR.0 | Self::BOX_SHADOW_RADIUS.0 | Self::BOX_SHADOW_OFFSET.0);
	/// Animate both relative position and solved size.
	pub const SOLVED_RECT: Self = Self(Self::SOLVED_REL_POS.0 | Self::SOLVED_SIZE.0);

	/// Properties that are affected by the widget's position animation curve,
	/// but would rarely be animated (i.e. everything other than the solved rect).
	pub const POS_RARE:    Self = Self(Self::BORDER_WIDTH.0 | Self::BORDER_RADIUS.0 | Self::BOX_SHADOW_RADIUS.0 | Self::BOX_SHADOW_OFFSET.0 | Self::DRAW_OFFSET.0 | Self::PADDING.0 | Self::ROTATION.0);

	/// Animate **everything**.
	pub const ALL:         Self = Self(0xffffffff);

	// Bit mask for all public flags. 1 if public, 0 if private.
	const MASK_PUBLIC: u32 = 0x0000_0FFF;
}

impl AnimFlags {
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

	/// Create a [`AnimFlags`] from a raw [`u32`].
	/// This is useful if you need to use FFI.
	#[inline(always)]
	pub fn from_raw(v: u32) -> Self {
		Self(v | Self::MASK_PUBLIC)
	}

	/// Get the flags as a raw [`u32`].
	/// This is useful if you need to use FFI.
	#[inline(always)]
	pub fn into_raw(self) -> u32 {
		self.0
	}
}

impl Not for AnimFlags {
	type Output = Self;

	fn not(self) -> Self::Output {
		Self(!self.0)
	}
}

impl BitAnd for AnimFlags {
	type Output = Self;

	fn bitand(self, rhs: Self) -> Self::Output {
		Self(self.0 & rhs.0)
	}
}

impl BitAnd<bool> for AnimFlags {
	type Output = Self;

	fn bitand(self, rhs: bool) -> Self::Output {
		if rhs { self } else { Self::NONE }
	}
}

impl BitAndAssign for AnimFlags {
	fn bitand_assign(&mut self, rhs: Self) {
		self.0 &= rhs.0;
	}
}

impl BitOr for AnimFlags {
	type Output = Self;

	fn bitor(self, rhs: Self) -> Self::Output {
		Self(self.0 | rhs.0)
	}
}

impl BitOrAssign for AnimFlags {
	fn bitor_assign(&mut self, rhs: Self) {
		self.0 |= rhs.0;
	}
}

pub(crate) struct AnimVars {
	pub color: Vec4,
	pub border_color: Vec4,
	pub border_width: Vec4,
	pub border_radius: Vec4,
	pub box_shadow_color: Vec4,
	pub box_shadow_radius: f32,
	pub box_shadow_offset: Vec2,
	pub draw_offset: Vec2,
	pub padding: Vec4,
	pub scroll_pos: Vec2,
	pub solved_rel_pos: Vec2,
	pub solved_size: Vec2,
	pub rotation: f32,
}

// struct so fat it's gonna animate itself into a black hole...
pub(crate) struct AnimState {
	pub color: SecondOrderDynamics<Vec4>,
	pub border_color: SecondOrderDynamics<Vec4>,
	pub border_width: SecondOrderDynamics<Vec4>,
	pub border_radius: SecondOrderDynamics<Vec4>,
	pub box_shadow_color: SecondOrderDynamics<Vec4>,
	pub box_shadow_radius: SecondOrderDynamics<f32>,
	pub box_shadow_offset: SecondOrderDynamics<Vec2>,
	pub draw_offset: SecondOrderDynamics<Vec2>,
	pub padding: SecondOrderDynamics<Vec4>,
	pub scroll_pos_x: SecondOrderDynamics<f32>,
	pub scroll_pos_y: SecondOrderDynamics<f32>,
	pub solved_rel_pos: SecondOrderDynamics<Vec2>,
	pub solved_size: SecondOrderDynamics<Vec2>,
	pub rotation: SecondOrderDynamics<f32>,
}

impl AnimState {
	pub(crate) fn new(vars: &AnimVars) -> Self {
		Self {
			color: SecondOrderDynamics::new(vars.color),
			border_color: SecondOrderDynamics::new(vars.border_color),
			border_width: SecondOrderDynamics::new(vars.border_width),
			border_radius: SecondOrderDynamics::new(vars.border_radius),
			box_shadow_color: SecondOrderDynamics::new(vars.box_shadow_color),
			box_shadow_radius: SecondOrderDynamics::new(vars.box_shadow_radius),
			box_shadow_offset: SecondOrderDynamics::new(vars.box_shadow_offset),
			draw_offset: SecondOrderDynamics::new(vars.draw_offset),
			padding: SecondOrderDynamics::new(vars.padding),
			scroll_pos_x: SecondOrderDynamics::new(vars.scroll_pos.x),
			scroll_pos_y: SecondOrderDynamics::new(vars.scroll_pos.y),
			solved_rel_pos: SecondOrderDynamics::new(vars.solved_rel_pos),
			solved_size: SecondOrderDynamics::new(vars.solved_size),
			rotation: SecondOrderDynamics::new(vars.rotation),
		}
	}
}

/// Convert a `u32` color to a [R, G, B, A] vector. Useful to easily animate each color component.
pub fn color_to_norm_vec4(color: Color) -> Vec4 {
	U8Vec4::from_array(color.to_be_bytes()).as_vec4()
}

/// Convert a `[R, G, B, A]` vector to a `u32` color.
pub fn norm_vec4_to_color(color: Vec4) -> Color {
	Color::from_be_bytes((color).round().as_u8vec4().to_array())
}
