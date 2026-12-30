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
//! The files of a channel: folders, and what can be done with what is in them.

use std::collections::{BTreeSet, HashMap};

use rust_i18n::t;
use uing::{
	Anchor, UiContext, WidgetId, WidgetKey, WidgetReaction,
	components::ButtonColors,
	glam::{Vec4, vec2},
	parley::FontWeight,
	prelude::{FILL, HUG_ROUND, fixed},
	wk,
};
use winit::window::CursorIcon;

use super::{
	Action, ChatState, Side, View,
	composer::shorten,
	details,
	menu::{About, Card, Serious},
	viewer::Source,
	voice::CHAT_WIDTH,
};
use crate::{
	files::{self, Book, Change, Column, Entry, File, Sorting},
	gui::{
		components::{
			button::{ButtonBuilder, ButtonSize, ButtonStyle},
			icon::{PhosphorIcon, phosphor_icon, phosphor_icon_fill},
			input_field::InputFieldBuilder,
			label::Label,
		},
		set_text_input, text,
		theme::*,
	},
	net::{
		Command, NetHandle,
		files::Writer,
		transfers::TransferCommand,
		types::{Channel, Id, Update, permission},
		upload::Upload,
		viewer::Kind,
	},
	store::Store,
};

const ROW_HEIGHT: f32 = 38.0;
const FOLDER_COLOR: u32 = 0xf5a742ff;
/// How many rows outside of the screen are still drawn.
const MORE_ROWS: usize = 4;

/// What we know about the files of one channel.
#[derive(Default)]
struct Listing {
	/// The one that is open.
	folder: String,
	book: Option<Book>,
	/// All folders of the book, and the ones that only exist here because nothing is in them yet.
	folders: BTreeSet<String>,
	drafts: BTreeSet<String>,
	problem: Option<String>,
	is_busy: bool,
	/// Something else may be true by now.
	is_old: bool,
	/// Files whose messages were deleted, which the books on the server may not know yet.
	gone: BTreeSet<Id>,
}

impl Listing {
	fn set_book(&mut self, mut book: Book) {
		let now = jiff::Timestamp::now().as_millisecond();
		for file in &self.gone {
			book.remove(*file, now);
		}
		self.folders = book.folder_paths();
		self.drafts.retain(|path| !self.folders.contains(path));
		self.folders.extend(self.drafts.iter().cloned());
		self.book = Some(book);
		self.is_old = false;
		while !self.folder.is_empty() && !self.folders.contains(&self.folder) {
			self.folder = files::parent_of(&self.folder).to_owned();
		}
	}
}

/// A file that is going to be uploaded, but there's another one with its name.
pub struct Double {
	channel: Id,
	folder: String,
	file: Upload,
	old: Id,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
	File(Id),
	Folder(String),
}

/// Something has to be typed.
#[derive(Debug, Clone, PartialEq)]
pub enum Dialog {
	NewFolder,
	Move(What),
}

/// The files of all channels, as far as someone looked at them.
#[derive(Default)]
pub struct Library {
	listings: HashMap<Id, Listing>,
	sorting: Sorting,
	is_searching: bool,
	pub dialog: Option<Dialog>,
	doubles: Vec<Double>,
	/// The one that the menu is about.
	menu_folder: String,
	/// Another path belongs into the text field, or the cursor belongs into one.
	is_path_new: bool,
	is_search_new: bool,
	is_dialog_new: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Decision {
	Overwrite,
	KeepBoth,
	Skip,
}

#[derive(Debug)]
pub enum FilesAction {
	Open(String),
	Reload,
	Sort(Column),
	ToggleSearch,
	Ask(Dialog),
	CloseDialog,
	/// With what was typed.
	Submit(Dialog, String),
	Upload,
	Download(Id),
	DownloadFolder(String),
	Delete(What),
	OpenFolderMenu(String),
	/// About the first file that is there already, or about all of them.
	Decide(Decision, bool),
}

impl Library {
	/// Files with this in their names, from all channels that we know.
	pub fn all_files(&self) -> impl Iterator<Item = (Id, Id, &File)> {
		(self.listings.iter())
			.filter_map(|(channel, listing)| Some((*channel, listing.book.as_ref()?)))
			.flat_map(|(channel, book)| book.files().map(move |(id, file)| (channel, id, file)))
	}

	pub fn has_doubles(&self) -> bool {
		!self.doubles.is_empty()
	}

	/// The connection was gone, so anything could have happened.
	pub fn forget(&mut self) {
		for listing in self.listings.values_mut() {
			listing.is_busy = false;
			listing.problem = None;
			listing.is_old = true;
		}
	}
}

pub fn path_key() -> WidgetKey {
	wk!()
}

pub fn search_key() -> WidgetKey {
	wk!()
}

pub fn dialog_key() -> WidgetKey {
	wk!()
}

fn writer(store: &Store, channel: &Channel) -> Writer {
	Writer {
		me: store.me.id,
		can_pin: channel.guild_id.is_none() || store.is_allowed(channel, permission::PIN_MESSAGES),
	}
}

fn can_upload(store: &Store, channel: &Channel) -> bool {
	let may = |what| channel.guild_id.is_none() || store.is_allowed(channel, what);
	may(permission::SEND_MESSAGES) && may(permission::ATTACH_FILES) && !channel.is_locked()
}

pub fn source(channel: Id, id: Id, file: &File) -> Source {
	Source {
		channel,
		message: id,
		attachment: None,
		link: None,
		name: file.name.clone(),
		size: file.size,
		kind: Kind::of(&file.name, file.content_type.as_deref()),
	}
}

impl ChatState {
	/// The folder that is on the screen, for files that are dropped there.
	pub fn open_folder(&self) -> Option<&str> {
		let channel = self
			.channel
			.filter(|_| self.is_files_shown && self.settings_page.is_none())?;
		Some(
			self.library
				.listings
				.get(&channel)
				.map_or("", |listing| &listing.folder),
		)
	}

