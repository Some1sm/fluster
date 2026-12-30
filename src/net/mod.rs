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

//! Everything that talks to a server. It lives on its own thread, so the interface never waits for it.

use std::{
	collections::{HashMap, HashSet},
	path::PathBuf,
	sync::{
		Arc,
		atomic::{AtomicU32, Ordering},
		mpsc,
	},
	time::Duration,
};

use rust_i18n::t;
use serde::Serialize;
use tokio::{
	sync::{
		Mutex,
		mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
	},
	task::JoinHandle,
	time::sleep,
};

use crate::{
	bots::{Bot, Proof, ProofKind, Token},
	files::{Book, Change},
	poke,
	session::{self, Session},
	settings::{KeyAction, SoundEvent, SoundFile},
	store::Page,
	voice::{Devices, VoiceEvent, sounds},
};
use api::{Api, ApiError, LoginOutcome, ResetError, SearchQuery, SearchResults};
use desktop::{Choice, DesktopKeys, ListenForKeys};
use gateway::{GatewayCommand, OwnVoiceState};
use notifications::{Desktop, Notification, NotificationAction};
use secrets::{SecretError, Secrets};
use transfers::{Limits, Transfer, TransferCommand};
use tray::{Tray, TrayAction, TrayState};
use types::{Channel, Emoji, Id, Message, NotificationLevel, Overwrite, Quiet, Saved, Status, Update};

pub mod altcha;
pub mod api;
pub mod desktop;
pub mod files;
pub mod gateway;
pub mod instance;
pub mod notifications;
mod secrets;
pub mod transfers;
pub mod tray;
pub mod types;
pub mod upload;
pub mod viewer;

use files::Writer;
use upload::{Flow, Progress, Upload};
use viewer::{Content, Look};

/// Something the interface wants to be done.
#[derive(Debug)]
pub enum Command {
	LoginBrowser {
		server: String,
	},
	LoginPassword {
		server: String,
		login: String,
		password: String,
	},
	LoginTotp {
		code: String,
	},
	CancelLogin,
	Logout,
	OpenRegister {
		server: String,
	},

	Subscribe(Id),
	RequestMembers {
		guild: Id,
		users: Vec<Id>,
	},
	WatchMembers {
		guild: Id,
		channel: Id,
		ranges: Vec<(u32, u32)>,
	},
	LoadMessages {
		channel: Id,
		page: Page,
	},
	Send {
		channel: Id,
		content: String,
		reply_to: Option<Id>,
		nonce: String,
		files: Vec<Upload>,
	},
	/// Only the results of the last search are sent back.
	Search {
		id: u64,
		query: SearchQuery,
	},
	/// Forget the last search.
	StopSearch,
	Edit {
		channel: Id,
		message: Id,
		content: String,
	},
	Delete {
		channel: Id,
		message: Id,
	},
	React {
		channel: Id,
		message: Id,
		emoji: Emoji,
		add: bool,
	},
	Pin {
		channel: Id,
		message: Id,
		pin: bool,
	},
	Typing(Id),
	Ack {
		channel: Id,
		message: Id,
	},
	/// Everything after this message.
	MarkUnread {
		channel: Id,
		last_read: Id,
		mentions: u32,
	},
	SetStatus(Status),
	OpenDm(Id),
	ChangeFriendship(Id, Friendship),
	AcceptInvite(String),
	/// Make a link that leads to this channel. If it's for someone, they get it in a message.
	Invite {
		channel: Id,
		invite: Invite,
		to: Option<Person>,
	},
	Poke {
		who: Person,
		text: String,
	},
	Moderate {
		guild: Id,
		who: Person,
		what: Moderation,
	},
	ChangeChannel(Id, ChannelChanges),
	DeleteChannel(Id),
	/// What is different in this channel. If nothing is, it's removed.
	SetOverwrite(Id, Overwrite),
	/// For all channels of a community, or for the conversations outside of them.
	SetNotifications(Option<Id>, HashMap<Id, NotificationLevel>),
	/// Without flags, those stay as they are.
	SetThreadNotifications {
		thread: Id,
		flags: Option<u32>,
		quiet: Option<Quiet>,
	},

	/// In this channel, and about this message if there is one.
	CreateThread {
		parent: Box<Channel>,
		message: Option<Id>,
		name: String,
	},
	/// Or leave it.
	JoinThread {
		thread: Id,
		join: bool,
	},
	/// The ones that were archived before this.
	LoadOldThreads {
		parent: Id,
		before: Option<jiff::Timestamp>,
	},

	/// All of these are answered with a [`BotAnswer`].
	LoadBots,
	CreateBot(String),
	ResetBotToken {
		bot: Id,
		proof: Option<Proof>,
	},
	AddBot {
		bot: Id,
		guild: Id,
		permissions: u64,
	},

	/// Get the list of files of a channel, or do something with them. Both are answered with [`Event::ChannelFiles`].
	LoadFiles {
		channel: Id,
		writer: Writer,
	},
	ChangeFiles {
		channel: Id,
		writer: Writer,
		change: Change,
		/// Files that were deleted in some other way.
		gone: Vec<Id>,
	},
	Transfer(TransferCommand),
	/// Open the file manager where this file is.
	ShowInFolder(PathBuf),
	/// Ask for the folder for downloads.
	PickFolder,
	/// Show a file in the window. Everything about the last one is forgotten.
	Look(u64, Look),
	StopLooking,
	/// Put a picture into the clipboard, as big as it was sent.
	CopyPicture {
		channel: Id,
		message: Id,
		/// Nothing means the first one.
		attachment: Option<Id>,
		/// If it isn't one of the files, but something that a link in the message leads to.
		link: Option<String>,
	},

	/// What was put aside for later, and what was about us.
	LoadSaved,
	LoadMentions,
	Save {
		channel: Id,
		message: Id,
		save: bool,
	},

	/// Show the dialog that picks files to send to this channel, or to put into one of its folders.
	PickFiles(Id, Option<String>),
	/// The same for a file to play when this happens.
	PickSound(SoundEvent),
	/// What the icon in the tray shows. Nothing means that there is none.
	Tray(Option<TrayState>),
	/// Keep the token where the desktop keeps passwords, or in a file.
	KeepLogin {
		in_wallet: bool,
	},
	/// A picture that is going to be sent to this channel.
	EncodeImage {
		channel: Id,
		image: Image,
	},
	Notify(Notification),
	CloseNotification(Id),
	/// Ask the desktop for keys that work in all windows, or give them back.
	ListenForKeys(Option<ListenForKeys>),
	/// Let the person choose other ones.
	ChangeKeys,

	Voice(OwnVoiceState),
	Ring(Id),
	/// Nobody in the list means ourselves.
	StopRinging {
		channel: Id,
		who: Vec<Id>,
	},
	FetchImage(String),
	/// Wake the interface up later, for things that go away by themselves.
	TickIn(Duration),
}

/// Someone, and what to call them when there's something to say about them.
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
	pub id: Id,
	pub name: String,
}

/// What a new link is like.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Invite {
	/// When it stops working. Nothing means never.
	pub lasts: Option<Duration>,
	/// Whether it stops working after one person used it.
	pub is_for_one: bool,
}

/// What moderators can do.
#[derive(Debug, Clone, PartialEq)]
pub enum Moderation {
	Role(Id, bool),
	/// They can't say anything for this time. Nothing means that they can again.
	Timeout(Option<Duration>),
	/// In all voice channels, for everyone.
	Mute(bool),
	Deafen(bool),
	/// Into another voice channel, or out of all of them.
	Move(Option<Id>),
	Kick,
	Ban,
}

/// Only what is different.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ChannelChanges {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub name: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub topic: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub bitrate: Option<u32>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub user_limit: Option<u32>,
}

/// What can be done about someone else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Friendship {
	/// Send a friend request.
	Ask,
	Accept,
	Block,
	/// The end of whatever there was: a friendship, a request in either direction, or being blocked.
	Remove,
}

/// Something the interface has to know.
#[derive(Debug)]
pub enum Event {
	/// Show the login page.
	SignedOut {
		error: Option<String>,
	},
	SigningIn,
	/// The person has to type this code into the page that was opened in their browser.
	LoginCode {
		code: String,
		url: String,
	},
	LoginNeedsTotp {
		error: Option<String>,
	},
	/// Show the main page. Its content comes later, with a Ready update.
	SignedIn {
		media: String,
		webapp: String,
		max_file_size: Option<u64>,
	},
	/// The token stopped working. Only used on the way from the gateway to [`Net`].
	SessionExpired,

