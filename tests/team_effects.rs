//! Durable team effects (team-node-v1 section 5.4): the intent is journalled
//! before delivery, a local sink is looked up before any write or retry, a
//! sink that holds other bytes leaves the intent `unknown` until
//! `output.reconcile`, and an `observe` run delivers only after review.
//! Fictional data, the stock `botcore` program and the API seam, no sleeps.
mod common;
mod team_support;
use botcore::team::{api, effects};
use common::*;
use serde_json::{Value, json};
use std::fs;
use team_support::*;

const KEY: &str = "at-2026-10-01t09-00-00.000000z";

fn report(rev: &str, known: &str, temp: i64) -> Value {
    json!({"schema":"bc.team-input/1","name":"report","revision":rev,"known_at":known,"corrects":null,
           "value":{"id":format!("rep-{rev}"),"station":"KXYZ","temp_tenths":temp,"observed":known}})
}

fn team_session() -> Session {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    x.apply(
        "project.create",
        json!({"root":"practice-root","draft":three_draft()}),
    );
    x.project = "three-bots".into();
    x
}

fn dir(x: &Session) -> std::path::PathBuf {
    x.root.join("projects/three-bots")
}

fn ledger(x: &mut Session) -> Vec<Value> {
    x.call("team.inspect", json!({"part":"effects"}))["effects"]
        .as_array()
        .unwrap()
        .clone()
}

fn entry(x: &mut Session, id: &Value) -> Value {
    ledger(x).into_iter().find(|e| e["intent"] == *id).unwrap()
}

