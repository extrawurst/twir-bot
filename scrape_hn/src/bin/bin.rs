use chrono::{Duration, Utc};

#[tokio::main]
async fn main() {
    let result = scrape_hn::scrape_hn(Utc::now() - Duration::days(7)).await;

    print!("{}", scrape_hn::to_markdown(&result));
}
