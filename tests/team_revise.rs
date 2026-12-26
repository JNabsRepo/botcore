//! Improve a team from evidence without rewiring the running one (Proof A
//! step 2; team-node-v1 sections 5.6 and 10): a successor change list run
//! in shadow beside the control on the same frozen inputs, compared node by
//! node with denominators, previewed with project.diff, applied as a new
//! revision, rolled back one node at a time, and forked at a run. Earlier
//! runs never change. Fictional data, the stock `botcore` program, no sleeps.
mod common;
mod team_support;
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
    x.apply(
        "project.create",
        json!({"root":"practice-root","draft":three_draft()}),
    );
    x.project = "three-bots".into();
    x
}

#[test]
fn a_successor_is_compared_in_shadow_applied_rolled_back_and_never_rewrites_a_run() {
    let mut x = team_session();
    let r1 = x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)]}),
    );
    assert_eq!(said(&r1), "YES");

    // The candidate: a successor change list on R1 raising the threshold.
    let plan = x.call("team.plan", json!({}));
    let successor = json!({"schema":"bc.team-successor/1","base_revision":"R1","base_plan_digest":plan["plan"]["plan_digest"],
        "change":[{"op":"replace","node":"judge","path":"/config","from":{"threshold_tenths":300},"to":{"threshold_tenths":320}}],
        "scope":"threshold","evidence":["synthetic-case-7"],"rollback":"R1"});

    // Control and candidate on identical frozen inputs, both in shadow.
    let control = x.call("team.run", json!({"mode":"shadow"}));
    let cand = x.call("team.run", json!({"mode":"shadow","draft":successor}));
    assert_eq!(
        (
            control["hypothetical"].clone(),
            cand["hypothetical"].clone()
        ),
        (json!(false), json!(true))
    );
    assert_eq!((said(&control), said(&cand)), (json!("YES"), json!("NO")));
    let cmp = x.call(
        "team.compare",
        json!({"control":control["run"],"candidate":cand["run"]}),
    );
    assert_eq!(cmp["first"]["node"], "judge", "{cmp}");
    let judge = cmp["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["node"] == "judge")
        .unwrap();
    assert!(
        judge["causes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["cause"] == "config"),
        "{judge}"
    );
    assert_ne!(
        judge["before"], judge["after"],
        "both arms' results are shown"
    );
    assert_eq!(cmp["run_causes"], json!([]), "same inputs, same cutoff");
    assert_eq!(cmp["denominators"]["nodes_compared"], 4);
    assert_eq!(cmp["denominators"]["outputs_different"], 1);

    // Preview the definition change, then apply it as R2 through a plan.
    let diff = x.call("project.diff", json!({"base":"R1","candidate":successor}));
    assert_eq!(diff["changes"].as_array().unwrap().len(), 1, "{diff}");
    assert_eq!(
        (
            diff["changes"][0]["kind"].clone(),
            diff["changes"][0]["path"].clone()
        ),
        (
            json!("node-config-changed"),
            json!("/team/nodes/judge/config")
        )
    );
    assert_eq!(diff["risks"], json!([]));
    let applied = x.apply(
        "project.apply",
        json!({"base":"R1","draft":successor,"lock":"team-v1"}),
    );
    assert_eq!(applied["revision"], "R2");
    assert_eq!(applied["changes"], diff["changes"]);
    let r2 = x.call("team.run", json!({}));
    assert_eq!(said(&r2), "NO");
    let old = x.call("team.inspect", json!({"run":"tr-1"}))["run"].clone();
    assert_eq!(
        old["outputs_digest"], r1["outputs_digest"],
        "an earlier answer never changes"
    );
    assert_eq!(old["revision"], "R1");

    // The same change list again is stale: it was made for R1.
    let stale = x.plan(
        "project.apply",
        json!({"base":"R2","draft":successor,"lock":"team-v1"}),
    );
    let e = x.cli(&stale);
    assert_eq!(
        (e["error"]["code"].clone(), e["error"]["path"].clone()),
        (json!("STALE_REV"), json!("/base_revision")),
        "{e}"
    );

    // Roll back the judge alone to R1; everything else stays as in R2.
    let back = x.apply("team.rollback", json!({"scope":"node","target":"judge","prior":"R1","reason":"the higher threshold missed case 7"}));
    assert_eq!(back["revision"], "R3");
    assert_eq!(back["changes"][0]["kind"], "node-config-changed");
    let r3 = x.call("team.run", json!({}));
    assert_eq!(said(&r3), "YES");
    let open = x.call("project.open", json!({}));
    assert_eq!(open["revision"], "R3");
    let p1 = x.call("team.plan", json!({"revision":"R1"}));
    let p3 = x.call("team.plan", json!({}));
    assert_eq!(
        p3["plan"]["graph_digest"], p1["plan"]["graph_digest"],
        "R3 wires and configures the team as R1 did"
    );

    // Nothing to roll back, or no such node: refused, nothing written.
    let same = x.plan(
        "team.rollback",
        json!({"scope":"node","target":"judge","prior":"R1","reason":"again"}),
    );
    assert_eq!(x.cli(&same)["error"]["code"], "NO_CHANGE");
    let none = x.plan(
        "team.rollback",
        json!({"scope":"node","target":"ghost","prior":"R1","reason":"typo"}),
    );
    let e = x.cli(&none);
    assert_eq!(
        (e["error"]["code"].clone(), e["error"]["path"].clone()),
        (json!("NOT_FOUND"), json!("/args/target"))
    );
    assert_eq!(x.call("project.open", json!({}))["revision"], "R3");

    // The whole team back to R2, as its own revision.
    let whole = x.apply(
        "team.rollback",
        json!({"scope":"project","prior":"R2","reason":"compare again later"}),
    );
    assert_eq!(whole["revision"], "R4");
    assert_eq!(
        x.call("team.plan", json!({}))["plan"]["graph_digest"],
        x.call("team.plan", json!({"revision":"R2"}))["plan"]["graph_digest"]
    );
    let runs = x.call("team.inspect", json!({}))["runs"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        runs.iter()
            .map(|r| r["revision"].clone())
            .collect::<Vec<_>>(),
        vec![
            json!("R1"),
            json!("R1"),
            json!("R1"),
            json!("R2"),
            json!("R3")
        ],
        "every run keeps the revision it ran"
    );
}

#[test]
fn a_change_that_breaks_wiring_is_refused_with_the_compile_fault() {
    let mut x = team_session();
    let plan = x.call("team.plan", json!({}));
    // Removing the writer leaves the preview sink and an output unwired.
    let broken = json!({"schema":"bc.team-successor/1","base_revision":"R1","base_plan_digest":plan["plan"]["plan_digest"],
        "change":[{"op":"remove","node":"writer"}]});
    let diff = x.call("project.diff", json!({"base":"R1","candidate":broken}));
    assert_eq!(diff["changes"][0]["kind"], "node-removed");
    assert_eq!(diff["risks"][0]["code"], "DANGLING_INPUT", "{diff}");
    let q = x.plan(
        "project.apply",
        json!({"base":"R1","draft":broken,"lock":"team-v1"}),
    );
    let e = x.cli(&q);
    assert_eq!(e["error"]["code"], "DANGLING_INPUT", "{e}");
    assert!(e["error"]["remedy"].is_string());
    assert_eq!(
        x.call("project.open", json!({}))["revision"],
        "R1",
        "nothing was written"
    );
}

#[test]
fn a_fork_at_a_run_reproduces_its_answer_in_a_new_project() {
    let mut x = team_session();
    x.call(
        "team.run",
        json!({"inputs":[report("in-1","2026-10-01T09:00:00.000000Z",315)]}),
    );
    let r2 = x.call(
        "team.run",
        json!({"inputs":[report("in-2","2026-10-01T10:00:00.000000Z",280)]}),
    );
    assert_eq!(said(&r2), "NO");
    // A revision known after tr-2's logical time stays behind.
    x.call(
        "team.run",
        json!({"inputs":[report("in-3","2026-10-01T11:00:00.000000Z",330)]}),
    );

    let f = x.apply("team.fork", json!({"run":"tr-2","dest":"three-bots-at-10"}));
    assert_eq!(
        f,
        json!({"project":"three-bots-at-10","revision":"R1","parent":"three-bots","run":"tr-2","inputs":2})
    );
    x.project = "three-bots-at-10".into();
    let listed = x.call("team.inspect", json!({}));
    assert_eq!(
        (
            listed["runs"].clone(),
            listed["input_count"].clone(),
            listed["effect_count"].clone()
        ),
        (json!([]), json!(2), json!(0))
    );
    let again = x.call("team.run", json!({}));
    assert_eq!(
        again["outputs_digest"], r2["outputs_digest"],
        "the fork's first run reproduces tr-2"
    );
    assert_eq!(said(&again), "NO");

    // A hypothetical run has no revision of its own to fork.
    x.project = "three-bots".into();
    let mut draft = three_draft();
    draft["team"]["nodes"][1]["config"]["threshold_tenths"] = json!(250);
    let h = x.call("team.run", json!({"mode":"shadow","draft":draft}));
    let q = x.plan("team.fork", json!({"run":h["run"],"dest":"from-a-what-if"}));
    let e = x.cli(&q);
    assert_eq!(
        (e["error"]["code"].clone(), e["error"]["path"].clone()),
        (json!("FORBIDDEN"), json!("/args/run"))
    );
}

#[test]
fn a_fork_cannot_learn_from_a_later_insert_at_the_same_instant() {
    let mut x = team_session();
    let same = "2026-10-01T09:00:00.000000Z";
    let first = x.call("team.run", json!({"inputs":[report("in-1",same,315)]}));
    let changed = x.call("team.run", json!({"inputs":[report("in-2",same,280)]}));
    assert_ne!(said(&first), said(&changed));
    for original in [
        first["run"].clone(),
        x.call("team.run", json!({"of":first["run"]}))["run"].clone(),
    ] {
        let dest = format!("frozen-{}", original.as_str().unwrap());
        let f = x.apply("team.fork", json!({"run":original,"dest":dest}));
        assert_eq!(f["inputs"], 1);
        x.project = dest;
        assert_eq!(
            x.call("team.run", json!({}))["outputs_digest"],
            first["outputs_digest"]
        );
        x.project = "three-bots".into();
    }
}

#[test]
fn project_revert_receipt_describes_what_the_owner_just_undid() {
    let mut x = team_session();
    let mut draft = three_draft();
    draft["team"]["nodes"][1]["config"]["threshold_tenths"] = json!(350);
    let change = x.apply(
        "project.apply",
        json!({"base":"R1","draft":draft,"lock":"team-v1"}),
    );
    let undo = x.apply(
        "project.revert",
        json!({"prior":"R1","reason":"restore previous threshold"}),
    );
    assert_eq!(undo["revision"], "R3");
    assert_eq!(undo["changes"].as_array().unwrap().len(), 1);
    assert_eq!(undo["changes"][0]["before"], change["changes"][0]["after"]);
    assert_eq!(undo["changes"][0]["after"], change["changes"][0]["before"]);
}
