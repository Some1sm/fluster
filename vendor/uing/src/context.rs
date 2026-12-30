// This module shouldn't even exist, but rustdoc reads impls of child modules
// before impls in the parent module, and that wasn't an intuitive order.

use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use arboard::Clipboard;
use cursor_icon::CursorIcon;
use frienderer::glam::{UVec2, Vec2, Vec2Swizzles, Vec4, dvec2, uvec2, vec2};
use frienderer::parley::fontique::{Blob, FontInfoOverride};
use frienderer::parley::{
	self, Affinity, FontContext, FontFamily, FontStyle, FontWeight, Selection, StyleProperty,
};
use rustc_hash::{FxHashMap, FxHasher};

use frienderer::{
	Color, DebugStrip, DebugStripId, DebugStripKind, DebugStripVertex, DrawCommand, HyperQuad, RawImage, Renderer,
	TextContext, TextLayout, TextureHandle,
};

use crate::anime::{AnimFlags, AnimSodProps, AnimState, PX_EPSILON, SecondOrderDynamics};
use crate::prelude::Wf;
use crate::state::UnitedStates;
use crate::theme::forgejo_dark;
use crate::widget_tree::{WidgetTree, ZIndexEnclosure};
use crate::windowing::MouseButton;
#[cfg(feature = "inspector")]
use crate::{InspectorOpenState, InspectorState};
use crate::{Mouse, PlatformInteractions, Re, ReactionEvents, StableIshPerfCounter, TextInputState, wk};
use crate::{TextInputAction, widget::*};

pub(crate) const DEBUG_HIGHLIGHT_COLOR: u32 = 0x3eaeff00;

/// Central struct representing a UI for a single window. You call methods from
/// this context to build your interface and construct UI state.
/// See [the top-level documentation](crate) for a widget component example.
///
/// # How to integrate the context with a windowing library
///
/// You need to hook the following functions to specific events:
/// - [`UiContext::on_mouse_button`] when a mouse button event occurs,
/// - [`UiContext::on_mouse_wheel`] when a mouse wheel or touch scrolling event occurs,
/// - [`UiContext::on_cursor_moved`] when the mouse cursor moves,
/// - [`UiContext::on_text_input_action`] when receiving keyboard or IME events,
/// - [`UiContext::on_modifiers_changed`] when receiving key modifiers updates (Ctrl, Shift, etc.).
///
/// ## Structure of a single frame
///
/// Upon a request to redraw the interface, a single frame of UI typically looks like this:
/// ```
/// use frienderer::glam::Vec2;
///
/// use uing::{UiContext, WidgetReaction};
/// use frienderer::Renderer;
///
/// struct MyAppState {
///     // ...
/// }
///
/// struct MyApp {
///     // ...
///     ui: UiContext,
///     state: MyAppState,
/// }
///
/// impl MyApp {
///     // actual interface code
///     fn my_interface(state: &mut MyAppState, ui: &mut UiContext, renderer: &mut Renderer) -> WidgetReaction {
///         // ...
///         unimplemented!()
///     }
///
///     fn on_redraw_requested(&mut self, renderer: &mut Renderer, viewport: Vec2, scale_factor: f32) {
///         self.ui.start_frame();
///         {
///             // resize interface (optional, can be done only on resize event)
///             self.ui.resize(viewport);
///
///             // build widgets
///             let state = &mut self.state;
///             self.ui.build_interface(renderer, |ui, renderer| Self::my_interface(state, ui, renderer));
///
///             // size and position widgets according to layout descriptions
///             self.ui.solve_layout(scale_factor);
///             // solve widget interactions (mouse, keyboard, focus)
///             self.ui.react();
///
///             // go through the widget tree and push draw commands to the renderer
///             self.ui.draw_widgets(renderer, scale_factor);
///             // draw what we just pushed
///             self.ui.make_renderer_draw(renderer);
///         }
///         self.ui.end_frame();
///     }
/// }
/// ```
///
/// See:
/// - [`UiContext::start_frame`]
///   - [`UiContext::resize`]
///   - [`UiContext::build_interface`]
///   - [`UiContext::solve_layout`]
///   - [`UiContext::react`]
///   - [`UiContext::draw_widgets`]
///   - [`UiContext::make_renderer_draw`]
/// - [`UiContext::end_frame`]
pub struct UiContext {
	platform: Box<dyn PlatformInteractions>,
	clipboard: Option<Clipboard>,
	scale_factor: f32,
	curr_cursor_icon: CursorIcon,
	prev_cursor_icon: CursorIcon,
	cursor_icon_on_press: bool,

	mouse: Mouse,
	modifier_super: bool,
	modifier_shift: bool,
	modifier_ctrl: bool,
	modifier_alt: bool,

	/// Whether a widget click should be considered to occur at the start of a button press rather than the end.
	/// See [John Carmack's somewhat popular take on the subject](https://x.com/ID_AA_Carmack/status/1787850053912064005).
	pub act_on_press: bool,
	/// Whether the context is set to always render frames.
	pub always_render: bool,
	/// Whether we want to draw wireframes around widget quads and inner calculations.
	pub debug_wireframes: bool,

	pub widgets: WidgetTree,
	pub(crate) anim_states: FxHashMap<WidgetKeyHash, AnimState>,
	state_store: UnitedStates,
	pub(crate) debug_wireframe_lines: DebugWireframe,
	pub(crate) debug_wireframe_points: DebugWireframe,

	viewport_size: Vec2,
	current_frame: u64,
	request_next_frame: u32,
	last_instant: Instant,
	dt: f32,

	mouse_moved_during_press: bool,
	curr_debug_hovered: Option<(u64, WidgetId)>,
	curr_held_widget: Option<(WidgetRect, WidgetId)>,

	// Intrusive linked list to keep track of widgets that can focus.
	// Is reset every frame.
	focus_first: Option<WidgetId>,
	focus_last: Option<WidgetId>,

	// Persistent index into the focus list.
	focus_current: Option<WidgetId>,
	focus_pressed: (bool, bool),
	had_focus_before_frame: bool,
	/// Whether something got the focus since the mouse was pressed. Letting go doesn't take it away then.
	got_focus_since_press: bool,

	// Intrusive linked list to keep track of selectable text elements.
	// Is reset every frame.
	selectable_text_first: Option<WidgetId>,
	selectable_text_last: Option<WidgetId>,
	global_selection: Option<((WidgetId, Vec2), (WidgetId, Vec2))>,
	global_selection_modified_this_frame: bool,
	selections: FxHashMap<WidgetId, Selection>,
	selected_text: String,

	pub(crate) text_context: TextContext,
	pub(crate) text_layouts: FxHashMap<WidgetTextKey, TextLayoutState>,
	pub(crate) text_inputs: FxHashMap<WidgetKeyHash, TextInputState>,
	/// Whether text was edited in this frame
	is_editing_text: bool,

	pub(crate) image_sizes: FxHashMap<TextureHandle, UVec2>,

	// Colors used globally by the UI context.
	pub color_focus: Color,
	pub color_text_select: Color,
	pub color_text_cursor: Color,

	/// State of this context's widget inspector. The field is public so that
	/// you can insert your own pages into it by pushing to
	/// [`InspectorState::custom_pages`].
	#[cfg(feature = "inspector")]
	pub inspector: InspectorState,
	#[cfg(feature = "inspector")]
	pub(crate) widget_debug_selection_level: u32,
	#[cfg(feature = "inspector")]
	pub(crate) widget_debug_selection_sod_props: AnimSodProps,
	#[cfg(feature = "inspector")]
	pub(crate) widget_debug_selection_rect_sod: SecondOrderDynamics<Vec4>,
	#[cfg(feature = "inspector")]
	pub(crate) widget_debug_selection_padding_sod: SecondOrderDynamics<Vec4>,

	// profiling data
	pub(crate) app_perf_counter: StableIshPerfCounter,
	pub(crate) ui_perf_counter: StableIshPerfCounter,
	pub(crate) render_cmds_perf_counter: StableIshPerfCounter,
	last_quadlas_texture_size: u32,

	// When this is true, we clear the glyph atlas on that frame.
	clear_glyph_atlas: bool,
	// When this is true, we reset the widget tree.
	reset_widget_tree: bool,
}

impl UiContext {
	/// Create a new `UiContext`.
	///
	/// It is supposed to be created only after spawning the corresonding window,
	/// which is where you would get the `scale_factor` (screen DPI) and initial
	/// `viewport_size`.
	///
	/// Note that the scale factor doesn't need to be the screen DPI, it can be
	/// larger ― that way you can make the UI look bigger or smaller.
	pub fn new(mut platform: Box<dyn PlatformInteractions>, scale_factor: f32, viewport_size: Vec2) -> Self {
		let mut text_context = TextContext::new(scale_factor, FontContext::new());
		let (font_context, _) = text_context.contexts_mut();
		let uing_icons = Blob::new(Arc::new(include_bytes!("../assets/uing-icons.ttf")));
		font_context.collection.register_fonts(
			uing_icons,
			Some(FontInfoOverride {
				family_name: Some("uing-icons"),
				width: None,
				style: None,
				weight: None,
				axes: None,
			}),
		);

		platform.change_cursor(CursorIcon::Default);

		let clipboard = match Clipboard::new() {
			Ok(clipboard) => Some(clipboard),
			Err(e) => {
				tracing::error!("Error trying to instantiate clipboard feature: {e}");
				None
			}
		};

		Self {
			platform,
			clipboard,
			scale_factor,
			curr_cursor_icon: CursorIcon::Default,
			prev_cursor_icon: CursorIcon::Default,
			cursor_icon_on_press: false,

			mouse: Mouse::default(),
			modifier_super: false,
			modifier_shift: false,
			modifier_ctrl: false,
			modifier_alt: false,

			act_on_press: false,
			always_render: false,
			debug_wireframes: false,

			widgets: WidgetTree::new(),
			anim_states: FxHashMap::default(),
			state_store: UnitedStates::default(),
			debug_wireframe_lines: DebugWireframe::default(),
			debug_wireframe_points: DebugWireframe::default(),

			viewport_size,
			current_frame: 0,
			request_next_frame: 3,
			last_instant: Instant::now(),
			dt: 1.0 / 60.0,

			mouse_moved_during_press: false,
			curr_debug_hovered: None,
			curr_held_widget: None,

			focus_first: None,
			focus_last: None,

			selectable_text_first: None,
			selectable_text_last: None,
			global_selection: None,
			global_selection_modified_this_frame: false,
			selections: FxHashMap::default(),
			selected_text: String::new(),

			focus_current: None,
			focus_pressed: (false, false),
			had_focus_before_frame: false,
			got_focus_since_press: false,

			text_context,
			text_layouts: FxHashMap::default(),
			text_inputs: FxHashMap::default(),
			is_editing_text: false,

			image_sizes: FxHashMap::default(),

			color_focus: DEBUG_HIGHLIGHT_COLOR | 0xff,
			color_text_select: DEBUG_HIGHLIGHT_COLOR | 0xff,
			color_text_cursor: 0xffffffcc,

			#[cfg(feature = "inspector")]
			inspector: InspectorState::new_down(),
			#[cfg(feature = "inspector")]
			widget_debug_selection_level: 0,
			#[cfg(feature = "inspector")]
			widget_debug_selection_sod_props: AnimSodProps::new(10.0, 1.0, 0.0),
			#[cfg(feature = "inspector")]
			widget_debug_selection_rect_sod: SecondOrderDynamics::default(),
			#[cfg(feature = "inspector")]
			widget_debug_selection_padding_sod: SecondOrderDynamics::default(),

			app_perf_counter: StableIshPerfCounter::new("App", 64),
			ui_perf_counter: StableIshPerfCounter::new("UI", 64),
			render_cmds_perf_counter: StableIshPerfCounter::new("Rendering", 64),
			last_quadlas_texture_size: 0,

			clear_glyph_atlas: false,
			reset_widget_tree: false,
		}
	}