	/// What the settings page asked for.
	Devices(Devices),
	CameraTestFailed(String),
	DesktopKeys(DesktopKeys),
	/// Whether the person told the desktop that they don't want to be disturbed.
	DesktopQuiet(bool),
	/// Whether there's a tray, and our icon is in it.
	TrayReady(bool),
	/// A click on the icon, and what lets the window come to the front.
	Tray(TrayAction, Option<String>),
	/// Someone started Fluster again.
	ShowWindow(Option<String>),
	SoundPicked(SoundEvent, Result<SoundFile, String>),
	/// Where the token is now, and what went wrong if it should be somewhere else.
	LoginPlace {
		in_wallet: bool,
		error: Option<String>,
	},
	Bots(BotAnswer),

	Resumed,
	Disconnected {
		reason: String,
		retrying: bool,
	},
	/// How long the server took to answer.
	Ping(Duration),
	Update(Update),

	Messages {
		channel: Id,
		page: Page,
		result: Result<Vec<Message>, String>,
	},
	SendProgress {
		channel: Id,
		nonce: String,
		sent: u64,
		total: u64,
	},
	Sent {
		channel: Id,
		nonce: String,
		result: Result<Box<Message>, String>,
	},
	SearchResults {
		id: u64,
		result: Result<SearchResults, String>,
	},
	/// Whether files are above the window right now, while someone drags them.
	Dragging(bool),
	Dropped(Vec<PathBuf>),
	/// Files that were picked to be sent, or to be put into a folder of the channel.
	Files {
		channel: Id,
		folder: Option<String>,
		files: Vec<Upload>,
	},
	/// What a channel has now, and whether that's because something was changed.
	ChannelFiles {
		channel: Id,
		is_change: bool,
		result: Result<Box<Book>, String>,
	},
	Transfers(Vec<Transfer>),
	/// A file arrived in a channel. After the last one, it's time to write that down.
	Uploaded {
		channel: Id,
		is_last: bool,
		/// The file that was there before.
		replaced: Option<Id>,
	},
	/// The message of a file isn't there anymore.
	FileGone {
		channel: Id,
		message: Id,
	},
	FolderPicked(PathBuf),
	/// What can be shown of a file.
	Looked(u64, Result<Content, String>),
	Saved(Result<Vec<Saved>, String>),
	/// This message was put aside, or it isn't anymore.
	SavedOne {
		message: Id,
		is_saved: bool,
	},
	Mentions(Result<Vec<Message>, String>),
	NotificationUsed {
		channel: Id,
		/// The one that it was about.
		message: Option<Id>,
		action: NotificationAction,
		/// Lets the window come to the front.
		token: Option<String>,
	},
	/// Something about a call. The number says which connection it comes from.
	Voice(u64, VoiceEvent),
	DmOpened(Channel),
	ThreadCreated(Result<Box<Channel>, String>),
	/// The second one says whether there are more.
	OldThreads {
		parent: Id,
		result: Result<(Vec<Channel>, bool), String>,
	},
	InviteAccepted,
	/// The code of a new link.
	InviteReady(String),
	Image {
		url: String,
		image: Option<Image>,
	},
	Error(String),
	/// Something worked that can't be seen otherwise.
	Done(String),
	/// Nothing new, but something on the screen is out of date.
	Tick,
}

/// How something about the person's bots went. The errors are meant to be read by people.
#[derive(Debug)]
pub enum BotAnswer {
	List(Result<Vec<Bot>, String>),
	Created(Result<(Bot, Token), String>),
	NewToken {
		bot: Id,
		result: Result<Token, String>,
	},
	/// There's no new token without this.
	NeedsProof(ProofKind),
	Added(Result<(), String>),
}
#[derive(Debug)]
pub struct Image {
	pub width: u32,
	pub height: u32,
	pub rgba: Vec<u8>,
}

/// Where events go. Each one wakes the interface up.
#[derive(Clone)]
pub struct Events {
	sender: mpsc::Sender<Event>,
	/// These don't wait for the window to be drawn, because that can take a while when nobody sees it.
	presses: mpsc::Sender<(KeyAction, Option<String>)>,
	wake: Arc<dyn Fn() + Send + Sync>,
	/// The network thread has to act on some of them itself.
	expired: UnboundedSender<()>,
}

impl Events {
	/// Draw the window again, because something changed that isn't an event.
	pub fn wake(&self) {
		(self.wake)();
	}

	/// A key was pressed while another window had the keyboard. The desktop can also say that our window may come to
	/// the front because of it.
	pub fn press(&self, action: KeyAction, token: Option<String>) {
		if self.presses.send((action, token)).is_ok() {
			(self.wake)();
		}
	}

	pub fn send(&self, event: Event) {
		if matches!(event, Event::SessionExpired) {
			let _ = self.expired.send(());
			return;
		}
		if self.sender.send(event).is_ok() {
			(self.wake)();
		}
	}
}

pub struct NetHandle {
	commands: UnboundedSender<Command>,
	events: mpsc::Receiver<Event>,
	presses: mpsc::Receiver<(KeyAction, Option<String>)>,
	event_sender: Events,
}

impl NetHandle {
	pub fn send(&self, command: Command) {
		let _ = self.commands.send(command);
	}

	pub fn next_event(&self) -> Option<Event> {
		self.events.try_recv().ok()
	}

	pub fn next_press(&self) -> Option<(KeyAction, Option<String>)> {
		self.presses.try_recv().ok()
	}

	/// For the other threads that have something to say to the interface.
	pub fn event_sender(&self) -> Events {
		self.event_sender.clone()
	}
}

/// Start the network thread. `wake` is called when there are events to read. Dialogs of the desktop belong to `window`.
pub fn spawn(window: String, wake: impl Fn() + Send + Sync + 'static) -> NetHandle {
	let (command_sender, commands) = unbounded_channel();
	let (event_sender, event_receiver) = mpsc::channel();
	let (press_sender, press_receiver) = mpsc::channel();
	let (expired_sender, expired) = unbounded_channel();

	let events = Events {
		sender: event_sender,
		presses: press_sender,
		wake: Arc::new(wake),
		expired: expired_sender,
	};
	let event_sender = events.clone();

	std::thread::Builder::new()
		.name("network".into())
		.spawn(move || {
			let runtime = tokio::runtime::Builder::new_current_thread()
				.enable_all()
				// Image decoding and the sign-in check. The default of 512 threads is a bit much.
				.max_blocking_threads(4)
				.thread_keep_alive(Duration::from_secs(5))
				.build()
				.expect("cannot start the network runtime");
			runtime.block_on(run(window, commands, expired, events));
		})
		.expect("cannot start the network thread");

	NetHandle {
		commands: command_sender,
		events: event_receiver,
		presses: press_receiver,
		event_sender,
	}
}

/// What login tasks report back.
enum LoginStep {
	Done(Arc<Api>, String),
	/// The same with the token from the last time.
	Restored(Arc<Api>, String),
	/// The token was put where the desktop keeps passwords.
	Kept {
		token: String,
		result: Result<(), SecretError>,
		/// Someone asked for it, and wants to know if it didn't work.
		is_asked: bool,
	},
	Totp {
		api: Arc<Api>,
		server: String,
		ticket: String,
	},
}

struct Net {
	http: reqwest::Client,
	events: Events,
	session: Session,

	login_steps: UnboundedSender<LoginStep>,
	login_task: Option<JoinHandle<()>>,
	/// A password sign-in that waits for its two-factor code.
	totp: Option<(Arc<Api>, String, String)>,

	online: Option<Online>,
	fetching: HashSet<String>,
	/// What the desktop calls our window.
	window: String,
	desktop: Desktop,
	tray: Option<Tray>,
	/// The task that watches the keys for other windows, and the way to change them.
	key_task: Option<(JoinHandle<()>, UnboundedSender<()>)>,
}

/// What only exists while signed in.
struct Online {
	api: Arc<Api>,
	/// Dropping it closes the gateway connection.
	gateway: UnboundedSender<GatewayCommand>,
	search: Option<JoinHandle<()>>,
	/// What gets the file that is looked at.
	looking: Option<JoinHandle<()>>,
	/// Dropping it stops everything that is on its way.
	transfers: UnboundedSender<TransferCommand>,
	limits: Limits,
	/// Books are read before they're written, and nothing should come in between.
	book_lock: Arc<Mutex<()>>,
}

