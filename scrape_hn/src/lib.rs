use chrono::{DateTime, Utc};
use reqwest::Url;
use serde::Deserialize;

const SEARCH_URL: &str = "https://hn.algolia.com/api/v1/search_by_date";
/// Drops low-signal stories that nobody upvoted.
const MIN_POINTS: u32 = 5;
const MAX_HITS: u32 = 1000;

/// Title words that mark a story as Rust-related.
const RUST_WORDS: &[&str] = &[
    "rust",
    "rustc",
    "rustup",
    "rustdoc",
    "rustfmt",
    "rustls",
    "rustlang",
    "rustacean",
    "rustaceans",
];

pub struct HnEntry {
    pub time: DateTime<Utc>,
    pub url: String,
    pub title: String,
    pub points: u32,
    /// Bare repo links are listed separately from articles.
    pub github: bool,
}

#[derive(Deserialize)]
struct SearchResponse {
    hits: Vec<Hit>,
}

#[derive(Deserialize)]
struct Hit {
    title: Option<String>,
    url: Option<String>,
    created_at_i: i64,
    points: Option<u32>,
}

pub async fn scrape_hn(until: DateTime<Utc>) -> Vec<HnEntry> {
    match scrape_hn_internal(until).await {
        Ok(entries) => entries,
        Err(e) => {
            tracing::error!("scrape_hn error: {e}");
            Vec::new()
        }
    }
}

async fn scrape_hn_internal(until: DateTime<Utc>) -> reqwest::Result<Vec<HnEntry>> {
    let numeric_filters = format!("created_at_i>{},points>={MIN_POINTS}", until.timestamp());
    let max_hits = MAX_HITS.to_string();

    let response: SearchResponse = reqwest::Client::new()
        .get(SEARCH_URL)
        .query(&[
            ("query", "rust"),
            ("tags", "story"),
            ("restrictSearchableAttributes", "title"),
            // Otherwise "rust" also matches "rest", "bust", ...
            ("typoTolerance", "false"),
            ("numericFilters", &numeric_filters),
            ("hitsPerPage", &max_hits),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let mut entries: Vec<HnEntry> = response.hits.into_iter().filter_map(to_entry).collect();
    sort_entries(&mut entries);
    Ok(entries)
}

/// Other links first, then github.com; each sorted by points.
fn sort_entries(entries: &mut [HnEntry]) {
    entries.sort_by(|a, b| {
        a.github
            .cmp(&b.github)
            .then_with(|| b.points.cmp(&a.points))
    });
}

/// Renders entries (as sorted by `scrape_hn`) in a links and a github.com section.
pub fn to_markdown(entries: &[HnEntry]) -> String {
    let mut out = String::new();

    for (heading, github) in [("links", false), ("github.com", true)] {
        let section: Vec<_> = entries.iter().filter(|e| e.github == github).collect();
        if section.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("## {heading}\n"));
        for entry in section {
            out.push_str(&format!(
                "* ({} points) [{}] {} {}\n",
                entry.points,
                entry.time.format("%Y-%m-%d"),
                entry.title,
                entry.url
            ));
        }
    }

    out
}

fn is_github(url: &str) -> bool {
    Url::parse(url)
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(|host| host.trim_start_matches("www.") == "github.com")
        })
        .unwrap_or(false)
}

fn to_entry(hit: Hit) -> Option<HnEntry> {
    let title = hit.title?;
    if !is_rust_title(&title) {
        return None;
    }

    // Skip "Ask HN" and other text-only discussion threads.
    let url = hit.url.filter(|url| !url.is_empty())?;

    Some(HnEntry {
        time: DateTime::from_timestamp(hit.created_at_i, 0)?,
        github: is_github(&url),
        url,
        title,
        points: hit.points.unwrap_or(0),
    })
}

/// Whole-word match, so e.g. "Rusty" or "Trust" don't count.
fn is_rust_title(title: &str) -> bool {
    title
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| RUST_WORDS.contains(&word.to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_titles() {
        assert!(is_rust_title("Show HN: A tiny allocator in Rust"));
        assert!(is_rust_title("Announcing Rust 1.100.0"));
        assert!(is_rust_title("rust-analyzer changelog #300"));
        assert!(is_rust_title("Why we moved from Go to Rust."));
        assert!(is_rust_title("Rewriting rustc's borrow checker"));

        assert!(!is_rust_title("My rusty old bike"));
        assert!(!is_rust_title("Zero trust networking"));
        assert!(!is_rust_title("Rustic recipes for winter"));
    }

    fn entry(github: bool, points: u32) -> HnEntry {
        HnEntry {
            time: DateTime::from_timestamp(0, 0).unwrap(),
            url: String::new(),
            title: String::new(),
            points,
            github,
        }
    }

    #[test]
    fn links_then_github_by_points() {
        let mut entries = vec![
            entry(false, 50),
            entry(true, 10),
            entry(true, 300),
            entry(false, 7),
            entry(false, 100),
        ];
        sort_entries(&mut entries);

        let order: Vec<_> = entries.iter().map(|e| (e.github, e.points)).collect();
        assert_eq!(
            order,
            [
                (false, 100),
                (false, 50),
                (false, 7),
                (true, 300),
                (true, 10)
            ]
        );
    }

    #[test]
    fn github_urls() {
        assert!(is_github("https://github.com/a/b"));
        assert!(is_github("https://www.github.com/a/b"));
        assert!(!is_github("https://rodrigodd.github.io/post"));
        assert!(!is_github("https://gist.github.com/a"));
        assert!(!is_github("not a url"));
    }
}
