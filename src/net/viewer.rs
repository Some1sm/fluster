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

//! Looks into files without saving them.
//!
//! Pictures come from the server in the size that fits, and texts are simply downloaded. Pages of PDFs are drawn by
//! Poppler's programs, and FFmpeg's know what is in sounds and videos. They run on their own, so a broken file can't do
//! much harm. [`crate::voice::MediaPlayer`] plays what was found here.

use std::{process::Stdio, sync::Arc, time::Duration};

use rust_i18n::t;
use serde::Deserialize;
use tokio::{io::AsyncWriteExt, process, time::timeout};

use super::{
	Image,
	api::{Api, ApiError},
	decode_image, decode_image_within, transfers,
	types::Id,
};

/// More than this of a text is too much to look at.
const MAX_TEXT: usize = 1 << 20;
/// It's kept in memory while it's open.
const MAX_PDF: u64 = 64 << 20;
/// Pictures for the clipboard. Bigger ones come from the server in a smaller version.
const MAX_PICTURE: usize = 64 << 20;
const LONGEST_SIDE: u32 = 16384;
const MAX_PICTURE_MEMORY: u64 = 512 << 20;
const PATIENCE: Duration = Duration::from_secs(40);
/// Only files that don't point to other ones, because those could be anywhere.
const FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,ogg,mp3,wav,flac,aac,avi,mpeg,mpegts,aiff,flv,asf,ac3,caf";
const CERTIFICATES: [&str; 3] = [
	"/etc/ssl/certs/ca-certificates.crt",
	"/etc/pki/tls/certs/ca-bundle.crt",
	"/etc/ssl/cert.pem",
];

/// What to do with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
	Image,
	Text,
	Pdf,
	Media,
}

impl Kind {
	/// Nothing if it can only be downloaded.
	pub fn of(name: &str, content_type: Option<&str>) -> Option<Self> {
		const TEXTS: [&str; 78] = [
			"txt",
			"md",
			"markdown",
			"log",
			"json",
			"json5",
			"jsonl",
			"yml",
			"yaml",
			"toml",
			"ini",
			"cfg",
			"conf",
			"csv",
			"tsv",
			"xml",
			"html",
			"htm",
			"css",
			"scss",
			"less",
			"js",
			"mjs",
			"cjs",
			"jsx",
			"ts",
			"tsx",
			"vue",
			"svelte",
			"rs",
			"py",
			"rb",
			"go",
			"java",
			"kt",
			"kts",
			"c",
			"h",
			"cc",
			"cpp",
			"hpp",
			"cs",
			"swift",
			"php",
			"pl",
			"lua",
			"r",
			"jl",
			"hs",
			"ml",
			"ex",
			"exs",
			"erl",
			"clj",
			"scala",
			"dart",
			"zig",
			"nix",
			"sh",
			"bash",
			"zsh",
			"fish",
			"ps1",
			"bat",
			"cmd",
			"sql",
			"graphql",
			"proto",
			"diff",
			"patch",
			"tex",
			"srt",
			"vtt",
			"env",
			"properties",
			"gradle",
			"cmake",
			"service",
		];
		const NAMES: [&str; 8] = [
			"dockerfile",
			"makefile",
			"license",
			"readme",
			"changelog",
			"justfile",
			".gitignore",
			".editorconfig",
		];
		const IMAGES: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp"];
		const MEDIA: [&str; 19] = [
			"mp4", "m4v", "mkv", "webm", "mov", "avi", "ogv", "mpg", "mpeg", "flv", "mp3", "ogg", "oga", "opus", "wav",
			"flac", "m4a", "aac", "aiff",
		];

		let name = name.to_lowercase();
		let end = name.rsplit_once('.').map_or("", |(_, end)| end);
		// Servers guess by the name too, and "ts" is a kind of video for some of them.
		if TEXTS.contains(&end) || NAMES.contains(&name.as_str()) {
			return Some(Self::Text);
		}
		let content_type = content_type.unwrap_or_default();
		match () {
			_ if end == "pdf" || content_type == "application/pdf" => Some(Self::Pdf),
			_ if IMAGES.contains(&end) => Some(Self::Image),
			_ if MEDIA.contains(&end) => Some(Self::Media),
			_ if content_type.starts_with("image/svg") => None,
			_ if content_type.starts_with("image/") => Some(Self::Image),
			_ if content_type.starts_with("video/") || content_type.starts_with("audio/") => Some(Self::Media),
			_ if content_type.starts_with("text/") => Some(Self::Text),
			_ => None,
		}
	}
}

