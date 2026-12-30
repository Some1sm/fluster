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
//! The place where the desktop keeps passwords: KWallet, GNOME Keyring, or anything else that has the
//! `org.freedesktop.secrets` interface.
//!
//! Only the token goes in there. Everything stays on this computer, so it's not encrypted on the way.

use std::{collections::HashMap, time::Duration};

use futures_util::StreamExt;
use tokio::time::timeout;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Type, Value};

/// How long the person has to open it, for example with a password.
const PATIENCE: Duration = Duration::from_secs(300);
const NOTHING: &str = "/";

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
	#[error(transparent)]
	Bus(#[from] zbus::Error),
	#[error("it is locked")]
	Locked,
	#[error("there is nothing in it")]
	Missing,
}

impl From<zbus::zvariant::Error> for SecretError {
	fn from(e: zbus::zvariant::Error) -> Self {
		Self::Bus(e.into())
	}
}

/// The session that it belongs to, something for the encryption, the secret, and what kind of data it is.
#[derive(Debug, serde::Serialize, serde::Deserialize, Type)]
struct Secret {
	session: OwnedObjectPath,
	parameters: Vec<u8>,
	value: Vec<u8>,
	content_type: String,
}

#[zbus::proxy(
	interface = "org.freedesktop.Secret.Service",
	default_service = "org.freedesktop.secrets",
	default_path = "/org/freedesktop/secrets"
)]
trait Service {
	fn open_session(&self, algorithm: &str, input: Value<'_>) -> zbus::Result<(OwnedValue, OwnedObjectPath)>;
	fn search_items(
		&self,
		attributes: HashMap<&str, &str>,
	) -> zbus::Result<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)>;
	fn unlock(&self, objects: &[ObjectPath<'_>]) -> zbus::Result<(Vec<OwnedObjectPath>, OwnedObjectPath)>;
	fn create_collection(
		&self,
		properties: HashMap<&str, Value<'_>>,
		alias: &str,
	) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)>;
	fn read_alias(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
	interface = "org.freedesktop.Secret.Collection",
	default_service = "org.freedesktop.secrets"
)]
trait Collection {
	fn create_item(
		&self,
		properties: HashMap<&str, Value<'_>>,
		secret: &Secret,
		replace: bool,
	) -> zbus::Result<(OwnedObjectPath, OwnedObjectPath)>;
	#[zbus(property)]
	fn locked(&self) -> zbus::Result<bool>;
}

#[zbus::proxy(
	interface = "org.freedesktop.Secret.Item",
	default_service = "org.freedesktop.secrets"
)]
trait Item {
	fn get_secret(&self, session: &ObjectPath<'_>) -> zbus::Result<(Secret,)>;
	fn delete(&self) -> zbus::Result<OwnedObjectPath>;
}

#[zbus::proxy(
	interface = "org.freedesktop.Secret.Prompt",
	default_service = "org.freedesktop.secrets"
)]
trait Prompt {
	fn prompt(&self, window: &str) -> zbus::Result<()>;
	#[zbus(signal)]
	fn completed(&self, dismissed: bool, result: Value<'_>) -> zbus::Result<()>;
}

pub struct Secrets {
	service: ServiceProxy<'static>,
	session: OwnedObjectPath,
	/// Whether it may bother the person with questions. Without this, it only does what works without any.
	may_ask: bool,
}

impl Secrets {
	pub async fn open(may_ask: bool) -> Result<Self, SecretError> {
		let connection = zbus::Connection::session().await?;
		let service = ServiceProxy::new(&connection).await?;
		let (_, session) = service.open_session("plain", Value::from("")).await?;
		Ok(Self {
			service,
			session,
			may_ask,
		})
	}

	fn attributes(server: &str) -> HashMap<&str, &str> {
		HashMap::from([("application", "fluster"), ("server", server)])
	}

