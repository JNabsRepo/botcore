//! Restart the CLI for each learning action, including planned local exports.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn independent_outcome_reviewed_correction_and_owner_hold_preserve_the_original() {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x.until6();
    x.deliver("D");
    x.advance(8);
    x.stop();
    let original = x.call("decision.explain", json!({"decision":"d-8"}));
    assert_eq!(original["minimal"]["verdict"], "REVIEW");
    let at = "2026-01-01T00:08:00.000000Z";
    let mut label = json!({"task":"source-watch","decision":"d-8","endpoint":"requires-review","group":"northpier","observed":at,"received":at,"sources":["C","D"],"status":"final","value":true,"unit":"boolean"});
    let record = x.req("outcome.record", json!({"label":label}));
    let first = x.cli(&record);
    assert_eq!(first["status"], "ok", "{first}");
    assert_eq!(x.cli(&record), first);
    let outcome = &first["result"]["outcome"];
    let original_label = x.call("record.get", json!({"record":outcome}));
    assert_eq!(original_label["value"]["body"]["label"], label);
    label["status"] = json!("disputed");
    label["reason"] = json!("second-review-requested");
    label["supersedes"] = outcome.clone();
    label.as_object_mut().unwrap().remove("value");
    let disputed = x.call("outcome.record", json!({"label":label}));
    assert_ne!(disputed["outcome"], *outcome);
    assert_eq!(
        x.call("record.get", json!({"record":outcome})),
        original_label
    );
    let correction=x.call("correction.record",json!({"change":{"target":"D","replacement":"C","effective":at,"reason":"CONFLICTING_REPORTS","scope":"practice","evidence":["C","D"]}}));
    assert!(correction["correction"].is_string());
    let accepted=x.call("review.record",json!({"kind":"correction","target":correction["review"],"basis":["C","D"],"scope":{"rev":1},"disposition":"accept"}));
    let cases = x.call(
        "review.list",
        json!({"kind":"regression-case","status":"open"}),
    );
    assert_eq!(accepted["tasks"][0], cases["items"][0]["id"]);
    assert_eq!(cases["items"][0]["target"], correction["correction"]);
    let intervention=x.call("override.record",json!({"override":{"decision":"d-8","proposed":"request-review","action":"hold","human":"owner","reason":"RIGHTS_UNCLEAR","scope":"practice","evidence":["C","D"]}}));
    let held = x.call("review.list", json!({"kind":"override","status":"open"}));
    assert_eq!(held["items"][0]["id"], intervention["review"]);
    assert_eq!(held["items"][0]["target"], intervention["intervention"]);
    assert_eq!(held["items"][0]["risk"], "critical");
    assert_eq!(
        x.call("decision.explain", json!({"decision":"d-8"})),
        original
    );
}

