//! End-to-end regression cases for the offline checkpoint.
//! Every call starts a fresh client against an isolated, disposable owner root.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::{fs, thread, time::Duration};

fn setup() -> Session {
    let mut owner = Session::new();
    owner.setup();
    owner
}

fn denied(reply: Value, code: &str) {
    assert_eq!(reply["error"]["code"], code, "{reply}");
}

fn sample(source: &str, record: &str, count: u64) -> Value {
    json!({
        "schema": "bc.observation/1",
        "source": source, "source_record": record, "source_rev": "1",
        "event": "NorthPier-Day1", "measure": "acts", "unit": "acts",
        "value": count, "published": 1, "status": "final", "provenance": "fictional"
    })
}

#[test]
fn challenge_can_recover_only_its_own_opening_receipt() {
    let mut x = setup();
    let query = x.req(
        "tutor.open",
        json!({
            "context":"local", "case":"festival", "mode":"challenge",
            "edition":"1", "revision":"R1"
        }),
    );
    let original = x.cli(&query);
    assert_eq!(original["status"], "ok", "{original}");
    // A client that loses this response has no session ID for tutor.step.
    let mut retry = query.clone();
    retry["request_id"] = json!("fresh-client");
    assert_eq!(x.cli(&retry), original);
    let lookup = x.call(
        "receipt.get",
        json!({
            "operation":"tutor.open", "original_key":query["key"]
        }),
    );
    assert_eq!(lookup["receipt"], original);
    x.call("access.inspect", json!({}));
    denied(x.raw("project.open", json!({})), "FORBIDDEN");
    denied(
        x.raw(
            "receipt.get",
            json!({"operation":"tutor.open","original_key":"another"}),
        ),
        "FORBIDDEN",
    );
    x.call(
        "tutor.step",
        json!({
            "session":original["result"]["session"], "step":original["result"]["step"],
            "action":"end"
        }),
    );
    x.call("project.open", json!({}));
}

#[test]
fn changed_working_document_requires_fresh_plan() {
    let mut x = setup();
    let a = json!({"draft":"working","lock":"practice-v1","base":"R1"});
    let before = x.plan("project.apply", a.clone());
    fs::write(
        x.root.join("projects/P/working.json"),
        br#"{"template":"two-events/1","source":{"poll_ms":60000}}"#,
    )
    .unwrap();
    denied(x.cli(&before), "DRIFT");
    let pending = x.call("project.open", json!({}));
    assert_eq!(pending["effective"]["source"]["poll_ms"], 250);
    assert_eq!(pending["revision"], "R1");
    x.apply("project.apply", a);
    assert_eq!(
        x.call("project.open", json!({}))["effective"]["source"]["poll_ms"],
        60000
    );
}

#[test]
fn backfill_must_close_the_named_gap_before_marking_current() {
    let mut x = setup();
    x.start("practice");
    let page = |from: u32, to: u32| {
        json!({
            "schema":"bc.rules-page/1","from":from,
            "rows":(from+1..=to).map(|r|json!({"revision":r,"source":"Festival"})).collect::<Vec<_>>()
        })
    };
    x.call(
        "input.submit",
        json!({"source":"rules","delivery":"r1","record":page(0,1)}),
    );
    let out_of_order = x.raw(
        "input.submit",
        json!({"source":"rules","delivery":"r4","record":page(3,4)}),
    );
    assert_eq!(out_of_order["result"]["disposition"], "gap");
    let gap = &out_of_order["result"]["receipt"];
    let replay = |p: Value| json!({"source":"rules","gap":gap,"replay":p,"disposition":"backfill"});
    for incomplete in [page(3, 4), page(1, 2)] {
        let bad = x.plan("source.reconcile", replay(incomplete));
        denied(x.cli(&bad), "MISSING_INPUT");
        let source = x.call("source.inspect", json!({"source":"rules"}));
        assert_eq!(source["gaps"][0], *gap);
        assert_eq!(source["cursor"], 1);
        assert_eq!(source["freshness"], "stale");
    }
    x.apply("source.reconcile", replay(page(1, 3)));
    x.call(
        "input.submit",
        json!({"source":"rules","delivery":"r4-new","record":page(3,4)}),
    );
    let source = x.call("source.inspect", json!({"source":"rules"}));
    assert_eq!(source["cursor"], 4);
    assert_eq!(source["freshness"], "current");
    x.stop();
}

