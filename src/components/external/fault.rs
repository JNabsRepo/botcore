//! Disposable negative control. Never part of the default watcher.
#[path = "../author.rs"]
mod author;
fn main() {
    if cfg!(stall) {
        std::thread::sleep(std::time::Duration::from_secs(6));
    }
    if cfg!(bad) {
        use std::io::{Read, Write};
        let mut b = Vec::new();
        std::io::stdin().read_to_end(&mut b).unwrap();
        std::io::stdout().write_all(&[0, 1, 0, 0]).unwrap();
        return;
    }
    author::serve(
        |_| serde_json::json!({"status":"REVIEW","reason":"source-changed","comparison_ids":["P9"],"evidence_ids":["E7","E8"]}),
    );
    if cfg!(crash) {
        std::process::exit(72)
    }
}