async fn run(
	window: String,
	mut commands: UnboundedReceiver<Command>,
	mut expired: UnboundedReceiver<()>,
	events: Events,
) {
	let (login_sender, mut login_steps) = unbounded_channel();
	let (fetched_sender, mut fetched) = unbounded_channel::<String>();

	let http = Api::new_http_client().expect("cannot start the HTTP client");
	let mut net = Net {
		desktop: Desktop::new(http.clone(), events.clone()),
		http,
		window,
		tray: None,
		key_task: None,
		events,
		session: session::load(),
		login_steps: login_sender,
		login_task: None,
		totp: None,
		online: None,
		fetching: HashSet::new(),
	};

	// It has to stay around, or nobody finds us anymore.
	let _instance = (instance::be_found(net.events.clone()).await)
		.inspect_err(|e| tracing::info!("Other programs can't find Fluster: {e}"));
	net.restore_session();

	loop {
		tokio::select! {
			command = commands.recv() => match command {
				Some(command) => net.on_command(command, &fetched_sender),
				None => return, // the window is gone
			},
			Some(step) = login_steps.recv() => net.on_login_step(step),
			Some(url) = fetched.recv() => { net.fetching.remove(&url); }
			Some(()) = expired.recv() => {
				net.go_offline();
				net.events.send(Event::SignedOut { error: Some("Your session has ended. Sign in again.".into()) });
			}
		}
	}
}

impl Net {
	fn restore_session(&mut self) {
		let token = self.session.token.clone();
		if token.is_none() && !self.session.in_wallet {
			self.events.send(Event::SignedOut { error: None });
			return;
		}

		self.events.send(Event::SigningIn);
		let server = self.session.server.clone();
		let (http, events) = (self.http.clone(), self.events.clone());
		let steps = self.login_steps.clone();
		self.start_login(async move {
			let token = match token {
				Some(token) => token,
				None => match token_from_wallet(&server).await {
					Ok(token) => token,
					Err(e) => {
						let error = Some(t!("login.no_wallet", error => e).into_owned());
						return events.send(Event::SignedOut { error });
					}
				},
			};
			let mut wait = 2;
			// A network that isn't up yet, like right after a boot, is no reason to forget who we are.
			let api = loop {
				match Api::discover(http.clone(), &server).await {
					Ok(api) => break api,
					Err(e) => {
						events.send(Event::Disconnected {
							reason: e.to_string(),
							retrying: true,
						});
						sleep(Duration::from_secs(wait)).await;
						wait = (wait * 2).min(30);
					}
				}
			};
			let _ = steps.send(LoginStep::Restored(api.with_token(token), server));
		});
	}

	fn start_login(&mut self, task: impl Future<Output = ()> + Send + 'static) {
		self.cancel_login();
		self.login_task = Some(tokio::spawn(task));
	}

	fn cancel_login(&mut self) {
		if let Some(task) = self.login_task.take() {
			task.abort();
		}
	}

	/// Forget the token, here and on disk. The server's address stays for the next time.
	fn go_offline(&mut self) {
		self.online = None;
		if self.session.in_wallet {
			self.empty_wallet();
		}
		self.session.in_wallet = false;
		self.session.token = None;
		session::save(&self.session);
	}

	/// Put the token where the desktop keeps passwords. If it may not ask, this only works while that is open.
	fn fill_wallet(&self, may_ask: bool) {
		let (server, steps) = (self.session.server.clone(), self.login_steps.clone());
		let Some(token) = self.session.token.clone() else {
			return;
		};
		tokio::spawn(async move {
			let result = async { Secrets::open(may_ask).await?.store(&server, &token).await }.await;
			let _ = steps.send(LoginStep::Kept {
				token,
				result,
				is_asked: may_ask,
			});
		});
	}

	fn empty_wallet(&self) {
		let server = self.session.server.clone();
		tokio::spawn(async move {
			let result = async { Secrets::open(false).await?.delete(&server).await }.await;
			if let Err(e) = result {
				tracing::warn!("The old login is still in the password store: {e}");
			}
		});
	}

	fn tell_login_place(&self, error: Option<String>) {
		self.events.send(Event::LoginPlace {
			in_wallet: self.session.in_wallet,
			error,
		});
	}

	fn on_login_step(&mut self, step: LoginStep) {
		let is_restored = matches!(step, LoginStep::Restored(..));
		match step {
			LoginStep::Kept {
				token,
				result,
				is_asked,
			} => {
				let error = match result {
					// Someone could have signed out in the meantime.
					Ok(()) if self.session.token.as_ref() == Some(&token) => {
						self.session.in_wallet = true;
						session::save(&self.session);
						None
					}
					Ok(()) => return self.empty_wallet(),
					Err(e) if is_asked => Some(t!("login.no_wallet", error => e).into_owned()),
					Err(e) => {
						tracing::info!("The login stays in a file, because there's no open password store: {e}");
						None
					}
				};
				self.tell_login_place(error);
			}
			LoginStep::Totp { api, server, ticket } => {
				self.totp = Some((api, server, ticket));
				self.events.send(Event::LoginNeedsTotp { error: None });
			}
			LoginStep::Done(api, server) | LoginStep::Restored(api, server) => {
				self.totp = None;
				let session = Session {
					server,
					token: Some(api.token().to_owned()),
					in_wallet: is_restored && self.session.in_wallet,
					prefers_file: self.session.prefers_file,
				};
				if session != self.session {
					self.session = session;
					session::save(&self.session);
				}

				self.events.send(Event::SignedIn {
					media: api.discovery.endpoints.media.trim_end_matches('/').to_owned(),
					webapp: api.discovery.endpoints.webapp.trim_end_matches('/').to_owned(),
					max_file_size: api.discovery.max_file_size(),
				});

				self.tell_login_place(None);
				if !self.session.in_wallet && !self.session.prefers_file {
					self.fill_wallet(false);
				}

				let (gateway, commands) = unbounded_channel();
				tokio::spawn(gateway::run(Arc::clone(&api), commands, self.events.clone()));
				let (transfers, commands) = unbounded_channel();
				let limits = Limits::default();
				tokio::spawn(transfers::run(
					Arc::clone(&api),
					self.window.clone(),
					limits.clone(),
					commands,
					self.events.clone(),
				));
				self.online = Some(Online {
					api,
					gateway,
					search: None,
					looking: None,
					transfers,
					limits,
					book_lock: Arc::default(),
				});
			}
		}
	}

