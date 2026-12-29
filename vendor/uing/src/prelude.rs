//! A bunch of helpers and commonly used types.

use cursor_icon::CursorIcon;
use frienderer::glam::{Vec2, Vec4};
use frienderer::{Color, TextureHandle};

use crate::{
	Anchor, CustomRenderFn, FlexDirection, ImageProps, WidgetBuilder, WidgetDim, WidgetFlags, WidgetLayout,
	WidgetPadding, WidgetProps, WidgetSize, WidgetTextProp,
	anime::{AnimFlags, AnimSodProps},
};

pub type Wf = WidgetFlags;
pub type Af = AnimFlags;

/// Create a default [`WidgetProps`].
#[inline(always)]
pub fn props() -> WidgetProps {
	WidgetProps::default()
}

impl<'a> WidgetBuilder<'a> {
	/// Set the tag of the widget.
	#[inline(always)]
	pub const fn tag(mut self, tag: &'static str) -> Self {
		self.props_mut().tag = tag;
		self
	}

	/// Set the Z-index of the widget.
	#[inline(always)]
	pub const fn z_index(mut self, z_index: i32) -> Self {
		self.props_mut().z_index = z_index;
		self
	}

	/// Set the flags of the widget.
	#[inline(always)]
	pub const fn flags(mut self, flags: WidgetFlags) -> Self {
		self.props_mut().flags = flags;
		self
	}

	/// Add flags to the widget.
	#[inline(always)]
	pub const fn add_flags(mut self, flags: WidgetFlags) -> Self {
		self.props_mut().flags.0 |= flags.0;
		self
	}

	/// Set the background color of the widget.
	///
	/// It also automatically sets the [`DRAW_BACKGROUND`](WidgetFlags::DRAW_BACKGROUND) flag.
	#[inline(always)]
	pub const fn color(mut self, color: Color) -> Self {
		self.props_mut().color = color;
		self.props_mut().flags.0 |= Wf::DRAW_BACKGROUND.0;
		self
	}

	/// Set the rotation of the widget.
	#[inline(always)]
	pub const fn rotation(mut self, rotation: f32) -> Self {
		self.props_mut().rotation = rotation;
		self
	}

	/// Set the text of the widget.
	///
	/// It also automatically sets the tag to `"Text"`, the cursor icons to
	/// [`CursorIcon::Text`] and sets the [`DRAW_TEXT`](WidgetFlags::DRAW_TEXT), [`HOVERABLE`](WidgetFlags::HOVERABLE), and [`SELECTABLE`](WidgetFlags::SELECTABLE) flags.
	#[inline(always)]
	pub const fn text(mut self, text: WidgetTextProp) -> Self {
		self.props_mut().tag = "Text";
		self.props_mut().text = text;
		self.props_mut().cursor_icon_on_hover = CursorIcon::Text;
		self.props_mut().cursor_icon_on_press = CursorIcon::Text;
		self.props_mut().flags = match text.is_some() {
			true => WidgetFlags(self.props_mut().flags.0 | Wf::DRAW_TEXT.0 | Wf::HOVERABLE.0 | Wf::SELECTABLE.0),
			false => self.props_mut().flags,
		};
		self
	}

	/// Make the text of the widget non-selectable.
	pub const fn not_selectable(mut self) -> Self {
		self.props_mut().flags.0 &= !(Wf::SELECTABLE.0 | Wf::HOVERABLE.0);
		self
	}

	/// Set the image of the widget in the simplest way.
	///
	/// For slightly more advanced usage (UV coordinates), see [`WidgetBuilder::image_ext`].
	///
	/// It also automatically sets the tag to `"Image"` and sets the
	/// [`DRAW_IMAGE`](WidgetFlags::DRAW_IMAGE) flag.
	#[inline(always)]
	pub const fn image(self, image: TextureHandle) -> Self {
		self.image_ext(ImageProps::new(image))
	}

	/// Set the image of the widget, with a more advanced [`ImageProps`] struct, letting you specify UV coordinates.
	/// This is useful for spritesheets.
	///
	/// It also automatically sets the tag to `"Image"` and sets the
	/// [`DRAW_IMAGE`](WidgetFlags::DRAW_IMAGE) flag.
	#[inline(always)]
	pub const fn image_ext(mut self, image: ImageProps) -> Self {
		self.props_mut().tag = "Image";
		self.props_mut().image = Some(image);
		self.props_mut().flags.0 |= Wf::DRAW_IMAGE.0;
		self
	}

