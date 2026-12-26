//! Real engine output through the one record shape (ruling R7, W03's
//! `team/1` adapter): a team run places its input revisions, node receipts,
//! effect intents and the run itself in the project's evidence chain, and a
//! later delivery change appends a new vintage. Fictional data, the stock
//! `botcore` program, no sleeps.
mod common;
mod team_support;
use common::*;
use serde_json::{Value, json};
use std::fs;
use team_support::*;

fn report(rev: &str, known: &str, temp: i64, corrects: Value) -> Value {
    json!({"schema":"bc.team-input/1","name":"report","revision":rev,"known_at":known,"corrects":corrects,
           "value":{"id":format!("rep-{rev}"),"station":"KXYZ","temp_tenths":temp,"observed":known}})
}

fn select(x: &mut Session, q: Value) -> Vec<Value> {
    let mut a = json!({"kind":"select","limit":100});
    for (k, v) in q.as_object().unwrap() {
        a[k] = v.clone();
    }
    x.call("lake.query", a)["records"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_team_run_places_inputs_receipts_intents_and_itself_in_the_evidence_chain() {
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

    let r1 = x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315,Value::Null)]}),
    );
    let run = x.call("team.inspect", json!({"run":"tr-1"}))["run"].clone();
    assert_eq!(
        run["chain"],
        json!({"status":"placed","appended":7,"duplicates":0,"conflicts":[],"failed":[]}),
        "one input, four receipts, one intent and the run"
    );

    // Each receipt is a decide record tagged with its node and pinned release.
    let receipts = select(
        &mut x,
        json!({"run":"tr-1","body_schema":"bc.node-receipt/1"}),
    );
    let nodes: Vec<&str> = receipts
        .iter()
        .map(|r| r["tags"]["component"].as_str().unwrap())
        .collect();
    assert_eq!(nodes.len(), 4);
    for n in ["reader", "judge", "writer", "preview"] {
        assert!(nodes.contains(&n), "{n} in {nodes:?}");
    }
    assert!(
        receipts
            .iter()
            .all(|r| r["family"] == "decide" && r["tags"]["release"] == "1.0.0")
    );
    assert!(
        receipts
            .iter()
            .all(|r| r["times"]["known"]["utc"] == run["logical_at"]),
        "known at the run's logical time"
    );
    let judge = receipts
        .iter()
        .find(|r| r["tags"]["component"] == "judge")
        .unwrap();
    assert_eq!(
        judge["body"]["values"]["verdict"]["verdict"], "YES",
        "the body is the runtime's receipt, unchanged"
    );
    assert_eq!(judge["parents"], json!(["ti-report-in-1@1"]));

    // The intent is an act record carrying its delivered state.
    let id = r1["effects"][0].as_str().unwrap().to_owned();
    let acts = select(&mut x, json!({"family":"act"}));
    assert_eq!(acts.len(), 1);
    assert_eq!(
        (
            acts[0]["tags"]["outcome"].clone(),
            acts[0]["body"]["intent"].clone()
        ),
        (json!("delivered"), json!(id))
    );

    // The run is last, with every input, receipt and intent as its parents.
    let runs = select(&mut x, json!({"body_schema":"bc.team-run/1"}));
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["tags"]["outcome"], "complete");
    assert_eq!(runs[0]["tags"]["release"], "R1");
    assert_eq!(runs[0]["parents"].as_array().unwrap().len(), 1 + 4 + 1);
    assert_eq!(
        runs[0]["body"]["inputs"], run["inputs"],
        "R17 inputs travel in the body"
    );

    // A correction is placed after the revision it corrects and supersedes it.
    x.call(
        "team.run",
        json!({"inputs":[report("in-2","2026-10-01T10:00:00.000000Z",280,json!("in-1"))]}),
    );
    let run2 = x.call("team.inspect", json!({"run":"tr-2"}))["run"].clone();
    assert_eq!(run2["chain"]["status"], "placed", "{}", run2["chain"]);
    let fixed = select(
        &mut x,
        json!({"body_schema":"bc.team-input/1","subject":"input/report"}),
    );
    let in2 = fixed
        .iter()
        .find(|r| r["body"]["revision"] == "in-2")
        .unwrap();
    assert_eq!(
        (in2["supersedes"].clone(), in2["reason"].clone()),
        (json!("ti-report-in-1@1"), json!("correction"))
    );

    // A replay of tr-1 rests on the same effect: no new act record.
    let acts_before = select(&mut x, json!({"family":"act"})).len();
    assert_eq!(
        acts_before, 2,
        "tr-2 previewed its own answer under a new key"
    );
    let rep = x.call("team.run", json!({"of":"tr-1"}));
    assert_eq!(rep["reproduced"], true);
    let rep_run = x.call("team.inspect", json!({"run":rep["run"]}))["run"].clone();
    assert_eq!(rep_run["chain"]["status"], "placed", "{}", rep_run["chain"]);
    assert_eq!(select(&mut x, json!({"family":"act"})).len(), acts_before);

    // A hypothetical run is never placed.
    let w = x.call(
        "team.run",
        json!({"mode":"what_if","cutoff":"2026-10-01T09:30:00.000000Z","overrides":{}}),
    );
    let w_run = x.call("team.inspect", json!({"run":w["run"]}))["run"].clone();
    assert_eq!(
        w_run["chain"],
        json!({"status":"skipped","reason":"hypothetical"})
    );
    assert!(select(&mut x, json!({"run":w["run"]})).is_empty());
}

