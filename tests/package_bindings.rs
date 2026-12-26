//! Project-local bindings for several named packages (W05, AC-16, AC-17).
mod common;
mod pkg;
use common::Session;
use serde_json::{Value, json};

fn ready(s: &mut Session) {
    s.setup();
    let (m, f) = pkg::deadline_package("1.0.0");
    pkg::put(&s.root, "deadline-diff-1.0.0.bcpkg", &pkg::assemble(m, &f));
    let (m, f) = pkg::hour_package("2.0.0");
    pkg::put(&s.root, "hour-label-2.0.0.bcpkg", &pkg::assemble(m, &f));
    for alias in ["deadline-diff-1.0.0.bcpkg", "hour-label-2.0.0.bcpkg"] {
        let t = s.call("package.test", json!({"source":alias,"target":pkg::TARGET}));
        assert_eq!(t["status"], "passed", "{t}");
        assert!(t["failures"].as_array().unwrap().is_empty());
    }
}

fn invoke(s: &mut Session, binding: &str, capability: &str, inputs: Value) -> Value {
    s.call(
        "package.invoke",
        json!({"binding":binding,"capability":capability,"call":{"cutoff":"2026-10-01T14:00:00.000000Z",
            "logical_at":"2026-10-01T14:00:00.000000Z","config":{},"inputs":inputs}}),
    )["result"]
        .clone()
}

#[test]
fn two_named_packages_bound_in_one_project() {
    let mut s = Session::new();
    ready(&mut s);
    let changes = json!([
        pkg::install("deadlines", "deadline-diff-1.0.0.bcpkg"),
        pkg::install("hours", "hour-label-2.0.0.bcpkg")
    ]);
    let preview = s.call("package.preview", json!({"changes":changes}));
    assert_eq!(preview["ok"], true, "{preview}");
    assert!(
        preview["findings"].as_array().unwrap().is_empty(),
        "{preview}"
    );
    let applied = s.apply(
        "package.apply",
        json!({"changes":changes,"lock":preview["lock"]}),
    );
    assert_eq!(applied["lock"], preview["lock"]);
    let list = s.call("package.list", json!({}));
    let b = &list["bindings"];
    assert_eq!(
        b["deadlines"]["package"],
        "author-one-synthetic/deadline-diff"
    );
    assert_eq!(b["hours"]["package"], "author-two-synthetic/hour-label");
    assert_eq!(list["lock"], preview["lock"]);
    // The lock holds local references and digests only, never a live grant.
    let text = list["lock_document"].to_string();
    for forbidden in ["grant", "signature", "price", "order", "customer"] {
        assert!(!text.contains(forbidden), "{forbidden} in {text}");
    }
    // Both run side by side through the same host operation.
    let moved = invoke(
        &mut s,
        "deadlines",
        "deadline-diff",
        json!({"deadlines":{"a_closes":"2026-10-01T16:00:00.000000Z","b_closes":"2026-10-01T17:00:00.000000Z"}}),
    );
    assert_eq!(moved["outputs"]["diff"]["differ"], true, "{moved}");
    assert_eq!(moved["reasons"][0]["code"], "deadline-moved");
    let a = invoke(
        &mut s,
        "hours",
        "hour-label",
        json!({"event":{"at":"2026-10-01T16:30:00.000000Z","closes":"2026-10-01T16:00:00.000000Z"}}),
    );
    let b = invoke(
        &mut s,
        "hours",
        "hour-label",
        json!({"event":{"at":"2026-10-01T16:30:00.000000Z","closes":"2026-10-01T17:00:00.000000Z"}}),
    );
    assert_eq!(
        (a["outputs"]["label"].clone(), b["outputs"]["label"].clone()),
        (json!("too-late"), json!("counts"))
    );
}

/// A package that allows itself 30 ms and passes its own checks must also run
/// when it's used. Core's reading of its own program takes longer than that,
/// and it isn't the package's time. A busy machine can still use the 30 ms up,
/// so one run in ten is enough: with Core's reading counted, none ever ran.
#[test]
fn cores_own_check_is_not_the_packages_time() {
    let mut s = Session::new();
    s.setup();
    let (mut m, f) = pkg::deadline_package("1.0.0");
    m["capabilities"][0]["limits"]["wall_ms"] = json!(30);
    let alias = "deadline-diff-1.0.0.bcpkg";
    pkg::put(&s.root, alias, &pkg::assemble(m, &f));
    let allowed = |s: &mut Session| {
        s.call("package.test", json!({"source":alias,"target":pkg::TARGET}))["status"] == "passed"
    };
    assert!((0..10).any(|_| allowed(&mut s)));
    let changes = json!([pkg::install("deadlines", alias)]);
    let preview = s.call("package.preview", json!({"changes":changes}));
    s.apply(
        "package.apply",
        json!({"changes":changes,"lock":preview["lock"]}),
    );
    let call = json!({"binding":"deadlines","capability":"deadline-diff","call":{"cutoff":null,
        "logical_at":"2026-10-01T14:00:00.000000Z","config":{},"inputs":{"deadlines":{
            "a_closes":"2026-10-01T16:00:00.000000Z","b_closes":"2026-10-01T17:00:00.000000Z"}}}});
    assert!((0..10).any(|_| s.raw("package.invoke", call.clone())["status"] == "ok"));
}

