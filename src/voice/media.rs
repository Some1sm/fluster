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

//! Plays sounds and videos from the internet while they are being downloaded.
//!
//! FFmpeg does the hard part. It runs as a program of its own, once for the picture and once for the sound, and writes
//! both into pipes. How much of the sound was heard decides which picture is the right one.

use std::{
	collections::VecDeque,
	io::Read,
	process::{Child, Command, Stdio},
	sync::{
		Arc, Condvar, Mutex,
		atomic::{AtomicBool, AtomicU32, Ordering},
	},
	thread,
	time::{Duration, Instant},
};

use cpal::Stream;
use rust_i18n::t;

use super::{
	Frames, StreamId,
	audio::{RATE, play},
};
use crate::{
	net::{
		Events, Image,
		viewer::{Media, input_arguments},
	},
	settings::SoundSettings,
};

/// The most that is ready to be heard.
const SOUND_AHEAD: usize = RATE as usize;
/// Pictures that are later than this aren't shown at all.
const TOO_LATE: Duration = Duration::from_millis(150);
/// How often to say how far it is when there are no pictures.
const TICK: Duration = Duration::from_millis(250);

/// What the threads have in common.
struct Shared {
	state: Mutex<State>,
	changed: Condvar,
	/// In percent.
	volume: AtomicU32,
	is_over: AtomicBool,
}

struct State {
	sound: VecDeque<[f32; 2]>,
	/// Nothing comes anymore.
	is_sound_done: bool,
	is_picture_done: bool,
	is_paused: bool,
	/// How much of it was heard, or would have been. In samples.
	heard: u64,
	/// Without any sound, this is what counts. It says how much there was before the last pause, and when that ended.
	watched: (Duration, Option<Instant>),
	has_sound: bool,
	has_problem: bool,
}

impl State {
	/// How far it is since it was started.
	fn position(&self) -> Duration {
		if self.has_sound {
			return Duration::from_micros(self.heard * 1_000_000 / u64::from(RATE));
		}
		self.watched.0 + self.watched.1.map_or(Duration::ZERO, |since| since.elapsed())
	}

	fn is_done(&self) -> bool {
		self.is_picture_done && self.is_sound_done && self.sound.is_empty()
	}
}

/// One time that FFmpeg was started. Going to another place needs a new one.
struct Run {
	from: Duration,
	shared: Arc<Shared>,
	children: Vec<Child>,
	_stream: Option<Stream>,
}

impl Drop for Run {
	fn drop(&mut self) {
		self.shared.is_over.store(true, Ordering::Relaxed);
		self.shared.changed.notify_all();
		for child in &mut self.children {
			let _ = child.kill();
			let _ = child.wait();
		}
	}
}

pub struct MediaPlayer {
	pub media: Media,
	pub frames: Frames,
	settings: SoundSettings,
	events: Events,
	volume: u32,
	run: Option<Run>,
	problem: Option<String>,
}

impl MediaPlayer {
	/// Bigger pictures would only be more work.
	const MAX_SIZE: (u32, u32) = (1280, 720);

	pub fn start(media: Media, settings: SoundSettings, volume: u32, events: Events) -> Self {
		let mut player = Self {
			media,
			frames: Frames::default(),
			settings,
			events,
			volume,
			run: None,
			problem: None,
		};
		player.go_to(Duration::ZERO, false);
		player
	}

	/// What the picture is called in [`Frames`].
	pub fn stream() -> StreamId {
		StreamId {
			connection: "media".into(),
			is_screen: false,
		}
	}

	pub fn position(&self) -> Duration {
		let position = self.run.as_ref().map(|run| {
			let state = run.shared.state.lock().unwrap();
			match state.is_done() {
				true => Duration::MAX,
				false => run.from + state.position(),
			}
		});
		let position = position.unwrap_or_default();
		match self.media.length.is_zero() {
			true if position == Duration::MAX => Duration::ZERO,
			true => position,
			false => position.min(self.media.length),
		}
	}

	pub fn is_playing(&self) -> bool {
		self.run.as_ref().is_some_and(|run| {
			let state = run.shared.state.lock().unwrap();
			!state.is_paused && !state.is_done()
		})
	}

	pub fn problem(&self) -> Option<String> {
		let has_problem = (self.run.as_ref()).is_some_and(|run| run.shared.state.lock().unwrap().has_problem);
		(self.problem.clone()).or_else(|| has_problem.then(|| t!("viewer.cannot_play").into_owned()))
	}

	pub fn set_volume(&mut self, percent: u32) {
		self.volume = percent;
		if let Some(run) = &self.run {
			run.shared.volume.store(percent, Ordering::Relaxed);
		}
	}