	/// Set the border color of the widget.
	///
	/// It also automatically sets the [`DRAW_BORDER`](WidgetFlags::DRAW_BORDER) flag.
	#[inline(always)]
	pub const fn border_color(mut self, border_color: Color) -> Self {
		self.props_mut().border_color = border_color;
		self.props_mut().flags.0 |= Wf::DRAW_BORDER.0;
		self
	}

	/// Set the border width of the widget.
	///
	/// It also automatically sets the [`DRAW_BORDER`](WidgetFlags::DRAW_BORDER) flag.
	#[inline(always)]
	pub const fn border_width(mut self, border_width: Vec4) -> Self {
		self.props_mut().border_width = border_width;
		self.props_mut().flags.0 |= Wf::DRAW_BORDER.0;
		self
	}

	/// Set the border radius of the widget.
	///
	/// It also automatically sets the [`DRAW_BORDER`](WidgetFlags::DRAW_BORDER) flag.
	#[inline(always)]
	pub const fn border_radius(mut self, border_radius: Vec4) -> Self {
		self.props_mut().border_radius = border_radius;
		self
	}

	/// Set the box shadow properties of the widget.
	///
	/// It also automatically sets the [`DRAW_BOX_SHADOW`](WidgetFlags::DRAW_BOX_SHADOW) flag.
	#[inline(always)]
	pub const fn box_shadow(mut self, color: Color, radius: f32, offset: Vec2) -> Self {
		self.props_mut().flags.0 |= Wf::DRAW_BOX_SHADOW.0;
		self.props_mut().box_shadow_color = color;
		self.props_mut().box_shadow_radius = radius;
		self.props_mut().box_shadow_offset = offset;
		self
	}

	/// Set the cursor icon on hover of the widget.
	#[inline(always)]
	pub const fn cursor_icon_on_hover(mut self, cursor_icon_on_hover: CursorIcon) -> Self {
		self.props_mut().cursor_icon_on_hover = cursor_icon_on_hover;
		self
	}

	/// Set the cursor icon on press of the widget.
	#[inline(always)]
	pub const fn cursor_icon_on_press(mut self, cursor_icon_on_press: CursorIcon) -> Self {
		self.props_mut().cursor_icon_on_press = cursor_icon_on_press;
		self
	}

	/// Set the cursor icons of the widget.
	#[inline(always)]
	pub const fn cursor_icons(mut self, cursor_icon_on_hover: CursorIcon, cursor_icon_on_press: CursorIcon) -> Self {
		self.props_mut().cursor_icon_on_hover = cursor_icon_on_hover;
		self.props_mut().cursor_icon_on_press = cursor_icon_on_press;
		self
	}

	/// Set the animation flags of the widget.
	#[inline(always)]
	pub const fn anim_flags(mut self, anim_flags: AnimFlags) -> Self {
		self.props_mut().anim_flags = anim_flags;
		self
	}

	/// Set the animation color curve of the widget.
	#[inline(always)]
	pub const fn anim_col_curve(mut self, anim_col_curve: AnimSodProps) -> Self {
		self.props_mut().anim_col_curve = Some(anim_col_curve);
		self
	}

	/// Set the animation position curve of the widget.
	#[inline(always)]
	pub const fn anim_pos_curve(mut self, anim_pos_curve: AnimSodProps) -> Self {
		self.props_mut().anim_pos_curve = Some(anim_pos_curve);
		self
	}

	/// Set the anchor and origin of the widget to the same value.
	#[inline(always)]
	pub const fn anchorigin(mut self, anchor: Anchor) -> Self {
		self.props_mut().anchor = anchor;
		self.props_mut().origin = anchor;
		self
	}

	/// Set the anchor and origin of the widget.
	#[inline(always)]
	pub const fn anchor_origin(mut self, anchor: Anchor, origin: Anchor) -> Self {
		self.props_mut().anchor = anchor;
		self.props_mut().origin = origin;
		self
	}

	/// Set the position offset of the widget.
	#[inline(always)]
	pub const fn pos(mut self, pos: Vec2) -> Self {
		self.props_mut().pos = pos;
		self
	}

	/// Set the drawing offset of the widget.
	#[inline(always)]
	pub const fn draw_offset(mut self, draw_offset: Vec2) -> Self {
		self.props_mut().draw_offset = draw_offset;
		self
	}

	/// Set the declarative size of the widget.
	#[inline(always)]
	pub const fn size(mut self, size: WidgetSize) -> Self {
		self.props_mut().size = size;
		self
	}

	/// Set the padding of the widget.
	#[inline(always)]
	pub const fn padding(mut self, padding: WidgetPadding) -> Self {
		self.props_mut().padding = padding;
		self
	}