#[derive(Debug, Clone)]
pub enum Look {
	File {
		channel: Id,
		message: Id,
		attachment: Option<Id>,
		kind: Kind,
	},
	/// A sound or a video that isn't a file of a message, but that a link leads to.
	Link { url: String },
	/// Another page of the same PDF, counted from 1. The width is in pixels.
	Page { pdf: Arc<Vec<u8>>, page: u32, width: u32 },
}

#[derive(Debug)]
pub enum Content {
	Image { proxy_url: String, width: f64, height: f64 },
	Text { text: String, is_cut: bool },
	Pdf { pdf: Arc<Vec<u8>>, pages: u32 },
	Page { page: u32, image: Image },
	Media(Media),
}

/// What there is to know about a sound or a video before it can be played.
#[derive(Debug, Clone, PartialEq)]
pub struct Media {
	pub url: String,
	pub length: Duration,
	/// The width and the height, if there's something to see.
	pub picture: Option<(u32, u32)>,
	pub frames_per_second: f64,
	pub has_sound: bool,
}

pub async fn look(api: &Api, look: Look) -> Result<Content, ApiError> {
	let (channel, message, attachment, kind) = match look {
		Look::File {
			channel,
			message,
			attachment,
			kind,
		} => (channel, message, attachment, kind),
		Look::Link { url } => return probe(&url).await,
		Look::Page { pdf, page, width } => {
			let number = page.to_string();
			let width = width.clamp(200, 2000).to_string();
			let arguments = [
				"-png",
				"-singlefile",
				"-f",
				&number,
				"-l",
				&number,
				"-scale-to-x",
				&width,
				"-scale-to-y",
				"-1",
				"-",
				"-",
			];
			let png = run("pdftocairo", &arguments, Some(pdf)).await?;
			let image = tokio::task::spawn_blocking(move || decode_image(&png)).await;
			let image = (image.ok().flatten()).ok_or_else(|| ApiError::File(t!("viewer.broken").into_owned()))?;
			return Ok(Content::Page { page, image });
		}
	};

	// The addresses only work for a while.
	let message = api.message(channel, message).await?;
	let gone = || ApiError::File(t!("viewer.gone").into_owned());
	let file = transfers::find_attachment(&message, attachment).ok_or_else(gone)?;
	let url = file.url.as_deref().ok_or_else(gone)?;
	match kind {
		Kind::Image => match (&file.proxy_url, file.width, file.height) {
			(Some(proxy_url), Some(width), Some(height)) => Ok(Content::Image {
				proxy_url: proxy_url.clone(),
				width,
				height,
			}),
			_ => Err(ApiError::File(t!("viewer.broken").into_owned())),
		},
		Kind::Text => {
			let content = api.read_file(url, MAX_TEXT).await?;
			if content.contains(&0) {
				return Err(ApiError::File(t!("viewer.not_text").into_owned()));
			}
			Ok(Content::Text {
				text: String::from_utf8_lossy(&content).replace("\r\n", "\n"),
				is_cut: file.size > content.len() as u64,
			})
		}
		Kind::Pdf => {
			if file.size > MAX_PDF {
				return Err(ApiError::File(t!("viewer.too_big").into_owned()));
			}
			let pdf = Arc::new(api.read_file(url, MAX_PDF as usize).await?);
			let about = run("pdfinfo", &["-"], Some(Arc::clone(&pdf))).await?;
			let about = String::from_utf8_lossy(&about);
			let pages = about.lines().find_map(|line| line.strip_prefix("Pages:"));
			let pages = pages.and_then(|pages| pages.trim().parse().ok()).unwrap_or(1);
			Ok(Content::Pdf { pdf, pages })
		}
		Kind::Media => probe(url).await,
	}
}

