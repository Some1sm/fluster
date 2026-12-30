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

//! Files on their way, one after another.
//!
//! This is what the list of transfers shows: what is waiting, how fast it goes, and what went wrong. Everything here
//! happens in one task, and each file that is on its way has another one.

use std::{
	collections::HashMap,
	path::{Path, PathBuf},
	sync::{
		Arc,
		atomic::{AtomicU64, Ordering},
	},
	time::{Duration, Instant},
};

use tokio::{
	fs::{self, OpenOptions},
	io::AsyncWriteExt,
	sync::{
		mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
		watch,
	},
	task::JoinHandle,
	time::MissedTickBehavior,
};

use super::{
	Event, Events,
	api::{Api, ApiError},
	desktop,
	types::{Attachment, Id, Message},
	upload::{Flow, Limiter, Progress, Upload},
};
use crate::{files, settings::TransferSettings};

const TELL_INTERVAL: Duration = Duration::from_millis(500);
/// How much the newest measurement counts for the speed.
const NEWEST: f64 = 0.35;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
	Up,
	Down,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
	/// Others come first, or someone has to say where to put it.
	Waiting,
	Running,
	Paused,
	Done,
	Failed(String),
}

impl State {
	pub fn is_over(&self) -> bool {
		matches!(self, Self::Done | Self::Failed(_))
	}
}

/// What the interface shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Transfer {
	pub id: u64,
	pub direction: Direction,
	pub channel: Id,
	pub name: String,
	pub size: u64,
	pub done: u64,
	/// In bytes per second.
	pub speed: f64,
	pub state: State,
	/// Where it is on this computer. For uploads, there's nothing.
	pub path: Option<PathBuf>,
}

#[derive(Debug)]
pub enum TransferCommand {
	Upload {
		channel: Id,
		folder: String,
		file: Upload,
		/// This one goes away once the new one is there.
		replaces: Option<Id>,
	},
	Download {
		channel: Id,
		message: Id,
		/// Messages can have several. Nothing means the first one.
		attachment: Option<Id>,
		/// Something that a link in the message leads to, instead of one of its files.
		link: Option<String>,
		name: String,
		/// 0 if nobody knows.
		size: u64,
	},
	Pause(u64),
	/// Also another try, if it failed.
	Resume(u64),
	Cancel(u64),
	PauseAll(bool),
	/// Forget the ones that are over.
	Clear,
	Settings(TransferSettings),
}

/// What there is to do for one file.
#[derive(Debug, Clone)]
enum Work {
	Upload {
		folder: String,
		file: Upload,
		replaces: Option<Id>,
	},
	Download {
		message: Id,
		attachment: Option<Id>,
		link: Option<String>,
		/// While someone thinks about it, there's nothing.
		to: Option<PathBuf>,
	},
}

struct Job {
	shown: Transfer,
	work: Work,
	done: Arc<AtomicU64>,
	/// Lets an upload go on. Downloads can start again where they were, but uploads can't.
	gate: Option<watch::Sender<bool>>,
	task: Option<JoinHandle<()>>,
	/// It was held up, so it's no wonder if the server lost its patience.
	was_paused: bool,
	last_done: u64,
}

impl Job {
	fn stop(&mut self) {
		self.gate = None;
		if let Some(task) = self.task.take() {
			task.abort();
		}
	}
}

enum Report {
	/// Where a download goes. Nothing if the person changed their mind.
	Place(u64, Option<PathBuf>),
	Over(u64, Result<Option<PathBuf>, String>),
}

struct Transfers {
	api: Arc<Api>,
	window: String,
	events: Events,
	settings: TransferSettings,
	limits: Limits,
	jobs: Vec<Job>,
	last_id: u64,
	reports: UnboundedSender<Report>,
	last_look: Instant,
}

/// They count for everything, also for the files of messages.
#[derive(Clone, Default)]
pub struct Limits {
	pub up: Arc<Limiter>,
	down: Arc<Limiter>,
}

