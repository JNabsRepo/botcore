//! End-to-end exercise through a new CLI process for every step.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};
fn score(x: &mut Session, trial: &str, expected: &str) -> Value {
    let study = x.call(
        "evaluation.run",
        json!({"phase":"register","study":{"trial":trial}}),
    )["study"]
        .clone();
    assert_eq!(
        x.raw("evaluation.run", json!({"phase":"score","study":study}))["error"]["code"],
        "SEAL_REQUIRED"
    );
    let seal =
        x.call("evaluation.run", json!({"phase":"predict","study":study}))["prediction_seal"]
            .clone();
    let q = x.req(
        "evaluation.run",
        json!({"phase":"score","study":study,"predictions":seal["digest"]}),
    );
    let original = x.cli(&q);
    assert_eq!(original["status"], "ok", "{original}");
    assert_eq!(original, x.cli(&q));
    let report = x.call("evaluation.run", json!({"phase":"inspect","study":study}));
    assert_eq!(report["report"], original["result"]["report"]);
    assert_eq!(report["summary"]["verdict"], expected);
    println!(
        "{} {}",
        trial,
        json!({"report":report["report"],"verdict":report["summary"]["verdict"],"totals":report["summary"]["totals"],"p":report["summary"]["sign"]})
    );
    study
}
fn activated() -> (Session, Value, Value) {
    let mut x = Session::new();
    x.setup();
    let study = score(&mut x, "A", "eligible-for-simulated-review");
    let before = x.call("output.list", json!({}));
    for (stage, current, pairs) in [("pilot", "title", 100), ("full", "canonical", 50)] {
        let monitor=x.apply("shadow.start",json!({"study":study,"baseline":"title","candidate":"canonical","from":1,"window":{"days":7,"simulated":true},"limits":{"spend":0}}));
        let r = x.call(
            "shadow.stop",
            json!({"shadow":monitor["shadow"],"reason":"complete"}),
        );
        assert_eq!(r["pairs"], pairs);
        assert_eq!(r["incomplete"], 0);
        let args = json!({"slot":"practice-routing","current":current,"next":"canonical","stage":stage,"report":r["report"],"scope":"simulated","reason":"reversal-drill"});
        let denied = x.plan("candidate.promote", args.clone());
        assert_eq!(x.cli(&denied)["error"]["code"], "REVIEW_REQUIRED");
        let expiry = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
            + 60000;
        let approval=x.call("review.record",json!({"kind":"promotion","target":r["report"],"basis":[r["report"]],"disposition":"accept","scope":{"args":args,"rollback":true,"expiry":expiry}}));
        let mut approved = x.plan("candidate.promote", args);
        approved["approval"] = approval["revision"].clone();
        let applied = x.cli(&approved);
        assert_eq!(applied["status"], "ok", "{applied}");
        assert_eq!(applied["result"]["binding"], "canonical");
        assert_eq!(x.cli(&approved), applied);
    }
    (x, study, before)
}
#[test]
fn critical_miss_restores_only_disposable_slot() {
    let (mut x, study, before) = activated();
    let out = x.call(
        "evaluation.run",
        json!({"phase":"monitor","study":study,"predictions":"critical-miss"}),
    );
    assert_eq!(out["binding"]["owner"], "title");
    assert!(out["transition"].is_string());
    let open = x.call("review.list", json!({"status":"open","kind":"monitoring"}));
    assert_eq!(open["items"][0]["id"], out["review"]);
    assert_eq!(
        before["effects"],
        x.call("output.list", json!({}))["effects"]
    );
}

