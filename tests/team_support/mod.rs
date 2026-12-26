//! Shared drafts and inputs for the team tests. Fictional data only.
#![allow(dead_code)]
use botcore::team::engine::{self, Outcome, Run, Timing};
use botcore::team::{self, BuiltinCatalogue, Catalogue, demo};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn node(id: &str, package: &str, wiring: Value) -> Value {
    let cap = package.split('/').nth(1).unwrap();
    json!({"id":id,"use":{"package":package,"capability":cap,"range":{"min":"1.0.0","max":"2.0.0"}},"in":wiring})
}

/// The flagship deadline team on the host's bc-demo builtins.
pub fn deadline_draft() -> Value {
    json!({"template":"team/1","project":"Deadlines","free_only":true,
     "team":{"schema":"bc.team/1","purpose":"Explain changed deadlines using only permitted local files",
      "mode":"replay","cutoff":"2026-10-01T14:00:00.000000Z",
      "inputs":[{"name":"clauses_v1","type":"bc.type/clause-set-1"},{"name":"clauses_v2","type":"bc.type/clause-set-1"},
                {"name":"timeline","type":"bc.type/timeline-1"}],
      "nodes":[node("read","bc-demo/rule-reader",json!({"v1":"input:clauses_v1","v2":"input:clauses_v2"})),
               node("change","bc-demo/rule-change-watcher",json!({"deadlines":"read.reviewed_deadlines_utc"})),
               node("equivalence","bc-demo/same-bet-check",json!({"evidence":"read.reviewed_evidence","interval":"change.changed_interval"})),
               node("historical","bc-demo/market-replay",json!({"decision":"equivalence.decision","limits":"equivalence.limits","timeline":"input:timeline"}))],
      "outputs":[{"name":"report","from":"historical.report"}],
      "effects":[],"forbidden":["external_write","payment","telemetry"]}})
}

fn clauses(rev: &str, a: &str, ev_a: &str) -> Value {
    json!({"revision":rev,"contracts":[{"contract":"a","closes":a,"evidence":ev_a},{"contract":"b","closes":"2026-10-01T17:00:00Z","evidence":"ev-b-1"}],
           "clauses":[{"contract":"a","kind":"closing"},{"contract":"b","kind":"closing"}]})
}
/// Input revisions from contracts/flagship-deadline-fixture.json (lead decision D-10),
/// in an arbitrary arrival order. Baseline terms were known the day before.
pub fn flagship_log() -> Vec<Value> {
    vec![
        json!({"schema":"bc.team-input/1","name":"clauses_v2","revision":"in-4","known_at":"2026-10-02T09:00:00.000000Z","corrects":"in-3",
               "value":clauses("corr-a-1","2026-10-01T17:00:00Z","corr-a-1")}),
        json!({"schema":"bc.team-input/1","name":"clauses_v1","revision":"in-1","known_at":"2026-09-30T12:00:00.000000Z","corrects":null,
               "value":clauses("terms-1","2026-10-01T17:00:00Z","ev-a-1")}),
        json!({"schema":"bc.team-input/1","name":"clauses_v2","revision":"in-3","known_at":"2026-10-01T13:00:00.000000Z","corrects":"in-2",
               "value":clauses("terms-2","2026-10-01T16:00:00Z","ev-a-2")}),
        json!({"schema":"bc.team-input/1","name":"clauses_v2","revision":"in-2","known_at":"2026-09-30T12:00:00.000000Z","corrects":null,
               "value":clauses("terms-1","2026-10-01T17:00:00Z","ev-a-1")}),
        json!({"schema":"bc.team-input/1","name":"timeline","revision":"in-5","known_at":"2026-09-30T12:00:00.000000Z","corrects":null,
               "value":{"events":[{"id":"event-1630","at":"2026-10-01T16:30:00Z"}]}}),
    ]
}