impl Limits {
	pub fn set(&self, settings: &TransferSettings) {
		let bytes = |is_on: bool, kilobytes: u32| is_on.then_some(u64::from(kilobytes.max(1)) * 1024);
		self.up.set(bytes(settings.limit_uploads, settings.upload_limit));
		self.down.set(bytes(settings.limit_downloads, settings.download_limit));
	}
}

pub async fn run(
	api: Arc<Api>,
	window: String,
	limits: Limits,
	mut commands: UnboundedReceiver<TransferCommand>,
	events: Events,
) {
	let (reports, mut new_reports) = unbounded_channel();
	let mut transfers = Transfers {
		api,
		window,
		events,
		settings: TransferSettings::default(),
		limits,
		jobs: Vec::new(),
		last_id: 0,
		reports,
		last_look: Instant::now(),
	};
	let mut ticks = tokio::time::interval(TELL_INTERVAL);
	ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
	loop {
		let is_busy = transfers.jobs.iter().any(|job| job.shown.state == State::Running);
		tokio::select! {
			command = commands.recv() => match command {
				Some(command) => transfers.on_command(command),
				// Signed out, or the window is gone.
				None => return (transfers.jobs.iter_mut()).for_each(Job::stop),
			},
			Some(report) = new_reports.recv() => transfers.on_report(report),
			_ = ticks.tick(), if is_busy => {}
		}
		transfers.start_next();
		transfers.tell();
	}
}

impl Transfers {
	fn job(&mut self, id: u64) -> Option<&mut Job> {
		self.jobs.iter_mut().find(|job| job.shown.id == id)
	}

	fn add(&mut self, direction: Direction, channel: Id, name: String, size: u64, work: Work) -> u64 {
		self.last_id += 1;
		self.jobs.push(Job {
			shown: Transfer {
				id: self.last_id,
				direction,
				channel,
				name,
				size,
				done: 0,
				speed: 0.0,
				state: State::Waiting,
				path: None,
			},
			work,
			done: Arc::default(),
			gate: None,
			task: None,
			was_paused: false,
			last_done: 0,
		});
		self.last_id
	}

	fn on_command(&mut self, command: TransferCommand) {
		match command {
			TransferCommand::Upload {
				channel,
				folder,
				file,
				replaces,
			} => {
				let (name, size) = (file.name.clone(), file.size);
				let work = Work::Upload { folder, file, replaces };
				self.add(Direction::Up, channel, name, size, work);
			}
			TransferCommand::Download {
				channel,
				message,
				attachment,
				link,
				name,
				size,
			} => {
				let name = files::clean_name(&name);
				let to = (!self.settings.ask_where).then(|| {
					let folder = self.settings.folder();
					let name = files::free_name(&name, |name| self.is_taken(&folder.join(name)));
					folder.join(name)
				});
				let has_place = to.is_some();
				let work = Work::Download {
					message,
					attachment,
					link,
					to,
				};
				let id = self.add(Direction::Down, channel, name.clone(), size, work);
				if !has_place {
					let (window, folder) = (self.window.clone(), self.settings.folder());
					let (reports, events) = (self.reports.clone(), self.events.clone());
					tokio::spawn(async move {
						let title = rust_i18n::t!("transfers.save_as");
						let place = desktop::save_file(&window, &title, &folder, &name).await;
						let place = place.unwrap_or_else(|e| {
							events.send(Event::Error(format!("Could not open the file dialog: {e}")));
							None
						});
						let _ = reports.send(Report::Place(id, place));
					});
				}
			}
			TransferCommand::Pause(id) => self.pause(id),
			TransferCommand::Resume(id) => self.resume(id),
			TransferCommand::Cancel(id) => {
				if let Some(at) = self.jobs.iter().position(|job| job.shown.id == id) {
					let mut job = self.jobs.remove(at);
					job.stop();
					if let Work::Download { to: Some(to), .. } = job.work
						&& job.shown.state != State::Done
					{
						tokio::spawn(fs::remove_file(unfinished(&to)));
					}
				}
			}
			TransferCommand::PauseAll(pause) => {
				let ids: Vec<u64> = self.jobs.iter().map(|job| job.shown.id).collect();
				for id in ids {
					match pause {
						true => self.pause(id),
						false if self.job(id).is_some_and(|job| job.shown.state == State::Paused) => self.resume(id),
						false => {}
					}
				}
			}
			TransferCommand::Clear => self.jobs.retain(|job| !job.shown.state.is_over()),
			TransferCommand::Settings(settings) => {
				self.limits.set(&settings);
				self.settings = settings;
			}
		}
	}