	/// Start a UI frame.
	///
	/// You have to call this before everything else during a redraw; see
	/// [*Structure of a Single Frame*](UiContext#structure-of-a-single-frame) for an example.
	pub fn start_frame(&mut self) {
		let now = Instant::now();

		// only update dt if we were not idle last time
		if self.request_next_frame != 0 {
			self.dt = (now - self.last_instant).as_secs_f32();
		}

		self.last_instant = now;

		if self.always_render {
			self.request_next_frame = 727; // WYSI
		} else {
			self.request_next_frame = self.request_next_frame.saturating_sub(1);
		}

		if self.reset_widget_tree {
			self.widgets.clear();
			self.curr_debug_hovered = None;
			self.focus_first = None;
			self.focus_last = None;
			self.focus_current = None;
			self.selectable_text_first = None;
			self.selectable_text_last = None;
			self.reset_widget_tree = false;
		}

		self.prev_cursor_icon = self.curr_cursor_icon;
		self.curr_cursor_icon = CursorIcon::Default;
		self.cursor_icon_on_press = false;

		self.debug_wireframe_lines.buffer.clear();
		self.debug_wireframe_points.buffer.clear();

		self.app_perf_counter.measure_end();
		self.app_perf_counter.measure_start();
		self.ui_perf_counter.measure_start();

		self.focus_first = None;
		self.focus_last = None;
		self.focus_pressed.1 = self.focus_pressed.0;
		self.had_focus_before_frame = self.focus_current.is_some();

		self.selectable_text_first = None;
		self.selectable_text_last = None;
		self.global_selection_modified_this_frame = false;

		self.current_frame += 1;
	}

	/// Updates the viewport size. Call this when the window gets resized.
	/// You can also call it every frame since it is very cheap.
	pub fn resize(&mut self, viewport_size: Vec2) {
		self.viewport_size = viewport_size;
	}

	/// Entry point for building the interface.
	///
	/// You technically don't need this function to build an interface ― you could immediately call
	/// [`UiContext::build_widget`] and the first call of that method in a frame would be your root
	/// widget. The only difference is that this function hooks the context's own widget inspector
	/// (if you activated that feature).
	///
	/// It is meant to be called on every redraw. See
	/// [*Structure of a Single Frame*](UiContext#structure-of-a-single-frame) for an example.
	pub fn build_interface(
		&mut self,
		renderer: &mut Renderer,
		f: impl FnOnce(&mut Self, &mut Renderer) -> WidgetReaction,
	) {
		let root = self.build_widget(wk!()).size_fill().build();
		{
			let interface = (f)(self, renderer);

			#[cfg(not(feature = "inspector"))]
			self.add_child(root, interface);

			#[cfg(feature = "inspector")]
			if self.inspector.open_state() != InspectorOpenState::Closed {
				// evil borrow checker hack, *again*
				let mut inspector = InspectorState::default();
				std::mem::swap(&mut self.inspector, &mut inspector);
				{
					let winspector_overlay = self.build_widget(wk!()).size_fill().build();
					self.add_child(winspector_overlay, interface);

					let winspector = self.inspector(
						"Inspector",
						wk!(),
						1,
						&mut inspector,
						interface.id(),
						winspector_overlay.id(),
						renderer,
					);

					let root_split = self.split(
						&mut inspector.overlay_split,
						wk!(),
						|b| b.size_fill(),
						(forgejo_dark::BG_BORDER, 0x3eaeffff),
					);
					self.add_child(root_split.former, winspector_overlay.id());
					self.add_child(root_split.latter, winspector.id());
					self.add_child(root.id(), root_split.split.id());
				}
				std::mem::swap(&mut self.inspector, &mut inspector);
			} else {
				self.add_child(root, interface);
			}
		}
	}

