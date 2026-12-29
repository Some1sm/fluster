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
//! What happens to sound between the devices and the call: noise goes away, the microphone opens and closes, and
//! voices get louder or quieter.
//!
//! Everything here works on blocks of 10 milliseconds and knows nothing about devices, so that a recording goes the
//! same way as a call. The settings come along with each block, which is why all of them can change at any time.

use std::sync::{
	Arc,
	atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
};

use cxx::UniquePtr;
use nnnoiseless::DenoiseState;
use webrtc_sys::apm::ffi;

use super::audio::{BLOCK, Frame, RATE};
use crate::settings::{NoiseFilter, SoundSettings, VoiceMode};

/// Blocks per second.
const BLOCKS: u32 = RATE / BLOCK as u32;
/// How much of the voice waits before it is sent. It takes a moment to notice that someone speaks, and this way the
/// start of the first word isn't missing.
const LOOK_AHEAD: usize = 3 * BLOCK;

/// The quietest thing that the meter can show, in decibels.
const METER_RANGE: f32 = 55.0;

/// Where a sound is on the meter, from 0 to 1. Ears work like that too: twice as loud is a step to the right.
pub fn loudness(peak: f32) -> f32 {
	(1.0 + 20.0 * peak.max(1e-6).log10() / METER_RANGE).clamp(0.0, 1.0)
}

/// Ears don't notice much of a change at the upper end of a straight line.
pub fn gain(percent: u32) -> f32 {
	(percent as f32 / 100.0).powi(2)
}

/// The loudest sample, from 0 to 1.
fn peak(block: &[i16]) -> f32 {
	let loudest = block.iter().map(|sample| sample.unsigned_abs()).max();
	f32::from(loudest.unwrap_or(0)) / 32768.0
}

/// Whether the key for push to talk is held.
///
/// It doesn't go through the interface, which sleeps while its window is hidden.
#[derive(Debug, Default, Clone)]
pub struct TalkKey(Arc<AtomicU8>);

/// Who says so. Both can see the key at the same time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeySource {
	Window = 1,
	Desktop = 2,
}

impl TalkKey {
	pub fn press(&self, source: KeySource, is_held: bool) {
		match is_held {
			true => self.0.fetch_or(source as u8, Ordering::Relaxed),
			false => self.0.fetch_and(!(source as u8), Ordering::Relaxed),
		};
	}

	pub fn is_held(&self) -> bool {
		self.0.load(Ordering::Relaxed) != 0
	}
}

/// What there is to know about the newest block.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Heard {
	/// Where it is on the meter. It goes up at once and comes down slowly, or nobody could follow it.
	pub level: f32,
	/// The others get it.
	pub is_sent: bool,
	/// Someone speaks, as far as we can tell.
	pub is_talking: bool,
}

/// The part that comes with WebRTC. It has to know what the speakers play, to take it out of what the microphone
/// hears.
pub struct WebRtc {
	module: UniquePtr<ffi::AudioProcessingModule>,
	/// What it does right now.
	config: Option<(bool, bool, i32)>,
}

impl WebRtc {
	pub fn new() -> Self {
		Self {
			module: ffi::create_apm(false, false, true, false),
			config: None,
		}
	}

	pub fn process(&mut self, block: &mut [i16], settings: &SoundSettings) {
		let noise = match settings.noise_suppression && settings.noise_filter == NoiseFilter::Standard {
			true => settings.noise_strength as i32 - 1,
			false => -1,
		};
		let config = (settings.echo_cancellation, settings.automatic_gain, noise);
		if self.config != Some(config) {
			self.config = Some(config);
			(self.module.pin_mut()).configure(config.0, config.1, true, config.2);
		}

		assert_eq!(block.len(), BLOCK);
		let (data, length) = (block.as_mut_ptr(), block.len());
		// SAFETY: The block is as long as it says, and WebRTC works in place.
		unsafe {
			(self.module.pin_mut()).process_stream(data, length, data, length, RATE as i32, 1);
		}
	}

	/// The speakers are about to play this.
	pub fn play(&mut self, block: &mut [i16]) {
		assert_eq!(block.len(), BLOCK);
		let (data, length) = (block.as_mut_ptr(), block.len());
		// SAFETY: As above.
		unsafe {
			(self.module.pin_mut()).process_reverse_stream(data, length, data, length, RATE as i32, 1);
		}
	}
}

