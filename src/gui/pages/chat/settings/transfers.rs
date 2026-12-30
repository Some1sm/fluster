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
//! How files go back and forth.

use rust_i18n::t;
use uing::{UiContext, wk};

use super::{Action, Content};
use crate::{
	gui::components::icon::PhosphorIcon,
	net::Command,
	settings::{MAX_TRANSFERS, MIN_SPEED_LIMIT},
};

/// The slider goes up to 20 MB per second. More than that is no limit.
const MAX_SLIDER: u32 = 20 * 1024;

fn show_speed(kilobytes: u32) -> String {
	match kilobytes {
		0..1024 => format!("{kilobytes} KB/s"),
		_ => format!("{:.1} MB/s", f64::from(kilobytes) / 1024.0),
	}
}

impl Content<'_> {
	pub(super) fn transfers(&self, ui: &mut UiContext) {
		let theme = self.theme();
		let transfers = &self.settings().transfers;
		self.title(ui, wk!(), &t!("transfers.title"));

		self.heading(ui, wk!(), &t!("transfers.downloads"));
		let (name, about) = (t!("transfers.ask_where"), t!("transfers.ask_where_about"));
		let is_on = self.switch(ui, wk!(), &name, &about, transfers.ask_where);
		self.change(|settings| settings.transfers.ask_where = is_on);
		let folder = transfers.folder();
		let path = folder.to_string_lossy().into_owned();
		self.note(ui, wk!(), &t!("transfers.folder", path => path), theme.text_secondary);
		let show = Action::Tell(Box::new(Command::ShowInFolder(folder)));
		let pick = Action::Tell(Box::new(Command::PickFolder));
		self.button(ui, wk!(), PhosphorIcon::Folder, &t!("transfers.change_folder"), pick);
		self.button(ui, wk!(), PhosphorIcon::FolderOpen, &t!("transfers.open_folder"), show);
		self.button(
			ui,
			wk!(),
			PhosphorIcon::Copy,
			&t!("transfers.copy_folder"),
			Action::Copy(path),
		);

		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("transfers.speed"));
		let range = (MIN_SPEED_LIMIT, MAX_SLIDER);
		let is_on = self.switch(
			ui,
			wk!(),
			&t!("transfers.limit_downloads"),
			"",
			transfers.limit_downloads,
		);
		self.change(|settings| settings.transfers.limit_downloads = is_on);
		if transfers.limit_downloads {
			let (name, limit) = (t!("transfers.most"), transfers.download_limit);
			let limit = self.number(ui, wk!(), &name, limit, range, 128, show_speed);
			self.change(|settings| settings.transfers.download_limit = limit);
		}
		let is_on = self.switch(ui, wk!(), &t!("transfers.limit_uploads"), "", transfers.limit_uploads);
		self.change(|settings| settings.transfers.limit_uploads = is_on);
		if transfers.limit_uploads {
			let (name, limit) = (t!("transfers.most"), transfers.upload_limit);
			let limit = self.number(ui, wk!(), &name, limit, range, 128, show_speed);
			self.change(|settings| settings.transfers.upload_limit = limit);
		}
		self.note(ui, wk!(), &t!("transfers.speed_about"), theme.text_tertiary);

		self.divider(ui, wk!());
		self.heading(ui, wk!(), &t!("transfers.together"));
		let range = (1, MAX_TRANSFERS);
		let name = t!("transfers.downloads");
		let count = self.number(ui, wk!(), &name, transfers.downloads, range, 1, |n| n.to_string());
		self.change(|settings| settings.transfers.downloads = count);
		let name = t!("transfers.uploads");
		let count = self.number(ui, wk!(), &name, transfers.uploads, range, 1, |n| n.to_string());
		self.change(|settings| settings.transfers.uploads = count);

		self.divider(ui, wk!());
		let show = Action::ToggleTransfers;
		self.button(ui, wk!(), PhosphorIcon::Swap, &t!("transfers.show"), show);
	}
}