	/// Ask for the files of the open channel, if someone wants to see them.
	pub(super) fn load_files(&mut self, store: &Store, net: &NetHandle) {
		let is_wanted = self.is_files_shown || self.switcher.is_some();
		let channel = self.channel.filter(|_| is_wanted).and_then(|id| store.channel(id));
		let Some(channel) = channel.filter(|channel| channel.has_messages() && store.is_ready) else {
			return;
		};
		let listing = self.library.listings.entry(channel.id).or_default();
		if (listing.book.is_none() || listing.is_old) && !listing.is_busy && listing.problem.is_none() {
			listing.is_busy = true;
			let writer = writer(store, channel);
			let channel = channel.id;
			net.send(Command::LoadFiles { channel, writer });
		}
	}

	fn change_files(&mut self, channel: Id, change: Change, store: &Store, net: &NetHandle) {
		let Some(place) = store.channel(channel) else { return };
		let listing = self.library.listings.entry(channel).or_default();
		listing.is_busy = true;
		let gone = listing.gone.iter().copied().collect();
		let writer = writer(store, place);
		net.send(Command::ChangeFiles {
			channel,
			writer,
			change,
			gone,
		});
	}

	/// Somebody wanted a file, but its message isn't there anymore. The others should know that, too.
	pub fn on_file_missing(&mut self, channel: Id, file: Id, store: &Store, net: &NetHandle) {
		let book = (self.library.listings.get(&channel)).and_then(|listing| listing.book.as_ref());
		let was_there = book.is_some_and(|book| book.file(file).is_some());
		let can_pin = store.channel(channel).is_some_and(|place| writer(store, place).can_pin);
		self.on_files_gone(channel, &[file]);
		if was_there && can_pin {
			self.change_files(channel, Change::Nothing, store, net);
		}
	}

	/// The messages of these files were deleted.
	fn on_files_gone(&mut self, channel: Id, messages: &[Id]) {
		let listing = self.library.listings.entry(channel).or_default();
		listing.gone.extend(messages);
		if let Some(book) = listing.book.take() {
			let was_old = listing.is_old;
			listing.set_book(book);
			listing.is_old = was_old;
		}
	}

	pub fn on_channel_files(
		&mut self,
		channel: Id,
		is_change: bool,
		result: Result<Box<Book>, String>,
		net: &NetHandle,
	) {
		let listing = self.library.listings.entry(channel).or_default();
		listing.is_busy = false;
		let before = listing.folder.clone();
		match result {
			Ok(book) => {
				listing.problem = None;
				listing.set_book(*book);
				self.library.is_path_new |= self.channel == Some(channel) && before != listing.folder;
			}
			Err(e) if is_change => {
				// What we thought may be wrong, too.
				listing.is_old = true;
				self.show_toast(t!("files.not_changed", error => e).into_owned(), net);
			}
			Err(e) => listing.problem = Some(e),
		}
	}

	/// All of them are there now, so someone has to write that down.
	pub fn on_uploaded(&mut self, channel: Id, is_last: bool, replaced: Option<Id>, store: &Store, net: &NetHandle) {
		if let Some(file) = replaced {
			self.on_files_gone(channel, &[file]);
		}
		let can_pin = store.channel(channel).is_some_and(|place| writer(store, place).can_pin);
		if is_last && can_pin {
			self.change_files(channel, Change::Nothing, store, net);
		}
	}

	/// What others do with files.
	pub(super) fn update_files(&mut self, update: &Update, store: &Store) {
		let (channel, message) = match update {
			Update::MessageCreate(message) | Update::MessageSet(message) => (message.channel_id, message),
			Update::MessagesDelete { channel_id, ids } => {
				let book = (self.library.listings.get(channel_id)).and_then(|listing| listing.book.as_ref());
				let files: Vec<Id> = book.map_or_else(Vec::new, |book| {
					ids.iter().copied().filter(|id| book.file(*id).is_some()).collect()
				});
				if !files.is_empty() {
					self.on_files_gone(*channel_id, &files);
				}
				return;
			}
			_ => return,
		};
		let Some(listing) = self.library.listings.get_mut(&channel) else {
			return;
		};
		let is_changed_book =
			matches!(update, Update::MessageSet(_)) && files::is_book(message) && message.author.id != store.me.id;
		if is_changed_book {
			// It's loaded again when someone looks at it.
			listing.is_old = true;
		} else if let Some(book) = &mut listing.book
			&& book.read(message)
		{
			let (book, was_old) = (std::mem::take(book), listing.is_old);
			listing.set_book(book);
			listing.is_old = was_old;
		}
	}

	/// Files for a folder of a channel. The ones that are there already need a decision.
	pub fn add_uploads(&mut self, channel: Id, folder: &str, files: Vec<Upload>, net: &NetHandle) {
		let book = self
			.library
			.listings
			.get(&channel)
			.and_then(|listing| listing.book.as_ref());
		let mut too_big = None;
		for file in files {
			if let Some(max) = self.max_file_size.filter(|max| file.size > *max) {
				too_big = Some((file.name, max));
				continue;
			}
			let file = Upload {
				name: files::clean_name(&file.name),
				..file
			};
			match book.and_then(|book| book.find(folder, &file.name)) {
				Some(old) => self.library.doubles.push(Double {
					channel,
					folder: folder.to_owned(),
					file,
					old,
				}),
				None => upload(channel, folder, file, None, net),
			}
		}
		if let Some((name, max)) = too_big {
			let max = text::file_size(max);
			self.show_toast(t!("chat.file_too_big", name => name, max => max).into_owned(), net);
		}
	}