#[test]
fn side_by_side_versions_across_projects_and_one_step_rollback() {
    let mut s = Session::new();
    ready(&mut s);
    let (m, f) = pkg::deadline_package("1.1.0");
    pkg::put(&s.root, "deadline-diff-1.1.0.bcpkg", &pkg::assemble(m, &f));
    let t = s.call(
        "package.test",
        json!({"source":"deadline-diff-1.1.0.bcpkg","target":pkg::TARGET}),
    );
    assert_eq!(t["status"], "passed");
    let first = s.project.clone();
    let p = s.call(
        "package.preview",
        json!({"changes":[pkg::install("deadlines","deadline-diff-1.0.0.bcpkg")]}),
    );
    s.apply(
        "package.apply",
        json!({"changes":[pkg::install("deadlines","deadline-diff-1.0.0.bcpkg")],"lock":p["lock"]}),
    );
    // A second project in the same home, from the guided watch starter, binds the newer version.
    let mut draft = botcore::guides::discover()["routes"]["new-watch"]["example"].clone();
    draft.as_object_mut().unwrap().remove("value");
    draft["template"] = json!("watch/1");
    draft["project"] = json!("Second");
    s.project = String::new();
    let v = s.apply(
        "project.create",
        json!({"root":"practice-root","draft":draft}),
    );
    s.project = v["project"].as_str().unwrap().into();
    assert_ne!(s.project, first);
    assert!(
        s.call("package.list", json!({}))["bindings"]
            .as_object()
            .is_none_or(|b| b.is_empty())
    );
    s.call(
        "package.test",
        json!({"source":"deadline-diff-1.1.0.bcpkg","target":pkg::TARGET}),
    );
    let c = json!([pkg::install("deadlines", "deadline-diff-1.1.0.bcpkg")]);
    let p = s.call("package.preview", json!({"changes":c}));
    s.apply("package.apply", json!({"changes":c,"lock":p["lock"]}));
    assert_eq!(
        s.call("package.list", json!({}))["bindings"]["deadlines"]["version"],
        "1.1.0"
    );
    s.project = first.clone();
    assert_eq!(
        s.call("package.list", json!({}))["bindings"]["deadlines"]["version"],
        "1.0.0"
    );
    // Upgrade in the first project, then return in one step. Old decisions stay.
    let up = json!([{"action":"upgrade","name":"deadlines","source":"deadline-diff-1.1.0.bcpkg","approve":pkg::approve()}]);
    let p = s.call("package.preview", json!({"changes":up}));
    assert_eq!(p["ok"], true, "{p}");
    assert_eq!(p["diff"][0]["from"]["version"], "1.0.0");
    assert_eq!(p["diff"][0]["to"]["version"], "1.1.0");
    let before = s.call("project.open", json!({}))["revision"].clone();
    s.apply("package.apply", json!({"changes":up,"lock":p["lock"]}));
    let back = json!([{"action":"rollback","name":"deadlines","to":before}]);
    let p = s.call("package.preview", json!({"changes":back}));
    s.apply("package.apply", json!({"changes":back,"lock":p["lock"]}));
    assert_eq!(
        s.call("package.list", json!({}))["bindings"]["deadlines"]["version"],
        "1.0.0"
    );
    // Remove leaves the other binding and the history intact.
    let rm = json!([{"action":"remove","name":"deadlines"}]);
    let p = s.call("package.preview", json!({"changes":rm}));
    s.apply("package.apply", json!({"changes":rm,"lock":p["lock"]}));
    let list = s.call("package.list", json!({}));
    assert!(list["bindings"].get("deadlines").is_none(), "{list}");
}

mod team_support;

#[test]
fn undo_from_a_preview_survives_intervening_team_changes() {
    let mut s = Session::new();
    s.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let mut team = team_support::three_draft();
    let created = s.apply(
        "project.create",
        json!({"root":"practice-root","draft":team}),
    );
    s.project = created["project"].as_str().unwrap().to_owned();
    let apply = |s: &mut Session, change: Value| {
        let p = s.call("package.preview", json!({"changes":[change]}));
        assert_eq!(p["ok"], true, "{p}");
        let a = s.apply(
            "package.apply",
            json!({"changes":[change],"lock":p["lock"]}),
        );
        (a["revision"].clone(), p["undo"]["to"].clone())
    };
    for v in ["1.0.0", "1.1.0"] {
        let (m, f) = pkg::deadline_package(v);
        let path = format!("deadline-diff-{v}.bcpkg");
        pkg::put(&s.root, &path, &pkg::assemble(m, &f));
        assert_eq!(
            s.call("package.test", json!({"source":path,"target":pkg::TARGET}))["status"],
            "passed"
        );
    }
    let (revision, initial) = apply(
        &mut s,
        pkg::install("deadlines", "deadline-diff-1.0.0.bcpkg"),
    );
    team["team"]["nodes"][1]["config"]["threshold_tenths"] = json!(330);
    s.apply(
        "project.apply",
        json!({"base":revision,"draft":team,"lock":"team-v1"}),
    );
    let plan = s.call("team.plan", json!({}))["plan"]["graph_digest"].clone();
    let (_, prior) = apply(
        &mut s,
        json!({"action":"upgrade","name":"deadlines","source":"deadline-diff-1.1.0.bcpkg","approve":pkg::approve()}),
    );
    let back = |to: Value| json!({"name":"deadlines","action":"rollback","to":to});
    assert_eq!(
        s.raw("package.preview", json!({"changes":[back(json!("R999"))]}))["error"]["code"],
        "NOT_FOUND"
    );
    apply(&mut s, back(prior));
    assert_eq!(
        s.call("package.list", json!({}))["bindings"]["deadlines"]["version"],
        "1.0.0"
    );
    apply(&mut s, back(initial));
    assert!(s.call("package.list", json!({}))["bindings"]["deadlines"].is_null());
    assert_eq!(s.call("team.plan", json!({}))["plan"]["graph_digest"], plan);
}