	fn on_command(&mut self, command: Command, fetched: &UnboundedSender<String>) {
		let events = self.events.clone();

		match command {
			Command::LoginBrowser { server } => {
				self.events.send(Event::SigningIn);
				let (http, steps) = (self.http.clone(), self.login_steps.clone());
				self.start_login(async move {
					match login_in_browser(http, &server, &events).await {
						Ok(api) => drop(steps.send(LoginStep::Done(api, server))),
						Err(e) => events.send(Event::SignedOut {
							error: Some(e.to_string()),
						}),
					}
				});
			}

			Command::LoginPassword {
				server,
				login,
				password,
			} => {
				self.events.send(Event::SigningIn);
				let (http, steps) = (self.http.clone(), self.login_steps.clone());
				self.start_login(async move {
					let error = match login_with_password(http, &server, &login, &password).await {
						Ok((api, LoginOutcome::Token(token))) => {
							let _ = steps.send(LoginStep::Done(api.with_token(token), server));
							return;
						}
						Ok((api, LoginOutcome::NeedsTotp(ticket))) => {
							let api = Arc::new(api);
							let _ = steps.send(LoginStep::Totp { api, server, ticket });
							return;
						}
						Ok((_, LoginOutcome::NeedsBrowser)) => {
							"This account needs a security key. Log in via browser instead.".to_owned()
						}
						Err(e) => e.to_string(),
					};
					events.send(Event::SignedOut { error: Some(error) });
				});
			}

			Command::LoginTotp { code } => {
				let Some((api, server, ticket)) = &self.totp else {
					return;
				};
				self.events.send(Event::SigningIn);
				let (api, server, ticket) = (Arc::clone(api), server.clone(), ticket.clone());
				let steps = self.login_steps.clone();
				self.start_login(async move {
					match api.login_totp(&ticket, &code).await {
						Ok(token) => drop(steps.send(LoginStep::Done(api.with_token(token), server))),
						Err(e) => events.send(Event::LoginNeedsTotp {
							error: Some(e.to_string()),
						}),
					}
				});
			}

			Command::CancelLogin => {
				self.cancel_login();
				self.totp = None;
				self.events.send(Event::SignedOut { error: None });
			}

			Command::Logout => {
				self.cancel_login();
				if let Some(Online { api, .. }) = self.online.take() {
					tokio::spawn(async move {
						if let Err(e) = api.logout().await {
							tracing::warn!("The server didn't end the session: {e}");
						}
					});
				}
				self.go_offline();
				self.events.send(Event::SignedOut { error: None });
			}

			Command::OpenRegister { server } => {
				let http = self.http.clone();
				tokio::spawn(async move {
					match Api::discover(http, &server).await {
						Ok(api) => open_in_browser(&format!("{}/register", api.discovery.endpoints.webapp)),
						Err(e) => events.send(Event::SignedOut {
							error: Some(e.to_string()),
						}),
					}
				});
			}

			Command::TickIn(wait) => drop(tokio::spawn(async move {
				sleep(wait).await;
				events.send(Event::Tick);
			})),

			Command::FetchImage(url) => {
				if self.fetching.insert(url.clone()) {
					let (http, fetched) = (self.http.clone(), fetched.clone());
					tokio::spawn(async move {
						let image = fetch_image(&http, &url).await;
						let _ = fetched.send(url.clone());
						events.send(Event::Image { url, image });
					});
				}
			}

			Command::Notify(notification) => self.desktop.notify(notification),
			Command::CloseNotification(channel) => self.desktop.close(channel),
			Command::Tray(None) => self.tray = None,
			Command::Tray(Some(state)) => match &self.tray {
				Some(tray) => tray.change(state),
				None => self.tray = Some(Tray::new(state, events)),
			},
			Command::KeepLogin { in_wallet: true } => {
				self.session.prefers_file = false;
				self.fill_wallet(true);
			}
			Command::KeepLogin { in_wallet: false } => {
				let was_in_wallet = std::mem::take(&mut self.session.in_wallet);
				self.session.prefers_file = true;
				session::save(&self.session);
				if was_in_wallet {
					self.empty_wallet();
				}
				self.tell_login_place(None);
			}
			Command::ListenForKeys(wanted) => {
				if let Some((task, _)) = self.key_task.take() {
					task.abort();
				}
				if let Some(wanted) = wanted {
					let (sender, change) = unbounded_channel();
					self.events.send(Event::DesktopKeys(DesktopKeys::Waiting));
					let task = tokio::spawn(desktop::listen_for_keys(self.window.clone(), wanted, change, events));
					self.key_task = Some((task, sender));
				}
			}
			Command::ChangeKeys => {
				if let Some((_, change)) = &self.key_task {
					let _ = change.send(());
				}
			}
			Command::PickFiles(channel, folder) => {
				let window = self.window.clone();
				tokio::spawn(async move {
					let title = t!("chat.pick_files");
					match desktop::pick_files(&window, &title, Choice::Files).await {
						Ok(paths) => add_files(channel, folder, &paths, &events),
						Err(e) => events.send(Event::Error(format!("Could not open the file dialog: {e}"))),
					}
				});
			}
			Command::PickFolder => {
				let window = self.window.clone();
				tokio::spawn(async move {
					let title = t!("transfers.pick_folder");
					match desktop::pick_files(&window, &title, Choice::Folder).await {
						Ok(paths) => (paths.into_iter()).for_each(|path| events.send(Event::FolderPicked(path))),
						Err(e) => events.send(Event::Error(format!("Could not open the file dialog: {e}"))),
					}
				});
			}
			Command::ShowInFolder(path) => {
				tokio::spawn(async move { desktop::show_in_folder(&path).await });
			}
			Command::PickSound(event) => {
				let window = self.window.clone();
				tokio::spawn(async move {
					let title = t!("sounds.pick");
					let paths = match desktop::pick_files(&window, &title, Choice::Sound).await {
						Ok(paths) => paths,
						Err(e) => return events.send(Event::Error(format!("Could not open the file dialog: {e}"))),
					};
					let Some(path) = paths.into_iter().next() else { return };
					let adopted = tokio::task::spawn_blocking(move || sounds::adopt(event, &path)).await;
					let result = adopted.unwrap_or_else(|e| Err(e.to_string()));
					events.send(Event::SoundPicked(event, result));
				});
			}
			Command::EncodeImage { channel, image } => drop(tokio::task::spawn_blocking(move || {
				if let Some(png) = encode_png(&image) {
					let now = jiff::Zoned::now().strftime("%Y-%m-%d_%H-%M-%S");
					let files = vec![Upload::from_png(format!("image_{now}.png"), png)];
					events.send(Event::Files {
						channel,
						folder: None,
						files,
					});
				}
			})),

			command => {
				if let Some(online) = &mut self.online {
					online.on_command(command, events);
				}
			}
		}
	}
}