/// Everything that comes after WebRTC. It decides what the others get.
#[derive(Default)]
pub struct Chain {
	/// Only there while something needs it, because it's more work than all of the rest.
	neural: Option<Neural>,
	gate: Gate,
	typing: Typing,
	/// How many blocks there was no voice, for the network.
	pause: u32,
	waiting: Vec<i16>,
	/// How loud the end of the last block was.
	gain: f32,
	level: f32,
}

impl Chain {
	/// The blocks after a word that aren't a pause yet.
	const PAUSE: u32 = 30;

	/// Turns the block into the one that is sent. With a closed microphone, that one is silent.
	pub fn process(&mut self, block: &mut [i16], settings: &SoundSettings, is_held: bool) -> Heard {
		let filter = settings.noise_suppression && settings.noise_filter == NoiseFilter::Neural;
		let has_mode = |mode| settings.voice_activation && settings.voice_mode == mode;
		let is_needed = filter || settings.ducking > 0 || has_mode(VoiceMode::Automatic) || has_mode(VoiceMode::Hybrid);
		let probability = match is_needed {
			true => {
				let neural = self.neural.get_or_insert_with(Neural::new);
				neural.process(block, filter.then_some(settings.noise_strength))
			}
			false => {
				self.neural = None;
				1.0
			}
		};

		// After the automatic volume, which would work against it.
		let volume = gain(settings.microphone_volume);
		for sample in &mut *block {
			*sample = (f32::from(*sample) * volume) as i16;
		}

		let peak = peak(block);
		let level = loudness(peak);
		self.level = (self.level - 1.0 / BLOCKS as f32).max(level);
		let (is_sent, is_talking) = self.gate.step(probability, level, settings, is_held);

		let mut gain = match is_sent {
			true => 1.0,
			false => 0.0,
		};
		if filter {
			// The network leaves some of a noise that it doesn't know. Between the words, that can go too.
			self.pause = match probability {
				0.4.. => 0,
				_ => self.pause.saturating_add(1),
			};
			if self.pause > Self::PAUSE {
				gain *= match settings.noise_strength {
					0 | 1 => 1.0,
					2 => 0.4,
					3 => 0.15,
					_ => 0.03,
				};
			}
		}
		if settings.typing_attenuation {
			gain *= self.typing.step(peak);
		}

		let is_delayed = settings.voice_activation || settings.typing_attenuation || filter;
		self.waiting.resize(if is_delayed { LOOK_AHEAD } else { 0 }, 0);
		self.waiting.extend(&*block);
		block.copy_from_slice(&self.waiting[..BLOCK]);
		self.waiting.drain(..BLOCK);

		let start = std::mem::replace(&mut self.gain, gain);
		for (sample, gain) in block.iter_mut().zip(ramp(start, gain)) {
			*sample = (f32::from(*sample) * gain) as i16;
		}
		Heard {
			level: self.level,
			is_sent,
			is_talking,
		}
	}
}

/// From one volume to another within a block, because a sudden change is a click.
fn ramp(from: f32, to: f32) -> impl Iterator<Item = f32> {
	(1..=BLOCK).map(move |i| from + (to - from) * i as f32 / BLOCK as f32)
}

/// A network that was trained to tell voices from everything else.
struct Neural {
	state: Box<DenoiseState<'static>>,
	input: [f32; BLOCK],
	output: [f32; BLOCK],
}

impl Neural {
	fn new() -> Self {
		Self {
			state: DenoiseState::new(),
			input: [0.0; BLOCK],
			output: [0.0; BLOCK],
		}
	}

	/// How likely it is that this is a voice. If there is a strength, only the voice stays.
	fn process(&mut self, block: &mut [i16], strength: Option<u32>) -> f32 {
		let before = self.input;
		for (input, sample) in self.input.iter_mut().zip(&*block) {
			*input = f32::from(*sample);
		}
		let probability = self.state.process_frame(&mut self.output, &self.input);
		if let Some(strength) = strength {
			// How much of the noise stays. What comes out is one block behind.
			let rest = match strength {
				0 | 1 => 0.25,
				2 => 0.1,
				3 => 0.03,
				_ => 0.0,
			};
			for ((sample, output), before) in block.iter_mut().zip(self.output).zip(before) {
				*sample = (output + (before - output) * rest) as i16;
			}
		}
		probability
	}
}

