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
//! Sending files.
//!
//! Files are read while they are being sent, so their size doesn't matter for how much memory this needs. That's also
//! where they can be held up, by a limit for the speed or because someone wants a break.

use std::{
	io::SeekFrom,
	path::{Path, PathBuf},
	sync::{
		Arc, Mutex,
		atomic::{AtomicU64, Ordering},
	},
	time::{Duration, Instant},
};

use bytes::Bytes;
use futures_util::stream;
use reqwest::{Body, Method, StatusCode, header, multipart};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
	fs::File,
	io::{AsyncReadExt, AsyncSeekExt},
	sync::watch,
	time::sleep_until,
};

use super::{
	api::{Api, ApiError, FEATURES, FEATURES_HEADER, check_scheme},
	types::Id,
};

/// The most that a message can have.
pub const MAX_FILES: usize = 10;

const CHUNK: usize = 128 << 10;
/// For one request. Slow connections need their time.
pub(super) const TIMEOUT: Duration = Duration::from_secs(6 * 60 * 60);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// A file that is going to be sent.
#[derive(Debug, Clone)]
pub struct Upload {
	pub name: String,
	pub size: u64,
	pub content_type: String,
	pub source: Source,
}

#[derive(Clone)]
pub enum Source {
	Path(PathBuf),
	Memory(Bytes),
}

impl std::fmt::Debug for Source {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		match self {
			Self::Path(path) => path.fmt(f),
			Self::Memory(bytes) => write!(f, "{} bytes", bytes.len()),
		}
	}
}

impl Upload {
	pub fn from_path(path: &Path) -> Result<Self, String> {
		let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
		let metadata = path.metadata().map_err(|e| format!("{name}: {e}"))?;
		if !metadata.is_file() {
			return Err(format!("{name}: only files can be sent"));
		}
		if metadata.len() == 0 {
			return Err(format!("{name}: the file is empty"));
		}
		Ok(Self {
			content_type: mime_guess::from_path(path).first_or_octet_stream().to_string(),
			name,
			size: metadata.len(),
			source: Source::Path(path.to_owned()),
		})
	}

	pub fn from_png(name: String, png: Vec<u8>) -> Self {
		Self::from_memory(name, png, "image/png")
	}

	pub fn from_memory(name: String, content: Vec<u8>, content_type: &str) -> Self {
		Self {
			name,
			size: content.len() as u64,
			content_type: content_type.to_owned(),
			source: Source::Memory(content.into()),
		}
	}

	/// A part of the file, as the body of a request.
	async fn body(&self, start: u64, length: u64, progress: &Arc<Progress>) -> Result<Body, ApiError> {
		enum Reader {
			File(File),
			Memory(Bytes),
		}

		let reader = match &self.source {
			Source::Path(path) => {
				let unreadable = |e| ApiError::File(format!("{}: {e}", self.name));
				let mut file = File::open(path).await.map_err(unreadable)?;
				file.seek(SeekFrom::Start(start)).await.map_err(unreadable)?;
				Reader::File(file)
			}
			Source::Memory(bytes) => Reader::Memory(bytes.slice(start as usize..(start + length) as usize)),
		};

		let state = (reader, length, Arc::clone(progress));
		Ok(Body::wrap_stream(stream::try_unfold(
			state,
			async |(mut reader, left, progress)| {
				if left == 0 {
					return Ok(None);
				}
				let size = left.min(CHUNK as u64) as usize;
				let chunk = match &mut reader {
					Reader::Memory(bytes) => bytes.split_to(size),
					Reader::File(file) => {
						let mut chunk = vec![0; size];
						// Fails if the file has become shorter in the meantime.
						file.read_exact(&mut chunk).await?;
						chunk.into()
					}
				};
				progress.wait(size as u64).await;
				progress.add(size as u64);
				Ok::<_, std::io::Error>(Some((chunk, (reader, left - size as u64, progress))))
			},
		)))
	}
}