	/// Let the desktop ask what it wants to know.
	async fn answer(&self, prompt: &OwnedObjectPath) -> Result<(), SecretError> {
		if prompt.as_str() == NOTHING {
			return Ok(());
		}
		if !self.may_ask {
			return Err(SecretError::Locked);
		}
		let prompt = PromptProxy::builder(self.service.inner().connection())
			.path(prompt)?
			.build()
			.await?;
		let mut answers = prompt.receive_completed().await?;
		prompt.prompt("").await?;
		match timeout(PATIENCE, answers.next()).await {
			Ok(Some(answer)) if !answer.args()?.dismissed => Ok(()),
			_ => Err(SecretError::Locked),
		}
	}

	async fn unlock(&self, object: &ObjectPath<'_>) -> Result<(), SecretError> {
		if !self.may_ask {
			return Err(SecretError::Locked);
		}
		let (_, prompt) = self.service.unlock(std::slice::from_ref(object)).await?;
		self.answer(&prompt).await
	}

	/// The things that are in there about this server.
	async fn items(&self, server: &str) -> Result<Vec<OwnedObjectPath>, SecretError> {
		let (mut items, locked) = self.service.search_items(Self::attributes(server)).await?;
		if items.is_empty()
			&& let Some(item) = locked.first()
		{
			self.unlock(item).await?;
			items = locked;
		}
		Ok(items)
	}

	async fn item(&self, path: &OwnedObjectPath) -> Result<ItemProxy<'static>, SecretError> {
		let item = ItemProxy::builder(self.service.inner().connection()).path(path.clone())?;
		Ok(item.build().await?)
	}

	pub async fn load(&self, server: &str) -> Result<String, SecretError> {
		let items = self.items(server).await?;
		let item = self.item(items.first().ok_or(SecretError::Missing)?).await?;
		let (secret,) = item.get_secret(&self.session).await?;
		let token = String::from_utf8(secret.value).unwrap_or_default();
		(!token.is_empty()).then_some(token).ok_or(SecretError::Missing)
	}

	/// Where new things go. Whoever never used it has to choose a password first.
	async fn collection(&self) -> Result<OwnedObjectPath, SecretError> {
		const ALIAS: &str = "default";
		let mut collection = self.service.read_alias(ALIAS).await?;
		if collection.as_str() == NOTHING && self.may_ask {
			// KDE opens the one with this name when someone logs in.
			let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
			let name = match desktop.split(':').any(|name| name == "KDE") {
				true => "kdewallet",
				false => "Login",
			};
			let properties = HashMap::from([("org.freedesktop.Secret.Collection.Label", Value::from(name))]);
			let (_, prompt) = self.service.create_collection(properties, ALIAS).await?;
			self.answer(&prompt).await?;
			collection = self.service.read_alias(ALIAS).await?;
		}
		match collection.as_str() {
			NOTHING => Err(SecretError::Missing),
			_ => Ok(collection),
		}
	}

	pub async fn store(&self, server: &str, token: &str) -> Result<(), SecretError> {
		let collection = self.collection().await?;
		let proxy = CollectionProxy::builder(self.service.inner().connection())
			.path(&collection)?
			.build()
			.await?;
		if proxy.locked().await? {
			self.unlock(&collection).await?;
		}
		let secret = Secret {
			session: self.session.clone(),
			parameters: Vec::new(),
			value: token.as_bytes().to_vec(),
			content_type: "text/plain".into(),
		};
		let properties = HashMap::from([
			(
				"org.freedesktop.Secret.Item.Label",
				Value::from(format!("Fluster: {server}")),
			),
			(
				"org.freedesktop.Secret.Item.Attributes",
				Value::from(Self::attributes(server)),
			),
		]);
		let (_, prompt) = proxy.create_item(properties, &secret, true).await?;
		self.answer(&prompt).await?;
		// It's going to be the only copy, so better make sure.
		match self.load(server).await? == token {
			true => Ok(()),
			false => Err(SecretError::Missing),
		}
	}

	pub async fn delete(&self, server: &str) -> Result<(), SecretError> {
		for item in self.items(server).await? {
			let prompt = self.item(&item).await?.delete().await?;
			self.answer(&prompt).await?;
		}
		Ok(())
	}
}
