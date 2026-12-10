use std::fmt::{Debug, Display};
use std::ops::Deref;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use jiff::Timestamp;
use reqwest::Response;
use reqwest::header::{self, HeaderMap, HeaderValue};
use url::Url;

use crate::api_types::{Notification, PostStatus};

#[doc(hidden)]
pub mod api_types;

pub use api_types::{Account, Id, Status, Visibility};

const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

/// A Mastodon API client.
///
/// Note: This is built to work against Mastodon servers. It has not been tested to work on
/// other servers with similar API implementations.
pub struct MastoClient {
    server_url: Url,
    client: reqwest::Client,
}

impl MastoClient {
    pub fn new(server_url: impl AsRef<str>, token: impl AsRef<str>) -> anyhow::Result<Self> {
        let mut server_url = Url::parse(server_url.as_ref()).context("bad server url")?;
        // Fix up the server url path, appending a `/` if needed.
        // This allows Url::join to work properly.
        let path = server_url.path();
        if !path.is_empty() && !path.ends_with("/") {
            server_url.set_path(&format!("{path}/"));
        }

        let user_agent = HeaderValue::from_str("twir-bot").unwrap();

        let auth_value = format!("Bearer {}", token.as_ref());
        let Ok(mut auth_value) = HeaderValue::from_str(&auth_value) else {
            bail!("bad auth token");
        };
        auth_value.set_sensitive(true);

        let headers: HeaderMap = [
            (header::USER_AGENT, user_agent),
            (header::AUTHORIZATION, auth_value),
        ]
        .into_iter()
        .collect();

        Ok(Self {
            server_url,
            client: reqwest::Client::builder()
                .default_headers(headers)
                .connect_timeout(HTTP_TIMEOUT)
                .timeout(HTTP_TIMEOUT)
                .build()
                .context("failed to construct masto reqwest client")?,
        })
    }

    /// Perform an HTTP GET and handle errors in a consistent way.
    ///
    /// This will return an `Err` if the request fails or responds with a 4xx error code.
    ///
    /// If successful, it returns a `Response`: note you will still need to collect the response
    /// body using `.json()`, `.bytes()`, etc.
    async fn get(&self, url: Url) -> anyhow::Result<Response> {
        // Steps are broken apart to make it easier to `dbg!()` individual steps.
        let request = self.client.get(url);
        let response = request.send().await;
        let response = response?.extract_error().await?;

        Ok(response)
    }

    pub async fn verify_credentials(&self) -> anyhow::Result<()> {
        let url = self.server_url.join("api/v1/apps/verify_credentials")?;
        self.get(url).await?;
        Ok(())
    }

    /// Retrieve some notifications of mentions.
    ///
    /// If `newer_than` is `Some`, it will start returning notifications that
    /// are newer than that id. This allows pagination if `newer_than` is set
    /// to the last id sent. It can be set to an arbitrary value (e.g. 0) to
    /// page through all notifications from the start of time.
    ///
    /// If set to `None`, it will return only the newest `max_count` mentions.
    ///
    /// Mentions will always be sorted from lowest id to highest.
    ///
    /// See <https://docs.joinmastodon.org/methods/notifications/#get>
    //
    pub async fn get_mentions(
        &self,
        max_count: usize,
        newer_than: Option<Id>,
    ) -> anyhow::Result<Vec<Mention>> {
        let url = {
            let mut url = self.server_url.join("api/v1/notifications")?;

            url.query_pairs_mut()
                .append_pair("limit", &max_count.to_string());
            url.query_pairs_mut().append_pair("types[]", "mention");
            if let Some(min_id) = newer_than {
                url.query_pairs_mut()
                    .append_pair("min_id", &min_id.to_string());
            }
            url
        };

        let response = self.get(url).await?.bytes().await?;

        response_capture(&response, "notifications.json").await;

        decode_mentions(&response)
    }

    /// Post a new status message (aka toot).
    ///
    /// The `request_ident` parameter is used to prevent double-posting, by tying retries
    /// to the same identifier. It can be an arbitrary string.
    ///
    /// If successful, this will return the `Status` returned by the server, which
    /// (among other things) contains its ID and URL.
    ///
    /// <https://docs.joinmastodon.org/methods/statuses/#create>
    pub async fn create_status(
        &self,
        contents: &str,
        visibility: Visibility,
        request_ident: &str,
    ) -> anyhow::Result<Option<Status>> {
        let contents_hash =
            idempotency_hash(&[contents, &format!("{visibility:?}"), request_ident]);
        let status = PostStatus {
            status: contents.into(),
            visibility,
        };

        let url = self.server_url.join("api/v1/statuses")?;

        let post = self
            .client
            .post(url)
            .header("Idempotency-Key", contents_hash)
            .json(&status);

        let response = post.send().await?.extract_error().await?.bytes().await?;
        response_capture(&response, "post_response.json").await;

        // If the decoding fails, we will return Ok(None) meaning the post
        // succeeded but we can't decode the result for some reason.
        let status = decode_status(&response).ok();

        Ok(status)
    }

    /// Retrieve a status message.
    pub async fn get_status(&self, message_id: Id) -> anyhow::Result<Status> {
        let url = self
            .server_url
            .join(&format!("api/v1/statuses/{message_id}"))?;

        let response = self.get(url).await?.bytes().await?;
        response_capture(&response, "status.json").await;
        decode_status(&response)
    }

