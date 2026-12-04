use std::fmt::Display;
use std::ops::Deref;

use jiff::Timestamp;
use reqwest::Response;
use reqwest::header::{self, HeaderMap, HeaderValue};
use url::Url;

use crate::api_types::{Notification, PostStatus, Status};

mod api_types;

pub use api_types::Visibility;

pub struct MastoClient {
    server_url: Url,
    client: reqwest::Client,
}

impl MastoClient {
    pub fn new(server_url: impl AsRef<str>, token: impl AsRef<str>) -> Self {
        let user_agent = HeaderValue::from_str("twir-bot").unwrap();

        let auth_value = format!("Bearer {}", token.as_ref());
        let mut auth_value = HeaderValue::from_str(&auth_value).expect("bad token");
        auth_value.set_sensitive(true);

        let headers: HeaderMap = [
            (header::USER_AGENT, user_agent),
            (header::AUTHORIZATION, auth_value),
        ]
        .into_iter()
        .collect();

        Self {
            server_url: Url::parse(server_url.as_ref()).expect("bad server url"),
            client: reqwest::Client::builder()
                .default_headers(headers)
                .build()
                .expect("failed to construct reqwest client"),
        }
    }

    /// Perform an HTTP GET request to the configured server_url and with our default headers.
    ///
    /// This will return an `Err` if the request fails or responds with a 4xx error code.
    ///
    /// If successful, it returns a `Response`: note you will still need to collect the response
    /// body using `.json()`, `.bytes()`, etc.
    async fn http_get(&self, path: &str) -> anyhow::Result<Response> {
        let mut url = self.server_url.clone();
        url.set_path(path);
        self.get(url).await
    }

    /// Perform an HTTP GET and handle errors in a consistent way.
    async fn get(&self, url: Url) -> anyhow::Result<Response> {
        // Steps are broken apart to make it easier to `dbg!()` individual steps.
        let request = self.client.get(url);
        let response = request.send().await;
        let response = response?.error_for_status()?;

        Ok(response)
    }

    pub async fn verify_credentials(&self) -> anyhow::Result<()> {
        self.http_get("/api/v1/apps/verify_credentials").await?;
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
    pub async fn get_mentions(
        &self,
        max_count: usize,
        newer_than: Option<u64>,
    ) -> anyhow::Result<Vec<Mention>> {
        let url = {
            // FIXME: make this a helper fn
            let path = "/api/v1/notifications";
            let mut url = self.server_url.clone();
            url.set_path(path);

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

        if false {
            use tokio::io::AsyncWriteExt as _;

            // For debugging, write out some notifications so we can create a test corpus.
            if let Ok(mut output_file) = tokio::fs::File::create_new("notifications.json").await {
                output_file.write_all(&response).await.unwrap();
            }
        }

        decode_mentions(&response)
    }

    /// Post a new status message (aka toot).
    ///
    /// If successful, this will return the URL of the status.
    ///
    /// <https://docs.joinmastodon.org/methods/statuses/#create>
    pub async fn create_post(&self, contents: &str, visibility: Visibility) -> anyhow::Result<Url> {
        use sha2::Digest as _;

        // Idempotency-Key: Provide this header with any arbitrary string to prevent
        // duplicate submissions of the same status. Consider using a hash or UUID
        // generated client-side. Idempotency keys are stored for up to 1 hour.
        let contents_hash = sha2::Sha512_256::digest(contents);
        let contents_hash = hex::encode(contents_hash);

        let status = PostStatus {
            status: contents.into(),
            visibility,
        };

        let mut url = self.server_url.clone();
        url.set_path("/api/v1/statuses");

        let post = self
            .client
            .post(url)
            .header("Idempotency-Key", contents_hash)
            .json(&status);

        let response = post.send().await?.error_for_status()?.bytes().await?;

        if false {
            // For debugging, capture HTTP responses so we can build tests from them.
            tokio::fs::write("post_response.json", &response)
                .await
                .unwrap();
        }

        let status = decode_status(&response)?;

        Ok(status.url)
    }
}

/// Decode http body bytes to a list of `Mention`s.
#[doc(hidden)]
pub fn decode_mentions(response: &[u8]) -> anyhow::Result<Vec<Mention>> {
    let notifications: Vec<Notification> = serde_json::from_slice(response)?;

    // We will discard notifications that can't be parsed as mentions.
    let mut mentions: Vec<Mention> = notifications
        .iter()
        .rev()
        .filter_map(|notification| {
            Mention::try_from(notification)
                .inspect_err(|e| eprintln!("failed to parse notification {}: {e}", notification.id))
                .ok()
        })
        .collect();

    // Sort by `id` ascending, just in case they weren't returned in the expected order
    // (normally the server returns them newest-to-oldest)
    mentions.sort_by_key(|mention| mention.id);

    Ok(mentions)
}

/// Decode http body bytes to a `Status`
#[doc(hidden)]
pub fn decode_status(response: &[u8]) -> anyhow::Result<Status> {
    let status: Status = serde_json::from_slice(response)?;
    Ok(status)
}

/// A useful way of looking at mentions.
#[derive(Debug, Clone)]
pub struct Mention {
    /// A stable value used to uniquely identify this notification
    pub id: u64,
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

        Ok(Self {
            id: notification.id.0,
            time: notification.created_at,
            account: notification.account.acct.clone(),
            url: notification.status.url.clone(),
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
        self.0.fmt(f)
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