/// Decides when the microphone is open.
#[derive(Default)]
struct Gate {
	/// How many blocks it still counts as speaking, or as holding the key.
	voice_left: u32,
	key_left: u32,
}

impl Gate {
	/// Pauses between words are shorter than this.
	const VOICE_HOLD: u32 = 35;

	/// Whether it's sent, and whether someone speaks.
	fn step(&mut self, probability: f32, level: f32, settings: &SoundSettings, is_held: bool) -> (bool, bool) {
		self.key_left = match is_held {
			// People let go of the key while they still say the last word. One is for the block that comes right now.
			true => settings.talk_release / 10 + 1,
			false => self.key_left.saturating_sub(1),
		};

		// It's easier to go on than to start, or it would flicker.
		let was_voice = self.voice_left > 0;
		let is_likely = probability >= if was_voice { 0.35 } else { 0.6 };
		let threshold = settings.threshold as f32 / 100.0 - if was_voice { 6.0 / METER_RANGE } else { 0.0 };
		let is_loud = level >= threshold;
		let is_voice = match settings.voice_mode {
			// Only out of interest, to know when to turn the others down.
			_ if !settings.voice_activation => is_likely,
			VoiceMode::Automatic => is_likely,
			VoiceMode::Volume => is_loud,
			VoiceMode::Hybrid => is_likely && is_loud,
		};
		self.voice_left = match is_voice {
			true => Self::VOICE_HOLD,
			false => self.voice_left.saturating_sub(1),
		};

		let is_pressed = !settings.push_to_talk || self.key_left > 0;
		let is_voice = self.voice_left > 0;
		let is_sent = is_pressed && (is_voice || !settings.voice_activation);
		(is_sent, is_pressed && is_voice)
	}
}

/// Tells whether someone can be heard right now, from the sound that goes out or comes in.
///
/// The voice server also says who speaks, but only a few times per second, and from an average. So words were over
/// before the name lit up, it stayed lit in pauses, and quiet people never did.
pub struct Listener {
	/// How loud it is while nobody speaks, in decibels. A fan shouldn't count as talking all the time.
	floor: f32,
	/// How many blocks it still counts.
	left: u32,
}

impl Default for Listener {
	fn default() -> Self {
		Self {
			floor: Self::LOUDEST_FLOOR,
			left: 0,
		}
	}
}

impl Listener {
	/// Pauses between syllables are shorter than this.
	const HOLD: u32 = 20;
	/// Music never pauses, but it's not a noise in the background either. Anything well above this always counts.
	const LOUDEST_FLOOR: f32 = -42.0;
	const QUIETEST_FLOOR: f32 = -62.0;
	/// How far something has to stand out from the background, to start and to go on.
	const START: f32 = 12.0;
	const GO_ON: f32 = 8.0;
	/// Decibels per block. The background can get louder, but words shouldn't become a part of it.
	const RISE: f32 = 0.02;

	/// Takes the next block, with any number of channels.
	pub fn hear(&mut self, block: &[i16]) -> bool {
		let power = block.iter().map(|s| (f32::from(*s) / 32768.0).powi(2)).sum::<f32>();
		let level = 10.0 * (power / block.len().max(1) as f32).max(1e-10).log10();

		let needed = if self.left > 0 { Self::GO_ON } else { Self::START };
		self.left = match level > self.floor + needed {
			true => Self::HOLD,
			false => self.left.saturating_sub(1),
		};
		self.floor = (self.floor + Self::RISE)
			.min(level)
			.clamp(Self::QUIETEST_FLOOR, Self::LOUDEST_FLOOR);
		self.left > 0
	}
}

/// Notices keys that are hit: a bang that is over at once, while nobody speaks.
///
/// The network is no help here. After a few keys in a row, it takes them for a voice.
#[derive(Default)]
struct Typing {
	/// How loud it usually is.
	background: f32,
	/// The peaks of the last blocks, the oldest one first.
	peaks: [f32; 4],
	/// How many loud blocks there were in a row.
	loud: u32,
	/// How many blocks it still counts as speaking.
	voice_left: u32,
	/// How many blocks it stays quiet.
	left: u32,
}

