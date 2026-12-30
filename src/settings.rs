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
	collections::BTreeMap,
	fs, io,
	path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
	bots::MusicBotSettings,
	net::types::Id,
	voice::{Wanted, Which},
};

/// In percent. The steps in between are up to the page.
pub const MIN_ZOOM: u32 = 70;
pub const MAX_ZOOM: u32 = 160;
/// Quiet microphones need more than what is there.
pub const MAX_VOLUME: u32 = 200;
pub const MAX_NOISE_STRENGTH: u32 = 4;
pub const MAX_TALK_RELEASE: u32 = 1000;
/// For shared screens, in kilobits per second.
pub const MIN_BITRATE: u32 = 500;
pub const MAX_BITRATE: u32 = 100_000;
pub const MAX_FRAMES_PER_SECOND: u32 = 60;
/// In kilobytes per second.
pub const MIN_SPEED_LIMIT: u32 = 16;
pub const MAX_SPEED_LIMIT: u32 = 1024 * 1024;
/// How many files can be on their way at the same time, in each direction.
pub const MAX_TRANSFERS: u32 = 10;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
	pub zoom: u32,
	/// The list of people next to a channel.
	pub show_members: bool,
	/// What people write in a voice channel, next to the call.
	pub show_voice_chat: bool,
	pub sound: SoundSettings,
	/// What was set for the microphones and speakers that aren't used right now. Each one is different, so going back to
	/// one brings back what worked for it.
	pub other_microphones: BTreeMap<String, MicrophoneSettings>,
	pub other_speakers: BTreeMap<String, SpeakerSettings>,
	/// The name of a camera. Nothing means the first one that works.
	pub camera: Option<String>,
	pub screen: ScreenSettings,
	/// What the others hear while they see our screen.
	pub shared_sound: SharedSound,
	/// What it was before it was turned off.
	pub last_shared_sound: SharedSound,
	/// The names of the programs that were ticked for that. They stay here while something else is chosen.
	pub shared_programs: Vec<String>,
	/// How loud everything is that the others hear, in percent.
	pub shared_volume: u32,
	/// The same for single programs. The others have 100.
	pub shared_volumes: BTreeMap<String, u32>,
	/// How we hear others in calls, for the ones where something was changed.
	pub people: BTreeMap<Id, PersonSound>,
	pub keys: KeySettings,
	pub notifications: NotificationSettings,
	pub sounds: Sounds,
	pub start: StartSettings,
	pub music_bot: MusicBotSettings,
	pub transfers: TransferSettings,
	pub writing: WritingSettings,
	/// The line at the bottom of the window.
	pub show_status_bar: bool,
	/// Above the messages of other channels too.
	pub show_call_everywhere: bool,
	/// How loud files are, in percent.
	pub media_volume: u32,
}

/// How files go back and forth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferSettings {
	/// Show a dialog for every download.
	pub ask_where: bool,
	/// Nothing means the one that the desktop has for this.
	pub folder: Option<PathBuf>,
	pub limit_uploads: bool,
	/// In kilobytes per second, like the next one.
	pub upload_limit: u32,
	pub limit_downloads: bool,
	pub download_limit: u32,
	/// How many at the same time.
	pub uploads: u32,
	pub downloads: u32,
}

impl TransferSettings {
	pub fn folder(&self) -> PathBuf {
		let folder = self.folder.clone().or_else(dirs::download_dir);
		folder.or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir)
	}
}

/// How messages are written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WritingSettings {
	/// Show what it's going to look like while it's written.
	pub shows_preview: bool,
	pub toolbar: Toolbar,
	pub diagrams: Diagrams,
}