	fn decide(&mut self, decision: Decision, for_all: bool, net: &NetHandle) {
		let count = if for_all { self.library.doubles.len() } else { 1 };
		let count = count.min(self.library.doubles.len());
		let mut taken: Vec<String> = Vec::new();
		for double in self.library.doubles.drain(..count) {
			let Double {
				channel,
				folder,
				mut file,
				old,
			} = double;
			let book = self
				.library
				.listings
				.get(&channel)
				.and_then(|listing| listing.book.as_ref());
			match decision {
				Decision::Skip => {}
				Decision::Overwrite => upload(channel, &folder, file, Some(old), net),
				Decision::KeepBoth => {
					file.name = files::free_name(&file.name, |name| {
						taken.iter().any(|other| other == name)
							|| book.is_some_and(|book| book.find(&folder, name).is_some())
					});
					taken.push(file.name.clone());
					upload(channel, &folder, file, None, net);
				}
			}
		}
	}

	pub fn stop_file_search(&mut self) {
		self.library.is_searching = false;
		self.library.is_path_new = true;
	}

	pub(super) fn skip_doubles(&mut self, net: &NetHandle) {
		self.decide(Decision::Skip, true, net);
	}

	fn download(&self, channel: Id, message: Id, net: &NetHandle) {
		let listing = self.library.listings.get(&channel);
		if let Some(file) = listing.and_then(|listing| listing.book.as_ref()?.file(message)) {
			net.send(Command::Transfer(TransferCommand::Download {
				channel,
				message,
				attachment: None,
				link: None,
				name: file.name.clone(),
				size: file.size,
			}));
		}
	}

	pub(super) fn act_on_files(&mut self, action: FilesAction, store: &Store, net: &NetHandle, ui: &mut UiContext) {
		let Some(channel) = self.channel.and_then(|id| store.channel(id)) else {
			return;
		};
		let (id, can_pin) = (channel.id, writer(store, channel).can_pin);
		let listing = self.library.listings.entry(id).or_default();
		match action {
			FilesAction::Open(path) => {
				let path = files::clean_path(&path);
				self.library.is_path_new = true;
				if path.is_empty() || listing.folders.contains(&path) {
					listing.folder = path;
				} else {
					self.show_toast(t!("files.no_folder", path => path).into_owned(), net);
				}
				self.library.is_searching = false;
			}
			FilesAction::Reload => {
				listing.problem = None;
				listing.is_busy = true;
				let writer = writer(store, channel);
				net.send(Command::LoadFiles { channel: id, writer });
			}
			FilesAction::Sort(column) => {
				let sorting = &mut self.library.sorting;
				*sorting = Sorting {
					column,
					is_reversed: sorting.column == column && !sorting.is_reversed,
				};
			}
			FilesAction::ToggleSearch => {
				self.library.is_searching = !self.library.is_searching;
				self.library.is_search_new = self.library.is_searching;
			}
			FilesAction::Ask(dialog) => {
				self.library.dialog = Some(dialog);
				self.library.is_dialog_new = true;
			}
			FilesAction::CloseDialog => {
				self.library.dialog = None;
				ui.focus_on(None);
			}
			FilesAction::Submit(dialog, typed) => {
				self.library.dialog = None;
				ui.focus_on(None);
				self.submit_file_dialog(dialog, &typed, id, can_pin, store, net);
			}
			FilesAction::Upload => {
				let folder = Some(listing.folder.clone());
				net.send(Command::PickFiles(id, folder));
			}
			FilesAction::Download(file) => self.download(id, file, net),
			FilesAction::DownloadFolder(folder) => {
				let book = listing.book.iter().flat_map(Book::files);
				let inside: Vec<Id> = book
					.filter(|(_, file)| files::is_inside(&file.folder, &folder))
					.map(|(id, _)| id)
					.collect();
				for file in inside {
					self.download(id, file, net);
				}
			}
			FilesAction::Delete(What::File(file)) => self.change_files(id, Change::Remove(vec![file]), store, net),
			FilesAction::Delete(What::Folder(folder)) => {
				listing.drafts.retain(|path| !files::is_inside(path, &folder));
				listing.folders.retain(|path| !files::is_inside(path, &folder));
				let has_files = (listing.book.as_ref()).is_some_and(|book| book.size_of(&folder).0 > 0);
				if can_pin || has_files {
					self.change_files(id, Change::RemoveFolder(folder), store, net);
				}
			}
			FilesAction::OpenFolderMenu(folder) => self.library.menu_folder = folder,
			FilesAction::Decide(decision, for_all) => self.decide(decision, for_all, net),
		}
	}

	fn submit_file_dialog(
		&mut self,
		dialog: Dialog,
		typed: &str,
		channel: Id,
		can_pin: bool,
		store: &Store,
		net: &NetHandle,
	) {
		let listing = self.library.listings.entry(channel).or_default();
		let is_absolute = typed.trim_start().starts_with('/');
		let path = files::clean_path(typed);
		if path.is_empty() {
			return;
		}
		match dialog {
			Dialog::NewFolder => {
				let path = match is_absolute {
					true => path,
					false => files::join(&listing.folder, &path),
				};
				if !listing.folders.contains(&path) {
					if can_pin {
						self.change_files(channel, Change::NewFolder(path), store, net);
					} else {
						listing.drafts.insert(path.clone());
						listing.folders.insert(path);
						self.show_toast(t!("files.draft_folder").into_owned(), net);
					}
				}
			}
			Dialog::Move(What::File(file)) => {
				let (folder, name) = (files::parent_of(&path).to_owned(), files::name_of(&path).to_owned());
				let Some(book) = &listing.book else { return };
				match book.find(&folder, &name) {
					Some(other) if other != file => {
						self.show_toast(t!("files.is_taken", name => name).into_owned(), net);
					}
					_ => self.change_files(channel, Change::MoveFile { file, folder, name }, store, net),
				}
			}
			Dialog::Move(What::Folder(from)) => {
				let is_taken = listing.folders.contains(&path);
				if path == from {
				} else if files::is_inside(&path, &from) || is_taken {
					self.show_toast(t!("files.is_taken", name => path).into_owned(), net);
				} else {
					listing.drafts.retain(|draft| !files::is_inside(draft, &from));
					self.change_files(channel, Change::MoveFolder { from, to: path }, store, net);
				}
			}
		}
	}