impl Typing {
	/// From the block before the bang to the one behind it.
	const HOLD: u32 = 5;
	const GAIN: f32 = 0.05;
	/// Some words end with a bang as well.
	const VOICE_HOLD: u32 = 30;

	/// How loud the block should be that is sent now. That's the one from [`LOOK_AHEAD`] ago, so it's possible to wait
	/// and see whether the bang was the start of a word.
	fn step(&mut self, peak: f32) -> f32 {
		let [before, _, bang, _] = self.peaks;
		self.peaks.rotate_left(1);
		self.peaks[3] = peak;

		let is_loud = |peak: f32| peak > 0.004 && peak > 4.0 * self.background;
		self.loud = if is_loud(peak) { self.loud + 1 } else { 0 };
		self.voice_left = match self.loud {
			4.. => Self::VOICE_HOLD,
			_ => self.voice_left.saturating_sub(1),
		};
		let is_key = self.voice_left == 0 && is_loud(bang) && bang > 4.0 * before && bang > 4.0 * peak;
		self.left = match is_key {
			true => Self::HOLD,
			false => self.left.saturating_sub(1),
		};
		// Everything counts a bit, so that it gets used to a new noise that stays.
		self.background += (peak.min(2.0 * self.background + 1e-4) - self.background) * 0.05;
		match self.left {
			0 => 1.0,
			_ => Self::GAIN,
		}
	}
}

/// Brings someone's voice to the usual volume, little by little.
pub struct Leveler {
	/// How loud they usually are, as a mean square.
	power: f32,
	gain: f32,
}

impl Default for Leveler {
	fn default() -> Self {
		Self {
			power: Self::TARGET.powi(2),
			gain: 1.0,
		}
	}
}

impl Leveler {
	/// This is −20 dB, which is what most programs aim for.
	const TARGET: f32 = 0.1;
	/// Below this it's a pause, and noise shouldn't get louder.
	const SILENCE: f32 = 0.004;

	pub fn process(&mut self, frames: &mut [Frame]) {
		if frames.is_empty() {
			return;
		}
		let samples = frames.as_flattened();
		let power = samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32;
		let peak = samples.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));

		let start = self.gain;
		if power > Self::SILENCE.powi(2) {
			self.power += (power - self.power) * 0.02;
			let wanted = (Self::TARGET / self.power.sqrt()).clamp(0.4, 5.0);
			self.gain += (wanted - self.gain) * 0.03;
		}
		// Rather too quiet than broken.
		self.gain = self.gain.min(0.9 / peak.max(0.1));
		let length = frames.len() as f32;
		for (i, sample) in frames.as_flattened_mut().iter_mut().enumerate() {
			let share = (i / 2 + 1) as f32 / length;
			*sample *= start + (self.gain - start) * share;
		}
	}
}

/// Makes the others quieter while we speak.
pub struct Ducker {
	gain: f32,
}

impl Default for Ducker {
	fn default() -> Self {
		Self { gain: 1.0 }
	}
}

impl Ducker {
	pub fn process(&mut self, block: &mut [Frame], percent: u32, is_talking: bool) {
		let target = match is_talking {
			true => 1.0 - percent as f32 / 100.0,
			false => 1.0,
		};
		// Quickly down, slowly up.
		let speed = if target < self.gain { 0.25 } else { 0.04 };
		let start = self.gain;
		self.gain += (target - self.gain) * speed;
		if (target - self.gain).abs() < 0.001 {
			self.gain = target;
		}
		for (frame, gain) in block.iter_mut().zip(ramp(start, self.gain)) {
			*frame = frame.map(|sample| sample * gain);
		}
	}
}

/// A very quiet rustle, because complete silence sounds like the call is over.
#[derive(Default)]
pub struct ComfortNoise {
	seed: u32,
	last: f32,
}

impl ComfortNoise {
	pub fn add_to(&mut self, block: &mut [Frame]) {
		for frame in block {
			// This is xorshift. It only has to sound random.
			let mut x = self.seed.max(1);
			x ^= x << 13;
			x ^= x >> 17;
			x ^= x << 5;
			self.seed = x;
			let white = x as f32 / u32::MAX as f32 * 2.0 - 1.0;
			// Without the high part, it's a soft sound and not a hiss.
			self.last += (white * 0.006 - self.last) * 0.15;
			*frame = frame.map(|sample| sample + self.last);
		}
	}
}