/// Put a picture into the clipboard, as big as it was sent.
pub async fn copy_picture(
	api: &Api,
	channel: Id,
	message: Id,
	attachment: Option<Id>,
	link: Option<String>,
) -> Result<(), ApiError> {
	let (url, proxy_url) = match link {
		Some(url) => (url.clone(), Some(url)),
		None => {
			let message = api.message(channel, message).await?;
			let gone = || ApiError::File(t!("viewer.gone").into_owned());
			let file = transfers::find_attachment(&message, attachment).ok_or_else(gone)?;
			(file.url.clone().ok_or_else(gone)?, file.proxy_url.clone())
		}
	};
	let mut image = decode_original(api.read_file(&url, MAX_PICTURE).await?).await;
	if image.is_none()
		&& let Some(proxy_url) = proxy_url
	{
		// We don't know every format, but the server does.
		let separator = if proxy_url.contains('?') { '&' } else { '?' };
		let url = format!("{proxy_url}{separator}format=webp&animated=false");
		image = decode_original(api.read_file(&url, MAX_PICTURE).await?).await;
	}
	let image = image.ok_or_else(|| ApiError::File(t!("viewer.broken").into_owned()))?;
	// Making a PNG out of a big one takes a moment.
	let is_copied = tokio::task::spawn_blocking(move || {
		let image = arboard::ImageData {
			width: image.width as usize,
			height: image.height as usize,
			bytes: image.rgba.into(),
		};
		arboard::Clipboard::new()
			.and_then(|mut clipboard| clipboard.set_image(image))
			.inspect_err(|e| tracing::error!("Cannot copy a picture: {e}"))
			.is_ok()
	});
	match is_copied.await {
		Ok(true) => Ok(()),
		_ => Err(ApiError::File(t!("viewer.not_copied").into_owned())),
	}
}

async fn decode_original(content: Vec<u8>) -> Option<Image> {
	let decode = move || decode_image_within(&content, LONGEST_SIDE, MAX_PICTURE_MEMORY);
	tokio::task::spawn_blocking(decode).await.ok()?
}

/// Find out what is in a sound or a video.
async fn probe(url: &str) -> Result<Content, ApiError> {
	let mut arguments = input_arguments(url);
	arguments.extend(
		[
			"-v",
			"error",
			"-show_entries",
			"stream=codec_type,width,height,avg_frame_rate:stream_disposition=attached_pic:stream_side_data=rotation:format=duration",
			"-of",
			"json",
		]
		.map(str::to_owned),
	);
	let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
	let about = run("ffprobe", &arguments, None).await?;
	read_media(url, &about).map(Content::Media)
}

/// What FFmpeg's programs have to know about an address. It's followed by what they should do with it.
pub fn input_arguments(url: &str) -> Vec<String> {
	let mut arguments: Vec<String> = [
		"-protocol_whitelist",
		"http,https,tcp,tls,crypto",
		"-format_whitelist",
		FORMATS,
		"-rw_timeout",
		"20000000",
	]
	.map(str::to_owned)
	.into();
	if url.starts_with("https:") {
		let chosen = std::env::var("SSL_CERT_FILE").ok();
		let known = CERTIFICATES.iter().map(|path| (*path).to_owned());
		let mut files = chosen.into_iter().chain(known);
		arguments.extend(["-tls_verify".into(), "1".into()]);
		if let Some(file) = files.find(|path| std::path::Path::new(path).exists()) {
			arguments.extend(["-ca_file".into(), file]);
		}
	}
	arguments.extend(["-i".into(), url.to_owned()]);
	arguments
}

fn read_media(url: &str, about: &[u8]) -> Result<Media, ApiError> {
	#[derive(Deserialize)]
	struct About {
		#[serde(default)]
		streams: Vec<Stream>,
		format: Option<Format>,
	}
	#[derive(Deserialize)]
	struct Format {
		duration: Option<String>,
	}
	#[derive(Deserialize)]
	struct Stream {
		codec_type: Option<String>,
		width: Option<u32>,
		height: Option<u32>,
		avg_frame_rate: Option<String>,
		disposition: Option<Disposition>,
		#[serde(default)]
		side_data_list: Vec<SideData>,
	}
	#[derive(Deserialize)]
	struct Disposition {
		#[serde(default)]
		attached_pic: u8,
	}
	#[derive(Deserialize)]
	struct SideData {
		rotation: Option<f64>,
	}

	let about: About = serde_json::from_slice(about)?;
	let is_kind = |stream: &&Stream, kind: &str| stream.codec_type.as_deref() == Some(kind);
	// The cover of an album isn't a video.
	let is_cover = |stream: &&Stream| stream.disposition.as_ref().is_some_and(|d| d.attached_pic == 1);
	let video = (about.streams.iter())
		.filter(|stream| is_kind(stream, "video"))
		.find(|stream| !is_cover(stream));
	let has_sound = about.streams.iter().any(|stream| is_kind(&stream, "audio"));
	let picture = video.and_then(|video| {
		let (width, height) = (video.width?, video.height?);
		let turned = (video.side_data_list.iter()).find_map(|data| data.rotation);
		let is_sideways = turned.is_some_and(|degrees| (degrees.abs() % 180.0 - 90.0).abs() < 1.0);
		let size = if is_sideways { (height, width) } else { (width, height) };
		(size.0 > 0 && size.1 > 0).then_some(size)
	});
	if picture.is_none() && !has_sound {
		return Err(ApiError::File(t!("viewer.broken").into_owned()));
	}
	let rate = video.and_then(|video| {
		let (count, time) = video.avg_frame_rate.as_deref()?.split_once('/')?;
		let rate = count.parse::<f64>().ok()? / time.parse::<f64>().ok()?;
		(rate.is_finite() && rate > 0.0).then_some(rate)
	});
	let length = about.format.and_then(|format| format.duration?.parse::<f64>().ok());
	Ok(Media {
		url: url.to_owned(),
		length: Duration::try_from_secs_f64(length.unwrap_or_default()).unwrap_or_default(),
		picture,
		// More isn't worth the work.
		frames_per_second: rate.unwrap_or(25.0).clamp(1.0, 60.0),
		has_sound,
	})
}

