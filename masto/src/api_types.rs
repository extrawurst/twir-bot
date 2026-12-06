//! Raw data structures used to interact directly with the Mastodon API.
//!
//! Many fields we don't use are skipped; they can be added as needed.
//!
//! Serialization/deserialization tips:
//! - names are serialized in snake_case
//! - timestamps are RFC3339. `jiff::Timestamp` works.
//! - `id` integers are serialized as strings; the `Id` type can handle them.
//!
//! For details see:
//! - <https://docs.joinmastodon.org/methods/>
//! - <https://docs.joinmastodon.org/api/>

use std::fmt::Display;
use std::ops::Deref;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use url::Url;

/// A serde wrapper for Mastodon "id" values, which are serialized as strings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Id(pub u64);

impl Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl Deref for Id {
    type Target = u64;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<Id> for String {
    fn from(id: Id) -> Self {
        id.0.to_string()
    }
}

impl PartialEq<u64> for Id {
    fn eq(&self, other: &u64) -> bool {
        self.0 == *other
    }
}

#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("bad id")]
pub struct BadId;

impl TryFrom<String> for Id {
    type Error = BadId;

    fn try_from(value: String) -> Result<Self, BadId> {
        match value.parse::<u64>() {
            Ok(id) => Ok(Id(id)),
            Err(_) => Err(BadId),
        }
    }
}

/// A notification for our account from the server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notification {
    pub id: Id,
    pub created_at: Timestamp,
    pub account: Account,
    pub status: Status,
}

/// Details about a user account.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub acct: Box<str>,
}

/// A status message that exists on the server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub id: Id,
    pub created_at: Timestamp,
    pub account: Account,
    pub url: Url,
    pub content: Box<str>,
    pub visibility: Visibility,
    pub favourited: bool,
}

/// Visibility of a Status (aka Toot)
///
/// <https://docs.joinmastodon.org/entities/Status/#visibility>
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Visible to everyone, shown in public timelines.
    Public,
    /// Visible to public, but not included in public timelines.
    Unlisted,
    /// Visible to followers only, and to any mentioned users.
    Private,
    /// Visible only to mentioned users.
    Direct,
}

/// A new status message that we want to POST to the server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostStatus {
    pub status: Box<str>,
    pub visibility: Visibility,
}