	/// Put something into the text fields, once they're there.
	pub(super) fn fill_path(&mut self, ui: &mut UiContext) {
		let listing = self.channel.and_then(|id| self.library.listings.get(&id));
		if std::mem::take(&mut self.library.is_path_new) {
			let folder = listing.map_or("", |listing| listing.folder.as_str());
			set_text_input(ui, path_key(), &format!("/{folder}"));
			if (ui.widgets.get_id_from_key_hash(path_key().hash())).is_some_and(|id| ui.is_focus_current(id)) {
				ui.focus_on(None);
			}
		}
		if std::mem::take(&mut self.library.is_search_new) {
			set_text_input(ui, search_key(), "");
			ui.focus_on(ui.widgets.get_id_from_key_hash(search_key().hash()));
		}
	}

	/// The same for the dialog.
	pub(super) fn fill_file_dialog(&mut self, ui: &mut UiContext) {
		let listing = self.channel.and_then(|id| self.library.listings.get(&id));
		if std::mem::take(&mut self.library.is_dialog_new) {
			let (text, selected) = match &self.library.dialog {
				Some(Dialog::Move(What::File(file))) => {
					let file = listing.and_then(|listing| listing.book.as_ref()?.file(*file));
					let path = file.map(File::path).unwrap_or_default();
					let start = path.rfind('/').map_or(0, |at| at + 1);
					let end = path.rfind('.').filter(|end| *end > start).unwrap_or(path.len());
					(path, start..end)
				}
				Some(Dialog::Move(What::Folder(path))) => {
					let path = format!("/{path}");
					let start = path.rfind('/').map_or(0, |at| at + 1);
					let end = path.len();
					(path, start..end)
				}
				_ => (String::new(), 0..0),
			};
			let key = dialog_key();
			set_text_input(ui, key, &text);
			ui.focus_on(ui.widgets.get_id_from_key_hash(key.hash()));
			ui.select_input_text(key.hash(), selected);
		}
	}