	/// Solve widget interactions (mouse, keyboard, focus).
	///
	/// Call this right after solving the interface's layout.
	/// See [*Structure of a Single Frame*](UiContext#structure-of-a-single-frame) for an example.
	pub fn react(&mut self) {
		let viewport_rect = WidgetRect {
			pos: Vec2::ZERO,
			size: self.viewport_size,
		};

		// Manage focus and selectable text separately from widget reactions.
		// Since the react traversal goes backwards in the child list now for easier handling of sibling hovers,
		// I just put it as a separate step.
		(self.widgets).depth_first_traverse_forward(WidgetTree::ROOT_WIDGET, |widgets, wid, _level| {
			let flags = widgets[wid].props.flags;

			let is_enabled = !flags.has(Wf::DISABLED);

			if flags.has(Wf::FOCUSABLE) && is_enabled {
				if self.focus_first.is_none() {
					self.focus_first = Some(wid);
				}

				if let Some(prev_focus_last) = self.focus_last.replace(wid) {
					widgets[wid].focus_prev = Some(prev_focus_last);
					// It can still have the one from the last frame, and then the list would go in circles.
					widgets[wid].focus_next = None;
					widgets[prev_focus_last].focus_next = Some(wid);
				} else {
					let widget = &mut widgets[wid];
					widget.focus_prev = None;
					widget.focus_next = None;
				}
			} else {
				let widget = &mut widgets[wid];
				widget.focus_prev = None;
				widget.focus_next = None;
			}

			if flags.has(Wf::DRAW_TEXT | Wf::SELECTABLE) && is_enabled {
				if self.selectable_text_first.is_none() {
					self.selectable_text_first = Some(wid);
				}

				if let Some(prev_focus_last) = self.selectable_text_last.replace(wid) {
					widgets[wid].selectable_text_prev = Some(prev_focus_last);
					widgets[wid].selectable_text_next = None;
					widgets[prev_focus_last].selectable_text_next = Some(wid);
				} else {
					let widget = &mut widgets[wid];
					widget.selectable_text_prev = None;
					widget.selectable_text_next = None;
				}
			} else {
				let widget = &mut widgets[wid];
				widget.selectable_text_prev = None;
				widget.selectable_text_next = None;
			}

			is_enabled
		});

		// A click can take away the text that it started on. Everything after it would be selected then.
		self.global_selection = (self.global_selection)
			.filter(|(start, _)| self.widgets[start.0].last_frame_touched == self.current_frame);
		if let Some(mut global_selection) = self.global_selection {
			let mut closest_wid = None;
			let mut closest_dist_to_mouse = f32::MAX;
			let mut is_inside_selectable = false;

			// determine closest widget to create a selection range
			let mut st_iter = self.selectable_text_first;
			while let Some(st_id) = st_iter {
				let st_widget = &self.widgets[st_id];

				if st_widget.solved_rect.contains(self.mouse.pos) {
					closest_wid = Some(st_id);
					is_inside_selectable = true;
					break;
				}

				let st_dist_to_mouse = st_widget.solved_rect.distance(self.mouse.pos);

				if closest_wid.is_none() || st_dist_to_mouse < closest_dist_to_mouse {
					closest_wid = Some(st_id);
					closest_dist_to_mouse = st_dist_to_mouse;
				}

				st_iter = st_widget.selectable_text_next;
			}

			// set selection range
			if let Some(closest_wid) = closest_wid {
				let closest_widget = &self.widgets[closest_wid];
				let solved_rect = closest_widget.solved_rect;
				let padding = closest_widget.props.padding;
				let origin = closest_widget.props.origin.as_vec2();

				let inner_size = solved_rect.size - padding.sum_hv();
				let padding_offset = vec2(padding.l, padding.t);
				let offset_pos =
					solved_rect.pos + padding_offset + origin * (inner_size - closest_widget.solved_min_size);

				let pos = self.mouse.pos - offset_pos;
				global_selection.1 = (closest_wid, pos);
				self.global_selection = Some(global_selection);
			}

			// The layouts of texts count in pixels of the screen.
			let scale_factor = self.scale_factor;
			let to_pixels = |(wid, pos): (WidgetId, Vec2)| (wid, pos * scale_factor);
			let selection_start = to_pixels(global_selection.0);
			let selection_end = to_pixels(global_selection.1);

			#[derive(Debug, Clone, Copy, PartialEq, Eq)]
			enum SelectionBlockState {
				None,
				Start,
				Between,
				End,
				StartEnd,
			}

			impl SelectionBlockState {
				fn update_state(
					&mut self,
					st_id: WidgetId,
					selection_start: (WidgetId, Vec2),
					selection_end: (WidgetId, Vec2),
				) -> Vec2 {
					let mut pos = Vec2::ZERO;

					*self = match (selection_start.0, selection_end.0, *self) {
						(s, e, _) if s == st_id && e == st_id => {
							pos = selection_start.1;
							SelectionBlockState::StartEnd
						}

						(s, _, sbs) if s == st_id => {
							pos = selection_start.1;
							match sbs {
								SelectionBlockState::None => SelectionBlockState::Start,
								_ => SelectionBlockState::End,
							}
						}
						(_, e, sbs) if e == st_id => {
							pos = selection_end.1;
							match sbs {
								SelectionBlockState::None => SelectionBlockState::Start,
								_ => SelectionBlockState::End,
							}
						}

						(_, _, SelectionBlockState::Start) => SelectionBlockState::Between,
						(_, _, SelectionBlockState::End | SelectionBlockState::StartEnd) => SelectionBlockState::None,

						_ => *self,
					};

					pos
				}
			}

			// Text selection via click-drag
			if self.mouse.l_pressed() && !self.mouse.l_pressed_start() && self.mouse.start_press_count == 1 {
				// set text selections
				let mut selection_block_state = SelectionBlockState::None;
				let mut st_iter = self.selectable_text_first;
				while let Some(st_id) = st_iter {
					let st_widget = &self.widgets[st_id];
					st_iter = st_widget.selectable_text_next;

					let pos = selection_block_state.update_state(st_id, selection_start, selection_end);

					if let WidgetTextProp::Text(widget_text_key) = st_widget.props.text {
						if let Some(tl_state) = self.text_layout_state_mut(widget_text_key) {
							let layout = tl_state.text_layout.layout();
							let text_len = tl_state.text_layout.text().len();

							match selection_block_state {
								SelectionBlockState::None => {
									self.selections.remove(&st_id);
								}
								SelectionBlockState::Start => {
									let selection = Selection::from_point(layout, pos.x, pos.y).extend(
										parley::Cursor::from_byte_index(layout, text_len, Affinity::Downstream),
									);
									self.selections.insert(st_id, selection);
								}
								SelectionBlockState::Between => {
									let selection = Selection::from_byte_index(layout, 0, Affinity::Upstream).extend(
										parley::Cursor::from_byte_index(layout, text_len, Affinity::Downstream),
									);
									self.selections.insert(st_id, selection);
								}
								SelectionBlockState::End => {
									let selection = Selection::from_byte_index(layout, 0, Affinity::Upstream)
										.extend_to_point(layout, pos.x, pos.y);
									self.selections.insert(st_id, selection);
								}
								SelectionBlockState::StartEnd => {
									let pos_start = selection_start.1;
									let pos_end = selection_end.1;
									let selection = Selection::from_point(layout, pos_start.x, pos_start.y)
										.extend_to_point(layout, pos_end.x, pos_end.y);
									self.selections.insert(st_id, selection);
								}
							}
						}
					}
				}
			}

			// Text selection via single-, double-, or triple-click
			if self.mouse.l_pressed_start() {
				if is_inside_selectable {
					let start_press_count = self.mouse.start_press_count;
					let mut selection_block_state = SelectionBlockState::None;
					let mut st_iter = self.selectable_text_first;
					while let Some(st_id) = st_iter {
						let st_widget = &self.widgets[st_id];
						st_iter = st_widget.selectable_text_next;

						let pos = selection_block_state.update_state(st_id, selection_start, selection_end);

						if let WidgetTextProp::Text(widget_text_key) = st_widget.props.text {
							if let Some(tl_state) = self.text_layout_state_mut(widget_text_key) {
								let layout = tl_state.text_layout.layout();

								match selection_block_state {
									SelectionBlockState::StartEnd => {
										let selection = match start_press_count {
											2 => Selection::word_from_point(layout, pos.x, pos.y),
											3 => Selection::hard_line_from_point(layout, pos.x, pos.y),
											_ => Selection::from_point(layout, pos.x, pos.y),
										};

										self.selections.insert(st_id, selection);
									}
									_ => {
										self.selections.remove(&st_id);
									}
								}
							}
						}
					}
				} else {
					self.clear_global_selected_text();
				}
			}
		}

		self.curr_debug_hovered = None;

		let mut reacting_widget = self.curr_held_widget;
		if reacting_widget.is_none() {
			// Get the first hovered widget
			let mut clipping_rect_stack = Vec::new();
			let mut clipping_rect = viewport_rect;
			for zie in self.widgets.z_index_backward_order_enclosed().into_iter() {
				match zie {
					ZIndexEnclosure::Open(wid) => {
						let widget = &self.widgets[wid];
						let flags = widget.props.flags;

						if flags.has(Wf::CLIP_CONTENT) {
							clipping_rect_stack.push(clipping_rect);
							clipping_rect = clipping_rect.overlap(widget.solved_rect);
						}
					}
					ZIndexEnclosure::Closed(wid) => {
						let widget = &self.widgets[wid];
						let flags = widget.props.flags;

						if flags.has(Wf::CLIP_CONTENT) {
							clipping_rect = clipping_rect_stack.pop().unwrap();
						}

						let hover_rect = clipping_rect.overlap(widget.solved_rect);
						let debug_hovered = hover_rect.contains(self.mouse.pos);

						if debug_hovered && self.curr_debug_hovered.is_none() {
							self.curr_debug_hovered = Some((self.current_frame, wid));
						}

						let hovered = flags.has(Wf::HOVERABLE) && debug_hovered;

						if hovered {
							reacting_widget = Some((clipping_rect, wid));
							break;
						}
					}
				}
			}
		}

		if let Some((clipping_rect, wid)) = reacting_widget {
			// reset all widget reaction state, except reacting widget and its parents
			{
				let mut prev_reactions = VecDeque::new();

				let mut i_wid = Some(wid);
				while let Some(wid) = i_wid {
					let widget = &self.widgets[wid];
					prev_reactions.push_back(widget.reaction);
					i_wid = widget.parent;
				}

				for widget in self.widgets.iter_mut() {
					widget.reaction = ReactionEvents::NONE;
				}

				let mut i_wid = Some(wid);
				while let Some(wid) = i_wid {
					let widget = &mut self.widgets[wid];
					widget.reaction = prev_reactions.pop_front().unwrap();
					i_wid = widget.parent;
				}
			}

			let widget = &mut self.widgets[wid];
			let prev_reaction = widget.reaction;

			let flags = widget.props.flags;
			let origin = widget.props.origin.as_vec2();
			let padding = widget.props.padding;
			let solved_rect = widget.solved_rect;
			let solved_min_size = widget.solved_min_size;

			let hover_rect = clipping_rect.overlap(solved_rect);
			let debug_hovered = hover_rect.contains(self.mouse.pos);
			let hovered = flags.has(Wf::HOVERABLE) && debug_hovered;
			let select_hovered = flags.has(Wf::SELECTABLE) && hovered;

			if select_hovered
				&& self.mouse.l_pressed_start()
				&& self.mouse.start_press_count == 1
				&& !self.global_selection_modified_this_frame
				&& matches!(widget.props.text, WidgetTextProp::Text(_))
			{
				let inner_size = solved_rect.size - padding.sum_hv();
				let padding_offset = vec2(padding.l, padding.t);
				let offset_pos = solved_rect.pos + padding_offset + origin * (inner_size - solved_min_size);

				let pos = self.mouse.pos - offset_pos;
				self.global_selection = Some(((wid, pos), (wid, pos)));
				self.global_selection_modified_this_frame = true;
			}

			let mut ideal_reaction = Re::HOVERED & debug_hovered;
			{
				let mouse = &self.mouse;
				let focus_pressed = self.focus_current == Some(wid) && self.focus_pressed.0;
				let is_not_debug_hovering = self.widget_debug_selection_level == 0;

				let l_pressed = (mouse.l_pressed_start() && hovered && is_not_debug_hovering) || focus_pressed;
				let m_pressed = mouse.m_pressed_start() && hovered && is_not_debug_hovering;
				let r_pressed = mouse.r_pressed_start() && hovered && is_not_debug_hovering;

				let l_prev_held = prev_reaction.l_held();
				let m_prev_held = prev_reaction.m_held();
				let r_prev_held = prev_reaction.r_held();

				let l_held = l_pressed || (mouse.l_pressed() && l_prev_held);
				let m_held = m_pressed || (mouse.m_pressed() && m_prev_held);
				let r_held = r_pressed || (mouse.r_pressed() && r_prev_held);

				let l_released = mouse.l_pressed_end() && l_prev_held;
				let m_released = mouse.m_pressed_end() && m_prev_held;
				let r_released = mouse.r_pressed_end() && r_prev_held;

				let act_on_press = self.act_on_press && !flags.has(Wf::BYPASS_ACT_ON_PRESS);

				ideal_reaction |= (Re::MOUSE_BTN_R | Re::PRESSED) & r_pressed;
				ideal_reaction |= (Re::MOUSE_BTN_R | Re::HELD) & r_held;
				ideal_reaction |= (Re::MOUSE_BTN_R | Re::RELEASED) & r_released;
				// Nothing is dragged with this button, so letting go doesn't matter for the ones that wait for it.
				ideal_reaction |= (Re::MOUSE_BTN_R | Re::CLICKED) & if self.act_on_press { r_pressed } else { r_released };

				ideal_reaction |= (Re::MOUSE_BTN_M | Re::PRESSED) & m_pressed;
				ideal_reaction |= (Re::MOUSE_BTN_M | Re::HELD) & m_held;
				ideal_reaction |= (Re::MOUSE_BTN_M | Re::RELEASED) & m_released;
				ideal_reaction |= (Re::MOUSE_BTN_M | Re::CLICKED) & if act_on_press { m_pressed } else { m_released };

				ideal_reaction |= (Re::MOUSE_BTN_L | Re::PRESSED) & l_pressed;
				ideal_reaction |= (Re::MOUSE_BTN_L | Re::HELD) & l_held;
				ideal_reaction |= (Re::MOUSE_BTN_L | Re::RELEASED) & l_released;
				ideal_reaction |= (Re::MOUSE_BTN_L | Re::CLICKED) & if act_on_press { l_pressed } else { l_released };
			}

			// Propagate events to parents
			let mut reaction_to_propagate = ideal_reaction;
			let mut scroll_handled = false;
			let mut is_cursor_icon_hover_set = false;
			let mut any_l_pressed = false;

			let mut i_wid = Some(wid);
			while let Some(wid) = i_wid {
				let widget = &mut self.widgets[wid];
				let flags = widget.props.flags;

				let prev_reaction = widget.reaction;
				widget.reaction = reaction_to_propagate & Re::HOVERED;
				widget.reaction |= reaction_to_propagate & flags.has(Wf::CLICKABLE);
				reaction_to_propagate &= !widget.props.reaction_firewall;
				i_wid = widget.parent;

				let reaction = widget.reaction;
				if reaction.any_held() && self.curr_held_widget.is_none() {
					self.curr_held_widget = Some((clipping_rect, wid));
				}

				if reaction.any_pressed() {
					self.mouse_moved_during_press = false;
				} else if prev_reaction.any_held() {
					let has_moved = self.mouse.start_press_pos.distance_squared(self.mouse.pos) >= 4.0_f32.powi(2);
					self.mouse_moved_during_press |= has_moved;

					if self.mouse_moved_during_press {
						widget.reaction &= !Re::CLICKED;
					}
				}

				if reaction.any_pressed() && !self.cursor_icon_on_press {
					self.curr_cursor_icon = widget.props.cursor_icon_on_press;
					self.cursor_icon_on_press = true;
				} else if reaction.hovered() && !flags.has(Wf::SELECTABLE) && !is_cursor_icon_hover_set {
					self.curr_cursor_icon = widget.props.cursor_icon_on_hover;
					is_cursor_icon_hover_set = widget.props.cursor_icon_on_hover != CursorIcon::Default;
				}

				// Handle scroll
				if !scroll_handled && widget.reaction.hovered() && flags.has_one_of(Wf::SCROLLABLE_X | Wf::SCROLLABLE_Y)
				{
					scroll_handled = true;

					fn clamp_to_scroll(mut v: Vec2, flags: WidgetFlags) -> Vec2 {
						if !flags.has(Wf::SCROLLABLE_X) {
							v.x = 0.0;
						}
						if !flags.has(Wf::SCROLLABLE_Y) {
							v.y = 0.0;
						}
						v
					}

					let px_diff = self.mouse.pos - self.mouse.start_press_pos;

					let is_scrolling = self.mouse.is_scrolling();
					let is_touch_scrolling = self.mouse.is_touch_scrolling;
					let scroll_delta = {
						let delta = if !flags.has(Wf::SCROLLABLE_Y) && !self.mouse.is_touch_scrolling {
							// invert mouse scroll delta when only scrolling on the X axis
							self.mouse.scroll_delta.0.yx()
						} else {
							self.mouse.scroll_delta.0
						};
						clamp_to_scroll(delta, flags)
					};

					widget.was_scrolling_mouse = widget.is_scrolling_mouse;

					if hovered && is_scrolling {
						widget.scroll_pos_target -= scroll_delta;

						if is_touch_scrolling {
							widget.scroll_vel = -scroll_delta;
						} else {
							widget.is_scrolling_mouse = true;
							widget.scroll_vel = Vec2::ZERO;
						}
					}

					if flags.has(Wf::DRAG_SCROLLABLE) {
						if widget.reaction.l_pressed() {
							widget.scroll_pos_start = widget.scroll_pos;
						}

						if widget.reaction.l_held() {
							widget.is_scrolling_mouse = false;
							let thumb_offset_px = widget.scroll_pos_start;
							let new_scroll_pos = clamp_to_scroll(thumb_offset_px - px_diff, flags);

							let prev_scroll_pos = widget.scroll_pos_target;
							widget.scroll_pos_target = new_scroll_pos;
							widget.scroll_vel = clamp_to_scroll(widget.scroll_pos_target - prev_scroll_pos, flags);
						} else if !is_scrolling {
							widget.scroll_pos_target += widget.scroll_vel;
							if widget.scroll_vel.y.abs() >= 50.0 || widget.scroll_vel.x.abs() >= 50.0 {
								widget.scroll_vel *= 0.999;
							} else {
								widget.scroll_vel *= 0.99;
							}
						}

						let request_next_frame = widget.scroll_vel.abs().max_element() > PX_EPSILON;
						self.maybe_request_next_frame(request_next_frame);
					}
				}

				any_l_pressed |= reaction.l_pressed();

				if reaction != prev_reaction {
					self.request_next_frame();
				}
			}

			// Text can be inside of something clickable, like everything that scrolls.
			if any_l_pressed && !select_hovered {
				self.clear_global_selected_text();
			}

			if !is_cursor_icon_hover_set && flags.has(Wf::SELECTABLE) {
				self.curr_cursor_icon = self.widgets[wid].props.cursor_icon_on_hover;
			}
		} else {
			// reset all widget reaction state
			for widget in self.widgets.iter_mut() {
				widget.reaction = ReactionEvents::NONE;
			}
		}

		if self.mouse.l_pressed_end() || self.mouse.m_pressed_end() || self.mouse.r_pressed_end() {
			self.curr_held_widget = None;
		}

		if self.global_selection.is_some() && self.mouse.l_pressed() {
			self.curr_cursor_icon = CursorIcon::Text;
		}

		#[cfg(feature = "inspector")]
		if self.widget_debug_selection_level > 0 {
			self.curr_cursor_icon = CursorIcon::Cell;
		}

		if self.mouse.l_pressed_end() && self.had_focus_before_frame && !self.got_focus_since_press {
			self.focus_current = None;
		}

		self.selected_text.clear();
		if !self.selections.is_empty() {
			let mut selected = self.get_global_selected_text();
			selected.retain(|text| !text.is_empty());
			self.selected_text = selected.join("\n");
		}
	}