/// Keeps everything that goes in one direction below a speed.
#[derive(Default)]
pub struct Limiter {
	/// In bytes per second. Zero is no limit.
	speed: AtomicU64,
	/// When the next part may go.
	next: Mutex<Option<tokio::time::Instant>>,
}

impl Limiter {
	pub fn set(&self, bytes_per_second: Option<u64>) {
		self.speed.store(bytes_per_second.unwrap_or(0), Ordering::Relaxed);
		// Whoever lifts the limit doesn't want to wait for what was before.
		*self.next.lock().unwrap() = None;
	}

	pub async fn pass(&self, bytes: u64) {
		let speed = self.speed.load(Ordering::Relaxed);
		if speed == 0 {
			return;
		}
		let turn = {
			let mut next = self.next.lock().unwrap();
			let now = tokio::time::Instant::now();
			let turn = next.map_or(now, |next| next.max(now));
			*next = Some(turn + Duration::from_secs_f64(bytes as f64 / speed as f64));
			turn
		};
		sleep_until(turn).await;
	}
}

/// What a transfer has to wait for.
#[derive(Clone, Default)]
pub struct Flow {
	pub limiter: Option<Arc<Limiter>>,
	/// Whether it may go on.
	pub gate: Option<watch::Receiver<bool>>,
}

impl Flow {
	pub async fn pass(&self, bytes: u64) {
		if let Some(gate) = &self.gate {
			// It's an error if nobody can open it anymore, and then this is about to be dropped.
			let _ = gate.clone().wait_for(|is_open| *is_open).await;
		}
		if let Some(limiter) = &self.limiter {
			limiter.pass(bytes).await;
		}
	}
}

/// Tells how much was sent, but not all the time.
pub struct Progress {
	total: u64,
	sent: AtomicU64,
	last_told: Mutex<Option<Instant>>,
	tell: Box<dyn Fn(u64) + Send + Sync>,
	flow: Flow,
}

impl Progress {
	pub fn new(files: &[Upload], tell: impl Fn(u64) + Send + Sync + 'static) -> Arc<Self> {
		Self::with_flow(files, Flow::default(), tell)
	}

	/// Nobody wants to know, for example because it's tiny.
	pub fn nobody_looks() -> Arc<Self> {
		Self::new(&[], |_| {})
	}

	pub fn with_flow(files: &[Upload], flow: Flow, tell: impl Fn(u64) + Send + Sync + 'static) -> Arc<Self> {
		Arc::new(Self {
			flow,
			total: files.iter().map(|file| file.size).sum(),
			sent: AtomicU64::new(0),
			last_told: Mutex::new(None),
			tell: Box::new(tell),
		})
	}

	async fn wait(&self, bytes: u64) {
		self.flow.pass(bytes).await;
	}

	fn add(&self, bytes: u64) {
		let sent = self.sent.fetch_add(bytes, Ordering::Relaxed) + bytes;
		let mut last_told = self.last_told.lock().unwrap();
		if sent >= self.total || last_told.is_none_or(|last| last.elapsed() >= PROGRESS_INTERVAL) {
			*last_told = Some(Instant::now());
			(self.tell)(sent);
		}
	}

	fn restart(&self) {
		self.sent.store(0, Ordering::Relaxed);
	}
}

/// Where the server wants to have a file.
#[derive(Debug, Deserialize)]
struct Target {
	id: usize,
	upload_filename: String,
	pub content_type: String,
	/// For files that go in one piece.
	upload_url: Option<String>,
	/// For the others.
	upload_id: Option<String>,
	#[serde(default)]
	part_size: u64,
	#[serde(default)]
	parts: Vec<Part>,
}

#[derive(Debug, Deserialize)]
struct Part {
	part_number: u64,
	upload_url: String,
}

