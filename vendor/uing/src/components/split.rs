use cursor_icon::CursorIcon;

use crate::anime::PX_EPSILON;
use crate::{Anchor, FlexDirection, UiContext, WidgetBuilder, WidgetDim, WidgetId, WidgetReaction, WidgetSize, wk};
use crate::{WidgetKey, prelude::*};

/// Direction where the container with a potentially fixed size will go in a split component.
///
/// See [`Split`] and [`UiContext::split`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SplitDirection {
	#[default]
	Up,
	Right,
	Down,
	Left,
}

/// State of a split component. See [`UiContext::split`].
#[derive(Default)]
pub struct Split {
	/// Direction of the split. If the split size is not set to relative, then
	/// the container with a fixed size will be at the end of the specified direction.
	pub direction: SplitDirection,
	cursor_start: f32,
	size_start: f32,
	/// Size of the container at the end of the specified direction.
	///
	/// It is a value in pixels if it is not relative, or a normalized value from 0 to 1 otherwise.
	pub size: f32,
	/// Minimum size of the container at the end of the specified direction.
	///
	/// It is always a value in pixels, not relative.
	pub min_size: f32,
	/// How many pixels wide should the movable split edge be.
	pub fudge_factor: f32,
	/// Whether the size of the container at the end of the specified direction is relative to the split or not.
	pub relative: bool,
}

impl Split {
	pub const DEFAULT_FUDGE_FACTOR: f32 = 21.0; // which as we all know is 9 + 10

	/// Create a split where the container at the end of the specified direction has a fixed size.
	pub fn fixed(direction: SplitDirection, default_size: f32) -> Self {
		Self {
			direction,
			cursor_start: 0.0,
			size_start: 0.0,
			size: default_size,
			min_size: 0.0,
			fudge_factor: Self::DEFAULT_FUDGE_FACTOR,
			relative: false,
		}
	}

	/// Create a split where the container at the end of the specified direction has a size relative to the split.
	pub fn relative(direction: SplitDirection, default_size: f32) -> Self {
		Self {
			direction,
			cursor_start: 0.0,
			size_start: 0.0,
			size: default_size,
			min_size: 0.0,
			fudge_factor: Self::DEFAULT_FUDGE_FACTOR,
			relative: true,
		}
	}

	/// Change the split's fudge factor.
	#[inline(always)]
	pub const fn fudge_factor(self, fudge_factor: f32) -> Self {
		Self { fudge_factor, ..self }
	}

	/// Change the split's minimum size.
	#[inline(always)]
	pub const fn min_size(self, min_size: f32) -> Self {
		Self { min_size, ..self }
	}
}

/// Reaction of a split component.
///
/// See [`UiContext::split`].
#[derive(Debug, Clone, Copy)]
pub struct SplitReaction {
	/// The split component's widget reaction.
	pub split: WidgetReaction,
	/// The first container's widget ID in the split.
	pub former: WidgetId,
	/// The second container's widget ID in the split.
	pub latter: WidgetId,
}

