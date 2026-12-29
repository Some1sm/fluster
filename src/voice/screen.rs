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
//! Pictures of the screen.

use super::capture::Sink;

#[cfg(not(target_os = "linux"))]
pub fn capture(_sink: &mut Sink) -> Result<(), String> {
	Err("sharing the screen only works on Linux so far".into())
}

/// On Wayland, the desktop asks which screen or window to share. X11 doesn't have that, so it's the first screen.
#[cfg(target_os = "linux")]
pub fn capture(sink: &mut Sink) -> Result<(), String> {
	use std::{sync::mpsc, time::Instant};

	use livekit::webrtc::desktop_capturer::{
		CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions,
	};

	use super::capture::wait_for_next;

	let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty());
	let mut options = DesktopCapturerOptions::new(match is_wayland {
		true => DesktopCaptureSourceType::Generic,
		false => DesktopCaptureSourceType::Screen,
	});
	options.set_include_cursor(true);
	let mut capturer = DesktopCapturer::new(options).ok_or("the screen can't be captured")?;
	let screen = match is_wayland {
		true => None,
		false => Some((capturer.get_source_list().into_iter().next()).ok_or("there is no screen")?),
	};

	let (sender, receiver) = mpsc::channel();
	capturer.start_capture(screen, move |frame| {
		let _ = sender.send(frame.map(|frame| to_i420(&frame)));
	});

	let mut last = Instant::now();
	let mut has_picture = false;
	while !sink.is_stopped() {
		iterate_glib();
		capturer.capture_frame();
		for frame in receiver.try_iter() {
			match frame {
				Ok(Some(buffer)) => {
					has_picture = true;
					sink.put(buffer);
				}
				Ok(None) | Err(CaptureError::Temporary) => {}
				// This is also what comes when someone closes the dialog.
				Err(CaptureError::Permanent) if is_wayland => return Ok(()),
				Err(CaptureError::Permanent) if has_picture => return Err("the screen is gone".into()),
				Err(CaptureError::Permanent) => return Err("the screen can't be captured".into()),
			}
		}
		sink.repeat();
		wait_for_next(&mut last);
	}
	Ok(())
}

/// The answers of the desktop arrive in GLib's main loop, and nothing else here runs that.
#[cfg(target_os = "linux")]
fn iterate_glib() {
	use std::ffi::{c_int, c_void};

	#[link(name = "glib-2.0")]
	unsafe extern "C" {
		fn g_main_context_iteration(context: *mut c_void, may_block: c_int) -> c_int;
	}

	// SAFETY: Null stands for the default context, and any thread may iterate that.
	while unsafe { g_main_context_iteration(std::ptr::null_mut(), 0) } != 0 {}
}

#[cfg(target_os = "linux")]
fn to_i420(
	frame: &livekit::webrtc::desktop_capturer::DesktopFrame,
) -> Option<livekit::webrtc::video_frame::I420Buffer> {
	use livekit::webrtc::{native::yuv_helper::argb_to_i420, video_frame::I420Buffer};

	const MAX_WIDTH: u32 = 1920;
	const MAX_HEIGHT: u32 = 1080;

	// The sides are even numbers, because colors only have half of the resolution.
	let (width, height) = (frame.width() & !1, frame.height() & !1);
	if width < 2 || height < 2 || frame.data().len() < frame.stride() as usize * height as usize {
		return None;
	}

	let mut buffer = I420Buffer::new(width as u32, height as u32);
	let (stride_y, stride_u, stride_v) = buffer.strides();
	let (y, u, v) = buffer.data_mut();
	#[rustfmt::skip]
	argb_to_i420(frame.data(), frame.stride(), y, stride_y, u, stride_u, v, stride_v, width, height);

	let size = super::fit(width as u32, height as u32, MAX_WIDTH, MAX_HEIGHT);
	if size != (width as u32, height as u32) {
		buffer = buffer.scale(size.0 as i32, size.1 as i32);
	}
	Some(buffer)
}
