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

//! The HTTP side of the Fluxer API.

use std::{collections::HashMap, sync::Arc, time::Duration};

use reqwest::{Method, StatusCode, header};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
	ChannelChanges, Friendship, Invite, Moderation,
	altcha::{self, AltchaError},
	new_nonce,
	types::{
		Channel, Discovery, Id, Message, NotificationLevel, Overwrite, Quiet, Saved, Status, ThreadList, channel_type,
		parse_list, relationship,
	},
	upload::{self, Progress, Upload},
};
use crate::{
	bots::{Bot, Proof, ProofKind, Token},
	store::Page,
};

pub const USER_AGENT: &str = concat!("Fluster/", env!("CARGO_PKG_VERSION"));

/// Without this, the server acts as if there were no threads.
pub(super) const FEATURES_HEADER: &str = "X-Fluxer-Features";
pub(super) const FEATURES: &str = "channel_threads";

/// How many messages to ask for at once.
pub const PAGE_SIZE: usize = 50;
pub const MOST_MESSAGES: usize = 100;

/// Avatars and thumbnails are far smaller than this.
const MAX_IMAGE_BYTES: usize = 10 << 20;
const MAX_RETRIES: u32 = 3;
const MAX_RETRY_WAIT: Duration = Duration::from_secs(20);

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
	/// The server answered with an error. The message is meant to be read by people.
	#[error("{message}")]
	Server {
		status: StatusCode,
		code: String,
		message: String,
		body: Value,
	},
	#[error("could not reach the server ({})", root_cause(.0))]
	Network(#[from] reqwest::Error),
	#[error("the server sent something that Fluster doesn't understand ({0})")]
	Format(#[from] serde_json::Error),
	#[error(transparent)]
	Altcha(#[from] AltchaError),
	#[error("{0}")]
	Address(&'static str),
	#[error("the image is too big")]
	TooBig,
	#[error("{0}")]
	File(String),
}

impl ApiError {
	/// It's not there, or not anymore.
	pub fn is_missing(&self) -> bool {
		matches!(self, Self::Server { status, .. } if *status == StatusCode::NOT_FOUND)
	}

	/// The token is no good anymore.
	pub fn is_unauthorized(&self) -> bool {
		matches!(self, Self::Server { status, .. } if *status == StatusCode::UNAUTHORIZED)
	}

	pub(super) fn from_response(status: StatusCode, body: &[u8]) -> Self {
		let body: Value = serde_json::from_slice(body).unwrap_or_default();
		Self::Server {
			status,
			code: body["code"].as_str().unwrap_or_default().to_owned(),
			message: error_message(status, &body),
			body,
		}
	}
}

#[derive(Debug)]
pub enum ResetError {
	NeedsProof(ProofKind),
	Api(ApiError),
}

impl From<ApiError> for ResetError {
	fn from(e: ApiError) -> Self {
		Self::Api(e)
	}
}

/// reqwest's own messages say which URL failed but bury the reason, which is the useful part.
fn root_cause(e: &reqwest::Error) -> String {
	if e.is_timeout() {
		return "it took too long to answer".into();
	}
	let mut cause: &dyn std::error::Error = e;
	while let Some(source) = cause.source() {
		cause = source;
	}
	cause.to_string()
}

#[derive(Debug, Deserialize)]
pub struct Handoff {
	pub code: String,
	#[serde(default)]
	pub poll_secret: Option<String>,
}

pub enum LoginOutcome {
	Token(String),
	/// The account has two-factor authentication, and this is the ticket for the second step.
	NeedsTotp(String),
	/// It has two-factor authentication of a kind that only a browser can do.
	NeedsBrowser,
}

/// Turn what people type into the "Server" field into a base URL.
pub fn normalize_server(input: &str) -> Result<String, ApiError> {
	let input = input.trim();
	if input.is_empty() {
		return Err(ApiError::Address("Enter the address of a server first."));
	}

	let url = match input.contains("://") {
		true => input.to_owned(),
		false => format!("https://{input}"),
	};
	let url = reqwest::Url::parse(&url).map_err(|_| ApiError::Address("That server address isn't valid."))?;
	check_scheme(&url)?;
	if !url.has_host() {
		return Err(ApiError::Address("That server address isn't valid."));
	}
	Ok(url.origin().ascii_serialization())
}

/// Passwords and tokens never go over an unencrypted connection, except to this very computer.
pub(super) fn check_scheme(url: &reqwest::Url) -> Result<(), ApiError> {
	match url.scheme() {
		"https" | "wss" => Ok(()),
		"http" | "ws" if matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) => Ok(()),
		_ => Err(ApiError::Address("The server has to use https.")),
	}
}

/// What to look for in the messages of a community or a conversation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchQuery {
	pub guild: Option<Id>,
	pub channel: Option<Id>,
	pub text: String,
	pub authors: Vec<Id>,
	/// Kinds of content, like "image" or "link".
	pub has: Vec<String>,
	/// Starts at 1.
	pub page: u32,
}

#[derive(Debug, Default)]
pub struct SearchResults {
	pub messages: Vec<Message>,
	/// The ones that some of these messages are in.
	pub threads: Vec<Channel>,
	pub total: u32,
	/// The server is still getting these messages ready to be searched, so ask again later.
	pub indexing: bool,
}

/// How many results the server gives at once.
pub const SEARCH_PAGE_SIZE: u32 = 25;

pub struct Api {
	pub(super) http: reqwest::Client,
	/// With `/v1`, without a slash at the end.
	pub(super) base: String,
	pub discovery: Discovery,
	token: Option<String>,
}

impl Api {
	pub fn new_http_client() -> reqwest::Result<reqwest::Client> {
		reqwest::Client::builder()
			.user_agent(USER_AGENT)
			.connect_timeout(Duration::from_secs(10))
			.timeout(Duration::from_secs(30))
			.build()
	}

	/// Ask a server where its API is.
	pub async fn discover(http: reqwest::Client, server: &str) -> Result<Self, ApiError> {
		let url = format!("{}/.well-known/fluxer", normalize_server(server)?);
		let response = http.get(url).send().await?;
		if !response.status().is_success() {
			return Err(ApiError::Address("There is no Fluxer server at that address."));
		}
		let discovery: Discovery = serde_json::from_slice(&response.bytes().await?)
			.map_err(|_| ApiError::Address("There is no Fluxer server at that address."))?;

		let endpoints = &discovery.endpoints;
		for url in [&endpoints.api_client, &endpoints.gateway, &endpoints.webapp] {
			let url = reqwest::Url::parse(url).map_err(|_| ApiError::Address("The server is set up wrong."))?;
			check_scheme(&url)?;
		}

		Ok(Self {
			http,
			base: format!("{}/v1", endpoints.api_client.trim_end_matches('/')),
			discovery,
			token: None,
		})
	}

	pub fn with_token(&self, token: String) -> Arc<Self> {
		Arc::new(Self {
			http: self.http.clone(),
			base: self.base.clone(),
			discovery: self.discovery.clone(),
			token: Some(token),
		})
	}

	pub fn token(&self) -> &str {
		self.token.as_deref().unwrap_or_default()
	}

	pub(super) async fn request(
		&self,
		method: Method,
		path: &str,
		body: Option<&Value>,
		captcha: Option<&str>,
	) -> Result<Value, ApiError> {
		let mut retries = 0;
		loop {
			let mut request =
				(self.http.request(method.clone(), format!("{}{path}", self.base))).header(FEATURES_HEADER, FEATURES);
			if let Some(token) = &self.token {
				request = request.header(header::AUTHORIZATION, token);
			}
			if let Some(captcha) = captcha {
				request = request.header("X-Captcha-Token", captcha);
			}
			if let Some(body) = body {
				request = request.json(body);
			}

			let response = request.send().await?;
			let status = response.status();

			let retry_after = (response.headers().get(header::RETRY_AFTER))
				.and_then(|v| v.to_str().ok()?.parse().ok())
				.map_or(Duration::from_secs(1), Duration::from_secs);
			let bytes = response.bytes().await?;

			if status.is_success() {
				return match bytes.is_empty() {
					true => Ok(Value::Null),
					false => Ok(serde_json::from_slice(&bytes)?),
				};
			}

			// The server did nothing with a request that it answers like this, so it's safe to send again.
			let is_busy = matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE);
			if is_busy && retries < MAX_RETRIES && retry_after <= MAX_RETRY_WAIT {
				retries += 1;
				tokio::time::sleep(retry_after).await;
				continue;
			}

			return Err(ApiError::from_response(status, &bytes));
		}
	}

	/// For the operations where the server may ask for a proof of work first.
	pub(super) async fn request_with_captcha(&self, path: &str, body: &Value) -> Result<Value, ApiError> {
		let mut token = None;
		for _ in 0..3 {
			match self.request(Method::POST, path, Some(body), token.as_deref()).await {
				Err(ApiError::Server { code, body, .. })
					if matches!(code.as_str(), "CAPTCHA_REQUIRED" | "INVALID_CAPTCHA") =>
				{
					let challenge = body["altcha_challenge"].clone();
					let solved = tokio::task::spawn_blocking(move || altcha::solve(&challenge)).await;
					token = Some(solved.map_err(|_| AltchaError::Unsupported)??);
				}
				result => return result,
			}
		}
		Err(ApiError::Address(
			"The server didn't accept the sign-in check. Try again.",
		))
	}

	pub async fn login(&self, login: &str, password: &str) -> Result<LoginOutcome, ApiError> {
		let body = json!({"login": login, "password": password});
		let response = self.request_with_captcha("/auth/login", &body).await?;

		if response["mfa"] == true {
			return Ok(match response["ticket"].as_str() {
				Some(ticket) if response["totp"] == true || response["backup_codes"] == true => {
					LoginOutcome::NeedsTotp(ticket.to_owned())
				}
				_ => LoginOutcome::NeedsBrowser,
			});
		}
		read_token(&response).map(LoginOutcome::Token)
	}

	pub async fn login_totp(&self, ticket: &str, code: &str) -> Result<String, ApiError> {
		let body = json!({"ticket": ticket, "code": code});
		read_token(
			&self
				.request(Method::POST, "/auth/login/mfa/totp", Some(&body), None)
				.await?,
		)
	}

	pub async fn handoff_initiate(&self) -> Result<Handoff, ApiError> {
		let response = self
			.request(Method::POST, "/auth/handoff/initiate", Some(&json!({})), None)
			.await?;
		Ok(serde_json::from_value(response)?)
	}

	/// `None` while the person hasn't confirmed yet.
	pub async fn handoff_poll(&self, handoff: &Handoff) -> Result<Option<String>, ApiError> {
		let path = format!("/auth/handoff/{}/status", encode(&handoff.code));
		let response = match &handoff.poll_secret {
			Some(secret) => {
				let body = json!({"poll_secret": secret});
				self.request(Method::POST, &path, Some(&body), None).await?
			}
			None => self.request(Method::GET, &path, None, None).await?,
		};
		match response["status"].as_str() {
			Some("completed") => read_token(&response).map(Some),
			Some("pending") => Ok(None),
			_ => Err(ApiError::Address("The code has expired. Try again.")),
		}
	}

	pub async fn handoff_cancel(&self, handoff: &Handoff) -> Result<(), ApiError> {
		let body = handoff
			.poll_secret
			.as_ref()
			.map(|secret| json!({"poll_secret": secret}));
		let path = format!("/auth/handoff/{}", encode(&handoff.code));
		self.request(Method::DELETE, &path, body.as_ref(), None).await?;
		Ok(())
	}

	pub async fn logout(&self) -> Result<(), ApiError> {
		self.request(Method::POST, "/auth/logout", None, None).await?;
		Ok(())
	}

	/// Newest first, like the server sends them.
	pub async fn messages(&self, channel: Id, page: Page) -> Result<Vec<Message>, ApiError> {
		self.messages_of(channel, page, PAGE_SIZE).await
	}

	async fn messages_of(&self, channel: Id, page: Page, limit: usize) -> Result<Vec<Message>, ApiError> {
		let mut path = format!("/channels/{channel}/messages?limit={limit}");
		match page {
			Page::Latest => {}
			Page::Before(id) => path += &format!("&before={id}"),
			Page::After(id) => path += &format!("&after={id}"),
			Page::Around(id) => path += &format!("&around={id}"),
		}
		match self.request(Method::GET, &path, None, None).await? {
			Value::Array(items) => Ok(parse_list(items)),
			_ => Ok(Vec::new()),
		}
	}

	pub async fn send_message(
		&self,
		channel: Id,
		content: &str,
		reply_to: Option<Id>,
		nonce: &str,
		files: &[Upload],
		progress: Arc<Progress>,
	) -> Result<Message, ApiError> {
		let mut body = json!({"content": content, "nonce": nonce});
		if let Some(message) = reply_to {
			body["message_reference"] = json!({"message_id": message, "channel_id": channel, "type": 0});
		}
		let message = match files {
			[] => {
				let path = format!("/channels/{channel}/messages");
				self.request(Method::POST, &path, Some(&body), None).await?
			}
			_ => upload::send(self, channel, None, body, files, progress).await?,
		};
		Ok(serde_json::from_value(message)?)
	}

	/// Send a file, or replace the one of an old message, without anyone being told about it.
	pub async fn send_file(
		&self,
		channel: Id,
		old: Option<Id>,
		content: &str,
		file: &Upload,
		progress: Arc<Progress>,
	) -> Result<Message, ApiError> {
		const SILENT: u32 = 1 << 12;
		let body = match old {
			Some(_) => json!({"content": content}),
			None => json!({"content": content, "nonce": new_nonce(), "flags": SILENT}),
		};
		let message = upload::send(self, channel, old, body, std::slice::from_ref(file), progress).await?;
		Ok(serde_json::from_value(message)?)
	}

	pub async fn message(&self, channel: Id, message: Id) -> Result<Message, ApiError> {
		let path = format!("/channels/{channel}/messages/{message}");
		Ok(serde_json::from_value(
			self.request(Method::GET, &path, None, None).await?,
		)?)
	}

	/// The most messages that the server gives at once, newest first.
	pub async fn many_messages(&self, channel: Id, page: Page) -> Result<Vec<Message>, ApiError> {
		self.messages_of(channel, page, MOST_MESSAGES).await
	}

	/// The pinned messages, the last ones to be pinned first. Goes on until there are no more, or far too many.
	pub async fn pins(&self, channel: Id) -> Result<Vec<Message>, ApiError> {
		const PAGES: usize = 6;
		let mut all = Vec::new();
		let mut before = String::new();
		for _ in 0..PAGES {
			let path = format!("/channels/{channel}/messages/pins?limit=50{before}");
			let mut page = self.request(Method::GET, &path, None, None).await?;
			let has_more = page["has_more"] == true;
			let Value::Array(items) = page["items"].take() else {
				break;
			};
			let last = (items.last()).and_then(|item| item["pinned_at"].as_str().map(encode));
			all.extend(parse_list::<Message>(
				items.into_iter().map(|mut item| item["message"].take()).collect(),
			));
			match last.filter(|_| has_more) {
				Some(last) => before = format!("&before={last}"),
				None => break,
			}
		}
		Ok(all)
	}

	/// What this account has put aside for later, the last ones first.
	pub async fn saved_messages(&self) -> Result<Vec<Saved>, ApiError> {
		match (self.request(Method::GET, "/users/@me/saved-messages?limit=100", None, None)).await? {
			Value::Array(items) => Ok(parse_list(items)),
			_ => Ok(Vec::new()),
		}
	}

	pub async fn save_message(&self, channel: Id, message: Id, save: bool) -> Result<(), ApiError> {
		if save {
			let body = json!({"channel_id": channel, "message_id": message});
			(self.request(Method::POST, "/users/@me/saved-messages", Some(&body), None)).await?;
		} else {
			let path = format!("/users/@me/saved-messages/{message}");
			self.request(Method::DELETE, &path, None, None).await?;
		}
		Ok(())
	}

	/// The last messages that were for us in particular.
	pub async fn mentions(&self) -> Result<Vec<Message>, ApiError> {
		match (self.request(Method::GET, "/users/@me/mentions?limit=50", None, None)).await? {
			Value::Array(items) => Ok(parse_list(items)),
			_ => Ok(Vec::new()),
		}
	}

	/// A file from the storage, starting at some byte. The address itself is the permission to read it, so the token stays
	/// out of this.
	pub async fn open_file(&self, url: &str, start: u64, end: Option<u64>) -> Result<reqwest::Response, ApiError> {
		let url = reqwest::Url::parse(url).map_err(|_| ApiError::Address("The server is set up wrong."))?;
		check_scheme(&url)?;
		let mut request = self.http.get(url).timeout(upload::TIMEOUT);
		if start > 0 || end.is_some() {
			let end = end.map_or(String::new(), |end| (end.max(1) - 1).to_string());
			request = request.header(header::RANGE, format!("bytes={start}-{end}"));
		}
		let response = request.send().await?;
		let status = response.status();
		match status.is_success() {
			true => Ok(response),
			false => Err(ApiError::File(format!("the storage answered with {status}"))),
		}
	}

	/// All of a file that isn't too big for that, or its beginning.
	pub async fn read_file(&self, url: &str, most: usize) -> Result<Vec<u8>, ApiError> {
		let mut response = self.open_file(url, 0, None).await?;
		let mut content = Vec::new();
		while let Some(chunk) = response.chunk().await? {
			content.extend_from_slice(&chunk);
			if content.len() >= most {
				content.truncate(most);
				break;
			}
		}
		Ok(content)
	}

	pub async fn search(&self, query: &SearchQuery) -> Result<SearchResults, ApiError> {
		let mut body = json!({"hits_per_page": SEARCH_PAGE_SIZE, "page": query.page.max(1)});
		match (query.guild, query.channel) {
			(Some(guild), _) => body["context_guild_id"] = json!(guild),
			(None, channel) => body["context_channel_id"] = json!(channel),
		}
		if !query.text.is_empty() {
			body["content"] = json!(query.text);
		}
		if !query.authors.is_empty() {
			body["author_id"] = json!(query.authors);
		}
		if !query.has.is_empty() {
			body["has"] = json!(query.has);
		}

		let mut response = (self.request(Method::POST, "/search/messages", Some(&body), None)).await?;
		let messages = match response["messages"].take() {
			Value::Array(items) => parse_list(items),
			_ => Vec::new(),
		};
		Ok(SearchResults {
			messages,
			threads: read_threads(response.clone()),
			total: response["total"].as_u64().unwrap_or_default() as u32,
			indexing: response["indexing"] == true,
		})
	}

	/// Start a call, or call the ones who aren't in it yet.
	pub async fn ring(&self, channel: Id) -> Result<(), ApiError> {
		let path = format!("/channels/{channel}/call/ring");
		self.request(Method::POST, &path, Some(&json!({})), None).await?;
		Ok(())
	}

	/// Make these devices stop ringing. Without anyone in the list, it's ours that stop.
	pub async fn stop_ringing(&self, channel: Id, who: &[Id]) -> Result<(), ApiError> {
		let path = format!("/channels/{channel}/call/stop-ringing");
		let body = match who {
			[] => json!({}),
			_ => json!({"recipients": who}),
		};
		self.request(Method::POST, &path, Some(&body), None).await?;
		Ok(())
	}

	pub async fn edit_message(&self, channel: Id, message: Id, content: &str) -> Result<(), ApiError> {
		let path = format!("/channels/{channel}/messages/{message}");
		let body = json!({"content": content});
		self.request(Method::PATCH, &path, Some(&body), None).await?;
		Ok(())
	}

	pub async fn delete_message(&self, channel: Id, message: Id) -> Result<(), ApiError> {
		let path = format!("/channels/{channel}/messages/{message}");
		self.request(Method::DELETE, &path, None, None).await?;
		Ok(())
	}

	pub async fn react(&self, channel: Id, message: Id, emoji: &str, add: bool) -> Result<(), ApiError> {
		let method = if add { Method::PUT } else { Method::DELETE };
		let emoji = encode(emoji);
		let path = format!("/channels/{channel}/messages/{message}/reactions/{emoji}/@me");
		self.request(method, &path, None, None).await?;
		Ok(())
	}

	pub async fn pin(&self, channel: Id, message: Id, pin: bool) -> Result<(), ApiError> {
		let method = if pin { Method::PUT } else { Method::DELETE };
		let path = format!("/channels/{channel}/pins/{message}");
		self.request(method, &path, None, None).await?;
		Ok(())
	}

	/// Everything after this message is unread again.
	pub async fn mark_unread(&self, channel: Id, last_read: Id, mentions: u32) -> Result<(), ApiError> {
		let path = format!("/channels/{channel}/messages/{last_read}/ack");
		let body = json!({"manual": true, "mention_count": mentions});
		self.request(Method::POST, &path, Some(&body), None).await?;
		Ok(())
	}

	pub async fn typing(&self, channel: Id) -> Result<(), ApiError> {
		self.request(Method::POST, &format!("/channels/{channel}/typing"), None, None)
			.await?;
		Ok(())
	}

	pub async fn ack(&self, channel: Id, message: Id) -> Result<(), ApiError> {
		let path = format!("/channels/{channel}/messages/{message}/ack");
		self.request(Method::POST, &path, Some(&json!({})), None).await?;
		Ok(())
	}

	pub async fn set_status(&self, status: Status) -> Result<(), ApiError> {
		let body = json!({"status": status.name(), "status_resets_at": null, "status_resets_to": null});
		(self.request(Method::PATCH, "/users/@me/settings", Some(&body), None)).await?;
		Ok(())
	}

	pub async fn open_dm(&self, user: Id) -> Result<Channel, ApiError> {
		let body = json!({"recipient_id": user});
		let channel = self
			.request(Method::POST, "/users/@me/channels", Some(&body), None)
			.await?;
		Ok(serde_json::from_value(channel)?)
	}

	pub async fn change_relationship(&self, user: Id, change: Friendship) -> Result<(), ApiError> {
		let (method, body) = match change {
			Friendship::Ask => (Method::POST, Some(json!({}))),
			Friendship::Accept => (Method::PUT, Some(json!({"type": relationship::FRIEND}))),
			Friendship::Block => (Method::PUT, Some(json!({"type": relationship::BLOCKED}))),
			Friendship::Remove => (Method::DELETE, None),
		};
		let path = format!("/users/@me/relationships/{user}");
		self.request(method, &path, body.as_ref(), None).await?;
		Ok(())
	}

	/// Start a thread, from a message if there is one.
	pub async fn create_thread(&self, parent: &Channel, message: Option<Id>, name: &str) -> Result<Channel, ApiError> {
		let (path, body) = match message {
			Some(message) => (
				format!("/channels/{}/messages/{message}/threads", parent.id),
				json!({"name": name}),
			),
			None => {
				let kind = match parent.kind {
					channel_type::GUILD_ANNOUNCEMENT => channel_type::ANNOUNCEMENT_THREAD,
					_ => channel_type::PUBLIC_THREAD,
				};
				let path = format!("/channels/{}/threads", parent.id);
				(path, json!({"name": name, "type": kind}))
			}
		};
		let thread = self.request(Method::POST, &path, Some(&body), None).await?;
		Ok(serde_json::from_value(thread)?)
	}

	pub async fn join_thread(&self, thread: Id, join: bool) -> Result<(), ApiError> {
		let method = if join { Method::PUT } else { Method::DELETE };
		let path = format!("/channels/{thread}/thread-members/@me");
		self.request(method, &path, None, None).await?;
		Ok(())
	}

	/// The threads where nobody wrote anything in a while, the last ones to be archived first. Also returns whether
	/// there are more of them.
	pub async fn archived_threads(
		&self,
		parent: Id,
		before: Option<jiff::Timestamp>,
	) -> Result<(Vec<Channel>, bool), ApiError> {
		let mut path = format!("/channels/{parent}/threads/archived/public?limit=50");
		if let Some(before) = before {
			path += &format!("&before={before}");
		}
		let response = self.request(Method::GET, &path, None, None).await?;
		let has_more = response["has_more"] == true;
		Ok((read_threads(response), has_more))
	}

	pub async fn accept_invite(&self, code: &str) -> Result<(), ApiError> {
		let path = format!("/invites/{}", encode(code));
		self.request(Method::POST, &path, Some(&json!({})), None).await?;
		Ok(())
	}

	/// Returns the code of the new link.
	pub async fn create_invite(&self, channel: Id, invite: Invite) -> Result<String, ApiError> {
		// 0 means that there's no end.
		let body = json!({
			"max_age": invite.lasts.map_or(0, |time| time.as_secs()), "max_uses": u32::from(invite.is_for_one),
			// Otherwise, the server could give us an old one that is just like it.
			"unique": invite.is_for_one, "temporary": false,
		});
		let path = format!("/channels/{channel}/invites");
		let invite = self.request(Method::POST, &path, Some(&body), None).await?;
		(invite["code"].as_str().map(str::to_owned)).ok_or(ApiError::Address("The server didn't send the new link."))
	}

	/// Send a private message, without showing it here first.
	pub async fn write_to(&self, user: Id, text: &str) -> Result<(), ApiError> {
		let channel = self.open_dm(user).await?.id;
		let nothing = Progress::new(&[], |_| {});
		self.send_message(channel, text, None, &new_nonce(), &[], nothing)
			.await?;
		Ok(())
	}

	pub async fn moderate(&self, guild: Id, user: Id, what: &Moderation) -> Result<(), ApiError> {
		let member = format!("/guilds/{guild}/members/{user}");
		let (method, path, body) = match what {
			Moderation::Role(role, true) => (Method::PUT, format!("{member}/roles/{role}"), None),
			Moderation::Role(role, false) => (Method::DELETE, format!("{member}/roles/{role}"), None),
			Moderation::Timeout(time) => {
				let until = time.map(|time| jiff::Timestamp::now() + time);
				(
					Method::PATCH,
					member,
					Some(json!({"communication_disabled_until": until})),
				)
			}
			Moderation::Mute(is_mute) => (Method::PATCH, member, Some(json!({"mute": is_mute}))),
			Moderation::Deafen(is_deaf) => (Method::PATCH, member, Some(json!({"deaf": is_deaf}))),
			Moderation::Move(channel) => (Method::PATCH, member, Some(json!({"channel_id": channel}))),
			Moderation::Kick => (Method::DELETE, member, None),
			// What they wrote stays there.
			Moderation::Ban => {
				let path = format!("/guilds/{guild}/bans/{user}");
				(Method::PUT, path, Some(json!({"delete_message_days": 0})))
			}
		};
		self.request(method, &path, body.as_ref(), None).await?;
		Ok(())
	}

	pub async fn change_channel(&self, channel: Id, changes: &ChannelChanges) -> Result<(), ApiError> {
		let body = json!(changes);
		(self.request(Method::PATCH, &format!("/channels/{channel}"), Some(&body), None)).await?;
		Ok(())
	}

	pub async fn delete_channel(&self, channel: Id) -> Result<(), ApiError> {
		(self.request(Method::DELETE, &format!("/channels/{channel}"), None, None)).await?;
		Ok(())
	}

	pub async fn set_overwrite(&self, channel: Id, overwrite: &Overwrite) -> Result<(), ApiError> {
		let Overwrite { id, kind, allow, deny } = overwrite;
		let path = format!("/channels/{channel}/permissions/{id}");
		if (*allow, *deny) == (0, 0) {
			self.request(Method::DELETE, &path, None, None).await?;
		} else {
			let body = json!({"type": kind, "allow": allow.to_string(), "deny": deny.to_string()});
			self.request(Method::PUT, &path, Some(&body), None).await?;
		}
		Ok(())
	}

	pub async fn set_notifications(
		&self,
		guild: Option<Id>,
		levels: &HashMap<Id, NotificationLevel>,
	) -> Result<(), ApiError> {
		let path = match guild {
			Some(guild) => format!("/users/@me/guilds/{guild}/settings"),
			None => "/users/@me/guilds/@me/settings".to_owned(),
		};
		let body = json!({"channel_overrides": levels});
		self.request(Method::PATCH, &path, Some(&body), None).await?;
		Ok(())
	}

	pub async fn set_thread_notifications(
		&self,
		thread: Id,
		flags: Option<u32>,
		quiet: Option<Quiet>,
	) -> Result<(), ApiError> {
		let mut body = json!({});
		if let Some(flags) = flags {
			body["flags"] = json!(flags);
		}
		if let Some(quiet) = quiet {
			body["muted"] = json!(quiet.is_on());
			body["mute_config"] = json!(quiet.config());
		}
		let path = format!("/channels/{thread}/thread-members/@me/settings");
		self.request(Method::PATCH, &path, Some(&body), None).await?;
		Ok(())
	}

	/// The bots that belong to this account. Applications without a bot are left out.
	pub async fn bots(&self) -> Result<Vec<Bot>, ApiError> {
		let applications = (self.request(Method::GET, "/oauth2/applications/@me", None, None)).await?;
		Ok((applications.as_array().into_iter().flatten())
			.filter_map(read_bot)
			.collect())
	}

	/// A bot that only its owner can add to communities.
	pub async fn create_bot(&self, name: &str) -> Result<(Bot, Token), ApiError> {
		let body = json!({"name": name, "redirect_uris": [], "bot_public": false});
		let application = self.request_with_captcha("/oauth2/applications", &body).await?;
		let token = application["bot"]["token"].as_str();
		(read_bot(&application).zip(token))
			.map(|(bot, token)| (bot, Token(token.to_owned())))
			.ok_or(ApiError::Address("The server didn't send the new bot."))
	}

	/// The old token stops working. Without the right proof, the answer is what the server wants instead.
	pub async fn reset_bot_token(&self, bot: Id, proof: Option<&Proof>) -> Result<Token, ResetError> {
		let body = match proof {
			None => json!({}),
			Some(Proof {
				kind: ProofKind::Code,
				secret,
			}) => json!({"mfa_method": "totp", "mfa_code": secret}),
			Some(Proof { secret, .. }) => json!({"password": secret}),
		};
		let path = format!("/oauth2/applications/{bot}/bot/reset-token");
		match self.request(Method::POST, &path, Some(&body), None).await {
			Ok(answer) => match answer["token"].as_str() {
				Some(token) => Ok(Token(token.to_owned())),
				None => Err(ApiError::Address("The server didn't send the new token.").into()),
			},
			Err(ApiError::Server { code, body, .. }) if code == "SUDO_MODE_REQUIRED" => {
				Err(ResetError::NeedsProof(wanted_proof(&body)))
			}
			Err(e) => Err(e.into()),
		}
	}

	/// Add a bot to a community, with a role that has these permissions.
	pub async fn add_bot(&self, bot: Id, guild: Id, permissions: u64) -> Result<(), ApiError> {
		let body = json!({
			"client_id": bot, "scope": "bot", "guild_id": guild, "permissions": permissions.to_string(),
		});
		(self.request(Method::POST, "/oauth2/authorize/consent", Some(&body), None)).await?;
		Ok(())
	}

	#[cfg(test)]
	pub async fn create_guild(&self, name: &str) -> Result<Id, ApiError> {
		let guild = self
			.request(Method::POST, "/guilds", Some(&json!({"name": name})), None)
			.await?;
		Ok(serde_json::from_value(guild["id"].clone())?)
	}

	#[cfg(test)]
	pub async fn guild_channels(&self, guild: Id) -> Result<Vec<Channel>, ApiError> {
		let channels = self
			.request(Method::GET, &format!("/guilds/{guild}/channels"), None, None)
			.await?;
		Ok(serde_json::from_value(channels)?)
	}

	/// Images are public, so the token stays out of these requests.
	pub async fn image(http: &reqwest::Client, url: &str) -> Result<Vec<u8>, ApiError> {
		let mut response = http.get(url).send().await?.error_for_status()?;
		let mut bytes = Vec::new();
		while let Some(chunk) = response.chunk().await? {
			if bytes.len() + chunk.len() > MAX_IMAGE_BYTES {
				return Err(ApiError::TooBig);
			}
			bytes.extend_from_slice(&chunk);
		}
		Ok(bytes)
	}
}

