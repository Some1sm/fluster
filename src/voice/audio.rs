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
//! The microphone and the speakers.
//!
//! Voices are mixed right before they are played. What is played is also what the echo canceller has to remove
//! from the microphone.

use std::{
	collections::{HashMap, VecDeque},
	f32::consts::TAU,
	fmt::Display,
	sync::{
		Arc, Mutex,
		atomic::{AtomicBool, AtomicU64, Ordering},
	},
};

use cpal::{
	BufferSize, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedBufferSize,
	SupportedStreamConfig, SupportedStreamConfigRange,
	traits::{DeviceTrait, HostTrait, StreamTrait},
};
use futures_util::FutureExt;
use livekit::webrtc::{
	audio_frame::AudioFrame,
	audio_source::{AudioSourceOptions, native::NativeAudioSource},
	native::apm::AudioProcessingModule,
};

/// What WebRTC works with.
pub const RATE: u32 = 48_000;
/// Screens can have sound, and that can be stereo.
pub const VOICE_CHANNELS: u16 = 2;
/// WebRTC wants 10 milliseconds at a time.
const BLOCK: usize = RATE as usize / 100;

/// Start to play someone once this much is there, so that small delays can't be heard.
const START_AT: usize = 3 * BLOCK;
/// More than this is a delay that would never go away, so the oldest part is dropped.
const TOO_MUCH: usize = 12 * BLOCK;

/// Left and right.
type Frame = [f32; 2];

pub struct Audio {
	/// What the microphone hears.
	pub microphone: NativeAudioSource,
	/// Devices that don't work. The rest does.
	pub problems: Vec<String>,
	mixer: Arc<Mutex<Mixer>>,
	is_muted: Arc<AtomicBool>,
	is_deaf: Arc<AtomicBool>,
	streams: Vec<Stream>,
}

impl Audio {
	pub fn start(is_muted: bool, is_deaf: bool) -> Self {
		let mut audio = Self {
			// No buffer: the sound goes out the moment that a block is complete.
			microphone: NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0),
			problems: Vec::new(),
			mixer: Arc::default(),
			is_muted: Arc::new(is_muted.into()),
			is_deaf: Arc::new(is_deaf.into()),
			streams: Vec::new(),
		};

		let processor = Arc::new(Mutex::new(AudioProcessingModule::new(true, true, true, true)));
		let streams = [audio.play_voices(Arc::clone(&processor)), audio.record(processor)];
		for stream in streams {
			match stream {
				Ok(stream) => audio.streams.push(stream),
				Err(e) => audio.problems.push(e),
			}
		}
		audio
	}

	pub fn mute(&self, is_muted: bool) {
		self.is_muted.store(is_muted, Ordering::Relaxed);
	}

	pub fn deafen(&self, is_deaf: bool) {
		self.is_deaf.store(is_deaf, Ordering::Relaxed);
	}

	/// Someone else that can be heard, until the result is dropped.
	pub fn add_voice(&self) -> Voice {
		static COUNTER: AtomicU64 = AtomicU64::new(0);
		Voice {
			id: COUNTER.fetch_add(1, Ordering::Relaxed),
			mixer: Arc::clone(&self.mixer),
		}
	}

	fn play_voices(&self, processor: Arc<Mutex<AudioProcessingModule>>) -> Result<Stream, String> {
		let (mixer, is_deaf) = (Arc::clone(&self.mixer), Arc::clone(&self.is_deaf));
		let mut far_end = Vec::with_capacity(BLOCK);
		play(move |block| {
			mixer.lock().unwrap().mix(block);
			if is_deaf.load(Ordering::Relaxed) {
				block.fill([0.0; 2]);
			}

			far_end.clear();
			far_end.extend(block.iter().map(|[left, right]| to_i16((left + right) / 2.0)));
			let _ = (processor.lock().unwrap()).process_reverse_stream(&mut far_end, RATE as i32, 1);
		})
	}

	fn record(&self, processor: Arc<Mutex<AudioProcessingModule>>) -> Result<Stream, String> {
		let (source, is_muted) = (self.microphone.clone(), Arc::clone(&self.is_muted));
		record(move |block| {
			if is_muted.load(Ordering::Relaxed) {
				return;
			}
			let _ = (processor.lock().unwrap()).process_stream(block, RATE as i32, 1);
			let frame = AudioFrame {
				data: (&*block).into(),
				sample_rate: RATE,
				num_channels: 1,
				samples_per_channel: BLOCK as u32,
			};
			// Without a buffer this never waits.
			let _ = source.capture_frame(&frame).now_or_never();
		})
	}
}

