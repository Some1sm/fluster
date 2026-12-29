use std::f32;

use frienderer::{
	DebugStripVertex,
	glam::{Vec2, vec2},
};

use crate::{
	Widget, WidgetPadding, WidgetSize, WidgetTextProp,
	anime::{AnimState, AnimVars, PX_EPSILON, color_to_norm_vec4, norm_vec4_to_color},
	prelude::{Af, Wf},
	push_rect_wireframe, widget_tree::WidgetTree,
};

use super::{Anchor, FlexDirection, UiContext, WidgetDim, WidgetId, WidgetLayout, WidgetRect};

#[derive(Debug, Clone, Default)]
pub struct LayoutRect {
	pub rect: WidgetRect,
	pub origin: Anchor,
}

impl LayoutRect {
	pub const fn new(rect: WidgetRect, origin: Anchor) -> Self {
		Self { rect, origin }
	}

	pub fn top_left(&self) -> Vec2 {
		let tl = Vec2 {
			x: self.rect.pos.x - self.rect.size.x * self.origin.x,
			y: self.rect.pos.y - self.rect.size.y * self.origin.y,
		};
		tl.round()
	}

	#[allow(unused)]
	pub fn anchor(&self, anchor: Anchor) -> Vec2 {
		let pos = self.top_left();
		Vec2 {
			x: pos.x + self.rect.size.x * anchor.x,
			y: pos.y + self.rect.size.y * anchor.y,
		}
	}

	pub fn anchor_round_down(&self, anchor: Anchor) -> Vec2 {
		let pos = self.top_left();

		let offset = self.rect.size * anchor.as_vec2();
		let offset = {
			let x = offset.x;
			let y = offset.y;
			vec2(
				if x.fract() == 0.5 { x.floor() } else { x.round() },
				if y.fract() == 0.5 { y.floor() } else { y.round() },
			)
		};

		pos + offset
	}

	pub fn to_rect(&self) -> WidgetRect {
		let tl = self.top_left();

		WidgetRect {
			pos: tl,
			size: self.rect.size,
		}
	}
}

// Enum used to deduplicate layout code.
// https://godbolt.org/z/d6qzGszKd
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
	X,
	Y,
}

impl Axis {
	const fn as_vec2(&self) -> Vec2 {
		match self {
			Axis::X => Vec2::X,
			Axis::Y => Vec2::Y,
		}
	}

	const fn inv(&self) -> Axis {
		match self {
			Axis::X => Axis::Y,
			Axis::Y => Axis::X,
		}
	}

	#[inline(always)]
	const fn vec2(&self, v: &Vec2) -> f32 {
		match self {
			Axis::X => v.x,
			Axis::Y => v.y,
		}
	}

	#[inline(always)]
	const fn vec2_mut<'a>(&self, v: &'a mut Vec2) -> &'a mut f32 {
		match self {
			Axis::X => &mut v.x,
			Axis::Y => &mut v.y,
		}
	}

	#[inline(always)]
	const fn widget_size(&self, v: &WidgetSize) -> WidgetDim {
		match self {
			Axis::X => v.w,
			Axis::Y => v.h,
		}
	}

	#[inline(always)]
	const fn padding_side_sum(&self, v: &WidgetPadding) -> f32 {
		match self {
			Axis::X => v.l + v.r,
			Axis::Y => v.t + v.b,
		}
	}

	#[inline(always)]
	const fn as_flex_direction(&self) -> FlexDirection {
		match self {
			Axis::X => FlexDirection::Horizontal,
			Axis::Y => FlexDirection::Vertical,
		}
	}

	#[inline(always)]
	const fn from_flex_direction(direction: FlexDirection) -> Self {
		match direction {
			FlexDirection::Horizontal => Axis::X,
			FlexDirection::Vertical => Axis::Y,
		}
	}
}

/// Layout logic
impl UiContext {
	/// Size and position all widgets.
	/// Call this right after building your interface.
	/// See [`UiContext#structure-of-a-single-frame`] for an example.
	pub fn solve_layout(&mut self, scale_factor: f32) {
		self.solve_min_sides_rec(WidgetTree::ROOT_WIDGET, scale_factor, Axis::X);
		self.solve_sizes_rec(WidgetTree::ROOT_WIDGET, self.viewport_size().x, scale_factor, Axis::X);

		self.solve_min_sides_rec(WidgetTree::ROOT_WIDGET, scale_factor, Axis::Y);
		self.solve_sizes_rec(WidgetTree::ROOT_WIDGET, self.viewport_size().y, scale_factor, Axis::Y);

		let root_rect = WidgetRect {
			pos: Vec2::ZERO,
			size: self.viewport_size(),
		};

		// pretend the parent of the root widget is the framebuffer
		self.solve_pos_rec(WidgetTree::ROOT_WIDGET, root_rect, root_rect.pos, Vec2::ZERO);
	}