fn read_threads(response: Value) -> Vec<Channel> {
	(serde_json::from_value::<ThreadList>(response).unwrap_or_default()).into_threads()
}

fn read_bot(application: &Value) -> Option<Bot> {
	let bot = &application["bot"];
	Some(Bot {
		application: serde_json::from_value(application["id"].clone()).ok()?,
		// They can be renamed on their own, and this is the name that people see.
		name: (bot
			.is_object()
			.then(|| bot["username"].as_str().or(application["name"].as_str()))?)?
		.to_owned(),
	})
}

/// Accounts with an authenticator can't use their password for this.
fn wanted_proof(body: &Value) -> ProofKind {
	let methods = &body["methods"];
	match () {
		_ if methods["totp"] == true => ProofKind::Code,
		_ if methods["password"] == true => ProofKind::Password,
		_ => ProofKind::Other,
	}
}

fn read_token(response: &Value) -> Result<String, ApiError> {
	(response["token"].as_str()).map(str::to_owned).ok_or(ApiError::Address(
		"The server didn't sign you in. Try the browser instead.",
	))
}

/// Validation errors only say "invalid form body" at the top, and what is wrong is one level down.
fn error_message(status: StatusCode, body: &Value) -> String {
	let detail = body["errors"][0]["message"].as_str();
	match detail.or(body["message"].as_str()) {
		Some(message) if !message.is_empty() => message.to_owned(),
		_ => format!("The server answered with {status}."),
	}
}