/// Send a message with files, or put them into an old one instead of the files that it has. `message` is what it would be
/// without them.
pub async fn send(
	api: &Api,
	channel: Id,
	old: Option<Id>,
	mut message: Value,
	files: &[Upload],
	progress: Arc<Progress>,
) -> Result<Value, ApiError> {
	let (method, path) = match old {
		Some(old) => (Method::PATCH, format!("/channels/{channel}/messages/{old}")),
		None => (Method::POST, format!("/channels/{channel}/messages")),
	};
	if api.discovery.features.presigned_attachment_uploads {
		match upload_all(api, channel, files, &progress).await {
			Ok(attachments) => {
				message["attachments"] = attachments.into();
				return api.request(method, &path, Some(&message), None).await;
			}
			// The server can turn this off at any time.
			Err(ApiError::Server { code, .. }) if code == "FEATURE_TEMPORARILY_DISABLED" => progress.restart(),
			Err(e) => return Err(e),
		}
	}
	send_with_message(api, method, &path, message, files, &progress).await
}

/// Put the files into the server's storage. Returns what to write into the message.
async fn upload_all(
	api: &Api,
	channel: Id,
	files: &[Upload],
	progress: &Arc<Progress>,
) -> Result<Vec<Value>, ApiError> {
	let wanted: Vec<Value> = (files.iter().enumerate())
		.map(
			|(id, file)| json!({"id": id, "filename": file.name, "file_size": file.size, "content_type": file.content_type}),
		)
		.collect();
	let path = format!("/channels/{channel}/attachments");
	let body = json!({"attachments": wanted});
	let mut response = api.request(Method::POST, &path, Some(&body), None).await?;
	let targets: Vec<Target> = serde_json::from_value(response["attachments"].take())?;

	let mut attachments = Vec::new();
	let mut unfinished = Vec::new();
	for target in &targets {
		let file = (files.get(target.id)).ok_or(ApiError::Address("The server mixed up the files."))?;
		match (&target.upload_url, &target.upload_id) {
			(Some(url), _) => {
				put(api, url, Some(&target.content_type), file, 0, file.size, progress).await?;
			}
			(None, Some(upload_id)) => {
				for part in &target.parts {
					let start = (part.part_number.saturating_sub(1)).saturating_mul(target.part_size);
					let length = file.size.saturating_sub(start).min(target.part_size);
					put(api, &part.upload_url, None, file, start, length, progress).await?;
				}
				unfinished.push(json!({"upload_filename": target.upload_filename, "upload_id": upload_id}));
			}
			(None, None) => return Err(ApiError::Address("The server didn't say where to send the files.")),
		}
		attachments.push(json!({
			"id": target.id, "filename": file.name, "upload_filename": target.upload_filename,
			"file_size": file.size, "content_type": target.content_type,
		}));
	}

	if !unfinished.is_empty() {
		let path = format!("/channels/{channel}/attachments/complete");
		let body = json!({"uploads": unfinished});
		api.request(Method::POST, &path, Some(&body), None).await?;
	}
	Ok(attachments)
}

/// The URL itself is the permission to write there, so the token stays out of this.
async fn put(
	api: &Api,
	url: &str,
	content_type: Option<&str>,
	file: &Upload,
	start: u64,
	length: u64,
	progress: &Arc<Progress>,
) -> Result<(), ApiError> {
	let url = reqwest::Url::parse(url).map_err(|_| ApiError::Address("The server is set up wrong."))?;
	check_scheme(&url)?;

	let mut request = (api.http.put(url))
		.timeout(TIMEOUT)
		// The storage doesn't take bodies without a known length.
		.header(header::CONTENT_LENGTH, length)
		.body(file.body(start, length, progress).await?);
	if let Some(content_type) = content_type {
		request = request.header(header::CONTENT_TYPE, content_type);
	}
	let response = request.send().await?;
	let status = response.status();
	if !status.is_success() {
		tracing::warn!("The storage answered: {}", response.text().await.unwrap_or_default());
		return Err(ApiError::File(format!(
			"{}: the storage answered with {status}",
			file.name
		)));
	}
	Ok(())
}