	pub(super) fn show_path(&mut self) {
		self.library.is_path_new = true;
		self.library.is_searching = false;
	}
}

fn upload(channel: Id, folder: &str, file: Upload, replaces: Option<Id>, net: &NetHandle) {
	net.send(Command::Transfer(TransferCommand::Upload {
		channel,
		folder: folder.to_owned(),
		file,
		replaces,
	}));
}

pub fn file_icon(name: &str, content_type: Option<&str>) -> PhosphorIcon {
	let end = name.rsplit_once('.').map_or("", |(_, end)| end).to_lowercase();
	let is_sound = content_type.is_some_and(|kind| kind.starts_with("audio/"))
		|| matches!(end.as_str(), "mp3" | "ogg" | "opus" | "wav" | "flac" | "m4a" | "aac");
	match Kind::of(name, content_type) {
		Some(Kind::Image) => PhosphorIcon::Image,
		Some(Kind::Pdf) => PhosphorIcon::FilePdf,
		Some(Kind::Media) if is_sound => PhosphorIcon::MusicNotes,
		Some(Kind::Media) => PhosphorIcon::FilmStrip,
		Some(Kind::Text) if matches!(end.as_str(), "txt" | "md" | "markdown" | "log") => PhosphorIcon::FileText,
		Some(Kind::Text) => PhosphorIcon::FileCode,
		None => PhosphorIcon::File,
	}
}

/// Next to the messages, or in their place next to a call.
pub fn panel(view: &View, ui: &mut UiContext, channel: &Channel) -> WidgetReaction {
	let theme = view.theme;
	let library = &view.chat.library;
	let nothing = Listing::default();
	let listing = library.listings.get(&channel.id).unwrap_or(&nothing);
	let act = |action: FilesAction| view.act(Action::Files(action));

	let is_dragging = view.chat.is_dragging;
	let border = match is_dragging {
		true => (theme.brand_primary, Vec4::splat(2.0)),
		false => (theme.background_modifier_accent, Vec4::new(0.0, 0.0, 0.0, 1.0)),
	};
	let panel = (ui.build_widget(wk!()))
		.size_wh(fixed(CHAT_WIDTH), FILL)
		.flex_col(0.0)
		.color(theme.background_secondary)
		.border(border.0, border.1, Vec4::ZERO)
		.clip_content()
		.build();
	details::tabs(view, ui, panel.id(), channel, Some(Side::Files));

	let top = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_col(SPACING_2)
		.pad_all(SPACING_3)
		.build();
	let info = match &listing.book {
		_ if is_dragging => t!("files.drop", folder => format!("/{}", listing.folder)),
		Some(book) => {
			let (count, size) = book.size_of(&listing.folder);
			match count {
				0 => t!("files.info_empty"),
				1 => t!("files.info_one", size => text::file_size(size)),
				_ => t!("files.info", count => count, size => text::file_size(size)),
			}
		}
		None => t!("chat.loading"),
	};
	let row = ui.build_widget(wk!()).size_hug_round().flex_row(SPACING_2).build();
	let icon = phosphor_icon(ui, wk!(), PhosphorIcon::Info, 14.0, theme.text_tertiary)
		.center()
		.build();
	ui.add_child(row, icon);
	let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
	let info = ui.label(wk!(), &info, &tp).center().build();
	ui.add_child(row, info);
	ui.add_child(top, row);

	let tools = (ui.build_widget(wk!()))
		.size_wh(FILL, HUG_ROUND)
		.flex_row(SPACING_1)
		.build();
	let tool = |ui: &mut UiContext, key: WidgetKey, icon: PhosphorIcon, is_on: bool| {
		let button = (ButtonBuilder::new())
			.style(match is_on {
				true => ButtonStyle::Secondary,
				false => ButtonStyle::GhostMuted,
			})
			.size(ButtonSize::Small)
			.icon_start(Some(icon))
			.anchorigin(Anchor::CENTER)
			.build(ui, theme, key);
		ui.add_child(tools, button);
		button.l_clicked()
	};
	if tool(ui, wk!(), PhosphorIcon::ArrowClockwise, listing.is_busy) && !listing.is_busy {
		act(FilesAction::Reload);
	}
	let may_upload = can_upload(view.store, channel);
	if may_upload && tool(ui, wk!(), PhosphorIcon::UploadSimple, false) {
		act(FilesAction::Upload);
	}
	if tool(ui, wk!(), PhosphorIcon::MagnifyingGlass, library.is_searching) {
		act(FilesAction::ToggleSearch);
	}
	if !listing.folder.is_empty() && tool(ui, wk!(), PhosphorIcon::ArrowUp, false) {
		act(FilesAction::Open(files::parent_of(&listing.folder).to_owned()));
	}
	let query = if library.is_searching {
		let field = (InputFieldBuilder::new())
			.placeholder(Some(&t!("files.search")))
			.build(ui, theme, search_key());
		ui.add_child(tools, field);
		ui.get_text_input_content(search_key().hash())
			.unwrap_or_default()
			.to_owned()
	} else {
		let field = (InputFieldBuilder::new())
			.placeholder(Some("/"))
			.build(ui, theme, path_key());
		ui.add_child(tools, field);
		if view.chat.submit_path {
			let path = ui.get_text_input_content(path_key().hash()).unwrap_or_default();
			act(FilesAction::Open(path.to_owned()));
		}
		String::new()
	};
	if may_upload && tool(ui, wk!(), PhosphorIcon::FolderPlus, false) {
		act(FilesAction::Ask(Dialog::NewFolder));
	}
	ui.add_child(top, tools);

	let columns = ui.build_widget(wk!()).size_hug_round().flex_row(SPACING_2).build();
	let all = [
		(Column::Name, t!("files.name")),
		(Column::Size, t!("files.size")),
		(Column::Date, t!("files.date")),
	];
	for (i, (column, label)) in all.into_iter().enumerate() {
		let is_chosen = library.sorting.column == column;
		let button = (ButtonBuilder::new())
			.style(match is_chosen {
				true => ButtonStyle::Secondary,
				false => ButtonStyle::GhostMuted,
			})
			.size(ButtonSize::Small)
			.label(Some(&label))
			.icon_end(is_chosen.then_some(match library.sorting.is_reversed {
				true => PhosphorIcon::CaretDown,
				false => PhosphorIcon::CaretUp,
			}))
			.build(ui, theme, wk!(i));
		if button.l_clicked() {
			act(FilesAction::Sort(column));
		}
		ui.add_child(columns, button);
	}
	ui.add_child(top, columns);
	ui.add_child(panel, top);

	let note = |ui: &mut UiContext, text: &str| {
		let holder = (ui.build_widget(wk!()))
			.size_wh(FILL, HUG_ROUND)
			.pad_hv(SPACING_4, SPACING_4)
			.build();
		let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary).multiline();
		let text = ui.label(wk!(), text, &tp).size_wh(FILL, HUG_ROUND).build();
		ui.add_child(holder, text);
		ui.add_child(panel, holder);
	};
	if let Some(problem) = &listing.problem {
		note(ui, &t!("files.not_loaded", error => problem));
		return panel;
	}
	let nothing = Book::default();
	let book = listing.book.as_ref().unwrap_or(&nothing);
	let entries = book.list(&listing.folders, &listing.folder, &query, library.sorting);
	if entries.is_empty() {
		if listing.book.is_some() {
			note(
				ui,
				&match () {
					_ if !query.trim().is_empty() => t!("search.nothing"),
					_ if may_upload => t!("files.empty"),
					_ => t!("files.empty_read_only"),
				},
			);
		}
		return panel;
	}
	let list = rows(
		view,
		ui,
		channel,
		book,
		&listing.folder,
		&entries,
		!query.trim().is_empty(),
	);
	ui.add_child(panel, list);
	panel
}

