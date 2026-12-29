use std::error::Error;
use std::num::NonZeroU32;
use std::sync::Arc;

use cursor_icon::CursorIcon;
use frienderer::Renderer;
use frienderer::glam::{UVec2, Vec2, uvec2, vec2};
use glutin::config::{Config, ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, PossiblyCurrentContext, Version};
use glutin::display::GetGlDisplay;
use glutin::prelude::{GlDisplay, NotCurrentGlContext};
use glutin::surface::{GlSurface, Surface, SwapInterval, WindowSurface};
use glutin_winit::{DisplayBuilder, GlWindow};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::raw_window_handle::HasWindowHandle;
use winit::window::{ImePurpose, Window, WindowAttributes};

use crate::windowing::{ImeEvent, Modifiers, MouseButton, TouchPhase, UingApp};
use crate::{PlatformInteractions, WidgetRect};
#[cfg(feature = "subsecond")]
use crate::{handle_hot_reload_patch_request, request_hot_reload_patch};

struct GlContext {
	gl_context: PossiblyCurrentContext,
	gl_surface: Surface<WindowSurface>,
}

pub struct GraphicsContext {
	template_builder: ConfigTemplateBuilder,
	display_builder: DisplayBuilder,
	ctx: Option<GlContext>,
}

impl GraphicsContext {
	pub fn new(win_attribs: &WindowAttributes) -> Self {
		// The template will match only the configurations supporting rendering
		// to windows.
		//
		// XXX We force transparency only on macOS, given that EGL on X11 doesn't
		// have it, but we still want to show window. The macOS situation is like
		// that, because we can query only one config at a time on it, but all
		// normal platforms will return multiple configs, so we can find the config
		// with transparency ourselves inside the `reduce`.
		let template_builder = ConfigTemplateBuilder::new()
			.with_alpha_size(8)
			// .with_transparency(cfg!(target_os = "macos"))
			// .with_multisampling(4)
			;

		let display_builder = DisplayBuilder::new().with_window_attributes(Some(win_attribs.clone()));

		Self {
			template_builder,
			display_builder,
			ctx: None,
		}
	}

	pub fn create_window(
		&mut self,
		event_loop: &ActiveEventLoop,
		win_attribs: &WindowAttributes,
	) -> Result<(Arc<Window>, Renderer), Box<dyn Error>> {
		let (mut window, gl_config) =
			self.display_builder
				.clone()
				.build(event_loop, self.template_builder.clone(), gl_config_picker)?;

		tracing::info!("Chosen OpenGL config:");
		debug_gl_config(&gl_config);

		let raw_window_handle = window
			.as_ref()
			.and_then(|window| window.window_handle().ok())
			.map(|handle| handle.as_raw());

		// XXX The display could be obtained from any object created by it, so we can
		// query it from the config.
		let gl_display = gl_config.display();

		// The context creation part.
		let context_attributes = ContextAttributesBuilder::new()
			.with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
			.build(raw_window_handle);

		// Since glutin by default tries to create OpenGL core context, which may not be
		// present we should try gles.
		let fallback_context_attributes = ContextAttributesBuilder::new()
			.with_context_api(ContextApi::Gles(None))
			.build(raw_window_handle);

		let not_current_gl_context = unsafe {
			gl_display
				.create_context(&gl_config, &context_attributes)
				.unwrap_or_else(|_| {
					gl_display
						.create_context(&gl_config, &fallback_context_attributes)
						.expect("failed to create context")
				})
		};

		let window =
			Arc::new(window.take().unwrap_or_else(|| {
				glutin_winit::finalize_window(event_loop, win_attribs.clone(), &gl_config).unwrap()
			}));

		let surface_attribs = window
			.build_surface_attributes(Default::default())
			.expect("Failed to build surface attributes");

		let gl_surface = unsafe {
			gl_config
				.display()
				.create_window_surface(&gl_config, &surface_attribs)
				.unwrap()
		};

		// Make it current.
		let gl_context = not_current_gl_context.make_current(&gl_surface).unwrap();

		let window_size = window.inner_size();
		let viewport = uvec2(window_size.width, window_size.height).as_vec2();
		let scale_factor = window.scale_factor() as f32;

		// The context needs to be current for the Renderer to set up shaders and buffers.
		let renderer = Renderer::new_with_cstr_loader(viewport, scale_factor, true, |symbol| {
			gl_display.get_proc_address(symbol)
		});

		// Try unsetting vsync.
		if let Err(res) = gl_surface.set_swap_interval(&gl_context, SwapInterval::DontWait) {
			tracing::error!("Error unsetting vsync: {res:?}");
		}

		// // Try setting vsync.
		// if let Err(res) = gl_surface.set_swap_interval(&gl_context, SwapInterval::Wait(NonZeroU32::MIN)) {
		// 	tracing::error!("Error setting vsync: {res:?}");
		// }

		self.ctx = Some(GlContext { gl_context, gl_surface });

		Ok((window, renderer))
	}

