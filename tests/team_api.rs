//! Team operations end to end in the stock host (team-node-v1 section 6):
//! through the `botcore` program, with every reply checked against the
//! published wire schema, and through the composed-catalogue seam that the
//! package-binding catalogue uses. Fictional data, virtual or measured
//! logical clocks, no sleeps.
mod common;
mod team_support;
use botcore::team::{api, demo};
use common::*;
use serde_json::{Value, json};
use team_support::*;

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
    let c = x.apply(
        "project.create",
        json!({"root":"practice-root","draft":three_draft()}),
    );
    assert_eq!(
        c["project"], "three-bots",
        "the project id is the label in lower case"
    );
    assert_eq!(c["lock"], "team-v1");
    x.project = "three-bots".into();
    x
}

#[test]
fn three_bots_plan_run_inspect_compare_and_replay_in_the_stock_host() {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    // Structure only, then a full compile before any project exists.
    let v = x.call("project.validate", json!({"draft":three_draft()}));
    assert_eq!(v["valid"], true);
    assert_eq!(v["resolved"]["template"], "team/1");
    let p = x.call("team.plan", json!({"draft":three_draft()}));
    assert_eq!(
        p["plan"]["order"],
        json!(["reader", "judge", "writer", "preview"])
    );
    assert_eq!(
        p["plan"]["layers"],
        json!([["reader"], ["judge"], ["writer"], ["preview"]])
    );
    assert_eq!(p["issues"], json!([]));
    assert_eq!(p["revision"], Value::Null);
    let c = x.apply(
        "project.create",
        json!({"root":"practice-root","draft":three_draft()}),
    );
    x.project = c["project"].as_str().unwrap().into();
    let open = x.call("project.open", json!({}));
    assert_eq!(
        open["effective"]["team_digest"],
        v["resolved"]["team_digest"]
    );
    assert_eq!(
        x.call("team.plan", json!({}))["plan"]["plan_digest"],
        p["plan"]["plan_digest"]
    );

    // Run once on an inline input revision.
    let r1 = x.call("team.run", json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)],"plan":p["plan"]["plan_digest"]}));
    assert_eq!(r1["run"], "tr-1");
    assert_eq!(r1["status"], "complete", "{r1}");
    assert_eq!(r1["job_state"], "succeeded");
    assert_eq!(r1["receipts"], 4);
    assert_eq!(r1["hypothetical"], false);
    assert_eq!(said(&r1), "YES");
    assert_eq!(r1["outputs"]["preview"]["value"]["kind"], "project_preview");
    assert_eq!(
        r1["effects"].as_array().unwrap().len(),
        1,
        "the sink asked for one preview"
    );

    // Every receipt is inspectable, one node at a time too.
    let i = x.call("team.inspect", json!({"run":"tr-1","part":"receipts"}));
    let receipts = i["receipts"].as_array().unwrap();
    assert_eq!(
        receipts
            .iter()
            .map(|r| r["node"].clone())
            .collect::<Vec<_>>(),
        vec![
            json!("reader"),
            json!("judge"),
            json!("writer"),
            json!("preview")
        ]
    );
    assert!(
        receipts
            .iter()
            .all(|r| r["outcome"] == "called" && r["content_digest"].is_string())
    );
    let judge = x.call("team.inspect", json!({"run":"tr-1","node":"judge"}));
    assert_eq!(judge["receipts"][0]["values"]["verdict"]["verdict"], "YES");
    let eff = x.call("team.inspect", json!({"run":"tr-1","part":"effects"}));
    assert_eq!(
        eff["effects"][0]["state"], "delivered",
        "a once run delivers its preview (tests/team_effects.rs)"
    );
    assert_eq!(
        eff["effects"][0]["scope"],
        "three-bots/preview/project_preview"
    );
    let run = x.call("team.inspect", json!({"run":"tr-1"}))["run"].clone();
    assert_eq!(
        run["inputs"],
        json!([{"name":"report","revision":"in-1","digest":run["inputs"][0]["digest"]}]),
        "ruling R17 shape"
    );
    assert_eq!(run["revision"], "R1");

    // A second revision arrives; a new run reads it. Compare names the cause.
    let r2 = x.call(
        "team.run",
        json!({"inputs":[report("in-2","2026-10-01T10:00:00.000000Z",200)]}),
    );
    assert_eq!(said(&r2), "NO");
    let cmp = x.call("team.compare", json!({"control":"tr-1","candidate":"tr-2"}));
    assert_eq!(cmp["first"]["node"], "reader");
    assert_eq!(
        cmp["run_causes"],
        json!([{"cause":"input-revision","input":"report","before":"in-1","after":"in-2"}])
    );
    assert_eq!(cmp["denominators"]["nodes_compared"], 4);
    assert_eq!(
        cmp["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["output"] == "summary")
            .count(),
        1
    );

    // The same revision again is a no-op; the same id with other content is refused.
    let same = x.call(
        "team.run",
        json!({"inputs":[report("in-2","2026-10-01T10:00:00.000000Z",200)]}),
    );
    assert_eq!(same["outputs_digest"], r2["outputs_digest"]);
    let clash = x.raw(
        "team.run",
        json!({"inputs":[report("in-2","2026-10-01T10:00:00.000000Z",250)]}),
    );
    assert_eq!(clash["error"]["code"], "IDENTITY_CONFLICT", "{clash}");
    assert_eq!(clash["error"]["path"], "/args/inputs/0/revision");

    // Replaying tr-1 calls every node again on the recorded inputs and costs.
    let rep = x.call("team.run", json!({"of":"tr-1","mode":"replay"}));
    assert_eq!(rep["reproduced"], true, "{rep}");
    assert_eq!(rep["differences"], json!([]));
    assert_eq!(rep["outputs_digest"], r1["outputs_digest"]);
    let detail = x.call("team.inspect", json!({"run":rep["run"],"part":"receipts"}));
    assert!(
        detail["receipts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["outcome"] == "called"),
        "a replay never answers from the cache"
    );
    let rep_eff = x.call("team.inspect", json!({"run":rep["run"],"part":"effects"}));
    assert_eq!(rep_eff["effects"][0]["state"], "suppressed");

    let list = x.call("team.inspect", json!({}));
    assert_eq!(list["runs"].as_array().unwrap().len(), 4);
    assert_eq!(list["input_count"], 2);
    assert_eq!(
        list["effect_count"], 2,
        "two deliverable previews, the replay's is suppressed"
    );
}

#[test]
fn compile_faults_reach_the_caller_with_pointer_detail_and_remedy() {
    let mut x = team_session();
    let bad: Value = serde_json::from_str(include_str!(
        "../src/team/fixtures/reject-unit-mismatch.json"
    ))
    .unwrap();
    let r = x.raw("team.plan", json!({"draft":bad["draft"]}));
    assert_eq!(r["status"], "rejected");
    assert_eq!(r["error"]["code"], "UNIT_MISMATCH");
    assert_eq!(r["error"]["path"], "/team/nodes/judge/in/temperature");
    assert_eq!(r["error"]["detail"]["actual"], "degF");
    assert_eq!(r["error"]["retry"], "amend");
    assert!(
        r["error"]["remedy"]
            .as_str()
            .unwrap()
            .contains("conversion node")
    );
    assert_eq!(r["error"]["next"]["op"], "team.plan");
    assert_eq!(botcore::exit_code(&r), 3);
    // Nothing was written by the rejected compile or a refused run.
    let refused = x.raw("team.run", json!({"draft":three_draft()}));
    assert_eq!(
        refused["error"]["code"], "FORBIDDEN",
        "an unapplied draft runs only without effects"
    );
    assert_eq!(refused["error"]["path"], "/args/mode");
    let refused = x.raw("team.run", json!({"overrides":{"report":{}}}));
    assert_eq!(refused["error"]["code"], "FORBIDDEN");
    let refused = x.raw("team.run", json!({"mode":"replay"}));
    assert_eq!(
        refused["error"]["code"], "UNSUPPORTED_DRAFT",
        "replay needs a cutoff"
    );
    assert_eq!(refused["error"]["path"], "/team/cutoff");
    assert_eq!(x.call("team.inspect", json!({}))["runs"], json!([]));
    // A watch/1 or two-events/1 project is not a team.
    let mut y = Session::new();
    y.setup();
    let r = y.raw("team.run", json!({}));
    assert_eq!(r["error"]["code"], "UNSUPPORTED_DRAFT");
    assert_eq!(r["error"]["path"], "/project");
}

#[test]
fn a_cancelled_run_resumes_without_calling_committed_nodes() {
    let mut x = team_session();
    let r = x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)],"stop_after":2}),
    );
    assert_eq!(r["status"], "cancelled");
    assert_eq!(r["checkpoint"]["committed"], json!(["reader", "judge"]));
    assert_eq!(
        r["next"][0],
        json!({"op":"team.run","project":x.project,"args":{"resume":"tr-1"}})
    );
    // Follow the advertised action verbatim. The grant was scoped to this project.
    let action = &r["next"][0];
    let done = x.call(action["op"].as_str().unwrap(), action["args"].clone());
    assert_eq!(done["status"], "complete");
    assert_eq!(done["receipts"], 4);
    let run = x.call("team.inspect", json!({"run":done["run"]}))["run"].clone();
    assert_eq!(run["resumed_from"], "tr-1");
    assert_eq!(
        run["accounting"]["calls"], 2,
        "only writer and preview were called"
    );
    // The finished run answers like an uninterrupted one.
    let whole = x.call(
        "team.run",
        json!({"mode":"what_if","cutoff":"2026-10-01T09:30:00.000000Z","overrides":{}}),
    );
    assert_eq!(whole["hypothetical"], true);
    assert_eq!(whole["outputs"]["summary"], done["outputs"]["summary"]);
    // Only a cancelled run can be resumed.
    let again = x.raw("team.run", json!({"resume":done["run"]}));
    assert_eq!(again["error"]["code"], "JOB_TERMINAL");
}

