//! Regression checks for dependency ordering and the project clock.
mod common;
mod team_support;
use botcore::team::{
    Builtin, BuiltinCatalogue, api, demo,
    engine::{self, Timing},
};
use common::Session;
use serde_json::{Value, json};
use team_support::*;

const T0: &str = "2026-10-01T09:00:00.000000Z";
const T1: &str = "2026-10-01T10:00:00.000000Z";
const T2: &str = "2026-10-01T11:00:00.000000Z";

fn no_wait() -> Value {
    let mut d = composition_draft();
    d["team"]["nodes"][5]
        .as_object_mut()
        .unwrap()
        .remove("wait");
    d
}

#[test]
fn all_finite_modes_await_wired_inputs_even_after_a_retry() {
    let cat = host();
    for mode in ["once", "replay", "what_if"] {
        let cutoff = (mode != "once").then_some(T2);
        let p = plan(&no_wait(), &cat, Some(mode), cutoff);
        for cost in [1, 500, 2000] {
            let slow = |n: &str, a: u32| match (n, a) {
                ("depth", 1) => 2500,
                ("depth", _) => cost,
                _ => 5,
            };
            let out = engine::execute(
                run("c", "r", &p, station_inputs(json!(315))),
                &cat,
                &Timing::Virtual(&slow),
            );
            let (a, b) = (receipt(&out, "depth"), receipt(&out, "combine"));
            assert_eq!(b["absent"], json!({}), "{mode} cost {cost}");
            assert_eq!(b["clock_start_ms"], a["clock_end_ms"]);
            assert_eq!(a["late"], json!([]));
            assert_eq!(out.run["status"], "complete");
            assert!(out.run["outputs"]["summary"]["value"]["depth"]["note"].is_string());
        }
    }
}

#[test]
fn a_failed_optional_producer_is_absent_by_reason_not_by_speed() {
    let cat = host();
    let p = plan(&no_wait(), &cat, None, None);
    let timeout = |n: &str, _: u32| if n == "depth" { 2500 } else { 1 };
    let out = engine::execute(
        run("c", "r", &p, station_inputs(json!(290))),
        &cat,
        &Timing::Virtual(&timeout),
    );
    assert_eq!(receipt(&out, "depth")["outcome"], "timeout");
    assert_eq!(
        receipt(&out, "combine")["absent"],
        json!({"depth":"failed"})
    );
    assert_eq!(out.run["status"], "complete");
}

#[test]
fn stream_expiry_is_inclusive_and_dependent_on_logical_cost() {
    let cat = host();
    for mode in ["watch", "observe", "shadow"] {
        let p = plan(&composition_draft(), &cat, Some(mode), None);
        for (cost, expected) in [(55, json!({})), (56, json!({"depth":"expired"}))] {
            let slower = |n: &str, _: u32| if n == "depth" { cost } else { 5 };
            let out = engine::execute(
                run("c", "r", &p, station_inputs(json!(290))),
                &cat,
                &Timing::Virtual(&slower),
            );
            assert_eq!(
                receipt(&out, "combine")["absent"],
                expected,
                "{mode} {cost}"
            );
        }
    }
}

#[test]
fn cancel_at_equal_completion_times_never_crosses_the_requested_boundary() {
    let cat = host();
    let p = plan(&no_wait(), &cat, None, None);
    let mut r = run("c", "r", &p, station_inputs(json!(290)));
    r.cancel_after = Some(1);
    let paused = virt(r, &cat);
    assert_eq!(paused.run["status"], "cancelled");
    assert_eq!(paused.receipts.len(), 1);
    let mut r = run("c", "s", &p, station_inputs(json!(290)));
    r.committed = paused
        .receipts
        .into_iter()
        .map(|x| (x["node"].as_str().unwrap().to_owned(), x))
        .collect();
    let continued = virt(r, &cat);
    assert_eq!(continued.run["status"], "complete");
    assert_eq!(continued.run["accounting"]["calls"], 5);
    assert_eq!(receipt(&continued, "combine")["absent"], json!({}));
    let whole = virt(run("c", "w", &p, station_inputs(json!(290))), &cat);
    assert_eq!(continued.run["outputs_digest"], whole.run["outputs_digest"]);
}

fn report(rev: &str, time: &str, value: i64) -> Value {
    json!({"schema":"bc.team-input/1","name":"report","revision":rev,"known_at":time,
          "value":{"id":"r","station":"KXYZ","temp_tenths":value,"observed":T0}})
}
fn cli(draft: Value) -> Session {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let c = x.apply(
        "project.create",
        json!({"root":"practice-root","draft":draft}),
    );
    x.project = c["project"].as_str().unwrap().to_owned();
    x
}

