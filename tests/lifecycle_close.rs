//! Public operations only. Receipts from a prior writer do not prove a drain.
//! Each test uses a private disposable home and a new CLI for every request.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

fn wait(s: &mut Session, state: &str) -> Value {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        let r = s.raw("run.status", json!({"run":"run-1"}));
        if r["result"]["state"] == state {
            return r["result"].clone();
        }
        assert!(Instant::now() < end, "{state} not seen, last={r}");
        sleep(Duration::from_millis(20));
    }
}

fn seal(dir: &Path, name: &str) {
    let tmp = dir.join("inbox/.draft");
    let body = json!({"schema":"bc.observation/1","source":"Festival",
        "source_record":name,"source_rev":"1","event":"NorthPier-Day1","status":"final",
        "measure":"acts","unit":"acts","value":10,"published":1,"provenance":"fictional"});
    fs::write(&tmp, body.to_string()).unwrap();
    fs::rename(tmp, dir.join("inbox").join(format!("{name}.json"))).unwrap();
}

fn block(s: &mut Session, mode: &str) -> (Value, Value) {
    s.setup();
    let dir = s.root.join("projects/P");
    fs::rename(dir.join("journal"), dir.join("offline")).unwrap();
    seal(&dir, "first");
    s.apply(
        "run.start",
        json!({"mode":mode,"clock":"utc","launch":"detached",
        "revision":"R1","worker_grant":"w-P"}),
    );
    let h = wait(s, "Held");
    let o = s.call("output.list", json!({"state":"pending"}));
    assert_eq!(h["pending_effects"], 2);
    assert_eq!(o["effects"].as_array().unwrap().len(), 2);
    (h, o)
}

#[test]
fn unavailable_journal_stop_reports_unresolved_effects() {
    let mut s = Session::new();
    let (h, o) = block(&mut s, "continuous");
    let q = s.req("run.stop", json!({"run":"run-1","reason":"checkpoint"}));
    let stop = s.cli(&q);
    let cold = s.call("health.get", json!({}));
    println!(
        "{}",
        json!({"held":h,"pending":o,"stop":stop,"reopened":cold})
    );
    assert_eq!(s.cli(&q), stop);
    let a = &stop["result"];
    assert_eq!(a["state"], "Stopped");
    assert_eq!(a["checkpoint"], cold["checkpoint"]);
    assert_eq!(cold["pending_effects"], 2);
    assert_eq!(a["pending"], json!({}));
    assert_eq!(a["unknown"].as_array().unwrap().len(), 2);
    for r in [&h, a, &cold] {
        assert_eq!(r["work"]["pending_effects"], 2);
        assert_eq!(r["work"]["undecided"], 0);
        assert_eq!(r["work"]["unknown"], 2);
        assert_eq!(r["work"]["queued"], 0);
        assert_eq!(r["work"]["delivery"], "unresolved");
        assert!(r["work"]["source_backlog"].is_null());
        assert_eq!(r["work"]["generation"], 1);
    }
    for effect in o["effects"].as_array().unwrap() {
        assert!(a["unknown"].as_array().unwrap().contains(&effect["key"]));
    }
    let retry = s.plan(
        "output.reconcile",
        json!({"effect":o["effects"][0]["key"],
                          "choice":"retry","basis":"absent"}),
    );
    assert_eq!(s.cli(&retry)["error"]["code"], "INTEGRITY");
}

#[test]
fn finite_recovery_uses_original_inventory_and_no_later_file() {
    let mut s = Session::new();
    let (old, _) = block(&mut s, "once");
    let dir = s.root.join("projects/P");
    s.kill();
    let cold = s.call("health.get", json!({}));
    assert_eq!(cold["state"], "Interrupted");
    seal(&dir, "later");
    fs::rename(dir.join("offline"), dir.join("journal")).unwrap();
    s.call(
        "run.recover",
        json!({"run":"run-1","mode":"repair","launch":"foreground"}),
    );
    let end = s.call("health.get", json!({}));
    seal(&dir, "after");
    let all = s.inbox_receipts();
    let journal = s.call("output.list", json!({}));
    println!(
        "{}",
        json!({"old":old,"cold":cold,"end":end,"inbox":all,"out":journal})
    );
    assert_eq!(end["state"], "Stopped");
    assert_eq!(end["generation"], 2);
    assert_eq!(end["pending_effects"], 0);
    assert!(end["checkpoint"].is_string());
    assert_eq!(all.as_object().unwrap().len(), 1);
    assert!(all.get("first.json").is_some());
    assert_eq!(journal["effects"].as_array().unwrap().len(), 2);
    assert_eq!(end["work"]["finite_complete"], true);
    assert_eq!(end["work"]["delivery"], "drained");
    assert_eq!(end["holds"], json!([]));
    assert!(!s.root.join("ready").exists());
}