/// What the interface shows about a microphone.
#[derive(Default)]
pub struct Meter {
	level: AtomicU32,
	is_sent: AtomicBool,
	is_talking: AtomicBool,
}

impl Meter {
	pub fn set(&self, heard: Heard) {
		self.level.store(heard.level.to_bits(), Ordering::Relaxed);
		self.is_sent.store(heard.is_sent, Ordering::Relaxed);
		self.is_talking.store(heard.is_talking, Ordering::Relaxed);
	}

	pub fn get(&self) -> Heard {
		Heard {
			level: f32::from_bits(self.level.load(Ordering::Relaxed)),
			is_sent: self.is_sent.load(Ordering::Relaxed),
			is_talking: self.is_talking.load(Ordering::Relaxed),
		}
	}
}

#[cfg(test)]
mod tests {
	use std::f32::consts::TAU;

	use super::*;

	/// With nothing turned on.
	fn plain() -> SoundSettings {
		SoundSettings {
			noise_suppression: false,
			automatic_gain: false,
			echo_cancellation: false,
			..SoundSettings::default()
		}
	}

	/// Something like a person who says "aeaeae", at a peak of about 0.3.
	fn voice(blocks: usize) -> Vec<i16> {
		let mut phase = 0.0;
		(0..blocks * BLOCK)
			.map(|i| {
				let time = i as f32 / RATE as f32;
				// The pitch and the mouth move all the time.
				let pitch = 130.0 + 20.0 * (TAU * 0.7 * time).sin() + 4.0 * (TAU * 5.0 * time).sin();
				phase += pitch / RATE as f32;
				let open = (TAU * 2.0 * time).sin();
				let formants = [
					(600.0 + 150.0 * open, 1.0),
					(1700.0 - 400.0 * open, 0.5),
					(2600.0, 0.25),
				];
				let sum: f32 = (1..30)
					.map(|n| {
						let frequency = pitch * n as f32;
						let shape = |(at, size): (f32, f32)| size / (1.0 + ((frequency - at) / 120.0).powi(2));
						formants.map(shape).iter().sum::<f32>() * (TAU * phase * n as f32).sin()
					})
					.sum();
				let syllable = 0.55 - 0.45 * (TAU * 4.0 * time).cos();
				(sum * syllable * 4000.0) as i16
			})
			.collect()
	}

	/// Like a fan.
	fn noise(blocks: usize, volume: f32) -> Vec<i16> {
		let mut seed = 7_u32;
		let mut next = || {
			seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
			(seed >> 16) as f32 / 32768.0 - 1.0
		};
		(0..blocks * BLOCK)
			.map(|_| (next() * volume * 32768.0) as i16)
			.collect()
	}

	#[test]
	fn listening_to_someone() {
		let mut listener = Listener::default();
		let mut count = |sound: &[i16]| sound.chunks(BLOCK).filter(|block| listener.hear(block)).count();
		let quieter = |sound: Vec<i16>, by: i16| sound.into_iter().map(|s| s / by).collect::<Vec<_>>();

		assert_eq!(count(&vec![0; 100 * BLOCK]), 0);
		// It lights up with the first word, and goes out shortly after the last one.
		assert!(count(&voice(100)) >= 97);
		assert!(count(&vec![0; 100 * BLOCK]) <= Listener::HOLD as usize);
		// Someone far away from the microphone.
		assert!(count(&quieter(voice(200), 12)) >= 180);
		assert!(count(&vec![0; 100 * BLOCK]) <= Listener::HOLD as usize);

		// A fan isn't talking, but someone next to it is.
		count(&noise(1000, 0.01));
		assert_eq!(count(&noise(300, 0.01)), 0);
		assert!(count(&add(&voice(200), &noise(200, 0.01))) >= 190);
		// Music goes on for hours.
		count(&quieter(noise(10_000, 1.0), 10));
		assert_eq!(count(&quieter(noise(100, 1.0), 10)), 100);
	}

	fn add(a: &[i16], b: &[i16]) -> Vec<i16> {
		a.iter().zip(b).map(|(a, b)| a.saturating_add(*b)).collect()
	}

