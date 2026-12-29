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
//! What the person chose on the settings page. It stays on this computer.

use std::{
	fs, io,
	path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::bots::MusicBotSettings;

/// In percent. The steps in between are up to the page.
pub const MIN_ZOOM: u32 = 70;
pub const MAX_ZOOM: u32 = 160;
/// Quiet microphones need more than what is there.
pub const MAX_VOLUME: u32 = 200;
pub const MAX_NOISE_STRENGTH: u32 = 4;
/// For shared screens, in kilobits per second.
pub const MIN_BITRATE: u32 = 500;
pub const MAX_BITRATE: u32 = 20_000;
pub const MAX_FRAMES_PER_SECOND: u32 = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
	pub zoom: u32,
	pub sound: SoundSettings,
	/// The name of a camera. Nothing means the first one that works.
	pub camera: Option<String>,
	pub screen: ScreenSettings,
	pub notifications: NotificationSettings,
	pub music_bot: MusicBotSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSettings {
	/// The sound server's names of the devices. Nothing means whatever the desktop uses.
	pub microphone: Option<String>,
	pub speakers: Option<String>,
	/// In percent.
	pub microphone_volume: u32,
	pub speaker_volume: u32,
	pub echo_cancellation: bool,
	pub noise_suppression: bool,
	pub automatic_gain: bool,

	pub noise_filter: NoiseFilter,
	/// From 1 to [`MAX_NOISE_STRENGTH`].
	pub noise_strength: u32,
	pub typing_attenuation: bool,

	/// Only send something while the key is held.
	pub push_to_talk: bool,
	/// What the window system calls the key, or the mouse button.
	pub talk_key: Option<String>,
	/// Ask the desktop for a key that works in other windows too.
	pub talk_everywhere: bool,
	/// Only send something while someone speaks.
	pub voice_activation: bool,
	pub voice_mode: VoiceMode,
	/// How loud it has to be, in percent of the meter.
	pub threshold: u32,

	/// Make quiet people louder and loud ones quieter.
	pub level_others: bool,
	/// How much quieter others get while we speak, in percent.
	pub ducking: u32,
	pub comfort_noise: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoiseFilter {
	/// The one that comes with WebRTC. It's good at things that always sound the same.
	Standard,
	/// A small neural network that knows what voices sound like.
	Neural,
}

/// What counts as speaking.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VoiceMode {
	/// Something that sounds like a voice.
	Automatic,
	/// Something that is loud enough.
	Volume,
	/// Both.
	Hybrid,
}

/// How the screen is shared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenSettings {
	pub codec: Codec,
	/// The most lines that a picture has. Nothing means as many as the screen.
	pub max_height: Option<u32>,
	pub frames_per_second: u32,
	/// At most, in kilobits per second.
	pub bitrate: u32,
	/// When the connection or the computer is too slow: stay smooth instead of sharp.
	pub prefer_motion: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
	Vp8,
	Vp9,
	H264,
	Av1,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
	pub messages: bool,
	pub sound: bool,
	/// Whether they say what is in the message.
	pub show_text: bool,
	pub ringtone: bool,
}

impl Default for Settings {
	fn default() -> Self {
		Self {
			zoom: 100,
			sound: SoundSettings::default(),
			camera: None,
			screen: ScreenSettings::default(),
			notifications: NotificationSettings::default(),
			music_bot: MusicBotSettings::default(),
		}
	}
}

impl Default for SoundSettings {
	fn default() -> Self {
		Self {
			microphone: None,
			speakers: None,
			microphone_volume: 100,
			speaker_volume: 100,
			echo_cancellation: true,
			noise_suppression: true,
			automatic_gain: true,
			noise_filter: NoiseFilter::Standard,
			noise_strength: 2,
			typing_attenuation: false,
			push_to_talk: false,
			talk_key: None,
			talk_everywhere: false,
			voice_activation: false,
			voice_mode: VoiceMode::Hybrid,
			threshold: 35,
			level_others: false,
			ducking: 0,
			comfort_noise: false,
		}
	}
}

