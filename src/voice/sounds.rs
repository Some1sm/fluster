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
//! What can be heard outside of voices: new messages, pokes, calls and so on.
//!
//! Each of them has a short tune of its own, and people can use their own files instead.

use std::{
	collections::HashMap,
	f32::consts::TAU,
	fs::{self, File},
	path::{Path, PathBuf},
	sync::{Arc, LazyLock, Mutex},
	time::{Duration, Instant},
};

use cpal::Stream;
use symphonia::core::{
	codecs::audio::AudioDecoderOptions,
	errors::Error,
	formats::{FormatOptions, TrackType, probe::Hint},
	io::MediaSourceStream,
	meta::MetadataOptions,
};

use super::{
	audio::{Frame, RATE, Resampler, play},
	processing::gain,
};
use crate::settings::{SoundEvent, SoundFile, SoundSettings, Sounds};

/// What there is to play, from start to end.
pub type Samples = Arc<[Frame]>;

/// Nobody wants to hear a whole song for a message. The rest of the file is ignored.
const MAX_LENGTH: Duration = Duration::from_secs(30);
/// What programs for sound can read here. The dialog only shows these.
pub const FILE_TYPES: [&str; 8] = ["*.wav", "*.ogg", "*.oga", "*.mp3", "*.flac", "*.m4a", "*.aac", "*.mp4"];

/// What to play when this happens. Nothing, if it's turned off.
pub fn samples(event: SoundEvent, sounds: &Sounds) -> Option<Samples> {
	let sound = sounds.get(event);
	let volume = gain(sounds.volume) * gain(sound.volume);
	if !sound.is_on || volume == 0.0 {
		return None;
	}
	let samples = sound.file.and_then(|file| from_file(&file.path));
	let samples = samples.unwrap_or_else(|| built_in(event));
	if volume == 1.0 {
		return Some(samples);
	}
	Some(
		samples
			.iter()
			.map(|frame| frame.map(|sample| sample * volume))
			.collect(),
	)
}

/// The sound that comes with Fluster, at its usual volume.
pub fn built_in(event: SoundEvent) -> Samples {
	let (notes, length, volume): (&[f32], f32, f32) = match event {
		SoundEvent::Message => (&[784.0, 1046.5], 0.09, 1.0),
		SoundEvent::Mention => (&[784.0, 1046.5, 1318.5], 0.1, 1.2),
		// Twice up, quick and high, so that nobody takes it for something else.
		SoundEvent::Poke => (&[1046.5, 1318.5, 1568.0, 0.0, 1046.5, 1318.5, 1568.0], 0.1, 1.6),
		SoundEvent::Call => (&[659.3, 880.0, 659.3, 880.0], 0.22, 1.0),
		// Up is someone who comes, and down is someone who leaves.
		SoundEvent::Joined => (&[587.3, 880.0], 0.16, 1.0),
		SoundEvent::Left => (&[587.3, 392.0], 0.16, 1.0),
		SoundEvent::MicrophoneOn => (&[440.0, 660.0], 0.07, 0.8),
		SoundEvent::MicrophoneOff => (&[660.0, 440.0], 0.07, 0.8),
	};
	let count = (notes.len() as f32 * length * RATE as f32) as usize;
	let samples = (0..count).map(|i| play_notes(notes, length, i as f32 / RATE as f32));
	samples.map(|sample| [sample * volume; 2]).collect()
}

/// Notes that fade out, one after another. The times are in seconds.
fn play_notes(notes: &[f32], length: f32, time: f32) -> f32 {
	let note = notes.get((time / length) as usize).copied().unwrap_or_default();
	let time = time % length;
	let volume = 0.12 * (time / 0.005).min(1.0) * (1.0 - time / length);
	volume * (TAU * note * time).sin()
}

/// Files are only read once. If that didn't work, there's nothing in here for them.
fn from_file(path: &Path) -> Option<Samples> {
	static READ: LazyLock<Mutex<HashMap<PathBuf, Option<Samples>>>> = LazyLock::new(Mutex::default);

	let mut read = READ.lock().unwrap();
	let read = read.entry(path.to_owned()).or_insert_with(|| {
		read_file(path)
			.inspect_err(|e| tracing::warn!("Cannot play {}: {e}", path.display()))
			.ok()
	});
	read.clone()
}