/// Someone who can be heard.
pub struct Voice {
	id: u64,
	mixer: Arc<Mutex<Mixer>>,
}

impl Voice {
	/// Samples for left and right take turns.
	pub fn play(&self, samples: &[i16]) {
		let mut mixer = self.mixer.lock().unwrap();
		let queue = mixer.voices.entry(self.id).or_default();
		let frames = samples.chunks_exact(usize::from(VOICE_CHANNELS));
		(queue.frames).extend(frames.map(|frame| [frame[0].to_sample(), frame[1].to_sample()]));
		if queue.frames.len() > TOO_MUCH {
			let excess = queue.frames.len() - START_AT;
			queue.frames.drain(..excess);
		}
	}
}

impl Drop for Voice {
	fn drop(&mut self) {
		self.mixer.lock().unwrap().voices.remove(&self.id);
	}
}

#[derive(Default)]
struct Mixer {
	voices: HashMap<u64, Queue>,
}

#[derive(Default)]
struct Queue {
	frames: VecDeque<Frame>,
	is_playing: bool,
}

impl Mixer {
	fn mix(&mut self, block: &mut [Frame]) {
		block.fill([0.0; 2]);
		for queue in self.voices.values_mut() {
			if !queue.is_playing && queue.frames.len() < START_AT {
				continue;
			}
			let count = queue.frames.len().min(block.len());
			for (sum, [left, right]) in block.iter_mut().zip(queue.frames.drain(..count)) {
				sum[0] += left;
				sum[1] += right;
			}
			// After a gap, it needs some time in advance again.
			queue.is_playing = count == block.len();
		}
	}
}

/// The sound of an incoming call, until it's dropped.
pub struct Ringtone {
	_stream: Stream,
}

impl Ringtone {
	pub fn start() -> Option<Self> {
		let mut position = 0;
		let stream = play(move |block| {
			for frame in block {
				let sample = ring(position as f32 / RATE as f32);
				position = (position + 1) % (3 * RATE);
				*frame = [sample, sample];
			}
		});
		match stream {
			Ok(stream) => Some(Self { _stream: stream }),
			Err(e) => {
				tracing::warn!("Cannot ring: {e}");
				None
			}
		}
	}
}

/// Four short notes that fade out, then silence. The time is in seconds and starts over after three of them.
fn ring(time: f32) -> f32 {
	const NOTES: [f32; 4] = [659.3, 880.0, 659.3, 880.0];
	const LENGTH: f32 = 0.22;

	let Some(note) = NOTES.get((time / LENGTH) as usize) else {
		return 0.0;
	};
	let time = time % LENGTH;
	let volume = 0.12 * (time / 0.005).min(1.0) * (1.0 - time / LENGTH);
	volume * (TAU * note * time).sin()
}

