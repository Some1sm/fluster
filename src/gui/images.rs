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

//! Pictures from the server: downloaded when something wants to draw them, and forgotten when nothing does.

use std::{
	cell::{Cell, RefCell},
	collections::HashMap,
};

use uing::{
	UiContext,
	frienderer::{RawImage, Renderer, TextureHandle},
};

use crate::net::{Image, types::Id};

/// How much is kept, at 4 bytes per pixel: 32 MB.
const MAX_PIXELS: u64 = 8 << 20;

enum Slot {
	Loading,
	Failed,
	Ready {
		texture: TextureHandle,
		pixels: u64,
		last_used: Cell<u64>,
	},
}

#[derive(Default)]
pub struct Images {
	slots: RefCell<HashMap<String, Slot>>,
	wanted: RefCell<Vec<String>>,
	frame: u64,
}

impl Images {
	/// Get a picture to draw. It's `None` while it is being downloaded, or if it can't be.
	pub fn get(&self, url: &str) -> Option<TextureHandle> {
		let mut slots = self.slots.borrow_mut();
		match slots.get(url) {
			Some(Slot::Ready { texture, last_used, .. }) => {
				last_used.set(self.frame);
				Some(*texture)
			}
			Some(_) => None,
			None => {
				slots.insert(url.to_owned(), Slot::Loading);
				self.wanted.borrow_mut().push(url.to_owned());
				None
			}
		}
	}

	/// What has to be downloaded.
	pub fn take_wanted(&self) -> Vec<String> {
		self.wanted.take()
	}

	pub fn add(&mut self, ui: &mut UiContext, renderer: &mut Renderer, url: String, image: Option<Image>) {
		let slot = match image {
			Some(Image { width, height, rgba }) => Slot::Ready {
				texture: ui.upload_image(
					renderer,
					RawImage {
						width,
						height,
						pixels: &rgba,
					},
				),
				pixels: u64::from(width) * u64::from(height),
				last_used: Cell::new(self.frame),
			},
			None => Slot::Failed,
		};
		if let Some(Slot::Ready { texture, .. }) = self.slots.get_mut().insert(url, slot) {
			ui.delete_image(renderer, texture);
		}
	}

	/// Call once per frame, before anything is drawn.
	pub fn start_frame(&mut self, ui: &mut UiContext, renderer: &mut Renderer) {
		self.frame += 1;

		let slots = self.slots.get_mut();
		let mut idle = Vec::new();
		let mut total = 0;
		for (url, slot) in slots.iter() {
			if let Slot::Ready { pixels, last_used, .. } = slot {
				total += pixels;
				if last_used.get() + 1 < self.frame {
					idle.push((last_used.get(), url.clone()));
				}
			}
		}
		if total <= MAX_PIXELS {
			return;
		}

		idle.sort();
		for (_, url) in idle {
			if let Some(Slot::Ready { texture, pixels, .. }) = slots.remove(&url) {
				ui.delete_image(renderer, texture);
				total -= pixels;
			}
			if total <= MAX_PIXELS / 2 {
				break;
			}
		}
	}

	/// Give failed downloads another chance, for example when the connection is back.
	pub fn retry_failed(&mut self) {
		self.slots.get_mut().retain(|_, slot| !matches!(slot, Slot::Failed));
	}
}

pub fn avatar_url(media: &str, user: Id, hash: &str) -> String {
	format!("{media}/avatars/{user}/{hash}.webp?size=80&animated=false")
}

pub fn guild_icon_url(media: &str, guild: Id, hash: &str) -> String {
	format!("{media}/icons/{guild}/{hash}.webp?size=96&animated=false")
}

/// Ask the server for a small version of a picture, instead of downloading all of it.
pub fn thumbnail_url(proxy_url: &str, width: f32, height: f32) -> String {
	let separator = if proxy_url.contains('?') { '&' } else { '?' };
	format!("{proxy_url}{separator}width={width}&height={height}&format=webp&animated=false")
}

/// The biggest size that keeps the shape of the picture and fits. Small pictures aren't enlarged.
pub fn fit(width: f64, height: f64, max_width: f64, max_height: f64) -> Option<(f32, f32)> {
	if !(width >= 1.0 && height >= 1.0) {
		return None;
	}
	let scale = (max_width / width).min(max_height / height).min(1.0);
	Some((
		(width * scale).round().max(1.0) as f32,
		(height * scale).round().max(1.0) as f32,
	))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn fitting() {
		assert_eq!(fit(800.0, 600.0, 400.0, 300.0), Some((400.0, 300.0)));
		assert_eq!(fit(100.0, 50.0, 400.0, 300.0), Some((100.0, 50.0)));
		assert_eq!(fit(100_000.0, 1.0, 400.0, 300.0), Some((400.0, 1.0)));
		assert_eq!(fit(0.0, 10.0, 400.0, 300.0), None);
		assert_eq!(fit(f64::NAN, 10.0, 400.0, 300.0), None);
	}

	#[test]
	fn thumbnails_keep_the_signature() {
		let url = thumbnail_url("https://m.example/a.png?ex=1&hm=2", 400.0, 300.0);
		assert_eq!(
			url,
			"https://m.example/a.png?ex=1&hm=2&width=400&height=300&format=webp&animated=false"
		);
		assert!(thumbnail_url("https://m.example/a.png", 1.0, 1.0).contains("a.png?width=1"));
	}
}