	/// Pause, go on, or start again after the end.
	pub fn toggle(&mut self) {
		let Some(run) = &self.run else {
			return self.go_to(Duration::ZERO, false);
		};
		let mut state = run.shared.state.lock().unwrap();
		if state.is_done() {
			drop(state);
			return self.go_to(Duration::ZERO, false);
		}
		state.is_paused = !state.is_paused;
		let watched = state.watched;
		state.watched = match state.is_paused {
			true => (
				watched.0 + watched.1.map_or(Duration::ZERO, |since| since.elapsed()),
				None,
			),
			false => (watched.0, Some(Instant::now())),
		};
		drop(state);
		run.shared.changed.notify_all();
	}

	pub fn seek(&mut self, to: Duration) {
		let is_paused = (self.run.as_ref()).is_some_and(|run| run.shared.state.lock().unwrap().is_paused);
		self.go_to(to, is_paused);
	}

	fn go_to(&mut self, from: Duration, is_paused: bool) {
		self.run = None;
		self.problem = None;
		let shared = Arc::new(Shared {
			state: Mutex::new(State {
				sound: VecDeque::new(),
				is_sound_done: !self.media.has_sound,
				is_picture_done: self.media.picture.is_none(),
				is_paused,
				heard: 0,
				watched: (Duration::ZERO, None),
				has_sound: self.media.has_sound,
				has_problem: false,
			}),
			changed: Condvar::new(),
			volume: AtomicU32::new(self.volume),
			is_over: AtomicBool::new(false),
		});
		let mut run = Run {
			from,
			shared: Arc::clone(&shared),
			children: Vec::new(),
			_stream: None,
		};
		let result = self.fill(&mut run);
		if let Err(e) = result {
			self.problem = Some(e);
			return;
		}
		self.run = Some(run);
	}