/// When the buttons for bold text and so on are there.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Toolbar {
	/// Not even while something is selected.
	Hidden,
	/// While something is selected.
	Dynamic,
	Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Diagrams {
	/// Only after a click.
	Never,
	/// The ones that aren't too big.
	Simple,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersonSound {
	/// Of the voice, in percent.
	pub volume: u32,
	/// Of what they share with their screen, in percent.
	pub screen_volume: u32,
	/// Only for us, and only the voice.
	pub is_muted: bool,
	/// We don't want to see their camera.
	pub is_hidden: bool,
}

impl Default for PersonSound {
	fn default() -> Self {
		Self {
			volume: 100,
			screen_volume: 100,
			is_muted: false,
			is_hidden: false,
		}
	}
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharedSound {
	Nothing,
	/// Only some programs. Nobody hears anything by accident with this.
	#[default]
	Chosen,
	/// All programs without the ticked ones, and never the call.
	Except,
	/// All programs, but not the call.
	Everything,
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
	/// How long the microphone stays on after letting go of the key, in milliseconds.
	pub talk_release: u32,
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

/// The part of the sound settings that depends on which microphone it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MicrophoneSettings {
	volume: u32,
	automatic_gain: bool,
	noise_suppression: bool,
	noise_filter: NoiseFilter,
	noise_strength: u32,
	typing_attenuation: bool,
	voice_activation: bool,
	voice_mode: VoiceMode,
	threshold: u32,
}

/// The same for speakers and headphones. Only speakers need echo cancellation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakerSettings {
	volume: u32,
	echo_cancellation: bool,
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

/// Something that a key can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyAction {
	/// Push to talk. With this one and the next one, it matters how long the key is held.
	Talk,
	/// Nobody hears us while it's held.
	Hush,
	Mute,
	Deafen,
	Camera,
	Screen,
	Leave,
	/// Show the window, or hide it.
	Window,
	NextUnread,
	PreviousUnread,
	/// Go anywhere by typing a part of its name.
	Switcher,
}

impl KeyAction {
	pub const ALL: [Self; 11] = [
		Self::Talk,
		Self::Hush,
		Self::Mute,
		Self::Deafen,
		Self::Camera,
		Self::Screen,
		Self::Leave,
		Self::Window,
		Self::NextUnread,
		Self::PreviousUnread,
		Self::Switcher,
	];

	/// Whether it makes sense while another window has the keyboard.
	pub fn is_for_desktop(self) -> bool {
		!matches!(self, Self::NextUnread | Self::PreviousUnread | Self::Switcher)
	}

	/// Whether there has to be a call.
	pub fn is_for_calls(self) -> bool {
		self.is_for_desktop() && self != Self::Window
	}

	/// Whether it does something for as long as the key is held.
	pub fn is_held(self) -> bool {
		matches!(self, Self::Talk | Self::Hush)
	}

	/// The desktop remembers its keys by this name. KDE Plasma only asks about names that it has never seen, and
	/// remembers a closed dialog as "no key". These are new, because the dialog used to be hidden behind our window.
	pub fn id(self) -> &'static str {
		match self {
			Self::Talk => "talk",
			Self::Mute => "mute",
			Self::Deafen => "deafen",
			Self::Camera => "camera",
			Self::Screen => "screen",
			Self::Leave => "leave",
			Self::Hush => "hush",
			Self::Window => "window",
			Self::NextUnread => "next_unread",
			Self::PreviousUnread => "previous_unread",
			Self::Switcher => "switcher",
		}
	}
}

/// The keys, except for the one for push to talk. They can have others in front, like "Ctrl+Shift+KeyM".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeySettings {
	pub mute: Option<String>,
	pub deafen: Option<String>,
	pub camera: Option<String>,
	pub screen: Option<String>,
	pub leave: Option<String>,
	pub hush: Option<String>,
	pub window: Option<String>,
	pub next_unread: Option<String>,
	pub previous_unread: Option<String>,
	pub switcher: Option<String>,
	/// Ask the desktop for keys that work in other windows too. It had another name in the file when it was off by
	/// default, so that nobody keeps that by accident.
	#[serde(rename = "from_desktop")]
	pub everywhere: bool,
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
	/// Whether they say what is in the message.
	pub show_text: bool,
	/// Also when someone pins a message.
	pub pins: bool,
	/// Make noise when someone pokes us. Without it, a poke is a message like any other.
	pub pokes: bool,
}

impl Default for Settings {
	fn default() -> Self {
		Self {
			zoom: 100,
			show_members: true,
			show_voice_chat: true,
			sound: SoundSettings::default(),
			other_microphones: BTreeMap::new(),
			other_speakers: BTreeMap::new(),
			camera: None,
			screen: ScreenSettings::default(),
			shared_sound: SharedSound::default(),
			last_shared_sound: SharedSound::default(),
			shared_programs: Vec::new(),
			shared_volume: 100,
			shared_volumes: BTreeMap::new(),
			people: BTreeMap::new(),
			keys: KeySettings::default(),
			notifications: NotificationSettings::default(),
			sounds: Sounds::default(),
			start: StartSettings::default(),
			music_bot: MusicBotSettings::default(),
			transfers: TransferSettings::default(),
			writing: WritingSettings::default(),
			show_status_bar: true,
			show_call_everywhere: false,
			media_volume: 100,
		}
	}
}