#[test]
fn a_once_run_journals_then_delivers_its_preview_exactly_once() {
    let mut x = team_session();
    let r1 = x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)]}),
    );
    assert_eq!(r1["status"], "complete", "{r1}");
    let id = r1["effects"][0].clone();
    let e = entry(&mut x, &id);
    assert_eq!(e["state"], "delivered", "{e}");
    assert_eq!(e["run"], "tr-1");
    assert_eq!(e["receipt"]["path"], format!("team/preview/{KEY}.json"));
    assert_eq!(e["receipt"]["found"], false);
    assert_eq!(e["attempts"].as_array().unwrap().len(), 1);
    assert_eq!(e["attempts"][0]["outcome"], "delivered");

    // The journal holds the defining fields; the sink holds the delivery.
    let journal: Value = serde_json::from_slice(
        &fs::read(dir(&x).join(format!("team/intents/{}.json", id.as_str().unwrap()))).unwrap(),
    )
    .unwrap();
    assert_eq!(journal["schema"], "bc.effect-intent/1");
    assert_eq!(journal["fingerprint"], e["fingerprint"]);
    assert_eq!(journal["scope"], "three-bots/preview/project_preview");
    let sink = dir(&x).join(format!("team/preview/{KEY}.json"));
    let bytes = fs::read(&sink).unwrap();
    assert_eq!(botcore::hash(&bytes), e["receipt"]["digest"]);
    assert_eq!(bytes, effects::delivery_bytes(&e));
    let delivered: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(delivered["schema"], "bc.effect-delivery/1");
    assert_eq!(delivered["payload"]["text"], "Verdict YES at 31.5 C.");
    let health = x.call("health.get", json!({}));
    assert_eq!(health["pending_effects"], 0, "{health}");

    // The same answer again is the same intent: no second delivery.
    let before = fs::metadata(&sink).unwrap().modified().unwrap();
    let r2 = x.call("team.run", json!({}));
    assert_eq!(r2["effects"], json!([id]));
    assert_eq!(ledger(&mut x).len(), 1);
    let again = x.call("team.inspect", json!({"run":r2["run"],"part":"effects"}));
    let e2 = &again["effects"][0];
    assert_eq!(
        (
            e2["duplicate"].clone(),
            e2["state"].clone(),
            e2["ledger_run"].clone()
        ),
        (json!(true), json!("delivered"), json!("tr-1"))
    );
    assert_eq!(
        e2["attempts"].as_array().unwrap().len(),
        1,
        "nothing was sent again"
    );
    assert_eq!(fs::metadata(&sink).unwrap().modified().unwrap(), before);
    assert_eq!(fs::read_dir(sink.parent().unwrap()).unwrap().count(), 1);

    // A replay never touches the ledger or the sink.
    let rep = x.call("team.run", json!({"of":"tr-1"}));
    assert_eq!(rep["reproduced"], true);
    assert_eq!(ledger(&mut x).len(), 1);
    assert_eq!(fs::read_dir(sink.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn a_sink_holding_other_bytes_leaves_the_intent_unknown_until_reconciled() {
    let mut x = team_session();
    // Someone else's file already sits under the key the sink will use.
    let preview = dir(&x).join("team/preview");
    fs::create_dir_all(&preview).unwrap();
    let sink = preview.join(format!("{KEY}.json"));
    fs::write(&sink, b"{}").unwrap();
    let r1 = x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)]}),
    );
    assert_eq!(
        r1["status"], "complete",
        "the answer stands; only its delivery is uncertain"
    );
    let id = r1["effects"][0].clone();
    let e = entry(&mut x, &id);
    assert_eq!(e["state"], "unknown", "{e}");
    assert_eq!(
        (
            e["attempts"][0]["step"].clone(),
            e["attempts"][0]["outcome"].clone()
        ),
        (json!("sink"), json!("conflict"))
    );

    // The project says delivery is unresolved and where to look.
    let health = x.call("health.get", json!({}));
    assert_eq!(health["pending_effects"], 1, "{health}");
    assert_eq!(health["work"]["delivery"], "unresolved");
    assert_eq!(health["work"]["unknown_refs"], json!([id]));
    assert_eq!(
        (
            health["work"]["next"].clone(),
            health["work"]["next_args"].clone()
        ),
        (json!("team.inspect"), json!({"part":"effects"}))
    );

    // Neither confirm nor retry can stand on bytes that are not this delivery.
    let reconcile = |choice: &str| json!({"effect":id,"basis":"tr-1","choice":choice});
    for choice in ["confirm", "retry"] {
        let q = x.plan("output.reconcile", reconcile(choice));
        assert_eq!(x.cli(&q)["error"]["code"], "INTEGRITY", "{choice}");
        assert_eq!(fs::read(&sink).unwrap(), b"{}");
    }
    // Once the file is cleared, retry delivers after the same lookup.
    fs::remove_file(&sink).unwrap();
    let q = x.plan("output.reconcile", reconcile("retry"));
    let out = x.cli(&q);
    assert_eq!(out["result"]["status"], "delivered", "{out}");
    assert_eq!(fs::read(&sink).unwrap(), effects::delivery_bytes(&e));
    assert_eq!(x.call("health.get", json!({}))["pending_effects"], 0);
    let q = x.plan("output.reconcile", reconcile("retry"));
    assert_eq!(x.cli(&q)["error"]["code"], "NOT_PENDING");

    // A second key: the owner can confirm bytes that match, or abandon.
    let later = "2026-10-01T10:00:00.000000Z";
    let key2 = "at-2026-10-01t10-00-00.000000z";
    fs::write(preview.join(format!("{key2}.json")), b"[]").unwrap();
    let r2 = x.call("team.run", json!({"inputs":[report("in-2",later,280)]}));
    let id2 = r2["effects"][0].clone();
    assert_eq!(entry(&mut x, &id2)["state"], "unknown");
    let q = x.plan(
        "output.reconcile",
        json!({"effect":id2,"basis":r2["run"],"choice":"abandon"}),
    );
    assert_eq!(x.cli(&q)["result"]["status"], "abandoned");
    assert_eq!(
        fs::read(preview.join(format!("{key2}.json"))).unwrap(),
        b"[]"
    );
    let e2 = entry(&mut x, &id2);
    assert_eq!(e2["proof"], r2["run"]);
    assert_eq!(x.call("health.get", json!({}))["pending_effects"], 0);
}