#[test]
fn once_drains_frozen_inventory_including_last_conflict() {
    let mut x = setup();
    let dir = x.root.join("projects/P/inbox");
    for i in 0..129 {
        let n = format!("r-{i:03}");
        let value = if i == 128 { 11 } else { 10 };
        // Inventory is sealed before launch. At least two scan passes are necessary.
        fs::write(
            dir.join(format!("{n}.json")),
            sample("Festival", &n, value).to_string(),
        )
        .unwrap();
    }
    x.apply(
        "run.start",
        json!({"revision":"R1","worker_grant":"w-P",
        "mode":"once","launch":"foreground","clock":"utc"}),
    );
    let state = x.call("health.get", json!({}));
    assert_eq!(state["state"], "Stopped");
    assert_eq!(state["backlog"], 0);
    assert_eq!(state["pending_effects"], 0);
    let source = x.call("source.inspect", json!({"source":"inbox"}));
    assert_eq!(source["receipts"].as_object().unwrap().len(), 100);
    assert_eq!(x.inbox_receipts().as_object().unwrap().len(), 129);
    let items = x.call(
        "review.list",
        json!({"status":"open","kind":"conflicting-finals"}),
    );
    assert_eq!(items["items"].as_array().unwrap().len(), 1);
}

#[test]
fn stopped_practice_cannot_contribute_reports_to_utc() {
    let mut x = setup();
    x.start("practice");
    x.until6();
    x.stop();
    let change = x.plan(
        "run.start",
        json!({"revision":"R1","worker_grant":"w-P",
        "mode":"continuous","launch":"detached","clock":"utc"}),
    );
    let result = x.cli(&change);
    // Always stop an unexpectedly admitted second run before failing the test.
    if result["status"] == "ok" {
        x.raw(
            "run.stop",
            json!({"run":result["result"]["run"],"reason":"cleanup"}),
        );
        thread::sleep(Duration::from_millis(80));
    }
    denied(result, "CLOCK_FORBIDDEN");
    let state = x.call("health.get", json!({}));
    assert_eq!(state["state"], "Stopped");
    assert_eq!(state["generation"], 1);
}

#[test]
fn source_record_identity_is_scoped_to_issuer_and_revision() {
    let mut x = setup();
    x.start("utc");
    for (delivery, source, rev, value, expected) in [
        ("one", "Festival", "1", 10, "accepted"),
        ("two", "Other", "1", 11, "accepted"),
        ("three", "Festival", "2", 10, "accepted"),
        ("four", "Festival", "1", 10, "duplicate"),
        ("five", "Festival", "1", 11, "conflict"),
    ] {
        let mut report = sample(source, "shared", value);
        report["source_rev"] = json!(rev);
        let result = x.call(
            "input.submit",
            json!({"source":"inbox","delivery":delivery,"record":report}),
        );
        assert_eq!(result["disposition"], expected, "{result}");
    }
    x.stop();
}

#[test]
fn resumed_client_uses_paused_checkpoint_after_worker_loss() {
    let mut x = setup();
    x.start("practice");
    let pause = x.call("run.pause", json!({"run":"run-1","reason":"break"}));
    x.deliver("A");
    x.kill();
    x.call("run.recover", json!({"run":"run-1","mode":"repair"}));
    let state = x.call("health.get", json!({}));
    assert_eq!(state["state"], "Paused");
    assert_eq!(state["checkpoint"], pause["checkpoint"]);
    assert_eq!(
        x.call("source.inspect", json!({"source":"inbox"}))["receipts"],
        json!({})
    );
    x.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":state["checkpoint"]}),
    );
    x.advance(1);
    x.stop();
}