pub fn three_draft() -> Value {
    json!({"template":"team/1","project":"Three bots","team":{"schema":"bc.team/1","purpose":"Read a station, judge a threshold, write the verdict and preview it",
      "mode":"once","inputs":[{"name":"report","type":"bc.type/station-report-1"}],
      "nodes":[node("reader","bc-demo/station-reader",json!({"report":"input:report"})),
               {"id":"judge","use":{"package":"bc-demo/threshold-judge","capability":"threshold-judge","range":"1.0.0"},"in":{"temperature":"reader.reading"},"config":{"threshold_tenths":300}},
               node("writer","bc-demo/verdict-writer",json!({"verdict":"judge.verdict"})),
               node("preview","bc-host/project-preview",json!({"summary":"writer.summary"}))],
      "outputs":[{"name":"summary","from":"writer.summary"},{"name":"preview","from":"preview.intent","required":false}],
      "effects":["project_preview"],"forbidden":["external_write","payment","telemetry"]}})
}
pub fn composition_draft() -> Value {
    json!({"template":"team/1","project":"Composition","team":{"schema":"bc.team/1","purpose":"Two branches joined with a free tool and an optional paid add-on",
      "mode":"once","inputs":[{"name":"report","type":"bc.type/station-report-1"},{"name":"rules","type":"bc.type/clause-set-1"}],
      "nodes":[node("reader","bc-demo/station-reader",json!({"report":"input:report"})),
               node("judge","bc-demo/threshold-judge",json!({"temperature":"reader.reading"})),
               node("calibrate","bc-demo/free-calibration",json!({"reading":"reader.reading"})),
               {"id":"depth","use":{"package":"author-one-synthetic/depth-addon","capability":"depth-addon","range":{"min":"1.0.0","max":"2.0.0"}},
                "in":{"reading":"reader.reading"},"optional":true,"recipe":"paid-depth"},
               node("scan","bc-demo/rule-scan",json!({"rules":"input:rules"})),
               {"id":"combine","use":{"package":"bc-demo/combine","capability":"combine","range":{"min":"1.0.0","max":"2.0.0"}},
                "in":{"verdict":"judge.verdict","limits":"scan.limits","confidence":"calibrate.confidence","depth":"depth.depth"},"wait":{"optional_ms":50}}],
      "outputs":[{"name":"summary","from":"combine.summary"}],"effects":[],"forbidden":["external_write","payment","telemetry"]}})
}
pub fn station_inputs(temp: Value) -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    m.insert("report".into(), json!({"revision":"in-1","known_at":"2026-10-01T09:00:00.000000Z","value":{"id":"rep-1","station":"KXYZ","temp_tenths":temp,"observed":"2026-10-01T09:00:00Z"}}));
    m.insert("rules".into(), json!({"revision":"in-2","known_at":"2026-10-01T09:00:00.000000Z","value":{"clauses":[{"kind":"closing"},{"kind":"closing"}]}}));
    m
}

pub fn plan(draft: &Value, cat: &dyn Catalogue, mode: Option<&str>, cutoff: Option<&str>) -> Value {
    team::compile(draft, cat, mode, cutoff).unwrap_or_else(|f| panic!("{f:?}"))
}
pub fn run<'a>(
    project: &str,
    id: &str,
    plan: &'a Value,
    inputs: BTreeMap<String, Value>,
) -> Run<'a> {
    let at = plan["cutoff"]
        .as_str()
        .unwrap_or("2026-10-01T09:00:00.000000Z")
        .to_owned();
    Run {
        project: project.into(),
        run: id.into(),
        plan,
        inputs,
        logical_at: at,
        event_seq: 0,
        sequence: 0,
        committed: BTreeMap::new(),
        cache: BTreeMap::new(),
        cancel_after: None,
        cancel: None,
        suppress_effects: false,
        review_effects: false,
        ledger: BTreeMap::new(),
    }
}
pub fn one_ms(_: &str, _: u32) -> u64 {
    1
}
pub fn virt(r: Run, cat: &dyn Catalogue) -> Outcome {
    engine::execute(r, cat, &Timing::Virtual(&one_ms))
}
pub fn host() -> BuiltinCatalogue {
    demo::catalogue()
}
pub fn receipt<'a>(o: &'a Outcome, node: &str) -> &'a Value {
    o.receipts
        .iter()
        .find(|r| r["node"] == node)
        .unwrap_or_else(|| panic!("no receipt for {node}"))
}

/// A minimal stored project for the seam tests: what `project.create` keeps
/// for a `team/1` draft, without the rest of a Core home.
pub fn project_state(id: &str, draft: &Value) -> Value {
    let d = team::api::resolve_draft(draft).unwrap();
    json!({"id":id,"revision":"R1","rev":1,"draft":d,"definitions":{"R1":d},"state":"Stopped","actor":"owner"})
}

/// A fresh, empty folder for one seam test, used as the Core home root.
pub fn scratch(tag: &str) -> std::path::PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let p = std::env::temp_dir().join(format!("botcore-team-{tag}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// The verdict a three-bot team's summary reads out ("Verdict YES at 31.5 C.").
/// The summary is the closed host type (ruling R25): text, and a key at most.
pub fn said(outputs_holder: &Value) -> Value {
    let text = outputs_holder["outputs"]["summary"]["value"]["text"]
        .as_str()
        .unwrap_or("");
    json!(text.split(' ').nth(1).unwrap_or(""))
}
