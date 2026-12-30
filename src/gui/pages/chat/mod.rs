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

//! The main page: communities, channels and messages.
//!
//! The functions that draw things only read the state. What the person does is collected as
//! [`Action`]s, and carried out in [`ChatState::act`] after everything is drawn.

use std::{
	cell::RefCell,
	collections::{HashMap, HashSet},
	time::{Duration, Instant},
};

use rust_i18n::t;
use uing::{
	TextInputAction, UiContext, WidgetId, WidgetKey, WidgetKeyHash, WidgetReaction,
	glam::{Vec2, Vec4},
	prelude::{FILL, HUG_ROUND},
	wk,
};

use crate::gui::components::label::Label;
use crate::{
	call::{Calls, Effect},
	gui::{
		SceneState,
		format::{self, Format},
		images::{Images, avatar_url},
		keys, set_text_input,
		text::{self, StoreNames},
		theme::{FONT_SIZE_SM, SPACING_1_5, SPACING_4, Theme},
		videos::Videos,
	},
	net::{
		ChannelChanges, Command, Friendship, Invite, Moderation, NetHandle, Person,
		api::SearchResults,
		desktop::{DesktopKeys, ListenForKeys},
		new_nonce,
		notifications::{Notification, NotificationAction, NotificationKind},
		open_in_browser,
		transfers::{Direction, State, Transfer, TransferCommand},
		types::{Channel, Emoji, Id, Message, Overwrite, Quiet, Status, Update, channel_type, message_type},
		upload::{MAX_FILES, Upload},
	},
	poke,
	settings::{KeyAction, Settings, SoundEvent, SoundFile, Toolbar},
	store::{Page, Pending, Store},
	voice::{
		CameraTest, Engine, Frames, KeySource, Programs, StreamId, TalkKey, VoiceCommand, VoiceEvent, list_devices,
		sounds::{self, Player},
	},
};

mod autostart;
mod channel_menu;
mod composer;
mod details;
mod edit_channel;
mod files;
pub use files::{path_key, search_key as file_search_key};
mod home;
mod inbox;
mod markup;
mod members;
pub use home::invite_key;
mod menu;
mod message_menu;
mod messages;
mod search;
pub use search::search_key;
mod settings;
pub use settings::{BotAction, Bots, Section, SettingsPage, zoom_in, zoom_out};
mod person;
mod share;
mod sidebar;
mod status;
mod switcher;
pub use switcher::switcher_key;
mod threads;
pub use threads::thread_key;
mod viewer;
mod voice;

/// The server shows "is typing" for 10 seconds.
const TYPING_INTERVAL: Duration = Duration::from_secs(8);
const TOAST_DURATION: Duration = Duration::from_secs(8);
/// Two presses of the same key in this time are one that both the window and the desktop have seen.
const SAME_PRESS: Duration = Duration::from_millis(200);
/// In fullscreen, when the mouse stays where it is.
const HIDE_MOUSE_AFTER: Duration = Duration::from_secs(3);
/// What was wanted for the start only counts if its community shows up by then.
const START_PATIENCE: Duration = Duration::from_secs(30);

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Connection {
	#[default]
	Connecting,
	Online,
	Reconnecting,
	Offline,
}

/// What can be next to a channel, apart from its messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
	Details,
	Files,
}

#[derive(Debug)]
pub enum Action {
	/// `None` for the direct messages.
	OpenGuild(Option<Id>),
	OpenChannel(Id),
	OpenDm(Id),
	/// What can be done about someone or something.
	OpenMenu(menu::Menu),
	CloseMenu,
	ChangeFriendship(Id, Friendship),
	Copy(String),
	/// With what is typed in the menu.
	Poke(Person),
	Moderate {
		guild: Id,
		who: Person,
		what: Moderation,
	},

	MarkChannelRead(Id),
	/// Make a link to a channel, for someone or to copy it.
	Invite(Id, Invite, Option<Person>),
	/// One of [`notify_about`](crate::net::types::notify_about).
	NotifyAbout(Id, u32),
	/// All flags of our membership.
	NotifyAboutThread(Id, u32),
	MuteChannel(Id, Quiet),
	SetOverwrite(Id, Overwrite),
	EditChannel(Id),
	ChangeEditor(edit_channel::Editor),
	CloseEditor,
	ChangeChannel(Id, ChannelChanges),
	DeleteChannel(Id),
	/// Go to a channel, and show something about it.
	ShowSide(Id, Side),
	ToggleSide(Side),
	CloseSide,
	/// Open a channel anywhere.
	GoTo(Id),
	/// Something that only the other thread has to do with.
	Tell(Box<Command>),

	Files(files::FilesAction),
	Look(viewer::Source),
	/// The menu that is about to open is about this picture in particular.
	PointAt(viewer::Source),
	Viewer(viewer::ViewerAction),
	Inbox(inbox::InboxAction),
	/// Put a message aside for later, or forget it again.
	Save(Id, Id, bool),
	ToggleTransfers,
	CloseSwitcher,
	/// Another line is chosen, or something else was typed.
	ChangeSwitcher(usize, String),
	OpenUrl(String),
	Toast(String),
	AcceptInvite,
	AskToSignOut,
	SignOut,

	OpenSettings(Section),
	CloseSettings,
	ChangeSettings(Box<Settings>),
	OpenPicker(Option<settings::Picker>),
	SetStatus(Status),
	RecordTest,
	PlayTest,
	StopTest,
	/// Wait for a key, and use it for this.
	ChooseKey(Option<KeyAction>),
	RemoveKey(KeyAction),
	/// Let the desktop ask for the ones that work in other windows.
	ChangeDesktopKeys,
	TestSpeakers,
	TestCamera(bool),
	TestNotification,
	TestSound(SoundEvent),
	PickSound(SoundEvent),
	/// Whether the desktop starts Fluster after logging in.
	StartWithDesktop(bool),
	/// Join this channel whenever Fluster starts.
	JoinAtStart(Option<Id>),
	/// Where the token is.
	KeepLogin {
		in_wallet: bool,
	},
	Bots(BotAction),

	/// Show the threads of this channel, or hide them.
	ToggleThreads(Id),
	/// Start one, about a message if there is one.
	NewThread(Id, Option<Id>),
	CreateThread,
	/// Join a thread, or leave it.
	JoinThread(Id, bool),
	LoadOldThreads,
	/// Show or hide what people write in a voice channel.
	ToggleVoiceChat,

	OpenSearch,
	CloseSearch,
	SubmitSearch,
	SearchOnlyHere(bool),
	SearchPage(u32),
	/// Go to a message that can be anywhere.
	OpenMessage(Id, Id),

	/// Show a voice channel, and join it if we aren't in a call yet.
	OpenVoice(Id),
	JoinVoice(Id),
	/// Call everyone in this conversation.
	StartCall(Id),
	/// Join the call in this conversation, whether it's ringing or not.
	Answer(Id),
	Decline(Id),
	LeaveCall,
	ToggleMute,
	ToggleDeaf,
	ToggleCamera,
	ToggleScreen,
	/// Ask what the others should hear, before the desktop asks what they should see.
	OpenShare,
	CloseShare,
	StartSharing,
	/// Start or stop to look at someone's screen.
	Watch(StreamId),
	/// Cover the whole screen with it, or stop that.
	Fullscreen(Option<StreamId>),
	/// Show only this picture, or all of them again.
	FocusTile(StreamId),

	LoadOlder,
	/// Only when looking at a place in the history.
	ShowNewer,
	Reload,
	JumpToLatest,
	MarkRead,
	Reply(Id),
	Edit(Id),
	AskToDelete(Id),
	Delete(Id),
	React(Id, Emoji),
	/// Pin a message, or take it down again.
	Pin(Id, bool),
	/// This message and what came after it.
	MarkUnread(Id),
	RevealSpoilers(Id),
	/// Also the ones that aren't drawn on their own.
	DrawDiagrams(Id),

	/// These places of a member list are on the screen.
	WatchMembers(Option<WatchedMembers>),
	/// Show or hide the list of members.
	ToggleMembers,
	/// Show or hide the details about the connection of the call.
	ToggleConnection,
	ToggleFormats,
	Format(Format),
	Submit,
	PickFiles,
	RemoveFile(usize),
	CancelCompose,
	Typed,
	RetrySending(String),
	DiscardUnsent(String),
}

/// The community, the channel, and the places in its list. The ends belong to them.
type WatchedMembers = (Id, Id, Vec<(u32, u32)>);

#[derive(Default)]
pub struct ChatState {
	pub connection: Connection,
	/// How long the chat server took to answer the last time.
	pub ping: Option<Duration>,
	/// Whether the details about the connection of the call are shown.
	show_connection: bool,
	/// What the server keeps us up to date about.
	watched_members: Option<WatchedMembers>,
	/// Whether files are above the window, that could be dropped.
	pub is_dragging: bool,
	/// A key for one of them was pressed.
	pub format: Option<Format>,
	/// Base URLs of the server.
	pub media: String,
	pub webapp: String,

	guild: Option<Id>,
	pub channel: Option<Id>,
	/// Where to go back to in each community, and in the direct messages.
	last_channels: HashMap<Option<Id>, Id>,
	/// What was typed but not sent.
	drafts: HashMap<Id, String>,
	files: HashMap<Id, Vec<Upload>>,
	pub max_file_size: Option<u64>,

	reply_to: Option<Id>,
	editing: Option<Id>,
	confirm_delete: Option<Id>,
	confirm_sign_out: bool,
	revealed: HashSet<Id>,
	drawn_diagrams: HashSet<Id>,
	toast: Option<(String, Instant)>,
	last_typing: Option<Instant>,
	/// Members that the gateway was already asked about.
	requested_members: HashSet<(Id, Id)>,
	/// Channels that the desktop shows a notification for.
	notified: HashSet<Id>,

	threads: Option<threads::Threads>,
	focus_thread: bool,

	search: Option<search::Search>,
	/// Counts the searches.
	last_search: u64,
	focus_search: bool,

	pub settings: Settings,
	/// They are written to the disk once the mouse button is up, and not for every step of a slider.
	are_settings_unsaved: bool,
	pub settings_page: Option<SettingsPage>,
	pub bots: Bots,

	/// Whether the key for push to talk is held.
	pub talk_key: TalkKey,
	/// The same for the one that keeps us quiet.
	pub hush_key: TalkKey,
	/// Only there if the desktop was asked for some.
	pub desktop_keys: Option<DesktopKeys>,
	last_press: Option<(KeyAction, KeySource, Instant)>,

