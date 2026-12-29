use std::{borrow::Cow, f32::consts::PI};

use cursor_icon::CursorIcon;
use frienderer::glam::{Vec2, Vec4, vec2, vec4};
use frienderer::parley::Alignment;
use frienderer::{Color, Renderer, TextureHandle};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::DEBUG_HIGHLIGHT_COLOR;
use crate::{
	Anchor, FlexDirection, StableIshPerfCounter, TextProps, UiContext, WidgetId, WidgetKey, WidgetKeyHash,
	WidgetLayout, WidgetPadding, WidgetReaction, WidgetSize, WidgetTextProp,
	anime::{AnimSodProps, PX_EPSILON, SecondOrderDynamics},
	components::{ButtonColors, MonoScrollViewState, Split, SplitDirection, ToggleSwitchColors, UingMaterialIcon},
	layout::Axis,
	prelude::{Af, FILL, FILL_RESPECT_HUG, HUG, HUG_ROUND, Wf, fixed},
	theme::forgejo_dark,
	wk,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum InspectorPage {
	#[default]
	WidgetTree,
	Profiling,
	Textures,
	About,
	Custom(usize),
}

const BUILTIN_PAGES: &[(&str, InspectorPage)] = &[
	("Widget tree", InspectorPage::WidgetTree),
	("Profiling", InspectorPage::Profiling),
	("Textures", InspectorPage::Textures),
	("About", InspectorPage::About),
];

#[derive(Debug, Clone)]
pub struct InspectorCustomPage {
	pub name: Cow<'static, str>,
	pub page: fn(&mut UiContext, WidgetKey) -> WidgetReaction,
}

#[derive(Debug, Clone, Copy)]
struct AboutImages {
	spey_pfp: TextureHandle,
	opengl_logo: TextureHandle,
	rust_logo: TextureHandle,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InspectorOpenState {
	#[default]
	Closed,
	Opening,
	Open,
	Closing,
}

fn inspector_anim_sod_props() -> AnimSodProps {
	AnimSodProps::new(8.0, 1.0, 0.0)
}

#[derive(Default)]
pub struct InspectorState {
	pub overlay_split: Split,
	page: InspectorPage,
	open: InspectorOpenState,

	min_size_on_open: f32,
	size_on_open: f32,
	size_anim_props: AnimSodProps,
	size_anim: SecondOrderDynamics<f32>,

	pub custom_pages: Vec<InspectorCustomPage>,

	// widget tree page state
	split: Split,
	line_states: Vec<InspectorLineState>,
	rsv: MonoScrollViewState,
	selected_widget: Option<WidgetKey>,
	collapsed_widgets: FxHashSet<WidgetKeyHash>,

	// about page images
	about_images: Option<AboutImages>,
}

impl InspectorState {
	pub fn new_down() -> Self {
		Self {
			overlay_split: Split::fixed(SplitDirection::Down, 0.0).fudge_factor(7.0),
			page: InspectorPage::WidgetTree,
			open: InspectorOpenState::Closed,

			min_size_on_open: 0.0,
			size_on_open: 400.0,
			size_anim_props: inspector_anim_sod_props(),
			size_anim: SecondOrderDynamics::default(),

			custom_pages: Vec::new(),

			split: Split::fixed(SplitDirection::Right, 400.0)
				.min_size(400.0)
				.fudge_factor(9.0),
			line_states: Vec::new(),
			rsv: MonoScrollViewState::new(0, 32.0, 0.0),
			selected_widget: None,
			collapsed_widgets: FxHashSet::default(),

			about_images: None,
		}
	}

	pub fn new_right() -> Self {
		Self {
			overlay_split: Split::fixed(SplitDirection::Right, 0.0),
			page: InspectorPage::WidgetTree,
			open: InspectorOpenState::Closed,

			min_size_on_open: 400.0,
			size_on_open: 400.0,
			size_anim_props: inspector_anim_sod_props(),
			size_anim: SecondOrderDynamics::default(),

			custom_pages: Vec::new(),

			split: Split::fixed(SplitDirection::Down, 400.0),
			line_states: Vec::new(),
			rsv: MonoScrollViewState::new(0, 32.0, 0.0),
			selected_widget: None,
			collapsed_widgets: FxHashSet::default(),

			about_images: None,
		}
	}

	pub fn open(&mut self) {
		self.size_anim.reset_state(self.overlay_split.size);
		self.open = InspectorOpenState::Opening;
	}

	pub fn set_already_open(&mut self) {
		self.size_anim.reset_state(self.size_on_open);
		self.overlay_split.size = self.size_on_open;
		self.overlay_split.min_size = self.min_size_on_open;
		self.open = InspectorOpenState::Open;
	}

	pub fn close(&mut self) {
		self.size_anim.reset_state(self.overlay_split.size);
		self.overlay_split.min_size = 0.0;
		self.open = InspectorOpenState::Closing;
	}

	pub fn set_already_closed(&mut self) {
		self.size_anim.reset_state(0.0);
		self.overlay_split.size = 0.0;
		self.overlay_split.min_size = 0.0;
		self.open = InspectorOpenState::Closed;
	}

	pub fn toggle(&mut self) {
		match self.open {
			InspectorOpenState::Opening | InspectorOpenState::Open => self.close(),
			InspectorOpenState::Closed | InspectorOpenState::Closing => self.open(),
		}
	}

	pub fn open_state(&self) -> InspectorOpenState {
		self.open
	}

	pub fn already_open(mut self) -> Self {
		self.set_already_open();
		self
	}

	pub fn should_request_next_frame(&self) -> bool {
		matches!(self.open, InspectorOpenState::Opening | InspectorOpenState::Closing)
	}

	fn update_size(&mut self, dt: f32) {
		match self.open {
			InspectorOpenState::Closed => {}
			InspectorOpenState::Opening => {
				let (size, fsize) = self.size_anim.update(dt, self.size_on_open, &self.size_anim_props);
				if fsize.abs() <= PX_EPSILON {
					self.set_already_open();
				}
				self.overlay_split.size = size.round();
			}
			InspectorOpenState::Open => self.size_on_open = self.overlay_split.size,
			InspectorOpenState::Closing => {
				let (size, fsize) = self.size_anim.update(dt, 0.0, &self.size_anim_props);
				if fsize.abs() <= PX_EPSILON {
					self.set_already_closed();
				}
				self.overlay_split.size = size.round();
			}
		}
	}
}

/// State for a line in the widget tree page of the inspector
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InspectorLineState {
	id: WidgetId,
	key_hash: WidgetKeyHash,
	indent_level: u32,
	collapsed: bool,
}

const WIDGET_INFO_FIELD_HEIGHT: f32 = 24.0;
pub(crate) const DEBUG_PADDING_COLOR: u32 = 0x45ff8000;

/// Widget inspector
impl UiContext {
	pub fn inspector(
		&mut self,
		title: &str,
		key: WidgetKey,
		debug_layer: u32,
		state: &mut InspectorState,
		inspected_root: WidgetId,
		overlay_root: WidgetId,
		renderer: &mut Renderer,
	) -> WidgetReaction {
		state.update_size(self.dt());

		if state.should_request_next_frame() {
			self.request_next_frame();
		}

		// Handle debug hovering for widget selection
		let mut debug_hovered_widget_key = None;
		{
			if self.widget_debug_selection_level == debug_layer
				&& let Some(debug_hovered_widget) = self.curr_hovered_widget()
				&& debug_hovered_widget.props.debug_layer + 1 == debug_layer
			{
				debug_hovered_widget_key = Some(debug_hovered_widget.key);

				if self.mouse().l_pressed_end() {
					state.selected_widget = debug_hovered_widget_key;

					if let Some(index) = (state.line_states.iter().enumerate())
						.find(|(_, l)| l.key_hash == debug_hovered_widget.key.hash())
						.map(|(i, _)| i)
					{
						state.rsv.goto(index as f64);
					}
				}
			}

			if self.widget_debug_selection_level == debug_layer && self.mouse().l_pressed_end() {
				self.widget_debug_selection_level = 0;
			}
		}

		let frame = (self.build_widget(wk!([key])))
			.tag("WidgetInspector")
			.debug_layer(debug_layer)
			.box_shadow(0x00000040, 10.0, Vec2::ZERO)
			.size_fill()
			.flex_col(0.0)
			.build();
		{
			let header = (self.build_widget(wk!([key])))
				.debug_layer(debug_layer)
				.size_wh(FILL, HUG_ROUND)
				.color(forgejo_dark::BG1)
				.border(forgejo_dark::BG_BORDER, vec4(1.0, 0.0, 1.0, 0.0), Vec4::ZERO)
				.pad_hv(16.0, 0.0)
				.flex_row(10.0)
				.scrollable_x()
				.build();
			{
				let header_title = (self.build_widget(wk!([key])))
					.debug_layer(debug_layer)
					.size_hug_round()
					.pad_hv(0.0, 8.0)
					.flex_row(10.0)
					.build();
				{
					let title = (self.text(wk!([key]), title, &TextProps::default_sans(20.0)))
						.debug_layer(debug_layer)
						.center_left()
						.build();
					self.add_child(header_title, title);

					let (btn_color_idle, btn_color_active) = match self.widget_debug_selection_level == debug_layer {
						true => (DEBUG_HIGHLIGHT_COLOR | 0x40, DEBUG_HIGHLIGHT_COLOR),
						false => (0, 0xffffff00),
					};

					let debug_hover_btn_colors = ButtonColors {
						regular: (btn_color_idle, 0),
						hovered: (btn_color_active | 0x80, 0),
						pressed: (btn_color_active | 0x40, 0),
					};

					let debug_hover_btn = (self.btn_box(wk!([key]), debug_hover_btn_colors))
						.add_flags(Wf::BYPASS_ACT_ON_PRESS)
						.debug_layer(debug_layer)
						.size_hug_round()
						.center()
						.pad_all(4.0)
						.border_radius(Vec4::splat(4.0))
						.build();
					{
						let icon = self
							.internal_icon(
								wk!([key]),
								UingMaterialIcon::HighlightMouseCursor,
								20.0,
								forgejo_dark::TEXT_FG,
							)
							.debug_layer(debug_layer)
							.center_left()
							.build();
						self.add_child(debug_hover_btn, icon);

						if debug_hover_btn.l_clicked() {
							self.widget_debug_selection_level = debug_layer;
							state.page = InspectorPage::WidgetTree;
						}
					}
					self.add_child(header_title, debug_hover_btn);
				}
				self.add_child(header, header_title);

				let header_tabs = (self.build_widget(wk!([key])))
					.debug_layer(debug_layer)
					.bottom_left()
					.size_wh(HUG_ROUND, FILL)
					.pad_trbl(4.0, 0.0, 0.0, 0.0)
					.flex_row(2.0)
					.build();
				{
					for (page_name, page_variant) in BUILTIN_PAGES.iter().copied().chain(
						(state.custom_pages.iter().enumerate())
							.map(|(i, p)| (p.name.as_ref(), InspectorPage::Custom(i))),
					) {
						let ((background, border), hovers) = if state.page == page_variant {
							let idles = (DEBUG_HIGHLIGHT_COLOR | 0x80, DEBUG_HIGHLIGHT_COLOR | 0xff);
							(idles, idles)
						} else {
							let idles = (forgejo_dark::BTN_BG, forgejo_dark::BTN_BORDER);
							let hovers = (forgejo_dark::BTN_HOVER_BG, forgejo_dark::BTN_HOVER_BORDER);
							(idles, hovers)
						};

						let page_idx = match page_variant {
							InspectorPage::WidgetTree => 0,
							InspectorPage::Profiling => 1,
							InspectorPage::Textures => 2,
							InspectorPage::About => 3,
							InspectorPage::Custom(n) => 4 + n,
						};

						let page_selector_colors = ButtonColors {
							regular: (background, border),
							hovered: hovers,
							pressed: (forgejo_dark::BTN_PRESS_BG, forgejo_dark::BTN_PRESS_BORDER),
						};

						let page_selector_btn = (self.btn_box(wk!([key], page_idx), page_selector_colors))
							.debug_layer(debug_layer)
							.color(background)
							.border_width(vec4(1.0, 1.0, 0.0, 1.0))
							.pad_hv(12.0, 0.0)
							.size_wh(HUG_ROUND, FILL)
							.flex_row(0.0)
							.build();
						{
							let page_name_text = self
								.text(
									wk!([key], page_idx),
									page_name,
									&TextProps::default_sans(16.0).align(Alignment::Right),
								)
								.debug_layer(debug_layer)
								.center()
								.build();
							self.add_child(page_selector_btn, page_name_text);
						}
						if page_selector_btn.l_clicked() {
							state.page = page_variant;
						}
						self.add_child(header_tabs, page_selector_btn);
					}
				}
				self.add_child(header, header_tabs);

				let spacer = (self.build_widget(wk!([key])))
					.debug_layer(debug_layer)
					.size_fill()
					.build();
				self.add_child(header, spacer);

				let app_fps = self.app_perf_counter.average_fps();
				let app_ms = self.app_perf_counter.average_period_millis();

				let fps_text = self
					.text(
						wk!([key]),
						&format!("{:.2} fps ({:.2} ms)", app_fps, app_ms),
						&TextProps::default_sans(14.0),
					)
					.debug_layer(debug_layer)
					.center_left()
					.build();
				self.add_child(header, fps_text);
			}
			self.add_child(frame, header);

			let page = match state.page {
				InspectorPage::WidgetTree => {
					self.page_widget_tree(key, state, inspected_root, overlay_root, debug_hovered_widget_key)
				}
				InspectorPage::Profiling => self.page_profiling(key),
				InspectorPage::Textures => self.page_textures(key),
				InspectorPage::About => self.page_about(key, state, renderer),
				InspectorPage::Custom(n) => (state.custom_pages[n].page)(self, key),
			};
			self.widgets.depth_first_traverse_forward(page.id(), |widgets, wid, _| {
				widgets[wid].props.debug_layer = debug_layer;
				true
			});
			self.add_child(frame, page);
		}
		frame
	}

	fn page_widget_tree(
		&mut self,
		key: WidgetKey,
		state: &mut InspectorState,
		inspected_root: WidgetId,
		overlay_root: WidgetId,
		debug_hovered_widget_key: Option<WidgetKey>,
	) -> WidgetReaction {
		// Update inspector widget tree state
		state.line_states.clear();

		self.widgets.depth_first_traverse_forward(inspected_root, |widgets, traversed_widget, indent_level| {
			let widget_key = widgets[traversed_widget].key;
			let collapsed = state.collapsed_widgets.contains(&widget_key.hash());

			state.line_states.push(InspectorLineState {
				id: traversed_widget,
				key_hash: widget_key.hash(),
				indent_level,
				collapsed,
			});

			!collapsed
		});

		state.rsv.element_count = state.line_states.len();

		let body = self.split(
			&mut state.split,
			wk!([key]),
			|b| b.size_fill().color(0x000000ff),
			(forgejo_dark::BG_BORDER, (DEBUG_HIGHLIGHT_COLOR | 0xff)),
		);

		{
			let tree_view_padding = match state.overlay_split.direction {
				SplitDirection::Right => WidgetPadding::trbl(0.0, 0.0, 0.0, 5.0),
				_ => WidgetPadding::trbl(0.0, 5.0, 0.0, 0.0),
			};

			// Needed because it seems like lines can be hovered at the same time...
			let mut was_any_line_hovered = false;

			let widget_tree_view = (self.build_widget(wk!([key])))
				.size_fill()
				.flex_row(0.0)
				.padding(tree_view_padding)
				.build();
			{
				let scroll_view_padding = WidgetPadding::all(4.0);
				let scroll_view = self.mono_scroll_view(
					wk!([key]),
					|b| {
						b.clip_content()
							.drag_scrollable()
							.size_fill()
							.padding(scroll_view_padding)
					},
					&mut state.rsv,
					|ui, index| {
						let line_state = state.line_states[index];

						let line = (ui.build_widget(wk!([key], index)))
							.clickable()
							.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
							.color(0)
							.border(DEBUG_HIGHLIGHT_COLOR | 0xff, Vec4::ZERO, Vec4::ZERO)
							.size_wh(FILL_RESPECT_HUG, HUG)
							.pad_trbl(4.0, 6.0, 4.0, 6.0 + 24.0 * line_state.indent_level as f32)
							.flex_row(10.0)
							.build();
						{
							let (
								target_key,
								rect,
								layout,
								children_count,
								flags,
								text_key,
								tag,
								padding,
								pressed,
								hovered,
							) = {
								let widget = &ui.widgets[line_state.id];
								(
									widget.key,
									widget.solved_rect(),
									widget.props.layout,
									widget.children_count(),
									widget.props.flags,
									widget.props.text,
									widget.props.tag,
									widget.props.padding,
									widget.reaction.l_held(),
									widget.reaction.hovered(),
								)
							};

							if line.hovered() && !was_any_line_hovered {
								was_any_line_hovered = true;
								let overlay_pos = ui.widgets[overlay_root].solved_rect().pos;
								let border_width = padding.as_vec4();
								let widget_debug_selection_sod_props = ui.widget_debug_selection_sod_props;
								let widget_overlay = (ui.build_widget(wk!([key])))
									.pos(rect.pos - overlay_pos)
									.size_fixed(rect.size.x, rect.size.y)
									.color(DEBUG_HIGHLIGHT_COLOR | 0x80)
									.border(DEBUG_PADDING_COLOR | 0x80, border_width, Vec4::ZERO)
									.anim_flags(Af::SOLVED_RECT | Af::BORDER_WIDTH)
									.anim_pos_curve(widget_debug_selection_sod_props)
									.build();
								ui.add_child(overlay_root, widget_overlay);
							}
							if line.l_clicked() {
								state.selected_widget = Some(target_key);
							}

							let line_bg_color = match () {
								_ if state.selected_widget == Some(target_key) => DEBUG_HIGHLIGHT_COLOR | 0x80,
								_ if line.l_held() => 0xffffff20,
								_ if line.hovered() || debug_hovered_widget_key == Some(target_key) => 0xffffff40,
								_ => 0x00000000,
							};
							let line_border_width = match () {
								_ if pressed => 6.0,
								_ if hovered => 2.0,
								_ => 0.0,
							};
							let line_props = &mut ui.widgets[line.id()].props;
							line_props.color = line_bg_color;
							line_props.border_width = Vec4::splat(line_border_width);

							if children_count > 0 {
								let collapse_btn_colors = ButtonColors {
									regular: (0, 0),
									hovered: (0x80, 0),
									pressed: (0x40, 0),
								};

								let collapse_btn = (ui.btn_box(wk!([target_key], index), collapse_btn_colors))
									.size_hug_round()
									.center()
									.pad_all(4.0)
									.border_radius(Vec4::splat(4.0))
									.build();
								{
									// line_state.collapsed
									let collapse_icon = ui
										.internal_icon(
											wk!([target_key], index),
											UingMaterialIcon::ChevronRight,
											14.0,
											forgejo_dark::TEXT_FG,
										)
										.center()
										.anim_flags(Af::ROTATION)
										.anim_pos_curve(AnimSodProps::new(8.0, 1.0, 0.0))
										.rotation(if line_state.collapsed { 0.0 } else { PI / 2.0 })
										.build();
									ui.add_child(collapse_btn, collapse_icon);
								}
								if collapse_btn.l_clicked() {
									if line_state.collapsed {
										state.collapsed_widgets.remove(&line_state.key_hash);
									} else {
										state.collapsed_widgets.insert(line_state.key_hash);
									}
								}
								ui.add_child(line, collapse_btn);
							}

							let tag = if tag.is_empty() { "Widget" } else { tag };

							let title = (ui.text(wk!([target_key], index), tag, &TextProps::default_mono(14.0)))
								.center_left()
								.build();
							ui.add_child(line, title);

							let default_fg = 0x000000ff;
							let default_bg = 0xccccccff;

							// Layout badge
							if !(layout == WidgetLayout::Stacked && children_count == 0) {
								let (layout_text, bg) = match layout {
									WidgetLayout::Stacked => ("stacked", DEBUG_HIGHLIGHT_COLOR | 0xff),
									WidgetLayout::Flex { direction, .. } => match direction {
										FlexDirection::Horizontal => ("flex-row", 0xffbf00ff),
										FlexDirection::Vertical => ("flex-col", 0xff318eff),
									},
									WidgetLayout::Table { direction, .. } => match direction {
										FlexDirection::Horizontal => ("table-row", 0xffd365ff),
										FlexDirection::Vertical => ("table-col", 0xff87c1ff),
									},
								};
								let badge_layout =
									ui.widget_line_badge(wk!([target_key], index), layout_text, default_fg, bg, true);
								ui.add_child(line, badge_layout);
							}

							if flags.has(Wf::TEXT_INPUT | Wf::PASSWD_INPUT) {
								let badge_input = ui.widget_line_badge(
									wk!([target_key], index),
									"input",
									default_fg,
									default_bg,
									true,
								);
								ui.add_child(line, badge_input);
							}

							if flags.has(Wf::CAPTURE_HOVER) {
								let badge_input = ui.widget_line_badge(
									wk!([target_key], index),
									"scroll",
									default_fg,
									default_bg,
									true,
								);
								ui.add_child(line, badge_input);
							}

							// Children count
							if children_count > 0 {
								let children_count_text = format!("[{children_count}]");
								let badge_children_count = ui.widget_line_badge(
									wk!([target_key], index),
									&children_count_text,
									default_fg,
									default_bg,
									true,
								);
								ui.add_child(line, badge_children_count);
							}

							// Position badge
							let pos_text = format!("pos = {:.1}:{:.1}", rect.pos.x, rect.pos.y);
							let badge_pos = ui.widget_line_badge(
								wk!([target_key], index),
								&pos_text,
								0xff72aaff,
								0xff0066ff,
								false,
							);
							ui.add_child(line, badge_pos);

							// Size badge
							let size_text = format!("size = {:.1}:{:.1}", rect.size.x, rect.size.y);
							let badge_size = ui.widget_line_badge(
								wk!([target_key], index),
								&size_text,
								0x98ffc6ff,
								0x00ff9dff,
								false,
							);
							ui.add_child(line, badge_size);

							// Text
							match text_key {
								WidgetTextProp::None => {}
								WidgetTextProp::Text(wtk) => {
									let text = &format!(
										"{:?}",
										ui.text_layout_state(wtk).map(|tlstate| tlstate.text_layout.text())
									);

									let text = ui
										.text(wk!([target_key], index), text, &TextProps::default_mono(12.0))
										.center_left()
										.build();
									ui.add_child(line, text);
								}
								WidgetTextProp::Input(wkh) => {
									if let Some(tis) = ui.get_text_input(wkh) {
										let text = &format!("{:?}", tis.editor.raw_text());

										let text = ui
											.text(wk!([target_key], index), text, &TextProps::default_mono(12.0))
											.center_left()
											.build();
										ui.add_child(line, text);
									}
								}
							}

							let src_path_container = (ui.build_widget(wk!([target_key], index)))
								.clip_content()
								.size_fill()
								.build();
							{
								let src_path = ui
									.text(
										wk!([target_key], index),
										target_key.src_path(),
										&TextProps::default_mono(12.0)
											.color(forgejo_dark::TEXT_FG & 0xffffff00 | 0x000000cc),
									)
									.center_right()
									.build();
								ui.add_child(src_path_container, src_path);
							}
							ui.add_child(line, src_path_container);
						}
						line
					},
				);
				self.add_child(widget_tree_view, scroll_view);

				let scrollbar = self.mono_scrollbar(
					wk!([key]),
					|b| {
						b.color(forgejo_dark::BG1)
							.border(forgejo_dark::BG_BORDER, Vec4::splat(2.0), Vec4::ZERO)
							.size_wh(fixed(16.0), FILL)
					},
					|b| b.color(forgejo_dark::BTN_BG),
					ButtonColors {
						regular: (0, 0),
						hovered: (forgejo_dark::BTN_HOVER_BG, forgejo_dark::BTN_HOVER_BORDER),
						pressed: (forgejo_dark::BTN_PRESS_BG, forgejo_dark::BTN_PRESS_BORDER),
					},
					&mut state.rsv,
				);
				self.add_child(widget_tree_view, scrollbar);
			}
			self.add_child(body.former, widget_tree_view.id());
		}

		//// //// //// //// SPLIT SEPARATION //// //// //// ////

		{
			// widget info dump

			if let Some(csw_key) = state.selected_widget
				&& let Some(widget_id) = self.widgets.get_id_from_key_hash(csw_key.hash())
			{
				let info_block_padding = match state.overlay_split.direction {
					SplitDirection::Right | SplitDirection::Left => WidgetPadding::trbl(1.0, 0.0, 0.0, 0.0),
					_ => WidgetPadding::trbl(0.0, 0.0, 0.0, 1.0),
				};

				let info_block = (self.build_widget(wk!([key])))
					.color(forgejo_dark::BG1)
					.padding(info_block_padding)
					.clip_content()
					.scrollable()
					.size_fill()
					.flex_col(0.0)
					.build();
				{
					let box_model_header = self.widget_info_header(wk!([key]), "Box model");
					self.add_child(info_block, box_model_header);

					let box_header_radius = vec4(8.0, 0.0, 0.0, 8.0);
					let box_footer_radius = vec4(0.0, 8.0, 8.0, 0.0);
					let box_header_padding = WidgetPadding::trbl(8.0, 12.0, 4.0, 12.0);
					let bbh_bg = 0x202020ff;
					let bbh_bd = 0x404040ff;
					let box_spacing = 40.0;

					let box_model = (self.build_widget(wk!([key])))
						.color(0x000000ff)
						.pad_hv(16.0, box_spacing)
						.size_wh(FILL, HUG_ROUND)
						.build();
					{
						let outer_dimension = self.widgets[widget_id].solved_rect().size;

						let border_of_the_border = (self.build_widget(wk!([key])))
							.border(bbh_bg, Vec4::splat(box_spacing), Vec4::ZERO)
							.size_wh(FILL, HUG_ROUND)
							.build();
						{
							let disclaimer = self
								.text(
									wk!([key]),
									"*border extends inward.",
									&TextProps::default_sans(12.0).color(0xffffff80),
								)
								.anchor_origin(Anchor::TOP_RIGHT, Anchor::BOTTOM_RIGHT)
								.pos(vec2(0.0, -2.0))
								.build();
							self.add_child(border_of_the_border, disclaimer);

							let border_box = (self.build_widget(wk!([key])))
								.border(bbh_bd, Vec4::ONE, Vec4::ZERO)
								.pad_all(box_spacing)
								.size_wh(FILL, HUG_ROUND)
								.build();
							{
								let padding_box_header = (self.build_widget(wk!([key])))
									.border(DEBUG_HIGHLIGHT_COLOR | 0xff, Vec4::splat(box_spacing), Vec4::ZERO)
									.anchor_origin(Anchor::TOP_LEFT, Anchor::BOTTOM_LEFT)
									.pad_all(box_spacing)
									.size_hug_round()
									.border_radius(box_header_radius)
									.padding(box_header_padding)
									.build();
								{
									let padding_text = self
										.text(wk!([key]), "padding", &TextProps::default_mono(14.0).color(0x000000cc))
										.build();
									self.add_child(padding_box_header, padding_text);
								}
								self.add_child(border_box, padding_box_header);

								let padding_bg = (self.build_widget(wk!([key])))
									.border(DEBUG_HIGHLIGHT_COLOR | 0x40, Vec4::splat(box_spacing), Vec4::ZERO)
									.pad_all(box_spacing)
									.size_fill()
									.build();
								self.add_child(border_box, padding_bg);

								let padding_box = (self.build_widget(wk!([key])))
									.border(DEBUG_HIGHLIGHT_COLOR | 0xff, Vec4::ONE, Vec4::ZERO)
									.pad_all(box_spacing)
									.size_wh(FILL, HUG_ROUND)
									.build();
								{
									let inner_box_header = (self.build_widget(wk!([key])))
										.border(0xff4580ff, Vec4::splat(box_spacing), Vec4::ZERO)
										.anchor_origin(Anchor::TOP_LEFT, Anchor::BOTTOM_LEFT)
										.pad_all(box_spacing)
										.size_hug_round()
										.border_radius(box_header_radius)
										.padding(box_header_padding)
										.build();
									{
										let padding_text = self
											.text(wk!([key]), "inner", &TextProps::default_mono(14.0).color(0x000000cc))
											.build();
										self.add_child(inner_box_header, padding_text);
									}
									self.add_child(padding_box, inner_box_header);

									let inner_box = (self.build_widget(wk!([key])))
										.color(0xff458040)
										.border(0xff4580ff, Vec4::splat(1.0), Vec4::ZERO)
										.pad_all(8.0)
										.size_wh(FILL, HUG_ROUND)
										.build();
									{
										let inner_dimension =
											outer_dimension - self.widgets[widget_id].props.padding.sum_hv();

										let text = self
											.text(
												wk!([key]),
												&format!("{}x{}", inner_dimension.x, inner_dimension.y),
												&TextProps::default_mono(14.0),
											)
											.center()
											.build();
										self.add_child(inner_box, text);
									}
									self.add_child(padding_box, inner_box);
								}
								self.add_child(border_box, padding_box);

								// padding values
								#[rustfmt::skip]
								{
									let padding = self.widgets[widget_id].props.padding;

									let border_value_t = self.box_model_value(wk!([key]), box_spacing, padding.t, Axis::Y, Anchor::TOP_CENTER);
									self.add_child(border_box, border_value_t);

									let border_value_r = self.box_model_value(wk!([key]), box_spacing, padding.r, Axis::X, Anchor::CENTER_RIGHT);
									self.add_child(border_box, border_value_r);

									let border_value_t = self.box_model_value(wk!([key]), box_spacing, padding.b, Axis::Y, Anchor::BOTTOM_CENTER);
									self.add_child(border_box, border_value_t);

									let border_value_r = self.box_model_value(wk!([key]), box_spacing, padding.l, Axis::X, Anchor::CENTER_LEFT);
									self.add_child(border_box, border_value_r);
								};
							}
							self.add_child(border_of_the_border, border_box);
						}
						self.add_child(box_model, border_of_the_border);

						let border_box_header = (self.build_widget(wk!([key])))
							.anchor_origin(Anchor::TOP_LEFT, Anchor::BOTTOM_LEFT)
							.pad_trbl(8.0, 12.0, 0.0, 12.0)
							.size_hug_round()
							.pos(Vec2::Y)
							.color(bbh_bg)
							.border(bbh_bd, vec4(1.0, 1.0, 0.0, 1.0), box_header_radius)
							.build();
						{
							let border_text = self.text(wk!([key]), "border", &TextProps::default_mono(14.0)).build();
							self.add_child(border_box_header, border_text);
						}
						self.add_child(box_model, border_box_header);

						let outer_dim_box_footer = (self.build_widget(wk!([key])))
							.anchor_origin(Anchor::BOTTOM_RIGHT, Anchor::TOP_RIGHT)
							.pad_trbl(0.0, 12.0, 8.0, 12.0)
							.size_hug_round()
							.pos(Vec2::NEG_Y)
							.color(bbh_bg)
							.border(bbh_bd, vec4(0.0, 1.0, 1.0, 1.0), box_footer_radius)
							.build();
						{
							let outer_dim_text = self
								.text(
									wk!([key]),
									&format!("{}x{}", outer_dimension.x, outer_dimension.y),
									&TextProps::default_mono(14.0),
								)
								.build();
							self.add_child(outer_dim_box_footer, outer_dim_text);
						}
						self.add_child(box_model, outer_dim_box_footer);

						// border values
						#[rustfmt::skip]
						{
							let border = self.widgets[widget_id].props.border_width;

							let border_value_t = self.box_model_value(wk!([key]), box_spacing, border.x, Axis::Y, Anchor::TOP_CENTER);
							self.add_child(box_model, border_value_t);

							let border_value_r = self.box_model_value(wk!([key]), box_spacing, border.y, Axis::X, Anchor::CENTER_RIGHT);
							self.add_child(box_model, border_value_r);

							let border_value_t = self.box_model_value(wk!([key]), box_spacing, border.z, Axis::Y, Anchor::BOTTOM_CENTER);
							self.add_child(box_model, border_value_t);

							let border_value_r = self.box_model_value(wk!([key]), box_spacing, border.w, Axis::X, Anchor::CENTER_LEFT);
							self.add_child(box_model, border_value_r);
						};
					}
					self.add_child(info_block, box_model);

					let properties_header = self.widget_info_header(wk!([key]), "Properties");
					self.add_child(info_block, properties_header);

					let props_list = self.build_widget(wk!([key])).size_hug_round().flex_row(0.0).build();
					{
						// TODO: use grid layout
						let names_bar = (self.build_widget(wk!([key])))
							.color(forgejo_dark::BG0)
							.border(forgejo_dark::BG_BORDER, vec4(0.0, 1.0, 1.0, 0.0), Vec4::ZERO)
							.size_hug_round()
							.pad_all(5.0)
							.flex_col(0.0)
							.build();
						let values_bar = (self.build_widget(wk!([key])))
							.size_wh(FILL, HUG_ROUND)
							.pad_all(5.0)
							.flex_col(0.0)
							.build();
						{
							// source path
							{
								let name = self.widget_info_field_name(wk!([key]), "Source path");
								self.add_child(names_bar, name);

								let value = self.widget_info_field_value_text(wk!([key]), self.widgets[widget_id].key.src_path());
								self.add_child(values_bar, value);
							}

							// key seed (widget link)
							{
								let name = self.widget_info_field_name(wk!([key]), "Key seed");
								self.add_child(names_bar, name);

								let value = self.widget_info_field_value_container(wk!([key]));
								{
									let link =
										self.widget_link(state, key, inspected_root, widget_id, self.widgets[widget_id].key.seed());
									self.add_child(value, link);
								}
								self.add_child(values_bar, value);
							}

							// simple text props
							let wps = &self.widgets[widget_id].props;
							let pairs: &[(&'static str, &str)] = &[
								// widget key info
								("Key discriminator", &format!("{}", self.widgets[widget_id].key.discriminator())),
								("Key hash", &format!("{}", self.widgets[widget_id].key.hash().0)),
								// widget flags info
								(
									"Status",
									match wps.flags.has(Wf::DISABLED) {
										true => "Disabled",
										false => "Enabled",
									},
								),
								("Interaction", {
									if (wps.flags).has_one_of(Wf::FOCUSABLE | Wf::HOVERABLE | Wf::CLICKABLE) {
										// Bruh.
										match (
											wps.flags.has(Wf::FOCUSABLE),
											wps.flags.has(Wf::HOVERABLE),
											wps.flags.has(Wf::CLICKABLE),
										) {
											(true, true, true) /*----*/ => "FOCUS HOVER CLICK",
											(true, true, false) /*---*/ => "FOCUS HOVER      ",
											(true, false, true) /*---*/ => "FOCUS       CLICK",
											(true, false, false) /*--*/ => "FOCUS            ",
											(false, true, true) /*---*/ => "      HOVER CLICK",
											(false, true, false) /*--*/ => "      HOVER      ",
											(false, false, true) /*--*/ => "            CLICK",
											(false, false, false) /*-*/ => "NONE             ",
										}
									} else {
										"NONE"
									}
								}),
								(
									"Cursors",
									&format!("hover:{} click:{}", wps.cursor_icon_on_hover, wps.cursor_icon_on_press),
								),
								("Draw", {
									if (wps.flags).has_one_of(Wf::DRAW_BACKGROUND | Wf::DRAW_BORDER | Wf::DRAW_TEXT) {
										match (
											wps.flags.has(Wf::DRAW_BACKGROUND),
											wps.flags.has(Wf::DRAW_BORDER),
											wps.flags.has(Wf::DRAW_TEXT),
										) {
											(true, true, true) /*----*/ => "BG BORDER TEXT",
											(true, true, false) /*---*/ => "BG BORDER     ",
											(true, false, true) /*---*/ => "BG        TEXT",
											(true, false, false) /*--*/ => "BG            ",
											(false, true, true) /*---*/ => "   BORDER TEXT",
											(false, true, false) /*--*/ => "   BORDER     ",
											(false, false, true) /*--*/ => "          TEXT",
											(false, false, false) /*-*/ => "NONE          ",
										}
									} else {
										"NONE"
									}
								}),
								(
									"Clip Content",
									Self::widget_info_field_value_bool_str(wps.flags.has(Wf::CLIP_CONTENT)),
								),
								(
									"Capture Hover",
									Self::widget_info_field_value_bool_str(wps.flags.has(Wf::CAPTURE_HOVER)),
								),
								(
									"Scroll",
									match (wps.flags.has(Wf::SCROLLABLE_X), wps.flags.has(Wf::SCROLLABLE_Y)) {
										(false, false) => "FALSE",
										(false, true) => "Y",
										(true, false) => "X",
										(true, true) => "XY",
									},
								),
								("Scroll pos", &format!("{}", self.widgets[widget_id].scroll_pos_target)),
							];

							for (i, (name, value)) in pairs.iter().copied().enumerate() {
								let name = self.widget_info_field_name(wk!([key], i), name);
								self.add_child(names_bar, name);

								let value = self.widget_info_field_value_text(wk!([key], i), value);
								self.add_child(values_bar, value);
							}

							// scroll target (widget link)
							{
								let name = self.widget_info_field_name(wk!([key]), "Scroll target");
								self.add_child(names_bar, name);

								if let Some(scroll_target) = self.widgets[widget_id].scroll_target {
									let value = self.widget_info_field_value_container(wk!([key]));
									{
										let scroll_target_link = self.widgets[scroll_target].key.hash();
										let link =
											self.widget_link(state, key, inspected_root, widget_id, scroll_target_link);
										self.add_child(value, link);
									}
									self.add_child(values_bar, value);
								} else {
									let value = self.widget_info_field_value_text(wk!([key]), "NONE");
									self.add_child(values_bar, value);
								}
							}

							let wps = &self.widgets[widget_id].props;
							let pairs: &[(&'static str, &str)] = &[
								(
									"Text Input",
									match (wps.flags.has(Wf::TEXT_INPUT), wps.flags.has(Wf::PASSWD_INPUT)) {
										(true, true) => "PASSWD",
										(true, false) => "TEXT",
										_ => "NONE",
									},
								),
								// widget text
								(
									"Text",
									match wps.text {
										WidgetTextProp::None => "(none)",
										WidgetTextProp::Text(wtk) => &format!(
											"{:?}",
											self.text_layout_state(wtk).map(|tlstate| tlstate.text_layout.text())
										),
										WidgetTextProp::Input(wkh) => match self.get_text_input(wkh) {
											Some(tis) => &format!("{:?}", tis.editor.raw_text()),
											None => "(NO TEXT INPUT STATE)",
										},
									},
								),
								// widget image
								(
									"Image",
									match wps.image {
										Some(image_props) => {
											let size = self.image_size(image_props.handle);
											&format!(
												"{}x{} | UV({}, {})",
												size.x, size.y, image_props.uv_pos, image_props.uv_size
											)
										}
										None => "(none)",
									},
								),
							];

							for (i, (name, value)) in pairs.iter().copied().enumerate() {
								let name = self.widget_info_field_name(wk!([key], i), name);
								self.add_child(names_bar, name);

								let value = self.widget_info_field_value_text(wk!([key], i), value);
								self.add_child(values_bar, value);
							}

							// colors
							let wps = &self.widgets[widget_id].props;
							let pairs: &[(&'static str, u32)] =
								&[("Color", wps.color), ("Border Color", wps.border_color)];

							for (i, (name, color)) in pairs.iter().copied().enumerate() {
								let name = self.widget_info_field_name(wk!([key], i), name);
								self.add_child(names_bar, name);

								let value = self.widget_info_field_value_container(wk!([key], i));
								{
									let color_square = (self.build_widget(wk!([key], i)))
										.color(color)
										.border_radius(Vec4::splat(3.0))
										.center_left()
										.size_fixed(12.0, 12.0)
										.build();
									self.add_child(value, color_square);

									let color_text = self
										.text(
											wk!([key], i),
											&format!("#{:08x}", color),
											&TextProps::default_mono(12.0)
												.color(forgejo_dark::TEXT_FG)
												.align(Alignment::Left),
										)
										.center_left()
										.build();
									self.add_child(value, color_text);
								}
								self.add_child(values_bar, value);
							}

							// simple text props again
							let widget = &self.widgets[widget_id];
							let wps = &widget.props;
							let pairs: &[(&'static str, &str)] = &[
								("Border width", &format!("{}", wps.border_width)),
								("Border radius", &format!("{}", wps.border_radius)),
								// TODO: display anchor values more intuitively
								("Anchor", &format!("{} : {}", wps.anchor.x, wps.anchor.y)),
								("Origin", &format!("{} : {}", wps.origin.x, wps.origin.y)),
								("Position", &format!("{}", wps.pos)),
								("Draw Offset", &format!("{}", wps.draw_offset)),
								// TODO: maybe do something better than default debug?
								("Size", &format!("{:?}", wps.size)),
								("Padding", &format!("{:?}", wps.padding)),
								("Layout", &format!("{:?}", wps.layout)),
								("Reaction", &format!("{:?}", widget.reaction)),
								("Reaction firewall", &format!("{:?}", widget.props.reaction_firewall)),
								// Layout state
								("Solved rel. pos", &format!("{:?}", widget.rel_pos)),
								("Solved abs. pos", &format!("{:?}", widget.solved_rect.pos)),
								("Solved size", &format!("{:?}", widget.solved_rect.size)),
								("Solved min size", &format!("{:?}", widget.solved_min_size)),
								("Inner size", &format!("{:?}", widget.inner_size)),
							];

							for (i, (name, value)) in pairs.iter().copied().enumerate() {
								let name = self.widget_info_field_name(wk!([key], i), name);
								self.add_child(names_bar, name);

								let value = self.widget_info_field_value_text(wk!([key], i), value);
								self.add_child(values_bar, value);
							}
						}
						self.add_child(props_list, names_bar);
						self.add_child(props_list, values_bar);
					}
					self.add_child(info_block, props_list);
				}
				self.add_child(body.latter, info_block);
			} else {
				let info_block = self.build_widget(wk!([key])).clip_content().size_fill().build();
				{
					let info_text = self
						.text(wk!([key]), "WIDGET INFO", &TextProps::default_mono(16.0))
						.center()
						.build();
					self.add_child(info_block, info_text);
				}
				self.add_child(body.latter, info_block);
			}
		}

		body.split
	}

	fn widget_link(
		&mut self,
		state: &mut InspectorState,
		key: WidgetKey,
		inspected_root: WidgetId,
		curr_widget_id: WidgetId,
		linked_widget: WidgetKeyHash,
	) -> WidgetReaction {
		if curr_widget_id == inspected_root {
			self.text(wk!([key]), "INSPECTED ROOT", &TextProps::default_mono(12.0))
				.center_left()
				.build()
		} else if let Some(seed_key) = self.widgets.get_from_key_hash(linked_widget).map(|w| w.key) {
			let link_btn_colors = ButtonColors {
				regular: (DEBUG_HIGHLIGHT_COLOR | 0x40, 0),
				hovered: (DEBUG_HIGHLIGHT_COLOR | 0x80, 0),
				pressed: (DEBUG_HIGHLIGHT_COLOR | 0x20, 0),
			};

			let link_btn = (self.btn_box(wk!([key]), link_btn_colors))
				.border_radius(Vec4::splat(3.0))
				.size_hug_round()
				.pad_hv(4.0, 1.0)
				.flex_row(2.0)
				.build();
			{
				let seed_text = format!("{} ({}) - widget", seed_key.src_path(), seed_key.discriminator());
				let key_seed_text = (self.text(wk!([key]), &seed_text, &TextProps::default_mono(10.0)))
					.center_left()
					.build();
				self.add_child(link_btn, key_seed_text);

				let link_icon = self
					.internal_icon(wk!([key]), UingMaterialIcon::ArrowOutward, 10.0, forgejo_dark::TEXT_FG)
					.center_left()
					.build();
				self.add_child(link_btn, link_icon);
			}

			if link_btn.l_clicked() {
				state.selected_widget = Some(seed_key);
			}

			link_btn
		} else {
			let key_seed_value_container = (self.build_widget(wk!([key])))
				.color(0xffffff20)
				.border_radius(Vec4::splat(3.0))
				.size_hug_round()
				.pad_hv(4.0, 1.0)
				.flex_row(2.0)
				.build();
			{
				let text = if linked_widget.is_null() {
					"NULL (0)"
				} else {
					&format!("{} (not a widget)", linked_widget.0)
				};

				let key_seed_text = self
					.text(wk!([key]), text, &TextProps::default_mono(10.0))
					.center_left()
					.build();
				self.add_child(key_seed_value_container, key_seed_text);
			}
			key_seed_value_container
		}
	}

	fn box_model_value(
		&mut self,
		key: WidgetKey,
		box_spacing: f32,
		value: f32,
		axis: Axis,
		anchor: Anchor,
	) -> WidgetReaction {
		let size = match axis {
			Axis::X => WidgetSize::new(fixed(box_spacing), HUG_ROUND),
			Axis::Y => WidgetSize::new(HUG_ROUND, fixed(box_spacing)),
		};

		let value_container = (self.build_widget(wk!([key]))).anchorigin(anchor).size(size).build();
		{
			let value_text = self
				.text(wk!([key]), &format!("{}", value), &TextProps::default_mono(14.0))
				.center()
				.build();
			self.add_child(value_container, value_text);
		}
		value_container
	}

	fn widget_line_badge(
		&mut self,
		key: WidgetKey,
		text: &str,
		fg_color: Color,
		bg_color: Color,
		fill: bool,
	) -> WidgetReaction {
		let color = match fill {
			true => bg_color,
			false => (bg_color & 0xffffff00) | 0x00000020,
		};
		let badge = (self.build_widget(key))
			.color(color)
			.border(bg_color | 0x000000ff, Vec4::splat(1.0), Vec4::splat(4.0))
			.size_wh(HUG, FILL)
			.pad_hv(6.0, 2.0)
			.build();
		{
			let text = self
				.text(
					wk!([key]),
					text,
					&TextProps::default_mono(12.0).color(fg_color).align(Alignment::Center),
				)
				.center_left()
				.build();
			self.add_child(badge, text);
		}
		badge
	}

	fn widget_info_field_name(&mut self, key: WidgetKey, text: &str) -> WidgetReaction {
		let container = (self.build_widget(key))
			.size_wh(HUG_ROUND, fixed(WIDGET_INFO_FIELD_HEIGHT))
			.center_right()
			.pad_trbl(2.0, 6.0, 2.0, 20.0)
			.build();
		{
			let text = self
				.text(
					wk!([key]),
					text,
					&TextProps::default_mono(12.0)
						.color(forgejo_dark::TEXT_FG)
						.align(Alignment::Right),
				)
				.center_right()
				.build();
			self.add_child(container, text);
		}
		container
	}

	fn widget_info_field_value_container(&mut self, key: WidgetKey) -> WidgetReaction {
		self.build_widget(key)
			.size_wh(HUG_ROUND, fixed(WIDGET_INFO_FIELD_HEIGHT))
			.pad_hv(6.0, 2.0)
			.flex_row(5.0)
			.build()
	}

	fn widget_info_field_value_text(&mut self, key: WidgetKey, text: &str) -> WidgetReaction {
		let container = self.widget_info_field_value_container(key);
		{
			let text = self
				.text(
					wk!([key]),
					text,
					&TextProps::default_mono(12.0)
						.color(forgejo_dark::TEXT_FG)
						.align(Alignment::Left),
				)
				.center_left()
				.build();
			self.add_child(container, text);
		}
		container
	}

	fn widget_info_field_value_bool_str(value: bool) -> &'static str {
		match value {
			true => "TRUE",
			false => "FALSE",
		}
	}

	fn widget_info_header(&mut self, key: WidgetKey, title: &str) -> WidgetReaction {
		let header = (self.build_widget(key))
			.color(forgejo_dark::BTN_BG)
			.border(forgejo_dark::BTN_BORDER, Vec4::ONE, Vec4::ZERO)
			.size_wh(FILL, HUG_ROUND)
			.pad_hv(12.0, 8.0)
			.build();
		{
			let text = self.text(wk!([key]), title, &TextProps::default_sans(14.0)).build();
			self.add_child(header, text);
		}
		header
	}

	fn page_profiling(&mut self, key: WidgetKey) -> WidgetReaction {
		let page = (self.build_widget(wk!([key])))
			.color(forgejo_dark::BG1)
			.size_fill()
			.flex_col(8.0)
			.build();
		{
			let measurements_section = (self.build_widget(wk!([key])))
				.size_wh(FILL, HUG_ROUND)
				.flex_row(0.0)
				.build();
			{
				let title_col = (self.build_widget(wk!([key])))
					.color(forgejo_dark::BG0)
					.border(forgejo_dark::BG_BORDER, Vec4::Y, Vec4::ZERO)
					.size_hug_round()
					.flex_col(0.0)
					.build();
				let graph_col = (self.build_widget(wk!([key])))
					.color(forgejo_dark::BG1)
					.size_wh(FILL, HUG_ROUND)
					.flex_col(0.0)
					.build();
				{
					// Evil borrow checker hack
					let mut counters = [
						StableIshPerfCounter::default(),
						StableIshPerfCounter::default(),
						StableIshPerfCounter::default(),
					];
					std::mem::swap(&mut self.app_perf_counter, &mut counters[0]);
					std::mem::swap(&mut self.ui_perf_counter, &mut counters[1]);
					std::mem::swap(&mut self.render_cmds_perf_counter, &mut counters[2]);

					for (i, counter) in counters.iter().enumerate() {
						let (title_part, graph_part) = self.measurement_parts(wk!([key], i), counter);
						self.add_child(title_col, title_part);
						self.add_child(graph_col, graph_part);
					}

					std::mem::swap(&mut self.app_perf_counter, &mut counters[0]);
					std::mem::swap(&mut self.ui_perf_counter, &mut counters[1]);
					std::mem::swap(&mut self.render_cmds_perf_counter, &mut counters[2]);
				}
				self.add_child(measurements_section, title_col);
				self.add_child(measurements_section, graph_col);
			}
			self.add_child(page, measurements_section);

			let stats_container = self
				.build_widget(wk!([key]))
				.size_wh(FILL, HUG_ROUND)
				.pad_hv(16.0, 8.0)
				.flex_row(8.0)
				.build();
			{
				let reset_widget_tree_button = self
					.btn_box(
						wk!([key]),
						ButtonColors {
							regular: (forgejo_dark::BTN_BG, forgejo_dark::BTN_BORDER),
							hovered: (forgejo_dark::BTN_HOVER_BG, forgejo_dark::BTN_HOVER_BORDER),
							pressed: (forgejo_dark::BTN_PRESS_BG, forgejo_dark::BTN_PRESS_BORDER),
						},
					)
					.border_width(Vec4::ONE)
					.center_left()
					.size_hug_round()
					.pad_hv(8.0, 4.0)
					.flex_row(4.0)
					.build();
				{
					let icon = self
						.internal_icon(wk!([key]), UingMaterialIcon::InkEraser, 16.0, forgejo_dark::TEXT_FG)
						.center_left()
						.build();
					self.add_child(reset_widget_tree_button, icon);

					let clear_text = self
						.text(wk!([key]), "Reset widget tree", &TextProps::default_sans(16.0))
						.center_left()
						.build();
					self.add_child(reset_widget_tree_button, clear_text);
				}
				if reset_widget_tree_button.l_clicked() {
					// Taking the renderer as a parameter of the function would probably be better than doing this...
					self.request_widget_tree_reset();
					self.request_next_frame();
				}
				self.add_child(stats_container, reset_widget_tree_button);

				let widget_stats_text = {
					let mut wc_free_slots = 0;
					let mut wc_active = 0;
					let mut wc_clip_content = 0;
					let mut wc_draw = 0;
					let mut wc_text = 0;
					for widget in self.widgets.iter() {
						let f = &widget.props.flags;

						wc_free_slots += widget.is_free() as u32;
						if !widget.is_free() {
							wc_active += 1;
							wc_clip_content += f.has(Wf::CLIP_CONTENT) as u32;
							wc_draw += (f.has(Wf::DRAW_BACKGROUND) || f.has(Wf::DRAW_BORDER)) as u32;
							wc_text += f.has(Wf::DRAW_TEXT) as u32;
						}
					}

					format!(
						"Widget stats: {} free slots | {} active | {} clipping | {} drawing | {} texts",
						wc_free_slots, wc_active, wc_clip_content, wc_draw, wc_text
					)
				};

				let widget_stats = self
					.text(wk!([key]), &widget_stats_text, &TextProps::default_sans(16.0))
					.center_left()
					.build();
				self.add_child(stats_container, widget_stats);

				let spacer = self.build_widget(wk!([key])).size_fill().build();
				self.add_child(stats_container, spacer);

				let mut debug_wireframes = self.debug_wireframes;
				let debug_wireframes_toggle = self.toggle_switch(
					wk!([key]),
					ToggleSwitchColors {
						border: forgejo_dark::BTN_BORDER,
						bg: forgejo_dark::BTN_BG,
						off: forgejo_dark::BTN_HOVER_BORDER,
						on: DEBUG_HIGHLIGHT_COLOR | 0xff,
					},
					&mut debug_wireframes,
				);
				self.debug_wireframes = debug_wireframes;
				self.add_child(stats_container, debug_wireframes_toggle);

				let debug_wireframes_text = self
					.text(wk!([key]), "Debug wireframes", &TextProps::default_sans(16.0))
					.center_left()
					.build();
				self.add_child(stats_container, debug_wireframes_text);

				let mut act_on_press = self.act_on_press;
				let act_on_press_toggle = self.toggle_switch(
					wk!([key]),
					ToggleSwitchColors {
						border: forgejo_dark::BTN_BORDER,
						bg: forgejo_dark::BTN_BG,
						off: forgejo_dark::BTN_HOVER_BORDER,
						on: DEBUG_HIGHLIGHT_COLOR | 0xff,
					},
					&mut act_on_press,
				);
				self.widgets[act_on_press_toggle.id()].props.flags |= Wf::BYPASS_ACT_ON_PRESS;
				self.act_on_press = act_on_press;
				self.add_child(stats_container, act_on_press_toggle);

				let act_on_press_text = self
					.text(wk!([key]), "Act on press", &TextProps::default_sans(16.0))
					.center_left()
					.build();
				self.add_child(stats_container, act_on_press_text);

				let mut always_render = self.always_render;
				let always_render_toggle = self.toggle_switch(
					wk!([key]),
					ToggleSwitchColors {
						border: forgejo_dark::BTN_BORDER,
						bg: forgejo_dark::BTN_BG,
						off: forgejo_dark::BTN_HOVER_BORDER,
						on: DEBUG_HIGHLIGHT_COLOR | 0xff,
					},
					&mut always_render,
				);
				self.always_render = always_render;
				self.add_child(stats_container, always_render_toggle);

				let always_render_text = self
					.text(wk!([key]), "Always render", &TextProps::default_sans(16.0))
					.center_left()
					.build();
				self.add_child(stats_container, always_render_text);
			}
			self.add_child(page, stats_container);
		}
		page
	}

	fn measurement_parts(
		&mut self,
		key: WidgetKey,
		counter: &StableIshPerfCounter,
	) -> (WidgetReaction, WidgetReaction) {
		let graph_padding = 8.0;
		let graph_height = 64.0;
		let upper_period_value_secs: f32 = 1.0 / 60.0;

		let title_part = (self.build_widget(wk!([key])))
			.border(forgejo_dark::BG_BORDER, Vec4::Z, Vec4::ZERO)
			.size_wh(fixed(220.0), fixed(graph_height))
			.flex_row(8.0)
			.pad_hv(16.0, 8.0)
			.build();
		{
			let title = self
				.text(wk!([key]), counter.name, &TextProps::default_sans(16.0))
				.center()
				.build();
			self.add_child(title_part, title);

			let spacer = self.build_widget(wk!([key])).size_fill().build();
			self.add_child(title_part, spacer);

			let ms = self
				.text(
					wk!([key]),
					&format!("{:3.2} ms", counter.average_period_millis()),
					&TextProps::default_sans(12.0),
				)
				.center()
				.build();
			self.add_child(title_part, ms);
		}

		let graph_part = (self.build_widget(wk!([key])))
			.border(forgejo_dark::BG_BORDER, Vec4::Z, Vec4::ZERO)
			.size_wh(FILL, fixed(graph_height))
			.flex_row(1.0)
			.pad_hv(graph_padding, graph_padding)
			.build();
		{
			for (i, value) in counter.elapsed_secs.iter().copied().enumerate() {
				let val_pct = value as f32 / upper_period_value_secs;

				let color = match val_pct {
					v if v < 0.5 => DEBUG_HIGHLIGHT_COLOR | 0xff,
					v if v < 1.0 => 0xffff64ff,
					_ => 0xff5480ff,
				};

				let max_height = graph_height - 2.0 * graph_padding;
				let valheight = max_height * val_pct.clamp(0.0, 1.0);

				let valrect = (self.build_widget(wk!([key], i)))
					.bottom_left()
					.color(color)
					.size_wh(FILL, fixed(valheight))
					.build();
				self.add_child(graph_part, valrect);
			}
		}

		(title_part, graph_part)
	}

	fn page_textures(&mut self, key: WidgetKey) -> WidgetReaction {
		let page = (self.build_widget(wk!([key])))
			.color(forgejo_dark::BG1)
			.size_fill()
			.flex_row(0.0)
			.build();
		{
			let glyph_atlas_section = (self.build_widget(wk!([key])))
				.size_wh(HUG_ROUND, FILL)
				.color(forgejo_dark::BG0)
				.border(forgejo_dark::BG_BORDER, vec4(0.0, 1.0, 0.0, 0.0), Vec4::ZERO)
				.pad_all(16.0)
				.flex_col(8.0)
				.clip_content()
				.scrollable()
				.build();
			{
				let size = self.last_quadlas_texture_size();

				let header = (self.build_widget(wk!([key])))
					.size_wh(FILL, HUG_ROUND)
					.flex_row(8.0)
					.pad_hv(8.0, 0.0)
					.build();
				{
					let title = self
						.text(
							wk!([key]),
							&format!("Glyph atlas ({}x{})", size, size),
							&TextProps::default_sans(16.0),
						)
						.center_left()
						.build();
					self.add_child(header, title);

					let spacer = self.build_widget(wk!([key])).size_fill().build();
					self.add_child(header, spacer);

					let clear_button = self
						.btn_box(
							wk!([key]),
							ButtonColors {
								regular: (forgejo_dark::BTN_BG, forgejo_dark::BTN_BORDER),
								hovered: (forgejo_dark::BTN_HOVER_BG, forgejo_dark::BTN_HOVER_BORDER),
								pressed: (forgejo_dark::BTN_PRESS_BG, forgejo_dark::BTN_PRESS_BORDER),
							},
						)
						.border_width(Vec4::ONE)
						.center_left()
						.size_hug_round()
						.pad_hv(8.0, 4.0)
						.flex_row(4.0)
						.build();
					{
						let icon = self
							.internal_icon(wk!([key]), UingMaterialIcon::InkEraser, 16.0, forgejo_dark::TEXT_FG)
							.center_left()
							.build();
						self.add_child(clear_button, icon);

						let clear_text = self
							.text(wk!([key]), "Clear atlas", &TextProps::default_sans(16.0))
							.center_left()
							.build();
						self.add_child(clear_button, clear_text);
					}
					if clear_button.l_clicked() {
						// Taking the renderer as a parameter of the function would probably be better than doing this...
						self.request_clear_glyph_atlas();
					}
					self.add_child(header, clear_button);
				}
				self.add_child(glyph_atlas_section, header);

				let atlas_container = (self.build_widget(wk!([key])))
					.size_hug_round()
					.pad_all(8.0)
					.border(forgejo_dark::BG_BORDER, Vec4::ONE, Vec4::splat(8.0))
					.color(0x000000ff)
					.build();
				{
					let atlas = (self.build_widget(wk!([key])))
						.size_fixed(420.0, 420.0)
						.flags(Wf::DRAW_ATLAS_DEBUG)
						.pad_all(8.0)
						.border_radius(Vec4::splat(8.0))
						.color(0x000000ff)
						.build();
					self.add_child(atlas_container, atlas);
				}
				self.add_child(glyph_atlas_section, atlas_container);
			}
			self.add_child(page, glyph_atlas_section);

			let uploaded_textures_section = (self.build_widget(wk!([key])))
				.size_fill()
				.pad_all(16.0)
				.flex_row_wrap(8.0)
				.clip_content()
				.scrollable()
				.build();
			{
				let mut image_sizes = FxHashMap::default();
				std::mem::swap(&mut image_sizes, &mut self.image_sizes);

				for (i, (&image_handle, image_size)) in image_sizes.iter().enumerate() {
					let image_card = (self.build_widget(wk!([key], i)))
						.size_hug_round()
						.border(forgejo_dark::BG_BORDER, Vec4::ONE, Vec4::ZERO)
						.pad_all(8.0)
						.flex_col(8.0)
						.anim_solved_rect()
						.anim_pos_curve(AnimSodProps::new(5.0, 1.0, 0.0))
						.build();
					{
						let title = self
							.text(
								wk!([key], i),
								&format!("Texture ({}x{})", image_size.x, image_size.y),
								&TextProps::default_sans(16.0),
							)
							.top_center()
							.build();
						self.add_child(image_card, title);

						let texture_container = (self.build_widget(wk!([key], i)))
							.top_center()
							.size_hug_round()
							.pad_all(8.0)
							.border(forgejo_dark::BG_BORDER, Vec4::ONE, Vec4::splat(8.0))
							.color(0x000000ff)
							.build();
						{
							let texture_box = (self.build_widget(wk!([key], i)))
								.size_fixed(200.0, 200.0)
								.center()
								.image(image_handle)
								.image_keep_ratio()
								.image_fit()
								.pad_all(8.0)
								.border_radius(Vec4::splat(8.0))
								.color(0x000000ff)
								.build();
							self.add_child(texture_container, texture_box);
						}
						self.add_child(image_card, texture_container);
					}
					self.add_child(uploaded_textures_section, image_card);
				}

				std::mem::swap(&mut image_sizes, &mut self.image_sizes);
			}
			self.add_child(page, uploaded_textures_section);
		}
		page
	}

	fn page_about(&mut self, key: WidgetKey, state: &mut InspectorState, renderer: &mut Renderer) -> WidgetReaction {
		let images = *state.about_images.get_or_insert_with(|| AboutImages {
			spey_pfp: self.upload_png_from_memory(renderer, include_bytes!("../assets/about/spey-pfp.png")),
			opengl_logo: self.upload_png_from_memory(renderer, include_bytes!("../assets/about/opengl-logo.png")),
			rust_logo: self.upload_png_from_memory(renderer, include_bytes!("../assets/about/rust-logo.png")),
		});

		let page = (self.build_widget(wk!([key])))
			.color(forgejo_dark::BG1)
			.size_fill()
			.pad_all(16.0)
			.flex_col(16.0)
			.build();
		{
			let version_container = self.build_widget(wk!([key])).size_hug_round().flex_row(8.0).build();
			{
				let version_name = self
					.text(wk!([key]), "uing version:", &TextProps::default_sans(16.0))
					.center_left()
					.build();
				self.add_child(version_container, version_name);

				let version_value = self
					.text(
						wk!([key]),
						env!("UING_BUILD_VERSION"),
						&TextProps::default_mono(16.0).color(DEBUG_HIGHLIGHT_COLOR | 0xff),
					)
					.center_left()
					.build();
				self.add_child(version_container, version_value);
			}
			self.add_child(page, version_container);

			let image_things_container = self.build_widget(wk!([key])).size_hug_round().flex_row(8.0).build();
			{
				let author_container = self.build_widget(wk!([key])).size_hug_round().flex_col(8.0).build();
				{
					let author_header = self
						.text(wk!([key]), "Made by Speykious", &TextProps::default_sans(16.0))
						.center()
						.build();
					self.add_child(author_container, author_header);

					let author_pfp = (self.build_widget(wk!([key])))
						.center()
						.size_fixed(256.0, 256.0)
						.image(images.spey_pfp)
						.build();
					self.add_child(author_container, author_pfp);
				}
				self.add_child(image_things_container, author_container);

				let tech_stack_container = self.build_widget(wk!([key])).size_hug_round().flex_col(8.0).build();
				{
					let tech_stack_header = self
						.text(wk!([key]), "Tech stack", &TextProps::default_sans(16.0))
						.center()
						.build();
					self.add_child(tech_stack_container, tech_stack_header);

					let tech_stack_images = self.build_widget(wk!([key])).size_hug_round().flex_col(4.0).build();
					{
						let rust_logo = (self.build_widget(wk!([key])))
							.size_fixed(176.0, 176.0)
							.center()
							.image(images.rust_logo)
							.build();
						self.add_child(tech_stack_images, rust_logo);

						let opengl_logo = (self.build_widget(wk!([key])))
							.size_fixed(189.0, 80.0)
							.center()
							.image(images.opengl_logo)
							.build();
						self.add_child(tech_stack_images, opengl_logo);
					}
					self.add_child(tech_stack_container, tech_stack_images);
				}
				self.add_child(image_things_container, tech_stack_container);
			}
			self.add_child(page, image_things_container);
		}
		page
	}
}