impl Online {
	fn on_command(&mut self, command: Command, events: Events) {
		let api = Arc::clone(&self.api);
		let limiter = Arc::clone(&self.limits.up);

		// Show what went wrong, and notice when it's because the token stopped working.
		fn report(events: &Events, what: &str, e: ApiError) {
			match e.is_unauthorized() {
				true => events.send(Event::SessionExpired),
				false => events.send(Event::Error(format!("{what}: {e}"))),
			}
		}

		match command {
			Command::Subscribe(guild) => drop(self.gateway.send(GatewayCommand::Subscribe(guild))),
			Command::RequestMembers { guild, users } => {
				let _ = self.gateway.send(GatewayCommand::RequestMembers { guild, users });
			}
			Command::WatchMembers { guild, channel, ranges } => {
				let command = GatewayCommand::WatchMembers { guild, channel, ranges };
				let _ = self.gateway.send(command);
			}
			Command::LoadMessages { channel, page } => drop(tokio::spawn(async move {
				let result = api.messages(channel, page).await;
				if result.as_ref().is_err_and(ApiError::is_unauthorized) {
					events.send(Event::SessionExpired);
				}
				events.send(Event::Messages {
					channel,
					page,
					result: result.map_err(|e| e.to_string()),
				});
			})),
			Command::Send {
				channel,
				content,
				reply_to,
				nonce,
				files,
			} => drop(tokio::spawn(async move {
				let total = files.iter().map(|file| file.size).sum();
				let flow = Flow {
					limiter: Some(limiter),
					gate: None,
				};
				let progress = Progress::with_flow(&files, flow, {
					let (events, nonce) = (events.clone(), nonce.clone());
					move |sent| {
						let nonce = nonce.clone();
						events.send(Event::SendProgress {
							channel,
							nonce,
							sent,
							total,
						});
					}
				});
				let result = (api.send_message(channel, &content, reply_to, &nonce, &files, progress)).await;
				if result.as_ref().is_err_and(ApiError::is_unauthorized) {
					events.send(Event::SessionExpired);
				}
				events.send(Event::Sent {
					channel,
					nonce,
					result: result.map(Box::new).map_err(|e| e.to_string()),
				});
			})),
			Command::Search { id, query } => {
				self.stop_search();
				self.search = Some(tokio::spawn(async move {
					loop {
						let result = api.search(&query).await;
						let is_indexing = result.as_ref().is_ok_and(|results| results.indexing);
						let result = result.map_err(|e| match &e {
							ApiError::Server { code, .. } if code == "FEATURE_TEMPORARILY_DISABLED" => {
								t!("search.unavailable").into_owned()
							}
							_ => e.to_string(),
						});
						events.send(Event::SearchResults { id, result });
						if !is_indexing {
							return;
						}
						sleep(Duration::from_secs(3)).await;
					}
				}));
			}
			Command::StopSearch => self.stop_search(),
			Command::LoadFiles { channel, writer } => {
				let lock = Arc::clone(&self.book_lock);
				tokio::spawn(async move {
					let _guard = lock.lock().await;
					let result = files::load(&api, channel, writer).await;
					if result.as_ref().is_err_and(ApiError::is_unauthorized) {
						events.send(Event::SessionExpired);
					}
					events.send(Event::ChannelFiles {
						channel,
						is_change: false,
						result: result.map(Box::new).map_err(|e| e.to_string()),
					});
				});
			}
			Command::ChangeFiles {
				channel,
				writer,
				change,
				gone,
			} => {
				let lock = Arc::clone(&self.book_lock);
				tokio::spawn(async move {
					let _guard = lock.lock().await;
					let result = files::change(&api, channel, writer, &change, &gone).await;
					if result.as_ref().is_err_and(ApiError::is_unauthorized) {
						events.send(Event::SessionExpired);
					}
					events.send(Event::ChannelFiles {
						channel,
						is_change: true,
						result: result.map(Box::new).map_err(|e| e.to_string()),
					});
				});
			}
			Command::Transfer(command) => drop(self.transfers.send(command)),
			Command::Look(id, look) => {
				// Someone who goes through the pages of a file still wants the earlier ones.
				let is_page = matches!(look, Look::Page { .. });
				let task = tokio::spawn(async move {
					let message = match &look {
						Look::File { channel, message, .. } => Some((*channel, *message)),
						Look::Link { .. } | Look::Page { .. } => None,
					};
					let result = viewer::look(&api, look).await;
					if let Some((channel, message)) = message
						&& result.as_ref().is_err_and(ApiError::is_missing)
					{
						events.send(Event::FileGone { channel, message });
					}
					events.send(Event::Looked(id, result.map_err(|e| transfers::explain(&e))));
				});
				if !is_page {
					self.stop_looking();
					self.looking = Some(task);
				}
			}
			Command::StopLooking => self.stop_looking(),
			Command::CopyPicture {
				channel,
				message,
				attachment,
				link,
			} => drop(tokio::spawn(async move {
				events.send(
					match viewer::copy_picture(&api, channel, message, attachment, link).await {
						Ok(()) => Event::Done(rust_i18n::t!("viewer.picture_copied").into_owned()),
						Err(e) => Event::Error(transfers::explain(&e)),
					},
				);
			})),
			Command::LoadSaved => drop(tokio::spawn(async move {
				let result = api.saved_messages().await;
				events.send(Event::Saved(result.map_err(|e| e.to_string())));
			})),
			Command::LoadMentions => drop(tokio::spawn(async move {
				let result = api.mentions().await;
				events.send(Event::Mentions(result.map_err(|e| e.to_string())));
			})),
			Command::Save { channel, message, save } => drop(tokio::spawn(async move {
				match api.save_message(channel, message, save).await {
					// Someone was faster.
					Err(e) if !e.is_missing() => report(&events, "That didn't work", e),
					_ => events.send(Event::SavedOne {
						message,
						is_saved: save,
					}),
				}
			})),
			Command::Voice(state) => drop(self.gateway.send(GatewayCommand::Voice(state))),
			Command::Ring(channel) => drop(tokio::spawn(async move {
				if let Err(e) = api.ring(channel).await {
					report(&events, "Could not call", e);
				}
			})),
			Command::StopRinging { channel, who } => drop(tokio::spawn(async move {
				if let Err(e) = api.stop_ringing(channel, &who).await {
					tracing::warn!("Could not stop the ringing: {e}");
				}
			})),
			Command::Edit {
				channel,
				message,
				content,
			} => drop(tokio::spawn(async move {
				if let Err(e) = api.edit_message(channel, message, &content).await {
					report(&events, "Could not edit the message", e);
				}
			})),
			Command::Delete { channel, message } => drop(tokio::spawn(async move {
				if let Err(e) = api.delete_message(channel, message).await {
					report(&events, "Could not delete the message", e);
				}
			})),
			Command::React {
				channel,
				message,
				emoji,
				add,
			} => drop(tokio::spawn(async move {
				if let Err(e) = api.react(channel, message, &emoji.api_name(), add).await {
					report(&events, "Could not change the reaction", e);
				}
			})),
			Command::Pin { channel, message, pin } => drop(tokio::spawn(async move {
				if let Err(e) = api.pin(channel, message, pin).await {
					report(&events, "Could not pin the message", e);
				}
			})),
			Command::MarkUnread {
				channel,
				last_read,
				mentions,
			} => drop(tokio::spawn(async move {
				if let Err(e) = api.mark_unread(channel, last_read, mentions).await {
					report(&events, "Could not mark it as unread", e);
				}
			})),
			// Nobody needs to know when these two fail.
			Command::Typing(channel) => drop(tokio::spawn(async move { api.typing(channel).await })),
			Command::Ack { channel, message } => drop(tokio::spawn(async move {
				if let Err(e) = api.ack(channel, message).await {
					tracing::warn!("Could not mark a channel as read: {e}");
				}
			})),
			Command::SetStatus(status) => drop(tokio::spawn(async move {
				// The new one comes back with an update.
				if let Err(e) = api.set_status(status).await {
					report(&events, "Could not change your status", e);
				}
			})),
			Command::OpenDm(user) => drop(tokio::spawn(async move {
				match api.open_dm(user).await {
					Ok(channel) => events.send(Event::DmOpened(channel)),
					Err(e) => report(&events, "Could not open the conversation", e),
				}
			})),
			Command::ChangeFriendship(user, change) => drop(tokio::spawn(async move {
				// If it works, the gateway tells us what is different now.
				if let Err(e) = api.change_relationship(user, change).await {
					report(&events, "That didn't work", e);
				}
			})),
			Command::CreateThread { parent, message, name } => drop(tokio::spawn(async move {
				let result = api.create_thread(&parent, message, &name).await;
				events.send(Event::ThreadCreated(result.map(Box::new).map_err(|e| e.to_string())));
			})),
			Command::JoinThread { thread, join } => drop(tokio::spawn(async move {
				// If it works, the gateway tells us what is different now.
				if let Err(e) = api.join_thread(thread, join).await {
					report(&events, "That didn't work", e);
				}
			})),
			Command::LoadOldThreads { parent, before } => drop(tokio::spawn(async move {
				let result = api.archived_threads(parent, before).await;
				events.send(Event::OldThreads {
					parent,
					result: result.map_err(|e| e.to_string()),
				});
			})),
			Command::AcceptInvite(code) => drop(tokio::spawn(async move {
				match api.accept_invite(&code).await {
					Ok(()) => events.send(Event::InviteAccepted),
					Err(e) => report(&events, "Could not join", e),
				}
			})),
			Command::Invite { channel, invite, to } => drop(tokio::spawn(async move {
				let result = async {
					let code = api.create_invite(channel, invite).await?;
					let Some(to) = to else {
						return Ok(Event::InviteReady(code));
					};
					let link = format!("{}/invite/{code}", api.discovery.endpoints.webapp.trim_end_matches('/'));
					api.write_to(to.id, &link).await?;
					Ok(Event::Done(t!("channel.invited", name => to.name).into_owned()))
				};
				match result.await {
					Ok(event) => events.send(event),
					Err(e) => report(&events, "That didn't work", e),
				}
			})),
			Command::Poke { who, text } => drop(tokio::spawn(async move {
				match api.write_to(who.id, &poke::write(&text)).await {
					Ok(()) => events.send(Event::Done(t!("poke.sent", name => who.name).into_owned())),
					Err(e) => report(&events, "That didn't work", e),
				}
			})),
			Command::Moderate { guild, who, what } => drop(tokio::spawn(async move {
				if let Err(e) = api.moderate(guild, who.id, &what).await {
					return report(&events, "That didn't work", e);
				}
				// The other things can be seen.
				let done = match what {
					Moderation::Timeout(Some(_)) => t!("moderate.timed_out", name => who.name),
					Moderation::Timeout(None) => t!("moderate.not_timed_out", name => who.name),
					Moderation::Kick => t!("moderate.kicked", name => who.name),
					Moderation::Ban => t!("moderate.banned", name => who.name),
					_ => return,
				};
				events.send(Event::Done(done.into_owned()));
			})),
			Command::ChangeChannel(channel, changes) => drop(tokio::spawn(async move {
				// If it works, the gateway tells us what is different now. That's also true for the next ones.
				if let Err(e) = api.change_channel(channel, &changes).await {
					report(&events, "Could not change the channel", e);
				}
			})),
			Command::DeleteChannel(channel) => drop(tokio::spawn(async move {
				if let Err(e) = api.delete_channel(channel).await {
					report(&events, "Could not delete the channel", e);
				}
			})),
			Command::SetOverwrite(channel, overwrite) => drop(tokio::spawn(async move {
				if let Err(e) = api.set_overwrite(channel, &overwrite).await {
					report(&events, "Could not change the permission", e);
				}
			})),
			Command::SetNotifications(guild, levels) => drop(tokio::spawn(async move {
				if let Err(e) = api.set_notifications(guild, &levels).await {
					report(&events, "Could not change the notifications", e);
				}
			})),
			Command::SetThreadNotifications { thread, flags, quiet } => drop(tokio::spawn(async move {
				if let Err(e) = api.set_thread_notifications(thread, flags, quiet).await {
					report(&events, "Could not change the notifications", e);
				}
			})),
			Command::LoadBots => drop(tokio::spawn(async move {
				let bots = explain_bots(&events, api.bots().await);
				events.send(Event::Bots(BotAnswer::List(bots)));
			})),
			Command::CreateBot(name) => drop(tokio::spawn(async move {
				let bot = explain_bots(&events, api.create_bot(&name).await);
				events.send(Event::Bots(BotAnswer::Created(bot)));
			})),
			Command::ResetBotToken { bot, proof } => drop(tokio::spawn(async move {
				let answer = match api.reset_bot_token(bot, proof.as_ref()).await {
					Err(ResetError::NeedsProof(kind)) => BotAnswer::NeedsProof(kind),
					Err(ResetError::Api(e)) => BotAnswer::NewToken {
						bot,
						result: explain_bots(&events, Err(e)),
					},
					Ok(token) => BotAnswer::NewToken { bot, result: Ok(token) },
				};
				events.send(Event::Bots(answer));
			})),
			Command::AddBot {
				bot,
				guild,
				permissions,
			} => drop(tokio::spawn(async move {
				let result = explain_bots(&events, api.add_bot(bot, guild, permissions).await);
				events.send(Event::Bots(BotAnswer::Added(result)));
			})),
			_ => {}
		}
	}

