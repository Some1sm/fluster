//! This script extracts version information (Git, ~~build date~~)
//! at compile time and sets it as `UING_BUILD_VERSION`.
//!
//! ## Behaviour:
//! - Uses `CARGO_PKG_VERSION` as the base version.
//! - If Git is available, it appends:
//!   - The latest commit hash (`git rev-parse --short=10 HEAD`).
//!   - The dirty state if there are uncommitted changes.
//! - If Git is unavailable (e.g., tarball builds), Git info is omitted.

use std::fmt::Write as _;
use std::{env, process::Command};

fn main() {
	println!("cargo:rerun-if-changed=build.rs");
	set_uing_build_version();
}

/// Gets the Git commit hash and dirty status.
/// Returns `None` if Git is unavailable.
fn get_git_version() -> Option<String> {
	let commit_hash = Command::new("git")
		.args(["rev-parse", "--short=10", "HEAD"])
		.output()
		.ok()
		.filter(|output| output.status.success())
		.and_then(|output| {
			let commit_hash = String::from_utf8(output.stdout).ok().map(|s| s.trim().to_string());

			commit_hash
		});

	let is_dirty = Command::new("git")
		.args(["status", "--porcelain"])
		.output()
		.map(|out| !out.stdout.is_empty())
		.unwrap_or(false);

	let dirty_suffix = if is_dirty { "-dirty" } else { "" };
	Some(format!("{}{}", commit_hash?, dirty_suffix))
}

fn set_uing_build_version() {
	let git_version = get_git_version();
	let version = env!("CARGO_PKG_VERSION");

	let mut full_version = version.to_owned();

	if let Some(git) = git_version {
		write!(&mut full_version, " ({git})").unwrap();
	}

	println!("cargo:rustc-env=UING_BUILD_VERSION={}", full_version);
}