	pub fn resize(&self, size: PhysicalSize<u32>) {
		// Some platforms like EGL require resizing GL surface to update the size
		// Notable platforms here are Wayland and macOS, other don't require it
		// and the function is no-op, but it's wise to resize it for portability
		// reasons.
		if let Some(ctx) = &self.ctx {
			ctx.gl_surface.resize(
				&ctx.gl_context,
				NonZeroU32::new(size.width).unwrap(),
				NonZeroU32::new(size.height).unwrap(),
			);
		}
	}

	pub fn swap_buffers(&self) {
		if let Some(ctx) = &self.ctx {
			ctx.gl_surface.swap_buffers(&ctx.gl_context).unwrap();
		}
	}
}

// Find the config with the maximum number of samples, so our triangle will be
// smooth.
pub fn gl_config_picker(configs: Box<dyn Iterator<Item = Config> + '_>) -> Config {
	configs
		// .map(|config| {
		//     debug_gl_config(&config);
		//     config
		// })
		.reduce(|accum, config| {
			if !config.supports_transparency().unwrap_or(false) && accum.supports_transparency().unwrap_or(false) {
				config
			} else {
				accum
			}
		})
		.unwrap()
}

fn debug_gl_config(c: &glutin::config::Config) {
	tracing::info!("  Color buffer type:     {:?}", c.color_buffer_type());
	tracing::info!("  Float pixels:          {:?}", c.float_pixels());
	tracing::info!("  Alpha size:            {:?}", c.alpha_size());
	tracing::info!("  Depth size:            {:?}", c.depth_size());
	tracing::info!("  Stencil size:          {:?}", c.stencil_size());
	tracing::info!("  Num samples:           {:?}", c.num_samples());
	tracing::info!("  Srgb capable:          {:?}", c.srgb_capable());
	tracing::info!("  Config surface types:  {:?}", c.config_surface_types());
	tracing::info!("  Hardware accelerated:  {:?}", c.hardware_accelerated());
	tracing::info!("  Supports transparency: {:?}", c.supports_transparency());
	tracing::info!("  API:                   {:?}", c.api());
	tracing::info!("");
}

pub struct WinitPlatformInteractions {
	window: Arc<Window>,
}

impl WinitPlatformInteractions {
	pub fn new(window: Arc<Window>) -> Self {
		Self { window }
	}
}

impl PlatformInteractions for WinitPlatformInteractions {
	fn disable_ime(&mut self) {
		self.window.set_ime_allowed(false);
	}

	fn enable_ime(&mut self, passwd: bool, rect: WidgetRect) {
		let purpose = if passwd {
			ImePurpose::Password
		} else {
			ImePurpose::Normal
		};
		self.window.set_ime_allowed(true);
		self.window.set_ime_purpose(purpose);
		self.window.set_ime_cursor_area(
			LogicalPosition::new(rect.pos.x, rect.pos.y),
			LogicalSize::new(rect.size.x, rect.size.y),
		);
	}

	fn change_cursor(&mut self, cursor_type: CursorIcon) {
		self.window.set_cursor(cursor_type);
	}
}

pub struct WinitUingAppState {
	window: Arc<Window>,
	renderer: Renderer,
	uing_app: Box<dyn UingApp<KeyEvent>>,
}

pub struct WinitUingApp {
	win_attribs: WindowAttributes,
	graphics_context: GraphicsContext,

	state: Option<WinitUingAppState>,
	make_uing_app: fn(Arc<Window>, f32, Vec2) -> Box<dyn UingApp<KeyEvent>>,

	viewport: UVec2,
}

impl WinitUingApp {
	pub fn new(
		win_attribs: WindowAttributes,
		make_scene: fn(Arc<Window>, f32, Vec2) -> Box<dyn UingApp<KeyEvent>>,
	) -> Self {
		let graphics_context = GraphicsContext::new(&win_attribs);

		Self {
			win_attribs,
			graphics_context,

			state: None,
			make_uing_app: make_scene,

			viewport: UVec2::default(),
		}
	}
}

impl ApplicationHandler for WinitUingApp {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		let (window, renderer) = match (self.graphics_context).create_window(event_loop, &self.win_attribs) {
			Ok(window) => window,
			Err(e) => {
				tracing::error!("Error: {e}");
				event_loop.exit();
				return;
			}
		};
		#[cfg(feature = "subsecond")]
		let hr_window = Arc::clone(&window);
		#[cfg(feature = "subsecond")]
		subsecond::register_handler(Arc::new(move || {
			request_hot_reload_patch();
			hr_window.request_redraw();
		}));

		let win_size = window.inner_size();
		self.viewport = uvec2(win_size.width, win_size.height);

		let scale_factor = window.scale_factor() as f32;
		let scene = (self.make_uing_app)(Arc::clone(&window), scale_factor, self.viewport.as_vec2());

		window.request_redraw();