	/// The average volume, in decibels.
	fn volume(samples: &[i16]) -> f32 {
		let power = samples.iter().map(|s| (f64::from(*s) / 32768.0).powi(2)).sum::<f64>();
		(10.0 * (power / samples.len() as f64).max(1e-12).log10()) as f32
	}

	/// Send it through everything. The key is held in the blocks where the function says so.
	fn run(settings: &SoundSettings, input: &[i16], is_held: impl Fn(usize) -> bool) -> (Vec<i16>, Vec<Heard>) {
		let (mut webrtc, mut chain) = (WebRtc::new(), Chain::default());
		let mut output = input.to_vec();
		let heard = (output.as_chunks_mut::<BLOCK>().0.iter_mut().enumerate())
			.map(|(i, block)| {
				webrtc.process(block, settings);
				chain.process(block, settings, is_held(i))
			})
			.collect();
		(output, heard)
	}

	#[test]
	fn meters() {
		assert_eq!([0.0, 0.0001, 1.0, 2.0].map(loudness), [0.0, 0.0, 1.0, 1.0]);
		assert!(loudness(0.1) > 0.5);
		assert_eq!((gain(0), gain(100), gain(200)), (0.0, 1.0, 4.0));
	}

	#[test]
	fn keys() {
		let key = TalkKey::default();
		assert!(!key.is_held());
		key.press(KeySource::Window, true);
		key.press(KeySource::Desktop, true);
		key.press(KeySource::Window, false);
		assert!(key.is_held(), "the desktop still says so");
		key.press(KeySource::Desktop, false);
		assert!(!key.is_held());
	}

	/// Someone who types.
	fn clicks(blocks: usize) -> Vec<i16> {
		let mut sound = noise(blocks, 0.001);
		let bang = noise(2, 0.6);
		let mut start = BLOCK / 3;
		for i in 0.. {
			// No two keys are the same.
			let (wait, volume, length) = (3500 + i * 7919 % 9000, 0.4 + (i % 5) as f32 * 0.1, 40 + i * 31 % 90);
			start += wait;
			if start + 600 > sound.len() {
				break;
			}
			for (k, sample) in bang[i * 13 % 300..][..600].iter().enumerate() {
				let fade = (-(k as f32) / length as f32).exp() * volume;
				sound[start + k] = sound[start + k].saturating_add((f32::from(*sample) * fade) as i16);
			}
		}
		sound
	}

	#[test]
	fn less_noise() {
		let (fan, talk) = (noise(400, 0.03), voice(400));
		// It takes a moment to learn what is noise.
		let end = 200 * BLOCK..;
		for filter in [NoiseFilter::Standard, NoiseFilter::Neural] {
			let mut last = volume(&fan);
			for noise_strength in 1..=4 {
				let settings = SoundSettings {
					noise_suppression: true,
					noise_filter: filter,
					noise_strength,
					..plain()
				};
				let now = volume(&run(&settings, &fan, |_| false).0[end.clone()]);
				assert!(
					now < last - 1.5,
					"{filter:?} {noise_strength}: {now} dB after {last} dB"
				);
				last = now;

				let change = volume(&run(&settings, &talk, |_| false).0[end.clone()]) - volume(&talk[end.clone()]);
				assert!(
					change.abs() < 3.0,
					"{filter:?} {noise_strength}: the voice changed by {change} dB"
				);
			}
		}
	}

	#[test]
	fn more_volume() {
		let soft: Vec<i16> = voice(400).iter().map(|sample| sample / 20).collect();
		let settings = SoundSettings {
			automatic_gain: true,
			..plain()
		};
		let after = &run(&settings, &soft, |_| false).0[200 * BLOCK..];
		assert!(volume(after) > volume(&soft) + 10.0, "{} dB", volume(after));
	}

	#[test]
	fn less_echo() {
		let far = voice(500);
		let settings = SoundSettings {
			echo_cancellation: true,
			..plain()
		};
		let mut webrtc = WebRtc::new();
		let mut left = Vec::new();
		for i in 0..500 {
			let start = i * BLOCK;
			webrtc.play(&mut far[start..start + BLOCK].to_vec());
			// The microphone hears it a bit later, and not as loud.
			let mut block: Vec<i16> = (start..start + BLOCK)
				.map(|i| i.checked_sub(1900).map_or(0, |i| far[i] / 3))
				.collect();
			webrtc.process(&mut block, &settings);
			left.extend(block);
		}
		let left = volume(&left[300 * BLOCK..]);
		assert!(left < volume(&far) - 25.0, "{left} dB of echo");
	}

