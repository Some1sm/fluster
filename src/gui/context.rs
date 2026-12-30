/*
 * Copyright (C) 2026 Speykious <speykious.dev>
 *
 * This file is part of Fluster.
 *
 * Fluster is free software: you can redistribute it and/or modify it under the
 * terms of the GNU Affero General Public License as published by the Free
 * Software Foundation, either version 3 of the License, or (at your option) any
 * later version.
 *
 * Fluster is distributed in the hope that it will be useful, but WITHOUT ANY
 * WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR
 * A PARTICULAR PURPOSE. See the GNU Affero General Public License for more
 * details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with Fluster. If not, see <https://www.gnu.org/licenses/>.
 */

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use super::{
	keys,
	presence::{Presence, Visibility, WindowRequest},
};
use dioxus_devtools::subsecond;
use uing::glam::{UVec2, Vec2, uvec2, vec2};
use uing::windowing::{ImeEvent, Modifiers, MouseButton, TouchPhase, UingApp};
use uing::{frienderer::Renderer, windowing::winit::GraphicsContext};
use uing::{handle_hot_reload_patch_request, request_hot_reload_patch};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, Ime, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::{
	event::KeyEvent,
	window::{Window, WindowAttributes},
};

/// The things that happen to a window that `UingApp` doesn't know about.
pub trait Scene: UingApp<KeyEvent> {
	/// Someone dragged a file onto the window. Several files come one after another.
	fn on_dropped_file(&mut self, path: PathBuf);
	/// Files are above the window, or not anymore.
	fn on_dragged_file(&mut self, is_there: bool);
	/// How much bigger everything is than the desktop asks for.
	fn zoom(&self) -> f32;
	/// The keyboard goes to this window from now on, or to another one.
	fn on_focus(&mut self, is_focused: bool);
	/// Someone used the proxy. Unlike drawing, this also happens while nobody can see the window.
	fn on_wake(&mut self, renderer: &mut Renderer);
	/// Someone wants to close the window. Returns whether that's the end, and then this is the last chance to do
	/// something.
	fn on_close(&mut self) -> bool;
	/// What should happen to the window.
	fn take_request(&mut self) -> Option<WindowRequest>;
}

pub struct WinitUingAppState {
	window: Arc<Window>,
	/// What the desktop asks for.
	window_scale: f32,
	/// What is used, which includes the zoom.
	scale_factor: f32,
	/// Where the mouse is, in pixels.
	cursor: Vec2,
	renderer: Renderer,
	uing_app: Box<dyn Scene>,
	presence: Presence,
	visibility: Visibility,
}

impl WinitUingAppState {
	/// Hidden windows aren't drawn. If something asked for it anyway, it would look like the desktop did.
	fn request_redraw(&self) {
		if self.visibility.is_shown() {
			self.window.request_redraw();
		}
	}

	/// Do what the interface wants to happen to the window. Returns whether the program goes on.
	fn carry_out(&mut self) -> bool {
		while let Some(request) = self.uing_app.take_request() {
			match request {
				WindowRequest::Show(token) => self.presence.show(token),
				WindowRequest::Hide => self.presence.hide(),
				WindowRequest::Quit => return false,
			}
		}
		true
	}

	/// Use the scale that the desktop and the person want.
	fn update_scale(&mut self, viewport: UVec2) {
		let scale_factor = self.window_scale * self.uing_app.zoom();
		if scale_factor != self.scale_factor {
			self.scale_factor = scale_factor;
			self.uing_app.ui_mut().set_scale_factor(scale_factor);
			(self.renderer).resize(viewport.x as i32, viewport.y as i32, scale_factor);
			// The mouse is still at the same pixel, but that's another place now.
			self.uing_app.on_cursor_moved(self.cursor / scale_factor);
			self.request_redraw();
		}
	}
}

type MakeScene = fn(Arc<Window>, EventLoopProxy<()>, Visibility, f32, Vec2) -> Box<dyn Scene>;

