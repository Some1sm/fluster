use std::cell::Cell;

use crate::{UiContext, WidgetBuilder, WidgetKey, WidgetReaction, prelude::Af, wk};

/// State of a virtual scroll view.
/// See [`UiContext::virtual_scroll_view`].
pub struct VirtualScrollViewState {
	/// Number of total elements that can be scrolled through.
	pub total_count: usize,
	/// Number of elements rendered in a frame.
	///
	/// Note: This is different from the number of *visible* elements, which depends on the height of the scroll view container.
	pub display_count: usize,
	/// Index of the first element to render in a frame.
	///
	/// The elements rendered go from `target_index` to `target_index + display_count - 1`.
	pub target_index: usize,
	/// Flex gap of the scroll view in pixels.
	pub gap: f32,

	visible_elems_count: usize,
	has_jumped_up: bool,
	has_jumped_down: bool,
}

impl VirtualScrollViewState {
	pub const fn new(total_count: usize, display_count: usize, target_index: usize, gap: f32) -> Self {
		assert!(
			display_count >= 30,
			"The display count of the virtual scroll view should be at least 30 elements"
		);

		Self {
			total_count,
			display_count,
			target_index,
			gap,
			visible_elems_count: 0,
			has_jumped_up: false,
			has_jumped_down: false,
		}
	}

	/// Number of elements that are visible on screen in the current frame.
	pub const fn visible_elems_count(&self) -> usize {
		self.visible_elems_count
	}

	/// Whether the scroll view has jumped up a chunk of elements during this frame (the `target_index` has decreased).
	pub const fn has_jumped_up(&self) -> bool {
		self.has_jumped_up
	}

	/// Whether the scroll view has jumped down a chunk of elements during this frame (the `target_index` has increased).
	pub const fn has_jumped_down(&self) -> bool {
		self.has_jumped_down
	}
}