	/// The blocks in which others hear something.
	fn open_at(heard: &[Heard]) -> Vec<(usize, usize)> {
		let mut parts: Vec<(usize, usize)> = Vec::new();
		for (i, _) in heard.iter().enumerate().filter(|(_, heard)| heard.is_sent) {
			match parts.last_mut() {
				Some((_, end)) if *end == i => *end += 1,
				_ => parts.push((i, i + 1)),
			}
		}
		parts
	}

	#[test]
	fn voice_activation() {
		// A fan the whole time, then someone speaks, and later the fan gets louder than the voice.
		let mut input = add(
			&noise(900, 0.003),
			&[vec![0; 200 * BLOCK], voice(300), vec![0; 400 * BLOCK]].concat(),
		);
		input.splice(700 * BLOCK.., noise(200, 0.5));
		let run = |voice_mode| {
			let settings = SoundSettings {
				voice_activation: true,
				voice_mode,
				threshold: 45,
				..plain()
			};
			let (output, heard) = run(&settings, &input, |_| false);
			assert!(
				output[..190 * BLOCK].iter().all(|sample| *sample == 0),
				"{voice_mode:?}"
			);
			assert!(output[600 * BLOCK..699 * BLOCK].iter().all(|sample| *sample == 0));
			(output, open_at(&heard))
		};

		let hold = Gate::VOICE_HOLD as usize;
		let (output, parts) = run(VoiceMode::Volume);
		assert_eq!(parts.len(), 2, "{parts:?}");
		assert!(
			(200..210).contains(&parts[0].0) && parts[0].1.abs_diff(500 + hold) < 15,
			"{parts:?}"
		);
		assert_eq!(parts[1], (700, 900));
		// Nothing is missing at the start.
		let start = volume(&output[203 * BLOCK..220 * BLOCK]);
		assert!(
			(start - volume(&input[200 * BLOCK..217 * BLOCK])).abs() < 1.0,
			"{start} dB"
		);

		for mode in [VoiceMode::Automatic, VoiceMode::Hybrid] {
			let (_, parts) = run(mode);
			assert!((200..212).contains(&parts[0].0), "{mode:?}: {parts:?}");
			assert!(parts[0].1.abs_diff(500 + hold) < 25, "{mode:?}: {parts:?}");
			// The network needs a moment to see that it's only noise.
			assert!(parts.iter().all(|part| part.1 < 800), "{mode:?}: {parts:?}");
		}
	}

	#[test]
	fn quiet_voices() {
		// The network hears it, but it isn't loud enough.
		let far_away: Vec<i16> = voice(300).iter().map(|sample| sample / 50).collect();
		let run = |voice_mode| {
			let settings = SoundSettings {
				voice_activation: true,
				voice_mode,
				threshold: 60,
				..plain()
			};
			open_at(&run(&settings, &far_away, |_| false).1).len()
		};
		assert_eq!(run(VoiceMode::Automatic), 1);
		assert_eq!(run(VoiceMode::Hybrid), 0);
		assert_eq!(run(VoiceMode::Volume), 0);
	}

	#[test]
	fn push_to_talk() {
		let talk = voice(300);
		let settings = SoundSettings {
			push_to_talk: true,
			..plain()
		};
		let is_held = |block| (100..200).contains(&block);
		let (output, heard) = run(&settings, &talk, is_held);
		let hold = settings.talk_release as usize / 10;
		assert_eq!(open_at(&heard), [(100, 200 + hold)]);
		assert!(output[..100 * BLOCK].iter().all(|sample| *sample == 0));
		assert!(volume(&output[101 * BLOCK..198 * BLOCK]) > -30.0);
		assert!(output[(201 + hold) * BLOCK..].iter().all(|sample| *sample == 0));

		// It can also end at once, or much later.
		for talk_release in [0, 500] {
			let settings = SoundSettings {
				talk_release,
				..settings.clone()
			};
			let (_, heard) = run(&settings, &talk, is_held);
			assert_eq!(open_at(&heard), [(100, 200 + talk_release as usize / 10)]);
		}

		// Together with voice activation, holding the key isn't enough.
		let settings = SoundSettings {
			voice_activation: true,
			..settings
		};
		let half = [vec![0; 150 * BLOCK], voice(150)].concat();
		let (start, end) = open_at(&run(&settings, &half, is_held).1)[0];
		assert!((150..165).contains(&start) && end == 200 + hold, "{start} {end}");
	}