	/// Set the layout of the widget.
	#[inline(always)]
	pub const fn layout(mut self, layout: WidgetLayout) -> Self {
		self.props_mut().layout = layout;
		self
	}

	#[inline(always)]
	pub(crate) const fn debug_layer(mut self, debug_layer: u32) -> Self {
		self.props_mut().debug_layer = debug_layer;
		self
	}

	/// Set both the anchor and origin to [`Anchor::TOP_LEFT`].
	#[inline(always)]
	pub const fn top_left(self) -> Self {
		self.anchorigin(Anchor::TOP_LEFT)
	}

	/// Set both the anchor and origin to [`Anchor::TOP_CENTER`].
	#[inline(always)]
	pub const fn top_center(self) -> Self {
		self.anchorigin(Anchor::TOP_CENTER)
	}

	/// Set both the anchor and origin to [`Anchor::TOP_RIGHT`].
	#[inline(always)]
	pub const fn top_right(self) -> Self {
		self.anchorigin(Anchor::TOP_RIGHT)
	}

	/// Set both the anchor and origin to [`Anchor::CENTER_LEFT`].
	#[inline(always)]
	pub const fn center_left(self) -> Self {
		self.anchorigin(Anchor::CENTER_LEFT)
	}

	/// Set both the anchor and origin to [`Anchor::CENTER`].
	#[inline(always)]
	pub const fn center(self) -> Self {
		self.anchorigin(Anchor::CENTER)
	}

	/// Set both the anchor and origin to [`Anchor::CENTER_RIGHT`].
	#[inline(always)]
	pub const fn center_right(self) -> Self {
		self.anchorigin(Anchor::CENTER_RIGHT)
	}

	/// Set both the anchor and origin to [`Anchor::BOTTOM_LEFT`].
	#[inline(always)]
	pub const fn bottom_left(self) -> Self {
		self.anchorigin(Anchor::BOTTOM_LEFT)
	}

	/// Set both the anchor and origin to [`Anchor::BOTTOM_CENTER`].
	#[inline(always)]
	pub const fn bottom_center(self) -> Self {
		self.anchorigin(Anchor::BOTTOM_CENTER)
	}

	/// Set both the anchor and origin to [`Anchor::BOTTOM_RIGHT`].
	#[inline(always)]
	pub const fn bottom_right(self) -> Self {
		self.anchorigin(Anchor::BOTTOM_RIGHT)
	}

	/// Set the border properties of the widget.
	///
	/// It also automatically sets the [`DRAW_BORDER`](WidgetFlags::DRAW_BORDER) flag.
	#[inline(always)]
	pub const fn border(mut self, color: Color, width: Vec4, radius: Vec4) -> Self {
		self.props_mut().border_color = color;
		self.props_mut().border_width = width;
		self.props_mut().border_radius = radius;
		self.props_mut().flags.0 |= Wf::DRAW_BORDER.0;
		self
	}

	/// Set the declarative size of the widget to a fixed value on both axes.
	#[inline(always)]
	pub const fn size_fixed(mut self, w: f32, h: f32) -> Self {
		self.props_mut().size = WidgetSize::fixed(w, h);
		self
	}

	/// Set the declarative size of the widget to hug on both axes.
	#[inline(always)]
	pub const fn size_hug(mut self) -> Self {
		self.props_mut().size = WidgetSize::hug();
		self
	}

	/// Set the declarative size of the widget to hug-round on both axes.
	#[inline(always)]
	pub const fn size_hug_round(mut self) -> Self {
		self.props_mut().size = WidgetSize::hug_round();
		self
	}

	/// Set the declarative size of the widget to fill on both axes.
	#[inline(always)]
	pub const fn size_fill(mut self) -> Self {
		self.props_mut().size = WidgetSize::fill();
		self
	}

	/// Set the declarative size of the widget to fill-respect-hug on both axes.
	#[inline(always)]
	pub const fn size_fill_respect_hug(mut self) -> Self {
		self.props_mut().size = WidgetSize::fill_respect_hug();
		self
	}

	/// Set the declarative size of the widget (width, height).
	#[inline(always)]
	pub const fn size_wh(mut self, w: WidgetDim, h: WidgetDim) -> Self {
		self.props_mut().size = WidgetSize::new(w, h);
		self
	}

	/// Set the padding of the widget (top, right, bottom, left).
	#[inline(always)]
	pub const fn pad_trbl(mut self, t: f32, r: f32, b: f32, l: f32) -> Self {
		self.props_mut().padding = WidgetPadding::trbl(t, r, b, l);
		self
	}