#[test]
fn a_suppressed_preview_never_reserves_the_live_key_or_hides_its_delivery() {
    for temperature in [315, 275] {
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
        let time = "2026-10-01T09:00:00.000000Z";
        let preview = x.call(
            "team.run",
            json!({"mode":"replay","cutoff":time,"inputs":[report("in-1",time,315,Value::Null)]}),
        );
        let original = select(&mut x, json!({"family":"act"}));
        assert_eq!(original.len(), 1);
        assert_eq!(original[0]["tags"]["outcome"], "suppressed");
        let delivered = x.call(
            "team.run",
            json!({"inputs":[report("in-2",time,temperature,json!("in-1"))]}),
        );
        assert_eq!(delivered["effects"], preview["effects"]);
        let record = x.call(
            "team.inspect",
            json!({"run":delivered["run"],"part":"effects"}),
        );
        assert_eq!(record["effects"][0]["state"], "delivered");
        let acts = select(&mut x, json!({"family":"act"}));
        assert_eq!(
            acts.len(),
            2,
            "the actual delivery must supersede the suppressed preview"
        );
        let first = acts.iter().find(|r| r["rev"] == 1).unwrap();
        let last = acts.iter().find(|r| r["rev"] == 2).unwrap();
        assert_eq!(first["body"], original[0]["body"]);
        assert_eq!(
            last["supersedes"],
            format!("{}@1", first["id"].as_str().unwrap())
        );
        assert_eq!(last["tags"]["outcome"], "delivered");
        assert_eq!(last["body"]["receipt"], record["effects"][0]["receipt"]);
        assert_eq!(
            last["body"]["fingerprint"] != first["body"]["fingerprint"],
            temperature != 315
        );
        let runs = select(&mut x, json!({"body_schema":"bc.team-run/1"}));
        for (run, rev) in [(&preview, 1), (&delivered, 2)] {
            let row = runs
                .iter()
                .find(|r| r["body"]["run"] == run["run"])
                .unwrap();
            assert!(
                row["parents"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(format!("{}@{rev}", first["id"].as_str().unwrap())))
            );
        }
        x.call("team.run", json!({}));
        x.call("team.run", json!({"of":preview["run"]}));
        assert_eq!(select(&mut x, json!({"family":"act"})).len(), 2);
    }
}

#[test]
fn a_reconciled_delivery_is_a_new_vintage_of_the_same_effect() {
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
    let preview = x.root.join("projects/three-bots/team/preview");
    fs::create_dir_all(&preview).unwrap();
    let sink = preview.join("at-2026-10-01t09-00-00.000000z.json");
    fs::write(&sink, b"{}").unwrap();
    let r1 = x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315,Value::Null)]}),
    );
    let id = r1["effects"][0].clone();
    let acts = select(&mut x, json!({"family":"act"}));
    assert_eq!(acts[0]["tags"]["outcome"], "unknown");
    fs::remove_file(&sink).unwrap();
    let q = x.plan(
        "output.reconcile",
        json!({"effect":id,"basis":"tr-1","choice":"retry"}),
    );
    assert_eq!(x.cli(&q)["result"]["status"], "delivered");
    let acts = select(&mut x, json!({"family":"act"}));
    assert_eq!(acts.len(), 2, "two vintages of one effect");
    let last = acts.iter().max_by_key(|r| r["rev"].as_u64()).unwrap();
    assert_eq!(
        (last["tags"]["outcome"].clone(), last["reason"].clone()),
        (json!("delivered"), json!("transition"))
    );
    assert_eq!(
        last["supersedes"],
        format!("{}@1", acts[0]["id"].as_str().unwrap())
    );
}