	#[test]
	fn less_typing() {
		let settings = SoundSettings {
			typing_attenuation: true,
			..plain()
		};
		let clicks = clicks(400);
		let after = volume(&run(&settings, &clicks, |_| false).0[50 * BLOCK..]);
		assert!(after < volume(&clicks) - 12.0, "{after} dB");

		// Words stay the way they are, and so does something that goes on.
		for (name, sound) in [("voice", voice(400)), ("fan", noise(400, 0.05))] {
			let change = volume(&run(&settings, &sound, |_| false).0[50 * BLOCK..]) - volume(&sound);
			assert!(change.abs() < 1.0, "{name}: {change} dB");
		}
	}

	#[test]
	fn same_volume() {
		let loud = voice(1000);
		let level = |factor: f32| {
			let mut leveler = Leveler::default();
			let mut frames: Vec<Frame> = loud.iter().map(|s| [f32::from(*s) / 32768.0 * factor; 2]).collect();
			(frames.as_chunks_mut::<BLOCK>().0.iter_mut()).for_each(|block| leveler.process(block));
			assert!(frames.as_flattened().iter().all(|sample| sample.abs() < 1.0));
			let end: Vec<i16> = frames[700 * BLOCK..]
				.iter()
				.map(|frame| (frame[0] * 32767.0) as i16)
				.collect();
			volume(&end)
		};
		let (quiet, loud) = (level(0.3), level(2.0));
		assert!((quiet - loud).abs() < 3.0, "{quiet} dB and {loud} dB");
		assert!((-23.0..-17.0).contains(&quiet), "{quiet} dB");
	}

	#[test]
	fn others_get_quieter() {
		let mut ducker = Ducker::default();
		let mut after = |blocks, percent, is_talking| {
			let mut block = [[1.0; 2]; BLOCK];
			for _ in 0..blocks {
				block = [[1.0; 2]; BLOCK];
				ducker.process(&mut block, percent, is_talking);
			}
			block[BLOCK - 1][0]
		};
		assert_eq!(after(10, 80, false), 1.0);
		assert!((after(30, 80, true) - 0.2).abs() < 0.01);
		let soon = after(10, 80, false);
		assert!((0.3..0.7).contains(&soon), "{soon}");
		assert_eq!(after(300, 80, false), 1.0);
		assert_eq!(after(100, 0, true), 1.0);
	}

	#[test]
	fn comfort() {
		let mut block = vec![[0.0; 2]; 50 * BLOCK];
		ComfortNoise::default().add_to(&mut block);
		let samples: Vec<i16> = block.iter().map(|frame| (frame[0] * 32767.0) as i16).collect();
		let volume = volume(&samples);
		assert!((-66.0..-55.0).contains(&volume), "{volume} dB");
	}

	/// A real voice, as 16 bit samples in the file that `FLUSTER_TEST_VOICE` says.
	#[test]
	#[ignore = "needs a recording"]
	fn real_voice() {
		let bytes = std::fs::read(std::env::var("FLUSTER_TEST_VOICE").unwrap()).unwrap();
		let voice: Vec<i16> = bytes
			.as_chunks()
			.0
			.iter()
			.map(|bytes| i16::from_le_bytes(*bytes))
			.collect();
		let before = volume(&voice);
		for noise_filter in [NoiseFilter::Standard, NoiseFilter::Neural] {
			for voice_mode in [VoiceMode::Automatic, VoiceMode::Volume, VoiceMode::Hybrid] {
				let settings = SoundSettings {
					noise_suppression: true,
					noise_filter,
					noise_strength: 4,
					typing_attenuation: true,
					voice_activation: true,
					voice_mode,
					..plain()
				};
				let (output, heard) = run(&settings, &voice, |_| false);
				let change = volume(&output) - before;
				println!("{noise_filter:?} {voice_mode:?}: {change:.1} dB, {:?}", open_at(&heard));
				assert!(change.abs() < 2.5, "{change} dB");
			}
		}
	}
}