/// The older way: everything in a single request.
async fn send_with_message(
	api: &Api,
	method: Method,
	path: &str,
	mut message: Value,
	files: &[Upload],
	progress: &Arc<Progress>,
) -> Result<Value, ApiError> {
	message["attachments"] = (files.iter().enumerate())
		.map(|(id, file)| json!({"id": id, "filename": file.name}))
		.collect();

	let mut form = multipart::Form::new().text("payload_json", message.to_string());
	for (id, file) in files.iter().enumerate() {
		let body = file.body(0, file.size, progress).await?;
		let part = multipart::Part::stream_with_length(body, file.size)
			.file_name(file.name.clone())
			.mime_str(&file.content_type)?;
		form = form.part(format!("files[{id}]"), part);
	}

	let request = (api.http.request(method, format!("{}{path}", api.base)))
		.header(FEATURES_HEADER, FEATURES)
		.header(header::AUTHORIZATION, api.token())
		.timeout(TIMEOUT)
		.multipart(form);
	let response = request.send().await?;
	let status = response.status();
	let bytes = response.bytes().await?;
	match status.is_success() {
		true => Ok(serde_json::from_slice(&bytes)?),
		false if status == StatusCode::PAYLOAD_TOO_LARGE => {
			Err(ApiError::Address("The files are too big for this server."))
		}
		false => Err(ApiError::from_response(status, &bytes)),
	}
}

#[cfg(test)]
mod tests {
	use futures_util::StreamExt;

	use super::*;

	async fn read(body: Body) -> Vec<u8> {
		let mut stream = reqwest::Response::from(http_response(body)).bytes_stream();
		let mut all = Vec::new();
		while let Some(chunk) = stream.next().await {
			all.extend_from_slice(&chunk.unwrap());
		}
		all
	}

	fn http_response(body: Body) -> tokio_tungstenite::tungstenite::http::Response<Body> {
		tokio_tungstenite::tungstenite::http::Response::new(body)
	}

	#[tokio::test(start_paused = true)]
	async fn limits() {
		let limiter = Arc::new(Limiter::default());
		let start = tokio::time::Instant::now();
		let flow = Flow {
			limiter: Some(Arc::clone(&limiter)),
			gate: None,
		};
		flow.pass(1 << 30).await;
		assert_eq!(start.elapsed(), Duration::ZERO);
		limiter.set(Some(1000));
		for _ in 0..5 {
			flow.pass(500).await;
		}
		// The last part only has to wait for the four before it.
		assert_eq!(start.elapsed().as_millis(), 2000);
		limiter.set(None);
		flow.pass(1 << 30).await;
		assert_eq!(start.elapsed().as_millis(), 2000);

		let (gate, is_open) = watch::channel(false);
		let flow = Flow {
			limiter: None,
			gate: Some(is_open),
		};
		assert!(
			tokio::time::timeout(Duration::from_secs(9), flow.pass(1))
				.await
				.is_err()
		);
		gate.send(true).unwrap();
		flow.pass(1).await;
	}

	#[tokio::test]
	async fn parts_of_files() {
		let content: Vec<u8> = (0..300_000_u32).map(|i| (i % 251) as u8).collect();
		let path = std::env::temp_dir().join(format!("fluster-test-{}.txt", std::process::id()));
		std::fs::write(&path, &content).unwrap();

		let from_disk = Upload::from_path(&path).unwrap();
		assert_eq!(from_disk.size, 300_000);
		assert_eq!(from_disk.content_type, "text/plain");
		let from_memory = Upload::from_png("a.png".into(), content.clone());

		for upload in [&from_disk, &from_memory] {
			let progress = Progress::new(&[], |_| {});
			for (start, length) in [(0, 300_000), (0, 10), (131_072, 150_000), (299_999, 1)] {
				let body = upload.body(start, length, &progress).await.unwrap();
				assert_eq!(read(body).await, content[start as usize..(start + length) as usize]);
			}
			assert_eq!(progress.sent.load(Ordering::Relaxed), 450_011);
		}

		std::fs::write(&path, "").unwrap();
		assert!(Upload::from_path(&path).is_err());
		std::fs::remove_file(&path).unwrap();
		assert!(Upload::from_path(&path).is_err());
		assert!(Upload::from_path(&std::env::temp_dir()).is_err());
	}
}