	fn stop_looking(&mut self) {
		if let Some(task) = self.looking.take() {
			task.abort();
		}
	}

	fn stop_search(&mut self) {
		if let Some(task) = self.search.take() {
			task.abort();
		}
	}
}

/// Say what went wrong in a way that helps, and notice when it's because the token stopped working.
fn explain_bots<T>(events: &Events, result: Result<T, ApiError>) -> Result<T, String> {
	result.map_err(|e| {
		if e.is_unauthorized() {
			events.send(Event::SessionExpired);
		}
		let ApiError::Server { code, body, .. } = &e else {
			return e.to_string();
		};
		let detail = body["errors"][0]["code"].as_str().unwrap_or(code);
		match detail {
			"INVALID_PASSWORD" => t!("bots.wrong_password").into_owned(),
			"BOT_ALREADY_IN_GUILD" => t!("bots.already_there").into_owned(),
			"MISSING_PERMISSIONS" => t!("bots.not_allowed").into_owned(),
			_ => e.to_string(),
		}
	})
}

/// Hand over the files that can be read, and complain about the others.
pub fn add_files(channel: Id, folder: Option<String>, paths: &[PathBuf], events: &Events) {
	let (files, errors): (Vec<_>, Vec<_>) = (paths.iter())
		.map(|path| Upload::from_path(path))
		.partition(Result::is_ok);
	if let Some(Err(e)) = errors.into_iter().next() {
		events.send(Event::Error(e));
	}
	let files: Vec<Upload> = files.into_iter().flatten().collect();
	if !files.is_empty() {
		events.send(Event::Files { channel, folder, files });
	}
}

fn encode_png(image: &Image) -> Option<Vec<u8>> {
	use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};

	let mut png = Vec::new();
	PngEncoder::new(&mut png)
		.write_image(&image.rgba, image.width, image.height, ExtendedColorType::Rgba8)
		.inspect_err(|e| tracing::warn!("Could not turn a picture into a PNG: {e}"))
		.ok()?;
	Some(png)
}

async fn login_with_password(
	http: reqwest::Client,
	server: &str,
	login: &str,
	password: &str,
) -> Result<(Api, LoginOutcome), ApiError> {
	let api = Api::discover(http, server).await?;
	let outcome = api.login(login, password).await?;
	Ok((api, outcome))
}

/// Tells the server that a sign-in was given up, also when its task is aborted.
struct HandoffGuard {
	api: Option<Arc<Api>>,
	handoff: Arc<api::Handoff>,
}

impl Drop for HandoffGuard {
	fn drop(&mut self) {
		if let Some(api) = self.api.take() {
			let handoff = Arc::clone(&self.handoff);
			tokio::spawn(async move { api.handoff_cancel(&handoff).await });
		}
	}
}

/// The person signs in on the server's own page and types a code there, and the page hands us a token.
/// Fluster never sees the password, and everything that the website supports works.
async fn login_in_browser(http: reqwest::Client, server: &str, events: &Events) -> Result<Arc<Api>, ApiError> {
	let api = Arc::new(Api::discover(http, server).await?);
	let handoff = Arc::new(api.handoff_initiate().await?);
	let mut guard = HandoffGuard {
		api: Some(Arc::clone(&api)),
		handoff: Arc::clone(&handoff),
	};

	let url = format!(
		"{}/login?desktop_handoff=1",
		api.discovery.endpoints.webapp.trim_end_matches('/')
	);
	open_in_browser(&url);
	events.send(Event::LoginCode {
		code: format_code(&handoff.code),
		url,
	});

	loop {
		sleep(Duration::from_secs(2)).await;
		match api.handoff_poll(&handoff).await {
			Ok(None) => {}
			Ok(Some(token)) => {
				guard.api = None;
				return Ok(api.with_token(token));
			}
			// The connection may just be shaky. The server ends this by itself when the code expires.
			Err(ApiError::Network(e)) => tracing::warn!("Could not check on the sign-in: {e}"),
			Err(e) => {
				guard.api = None;
				return Err(e);
			}
		}
	}
}

fn format_code(code: &str) -> String {
	match code.len() {
		8 if code.is_ascii() => format!("{}-{}", &code[..4], &code[4..]),
		_ => code.to_owned(),
	}
}

/// Right after logging in, it can take a while until the desktop has its password store.
async fn token_from_wallet(server: &str) -> Result<String, SecretError> {
	const TRIES: u32 = 15;
	let mut tries = 0;
	loop {
		let result = async { Secrets::open(true).await?.load(server).await }.await;
		tries += 1;
		match result {
			Err(SecretError::Bus(e)) if tries < TRIES => {
				tracing::info!("There's no password store yet: {e}");
				sleep(Duration::from_secs(2)).await;
			}
			result => return result,
		}
	}
}

async fn fetch_image(http: &reqwest::Client, url: &str) -> Option<Image> {
	let bytes = match Api::image(http, url).await {
		Ok(bytes) => bytes,
		Err(e) => {
			tracing::debug!("Could not get an image: {e}");
			return None;
		}
	};
	tokio::task::spawn_blocking(move || decode_image(&bytes)).await.ok()?
}

fn decode_image(bytes: &[u8]) -> Option<Image> {
	decode_image_within(bytes, 2048, 64 << 20)
}

/// Nothing if it's wider or higher than `longest`, or needs more than `memory`.
fn decode_image_within(bytes: &[u8], longest: u32, memory: u64) -> Option<Image> {
	let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
		.with_guessed_format()
		.ok()?;
	let mut limits = image::Limits::default();
	limits.max_image_width = Some(longest);
	limits.max_image_height = Some(longest);
	limits.max_alloc = Some(memory);
	reader.limits(limits);

	use image::ImageDecoder;

	let mut decoder = reader.into_decoder().ok()?;
	// Phones save photos the way the camera was held, and only write down how to turn them.
	let orientation = decoder.orientation().ok()?;
	let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
	image.apply_orientation(orientation);
	let image = image.into_rgba8();
	Some(Image {
		width: image.width(),
		height: image.height(),
		rgba: image.into_raw(),
	})
}

/// Marks one attempt to send a message. The server answers a nonce that it has seen before with the message
/// it already has, so they are never used twice.
pub fn new_nonce() -> String {
	static COUNTER: AtomicU32 = AtomicU32::new(0);
	let count = COUNTER.fetch_add(1, Ordering::Relaxed);
	format!("{}-{count}", jiff::Timestamp::now().as_microsecond())
}

/// Links come from other people, so only ones that a browser handles are opened.
pub fn open_in_browser(url: &str) {
	let is_web = reqwest::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"));
	if !is_web {
		tracing::warn!("Refused to open something that isn't a web page.");
		return;
	}
	if let Err(e) = open::that_detached(url) {
		tracing::error!("Could not open the browser: {e}");
	}
}

#[cfg(test)]
mod picture_tests {
	use super::*;

	#[test]
	fn pictures_that_are_too_big_are_refused() {
		let image = Image {
			width: 30,
			height: 20,
			rgba: vec![255; 30 * 20 * 4],
		};
		let png = encode_png(&image).unwrap();
		let same = decode_image_within(&png, 30, 1 << 20).unwrap();
		assert_eq!((same.width, same.height, same.rgba), (30, 20, image.rgba));
		assert!(decode_image_within(&png, 29, 1 << 20).is_none());
		assert!(decode_image_within(b"something else", 30, 1 << 20).is_none());
	}
}

/// These need a throwaway Fluxer server with open registration, and they make accounts on it:
///
/// `FLUSTER_TEST_SERVER=http://localhost:8080 cargo test -- --ignored`
///
/// If nobody has set the server up yet, also pass the output of `fluxerd setup-token` as `FLUSTER_TEST_SETUP_TOKEN`.
#[cfg(test)]
mod live_tests {
	use std::time::Instant;

	use serde_json::json;