/// Play what the function makes, one block after another.
fn play(mut make: impl FnMut(&mut [Frame]) + Send + 'static) -> Result<Stream, String> {
	let device = cpal::default_host().default_output_device();
	let device = device.ok_or("there are no speakers")?;
	let ranges = device.supported_output_configs().map_err(|e| e.to_string())?.collect();
	let config = choose_config(ranges, 2, || device.default_output_config())?;

	let mut resampler = Resampler::new(RATE, config.sample_rate());
	let mut block = [[0.0; 2]; BLOCK];
	let mut ready = VecDeque::new();
	let next = Arc::new(Mutex::new(move || {
		while ready.is_empty() {
			make(&mut block);
			for frame in block {
				resampler.push(frame, |frame| ready.push_back(frame));
			}
		}
		ready.pop_front().unwrap_or_default()
	}));

	fn callback<T: SizedSample + FromSample<f32>>(
		channels: usize,
		next: Arc<Mutex<impl FnMut() -> Frame>>,
	) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) {
		move |data, _| {
			let mut next = next.lock().unwrap();
			for frame in data.chunks_mut(channels) {
				let [left, right] = next().map(|sample| sample.clamp(-1.0, 1.0));
				match frame {
					[mono] => *mono = T::from_sample((left + right) / 2.0),
					[a, b, rest @ ..] => {
						*a = T::from_sample(left);
						*b = T::from_sample(right);
						rest.fill(T::EQUILIBRIUM);
					}
					[] => {}
				}
			}
		}
	}

	let channels = usize::from(config.channels());
	open(&config, |config, format| {
		let next = Arc::clone(&next);
		match format {
			SampleFormat::F32 => device.build_output_stream(config, callback::<f32>(channels, next), log_error, None),
			SampleFormat::I32 => device.build_output_stream(config, callback::<i32>(channels, next), log_error, None),
			_ => device.build_output_stream(config, callback::<i16>(channels, next), log_error, None),
		}
	})
}

/// Give what the microphone hears to the function, one block after another.
fn record(mut take: impl FnMut(&mut [i16]) + Send + 'static) -> Result<Stream, String> {
	let device = cpal::default_host().default_input_device();
	let device = device.ok_or("there is no microphone")?;
	let ranges = device.supported_input_configs().map_err(|e| e.to_string())?.collect();
	let config = choose_config(ranges, 1, || device.default_input_config())?;

	let mut resampler = Resampler::new(config.sample_rate(), RATE);
	let mut block = Vec::with_capacity(BLOCK);
	let put = Arc::new(Mutex::new(move |sample: f32| {
		resampler.push([sample; 2], |[sample, _]| {
			block.push(to_i16(sample));
			if block.len() == BLOCK {
				take(&mut block);
				block.clear();
			}
		});
	}));

	fn callback<T: SizedSample>(
		channels: usize,
		put: Arc<Mutex<impl FnMut(f32)>>,
	) -> impl FnMut(&[T], &cpal::InputCallbackInfo)
	where
		f32: FromSample<T>,
	{
		move |data, _| {
			let mut put = put.lock().unwrap();
			for frame in data.chunks_exact(channels) {
				let sum: f32 = frame.iter().map(|sample| f32::from_sample(*sample)).sum();
				put(sum / channels as f32);
			}
		}
	}

	let channels = usize::from(config.channels());
	open(&config, |config, format| {
		let put = Arc::clone(&put);
		match format {
			SampleFormat::F32 => device.build_input_stream(config, callback::<f32>(channels, put), log_error, None),
			SampleFormat::I32 => device.build_input_stream(config, callback::<i32>(channels, put), log_error, None),
			_ => device.build_input_stream(config, callback::<i16>(channels, put), log_error, None),
		}
	})
}

fn log_error(error: cpal::StreamError) {
	tracing::warn!("Sound: {error}");
}

/// Start with a small delay, or with the one that the device wants if that doesn't work.
fn open<E: Display>(
	supported: &SupportedStreamConfig,
	mut build: impl FnMut(&StreamConfig, SampleFormat) -> Result<Stream, E>,
) -> Result<Stream, String> {
	let mut config = supported.config();
	if let SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
		config.buffer_size = BufferSize::Fixed((supported.sample_rate() / 100).clamp(min, max.max(min)));
	}

	let stream = build(&config, supported.sample_format()).or_else(|e| {
		tracing::info!("Sound: trying the default buffer, because of this: {e}");
		config.buffer_size = BufferSize::Default;
		build(&config, supported.sample_format())
	});
	let stream = stream.map_err(|e| e.to_string())?;
	stream.play().map_err(|e| e.to_string())?;
	Ok(stream)
}