	/// Whether there is something with this name, or is going to be.
	fn is_taken(&self, path: &Path) -> bool {
		let is_going_to_be = |job: &Job| matches!(&job.work, Work::Download { to: Some(to), .. } if to == path);
		path.exists() || unfinished(path).exists() || self.jobs.iter().any(is_going_to_be)
	}

	fn pause(&mut self, id: u64) {
		let Some(job) = self.job(id) else { return };
		if !matches!(job.shown.state, State::Waiting | State::Running) {
			return;
		}
		job.shown.state = State::Paused;
		job.shown.speed = 0.0;
		match &job.gate {
			Some(gate) => {
				let _ = gate.send(false);
				job.was_paused = true;
			}
			// What is there already stays.
			None => job.stop(),
		}
	}

	fn resume(&mut self, id: u64) {
		if let Some(job) = self.job(id)
			&& matches!(job.shown.state, State::Paused | State::Failed(_))
		{
			job.shown.state = State::Waiting;
		}
	}

	fn on_report(&mut self, report: Report) {
		match report {
			Report::Place(id, None) => self.jobs.retain(|job| job.shown.id != id),
			Report::Place(id, Some(place)) => {
				if let Some(job) = self.job(id)
					&& let Work::Download { to, .. } = &mut job.work
				{
					job.shown.name = place.file_name().unwrap_or_default().to_string_lossy().into_owned();
					*to = Some(place);
				}
			}
			Report::Over(id, result) => {
				let Some(job) = self.job(id) else { return };
				job.task = None;
				job.gate = None;
				job.shown.speed = 0.0;
				let was_paused = std::mem::take(&mut job.was_paused);
				match result {
					Ok(path) => {
						job.shown.state = State::Done;
						if job.shown.size == 0 {
							job.shown.size = job.done.load(Ordering::Relaxed);
						}
						job.shown.done = job.shown.size;
						job.shown.path = path;
						if let Work::Upload { replaces, .. } = &job.work {
							let (channel, replaced) = (job.shown.channel, *replaces);
							let is_last = !(self.jobs.iter()).any(|job| {
								let shown = &job.shown;
								(shown.direction, shown.channel) == (Direction::Up, channel) && !shown.state.is_over()
							});
							self.events.send(Event::Uploaded {
								channel,
								is_last,
								replaced,
							});
						}
					}
					// The server didn't want to wait that long, so it starts again.
					Err(_) if was_paused && job.shown.direction == Direction::Up => {
						if job.shown.state == State::Running {
							job.shown.state = State::Waiting;
						}
					}
					Err(e) => job.shown.state = State::Failed(e),
				}
			}
		}
	}

