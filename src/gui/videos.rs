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
//! The moving pictures of a call.

use std::{cell::RefCell, collections::HashMap};

use uing::{
	UiContext,
	frienderer::{RawImage, Renderer, TextureHandle},
};

use crate::voice::{Frames, StreamId};

#[derive(Clone, Copy)]
pub struct Picture {
	pub texture: TextureHandle,
	pub width: u32,
	pub height: u32,
}

#[derive(Default)]
pub struct Videos {
	pictures: HashMap<StreamId, Picture>,
	/// What is on the screen, and how big it can be there.
	wanted: RefCell<HashMap<StreamId, (u32, u32)>>,
}

impl Videos {
	/// Get the current picture to draw. The size is in pixels of the screen.
	pub fn get(&self, id: &StreamId, max_width: f32, max_height: f32) -> Option<Picture> {
		let size = (max_width.max(2.0) as u32, max_height.max(2.0) as u32);
		self.wanted.borrow_mut().insert(id.clone(), size);
		self.pictures.get(id).copied()
	}

	/// Call once per frame, before anything is drawn.
	pub fn start_frame(&mut self, ui: &mut UiContext, renderer: &mut Renderer, sources: &[&Frames]) {
		let wanted = self.wanted.take();
		self.pictures.retain(|id, picture| {
			let is_wanted = !sources.is_empty() && wanted.contains_key(id);
			if !is_wanted {
				ui.delete_image(renderer, picture.texture);
			}
			is_wanted
		});

		for frames in sources {
			frames.set_shown(wanted.keys().cloned());
		}
		for (id, (max_width, max_height)) in wanted {
			let mut images = sources
				.iter()
				.filter_map(|frames| frames.take(&id, max_width, max_height));
			let Some(image) = images.next() else {
				continue;
			};
			let raw = RawImage {
				width: image.width,
				height: image.height,
				pixels: &image.rgba,
			};
			let picture = Picture {
				texture: ui.upload_image(renderer, raw),
				width: image.width,
				height: image.height,
			};
			if let Some(old) = self.pictures.insert(id, picture) {
				ui.delete_image(renderer, old.texture);
			}
		}
	}
}
