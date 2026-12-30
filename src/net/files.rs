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

//! The files of a channel, as far as the server is concerned. What is in a [`Book`] is explained in [`crate::files`].

use super::{
	api::{Api, ApiError, MOST_MESSAGES},
	types::{Id, Message, message_type},
	upload::{Progress, Upload},
};
use crate::{
	files::{self, BOOK_NAME, BOOK_TEXT, Book, Change},
	store::Page,
};

/// How many pages of messages to look at when there's no book yet, and when there is one.
const FIRST_PAGES: usize = 5;
const PAGES: usize = 30;
/// Longer ones aren't from us.
const MAX_BOOK: usize = 16 << 20;
/// With more messages than this to look at, it's time to write a book.
const MANY: usize = 200;

/// Who wants to change something, and what they may do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Writer {
	pub me: Id,
	/// Whether they may have a pinned message with a book in it.
	pub can_pin: bool,
}

struct Loaded {
	book: Book,
	/// The message with our own book.
	ours: Option<Id>,
	/// How many messages weren't in any book, and whether some of them had files.
	looked_at: usize,
	has_new: bool,
}

pub async fn load(api: &Api, channel: Id, writer: Writer) -> Result<Book, ApiError> {
	let mut loaded = find_all(api, channel, writer.me).await?;
	let is_due = loaded.looked_at > MANY && (loaded.has_new || loaded.ours.is_some());
	if writer.can_pin && is_due && !loaded.book.is_from_the_future() {
		loaded.book.change(&Change::Nothing, now());
		// It's only so that others have less to do, so it doesn't matter much if it doesn't work.
		if let Err(e) = write(api, channel, loaded.ours, &loaded.book).await {
			tracing::warn!("Could not write the list of files: {e}");
		}
	}
	Ok(loaded.book)
}

/// Change something, and return what everything looks like now.
/// The messages of the files in `gone` were deleted, which the books may not know.
pub async fn change(api: &Api, channel: Id, writer: Writer, change: &Change, gone: &[Id]) -> Result<Book, ApiError> {
	// Someone else could have done something in the meantime, so this always starts with what is there.
	let mut loaded = find_all(api, channel, writer.me).await?;
	let book = &mut loaded.book;
	if book.is_from_the_future() {
		return Err(ApiError::Address(
			"A newer version of Fluster was used for these files. Update yours first.",
		));
	}

	for file in gone {
		book.remove(*file, now());
	}

	let to_delete: Vec<Id> = match change {
		Change::Remove(files) => files.clone(),
		Change::RemoveFolder(path) => (book.files())
			.filter(|(_, file)| files::is_inside(&file.folder, path))
			.map(|(id, _)| id)
			.collect(),
		_ => Vec::new(),
	};
	for file in to_delete {
		match api.delete_message(channel, file).await {
			// Someone was faster.
			Err(e) if e.is_missing() => {}
			result => result?,
		}
		book.remove(file, now());
	}

	let before = book.clone();
	book.change(change, now());
	// The message of a file says where it is, too. Only the one who sent it can change that.
	let moved: Vec<(Id, String, bool)> = (book.files())
		.filter(|(id, file)| before.file(*id).is_some_and(|old| old.path() != file.path()))
		.map(|(id, file)| {
			let text = files::write_place(&file.folder, &file.name);
			(id, text, file.by == writer.me)
		})
		.collect();
	if !writer.can_pin && moved.iter().any(|(.., is_ours)| !is_ours) {
		return Err(ApiError::Address(
			"You need the permission to pin messages to move files of others.",
		));
	}
	for (file, text, _) in moved.iter().filter(|(.., is_ours)| *is_ours) {
		if let Err(e) = api.edit_message(channel, *file, text).await {
			// With a book, that's good enough.
			if !writer.can_pin {
				return Err(e);
			}
			tracing::warn!("Could not change the message of a file: {e}");
		}
	}

	let is_needed = *change != Change::Nothing || loaded.ours.is_some() || loaded.looked_at > MANY;
	if writer.can_pin && is_needed {
		write(api, channel, loaded.ours, &loaded.book).await?;
	}
	Ok(loaded.book)
}

async fn find_all(api: &Api, channel: Id, me: Id) -> Result<Loaded, ApiError> {
	let mut book = Book::default();
	let mut ours = None;
	for message in api.pins(channel).await?.iter().filter(|m| files::is_book(m)) {
		match read(api, message).await {
			Ok(other) => book.merge(other),
			// Someone could have pinned anything with that name.
			Err(e) => {
				tracing::warn!("A list of files can't be read: {e}");
				continue;
			}
		}
		if message.author.id == me {
			ours = ours.max(Some(message.id));
		}
	}

	let (mut looked_at, mut has_new) = (0, false);
	let start = book.seen;
	let has_book = start != Id::default();
	let mut page = if has_book { Page::After(start) } else { Page::Latest };
	for _ in 0..if has_book { PAGES } else { FIRST_PAGES } {
		let messages = api.many_messages(channel, page).await?;
		for message in &messages {
			has_new |= book.read(message);
			book.seen = book.seen.max(message.id);
		}
		looked_at += messages.len();
		// The newest one comes first.
		let (Some(newest), Some(oldest)) = (messages.first(), messages.last()) else {
			break;
		};
		if messages.len() < MOST_MESSAGES {
			break;
		}
		page = match has_book {
			true => Page::After(newest.id.max(oldest.id)),
			false => Page::Before(oldest.id.min(newest.id)),
		};
	}
	Ok(Loaded {
		book,
		ours,
		looked_at,
		has_new,
	})
}

async fn read(api: &Api, message: &Message) -> Result<Book, ApiError> {
	let url = message.attachments.first().and_then(|file| file.url.as_deref());
	let content = api.read_file(url.unwrap_or_default(), MAX_BOOK).await?;
	Ok(serde_json::from_slice(&content)?)
}

async fn write(api: &Api, channel: Id, ours: Option<Id>, book: &Book) -> Result<(), ApiError> {
	let content = serde_json::to_vec(book)?;
	let file = Upload::from_memory(BOOK_NAME.into(), content, "application/json");
	if let Some(ours) = ours {
		let result = (api.send_file(channel, Some(ours), BOOK_TEXT, &file, Progress::nobody_looks())).await;
		match result {
			// Someone didn't leave it alone.
			Err(e) if e.is_missing() => {}
			result => return result.map(drop),
		}
	}
	let message = (api.send_file(channel, None, BOOK_TEXT, &file, Progress::nobody_looks())).await?;
	if let Err(e) = api.pin(channel, message.id, true).await {
		// Nobody would ever find it.
		let _ = api.delete_message(channel, message.id).await;
		return Err(e);
	}
	// The server says that something was pinned, and nobody has to know.
	let later = api.many_messages(channel, Page::After(message.id)).await;
	for note in later.into_iter().flatten() {
		if note.kind == message_type::PINNED && note.author.id == message.author.id {
			let _ = api.delete_message(channel, note.id).await;
		}
	}
	Ok(())
}

fn now() -> i64 {
	jiff::Timestamp::now().as_millisecond()
}