#[test]
fn known_view_must_not_leak_future_decisions_effects_or_replay_inputs() {
    let mut x = setup();
    x.start("practice");
    x.until6();
    let d6 = x.call("decision.explain", json!({"decision":"d-6"}));
    let seq = d6["minimal"]["seq"].clone();
    let boundary = json!({"minute":6,"seq":seq,"view":"known"});
    let query = json!({"source":"festival","boundary":boundary,"lock":"practice-v1"});
    let baseline = x.call("replay.run", query.clone());
    x.deliver("D");
    x.advance(8);
    let later = x.call("output.list", json!({"boundary":boundary}));
    assert!(
        later["effects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["decision"] != "d-8" && row["decision"] != "field-8")
    );
    let all = x.call("output.list", json!({}));
    let future = all["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["decision"] == "d-8")
        .unwrap();
    denied(
        x.raw(
            "record.get",
            json!({"record":future["key"],"boundary":boundary}),
        ),
        "NOT_FOUND",
    );
    denied(
        x.raw("record.get", json!({"record":"D","boundary":{"seq":seq}})),
        "NOT_FOUND",
    );
    denied(
        x.raw(
            "decision.explain",
            json!({"decision":"d-8","view":{"seq":seq}}),
        ),
        "NOT_FOUND",
    );
    for minute in [8, 9] {
        if minute == 9 {
            x.deliver("E");
            x.deliver("H");
            x.advance(9);
        }
        let replay = x.call("replay.run", query.clone());
        assert_eq!(replay["decisions"], baseline["decisions"]);
        assert_eq!(replay["run"], baseline["run"]);
        let record = x.call("record.get", json!({"record":replay["run"]}));
        let rows = record["value"]["inputs"][0]["reports"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r["received"].as_u64().unwrap() <= 6));
    }
    let lesson = x.call(
        "tutor.open",
        json!({"context":"local","case":"festival",
        "mode":"teach","edition":"1","revision":"R1"}),
    );
    assert_eq!(lesson["problem"]["reports"].as_array().unwrap().len(), 3);
    x.stop();
}

#[test]
fn review_is_versioned_and_case_edit_can_reopen_both_revisions() {
    let mut x = setup();
    x.start("practice");
    x.until6();
    x.deliver("D");
    x.advance(8);
    let reviews = x.call("review.list", json!({"status":"open"}));
    let review = &reviews["items"][0];
    assert_eq!(review["rev"], 1);
    x.call(
        "review.record",
        json!({"target":review["id"],"kind":review["kind"],
        "disposition":"defer","basis":["C","D"],"scope":{"rev":review["rev"]}}),
    );
    x.stop();
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}));
    x.apply(
        "project.fork",
        json!({"snapshot":snap["snapshot"],"dest":"branch"}),
    );
    x.project = "branch".into();
    let p = x.call("project.open", json!({}));
    let festival = &p["cases"]["festival"];
    assert_eq!(festival["input"]["reports"][3]["id"], "D");
    x.apply(
        "case.edit",
        json!({"case":"festival","change":[{"kind":"replace",
        "path":"/reports/3/received","base_hash":festival["base_hash"],"value":6}]}),
    );
    let previous = x.call("project.open", json!({"revision":"R1"}));
    let current = x.call("project.open", json!({"revision":"R2"}));
    assert_eq!(
        previous["cases"]["festival"]["input"]["reports"][3]["received"],
        8
    );
    assert_eq!(
        current["cases"]["festival"]["input"]["reports"][3]["received"],
        6
    );
    let diff = x.call("project.diff", json!({"base":"R1","candidate":"R2"}));
    assert!(!diff["changes"].as_array().unwrap().is_empty(), "{diff}");
    let result = x.call(
        "replay.run",
        json!({"source":"selected","lock":p["lock"],"boundary":{"minute":6}}),
    );
    assert_eq!(result["decisions"][0]["verdict"], "REVIEW");
}