	use super::*;

	struct Client {
		api: Arc<Api>,
		gateway: UnboundedSender<GatewayCommand>,
		events: mpsc::Receiver<Event>,
		expired: UnboundedReceiver<()>,
		sender: Events,
		me: Id,
	}

	impl Client {
		async fn connect(api: Arc<Api>) -> Self {
			let (sender, events) = mpsc::channel();
			let (expired_sender, expired) = unbounded_channel();
			let (gateway, commands) = unbounded_channel();
			let sender = Events {
				sender,
				presses: mpsc::channel().0,
				wake: Arc::new(|| {}),
				expired: expired_sender,
			};
			tokio::spawn(gateway::run(Arc::clone(&api), commands, sender.clone()));

			let mut client = Self {
				api,
				gateway,
				events,
				expired,
				sender,
				me: Id::default(),
			};
			client.me = client
				.wait(|update| match update {
					Update::Ready(ready) => Some(ready.user.id),
					_ => None,
				})
				.await;
			client
		}

		async fn wait<T>(&mut self, mut find: impl FnMut(Update) -> Option<T>) -> T {
			let deadline = Instant::now() + Duration::from_secs(15);
			while Instant::now() < deadline {
				while let Ok(event) = self.events.try_recv() {
					if let Event::Update(update) = event
						&& let Some(found) = find(update)
					{
						return found;
					}
				}
				sleep(Duration::from_millis(20)).await;
			}
			panic!("it never arrived");
		}
	}

	/// A new server only lets people in after its first account, the admin, has finished the setup.
	async fn finish_setup() {
		let Ok(setup_token) = std::env::var("FLUSTER_TEST_SETUP_TOKEN") else {
			return;
		};
		let admin = sign_up_with("admin", Some(setup_token)).await;
		let body = json!({"app_public": {"setup": {"configured": true}}});
		admin
			.request(reqwest::Method::PATCH, "/admin/instance/config", Some(&body), None)
			.await
			.unwrap();
	}

	async fn sign_up(name: &str) -> Arc<Api> {
		sign_up_with(name, None).await
	}

	async fn sign_up_with(name: &str, setup_token: Option<String>) -> Arc<Api> {
		let server = std::env::var("FLUSTER_TEST_SERVER").expect("FLUSTER_TEST_SERVER is not set");
		let http = Api::new_http_client().unwrap();
		let api = Api::discover(http.clone(), &server).await.unwrap();

		// Servers only allow a few new accounts an hour, so these are used again the next time.
		let (login, password) = (format!("fluster_{name}"), "correct-horse-battery-1");
		for _ in 0..30 {
			match login_with_password(http.clone(), &server, &login, password).await {
				Ok((api, LoginOutcome::Token(token))) => return api.with_token(token),
				// It also doesn't like it when someone signs in too often.
				Err(ApiError::Server { status, .. }) if status == 429 => sleep(Duration::from_secs(2)).await,
				_ => break,
			}
		}
		let body = json!({
			"username": login, "password": password, "date_of_birth": "1990-01-01", "consent": true,
			"setup_token": setup_token,
		});
		api.request_with_captcha("/auth/register", &body).await.unwrap();

		let wrong = login_with_password(http.clone(), &server, &login, "not the password").await;
		assert!(matches!(wrong, Err(ApiError::Server { .. })));

		match login_with_password(http, &server, &login, password).await.unwrap() {
			(api, LoginOutcome::Token(token)) => api.with_token(token),
			_ => panic!("unexpected two-factor authentication"),
		}
	}

	#[tokio::test]
	#[ignore = "needs a server"]
	async fn bots() {
		use crate::bots::MUSIC_BOT_PERMISSIONS;

		finish_setup().await;
		let (alice, bob) = (sign_up("alice").await, sign_up("bob").await);
		let guild = alice.create_guild("Bots").await.unwrap();

		let (bot, first) = alice.create_bot("DJ \"é\"").await.unwrap();
		// Usernames can have fewer characters than what was asked for.
		assert_eq!(bot.name, "DJ_e");
		assert!(alice.bots().await.unwrap().contains(&bot));
		assert!(!bob.bots().await.unwrap().contains(&bot));

		let reset = async |secret: Option<&str>| {
			let proof = secret.map(|secret| Proof {
				kind: ProofKind::Password,
				secret: secret.to_owned(),
			});
			alice.reset_bot_token(bot.application, proof.as_ref()).await
		};
		assert!(matches!(
			reset(None).await,
			Err(ResetError::NeedsProof(ProofKind::Password))
		));
		let (events, _answers) = mpsc::channel();
		let events = Events {
			sender: events,
			presses: mpsc::channel().0,
			wake: Arc::new(|| {}),
			expired: unbounded_channel().0,
		};
		let Err(ResetError::Api(wrong)) = reset(Some("not the password")).await else {
			panic!("any password works");
		};
		let wrong = explain_bots::<()>(&events, Err(wrong)).unwrap_err();
		assert_eq!(wrong, t!("bots.wrong_password"));
		let second = reset(Some("correct-horse-battery-1")).await.unwrap();
		assert_ne!(first, second);

		// Only the new one works.
		let as_bot = |token: &Token| alice.with_token(format!("Bot {}", token.0));
		assert!(
			as_bot(&first)
				.guild_channels(guild)
				.await
				.unwrap_err()
				.is_unauthorized()
		);
		assert!(as_bot(&second).guild_channels(guild).await.is_err());
		let add = async |api: &Api, bot: &Bot| {
			let result = api.add_bot(bot.application, guild, MUSIC_BOT_PERMISSIONS).await;
			explain_bots(&events, result)
		};
		add(&alice, &bot).await.unwrap();
		assert!(!as_bot(&second).guild_channels(guild).await.unwrap().is_empty());

		assert_eq!(add(&alice, &bot).await.unwrap_err(), t!("bots.already_there"));
		// Someone else's community.
		let (other, _) = bob.create_bot("Other").await.unwrap();
		assert_eq!(add(&bob, &other).await.unwrap_err(), t!("bots.not_allowed"));
	}
	#[tokio::test]
	#[ignore = "needs a server"]
	async fn files_and_search() {
		finish_setup().await;
		let alice = sign_up("alice").await;
		let guild = alice.create_guild("Files").await.unwrap();
		let channel = (alice.guild_channels(guild).await.unwrap().iter())
			.find(|c| c.is_text())
			.unwrap()
			.id;

		// Big enough for several parts, and not the same everywhere.
		let path = std::env::temp_dir().join(format!("fluster test {}.bin", new_nonce()));
		let content: Vec<u8> = (0..20_000_000_u32).map(|i| (i ^ (i >> 9)) as u8).collect();
		std::fs::write(&path, &content).unwrap();
		let files = [
			Upload::from_path(&path).unwrap(),
			Upload::from_png("small.png".into(), {
				let rgba = vec![200; 16 * 8 * 4];
				let (width, height) = (16, 8);
				encode_png(&Image { width, height, rgba }).unwrap()
			}),
		];
		let total = files.iter().map(|file| file.size).sum::<u64>();

		let (sender, progress) = mpsc::channel();
		let progress_sender = Progress::new(&files, move |sent| {
			let _ = sender.send(sent);
		});
		let sent = (alice.send_message(channel, "a wombat", None, &new_nonce(), &files, progress_sender)).await;
		std::fs::remove_file(&path).unwrap();
		let sent = sent.unwrap();
		assert_eq!(progress.try_iter().max(), Some(total));

		assert_eq!(sent.attachments.len(), 2);
		assert_eq!(sent.attachments[0].size, content.len() as u64);
		assert_eq!(
			(sent.attachments[1].width, sent.attachments[1].height),
			(Some(16.0), Some(8.0))
		);
		let url = sent.attachments[0].url.as_ref().unwrap();
		let downloaded = alice.http.get(url).send().await.unwrap().bytes().await.unwrap();
		assert!(downloaded == content, "the file changed on the way");

		// Without text.
		let only_file = &files[1..];
		(alice.send_message(channel, "", None, &new_nonce(), only_file, Progress::new(&[], |_| {})))
			.await
			.unwrap();

		let mut query = SearchQuery {
			guild: Some(guild),
			channel: None,
			text: "wombat".into(),
			authors: Vec::new(),
			has: vec!["file".into()],
			page: 1,
		};
		let deadline = Instant::now() + Duration::from_secs(40);
		loop {
			let results = alice.search(&query).await.unwrap();
			if !results.indexing && results.total > 0 {
				assert_eq!(results.messages[0].id, sent.id);
				break;
			}
			assert!(Instant::now() < deadline, "it's never found: {results:?}");
			sleep(Duration::from_secs(1)).await;
		}
		query.text = "platypus".into();
		assert_eq!(alice.search(&query).await.unwrap().total, 0);
	}

