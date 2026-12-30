//! Lets the desktop start Fluster after logging in, with a file in the place where all desktops look for that.

use std::{env, fs, io, path::PathBuf};

const FILE: &str = "fluster.desktop";

fn file() -> Option<PathBuf> {
	Some(dirs::config_dir()?.join("autostart").join(FILE))
}

pub fn is_on() -> bool {
	let text = file().and_then(|path| fs::read_to_string(path).ok());
	// Desktops don't delete the file when they turn it off.
	text.is_some_and(|text| !text.lines().any(|line| line.trim() == "Hidden=true"))
}

pub fn set(is_on: bool) -> Result<(), String> {
	let path = file().ok_or("there is no folder for settings")?;
	if !is_on {
		return match fs::remove_file(path) {
			Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
			_ => Ok(()),
		};
	}
	let command = command().ok_or("the program cannot be found")?;
	let write = || {
		fs::create_dir_all(path.parent().unwrap())?;
		// Some systems have it as a link to something that nobody can write to.
		if path.is_symlink() {
			fs::remove_file(&path)?;
		}
		fs::write(&path, entry(&command))
	};
	write().map_err(|e| e.to_string())
}

/// The name alone is best, because the program can be somewhere else after an update.
fn command() -> Option<String> {
	let is_installed = env::var_os("PATH")
		.is_some_and(|folders| env::split_paths(&folders).any(|folder| folder.join("fluster").is_file()));
	match is_installed {
		true => Some("fluster".to_owned()),
		false => env::current_exe().ok()?.to_str().map(str::to_owned),
	}
}

fn entry(command: &str) -> String {
	let mut quoted = String::new();
	for c in command.chars() {
		match c {
			// First for the quotes, and then the file itself has its own rules for backslashes.
			'"' | '`' | '$' => quoted.push_str("\\\\"),
			'\\' => quoted.push_str("\\\\\\"),
			'%' => quoted.push('%'),
			_ => {}
		}
		quoted.push(c);
	}
	format!(
		"[Desktop Entry]\nType=Application\nName=Fluster\nIcon=fluster\nExec=\"{quoted}\"\nTerminal=false\n\
		X-GNOME-Autostart-enabled=true\n"
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn paths_survive() {
		assert!(entry("fluster").contains("\nExec=\"fluster\"\n"));
		assert!(entry("/a b/100%/$x").contains("\nExec=\"/a b/100%%/\\\\$x\"\n"));
	}
}