	/// Go through the widget tree and push draw commands to the renderer.
	///
	/// This doesn't actually instruct the renderer to draw; to do that you need
	/// to call [`UiContext::make_renderer_draw`] after this method. It is that
	/// way so that you could insert your own draw commands before and after the
	/// UI draws its widgets.
	///
	/// See [*Structure of a Single Frame*](UiContext#structure-of-a-single-frame)
	/// for an example of how to structure a frame of UI.
	pub fn draw_widgets(&mut self, renderer: &mut Renderer, scale_factor: f32) {
		for zie in self.widgets.z_index_forward_order_enclosed().into_iter() {
			match zie {
				ZIndexEnclosure::Open(wid) => {
					let widget = &self.widgets[wid];

					let clips_content = widget.props.flags & Wf::CLIP_CONTENT > Wf::NONE;

					let props = &widget.props;
					let custom_render = props.custom_render;

					let mut solved_rect = widget.solved_rect;
					solved_rect.pos.x += props.draw_offset.x;
					solved_rect.pos.y += props.draw_offset.y;

					let rotates = (props.rotation % TAU).abs() > f32::EPSILON;

					let size_before_snapping = solved_rect.size;
					let mut border_width = props.border_width;
					if !rotates {
						solved_rect = solved_rect.snap_to_pixels(scale_factor);
						border_width = snap_border_to_pixels(border_width, scale_factor);
					}

					if clips_content {
						let quad = HyperQuad {
							pos: solved_rect.pos,
							size: solved_rect.size,
							uv_pos: vec2(0.0, 1.0),
							uv_size: vec2(1.0, -1.0),
							color: 0xffffffff,
							radius: props.border_radius,
							..Default::default()
						};

						let quad = if rotates {
							rrect_to_rotating(&quad, props.rotation)
						} else {
							quad
						};

						renderer.push_draw_command(DrawCommand::MaskStart(quad));
					}

					if props.flags.has(Wf::DRAW_BOX_SHADOW) {
						let box_quad = HyperQuad {
							pos: solved_rect.pos - props.box_shadow_radius + props.box_shadow_offset,
							size: solved_rect.size + 2.0 * props.box_shadow_radius,
							color: props.box_shadow_color,
							box_blur: props.box_shadow_radius,
							radius: props.border_radius + props.box_shadow_radius,
							..Default::default()
						};

						let box_quad = if rotates {
							rrect_to_rotating(&box_quad, props.rotation)
						} else {
							box_quad
						};

						renderer.push_draw_command(DrawCommand::Quad(box_quad));
					}

					if props.flags.has(WidgetFlags::DRAW_BACKGROUND) {
						let quad = HyperQuad {
							pos: solved_rect.pos,
							size: solved_rect.size,
							color: props.color,
							radius: props.border_radius,
							..Default::default()
						};

						let quad = if rotates {
							rrect_to_rotating(&quad, props.rotation)
						} else {
							quad
						};

						renderer.push_draw_command(DrawCommand::Quad(quad));
					}

					// Special codepath to display a glyph atlas debugging visualization
					if props.flags.has(WidgetFlags::DRAW_ATLAS_DEBUG) {
						let (quadlas_texture, _quadlas_size) = renderer.glyph_atlas_texture();

						let pos = solved_rect.pos;
						let size = solved_rect.size;

						renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
							pos,
							size,
							color: 0xffffffff,
							texture: Some(quadlas_texture),
							..Default::default()
						}));

						renderer.glyph_atlas_debug_glyph_priorities(pos, size);
					}

					if props.flags.has(Wf::DRAW_IMAGE)
						&& let Some(image) = &props.image
					{
						let mut pos = solved_rect.pos;

						let size;
						let uv_pos;
						let uv_size;

						if props.flags.has(Wf::IMAGE_KEEP_RATIO) {
							let image_size = self.image_sizes[&image.handle].as_vec2() * image.uv_size;

							let solved_ratio = solved_rect.size.x / solved_rect.size.y;
							let image_ratio = image_size.x / image_size.y;

							if props.flags.has(Wf::IMAGE_FILL) {
								size = solved_rect.size;

								if image_ratio > solved_ratio {
									uv_size = vec2(image_ratio * solved_ratio, 1.0) * image.uv_size;
									uv_pos = vec2(
										image.uv_pos.x + (image.uv_size.x - uv_size.x) * props.origin.x,
										image.uv_pos.y,
									);
								} else {
									uv_size = vec2(1.0, 1.0 / (image_ratio * solved_ratio)) * image.uv_size;
									uv_pos = vec2(
										image.uv_pos.x,
										image.uv_pos.y + (image.uv_size.y - uv_size.y) * props.origin.y,
									);
								}
							} else {
								uv_pos = image.uv_pos;
								uv_size = image.uv_size;

								if solved_ratio <= 0.0 {
									size = Vec2::ZERO;
								} else if image_ratio > solved_ratio {
									size = vec2(solved_rect.size.x, solved_rect.size.x / image_ratio);
									pos.y += (solved_rect.size.y - size.y) * props.origin.y;
								} else {
									size = vec2(solved_rect.size.y / image_ratio, solved_rect.size.y);
									pos.x += (solved_rect.size.x - size.x) * props.origin.x;
								}
							}
						} else {
							// If it's meant to have its real size, use exactly the pixels of the screen. Otherwise it
							// gets blurry when the scale factor isn't a whole number.
							let pixels = self.image_sizes[&image.handle].as_vec2();
							let is_real_size = image.uv_size == Vec2::ONE
								&& (size_before_snapping * scale_factor - pixels).abs().max_element() < 1.0;
							if is_real_size {
								pos = (pos * scale_factor).round() / scale_factor;
								size = pixels / scale_factor;
							} else {
								size = solved_rect.size;
							}
							uv_pos = image.uv_pos;
							uv_size = image.uv_size;
						}

						if size.x >= 0.0 && size.y >= 0.0 {
							renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
								pos,
								size,
								uv_pos,
								uv_size,
								color: 0xffffffff,
								texture: Some(image.handle),
								radius: props.border_radius,
								..Default::default()
							}));
						}
					}

					if props.flags.has(WidgetFlags::DRAW_TEXT) {
						let origin = props.origin.as_vec2();
						let rotation = props.rotation;

						match props.text {
							WidgetTextProp::None => {}
							WidgetTextProp::Text(text_key) => {
								if let Some(tlstate) = self.text_layout_state(text_key) {
									let origined_pos = solved_rect.pos + origin * solved_rect.size;

									renderer.render_text_rotated(
										&tlstate.text_layout,
										origined_pos,
										origin,
										rotation,
										scale_factor,
									);

									if let Some(selection) = self.selections.get(&wid) {
										let inner_size = solved_rect.size - props.padding.sum_hv();
										let padding_offset = vec2(props.padding.l, props.padding.t);
										let offset_pos = solved_rect.pos
											+ padding_offset + origin
											* (inner_size - tlstate.text_layout.size());
										for (bounding_box, _line_index) in
											selection.geometry(tlstate.text_layout.layout())
										{
											renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
												pos: offset_pos
													+ dvec2(bounding_box.x0, bounding_box.y0).as_vec2() / scale_factor,
												size: dvec2(bounding_box.width(), bounding_box.height()).as_vec2()
													/ scale_factor,
												color: (self.color_text_select & 0xffffff00) | 0x80,
												..Default::default()
											}));
										}
									}
								} else {
									renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
										pos: solved_rect.pos,
										size: solved_rect.size,
										color: 0xff00ffff,
										..Default::default()
									}));
								}
							}
							WidgetTextProp::Input(wkh) => {
								if let Some(tis) = self.text_inputs.get_mut(&wkh) {
									let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
									let layout = tis.editor.layout(font_ctx, layout_ctx);
									let size = vec2(layout.full_width(), layout.height()) / scale_factor;

									let origined_pos = solved_rect.pos + origin * size;

									renderer.render_text_raw_rotated(
										layout,
										size,
										tis.color,
										origined_pos,
										origin,
										rotation,
										scale_factor,
									);
								}
							}
						}
					}

					let widget = &self.widgets[wid];
					let props = &widget.props;

					if let Some(custom_render) = custom_render {
						custom_render(self, renderer, widget);
					}

					if props.flags.has(WidgetFlags::DRAW_BORDER) {
						let quad = HyperQuad {
							pos: solved_rect.pos,
							size: solved_rect.size,
							color: props.border_color,
							has_borders: true,
							border: border_width,
							radius: props.border_radius,
							..Default::default()
						};

						let quad = if rotates {
							rrect_to_rotating(&quad, props.rotation)
						} else {
							quad
						};

						renderer.push_draw_command(DrawCommand::Quad(quad));
					}

					if self.focus_current == Some(wid) {
						renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
							pos: widget.solved_rect().pos - 4.0,
							size: widget.solved_rect().size + 8.0,
							color: (self.color_focus & 0xffffff00) | 0x20,
							radius: widget.props.border_radius + 4.0,
							..Default::default()
						}));

						renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
							pos: widget.solved_rect().pos - 4.0,
							size: widget.solved_rect().size + 8.0,
							color: (self.color_focus & 0xffffff00) | 0xbd,
							has_borders: true,
							border: Vec4::splat(3.0),
							radius: widget.props.border_radius + 4.0,
							..Default::default()
						}));
					}
				}
				ZIndexEnclosure::Closed(wid) => {
					let widget = &self.widgets[wid];
					if widget.props.flags.has(Wf::CLIP_CONTENT) {
						renderer.push_draw_command(DrawCommand::MaskEnd);
					}
				}
			}
		}

		self.last_quadlas_texture_size = renderer.glyph_atlas_texture().1;

		if self.debug_wireframes {
			// wireframe lines
			{
				let wireframe = &mut self.debug_wireframe_lines;
				let strip_id =
					(wireframe.strip_id).get_or_insert_with(|| renderer.create_debug_strip(&wireframe.buffer));
				if wireframe.buffer.len() != wireframe.prev_length {
					renderer.delete_debug_strip(*strip_id);
					*strip_id = renderer.create_debug_strip(&wireframe.buffer);
				} else {
					renderer.update_debug_strip(*strip_id, &wireframe.buffer);
				}

				renderer.push_draw_command(DrawCommand::DebugStrip(DebugStrip {
					kind: DebugStripKind::Lines,
					id: *strip_id,
					offset: Vec2::ZERO,
					scale: Vec2::ONE,
				}));
			}

			// wireframe points
			{
				let wireframe = &mut self.debug_wireframe_points;
				let strip_id =
					(wireframe.strip_id).get_or_insert_with(|| renderer.create_debug_strip(&wireframe.buffer));
				if wireframe.buffer.len() != wireframe.prev_length {
					renderer.delete_debug_strip(*strip_id);
					*strip_id = renderer.create_debug_strip(&wireframe.buffer);
				} else {
					renderer.update_debug_strip(*strip_id, &wireframe.buffer);
				}

				renderer.push_draw_command(DrawCommand::DebugStrip(DebugStrip {
					kind: DebugStripKind::Points,
					id: *strip_id,
					offset: Vec2::ZERO,
					scale: Vec2::ONE,
				}));
			}
		}

		#[cfg(feature = "inspector")]
		if self.widget_debug_selection_level > 0
			&& let Some(debug_hovered_widget) = self.curr_hovered_widget()
			&& debug_hovered_widget.props.debug_layer + 1 == self.widget_debug_selection_level
		{
			use crate::{DEBUG_HIGHLIGHT_COLOR, DEBUG_PADDING_COLOR};
			use frienderer::{HyperQuad, glam::Vec4Swizzles};

			let solved_rect = debug_hovered_widget.solved_rect().to_vec4();
			let padding = debug_hovered_widget.props.padding.as_vec4();

			let (rect, r_force) = self.widget_debug_selection_rect_sod.update(
				self.dt,
				solved_rect,
				&self.widget_debug_selection_sod_props,
			);
			let (padding, p_force) = self.widget_debug_selection_padding_sod.update(
				self.dt,
				padding,
				&self.widget_debug_selection_sod_props,
			);

			self.maybe_request_next_frame(r_force.abs().max(p_force.abs()).max_element() > PX_EPSILON);

			renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
				pos: rect.xy() + padding.wx(),
				size: rect.zw() - vec2(padding.w + padding.y, padding.x + padding.z),
				color: DEBUG_HIGHLIGHT_COLOR | 0x40,
				..Default::default()
			}));

			renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
				pos: rect.xy(),
				size: rect.zw(),
				color: DEBUG_PADDING_COLOR | 0x40,
				has_borders: true,
				border: padding,
				..Default::default()
			}));
		}
	}

	/// End a UI frame.
	///
	/// You have to call this after everything else during a redraw; see
	/// [*Structure of a Single Frame*](UiContext#structure-of-a-single-frame)
	/// for an example.
	pub fn end_frame(&mut self) {
		if self.curr_cursor_icon != self.prev_cursor_icon {
			self.platform.change_cursor(self.curr_cursor_icon);
		}

		self.free_untouched_widgets();
		self.free_untouched_text_layouts();
		self.state_store.free_untouched_state(self.current_frame);

		self.is_editing_text = false;

		// iterate mouse
		self.mouse.was_scrolling = self.mouse.is_scrolling();
		self.mouse.is_wheel_scrolling = false;
		self.mouse.l_pressed = (self.mouse.l_pressed.0, self.mouse.l_pressed.0);
		self.mouse.r_pressed = (self.mouse.r_pressed.0, self.mouse.r_pressed.0);
		self.mouse.m_pressed = (self.mouse.m_pressed.0, self.mouse.m_pressed.0);

		self.ui_perf_counter.measure_end();
	}

	/// Register a font into the text context, so that its font families can be
	/// recognized in [`TextProps`].
	///
	/// The binary blob could be TTF, OTF, WOFF2, or otherwise any of the font
	/// formats that [parley](https://crates.io/crates/parley) supports.
	///
	/// (This could change in the future once I tackle text layouting myself and
	/// use native libraries for glyph rasterization instead of swash.)
	pub fn register_font(&mut self, binary_blob: Arc<dyn AsRef<[u8]> + Send + Sync>) {
		self.text_context.register_font_ttf(binary_blob);
	}

	/// Get the context's own internal mouse state.
	pub fn mouse(&self) -> &Mouse {
		&self.mouse
	}

	/// Method to call on a mouse cursor move event.
	pub fn on_cursor_moved(&mut self, position: Vec2) {
		self.mouse.prev_pos = self.mouse.pos;
		self.mouse.pos = position;
	}

	/// Method to call on a mouse wheel event.
	pub fn on_mouse_wheel(&mut self, new_delta: Vec2, is_touch_scrolling: bool, is_wheel_scrolling: bool) {
		self.mouse.scroll_delta = (new_delta, self.mouse.scroll_delta.0);
		self.mouse.is_touch_scrolling = is_touch_scrolling;
		self.mouse.is_wheel_scrolling = is_wheel_scrolling;
		self.request_next_frame();
	}

	/// Method to call on a mouse button event.
	pub fn on_mouse_button(&mut self, is_pressed: bool, button: MouseButton) {
		use MouseButton as M;

		self.mouse.l_pressed.0 = is_pressed && button == M::Left;
		self.mouse.r_pressed.0 = is_pressed && button == M::Right;
		self.mouse.m_pressed.0 = is_pressed && button == M::Middle;

		if self.mouse.l_pressed_start() {
			self.got_focus_since_press = false;
			let start_press_instant = Instant::now();

			let fudge: f32 = 4.0 * self.scale_factor;
			let is_kind_of_at_the_same_place =
				self.mouse.pos.distance_squared(self.mouse.start_press_pos) <= fudge * fudge;

			if is_kind_of_at_the_same_place && let Some(prev_instant) = self.mouse.start_press_instant {
				let click_interval_secs = start_press_instant.duration_since(prev_instant).as_secs_f64();
				if click_interval_secs <= 0.5 && self.mouse.start_press_count < 3 {
					self.mouse.start_press_count += 1;
				} else {
					self.mouse.start_press_count = 1;
				}
			} else {
				self.mouse.start_press_count = 1;
			}

			self.mouse.start_press_pos = self.mouse.pos;
			self.mouse.start_press_instant = Some(start_press_instant);
		}
	}

	/// Method to call on a keyboard event when modifiers get changed.
	pub fn on_modifiers_changed(&mut self, m_super: bool, m_shift: bool, m_ctrl: bool, m_alt: bool) {
		self.modifier_super = m_super;
		self.modifier_shift = m_shift;
		self.modifier_ctrl = m_ctrl;
		self.modifier_alt = m_alt;
	}

	/// Whether the `Win`/`Meta`/`Super` key is pressed during this frame.
	pub fn modifier_super(&self) -> bool {
		self.modifier_super
	}

	/// Whether the `Shift` key is pressed during this frame.
	pub fn modifier_shift(&self) -> bool {
		self.modifier_shift
	}

	/// Whether the `Ctrl` key is pressed during this frame.
	pub fn modifier_ctrl(&self) -> bool {
		self.modifier_ctrl
	}

	/// Whether the `Alt` key is pressed during this frame.
	pub fn modifier_alt(&self) -> bool {
		self.modifier_alt
	}

	/// Create or get the state associated with this specific type and widget key.
	///
	/// When the widget corresponding to that widget key no longer exists, the state is destroyed.
	/// If the widget reappears, the state is recreated, so `init` is called again.
	///
	/// However, you can at any point in time call [`UiContext::set_state_persist`] to change the
	/// persistance setting of a state.
	pub fn use_state<T: 'static>(&mut self, key: WidgetKey, init: impl FnMut() -> T) -> Rc<T> {
		self.state_store.use_state(self.current_frame, key, false, init)
	}

	/// Create or get the state associated with this specific type and widget key.
	///
	/// The state will persist for the whole duration of the program, even if the widget
	/// corresponding to that widget key doesn't exist anymore.
	///
	/// However, you can at any point in time call [`UiContext::set_state_persist`] to change the
	/// persistance setting of a state.
	pub fn use_state_persist<T: 'static>(&mut self, key: WidgetKey, init: impl FnMut() -> T) -> Rc<T> {
		self.state_store.use_state(self.current_frame, key, true, init)
	}

	/// Gets the state associated with this specific type and widget key, without updating its `current_frame` state.
	///
	/// **Do not use this while building your widget tree.**
	///
	/// You should only use this in cases where you don't have exclusive access to the UI context, such as a custom render function.
	/// If you want to get state normally, use [`Self::use_state`] or [`Self::use_state_persist`] instead.
	pub fn get_state<T: 'static>(&self, key: WidgetKey) -> Option<Rc<T>> {
		self.state_store.get_state::<T>(key)
	}

	/// Sets the state's persistance if it exists, does nothing otherwise
	pub fn set_state_persist<T: 'static>(&mut self, key: WidgetKey, persist: bool) {
		self.state_store.set_state_persist::<T>(key, persist);
	}

	/// Build a widget.
	///
	/// # Panics
	///
	/// This method panics if it is called more than once on the same widget key.
	/// So make sure you use a discriminant if building widgets in a for loop.
	pub fn build_widget(&mut self, key: WidgetKey) -> WidgetBuilder<'_> {
		let id = self.widgets.build(key);

		let current_frame = self.current_frame;

		{
			let widget = &mut self.widgets[id];
			if widget.last_frame_touched == current_frame {
				let mut current_key = format!("Current  widget key: {}", widget.key);
				{
					let mut wkey = widget.key;
					let mut indent = 1;
					while let Some(seed_widget) = self.widgets.get_from_key_hash(wkey.seed()) {
						wkey = seed_widget.key;
						write!(&mut current_key, "\n{}seed: {wkey}", "  ".repeat(indent)).unwrap();
						indent += 1;
					}
				}

				let mut entering_key = format!("Entering widget key: {}", key);
				{
					let mut wkey = key;
					let mut indent = 1;
					while let Some(seed_widget) = self.widgets.get_from_key_hash(wkey.seed()) {
						wkey = seed_widget.key;
						write!(&mut entering_key, "\n{}seed: {wkey}", "  ".repeat(indent)).unwrap();
						indent += 1;
					}
				}

				panic!(
					"Widget was touched twice in the same frame. Maybe you forgot a discriminator?\n{current_key}\n{entering_key}"
				);
			}
		}

		let widget = &mut self.widgets[id];

		widget.parent = None;
		widget.prev = None;
		widget.next = None;
		widget.first_child = None;
		widget.last_child = None;
		widget.children_count = 0;
		widget.key = key;
		widget.props.reset();
		widget.last_frame_touched = current_frame;
		widget.freed = false;

		WidgetBuilder { id, widget }
	}

	/// Add a child widget to the parent widget.
	#[inline(always)]
	pub fn add_child(&mut self, wid: impl Into<WidgetId>, child_id: impl Into<WidgetId>) {
		// Let's not monomorphize the entire add_child function...
		self.add_child_inner(wid.into(), child_id.into());
	}

	fn add_child_inner(&mut self, wid: WidgetId, child_id: WidgetId) {
		debug_assert_ne!(wid, child_id, "Cannot add a widget as its own child");

		let w = &mut self.widgets[wid];
		w.children_count += 1;

		if let Some(last_child) = w.last_child {
			w.last_child = Some(child_id);
			self.widgets[last_child].next = Some(child_id);
			self.widgets[child_id].prev = Some(last_child);
		} else {
			w.first_child = Some(child_id);
			w.last_child = Some(child_id);
		}

		self.widgets[child_id].parent = Some(wid);
	}

	/// Add a child widget to the parent widget, before all the existing children.
	#[inline(always)]
	pub fn add_child_to_start(&mut self, wid: impl Into<WidgetId>, child_id: impl Into<WidgetId>) {
		// Let's not monomorphize the entire add_child_to_start function...
		self.add_child_to_start_inner(wid.into(), child_id.into());
	}

	fn add_child_to_start_inner(&mut self, wid: WidgetId, child_id: WidgetId) {
		debug_assert_ne!(wid, child_id, "Cannot add a widget as its own child");

		let w = &mut self.widgets[wid];
		w.children_count += 1;

		if let Some(first_child) = w.first_child {
			w.first_child = Some(child_id);
			self.widgets[first_child].prev = Some(child_id);
			self.widgets[child_id].next = Some(first_child);
		} else {
			w.first_child = Some(child_id);
			w.last_child = Some(child_id);
		}

		self.widgets[child_id].parent = Some(wid);
	}

	/// Override widget styles.
	pub fn override_styles(&mut self, mut f_override: impl FnMut(WidgetBuilder)) {
		self.widgets
			.depth_first_traverse_forward(WidgetTree::ROOT_WIDGET, |widgets, wid, _level| {
				let widget = &mut widgets[wid];

				if !widget.props.flags.has(Wf::DISABLE_STYLE_OVERRIDES_SELF) {
					(f_override)(WidgetBuilder { id: wid, widget });
				}

				!widget.props.flags.has(Wf::DISABLE_STYLE_OVERRIDES_CHILDREN)
			});
	}

	fn free_untouched_widgets(&mut self) {
		for wid in self.widgets.iter_ids() {
			let w = &mut self.widgets[wid];
			if !w.freed && w.last_frame_touched != self.current_frame {
				// also remove animation state if it exists
				if w.props.anim_flags > AnimFlags::NONE {
					self.anim_states.remove(&w.key.hash());
				}

				// Its place can go to another widget, which has nothing to do with the selected text.
				self.selections.remove(&wid);
				if (self.global_selection).is_some_and(|(start, end)| start.0 == wid || end.0 == wid) {
					self.global_selection = None;
				}
				self.widgets.free_widget(wid);
			}
		}
	}

	fn free_untouched_text_layouts(&mut self) {
		let keys_to_remove = (self.text_layouts.iter())
			.filter(|(_, tlstate)| tlstate.last_touched_frame < self.current_frame)
			.map(|(key, _)| *key)
			.collect::<Vec<_>>();

		for key_to_remove in keys_to_remove {
			self.text_layouts.remove(&key_to_remove);
		}
	}

	/// Inform the context that we want a new frame immediately after this one.
	#[inline(always)]
	pub fn request_next_frame(&mut self) {
		// request_next_frame is a counter instead of a boolean, because due to the way the framework was designed,
		// layout updates may happen with one more frame of delay. If your UI doesn't do anything complicated with layouting
		// this doesn't happen, but if it requires accessing the widget's persistent state while building your interface,
		// then your layout describes itself based on the computed state of the previous layout.
		self.request_next_frame = 2;
	}

	/// Request next frame depending on the argument (yes if `true`, no if `false`).
	#[inline(always)]
	pub fn maybe_request_next_frame(&mut self, v: bool) {
		if v {
			self.request_next_frame = 2;
		}
	}

	/// Whether a next frame was requested.
	pub fn next_frame_requested(&self) -> bool {
		self.request_next_frame > 0
	}

	/// Request a reset of the widget tree. It will be done at the end of the frame.
	#[inline(always)]
	pub fn request_widget_tree_reset(&mut self) {
		// TODO: what about a defragment_widget_tree method that shifts widgets
		// around and trims the unused space at the end?
		self.reset_widget_tree = true;
	}

	/// Request a clear of the glyph atlas. It will be done right before we make
	/// the renderer draw (inside [`UiContext::make_renderer_draw`]).
	#[inline(always)]
	pub fn request_clear_glyph_atlas(&mut self) {
		self.clear_glyph_atlas = true;
	}

	/// Upload an image to the renderer. The [`TextureHandle`] is to be used in widgets or draw commands.
	pub fn upload_image(&mut self, renderer: &mut Renderer, image: RawImage) -> TextureHandle {
		let handle = renderer.upload_texture(image);
		self.image_sizes.insert(handle, uvec2(image.width, image.height));
		handle
	}

	/// Delete an image.
	pub fn delete_image(&mut self, renderer: &mut Renderer, handle: TextureHandle) {
		if self.image_sizes.remove(&handle).is_some() {
			renderer.delete_texture(handle);
		}
	}

	/// Upload a PNG image from memory. This is a helper method built on top of [`UiContext::upload_image`].
	#[cfg(feature = "image")]
	pub fn upload_png_from_memory(&mut self, renderer: &mut Renderer, img: &[u8]) -> TextureHandle {
		let img = image::load_from_memory_with_format(img, image::ImageFormat::Png).unwrap();

		self.upload_image(
			renderer,
			RawImage {
				width: img.width(),
				height: img.height(),
				pixels: img.as_bytes(),
			},
		)
	}

	/// Make the renderer draw and gather performance measurements.
	pub fn make_renderer_draw(&mut self, renderer: &mut Renderer) {
		if self.clear_glyph_atlas {
			renderer.clear_glyph_atlas();
			self.clear_glyph_atlas = false;
		}

		self.render_cmds_perf_counter.measure_start();
		renderer.draw();
		self.render_cmds_perf_counter.measure_end();
	}

	/// Whether the currently focused element is clicked.
	pub fn has_focus_clicked(&self) -> bool {
		if self.act_on_press {
			self.focus_pressed.0 && !self.focus_pressed.1
		} else {
			!self.focus_pressed.0 && self.focus_pressed.1
		}
	}

	/// Whether this widget is the currently focused element.
	pub fn is_focus_current(&self, wid: WidgetId) -> bool {
		self.focus_current == Some(wid)
	}

	/// Whether the currently focused element is a text widget.
	pub fn is_focus_text(&self) -> bool {
		if let Some(id) = self.focus_current {
			self.widgets[id].props.flags.has(Wf::TEXT_INPUT)
		} else {
			false
		}
	}

	/// Whether the currently focused element was pressed in the previous frame.
	pub fn is_focus_pressed(&self) -> bool {
		self.focus_pressed.0
	}

	/// Whether the currently focused element was pressed 2 frames ago.
	pub fn was_focus_pressed(&self) -> bool {
		self.focus_pressed.1
	}

	/// Whether the user is doing a text editing action ― typing a key, moving
	/// the caret, selecting text, etc.
	pub fn is_editing_text(&self) -> bool {
		self.is_editing_text
	}

	/// Set whether the focus element is pressed.
	pub fn set_focus_pressed(&mut self, value: bool) {
		self.focus_pressed.0 = value;
	}

	/// Focus on this widget. Use `None` to unfocus.
	pub fn focus_on(&mut self, id: Option<WidgetId>) {
		self.focus_current = id;
		self.got_focus_since_press = id.is_some();

		if let Some(id) = id {
			let widget = &self.widgets[id];
			if widget.props.flags.has(Wf::TEXT_INPUT) {
				let passwd = widget.props.flags.has(Wf::PASSWD_INPUT);
				self.platform.enable_ime(passwd, widget.solved_rect);
			}
		} else {
			self.platform.disable_ime();
		}

		self.request_next_frame();
	}

	/// Focus on the next widget.
	///
	/// For example, if you have multiple text inputs in a column and you're
	/// focused on the first one, it will go to the second one.
	pub fn focus_on_next(&mut self) {
		if let Some(focus_current) = self.focus_current {
			let focus_next = self.widgets[focus_current].focus_next;
			self.focus_current = focus_next;
		}

		if self.focus_current.is_none() {
			self.focus_current = self.focus_first;
		}

		self.request_next_frame();
	}

	/// Focus on the previous widget.
	///
	/// For example, if you have multiple text inputs in a column and you're
	/// focused on the third one, it will go to the second one.
	pub fn focus_on_prev(&mut self) {
		if let Some(focus_current) = self.focus_current {
			let focus_prev = self.widgets[focus_current].focus_prev;
			self.focus_current = focus_prev;
		}

		if self.focus_current.is_none() {
			self.focus_current = self.focus_last;
		}

		self.request_next_frame();
	}

	/// Get the text input state corresponding to this widget key.
	pub fn get_text_input(&self, hash: WidgetKeyHash) -> Option<&TextInputState> {
		self.text_inputs.get(&hash)
	}

	/// Get the text input state corresponding to this widget key.
	pub fn get_text_input_mut(&mut self, hash: WidgetKeyHash) -> Option<&mut TextInputState> {
		self.text_inputs.get_mut(&hash)
	}

	pub fn get_text_input_content(&self, hash: WidgetKeyHash) -> Option<&str> {
		self.text_inputs.get(&hash).map(|s| s.editor.raw_text())
	}

	/// Insert a text layout into the context.
	///
	/// You usually don't want to call this function yourself: if you want a
	/// text widget, call [`UiContext::text`]; if you want a text input widget,
	/// call [`UiContext::text_input`].
	///
	/// Should not be used for extremely long text.
	pub fn insert_text_layout(&mut self, text: &str, text_props: &TextProps) -> WidgetTextKey {
		let key = {
			let mut hasher = FxHasher::default();
			hasher.write(text.as_bytes());
			hasher.write(text_props.font_stack.as_bytes());
			hasher.write_u32((text_props.font_size * 100.0) as u32);
			hasher.write_u32((text_props.font_weight.value() * 100.0) as u32);
			hasher.write_u32((text_props.line_height * 100.0) as u32);
			hasher.write_u32((text_props.letter_spacing * 100.0) as u32);
			hasher.write_u8(
				(text_props.multiline as u8)
					| ((text_props.italic as u8) << 1)
					| ((text_props.underline as u8) << 2)
					| ((text_props.strikethrough as u8) << 3),
			);
			text_props.spans.hash(&mut hasher);
			WidgetTextKey(hasher.finish())
		};

		let tlstate = self.text_layouts.entry(key).or_insert_with(|| TextLayoutState {
			last_touched_frame: self.current_frame,
			text_layout: (self.text_context).build_text(text_props.align, text_props.color, text, |builder| {
				for style_property in text_props.into_style_properties() {
					builder.push_default(style_property);
				}
				for span in text_props.spans {
					if span.monospace {
						let family = FontFamily::Source("'JetBrainsMono Nerd Font', 'JetBrains Mono', monospace".into());
						builder.push(StyleProperty::FontFamily(family), span.range.clone());
					}
					if span.bold {
						builder.push(StyleProperty::FontWeight(FontWeight::BOLD), span.range.clone());
					}
					if span.italic {
						builder.push(StyleProperty::FontStyle(FontStyle::Italic), span.range.clone());
					}
					if span.underline {
						builder.push(StyleProperty::Underline(true), span.range.clone());
					}
					if span.strikethrough {
						builder.push(StyleProperty::Strikethrough(true), span.range.clone());
					}
					if span.color.is_some() {
						builder.push(StyleProperty::Brush(span.color), span.range.clone());
					}
				}
			}),
		});

		tlstate.last_touched_frame = self.current_frame;
		tlstate.text_layout.set_color(text_props.color);
		(tlstate.text_layout).realign(text_props.align, self.text_context.scale_factor());

		key
	}

	/// Get the text layout corresponding to this widget key.
	pub fn text_layout_state(&self, key: WidgetTextKey) -> Option<&TextLayoutState> {
		self.text_layouts.get(&key)
	}

	/// Get the text layout corresponding to this widget key.
	pub fn text_layout_state_mut(&mut self, key: WidgetTextKey) -> Option<&mut TextLayoutState> {
		self.text_layouts.get_mut(&key)
	}

	/// Get the UI text selected with the cursor.
	///
	/// This does not apply to text selection inside text inputs.
	pub fn get_global_selected_text(&self) -> Vec<&str> {
		let mut selected = Vec::new();

		let mut st_iter = self.selectable_text_first;
		while let Some(st_id) = st_iter {
			let st_widget = &self.widgets[st_id];

			if let WidgetTextProp::Text(widget_text_key) = st_widget.props.text {
				if let Some(tl_state) = self.text_layout_state(widget_text_key) {
					if let Some(selection) = self.selections.get(&st_id) {
						selected.push(&tl_state.text_layout.text()[selection.text_range()]);
					}
				}
			}

			st_iter = st_widget.selectable_text_next;
		}

		selected
	}

	/// What was selected with the cursor at the end of the last frame.
	///
	/// [`UiContext::get_global_selected_text`] doesn't know about it while the interface is built.
	pub fn selected_text(&self) -> &str {
		&self.selected_text
	}

	/// Clear the global UI text selection.
	///
	/// This does not apply to text selection inside text inputs.
	pub fn clear_global_selected_text(&mut self) {
		let mut selectables = Vec::new();

		let mut st_iter = self.selectable_text_first;
		while let Some(st_id) = st_iter {
			selectables.push(st_id);
			let st_widget = &self.widgets[st_id];
			st_iter = st_widget.selectable_text_next;
		}

		for selectable in selectables {
			let selectable = &mut self.widgets[selectable];
			selectable.selectable_text_prev = None;
			selectable.selectable_text_next = None;
		}

		self.selectable_text_first = None;
		self.selectable_text_last = None;
		self.global_selection = None;
		self.global_selection_modified_this_frame = false;
		self.selections.clear();
	}

	/// Copy the UI text selected with the cursor to the clipboard.
	///
	/// This does not apply to text selection inside text inputs.
	pub fn copy_global_selected_text_to_clipboard(&mut self) {
		if self.selected_text.is_empty() {
			return;
		}

		if let Some(clipboard) = &mut self.clipboard {
			if let Err(e) = clipboard.set_text(self.selected_text.as_str()) {
				tracing::error!("Cannot copy to clipboard: {e}");
			}
		}
	}

	/// Copy something that isn't selected anywhere. Returns whether that worked.
	///
	/// Clipboard managers are asked not to remember a secret.
	pub fn copy_to_clipboard(&mut self, text: &str, is_secret: bool) -> bool {
		let Some(clipboard) = &mut self.clipboard else { return false };
		let set = clipboard.set();
		#[cfg(target_os = "linux")]
		let set = match is_secret {
			true => arboard::SetExtLinux::exclude_from_history(set),
			false => set,
		};
		#[cfg(not(target_os = "linux"))]
		let _ = is_secret;
		match set.text(text) {
			Ok(()) => true,
			Err(e) => {
				tracing::error!("Cannot copy to clipboard: {e}");
				false
			}
		}
	}

	/// Select a part of a text input. The range is in bytes. An empty one moves the caret.
	pub fn select_input_text(&mut self, key: WidgetKeyHash, range: std::ops::Range<usize>) {
		let Some(tis) = self.text_inputs.get_mut(&key) else { return };
		let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
		(tis.editor.driver(font_ctx, layout_ctx)).select_byte_range(range.start, range.end);
		self.request_next_frame();
	}

	/// Process a text input action.
	///
	/// `uing` is keyboard-shortcut-agnostic, you are responsible for matching
	/// keyboard shortcuts with the right [`TextInputAction`].
	/// - `is_selecting` is typically set to whether the `Shift` key was pressed.
	/// - If an action doesn't produce any text, just specify `""` as the `text` parameter.
	pub fn on_text_input_action(
		&mut self,
		action: TextInputAction,
		is_selecting: bool,
		text: &str,
		preedit_cursor: Option<(usize, usize)>,
	) -> bool {
		let Some(focus_current) = self.focus_current else {
			return false;
		};

		let widget = &self.widgets[focus_current];
		let key = widget.key;
		let is_password = widget.props.flags.has(Wf::PASSWD_INPUT);

		let Some(tis) = self.text_inputs.get_mut(&key.hash()) else {
			return false;
		};

		self.is_editing_text = true;

		let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
		let mut driver = tis.editor.driver(font_ctx, layout_ctx);

		match action {
			TextInputAction::DeleteLeftWord if is_password => {
				driver.select_to_line_start();
				driver.delete_selection();
			}
			TextInputAction::DeleteRightWord if is_password => {
				driver.select_to_line_end();
				driver.delete_selection();
			}

			TextInputAction::DeleteLeftChar => driver.backdelete(),
			TextInputAction::DeleteLeftWord => driver.backdelete_word(),
			TextInputAction::DeleteRightChar => driver.delete(),
			TextInputAction::DeleteRightWord => driver.delete_word(),

			TextInputAction::MoveLeftChar if is_selecting => driver.select_left(),
			TextInputAction::MoveLeftWord if is_selecting && is_password => driver.select_to_line_start(),
			TextInputAction::MoveLeftWord if is_selecting => driver.select_word_left(),
			TextInputAction::MoveRightChar if is_selecting => driver.select_right(),
			TextInputAction::MoveRightWord if is_selecting && is_password => driver.select_to_line_end(),
			TextInputAction::MoveRightWord if is_selecting => driver.select_word_right(),

			TextInputAction::MoveLeftChar => driver.move_left(),
			TextInputAction::MoveLeftWord if is_password => driver.move_to_line_start(),
			TextInputAction::MoveLeftWord => driver.move_word_left(),
			TextInputAction::MoveRightChar => driver.move_right(),
			TextInputAction::MoveRightWord if is_password => driver.move_to_line_end(),
			TextInputAction::MoveRightWord => driver.move_word_right(),

			TextInputAction::MoveLineStart if is_selecting => driver.select_to_line_start(),
			TextInputAction::MoveLineEnd if is_selecting => driver.select_to_line_end(),
			TextInputAction::MoveTextStart if is_selecting => driver.select_to_text_start(),
			TextInputAction::MoveTextEnd if is_selecting => driver.select_to_text_end(),
			TextInputAction::MoveLineStart => driver.move_to_line_start(),
			TextInputAction::MoveLineEnd => driver.move_to_line_end(),
			TextInputAction::MoveTextStart => driver.move_to_text_start(),
			TextInputAction::MoveTextEnd => driver.move_to_text_end(),

			TextInputAction::MoveUpLine if is_selecting => driver.select_up(),
			TextInputAction::MoveDownLine if is_selecting => driver.select_down(),

			TextInputAction::MoveUpLine => driver.move_up(),
			TextInputAction::MoveDownLine => driver.move_down(),
			TextInputAction::MoveUpParagraph => driver.move_up(),
			TextInputAction::MoveDownParagraph => driver.move_down(),

			TextInputAction::NewLine if tis.multiline => driver.insert_or_replace_selection("\n"),
			TextInputAction::NewLine => self.is_editing_text = false,
			TextInputAction::SubmitPress if tis.multiline => driver.insert_or_replace_selection("\n"),
			TextInputAction::SubmitRelease if tis.multiline => self.is_editing_text = false,
			TextInputAction::SubmitPress => {
				self.set_focus_pressed(true);
				self.is_editing_text = false;
			}
			TextInputAction::SubmitRelease => {
				self.set_focus_pressed(false);
				self.is_editing_text = true;
			}

			TextInputAction::SelectAll => driver.select_all(),
			TextInputAction::Preedit => {
				if text.is_empty() {
					driver.clear_compose();
				} else {
					driver.set_compose(text, preedit_cursor)
				}
			}
			TextInputAction::Commit => driver.insert_or_replace_selection(text),
			TextInputAction::Copy => {
				if let Some(clipboard) = &mut self.clipboard
					&& let Some(selected_text) = driver.editor.selected_text()
					&& let Err(e) = clipboard.set_text(selected_text)
				{
					tracing::error!("Cannot copy to clipboard: {e}")
				}
			}
			TextInputAction::Cut => {
				if let Some(clipboard) = &mut self.clipboard
					&& let Some(selected_text) = driver.editor.selected_text()
				{
					if let Err(e) = clipboard.set_text(selected_text) {
						tracing::error!("Cannot cut to clipboard: {e}")
					} else {
						driver.delete_selection();
					}
				}
			}
			TextInputAction::Paste => {
				if let Some(clipboard) = &mut self.clipboard {
					match clipboard.get_text() {
						Ok(content) => {
							if tis.multiline {
								driver.insert_or_replace_selection(&content);
							} else {
								let content = content.replace(['\r', '\n'], " ");
								driver.insert_or_replace_selection(&content);
							}
						}
						Err(e) => tracing::error!("Cannot paste from clipboard: {e}"),
					}
				}
			}
		}

		true
	}

	/// Get the widget corresponding to this widget ID.
	#[deprecated = "Use `&ui.widgets[wid]` instead."]
	pub fn widget(&self, wid: WidgetId) -> &Widget {
		&self.widgets[wid]
	}

	/// Get the widget corresponding to this widget ID.
	#[deprecated = "Use `&mut ui.widgets[wid]` instead."]
	pub fn widget_mut(&mut self, wid: WidgetId) -> &mut Widget {
		&mut self.widgets[wid]
	}

	/// Get the widget ID corresponding to this widget key.
	#[deprecated = "Use `ui.widgets.get_id_from_key_hash(key)` instead."]
	pub fn widget_id_from_key_hash(&self, key: WidgetKeyHash) -> Option<WidgetId> {
		self.widgets.get_id_from_key_hash(key)
	}

	/// Get the widget corresponding to this widget key.
	#[deprecated = "Use `ui.widgets.get_from_key_hash(key)` instead."]
	pub fn widget_from_key_hash(&self, key: WidgetKeyHash) -> Option<&Widget> {
		self.widgets.get_from_key_hash(key)
	}

	/// Get the widget corresponding to this widget key.
	#[deprecated = "Use `ui.widgets.get_from_key_hash_mut(key)` instead."]
	pub fn widget_from_key_hash_mut(&mut self, key: WidgetKeyHash) -> Option<&mut Widget> {
		self.widgets.get_from_key_hash_mut(key)
	}

	/// Get a view of the entire flat array of widgets.
	#[inline(always)]
	pub fn widgets(&self) -> &[Widget] {
		self.widgets.as_slice()
	}

	/// Get the currently hovered widget.
	/// If several widgets are hovered at the same time,
	/// the last deepest leaf widget takes priority.
	pub fn curr_hovered_widget(&self) -> Option<&Widget> {
		self.curr_debug_hovered
			.and_then(|(_, hovered)| self.widgets.get(hovered))
	}

	/// The delta time between this frame and the previous one. Used for animations.
	#[inline(always)]
	pub fn dt(&self) -> f32 {
		self.dt
	}

	/// Size of the image corresponding to this handle.
	#[inline(always)]
	pub fn image_size(&self, handle: TextureHandle) -> UVec2 {
		self.image_sizes[&handle]
	}

	/// Last texture size of the renderer's quad-tree glyph atlas.
	#[inline(always)]
	pub fn last_quadlas_texture_size(&self) -> u32 {
		self.last_quadlas_texture_size
	}

	/// Size of the UI's viewport. It is usually equal to `window_size / scale_factor`.
	#[inline(always)]
	pub fn viewport_size(&self) -> Vec2 {
		self.viewport_size
	}

	/// Scale factor of the UI.
	pub fn scale_factor(&self) -> f32 {
		self.scale_factor
	}

	/// Set the scale factor of the UI.
	pub fn set_scale_factor(&mut self, scale_factor: f32) {
		self.scale_factor = scale_factor;
		self.text_context.set_scale_factor(scale_factor);
		self.text_layouts.clear(); // Clear all text layouts so that they automatically get rebuilt on the next redraw
	}
}

