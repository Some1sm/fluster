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
//! What the desktop calls our window.
//!
//! Its dialogs need that name to open in front of the window. Without it, KDE Plasma puts them behind it, where nobody
//! sees them.

use std::sync::Arc;

use winit::window::Window;

/// The name is only good for as long as this exists.
#[derive(Default)]
pub struct WindowName {
	name: String,
	#[cfg(target_os = "linux")]
	_wayland: Option<wayland::Exported>,
	/// The connection is gone when the window is, so it goes last.
	_window: Option<Arc<Window>>,
}

impl WindowName {
	/// Without a name, the desktop opens its dialogs wherever it wants.
	#[cfg(target_os = "linux")]
	pub fn new(window: &Arc<Window>) -> Self {
		use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};

		let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle()) else {
			return Self::default();
		};
		match (display.as_raw(), handle.as_raw()) {
			(RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) => {
				// SAFETY: both belong to the window, which is still there.
				match unsafe { wayland::export(display.display, surface.surface) } {
					Ok(exported) => Self {
						name: format!("wayland:{}", exported.handle),
						_wayland: Some(exported),
						_window: Some(Arc::clone(window)),
					},
					Err(e) => {
						tracing::info!("The window has no name for dialogs: {e}");
						Self::default()
					}
				}
			}
			(_, RawWindowHandle::Xlib(handle)) => Self::x11(handle.window),
			(_, RawWindowHandle::Xcb(handle)) => Self::x11(handle.window.get().into()),
			_ => Self::default(),
		}
	}

	#[cfg(not(target_os = "linux"))]
	pub fn new(_window: &Arc<Window>) -> Self {
		Self::default()
	}

	#[cfg(target_os = "linux")]
	fn x11(id: u64) -> Self {
		Self {
			name: format!("x11:{id:x}"),
			..Self::default()
		}
	}

	pub fn as_str(&self) -> &str {
		&self.name
	}
}

#[cfg(target_os = "linux")]
mod wayland {
	use std::{error::Error, ffi::c_void, ptr::NonNull};

	use wayland_client::{
		Connection, Dispatch, EventQueue, Proxy, QueueHandle,
		backend::{Backend, ObjectId},
		delegate_noop,
		globals::{GlobalListContents, registry_queue_init},
		protocol::{wl_registry::WlRegistry, wl_surface::WlSurface},
	};
	use wayland_protocols::xdg::foreign::zv2::client::{
		zxdg_exported_v2::{Event, ZxdgExportedV2},
		zxdg_exporter_v2::ZxdgExporterV2,
	};

	#[derive(Default)]
	struct State {
		handle: Option<String>,
	}

	impl Dispatch<ZxdgExportedV2, ()> for State {
		fn event(state: &mut Self, _: &ZxdgExportedV2, event: Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
			if let Event::Handle { handle } = event {
				state.handle = Some(handle);
			}
		}
	}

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

	delegate_noop!(State: ZxdgExporterV2);

	pub struct Exported {
		pub handle: String,
		exported: ZxdgExportedV2,
		connection: Connection,
		_queue: EventQueue<State>,
	}

	impl Drop for Exported {
		fn drop(&mut self) {
			self.exported.destroy();
			let _ = self.connection.flush();
		}
	}

	/// Let other programs put their windows in front of this one, if they know the handle.
	///
	/// # Safety
	///
	/// They have to be a `wl_display` and a `wl_surface` of it, and the display has to stay longer than the result.
	pub unsafe fn export(display: NonNull<c_void>, surface: NonNull<c_void>) -> Result<Exported, Box<dyn Error>> {
		// SAFETY: see above.
		let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
		let connection = Connection::from_backend(backend);
		// This has its own events, so the ones for the window stay where they belong.
		let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
		let exporter: ZxdgExporterV2 = globals.bind(&queue.handle(), 1..=1, ())?;
		// SAFETY: see above.
		let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) }?;
		let surface = WlSurface::from_id(&connection, id)?;

		let exported = exporter.export_toplevel(&surface, &queue.handle(), ());
		exporter.destroy();
		let mut state = State::default();
		queue.roundtrip(&mut state)?;
		Ok(Exported {
			handle: state.handle.ok_or("the desktop didn't answer")?,
			exported,
			connection,
			_queue: queue,
		})
	}
}