/// Only the ones on the screen are really there.
fn rows(
	view: &View,
	ui: &mut UiContext,
	channel: &Channel,
	book: &Book,
	folder: &str,
	entries: &[Entry],
	with_place: bool,
) -> WidgetReaction {
	// Another folder starts at its top again.
	let list_key = wk!([wk!(channel.id.0)], [folder]);
	let content_key = wk!([list_key]);
	let rect = |key: WidgetKey| Some(ui.widgets.get_from_key_hash(key.hash())?.solved_rect());
	let (first, count) = match (rect(list_key), rect(content_key)) {
		(Some(list), Some(content)) if list.size.y > 0.0 => (
			((list.pos.y - content.pos.y) / ROW_HEIGHT).max(0.0) as usize,
			(list.size.y / ROW_HEIGHT) as usize,
		),
		_ => {
			ui.request_next_frame();
			(0, 30)
		}
	};
	let list = (ui.build_widget(list_key))
		.size_fill()
		.pad_trbl(0.0, SPACING_2, SPACING_2, SPACING_2)
		.clip_content()
		.scrollable()
		.build();
	let content = (ui.build_widget(content_key))
		.size_wh(FILL, fixed(entries.len() as f32 * ROW_HEIGHT))
		.build();
	let first = first.saturating_sub(MORE_ROWS);
	for (i, entry) in entries.iter().enumerate().skip(first).take(count + 2 * MORE_ROWS + 1) {
		let row = row(view, ui, channel, book, entry, with_place);
		let place = (ui.build_widget(wk!([content_key], i)))
			.size_wh(FILL, fixed(ROW_HEIGHT))
			.pos(vec2(0.0, i as f32 * ROW_HEIGHT))
			.build();
		ui.add_child(place, row);
		ui.add_child(content, place);
	}
	ui.add_child(list, content);
	list
}

fn row(
	view: &View,
	ui: &mut UiContext,
	channel: &Channel,
	book: &Book,
	entry: &Entry,
	with_place: bool,
) -> WidgetReaction {
	let theme = view.theme;
	let act = |action: FilesAction| view.act(Action::Files(action));
	let key = match entry {
		Entry::Folder(path) => wk!([wk!()], [path]),
		Entry::File(id, _) => wk!(id.0),
	};
	let is_open = match entry {
		Entry::Folder(path) => {
			(view.chat.menu).is_some_and(|menu| menu.about == About::Folder) && view.chat.library.menu_folder == **path
		}
		Entry::File(id, _) => (view.chat.menu).is_some_and(|menu| menu.about == About::File(*id)),
	};
	let colors = ButtonColors {
		regular: (
			if is_open {
				theme.background_modifier_selected
			} else {
				TRANSPARENT_BLACK
			},
			TRANSPARENT_BLACK,
		),
		hovered: (theme.background_modifier_hover, TRANSPARENT_BLACK),
		pressed: (theme.background_modifier_selected, TRANSPARENT_BLACK),
	};
	let row = (ui.btn_box(key, colors))
		.size_wh(FILL, fixed(ROW_HEIGHT - 2.0))
		.pad_hv(SPACING_2, 0.0)
		.border_radius(Vec4::splat(RADIUS_MD))
		.cursor_icons(CursorIcon::Pointer, CursorIcon::Pointer)
		.clip_content()
		.build();

	// Long names end before the size and the date.
	let facts_key = wk!([key]);
	let width = |key: WidgetKey| Some(ui.widgets.get_from_key_hash(key.hash())?.solved_rect().size.x);
	let space = width(key).unwrap_or(0.0) - width(facts_key).unwrap_or(0.0) - 2.0 * SPACING_2;
	let left = (ui.build_widget(wk!([key])))
		.size_wh(fixed(space.max(0.0)), HUG_ROUND)
		.flex_row(SPACING_2)
		.center_left()
		.clip_content()
		.build();
	let icon = match entry {
		Entry::Folder(_) => phosphor_icon_fill(ui, wk!([key]), PhosphorIcon::Folder, 20.0, FOLDER_COLOR),
		Entry::File(_, file) => {
			let icon = file_icon(&file.name, file.content_type.as_deref());
			phosphor_icon(ui, wk!([key]), icon, 20.0, theme.text_secondary)
		}
	};
	let icon = icon.center().build();
	ui.add_child(left, icon);
	let labels = ui
		.build_widget(wk!([key]))
		.size_hug_round()
		.flex_col(0.0)
		.center()
		.build();
	let tp = theme.tp_regular(FONT_SIZE_SM);
	let name = ui
		.label(wk!([key]), &shorten(entry.name()), &tp)
		.not_selectable()
		.build();
	ui.add_child(labels, name);
	let place = match entry {
		Entry::Folder(path) => files::parent_of(path),
		Entry::File(_, file) => &file.folder,
	};
	if with_place && !place.is_empty() {
		let tp = theme.tp_regular(10.0).color(theme.text_tertiary);
		let place = ui.label(wk!([key]), &format!("/{place}"), &tp).not_selectable().build();
		ui.add_child(labels, place);
	}
	ui.add_child(left, labels);
	ui.add_child(row, left);

	let right = (ui.build_widget(facts_key))
		.size_hug_round()
		.flex_row(SPACING_3)
		.pad_trbl(0.0, 0.0, 0.0, SPACING_2)
		.center_right()
		.build();
	let facts = match entry {
		Entry::Folder(path) => {
			let (count, size) = book.size_of(path);
			let count = match count {
				1 => t!("files.count_one"),
				_ => t!("files.count", count => count),
			};
			[count.into_owned(), text::file_size(size)]
		}
		Entry::File(id, file) => {
			let date = details::created_at(*id).map(|date| date.strftime("%d %b %Y").to_string());
			[text::file_size(file.size), date.unwrap_or_default()]
		}
	};
	let tp = theme.tp_regular(FONT_SIZE_XS).color(theme.text_tertiary);
	for (i, fact) in facts.iter().enumerate() {
		let fact = ui.label(wk!([key], i), fact, &tp).not_selectable().center().build();
		ui.add_child(right, fact);
	}
	let mut is_downloading = false;
	if row.hovered() {
		let download = (ButtonBuilder::new())
			.style(ButtonStyle::GhostMuted)
			.size(ButtonSize::Small)
			.icon_start(Some(PhosphorIcon::DownloadSimple))
			.anchorigin(Anchor::CENTER)
			.build(ui, theme, wk!([key]));
		is_downloading = download.l_clicked();
		ui.add_child(right, download);
	}
	ui.add_child(row, right);

	match entry {
		Entry::Folder(path) if is_downloading => act(FilesAction::DownloadFolder((*path).to_owned())),
		Entry::Folder(path) if row.l_clicked() => act(FilesAction::Open((*path).to_owned())),
		Entry::Folder(path) if row.r_clicked() => {
			act(FilesAction::OpenFolderMenu((*path).to_owned()));
			view.offer_menu_about(ui, &row, About::Folder);
		}
		Entry::File(id, _) if is_downloading => act(FilesAction::Download(*id)),
		Entry::File(id, file) if row.l_clicked() => match source(channel.id, *id, file) {
			source if source.kind.is_some() => view.act(Action::Look(source)),
			_ => act(FilesAction::Download(*id)),
		},
		Entry::File(id, _) => view.offer_menu_about(ui, &row, About::File(*id)),
		Entry::Folder(_) => {}
	}
	row
}