	/// Start as many as may run at the same time.
	fn start_next(&mut self) {
		for direction in [Direction::Up, Direction::Down] {
			let most = match direction {
				Direction::Up => self.settings.uploads,
				Direction::Down => self.settings.downloads,
			};
			let is_running = |job: &&Job| job.shown.direction == direction && job.shown.state == State::Running;
			let mut free = (most.max(1) as usize).saturating_sub(self.jobs.iter().filter(is_running).count());
			for job in &mut self.jobs {
				let is_ready = !matches!(job.work, Work::Download { to: None, .. });
				if free == 0 {
					break;
				}
				if job.shown.direction != direction || job.shown.state != State::Waiting || !is_ready {
					continue;
				}
				free -= 1;
				job.shown.state = State::Running;
				if let (Some(gate), Some(_)) = (&job.gate, &job.task) {
					let _ = gate.send(true);
					continue;
				}
				let (api, reports) = (Arc::clone(&self.api), self.reports.clone());
				let (id, channel, done) = (job.shown.id, job.shown.channel, Arc::clone(&job.done));
				let limits = self.limits.clone();
				let gate = match direction {
					Direction::Up => {
						let (gate, is_open) = watch::channel(true);
						job.gate = Some(gate);
						Some(is_open)
					}
					Direction::Down => None,
				};
				let (work, events) = (job.work.clone(), self.events.clone());
				job.task = Some(tokio::spawn(async move {
					let result = match work {
						Work::Upload { folder, file, replaces } => {
							let limiter = Some(limits.up);
							let flow = Flow { limiter, gate };
							upload(&api, channel, &folder, &file, replaces, flow, done).await
						}
						Work::Download {
							message,
							attachment,
							link,
							to,
						} => {
							let to = to.unwrap_or_default();
							let is_file = link.is_none();
							let result = match link {
								Some(url) => save(&api, &url, 0, to, &limits.down, &done).await,
								None => download(&api, channel, message, attachment, to, &limits.down, &done).await,
							};
							if is_file && result.as_ref().is_err_and(ApiError::is_missing) {
								events.send(Event::FileGone { channel, message });
							}
							result.map(Some)
						}
					};
					let _ = reports.send(Report::Over(id, result.map_err(|e| explain(&e))));
				}));
			}
		}
	}

	fn tell(&mut self) {
		let passed = self.last_look.elapsed();
		let is_time = passed >= TELL_INTERVAL.mul_f32(0.8);
		if is_time {
			self.last_look = Instant::now();
		}
		for job in &mut self.jobs {
			if job.shown.state != State::Done {
				job.shown.done = job.done.load(Ordering::Relaxed);
			}
			if is_time {
				let new = job.shown.done.saturating_sub(job.last_done) as f64 / passed.as_secs_f64();
				job.last_done = job.shown.done;
				job.shown.speed = match job.shown.state {
					State::Running if job.shown.speed == 0.0 => new,
					State::Running => job.shown.speed * (1.0 - NEWEST) + new * NEWEST,
					_ => 0.0,
				};
			}
		}
		let shown: Vec<Transfer> = self.jobs.iter().map(|job| job.shown.clone()).collect();
		self.events.send(Event::Transfers(shown));
	}
}

async fn upload(
	api: &Api,
	channel: Id,
	folder: &str,
	file: &Upload,
	replaces: Option<Id>,
	flow: Flow,
	done: Arc<AtomicU64>,
) -> Result<Option<PathBuf>, ApiError> {
	done.store(0, Ordering::Relaxed);
	let text = files::write_place(folder, &file.name);
	let progress = Progress::with_flow(std::slice::from_ref(file), flow, move |sent| {
		done.store(sent, Ordering::Relaxed);
	});
	api.send_file(channel, None, &text, file, progress).await?;
	if let Some(old) = replaces {
		match api.delete_message(channel, old).await {
			// Someone was faster.
			Err(e) if e.is_missing() => {}
			result => result?,
		}
	}
	Ok(None)
}

/// What went wrong with a file.
pub fn explain(error: &ApiError) -> String {
	match error.is_missing() {
		true => rust_i18n::t!("viewer.gone").into_owned(),
		false => error.to_string(),
	}
}

