/*
 * Copyright (C) 2026 Some1sm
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
//! Hiding the window and bringing it back. While it's hidden, Fluster is only an icon in the tray.
//!
//! winit can't do that with Wayland, so there it's done here: a window without a picture isn't shown. Nothing may be
//! drawn until the desktop says that it's ready for a picture again.

use std::sync::{
	Arc,
	atomic::{AtomicBool, Ordering},
};

use winit::window::{UserAttentionType, Window};

/// What the interface wants to happen to the window.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowRequest {
	/// Show it, or bring it to the front. The desktop hands out something that allows the latter, for a click.
	Show(Option<String>),
	Hide,
	/// End the program.
	Quit,
}

/// Whether the window can be drawn. Everyone who wants to know has a copy.
#[derive(Clone)]
pub struct Visibility(Arc<AtomicBool>);

impl Visibility {
	pub fn new(is_shown: bool) -> Self {
		Self(Arc::new(AtomicBool::new(is_shown)))
	}

	pub fn is_shown(&self) -> bool {
		self.0.load(Ordering::Relaxed)
	}

	fn set(&self, is_shown: bool) {
		self.0.store(is_shown, Ordering::Relaxed);
	}
}

pub struct Presence {
	window: Arc<Window>,
	visibility: Visibility,
	/// It was on the screen before, and the desktop has to say when it can be there again.
	is_appearing: bool,
	was_drawn: bool,
	/// For the moment when it's on the screen.
	token: Option<String>,
	#[cfg(target_os = "linux")]
	wayland: Option<wayland::Surface>,
}

impl Presence {
	pub fn new(window: &Arc<Window>, visibility: Visibility) -> Self {
		#[cfg(target_os = "linux")]
		let wayland = wayland::Surface::new(window);
		#[cfg(target_os = "linux")]
		if let Some(wayland) = &wayland
			&& !visibility.is_shown()
		{
			wayland.set_listed(false);
		}
		Self {
			window: Arc::clone(window),
			visibility,
			is_appearing: false,
			was_drawn: false,
			token: None,
			#[cfg(target_os = "linux")]
			wayland,
		}
	}

	pub fn hide(&mut self) {
		if !self.visibility.is_shown() && !self.is_appearing {
			return;
		}
		self.visibility.set(false);
		self.is_appearing = false;
		self.token = None;
		#[cfg(target_os = "linux")]
		if let Some(wayland) = &self.wayland {
			return wayland.hide();
		}
		self.window.set_visible(false);
	}

	pub fn show(&mut self, token: Option<String>) {
		if self.visibility.is_shown() {
			return self.bring_to_front(token);
		}
		self.token = token;
		#[cfg(target_os = "linux")]
		if let Some(wayland) = &self.wayland {
			if self.was_drawn {
				if !std::mem::replace(&mut self.is_appearing, true) {
					wayland.prepare();
				}
			} else {
				// It's still waiting for its very first picture.
				wayland.set_listed(true);
				self.visibility.set(true);
				self.window.request_redraw();
			}
			return;
		}
		self.visibility.set(true);
		self.window.set_visible(true);
		self.window.set_minimized(false);
		self.window.focus_window();
		self.window.request_redraw();
	}

	/// Something asks to draw the window. Returns whether it can be drawn. As long as it's hidden, only the desktop asks,
	/// and it does so when it's ready.
	pub fn on_redraw(&mut self) -> bool {
		if std::mem::take(&mut self.is_appearing) {
			self.visibility.set(true);
		}
		self.visibility.is_shown()
	}

	/// It was drawn.
	pub fn after_redraw(&mut self) {
		self.was_drawn = true;
		if let Some(token) = self.token.take() {
			self.bring_to_front(Some(token));
		}
	}

	fn bring_to_front(&self, token: Option<String>) {
		#[cfg(target_os = "linux")]
		if let Some(wayland) = &self.wayland
			&& let Some(token) = &token
			&& wayland.activate(token)
		{
			return;
		}
		let _ = token;
		if !self.window.has_focus() {
			#[cfg(target_os = "linux")]
			let can_restore = self.wayland.is_none();
			#[cfg(not(target_os = "linux"))]
			let can_restore = true;
			if can_restore {
				self.window.set_minimized(false);
				self.window.focus_window();
			}
			// Not every desktop lets a window come to the front by itself.
			(self.window).request_user_attention(Some(UserAttentionType::Informational));
		}
	}
}

#[cfg(target_os = "linux")]
mod wayland {
	use std::{cell::Cell, error::Error, sync::Arc};

	use wayland_client::{
		Connection, Dispatch, EventQueue, Proxy, QueueHandle,
		backend::{Backend, ObjectId},
		delegate_noop,
		globals::{GlobalListContents, registry_queue_init},
		protocol::{wl_registry::WlRegistry, wl_surface::WlSurface},
	};
	use wayland_protocols::xdg::{
		activation::v1::client::xdg_activation_v1::XdgActivationV1, shell::client::xdg_toplevel::XdgToplevel,
	};
	use wayland_protocols_plasma::plasma_shell::client::{
		org_kde_plasma_shell::OrgKdePlasmaShell, org_kde_plasma_surface::OrgKdePlasmaSurface,
	};
	use winit::{
		platform::wayland::WindowExtWayland,
		raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle},
		window::Window,
	};

	struct State;

	impl Dispatch<WlRegistry, GlobalListContents> for State {
		fn event(
			_: &mut Self,
			_: &WlRegistry,
			_: <WlRegistry as Proxy>::Event,
			_: &GlobalListContents,
			_: &Connection,
			_: &QueueHandle<Self>,
		) {
		}
	}

	delegate_noop!(State: ignore XdgActivationV1);
	delegate_noop!(State: ignore OrgKdePlasmaShell);
	delegate_noop!(State: ignore OrgKdePlasmaSurface);

	/// The window, for the things that winit doesn't do with it.
	pub struct Surface {
		surface: WlSurface,
		/// The same as a window, with a name and a size.
		toplevel: Option<XdgToplevel>,
		/// Before it was hidden.
		was_maximized: Cell<bool>,
		was_fullscreen: Cell<bool>,
		activation: Option<XdgActivationV1>,
		/// Only KDE has this.
		plasma: Option<OrgKdePlasmaSurface>,
		connection: Connection,
		_queue: EventQueue<State>,
		/// The connection is gone when the window is, so it goes last.
		window: Arc<Window>,
	}

	impl Surface {
		/// Nothing with X11.
		pub fn new(window: &Arc<Window>) -> Option<Self> {
			let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle()) else {
				return None;
			};
			let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) =
				(display.as_raw(), handle.as_raw())
			else {
				return None;
			};
			let connect = || -> Result<Self, Box<dyn Error>> {
				// SAFETY: both belong to the window, which is there for as long as the result.
				let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
				let connection = Connection::from_backend(backend);
				let (globals, queue) = registry_queue_init::<State>(&connection)?;
				// SAFETY: see above.
				let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) }?;
				let toplevel = window.xdg_toplevel().and_then(|toplevel| {
					// SAFETY: see above.
					let id = unsafe { ObjectId::from_ptr(XdgToplevel::interface(), toplevel.as_ptr().cast()) }.ok()?;
					XdgToplevel::from_id(&connection, id).ok()
				});
				let surface = WlSurface::from_id(&connection, id)?;
				let plasma = globals.bind::<OrgKdePlasmaShell, _, _>(&queue.handle(), 5..=8, ()).ok();
				let plasma = plasma.map(|shell| shell.get_surface(&surface, &queue.handle(), ()));
				Ok(Self {
					surface,
					plasma,
					toplevel,
					was_maximized: Cell::new(false),
					was_fullscreen: Cell::new(false),
					activation: globals.bind(&queue.handle(), 1..=1, ()).ok(),
					connection,
					_queue: queue,
					window: Arc::clone(window),
				})
			};
			connect()
				.inspect_err(|e| tracing::warn!("The window can't be hidden: {e}"))
				.ok()
		}

		/// KDE has a window in its task bar even if it never had a picture.
		pub fn set_listed(&self, is_listed: bool) {
			if let Some(plasma) = &self.plasma {
				plasma.set_skip_taskbar(u32::from(!is_listed));
				plasma.set_skip_switcher(u32::from(!is_listed));
				let _ = self.connection.flush();
			}
		}

		/// Take its picture away.
		pub fn hide(&self) {
			self.was_maximized.set(self.window.is_maximized());
			self.was_fullscreen.set(self.window.fullscreen().is_some());
			self.surface.attach(None, 0, 0);
			self.surface.commit();
			let _ = self.connection.flush();
		}

		/// Ask the desktop to get ready for the next picture. Its answer goes to winit, which wants to draw then.
		pub fn prepare(&self) {
			// The desktop forgets everything about a window that is hidden.
			if let Some(toplevel) = &self.toplevel {
				toplevel.set_app_id("fluster".to_owned());
				toplevel.set_title("Fluster".to_owned());
				if self.was_maximized.get() {
					toplevel.set_maximized();
				}
				if self.was_fullscreen.get() {
					toplevel.set_fullscreen(None);
				}
			}
			self.surface.commit();
			let _ = self.connection.flush();
		}

		pub fn activate(&self, token: &str) -> bool {
			let Some(activation) = &self.activation else {
				return false;
			};
			activation.activate(token.to_owned(), &self.surface);
			self.connection.flush().is_ok()
		}
	}
}