fn rows(x: &mut Session, study: &Value) -> Vec<Value> {
    let r = x.call("evaluation.run", json!({"phase":"inspect","study":study}));
    r["summary"]["chunks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|id| {
            x.call("record.get", json!({"record":id}))["value"]["body"]
                .as_array()
                .unwrap()
                .clone()
        })
        .collect()
}
fn groups(x: &mut Session, study: &Value) -> BTreeSet<String> {
    let rows = rows(x, study);
    assert_eq!(rows.len(), 50);
    let ids: BTreeSet<_> = rows
        .iter()
        .map(|r| r["group"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 50);
    ids
}
#[test]
fn same_fifty_groups_never_trigger_a_second_strike() {
    let (mut x, study, before) = activated();
    let args = json!({"phase":"monitor","study":study,"predictions":"higher-error"});
    let q = x.req("evaluation.run", args.clone());
    let first = x.cli(&q);
    assert_eq!(first["result"]["binding"]["bad"], 1);
    assert_eq!(first, x.cli(&q));
    let original = groups(&mut x, &study);
    let fresh = x.req("evaluation.run", args);
    assert_ne!(q["key"], fresh["key"]);
    let replay = x.cli(&fresh);
    let second = &replay["result"];
    let repeated = groups(&mut x, &study);
    println!(
        "different keys {} {} with {} groups in common, first {}, replay {}, transition {}",
        q["key"],
        fresh["key"],
        original.intersection(&repeated).count(),
        first["result"]["binding"]["stage"],
        second["binding"]["stage"],
        second["transition"]
    );
    assert_eq!(original, repeated);
    assert_eq!(second["binding"]["stage"], "full");
    assert_eq!(second["binding"]["bad"], 1);
    assert_eq!(first["result"]["report"], second["report"]);
    assert!(second["transition"].is_null());
    assert_eq!(
        x.call("review.list", json!({"kind":"monitoring"}))["items"],
        json!([])
    );
    let actual = x.call(
        "evaluation.run",
        json!({"phase":"monitor","study":study,"predictions":{"trial":"higher-error","block":2}}),
    );
    let fresh_groups = groups(&mut x, &study);
    assert!(fresh_groups.is_disjoint(&original));
    println!(
        "second independent block, {} new groups, binding {}, transition {}",
        fresh_groups.len(),
        actual["binding"]["stage"],
        actual["transition"]
    );
    assert_eq!(actual["binding"]["stage"], "reverted");
    assert_eq!(actual["binding"]["owner"], "title");
    assert!(actual["transition"].is_string());
    assert_eq!(
        x.call("review.list", json!({"kind":"monitoring"}))["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        before["effects"],
        x.call("output.list", json!({}))["effects"]
    );
}
#[test]
fn frozen_label_ref_resolves_only_after_reveal_and_only_for_reviewer() {
    let mut x = Session::new();
    x.setup();
    x.apply("access.change", json!({"subject":"reader","change":{"operations":["record.get"],"project":x.project},"reason":"read-only"}));
    let study = x.call(
        "evaluation.run",
        json!({"phase":"register","study":{"trial":"C"}}),
    )["study"]
        .clone();
    let prediction = x.raw("evaluation.run", json!({"phase":"predict","study":study}));
    let first = x.call("evaluation.run", json!({"phase":"inspect","study":study}));
    assert!(first.get("report").is_none());
    assert!(first.get("summary").is_none());
    x.call("evaluation.run", json!({"phase":"score","study":study}));
    let ledger = rows(&mut x, &study);
    let page = &ledger[0]["label_ref"];
    assert_eq!(
        x.raw(
            "record.get",
            json!({"record":page,"boundary":{"seq":prediction["seq"]}})
        )["error"]["code"],
        "NOT_FOUND"
    );
    let read = x.raw("record.get", json!({"record":page}));
    println!(
        "After score, label_ref {page}: {} {}",
        read["status"], read["error"]["code"]
    );
    assert_eq!(read["status"], "ok");
    let evidence = &read["result"]["value"]["body"];
    let row = evidence
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["opportunity"]["group"] == ledger[0]["group"])
        .unwrap();
    assert_eq!(row["label"]["status"], "final");
    assert!(row["label"]["value"].is_boolean());
    assert!(row.get("errors").is_none());
    x.grant = Some("reader".into());
    assert_eq!(
        x.raw("record.get", json!({"record":page}))["error"]["code"],
        "FORBIDDEN"
    );
}
#[test]
fn declined_and_insufficient_studies() {
    for (trial, expected) in [("B", "reject"), ("C", "hold")] {
        let mut x = Session::new();
        x.setup();
        let study = score(&mut x, trial, expected);
        let args = json!({"study":study,"baseline":"title","candidate":if trial=="B"{"strict"}else{"canonical"},"from":1,"window":{"days":7,"simulated":true},"limits":{"spend":0}});
        let blocked = x.plan("shadow.start", args);
        assert_eq!(x.cli(&blocked)["error"]["code"], "REVIEW_REQUIRED");
    }
}