	pub(crate) fn inner_size(&self, wid: WidgetId, axis: Axis) -> f32 {
		let (first_child, inner_solved_size, layout) = {
			let w = &self.widgets[wid];

			let padding = w.props.padding;
			let inner_solved_size = w.solved_rect.size - padding.sum_hv();

			(w.first_child, inner_solved_size, w.props.layout)
		};

		if let Some(child) = first_child {
			let mut child = &self.widgets[child];

			let mut inner_s = axis.vec2(&child.solved_rect.size);

			match layout {
				WidgetLayout::Stacked => {
					// take max of min sizes
					while let Some(next_child) = child.next {
						child = &self.widgets[next_child];
						inner_s = inner_s.max(axis.vec2(&child.solved_rect.size));
					}
				}
				WidgetLayout::Flex { direction, gap, wrap } => {
					if wrap {
						inner_s = 0.0;

						if direction == axis.as_flex_direction() {
							inner_s += axis.vec2(&inner_solved_size);
						} else {
							let mut pos = axis.inv().vec2(&child.solved_rect.size) + gap;
							let mut max_otho_size_on_line = axis.vec2(&child.solved_rect.size);

							// take max of min sizes
							while let Some(next_child) = child.next {
								child = &self.widgets[next_child];

								let child_solved_size = axis.vec2(&child.solved_rect.size);
								let child_ortho_size = axis.inv().vec2(&child.solved_rect.size);

								if pos + child_ortho_size > axis.inv().vec2(&inner_solved_size) {
									pos = 0.0;
									inner_s += max_otho_size_on_line + gap;
									max_otho_size_on_line = 0.0;
								}

								pos += child_ortho_size + gap;
								max_otho_size_on_line = max_otho_size_on_line.max(child_solved_size)
							}

							inner_s += max_otho_size_on_line;
						}
					} else {
						if direction == axis.as_flex_direction() {
							// add min sizes with gaps
							while let Some(next_child) = child.next {
								child = &self.widgets[next_child];
								inner_s += axis.vec2(&child.solved_rect.size) + gap;
							}
						} else {
							// take max of min sizes
							while let Some(next_child) = child.next {
								child = &self.widgets[next_child];
								inner_s = inner_s.max(axis.vec2(&child.solved_rect.size));
							}
						}
					}
				}
				WidgetLayout::Table { direction, stride, gap } => {
					if direction == axis.as_flex_direction() {
						// max of size of each chunk of n=stride elements,
						// where size of each chunk = sum of size of each element

						let mut size_acc = inner_s;
						inner_s = 0.0;

						let mut i = 0;
						while let Some(next_child) = child.next {
							child = &self.widgets[next_child];
							size_acc += axis.vec2(&child.solved_rect.size);

							i += 1;
							if i % stride == 0 {
								inner_s = inner_s.max(size_acc);
								size_acc = 0.0;
							}
						}

						inner_s = inner_s.max(size_acc) + (stride - 1) as f32 * axis.vec2(&gap);
					} else {
						// sum of size of each chunk of n=stride elements,
						// where size of each chunk = max of size of each element

						let mut size_acc = inner_s;
						inner_s = 0.0;

						let mut i = 0;
						while let Some(next_child) = child.next {
							child = &self.widgets[next_child];
							size_acc = size_acc.max(axis.vec2(&child.solved_rect.size));

							i += 1;
							if i % stride == 0 {
								inner_s += size_acc;
								size_acc = 0.0;
							}
						}

						inner_s += size_acc;
					}
				}
			}

			inner_s
		} else {
			0.0
		}
	}

	fn children_side_fills_count(&self, widget: &Widget, axis: Axis) -> (usize, f32) {
		let mut count = 0;
		let mut fractions = 0.0;

		let mut child_id = widget.first_child;
		while let Some(child) = child_id {
			let child = &self.widgets[child];
			if let WidgetDim::Fill { fraction, .. } = axis.widget_size(&child.props.size) {
				count += 1;
				fractions += fraction;
			}
			child_id = child.next;
		}

		(count, fractions)
	}

	fn leftover_size(&self, widget: &Widget, axis: Axis, fills_count: usize, gap: f32, inner_solved_size: f32) -> f32 {
		if fills_count == 0 {
			0.0
		} else {
			let mut fixed_sz: f32 = 0.0;

			let mut child_id = widget.first_child;
			while let Some(child) = child_id {
				let child = &self.widgets[child];
				match axis.widget_size(&child.props.size) {
					WidgetDim::Fill { .. } => (),
					_ => fixed_sz += axis.vec2(&child.solved_min_size),
				}
				child_id = child.next;
			}

			let gap_size = gap * widget.children_count.saturating_sub(1) as f32;
			(inner_solved_size - fixed_sz - gap_size).max(0.0)
		}
	}

	fn hug_size(
		&mut self,
		round: bool,
		children_count: u32,
		first_child: Option<WidgetId>,
		padding_sum: f32,
		axis: Axis,
		layout: WidgetLayout,
		solved_size: Vec2,
	) -> f32 {
		if let Some(child) = first_child {
			let mut child = &self.widgets[child];

			let mut min_sz = padding_sum + axis.vec2(&child.solved_min_size);

			match layout {
				WidgetLayout::Stacked => {
					// take max of min sizes
					while let Some(next_child) = child.next {
						child = &self.widgets[next_child];
						min_sz = min_sz.max(padding_sum + axis.vec2(&child.solved_min_size));
					}
				}
				// The widths are solved before the heights, so by now it's known what fits on a line.
				WidgetLayout::Flex {
					direction: FlexDirection::Horizontal,
					gap,
					wrap: true,
				} if axis == Axis::Y => {
					let mut line_width = child.solved_rect.size.x + gap;
					let mut line_height = child.solved_min_size.y;
					min_sz = padding_sum;
					while let Some(next_child) = child.next {
						child = &self.widgets[next_child];
						if line_width + child.solved_rect.size.x > solved_size.x {
							min_sz += line_height + gap;
							line_width = 0.0;
							line_height = 0.0;
						}
						line_width += child.solved_rect.size.x + gap;
						line_height = line_height.max(child.solved_min_size.y);
					}
					min_sz += line_height;
				}
				WidgetLayout::Flex { direction, gap, .. } => {
					if direction == axis.as_flex_direction() {
						// add min sizes with gaps
						while let Some(next_child) = child.next {
							child = &self.widgets[next_child];
							min_sz += axis.vec2(&child.solved_min_size) + gap;
						}
					} else {
						// take max of min sizes
						while let Some(next_child) = child.next {
							child = &self.widgets[next_child];
							min_sz = min_sz.max(padding_sum + axis.vec2(&child.solved_min_size));
						}
					}
				}
				WidgetLayout::Table { direction, stride, gap } => {
					if direction == axis.as_flex_direction() {
						// max of size of each chunk of n=stride elements,
						// where size of each chunk = sum of size of each element

						let mut size_acc = axis.vec2(&child.solved_min_size);
						min_sz = padding_sum;

						let mut i = 1;
						while let Some(next_child) = child.next {
							if i % stride == 0 {
								min_sz = min_sz.max(padding_sum + size_acc);
								size_acc = 0.0;
							}

							child = &self.widgets[next_child];
							size_acc += axis.vec2(&child.solved_min_size);

							i += 1;
						}

						min_sz = min_sz.max(padding_sum + size_acc) + (stride - 1) as f32 * axis.vec2(&gap);
					} else {
						// sum of size of each chunk of n=stride elements,
						// where size of each chunk = max of size of each element

						let mut size_acc = axis.vec2(&child.solved_min_size);
						min_sz = padding_sum;
						let gap_count = children_count.div_ceil(stride) - 1;

						let mut i = 1;
						while let Some(next_child) = child.next {
							if i % stride == 0 {
								min_sz += size_acc;
								size_acc = 0.0;
							}

							child = &self.widgets[next_child];
							size_acc = size_acc.max(axis.vec2(&child.solved_min_size));

							i += 1;
						}

						min_sz += size_acc + gap_count as f32 * axis.vec2(&gap);
					}
				}
			}

			if round { min_sz.ceil() } else { min_sz }
		} else {
			0.0
		}
	}

