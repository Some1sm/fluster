use core::f32;
use std::ops::{Add, Div, Mul, Sub};

use frienderer::glam::Vec2;
use rust_decimal::{Decimal, prelude::FromPrimitive as _, prelude::ToPrimitive as _};

use crate::{
	Widget, WidgetPadding,
	anime::{PX_EPSILON, SecondOrderDynamics},
};

use super::*;

/// A cursor for a mono scroll view to know where we are in it.
///
/// See [`UiContext::mono_scroll_view`].
#[derive(Debug, Default, Clone, Copy, PartialEq, PartialOrd)]
pub struct MsvCursor(Decimal);

impl MsvCursor {
	pub const ZERO: Self = Self(Decimal::ZERO);

	pub fn new(element_index: usize, offset: f64) -> Self {
		Self(Decimal::from(element_index) + Decimal::from_f64(offset).unwrap())
	}

	pub fn clamp(self, min: Self, max: Self) -> Self {
		self.max(min).min(max)
	}

	pub fn max(self, other: Self) -> Self {
		MsvCursor(self.0.max(other.0))
	}

	pub fn min(self, other: Self) -> Self {
		MsvCursor(self.0.min(other.0))
	}

	pub fn add_f64_px(self, value: f64, space_between_elements: f32) -> Self {
		let value = value / space_between_elements as f64;
		MsvCursor(self.0 + Decimal::from_f64(value).unwrap())
	}

	pub fn sub_f64_px(self, value: f64, space_between_elements: f32) -> Self {
		let value = value / space_between_elements as f64;
		MsvCursor(self.0 - Decimal::from_f64(value).unwrap())
	}

	pub fn offset_from_px(self, other: Self, space_between_elements: f32) -> f32 {
		((other.0 - self.0) * Decimal::from_f32(space_between_elements).unwrap())
			.to_f32()
			.unwrap()
	}

	pub fn to_px_unit(self, space_between_elements: f32) -> f32 {
		self.0.to_f32().unwrap() * space_between_elements
	}

	pub fn to_elem_unit(self) -> f64 {
		self.0.to_f64().unwrap()
	}
}

impl Add for MsvCursor {
	type Output = Self;

	fn add(self, rhs: Self) -> Self::Output {
		Self(self.0 + rhs.0)
	}
}

impl Sub for MsvCursor {
	type Output = Self;

	fn sub(self, rhs: Self) -> Self::Output {
		Self(self.0 - rhs.0)
	}
}

impl Mul<f32> for MsvCursor {
	type Output = Self;

	fn mul(self, rhs: f32) -> Self::Output {
		Self(self.0 * Decimal::from_f32(rhs).unwrap())
	}
}

impl Div<f32> for MsvCursor {
	type Output = Self;

	fn div(self, rhs: f32) -> Self::Output {
		Self(self.0 / Decimal::from_f32(rhs).unwrap())
	}
}

/// State for a mono scroll view.
///
/// See [`UiContext::mono_scroll_view`].
#[derive(Debug, Default, Clone)]
pub struct MonoScrollViewState {
	pub element_count: usize,
	pub element_size: f32,
	pub gap: f32,
	pub visible_range_px: f32,
	pub cursor: MsvCursor,
	cursor_target: MsvCursor,
	cursor_anim_props: AnimSodProps,
	cursor_anim: SecondOrderDynamics<MsvCursor>,
	thumb_offset_pct_on_scrollbar_drag_start: f32,
	sp_cursor: MsvCursor,
	sp_cursor_v: f32,
	was_scrolling: bool,
}

