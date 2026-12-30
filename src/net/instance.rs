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
//! There's only one Fluster at a time. Starting it again shows the window of the one that is there, which may only be
//! an icon in the tray.

use std::{collections::HashMap, time::Duration};

use zbus::zvariant::{OwnedValue, Value};

use super::{Event, Events};

const NAME: &str = "io.github.some1sm.Fluster";
const PATH: &str = "/io/github/some1sm/Fluster";
/// If the other one doesn't answer, it's better to have two than none.
const TIMEOUT: Duration = Duration::from_secs(2);

/// The usual interface for this, so other programs can use it too.
#[zbus::proxy(
	interface = "org.freedesktop.Application",
	default_service = "io.github.some1sm.Fluster",
	default_path = "/io/github/some1sm/Fluster"
)]
trait Application {
	fn activate(&self, platform_data: HashMap<&str, Value<'_>>) -> zbus::Result<()>;
}

/// Returns whether there is another one that shows its window now.
pub fn show_other() -> bool {
	let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
	let Ok(runtime) = runtime else { return false };
	runtime.block_on(async {
		let shown = tokio::time::timeout(TIMEOUT, try_show_other()).await;
		matches!(shown, Ok(Ok(true)))
	})
}

async fn try_show_other() -> zbus::Result<bool> {
	let connection = zbus::Connection::session().await?;
	let bus = zbus::fdo::DBusProxy::new(&connection).await?;
	if !bus.name_has_owner(NAME.try_into()?).await? {
		return Ok(false);
	}
	// Whoever started us lets us come to the front with this, and now the other one may.
	let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
	let data = HashMap::from([("activation-token", Value::from(token))]);
	ApplicationProxy::new(&connection).await?.activate(data).await?;
	Ok(true)
}

struct Application(Events);

#[zbus::interface(name = "org.freedesktop.Application")]
impl Application {
	fn activate(&self, mut platform_data: HashMap<String, OwnedValue>) {
		let token = platform_data
			.remove("activation-token")
			.and_then(|token| String::try_from(token).ok());
		self.0.send(Event::ShowWindow(token.filter(|token| !token.is_empty())));
	}

	fn open(&self, _uris: Vec<String>, platform_data: HashMap<String, OwnedValue>) {
		self.activate(platform_data);
	}

	fn activate_action(&self, _name: &str, _parameter: Vec<OwnedValue>, _platform_data: HashMap<String, OwnedValue>) {}
}

/// Be the one that others find. It's over when the connection is dropped.
pub async fn be_found(events: Events) -> zbus::Result<zbus::Connection> {
	zbus::connection::Builder::session()?
		.serve_at(PATH, Application(events))?
		.name(NAME)?
		.build()
		.await
}