	fn fill(&self, run: &mut Run) -> Result<(), String> {
		let shared = &run.shared;
		if self.media.has_sound {
			let rate = RATE.to_string();
			let arguments = ["-vn", "-f", "f32le", "-ac", "2", "-ar", &rate, "pipe:1"];
			let (child, pipe) = start_ffmpeg(&self.media.url, run.from, &arguments)?;
			run.children.push(child);
			let thread_shared = Arc::clone(shared);
			spawn("media sound", move || read_sound(pipe, &thread_shared))?;

			let thread_shared = Arc::clone(shared);
			let volume = super::processing::gain(self.settings.speaker_volume);
			run._stream = Some(play(self.settings.speakers.as_deref(), move |block| {
				let volume = volume * thread_shared.volume.load(Ordering::Relaxed) as f32 / 100.0;
				fill_block(block, &mut thread_shared.state.lock().unwrap(), volume);
				thread_shared.changed.notify_all();
			})?);
		}
		if let Some((width, height)) = self.media.picture {
			let size = super::fit(width, height, Self::MAX_SIZE.0, Self::MAX_SIZE.1);
			let rate = self.media.frames_per_second;
			let filter = format!("scale={}:{},fps={rate}", size.0, size.1);
			let arguments = ["-an", "-vf", &filter, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"];
			let (child, pipe) = start_ffmpeg(&self.media.url, run.from, &arguments)?;
			run.children.push(child);
			let (shared, frames, events) = (Arc::clone(shared), self.frames.clone(), self.events.clone());
			spawn("media picture", move || {
				show_pictures(pipe, size, rate, &shared, &frames, &events);
			})?;
		}
		let (shared, events) = (Arc::clone(shared), self.events.clone());
		spawn("media clock", move || {
			while !shared.is_over.load(Ordering::Relaxed) {
				thread::sleep(TICK);
				let state = shared.state.lock().unwrap();
				let (is_paused, is_done) = (state.is_paused, state.is_done() || state.has_problem);
				drop(state);
				if !is_paused {
					events.wake();
				}
				if is_done {
					return;
				}
			}
		})
	}
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
	let thread = thread::Builder::new().name(name.into()).spawn(work);
	thread.map(drop).map_err(|e| e.to_string())
}

fn start_ffmpeg(url: &str, from: Duration, output: &[&str]) -> Result<(Child, impl Read + Send + use<>), String> {
	let mut child = Command::new("ffmpeg")
		.args(["-nostdin", "-v", "error", "-ss", &format!("{:.3}", from.as_secs_f64())])
		.args(input_arguments(url))
		.args(output)
		.stdin(Stdio::null())
		.stdout(Stdio::piped())
		.stderr(Stdio::null())
		.spawn()
		.map_err(|e| match e.kind() {
			std::io::ErrorKind::NotFound => t!("viewer.missing_program", name => "ffmpeg").into_owned(),
			_ => e.to_string(),
		})?;
	let pipe = child.stdout.take().ok_or("no pipe")?;
	Ok((child, pipe))
}

fn read_sound(mut pipe: impl Read, shared: &Shared) {
	let mut block = vec![0; 4096 * 8];
	let mut is_new = true;
	loop {
		let mut filled = 0;
		while filled < block.len() {
			match pipe.read(&mut block[filled..]) {
				Ok(0) | Err(_) => break,
				Ok(count) => filled += count,
			}
		}
		let frames = block[..filled].chunks_exact(8).map(|frame| {
			let sample = |at: usize| f32::from_le_bytes([frame[at], frame[at + 1], frame[at + 2], frame[at + 3]]);
			[sample(0), sample(4)]
		});
		let mut state = shared.state.lock().unwrap();
		state.sound.extend(frames);
		if filled < block.len() {
			state.is_sound_done = true;
			state.has_problem |= is_new && filled == 0;
			return;
		}
		is_new = false;
		while state.sound.len() > SOUND_AHEAD {
			if shared.is_over.load(Ordering::Relaxed) {
				return;
			}
			state = shared.changed.wait_timeout(state, TICK).unwrap().0;
		}
	}
}

/// What the speakers play next.
fn fill_block(block: &mut [[f32; 2]], state: &mut State, volume: f32) {
	block.fill([0.0; 2]);
	if state.is_paused {
		return;
	}
	let count = block.len().min(state.sound.len());
	for (place, frame) in block.iter_mut().zip(state.sound.drain(..count)) {
		*place = frame.map(|sample| sample * volume);
	}
	// While it waits for more, the pictures have to wait too. After the end, they go on alone.
	state.heard += match state.is_sound_done && !state.is_picture_done {
		true => block.len(),
		false => count,
	} as u64;
}

fn show_pictures(
	mut pipe: impl Read,
	(width, height): (u32, u32),
	rate: f64,
	shared: &Shared,
	frames: &Frames,
	events: &Events,
) {
	let id = MediaPlayer::stream();
	for number in 0_u32.. {
		let mut rgba = vec![0; (width * height * 4) as usize];
		let is_there = pipe.read_exact(&mut rgba).is_ok();
		let mut state = shared.state.lock().unwrap();
		if !is_there {
			state.is_picture_done = true;
			state.has_problem |= number == 0;
			drop(state);
			return events.wake();
		}
		if number == 0 && !state.is_paused {
			// Only now there's something to look at.
			state.watched.1 = Some(Instant::now());
		}
		let time = Duration::from_secs_f64(f64::from(number) / rate);
		// The first one is also there while it's paused.
		while number > 0 && (state.is_paused || state.position() < time) {
			if shared.is_over.load(Ordering::Relaxed) {
				return;
			}
			let wait = match state.is_paused {
				true => TICK,
				false => (time - state.position()).clamp(Duration::from_millis(1), TICK),
			};
			state = shared.changed.wait_timeout(state, wait).unwrap().0;
		}
		let is_late = state.position() > time + TOO_LATE;
		drop(state);
		if shared.is_over.load(Ordering::Relaxed) {
			return;
		}
		if !is_late || number == 0 {
			let image = Image { width, height, rgba };
			if frames.put_image(&id, image) {
				events.wake();
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn sound_is_the_clock() {
		let mut state = State {
			sound: vec![[0.5, -0.5]; 1000].into(),
			is_sound_done: false,
			is_picture_done: false,
			is_paused: true,
			heard: 0,
			watched: (Duration::ZERO, None),
			has_sound: true,
			has_problem: false,
		};
		let mut block = [[1.0; 2]; 600];
		fill_block(&mut block, &mut state, 0.5);
		assert!(block.iter().all(|frame| *frame == [0.0; 2]) && state.heard == 0);

		state.is_paused = false;
		fill_block(&mut block, &mut state, 0.5);
		assert_eq!((block[0], state.heard), ([0.25, -0.25], 600));
		// Nothing moves while it waits for more.
		fill_block(&mut block, &mut state, 0.5);
		fill_block(&mut block, &mut state, 0.5);
		assert_eq!((block[0], state.heard), ([0.0; 2], 1000));
		// The rest of the video has no sound.
		state.is_sound_done = true;
		fill_block(&mut block, &mut state, 0.5);
		assert_eq!(state.heard, 1600);
		assert!(!state.is_done());
	}
}