/// Percent-encode one path segment.
pub fn encode(segment: &str) -> String {
	(segment.bytes())
		.map(|b| match b {
			b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'~' | b':' => char::from(b).to_string(),
			b'.' if !segment.trim_matches('.').is_empty() => ".".to_owned(),
			_ => format!("%{b:02X}"),
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn server_addresses() {
		let ok = |s| normalize_server(s).unwrap();
		assert_eq!(ok("chat.example.com"), "https://chat.example.com");
		assert_eq!(ok(" https://chat.example.com/login "), "https://chat.example.com");
		assert_eq!(ok("https://chat.example.com:8443/"), "https://chat.example.com:8443");
		assert_eq!(ok("http://localhost:18080"), "http://localhost:18080");

		for bad in [
			"",
			"  ",
			"http://chat.example.com",
			"file:///etc/passwd",
			"https://",
			"a b",
		] {
			assert!(normalize_server(bad).is_err(), "{bad:?}");
		}
	}

	#[test]
	fn path_segments() {
		assert_eq!(encode("👍"), "%F0%9F%91%8D");
		assert_eq!(encode("blob:123"), "blob:123");
		assert_eq!(encode("../x?y"), "..%2Fx%3Fy");
		assert_eq!(encode(".."), "%2E%2E");
	}

	#[test]
	fn error_messages() {
		let status = StatusCode::BAD_REQUEST;
		let body = json!({"message": "Invalid form body", "errors": [{"path": "login", "message": "Too short"}]});
		assert_eq!(error_message(status, &body), "Too short");
		assert_eq!(error_message(status, &json!({"message": "Nope"})), "Nope");
		assert_eq!(
			error_message(status, &Value::Null),
			"The server answered with 400 Bad Request."
		);
	}

	#[test]
	fn bots() {
		let application = json!({"id": "12", "name": "App", "bot": {"id": "12", "username": "DJ"}});
		let bot = read_bot(&application).unwrap();
		assert_eq!((bot.application, bot.name.as_str()), (Id(12), "DJ"));
		assert_eq!(read_bot(&json!({"id": "12", "name": "App"})), None);

		let wanted = |totp, password| wanted_proof(&json!({"methods": {"totp": totp, "password": password}}));
		assert_eq!(wanted(false, true), ProofKind::Password);
		assert_eq!(wanted(true, true), ProofKind::Code);
		assert_eq!(wanted(false, false), ProofKind::Other);
	}
}