fn read_file(path: &Path) -> Result<Samples, String> {
	let mut hint = Hint::new();
	if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
		hint.with_extension(extension);
	}
	let file = File::open(path).map_err(|e| e.to_string())?;
	let source = MediaSourceStream::new(Box::new(file), Default::default());
	let mut format = symphonia::default::get_probe()
		.probe(&hint, source, FormatOptions::default(), MetadataOptions::default())
		.map_err(|_| "it's no sound that Fluster knows")?;
	let track = format
		.default_track(TrackType::Audio)
		.ok_or("there is no sound in it")?;
	let codec = (track.codec_params.as_ref()).and_then(|codec| codec.audio());
	let mut decoder = symphonia::default::get_codecs()
		.make_audio_decoder(
			codec.ok_or("nobody knows how it was made")?,
			&AudioDecoderOptions::default(),
		)
		.map_err(|e| e.to_string())?;
	let track = track.id;

	let most = MAX_LENGTH.as_secs() as usize * RATE as usize;
	let (mut frames, mut block) = (Vec::new(), Vec::new());
	let mut resampler: Option<(u32, Resampler)> = None;
	while frames.len() < most {
		let packet = match format.next_packet() {
			Ok(Some(packet)) if packet.track_id == track => packet,
			Ok(Some(_)) => continue,
			Ok(None) => break,
			// What came before the damage is still good.
			Err(e) if frames.is_empty() => return Err(e.to_string()),
			Err(_) => break,
		};
		let sound = match decoder.decode(&packet) {
			Ok(sound) => sound,
			Err(Error::DecodeError(_)) => continue,
			Err(e) => return Err(e.to_string()),
		};
		let (rate, channels) = (sound.spec().rate(), sound.spec().channels().count());
		if rate == 0 || channels == 0 {
			continue;
		}
		block.resize(sound.samples_interleaved(), 0.0_f32);
		sound.copy_to_slice_interleaved(&mut block);
		let (_, resampler) = match &mut resampler {
			Some(resampler) if resampler.0 == rate => resampler,
			other => other.insert((rate, Resampler::new(rate, RATE))),
		};
		for frame in block.chunks_exact(channels) {
			// There can be more than two, but those two have most of it.
			let frame = [frame[0], frame[1.min(channels - 1)]];
			resampler.push(frame, |frame| frames.push(frame));
		}
	}
	frames.truncate(most);
	match frames.is_empty() {
		true => Err("there is no sound in it".into()),
		false => Ok(frames.into()),
	}
}

/// Take a copy of a file that someone chose, if it's one that can be played.
pub fn adopt(event: SoundEvent, path: &Path) -> Result<SoundFile, String> {
	let folder = dirs::data_dir()
		.ok_or("there is no place for it")?
		.join("fluster/sounds");
	adopt_into(&folder, event, path)
}

fn adopt_into(folder: &Path, event: SoundEvent, path: &Path) -> Result<SoundFile, String> {
	read_file(path)?;
	let start = format!("{}-", event.id());
	// Another name than the last time, because what is in a file is remembered by its name.
	let mut name = format!("{start}{}", jiff::Timestamp::now().as_microsecond());
	if let Some(extension) = path.extension().and_then(|extension| extension.to_str()) {
		name = format!("{name}.{extension}");
	}
	let copy = folder.join(&name);
	fs::create_dir_all(folder)
		.and_then(|()| fs::copy(path, &copy))
		.map_err(|e| e.to_string())?;
	// The old one isn't used anymore.
	for file in fs::read_dir(folder).into_iter().flatten().flatten() {
		let other = file.file_name();
		if other
			.to_str()
			.is_some_and(|other| other.starts_with(&start) && other != name)
		{
			let _ = fs::remove_file(file.path());
		}
	}
	Ok(SoundFile {
		name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
		path: copy,
	})
}

/// A sound that isn't part of a call, until it's dropped.
pub struct Player {
	_stream: Stream,
	start: Instant,
	/// Nothing if it doesn't end by itself.
	length: Option<Duration>,
}

impl Player {
	/// Between the end and the next time.
	const PAUSE: Duration = Duration::from_secs(1);

	/// Play it once, or over and over.
	pub fn start(settings: &SoundSettings, samples: Samples, is_repeated: bool) -> Result<Self, String> {
		let pause = Self::PAUSE.as_secs() as usize * RATE as usize;
		// Our own tune for calls always started every three seconds.
		let period = (samples.len() + pause).max(3 * RATE as usize);
		let length = (!is_repeated).then(|| Duration::from_secs_f32(samples.len() as f32 / RATE as f32));
		let volume = gain(settings.speaker_volume);
		let mut position = 0;
		let stream = play(settings.speakers.as_deref(), move |block| {
			for frame in block {
				*frame = samples
					.get(position)
					.map_or([0.0; 2], |frame| frame.map(|sample| sample * volume));
				position += 1;
				if is_repeated && position == period {
					position = 0;
				}
			}
		})?;
		Ok(Self {
			_stream: stream,
			start: Instant::now(),
			length,
		})
	}

	/// How long to keep it. The sound server still has some of it when we're done.
	pub fn lasts(&self) -> Option<Duration> {
		self.length.map(|length| length + Duration::from_millis(500))
	}

