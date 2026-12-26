//! Black-box checks using separate CLI processes and disposable Linux workers.
#![cfg(target_os = "linux")]
mod common;

use common::Session;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::Barrier,
    thread,
    time::Duration,
};

fn running(clock: &str) -> Session {
    let mut x = Session::new();
    x.setup();
    x.start(clock);
    x
}

// Release all clients together. Each process uses the public command, so the
// assertion covers lock handoff and worker admission as well as the handler.
fn race(x: &Session, requests: &[Value]) -> Vec<Value> {
    let gate = Barrier::new(requests.len());
    thread::scope(|scope| {
        let handles: Vec<_> = requests
            .iter()
            .map(|q| {
                let gate = &gate;
                scope.spawn(move || {
                    gate.wait();
                    x.cli(q)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    })
}

fn lookup(x: &mut Session, q: &Value) -> Value {
    x.call(
        "receipt.get",
        json!({"operation":q["op"],"original_key":q["key"]}),
    )
}

fn denied(r: &Value, code: &str) {
    assert_eq!(r["error"]["code"], code, "{r}");
    assert!(r["result"].is_null(), "{r}");
}

fn report(delivery: &str) -> Value {
    json!({"source":"inbox","delivery":delivery,"record":{
        "schema":"bc.observation/1","source":"Festival","source_record":"guest",
        "source_rev":"1","event":"NorthPier-Day1","measure":"acts","unit":"acts",
        "value":10,"published":1,"status":"final","provenance":"fictional"
    }})
}

#[test]
fn one_recovery_claim_preserves_pause_and_checkpoint() {
    let mut x = running("practice");
    let pause = x.call("run.pause", json!({"run":"run-1","reason":"break"}));
    x.deliver("A");
    x.kill();
    let interrupted = x.call("health.get", json!({}));
    assert_eq!(interrupted["state"], "Interrupted");
    assert_eq!(interrupted["desired"], "Paused");
    let claims: Vec<_> = (0..6)
        .map(|_| x.req("run.recover", json!({"run":"run-1","mode":"repair"})))
        .collect();
    let replies = race(&x, &claims);
    let mut wins = 0;
    for (q, r) in claims.iter().zip(&replies) {
        let receipt = lookup(&mut x, q);
        if r["status"] == "ok" {
            wins += 1;
            assert_eq!(r["result"]["generation"], 2);
            assert_eq!(receipt["receipt"], *r);
        } else {
            // A client queued against the previous worker can be fenced out
            // before the new worker inspects the command.
            assert!(
                matches!(r["error"]["code"].as_str(), Some("BUSY" | "DEADLINE")),
                "{r}"
            );
            assert_eq!(receipt["state"], "unknown", "{receipt}");
        }
    }
    assert_eq!(wins, 1, "{replies:?}");
    let events = x.call("event.follow", json!({"filter":"run.recover"}));
    assert_eq!(events["records"].as_array().unwrap().len(), 1);
    thread::sleep(Duration::from_millis(300));
    let state = x.call("health.get", json!({}));
    assert_eq!(state["state"], "Paused");
    assert_eq!(state["generation"], 2);
    assert_eq!(state["checkpoint"], pause["checkpoint"]);
    assert_eq!(
        x.call("source.inspect", json!({"source":"inbox"}))["receipts"],
        json!({})
    );
    let stale = x.plan(
        "run.resume",
        json!({"run":"run-1","checkpoint":"unrelated"}),
    );
    denied(&x.cli(&stale), "BUSY");
    x.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":pause["checkpoint"]}),
    );
    x.advance(1);
    assert_eq!(
        x.call("decision.explain", json!({"decision":"d-1"}))["minimal"]["visible"],
        json!(["A"])
    );
    x.stop();
}

#[test]
fn concurrent_retries_and_distinct_deliveries_produce_one_observation() {
    let mut x = running("utc");
    let q = x.req("input.submit", report("batch"));
    let retries: Vec<_> = (0..8)
        .map(|n| {
            let mut r = q.clone();
            r["request_id"] = json!(format!("client-{n}"));
            r
        })
        .collect();
    let replies = race(&x, &retries);
    let first = &replies[0];
    assert_eq!(first["result"]["disposition"], "accepted", "{first}");
    assert!(replies.iter().all(|r| r == first), "{replies:?}");
    let more: Vec<_> = (0..6)
        .map(|n| x.req("input.submit", report(&format!("new-{n}"))))
        .collect();
    for (q, r) in more.iter().zip(race(&x, &more)) {
        assert_eq!(r["result"]["disposition"], "duplicate", "{r}");
        assert_eq!(lookup(&mut x, q)["receipt"], r);
    }
    let events = x.call("event.follow", json!({"filter":"input.submit"}));
    let rows = events["records"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert!(
        rows.windows(2)
            .all(|w| w[0]["seq"].as_u64() < w[1]["seq"].as_u64())
    );
    x.kill();
    x.call("run.recover", json!({"run":"run-1","mode":"repair"}));
    assert_eq!(lookup(&mut x, &q)["receipt"], *first);
    assert_eq!(x.cli(&q), *first);
    let mut changed = q.clone();
    changed["args"]["record"]["value"] = json!(11);
    denied(&x.cli(&changed), "KEY_REUSED");
    let after = x.call(
        "event.follow",
        json!({"filter":"input.submit","after":events["next"]}),
    );
    assert_eq!(after["records"], json!([]));
    let effects = x.call("output.list", json!({}));
    let pier: Vec<_> = effects["effects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["decision"].as_str().unwrap().starts_with("d-"))
        .collect();
    assert_eq!(pier.len(), 1, "{effects}");
    assert_eq!(pier[0]["state"], "acknowledged");
    let d = x.call("decision.explain", json!({"decision":pier[0]["decision"]}));
    assert_eq!(d["minimal"]["visible"], json!(["guest"]));
    assert_eq!(d["minimal"]["verdict"], "YES");
    x.stop();
}

#[test]
fn discard_planned_reply_then_recover_original_after_revision_changed() {
    let mut x = Session::new();
    x.setup();
    let mut q=x.plan("project.apply",json!({"base":"R1","lock":"practice-v1","draft":{"template":"two-events/1","source":{"poll_ms":750}}}));
    // No response bytes reach the client. Its only handle for lookup is the
    // initial request. The child exit status proves acceptance for this test.
    let mut cli = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .arg("project.apply")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    cli.stdin
        .take()
        .unwrap()
        .write_all(q.to_string().as_bytes())
        .unwrap();
    assert!(cli.wait().unwrap().success());
    let recovered = lookup(&mut x, &q);
    assert_eq!(recovered["state"], "committed");
    let original = &recovered["receipt"];
    assert_eq!(original["result"]["revision"], "R2");
    assert_eq!(original["request_id"], q["request_id"]);
    q["request_id"] = json!("fresh-client");
    assert_eq!(x.cli(&q), *original);
    q["args"]["draft"]["source"]["poll_ms"] = json!(1250);
    denied(&x.cli(&q), "KEY_REUSED");
    let now = x.call("project.open", json!({}));
    assert_eq!(now["revision"], "R2");
    assert_eq!(now["effective"]["source"]["poll_ms"], 750);
    let events = x.call("event.follow", json!({"filter":"project.apply"}));
    assert_eq!(events["records"].as_array().unwrap().len(), 1);
    assert_eq!(events["records"][0]["seq"], original["seq"]);
}

#[test]
fn follow_is_exclusive_and_bound_to_filter_actor_and_policy() {
    let mut x = running("utc");
    x.call("input.submit", report("one"));
    let before = x.call("event.follow", json!({"filter":"input.submit"}));
    assert_eq!(before["records"].as_array().unwrap().len(), 1);
    let resume = json!({"after":before["next"],"filter":"input.submit"});
    let quiet = x.call("event.follow", resume.clone());
    assert_eq!(quiet["records"], json!([]));
    assert!(quiet["heartbeat"].is_string());
    x.call("input.submit", report("two"));
    let next = x.call("event.follow", resume.clone());
    assert_eq!(next["records"].as_array().unwrap().len(), 1);
    assert!(next["records"][0]["seq"].as_u64() > before["records"][0]["seq"].as_u64());
    denied(
        &x.raw(
            "event.follow",
            json!({"after":before["next"],"filter":"decision"}),
        ),
        "CURSOR_EXPIRED",
    );
    x.apply("access.change",json!({"subject":"observer","reason":"test","change":{"operations":["event.follow"],"project":"P"}}));
    denied(&x.raw("event.follow", resume), "CURSOR_EXPIRED");
    let current = x.call("event.follow", json!({"filter":"input.submit"}));
    x.grant = Some("observer".into());
    denied(
        &x.raw(
            "event.follow",
            json!({"after":current["next"],"filter":"input.submit"}),
        ),
        "CURSOR_EXPIRED",
    );
    let own = x.call("event.follow", json!({"filter":"input.submit"}));
    assert_eq!(own["records"], current["records"]);
    x.grant = None;
    x.stop();
}

#[test]
fn expired_client_cannot_resume_replay_or_recover_receipts() {
    let mut x = running("utc");
    const TTL: u64 = 2500;
    x.apply("access.change",json!({"subject":"short","reason":"test","change":{"ttl_ms":TTL,"operations":["event.follow","input.submit","receipt.get"],"project":"P"}}));
    x.grant = Some("short".into());
    let q = x.req("input.submit", report("temporary"));
    let r = x.cli(&q);
    assert_eq!(r["result"]["disposition"], "accepted", "{r}");
    assert_eq!(lookup(&mut x, &q)["receipt"], r);
    let cursor = x.call("event.follow", json!({"filter":"input.submit"}))["next"].clone();
    thread::sleep(Duration::from_millis(TTL + 30));
    denied(&x.cli(&q), "FORBIDDEN");
    denied(
        &x.raw(
            "receipt.get",
            json!({"operation":"input.submit","original_key":q["key"]}),
        ),
        "FORBIDDEN",
    );
    denied(
        &x.raw(
            "event.follow",
            json!({"filter":"input.submit","after":cursor}),
        ),
        "FORBIDDEN",
    );
    denied(&x.raw("input.submit", report("later")), "FORBIDDEN");
    x.grant = None;
    assert_eq!(lookup(&mut x, &q)["state"], "unknown");
    assert_eq!(x.call("health.get", json!({}))["state"], "Running");
    let events = x.call("event.follow", json!({"filter":"input.submit"}));
    assert_eq!(events["records"].as_array().unwrap().len(), 1);
    assert_eq!(events["records"][0]["actor"], "short");
    x.stop();
}

#[test]
fn dropped_consumer_can_repeat_a_page_and_resume_at_the_cut() {
    let mut x = Session::new();
    x.setup();
    let inbox = x.root.join("projects/P/inbox");
    let payload = report("unused")["record"].to_string();
    for n in 0..109 {
        std::fs::write(inbox.join(format!("packet-{n:03}.json")), &payload).unwrap();
    }
    let first = x.call("event.follow", json!({"filter":"input.submit"}));
    assert_eq!(first["records"], json!([]));
    x.apply(
        "run.start",
        json!({"revision":"R1","worker_grant":"w-P",
        "mode":"once","launch":"foreground","clock":"utc"}),
    );
    let get_page = |after: &Value| json!({"filter":"input.submit","after":after});
    let first_page = x.call("event.follow", get_page(&first["next"]));
    let repeat = x.call("event.follow", get_page(&first["next"]));
    assert_eq!(first_page["records"], repeat["records"]);
    let tail = x.call("event.follow", get_page(&first_page["next"]));
    let end = x.call("event.follow", get_page(&tail["next"]));
    assert_eq!(end["records"], json!([]));
    let a = first_page["records"].as_array().unwrap();
    let b = tail["records"].as_array().unwrap();
    assert_eq!((a.len(), b.len()), (100, 9));
    let mut prev = 0;
    for (n, r) in a.iter().chain(b).enumerate() {
        let seq = r["seq"].as_u64().unwrap();
        assert!(seq > prev);
        assert_eq!(r["writes"]["delivery"], format!("packet-{n:03}"));
        assert_eq!(
            r["writes"]["disposition"],
            if n == 0 { "accepted" } else { "duplicate" }
        );
        prev = seq;
    }
}

#[test]
fn policy_rotation_invalidates_an_unclaimed_plan_without_a_receipt() {
    let mut x = Session::new();
    x.setup();
    let edit = json!({"base":"R1","lock":"practice-v1","draft":{"template":"two-events/1","source":{"poll_ms":750}}});
    let q = x.plan("project.apply", edit.clone());
    x.apply(
        "access.change",
        json!({"subject":"reader","reason":"test",
        "change":{"operations":["project.open"],"project":"P"}}),
    );
    denied(&x.cli(&q), "PLAN_EXPIRED");
    assert_eq!(lookup(&mut x, &q)["state"], "unknown");
    assert_eq!(x.call("project.open", json!({}))["revision"], "R1");
    assert_eq!(x.apply("project.apply", edit)["revision"], "R2");
}

#[cfg(target_os = "linux")]
#[test]
fn worker_waits_for_transient_inspector_then_validates_reservation() {
    let mut x = Session::new();
    x.setup();
    let lock = std::fs::File::open(x.root.join("writer.lock")).unwrap();
    lock.lock().unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .args(["--worker", "unissued"])
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(160));
    assert!(child.try_wait().unwrap().is_none());
    drop(lock);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(6));
    assert_eq!(String::from_utf8_lossy(&output.stderr).trim(), "NOT_FOUND");
    assert_eq!(x.call("project.open", json!({}))["state"], "Stopped");
}

#[test]
fn immediate_status_after_stop_does_not_enter_the_previous_mailbox() {
    let mut x = running("practice");
    for generation in 1..=5 {
        let run = format!("run-{generation}");
        let ack = x.call("run.stop", json!({"run":run,"reason":"another session"}));
        assert_eq!(ack["state"], "Stopped");
        assert!(!x.root.join("ready").exists());
        let health = x.call("health.get", json!({}));
        assert_eq!(health["state"], "Stopped");
        assert_eq!(health["generation"], generation);
        if generation < 5 {
            x.start("practice");
        }
    }
}