/// Run a program and get what it writes. If nobody waits for it anymore, it's stopped.
async fn run(program: &str, arguments: &[&str], input: Option<Arc<Vec<u8>>>) -> Result<Vec<u8>, ApiError> {
	let mut child = process::Command::new(program)
		.args(arguments)
		.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.kill_on_drop(true)
		.spawn()
		.map_err(|e| {
			ApiError::File(match e.kind() {
				std::io::ErrorKind::NotFound => t!("viewer.missing_program", name => program).into_owned(),
				_ => e.to_string(),
			})
		})?;
	let stdin = child.stdin.take();
	let write = async move {
		if let (Some(mut stdin), Some(input)) = (stdin, input) {
			// It may stop reading once it knows enough.
			let _ = stdin.write_all(&input).await;
		}
	};
	let result = timeout(PATIENCE, async { tokio::join!(write, child.wait_with_output()).1 }).await;
	let output = (result.map_err(|_| ApiError::File(t!("viewer.too_slow").into_owned()))?)
		.map_err(|e| ApiError::File(e.to_string()))?;
	if !output.status.success() {
		let error = String::from_utf8_lossy(&output.stderr);
		tracing::info!("{program} can't read a file: {}", error.trim());
		return Err(ApiError::File(t!("viewer.broken").into_owned()));
	}
	Ok(output.stdout)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn kinds() {
		assert_eq!(Kind::of("a.rs", Some("application/octet-stream")), Some(Kind::Text));
		assert_eq!(Kind::of("a.ts", Some("video/mp2t")), Some(Kind::Text));
		assert_eq!(Kind::of("Dockerfile", None), Some(Kind::Text));
		assert_eq!(Kind::of("A.PDF", None), Some(Kind::Pdf));
		assert_eq!(Kind::of("a", Some("audio/ogg; codecs=opus")), Some(Kind::Media));
		assert_eq!(Kind::of("a.svg", Some("image/svg+xml")), None);
		assert_eq!(Kind::of("a.zip", Some("application/zip")), None);
	}

	#[test]
	fn media() {
		let about = br#"{"streams": [
			{"codec_type": "video", "width": 1920, "height": 1080, "avg_frame_rate": "30000/1001",
				"disposition": {"attached_pic": 0}, "side_data_list": [{"rotation": -90}]},
			{"codec_type": "audio", "avg_frame_rate": "0/0"}
		], "format": {"duration": "12.5"}}"#;
		let media = read_media("u", about).unwrap();
		assert_eq!((media.picture, media.has_sound), (Some((1080, 1920)), true));
		assert_eq!(media.length, Duration::from_millis(12_500));
		assert!((media.frames_per_second - 29.97).abs() < 0.01);

		let about =
			br#"{"streams": [{"codec_type": "video", "width": 9, "height": 9, "disposition": {"attached_pic": 1}},
			{"codec_type": "audio"}], "format": {}}"#;
		let media = read_media("u", about).unwrap();
		assert_eq!((media.picture, media.has_sound), (None, true));
		assert!(read_media("u", br#"{"streams": []}"#).is_err());
	}
}