	pub calls: Calls,
	engine: Option<Engine>,
	focused_tile: Option<StreamId>,
	/// What covers the whole screen.
	pub fullscreen: Option<StreamId>,
	/// The dialog about what the others hear, with the programs to choose from.
	pub share: Option<Programs>,
	/// The menu after a right click on someone or something.
	pub menu: Option<menu::Menu>,
	/// What was selected when it opened. The first click in it takes the selection away.
	pub menu_text: String,
	/// The picture that was clicked, if it was one.
	pub menu_picture: Option<viewer::Source>,
	/// Someone wants this channel to be unread, although they're looking at it.
	pub kept_unread: Option<Id>,
	/// Move the cursor to the text field in the menu.
	focus_menu: bool,
	/// The dialog that changes a channel.
	pub editor: Option<edit_channel::Editor>,
	/// Enter was pressed in the text field of one of them.
	pub submit_menu: bool,
	/// What is next to the open channel.
	side: Option<Side>,
	library: files::Library,
	/// Whether the files of the open channel are on the screen, and the channel whose folder is in the text field.
	is_files_shown: bool,
	path_channel: Option<Id>,
	viewer: Option<viewer::Viewer>,
	/// Counts what was opened.
	last_look: u64,
	pub transfers: Vec<Transfer>,
	show_transfers: bool,
	inbox: inbox::Inbox,
	pub switcher: Option<switcher::Switcher>,
	/// When we last poked someone, and when we last heard someone's poke.
	sent_pokes: HashMap<Id, Instant>,
	heard_pokes: HashMap<Id, Instant>,
	/// What can be heard right now, except for calls.
	playing: Vec<(SoundEvent, Player)>,
	/// The person told the desktop that they don't want to be disturbed.
	pub is_desktop_quiet: bool,
	/// Whether the desktop keeps the token, and what went wrong if it should but doesn't.
	pub login_place: Option<(bool, Option<String>)>,
	/// Answers from notifications that are still on their way.
	quick_replies: HashSet<String>,
	/// What to do once the channel is there, and when we started to wait for it.
	open_at_start: Option<(Id, Instant)>,
	join_at_start: Option<(Id, Instant)>,
	/// Where the mouse is, and since when.
	mouse: Option<(Vec2, Instant)>,
	ringtone: Option<Player>,
	/// The conversation whose call we were told about.
	ringing: Option<Id>,

	pub composer_key: Option<WidgetKeyHash>,
	pub invite_key: Option<WidgetKeyHash>,
	pub search_key: Option<WidgetKeyHash>,
	pub thread_key: Option<WidgetKeyHash>,
	pub submit_search: bool,
	pub submit_path: bool,
	pub cancel_search: bool,
	pub submit: bool,
	pub submit_invite: bool,
	pub submit_thread: bool,
	/// Enter was pressed in a text field of the settings.
	pub submit_setting: bool,
	pub cancel: bool,
	pub edit_last: bool,
	pub typed: bool,
	/// Put this into the composer and move the cursor there.
	compose: Option<String>,
	/// Another channel was opened just now.
	is_newly_open: bool,

	/// Changes to start over at the bottom of the message list.
	generation: u64,
	list: RefCell<messages::ListState>,
}

/// Everything that is needed to draw something.
pub struct View<'a> {
	pub theme: &'a Theme,
	pub store: &'a Store,
	pub chat: &'a ChatState,
	pub images: &'a Images,
	pub videos: &'a Videos,
	pub is_window_focused: bool,
	actions: RefCell<Vec<Action>>,
}

impl<'a> View<'a> {
	fn act(&self, action: Action) {
		self.actions.borrow_mut().push(action);
	}

	/// Ask for this part of the member list, unless we already did.
	fn act_if_new_members(&self, guild: Id, channel: Id, ranges: Vec<(u32, u32)>) {
		let watched = Some((guild, channel, ranges));
		if self.chat.watched_members != watched {
			self.act(Action::WatchMembers(watched));
		}
	}

	/// The list of threads next to a channel, and that channel. A forum shows its own in the middle.
	fn shown_threads(&self) -> Option<(&'a threads::Threads, &'a Channel)> {
		let threads = self.chat.threads.as_ref()?;
		let parent = self.store.channel(threads.parent)?;
		(self.chat.channel != Some(parent.id) || !parent.is_forum()).then_some((threads, parent))
	}

	/// What is really next to the open channel. Something else can be in front of it.
	fn shown_side(&self) -> Option<Side> {
		let channel = self.chat.channel.and_then(|id| self.store.channel(id))?;
		self.chat.side.filter(|side| {
			let is_there = match side {
				// Only channels of communities have any.
				Side::Details => channel.guild_id.is_some(),
				Side::Files => channel.has_messages(),
			};
			is_there && self.chat.search.is_none() && self.shown_threads().is_none()
		})
	}

	fn names(&self) -> StoreNames<'a> {
		StoreNames {
			store: self.store,
			guild: self.chat.guild,
		}
	}
}

pub fn chat(state: &mut SceneState, ui: &mut UiContext) -> WidgetReaction {
	state.chat.start_frame(&state.store, ui);

	let view = View {
		theme: &state.theme,
		store: &state.store,
		chat: &state.chat,
		images: &state.images,
		videos: &state.videos,
		is_window_focused: state.window.has_focus(),
		actions: RefCell::new(Vec::new()),
	};

	let mut composer = None;
	let mut search_input = None;
	let mut thread_input = None;
	let mut is_files_shown = false;
	let window_frame = (ui.build_widget(wk!()))
		.color(view.theme.background_secondary)
		.size_fill()
		.flex_row(0.0)
		.build();
	{
		let guilds = sidebar::guild_list(&view, ui);
		ui.add_child(window_frame, guilds);
	}
	if let Some(page) = &view.chat.settings_page {
		let settings = settings::settings(&view, ui, page);
		ui.add_child(window_frame, settings);
	} else {
		let channels = sidebar::channel_list(&view, ui);
		ui.add_child(window_frame, channels);

		let main = (ui.build_widget(wk!()))
			.color(view.theme.background_secondary_lighter)
			.size_fill()
			.flex_col(0.0)
			.clip_content()
			.build();
		{
			banners(&view, ui, main.id());
			if let Some(incoming) = voice::incoming(&view, ui) {
				ui.add_child(main, incoming);
			}
			match view.chat.channel.and_then(|id| view.store.channel(id)) {
				Some(channel) if channel.is_voice() => {
					let header = messages::header(&view, ui, channel);
					ui.add_child(main, header);
					let stage = voice::stage(&view, ui, channel, FILL);
					ui.add_child(main, stage);
				}
				Some(channel) if channel.is_forum() => {
					let header = messages::header(&view, ui, channel);
					ui.add_child(main, header);
					let list = threads::forum(&view, ui, channel);
					ui.add_child(main, list);
				}
				Some(channel) => {
					let header = messages::header(&view, ui, channel);
					ui.add_child(main, header);
					if let Some(strip) = voice::strip(&view, ui, channel).or_else(|| voice::elsewhere(&view, ui)) {
						ui.add_child(main, strip);
					}
					let list = messages::message_list(&view, ui, channel);
					ui.add_child(main, list);
					let (footer, input) = composer::composer(&view, ui, channel);
					ui.add_child(main, footer);
					composer = Some(input);
				}
				None => {
					let home = home::home(&view, ui);
					ui.add_child(main, home);
				}
			}
		}
		ui.add_child(window_frame, main);

		if let Some(search) = &view.chat.search {
			let panel = search::panel(&view, ui, search);
			ui.add_child(window_frame, panel);
			search_input = ui.widgets.get_id_from_key_hash(search_key().hash());
		} else if let Some((threads, parent)) = view.shown_threads() {
			let panel = threads::panel(&view, ui, threads, parent);
			ui.add_child(window_frame, panel);
			thread_input = ui.widgets.get_id_from_key_hash(thread_key().hash());
		} else if let Some(side) = view.shown_side()
			&& let Some(channel) = view.chat.channel.and_then(|id| view.store.channel(id))
		{
			let panel = match side {
				Side::Details => details::panel(&view, ui, channel),
				Side::Files => files::panel(&view, ui, channel),
			};
			is_files_shown = side == Side::Files;
			ui.add_child(window_frame, panel);
		} else if let Some(channel) = view.chat.channel.and_then(|id| view.store.channel(id))
			&& channel.is_voice()
			&& view.chat.shows_messages(channel)
		{
			let (panel, input) = voice::chat_panel(&view, ui, channel);
			ui.add_child(window_frame, panel);
			composer = Some(input);
		} else if view.chat.settings.show_members
			&& let Some(guild) = view.chat.guild.and_then(|id| view.store.guild(id))
			&& let Some(channel) = view.chat.channel.and_then(|id| view.store.channel(id))
			// There, it would show people who have nothing to do with the thread.
			&& !channel.is_thread()
		{
			let panel = members::panel(&view, ui, guild, channel.id);
			ui.add_child(window_frame, panel);
		}
	}

	let root = ui.build_widget(wk!()).size_fill().build();
	let column = ui.build_widget(wk!()).size_fill().flex_col(0.0).build();
	ui.add_child(column, window_frame);
	if view.chat.settings.show_status_bar {
		let bar = status::bar(&view, ui);
		ui.add_child(column, bar);
	}
	ui.add_child(root, column);
	if view.chat.show_transfers {
		let list = status::transfers(&view, ui);
		ui.add_child(root, list);
	}
	if view.chat.inbox.is_open {
		let inbox = inbox::overlay(&view, ui);
		ui.add_child(root, inbox);
	}
	if let Some(stream) = &view.chat.fullscreen {
		let cover = voice::fullscreen(&view, ui, stream);
		ui.add_child(root, cover);
	}

	if let Some(programs) = &view.chat.share {
		let dialog = share::dialog(&view, ui, programs);
		ui.add_child(root, dialog);
	}

	if let Some(editor) = &view.chat.editor
		&& let Some(channel) = view.store.channel(editor.channel)
	{
		let dialog = edit_channel::dialog(&view, ui, editor, channel);
		ui.add_child(root, dialog);
	}

	files::dialogs(&view, ui, root.id());
	if let Some(viewer) = &view.chat.viewer {
		let overlay = viewer::overlay(&view, ui, viewer);
		ui.add_child(root, overlay);
	}
	if let Some(switcher) = &view.chat.switcher {
		let overlay = switcher::overlay(&view, ui, switcher);
		ui.add_child(root, overlay);
	}

	if let Some(menu) = &view.chat.menu {
		let menu = menu::menu(&view, ui, menu);
		ui.add_child(root, menu);
	}

	let actions = view.actions.into_inner();
	let SceneState { store, chat, net, .. } = state;
	// Keys only count once.
	chat.submit = false;
	chat.submit_invite = false;
	chat.submit_thread = false;
	chat.submit_setting = false;
	chat.submit_menu = false;
	chat.submit_search = false;
	chat.submit_path = false;
	chat.cancel_search = false;
	chat.cancel = false;
	chat.edit_last = false;
	chat.typed = false;
	chat.format = None;
	if composer.is_none() && chat.channel.is_some() && chat.compose.is_none() {
		// Something else has its place now. What was typed waits until it's back.
		chat.compose = chat.composer_text(ui).map(str::to_owned);
	}
	chat.composer_key = composer.map(|(key, _)| key.hash());
	if let (Some((_, id)), Some(text)) = (composer, &chat.compose) {
		ui.focus_on(Some(id));
		// Like typing it, so that the cursor ends up behind it. The cursor can still be somewhere in the old text, so
		// just putting another one there isn't enough.
		ui.on_text_input_action(TextInputAction::SelectAll, false, "", None);
		match text.is_empty() {
			true => ui.on_text_input_action(TextInputAction::DeleteLeftChar, false, "", None),
			false => ui.on_text_input_action(TextInputAction::Commit, false, text, None),
		};
		let is_voice = (chat.channel.and_then(|id| store.channel(id))).is_some_and(Channel::is_voice);
		if chat.is_newly_open && is_voice && text.is_empty() {
			// In a call, keys are for other things until someone wants to write.
			ui.focus_on(None);
		}
		chat.is_newly_open = false;
		chat.compose = None;
	}
	if chat.focus_search && search_input.is_some() {
		ui.focus_on(search_input);
		chat.focus_search = false;
	}
	if chat.focus_thread && thread_input.is_some() {
		ui.focus_on(thread_input);
		chat.focus_thread = false;
	}
	if std::mem::take(&mut chat.focus_menu) {
		// What was typed there the last time was for someone else.
		set_text_input(ui, menu::menu_input_key(), "");
		ui.focus_on(ui.widgets.get_id_from_key_hash(menu::menu_input_key().hash()));
	}
	chat.is_files_shown = is_files_shown;
	if is_files_shown && chat.path_channel != chat.channel {
		chat.path_channel = chat.channel;
		chat.show_path();
		ui.request_next_frame();
	} else if !is_files_shown {
		chat.path_channel = None;
	} else {
		chat.fill_path(ui);
	}
	chat.fill_file_dialog(ui);
	if let Some(switcher) = &mut chat.switcher {
		switcher.submit = false;
		if std::mem::take(&mut switcher.is_new) {
			set_text_input(ui, switcher_key(), "");
			ui.focus_on(ui.widgets.get_id_from_key_hash(switcher_key().hash()));
		}
	}
	if let Some(editor) = &mut chat.editor
		&& std::mem::take(&mut editor.is_new)
		&& let Some(channel) = store.channel(editor.channel)
	{
		set_text_input(
			ui,
			edit_channel::name_key(),
			channel.name.as_deref().unwrap_or_default(),
		);
		set_text_input(
			ui,
			edit_channel::topic_key(),
			channel.topic.as_deref().unwrap_or_default(),
		);
		// Whoever wants another name can type it right away.
		let key = edit_channel::name_key().hash();
		ui.focus_on(ui.widgets.get_id_from_key_hash(key));
		ui.select_input_text(key, 0..channel.name.as_deref().unwrap_or_default().len());
	}

	if !actions.is_empty() {
		state.settle_frames = super::super::SETTLE_FRAMES;
		ui.request_next_frame();
	}
	for action in actions {
		chat.act(action, store, net, ui);
	}
	chat.load_what_is_shown(store, net);
	for url in state.images.take_wanted() {
		match viewer::is_page(&url) {
			true => chat.draw_page(&url, net),
			false => net.send(Command::FetchImage(url)),
		}
	}

	root
}