#[test]
fn an_observe_run_delivers_only_after_review() {
    let mut x = team_session();
    let r1 = x.call(
        "team.run",
        json!({"mode":"observe","inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)]}),
    );
    let id = r1["effects"][0].clone();
    assert_eq!(entry(&mut x, &id)["state"], "awaiting_review");
    let sink = dir(&x).join(format!("team/preview/{KEY}.json"));
    assert!(!sink.exists(), "nothing is delivered before review");
    let health = x.call("health.get", json!({}));
    assert_eq!(
        (
            health["pending_effects"].clone(),
            health["work"]["delivery"].clone()
        ),
        (json!(1), json!("held")),
        "{health}"
    );
    assert_eq!(health["work"]["held_refs"], json!([id]));

    // The review is bound to the run that made the intent.
    let wrong = x.raw("review.record", json!({"target":id,"kind":"team-effect","disposition":"deliver","basis":["tr-1"],"scope":"tr-9"}));
    assert_eq!(wrong["error"]["code"], "INVALID_FIELD", "{wrong}");
    assert_eq!(wrong["error"]["path"], "/args/scope");
    let ok = x.call("review.record", json!({"target":id,"kind":"team-effect","disposition":"deliver","basis":["tr-1"],"scope":"tr-1"}));
    assert_eq!(ok["revision"], id);
    assert_eq!(ok["tasks"], json!([]));
    let e = entry(&mut x, &id);
    assert_eq!(e["state"], "delivered");
    assert_eq!(e["review"]["disposition"], "deliver");
    assert_eq!(fs::read(&sink).unwrap(), effects::delivery_bytes(&e));

    // A declined intent is abandoned and never written.
    let r2 = x.call(
        "team.run",
        json!({"mode":"observe","inputs":[report("in-2","2026-10-01T10:00:00.000000Z",280)]}),
    );
    let id2 = r2["effects"][0].clone();
    x.call("review.record", json!({"target":id2,"kind":"team-effect","disposition":"decline","basis":[r2["run"]],"scope":r2["run"]}));
    assert_eq!(entry(&mut x, &id2)["state"], "abandoned");
    assert!(
        !dir(&x)
            .join("team/preview/at-2026-10-01t10-00-00.000000z.json")
            .exists()
    );
    let again = x.raw("review.record", json!({"target":id2,"kind":"team-effect","disposition":"deliver","basis":[r2["run"]],"scope":r2["run"]}));
    assert_eq!(again["error"]["code"], "NOT_PENDING");
    assert_eq!(x.call("health.get", json!({}))["pending_effects"], 0);
}

#[test]
fn a_delivery_that_outlived_a_lost_state_commit_is_found_not_repeated() {
    let root = scratch("lost-commit");
    let mut s = project_state("three-bots", &three_draft());
    let before = s.clone();
    let input = json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)]});
    let r1 = api::handle(&root, "team.run", &input, &mut s).unwrap();
    let id = r1["effects"][0].as_str().unwrap().to_owned();
    assert_eq!(s["team"]["effects"][&id]["receipt"]["found"], false);
    let sink = root.join(format!("projects/three-bots/team/preview/{KEY}.json"));
    let bytes = fs::read(&sink).unwrap();

    // The process died after delivering, before Core saved the state: the
    // same run again finds the delivery and writes nothing.
    let mut s = before.clone();
    let r1b = api::handle(&root, "team.run", &input, &mut s).unwrap();
    assert_eq!(r1b["effects"][0], json!(id));
    let e = &s["team"]["effects"][&id];
    assert_eq!(
        (e["state"].clone(), e["receipt"]["found"].clone()),
        (json!("delivered"), json!(true))
    );
    assert_eq!(e["attempts"][0]["outcome"], "found-delivered");
    assert_eq!(fs::read(&sink).unwrap(), bytes);

    // A different payload under the same key, after the same loss, cannot
    // pass the journal: the intent is unknown and the sink is untouched.
    let mut s = before.clone();
    let other = json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",275)]});
    let r = api::handle(&root, "team.run", &other, &mut s).unwrap();
    let id3 = r["effects"][0].as_str().unwrap();
    assert_eq!(id3, id, "same scope and key, so the same intent id");
    let e = &s["team"]["effects"][id3];
    assert_eq!(e["state"], "unknown");
    assert_eq!(
        (
            e["attempts"][0]["step"].clone(),
            e["attempts"][0]["outcome"].clone()
        ),
        (json!("journal"), json!("conflict"))
    );
    assert_eq!(fs::read(&sink).unwrap(), bytes);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_team_intent_is_not_a_legacy_output_permission() {
    let mut x = team_session();
    let result = x.call(
        "team.run",
        json!({"mode":"observe","inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)]}),
    );
    let intent = &result["effects"][0];
    assert!(intent.is_string());
    for (actor, read) in [("team", "team.inspect"), ("legacy", "output.list")] {
        x.apply("access.change",json!({"subject":actor,"reason":"inspect","change":{"operations":["health.get",read],"project":"three-bots"}}));
        x.grant = Some(actor.to_string());
        let status = x.call("health.get", json!({}));
        let work = &status["work"];
        assert!(
            !status["guidance"].as_str().unwrap().contains("output.list"),
            "{status}"
        );
        if read == "team.inspect" {
            assert_eq!(work["next"], read);
            assert!(work.to_string().contains(intent.as_str().unwrap()));
            assert_eq!(
                x.call(read, work["next_args"].clone())["effects"][0]["intent"],
                *intent
            );
        } else {
            assert_eq!(work["next"], "ask-owner");
            assert!(!status.to_string().contains(intent.as_str().unwrap()));
            assert_eq!(
                x.raw("team.inspect", json!({"part":"effects"}))["error"]["code"],
                "FORBIDDEN"
            );
        }
        x.grant = None;
    }
}

#[test]
fn inspection_continues_a_fixed_prefix_after_append() {
    let mut x = team_session();
    for n in 0..4 {
        x.call("team.run",json!({"mode":"observe","inputs":[report(&format!("in-{n}"),&format!("2026-10-01T09:0{n}:00.000000Z"),315+n)]}));
    }
    let mut calls = vec![];
    for (args, field) in [
        (json!({}), "runs"),
        (json!({"part":"effects"}), "effects"),
        (json!({"part":"pending"}), "effects"),
        (json!({"run":"tr-1","part":"receipts"}), "receipts"),
    ] {
        let expected = x.call("team.inspect", args.clone())[field].clone();
        let mut q = x.req("team.inspect", args);
        q["page"] = json!({"limit":2});
        let first = x.cli(&q);
        assert_eq!(first["status"], "ok", "{first}");
        assert!(first["cursor"].is_string());
        q["page"]["cursor"] = first["cursor"].clone();
        calls.push((q, first, field, expected));
    }
    x.call(
        "team.run",
        json!({"inputs":[report("in-4","2026-10-01T09:04:00.000000Z",321)]}),
    );
    for (mut q, first, field, expected) in calls {
        let second = x.cli(&q);
        assert_eq!(second["status"], "ok", "{second}");
        assert_eq!(first["high_water"], second["high_water"]);
        let mut items = first["result"][field].as_array().unwrap().clone();
        items.extend(second["result"][field].as_array().unwrap().clone());
        assert_eq!(json!(items), expected);
        assert_eq!(second["cursor"], Value::Null);
        q["args"] = if field == "runs" {
            json!({"part":"effects"})
        } else {
            json!({})
        };
        assert_eq!(x.cli(&q)["error"]["code"], "CURSOR_EXPIRED");
    }
}
