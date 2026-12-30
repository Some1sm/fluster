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

//! The files of a channel, with folders, inside of the channel itself.
//!
//! Every file is the attachment of a silent message that says where the file belongs, so people with another client can
//! get it too. Going through all messages of a channel would take forever, so there are also books: lists of everything
//! that is there. Each person who may pin messages has one of their own, in a pinned message that only they can edit.
//! What is true is whatever changed last in any of the books, and in the messages that came after them.

use std::{
	cmp::Ordering,
	collections::{BTreeMap, BTreeSet},
};

use serde::{Deserialize, Serialize};

use crate::net::types::{Id, Message, message_type};

const MARK: &str = "📁 `/";
/// What the file with a book is called.
pub const BOOK_NAME: &str = "fluster-files.json";
/// So that nobody wonders what this message is.
pub const BOOK_TEXT: &str = "📁 **Files of this channel**\nFluster keeps its list of files and folders here, so please leave this message alone.";
/// Newer versions of Fluster may write something that we would break.
const VERSION: u32 = 1;
/// How long to remember what was deleted, in milliseconds. After that, nobody should have it in their book anymore.
const FORGET_AFTER: i64 = 180 * 24 * 60 * 60 * 1000;
const MAX_NAME: usize = 200;
const MAX_PATH: usize = 1000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct File {
	/// Without a slash at the start or the end. Nothing means that it's in no folder.
	#[serde(default)]
	pub folder: String,
	pub name: String,
	pub size: u64,
	#[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
	pub content_type: Option<String>,
	pub by: Id,
	/// When something about this entry changed, in milliseconds.
	#[serde(rename = "t")]
	changed: i64,
	#[serde(rename = "gone", default, skip_serializing_if = "is_false")]
	is_gone: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Folder {
	#[serde(rename = "t")]
	changed: i64,
	#[serde(rename = "gone", default, skip_serializing_if = "is_false")]
	is_gone: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(value: &bool) -> bool {
	!value
}

/// Everything about the files of a channel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
	#[serde(rename = "v")]
	version: u32,
	/// All messages up to this one are in here.
	pub seen: Id,
	/// Each file has the number of its message.
	files: BTreeMap<Id, File>,
	/// Folders without any files would be gone otherwise.
	folders: BTreeMap<String, Folder>,
}

/// What someone does with files, apart from uploading them.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
	/// Only write down what is new.
	Nothing,
	NewFolder(String),
	/// The files in it have to be deleted on their own.
	RemoveFolder(String),
	/// Into another folder, or to another name.
	MoveFile {
		file: Id,
		folder: String,
		name: String,
	},
	MoveFolder {
		from: String,
		to: String,
	},
	Remove(Vec<Id>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Column {
	#[default]
	Name,
	Size,
	Date,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sorting {
	pub column: Column,
	pub is_reversed: bool,
}

/// One line in a folder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Entry<'a> {
	Folder(&'a str),
	File(Id, &'a File),
}

impl Entry<'_> {
	pub fn name(&self) -> &str {
		match self {
			Self::Folder(path) => name_of(path),
			Self::File(_, file) => &file.name,
		}
	}
}

impl File {
	/// Where it is, starting with a slash.
	pub fn path(&self) -> String {
		format!("/{}", join(&self.folder, &self.name))
	}
}

impl Book {
	/// Only what this version of Fluster knows everything about can be changed.
	pub fn is_from_the_future(&self) -> bool {
		self.version > VERSION
	}

	/// Take in what another book says, if it's newer.
	pub fn merge(&mut self, other: Self) {
		self.version = self.version.max(other.version);
		self.seen = self.seen.max(other.seen);
		for (id, file) in other.files {
			self.set_file(id, file);
		}
		for (path, folder) in other.folders {
			match self.folders.get(&path) {
				Some(ours) if (ours.changed, ours.is_gone) >= (folder.changed, folder.is_gone) => {}
				_ => drop(self.folders.insert(path, folder)),
			}
		}
	}

	fn set_file(&mut self, id: Id, file: File) {
		match self.files.get(&id) {
			// When both happened at the same time, deleting wins.
			Some(ours) if (ours.changed, ours.is_gone) >= (file.changed, file.is_gone) => {}
			_ => drop(self.files.insert(id, file)),
		}
	}

	/// Take in a message, if it's one with a file. Returns whether it is.
	pub fn read(&mut self, message: &Message) -> bool {
		let Some(file) = read_message(message) else {
			return false;
		};
		self.set_file(message.id, file);
		true
	}

	/// The number of a file is all that's left of it.
	pub fn remove(&mut self, id: Id, now: i64) -> bool {
		match self.files.get_mut(&id) {
			Some(file) if !file.is_gone => {
				(file.is_gone, file.changed) = (true, now.max(file.changed));
				true
			}
			_ => false,
		}
	}

	/// The version of our own book, which is the only one that we can write.
	pub fn change(&mut self, change: &Change, now: i64) {
		self.version = VERSION;
		match change {
			Change::Nothing => {}
			Change::NewFolder(path) => self.set_folder(path, now, false),
			Change::RemoveFolder(path) => {
				let inside: Vec<String> = (self.folder_paths().into_iter())
					.filter(|folder| is_inside(folder, path))
					.collect();
				for folder in inside {
					self.set_folder(&folder, now, true);
				}
			}
			Change::MoveFile { file, folder, name } => {
				if let Some(file) = self.files.get_mut(file) {
					file.folder.clone_from(folder);
					file.name.clone_from(name);
					file.changed = now.max(file.changed + 1);
				}
				self.keep_folder(folder, now);
			}
			Change::MoveFolder { from, to } => {
				let moved = |path: &str| join(to, path[from.len()..].trim_start_matches('/'));
				let inside: Vec<String> = (self.folder_paths().into_iter())
					.filter(|folder| is_inside(folder, from))
					.collect();
				for folder in inside {
					self.set_folder(&folder, now, true);
					self.set_folder(&moved(&folder), now, false);
				}
				for file in self.files.values_mut() {
					if is_inside(&file.folder, from) {
						file.folder = moved(&file.folder);
						file.changed = now.max(file.changed + 1);
					}
				}
			}
			Change::Remove(files) => {
				for file in files {
					self.remove(*file, now);
				}
			}
		}
		// A folder shouldn't disappear only because its last file did.
		for path in self.folder_paths() {
			self.keep_folder(&path, now);
		}
		self.files
			.retain(|_, file| !file.is_gone || now - file.changed < FORGET_AFTER);
		(self.folders).retain(|_, folder| !folder.is_gone || now - folder.changed < FORGET_AFTER);
	}

	fn set_folder(&mut self, path: &str, now: i64, is_gone: bool) {
		if !path.is_empty() {
			let changed = self.folders.get(path).map_or(now, |old| now.max(old.changed + 1));
			self.folders.insert(path.to_owned(), Folder { changed, is_gone });
		}
	}

	fn keep_folder(&mut self, path: &str, now: i64) {
		if self.folders.get(path).is_none_or(|folder| folder.is_gone) {
			self.set_folder(path, now, false);
		}
	}

	pub fn file(&self, id: Id) -> Option<&File> {
		self.files.get(&id).filter(|file| !file.is_gone)
	}

	pub fn files(&self) -> impl Iterator<Item = (Id, &File)> {
		self.files
			.iter()
			.filter(|(_, file)| !file.is_gone)
			.map(|(id, f)| (*id, f))
	}

	/// All folders, also the ones that only have other folders in them.
	pub fn folder_paths(&self) -> BTreeSet<String> {
		let known = (self.folders.iter()).filter(|(_, folder)| !folder.is_gone);
		let known = known.map(|(path, _)| path.as_str());
		let used = self.files().map(|(_, file)| file.folder.as_str());
		let mut all = BTreeSet::new();
		for mut path in known.chain(used) {
			while !path.is_empty() && all.insert(path.to_owned()) {
				path = parent_of(path);
			}
		}
		all
	}

	/// How many files are in a folder and in the ones inside of it, and how big they are together.
	pub fn size_of(&self, folder: &str) -> (usize, u64) {
		(self.files().filter(|(_, file)| is_inside(&file.folder, folder)))
			.fold((0, 0), |(count, size), (_, file)| (count + 1, size + file.size))
	}

	/// The file with this name in this folder.
	pub fn find(&self, folder: &str, name: &str) -> Option<Id> {
		(self.files())
			.find(|(_, file)| file.folder == folder && file.name.eq_ignore_ascii_case(name))
			.map(|(id, _)| id)
	}

	/// What is in a folder, folders first. With something to look for, it's everything below it with that in its name.
	pub fn list<'a>(
		&'a self,
		folders: &'a BTreeSet<String>,
		folder: &str,
		query: &str,
		sorting: Sorting,
	) -> Vec<Entry<'a>> {
		let query = query.trim().to_lowercase();
		let is_wanted = |name: &str, place: &str| match query.is_empty() {
			true => place == folder,
			false => is_inside(place, folder) && name.to_lowercase().contains(&query),
		};
		let folders = (folders.iter())
			.filter(|path| *path != folder && is_wanted(name_of(path), parent_of(path)))
			.map(|path| Entry::Folder(path));
		let files = (self.files())
			.filter(|(_, file)| is_wanted(&file.name, &file.folder))
			.map(|(id, file)| Entry::File(id, file));
		let mut all: Vec<Entry> = folders.chain(files).collect();
		all.sort_by(|a, b| {
			let by_name = compare_names(a.name(), b.name());
			let order = match (a, b) {
				(Entry::Folder(_), Entry::File(..)) => return Ordering::Less,
				(Entry::File(..), Entry::Folder(_)) => return Ordering::Greater,
				(Entry::File(a, one), Entry::File(b, other)) => match sorting.column {
					Column::Name => by_name,
					Column::Size => one.size.cmp(&other.size).then(by_name),
					Column::Date => a.cmp(b),
				},
				// Folders have neither a size nor a date.
				_ if sorting.column != Column::Name => return by_name,
				_ => by_name,
			};
			match sorting.is_reversed {
				true => order.reverse(),
				false => order,
			}
		});
		all
	}
}

/// The way people count: 2 comes before 10.
fn compare_names(a: &str, b: &str) -> Ordering {
	fn next_part(text: &str) -> (Option<u64>, &str, &str) {
		let is_number = text.starts_with(|c: char| c.is_ascii_digit());
		let end = text
			.find(|c: char| c.is_ascii_digit() != is_number)
			.unwrap_or(text.len());
		let (part, rest) = text.split_at(end);
		(part.parse().ok(), part, rest)
	}

	let (a_low, b_low) = (a.to_lowercase(), b.to_lowercase());
	let (mut left, mut right) = (a_low.as_str(), b_low.as_str());
	while !left.is_empty() && !right.is_empty() {
		let (number_a, part_a, rest_a) = next_part(left);
		let (number_b, part_b, rest_b) = next_part(right);
		let order = match (number_a, number_b) {
			(Some(a), Some(b)) => a.cmp(&b),
			_ => part_a.cmp(part_b),
		};
		if order != Ordering::Equal {
			return order;
		}
		(left, right) = (rest_a, rest_b);
	}
	left.len().cmp(&right.len()).then_with(|| a.cmp(b))
}

/// What the message of a file says.
pub fn write_place(folder: &str, name: &str) -> String {
	format!("{MARK}{}`", join(folder, name))
}

/// Where the message of a file wants it to be.
pub fn read_place(content: &str) -> Option<(String, String)> {
	let path = content.trim().strip_prefix(MARK)?.strip_suffix('`')?;
	let path = clean_path(path);
	let name = name_of(&path);
	(!name.is_empty()).then(|| (parent_of(&path).to_owned(), name.to_owned()))
}

pub fn read_message(message: &Message) -> Option<File> {
	if message.kind != message_type::DEFAULT {
		return None;
	}
	let attachment = message.attachments.first()?;
	let (folder, name) = read_place(&message.content)?;
	let changed = message.edited_timestamp.unwrap_or(message.timestamp);
	Some(File {
		folder,
		name,
		size: attachment.size,
		content_type: attachment.content_type.clone(),
		by: message.author.id,
		changed: changed.as_millisecond(),
		is_gone: false,
	})
}

/// Whether a message has a book.
pub fn is_book(message: &Message) -> bool {
	message
		.attachments
		.first()
		.is_some_and(|file| file.filename == BOOK_NAME)
}

/// A name that can't be mistaken for a path, and that every file system takes.
pub fn clean_name(name: &str) -> String {
	let name = name.replace(['/', '\\'], "-").replace('`', "'");
	let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
	let name = name.trim();
	match name.trim_matches('.').is_empty() {
		true => String::new(),
		false => name.to_owned(),
	}
}

pub fn clean_path(path: &str) -> String {
	let names: Vec<String> = (path.split('/').map(clean_name))
		.filter(|name| !name.is_empty())
		.collect();
	let mut path = names.join("/");
	if let Some((end, _)) = path.char_indices().nth(MAX_PATH) {
		path.truncate(end);
	}
	path
}

pub fn join(folder: &str, name: &str) -> String {
	match (folder, name) {
		("", name) => name.to_owned(),
		(folder, "") => folder.to_owned(),
		_ => format!("{folder}/{name}"),
	}
}

pub fn parent_of(path: &str) -> &str {
	path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub fn name_of(path: &str) -> &str {
	path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// Whether it's this folder, or one inside of it.
pub fn is_inside(path: &str, folder: &str) -> bool {
	folder.is_empty() || (path.strip_prefix(folder)).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The name with the lowest number that isn't taken: "a (2).txt".
pub fn free_name(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
	if !is_taken(name) {
		return name.to_owned();
	}
	// What comes after the first dot belongs together in things like .tar.gz, but names can have dots too.
	let end = match name.strip_suffix(".gz").or(name.strip_suffix(".xz")) {
		Some(start) if start.ends_with(".tar") => start.len() - ".tar".len(),
		_ => name.rfind('.').filter(|at| *at > 0).unwrap_or(name.len()),
	};
	let (start, end) = name.split_at(end);
	(2..)
		.map(|number| format!("{start} ({number}){end}"))
		.find(|name| !is_taken(name))
		.unwrap_or_default()
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	fn message(id: u64, content: &str) -> Message {
		serde_json::from_value(json!({
			"id": id.to_string(), "channel_id": "1", "type": 0, "content": content,
			"timestamp": "2026-12-30T10:00:00Z", "author": {"id": "7", "username": "a"},
			"attachments": [{"id": "5", "filename": "x.bin", "size": 10 * id}],
		}))
		.unwrap()
	}

	fn book(files: &[(u64, &str, &str)]) -> Book {
		let mut book = Book::default();
		for (id, folder, name) in files {
			assert!(book.read(&message(*id, &write_place(folder, name))));
		}
		book
	}

	fn names(book: &Book, folder: &str, query: &str, column: Column, is_reversed: bool) -> Vec<String> {
		let folders = book.folder_paths();
		let sorting = Sorting { column, is_reversed };
		(book.list(&folders, folder, query, sorting).iter())
			.map(|entry| entry.name().to_owned())
			.collect()
	}

	#[test]
	fn places() {
		assert_eq!(write_place("BG3/saves", "a.zip"), "📁 `/BG3/saves/a.zip`");
		let place = |text: &str| read_place(text);
		assert_eq!(
			place("📁 `/BG3/saves/a.zip`"),
			Some(("BG3/saves".into(), "a.zip".into()))
		);
		assert_eq!(place("📁 `/a.zip`"), Some((String::new(), "a.zip".into())));
		assert_eq!(place("📁 `/../../etc//passwd`"), Some(("etc".into(), "passwd".into())));
		for not_one in ["hello", "📁 `/`", "📁 /a.zip", "look 📁 `/a`"] {
			assert_eq!(place(not_one), None);
		}
		assert_eq!(clean_name("a/b`c\n"), "a-b'c");
		assert_eq!(clean_name(".."), "");
		assert!(!is_inside("BG33", "BG3") && is_inside("BG3/a", "BG3") && is_inside("x", ""));
	}

	#[test]
	fn free_names() {
		let taken = ["a.txt", "a (2).txt", "b.tar.gz", ".hidden", "c"];
		let free = |name: &str| free_name(name, |name| taken.contains(&name));
		assert_eq!(free("new.txt"), "new.txt");
		assert_eq!(free("a.txt"), "a (3).txt");
		assert_eq!(free("b.tar.gz"), "b (2).tar.gz");
		assert_eq!(free(".hidden"), ".hidden (2)");
		assert_eq!(free("c"), "c (2)");
	}

	#[test]
	fn listing() {
		let book = book(&[
			(1, "", "file 10.txt"),
			(2, "", "file 2.txt"),
			(3, "BG3/saves", "a.zip"),
			(4, "BG3", "File 3.txt"),
		]);
		assert_eq!(
			names(&book, "", "", Column::Name, false),
			["BG3", "file 2.txt", "file 10.txt"]
		);
		assert_eq!(
			names(&book, "", "", Column::Size, true),
			["BG3", "file 2.txt", "file 10.txt"]
		);
		assert_eq!(
			names(&book, "", "", Column::Date, false),
			["BG3", "file 10.txt", "file 2.txt"]
		);
		assert_eq!(names(&book, "BG3", "", Column::Name, false), ["saves", "File 3.txt"]);
		assert_eq!(
			names(&book, "", "FILE", Column::Name, false),
			["file 2.txt", "File 3.txt", "file 10.txt"]
		);
		assert_eq!(names(&book, "BG3", "s", Column::Name, false), ["saves"]);
		assert_eq!(book.size_of("BG3"), (2, 70));
		assert_eq!(book.find("BG3", "file 3.TXT"), Some(Id(4)));
	}

	#[test]
	fn changes() {
		let now = 1_900_000_000_000;
		let mut book = book(&[(1, "a", "x"), (2, "a/b", "y"), (3, "", "z")]);
		let mv = |file, folder: &str, name: &str| Change::MoveFile {
			file: Id(file),
			folder: folder.into(),
			name: name.into(),
		};
		book.change(&mv(1, "c", "new"), now);
		assert_eq!(book.file(Id(1)).unwrap().path(), "/c/new");
		// It was there before, so it stays.
		assert!(book.folder_paths().contains("a"));

		let (from, to) = ("a".to_owned(), "c/a2".to_owned());
		book.change(&Change::MoveFolder { from, to }, now + 1);
		assert_eq!(book.file(Id(2)).unwrap().path(), "/c/a2/b/y");
		let folders = book.folder_paths();
		assert_eq!(folders.into_iter().collect::<Vec<_>>(), ["c", "c/a2", "c/a2/b"]);

		book.change(&Change::Remove(vec![Id(2)]), now + 2);
		assert_eq!(book.file(Id(2)), None);
		assert!(book.folder_paths().contains("c/a2/b"));
		book.change(&Change::RemoveFolder("c/a2".into()), now + 3);
		assert_eq!(book.folder_paths().into_iter().collect::<Vec<_>>(), ["c"]);
		book.change(&Change::NewFolder("c/a2".into()), now + 4);
		assert!(book.folder_paths().contains("c/a2"));

		// Later, only what is still there is in it.
		book.change(&Change::Nothing, now + 2 * FORGET_AFTER);
		assert_eq!(book.files.len(), 2);
	}

	/// Two people have books, and neither knows about everything.
	#[test]
	fn merging() {
		let now = 1_900_000_000_000;
		let start = book(&[(1, "a", "x"), (2, "", "y")]);
		let (mut alice, mut bob) = (start.clone(), start);
		alice.change(&Change::Remove(vec![Id(1)]), now);
		alice.change(&Change::NewFolder("new".into()), now);
		alice.seen = Id(10);
		bob.change(
			&Change::MoveFile {
				file: Id(2),
				folder: "b".into(),
				name: "y2".into(),
			},
			now + 5,
		);
		bob.seen = Id(8);

		let mut one = alice.clone();
		one.merge(bob.clone());
		let mut other = bob;
		other.merge(alice);
		assert_eq!(one, other);
		assert_eq!(one.seen, Id(10));
		assert_eq!(one.file(Id(1)), None);
		assert_eq!(one.file(Id(2)).unwrap().path(), "/b/y2");
		assert!(one.folder_paths().contains("new"));

		// The message still says the old place, but that was before.
		one.read(&message(2, &write_place("", "y")));
		assert_eq!(one.file(Id(2)).unwrap().path(), "/b/y2");

		let text = serde_json::to_string(&one).unwrap();
		assert_eq!(serde_json::from_str::<Book>(&text).unwrap(), one);
		assert!(!one.is_from_the_future());
		assert!(
			serde_json::from_str::<Book>(r#"{"v": 2}"#)
				.unwrap()
				.is_from_the_future()
		);
	}
}