	fn solve_min_sides_rec(&mut self, wid: WidgetId, scale_factor: f32, axis: Axis) {
		let (children_count, first_child, dim, padding_sum, layout, solved_size) = {
			let w = &self.widgets[wid];
			let dim = axis.widget_size(&w.props.size);
			let padding_sum = axis.padding_side_sum(&w.props.padding);
			let solved_size = w.solved_rect.size - w.props.padding.sum_hv();
			(
				w.children_count,
				w.first_child,
				dim,
				padding_sum,
				w.props.layout,
				solved_size,
			)
		};

		{
			// solve children's min sizes before parent min sizes
			let mut child_id = first_child;
			while let Some(child) = child_id {
				self.solve_min_sides_rec(child, scale_factor, axis);
				child_id = self.widgets[child].next;
			}
		}

		let widget_size_dim = dim;
		let mut solved_min_size = match widget_size_dim {
			WidgetDim::Fixed(width) => width,
			WidgetDim::Hug { round } => self.hug_size(round, children_count, first_child, padding_sum, axis, layout, solved_size),
			WidgetDim::Fill { respect_hug: true, .. } => {
				self.hug_size(true, children_count, first_child, padding_sum, axis, layout, solved_size)
			}
			WidgetDim::Fill { respect_hug: false, .. } => 0.0,
		};

		// take text into account
		match self.widgets[wid].props.text {
			WidgetTextProp::None => {}
			WidgetTextProp::Text(text) => {
				if let Some(tlstate) = self.text_layout_state_mut(text) {
					match axis {
						Axis::X => {
							match widget_size_dim {
								WidgetDim::Fixed(_) => {
									tlstate.text_layout.set_max_advance(Some(solved_min_size), scale_factor)
								}
								WidgetDim::Hug { .. } => tlstate.text_layout.set_max_advance(None, scale_factor),
								_ => {} // We handle text that fills in the solve_rects step
							}

							solved_min_size = solved_min_size.max(tlstate.text_layout.width());
						}
						Axis::Y => {
							solved_min_size = solved_min_size.max(tlstate.text_layout.height());
						}
					}
				} else {
					solved_min_size = solved_min_size.max(match axis {
						Axis::X => 32.0,
						Axis::Y => 16.0,
					});
				}
			}
			WidgetTextProp::Input(wkh) => {
				if let Some(tis) = self.text_inputs.get_mut(&wkh) {
					match axis {
						Axis::X => {
							match widget_size_dim {
								WidgetDim::Fixed(_) => {
									tis.editor.set_width(Some(solved_min_size * scale_factor))
								}
								WidgetDim::Hug { .. } => tis.editor.set_width(None),
								_ => {} // We handle text that fills in the solve_rects step
							}

							let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
							let layout = tis.editor.layout(font_ctx, layout_ctx);
							solved_min_size = solved_min_size.max(layout.full_width() / scale_factor);
						}
						Axis::Y => {
							let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
							let layout = tis.editor.layout(font_ctx, layout_ctx);
							solved_min_size = solved_min_size.max(layout.height() / scale_factor);
						}
					}
				}
			}
		}

		*axis.vec2_mut(&mut self.widgets[wid].solved_min_size) = solved_min_size;
	}