	pub fn is_over(&self) -> bool {
		self.lasts().is_some_and(|length| self.start.elapsed() >= length)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A file with a hum in it, on both sides or only on one.
	fn wav(rate: u32, channels: u16, frames: u32) -> Vec<u8> {
		let size = frames * u32::from(channels) * 2;
		let mut file = Vec::new();
		file.extend(b"RIFF");
		file.extend((36 + size).to_le_bytes());
		file.extend(b"WAVEfmt ");
		file.extend(16_u32.to_le_bytes());
		file.extend(1_u16.to_le_bytes());
		file.extend(channels.to_le_bytes());
		file.extend(rate.to_le_bytes());
		file.extend((rate * u32::from(channels) * 2).to_le_bytes());
		file.extend((channels * 2).to_le_bytes());
		file.extend(16_u16.to_le_bytes());
		file.extend(b"data");
		file.extend(size.to_le_bytes());
		for i in 0..frames {
			let sample = (0.5 * (TAU * 440.0 * i as f32 / rate as f32).sin() * 32767.0) as i16;
			for channel in 0..channels {
				file.extend((if channel == 0 { sample } else { 0 }).to_le_bytes());
			}
		}
		file
	}

	fn loudest(samples: &[Frame]) -> Frame {
		(samples.iter()).fold([0.0; 2], |loudest, frame| {
			std::array::from_fn(|i| f32::max(loudest[i], frame[i].abs()))
		})
	}

	#[test]
	fn tunes() {
		for event in SoundEvent::ALL {
			let samples = built_in(event);
			let length = samples.len() as f32 / RATE as f32;
			assert!((0.1..1.0).contains(&length), "{event:?} takes {length}");
			let [left, right] = loudest(&samples);
			assert!((0.05..0.25).contains(&left) && left == right, "{event:?} has {left}");
			// Or there would be a click.
			assert!(samples.last().unwrap()[0].abs() < 0.001);
		}
	}

	#[test]
	fn volumes() {
		let mut sounds = Sounds::default();
		let loud = |sounds: &Sounds| samples(SoundEvent::Poke, sounds).map(|samples| loudest(&samples)[0]);
		let normal = loud(&sounds).unwrap();
		sounds.volume = 200;
		assert!((loud(&sounds).unwrap() / normal - 4.0).abs() < 0.01);
		sounds.change(SoundEvent::Poke, |sound| sound.volume = 50);
		assert!((loud(&sounds).unwrap() / normal - 1.0).abs() < 0.01);
		sounds.change(SoundEvent::Poke, |sound| sound.volume = 0);
		assert_eq!(loud(&sounds), None);
		sounds.change(SoundEvent::Poke, |sound| (sound.volume, sound.is_on) = (100, false));
		assert_eq!(loud(&sounds), None);
		sounds.volume = 100;
		assert!(samples(SoundEvent::Message, &sounds).is_some());
	}

	#[test]
	fn own_files() {
		let folder = std::env::temp_dir().join(format!("fluster-sounds-{}", std::process::id()));
		fs::create_dir_all(&folder).unwrap();
		let (short, long) = (folder.join("my sound.wav"), folder.join("long.wav"));
		fs::write(&short, wav(44_100, 2, 44_100)).unwrap();
		fs::write(&long, wav(8_000, 1, 40 * 8_000)).unwrap();

		let samples = read_file(&short).unwrap();
		assert!(samples.len().abs_diff(RATE as usize) < 10, "{}", samples.len());
		let [left, right] = loudest(&samples);
		assert!((0.45..0.55).contains(&left) && right == 0.0, "{left} {right}");
		let samples = read_file(&long).unwrap();
		assert_eq!(samples.len(), 30 * RATE as usize);
		assert!(loudest(&samples)[1] > 0.45, "one channel is for both sides");

		let kept = folder.join("kept");
		let first = adopt_into(&kept, SoundEvent::Poke, &short).unwrap();
		assert_eq!(first.name, "my sound.wav");
		let other = adopt_into(&kept, SoundEvent::Call, &short).unwrap();
		let second = adopt_into(&kept, SoundEvent::Poke, &long).unwrap();
		assert!(!first.path.exists() && second.path.exists() && other.path.exists());

		// Something that can't be played leaves everything as it was.
		fs::write(&long, "nonsense").unwrap();
		assert!(adopt_into(&kept, SoundEvent::Poke, &long).is_err());
		assert!(second.path.exists());

		let mut sounds = Sounds::default();
		sounds.change(SoundEvent::Poke, |sound| sound.file = Some(second));
		let samples = super::samples(SoundEvent::Poke, &sounds).unwrap();
		assert_eq!(samples.len(), 30 * RATE as usize);
		// Without the file, there's still something to hear.
		sounds.change(SoundEvent::Poke, |sound| sound.file = Some(first));
		let samples = super::samples(SoundEvent::Poke, &sounds).unwrap();
		assert_eq!(samples.len(), built_in(SoundEvent::Poke).len());
		fs::remove_dir_all(folder).unwrap();
	}
}