impl MonoScrollViewState {
	/// Create a new mono scroll view state.
	///
	/// The element size and gap are in pixels.
	pub fn new(element_count: usize, element_size: f32, gap: f32) -> Self {
		Self {
			element_count,
			element_size,
			gap,
			visible_range_px: 0.0,
			cursor: MsvCursor::ZERO,
			cursor_target: MsvCursor::ZERO,
			cursor_anim_props: default_scroll_anim_sod_props(),
			cursor_anim: SecondOrderDynamics::new(MsvCursor::ZERO),
			thumb_offset_pct_on_scrollbar_drag_start: 0.0,
			sp_cursor: MsvCursor::ZERO,
			sp_cursor_v: 0.0,
			was_scrolling: false,
		}
	}

	/// Scroll automatically to the element at this index.
	pub fn goto(&mut self, element_index: f64) {
		self.cursor.0 = Decimal::from_f64(element_index).unwrap();
		self.cursor_target = self.cursor;
	}

	// TODO: this a bad function, it has a confusing name and it's doing too many things :(
	pub(crate) fn offset_and_visible_elem_range(
		&mut self,
		viewport_size: Vec2,
		padding: WidgetPadding,
		svc: &Widget,
	) -> (f32, (usize, usize)) {
		let (visual_padding_top, container_height) = {
			let rect = svc.solved_rect();

			// If the container clips its content, then we shouldn't try to render widgets outside of its borders.
			// If it doesn't, then we should instead limit it to the window's borders.
			if svc.props.flags.has(Wf::CLIP_CONTENT) {
				(padding.t, rect.size.y)
			} else {
				(padding.t + rect.pos.y, viewport_size.y)
			}
		};

		// space between elements
		let sbe = self.element_size + self.gap;

		{
			let visible_height = svc.solved_rect().size.y;
			let visible_height = visible_height - padding.t - padding.b;

			// TODO: This is not the right place to clamp the cursor... That should be in a different function.
			let cursor_end = MsvCursor::new(self.element_count, 0.0).sub_f64_px(visible_height as f64, sbe);
			self.cursor = self.cursor.clamp(MsvCursor::ZERO, cursor_end);
			self.cursor_target = self.cursor_target.clamp(MsvCursor::ZERO, cursor_end);
		}

		let visible_start_cursor = self.cursor.sub_f64_px(visual_padding_top as f64, sbe);
		let offset = if MsvCursor::ZERO.add_f64_px(visual_padding_top as f64, sbe) <= self.cursor {
			-visual_padding_top
				- self
					.cursor
					.sub_f64_px(visual_padding_top as f64, sbe)
					.0
					.to_f32()
					.unwrap()
					.fract() * sbe
		} else {
			-self.cursor.to_px_unit(sbe)
		};

		let visible_height = container_height - offset - visual_padding_top;

		let start = visible_start_cursor.0.floor().max(Decimal::ZERO).to_usize().unwrap();
		let end = start + (visible_height / sbe).ceil() as usize;
		(offset, (start, end))
	}
}