    /// Favourite (aka "like") or Un-favorite (aka "unlike") a status message.
    ///
    /// Set `fave` `true` to like a status, `false` to undo that.
    ///
    /// <https://docs.joinmastodon.org/methods/statuses/#favourite>
    pub async fn favourite_status(&self, message_id: Id, fave: bool) -> anyhow::Result<()> {
        let un = if fave { "" } else { "un" };

        let url = self
            .server_url
            .join(&format!("api/v1/statuses/{message_id}/{un}favourite"))?;

        // This POST does not supply a message body, as the required data
        // is contained in the URL.
        let post = self.client.post(url);
        post.send().await?.extract_error().await?;

        Ok(())
    }
}

/// Extract an error from an API response.
///
/// This is meant to work like reqwest `error_for_status`, but it
/// makes a best-effort attempt to identify a mastodon error struct
/// in the response body.
trait ExtractError: Sized {
    async fn extract_error(self) -> anyhow::Result<Self>;
}

impl ExtractError for Response {
    async fn extract_error(self) -> anyhow::Result<Self> {
        match self.error_for_status_ref() {
            Ok(_) => Ok(self),
            Err(reqwest_error) => {
                match self.json::<api_types::Error>().await {
                    Ok(mastodon_error) => {
                        let mut err = anyhow!(reqwest_error);
                        // Because anyhow lists the errors from the outside-in,
                        // add the "error" field last.
                        if let Some(desc) = mastodon_error.error_description {
                            err = err.context(desc);
                        }
                        let err = err.context(mastodon_error.error);
                        Err(err)
                    }
                    Err(_body_error) => {
                        // failed to get the body, or to deserialize an Error struct.
                        Err(reqwest_error.into())
                    }
                }
            }
        }
    }
}

/// Enable this to capture live HTTP response bodies.
const ENABLE_RESPONSE_CAPTURE: bool = false;

/// Capture HTTP response body to a file, for help with offline debugging and
/// as a corpus for building tests.
async fn response_capture(body: &[u8], filename: &str) {
    if ENABLE_RESPONSE_CAPTURE {
        tokio::fs::write(filename, body).await.unwrap();
    }
}

/// Create a stable hash of some data, for use with the `Idempotency-Key` header.
///
/// This is used by the server to prevent retries from double-posting.
fn idempotency_hash(data: &[impl AsRef<[u8]>]) -> String {
    use sha2::Digest as _;

    let mut hasher = sha2::Sha512_256::new();
    for chunk in data {
        hasher.update(chunk);
    }
    let hash = hasher.finalize();

    hex::encode(hash)
}

/// Decode http body bytes to a list of `Mention`s.
#[doc(hidden)]
pub fn decode_mentions(response: &[u8]) -> anyhow::Result<Vec<Mention>> {
    let notifications: Vec<Notification> =
        serde_json::from_slice(response).context("error deserializing notifications")?;

    // We will discard notifications that can't be parsed as mentions.
    let mentions: Vec<Mention> = notifications
        .iter()
        .rev()
        .filter_map(|notification| {
            Mention::try_from(notification)
                .inspect_err(|e| eprintln!("failed to parse notification {}: {e}", notification.id))
                .ok()
        })
        .collect();

    Ok(mentions)
}

/// Decode http body bytes to a `Status`
#[doc(hidden)]
pub fn decode_status(response: &[u8]) -> anyhow::Result<Status> {
    let status: Status = serde_json::from_slice(response).context("error deserializing status")?;
    Ok(status)
}

/// A useful way of looking at mentions.
#[derive(Debug, Clone)]
pub struct Mention {
    /// A stable value used to uniquely identify this notification
    pub id: Id,
    /// The timestamp of the notification.
    pub time: Timestamp,
    /// The account name that mentioned us
    pub account: Box<str>,
    /// The post URL.
    pub url: Url,
    /// The content of the post in which we were mentioned.
    pub content: RenderedHtml,
}

impl TryFrom<&Notification> for Mention {
    type Error = anyhow::Error;

    fn try_from(notification: &Notification) -> anyhow::Result<Self> {
        let content = RenderedHtml::try_from(notification.status.content.as_ref())?;

        let Some(url) = notification.status.url.clone() else {
            bail!("missing url in notification {}", notification.id);
        };

        Ok(Self {
            id: notification.id.clone(),
            time: notification.created_at,
            account: notification.account.acct.clone(),
            url,
            content,
        })
    }
}

#[derive(Debug, Clone)]
pub struct RenderedHtml(pub Box<str>);

impl Deref for RenderedHtml {
    type Target = Box<str>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Display for RenderedHtml {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Display::fmt(&self.0, f)
    }
}

impl PartialEq<str> for RenderedHtml {
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("failed to parse html content")]
pub struct BadHtml;

impl TryFrom<&str> for RenderedHtml {
    type Error = BadHtml;

    fn try_from(html: &str) -> Result<Self, BadHtml> {
        let text_columns = 80;
        let content = html.as_bytes();
        match html2text::from_read(content, text_columns) {
            Ok(text) => Ok(Self(text.into())),
            Err(_) => Err(BadHtml),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_idempotency() {
        let a = idempotency_hash(&["abc"]);
        let b = idempotency_hash(&["abd"]);
        assert_ne!(a, b);
        let c = idempotency_hash(&["abc", "d"]);
        assert_ne!(a, c);
    }
}
