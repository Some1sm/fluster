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

//! Pokes: a message to someone that wants to be noticed right now, like in TeamSpeak.
//!
//! The server knows nothing about them. They are private messages that start in a certain way, so people with another
//! client get them too, only without the noise.

use std::time::Duration;

const MARK: &str = "🔔 **[POKE]**";

/// The same person can't make noise more often than this.
pub const PAUSE: Duration = Duration::from_secs(10);

pub fn write(text: &str) -> String {
	format!("{MARK} {}", text.trim()).trim_end().to_owned()
}

/// What someone wrote with their poke, if it is one.
pub fn read(message: &str) -> Option<&str> {
	message.trim_start().strip_prefix(MARK).map(str::trim)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn pokes() {
		assert_eq!(write(" come here "), "🔔 **[POKE]** come here");
		assert_eq!(read(&write("come here")), Some("come here"));
		assert_eq!(write("  "), MARK);
		assert_eq!(read(MARK), Some(""));
		assert_eq!(read("look, 🔔 **[POKE]**"), None);
	}
}