pub struct TextLayoutState {
	last_touched_frame: u64,
	pub text_layout: TextLayout,
}

/// Borders that are a bit wider than a whole number of pixels look blurry on one side.
fn snap_border_to_pixels(width: Vec4, scale_factor: f32) -> Vec4 {
	if scale_factor.fract() == 0.0 {
		return width;
	}
	let pixels = (width * scale_factor).round().max(width.min(Vec4::ONE).ceil());
	pixels / scale_factor
}

fn rrect_to_rotating(rrect: &HyperQuad, rotation: f32) -> HyperQuad {
	HyperQuad {
		pos: rrect.pos + rrect.size / 2.0,
		rotation,
		origin: Vec2::splat(0.5),
		..*rrect
	}
}

#[derive(Default)]
pub(crate) struct DebugWireframe {
	pub buffer: Vec<DebugStripVertex>,
	strip_id: Option<DebugStripId>,
	prev_length: usize,
}

pub(crate) fn push_rect_wireframe(buffer: &mut Vec<DebugStripVertex>, pos: Vec2, size: Vec2, color: Color) {
	buffer.push(DebugStripVertex::new(pos, 5.0, color));
	buffer.push(DebugStripVertex::new(vec2(pos.x + size.x, pos.y), 5.0, color));
	buffer.push(DebugStripVertex::new(vec2(pos.x + size.x, pos.y), 5.0, color));
	buffer.push(DebugStripVertex::new(pos + size, 5.0, color));
	buffer.push(DebugStripVertex::new(pos + size, 5.0, color));
	buffer.push(DebugStripVertex::new(vec2(pos.x, pos.y + size.y), 5.0, color));
	buffer.push(DebugStripVertex::new(vec2(pos.x, pos.y + size.y), 5.0, color));
	buffer.push(DebugStripVertex::new(pos, 5.0, color));
}