impl UiContext {
	/// A scroll view that can scroll through an infinite list of arbitrarily sized elements without rendering all of them at the same time.
	///
	/// # Example
	///
	/// ```
	/// use std::cell::RefCell;
	/// use frienderer::glam::Vec4;
	/// use uing::{UiContext, TextProps, WidgetKey, WidgetReaction, wk};
	/// use uing::components::{VirtualScrollViewState, ToggleSwitchColors};
	/// use uing::prelude::{FILL, HUG_ROUND};
	///
	/// struct TodoItem {
	///     pub done: bool,
	///     pub task: String,
	/// }
	///
	/// // Just imagine that you have 69420727 things to do...
	/// fn enormous_todo_list(ui: &mut UiContext, state: &mut [TodoItem], key: WidgetKey) -> WidgetReaction {
	///     // We don't need to share this state with the app, so we can make it local to the component.
	///     let vsv_state = ui.use_state(key, || {
	///         RefCell::new(VirtualScrollViewState::new(state.len(), 100, 0, 2.0))
	///     });
	///     let mut vsv_state = vsv_state.borrow_mut();
	///
	///     // The number of items might've changed between redraws, so let's make sure it gets updated.
	///     vsv_state.total_count = state.len();
	///
	///     let task_number_props = TextProps::default_sans(14.0).multiline();
	///     let task_text_props = TextProps::default_sans(14.0).multiline();
	///
	///     ui.virtual_scroll_view(key, |p| p.color(0x000000ff), &mut vsv_state, |ui, key| {
	///         let index = key.discriminator() as usize;
	///         let line = (ui.build_widget(key))
	///             .border(0xffffffff, Vec4::ONE, Vec4::ZERO)
	///             .flex_row(8.0)
	///             .pad_all(8.0)
	///             .size_wh(FILL, HUG_ROUND)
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
	///             let done = ui.toggle_switch(wk!([key]), toggle_switch_colors, &mut state[index].done);
	///             ui.add_child(line, done);
	///
	///             // Task description
	///             let text = ui.text(wk!([key]), &state[index].task, &task_text_props).build();
	///             ui.add_child(line, text);
	///         }
	///         Some(line)
	///     })
	/// }
	/// ```
	pub fn virtual_scroll_view(
		&mut self,
		container_key: WidgetKey,
		container_props_f: impl for<'a> FnOnce(WidgetBuilder<'a>) -> WidgetBuilder<'a>,
		vsv: &mut VirtualScrollViewState,
		mut create_elem: impl FnMut(&mut UiContext, WidgetKey) -> Option<WidgetReaction>,
	) -> WidgetReaction {
		let container = container_props_f(self.build_widget(container_key))
			.size_fill()
			.flex_col(vsv.gap)
			.clip_content()
			.scrollable()
			.build();

		struct ScrollTargetState {
			pub target_index: Cell<usize>,
		}

		let wstate = self.use_state(container_key, || ScrollTargetState {
			target_index: Cell::new(vsv.target_index),
		});
		let curr_scroll_target_state = wstate.target_index.get();
		let container_rect = self.widgets[container.id()].solved_rect;

		vsv.visible_elems_count = 0;
		let mut should_go_to_prev = false;
		let mut should_go_to_next = false;
		let mut prev_elem_height = 0.0;
		let mut height_to_offset = 0.0;
		for i in vsv.target_index..(vsv.target_index + vsv.display_count).min(vsv.total_count) {
			let key = wk!([container_key], i);
			let is_scroll_target = i == curr_scroll_target_state;

			let elem = create_elem(self, key);
			let Some(elem) = elem else {
				continue;
			};

			let elem_widget = &self.widgets[elem.id()];
			let elem_rect = elem_widget.solved_rect();

			if elem_rect.pos.y + elem_rect.size.y >= container_rect.pos.y
				&& elem_rect.pos.y < container_rect.pos.y + container_rect.size.y
			{
				vsv.visible_elems_count += 1;
			}

			if i + 1 == curr_scroll_target_state {
				prev_elem_height = elem_rect.size.y;
			}

			if is_scroll_target {
				let container_widget = &mut self.widgets[container.id()];
				container_widget.scroll_target = Some(elem.id());

				let real_rel_pos = elem_rect.pos - container_widget.solved_rect().pos;

				if real_rel_pos.y < 0.0 {
					height_to_offset = elem_rect.size.y + vsv.gap;

					container_widget.scroll_pos.y -= height_to_offset;
					container_widget.scroll_pos_start.y -= height_to_offset;
					container_widget.scroll_pos_target.y -= height_to_offset;

					let container_key_hash = container_widget.key.hash();
					if let Some(anim_state) = self.anim_states.get_mut(&container_key_hash) {
						anim_state.scroll_pos_y.prev_x -= height_to_offset;
						anim_state.scroll_pos_y.y -= height_to_offset;
					}

					should_go_to_next = true;
					self.request_next_frame();
				} else if real_rel_pos.y > container_widget.solved_rect().size.y {
					height_to_offset = prev_elem_height + vsv.gap;

					container_widget.scroll_pos.y += height_to_offset;
					container_widget.scroll_pos_start.y += height_to_offset;
					container_widget.scroll_pos_target.y += height_to_offset;

					let container_key_hash = container_widget.key.hash();
					if let Some(anim_state) = self.anim_states.get_mut(&container_key_hash) {
						anim_state.scroll_pos_y.prev_x += height_to_offset;
						anim_state.scroll_pos_y.y += height_to_offset;
					}

					should_go_to_prev = true;
					self.request_next_frame();
				}
			}

			self.add_child(container, elem);
		}

		if should_go_to_next {
			let container_widget = &self.widgets[container.id()];
			let target = container_widget.scroll_target.and_then(|w| self.widgets[w].next);

			let container_widget = &mut self.widgets[container.id()];
			if let Some(target) = target {
				container_widget.scroll_target = Some(target);
				wstate.target_index.set(curr_scroll_target_state.saturating_add(1));
			}

			let mut child_id = container_widget.first_child;
			while let Some(child) = child_id {
				let child_key_hash;
				{
					let child_widget = &self.widgets[child];
					child_key_hash = child_widget.key.hash();
					child_id = child_widget.next;

					if !child_widget.props.anim_flags.has(Af::SOLVED_REL_POS) {
						continue;
					}
				}

				if let Some(anim_state) = self.anim_states.get_mut(&child_key_hash) {
					anim_state.solved_rel_pos.prev_x.y -= height_to_offset;
					anim_state.solved_rel_pos.y.y -= height_to_offset;
				}
			}
		} else if should_go_to_prev {
			let container_widget = &self.widgets[container.id()];
			let target = container_widget.scroll_target.and_then(|w| self.widgets[w].prev);

			let container_widget = &mut self.widgets[container.id()];
			if let Some(target) = target {
				container_widget.scroll_target = Some(target);
				wstate.target_index.set(curr_scroll_target_state.saturating_sub(1));
			}

			let mut child_id = container_widget.first_child;
			while let Some(child) = child_id {
				let child_key_hash;
				{
					let child_widget = &self.widgets[child];
					child_key_hash = child_widget.key.hash();
					child_id = child_widget.next;

					if !child_widget.props.anim_flags.has(Af::SOLVED_REL_POS) {
						continue;
					}
				}

				if let Some(anim_state) = self.anim_states.get_mut(&child_key_hash) {
					anim_state.solved_rel_pos.prev_x.y += height_to_offset;
					anim_state.solved_rel_pos.y.y += height_to_offset;
				}
			}
		}

		const JUMP_STEPS: usize = 10;
		let jump_triggering_edge_count = (vsv.visible_elems_count + 4).max(10);
		let index_after = vsv.display_count - (wstate.target_index.get() - vsv.target_index);
		if index_after <= jump_triggering_edge_count && vsv.target_index + vsv.display_count < vsv.total_count {
			vsv.has_jumped_down = true;
			vsv.target_index = (vsv.target_index + JUMP_STEPS).min(vsv.total_count - vsv.display_count);
		} else if (wstate.target_index.get() - vsv.target_index) < jump_triggering_edge_count && vsv.target_index > 0 {
			vsv.has_jumped_up = true;
			vsv.target_index = vsv.target_index.saturating_sub(JUMP_STEPS);
		} else {
			vsv.has_jumped_down = false;
			vsv.has_jumped_up = false;
		}

		container
	}
}
