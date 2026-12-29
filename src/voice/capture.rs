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
		Arc, Mutex,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
	time::{Duration, Instant},
};

use livekit::webrtc::{
	video_frame::{BoxVideoFrame, I420Buffer, VideoBuffer, VideoFrame, VideoRotation},
	video_source::{VideoResolution, native::NativeVideoSource},
};
use tokio::{runtime::Handle, sync::mpsc::UnboundedSender};

use super::{camera, fit, screen};
use crate::settings::ScreenSettings;

pub const FRAMES_PER_SECOND: u32 = 30;
/// Send the last picture again after this time, for everyone who joined since then. Screens can stay the same for
/// minutes.
const REPEAT_AFTER: Duration = Duration::from_millis(500);
/// Wait until the person is done with changing the settings, because each change starts a new video.
const CHANGE_AFTER: Duration = Duration::from_millis(600);

pub enum CaptureEvent {
	/// The first picture is there, so now we know how big they are. This comes again if the settings change.
	Started {
		id: u64,
		/// Not for cameras.
		screen: Option<ScreenSettings>,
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
	Screen(ScreenSettings),
}

pub struct Capture {
	pub id: u64,
	is_stopped: Arc<AtomicBool>,
	new_settings: NewSettings,
}

/// What the thread didn't notice yet, and since when.
type NewSettings = Arc<Mutex<Option<(Instant, ScreenSettings)>>>;

impl Capture {
	/// Go on with other settings, but with the same screen.
	pub fn change(&self, settings: ScreenSettings) {
		*self.new_settings.lock().unwrap() = Some((Instant::now(), settings));
	}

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
		let screen = match &from {
			Source::Screen(settings) => Some(settings.clone()),
			Source::Camera(_) => None,
		};
		let is_screen = screen.is_some();
		static COUNTER: AtomicU64 = AtomicU64::new(0);
		let id = COUNTER.fetch_add(1, Ordering::Relaxed);
		let is_stopped = Arc::new(AtomicBool::new(false));
		let new_settings = NewSettings::default();

		let on_event: Arc<OnEvent> = Arc::new(on_event);
		let mut sink = Sink {
			id,
			screen,
			is_sending: runtime.is_some(),
			is_stopped: Arc::clone(&is_stopped),
			new_settings: Arc::clone(&new_settings),
			on_event: Arc::clone(&on_event),
			preview: Box::new(preview),
			source: None,
			start: Instant::now(),
			last: None,
		};
		let run = move || {
			let _guard = runtime.as_ref().map(Handle::enter);
			let result = match from {
				Source::Screen(_) => screen::capture(&mut sink),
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

		Self {
			id,
			is_stopped,
			new_settings,
		}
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
	/// Not for cameras.
	screen: Option<ScreenSettings>,
	/// Without this, it's only a preview.
	is_sending: bool,
	is_stopped: Arc<AtomicBool>,
	new_settings: NewSettings,
	on_event: Arc<OnEvent>,
	preview: Box<dyn Fn(BoxVideoFrame) + Send>,
	source: Option<NativeVideoSource>,
	start: Instant,
	/// The last picture of the screen, in its real size.
	last: Option<(Instant, I420Buffer)>,
}

impl Sink {
	pub fn is_stopped(&self) -> bool {
		self.is_stopped.load(Ordering::Relaxed)
	}

	pub fn put(&mut self, buffer: I420Buffer) {
		if self.screen.is_some() {
			self.last = Some((Instant::now(), buffer));
			return self.send_screen();
		}

		if self.is_sending {
			self.send(&buffer);
		}
		(self.preview)(VideoFrame {
			rotation: VideoRotation::VideoRotation0,
			timestamp_us: self.start.elapsed().as_micros() as i64,
			buffer: Box::new(buffer),
		});
	}

	/// How many pictures of the screen there should be in a second.
	pub fn frames_per_second(&self) -> u32 {
		(self.screen.as_ref()).map_or(FRAMES_PER_SECOND, |settings| settings.frames_per_second)
	}

	/// Between two pictures of the screen: use new settings, and send the last picture again if it's time for that.
	pub fn between(&mut self) {
		let mut new = self.new_settings.lock().unwrap();
		let is_settled = new.as_ref().is_some_and(|(time, _)| time.elapsed() >= CHANGE_AFTER);
		let settings = if is_settled { new.take() } else { None };
		drop(new);

		let is_changed = settings.is_some_and(|(_, settings)| {
			let is_changed = self.screen.as_ref() != Some(&settings);
			self.screen = Some(settings);
			is_changed
		});
		if is_changed {
			// The next picture starts a new video.
			self.source = None;
		}
		let is_old = (self.last.as_ref()).is_some_and(|(time, _)| time.elapsed() >= REPEAT_AFTER);
		if is_changed || is_old {
			self.send_screen();
		}
	}

	fn send_screen(&mut self) {
		let (Some(settings), Some((time, mut picture))) = (&self.screen, self.last.take()) else {
			return;
		};
		let size = (picture.width(), picture.height());
		let (width, height) = match settings.max_height {
			Some(max_height) => fit(size.0, size.1, max_height * 16 / 9, max_height),
			None => size,
		};
		match (width, height) == size {
			true => self.send(&picture),
			false => {
				let smaller = picture.scale(width as i32, height as i32);
				self.send(&smaller);
			}
		}
		let time = if time.elapsed() >= REPEAT_AFTER {
			Instant::now()
		} else {
			time
		};
		self.last = Some((time, picture));
	}

	fn send(&mut self, buffer: &I420Buffer) {
		let source = self.source.get_or_insert_with(|| {
			let resolution = VideoResolution {
				width: buffer.width(),
				height: buffer.height(),
			};
			let is_sharp = (self.screen.as_ref()).is_some_and(|settings| !settings.prefer_motion);
			let source = NativeVideoSource::new(resolution, is_sharp);
			(self.on_event)(CaptureEvent::Started {
				id: self.id,
				screen: self.screen.clone(),
				source: source.clone(),
			});
			source
		});
		source.capture_frame(&VideoFrame {
			rotation: VideoRotation::VideoRotation0,
			timestamp_us: self.start.elapsed().as_micros() as i64,
			buffer,
		});
	}
}

/// Wait until it's time for the next picture.
pub fn wait_for_next(last: &mut Instant, frames_per_second: u32) {
	let next = *last + Duration::from_secs(1) / frames_per_second;
	std::thread::sleep(next.saturating_duration_since(Instant::now()));
	*last = Instant::now().min(next + Duration::from_secs(1));
}