#[test]
fn what_if_overrides_are_labelled_and_never_touch_the_ledger() {
    let mut x = team_session();
    x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)]}),
    );
    let w = x.call("team.run", json!({"mode":"what_if","cutoff":"2026-10-01T12:00:00.000000Z",
        "overrides":{"report":{"id":"rep-x","station":"KXYZ","temp_tenths":120,"observed":"2026-10-01T12:00:00Z"}}}));
    assert_eq!(w["hypothetical"], true);
    assert_eq!(said(&w), "NO");
    let run = x.call("team.inspect", json!({"run":w["run"]}))["run"].clone();
    assert_eq!(run["inputs"][0]["revision"], "override");
    assert_eq!(
        x.call("team.inspect", json!({}))["effect_count"],
        1,
        "the what_if preview stayed suppressed"
    );
    let shown = x.call("team.inspect", json!({"run":w["run"],"part":"inputs"}));
    assert_eq!(shown["inputs"]["report"]["value"]["temp_tenths"], 120);
    // A replay of the what_if reproduces it, overrides included.
    let rep = x.call("team.run", json!({"of":w["run"]}));
    assert_eq!(rep["reproduced"], true, "{rep}");
    assert_eq!(rep["hypothetical"], true);
}

/// A minimal team project state, as `project.create` leaves it.
#[test]
fn team_run_accepts_a_composed_catalogue_and_answers_the_flagship_cutoffs() {
    // The deadline capabilities under their reserved first-party names come
    // from a second catalogue composed after the host's, exactly where the
    // package-binding catalogue sits.
    let products = demo::reserved_deadline_catalogue();
    let root = scratch("composed");
    let mut draft = deadline_draft();
    for n in draft["team"]["nodes"].as_array_mut().unwrap() {
        let p = n["use"]["package"]
            .as_str()
            .unwrap()
            .replace("bc-demo/", "sloppy-stakes/");
        n["use"]["package"] = json!(p);
    }
    let mut s = project_state("deadlines", &draft);
    // Without the products catalogue the stock host cannot resolve them.
    let e = api::handle(&root, "team.plan", &json!({}), &mut s).unwrap_err();
    assert!(e.starts_with("MISSING_DEPENDENCY"), "{e}");
    let call = |s: &mut Value, op: &str, a: Value| {
        api::handle_with(&root, op, &a, s, Some(&products)).unwrap_or_else(|e| panic!("{op}: {e}"))
    };
    let p = call(&mut s, "team.plan", json!({}));
    assert_eq!(
        p["plan"]["order"],
        json!(["read", "change", "equivalence", "historical"])
    );
    assert_eq!(
        p["plan"]["nodes"]["read"]["pin"]["package"],
        "sloppy-stakes/rule-reader"
    );

    let r = call(&mut s, "team.run", json!({"inputs":flagship_log()}));
    assert_eq!(r["status"], "complete", "{r}");
    assert_eq!(r["cutoff"], "2026-10-01T14:00:00.000000Z");
    assert_eq!(
        r["outputs"]["report"]["value"]["answer"],
        "deadlines differ"
    );
    assert_eq!(
        r["later"],
        json!([{"name":"clauses_v2","revision":"in-4","known_at":"2026-10-02T09:00:00.000000Z","corrects":"in-3"}]),
        "the correction known after the cutoff is listed as later evidence, not used"
    );
    assert_eq!(r["receipts"], 4);

    let after = call(
        &mut s,
        "team.run",
        json!({"cutoff":"2026-10-02T10:00:00.000000Z"}),
    );
    assert_eq!(
        after["outputs"]["report"]["value"]["answer"],
        "no deadline difference known"
    );
    assert_eq!(after["later"], json!([]));
    let cmp = call(
        &mut s,
        "team.compare",
        json!({"control":r["run"],"candidate":after["run"]}),
    );
    assert_eq!(
        cmp["run_causes"][0],
        json!({"cause":"cutoff","before":"2026-10-01T14:00:00.000000Z","after":"2026-10-02T10:00:00.000000Z"})
    );
    assert!(cmp["run_causes"].as_array().unwrap().contains(
        &json!({"cause":"input-revision","input":"clauses_v2","before":"in-3","after":"in-4"})
    ));
    assert_eq!(cmp["first"]["node"], "read");

    // Yesterday's answer does not change, and a replay reproduces it.
    let rep = call(&mut s, "team.run", json!({"of":r["run"]}));
    assert_eq!(rep["reproduced"], true, "{rep}");
    assert_eq!(
        rep["outputs"]["report"]["value"]["answer"],
        "deadlines differ"
    );
    let again = call(
        &mut s,
        "team.run",
        json!({"cutoff":"2026-10-01T14:00:00.000000Z"}),
    );
    assert_eq!(again["outputs_digest"], r["outputs_digest"]);
    let cached = call(
        &mut s,
        "team.inspect",
        json!({"run":again["run"],"part":"receipts"}),
    );
    assert!(
        cached["receipts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["outcome"] == "cached"),
        "pure nodes on the same inputs come from the cache"
    );

    // A muted product node leaves an explicit incomplete, shown before the run.
    let mut muted = draft.clone();
    muted["team"]["nodes"][3]["muted"] = json!(true);
    let pm = call(&mut s, "team.plan", json!({"draft":muted}));
    assert!(
        pm["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "OUTPUT_INCOMPLETE" && i["output"] == "report"),
        "{}",
        pm["issues"]
    );
    let rm = call(&mut s, "team.run", json!({"draft":muted,"mode":"shadow"}));
    assert_eq!(rm["status"], "incomplete");
    assert_eq!(rm["hypothetical"], true);
    assert_eq!(rm["missing"][0]["output"], "report");

    // R20: only replay and what_if read at a cutoff. A shadow run of this
    // replay document drops the document's cutoff and reads the whole log at
    // its logical time, the latest known_at, so the correction counts.
    assert_eq!(rm["cutoff"], Value::Null);
    let sh = call(&mut s, "team.run", json!({"mode":"shadow"}));
    assert_eq!(sh["cutoff"], Value::Null);
    assert_eq!(sh["later"], json!([]));
    assert_eq!(
        sh["outputs"]["report"]["value"]["answer"],
        after["outputs"]["report"]["value"]["answer"]
    );
    let rec = call(
        &mut s,
        "team.inspect",
        json!({"run":sh["run"],"part":"run"}),
    );
    assert_eq!(rec["run"]["logical_at"], "2026-10-02T09:00:00.000000Z");
    let e = api::handle_with(
        &root,
        "team.run",
        &json!({"mode":"once","cutoff":"2026-10-01T14:00:00.000000Z"}),
        &mut s,
        Some(&products),
    )
    .unwrap_err();
    let (code, extra) = botcore::team::split(&e);
    let extra = extra.unwrap();
    assert_eq!(
        (code, extra["path"].as_str()),
        ("UNSUPPORTED_DRAFT", Some("/args/cutoff")),
        "{e}"
    );
    assert_eq!(extra["detail"]["reason"], "cutoff-without-replay");
    assert!(
        extra["message"]
            .as_str()
            .unwrap()
            .starts_with("A cutoff applies only to replay and what_if runs.")
    );
    let mut once = draft.clone();
    once["team"]["mode"] = json!("once");
    let e = api::handle_with(
        &root,
        "team.plan",
        &json!({"draft":once}),
        &mut s,
        Some(&products),
    )
    .unwrap_err();
    assert!(
        e.starts_with("UNSUPPORTED_DRAFT") && e.contains("/team/cutoff"),
        "a once document cannot carry a cutoff: {e}"
    );
}
