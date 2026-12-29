//! Standard or helpful UI components.
//!
//! Note that some of them (like [`UiContext::text_input`]) are implemented by
//! accessing the [`UiContext`]'s internal state, in which case you
//! unfortunately cannot just copy the function to make your own alternative
//! component.

use std::fmt::Debug;
use std::hash::{Hash, Hasher};

use cursor_icon::CursorIcon;
use frienderer::glam::{Vec2, Vec4, dvec2, vec2};
use frienderer::{Color, DrawCommand, HyperQuad, Renderer};
use rustc_hash::{FxHashMap, FxHasher};

use crate::anime::AnimSodProps;
use crate::{Anchor, TextProps, Widget, WidgetBuilder, WidgetDim, WidgetSize, WidgetTextProp};
use crate::{TextInputState, wk};
use crate::{WidgetKey, prelude::*};

use super::{UiContext, WidgetReaction};

mod mono_scroll_view;
mod split;
mod virtual_scroll_view;

pub use mono_scroll_view::*;
pub use split::*;
pub use virtual_scroll_view::*;

/// Colors of a button. See [`UiContext::btn_box`].
#[derive(Debug, Clone, Copy)]
pub struct ButtonColors {
	/// Background and border color of the button when idle.
	pub regular: (Color, Color),
	/// Background and border color of the button when hovered.
	pub hovered: (Color, Color),
	/// Background and border color of the button when pressed.
	pub pressed: (Color, Color),
}

/// Button components
impl UiContext {
	/// Create an empty button.
	///
	/// # Example
	///
	/// ```
	/// use uing::{UiContext, TextProps, WidgetKey, WidgetReaction, wk};
	/// use uing::components::ButtonColors;
	///
	/// fn button(ui: &mut UiContext, key: WidgetKey, text: &str) -> WidgetReaction {
	///     let colors = ButtonColors {
	///         regular: (0x800000ff, 0),
	///         hovered: (0xff0000ff, 0),
	///         pressed: (0x400000ff, 0),
	///     };
	///
	///     let container = ui.btn_box(key, colors).size_hug_round().pad_all(16.0).build();
	///     {
	///         let text = ui.text(wk!([key]), text, &TextProps::default_sans(16.0)).center().build();
	///         ui.add_child(container, text);
	///     }
	///     container
	/// }
	/// ```
	pub fn btn_box(&mut self, key: WidgetKey, colors: ButtonColors) -> WidgetBuilder<'_> {
		let mut button = (self.build_widget(key))
			.tag("Button")
			.flags(Wf::DRAW_BACKGROUND | Wf::DRAW_BORDER)
			.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
			.focusable()
			.clickable()
			.anim_colors()
			.anim_col_curve(AnimSodProps::new(8.0, 1.0, 0.0));

		if button.reaction().l_held() {
			button.props_mut().color = colors.pressed.0;
			button.props_mut().border_color = colors.pressed.1;
		} else if button.reaction().hovered() {
			button.props_mut().color = colors.hovered.0;
			button.props_mut().border_color = colors.hovered.1;
		} else {
			button.props_mut().color = colors.regular.0;
			button.props_mut().border_color = colors.regular.1;
		}

		button
	}

	/// Create an empty button, where the cursor icons used on hover and pressed
	/// are `grab` and `grabbing` respectively.
	/// Used for items like scrollbar sliders.
	///
	/// See [`UiContext::btn_box`].
	pub fn btn_box_grabbing(&mut self, key: WidgetKey, colors: ButtonColors) -> WidgetBuilder<'_> {
		self.btn_box(key, colors)
			.cursor_icons(CursorIcon::Grab, CursorIcon::Grabbing)
	}
}

/// Colors of a toggle switch component. See [`UiContext::toggle_switch`].
#[derive(Debug, Clone, Copy)]
pub struct ToggleSwitchColors {
	/// Border color of the toggle switch.
	pub border: Color,
	/// Background color of the toggle switch.
	pub bg: Color,
	/// Color of the inner circle when the switch is off.
	pub off: Color,
	/// Color of the outer circle when the switch is on.
	pub on: Color,
}