/// Proof A step 3 rests on this: a team project's export carries its public
/// and fictional input revisions, so the imported copy reproduces the run.
/// (Licensed inputs are refused transfer: unit test in `src/team/record.rs`.
/// Private ones are followed to the export below.)
#[test]
fn fictional_inputs_travel_with_an_export_and_reproduce_in_the_import() {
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
    let r1 = x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315,Value::Null)]}),
    );
    let input = select(&mut x, json!({"body_schema":"bc.team-input/1"}));
    assert_eq!(
        input[0]["rights"]["transfer"], true,
        "fictional input: {}",
        input[0]["rights"]
    );
    assert_eq!(
        (
            input[0]["rights"]["train"].clone(),
            input[0]["rights"]["sell"].clone()
        ),
        (json!(false), json!(false))
    );
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}))["snapshot"].clone();
    let q = x.plan(
        "project.export",
        json!({"snapshot":snap,"dest":"portable","purpose":"practice"}),
    );
    let out = x.cli(&q);
    let losses = out["result"]["losses"].as_array().unwrap();
    assert!(
        !losses
            .iter()
            .any(|l| l.as_str().unwrap().contains("ti-report")),
        "{out}"
    );
    x.project.clear();
    let q = x.plan(
        "project.import",
        json!({"source":"portable","dest":"away","bindings":[]}),
    );
    let imported = x.cli(&q);
    assert_eq!(imported["result"]["project"], "away", "{imported}");
    x.project = "away".into();
    let rep = x.call("team.run", json!({"of":"tr-1"}));
    assert_eq!(rep["reproduced"], true, "{rep}");
    assert_eq!(rep["outputs_digest"], r1["outputs_digest"]);
}

/// The four host sinks write on the owner's own computer, so a team may hand
/// them a private summary. The person sees it in their queue, and the project
/// that holds it can no longer be packed for export.
#[test]
fn a_private_summary_reaches_the_review_queue_and_holds_the_project_back_from_export() {
    const OWN: &str = "Seventeen herons at my own pond";
    for (sink, effect) in [
        ("review-queue", "review_queue"),
        ("project-preview", "project_preview"),
        ("local-digest", "local_digest"),
        ("local-file", "local_file"),
    ] {
        let mut x = Session::new();
        x.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        );
        let draft = json!({"template":"team/1","project":"Own records","team":{"schema":"bc.team/1",
            "purpose":"Queue a note made from the owner's own records","mode":"once",
            "inputs":[{"name":"note","type":"bc.type/summary-1","classification":"private"}],
            "nodes":[{"id":"queue","use":{"package":format!("bc-host/{sink}"),"capability":sink,"range":"1.0.0"},"in":{"summary":"input:note"}}],
            "outputs":[{"name":"queued","from":"queue.intent","required":false}],
            "effects":[effect],"forbidden":["external_write","payment","telemetry"]}});
        x.apply(
            "project.create",
            json!({"root":"practice-root","draft":draft}),
        );
        x.project = "own-records".into();
        let run = x.call(
            "team.run",
            json!({"inputs":[{"schema":"bc.team-input/1","name":"note","revision":"note-1",
                "known_at":"2026-10-01T09:00:00.000000Z","corrects":null,"value":{"text":OWN}}]}),
        );
        assert_eq!(run["job_state"], "succeeded", "{sink}: {run}");
        let chain = x.call("team.inspect", json!({"run":"tr-1"}))["run"]["chain"].clone();
        assert_eq!(
            chain,
            json!({"status":"placed","appended":4,"duplicates":0,"conflicts":[],"failed":[]}),
            "{sink}: one input, one receipt, one intent and the run"
        );
        let effects = x.call("team.inspect", json!({"run":"tr-1","part":"effects"}));
        assert!(effects.to_string().contains(OWN), "{sink}: {effects}");
        let input = select(&mut x, json!({"body_schema":"bc.team-input/1"}));
        assert_eq!(
            (
                &input[0]["classification"]["/"],
                &input[0]["rights"]["transfer"]
            ),
            (&json!("owner-private"), &json!(false)),
            "{sink}"
        );
        let refused = x.raw("snapshot.create", json!({"purpose":"practice"}));
        assert_eq!(refused["error"]["code"], "RIGHTS_HELD", "{sink}: {refused}");
    }
}
