use std::time::Duration;
use std::{env, process};

use masto::{Id, MastoClient, Visibility};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let arg1 = args.next();
    let arg2 = args.next();

    let server_url = env::var("MASTO_SERVER_URL").expect("MASTO_SERVER_URL is required");
    let access_token = env::var("MASTO_ACCESS_TOKEN").expect("MASTO_ACCESS_TOKEN is required");

    let masto =
        MastoClient::new(server_url, access_token).expect("failed to create mastodon client");

    masto.verify_credentials().await.unwrap();
    println!("credentials verified!");

    match (arg1.as_deref(), arg2) {
        (None, None) => {}
        (Some("mentions"), last_id) => {
            let last_id = last_id.map(Id::from);
            print_mentions(&masto, last_id).await;
        }
        (Some("post"), Some(message)) => {
            create_status(&masto, &message).await;
        }
        (Some("read"), Some(id)) => {
            let id = Id::from(id);
            get_status(&masto, id).await;
        }
        (Some("like"), Some(id)) => {
            let id = Id::from(id);
            like_status(&masto, id, true).await;
        }
        (Some("unlike"), Some(id)) => {
            let id = Id::from(id);
            like_status(&masto, id, false).await;
        }
        _ => {
            eprintln!(
                "Usage:\nmasto mentions [last-id]\nmasto post <message-text>\nmasto [read|like|unlike] <id>\n"
            );
        }
    }

    println!("\ndone!");
}

async fn print_mentions(masto: &MastoClient, mut last_seen: Option<Id>) {
    // Collect mentions in batches, just to test the pagination.
    let max_count = 20;
    // Ignore notifications older than this, just so we never repeat ancient messages.
    // FIXME: should we delete the notifications instead?
    let time_floor = jiff::Timestamp::now() - Duration::from_hours(24 * 60);

    println!("Mentions since {last_seen:?}:");

    loop {
        let mentions = masto.get_mentions(max_count, last_seen).await.unwrap();
        if mentions.is_empty() {
            println!("End of mentions");
            break;
        }

        for mention in &mentions {
            if mention.time < time_floor {
                println!("ignoring mention {}, too old", mention.id);
                continue;
            }
            println!(
                "Mention by {} at {} [id {}] <{}>:",
                mention.account, mention.time, mention.id, mention.url
            );
            println!("{}\n", mention.content);
        }

        last_seen = mentions.last().map(|m| m.id.clone());
    }
}

async fn create_status(masto: &MastoClient, text: &str) {
    let ident = process::id().to_string();
    let status = masto
        .create_status(text, Visibility::Direct, &ident)
        .await
        .unwrap();

    let Some(status) = status else {
        println!("post succeeded, but failed to parse the resulting status");
        return;
    };

    let id = status.id;
    let url = status.url.expect("missing url in status");

    println!("successful post {id} at {url}");
}

async fn get_status(masto: &MastoClient, id: Id) {
    let status = masto.get_status(id).await.unwrap();

    println!("{status:#?}");
}

async fn like_status(masto: &MastoClient, id: Id, fave: bool) {
    masto.favourite_status(id.clone(), fave).await.unwrap();

    println!(
        "successfully {} post {id}",
        if fave { "liked" } else { "unliked" }
    );
}
