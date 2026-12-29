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

//! Files that are dragged onto the window, on Wayland. With X11, winit takes care of it, but not here.

use std::{
	io::{ErrorKind, Read},
	os::{fd::AsFd, unix::net::UnixStream},
	path::PathBuf,
	sync::{Arc, Mutex},
	time::Duration,
};

use wayland_client::{
	Connection, Dispatch, Proxy, QueueHandle,
	backend::Backend,
	delegate_noop, event_created_child,
	globals::{GlobalListContents, registry_queue_init},
	protocol::{
		wl_data_device::{self, WlDataDevice},
		wl_data_device_manager::{DndAction, WlDataDeviceManager},
		wl_data_offer::{self, WlDataOffer},
		wl_registry::WlRegistry,
		wl_seat::WlSeat,
	},
};
use winit::{
	raw_window_handle::{HasDisplayHandle, RawDisplayHandle},
	window::Window,
};

use crate::net::{Event, Events};

/// A list of addresses, which is how every file manager does it.
const FILES: &str = "text/uri-list";
/// The other program could hang while it tells us what it has.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Nobody drags this many files.
const MAX_LENGTH: u64 = 1024 * 1024;

/// Tell the interface about files that are dragged onto the window, until the program ends. Without Wayland, this
/// does nothing.
pub fn watch(window: &Arc<Window>, events: Events) {
	if !matches!(
		window.display_handle().map(|display| display.as_raw()),
		Ok(RawDisplayHandle::Wayland(_))
	) {
		return;
	}
	// The window keeps the connection to the desktop open, so the thread has to have it.
	let window = Arc::clone(window);
	let run = move || {
		if let Err(e) = listen(&window, events) {
			tracing::warn!("Files can't be dropped on the window: {e}");
		}
	};
	(std::thread::Builder::new().name("file-drop".into()).spawn(run)).expect("cannot start a thread for dropped files");
}

fn listen(window: &Window, events: Events) -> Result<(), Box<dyn std::error::Error>> {
	let RawDisplayHandle::Wayland(display) = window.display_handle()?.as_raw() else {
		return Ok(());
	};
	// SAFETY: it belongs to the window, which is there for as long as this runs.
	let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
	let connection = Connection::from_backend(backend);
	// This has its own events, so the ones for the window stay where they belong.
	let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
	let manager: WlDataDeviceManager = globals.bind(&queue.handle(), 1..=3, ())?;
	let seats = globals.contents().with_list(|list| {
		let seats = list
			.iter()
			.filter(|global| global.interface == WlSeat::interface().name);
		seats.map(|global| global.name).collect::<Vec<_>>()
	});
	for seat in seats {
		let seat: WlSeat = globals.registry().bind(seat, 1, &queue.handle(), ());
		manager.get_data_device(&seat, &queue.handle(), ());
	}

	let mut state = State {
		connection,
		events,
		dragged: None,
	};
	loop {
		queue.blocking_dispatch(&mut state)?;
	}
}

struct State {
	connection: Connection,
	events: Events,
	/// What is above the window right now, if we can use it.
	dragged: Option<WlDataOffer>,
}

/// Whether it's about files.
#[derive(Default)]
struct HasFiles(Mutex<bool>);

impl State {
	fn forget(&mut self) {
		if let Some(offer) = self.dragged.take() {
			offer.destroy();
			self.events.send(Event::Dragging(false));
		}
	}

	fn receive(&self, offer: &WlDataOffer) -> std::io::Result<String> {
		// A pipe would do as well, but reading from one can't time out.
		let (mut ours, theirs) = UnixStream::pair()?;
		ours.set_read_timeout(Some(TIMEOUT))?;
		offer.receive(FILES.into(), theirs.as_fd());
		self.connection.flush().map_err(std::io::Error::other)?;
		// It's over when the last copy is closed, and that has to be the one of the other program.
		drop(theirs);
		let mut list = Vec::new();
		match (&mut ours).take(MAX_LENGTH).read_to_end(&mut list) {
			// Some keep it open, but by then everything has arrived.
			Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) && !list.is_empty() => {}
			result => drop(result?),
		}
		Ok(String::from_utf8_lossy(&list).into_owned())
	}
}

impl Dispatch<WlDataDevice, ()> for State {
	fn event(
		state: &mut Self,
		_: &WlDataDevice,
		event: wl_data_device::Event,
		_: &(),
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		match event {
			wl_data_device::Event::Enter { serial, id, .. } => {
				state.forget();
				let Some(offer) = id else { return };
				let has_files = (offer.data::<HasFiles>()).is_some_and(|has_files| *has_files.0.lock().unwrap());
				if !has_files {
					offer.accept(serial, None);
					offer.destroy();
					let _ = state.connection.flush();
					return;
				}
				offer.accept(serial, Some(FILES.into()));
				if offer.version() >= 3 {
					offer.set_actions(DndAction::Copy, DndAction::Copy);
				}
				let _ = state.connection.flush();
				state.dragged = Some(offer);
				state.events.send(Event::Dragging(true));
			}
			wl_data_device::Event::Leave => state.forget(),
			wl_data_device::Event::Drop => {
				let Some(offer) = &state.dragged else { return };
				match state.receive(offer) {
					Ok(list) => {
						if offer.version() >= 3 {
							offer.finish();
						}
						state.events.send(Event::Dropped(paths(&list)));
					}
					Err(e) => state.events.send(Event::Error(e.to_string())),
				}
				state.forget();
				let _ = state.connection.flush();
			}
			// What was copied. Pasting works in another way.
			wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
			_ => {}
		}
	}

	event_created_child!(State, WlDataDevice, [
		wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, HasFiles::default()),
	]);
}

impl Dispatch<WlDataOffer, HasFiles> for State {
	fn event(
		_: &mut Self,
		_: &WlDataOffer,
		event: wl_data_offer::Event,
		has_files: &HasFiles,
		_: &Connection,
		_: &QueueHandle<Self>,
	) {
		if let wl_data_offer::Event::Offer { mime_type } = event
			&& mime_type == FILES
		{
			*has_files.0.lock().unwrap() = true;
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

delegate_noop!(State: WlDataDeviceManager);
delegate_noop!(State: ignore WlSeat);

/// The files on this computer in a list of addresses.
fn paths(list: &str) -> Vec<PathBuf> {
	list.lines()
		.filter(|line| !line.starts_with('#'))
		.filter_map(|line| url::Url::parse(line.trim()).ok())
		.filter(|address| address.scheme() == "file")
		.filter_map(|mut address| {
			// Some write the name of this computer.
			let _ = address.set_host(Some("localhost"));
			address.to_file_path().ok()
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn dropped_addresses() {
		let list = "# two files\r\nfile:///home/me/a%20picture%20%C3%A9.png\r\nfile://tower/tmp/b.txt\r\nhttps://example.com/c.png\r\n\r\n";
		assert_eq!(
			paths(list),
			[PathBuf::from("/home/me/a picture é.png"), PathBuf::from("/tmp/b.txt")]
		);
		assert!(paths("").is_empty());
	}
}