/// After a right click on a file.
pub fn file_menu(card: &Card, ui: &mut UiContext, channel: &Channel, id: Id) {
	let view = card.view;
	let listing = view.chat.library.listings.get(&channel.id);
	let Some(file) = listing.and_then(|listing| listing.book.as_ref()?.file(id)) else {
		// It was deleted just now.
		return view.act(Action::CloseMenu);
	};
	let store = view.store;
	let act = |action: FilesAction| card.finish(Action::Files(action));
	let icon = file_icon(&file.name, file.content_type.as_deref());
	let icon = phosphor_icon(ui, wk!(), icon, 20.0, view.theme.text_tertiary)
		.center()
		.build();
	let by = store.user_name(channel.guild_id, file.by);
	card.head(
		ui,
		icon,
		&shorten(&file.name),
		&format!("{} · {by}", text::file_size(file.size)),
	);

	let source = source(channel.id, id, file);
	if source.kind.is_some() && card.item(ui, wk!(), PhosphorIcon::Eye, &t!("files.look")) {
		card.finish(Action::Look(source));
	}
	if card.item(ui, wk!(), PhosphorIcon::DownloadSimple, &t!("files.download")) {
		act(FilesAction::Download(id));
	}
	let is_saved = view.chat.is_saved(id);
	if card.item(ui, wk!(), PhosphorIcon::BookmarkSimple, &save_label(is_saved)) {
		card.finish(Action::Save(channel.id, id, !is_saved));
	}
	if card.item(ui, wk!(), PhosphorIcon::ChatCircle, &t!("files.show_message")) {
		card.finish(Action::OpenMessage(channel.id, id));
	}
	let may_change = file.by == store.me.id || writer(store, channel).can_pin;
	let may_delete = file.by == store.me.id || store.is_allowed(channel, permission::MANAGE_MESSAGES);
	if may_change || may_delete {
		card.line(ui, wk!());
	}
	if may_change && card.item(ui, wk!(), PhosphorIcon::PencilSimple, &t!("files.move")) {
		act(FilesAction::Ask(Dialog::Move(What::File(id))));
	}
	if may_delete && card.serious(ui, wk!(), PhosphorIcon::Trash, &t!("files.delete"), Serious::DeleteFile) {
		act(FilesAction::Delete(What::File(id)));
	}
}

pub fn save_label(is_saved: bool) -> std::borrow::Cow<'static, str> {
	match is_saved {
		true => t!("message.unsave"),
		false => t!("message.save"),
	}
}

pub fn folder_menu(card: &Card, ui: &mut UiContext, channel: &Channel) {
	let view = card.view;
	let folder = view.chat.library.menu_folder.clone();
	let listing = view.chat.library.listings.get(&channel.id);
	let Some(listing) = listing.filter(|listing| listing.folders.contains(&folder)) else {
		return view.act(Action::CloseMenu);
	};
	let act = |action: FilesAction| card.finish(Action::Files(action));
	let icon = phosphor_icon_fill(ui, wk!(), PhosphorIcon::Folder, 20.0, FOLDER_COLOR)
		.center()
		.build();
	card.head(ui, icon, &shorten(files::name_of(&folder)), "");

	if card.item(ui, wk!(), PhosphorIcon::FolderOpen, &t!("files.open")) {
		act(FilesAction::Open(folder.clone()));
	}
	let inside: Vec<&File> = (listing.book.iter().flat_map(Book::files))
		.map(|(_, file)| file)
		.filter(|file| files::is_inside(&file.folder, &folder))
		.collect();
	if !inside.is_empty() && card.item(ui, wk!(), PhosphorIcon::DownloadSimple, &t!("files.download_all")) {
		act(FilesAction::DownloadFolder(folder.clone()));
	}
	let is_mine = inside.iter().all(|file| file.by == view.store.me.id);
	let may_move = is_mine || writer(view.store, channel).can_pin;
	let may_delete = is_mine || view.store.is_allowed(channel, permission::MANAGE_MESSAGES);
	if may_move || may_delete {
		card.line(ui, wk!());
	}
	if may_move && card.item(ui, wk!(), PhosphorIcon::PencilSimple, &t!("files.move")) {
		act(FilesAction::Ask(Dialog::Move(What::Folder(folder.clone()))));
	}
	let label = match inside.len() {
		0 => t!("files.delete"),
		1 => t!("files.delete_folder_one"),
		count => t!("files.delete_folder", count => count),
	};
	if may_delete && card.serious(ui, wk!(), PhosphorIcon::Trash, &label, Serious::DeleteFile) {
		act(FilesAction::Delete(What::Folder(folder)));
	}
}

