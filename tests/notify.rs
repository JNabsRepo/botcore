//! Real sealed arrivals, with a poll deadline well outside the test budget.
#![cfg(all(target_os = "linux", target_env = "gnu", target_arch = "x86_64"))]
mod common;
use common::Session;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

fn setup() -> Session {
    let mut client = Session::new();
    client.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let p = client.apply("project.create",json!({"root":"practice-root","draft":{
        "template":"watch/1","project":"Kites","source":{"poll_ms":60000},
        "watch":{"event":"KiteFest","source":"KiteOffice","measure":"entrants","unit":"count","station":"Bay"},
        "rule":{"op":"gte","target":46}}}));
    client.project = p["project"].as_str().unwrap().into();
    client.apply(
        "run.start",
        json!({"revision":p["revision"],"worker_grant":p["worker_grant"],
        "mode":"continuous","launch":"detached","clock":"utc"}),
    );
    wait_for(&mut client, |h| h["live_scan_ms"].as_u64().is_some());
    client
}
fn wait_for(client: &mut Session, check: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let h = client.call("health.get", json!({}));
        if check(&h) {
            return h;
        }
        assert!(start.elapsed() < Duration::from_secs(4), "last status {h}");
        sleep(Duration::from_millis(40));
    }
}
fn seal(dir: &Path, name: &str, count: u64) {
    let record = json!({"schema":"bc.observation/1","source":"KiteOffice","source_record":"kites",
        "source_rev":"1","event":"KiteFest","measure":"entrants","unit":"count","station":"Bay",
        "value":count,"published":1,"status":"final","provenance":"fictional"});
    fs::write(dir.join("partial.part"), record.to_string()).unwrap();
    fs::rename(dir.join("partial.part"), dir.join(name)).unwrap();
}

#[test]
fn sealed_rename_wakes_before_poll_and_duplicate_cannot_emit_again() {
    let mut x = setup();
    let prior = x.call("health.get", json!({}));
    let inbox = x.root.join("projects/Kites/inbox");
    fs::write(inbox.join("partial.part"), b"{").unwrap();
    sleep(Duration::from_millis(60));
    assert_eq!(x.inbox_receipts(), json!({}));
    seal(&inbox, "ready.json", 46);
    let h = wait_for(&mut x, |h| h["minute"].as_u64().is_some_and(|m| m > 0));
    assert_eq!(h["watch"]["mode"], "notify+poll");
    assert_eq!(h["watch"]["generation"], h["generation"]);
    assert_eq!(
        h["watch"]["last_full_scan_ms"],
        prior["watch"]["last_full_scan_ms"]
    );
    assert_eq!(h["live_scan_ms"], prior["live_scan_ms"]);
    assert_eq!(h["pending_effects"], 0);
    let effects = x.call("output.list", json!({}));
    assert_eq!(effects["effects"].as_array().unwrap().len(), 1);
    let decision = x.call(
        "decision.explain",
        json!({"decision":effects["effects"][0]["decision"]}),
    );
    assert_eq!(decision["minimal"]["verdict"], "YES");
    let calls = h["watch"]["hint_scans"].as_u64().unwrap();
    seal(&inbox, "again.json", 46);
    wait_for(&mut x, |h| {
        h["watch"]["hint_scans"].as_u64().unwrap() > calls
    });
    assert_eq!(
        x.inbox_receipts()["again.json"]["receipt"]["disposition"],
        "duplicate"
    );
    seal(&inbox, "ready.json", 47);
    wait_for(&mut x, |h| {
        !h["holds"].as_array().unwrap().is_empty()
            || h["watch"]["hint_scans"].as_u64().unwrap() > calls + 1
    });
    assert_eq!(
        x.inbox_receipts()["ready.json"]["receipt"]["reason"],
        "IDENTITY_CONFLICT"
    );
    assert_eq!(x.call("output.list", json!({})), effects);
    x.stop();
}

#[test]
fn paused_arrivals_reconciled_on_resume_and_swapped_target_rejected() {
    let mut x = setup();
    let mark = x.call("run.pause", json!({"run":"run-1","reason":"owner edit"}));
    let inbox = x.root.join("projects/Kites/inbox");
    seal(&inbox, "pause.json", 46);
    sleep(Duration::from_millis(60));
    assert_eq!(x.inbox_receipts(), json!({}));
    x.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":mark["checkpoint"]}),
    );
    wait_for(&mut x, |h| h["minute"].as_u64().is_some_and(|m| m > 0));
    fs::rename(&inbox, x.root.join("preserved")).unwrap();
    fs::create_dir(&inbox).unwrap();
    seal(&inbox, "stranger.json", 44);
    let h = wait_for(&mut x, |h| h["state"] == "Held");
    assert!(!h["holds"].as_array().unwrap().is_empty());
    assert_eq!(x.inbox_receipts().as_object().unwrap().len(), 1);
    x.stop();
}