impl Default for TransferSettings {
	fn default() -> Self {
		Self {
			ask_where: false,
			folder: None,
			limit_uploads: false,
			upload_limit: 1024,
			limit_downloads: false,
			download_limit: 1024,
			uploads: 3,
			downloads: 3,
		}
	}
}

impl Default for WritingSettings {
	fn default() -> Self {
		Self {
			shows_preview: true,
			toolbar: Toolbar::Dynamic,
			diagrams: Diagrams::Simple,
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
			talk_release: 200,
			voice_activation: false,
			voice_mode: VoiceMode::Hybrid,
			threshold: 35,
			level_others: false,
			ducking: 0,
			comfort_noise: false,
		}
	}
}

impl Default for KeySettings {
	fn default() -> Self {
		// These two are the same in other programs for calls.
		Self {
			mute: Some("Ctrl+Shift+KeyM".into()),
			deafen: Some("Ctrl+Shift+KeyD".into()),
			camera: None,
			screen: None,
			leave: None,
			hush: None,
			window: None,
			next_unread: Some("Alt+Shift+ArrowDown".into()),
			previous_unread: Some("Alt+Shift+ArrowUp".into()),
			switcher: Some("Ctrl+KeyK".into()),
			everywhere: true,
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
			show_text: true,
			pins: true,
			pokes: true,
		}
	}
}

/// Something that can be heard when it happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundEvent {
	Message,
	/// A message that is for us in particular.
	Mention,
	Poke,
	/// Someone calls us. This one goes on until someone answers.
	Call,
	/// Someone joins the call that we're in.
	Joined,
	Left,
	/// Our own microphone.
	MicrophoneOn,
	MicrophoneOff,
}

impl SoundEvent {
	pub const ALL: [Self; 8] = [
		Self::Message,
		Self::Mention,
		Self::Poke,
		Self::Call,
		Self::Joined,
		Self::Left,
		Self::MicrophoneOn,
		Self::MicrophoneOff,
	];

	/// The name of the file that someone chose for it.
	pub fn id(self) -> &'static str {
		match self {
			Self::Message => "message",
			Self::Mention => "mention",
			Self::Poke => "poke",
			Self::Call => "call",
			Self::Joined => "joined",
			Self::Left => "left",
			Self::MicrophoneOn => "microphone_on",
			Self::MicrophoneOff => "microphone_off",
		}
	}
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventSound {
	pub is_on: bool,
	/// In percent, on top of the one for all of them.
	pub volume: u32,
	/// Something else than the sound that comes with Fluster.
	pub file: Option<SoundFile>,
}

/// Our own copy of a file, so that it doesn't matter what happens to the original.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundFile {
	/// What the original was called.
	pub name: String,
	pub path: PathBuf,
}

impl Default for EventSound {
	fn default() -> Self {
		Self {
			is_on: true,
			volume: 100,
			file: None,
		}
	}
}

/// What there is to hear outside of voices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sounds {
	/// Of all of them, in percent.
	pub volume: u32,
	/// The ones where something was changed.
	events: BTreeMap<SoundEvent, EventSound>,
}

impl Default for Sounds {
	fn default() -> Self {
		Self {
			volume: 100,
			events: BTreeMap::new(),
		}
	}
}

impl Sounds {
	pub fn get(&self, event: SoundEvent) -> EventSound {
		self.events.get(&event).cloned().unwrap_or_default()
	}

	pub fn change(&mut self, event: SoundEvent, change: impl FnOnce(&mut EventSound)) {
		let mut sound = self.get(event);
		change(&mut sound);
		match sound == EventSound::default() {
			true => self.events.remove(&event),
			false => self.events.insert(event, sound),
		};
	}
}