		self.state = Some(WinitUingAppState {
			window,
			renderer,
			uing_app: scene,
		});
	}

	fn window_event(
		&mut self,
		event_loop: &winit::event_loop::ActiveEventLoop,
		_window_id: winit::window::WindowId,
		event: WindowEvent,
	) {
		match event {
			WindowEvent::Resized(size) if size.width != 0 && size.height != 0 => {
				self.graphics_context.resize(size);
				self.viewport = UVec2::new(size.width, size.height);
				if let Some(state) = self.state.as_mut() {
					state.window.request_redraw();
				}
			}

			WindowEvent::CursorMoved { position, .. } => {
				if let Some(state) = self.state.as_mut() {
					state.window.request_redraw();
					let scale_factor = state.uing_app.ui_mut().scale_factor();
					(state.uing_app).on_cursor_moved(vec2(position.x as f32, position.y as f32) / scale_factor);
				}
			}

			WindowEvent::MouseWheel { delta, phase, .. } => {
				if let Some(s) = self.state.as_mut() {
					s.window.request_redraw();

					let delta = match delta {
						MouseScrollDelta::LineDelta(x, y) => vec2(x, y) * 64.0,
						MouseScrollDelta::PixelDelta(pos) => vec2(pos.x as f32, pos.y as f32),
					};

					let phase = match phase {
						winit::event::TouchPhase::Started => TouchPhase::Started,
						winit::event::TouchPhase::Moved => TouchPhase::Moved,
						winit::event::TouchPhase::Ended => TouchPhase::Ended,
						winit::event::TouchPhase::Cancelled => TouchPhase::Cancelled,
					};

					s.uing_app.on_mouse_wheel(delta, phase);
				}
			}

			WindowEvent::MouseInput { state, button, .. } => {
				if let Some(s) = self.state.as_mut() {
					s.window.request_redraw();

					let button = match button {
						winit::event::MouseButton::Left => MouseButton::Left,
						winit::event::MouseButton::Right => MouseButton::Right,
						winit::event::MouseButton::Middle => MouseButton::Middle,
						winit::event::MouseButton::Back => MouseButton::Back,
						winit::event::MouseButton::Forward => MouseButton::Forward,
						winit::event::MouseButton::Other(b) => MouseButton::Other(b),
					};

					s.uing_app.on_mouse_button(state == ElementState::Pressed, button);
				}
			}

			WindowEvent::CloseRequested => event_loop.exit(),

			WindowEvent::Ime(ime) => {
				let ime = match ime {
					Ime::Enabled => ImeEvent::Enabled,
					Ime::Preedit(text, range) => ImeEvent::Preedit(text, range),
					Ime::Commit(text) => ImeEvent::Commit(text),
					Ime::Disabled => ImeEvent::Disabled,
				};

				if let Some(state) = self.state.as_mut() {
					state.window.request_redraw();
					state.uing_app.on_ime(&ime);
				}
			}

			WindowEvent::ModifiersChanged(modifiers) => {
				if let Some(state) = self.state.as_mut() {
					state.window.request_redraw();

					let modifiers = modifiers.state();
					state.uing_app.on_modifiers_changed(Modifiers {
						shift: modifiers.shift_key(),
						ctrl: modifiers.control_key(),
						alt: modifiers.alt_key(),
						meta: modifiers.super_key(),
					});
				}
			}

			WindowEvent::KeyboardInput {
				event: ref key_event @ KeyEvent { ref logical_key, .. },
				..
			} => {
				if let Some(state) = self.state.as_mut() {
					state.window.request_redraw();
					let handled = state.uing_app.on_key_input(key_event);

					if !handled
						&& key_event.state == ElementState::Released
						&& let Key::Named(NamedKey::Delete) = logical_key.as_ref()
					{
						(state.renderer).resize_glyph_atlas_using_window_size(self.viewport.x, self.viewport.y);
					}
				}
			}

			WindowEvent::RedrawRequested => {
				if let Some(state) = self.state.as_mut() {
					#[cfg(feature = "subsecond")]
					{
						handle_hot_reload_patch_request(|| {
							state.uing_app.ui_mut().request_widget_tree_reset();
							state.uing_app.ui_mut().request_next_frame();
						});
					}

					let scale_factor = state.uing_app.ui_mut().scale_factor();
					(state.renderer).resize(self.viewport.x as i32, self.viewport.y as i32, scale_factor);

					let viewport = self.viewport.as_vec2() / scale_factor;

					#[cfg(feature = "subsecond")]
					subsecond::call(|| {
						(state.uing_app).on_redraw(&mut state.renderer, viewport, scale_factor);
					});
					#[cfg(not(feature = "subsecond"))]
					(state.uing_app).on_redraw(&mut state.renderer, viewport, scale_factor);

					self.graphics_context.swap_buffers();

					if state.uing_app.ui_mut().next_frame_requested() {
						state.window.request_redraw();
					}
				}
			}

			_ => {}
		};
	}
}
