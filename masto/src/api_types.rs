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

/// A Mastodon error body
///
/// Mastodon servers can return this JSON struct as the body as a response to a failed
/// API call.
///
/// For example, attempting to post a huge status can result in
/// `{"error":"Validation failed: Text character limit of 2263 exceeded"}`
///
/// The `error_description` field is not often used.
///
/// See <https://docs.joinmastodon.org/entities/Error/>
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Error {
    pub error: Box<str>,
    pub error_description: Option<Box<str>>,
}

/// A fediverse "id" value.
///
/// IDs are serialized as strings but at least on Mastodon servers
/// are expected to be decimal numbers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(from = "String", into = "String")]
pub struct Id(pub Box<str>);

impl Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl Deref for Id {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<Id> for String {
    fn from(id: Id) -> Self {
        id.0.to_string()
    }
}

impl From<u64> for Id {
    fn from(id: u64) -> Self {
        Id(id.to_string().into())
    }
}

impl From<String> for Id {
    fn from(id: String) -> Self {
        Id(id.into())
    }
}

/// A notification for our account from the server.
///
/// <https://docs.joinmastodon.org/entities/Notification/>
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notification {
    pub id: Id,
    pub created_at: Timestamp,
    pub account: Account,
    pub status: Status,
}

/// Details about a user account.
///
/// <https://docs.joinmastodon.org/entities/Account/>
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub acct: Box<str>,
}

/// A status message that exists on the server.
///
/// <https://docs.joinmastodon.org/entities/Status/>
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub id: Id,
    pub created_at: Timestamp,
    pub account: Account,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<Url>,
    pub content: Box<str>,
    pub visibility: Visibility,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favourited: Option<bool>,
}

/// Visibility of a Status (aka Toot)
///
/// <https://docs.joinmastodon.org/entities/Status/#visibility>
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Custom value (may be allowed on non-Mastodon servers)
    #[serde(untagged)]
    Custom(Box<str>),
}

/// A new status message that we want to POST to the server.
///
/// <https://docs.joinmastodon.org/methods/statuses/#create>
///
/// Note: docs say "data parameters" but JSON body works as well.
/// See <https://docs.joinmastodon.org/client/intro/#parameters>
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostStatus {
    pub status: Box<str>,
    pub visibility: Visibility,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_visibility() {
        assert_eq!(
            serde_json::to_string(&Visibility::Public).unwrap(),
            r#""public""#
        );
        assert_eq!(
            serde_json::from_str::<Visibility>(r#""public""#).unwrap(),
            Visibility::Public
        );
        assert_eq!(
            serde_json::to_string(&Visibility::Custom("odd".into())).unwrap(),
            r#""odd""#
        );
        assert_eq!(
            serde_json::from_str::<Visibility>(r#""odd""#).unwrap(),
            Visibility::Custom("odd".into())
        );
    }
}