pub struct FlusterApp {
	win_attribs: WindowAttributes,
	proxy: EventLoopProxy<()>,
	graphics_context: GraphicsContext,

	state: Option<WinitUingAppState>,
	/// Presses and releases that wait for the next frame. The UI compares the buttons between frames, so
	/// a click that starts and ends within one frame (tapping a touchpad does that) would get lost.
	waiting_buttons: VecDeque<(bool, MouseButton)>,
	had_button_this_frame: bool,
	make_uing_app: MakeScene,
	/// Whether there's a window at the start.
	visibility: Visibility,

	viewport: UVec2,
}

impl FlusterApp {
	pub fn new(
		win_attribs: WindowAttributes,
		proxy: EventLoopProxy<()>,
		make_scene: MakeScene,
		is_hidden: bool,
	) -> Self {
		let win_attribs = win_attribs.with_visible(!is_hidden);
		let graphics_context = GraphicsContext::new(&win_attribs);

		Self {
			win_attribs,
			proxy,
			graphics_context,

			state: None,
			waiting_buttons: VecDeque::new(),
			had_button_this_frame: false,
			make_uing_app: make_scene,
			visibility: Visibility::new(!is_hidden),

			viewport: UVec2::default(),
		}
	}
}

impl ApplicationHandler for FlusterApp {
	fn resumed(&mut self, event_loop: &ActiveEventLoop) {
		let (window, renderer) = match (self.graphics_context).create_window(event_loop, &self.win_attribs) {
			Ok(window) => window,
			Err(e) => {
				tracing::error!("Error: {e}");
				event_loop.exit();
				return;
			}
		};

		let (hr_window, visibility) = (Arc::clone(&window), self.visibility.clone());
		subsecond::register_handler(Arc::new(move || {
			request_hot_reload_patch();
			if visibility.is_shown() {
				hr_window.request_redraw();
			}
		}));

		let win_size = window.inner_size();
		self.viewport = uvec2(win_size.width, win_size.height);

		let scale_factor = window.scale_factor() as f32;
		let scene = (self.make_uing_app)(
			Arc::clone(&window),
			self.proxy.clone(),
			self.visibility.clone(),
			scale_factor,
			self.viewport.as_vec2(),
		);

		let mut state = WinitUingAppState {
			presence: Presence::new(&window, self.visibility.clone()),
			visibility: self.visibility.clone(),
			window,
			window_scale: scale_factor,
			scale_factor,
			cursor: Vec2::ZERO,
			renderer,
			uing_app: scene,
		};
		state.update_scale(self.viewport);
		state.request_redraw();
		self.state = Some(state);
	}

	fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
		if let Some(state) = self.state.as_mut() {
			state.uing_app.on_wake(&mut state.renderer);
			if !state.carry_out() {
				event_loop.exit();
			}
		}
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
					state.request_redraw();
					(state.renderer).resize(self.viewport.x as i32, self.viewport.y as i32, state.scale_factor);
				}
			}

			WindowEvent::CursorMoved { position, .. } => {
				if let Some(state) = self.state.as_mut() {
					state.request_redraw();
					state.cursor = vec2(position.x as f32, position.y as f32);
					(state.uing_app).on_cursor_moved(state.cursor / state.scale_factor);
				}
			}

			WindowEvent::MouseWheel { delta, phase, .. } => {
				if let Some(s) = self.state.as_mut() {
					s.request_redraw();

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
					s.request_redraw();

					let button = match button {
						winit::event::MouseButton::Left => MouseButton::Left,
						winit::event::MouseButton::Right => MouseButton::Right,
						winit::event::MouseButton::Middle => MouseButton::Middle,
						winit::event::MouseButton::Back => MouseButton::Back,
						winit::event::MouseButton::Forward => MouseButton::Forward,
						winit::event::MouseButton::Other(b) => MouseButton::Other(b),
					};

					let is_pressed = state == ElementState::Pressed;
					if self.had_button_this_frame {
						self.waiting_buttons.push_back((is_pressed, button));
					} else {
						self.had_button_this_frame = true;
						s.uing_app.on_mouse_button(is_pressed, button);
					}
				}
			}

			// On Wayland, the real scale is only known after the window is shown.
			WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
				if let Some(state) = self.state.as_mut() {
					state.window_scale = scale_factor as f32;
					state.update_scale(self.viewport);
				}
			}

			WindowEvent::Focused(is_focused) => {
				if let Some(state) = self.state.as_mut() {
					state.request_redraw();
					state.uing_app.on_focus(is_focused);
				}
			}

			WindowEvent::CloseRequested => {
				if self.state.as_mut().is_none_or(|state| state.uing_app.on_close()) {
					event_loop.exit();
				}
			}

			WindowEvent::HoveredFile(_) | WindowEvent::HoveredFileCancelled => {
				if let Some(state) = self.state.as_mut() {
					state.request_redraw();
					(state.uing_app).on_dragged_file(matches!(event, WindowEvent::HoveredFile(_)));
				}
			}

			WindowEvent::DroppedFile(path) => {
				if let Some(state) = self.state.as_mut() {
					state.request_redraw();
					state.uing_app.on_dropped_file(path);
				}
			}

			WindowEvent::Ime(ime) => {
				let ime = match ime {
					Ime::Enabled => ImeEvent::Enabled,
					Ime::Preedit(text, range) => ImeEvent::Preedit(text, range),
					Ime::Commit(text) => ImeEvent::Commit(text),
					Ime::Disabled => ImeEvent::Disabled,
				};

				if let Some(state) = self.state.as_mut() {
					state.request_redraw();
					state.uing_app.on_ime(&ime);
				}
			}

			WindowEvent::ModifiersChanged(modifiers) => {
				if let Some(state) = self.state.as_mut() {
					state.request_redraw();

					let modifiers = modifiers.state();
					state.uing_app.on_modifiers_changed(Modifiers {
						shift: modifiers.shift_key(),
						ctrl: modifiers.control_key(),
						alt: modifiers.alt_key(),
						meta: modifiers.super_key(),
					});
				}
			}

			// With X11, everything that is held is released when the window loses the focus. That's no reason to do
			// what a key like Alt is for: it was for switching to another window.
			WindowEvent::KeyboardInput {
				event: ref key_event,
				is_synthetic: true,
				..
			} if keys::is_modifier(&keys::name_of_key(key_event.physical_key)) => {}

			WindowEvent::KeyboardInput {
				event: ref key_event, ..
			} => {
				if let Some(state) = self.state.as_mut() {
					state.request_redraw();
					state.uing_app.on_key_input(key_event);
				}
			}

			WindowEvent::RedrawRequested => {
				if let Some(state) = self.state.as_mut()
					&& state.presence.on_redraw()
				{
					handle_hot_reload_patch_request(|| {
						state.uing_app.ui_mut().request_widget_tree_reset();
						state.uing_app.ui_mut().request_next_frame();
					});

					state.update_scale(self.viewport);
					let scale_factor = state.scale_factor;

					let viewport = self.viewport.as_vec2() / scale_factor;
					(state.uing_app).on_redraw(&mut state.renderer, viewport, scale_factor);

					self.graphics_context.swap_buffers();
					state.presence.after_redraw();

					self.had_button_this_frame = false;
					if let Some((is_pressed, button)) = self.waiting_buttons.pop_front() {
						self.had_button_this_frame = true;
						state.uing_app.on_mouse_button(is_pressed, button);
						state.request_redraw();
					}

					if state.uing_app.ui_mut().next_frame_requested() {
						state.request_redraw();
					}
				}
			}

			_ => {}
		};
		if let Some(state) = self.state.as_mut()
			&& !state.carry_out()
		{
			event_loop.exit();
		}
	}
}