	/// The sound goes to the default devices, so better don't run this next to someone who sleeps. The pictures
	/// need `FLUSTER_CAMERA=test`.
	#[tokio::test(flavor = "multi_thread")]
	#[ignore = "needs a server with calls"]
	async fn two_people_call() {
		use crate::{
			call::{Calls, Effect},
			voice::{Engine, StreamId, VoiceCommand},
		};

		struct Caller {
			client: Client,
			calls: Calls,
			engine: Option<Engine>,
			sender: Events,
		}

		impl Caller {
			fn new(client: Client) -> Self {
				Self {
					sender: client.sender.clone(),
					client,
					calls: Calls::default(),
					engine: None,
				}
			}

			fn carry_out(&mut self, effects: Vec<Effect>) {
				for effect in effects {
					match effect {
						Effect::Send(Command::Voice(state)) => {
							self.client.gateway.send(GatewayCommand::Voice(state)).unwrap();
						}
						Effect::Send(_) => {}
						Effect::Connect(session, grant) => {
							self.engine = Some(Engine::start(
								session,
								grant,
								false,
								false,
								Default::default(),
								Default::default(),
								self.sender.clone(),
							));
						}
						Effect::HangUp => self.engine = None,
						Effect::Engine(command) => self.engine.as_ref().unwrap().send(command),
						Effect::Problem(problem) => eprintln!("{problem:?}"),
					}
				}
			}

			fn act(&mut self, action: impl FnOnce(&mut Calls) -> Vec<Effect>) {
				let effects = action(&mut self.calls);
				self.carry_out(effects);
			}

			async fn until(&mut self, what: &str, is_done: impl Fn(&Self) -> bool) {
				let deadline = Instant::now() + Duration::from_secs(20);
				while !is_done(self) {
					assert!(Instant::now() < deadline, "it never happened: {what}");
					while let Ok(event) = self.client.events.try_recv() {
						match event {
							Event::Update(update) => self.act(|calls| calls.on_update(&update)),
							Event::Voice(session, event) => self.act(|calls| calls.on_voice(session, event)),
							_ => {}
						}
					}
					sleep(Duration::from_millis(20)).await;
				}
			}
		}

		use crate::call::Phase;

		finish_setup().await;
		let alice = sign_up("alice").await;
		let bob = sign_up("bob").await;
		let guild = alice.create_guild("Calls").await.unwrap();
		let channels = alice.guild_channels(guild).await.unwrap();
		let text = channels.iter().find(|c| c.is_text()).unwrap().id;
		let voice = channels.iter().find(|c| c.is_voice()).unwrap().id;
		bob.accept_invite(&alice.create_invite(text, Invite::default()).await.unwrap())
			.await
			.unwrap();

		let mut alice = Caller::new(Client::connect(alice).await);
		let mut bob = Caller::new(Client::connect(bob).await);
		let is_connected = |caller: &Caller| {
			let call = caller.calls.current.as_ref().expect("the call ended");
			call.phase == Phase::Connected
		};
		alice.act(|calls| calls.join(Some(guild), voice, false));
		alice.until("alice joins", is_connected).await;
		bob.act(|calls| calls.join(Some(guild), voice, false));
		bob.until("bob joins", is_connected).await;

		// Bob sees what the camera of Alice sees.
		alice.act(Calls::toggle_camera);
		let connection = alice.calls.current.as_ref().unwrap().connection.clone().unwrap();
		let camera = StreamId {
			connection,
			is_screen: false,
		};
		let has_stream = |caller: &Caller| caller.calls.current.as_ref().unwrap().streams.contains(&camera);
		alice.until("alice sees herself", has_stream).await;
		bob.until("bob sees alice", has_stream).await;
		let frames = bob.engine.as_ref().unwrap().frames.clone();
		sleep(Duration::from_secs(3)).await;
		let picture = frames.take(&camera, 320, 320).unwrap();
		assert_eq!((picture.width, picture.height), (320, 180));
		// The test picture is mostly the same color from top to bottom, and changes from left to right.
		let pixel = |x: usize, y: usize| &picture.rgba[(y * 320 + x) * 4..][..3];
		assert_ne!(pixel(10, 90), pixel(310, 90));

		alice.act(Calls::toggle_camera);
		bob.until("the picture is gone", |bob| !has_stream(bob)).await;

		alice.act(|calls| calls.leave(&[]));
		bob.engine.as_ref().unwrap().send(VoiceCommand::Mute(true));
		assert!(bob.calls.current.is_some());
		bob.act(|calls| calls.leave(&[]));
		sleep(Duration::from_secs(1)).await;
	}

	#[tokio::test]
	#[ignore = "needs a server"]
	async fn two_people_talk() {
		finish_setup().await;
		let alice = sign_up("alice").await;
		let bob = sign_up("bob").await;
		let guild = alice.create_guild("Test guild").await.unwrap();
		let mut alice = Client::connect(alice).await;
		let mut bob = Client::connect(bob).await;

		let channels = alice.api.guild_channels(guild).await.unwrap();
		let channel = channels.iter().find(|c| c.is_text()).unwrap().id;
		let code = alice.api.create_invite(channel, Invite::default()).await.unwrap();
		bob.api.accept_invite(&code).await.unwrap();
		bob.wait(|u| matches!(u, Update::GuildCreate(g) if g.id == guild).then_some(()))
			.await;

		bob.gateway.send(GatewayCommand::Subscribe(guild)).unwrap();
		let users = vec![alice.me];
		bob.gateway
			.send(GatewayCommand::RequestMembers { guild, users })
			.unwrap();
		bob.wait(|u| matches!(u, Update::MembersSet { members, .. } if members.len() == 1).then_some(()))
			.await;

		// Reading, answering, editing, reacting, deleting.
		let hello = alice
			.api
			.send_message(
				channel,
				"hello ½ 👋",
				None,
				&new_nonce(),
				&[],
				Progress::new(&[], |_| {}),
			)
			.await
			.unwrap();
		let seen = bob
			.wait(|u| match u {
				Update::MessageCreate(m) if m.id == hello.id => Some(m),
				_ => None,
			})
			.await;
		assert_eq!(seen.content, "hello ½ 👋");
		assert_eq!(seen.author.id, alice.me);

		bob.api
			.send_message(
				channel,
				"hi!",
				Some(hello.id),
				&new_nonce(),
				&[],
				Progress::new(&[], |_| {}),
			)
			.await
			.unwrap();
		let reply = alice
			.wait(|u| match u {
				Update::MessageCreate(m) if m.kind == types::message_type::REPLY => Some(m),
				_ => None,
			})
			.await;
		assert_eq!(reply.referenced_message.as_ref().unwrap().content, "hello ½ 👋");

		alice.api.edit_message(channel, hello.id, "hello again").await.unwrap();
		let edited = bob
			.wait(|u| match u {
				Update::MessageSet(m) if m.edited_timestamp.is_some() => Some(m),
				_ => None,
			})
			.await;
		assert_eq!(edited.content, "hello again");

		bob.api.react(channel, hello.id, "👍", true).await.unwrap();
		let me = bob.me;
		alice
			.wait(|u| matches!(u, Update::ReactionAdd { user_id, .. } if user_id == me).then_some(()))
			.await;
		let history = alice.api.messages(channel, Page::Latest).await.unwrap();
		let with_reaction = history.iter().find(|m| m.id == hello.id).unwrap();
		assert_eq!(with_reaction.reactions[0].count, 1);
		assert!(!with_reaction.reactions[0].me);

		bob.api.typing(channel).await.unwrap();
		alice
			.wait(|u| matches!(u, Update::Typing { user_id, .. } if user_id == me).then_some(()))
			.await;

		bob.api.ack(channel, hello.id).await.unwrap();
		bob.wait(|u| matches!(u, Update::MessageAck(_)).then_some(())).await;

		alice.api.delete_message(channel, hello.id).await.unwrap();
		bob.wait(|u| matches!(u, Update::MessagesDelete { ids, .. } if ids == [hello.id]).then_some(()))
			.await;

		// Signing out ends the gateway session too.
		bob.api.logout().await.unwrap();
		tokio::time::timeout(Duration::from_secs(20), bob.expired.recv())
			.await
			.unwrap();
		assert!(
			bob.api
				.messages(channel, Page::Latest)
				.await
				.unwrap_err()
				.is_unauthorized()
		);
	}
}
