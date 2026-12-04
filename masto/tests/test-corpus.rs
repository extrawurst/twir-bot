use std::fs;

use masto::{decode_mentions, decode_status};

#[test]
fn scan_corpus() {
    for entry_maybe in fs::read_dir("corpus").expect("read_dir failed") {
        let entry = entry_maybe.expect("read_dir failed");
        let name = entry
            .file_name()
            .into_string()
            .expect("non UTF-8 corpus path");

        let data_path = entry.path();
        let data = fs::read(&data_path)
            .unwrap_or_else(|e| panic!("failed to read file at {}: {e}", data_path.display()));

        check_data(&name, data);
    }
}

fn check_data(name: &str, bytes: Vec<u8>) {
    if name.starts_with("mentions_") {
        let decoded = decode_mentions(&bytes).unwrap();
        insta::assert_debug_snapshot!(name, decoded);
    }
    if name.starts_with("status_") {
        let decoded = decode_status(&bytes).unwrap();
        insta::assert_debug_snapshot!(name, decoded);
    }
}
