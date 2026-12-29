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

/// Where pictures come from.
pub enum Source {
	/// The one with this name, or the first one that works.
	Camera(Option<String>),
	Screen,
}

pub struct Capture {
	pub id: u64,
	is_stopped: Arc<AtomicBool>,
}

impl Capture {
	/// Start to send pictures.
	pub fn start(
		from: Source,
		events: UnboundedSender<CaptureEvent>,
		preview: impl Fn(BoxVideoFrame) + Send + 'static,
	) -> Self {
		// Sources for pictures start a task of their own.
		let runtime = Handle::current();
		let on_event = move |event| {
			let _ = events.send(event);
		};
		Self::start_with(from, Some(runtime), on_event, preview)
	}

	/// Only look at the pictures. The function learns when it's over.
	pub fn preview(
		from: Source,
		on_stop: impl Fn(Option<String>) + Send + Sync + 'static,
		preview: impl Fn(BoxVideoFrame) + Send + 'static,
	) -> Self {
		let on_event = move |event| {
			if let CaptureEvent::Stopped { error, .. } = event {
				on_stop(error);
			}
		};
		Self::start_with(from, None, on_event, preview)
	}

	fn start_with(
		from: Source,
		runtime: Option<Handle>,
		on_event: impl Fn(CaptureEvent) + Send + Sync + 'static,
		preview: impl Fn(BoxVideoFrame) + Send + 'static,
	) -> Self {
		let is_screen = matches!(from, Source::Screen);
		static COUNTER: AtomicU64 = AtomicU64::new(0);
		let id = COUNTER.fetch_add(1, Ordering::Relaxed);
		let is_stopped = Arc::new(AtomicBool::new(false));

		let on_event: Arc<OnEvent> = Arc::new(on_event);
		let mut sink = Sink {
			id,
			is_screen,
			is_sending: runtime.is_some(),
			is_stopped: Arc::clone(&is_stopped),
			on_event: Arc::clone(&on_event),
			preview: Box::new(preview),
			source: None,
			start: Instant::now(),
			last: None,
		};
		let run = move || {
			let _guard = runtime.as_ref().map(Handle::enter);
			let result = match from {
				Source::Screen => screen::capture(&mut sink),
				Source::Camera(name) => camera::capture(&mut sink, name.as_deref()),
			};
			on_event(CaptureEvent::Stopped {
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

type OnEvent = dyn Fn(CaptureEvent) + Send + Sync;

/// Where the pictures go.
pub struct Sink {
	id: u64,
	is_screen: bool,
	/// Without this, it's only a preview.
	is_sending: bool,
	is_stopped: Arc<AtomicBool>,
	on_event: Arc<OnEvent>,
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
		if !self.is_sending {
			return (self.preview)(VideoFrame {
				rotation: VideoRotation::VideoRotation0,
				timestamp_us: 0,
				buffer: Box::new(buffer),
			});
		}

		let source = self.source.get_or_insert_with(|| {
			let resolution = VideoResolution {
				width: buffer.width(),
				height: buffer.height(),
			};
			let source = NativeVideoSource::new(resolution, self.is_screen);
			(self.on_event)(CaptureEvent::Started {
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