/// It has another name until all of it is there, so that nobody takes a part for the whole.
fn unfinished(path: &Path) -> PathBuf {
	let name = path.file_name().unwrap_or_default().to_string_lossy();
	path.with_file_name(format!("{name}.part"))
}

/// The one that is wanted, also when it was forwarded.
pub fn find_attachment(message: &Message, wanted: Option<Id>) -> Option<&Attachment> {
	let forwarded = message.message_snapshots.iter().flat_map(|s| &s.attachments);
	let mut all = message.attachments.iter().chain(forwarded);
	all.find(|file| wanted.is_none() || file.id == wanted)
}

async fn download(
	api: &Api,
	channel: Id,
	message: Id,
	attachment: Option<Id>,
	to: PathBuf,
	limiter: &Limiter,
	done: &AtomicU64,
) -> Result<PathBuf, ApiError> {
	// The addresses of files only work for a while, so this asks for a new one.
	let message = api.message(channel, message).await?;
	let attachment = find_attachment(&message, attachment);
	let url = (attachment.and_then(|file| file.url.as_deref())).ok_or(ApiError::Address("The file is gone."))?;
	let size = attachment.map_or(0, |file| file.size);
	save(api, url, size, to, limiter, done).await
}

/// The size is 0 if nobody knows it.
async fn save(
	api: &Api,
	url: &str,
	size: u64,
	to: PathBuf,
	limiter: &Limiter,
	done: &AtomicU64,
) -> Result<PathBuf, ApiError> {
	let failed = |e: std::io::Error| ApiError::File(e.to_string());
	if let Some(folder) = to.parent() {
		fs::create_dir_all(folder).await.map_err(failed)?;
	}
	let part = unfinished(&to);
	let mut start = match done.load(Ordering::Relaxed) {
		// Whatever is there has nothing to do with this.
		0 => 0,
		_ => fs::metadata(&part).await.map_or(0, |found| found.len()),
	};
	if start > size {
		start = 0;
	}
	if start < size || size == 0 {
		let mut response = api.open_file(url, start, None).await?;
		if response.status() != reqwest::StatusCode::PARTIAL_CONTENT {
			// It sends everything again.
			start = 0;
		}
		let mut options = OpenOptions::new();
		options.create(true).write(true);
		let options = if start > 0 {
			options.append(true)
		} else {
			options.truncate(true)
		};
		let mut file = options.open(&part).await.map_err(failed)?;
		done.store(start, Ordering::Relaxed);
		while let Some(chunk) = response.chunk().await? {
			limiter.pass(chunk.len() as u64).await;
			file.write_all(&chunk).await.map_err(failed)?;
			done.fetch_add(chunk.len() as u64, Ordering::Relaxed);
		}
		file.flush().await.map_err(failed)?;
	}
	// Better no file than a broken one.
	if fs::metadata(&part).await.map_err(failed)?.len() != size && size != 0 {
		let _ = fs::remove_file(&part).await;
		done.store(0, Ordering::Relaxed);
		return Err(ApiError::Address("Not all of the file arrived. Try again."));
	}
	fs::rename(&part, &to).await.map_err(failed)?;
	Ok(to)
}

/// How much is on its way, for places with little room: how many, and how fast in both directions.
pub fn summary(transfers: &[Transfer]) -> (usize, f64, f64) {
	let mut speeds: HashMap<bool, f64> = HashMap::new();
	let mut count = 0;
	for transfer in transfers.iter().filter(|t| !t.state.is_over()) {
		count += 1;
		*speeds.entry(transfer.direction == Direction::Up).or_default() += transfer.speed;
	}
	let speed = |is_up| speeds.get(&is_up).copied().unwrap_or_default();
	(count, speed(true), speed(false))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_of_parts() {
		assert_eq!(unfinished(Path::new("/a/b.zip")), Path::new("/a/b.zip.part"));
		assert_eq!(unfinished(Path::new("/a/.b")), Path::new("/a/.b.part"));
	}
}