#[test]
fn interrupted_pause_never_advertises_a_current_empty_source() {
    let mut s = Session::new();
    s.setup();
    s.start("utc");
    let pause = s.call("run.pause", json!({"run":"run-1","reason":"freeze"}));
    seal(&s.root.join("projects/P"), "paused");
    s.kill();
    let cold = s.call("health.get", json!({}));
    println!(
        "{}",
        json!({"pause":pause,"cold":cold,"ready":s.root.join("ready").exists()})
    );
    assert_eq!(cold["state"], "Interrupted");
    assert!(!s.root.join("ready").exists());
    assert!(cold["work"]["source_backlog"].is_null());
    assert_eq!(pause["work"]["source_freshness"], "unknown");
    s.call("run.recover", json!({"run":"run-1","mode":"repair"}));
    let h = wait(&mut s, "Paused");
    assert_eq!(h["checkpoint"], pause["checkpoint"]);
    assert_eq!(h["generation"], 2);
    assert_eq!(s.inbox_receipts(), json!({}));
    let resume = s.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":pause["checkpoint"]}),
    );
    assert!(resume["work"]["source_backlog"].is_null());
    let end = Instant::now() + Duration::from_secs(5);
    while s.inbox_receipts()["paused.json"].is_null() {
        assert!(Instant::now() < end);
        sleep(Duration::from_millis(20));
    }
    s.stop();
    let cold = s.call("health.get", json!({}));
    assert_eq!(cold["work"]["delivery"], "drained");
    assert_eq!(cold["work"]["finite_complete"], false);
    assert_eq!(
        s.call("output.list", json!({}))["effects"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn staged_is_queued_and_publication_needs_confirmation() {
    let mut s = Session::new();
    let (_, o) = block(&mut s, "continuous");
    let dir = s.root.join("projects/P");
    fs::rename(dir.join("offline"), dir.join("journal")).unwrap();
    for (i, e) in o["effects"].as_array().unwrap().iter().enumerate() {
        let item = s.call("decision.explain", json!({"decision":e["decision"]}));
        let bytes = item["minimal"].to_string();
        assert_eq!(botcore::hash(bytes.as_bytes()), e["payload_digest"]);
        let k = e["key"].as_str().unwrap();
        let p = if i == 0 {
            format!(".bcj-{k}.part")
        } else {
            format!("{k}.json")
        };
        fs::write(dir.join("journal").join(p), bytes).unwrap();
    }
    let a = s.call("run.stop", json!({"run":"run-1","reason":"checkpoint"}));
    println!("{}", json!({"pending":o,"stop":a}));
    assert_eq!(a["unknown"], json!([o["effects"][1]["key"]]));
    assert_eq!(a["work"]["queued"], 1);
    assert_eq!(a["work"]["unknown"], 1);
    let retry = s.plan(
        "output.reconcile",
        json!({"effect":o["effects"][1]["key"],
                          "choice":"retry","basis":"published"}),
    );
    assert_eq!(s.cli(&retry)["error"]["code"], "INTEGRITY");
    let accepted = s.apply(
        "output.reconcile",
        json!({"effect":o["effects"][1]["key"],
                          "choice":"confirm","basis":"published"}),
    );
    assert_eq!(accepted["status"], "acknowledged");
    s.start("utc");
    let end = Instant::now() + Duration::from_secs(5);
    while s.call("health.get", json!({}))["pending_effects"] != 0 {
        assert!(Instant::now() < end);
        sleep(Duration::from_millis(25));
    }
    s.call("run.stop", json!({"run":"run-2","reason":"verified"}));
    let cold = s.call("health.get", json!({}));
    assert_eq!(cold["work"]["delivery"], "drained");
    assert_eq!(fs::read_dir(dir.join("journal")).unwrap().count(), 2);
}

#[test]
fn loss_of_source_rights_is_visible_without_exposing_effect_keys() {
    let mut s = Session::new();
    let (_, o) = block(&mut s, "continuous");
    let granted = s.apply(
        "access.change",
        json!({"subject":"teacher","change":{
        "operations":["run.stop","health.get"],"project":"P"},"reason":"lifecycle only"}),
    );
    assert_eq!(granted["grant"], "teacher");
    let held = s.apply(
        "rights.record",
        json!({"target":"Festival",
        "grant":{"local":false,"transfer":false},"reason":"withdraw local practice use"}),
    );
    assert_eq!(held["held"], true);
    s.grant = Some("teacher".into());
    let h = s.call("health.get", json!({}));
    let stop = s.call("run.stop", json!({"run":"run-1","reason":"checkpoint"}));
    println!("{}", json!({"health":h,"stop":stop}));
    for r in [&h, &stop] {
        assert_eq!(r["work"]["delivery"], "unresolved");
        assert_eq!(r["work"]["unknown"], 2);
        assert_eq!(r["work"]["omitted_refs"], 2);
        assert_eq!(r["work"]["next"], "ask-owner");
        assert_eq!(r["work"]["unknown_refs"], json!([]));
        for row in o["effects"].as_array().unwrap() {
            assert!(!r.to_string().contains(row["key"].as_str().unwrap()));
        }
        assert!(
            r["work"]["hold_reasons"]
                .as_array()
                .is_some_and(|v| v.contains(&json!("RIGHTS_HELD")))
        );
    }
    assert_eq!(stop["unknown"], json!([]));
}