#[test]
fn cutoff_and_logical_time_are_distinct_and_equal_time_revisions_are_stable() {
    let mut expected = None;
    for reverse in [false, true] {
        let mut x = cli(three_draft());
        let mut inputs = [
            report("a", T0, 200),
            report("b", T0, 315),
            report("c", T2, 215),
        ];
        if reverse {
            inputs.reverse()
        }
        let run = x.call(
            "team.run",
            json!({"inputs":inputs,"mode":"replay","cutoff":T1}),
        );
        assert_eq!(said(&run), "YES");
        let r = x.call("team.inspect", json!({"run":run["run"]}))["run"].clone();
        assert_eq!(r["logical_at"], T0);
        assert_eq!(r["cutoff"], T1);
        assert_eq!(r["event_seq"], 2);
        assert_eq!(r["later"][0]["revision"], "c");
        assert_eq!(r["inputs"][0]["revision"], "b");
        if let Some(v) = expected {
            assert_eq!(r["contents"], v);
        }
        expected = Some(r["contents"].clone());
    }
}

#[test]
fn cached_nodes_respect_stop_and_the_finished_run_replays_after_restart() {
    let mut x = cli(three_draft());
    x.call("team.run", json!({"inputs":[report("a",T0,300)]}));
    let stopped = x.call("team.run", json!({"stop_after":1}));
    assert_eq!(stopped["status"], "cancelled");
    assert_eq!(stopped["receipts"], 1);
    let resumed = x.call("team.run", json!({"resume":stopped["run"]}));
    assert_eq!(resumed["status"], "complete");
    let r = x.call("team.inspect", json!({"run":resumed["run"]}));
    assert_eq!(
        r["run"]["chain"]["status"], "placed",
        "{}",
        r["run"]["chain"]
    );
    let replay = x.call("team.run", json!({"of":resumed["run"]}));
    assert_eq!(replay["reproduced"], true, "{replay}");
}

#[test]
fn suppressed_and_observe_runs_never_deliver_a_previously_pending_intent() {
    let root = scratch("pending");
    let mut s = project_state("three-bots", &three_draft());
    let dir = root.join("projects/three-bots/team");
    let r = api::handle(
        &root,
        "team.run",
        &json!({"inputs":[report("a",T0,300)]}),
        &mut s,
    )
    .unwrap();
    let id = r["effects"][0].as_str().unwrap();
    // Simulate an interrupted write between the durable intent and its local sink.
    std::fs::remove_dir_all(dir.join("preview")).unwrap();
    let e = &mut s["team"]["effects"][id];
    e["receipt"] = Value::Null;
    e["state"] = json!("intended");
    let before = e.clone();
    for args in [
        json!({"of":r["run"]}),
        json!({"mode":"shadow"}),
        json!({"mode":"observe"}),
    ] {
        api::handle(&root, "team.run", &args, &mut s).unwrap();
        assert_eq!(s["team"]["effects"][id], before);
        assert!(!dir.join("preview").exists());
    }
    api::handle(&root, "team.run", &json!({}), &mut s).unwrap();
    assert_eq!(s["team"]["effects"][id]["state"], "delivered");
    std::fs::remove_dir_all(root).unwrap();
}

fn desc() -> Value {
    let mut d = demo::d_relay();
    d["name"] = json!("stamped");
    d["clock"] = json!("logical");
    d["outputs"][0]["type"] = json!("bc.type/test-report-1");
    d["limits"]["state_bytes"] = json!(128);
    d["state"]["bytes"] = json!(128);
    d
}
fn counter(call: &Value) -> Value {
    let n = call["prior_state"]["visits"].as_u64().unwrap_or(0) + 1;
    let mut result = demo::result(
        "ok",
        json!({"y":{"visits":n,"answer":call["inputs"]["x"]}}),
        json!([]),
        json!([]),
        json!([]),
    );
    result["state"] = json!({"visits":n});
    result
}
fn stamp(call: &Value) -> Value {
    demo::result(
        "ok",
        json!({"y":{"cutoff":call["logical_at"],"label":{"answer":call["inputs"]["x"]}}}),
        json!([]),
        json!([]),
        json!([]),
    )
}
fn project(run: botcore::team::NodeFn) -> (Value, BuiltinCatalogue) {
    let mut cat = BuiltinCatalogue::default();
    cat.add(Builtin {
        package: "bc-test/stamped",
        version: "1.0.0",
        free: true,
        descriptor: desc,
        run,
    });
    let d = json!({"template":"team/1","project":"count","team":{"schema":"bc.team/1","mode":"once",
        "purpose":"Check retention of a synthetic observation","inputs":[{"name":"reading","type":"bc.type/number-1"}],
        "nodes":[node("read","bc-test/stamped",json!({"x":"input:reading"}))],
        "outputs":[{"name":"seen","from":"read.y"}],"effects":[],"forbidden":[]}});
    (project_state("count", &d), cat)
}
fn observed(revision: &str, time: &str, n: i64) -> Value {
    json!({"inputs":[{"schema":"bc.team-input/1","name":"reading","revision":revision,"known_at":time,"value":n}]})
}