/// Toggle switch, slider component
impl UiContext {
	/// Create a toggle switch.
	pub fn toggle_switch(&mut self, key: WidgetKey, colors: ToggleSwitchColors, value: &mut bool) -> WidgetReaction {
		let toggle_switch = (self.build_widget(key))
			.tag("ToggleSwitch")
			.flags(Wf::DRAW_BACKGROUND | Wf::DRAW_BORDER)
			.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
			.color(colors.bg)
			.border(colors.border, Vec4::ONE, Vec4::splat(8.0))
			.size_fixed(32.0, 16.0)
			.center()
			.pad_all(3.0)
			.focusable()
			.clickable()
			.build();
		{
			if toggle_switch.l_clicked() {
				*value = !*value;
			}

			let anim_props = AnimSodProps::new(7.0, 1.0, 0.0);

			let bullet_color = if *value { colors.on } else { colors.off };
			let bullet_anchor = if *value {
				Anchor::CENTER_RIGHT
			} else {
				Anchor::CENTER_LEFT
			};

			let bullet = (self.build_widget(wk!([key])))
				.flags(Wf::DRAW_BACKGROUND | Wf::DRAW_BORDER)
				.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
				.anchorigin(bullet_anchor)
				.border_radius(Vec4::splat(6.0))
				.size_fixed(10.0, 10.0)
				.color(bullet_color)
				.anim_rel_pos()
				.anim_colors()
				.anim_col_curve(anim_props)
				.anim_pos_curve(anim_props)
				.build();
			self.add_child(toggle_switch, bullet);
		}
		toggle_switch
	}

	/// Create a slider, with values that go from `start` to `end`, with `step`
	/// as the minimum interval between two values.
	pub fn slider(
		&mut self,
		key: WidgetKey,
		value: &mut f32,
		start: f32,
		end: f32,
		step: f32,
		slider_props_f: impl for<'a> FnOnce(WidgetBuilder<'a>) -> WidgetBuilder<'a>,
		value_props_f: impl for<'a> FnOnce(WidgetBuilder<'a>) -> WidgetBuilder<'a>,
	) -> WidgetReaction {
		let mouse_pos = self.mouse().pos;

		let slider = (slider_props_f)(self.build_widget(key)).tag("Slider").clickable();
		let solved_rect = slider.widget.solved_rect();
		let padding_sum = slider.padding.sum_hv();
		let slider = slider.build();
		{
			let slider_width = solved_rect.size.x - padding_sum.x;

			if slider.l_held() {
				let rel_mouse_pos = mouse_pos.x - (solved_rect.pos.x + padding_sum.x);

				let unclamped = start + (end - start) * rel_mouse_pos / slider_width;
				let quantized = if step < 0.0001 {
					unclamped
				} else {
					(unclamped / step).round() * step
				};

				*value = quantized.clamp(start, end);
			}

			let value_width = slider_width * (*value - start) / (end - start);

			let value_rect = (value_props_f)(self.build_widget(wk!([key])))
				.top_left()
				.size_wh(fixed(value_width), FILL)
				.build();
			self.add_child(slider, value_rect);
		}
		slider
	}
}

/// Subset of Material Icons, only ones used within uing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum UingMaterialIcon {
	ArrowOutward = 0xf8ce,
	ChevronRight = 0xe5cc,
	HighlightMouseCursor = 0xf511,
	InkEraser = 0xe6d0,
}