/// Bad news goes above everything else.
fn banners(view: &View, ui: &mut UiContext, main: WidgetId) {
	let theme = view.theme;

	let connection = match view.chat.connection {
		Connection::Reconnecting => Some(t!("chat.reconnecting")),
		_ => None,
	};
	if let Some(text) = connection {
		let banner = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.pad_hv(SPACING_4, SPACING_1_5)
			.color(theme.accent_warning)
			.build();
		let tp = theme.tp_regular(FONT_SIZE_SM).color(0x000000ff);
		let text = ui.label(wk!(), &text, &tp).center().build();
		ui.add_child(banner, text);
		ui.add_child(main, banner);
	}

	toast(view, ui, wk!(), main);
}

/// Something that is good to know for a moment.
fn toast(view: &View, ui: &mut UiContext, key: WidgetKey, parent: WidgetId) {
	let theme = view.theme;
	let toast = view.chat.toast.as_ref();
	let Some((text, _)) = toast.filter(|(_, until)| *until > Instant::now()) else {
		return;
	};
	let banner = (ui.build_widget(key))
		.size_wh(FILL, HUG_ROUND)
		.pad_hv(SPACING_4, SPACING_1_5)
		.color(theme.background_tertiary)
		.border(theme.brand_primary, Vec4::new(0.0, 0.0, 2.0, 0.0), Vec4::ZERO)
		.build();
	let tp = theme.tp_regular(FONT_SIZE_SM).multiline();
	let text = ui.label(wk!([key]), text, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(banner, text);
	ui.add_child(parent, banner);
}

impl ChatState {
	pub fn new(settings: Settings) -> Self {
		Self {
			settings,
			..Self::default()
		}
	}

	/// Leave places that are gone, for example after being removed from a community.
	fn start_frame(&mut self, store: &Store, ui: &UiContext) {
		if self.are_settings_unsaved && !ui.mouse().l_pressed.0 {
			self.save_settings();
		}
		if let Some(page) = &mut self.settings_page {
			page.start_frame(&self.settings);
		}

		if self.guild.is_some_and(|id| store.guild(id).is_none()) {
			self.guild = None;
			self.channel = None;
		}
		if self.channel.is_some_and(|id| store.channel(id).is_none()) {
			self.channel = None;
		}
		if (self.threads.as_ref()).is_some_and(|threads| store.channel(threads.parent).is_none()) {
			self.threads = None;
		}

		let mouse = ui.mouse().pos;
		if self.mouse.is_none_or(|(pos, _)| pos != mouse) {
			self.mouse = Some((mouse, Instant::now()));
		}
		let watching = self.calls.current.as_ref().map(|call| &call.watching);
		if (self.fullscreen.as_ref()).is_some_and(|stream| !watching.is_some_and(|all| all.contains(stream))) {
			self.fullscreen = None;
		}
		if self.calls.current.is_none() {
			self.share = None;
		}
		self.tidy_up();
		self.editor.take_if(|editor| store.channel(editor.channel).is_none());
	}

	/// Let go of what is over. This also has to happen while there's no window.
	pub fn tidy_up(&mut self) {
		self.playing.retain(|(_, player)| !player.is_over());
	}

	/// Play the sound for this, if there is one. The same one isn't played on top of itself.
	fn play(&mut self, event: SoundEvent, net: &NetHandle) {
		if self
			.playing
			.iter()
			.any(|(other, player)| *other == event && !player.is_over())
		{
			return;
		}
		if let Some(samples) = sounds::samples(event, &self.settings.sounds) {
			self.play_samples(event, samples, net);
		}
	}

	fn play_samples(&mut self, event: SoundEvent, samples: sounds::Samples, net: &NetHandle) {
		self.playing.retain(|(other, _)| *other != event);
		match Player::start(&self.settings.sound, samples, false) {
			Ok(player) => {
				net.send(Command::TickIn(player.lasts().unwrap_or_default()));
				self.playing.push((event, player));
			}
			Err(e) => tracing::warn!("Cannot play a sound: {e}"),
		}
	}

	pub fn on_sound_picked(&mut self, event: SoundEvent, result: Result<SoundFile, String>, net: &NetHandle) {
		match result {
			Ok(file) => {
				let mut settings = self.settings.clone();
				settings.sounds.change(event, |sound| sound.file = Some(file));
				self.change_settings(settings);
				self.play(event, net);
			}
			Err(e) => self.show_toast(t!("sounds.unreadable", error => e).into_owned(), net),
		}
	}

	/// We're online for the first time.
	pub fn start(&mut self, store: &mut Store, net: &NetHandle, ui: &mut UiContext) {
		let start = &self.settings.start;
		let now = Instant::now();
		self.open_at_start = (start.last_channel.filter(|_| start.restore_channel)).map(|channel| (channel, now));
		self.join_at_start = start.join.map(|channel| (channel, now));
		if start.join.is_some() {
			self.calls.start_with(start.is_muted, start.is_deaf);
		}
		self.go_on_with_start(store, net, ui);
	}

	/// Do what was wanted for the start as soon as it's possible.
	pub fn go_on_with_start(&mut self, store: &mut Store, net: &NetHandle, ui: &mut UiContext) {
		for wanted in [&mut self.open_at_start, &mut self.join_at_start] {
			wanted.take_if(|(_, since)| since.elapsed() > START_PATIENCE);
		}
		// Whoever went somewhere else in the meantime wants to be there.
		self.open_at_start.take_if(|_| self.channel.is_some());
		if let Some((channel, _)) = self
			.open_at_start
			.take_if(|(channel, _)| store.channel(*channel).is_some())
		{
			self.open_channel(channel, store, ui);
			if let Some(guild) = self.guild {
				net.send(Command::Subscribe(guild));
			}
		}
		self.join_at_start.take_if(|_| self.calls.current.is_some());
		if let Some((channel, _)) = self
			.join_at_start
			.take_if(|(channel, _)| store.channel(*channel).is_some())
		{
			let action = match self.channel.is_some() || self.open_at_start.is_some() {
				true => Action::JoinVoice(channel),
				false => Action::OpenVoice(channel),
			};
			self.act(action, store, net, ui);
		}
	}

	/// Someone who closes the window for the first time may think that this was the end.
	pub fn explain_tray(&mut self, net: &NetHandle) {
		if !self.settings.start.knows_tray {
			self.settings.start.knows_tray = true;
			self.are_settings_unsaved = true;
			net.send(Command::Notify(Notification {
				// No channel has this number, so clicking on it only brings the window back.
				channel: Id(0),
				title: t!("tray.still_here").into_owned(),
				body: t!("tray.still_here_about").into_owned(),
				message: None,
				picture: None,
				kind: NotificationKind::Info,
			}));
		}
	}

	/// Whether the mouse only is in the way of a picture that covers everything.
	pub fn is_mouse_idle(&self) -> bool {
		self.fullscreen.is_some() && self.mouse.is_some_and(|(_, since)| since.elapsed() > HIDE_MOUSE_AFTER)
	}

	/// Where moving pictures come from: the current call, and the settings page.
	pub fn frames(&self) -> Vec<&Frames> {
		let call = self.engine.as_ref().map(|engine| &engine.frames);
		let test = (self.settings_page.as_ref())
			.and_then(|page| page.camera_test.as_ref())
			.map(|test| &test.frames);
		call.into_iter().chain(test).chain(self.viewer_frames()).collect()
	}

	pub fn change_settings(&mut self, settings: Settings) {
		let now = &self.settings;
		let is_for_calls = (settings.sound != now.sound || settings.camera != now.camera)
			|| settings.screen != now.screen
			|| settings.wanted_sound() != now.wanted_sound()
			|| settings.people != now.people
			|| settings.sounds != now.sounds;
		if is_for_calls && let Some(engine) = &self.engine {
			engine.send(VoiceCommand::Change(Box::new(settings.clone())));
		}
		self.settings = settings;
		self.are_settings_unsaved = true;
	}

	/// Tell the other thread how files should go back and forth.
	pub fn send_transfer_settings(&self, net: &NetHandle) {
		let settings = self.settings.transfers.clone();
		net.send(Command::Transfer(TransferCommand::Settings(settings)));
	}

	/// What the next key is going to be for.
	pub fn choosing_key(&self) -> Option<KeyAction> {
		self.settings_page.as_ref()?.choosing_key
	}

	/// What the desktop calls the key for this.
	pub fn desktop_key_name(&self, action: KeyAction) -> Option<&str> {
		match &self.desktop_keys {
			Some(DesktopKeys::Ready(names)) => names.get(&action).map(String::as_str),
			_ => None,
		}
	}

	/// What the key for push to talk is called. If there's only one from the desktop, it's that one.
	fn talk_key_name(&self) -> Option<String> {
		let ours = self.settings.sound.talk_key.as_deref().map(keys::describe);
		ours.or_else(|| self.desktop_key_name(KeyAction::Talk).map(str::to_owned))
	}

	/// This is the key that everyone was waiting for. Without a name, the old one stays.
	pub fn choose_key(&mut self, name: Option<String>) {
		let action = (self.settings_page.as_mut()).and_then(|page| page.choosing_key.take());
		if let Some(action) = action
			&& name.is_some()
		{
			self.set_key(action, name);
		}
	}

	fn set_key(&mut self, action: KeyAction, name: Option<String>) {
		let mut settings = self.settings.clone();
		settings.set_key(action, name);
		self.change_settings(settings);
	}

	/// Ask the desktop to watch the keys too, if that's wanted.
	pub fn listen_for_keys(&mut self, net: &NetHandle) {
		let wish = |action| Some((action, keys::for_desktop(self.settings.key(action)?)?));
		let wanted = (self.settings.keys.everywhere).then(|| ListenForKeys {
			talk_key: self.talk_key.clone(),
			hush_key: self.hush_key.clone(),
			wishes: KeyAction::ALL.into_iter().filter_map(wish).collect(),
		});
		self.desktop_keys = None;
		net.send(Command::ListenForKeys(wanted));
	}

	/// Do what a key is for. Outside of calls nobody would see that something changed, so most of them do nothing then.
	/// Returns whether it was really pressed, and not only seen twice.
	pub fn use_key(
		&mut self,
		action: KeyAction,
		source: KeySource,
		store: &mut Store,
		net: &NetHandle,
		ui: &mut UiContext,
	) -> bool {
		if (action.is_for_calls() && self.calls.current.is_none()) || self.choosing_key().is_some() {
			return false;
		}
		let now = Instant::now();
		let last = self.last_press.replace((action, source, now));
		if last.is_some_and(|(what, who, when)| what == action && who != source && now - when < SAME_PRESS) {
			return false;
		}
		self.switch(action, store, net, ui);
		true
	}

	/// The same without a key, for example from the tray.
	pub fn switch(&mut self, action: KeyAction, store: &mut Store, net: &NetHandle, ui: &mut UiContext) {
		let action = match action {
			// Those are watched elsewhere, because it matters when they're released.
			KeyAction::Talk | KeyAction::Hush => return,
			// Only the window knows what to do.
			KeyAction::Window => return,
			KeyAction::Switcher => {
				self.toggle_switcher(ui);
				return;
			}
			KeyAction::NextUnread | KeyAction::PreviousUnread => {
				if let Some(channel) = self.next_unread(store, action == KeyAction::NextUnread) {
					self.go_to(channel, store, net, ui);
				}
				return;
			}
			KeyAction::Mute => Action::ToggleMute,
			KeyAction::Deafen => Action::ToggleDeaf,
			KeyAction::Camera => Action::ToggleCamera,
			KeyAction::Screen => Action::ToggleScreen,
			KeyAction::Leave => Action::LeaveCall,
		};
		self.act(action, store, net, ui);
	}

	pub fn toggle_switcher(&mut self, ui: &mut UiContext) {
		let is_open = self.switcher.is_some();
		if is_open {
			ui.focus_on(None);
		} else {
			self.menu = None;
		}
		self.switcher = (!is_open).then(|| switcher::Switcher {
			is_new: true,
			..Default::default()
		});
		ui.request_next_frame();
	}

	/// Go up and down in the list of the switcher.
	pub fn move_in_switcher(&mut self, is_down: bool) {
		if let Some(switcher) = &mut self.switcher {
			// The end of the list is only known where it's drawn.
			switcher.chosen = match is_down {
				true => switcher.chosen + 1,
				false => switcher.chosen.saturating_sub(1),
			};
		}
	}

	/// The next channel with something new, from top to bottom and then from the start again.
	fn next_unread(&self, store: &Store, is_forward: bool) -> Option<Id> {
		let mut channels = sidebar::all_channels(store);
		if !is_forward {
			channels.reverse();
		}
		let here = channels.iter().position(|channel| self.channel == Some(channel.id));
		// The one that is open comes last, or never.
		channels.rotate_left(here.map_or(0, |here| here + 1));
		(channels.into_iter())
			.filter(|channel| channel.has_messages() && self.channel != Some(channel.id))
			.find(|channel| store.is_unread(channel))
			.map(|channel| channel.id)
	}

	/// Open a channel that can be in another community.
	fn go_to(&mut self, channel: Id, store: &mut Store, net: &NetHandle, ui: &UiContext) {
		let old = self.guild;
		self.open_channel(channel, store, ui);
		if let Some(guild) = self.guild.filter(|guild| old != Some(*guild)) {
			net.send(Command::Subscribe(guild));
		}
	}

	pub fn save_settings(&mut self) {
		if std::mem::take(&mut self.are_settings_unsaved) {
			self.settings.save();
		}
	}

	fn carry_out(&mut self, effects: Vec<Effect>, net: &NetHandle) {
		for effect in effects {
			match effect {
				Effect::Send(command) => net.send(command),
				Effect::Connect(session, grant) => {
					// The camera can only be used once.
					if let Some(page) = &mut self.settings_page {
						page.camera_test = None;
					}
					let (is_muted, is_deaf) = (self.calls.is_muted(), self.calls.is_deaf());
					let (settings, events) = (self.settings.clone(), net.event_sender());
					let keys = (self.talk_key.clone(), self.hush_key.clone());
					let engine = Engine::start(session, grant, is_muted, is_deaf, settings, keys, events);
					self.engine = Some(engine);
				}
				Effect::HangUp => {
					self.engine = None;
					self.focused_tile = None;
				}
				Effect::Engine(command) => {
					if let Some(engine) = &self.engine {
						engine.send(command);
					}
				}
				Effect::Problem(problem) => self.show_toast(voice::explain(problem), net),
			}
		}
	}

	pub fn on_voice(&mut self, session: u64, event: VoiceEvent, net: &NetHandle) {
		let effects = self.calls.on_voice(session, event);
		self.carry_out(effects, net);
	}

	fn leave_call(&mut self, store: &Store, net: &NetHandle) {
		let Some(call) = &self.calls.current else { return };
		// Nobody has to answer if there's nobody left to talk to.
		let others =
			(store.in_voice(call.channel).iter()).any(|state| Some(&state.connection_id) != call.connection.as_ref());
		let ringing = match others {
			true => Vec::new(),
			false => (store.ringing(call.channel).iter().copied())
				.filter(|user| *user != store.me.id)
				.collect(),
		};
		let effects = self.calls.leave(&ringing);
		self.carry_out(effects, net);
	}

	/// The window is about to close.
	pub fn quit(&mut self, store: &Store, net: &NetHandle) {
		self.save_settings();
		if self.calls.current.is_some() {
			self.leave_call(store, net);
			// Say goodbye before everything stops. The others would see us in there for a while otherwise.
			std::thread::sleep(Duration::from_millis(400));
		}
	}

	/// The store took in an update.
	pub fn after_update(&mut self, store: &Store, net: &NetHandle) {
		let ringing = (store.incoming_call()).filter(|channel| !self.calls.is_in(*channel));
		if ringing == self.ringing {
			return;
		}
		self.ringtone = None;
		if let Some(channel) = self.ringing.take() {
			net.send(Command::CloseNotification(channel));
		}
		if let Some(channel) = ringing.and_then(|id| store.channel(id))
			&& !store.is_busy()
		{
			if !self.is_desktop_quiet
				&& let Some(samples) = sounds::samples(SoundEvent::Call, &self.settings.sounds)
			{
				self.ringtone = (Player::start(&self.settings.sound, samples, true))
					.inspect_err(|e| tracing::warn!("Cannot ring: {e}"))
					.ok();
			}
			net.send(Command::Notify(Notification {
				channel: channel.id,
				title: store.channel_name(channel),
				body: t!("call.calls_you").into_owned(),
				message: None,
				picture: (channel.recipients.first()).and_then(|user| self.picture_of(user.id, store)),
				kind: NotificationKind::Call,
			}));
		}
		self.ringing = ringing;
	}

	/// Whether the messages of the open channel are on the screen. In voice channels, they share their place.
	fn shows_messages(&self, channel: &Channel) -> bool {
		channel.is_text()
			|| (channel.is_voice()
				&& self.settings.show_voice_chat
				&& self.search.is_none()
				&& self.threads.is_none()
				&& self.side.is_none())
	}

	/// Whether there is a text field in front of the page.
	pub fn has_menu_input(&self) -> bool {
		self.editor.is_some()
			|| self.library.dialog.is_some()
			|| self.menu.is_some_and(|menu| menu.page == menu::Page::Poke)
	}

	/// Whether there's a dialog about files. Escape closes it.
	pub fn close_file_dialog(&mut self, net: &NetHandle) -> bool {
		if self.library.dialog.take().is_some() {
			return true;
		}
		let has_doubles = self.library.has_doubles();
		if has_doubles {
			self.skip_doubles(net);
		}
		has_doubles
	}

	pub fn has_viewer(&self) -> bool {
		self.viewer.is_some()
	}

	/// Someone pokes us, unless it's an ordinary message or happens too often. Returns whether that was news enough.
	fn hear_poke(&mut self, message: &Message, store: &Store, net: &NetHandle) -> bool {
		let author = message.author.id;
		let is_private = (store.channel(message.channel_id)).is_some_and(|channel| channel.kind == channel_type::DM);
		let Some(text) = poke::read(&message.content).filter(|_| is_private && self.settings.notifications.pokes)
		else {
			return false;
		};
		let is_new = (self.heard_pokes.get(&author)).is_none_or(|last| last.elapsed() >= poke::PAUSE);
		if !is_new || !store.should_notify(message) {
			return false;
		}
		self.heard_pokes.insert(author, Instant::now());

		let title = t!("poke.received", name => store.user_name(None, author));
		if !self.is_desktop_quiet {
			self.play(SoundEvent::Poke, net);
		}
		let names = StoreNames { store, guild: None };
		let toast = match text.is_empty() {
			true => title.clone().into_owned(),
			false => format!("{title} {}", text::preview(text, &names)),
		};
		self.show_toast(toast, net);
		self.notified.insert(message.channel_id);
		net.send(Command::Notify(Notification {
			channel: message.channel_id,
			title: title.into_owned(),
			body: match self.settings.notifications.show_text {
				true => text::preview(text, &names),
				false => String::new(),
			},
			message: Some(message.id),
			picture: self.picture_of(author, store),
			kind: NotificationKind::Poke,
		}));
		true
	}

	/// For notifications.
	fn picture_of(&self, user: Id, store: &Store) -> Option<String> {
		let hash = store.users.get(&user)?.avatar.as_deref()?;
		Some(avatar_url(&self.media, user, hash))
	}

	/// There's a new link to one of our channels.
	pub fn on_invite(&mut self, code: &str, net: &NetHandle, ui: &mut UiContext) {
		let link = format!("{}/invite/{code}", self.webapp);
		let text = match ui.copy_to_clipboard(&link, false) {
			true => t!("invite.copied", link => link),
			false => link.into(),
		};
		self.show_toast(text.into_owned(), net);
	}

	/// Tell the desktop about a new message, unless the person is looking at it already.
	pub fn notify(&mut self, message: &Message, store: &Store, net: &NetHandle, is_window_focused: bool) {
		if self.hear_poke(message, store, net) {
			return;
		}
		let is_shown = self.settings_page.is_none()
			&& self.channel == Some(message.channel_id)
			&& (store.channel(message.channel_id)).is_some_and(|channel| self.shows_messages(channel));
		let is_seen = is_window_focused && is_shown && store.context.is_none();
		// A call that rings has its own notification.
		let is_ringing = message.kind == message_type::CALL && self.ringing == Some(message.channel_id);
		let wanted = &self.settings.notifications;
		let is_unwanted = !wanted.messages || (message.kind == message_type::PINNED && !wanted.pins);
		if is_seen || is_ringing || is_unwanted || !store.should_notify(message) {
			return;
		}
		let Some(channel) = store.channel(message.channel_id) else {
			return;
		};

		let author = match message.author.bot {
			true => message.author.display_name(),
			false => store.user_name(channel.guild_id, message.author.id),
		};
		let place = match channel.guild_id.and_then(|id| store.guild(id)) {
			Some(guild) => {
				let hash = if has_hash(channel.kind) { "#" } else { "" };
				Some(format!("{hash}{}, {}", store.channel_name(channel), guild.name))
			}
			None if channel.kind == channel_type::GROUP_DM => Some(store.channel_name(channel)),
			None => None,
		};
		let names = StoreNames {
			store,
			guild: channel.guild_id,
		};
		self.notified.insert(channel.id);
		net.send(Command::Notify(Notification {
			channel: channel.id,
			title: place.map_or_else(|| author.to_owned(), |place| format!("{author} ({place})")),
			body: match messages::is_written(message) {
				_ if !wanted.show_text => t!("notification.new_message").into_owned(),
				true => text::describe(message, &names),
				false => messages::system_text(message, author),
			},
			message: Some(message.id),
			picture: self.picture_of(message.author.id, store),
			kind: NotificationKind::Message {
				can_reply: channel.guild_id.is_none()
					|| store.is_allowed(channel, crate::net::types::permission::SEND_MESSAGES),
			},
		}));
		if !self.is_desktop_quiet {
			self.play(
				match channel.kind == channel_type::DM || store.is_named_in(message) {
					true => SoundEvent::Mention,
					false => SoundEvent::Message,
				},
				net,
			);
		}
	}

	/// Someone wrote an answer into a notification.
	fn reply_quickly(&mut self, channel: Id, message: Option<Id>, text: &str, store: &mut Store, net: &NetHandle) {
		let text = text.trim();
		let Some(place) = store.channel(channel).filter(|_| !text.is_empty()) else {
			return;
		};
		let pending = Pending {
			nonce: new_nonce(),
			content: text.to_owned(),
			// Between only two people, it's clear what this is about.
			reply_to: message.filter(|_| place.kind != channel_type::DM),
			..Pending::default()
		};
		send(&pending, channel, net);
		self.quick_replies.insert(pending.nonce.clone());
		store.open_log(channel).pending.push(pending);
	}

	/// Nobody sees it in the channel when an answer from a notification didn't arrive.
	pub fn on_sent(
		&mut self,
		channel: Id,
		nonce: &str,
		result: &Result<Box<Message>, String>,
		store: &Store,
		net: &NetHandle,
	) {
		if self.quick_replies.remove(nonce)
			&& let Err(e) = result
		{
			let name = store.channel(channel).map(|channel| store.channel_name(channel));
			net.send(Command::Notify(Notification {
				channel,
				title: t!("notification.not_sent", name => name.unwrap_or_default()).into_owned(),
				body: e.clone(),
				message: None,
				picture: None,
				kind: NotificationKind::Info,
			}));
		}
	}

	pub fn on_notification(
		&mut self,
		channel: Id,
		message: Option<Id>,
		action: NotificationAction,
		store: &mut Store,
		net: &NetHandle,
		ui: &mut UiContext,
	) {
		match action {
			NotificationAction::Open => self.go_to(channel, store, net, ui),
			NotificationAction::MarkRead => self.act(Action::MarkChannelRead(channel), store, net, ui),
			NotificationAction::Mute => {
				let hour = Quiet::For(Duration::from_secs(60 * 60));
				self.act(Action::MuteChannel(channel, hour), store, net, ui);
			}
			NotificationAction::Reply(text) => {
				self.reply_quickly(channel, message, &text, store, net);
				self.act(Action::MarkChannelRead(channel), store, net, ui);
			}
			NotificationAction::AnswerCall => self.act(Action::Answer(channel), store, net, ui),
			NotificationAction::DeclineCall => self.act(Action::Decline(channel), store, net, ui),
		}
	}

	/// The messages after the ones in the history arrived. Someone asked for them, so they don't wait.
	pub fn on_newer_messages(&mut self, store: &Store) {
		if let Some(context) = &store.context {
			self.list.borrow_mut().show_newer(&context.log);
		}
	}

	pub fn on_search_results(&mut self, id: u64, result: Result<SearchResults, String>) {
		if let Some(search) = self.search.as_mut().filter(|search| search.id == id) {
			search.result = Some(result);
		}
	}

	/// Files that the next message is going to have.
	pub fn add_files(&mut self, channel: Id, mut files: Vec<Upload>, net: &NetHandle) {
		if let Some(max) = self.max_file_size
			&& let Some(file) = files.iter().find(|file| file.size > max)
		{
			let max = text::file_size(max);
			self.show_toast(t!("chat.file_too_big", name => file.name, max => max).into_owned(), net);
			files.retain(|file| file.size <= self.max_file_size.unwrap_or(u64::MAX));
		}
		let chosen = self.files.entry(channel).or_default();
		chosen.append(&mut files);
		if chosen.len() > MAX_FILES {
			chosen.truncate(MAX_FILES);
			self.show_toast(t!("chat.too_many_files", max => MAX_FILES).into_owned(), net);
		}
	}

	fn open_threads(&mut self, parent: Id, about: Option<Id>, net: &NetHandle) {
		self.close_search(net);
		let threads = self.threads.take().filter(|threads| threads.parent == parent);
		let mut threads = threads.unwrap_or_else(|| threads::Threads::new(parent));
		threads.about = about;
		self.threads = Some(threads);
	}

	fn create_thread(&mut self, store: &Store, net: &NetHandle, ui: &UiContext) {
		let Some(threads) = &mut self.threads else { return };
		let name = self.thread_key.and_then(|key| ui.get_text_input_content(key));
		let name = name.unwrap_or_default().trim().to_owned();
		if let Some(parent) = store.channel(threads.parent)
			&& !name.is_empty()
			&& !threads.is_creating
		{
			threads.is_creating = true;
			net.send(Command::CreateThread {
				parent: Box::new(parent.clone()),
				message: threads.about,
				name,
			});
		}
	}

	pub fn on_thread_created(
		&mut self,
		result: Result<Box<Channel>, String>,
		store: &mut Store,
		net: &NetHandle,
		ui: &UiContext,
	) {
		if let Some(threads) = &mut self.threads {
			threads.is_creating = false;
		}
		match result {
			Ok(thread) => {
				// The name was used, and the thread has the place of the list now.
				self.threads = None;
				let id = thread.id;
				store.add_threads(self.guild, vec![*thread]);
				self.open_channel(id, store, ui);
			}
			Err(error) => self.show_toast(t!("threads.not_created", error => error).into_owned(), net),
		}
	}

	pub fn on_old_threads(&mut self, parent: Id, result: Result<(Vec<Channel>, bool), String>, store: &mut Store) {
		let result = result.map(|(threads, has_more)| {
			let oldest = threads
				.last()
				.and_then(|thread| thread.thread_metadata.as_ref()?.archive_timestamp);
			store.add_threads(store.channel(parent).and_then(|c| c.guild_id), threads);
			oldest.filter(|_| has_more)
		});
		if let Some(threads) = self.threads.as_mut().filter(|threads| threads.parent == parent) {
			threads.old = match result {
				Ok(before) => threads::Old::Loaded { before },
				Err(e) => threads::Old::Failed(e),
			};
		}
	}

	pub fn open_search(&mut self) {
		self.threads = None;
		self.search.get_or_insert_default();
		self.focus_search = true;
	}

	fn close_search(&mut self, net: &NetHandle) {
		if self.search.take().is_some() {
			net.send(Command::StopSearch);
		}
	}

	fn submit_search(&mut self, store: &Store, net: &NetHandle, ui: &UiContext) {
		let Some(search) = &mut self.search else { return };
		let input = self.search_key.and_then(|key| ui.get_text_input_content(key));
		let channel = self.channel.filter(|_| search.only_channel || self.guild.is_none());
		search.result = None;
		match search::make_query(input.unwrap_or_default(), store, self.guild, channel) {
			Ok(query) => search.query = query,
			Err(e) => {
				search.query = None;
				search.result = Some(Err(e));
			}
		}
		self.send_search(net);
	}

	fn send_search(&mut self, net: &NetHandle) {
		let Some(search) = &mut self.search else { return };
		self.last_search += 1;
		search.id = self.last_search;
		net.send(match &search.query {
			Some(query) => Command::Search {
				id: search.id,
				query: query.clone(),
			},
			None => Command::StopSearch,
		});
	}

	pub fn on_transfers(&mut self, transfers: Vec<Transfer>, net: &NetHandle) {
		let is_done = |transfer: &&Transfer| transfer.direction == Direction::Down && transfer.state == State::Done;
		let known: Vec<u64> = (self.transfers.iter().filter(is_done))
			.map(|transfer| transfer.id)
			.collect();
		let new = (transfers.iter().filter(is_done)).rfind(|transfer| !known.contains(&transfer.id));
		if let Some(path) = new.and_then(|transfer| transfer.path.as_ref()) {
			self.show_toast(t!("transfers.saved", path => path.display()).into_owned(), net);
		}
		self.transfers = transfers;
	}

	pub fn show_toast(&mut self, text: String, net: &NetHandle) {
		self.toast = Some((text, Instant::now() + TOAST_DURATION));
		net.send(Command::TickIn(TOAST_DURATION));
	}

	pub fn joined_community(&mut self, net: &NetHandle) {
		self.show_toast(t!("chat.joined").into_owned(), net);
	}

	/// Something about a message changed, so it may have another size now.
	fn forget_size(&self, message: Id) {
		self.list.borrow_mut().forget_size(message);
	}

	/// The store is about to take in this update.
	pub fn before_update(&mut self, update: &Update, store: &Store, net: &NetHandle) {
		let effects = self.calls.on_update(update);
		self.carry_out(effects, net);
		self.update_files(update, store);

		match update {
			// It was read somewhere else.
			Update::MessageAck(ack) => self.close_notification(ack.channel_id, net),
			Update::Ready(_) => {
				self.connection = Connection::Online;
				self.requested_members.clear();
				self.watched_members = None;
				self.library.forget();
				self.forget_inbox();
				// The new session doesn't know what the old one was subscribed to.
				if let Some(guild) = self.guild {
					net.send(Command::Subscribe(guild));
				}
			}
			Update::MessageSet(message) => self.forget_size(message.id),
			// A message has the same number as the thread that was started from it.
			Update::ChannelsSet(channels) => {
				for thread in channels.iter().filter(|c| c.is_thread()) {
					self.forget_size(thread.id);
				}
			}
			Update::ChannelDelete(channel) => self.forget_size(channel.id),
			Update::ReactionAdd { message_id, .. }
			| Update::ReactionRemove { message_id, .. }
			| Update::ReactionsClear { message_id, .. } => self.forget_size(*message_id),
			Update::Typing { channel_id, .. } if self.channel == Some(*channel_id) => {
				net.send(Command::TickIn(crate::store::TYPING_TIMEOUT));
			}
			_ => {}
		}
	}

	fn close_notification(&mut self, channel: Id, net: &NetHandle) {
		if self.notified.remove(&channel) {
			net.send(Command::CloseNotification(channel));
		}
	}

	pub fn open_channel(&mut self, channel: Id, store: &mut Store, ui: &UiContext) {
		self.close_settings();
		if self.channel == Some(channel) || store.channel(channel).is_none() {
			return;
		}
		self.leave_channel(store, ui);
		let new = store.channel(channel);
		let guild = new.and_then(|c| c.guild_id);
		let is_forum = new.is_some_and(Channel::is_forum);
		// The list stays while going from one thread to the next.
		let parent = new.filter(|c| c.is_thread()).and_then(|c| c.parent_id);
		(self.threads).take_if(|threads| threads.parent != channel && Some(threads.parent) != parent);
		if is_forum {
			self.threads.get_or_insert_with(|| threads::Threads::new(channel));
		}
		// What was found belongs to another place.
		if guild.is_none() || guild != self.guild {
			self.search = None;
		}
		self.guild = guild;
		self.channel = Some(channel);
		self.is_newly_open = true;
		self.last_channels.insert(guild, channel);
		if self.settings.start.last_channel.replace(channel) != Some(channel) {
			self.are_settings_unsaved = true;
		}
		self.compose = Some(self.drafts.remove(&channel).unwrap_or_default());
	}

	pub fn open_settings(&mut self, section: Section, net: &NetHandle, ui: &UiContext) {
		if self.settings_page.is_none() {
			// The composer goes away, and what was typed with it.
			self.compose = self.composer_text(ui).map(str::to_owned);
		}
		let page = self.settings_page.get_or_insert_default();
		page.section = section;
		page.starts_with_desktop = autostart::is_on();
		page.open_picker = None;
		page.stop_tests();
		if section == Section::Voice {
			// Something could have been plugged in since the last time.
			list_devices(net.event_sender());
		}
		if section == Section::Bots {
			self.bots.open(net);
		}
	}

	pub fn close_settings(&mut self) {
		self.settings_page = None;
	}

	fn test_camera(&mut self, net: &NetHandle) {
		let camera = self.settings.camera.clone();
		if let Some(page) = &mut self.settings_page {
			page.camera_problem = None;
			// The old one has to let go of the camera first.
			page.camera_test = None;
			page.camera_test = Some(CameraTest::start(camera, net.event_sender()));
		}
	}

	pub fn on_camera_test_failed(&mut self, error: &str) {
		if let Some(page) = &mut self.settings_page {
			page.camera_test = None;
			page.camera_problem = Some(t!("call.camera_failed", error => error).into_owned());
		}
	}

	fn leave_channel(&mut self, store: &mut Store, ui: &UiContext) {
		let Some(channel) = self.channel.take() else { return };
		// The text of an edit makes no sense as a draft.
		if self.editing.is_none()
			// While the settings are open, the text waits to be put back.
			&& let Some(text) = self.composer_text(ui).or(self.compose.as_deref())
			&& !text.trim().is_empty()
		{
			self.drafts.insert(channel, text.to_owned());
		}
		store.trim_log(channel);
		store.context = None;
		self.kept_unread = None;
		self.reply_to = None;
		self.editing = None;
		self.confirm_delete = None;
		self.last_typing = None;
		self.revealed.clear();
		self.drawn_diagrams.clear();
		self.generation += 1;
		self.list.take();
	}

	/// Put something like ** around the selected text, or where the cursor is.
	fn format_text(&self, format: Format, ui: &mut UiContext) {
		let Some(key) = self.composer_key else { return };
		let Some(input) = ui.get_text_input(key) else { return };
		let selection = input.editor.raw_selection().text_range();
		let change = format::apply(format, input.editor.raw_text(), selection);
		ui.focus_on(ui.widgets.get_id_from_key_hash(key));
		ui.select_input_text(key, change.replaced);
		ui.on_text_input_action(TextInputAction::Commit, false, &change.new, None);
		ui.select_input_text(key, change.selection);
	}

	/// Whether the cursor is in a block of code. Enter doesn't send it then.
	pub fn is_writing_code(&self, ui: &UiContext) -> bool {
		let Some(input) = self.composer_key.and_then(|key| ui.get_text_input(key)) else {
			return false;
		};
		let cursor = input.editor.raw_selection().focus().index();
		(input.editor.raw_text().get(..cursor)).is_some_and(format::is_in_code)
	}

	fn composer_text<'a>(&self, ui: &'a UiContext) -> Option<&'a str> {
		ui.get_text_input_content(self.composer_key?)
	}

	/// Load the messages of the open channel, and the members that wrote them.
	fn load_what_is_shown(&mut self, store: &mut Store, net: &NetHandle) {
		if store.is_ready
			&& let Some(threads) = &mut self.threads
			&& let threads::Old::Wanted { before } = threads.old
		{
			threads.old = threads::Old::Loading;
			net.send(Command::LoadOldThreads {
				parent: threads.parent,
				before,
			});
		}

		if store.is_ready {
			self.load_files(store, net);
			self.load_inbox(net);
		}

		let Some(channel) = self.channel else { return };
		if !store.is_ready || !store.channel(channel).is_some_and(|c| self.shows_messages(c)) {
			return;
		}

		let log = store.open_log(channel);
		if !log.loaded && !log.loading && log.error.is_none() {
			log.loading = true;
			net.send(Command::LoadMessages {
				channel,
				page: Page::Latest,
			});
		}

		if let Some(guild) = self.guild
			&& let Some(log) = store.shown_log(channel)
		{
			let mut users = store.unknown_members(guild, &log.messages);
			users.retain(|user| self.requested_members.insert((guild, *user)));
			if !users.is_empty() {
				net.send(Command::RequestMembers { guild, users });
			}
		}
	}

	fn act(&mut self, action: Action, store: &mut Store, net: &NetHandle, ui: &mut UiContext) {
		// Asking twice is only for things that are about to happen.
		if !matches!(
			action,
			Action::AskToDelete(_) | Action::MarkRead | Action::LoadOlder | Action::WatchMembers(_)
		) {
			self.confirm_delete = None;
		}
		if !matches!(
			action,
			Action::AskToSignOut | Action::MarkRead | Action::LoadOlder | Action::WatchMembers(_)
		) {
			self.confirm_sign_out = false;
		}

		match action {
			Action::OpenGuild(guild) => {
				self.close_settings();
				self.leave_channel(store, ui);
				self.guild = guild;
				if let Some(guild) = guild {
					net.send(Command::Subscribe(guild));
				}
				if self.guild.is_none() {
					self.search = None;
				}
				let last_channel = (self.last_channels.get(&guild).copied())
					.filter(|channel| store.channel(*channel).is_some())
					.or_else(|| {
						// The first one that is shown.
						let guild = store.guild(guild?)?;
						let channels = sidebar::ordered_channels(guild);
						channels.iter().find(|c| c.is_text()).map(|c| c.id)
					});
				if let Some(channel) = last_channel {
					self.open_channel(channel, store, ui);
				}
			}
			Action::OpenChannel(channel) => self.open_channel(channel, store, ui),
			Action::OpenMenu(menu) => {
				if self.menu.is_none() {
					self.menu_text = ui.selected_text().to_owned();
					self.menu_picture = None;
				}
				self.focus_menu = menu.page == menu::Page::Poke;
				if let menu::About::Person(user) = menu.about
					&& let Some(guild) = self.guild
					// What can be done depends on their roles.
					&& store.guild(guild).is_some_and(|guild| !guild.members.contains_key(&user))
					&& self.requested_members.insert((guild, user))
				{
					let users = vec![user];
					net.send(Command::RequestMembers { guild, users });
				}
				self.menu = Some(menu);
			}
			Action::PointAt(source) => self.menu_picture = Some(source),
			Action::CloseMenu => self.menu = None,
			Action::ChangeFriendship(user, change) => net.send(Command::ChangeFriendship(user, change)),
			Action::Copy(text) => {
				if ui.copy_to_clipboard(&text, false) {
					self.show_toast(t!("person.copied").into_owned(), net);
				}
			}
			Action::Poke(who) => {
				let text = ui.get_text_input_content(menu::menu_input_key().hash());
				let text = text.unwrap_or_default().to_owned();
				let is_allowed = (self.sent_pokes.get(&who.id)).is_none_or(|last| last.elapsed() >= poke::PAUSE);
				if is_allowed {
					self.sent_pokes.insert(who.id, Instant::now());
					net.send(Command::Poke { who, text });
				} else {
					self.show_toast(t!("poke.too_soon", name => who.name).into_owned(), net);
				}
			}
			Action::Moderate { guild, who, what } => net.send(Command::Moderate { guild, who, what }),

			Action::MarkChannelRead(channel) => {
				if let Some(message) = store.mark_read(channel) {
					net.send(Command::Ack { channel, message });
					self.close_notification(channel, net);
				}
			}
			Action::Invite(channel, invite, to) => net.send(Command::Invite { channel, invite, to }),
			Action::NotifyAbout(channel, what) => {
				if let Some(channel) = store.channel(channel) {
					let mut level = store.notification_level(channel);
					level.message_notifications = what;
					let levels = store.notification_levels_with(channel, level);
					net.send(Command::SetNotifications(channel.guild_id, levels));
				}
			}
			Action::NotifyAboutThread(thread, flags) => net.send(Command::SetThreadNotifications {
				thread,
				flags: Some(flags),
				quiet: None,
			}),
			Action::MuteChannel(channel, quiet) => {
				let Some(channel) = store.channel(channel) else { return };
				if channel.is_thread() {
					let (thread, quiet) = (channel.id, Some(quiet));
					let flags = None;
					net.send(Command::SetThreadNotifications { thread, flags, quiet });
				} else {
					let mut level = store.notification_level(channel);
					level.mute(quiet);
					let levels = store.notification_levels_with(channel, level);
					net.send(Command::SetNotifications(channel.guild_id, levels));
				}
			}
			Action::SetOverwrite(channel, overwrite) => net.send(Command::SetOverwrite(channel, overwrite)),
			Action::EditChannel(channel) => {
				self.editor = store.channel(channel).map(edit_channel::Editor::new);
			}
			Action::ChangeEditor(editor) => self.editor = Some(editor),
			Action::CloseEditor => self.editor = None,
			Action::ChangeChannel(channel, changes) => net.send(Command::ChangeChannel(channel, changes)),
			Action::DeleteChannel(channel) => net.send(Command::DeleteChannel(channel)),
			Action::ShowSide(channel, side) => {
				self.go_to(channel, store, net, ui);
				self.close_search(net);
				self.threads = None;
				self.side = Some(side);
			}
			Action::ToggleSide(side) => {
				// Behind one of the others, they weren't visible.
				let was_shown = self.side == Some(side) && self.search.is_none() && self.threads.is_none();
				self.close_search(net);
				self.threads = None;
				self.side = (!was_shown).then_some(side);
			}
			Action::GoTo(channel) => self.go_to(channel, store, net, ui),
			Action::Tell(command) => net.send(*command),
			Action::Files(action) => self.act_on_files(action, store, net, ui),
			Action::Look(source) => {
				// Or what is typed would go to something behind it.
				ui.focus_on(None);
				self.look(source, net);
			}
			Action::Viewer(action) => self.act_on_viewer(action, store, net, ui),
			Action::Inbox(action) => {
				if self.act_on_inbox(action) {
					let channels = sidebar::all_channels(store).into_iter();
					let unread = channels.filter(|channel| channel.has_messages() && store.is_unread(channel));
					for channel in unread.map(|channel| channel.id).collect::<Vec<_>>() {
						self.act(Action::MarkChannelRead(channel), store, net, ui);
					}
				}
			}
			Action::Save(channel, message, save) => net.send(Command::Save { channel, message, save }),
			Action::ToggleTransfers => self.show_transfers = !self.show_transfers,
			Action::CloseSwitcher => {
				self.switcher = None;
				ui.focus_on(None);
			}
			Action::ChangeSwitcher(chosen, typed) => {
				if let Some(switcher) = &mut self.switcher {
					(switcher.chosen, switcher.typed) = (chosen, typed);
				}
			}
			Action::CloseSide => {
				self.side = None;
				if (self.channel.and_then(|id| store.channel(id))).is_some_and(Channel::is_voice) {
					// The messages would be in the same place.
					self.show_voice_chat(false, net);
				}
			}
			Action::OpenDm(user) => match store.dm_with(user) {
				Some(channel) => self.open_channel(channel, store, ui),
				None => net.send(Command::OpenDm(user)),
			},
			Action::OpenUrl(url) => open_in_browser(&url),
			Action::Toast(text) => self.show_toast(text, net),
			Action::AcceptInvite => {
				let text = self.invite_key.and_then(|key| ui.get_text_input_content(key));
				if let Some(code) = home::invite_code(text.unwrap_or_default()) {
					net.send(Command::AcceptInvite(code));
				}
			}
			Action::AskToSignOut => self.confirm_sign_out = true,
			Action::SignOut => net.send(Command::Logout),

			Action::OpenSettings(section) => self.open_settings(section, net, ui),
			Action::CloseSettings => self.close_settings(),
			Action::ChangeSettings(settings) => {
				let is_new_camera = settings.camera != self.settings.camera;
				let is_everywhere_new = settings.keys.everywhere != self.settings.keys.everywhere;
				let are_transfers_new = settings.transfers != self.settings.transfers;
				self.change_settings(*settings);
				if are_transfers_new {
					self.send_transfer_settings(net);
				}
				if is_everywhere_new {
					self.listen_for_keys(net);
				}
				if is_new_camera
					&& self
						.settings_page
						.as_ref()
						.is_some_and(|page| page.camera_test.is_some())
				{
					self.test_camera(net);
				}
			}
			Action::OpenPicker(picker) => {
				if let Some(page) = &mut self.settings_page {
					page.open_picker = picker;
					if picker.is_some_and(settings::Picker::is_device) {
						list_devices(net.event_sender());
					}
				}
			}
			Action::Bots(action) => {
				let settings = &self.settings.music_bot;
				self.bots.act(action, settings, &self.webapp, store, net, ui);
			}
			Action::SetStatus(status) => net.send(Command::SetStatus(status)),
			Action::RecordTest => {
				if let Some(page) = &mut self.settings_page {
					page.sound_test.record();
				}
			}
			Action::PlayTest => {
				if let Some(page) = &mut self.settings_page {
					page.sound_test.play();
				}
			}
			Action::StopTest => {
				if let Some(page) = &mut self.settings_page {
					page.sound_test.stop();
				}
			}
			Action::ChooseKey(action) => {
				if let Some(page) = &mut self.settings_page {
					page.choosing_key = action;
				}
			}
			Action::RemoveKey(action) => {
				self.choose_key(None);
				self.set_key(action, None);
			}
			Action::ChangeDesktopKeys => net.send(Command::ChangeKeys),
			Action::TestSpeakers => {
				if let Some(page) = &mut self.settings_page {
					page.speaker_problem = None;
					page.speaker_test = None;
					let samples = sounds::built_in(SoundEvent::Call);
					match Player::start(&self.settings.sound, samples, false) {
						Ok(player) => {
							net.send(Command::TickIn(player.lasts().unwrap_or_default()));
							page.speaker_test = Some(player);
						}
						Err(e) => {
							page.speaker_problem = Some(t!("settings.sound_problem", error => e).into_owned());
						}
					}
				}
			}
			Action::TestCamera(true) => self.test_camera(net),
			Action::TestCamera(false) => {
				if let Some(page) = &mut self.settings_page {
					page.camera_test = None;
				}
			}
			Action::TestNotification => net.send(Command::Notify(Notification {
				// No channel has this number, so clicking on it only brings the window to the front.
				channel: Id(0),
				title: t!("settings.test_title").into_owned(),
				body: t!("settings.test_body").into_owned(),
				message: None,
				picture: self.picture_of(store.me.id, store),
				kind: NotificationKind::Info,
			})),
			Action::TestSound(event) => {
				// It's also there to be heard when it's turned off.
				let mut sounds = self.settings.sounds.clone();
				sounds.change(event, |sound| sound.is_on = true);
				if let Some(samples) = sounds::samples(event, &sounds) {
					self.play_samples(event, samples, net);
				}
			}
			Action::PickSound(event) => net.send(Command::PickSound(event)),
			Action::StartWithDesktop(is_on) => {
				if let Err(e) = autostart::set(is_on) {
					self.show_toast(t!("start.failed", error => e).into_owned(), net);
				}
				if let Some(page) = &mut self.settings_page {
					page.starts_with_desktop = autostart::is_on();
				}
			}
			Action::JoinAtStart(channel) => {
				let mut settings = self.settings.clone();
				settings.start.join = channel;
				self.change_settings(settings);
			}
			Action::KeepLogin { in_wallet } => net.send(Command::KeepLogin { in_wallet }),

			Action::ToggleThreads(parent) => match self.threads.take() {
				Some(threads) if threads.parent == parent && self.search.is_none() => {}
				_ => self.open_threads(parent, None, net),
			},
			Action::NewThread(parent, about) => {
				self.open_threads(parent, about, net);
				self.focus_thread = true;
			}
			Action::CreateThread => self.create_thread(store, net, ui),
			Action::JoinThread(thread, join) => net.send(Command::JoinThread { thread, join }),
			Action::LoadOldThreads => {
				if let Some(threads) = &mut self.threads {
					threads.load_more();
				}
			}
			Action::ToggleVoiceChat => {
				let is_shown = (self.channel.and_then(|id| store.channel(id))).is_some_and(|c| self.shows_messages(c));
				self.show_voice_chat(!is_shown, net);
			}

			Action::OpenSearch => self.open_search(),
			Action::CloseSearch => self.close_search(net),
			Action::SubmitSearch => self.submit_search(store, net, ui),
			Action::SearchOnlyHere(only_channel) => {
				if let Some(search) = &mut self.search {
					search.only_channel = only_channel;
					self.submit_search(store, net, ui);
				}
			}
			Action::SearchPage(page) => {
				if let Some(search) = &mut self.search
					&& let Some(query) = &mut search.query
				{
					query.page = page;
					search.result = None;
					self.send_search(net);
				}
			}
			Action::OpenMessage(channel, message) => {
				let search = self.search.take();
				self.open_channel(channel, store, ui);
				if store.channel(channel).is_some_and(Channel::is_voice) {
					// There's only one place for both.
					net.send(Command::StopSearch);
					self.show_voice_chat(true, net);
				} else {
					self.search = search;
				}
				self.jump_to_latest(store);
				if self.channel == Some(channel) {
					store.open_context(channel, message);
					net.send(Command::LoadMessages {
						channel,
						page: Page::Around(message),
					});
				}
			}

			Action::OpenVoice(channel) => {
				self.open_channel(channel, store, ui);
				if self.calls.current.is_none() {
					self.act(Action::JoinVoice(channel), store, net, ui);
				}
			}
			Action::JoinVoice(channel) => {
				let guild = store.channel(channel).and_then(|c| c.guild_id);
				self.leave_call(store, net);
				let effects = self.calls.join(guild, channel, false);
				self.carry_out(effects, net);
			}
			Action::StartCall(channel) => {
				self.leave_call(store, net);
				let effects = self.calls.join(None, channel, !store.has_call(channel));
				self.carry_out(effects, net);
			}
			Action::Answer(channel) => {
				self.open_channel(channel, store, ui);
				self.leave_call(store, net);
				let effects = self.calls.join(None, channel, false);
				self.carry_out(effects, net);
				self.after_update(store, net);
			}
			Action::Decline(channel) => {
				self.ringtone = None;
				net.send(Command::StopRinging {
					channel,
					who: Vec::new(),
				});
			}
			Action::LeaveCall => self.leave_call(store, net),
			Action::ToggleMute => {
				let was_muted = self.calls.is_muted();
				let effects = self.calls.toggle_mute();
				self.carry_out(effects, net);
				self.after_mute(was_muted, net);
			}
			Action::ToggleDeaf => {
				let was_muted = self.calls.is_muted();
				let effects = self.calls.toggle_deaf();
				self.carry_out(effects, net);
				self.after_mute(was_muted, net);
			}
			Action::ToggleCamera => {
				// Only one of them can have the camera.
				if let Some(page) = &mut self.settings_page {
					page.camera_test = None;
				}
				let effects = self.calls.toggle_camera();
				self.carry_out(effects, net);
			}
			Action::OpenShare => {
				// Or what is typed would go to something behind it.
				ui.focus_on(None);
				let events = net.event_sender();
				self.share = Some(Programs::watch(move || events.wake()));
			}
			Action::CloseShare => self.share = None,
			Action::StartSharing => {
				self.share = None;
				let effects = self.calls.toggle_screen();
				self.carry_out(effects, net);
			}
			Action::ToggleScreen => {
				let effects = self.calls.toggle_screen();
				self.carry_out(effects, net);
			}
			Action::Watch(stream) => {
				let effects = self.calls.toggle_watching(stream.clone());
				self.carry_out(effects, net);
				let is_watching = (self.calls.current.as_ref()).is_some_and(|call| call.watching.contains(&stream));
				self.focused_tile = is_watching.then_some(stream);
			}
			Action::Fullscreen(stream) => {
				// Or what is typed would go to something that nobody can see.
				ui.focus_on(None);
				self.mouse = None;
				if stream.is_some() {
					// The button is on top of the box, so that was clicked too.
					self.focused_tile = stream.clone();
				}
				self.fullscreen = stream;
			}
			Action::FocusTile(stream) => {
				self.focused_tile = match self.focused_tile.take() {
					Some(focused) if focused == stream => None,
					_ => Some(stream),
				};
			}

			Action::LoadOlder => {
				let Some(channel) = self.channel else { return };
				let log = store.shown_log_mut(channel);
				if let Some(first) = log.messages.first()
					&& !log.loading
				{
					// It may not be the first one of its group anymore, and then it loses its header.
					self.forget_size(first.id);
					log.loading = true;
					let page = Page::Before(first.id);
					net.send(Command::LoadMessages { channel, page });
				}
			}
			Action::ShowNewer => {
				let Some(context) = &mut store.context else { return };
				let is_end = self.list.borrow_mut().show_newer(&context.log);
				if is_end && context.has_newer {
					if let Some(last) = context.log.messages.last()
						&& !context.log.loading
					{
						context.log.loading = true;
						net.send(Command::LoadMessages {
							channel: context.channel,
							page: Page::After(last.id),
						});
					}
				}
			}
			Action::Reload => match (&store.context, self.channel) {
				(Some(context), _) => {
					let (channel, message) = (context.channel, context.target);
					self.act(Action::OpenMessage(channel, message), store, net, ui);
				}
				(None, Some(channel)) => store.open_log(channel).error = None,
				(None, None) => {}
			},
			Action::JumpToLatest => self.jump_to_latest(store),
			Action::MarkRead => {
				if let Some(channel) = self.channel
					&& let Some(message) = store.mark_read(channel)
				{
					net.send(Command::Ack { channel, message });
					self.close_notification(channel, net);
				}
			}
			Action::Reply(message) => {
				if self.editing.take().is_some() {
					self.compose = Some(String::new());
				} else {
					self.compose = self.composer_text(ui).map(str::to_owned);
				}
				self.reply_to = Some(message);
			}
			Action::Edit(message) => {
				let Some(channel) = self.channel else { return };
				if let Some(message) = store.message(channel, message) {
					self.compose = Some(message.content.clone());
					self.editing = Some(message.id);
					self.reply_to = None;
				}
			}
			Action::AskToDelete(message) => self.confirm_delete = Some(message),
			Action::Delete(message) => {
				if let Some(channel) = self.channel {
					net.send(Command::Delete { channel, message });
				}
			}
			Action::React(message, emoji) => {
				let Some(channel) = self.channel else { return };
				self.forget_size(message);
				let add = store.toggle_reaction(channel, message, &emoji);
				net.send(Command::React {
					channel,
					message,
					emoji,
					add,
				});
			}
			Action::Pin(message, pin) => {
				let Some(channel) = self.channel else { return };
				net.send(Command::Pin { channel, message, pin });
			}
			Action::MarkUnread(message) => {
				if let Some(channel) = self.channel
					&& let Some((last_read, mentions)) = store.mark_unread(channel, message)
				{
					self.kept_unread = Some(channel);
					net.send(Command::MarkUnread {
						channel,
						last_read,
						mentions,
					});
				}
			}
			Action::RevealSpoilers(message) => {
				self.revealed.insert(message);
				self.forget_size(message);
			}
			Action::DrawDiagrams(message) => {
				self.drawn_diagrams.insert(message);
				self.forget_size(message);
			}

			Action::WatchMembers(watched) => {
				if let Some((guild, channel, ranges)) = watched.clone() {
					net.send(Command::WatchMembers { guild, channel, ranges });
				}
				self.watched_members = watched;
			}
			Action::ToggleMembers => {
				let mut settings = self.settings.clone();
				// Other things take their place, and they aren't visible while one of those is open.
				let is_voice = self
					.channel
					.and_then(|id| store.channel(id))
					.is_some_and(Channel::is_voice);
				let is_hidden = self.search.is_some()
					|| self.threads.is_some()
					|| self.side.is_some()
					|| (is_voice && settings.show_voice_chat);
				self.side = None;
				if is_voice {
					self.show_voice_chat(false, net);
				}
				settings.show_members = is_hidden || !settings.show_members;
				settings.show_voice_chat = self.settings.show_voice_chat;
				self.close_search(net);
				self.threads = None;
				self.change_settings(settings);
			}
			Action::ToggleConnection => self.show_connection = !self.show_connection,
			Action::ToggleFormats => {
				let mut settings = self.settings.clone();
				settings.writing.toolbar = match settings.writing.toolbar {
					Toolbar::Always => Toolbar::Dynamic,
					_ => Toolbar::Always,
				};
				self.change_settings(settings);
				if let Some(key) = self.composer_key {
					ui.focus_on(ui.widgets.get_id_from_key_hash(key));
				}
			}
			Action::Format(format) => self.format_text(format, ui),
			Action::Submit => self.submit(store, net, ui),
			Action::PickFiles => {
				if let Some(channel) = self.channel {
					net.send(Command::PickFiles(channel, None));
				}
			}
			Action::RemoveFile(index) => {
				if let Some(files) = self.channel.and_then(|channel| self.files.get_mut(&channel))
					&& index < files.len()
				{
					files.remove(index);
				}
			}
			Action::CancelCompose => {
				if self.editing.take().is_some() {
					self.compose = Some(String::new());
				}
				self.reply_to = None;
			}
			Action::Typed => {
				let is_due = self.last_typing.is_none_or(|last| last.elapsed() >= TYPING_INTERVAL);
				if let Some(channel) = self.channel
					&& self.editing.is_none()
					&& is_due
				{
					self.last_typing = Some(Instant::now());
					net.send(Command::Typing(channel));
				}
			}
			Action::RetrySending(nonce) => {
				let Some(channel) = self.channel else { return };
				let pending = &mut store.open_log(channel).pending;
				if let Some(pending) = pending.iter_mut().find(|p| p.nonce == nonce) {
					// The same nonce: if the message did arrive the first time, it isn't sent twice.
					pending.error = None;
					pending.progress = (0, 0);
					send(pending, channel, net);
				}
			}
			Action::DiscardUnsent(nonce) => {
				if let Some(channel) = self.channel {
					store.open_log(channel).pending.retain(|p| p.nonce != nonce);
				}
			}
		}
	}

	/// With a key in another window, this is the only way to notice that it worked.
	fn after_mute(&mut self, was_muted: bool, net: &NetHandle) {
		let is_muted = self.calls.is_muted();
		if self.calls.current.is_some() && is_muted != was_muted {
			self.play(
				match is_muted {
					true => SoundEvent::MicrophoneOff,
					false => SoundEvent::MicrophoneOn,
				},
				net,
			);
		}
	}

	fn show_voice_chat(&mut self, show: bool, net: &NetHandle) {
		if show {
			self.close_search(net);
			self.threads = None;
			self.side = None;
		}
		let mut settings = self.settings.clone();
		settings.show_voice_chat = show;
		self.change_settings(settings);
	}

	fn jump_to_latest(&mut self, store: &mut Store) {
		store.context = None;
		self.generation += 1;
		self.list.take();
	}

	fn submit(&mut self, store: &mut Store, net: &NetHandle, ui: &UiContext) {
		let Some(channel) = self.channel else { return };
		let content = format::close_code(self.composer_text(ui).unwrap_or_default().trim().to_owned());
		let is_empty = content.is_empty();

		if let Some(message) = self.editing.take() {
			self.compose = Some(String::new());
			let is_changed = store.message(channel, message).is_none_or(|m| m.content != content);
			if !is_empty && is_changed {
				net.send(Command::Edit {
					channel,
					message,
					content,
				});
			}
			return;
		}
		let files = self.files.remove(&channel).unwrap_or_default();
		if is_empty && files.is_empty() {
			return;
		}

		let pending = Pending {
			nonce: new_nonce(),
			content,
			reply_to: self.reply_to.take(),
			files,
			..Pending::default()
		};
		send(&pending, channel, net);
		store.open_log(channel).pending.push(pending);
		self.compose = Some(String::new());
		self.last_typing = None;
		self.jump_to_latest(store);
	}
}

fn send(pending: &Pending, channel: Id, net: &NetHandle) {
	net.send(Command::Send {
		channel,
		content: pending.content.clone(),
		reply_to: pending.reply_to,
		nonce: pending.nonce.clone(),
		files: pending.files.clone(),
	});
}

/// Our own last message, for the shortcut that edits it.
fn last_own_message(view: &View) -> Option<Id> {
	let log = view.store.shown_log(view.chat.channel?)?;
	let is_own = |m: &&Message| m.author.id == view.store.me.id && messages::is_written(m);
	log.messages.iter().rev().find(is_own).map(|m| m.id)
}

/// Whether a channel has a name that starts with "#".
fn has_hash(kind: u32) -> bool {
	matches!(kind, channel_type::GUILD_TEXT | channel_type::GUILD_ANNOUNCEMENT)
}