	/// Set the padding of the widget to the same value on all sides.
	#[inline(always)]
	pub const fn pad_all(mut self, x: f32) -> Self {
		self.props_mut().padding = WidgetPadding::all(x);
		self
	}

	/// Set the padding of the widget to one value for horizontal sides (left,
	/// right) and another value for vertical sides (top, bottom).
	#[inline(always)]
	pub const fn pad_hv(mut self, h: f32, v: f32) -> Self {
		self.props_mut().padding = WidgetPadding::hv(h, v);
		self
	}

	/// Set the layout to stacked.
	#[inline(always)]
	pub const fn stacked(mut self) -> Self {
		self.props_mut().layout = WidgetLayout::Stacked;
		self
	}

	/// Set the layout to flex.
	#[inline(always)]
	pub const fn flex(mut self, direction: FlexDirection, gap: f32, wrap: bool) -> Self {
		self.props_mut().layout = WidgetLayout::flex(direction, gap, wrap);
		self
	}

	/// Set the layout to flex horizontally with no wrapping.
	#[inline(always)]
	pub const fn flex_row(mut self, gap: f32) -> Self {
		self.props_mut().layout = WidgetLayout::flex(FlexDirection::Horizontal, gap, false);
		self
	}

	/// Set the layout to flex vertically with no wrapping.
	#[inline(always)]
	pub const fn flex_col(mut self, gap: f32) -> Self {
		self.props_mut().layout = WidgetLayout::flex(FlexDirection::Vertical, gap, false);
		self
	}

	/// Set the layout to flex horizontally with wrapping.
	#[inline(always)]
	pub const fn flex_row_wrap(mut self, gap: f32) -> Self {
		self.props_mut().layout = WidgetLayout::flex(FlexDirection::Horizontal, gap, true);
		self
	}

	/// Set the layout to flex vertically with wrapping.
	#[inline(always)]
	pub const fn flex_col_wrap(mut self, gap: f32) -> Self {
		self.props_mut().layout = WidgetLayout::flex(FlexDirection::Vertical, gap, true);
		self
	}

	/// Set the layout to table.
	#[inline(always)]
	pub const fn table(mut self, direction: FlexDirection, stride: u32, gap: Vec2) -> Self {
		self.props_mut().layout = WidgetLayout::table(direction, stride, gap);
		self
	}

	/// Set the layout to table with a horizontal direction (the stride is a row).
	#[inline(always)]
	pub const fn table_row(self, stride: u32, gap: Vec2) -> Self {
		self.table(FlexDirection::Horizontal, stride, gap)
	}

	/// Set the layout to table with a vertical direction (the stride is a column).
	#[inline(always)]
	pub const fn table_col(self, stride: u32, gap: Vec2) -> Self {
		self.table(FlexDirection::Vertical, stride, gap)
	}

	/// Set the [`WidgetFlags::DISABLED`] flag.
	#[inline(always)]
	pub const fn disabled(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::DISABLED.0;
		self
	}

	/// Set the [`WidgetFlags::FOCUSABLE`] flag.
	#[inline(always)]
	pub const fn focusable(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::FOCUSABLE.0;
		self
	}

	/// Set the [`WidgetFlags::HOVERABLE`] flag.
	#[inline(always)]
	pub const fn hoverable(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::HOVERABLE.0;
		self
	}

	/// Set the [`WidgetFlags::CLICKABLE`] flag.
	///
	/// This also sets the [`WidgetFlags::HOVERABLE`] flag.
	#[inline(always)]
	pub const fn clickable(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::HOVERABLE.0 | Wf::CLICKABLE.0;
		self
	}

	/// Set the [`WidgetFlags::CLIP_CONTENT`] flag.
	#[inline(always)]
	pub const fn clip_content(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::CLIP_CONTENT.0;
		self
	}

	/// Set the [`WidgetFlags::CAPTURE_HOVER`] flag.
	#[inline(always)]
	pub const fn capture_hover(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::CAPTURE_HOVER.0;
		self
	}

	/// unset the [`WidgetFlags::CAPTURE_HOVER`] flag.
	#[inline(always)]
	pub const fn no_capture_hover(mut self) -> Self {
		self.props_mut().flags.0 &= !Wf::CAPTURE_HOVER.0;
		self
	}

	/// Set the widget as scrollable on the Y axis.
	#[inline(always)]
	pub fn scrollable(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::HOVERABLE.0 | Wf::CLICKABLE.0 | Wf::CAPTURE_HOVER.0 | Wf::SCROLLABLE_Y.0;
		self.props_mut().anim_flags.0 |= Af::SCROLL_POS.0;
		self.props_mut().anim_pos_curve = Some(default_scroll_anim_sod_props());
		self
	}