/// What happens when Fluster starts, and when its window is closed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartSettings {
	/// Stay in the tray without a window until someone asks for it.
	pub is_hidden: bool,
	/// The icon in the tray.
	pub tray: bool,
	/// Closing the window only hides it, if there is a tray.
	pub close_to_tray: bool,
	/// Someone who closes the window for the first time gets told where it went.
	pub knows_tray: bool,
	/// The voice channel to join.
	pub join: Option<Id>,
	pub is_muted: bool,
	pub is_deaf: bool,
	/// Go back to the channel that was open the last time.
	pub restore_channel: bool,
	pub last_channel: Option<Id>,
}

impl Default for StartSettings {
	fn default() -> Self {
		Self {
			is_hidden: false,
			tray: true,
			close_to_tray: true,
			knows_tray: false,
			join: None,
			is_muted: false,
			is_deaf: false,
			restore_channel: true,
			last_channel: None,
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

	pub fn person(&self, user: Id) -> PersonSound {
		self.people.get(&user).copied().unwrap_or_default()
	}

	/// Which programs others should hear with our screen, if any.
	pub fn wanted_sound(&self) -> Option<Wanted> {
		let programs = self.shared_programs.clone();
		let which = match self.shared_sound {
			SharedSound::Nothing => return None,
			SharedSound::Chosen if programs.is_empty() => return None,
			SharedSound::Chosen => Which::Only(programs),
			SharedSound::Except => Which::Except(programs),
			SharedSound::Everything => Which::Except(Vec::new()),
		};
		Some(Wanted {
			which,
			volume: self.shared_volume,
			volumes: self.shared_volumes.clone(),
		})
	}

	pub fn key(&self, action: KeyAction) -> Option<&str> {
		match action {
			KeyAction::Talk => &self.sound.talk_key,
			KeyAction::Mute => &self.keys.mute,
			KeyAction::Deafen => &self.keys.deafen,
			KeyAction::Camera => &self.keys.camera,
			KeyAction::Screen => &self.keys.screen,
			KeyAction::Leave => &self.keys.leave,
			KeyAction::Hush => &self.keys.hush,
			KeyAction::Window => &self.keys.window,
			KeyAction::NextUnread => &self.keys.next_unread,
			KeyAction::PreviousUnread => &self.keys.previous_unread,
			KeyAction::Switcher => &self.keys.switcher,
		}
		.as_deref()
	}

	/// One key only does one thing, so whatever used it before loses it.
	pub fn set_key(&mut self, action: KeyAction, key: Option<String>) {
		for other in KeyAction::ALL {
			if key.is_some() && self.key(other) == key.as_deref() {
				*self.key_mut(other) = None;
			}
		}
		*self.key_mut(action) = key;
	}

	/// Use another microphone, the way it was used the last time.
	pub fn use_microphone(&mut self, id: Option<String>) {
		let sound = &mut self.sound;
		let old = MicrophoneSettings {
			volume: sound.microphone_volume,
			automatic_gain: sound.automatic_gain,
			noise_suppression: sound.noise_suppression,
			noise_filter: sound.noise_filter,
			noise_strength: sound.noise_strength,
			typing_attenuation: sound.typing_attenuation,
			voice_activation: sound.voice_activation,
			voice_mode: sound.voice_mode,
			threshold: sound.threshold,
		};
		let old_id = std::mem::replace(&mut sound.microphone, id).unwrap_or_default();
		self.other_microphones.insert(old_id, old);
		let new = sound.microphone.as_deref().unwrap_or_default();
		if let Some(new) = self.other_microphones.remove(new) {
			sound.microphone_volume = new.volume.min(MAX_VOLUME);
			sound.automatic_gain = new.automatic_gain;
			sound.noise_suppression = new.noise_suppression;
			sound.noise_filter = new.noise_filter;
			sound.noise_strength = new.noise_strength.clamp(1, MAX_NOISE_STRENGTH);
			sound.typing_attenuation = new.typing_attenuation;
			sound.voice_activation = new.voice_activation;
			sound.voice_mode = new.voice_mode;
			sound.threshold = new.threshold.min(100);
		}
	}

	pub fn use_speakers(&mut self, id: Option<String>) {
		let sound = &mut self.sound;
		let old = SpeakerSettings {
			volume: sound.speaker_volume,
			echo_cancellation: sound.echo_cancellation,
		};
		let old_id = std::mem::replace(&mut sound.speakers, id).unwrap_or_default();
		self.other_speakers.insert(old_id, old);
		let new = sound.speakers.as_deref().unwrap_or_default();
		if let Some(new) = self.other_speakers.remove(new) {
			sound.speaker_volume = new.volume.min(MAX_VOLUME);
			sound.echo_cancellation = new.echo_cancellation;
		}
	}

	fn key_mut(&mut self, action: KeyAction) -> &mut Option<String> {
		match action {
			KeyAction::Talk => &mut self.sound.talk_key,
			KeyAction::Mute => &mut self.keys.mute,
			KeyAction::Deafen => &mut self.keys.deafen,
			KeyAction::Camera => &mut self.keys.camera,
			KeyAction::Screen => &mut self.keys.screen,
			KeyAction::Leave => &mut self.keys.leave,
			KeyAction::Hush => &mut self.keys.hush,
			KeyAction::Window => &mut self.keys.window,
			KeyAction::NextUnread => &mut self.keys.next_unread,
			KeyAction::PreviousUnread => &mut self.keys.previous_unread,
			KeyAction::Switcher => &mut self.keys.switcher,
		}
	}
}

fn path() -> Option<PathBuf> {
	Some(dirs::config_dir()?.join("fluster").join("settings.json"))
}

fn load_from(path: &Path) -> Option<Settings> {
	let file = fs::read(path).ok()?;
	let mut settings: Settings = serde_json::from_slice(&file)
		.inspect_err(|e| tracing::warn!("Ignoring {}: {e}", path.display()))
		.ok()?;
	read_old_sounds(&file, &mut settings.sounds);
	settings.sounds.volume = settings.sounds.volume.min(MAX_VOLUME);
	for sound in settings.sounds.events.values_mut() {
		sound.volume = sound.volume.min(MAX_VOLUME);
	}
	// Someone may have written it by hand.
	settings.zoom = settings.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
	let sound = &mut settings.sound;
	sound.microphone_volume = sound.microphone_volume.min(MAX_VOLUME);
	sound.speaker_volume = sound.speaker_volume.min(MAX_VOLUME);
	settings.shared_volume = settings.shared_volume.min(MAX_VOLUME);
	for volume in settings.shared_volumes.values_mut() {
		*volume = (*volume).min(MAX_VOLUME);
	}
	for person in settings.people.values_mut() {
		person.volume = person.volume.min(MAX_VOLUME);
		person.screen_volume = person.screen_volume.min(MAX_VOLUME);
	}
	sound.noise_strength = sound.noise_strength.clamp(1, MAX_NOISE_STRENGTH);
	sound.threshold = sound.threshold.min(100);
	sound.ducking = sound.ducking.min(100);
	sound.talk_release = sound.talk_release.min(MAX_TALK_RELEASE);
	let screen = &mut settings.screen;
	screen.max_height = screen.max_height.map(|height| height.max(240));
	screen.frames_per_second = screen.frames_per_second.clamp(1, MAX_FRAMES_PER_SECOND);
	screen.bitrate = screen.bitrate.clamp(MIN_BITRATE, MAX_BITRATE);
	settings.music_bot.clamp();
	let transfers = &mut settings.transfers;
	for limit in [&mut transfers.upload_limit, &mut transfers.download_limit] {
		*limit = (*limit).clamp(MIN_SPEED_LIMIT, MAX_SPEED_LIMIT);
	}
	for count in [&mut transfers.uploads, &mut transfers.downloads] {
		*count = (*count).clamp(1, MAX_TRANSFERS);
	}
	Some(settings)
}

/// Before there was a page about sounds, some of them could be turned off with the notifications.
fn read_old_sounds(file: &[u8], sounds: &mut Sounds) {
	#[derive(Deserialize)]
	struct Old {
		sounds: Option<serde::de::IgnoredAny>,
		#[serde(default)]
		notifications: BTreeMap<String, bool>,
	}
	let Ok(old) = serde_json::from_slice::<Old>(file) else {
		return;
	};
	if old.sounds.is_some() {
		return;
	}
	let events = [
		("sound", vec![SoundEvent::Message, SoundEvent::Mention]),
		("ringtone", vec![SoundEvent::Call]),
		("call_sounds", vec![SoundEvent::Joined, SoundEvent::Left]),
	];
	for (name, events) in events {
		if old.notifications.get(name) == Some(&false) {
			for event in events {
				sounds.change(event, |sound| sound.is_on = false);
			}
		}
	}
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
	fn every_device_has_its_own_settings() {
		let mut settings = Settings::default();
		(settings.sound.microphone_volume, settings.sound.threshold) = (150, 60);
		settings.use_microphone(Some("headset".into()));
		// The first time, it starts with what the last one had.
		assert_eq!(settings.sound.microphone_volume, 150);
		settings.sound.microphone_volume = 70;
		settings.sound.voice_activation = true;
		settings.use_speakers(Some("headphones".into()));
		settings.sound.echo_cancellation = false;

		settings.use_microphone(None);
		let sound = &settings.sound;
		assert_eq!((sound.microphone_volume, sound.threshold), (150, 60));
		assert!(!sound.voice_activation && !sound.echo_cancellation && sound.microphone.is_none());
		settings.use_speakers(None);
		assert!(settings.sound.echo_cancellation);
		settings.use_microphone(Some("headset".into()));
		assert!(settings.sound.microphone_volume == 70 && settings.sound.voice_activation);
		assert_eq!(settings.other_microphones.len(), 1);

		// Choosing the same one again changes nothing.
		let before = settings.clone();
		settings.use_microphone(Some("headset".into()));
		assert_eq!(settings, before);
	}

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
		settings.sounds.change(SoundEvent::Poke, |sound| sound.volume = 30);
		settings.start.join = Some(Id(1523499834597638144));
		settings.screen.codec = Codec::H264;
		settings.screen.max_height = None;
		let quiet = PersonSound {
			volume: 30,
			is_muted: true,
			..PersonSound::default()
		};
		settings.people.insert(Id(1523499834597638144), quiet);
		save_to(&path, &settings).unwrap();
		assert_eq!(load_from(&path), Some(settings));

		// Older files don't have everything, and newer ones can have more.
		fs::write(
			&path,
			r#"{"zoom": 5000, "sound": {"speaker_volume": 999}, "later": 1,
			"transfers": {"uploads": 0, "download_limit": 1},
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
		let transfers = &settings.transfers;
		let counts = (transfers.uploads, transfers.downloads, transfers.download_limit);
		assert_eq!(counts, (1, 3, MIN_SPEED_LIMIT));
		assert!(settings.sound.noise_suppression && settings.notifications.messages);

		assert!(settings.wanted_sound().is_none() && settings.keys.everywhere);
		assert_eq!((settings.shared_volume, settings.shared_programs.len()), (100, 0));

		// This was off by default once, and only a choice made since then counts.
		fs::write(&path, r#"{"keys": {"everywhere": false}}"#).unwrap();
		let mut settings = load_from(&path).unwrap();
		assert!(settings.keys.everywhere);
		settings.keys.everywhere = false;
		save_to(&path, &settings).unwrap();
		assert_eq!(load_from(&path), Some(settings));

		// Whoever turned a sound off doesn't want to hear it again.
		fs::write(
			&path,
			r#"{"notifications": {"messages": true, "sound": false, "ringtone": true}}"#,
		)
		.unwrap();
		let mut settings = load_from(&path).unwrap();
		let is_on = |settings: &Settings, event| settings.sounds.get(event).is_on;
		assert!(!is_on(&settings, SoundEvent::Message) && !is_on(&settings, SoundEvent::Mention));
		assert!(is_on(&settings, SoundEvent::Call) && is_on(&settings, SoundEvent::Left));
		settings.sounds.change(SoundEvent::Message, |sound| sound.is_on = true);
		save_to(&path, &settings).unwrap();
		assert_eq!(load_from(&path), Some(settings));

		fs::write(&path, "nonsense").unwrap();
		assert_eq!(load_from(&path), None);
		fs::remove_dir_all(folder).unwrap();
	}

	#[test]
	fn keys() {
		let mut settings = Settings::default();
		assert_eq!(settings.key(KeyAction::Mute), Some("Ctrl+Shift+KeyM"));
		settings.set_key(KeyAction::Leave, Some("Ctrl+Shift+KeyM".into()));
		assert_eq!(settings.key(KeyAction::Leave), Some("Ctrl+Shift+KeyM"));
		assert_eq!(settings.key(KeyAction::Mute), None, "it can't do both");
		settings.set_key(KeyAction::Leave, None);
		assert_eq!(settings.key(KeyAction::Leave), None);
		assert_eq!(settings.key(KeyAction::Deafen), Some("Ctrl+Shift+KeyD"));
	}
}