	fn solve_sizes_rec(&mut self, wid: WidgetId, parent_inner_size: f32, scale_factor: f32, axis: Axis) {
		let key;
		let flags;
		let layout;
		let inner_solved_size;
		{
			let widget = &mut self.widgets[wid];

			let solved_size = match axis.widget_size(&widget.props.size) {
				WidgetDim::Fixed(v) => v,
				WidgetDim::Hug { round } => {
					let v = axis.vec2(&widget.solved_min_size);
					if round { v.ceil() } else { v }
				}
				WidgetDim::Fill { respect_hug: false, .. } => parent_inner_size,
				WidgetDim::Fill { respect_hug: true, .. } => parent_inner_size.max(axis.vec2(&widget.solved_min_size)),
			};

			*axis.vec2_mut(&mut widget.solved_rect.size) = solved_size;

			key = widget.key;
			flags = widget.props.flags;
			layout = widget.props.layout;
			inner_solved_size = solved_size - axis.padding_side_sum(&widget.props.padding);

			// Recompute text layout
			if axis == Axis::X {
				let dim_width = widget.props.size.w;
				match widget.props.text {
					WidgetTextProp::None => {}
					WidgetTextProp::Text(text) => {
						if let Some(tlstate) = self.text_layout_state_mut(text) {
							if matches!(dim_width, WidgetDim::Fill { .. }) {
								tlstate.text_layout.set_max_advance(Some(solved_size), scale_factor)
							}
						}
					}
					WidgetTextProp::Input(wkh) => {
						if let Some(tis) = self.text_inputs.get_mut(&wkh) {
							if matches!(dim_width, WidgetDim::Fill { .. }) {
								tis.editor.set_width(Some(solved_size * scale_factor))
							}
						}
					}
				}
			}
		}

		if matches!(layout, WidgetLayout::Flex { .. }) || flags.has_one_of(Wf::SCROLLABLE_X | Wf::SCROLLABLE_Y) {
			let inner_width = self.inner_size(wid, Axis::X);
			let inner_height = self.inner_size(wid, Axis::Y);
			let inner_size = vec2(inner_width, inner_height);

			let widget = &mut self.widgets[wid];
			widget.inner_size = inner_size;
		}

		match layout {
			WidgetLayout::Stacked => {
				let mut child_id = self.widgets[wid].first_child;
				while let Some(child) = child_id {
					self.solve_sizes_rec(child, inner_solved_size, scale_factor, axis);
					child_id = self.widgets[child].next;
				}
			}
			WidgetLayout::Flex { direction, gap, wrap } => {
				let diraxis = Axis::from_flex_direction(direction);

				if wrap {
					let widget = &self.widgets[wid];

					let (fills_count, fractions) = self.children_side_fills_count(widget, axis);
					assert!(
						!(fills_count > 0 && fractions == 0.0),
						"The total of the fractions of children with FILL cannot be zero\n{key}"
					);

					let leftover_sz = self.leftover_size(widget, axis, fills_count, gap, inner_solved_size);

					let mut pos = Vec2::ZERO; // not a real position
					let mut max_otho_size_on_line = 0.0;

					let mut child_id = widget.first_child;
					let mut accumulated_fract = 0.0;
					while let Some(child) = child_id {
						let child_sz;
						let solved_min_sz;
						let child_next;
						{
							let child = &self.widgets[child];
							child_sz = axis.widget_size(&child.props.size);
							solved_min_sz = axis.vec2(&child.solved_min_size);
							child_next = child.next;
						}

						let child_size = accumulated_fract
							+ match child_sz {
								WidgetDim::Fill {
									respect_hug: false,
									fraction,
								} => leftover_sz * (fraction / fractions),
								WidgetDim::Fill {
									respect_hug: true,
									fraction,
								} => (leftover_sz * (fraction / fractions)).max(solved_min_sz),
								_ => solved_min_sz,
							};

						let rounded_child_size = child_size.round();
						accumulated_fract = child_size - rounded_child_size;
						let child_size = rounded_child_size;

						if axis.vec2(&pos) + child_size > inner_solved_size {
							*axis.vec2_mut(&mut pos) = 0.0;
							*axis.inv().vec2_mut(&mut pos) += max_otho_size_on_line + gap;
							max_otho_size_on_line = 0.0;
						}

						let inner_solved_size = if axis == diraxis { child_size } else { inner_solved_size };

						self.solve_sizes_rec(child, inner_solved_size, scale_factor, axis);

						let child_ortho_size = axis.inv().vec2(&self.widgets[child].solved_rect.size);
						max_otho_size_on_line = max_otho_size_on_line.max(child_ortho_size);

						*axis.vec2_mut(&mut pos) += child_size + gap;

						child_id = child_next;
					}
				} else {
					let widget = &self.widgets[wid];

					let (fills_count, fractions) = self.children_side_fills_count(widget, axis);
					assert!(
						!(fills_count > 0 && fractions == 0.0),
						"The total of the fractions of children with FILL cannot be zero\n{key}"
					);

					let leftover_sz = self.leftover_size(widget, axis, fills_count, gap, inner_solved_size);

					let mut child_id = widget.first_child;
					let mut accumulated_fract = 0.0;
					while let Some(child) = child_id {
						let child_sz;
						let solved_min_sz;
						let child_next;
						{
							let child = &self.widgets[child];
							child_sz = axis.widget_size(&child.props.size);
							solved_min_sz = axis.vec2(&child.solved_min_size);
							child_next = child.next;
						}

						let inner_solved_size = if axis == diraxis {
							let child_size = accumulated_fract
								+ match child_sz {
									WidgetDim::Fill {
										respect_hug: false,
										fraction,
									} => leftover_sz * (fraction / fractions),
									WidgetDim::Fill {
										respect_hug: true,
										fraction,
									} => (leftover_sz * (fraction / fractions)).max(solved_min_sz),
									_ => solved_min_sz,
								};

							let rounded_child_size = child_size.round();
							accumulated_fract = child_size - rounded_child_size;
							rounded_child_size
						} else {
							inner_solved_size
						};

						self.solve_sizes_rec(child, inner_solved_size, scale_factor, axis);
						child_id = child_next;
					}
				}
			}
			WidgetLayout::Table { direction, stride, .. } => {
				let diraxis = Axis::from_flex_direction(direction);
				let stride = stride as usize;
				let widget = &self.widgets[wid];

				let line_sizes_count = if axis == diraxis {
					stride
				} else {
					(widget.children_count as usize).div_ceil(stride)
				};
				let mut line_sizes = vec![0_f32; line_sizes_count];

				let mut i = 0;
				let mut child_id = widget.first_child;
				if axis == diraxis {
					while let Some(child) = child_id {
						let child = &self.widgets[child];
						let x = i % stride;

						line_sizes[x] = line_sizes[x].max(axis.vec2(&child.solved_min_size));
						child_id = child.next;
						i += 1;
					}
				} else {
					while let Some(child) = child_id {
						let child = &self.widgets[child];
						let y = i / stride;

						line_sizes[y] = line_sizes[y].max(axis.vec2(&child.solved_min_size));
						child_id = child.next;
						i += 1;
					}
				}

				let mut i = 0;
				let mut child_id = self.widgets[wid].first_child;
				while let Some(child) = child_id {
					let x = i % stride;
					let y = i / stride;

					let inner_solved_size = if axis == diraxis { line_sizes[x] } else { line_sizes[y] };

					self.solve_sizes_rec(child, inner_solved_size, scale_factor, axis);

					child_id = self.widgets[child].next;
					i += 1;
				}
			}
		}
	}