	/// Set the widget as scrollable on the X axis.
	#[inline(always)]
	pub fn scrollable_x(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::HOVERABLE.0 | Wf::CLICKABLE.0 | Wf::CAPTURE_HOVER.0 | Wf::SCROLLABLE_X.0;
		self.props_mut().anim_flags.0 |= Af::SCROLL_POS.0;
		self.props_mut().anim_pos_curve = Some(default_scroll_anim_sod_props());
		self
	}

	/// Set the widget as scrollable by dragging the mouse.
	pub fn drag_scrollable(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::DRAG_SCROLLABLE.0;
		self.props_mut().cursor_icon_on_press = CursorIcon::Grabbing;
		self
	}

	/// Set the [`WidgetFlags::TEXT_INPUT`] flag.
	#[inline(always)]
	pub const fn text_input(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::TEXT_INPUT.0;
		self
	}

	/// Set the [`WidgetFlags::PASSWD_INPUT`] flag.
	///
	/// This also sets the [`WidgetFlags::TEXT_INPUT`] flag.
	#[inline(always)]
	pub const fn passwd_input(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::TEXT_INPUT.0 | Wf::PASSWD_INPUT.0;
		self
	}

	/// Unset the [`WidgetFlags::IMAGE_FILL`] flag.
	#[inline(always)]
	pub const fn image_fit(mut self) -> Self {
		self.props_mut().flags.0 &= !Wf::IMAGE_FILL.0;
		self
	}

	/// Set the [`WidgetFlags::IMAGE_FILL`] flag.
	#[inline(always)]
	pub const fn image_fill(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::IMAGE_FILL.0;
		self
	}

	/// Set the [`WidgetFlags::IMAGE_KEEP_RATIO`] flag.
	#[inline(always)]
	pub const fn image_keep_ratio(mut self) -> Self {
		self.props_mut().flags.0 |= Wf::IMAGE_KEEP_RATIO.0;
		self
	}

	/// Animate the widget's relative position.
	#[inline(always)]
	pub const fn anim_rel_pos(mut self) -> Self {
		self.props_mut().anim_flags.0 |= Af::SOLVED_REL_POS.0;
		self
	}

	/// Animate the widget's size.
	#[inline(always)]
	pub const fn anim_size(mut self) -> Self {
		self.props_mut().anim_flags.0 |= Af::SOLVED_SIZE.0;
		self
	}

	/// Animate the widget's relative position and size.
	#[inline(always)]
	pub const fn anim_solved_rect(mut self) -> Self {
		self.props_mut().anim_flags.0 |= Af::SOLVED_RECT.0;
		self
	}

	/// Animate the widget's colors.
	#[inline(always)]
	pub const fn anim_colors(mut self) -> Self {
		self.props_mut().anim_flags.0 |= Af::COLORS.0;
		self
	}

	/// Set the widget's custom rendering function.
	#[inline(always)]
	pub const fn custom_render(mut self, custom_render: CustomRenderFn) -> Self {
		self.props_mut().custom_render = Some(custom_render);
		self
	}
}

/// Shortcut for [`WidgetDim::Fixed`].
#[inline(always)]
pub const fn fixed(x: f32) -> WidgetDim {
	WidgetDim::Fixed(x)
}

/// Shortcut for [`WidgetDim::fill_frac`].
#[inline(always)]
pub const fn fill_frac(fraction: f32) -> WidgetDim {
	WidgetDim::fill_frac(fraction)
}

/// Shortcut for [`WidgetDim::fill_respect_hug_frac`].
#[inline(always)]
pub const fn fill_respect_hug_frac(fraction: f32) -> WidgetDim {
	WidgetDim::fill_respect_hug_frac(fraction)
}

/// Shortcut for [`WidgetDim::fill`].
pub const FILL: WidgetDim = WidgetDim::fill();
/// Shortcut for [`WidgetDim::fill_respect_hug`].
pub const FILL_RESPECT_HUG: WidgetDim = WidgetDim::fill_respect_hug();

/// Shortcut for [`WidgetDim::hug`].
pub const HUG: WidgetDim = WidgetDim::hug();
/// Shortcut for [`WidgetDim::hug_round`].
pub const HUG_ROUND: WidgetDim = WidgetDim::hug_round();

/// SOD properties used in the widget's scroll feature and the
/// [monosize scroll view](crate::UiContext::monosize_scroll_view) when scrolling with
/// the mouse wheel.
pub fn default_scroll_anim_sod_props() -> AnimSodProps {
	AnimSodProps::new(8.0, 1.0, 0.0)
}
