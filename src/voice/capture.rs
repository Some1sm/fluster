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
//! What cameras and screens have in common: a thread that makes pictures until it's told to stop.

use std::{
	sync::{
		Arc,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
	time::{Duration, Instant},
};

use livekit::webrtc::{
	video_frame::{BoxVideoFrame, I420Buffer, VideoBuffer, VideoFrame, VideoRotation},
	video_source::{VideoResolution, native::NativeVideoSource},
};
use tokio::{runtime::Handle, sync::mpsc::UnboundedSender};

use super::{camera, screen};

pub const FRAMES_PER_SECOND: u32 = 30;
/// Send the last picture again after this time, for everyone who joined since then. Screens can stay the same for
/// minutes.
const REPEAT_AFTER: Duration = Duration::from_millis(500);

pub enum CaptureEvent {
	/// The first picture is there, so now we know how big they are.
	Started {
		id: u64,
		is_screen: bool,
		source: NativeVideoSource,
	},
	/// There's no error if the person just didn't want to go on.
	Stopped {
		id: u64,
		is_screen: bool,
		error: Option<String>,
	},
}

pub struct Capture {
	pub id: u64,
	is_stopped: Arc<AtomicBool>,
}

impl Capture {
	pub fn start(
		is_screen: bool,
		events: UnboundedSender<CaptureEvent>,
		preview: impl Fn(BoxVideoFrame) + Send + 'static,
	) -> Self {
		static COUNTER: AtomicU64 = AtomicU64::new(0);
		let id = COUNTER.fetch_add(1, Ordering::Relaxed);
		let is_stopped = Arc::new(AtomicBool::new(false));

		let mut sink = Sink {
			id,
			is_screen,
			is_stopped: Arc::clone(&is_stopped),
			events: events.clone(),
			preview: Box::new(preview),
			source: None,
			start: Instant::now(),
			last: None,
		};
		let runtime = Handle::current();
		let run = move || {
			// Sources for pictures start a task of their own.
			let _guard = runtime.enter();
			let result = match is_screen {
				true => screen::capture(&mut sink),
				false => camera::capture(&mut sink),
			};
			let _ = events.send(CaptureEvent::Stopped {
				id,
				is_screen,
				error: result.err(),
			});
		};
		let name = if is_screen { "screen" } else { "camera" };
		(std::thread::Builder::new().name(name.into()).spawn(run)).expect("cannot start a thread for pictures");

		Self { id, is_stopped }
	}
}

impl Drop for Capture {
	fn drop(&mut self) {
		self.is_stopped.store(true, Ordering::Relaxed);
	}
}

/// Where the pictures go.
pub struct Sink {
	id: u64,
	is_screen: bool,
	is_stopped: Arc<AtomicBool>,
	events: UnboundedSender<CaptureEvent>,
	preview: Box<dyn Fn(BoxVideoFrame) + Send>,
	source: Option<NativeVideoSource>,
	start: Instant,
	last: Option<(Instant, VideoFrame<I420Buffer>)>,
}

impl Sink {
	pub fn is_stopped(&self) -> bool {
		self.is_stopped.load(Ordering::Relaxed)
	}

	pub fn put(&mut self, buffer: I420Buffer) {
		let source = self.source.get_or_insert_with(|| {
			let resolution = VideoResolution {
				width: buffer.width(),
				height: buffer.height(),
			};
			let source = NativeVideoSource::new(resolution, self.is_screen);
			let _ = self.events.send(CaptureEvent::Started {
				id: self.id,
				is_screen: self.is_screen,
				source: source.clone(),
			});
			source
		});

		let frame = VideoFrame {
			rotation: VideoRotation::VideoRotation0,
			timestamp_us: self.start.elapsed().as_micros() as i64,
			buffer,
		};
		source.capture_frame(&frame);
		if self.is_screen {
			// A picture of the window that shows the picture of the window isn't useful.
			self.last = Some((Instant::now(), frame));
		} else {
			(self.preview)(VideoFrame {
				rotation: frame.rotation,
				timestamp_us: frame.timestamp_us,
				buffer: Box::new(frame.buffer),
			});
		}
	}

	pub fn repeat(&mut self) {
		if let (Some(source), Some((time, frame))) = (&self.source, &mut self.last) {
			if time.elapsed() >= REPEAT_AFTER {
				*time = Instant::now();
				frame.timestamp_us = self.start.elapsed().as_micros() as i64;
				source.capture_frame(frame);
			}
		}
	}
}

/// Wait until it's time for the next picture.
pub fn wait_for_next(last: &mut Instant) {
	let next = *last + Duration::from_secs(1) / FRAMES_PER_SECOND;
	std::thread::sleep(next.saturating_duration_since(Instant::now()));
	*last = Instant::now().min(next + Duration::from_secs(1));
}