	fn solve_pos_rec(
		&mut self,
		wid: WidgetId,
		parent_inner_rect: WidgetRect,
		parent_solved_pos: Vec2,
		parent_scroll_pos: Vec2,
	) {
		let current_solved_rect;
		let inner_size;
		let origin;
		let layout;
		let padding;
		let scroll_pos;
		{
			let dt = self.dt();
			let widget = &mut self.widgets[wid];

			let parent_layout_rect = LayoutRect::new(parent_inner_rect, Anchor::TOP_LEFT);
			let current_pos = parent_layout_rect.anchor_round_down(widget.props.anchor);
			let current_rect = WidgetRect {
				pos: current_pos + widget.props.pos,
				size: widget.solved_rect.size,
			};

			let solved_rect = LayoutRect::new(current_rect, widget.props.origin).to_rect();
			let solved_rel_pos = solved_rect.pos - (parent_solved_pos - parent_scroll_pos);
			let prev_scroll_pos = widget.scroll_pos;

			widget.solved_rect.pos = solved_rect.pos;
			widget.rel_pos = solved_rel_pos;
			widget.scroll_pos = widget.scroll_pos_target;

			// Wireframe construction is done in the layout solving step because that's where all the intermediate layout information can be found.
			#[rustfmt::skip]
			if self.debug_wireframes {
				push_rect_wireframe(&mut self.debug_wireframe_lines.buffer, solved_rect.pos, solved_rect.size, 0xff6464ff);
				if widget.props.pos.x.abs() > <f32>::EPSILON && widget.props.pos.y.abs() > <f32>::EPSILON {
					self.debug_wireframe_lines.buffer.push(DebugStripVertex::new(solved_rect.pos, 5.0, 0xff6464ff));
					self.debug_wireframe_lines.buffer.push(DebugStripVertex::new(solved_rect.pos - widget.props.pos, 5.0, 0x64a0ff));
					self.debug_wireframe_points.buffer.push(DebugStripVertex::new(solved_rect.pos - widget.props.pos, 5.0, 0x64a0ff));
				}
				self.debug_wireframe_points.buffer.push(DebugStripVertex::new(current_pos, 5.0, 0xff9064ff));
			};

			let anim_flags = widget.props.anim_flags;
			if anim_flags != Af::NONE {
				let key_hash = widget.key.hash();
				let anim_state = (self.anim_states.entry(key_hash)).or_insert_with(|| {
					AnimState::new(&AnimVars {
						color: color_to_norm_vec4(widget.props.color),
						border_color: color_to_norm_vec4(widget.props.border_color),
						border_width: widget.props.border_width,
						border_radius: widget.props.border_radius,
						box_shadow_color: color_to_norm_vec4(widget.props.box_shadow_color),
						box_shadow_radius: widget.props.box_shadow_radius,
						box_shadow_offset: widget.props.box_shadow_offset,
						draw_offset: widget.props.draw_offset,
						padding: widget.props.padding.as_vec4(),
						rotation: widget.props.rotation,
						scroll_pos: widget.scroll_pos_target,
						solved_rel_pos,
						solved_size: widget.solved_rect.size,
					})
				});

				let mut request_next_frame = false;

				if let Some(anim_pos_curve) = widget.props.anim_pos_curve {
					if anim_flags.has(Af::SOLVED_REL_POS) {
						let (solved_rel_pos, force) =
							(anim_state.solved_rel_pos).update(dt, solved_rel_pos, &anim_pos_curve);
						widget.solved_rect.pos = (parent_solved_pos - parent_scroll_pos) + solved_rel_pos.round();
						widget.rel_pos = solved_rel_pos.round();
						request_next_frame |= force.abs().max_element() > PX_EPSILON;
					}

					if anim_flags.has(Af::SOLVED_SIZE) {
						let (solved_size, force) =
							anim_state
								.solved_size
								.update(dt, widget.solved_rect.size, &anim_pos_curve);
						widget.solved_rect.size = solved_size.round();
						request_next_frame |= force.abs().max_element() > PX_EPSILON;
					}

					if anim_flags.has(Af::SCROLL_POS) && widget.is_scrolling_mouse {
						if !widget.was_scrolling_mouse {
							if widget.props.flags.has(Wf::SCROLLABLE_X) {
								anim_state.scroll_pos_x.reset_state(prev_scroll_pos.x);
							}
							if widget.props.flags.has(Wf::SCROLLABLE_Y) {
								anim_state.scroll_pos_y.reset_state(prev_scroll_pos.y);
							}
						}

						let mut force = Vec2::ZERO;
						if widget.props.flags.has(Wf::SCROLLABLE_X) {
							let (scroll_pos_x, force_x) =
								(anim_state.scroll_pos_x).update(dt, widget.scroll_pos_target.x, &anim_pos_curve);
							widget.scroll_pos.x = scroll_pos_x.round();
							force.x = force_x;
						}
						if widget.props.flags.has(Wf::SCROLLABLE_Y) {
							let (scroll_pos_y, force_y) =
								(anim_state.scroll_pos_y).update(dt, widget.scroll_pos_target.y, &anim_pos_curve);
							widget.scroll_pos.y = scroll_pos_y.round();
							force.y = force_y;
						}

						request_next_frame |= force.abs().max_element() > PX_EPSILON;
					}

					// Below we override props of the widget. This is fine because the API is
					// designed so that they get rewritten every time we rebuild the widget tree.
					if anim_flags.has_one_of(Af::POS_RARE) {
						if anim_flags.has(Af::BORDER_WIDTH) {
							let (border_width, force) =
								(anim_state.border_width).update(dt, widget.props.border_width, &anim_pos_curve);
							widget.props.border_width = border_width;
							request_next_frame |= force.abs().max_element() > PX_EPSILON;
						}

						if anim_flags.has(Af::BORDER_RADIUS) {
							let (border_radius, force) =
								(anim_state.border_radius).update(dt, widget.props.border_radius, &anim_pos_curve);
							widget.props.border_radius = border_radius;
							request_next_frame |= force.abs().max_element() > PX_EPSILON;
						}

						if anim_flags.has(Af::BOX_SHADOW_RADIUS) {
							let (box_shadow_radius, force) = (anim_state.box_shadow_radius).update(
								dt,
								widget.props.box_shadow_radius,
								&anim_pos_curve,
							);
							widget.props.box_shadow_radius = box_shadow_radius;
							request_next_frame |= force.abs() > PX_EPSILON;
						}

						if anim_flags.has(Af::BOX_SHADOW_OFFSET) {
							let (box_shadow_offset, force) = (anim_state.box_shadow_offset).update(
								dt,
								widget.props.box_shadow_offset,
								&anim_pos_curve,
							);
							widget.props.box_shadow_offset = box_shadow_offset;
							request_next_frame |= force.abs().max_element() > PX_EPSILON;
						}

						if anim_flags.has(Af::DRAW_OFFSET) {
							let (draw_offset, force) =
								(anim_state.draw_offset).update(dt, widget.props.draw_offset, &anim_pos_curve);
							widget.props.draw_offset = draw_offset;
							request_next_frame |= force.abs().max_element() > PX_EPSILON;
						}

						if anim_flags.has(Af::PADDING) {
							let (padding, force) =
								(anim_state.padding).update(dt, widget.props.padding.as_vec4(), &anim_pos_curve);
							widget.props.padding = WidgetPadding::from_vec4(padding);
							request_next_frame |= force.abs().max_element() > PX_EPSILON;
						}

						if anim_flags.has(Af::ROTATION) {
							let (rotation, force) =
								(anim_state.rotation).update(dt, widget.props.rotation, &anim_pos_curve);
							widget.props.rotation = rotation;
							request_next_frame |= force.abs() > PX_EPSILON;
						}
					}
				}

				if let Some(anim_col_curve) = widget.props.anim_col_curve {
					if anim_flags.has(Af::COLOR) {
						let (color, force) =
							(anim_state.color).update(dt, color_to_norm_vec4(widget.props.color), &anim_col_curve);
						widget.props.color = norm_vec4_to_color(color);
						request_next_frame |= force.abs().max_element() > PX_EPSILON;
					}
					if anim_flags.has(Af::BORDER_COLOR) {
						let (border_color, force) = (anim_state.border_color).update(
							dt,
							color_to_norm_vec4(widget.props.border_color),
							&anim_col_curve,
						);
						widget.props.border_color = norm_vec4_to_color(border_color);
						request_next_frame |= force.abs().max_element() > PX_EPSILON;
					}
					if anim_flags.has(Af::BOX_SHADOW_COLOR) {
						let (box_shadow_color, force) = (anim_state.box_shadow_color).update(
							dt,
							color_to_norm_vec4(widget.props.box_shadow_color),
							&anim_col_curve,
						);
						widget.props.box_shadow_color = norm_vec4_to_color(box_shadow_color);
						request_next_frame |= force.abs().max_element() > PX_EPSILON;
					}
				}

				self.maybe_request_next_frame(request_next_frame);
			}

			let widget = &mut self.widgets[wid];

			current_solved_rect = widget.solved_rect;
			inner_size = widget.inner_size;
			origin = widget.props.origin;
			layout = widget.props.layout;
			padding = widget.props.padding;
			scroll_pos = widget.scroll_pos.round();
		};

		match layout {
			WidgetLayout::Stacked => {
				let inner_solved_rect = WidgetRect {
					pos: current_solved_rect.pos + vec2(padding.l, padding.t) - scroll_pos,
					size: current_solved_rect.size - padding.sum_hv(),
				};

				// Stop scroll at the edges
				if self.widgets[wid].props.flags.has_one_of(Wf::SCROLLABLE_X | Wf::SCROLLABLE_Y) {
					self.widgets[wid].clamp_scroll_pos_target_default();
				};

				let mut child_id = self.widgets[wid].first_child;
				while let Some(child) = child_id {
					self.solve_pos_rec(child, inner_solved_rect, current_solved_rect.pos, scroll_pos);
					child_id = self.widgets[child].next;
				}
			}
			WidgetLayout::Flex { direction, gap, wrap } => {
				let inner_solved_rect = WidgetRect {
					pos: current_solved_rect.pos + vec2(padding.l, padding.t),
					size: current_solved_rect.size - padding.sum_hv(),
				};

				let diraxis = Axis::from_flex_direction(direction);

				let mut pos_offset = inner_solved_rect.pos;
				pos_offset += diraxis.as_vec2() * origin.as_vec2() * (inner_solved_rect.size - inner_size);

				// Stop scroll at the edges
				let widget = &self.widgets[wid];
				if widget.props.flags.has_one_of(Wf::SCROLLABLE_X | Wf::SCROLLABLE_Y) {
					let scroll_len = widget.inner_size + widget.props.padding.sum_hv() - widget.solved_rect.size;
					let scroll_len = scroll_len.max(Vec2::ZERO);

					let scroll_start;
					let scroll_end;
					if let Some(scroll_target) = widget.scroll_target {
						let mut pre_target_scroll_offset = Vec2::ZERO;

						let mut child_id = widget.first_child;
						while let Some(child) = child_id {
							if child == scroll_target {
								break;
							}

							let child = &self.widgets[child];

							pre_target_scroll_offset += diraxis.as_vec2() * (child.solved_rect.size + gap);
							child_id = child.next;
						}

						pos_offset -= pre_target_scroll_offset;

						scroll_start = -pre_target_scroll_offset;
						scroll_end = scroll_start + scroll_len;
					} else {
						scroll_start = Vec2::ZERO - origin.as_vec2() * scroll_len;
						scroll_end = scroll_len + scroll_start;
					}

					self.widgets[wid].clamp_scroll_pos_target(scroll_start, scroll_end);
				}

				if wrap {
					pos_offset -= scroll_pos;

					let mut max_otho_size_on_line = 0.0;

					let mut child_id = self.widgets[wid].first_child;
					while let Some(child) = child_id {
						let child_size;
						let child_next;
						{
							let child = &self.widgets[child];
							child_size = child.solved_rect.size;
							child_next = child.next;
						}

						if diraxis.vec2(&(pos_offset - inner_solved_rect.pos + child_size))
							> diraxis.vec2(&inner_solved_rect.size)
						{
							*diraxis.vec2_mut(&mut pos_offset) = diraxis.vec2(&inner_solved_rect.pos);
							*diraxis.inv().vec2_mut(&mut pos_offset) += max_otho_size_on_line + gap;
							max_otho_size_on_line = 0.0;
						}

						let inner_size = match diraxis {
							Axis::X => vec2(child_size.x, inner_solved_rect.size.y),
							Axis::Y => vec2(inner_solved_rect.size.x, child_size.y),
						};

						let inner_solved_rect = WidgetRect {
							pos: pos_offset,
							size: inner_size,
						};

						self.solve_pos_rec(child, inner_solved_rect, current_solved_rect.pos, scroll_pos);

						let child_parll_size = diraxis.vec2(&child_size);
						let child_ortho_size = diraxis.inv().vec2(&child_size);
						max_otho_size_on_line = max_otho_size_on_line.max(child_ortho_size);

						*diraxis.vec2_mut(&mut pos_offset) += child_parll_size + gap;

						child_id = child_next;
					}
				} else {
					pos_offset -= scroll_pos;

					let widget = &self.widgets[wid];
					let mut child_id = widget.first_child;
					while let Some(child) = child_id {
						let child_size;
						let child_next;
						{
							let child = &self.widgets[child];
							child_size = child.solved_rect.size;
							child_next = child.next;
						}

						let inner_size = match diraxis {
							Axis::X => vec2(child_size.x, inner_solved_rect.size.y),
							Axis::Y => vec2(inner_solved_rect.size.x, child_size.y),
						};

						let inner_solved_rect = WidgetRect {
							pos: pos_offset,
							size: inner_size,
						};

						self.solve_pos_rec(child, inner_solved_rect, current_solved_rect.pos, scroll_pos);
						*diraxis.vec2_mut(&mut pos_offset) += diraxis.vec2(&child_size) + gap;
						child_id = child_next;
					}
				}
			}
			WidgetLayout::Table { direction, stride, gap } => {
				let inner_solved_rect = WidgetRect {
					pos: current_solved_rect.pos + vec2(padding.l, padding.t) - scroll_pos,
					size: current_solved_rect.size - padding.sum_hv(),
				};

				// Stop scroll at the edges
				if self.widgets[wid].props.flags.has_one_of(Wf::SCROLLABLE_X | Wf::SCROLLABLE_Y) {
					self.widgets[wid].clamp_scroll_pos_target_default();
				};

				let axis = Axis::from_flex_direction(direction);

				let stride = stride as usize;

				let widget = &self.widgets[wid];

				let mut col_sizes = vec![0_f32; stride];
				let mut row_sizes = vec![0_f32; (widget.children_count as usize).div_ceil(stride)];

				let mut i = 0;
				let mut child_id = widget.first_child;
				while let Some(child) = child_id {
					let child = &self.widgets[child];

					let x = i % stride;
					let y = i / stride;

					col_sizes[x] = col_sizes[x].max(axis.vec2(&child.solved_min_size));
					row_sizes[y] = row_sizes[y].max(axis.inv().vec2(&child.solved_min_size));
					child_id = child.next;
					i += 1;
				}

				let mut offset_acc = Vec2::ZERO;

				let mut i = 0;
				let mut child_id = self.widgets[wid].first_child;
				while let Some(child) = child_id {
					let x = i % stride;
					let y = i / stride;

					let mut inner_size = Vec2::ZERO;
					*axis.vec2_mut(&mut inner_size) = col_sizes[x];
					*axis.inv().vec2_mut(&mut inner_size) = row_sizes[y];

					let inner_solved_rect = WidgetRect {
						pos: inner_solved_rect.pos + offset_acc,
						size: inner_size,
					};

					self.solve_pos_rec(child, inner_solved_rect, current_solved_rect.pos, scroll_pos);

					child_id = self.widgets[child].next;

					*axis.vec2_mut(&mut offset_acc) += col_sizes[x] + axis.vec2(&gap);

					i += 1;
					if i % stride == 0 {
						*axis.vec2_mut(&mut offset_acc) = 0.0;
						*axis.inv().vec2_mut(&mut offset_acc) += row_sizes[y] + axis.inv().vec2(&gap);
					}
				}
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use frienderer::glam::vec2;

	use crate::EmptyPlatformInteractions;
	use crate::prelude::{FILL, HUG_ROUND};
	use crate::wk;
	use crate::{UiContext, Widget, WidgetFlags as Wf, WidgetRect};

	#[test]
	fn ui_layout_first_computation_nested_fills() {
		let viewport = vec2(100.0, 100.0);
		let mut ui = UiContext::new(Box::new(EmptyPlatformInteractions), 1.0, viewport);

		ui.start_frame();

		// define widget tree

		let child_a;
		let child_b;

		let container = ui.build_widget(wk!()).size_fill().pad_all(20.0).flex_row(10.0).build();
		{
			child_a = ui.build_widget(wk!()).size_fill().build();
			ui.add_child(container, child_a);

			child_b = ui.build_widget(wk!()).size_fill().build();
			ui.add_child(container, child_b);
		}

		// solve layout

		ui.solve_layout(1.0);
		ui.end_frame();

		// check solved rects

		let container_sr = ui.widgets[container.id()].solved_rect();
		let child_a_sr = ui.widgets[child_a.id()].solved_rect();
		let child_b_sr = ui.widgets[child_b.id()].solved_rect();

		dbg!(container_sr, child_a_sr, child_b_sr);
		assert_eq!(container_sr, WidgetRect::xywh(0.0, 0.0, 100.0, 100.0));
		assert_eq!(child_a_sr, WidgetRect::xywh(20.0, 20.0, 25.0, 60.0));
		assert_eq!(child_b_sr, WidgetRect::xywh(55.0, 20.0, 25.0, 60.0));
	}

	#[test]
	fn ui_layout_first_computation_nested_hugs() {
		let viewport = vec2(100.0, 100.0);
		let mut ui = UiContext::new(Box::new(EmptyPlatformInteractions), 1.0, viewport);

		ui.start_frame();

		// define widget tree

		let child_a;
		let child_b;

		let container = ui.build_widget(wk!()).size_hug().pad_all(20.0).flex_row(10.0).build();
		{
			child_a = ui.build_widget(wk!()).size_hug().build();
			{
				let subchild = ui.build_widget(wk!()).size_fixed(20.0, 20.0).build();
				ui.add_child(child_a, subchild);
			}
			ui.add_child(container, child_a);

			child_b = ui.build_widget(wk!()).size_hug().build();
			{
				let subchild = ui.build_widget(wk!()).size_fixed(20.0, 20.0).build();
				ui.add_child(child_b, subchild);
			}
			ui.add_child(container, child_b);
		}

		// solve layout

		ui.solve_layout(1.0);
		ui.end_frame();

		// check solved rects

		let container_sr = ui.widgets[container.id()].solved_rect();
		let child_a_sr = ui.widgets[child_a.id()].solved_rect();
		let child_b_sr = ui.widgets[child_b.id()].solved_rect();

		dbg!(container_sr, child_a_sr, child_b_sr);
		assert_eq!(container_sr, WidgetRect::xywh(0.0, 0.0, 90.0, 60.0));
		assert_eq!(child_a_sr, WidgetRect::xywh(20.0, 20.0, 20.0, 20.0));
		assert_eq!(child_b_sr, WidgetRect::xywh(50.0, 20.0, 20.0, 20.0));
	}

	#[test]
	fn ui_layout_wrapped_rows_hug_every_line() {
		let mut ui = UiContext::new(Box::new(EmptyPlatformInteractions), 1.0, vec2(100.0, 300.0));
		ui.start_frame();

		let column = ui.build_widget(wk!()).size_fill().flex_col(0.0).build();
		let row = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.pad_all(5.0)
			.flex_row_wrap(10.0)
			.build();
		for i in 0..5 {
			let child = ui.build_widget(wk!(i)).size_fixed(40.0, 20.0).build();
			ui.add_child(row, child);
		}
		ui.add_child(column, row);
		let below = ui.build_widget(wk!()).size_fixed(10.0, 10.0).build();
		ui.add_child(column, below);

		ui.solve_layout(1.0);
		ui.end_frame();

		// Two fit next to each other, so there are three lines.
		assert_eq!(
			ui.widgets[row.id()].solved_rect(),
			WidgetRect::xywh(0.0, 0.0, 100.0, 90.0)
		);
		assert_eq!(
			ui.widgets[below.id()].solved_rect(),
			WidgetRect::xywh(0.0, 90.0, 10.0, 10.0)
		);
	}

	#[test]
	fn ui_lists_of_widgets_end_after_a_new_order() {
		let mut ui = UiContext::new(Box::new(EmptyPlatformInteractions), 1.0, vec2(100.0, 100.0));

		// The one that was first comes last in the next frame, like when a menu goes away and another one opens.
		for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2]] {
			ui.start_frame();
			let column = ui.build_widget(wk!()).size_fill().flex_col(0.0).build();
			let mut ids = Vec::new();
			for i in order {
				let flags = Wf::FOCUSABLE | Wf::DRAW_TEXT | Wf::SELECTABLE;
				let child = ui.build_widget(wk!(i)).flags(flags).size_fixed(10.0, 10.0).build();
				ui.add_child(column, child);
				ids.push(child.id());
			}
			ui.solve_layout(1.0);
			ui.react();

			for next in [|w: &Widget| w.focus_next, |w: &Widget| w.selectable_text_next] {
				let list = std::iter::successors(Some(ids[0]), |id| next(&ui.widgets[*id]));
				assert_eq!(list.take(10).collect::<Vec<_>>(), ids);
			}
			ui.end_frame();
		}
	}
}
