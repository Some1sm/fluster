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

//! Solver for the proof of work that Fluxer servers ask for before a password sign-in.
//!
//! The server hands out a challenge, and the client has to find the counter whose
//! derived key starts with the given prefix. See <https://altcha.org> and the
//! "CAPTCHA handling" page of the Fluxer docs.

use std::{
	num::NonZeroU32,
	sync::atomic::{AtomicBool, AtomicU32, Ordering},
	time::{Duration, Instant},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use ring::pbkdf2;
use serde::Deserialize;
use serde_json::{Value, json};

/// Same limit as the official client.
const SOLVE_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_THREADS: usize = 8;
/// A sane server asks for a few thousand. This is only here so that a broken one can't hang us.
const MAX_COST: u32 = 10_000_000;

#[derive(Debug, thiserror::Error)]
pub enum AltchaError {
	#[error("the server sent a check that Fluster doesn't understand")]
	Unsupported,
	#[error("the server's sign-in check took too long to solve")]
	TimedOut,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Parameters {
	algorithm: String,
	cost: u32,
	#[serde(default = "default_key_length")]
	key_length: usize,
	key_prefix: String,
	nonce: String,
	salt: String,
}

fn default_key_length() -> usize {
	32
}

/// Solve a challenge, and return the value of the `X-Captcha-Token` header.
/// This keeps several cores busy, so don't call it on the network thread.
pub fn solve(challenge: &Value) -> Result<String, AltchaError> {
	let params = Parameters::deserialize(&challenge["parameters"]).map_err(|_| AltchaError::Unsupported)?;

	let algorithm = match params.algorithm.as_str() {
		"PBKDF2/SHA-256" => pbkdf2::PBKDF2_HMAC_SHA256,
		"PBKDF2/SHA-384" => pbkdf2::PBKDF2_HMAC_SHA384,
		"PBKDF2/SHA-512" => pbkdf2::PBKDF2_HMAC_SHA512,
		_ => return Err(AltchaError::Unsupported),
	};
	let cost = (NonZeroU32::new(params.cost))
		.filter(|cost| cost.get() <= MAX_COST)
		.ok_or(AltchaError::Unsupported)?;
	let nonce = from_hex(&params.nonce).ok_or(AltchaError::Unsupported)?;
	let salt = from_hex(&params.salt).ok_or(AltchaError::Unsupported)?;
	if !(1..=64).contains(&params.key_length) || params.key_prefix.is_empty() {
		return Err(AltchaError::Unsupported);
	}

	let threads = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2));
	let deadline = Instant::now() + SOLVE_TIMEOUT;
	let next_counter = AtomicU32::new(0);
	let stop = AtomicBool::new(false);

	let search = || {
		let mut password = nonce.clone();
		password.extend([0; 4]);
		let mut key = vec![0; params.key_length];

		while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
			let counter = next_counter.fetch_add(1, Ordering::Relaxed);
			password[nonce.len()..].copy_from_slice(&counter.to_be_bytes());
			pbkdf2::derive(algorithm, cost, &salt, &password, &mut key);

			let key = to_hex(&key);
			if key.starts_with(&params.key_prefix) {
				stop.store(true, Ordering::Relaxed);
				return Some((counter, key));
			}
		}
		None
	};

	let solution = std::thread::scope(|scope| {
		let workers: Vec<_> = (0..threads.min(MAX_THREADS)).map(|_| scope.spawn(search)).collect();
		workers.into_iter().filter_map(|w| w.join().ok().flatten()).next()
	});
	let (counter, derived_key) = solution.ok_or(AltchaError::TimedOut)?;

	let token = json!({
		"challenge": {"parameters": challenge["parameters"], "signature": challenge["signature"]},
		"solution": {"counter": counter, "derivedKey": derived_key},
	});
	Ok(BASE64_STANDARD.encode(token.to_string()))
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
	if s.len() % 2 != 0 || !s.is_ascii() {
		return None;
	}
	(0..s.len())
		.step_by(2)
		.map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
		.collect()
}

fn to_hex(bytes: &[u8]) -> String {
	bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn challenge(counter: u32) -> Value {
		let (nonce, salt) = (from_hex("0011aaff").unwrap(), from_hex("beef").unwrap());
		let mut password = nonce.clone();
		password.extend(counter.to_be_bytes());
		let mut key = [0; 32];
		let cost = NonZeroU32::new(10).unwrap();
		pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, cost, &salt, &password, &mut key);

		json!({
			"parameters": {
				"algorithm": "PBKDF2/SHA-256", "cost": 10, "keyLength": 32,
				"keyPrefix": to_hex(&key[..16]), "nonce": "0011aaff", "salt": "beef",
			},
			"signature": "sig",
		})
	}

	#[test]
	fn finds_the_counter() {
		let token = solve(&challenge(777)).unwrap();
		let token: Value = serde_json::from_slice(&BASE64_STANDARD.decode(token).unwrap()).unwrap();
		assert_eq!(token["solution"]["counter"], 777);
		assert_eq!(token["challenge"], challenge(777));
	}

	#[test]
	fn refuses_what_it_cannot_solve() {
		for (field, value) in [
			("algorithm", json!("SCRYPT")),
			("cost", json!(0)),
			("cost", json!(u32::MAX)),
			("nonce", json!("xyz")),
			("keyPrefix", json!("")),
		] {
			let mut challenge = challenge(1);
			challenge["parameters"][field] = value;
			assert!(matches!(solve(&challenge), Err(AltchaError::Unsupported)), "{field}");
		}
	}
}
