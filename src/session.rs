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

//! The session that is kept between runs: which server, and the token to use it.

use std::{
	fs, io,
	path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const DEFAULT_SERVER: &str = "fluxer.app";

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
	pub server: String,
	/// Kept out of the file after signing out, while the server stays.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub token: Option<String>,
	/// The desktop keeps the token, so it's not in the file.
	#[serde(default)]
	pub in_wallet: bool,
	/// The person doesn't want it there.
	#[serde(default)]
	pub prefers_file: bool,
}

fn path() -> Option<PathBuf> {
	Some(dirs::config_dir()?.join("fluster").join("session.json"))
}

pub fn load() -> Session {
	path().and_then(|path| load_from(&path)).unwrap_or_default()
}

pub fn save(session: &Session) {
	let Some(path) = path() else { return };
	if let Err(e) = save_to(&path, session) {
		tracing::error!("Could not save the session to {}: {e}", path.display());
	}
}

fn load_from(path: &Path) -> Option<Session> {
	serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The token is as good as a password, so only the user may read the file.
fn save_to(path: &Path, session: &Session) -> io::Result<()> {
	use io::Write;

	let mut session = session.clone();
	session.token.take_if(|_| session.in_wallet);

	if let Some(folder) = path.parent() {
		fs::create_dir_all(folder)?;
	}

	// Write it next to the real one first, so that a crash can't leave half a file.
	let temp = path.with_extension("json.tmp");
	let _ = fs::remove_file(&temp);
	let mut options = fs::OpenOptions::new();
	options.write(true).create_new(true);
	#[cfg(unix)]
	std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
	let mut file = options.open(&temp)?;
	file.write_all(&serde_json::to_vec_pretty(&session)?)?;
	file.sync_all()?;
	fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn round_trip() {
		let folder = std::env::temp_dir().join(format!("fluster-test-{}", std::process::id()));
		let path = folder.join("a/session.json");
		assert_eq!(load_from(&path), None);

		for token in [Some("secret".to_owned()), None] {
			let session = Session {
				server: "https://chat.example.com".into(),
				token,
				..Session::default()
			};
			save_to(&path, &session).unwrap();
			assert_eq!(load_from(&path), Some(session));
		}
		let session = Session {
			token: Some("secret".into()),
			in_wallet: true,
			..Session::default()
		};
		save_to(&path, &session).unwrap();
		assert!(!fs::read_to_string(&path).unwrap().contains("secret"));
		assert!(load_from(&path).unwrap().in_wallet);
		fs::write(&path, r#"{"server": "a", "token": "b"}"#).unwrap();
		assert_eq!(load_from(&path).unwrap().token.as_deref(), Some("b"));

		#[cfg(unix)]
		{
			use std::os::unix::fs::PermissionsExt;
			assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
		}
		fs::remove_dir_all(folder).unwrap();
	}
}