/// Split component
impl UiContext {
	/// Create a split component.
	///
	/// The colors tuple contains the colors of the splitting edge, first one on idle, second one on hover.
	///
	/// # Example
	///
	/// ```
	/// use std::cell::RefCell;
	/// use uing::{UiContext, TextProps, WidgetKey, WidgetReaction, wk};
	/// use uing::components::{Split, SplitDirection};
	///
	/// fn demo_split(ui: &mut UiContext, key: WidgetKey) -> WidgetReaction {
	///     // We don't need to share this state with the app, so we can make it local to the component.
	///     let split_state = ui.use_state(key, || {
	///         RefCell::new(Split::fixed(SplitDirection::Left, 128.0))
	///     });
	///     let mut split_state = split_state.borrow_mut();
	///
	///     let text_props = TextProps::default_sans(14.0);
	///
	///     let split = ui.split(&mut split_state, key, |p| p.size_fill(), (0xffffffff, 0xff00ffff));
	///     {
	///         let container = ui.build_widget(wk!([key])).size_fill().color(0xff646480).clip_content().build();
	///         {
	///             let text = ui.text(wk!([key]), "Container 1", &text_props).build();
	///             ui.add_child(container, text);
	///         }
	///         ui.add_child(split.former, container);
	///     }
	///     {
	///         let container = ui.build_widget(wk!([key])).size_fill().color(0x6480ff80).clip_content().build();
	///         {
	///             let text = ui.text(wk!([key]), "Container 2", &text_props).build();
	///             ui.add_child(container, text);
	///         }
	///         ui.add_child(split.latter, container);
	///     }
	///     split.split
	/// }
	/// ```
	pub fn split(
		&mut self,
		split: &mut Split,
		split_key: WidgetKey,
		split_builder_f: impl for<'a> FnOnce(WidgetBuilder<'a>) -> WidgetBuilder<'a>,
		colors: (u32, u32),
	) -> SplitReaction {
		let container_former;
		let container_latter;

		let (idle_color, hover_color) = colors;
		let is_other_fixed = matches!(split.direction, SplitDirection::Right | SplitDirection::Down);

		let flex_direction = match split.direction {
			SplitDirection::Right | SplitDirection::Left => FlexDirection::Horizontal,
			SplitDirection::Up | SplitDirection::Down => FlexDirection::Vertical,
		};

		let mouse_pos = match flex_direction {
			FlexDirection::Horizontal => self.mouse().pos.x,
			FlexDirection::Vertical => self.mouse().pos.y,
		};

		let fudger_anchor = match flex_direction {
			FlexDirection::Horizontal => Anchor::CENTER_LEFT,
			FlexDirection::Vertical => Anchor::TOP_CENTER,
		};

		let split_container = (split_builder_f)(self.build_widget(split_key))
			.tag("Split")
			.flex(flex_direction, 0.0, false)
			.build();
		{
			let parent_size = {
				let solved_size = self.widgets[split_container.id()].solved_rect().size;
				match flex_direction {
					FlexDirection::Horizontal => solved_size.x,
					FlexDirection::Vertical => solved_size.y,
				}
			};

			let split_size_px = split.size.max(split.min_size).min(parent_size);
			let (split_dim_px_a, split_dim_px_b) = match split.relative {
				true => (
					WidgetDim::fill_frac(split_size_px.min(1.0)),
					WidgetDim::fill_frac(1.0 - split_size_px.min(1.0)),
				),
				false => (fixed(split_size_px), FILL),
			};

			let container_a_size = match split.direction {
				SplitDirection::Up => WidgetSize::new(FILL, split_dim_px_a),
				SplitDirection::Right => WidgetSize::new(split_dim_px_b, FILL),
				SplitDirection::Down => WidgetSize::new(FILL, split_dim_px_b),
				SplitDirection::Left => WidgetSize::new(split_dim_px_a, FILL),
			};

			container_former = self.build_widget(wk!([split_key])).size(container_a_size).build();
			self.add_child(split_container, container_former);

			let other_container_size = match split.direction {
				SplitDirection::Up => WidgetSize::new(FILL, split_dim_px_b),
				SplitDirection::Right => WidgetSize::new(split_dim_px_a, FILL),
				SplitDirection::Down => WidgetSize::new(FILL, split_dim_px_a),
				SplitDirection::Left => WidgetSize::new(split_dim_px_b, FILL),
			};

			let other_container = self.build_widget(wk!([split_key])).size(other_container_size).build();
			{
				container_latter = self.build_widget(wk!([split_key])).size_fill().build();
				self.add_child(other_container, container_latter);

				let fudge_factor = split.fudge_factor;
				let fudger_size = WidgetSize::fixed_from_direction(fudge_factor, FILL, flex_direction);
				let sidebar_size = WidgetSize::fixed_from_direction(2.0, FILL, flex_direction);

				let fudger_cursor = match flex_direction {
					FlexDirection::Horizontal => CursorIcon::ColResize,
					FlexDirection::Vertical => CursorIcon::RowResize,
				};

				let fudger = (self.build_widget(wk!([split_key])))
					.tag("SplitBar")
					.clickable()
					.cursor_icons(fudger_cursor, fudger_cursor)
					.anchor_origin(fudger_anchor, Anchor::CENTER)
					.size(fudger_size)
					.build();
				{
					let sidebar_background = (self.build_widget(wk!([split_key])))
						.color(idle_color)
						.center()
						.size(sidebar_size)
						.build();
					self.add_child(fudger, sidebar_background);

					let container_to_modify = if is_other_fixed {
						other_container.id()
					} else {
						container_former.id()
					};

					if fudger.hovered() || fudger.l_held() {
						let sidebar_props = &mut self.widgets[sidebar_background.id()].props;
						sidebar_props.color = hover_color;
						sidebar_props.size = WidgetSize::fixed_from_direction(6.0, FILL, flex_direction);
					}
					if fudger.l_pressed() {
						let solved_size = self.widgets[container_to_modify].solved_rect().size;
						let mut size_start = match flex_direction {
							FlexDirection::Horizontal => solved_size.x,
							FlexDirection::Vertical => solved_size.y,
						};
						if split.relative {
							size_start /= parent_size;
						}

						split.size_start = size_start;
						split.cursor_start = mouse_pos;
					}
					if fudger.l_held() {
						let mut cursor_pos_diff = mouse_pos - split.cursor_start;
						if is_other_fixed {
							cursor_pos_diff = -cursor_pos_diff;
						}
						if split.relative {
							cursor_pos_diff /= parent_size;
						}

						let split_size = (split.size_start + cursor_pos_diff).max(0.0);
						self.maybe_request_next_frame((split_size - split.size).abs() > PX_EPSILON);
						split.size = split_size;
					}
				}
				self.add_child(other_container, fudger);
			}
			self.add_child(split_container, other_container);
		}

		SplitReaction {
			split: split_container,
			former: container_former.id(),
			latter: container_latter.id(),
		}
	}
}