#[test]
fn once_advances_state_only_on_commit_and_replay_uses_the_prior_snapshot() {
    let (mut s, cat) = project(counter);
    let root = scratch("count");
    let run =
        |s: &mut Value, a: Value| api::handle_with(&root, "team.run", &a, s, Some(&cat)).unwrap();
    let count = |r: &Value| r["outputs"]["seen"]["value"]["visits"].clone();
    let first = run(&mut s, observed("a", T0, 42));
    let saved = s["team"]["runs"]["tr-1"].clone();
    assert_eq!(count(&first), 1);
    let mut s: Value = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert_eq!(count(&run(&mut s, json!({"mode":"shadow"}))), 2);
    let second = run(&mut s, observed("b", T1, 44));
    assert_eq!(count(&second), 2);
    let older = run(&mut s, json!({"mode":"replay","cutoff":T0}));
    assert_eq!(count(&older), 1);
    for original in [&first, &second] {
        let check = run(&mut s, json!({"of":original["run"]}));
        assert_eq!(check["reproduced"], true, "{check}");
        assert_eq!(count(&check), count(original));
    }
    let next = run(&mut s, json!({}));
    assert_eq!(count(&next), 3);
    assert_eq!(s["team"]["runs"]["tr-1"], saved);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_cancelled_counter_cannot_overwrite_a_new_commit_at_the_same_time() {
    let (mut s, cat) = project(counter);
    let root = scratch("stale");
    let run = |s: &mut Value, a: Value| api::handle_with(&root, "team.run", &a, s, Some(&cat));
    run(&mut s, observed("a", T0, 42)).unwrap();
    let paused = run(&mut s, json!({"stop_after":0})).unwrap();
    assert_eq!(paused["status"], "cancelled");
    let newer = run(&mut s, json!({})).unwrap();
    assert_eq!(newer["outputs"]["seen"]["value"]["visits"], 2);
    let before = s.clone();
    let stale = run(&mut s, json!({"resume":paused["run"]})).unwrap_err();
    assert_eq!(botcore::team::split(&stale).0, "STALE_REV");
    assert_eq!(s, before);
    let next = run(&mut s, json!({})).unwrap();
    assert_eq!(next["outputs"]["seen"]["value"]["visits"], 3);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn compare_preserves_stamps_and_separates_them_from_real_changes() {
    let (mut s, cat) = project(stamp);
    let root = scratch("stamp");
    let call =
        |s: &mut Value, op: &str, a: Value| api::handle_with(&root, op, &a, s, Some(&cat)).unwrap();
    let a = call(&mut s, "team.run", observed("a", T0, 42));
    let b = call(&mut s, "team.run", observed("b", T1, 42));
    let c = call(&mut s, "team.run", observed("c", T2, 44));
    let compare = |s: &mut Value, r: &Value| {
        call(
            s,
            "team.compare",
            json!({"control":a["run"],"candidate":r["run"]}),
        )
    };
    let stamp = compare(&mut s, &b);
    assert_ne!(a["outputs_digest"], b["outputs_digest"]);
    assert!(stamp["first"].is_null(), "{stamp}");
    assert_eq!(stamp["nodes"][0]["causes"][0]["cause"], "logical-time-only");
    assert_eq!(stamp["changes"][0]["stamp_only"], true);
    assert_eq!(stamp["denominators"]["nodes_stamp_only"], 1);
    assert_eq!(stamp["denominators"]["outputs_non_stamp"], 0);
    let diff = compare(&mut s, &c);
    assert_eq!(diff["first"]["node"], "read");
    assert_eq!(diff["changes"][0]["stamp_only"], false);
    assert_eq!(diff["denominators"]["nodes_stamp_only"], 0);
    assert_eq!(diff["denominators"]["outputs_non_stamp"], 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn two_sink_nodes_with_the_same_key_are_distinct_logical_effects() {
    let mut d = three_draft();
    let mut other = d["team"]["nodes"][3].clone();
    other["id"] = json!("reviewed-preview");
    d["team"]["nodes"].as_array_mut().unwrap().push(other);
    let mut x = cli(d);
    let r = x.call("team.run", json!({"inputs":[report("a",T0,310)]}));
    let effects = x.call("team.inspect", json!({"run":r["run"],"part":"effects"}));
    let a = &effects["effects"][0];
    let b = &effects["effects"][1];
    assert_eq!(a["key"], b["key"]);
    assert_ne!(a["intent"], b["intent"]);
    assert_eq!(a["state"], "delivered");
    assert_eq!(b["state"], "delivered");
    assert_ne!(a["receipt"]["path"], b["receipt"]["path"]);
    x.call("team.run", json!({}));
    let ledger = x.call("team.inspect", json!({"part":"effects"}));
    assert_eq!(ledger["effects"].as_array().unwrap().len(), 2);
    assert!(
        ledger["effects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["attempts"].as_array().unwrap().len() == 1)
    );
}