impl Default for ScreenSettings {
	fn default() -> Self {
		Self {
			// Everything can show it, and it's not much work.
			codec: Codec::Vp8,
			max_height: Some(1080),
			frames_per_second: 30,
			// Screens are mostly text, which needs more than faces do.
			bitrate: 5_000,
			prefer_motion: false,
		}
	}
}

impl Default for NotificationSettings {
	fn default() -> Self {
		Self {
			messages: true,
			sound: true,
			show_text: true,
			ringtone: true,
		}
	}
}

impl Settings {
	pub fn load() -> Self {
		path().and_then(|path| load_from(&path)).unwrap_or_default()
	}

	pub fn save(&self) {
		let Some(path) = path() else { return };
		if let Err(e) = save_to(&path, self) {
			tracing::error!("Could not save the settings to {}: {e}", path.display());
		}
	}
}

fn path() -> Option<PathBuf> {
	Some(dirs::config_dir()?.join("fluster").join("settings.json"))
}

fn load_from(path: &Path) -> Option<Settings> {
	let mut settings: Settings = serde_json::from_slice(&fs::read(path).ok()?)
		.inspect_err(|e| tracing::warn!("Ignoring {}: {e}", path.display()))
		.ok()?;
	// Someone may have written it by hand.
	settings.zoom = settings.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
	let sound = &mut settings.sound;
	sound.microphone_volume = sound.microphone_volume.min(MAX_VOLUME);
	sound.speaker_volume = sound.speaker_volume.min(MAX_VOLUME);
	sound.noise_strength = sound.noise_strength.clamp(1, MAX_NOISE_STRENGTH);
	sound.threshold = sound.threshold.min(100);
	sound.ducking = sound.ducking.min(100);
	let screen = &mut settings.screen;
	screen.max_height = screen.max_height.map(|height| height.max(240));
	screen.frames_per_second = screen.frames_per_second.clamp(1, MAX_FRAMES_PER_SECOND);
	screen.bitrate = screen.bitrate.clamp(MIN_BITRATE, MAX_BITRATE);
	settings.music_bot.clamp();
	Some(settings)
}

fn save_to(path: &Path, settings: &Settings) -> io::Result<()> {
	if let Some(folder) = path.parent() {
		fs::create_dir_all(folder)?;
	}
	// Write it next to the real one first, so that a crash can't leave half a file.
	let temp = path.with_extension("json.tmp");
	fs::write(&temp, serde_json::to_vec_pretty(settings)?)?;
	fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn files() {
		let folder = std::env::temp_dir().join(format!("fluster-settings-{}", std::process::id()));
		let path = folder.join("a/settings.json");
		assert_eq!(load_from(&path), None);

		let mut settings = Settings {
			zoom: 120,
			camera: Some("Webcam".into()),
			..Settings::default()
		};
		settings.sound.microphone = Some("alsa_input.usb".into());
		settings.notifications.sound = false;
		settings.screen.codec = Codec::H264;
		settings.screen.max_height = None;
		save_to(&path, &settings).unwrap();
		assert_eq!(load_from(&path), Some(settings));

		// Older files don't have everything, and newer ones can have more.
		fs::write(
			&path,
			r#"{"zoom": 5000, "sound": {"speaker_volume": 999}, "later": 1,
			"screen": {"codec": "av1", "frames_per_second": 0, "bitrate": 1}}"#,
		)
		.unwrap();
		let settings = load_from(&path).unwrap();
		assert_eq!((settings.zoom, settings.sound.speaker_volume), (MAX_ZOOM, MAX_VOLUME));
		let screen = &settings.screen;
		assert_eq!(
			(screen.codec, screen.frames_per_second, screen.bitrate),
			(Codec::Av1, 1, MIN_BITRATE)
		);
		assert_eq!(screen.max_height, Some(1080));
		assert!(settings.sound.noise_suppression && settings.notifications.messages);

		fs::write(&path, "nonsense").unwrap();
		assert_eq!(load_from(&path), None);
		fs::remove_dir_all(folder).unwrap();
	}
}