/// Asks for a name, or what to do with files that are there already.
pub fn dialogs(view: &View, ui: &mut UiContext, root: WidgetId) {
	let library = &view.chat.library;
	if let Some(dialog) = &library.dialog {
		let widget = name_dialog(view, ui, dialog);
		ui.add_child(root, widget);
	} else if let Some(double) = library.doubles.first() {
		let widget = double_dialog(view, ui, double, library.doubles.len());
		ui.add_child(root, widget);
	}
}

/// Returns what covers everything, the card on it, and a row for buttons that isn't there yet.
fn dialog_card(
	view: &View,
	ui: &mut UiContext,
	key: WidgetKey,
	title: &str,
	about: &str,
) -> (WidgetReaction, WidgetReaction, WidgetReaction) {
	let theme = view.theme;
	let cover = (ui.build_widget(key)).size_fill().color(0x000000a0).clickable().build();
	let card = (ui.build_widget(wk!([key])))
		.size_wh(fixed(480.0), HUG_ROUND)
		.flex_col(SPACING_4)
		.pad_all(SPACING_6)
		.color(theme.background_secondary_lighter)
		.border(theme.background_modifier_accent, Vec4::ONE, Vec4::splat(RADIUS_LG))
		.clickable()
		.center()
		.build();
	let tp = theme.tp_regular(20.0).font_weight(FontWeight::SEMI_BOLD);
	let title = ui.label(wk!([key]), title, &tp).build();
	ui.add_child(card, title);
	let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_secondary).multiline();
	let about = ui.label(wk!([key]), about, &tp).size_wh(FILL, HUG_ROUND).build();
	ui.add_child(card, about);
	let buttons = (ui.build_widget(wk!([key])))
		.size_hug_round()
		.flex_row(SPACING_2)
		.anchorigin(Anchor::CENTER_RIGHT)
		.build();
	ui.add_child(cover, card);
	(cover, card, buttons)
}

fn name_dialog(view: &View, ui: &mut UiContext, dialog: &Dialog) -> WidgetReaction {
	let theme = view.theme;
	let act = |action: FilesAction| view.act(Action::Files(action));
	let (title, about, label) = match dialog {
		Dialog::NewFolder => (t!("files.new_folder"), t!("files.new_folder_about"), t!("files.create")),
		Dialog::Move(_) => (t!("files.move"), t!("files.move_about"), t!("edit.save")),
	};
	let (cover, card, buttons) = dialog_card(view, ui, wk!(), &title, &about);
	let field = InputFieldBuilder::new().build(ui, theme, dialog_key());
	ui.add_child(card, field);
	let cancel = (ButtonBuilder::new())
		.style(ButtonStyle::Secondary)
		.label(Some(&t!("share.cancel")))
		.build(ui, theme, wk!());
	if cancel.l_clicked() {
		act(FilesAction::CloseDialog);
	}
	ui.add_child(buttons, cancel);
	let save = ButtonBuilder::new().label(Some(&label)).build(ui, theme, wk!());
	if save.l_clicked() || view.chat.submit_menu {
		let typed = ui.get_text_input_content(dialog_key().hash()).unwrap_or_default();
		act(FilesAction::Submit(dialog.clone(), typed.to_owned()));
	}
	ui.add_child(buttons, save);
	ui.add_child(card, buttons);
	cover
}

fn double_dialog(view: &View, ui: &mut UiContext, double: &Double, count: usize) -> WidgetReaction {
	let theme = view.theme;
	let listing = view.chat.library.listings.get(&double.channel);
	let old = listing.and_then(|listing| listing.book.as_ref()?.file(double.old));
	let title = t!("files.exists", name => shorten(&double.file.name));
	let (old_size, old_by) = old.map_or((0, Id(0)), |file| (file.size, file.by));
	let channel = view.store.channel(double.channel);
	let about = t!(
		"files.exists_about",
		folder => format!("/{}", double.folder),
		old => text::file_size(old_size),
		name => view.store.user_name(channel.and_then(|c| c.guild_id), old_by),
		new => text::file_size(double.file.size)
	);
	let (cover, card, buttons) = dialog_card(view, ui, wk!(), &title, &about);
	let may_delete = old_by == view.store.me.id
		|| channel.is_some_and(|channel| view.store.is_allowed(channel, permission::MANAGE_MESSAGES));
	let choices = [
		(Decision::Skip, ButtonStyle::Secondary, t!("files.skip")),
		(Decision::KeepBoth, ButtonStyle::Secondary, t!("files.keep_both")),
		(Decision::Overwrite, ButtonStyle::Primary, t!("files.overwrite")),
	];
	// For everything at once, there's another row.
	for for_all in [false, true] {
		if for_all && count < 2 {
			break;
		}
		let row = match for_all {
			false => buttons,
			true => {
				let tp = theme.tp_regular(FONT_SIZE_SM).color(theme.text_tertiary);
				let text = ui.label(wk!(), &t!("files.for_all", count => count), &tp).build();
				ui.add_child(card, text);
				(ui.build_widget(wk!()))
					.size_hug_round()
					.flex_row(SPACING_2)
					.anchorigin(Anchor::CENTER_RIGHT)
					.build()
			}
		};
		for (i, (decision, style, label)) in choices.iter().enumerate() {
			if *decision == Decision::Overwrite && !may_delete {
				continue;
			}
			let button = (ButtonBuilder::new())
				.style(if for_all { ButtonStyle::Secondary } else { *style })
				.label(Some(label))
				.build(ui, theme, wk!([wk!(usize::from(for_all))], i));
			if button.l_clicked() {
				view.act(Action::Files(FilesAction::Decide(*decision, for_all)));
			}
			ui.add_child(row, button);
		}
		ui.add_child(card, row);
	}
	cover
}