/// Prefer what needs the least conversion.
fn choose_config<E: Display>(
	ranges: Vec<SupportedStreamConfigRange>,
	channels: u16,
	default: impl FnOnce() -> Result<SupportedStreamConfig, E>,
) -> Result<SupportedStreamConfig, String> {
	let format_cost = |format| match format {
		SampleFormat::F32 => Some(0),
		SampleFormat::I16 => Some(1),
		SampleFormat::I32 => Some(2),
		_ => None,
	};
	let best = (ranges.into_iter())
		.filter_map(|range| {
			let cost = (range.channels().abs_diff(channels), format_cost(range.sample_format())?);
			Some((cost, range.try_with_sample_rate(RATE)?))
		})
		.min_by_key(|(cost, _)| *cost);
	if let Some((_, config)) = best {
		return Ok(config);
	}

	let config = default().map_err(|e| e.to_string())?;
	match format_cost(config.sample_format()) {
		Some(_) => Ok(config),
		None => Err(format!("{} sound is not supported", config.sample_format())),
	}
}

fn to_i16(sample: f32) -> i16 {
	(sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
}

/// Changes the sample rate, by drawing straight lines between the samples. Only odd devices need this.
struct Resampler {
	/// How far the input moves per frame of the output.
	step: f64,
	/// Where the next frame of the output is, counted from the last frame of the input.
	position: f64,
	last: Frame,
}

impl Resampler {
	fn new(from: u32, to: u32) -> Self {
		Self {
			step: f64::from(from) / f64::from(to),
			position: 1.0,
			last: [0.0; 2],
		}
	}

	fn push(&mut self, frame: Frame, mut out: impl FnMut(Frame)) {
		while self.position <= 1.0 {
			let position = self.position as f32;
			out(std::array::from_fn(|i| {
				self.last[i] + (frame[i] - self.last[i]) * position
			}));
			self.position += self.step;
		}
		self.position -= 1.0;
		self.last = frame;
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn mixing() {
		let mixer = Arc::new(Mutex::new(Mixer::default()));
		let voice = |id| Voice {
			id,
			mixer: Arc::clone(&mixer),
		};
		let mixed = || {
			let mut block = [[9.0; 2]; BLOCK];
			mixer.lock().unwrap().mix(&mut block);
			block[BLOCK - 1].map(|sample| (sample * 100.0).round() as i32)
		};
		let samples = |blocks: usize| vec![i16::MAX / 4; 2 * blocks * BLOCK];

		let (a, b) = (voice(1), voice(2));
		a.play(&samples(2));
		assert_eq!(mixed(), [0, 0], "it waits until there is enough");
		a.play(&samples(1));
		b.play(&samples(3));
		assert_eq!(mixed(), [50, 50]);
		drop(b);
		assert_eq!(mixed(), [25, 25]);
		assert_eq!(mixed(), [25, 25]);
		assert_eq!(mixed(), [0, 0]);

		// A delay doesn't stay.
		a.play(&samples(100));
		assert_eq!(mixer.lock().unwrap().voices[&1].frames.len(), START_AT);
	}

	#[test]
	fn sample_rates() {
		let resample = |from, to| {
			let mut resampler = Resampler::new(from, to);
			let mut result = Vec::new();
			for i in 0..from / 100 {
				resampler.push([i as f32; 2], |[sample, _]| result.push(sample));
			}
			result
		};
		let same = resample(48_000, 48_000);
		assert_eq!(same, (0..480).map(|i| i as f32).collect::<Vec<_>>());

		let more = resample(24_000, 48_000);
		assert!(more.len().abs_diff(480) <= 1, "{}", more.len());
		assert_eq!(more[..4], [0.0, 0.5, 1.0, 1.5]);

		let less = resample(96_000, 48_000);
		assert!(less.len().abs_diff(480) <= 1, "{}", less.len());
		assert_eq!(less[..3], [0.0, 2.0, 4.0]);
	}

	#[test]
	fn ringing() {
		let loudest = |from: f32, to: f32| {
			let samples = (0..1000).map(|i| ring(from + (to - from) * i as f32 / 1000.0).abs());
			samples.fold(0.0, f32::max)
		};
		assert!(loudest(0.0, 0.2) > 0.05);
		assert!(loudest(0.0, 0.88) < 0.2);
		assert_eq!(loudest(0.9, 3.0), 0.0);
	}
}