/// Monosize scroll view component
impl UiContext {
	/// A scroll view where every element has the same size along the scrolling axis.
	///
	/// It is ideal for very large lists where elements can be easily accessed with an index.
	/// Since all elements in the scroll view are the same size, it makes it very easy to scroll
	/// anywhere without any performance penalty and there is no need to cache anything.
	///
	/// The gap, size of each element and element count are controlled by the scroll view's state,
	/// [`MonoScrollViewState`].
	///
	/// # Example
	///
	/// ```
	/// use std::cell::RefCell;
	/// use frienderer::glam::Vec4;
	/// use uing::{UiContext, TextProps, WidgetKey, WidgetReaction, wk};
	/// use uing::components::{MonoScrollViewState, ToggleSwitchColors};
	///
	/// struct TodoItem {
	///     pub done: bool,
	///     pub task: String,
	/// }
	///
	/// // Just imagine that you have 69420727 things to do...
	/// fn enormous_todo_list(ui: &mut UiContext, state: &mut [TodoItem], key: WidgetKey) -> WidgetReaction {
	///     // We don't need to share this state with the app, so we can make it local to the component.
	///     let msv_state = ui.use_state(key, || {
	///         RefCell::new(MonoScrollViewState::new(state.len(), 64.0, 2.0))
	///     });
	///     let mut msv_state = msv_state.borrow_mut();
	///
	///     // The number of items might've changed between redraws, so let's make sure it gets updated.
	///     msv_state.element_count = state.len();
	///
	///     let task_text_props = TextProps::default_sans(14.0);
	///
	///     ui.mono_scroll_view(key, |p| p.color(0x000000ff), &mut msv_state, |ui, index| {
	///         let line_key = wk!([key], index);
	///         let line = (ui.build_widget(line_key))
	///             .border(0xffffffff, Vec4::ONE, Vec4::ZERO)
	///             .flex_row(8.0)
	///             .pad_all(8.0)
	///             .size_fill() // The height will get overridden by the scroll view.
	///             .build();
	///         {
	///             let toggle_switch_colors = ToggleSwitchColors {
	///                 border: 0xffffffff,
	///                 bg: 0,
	///                 off: 0xff0000ff,
	///                 on: 0x00ffffff,
	///             };
	///
	///             // "Done" checkbox
	///             let done = ui.toggle_switch(wk!([line_key]), toggle_switch_colors, &mut state[index].done);
	///             ui.add_child(line, done);
	///
	///             // Task description
	///             let text = ui.text(wk!([line_key]), &state[index].task, &task_text_props).build();
	///             ui.add_child(line, text);
	///         }
	///         line
	///     })
	/// }
	/// ```
	pub fn mono_scroll_view(
		&mut self,
		container_key: WidgetKey,
		container_props_f: impl for<'a> FnOnce(WidgetBuilder<'a>) -> WidgetBuilder<'a>,
		msv: &mut MonoScrollViewState,
		mut build_element: impl FnMut(&mut UiContext, usize) -> WidgetReaction,
	) -> WidgetReaction {
		let mut scroll_view_container = (container_props_f)(self.build_widget(container_key));
		let padding = scroll_view_container.padding;
		let is_drag_scrollable = scroll_view_container.flags.has(Wf::DRAG_SCROLLABLE);

		if is_drag_scrollable {
			scroll_view_container = scroll_view_container.capture_hover().clickable();
		}

		let scroll_view_container = scroll_view_container
			.tag("MonoScrollView")
			.flex_col(msv.gap)
			.clip_content()
			.build();
		{
			let (offset, visible_elem_range) = {
				let svc = &self.widgets[scroll_view_container.id()];

				let (offset, visible_elem_range) =
					msv.offset_and_visible_elem_range(self.viewport_size(), padding, svc);
				(offset, visible_elem_range)
			};

			self.widgets[scroll_view_container.id()].scroll_pos_target = vec2(0.0, -offset.round());

			let sbe = msv.element_size + msv.gap;

			for i in visible_elem_range.0..visible_elem_range.1.min(msv.element_count) {
				let element = build_element(self, i);

				// Override element height
				self.widgets[element.id()].props.size.h = fixed(msv.element_size);

				self.add_child(scroll_view_container, element);
			}

			let prev_cursor = msv.cursor;

			if msv.was_scrolling {
				let (value, force) = (msv.cursor_anim).update(self.dt(), msv.cursor_target, &msv.cursor_anim_props);
				msv.cursor = value;

				self.maybe_request_next_frame(force.to_px_unit(sbe).abs() > PX_EPSILON);
			} else {
				msv.cursor = msv.cursor_target;
			}

			let is_touch_scrolling = self.mouse().is_touch_scrolling;

			if scroll_view_container.hovered() && self.mouse().is_scrolling() {
				if !msv.was_scrolling && !is_touch_scrolling {
					msv.was_scrolling = true;
					msv.cursor_anim.reset_state(msv.cursor);
					msv.cursor_target = msv.cursor;
				}

				msv.cursor_target = msv.cursor_target.sub_f64_px(self.mouse().scroll_delta.0.y as f64, sbe);

				if is_touch_scrolling {
					msv.sp_cursor_v = prev_cursor.offset_from_px(msv.cursor, sbe);
				} else {
					msv.sp_cursor_v = 0.0;
				}
			}

			if is_drag_scrollable {
				if scroll_view_container.l_pressed() {
					msv.was_scrolling = false;
					msv.sp_cursor = prev_cursor;
				}

				if scroll_view_container.l_held() {
					msv.cursor_target =
						(msv.sp_cursor).sub_f64_px(self.mouse().offset_from_start_press_pos().y as f64, sbe);
					msv.sp_cursor_v = prev_cursor.offset_from_px(msv.cursor, sbe);
				} else if !self.mouse().is_scrolling() {
					msv.cursor_target = msv.cursor_target.add_f64_px(msv.sp_cursor_v as f64, sbe);
					if msv.sp_cursor_v.abs() >= 50.0 {
						msv.sp_cursor_v *= 0.999;
					} else {
						msv.sp_cursor_v *= 0.99;
					}
				}
			}

			if msv.sp_cursor_v.abs() > PX_EPSILON {
				self.request_next_frame();
			} else {
				msv.sp_cursor_v = 0.0;
			}
		}

		msv.visible_range_px = self.widgets[scroll_view_container.id()].solved_rect().size.y;

		scroll_view_container
	}

	/// A scrollbar for a mono scroll view.
	///
	/// See [`UiContext::mono_scroll_view`].
	pub fn mono_scrollbar(
		&mut self,
		key: WidgetKey,
		bar_props_f: impl for<'a> FnOnce(WidgetBuilder<'a>) -> WidgetBuilder<'a>,
		thumb_props_f: impl for<'a> FnOnce(WidgetBuilder<'a>) -> WidgetBuilder<'a>,
		thumb_colors: ButtonColors,
		rsv: &mut MonoScrollViewState,
	) -> WidgetReaction {
		let scrollbar = (bar_props_f)(self.build_widget(key)).tag("MonoScrollbar").build();
		{
			let sbe = rsv.element_size + rsv.gap;

			// TODO: have parent-relative size? Maybe?
			let widget = &mut self.widgets[scrollbar.id()];
			let scrollbar_height = widget.solved_rect().size.y;
			let visible_elems = rsv.visible_range_px as f64 / sbe as f64;
			let thumb_height_pct = (visible_elems / rsv.element_count as f64).clamp(0.0, 1.0) as f32;
			let thumb_height = (thumb_height_pct * scrollbar_height).max(8.0);
			let thumb_offset_pct =
				((rsv.cursor.to_elem_unit() / rsv.element_count as f64) as f32).clamp(0.0, 1.0 - thumb_height_pct);
			let thumb_offset = thumb_offset_pct * scrollbar_height;

			widget.props.padding = WidgetPadding::hv(0.0, thumb_height / 2.0);

			let thumb = (thumb_props_f)(self.btn_box_grabbing(wk!([key]), thumb_colors))
				.anchor_origin(Anchor::TOP_CENTER, Anchor::CENTER)
				.pos(vec2(0.0, thumb_offset))
				.size_wh(FILL, fixed(thumb_height))
				.build();
			if thumb.l_pressed() {
				rsv.thumb_offset_pct_on_scrollbar_drag_start = thumb_offset_pct;
			}
			if thumb.l_held() {
				let thumb_offset_pct = rsv.thumb_offset_pct_on_scrollbar_drag_start as f64;
				let px_diff = (self.mouse().pos - self.mouse().start_press_pos).y as f64;
				let pct_diff = px_diff / scrollbar_height as f64;
				rsv.goto((thumb_offset_pct + pct_diff) * rsv.element_count as f64);
			}
			self.add_child(scrollbar, thumb);
		}
		scrollbar
	}
}