/// Text, text input component
impl UiContext {
	pub(crate) fn internal_icon(
		&mut self,
		key: WidgetKey,
		icon: UingMaterialIcon,
		font_size: f32,
		color: Color,
	) -> WidgetBuilder<'_> {
		let s = char::from_u32(icon as u32).unwrap().to_string();
		self.text(key, &s, &TextProps::default_icon_internal(font_size).color(color))
			.not_selectable()
	}

	/// Build a text widget.
	pub fn text(&mut self, key: WidgetKey, text: &str, text_props: &TextProps) -> WidgetBuilder<'_> {
		let text_key = self.insert_text_layout(text, text_props);
		self.build_widget(key)
			.text(WidgetTextProp::Text(text_key))
			.size_hug_round()
	}

	/// Build a text input widget.
	///
	/// Note that it accesses the [`UiContext`]'s internal state, so you
	/// unfortunately cannot just copy the function to make your own alternative
	/// component.
	pub fn text_input(
		&mut self,
		container_key: WidgetKey,
		container_props_f: impl for<'a> FnOnce(WidgetBuilder<'a>) -> WidgetBuilder<'a>,
		text_props: &TextProps,
		placeholder_text: &str,
		placeholder_color: Color,
	) -> WidgetReaction {
		let mut container = (container_props_f)(self.build_widget(container_key))
			.tag("TextInput")
			.add_flags(Wf::BYPASS_ACT_ON_PRESS)
			.focusable()
			.text_input();

		let is_passwd_input = container.props().flags.has(Wf::PASSWD_INPUT);
		let container_width = container.props().size.w;
		let container_padding = container.props().padding;
		container.props_mut().padding.t = 0.0;
		container.props_mut().padding.b = 0.0;

		let container = container.build();
		{
			let (subcontainer_width, scrollable_container_size) = match (container_width, text_props.multiline) {
				(WidgetDim::Hug { .. }, _) | (_, false) => {
					(WidgetDim::fill_respect_hug(), WidgetSize::new(FILL, FILL_RESPECT_HUG))
				}
				_ => (WidgetDim::fill(), WidgetSize::new(FILL_RESPECT_HUG, FILL)),
			};

			// The scrollable container is separate from the container itself,
			// so that you can add other things inside the text input box.
			let scrollable_container = (self.build_widget(wk!([container_key])))
				.tag("TextInputScrollableContainer")
				.pad_trbl(container_padding.t, 0.0, container_padding.b, 0.0)
				.cursor_icons(CursorIcon::Text, CursorIcon::Text)
				.size(scrollable_container_size)
				.clip_content();

			let scrollable_container = if text_props.multiline {
				scrollable_container.scrollable()
			} else {
				scrollable_container.scrollable_x()
			};

			let scrollable_container_flags = scrollable_container.props().flags;
			let is_scrollable_x = scrollable_container_flags.has(Wf::SCROLLABLE_X);
			let is_scrollable_y = scrollable_container_flags.has(Wf::SCROLLABLE_Y);

			let scrollable_container = scrollable_container.build();
			{
				let subcontainer = self
					.build_widget(wk!([container_key]))
					.size_wh(subcontainer_width, FILL_RESPECT_HUG)
					.build();
				{
					// yet another borrow checker hack...
					let mut text_inputs = FxHashMap::default();
					std::mem::swap(&mut self.text_inputs, &mut text_inputs);
					{
						let tis = (text_inputs.entry(container_key.hash()))
							.or_insert_with(|| TextInputState::new(text_props));

						// The layout is in pixels of the screen, and everything else isn't.
						let scale_factor = self.scale_factor();
						if tis.editor.get_scale() != scale_factor {
							tis.editor.set_scale(scale_factor);
						}

						if tis.editor.raw_text().is_empty() {
							let placeholder_props = text_props.clone().color(placeholder_color);
							let placeholder = (self.text(wk!([container_key]), placeholder_text, &placeholder_props))
								.not_selectable()
								.size_hug_round()
								.build();
							self.add_child(subcontainer, placeholder);
						}

						let layout_height = {
							let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
							tis.editor.layout(font_ctx, layout_ctx).height() / scale_factor
						};

						// TODO: counting characters... ugh... I need to somehow cache that and not redo it when the text changes.
						// Maybe it would be easier to do once I do text layouting myself, where I can just bake that cache into it.
						// I guess for now it's fine since I only need to do it on password inputs.
						// (Note that I cannot just take the byte length here because I need to count the actual unicode symbols.)

						let chars_count = if is_passwd_input {
							tis.editor.raw_text().chars().count() as f32
						} else {
							// We don't need to use chars_count when the input is normal.
							0.0
						};

						let text = {
							if is_passwd_input {
								// Password dots have width = font_size / 2, height = font_size
								fn render_password(ui: &UiContext, renderer: &mut Renderer, widget: &Widget) {
									let solved_rect = widget.solved_rect();
									let pos = solved_rect.pos;
									let font_size_px = solved_rect.size.y;

									// This widget has the container key as its seed.
									let tic = ui.get_text_input(widget.key.seed()).unwrap();

									for (i, _) in tic.editor.raw_text().chars().enumerate() {
										renderer.push_draw_command(DrawCommand::Quad(HyperQuad {
											pos: pos
												+ vec2(
													font_size_px * (i as f32) / 2.0,
													font_size_px / 2.0 - font_size_px / 5.0,
												),
											size: Vec2::splat(font_size_px / 2.5),
											color: tic.color,
											radius: Vec4::splat(font_size_px / 5.0),
											..Default::default()
										}));
									}
								}

								(self.build_widget(wk!([container_key])))
									.custom_render(render_password)
									.size_fixed((layout_height / 2.0) * chars_count, layout_height)
									.build()
							} else {
								let text_width = match (container_width, text_props.multiline) {
									(WidgetDim::Hug { .. }, _) | (_, false) => WidgetDim::hug_round(),
									_ => WidgetDim::fill(),
								};

								(self.build_widget(wk!([container_key])))
									.text(WidgetTextProp::Input(container_key.hash()))
									.add_flags(Wf::BYPASS_ACT_ON_PRESS)
									.size_wh(text_width, HUG_ROUND)
									.clickable()
									.build()
							}
						};

						'interaction: {
							if (scrollable_container.l_pressed() || scrollable_container.l_released())
								|| (text.l_pressed() || text.l_released())
							{
								self.focus_on(Some(container.id));
							}

							if is_passwd_input && tis.multiline {
								panic!("A password input cannot be multiline.\n{container_key}");
							}

							if !self.is_focus_current(container.id) {
								break 'interaction;
							}

							let (rel_pos, inner_size, scroll_pos) = {
								let wc = &self.widgets[scrollable_container.id()];
								let pos = wc.solved_rect.pos - wc.scroll_pos;
								let pad = vec2(wc.props.padding.l, wc.props.padding.t);
								let inner_size = wc.solved_rect.size - wc.props.padding.sum_hv();
								(pos + pad, inner_size, wc.scroll_pos)
							};

							if (scrollable_container.l_held() || text.l_held())
								&& !self.is_focus_pressed()
								&& !self.is_editing_text()
							{
								let mouse_pos = self.mouse().pos;
								let mouse_start_press_pos = self.mouse().start_press_pos;
								let rel_mouse_pos = mouse_pos - rel_pos;
								let layout_mouse_pos = rel_mouse_pos * scale_factor;

								let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
								tis.editor.layout(font_ctx, layout_ctx).height();

								if is_passwd_input {
									let char_pos = ((rel_mouse_pos.x / (layout_height / 2.0)).floor())
										.clamp(0.0, chars_count) as usize;
									let byte_pos =
										tis.editor.raw_text().char_indices().nth(char_pos).unwrap_or_default().0;

									let mut driver = tis.editor.driver(font_ctx, layout_ctx);
									if scrollable_container.l_pressed() || text.l_pressed() {
										driver.move_to_byte(byte_pos);
									} else if mouse_pos.distance(mouse_start_press_pos) >= 4.0 {
										driver.extend_selection_to_byte(byte_pos);
									}
								} else {
									let mut driver = tis.editor.driver(font_ctx, layout_ctx);
									if scrollable_container.l_pressed() || text.l_pressed() {
										driver.move_to_point(layout_mouse_pos.x, layout_mouse_pos.y);
									} else if mouse_pos.distance(mouse_start_press_pos) >= 4.0 {
										driver.extend_selection_to_point(layout_mouse_pos.x, layout_mouse_pos.y);
									}
								}
							}

							let cursor_anim_props = AnimSodProps::new(16.0, 1.0, 0.0);

							let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
							let driver = tis.editor.driver(font_ctx, layout_ctx);

							if let Some(cursor_geometry) = driver.editor.cursor_geometry(text_props.font_size) {
								let cursor_pos = if is_passwd_input {
									let byte_index = driver.editor.raw_selection().focus().index();
									let char_count = driver.editor.raw_text()[..byte_index].chars().count();

									vec2((layout_height / 2.0) * char_count as f32, 0.0)
								} else {
									dvec2(cursor_geometry.x0, cursor_geometry.y0).as_vec2() / scale_factor
								};

								let cursor_height = if is_passwd_input {
									layout_height
								} else {
									cursor_geometry.height() as f32 / scale_factor
								};

								let cursor_rel_pos = cursor_pos - scroll_pos;

								if text.l_held() || (self.is_editing_text() && !self.was_focus_pressed()) {
									if is_scrollable_x {
										if cursor_rel_pos.x < 0.0 {
											self.widgets[scrollable_container.id()].scroll_pos_target.x = cursor_pos.x;
										} else if cursor_rel_pos.x > inner_size.x {
											self.widgets[scrollable_container.id()].scroll_pos_target.x =
												cursor_pos.x - inner_size.x;
										}
									}

									if is_scrollable_y {
										if cursor_rel_pos.y < 0.0 {
											self.widgets[scrollable_container.id()].scroll_pos_target.y =
												cursor_pos.y.max(0.0);
										} else if cursor_rel_pos.y + cursor_height > inner_size.y {
											self.widgets[scrollable_container.id()].scroll_pos_target.y =
												(cursor_pos.y + cursor_height - inner_size.y)
													.min(layout_height - inner_size.y);
										}
									}
								}

								let cursor_container = (self.build_widget(wk!([container_key])))
									.tag("TextInputCursorContainer")
									.pos(cursor_pos)
									.size_fixed(0.0, 0.0)
									.anim_flags(Af::SOLVED_REL_POS)
									.anim_pos_curve(cursor_anim_props)
									.build();
								{
									let color_text_cursor = self.color_text_cursor;

									// We put the actual cursor widget in a zero-sized cursor container to avoid having the text input container take its size into account in case it's hug
									let cursor_widget = self
										.build_widget(wk!([container_key]))
										.tag("TextInputCursor")
										.color(color_text_cursor)
										.size_fixed(2.0, cursor_height)
										.build();
									self.add_child(cursor_container, cursor_widget);
								}
								self.add_child(subcontainer, cursor_container);
							}

							let selection_container = (self.build_widget(wk!([container_key])))
								.tag("TextInputSelectionContainer")
								.size_fixed(0.0, 0.0)
								.build();
							{
								let (font_ctx, layout_ctx) = self.text_context.contexts_mut();
								let driver = tis.editor.driver(font_ctx, layout_ctx);

								if !driver.editor.raw_selection().is_collapsed() {
									let color_select_rect = (self.color_text_select & 0xffffff00) | 0x80;
									if is_passwd_input {
										let text_range = driver.editor.raw_selection().text_range();
										let char_count_start =
											driver.editor.raw_text()[..text_range.start].chars().count() as f32;
										let char_count_length =
											driver.editor.raw_text()[text_range].chars().count() as f32;

										let select_rect = (self.build_widget(wk!([container_key])))
											.pos(vec2(layout_height / 2.0 * char_count_start, 0.0))
											.size_fixed(layout_height / 2.0 * char_count_length, layout_height)
											.color(color_select_rect)
											.anim_solved_rect()
											.anim_pos_curve(cursor_anim_props)
											.build();
										self.add_child(selection_container, select_rect);
									} else {
										let mut line_rect_counts = FxHashMap::default();
										for (geometry, line_index) in driver.editor.selection_geometry().into_iter() {
											let selection_rect_count =
												line_rect_counts.entry(line_index).or_insert(0_u32);
											*selection_rect_count += 1;

											// We create the discriminant by hashing the selection rectangle's line index with its index inside the line (in case of bidirectional text).
											// It works for most cases, but will create jumps of rectangle animations on a single line when selecting text progressively backwards.
											// I think the best way I could get rid of this mild annoyance is by tracking the direction of the selection. Not sure if it's worth it though.
											let mut discriminant_hasher = FxHasher::with_seed(line_index);
											selection_rect_count.hash(&mut discriminant_hasher);
											let discriminant = discriminant_hasher.finish();

											// We still draw the selection rectangle with zero-width even when there is no selection
											// so that animations stay smooth
											let select_rect = (self.build_widget(wk!([container_key], discriminant)))
												.pos(dvec2(geometry.x0, geometry.y0).as_vec2() / scale_factor)
												.size_fixed(
													geometry.width() as f32 / scale_factor,
													geometry.height() as f32 / scale_factor,
												)
												.color(color_select_rect)
												.anim_solved_rect()
												.anim_pos_curve(cursor_anim_props)
												.build();
											self.add_child(selection_container, select_rect);
										}
									}
								}
							}
							self.add_child(subcontainer, selection_container);
						}

						self.add_child(subcontainer, text);
					}
					std::mem::swap(&mut self.text_inputs, &mut text_inputs);
				}
				self.add_child(scrollable_container, subcontainer);
			}
			self.add_child(container, scrollable_container);
		}

		container
	}
}