fn owner_transition(x: &mut Session, op: &str, args: Value) -> Value {
    let expiry = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 60_000;
    let approval=x.call("review.record",json!({"kind":"promotion","target":args["report"],"basis":[args["report"]],"scope":{"args":args,"expiry":expiry,"rollback":true},"disposition":"accept"}));
    let mut q = x.plan(op, args);
    q["approval"] = approval["revision"].clone();
    let response = x.cli(&q);
    assert_eq!(response["status"], "ok", "{response}");
    assert_eq!(response, x.cli(&q));
    response["result"].clone()
}
#[test]
fn owner_can_return_the_pilot_slot_without_changing_outputs() {
    let mut x = Session::new();
    x.setup();
    let study = x.call(
        "evaluation.run",
        json!({"phase":"register","study":{"trial":"A"}}),
    )["study"]
        .clone();
    x.call("evaluation.run", json!({"phase":"predict","study":study}));
    x.call("evaluation.run", json!({"phase":"score","study":study}));
    let monitor=x.apply("shadow.start",json!({"study":study,"baseline":"title","candidate":"canonical","from":1,"window":{"days":7,"simulated":true},"limits":{"spend":0}}));
    let result = x.call(
        "shadow.stop",
        json!({"shadow":monitor["shadow"],"reason":"complete"}),
    );
    let outputs = x.call("output.list", json!({}));
    let pilot = owner_transition(
        &mut x,
        "candidate.promote",
        json!({"slot":"practice-routing","current":"title","next":"canonical","stage":"pilot","scope":"simulated","report":result["report"],"reason":"practice-only"}),
    );
    let args = json!({"slot":"practice-routing","current":"canonical","prior":"title","scope":"simulated","report":result["report"],"reason":"owner-return"});
    let missing = x.plan("candidate.revert", args.clone());
    assert_eq!(x.cli(&missing)["error"]["code"], "REVIEW_REQUIRED");
    let reverted = owner_transition(&mut x, "candidate.revert", args);
    assert_eq!(reverted["binding"], "title");
    assert!(reverted["effective"].as_u64().unwrap() > pilot["effective"].as_u64().unwrap());
    let change = x.call("record.get", json!({"record":reverted["transition"]}));
    let binding = &change["value"]["body"];
    assert_eq!(binding["prior"]["binding"], pilot["binding"]);
    assert_eq!(binding["next"]["owner"], "title");
    assert_eq!(outputs, x.call("output.list", json!({})));
}

#[test]
fn diagnostic_summary_uses_only_consented_attempts_and_removes_the_exact_copy() {
    let mut x = Session::new();
    x.setup();
    let preview = json!({"window":"current","purpose":"diagnostics"});
    assert_eq!(
        x.raw("telemetry.preview", preview.clone())["error"]["code"],
        "CONSENT_REQUIRED"
    );
    x.apply(
        "access.change",
        json!({"subject":"owner","reason":"local-test","change":{"telemetry":true}}),
    );
    x.start("practice");
    for i in 1..=10 {
        let id = format!("sample-{i}");
        let report = json!({"schema":"bc.observation/1","source":"Festival","source_record":id,"source_rev":"1","event":"NorthPier-Day1","measure":"acts","unit":"acts","value":10,"station":"Pier","status":"final","published":1,"received":2,"provenance":"fictional"});
        let r = x.call(
            "input.submit",
            json!({"source":"inbox","delivery":id,"record":report}),
        );
        assert_eq!(r["disposition"], "accepted");
        if i == 9 {
            assert_eq!(
                x.call("telemetry.preview", preview.clone())["fields"],
                json!([])
            );
        }
    }
    x.stop();
    let view = x.call("telemetry.preview", preview.clone());
    let rows = &view["fields"];
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["category"], "capacity");
    assert_eq!(rows[0]["attempted"], 10);
    assert_eq!(rows[0]["completed"], 10);
    assert_eq!(view["network"], false);
    let q = x.plan(
        "telemetry.export",
        json!({"digest":view["digest"],"dest":"review-copy"}),
    );
    let export = x.cli(&q);
    assert_eq!(export["status"], "ok", "{export}");
    assert_eq!(export, x.cli(&q));
    let path = x.root.join("diagnostics/review-copy");
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(botcore::hash(&bytes), view["digest"]);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), *rows);
    let deleted = x.apply(
        "telemetry.delete",
        json!({"window":"current","copies":["review-copy"]}),
    );
    assert!(deleted["deleted"].as_u64().unwrap() >= 2);
    assert_eq!(deleted["remaining"], json!([]));
    assert!(!path.exists());
    assert_eq!(
        x.call("telemetry.preview", preview.clone())["fields"],
        json!([])
    );
    assert_eq!(
        x.call("record.get", json!({"record":"sample-1"}))["schema"],
        "bc.observation/1"
    );
    x.apply(
        "access.change",
        json!({"subject":"owner","reason":"test-end","change":{"telemetry":false}}),
    );
    assert_eq!(
        x.raw("telemetry.preview", preview)["error"]["code"],
        "CONSENT_REQUIRED"
    );
}
