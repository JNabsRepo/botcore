//! Team operations in the stock host (contract section 6): `team.plan`,
//! `team.run`, `team.inspect` and `team.compare`.
//!
//! Everything a team run produces lives in the project state under `team`,
//! so backup, export, import and fork carry it with the project:
//!
//! - `inputs`: the input log, `bc.team-input/1` revisions in arrival order;
//! - `plans`: every plan a run used, by plan digest;
//! - `runs`: `bc.team-run/1` records by run id (`tr-<n>`);
//! - `receipts`: `bc.node-receipt/1` by receipt digest;
//! - `cache`: cache key to receipt digest, for pure nodes;
//! - `effects`: the effect intent ledger (`bc.effect-intent/1`) by intent id;
//! - `intents`: every intent a run produced, by run, suppressed ones included;
//! - `seq`, `next`: the receipt commit sequence and the run counter.
//!
//! Runs never rewrite earlier runs, receipts or decisions.
use super::catalogue::{BuiltinCatalogue, Catalogue, Stack};
use super::effects;
use super::engine::{self, Run, Timing};
use super::{Fault, TEMPLATE, canonical, compile, dg, fault, txt};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

type R<X = Value> = Result<X, String>;

/// A source of capabilities beside the host's builtins, built per project
/// from the workspace root and the project state.
pub type Source = fn(&Path, &Value) -> Option<Box<dyn Catalogue>>;

/// Catalogue sources the host consults after its builtins, in order. The
/// package-binding catalogue is added here at integration, one line each.
pub const SOURCES: &[Source] = &[
    // -- author tooling: package-binding catalogue goes here --
    crate::components::package_bindings,
];

/// The stock host's builtins: the four effect sinks and the synthetic
/// `bc-demo` capabilities used by the documented demonstrations. Paid and
/// first-party product capabilities never come from here; they arrive as
/// installed packages through `SOURCES`.
pub fn host() -> &'static BuiltinCatalogue {
    static HOST: OnceLock<BuiltinCatalogue> = OnceLock::new();
    HOST.get_or_init(super::demo::host)
}

/// Run `f` with the composed catalogue for this project: host builtins, then
/// each source in `SOURCES`, then `extra` (tests and embedders).
pub fn with_catalogue<X>(
    root: &Path,
    s: &Value,
    extra: Option<&dyn Catalogue>,
    f: impl FnOnce(&dyn Catalogue) -> X,
) -> X {
    let owned: Vec<Box<dyn Catalogue>> = SOURCES.iter().filter_map(|src| src(root, s)).collect();
    composed(&owned, extra, f)
}

fn composed<X>(
    owned: &[Box<dyn Catalogue>],
    extra: Option<&dyn Catalogue>,
    f: impl FnOnce(&dyn Catalogue) -> X,
) -> X {
    let mut layers: Vec<&dyn Catalogue> = vec![host()];
    layers.extend(owned.iter().map(|b| b.as_ref()));
    if let Some(e) = extra {
        layers.push(e);
    }
    f(&Stack(layers))
}

/// The project id `project.create` gives a `team/1` draft: its label in
/// lower case, with each run of other characters turned into one `-`.
pub fn project_id(d: &Value) -> String {
    let mut out = String::new();
    for c in txt(&d["project"]).chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let id: String = out.trim_matches('-').chars().take(96).collect();
    let id = id.trim_end_matches('-').to_owned();
    if id.is_empty() { "P".into() } else { id }
}

/// Structure-only check used by `project.validate` and `project.create`:
/// the canonical definition, without the catalogue.
pub fn resolve_draft(d: &Value) -> R {
    canonical(d).map_err(|f| f.wire())
}

pub fn handle(root: &Path, op: &str, a: &Value, s: &mut Value) -> R {
    handle_with(root, op, a, s, None)
}

/// As `handle`, with an extra catalogue composed after the host's.
pub fn handle_with(
    root: &Path,
    op: &str,
    a: &Value,
    s: &mut Value,
    extra: Option<&dyn Catalogue>,
) -> R {
    let owned: Vec<_> = SOURCES.iter().filter_map(|src| src(root, s)).collect();
    composed(&owned, extra, |cat| match op {
        "team.plan" => plan(root, a, s, cat),
        "team.run" => run(root, a, s, cat),
        "team.inspect" => crate::paging::teams::local(a, s),
        "team.compare" => compare(a, s),
        "team.rollback" => {
            let dir = root.join("projects").join(txt(&s["id"]));
            super::revise::rollback(root, &dir, s, a)
        }
        "team.fork" => super::revise::fork(s, a),
        _ => Err("PROFILE_UNAVAILABLE".into()),
    })
}

pub(super) fn wire(f: Fault) -> String {
    f.wire()
}
/// The workspace itself (no project in the request) has an empty draft.
fn has_project(s: &Value) -> bool {
    !txt(&s["id"]).is_empty() && s["draft"].as_object().is_some_and(|d| !d.is_empty())
}
pub(crate) fn require_team(s: &Value) -> R<()> {
    if !has_project(s) {
        return Err("PROJECT_REQUIRED".into());
    }
    if s["draft"]["template"] != TEMPLATE {
        return Err(wire(fault(
            "UNSUPPORTED_DRAFT",
            "/project",
            json!({"reason":"This project is not a team/1 project. Team operations need a project created from a team/1 draft.","template":s["draft"]["template"]}),
        )));
    }
    Ok(())
}
pub(super) fn state(s: &mut Value) -> &mut Value {
    let t = &mut s["team"];
    for (k, v) in [
        ("inputs", json!([])),
        ("plans", json!({})),
        ("runs", json!({})),
        ("receipts", json!({})),
        ("cache", json!({})),
        ("effects", json!({})),
        ("intents", json!({})),
        ("seq", json!(0)),
        ("next", json!(0)),
    ] {
        if t.get(k).is_none() {
            t[k] = v;
        }
    }
    t
}

/// A candidate definition: a `team/1` document, a `bc.team-successor/1`
/// change list on the effective revision, `"working"` (the project's
/// `working.json`) or the name of a revision.
pub fn candidate(root: &Path, s: &Value, d: &Value, cat: &dyn Catalogue) -> R {
    if let Some(name) = d.as_str() {
        if name == "working" {
            let file = root
                .join("projects")
                .join(txt(&s["id"]))
                .join("working.json");
            let bytes = crate::read(&file, 262144)?;
            return resolve_draft(&crate::registry::parse(&bytes)?);
        }
        let def = &s["definitions"][name];
        if def.is_null() {
            return Err("NOT_FOUND".into());
        }
        return resolve_draft(def);
    }
    if d["schema"] == "bc.team-successor/1" {
        return successor(s, d, cat);
    }
    resolve_draft(d)
}

const SUCCESSOR_PATHS: [&str; 7] = [
    "/use/range",
    "/config",
    "/optional",
    "/muted",
    "/shadow",
    "/recipe",
    "/wait/optional_ms",
];

/// Apply a `bc.team-successor/1` change list to the effective canonical
/// team (contract section 10.1), then canonicalise exactly as a human edit.
pub fn successor(s: &Value, d: &Value, cat: &dyn Catalogue) -> R {
    let stale = |path: String, why: &str| wire(fault("STALE_REV", path, json!({"reason":why})));
    let rev = txt(&s["revision"]);
    if d["base_revision"] != s["revision"] {
        return Err(stale(
            "/base_revision".into(),
            "The change list was made for another revision. Open the project and rebuild it.",
        ));
    }
    let base = &s["definitions"][rev];
    let plan = compile(base, cat, None, None).map_err(wire)?;
    if d["base_plan_digest"] != plan["plan_digest"] {
        return Err(stale(
            "/base_plan_digest".into(),
            "The effective plan changed since the change list was made.",
        ));
    }
    let mut doc = canonical(base).map_err(wire)?;
    let changes = d["change"].as_array().ok_or_else(|| {
        wire(fault(
            "UNSUPPORTED_DRAFT",
            "/change",
            json!({"reason":"change must be a list"}),
        ))
    })?;
    for (i, c) in changes.iter().enumerate() {
        let at = format!("/change/{i}");
        let nodes = doc["team"]["nodes"].as_array_mut().unwrap();
        let pos = nodes.iter().position(|n| n["id"] == c["node"]);
        match (txt(&c["op"]), pos) {
            ("add", None) => nodes.push(c["value"].clone()),
            ("add", Some(_)) => {
                return Err(wire(fault(
                    "SECOND_PRODUCER",
                    at,
                    json!({"name":c["node"]}),
                )));
            }
            ("remove", Some(p)) => {
                nodes.remove(p);
            }
            ("replace", Some(p)) => {
                let path = txt(&c["path"]);
                let wired = path
                    .strip_prefix("/in/")
                    .filter(|port| !port.is_empty() && !port.contains('/'));
                if !SUCCESSOR_PATHS.contains(&path) && wired.is_none() {
                    return Err(wire(fault(
                        "UNSUPPORTED_DRAFT",
                        format!("{at}/path"),
                        json!({"reason":"This path cannot be changed by a successor record.","allowed":SUCCESSOR_PATHS}),
                    )));
                }
                let node = &mut nodes[p];
                let current = node.pointer(path).cloned().unwrap_or(Value::Null);
                if current != c["from"] {
                    return Err(stale(
                        format!("{at}/from"),
                        "from does not match the current value.",
                    ));
                }
                match wired {
                    Some(port) if c["to"].is_null() => {
                        node["in"].as_object_mut().map(|m| m.remove(port));
                    }
                    Some(port) => node["in"][port] = c["to"].clone(),
                    None => *node.pointer_mut(path).unwrap() = c["to"].clone(),
                }
            }
            _ => {
                return Err(stale(
                    format!("{at}/node"),
                    "No node with this id in the effective revision.",
                ));
            }
        }
    }
    resolve_draft(&doc)
}

fn definition(root: &Path, a: &Value, s: &Value, cat: &dyn Catalogue) -> R<(Value, Value, bool)> {
    if let Some(d) = a.get("draft") {
        return Ok((candidate(root, s, d, cat)?, Value::Null, true));
    }
    if !has_project(s) {
        return Err("PROJECT_REQUIRED".into());
    }
    let rev = a.get("revision").unwrap_or(&s["revision"]);
    let name = rev.as_str().ok_or("NOT_FOUND")?;
    let def = &s["definitions"][name];
    if def.is_null() {
        return Err("NOT_FOUND".into());
    }
    Ok((
        resolve_draft(def)?,
        json!(name),
        name != txt(&s["revision"]),
    ))
}

/// What a muted node leaves incomplete, for an assistant to show before a run.
pub(super) fn issues(plan: &Value) -> Vec<Value> {
    let mut out = vec![];
    let mut blocked = BTreeSet::new();
    for id in plan["order"].as_array().into_iter().flatten() {
        let n = &plan["nodes"][txt(id)];
        if n["muted"] == true {
            out.push(json!({"code":"MUTED","node":id,"message":format!("{} is muted and will not be called.",txt(id))}));
            blocked.insert(txt(id).to_owned());
        } else if n["blocked_by_mute"] == true {
            out.push(json!({"code":"BLOCKED_BY_MUTE","node":id,"message":format!("{} needs a muted node and will be skipped.",txt(id))}));
            blocked.insert(txt(id).to_owned());
        }
    }
    for o in plan["outputs"].as_array().into_iter().flatten() {
        let owner = txt(&o["from"]).split('.').next().unwrap_or("");
        if blocked.contains(owner) && o["required"] == true {
            out.push(json!({"code":"OUTPUT_INCOMPLETE","output":o["name"],"node":owner,
                "message":format!("Required output {} will be incomplete while {} is muted or blocked.",txt(&o["name"]),owner)}));
        }
    }
    out
}

fn plan(root: &Path, a: &Value, s: &mut Value, cat: &dyn Catalogue) -> R {
    let discover = a.get("draft").is_none() && a.get("revision").is_none();
    // A workspace or an unrelated project can discover the local catalogue
    // without changing its own template. Always create a separate project.
    if discover && (!has_project(s) || s["draft"]["template"] != TEMPLATE) {
        return starter_answer(cat, s["draft"]["free_only"] == true);
    }
    if has_project(s) {
        require_team(s)?;
    } else if a.get("draft").is_none_or(Value::is_string) {
        return Err("PROJECT_REQUIRED".into());
    }
    let (doc, revision, _) = definition(root, a, s, cat)?;
    let p = compile(&doc, cat, a["mode"].as_str(), a["cutoff"].as_str()).map_err(wire)?;
    let mut out =
        json!({"issues":issues(&p),"revision":revision,"team_digest":p["team_digest"],"plan":p});
    if has_project(s) {
        out["next"] = json!([first_run(&doc, txt(&s["id"]))]);
        if discover {
            out["catalogue"] = available(cat, doc["free_only"] == true);
            out["starter"] = super::demo::starter();
        }
    } else {
        out["next"] = json!([create_step(&doc)]);
    }
    Ok(out)
}

/// What a team may be built from now (ruling R28): every callable node in
/// the composed catalogue (host nodes, then installed packages), with its
/// ports, types, effects, config fields and whether it is free.
pub fn offer(cat: &dyn Catalogue) -> Value {
    let mut list: Vec<Value> = cat
        .list()
        .into_iter()
        .map(|c| {
            let d = &c.descriptor;
            json!({"package":c.package,"capability":d["name"],"version":c.version,"kind":c.kind,"free":c.free,
                "entitled":c.entitled,"withdrawn":c.withdrawn,"inputs":d["inputs"],"outputs":d["outputs"],
                "effects":d["effects"],"config":d["config"]["fields"],"reasons":d["reasons"]})
        })
        .collect();
    list.sort_by(|x, y| {
        (
            txt(&x["package"]),
            txt(&x["capability"]),
            txt(&x["version"]),
        )
            .cmp(&(
                txt(&y["package"]),
                txt(&y["capability"]),
                txt(&y["version"]),
            ))
    });
    json!(list)
}

fn available(cat: &dyn Catalogue, free_only: bool) -> Value {
    let mut entries = offer(cat);
    if free_only && let Some(items) = entries.as_array_mut() {
        items.retain(|entry| entry["free"] == true);
    }
    entries
}

/// `team.plan` with no draft and no team project: the catalogue, the starter
/// draft and its compiled plan (as for any draft), and the request that
/// creates a project from it.
fn starter_answer(cat: &dyn Catalogue, free_only: bool) -> R {
    let starter = super::demo::starter();
    let p = compile(&starter, cat, None, None).map_err(wire)?;
    Ok(
        json!({"catalogue":available(cat, free_only),"starter":starter,"issues":issues(&p),"revision":null,"team_digest":p["team_digest"],
        "plan":p,"next":[create_step(&starter)]}),
    )
}

/// The request that plans a project for a team draft. `project.create`
/// itself follows from that answer, and its answer names the first run.
fn create_step(draft: &Value) -> Value {
    json!({"op":"plan.create","args":{"operation":"project.create","target":"practice-root",
        "proposed":{"root":"practice-root","draft":draft}}})
}

/// The first `team.run` of a team project: one example revision per team
/// input. A host demonstration type gets a fictional value that runs as
/// written; any other type names the value to supply (`substitute`).
pub fn first_run(draft: &Value, project: &str) -> Value {
    let at = "2026-10-01T09:00:00.000000Z";
    let mut substitute = vec![];
    let inputs: Vec<Value> = draft["team"]["inputs"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, x)| {
            let value = super::demo::example_value(txt(&x["type"]), at).unwrap_or_else(|| {
                substitute.push(json!({"path":format!("/args/inputs/{i}/value"),"from":null,
                    "why":format!("Supply a value of type {}; the program has no example for it.", txt(&x["type"]))}));
                Value::Null
            });
            json!({"schema":"bc.team-input/1","name":x["name"],"revision":format!("{}-1",txt(&x["name"])),"known_at":at,"corrects":null,"value":value})
        })
        .collect();
    let mut step = json!({"op":"team.run","project":project,"args":{"inputs":inputs}});
    if !substitute.is_empty() {
        step["substitute"] = json!(substitute);
    }
    step
}

/// Validate one `bc.team-input/1` revision against the effective team.
pub(super) fn input_revision(x: &Value, i: usize, names: &BTreeSet<String>) -> R {
    let at = format!("/args/inputs/{i}");
    let bad = |field: &str, why: &str| {
        wire(fault(
            "UNSUPPORTED_DRAFT",
            format!("{at}/{field}"),
            json!({"reason":why}),
        ))
    };
    let o = x
        .as_object()
        .ok_or_else(|| bad("", "An input revision is an object."))?;
    if let Some(k) = o.keys().find(|k| {
        !matches!(
            k.as_str(),
            "schema" | "name" | "revision" | "known_at" | "value" | "corrects"
        )
    }) {
        return Err(bad(k, "Unknown field in an input revision."));
    }
    if x["schema"] != "bc.team-input/1" {
        return Err(bad("schema", "schema must be bc.team-input/1."));
    }
    let name = txt(&x["name"]);
    if !names.contains(name) {
        return Err(wire(fault(
            "DANGLING_INPUT",
            format!("{at}/name"),
            json!({"consumer":"team","source":format!("input:{name}"),"reason":"No team input has this name."}),
        )));
    }
    if !crate::registry::valid_id(txt(&x["revision"])) || x["revision"] == "override" {
        return Err(bad("revision", "revision must be an id."));
    }
    if !crate::registry::valid_time(txt(&x["known_at"])) {
        return Err(bad("known_at", "known_at must be a Core time."));
    }
    if x.get("value").is_none() {
        return Err(bad("value", "value is required."));
    }
    if !x["corrects"].is_null() && !crate::registry::valid_id(txt(&x["corrects"])) {
        return Err(bad(
            "corrects",
            "corrects names an earlier revision id or is null.",
        ));
    }
    Ok(
        json!({"schema":"bc.team-input/1","name":name,"revision":x["revision"],"known_at":x["known_at"],"value":x["value"],"corrects":x["corrects"]}),
    )
}

/// Append revisions to the project's input log. The same revision again is
/// a no-op; the same revision id with other content is an identity conflict.
fn append_inputs(t: &mut Value, list: &[Value], names: &BTreeSet<String>) -> R<usize> {
    let mut added = 0;
    for (i, x) in list.iter().enumerate() {
        let x = input_revision(x, i, names)?;
        let log = t["inputs"].as_array_mut().unwrap();
        match log
            .iter()
            .find(|y| y["name"] == x["name"] && y["revision"] == x["revision"])
        {
            Some(y) if *y == x => {}
            Some(_) => {
                return Err(wire(fault(
                    "IDENTITY_CONFLICT",
                    format!("/args/inputs/{i}/revision"),
                    json!({"reason":"This revision id already holds different content. Use a new revision id; a correction names the earlier one in corrects."}),
                )));
            }
            None => {
                // A correction may arrive before the revision it corrects:
                // arrival order never matters (contract 5.5).
                log.push(x);
                added += 1;
            }
        }
    }
    Ok(added)
}

pub(super) fn log(t: &Value) -> Vec<Value> {
    t["inputs"].as_array().cloned().unwrap_or_default()
}

/// Rebuild a run's exact inputs from the log and its recorded overrides.
pub(crate) fn recorded_inputs(t: &Value, run: &Value) -> R<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    for used in run["inputs"].as_array().into_iter().flatten() {
        let name = txt(&used["name"]).to_owned();
        if used["revision"] == "override" {
            let v = &run["overrides"][&name];
            out.insert(
                name,
                json!({"revision":"override","known_at":run["cutoff"],"value":v,"corrects":null}),
            );
            continue;
        }
        let x = t["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x["name"] == name && x["revision"] == used["revision"])
            .ok_or("INTEGRITY")?;
        if dg(&x["value"]) != txt(&used["digest"]) {
            return Err("INTEGRITY".into());
        }
        out.insert(name, json!({"revision":x["revision"],"known_at":x["known_at"],"value":x["value"],"corrects":x["corrects"]}));
    }
    Ok(out)
}

fn cache(t: &Value) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (key, d) in t["cache"].as_object().into_iter().flatten() {
        let r = &t["receipts"][txt(d)];
        if !r.is_null() {
            out.insert(
                key.clone(),
                json!({"run":r["run"],"node":r["node"],"digest":r["digest"],"values":r["values"],
                "status":r["status"],"reasons":r["reasons"],"unknowns":r["unknowns"]}),
            );
        }
    }
    out
}

fn ledger(t: &Value) -> BTreeMap<String, String> {
    t["effects"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), txt(&v["fingerprint"]).to_owned()))
        .collect()
}

fn suppresses(mode: &str) -> bool {
    matches!(mode, "replay" | "what_if" | "shadow")
}

/// The same node may only read its own state under the same pinned code,
/// settings and wiring. A shadow can inspect a snapshot but never advance it.
fn state_scope(node: &Value) -> String {
    dg(&json!([node["pin"], node["config_digest"], node["inputs"]]))
}

fn prior_states(t: &Value, p: &Value, at: &str) -> Value {
    let mut prior = Map::new();
    if p["cutoff"].is_null() {
        for (id, node) in p["nodes"].as_object().into_iter().flatten() {
            let prev = &t["node_states"][id];
            if node["muted"] != true
                && prev["scope"] == state_scope(node)
                && txt(&prev["known_at"]) <= at
            {
                prior.insert(id.clone(), prev.clone());
            }
        }
    }
    Value::Object(prior)
}

// A paused or interrupted worker still owns its graph and pending records.
fn worker_owns_log(s: &Value) -> bool {
    matches!(
        txt(&s["state"]),
        "Starting" | "Running" | "Paused" | "Held" | "Interrupted"
    ) || s["pending"].as_object().is_some_and(|p| !p.is_empty())
}

pub(super) struct Computed {
    plan: Value,
    out: engine::Outcome,
    extra: Value,
    added: Vec<Value>,
}

impl Computed {
    pub(super) fn commit(self, root: &Path, s: &mut Value) -> R {
        state(s)["inputs"]
            .as_array_mut()
            .ok_or("INTEGRITY")?
            .extend(self.added);
        persist(root, s, &self.plan, self.out, self.extra, None)
    }
}

pub(super) fn watch(
    root: &Path,
    a: &Value,
    s: &mut Value,
    cancel: &std::sync::atomic::AtomicBool,
) -> R<Computed> {
    require_team(s)?;
    let owned: Vec<_> = SOURCES.iter().filter_map(|src| src(root, s)).collect();
    composed(&owned, None, |cat| compute(root, a, s, cat, Some(cancel)))
}

fn run(root: &Path, a: &Value, s: &mut Value, cat: &dyn Catalogue) -> R {
    require_team(s)?;
    let project = txt(&s["id"]).to_owned();
    if let Some(prior) = a.get("resume") {
        return resume(root, s, txt(prior), a, cat, &project);
    }
    if let Some(prior) = a.get("of") {
        return replay_of(root, s, txt(prior), a, cat, &project);
    }
    compute(root, a, s, cat, None)?.commit(root, s)
}

fn compute(
    root: &Path,
    a: &Value,
    s: &mut Value,
    cat: &dyn Catalogue,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> R<Computed> {
    let worker = cancel.is_some();
    let project = txt(&s["id"]).to_owned();
    let (doc, revision, candidate_def) = definition(root, a, s, cat)?;
    let effective = canonical(&s["definitions"][txt(&s["revision"])]).map_err(wire)?;
    let mode = a["mode"]
        .as_str()
        .unwrap_or(txt(&doc["team"]["mode"]))
        .to_owned();
    // An earlier revision, an unapplied draft or caller overrides make the
    // run hypothetical: it is recorded, but never the project's answer.
    let hypothetical = candidate_def || mode == "what_if";
    if candidate_def && !suppresses(&mode) {
        return Err(wire(fault(
            "FORBIDDEN",
            "/args/mode",
            json!({"reason":"An earlier revision or an unapplied draft runs only in replay, what_if or shadow mode, so it can cause no effect.","mode":mode}),
        )));
    }
    if a.get("overrides").is_some() && mode != "what_if" {
        return Err(wire(fault(
            "FORBIDDEN",
            "/args/overrides",
            json!({"reason":"overrides are allowed only in what_if mode.","mode":mode}),
        )));
    }
    if !worker && mode == "watch" {
        return Err(wire(fault(
            "FORBIDDEN",
            "/args/mode",
            json!({"reason":"watch runs one team run per new input revision through run.start. Use once, replay, what_if, observe or shadow here."}),
        )));
    }
    if !worker
        && (matches!(mode.as_str(), "once" | "observe") || a.get("inputs").is_some())
        && worker_owns_log(s)
    {
        return Err("BUSY".into());
    }
    let p = compile(&doc, cat, Some(&mode), a["cutoff"].as_str()).map_err(wire)?;
    if let Some(expected) = a.get("plan")
        && *expected != p["plan_digest"]
    {
        return Err(wire(fault(
            "PLAN_MISMATCH",
            "/args/plan",
            json!({"reason":"The plan compiled now differs from the plan you previewed. Run team.plan again.","expected":expected,"actual":p["plan_digest"]}),
        )));
    }
    // Inline revisions join the project's input log before selection. Names
    // come from the effective team and the team that runs.
    let mut names: BTreeSet<String> = BTreeSet::new();
    for d in [&effective, &doc] {
        for i in d["team"]["inputs"].as_array().into_iter().flatten() {
            names.insert(txt(&i["name"]).to_owned());
        }
    }
    let t = state(s);
    let start = t["inputs"].as_array().ok_or("INTEGRITY")?.len();
    if let Some(list) = a.get("inputs") {
        append_inputs(t, list.as_array().ok_or("INVALID_FIELD")?, &names)?;
    }
    let cutoff = p["cutoff"].as_str().map(str::to_owned);
    // The log also contains inputs left by earlier revisions and other
    // candidates. Only this plan's declared inputs determine its clock.
    let declared: BTreeSet<&str> = p["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| txt(&i["name"]))
        .collect();
    let relevant: Vec<_> = t["inputs"]
        .as_array()
        .ok_or("INTEGRITY")?
        .iter()
        .filter(|x| declared.contains(txt(&x["name"])))
        .collect();
    let mut inputs = engine::select_refs(relevant.iter().copied(), cutoff.as_deref());
    let mut overrides = Value::Null;
    if let Some(o) = a.get("overrides") {
        let m = o.as_object().ok_or("INVALID_FIELD")?;
        for (name, v) in m {
            if !p["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["name"] == *name)
            {
                return Err(wire(fault(
                    "DANGLING_INPUT",
                    format!("/args/overrides/{name}"),
                    json!({"consumer":"team","source":format!("input:{name}"),"reason":"No team input has this name."}),
                )));
            }
            inputs.insert(
                name.clone(),
                json!({"revision":"override","known_at":cutoff,"value":v,"corrects":null}),
            );
        }
        overrides = o.clone();
    }
    let mut later: Vec<Value> = match &cutoff {
        Some(c) => relevant
            .iter()
            .filter(|x| txt(&x["known_at"]) > c.as_str())
            .map(|x| json!({"name":x["name"],"revision":x["revision"],"known_at":x["known_at"],"corrects":x["corrects"]}))
            .collect(),
        None => vec![],
    };
    later.sort_by_cached_key(|x| {
        (
            txt(&x["known_at"]).to_owned(),
            txt(&x["name"]).to_owned(),
            txt(&x["revision"]).to_owned(),
        )
    });
    // A cutoff bounds eligibility and remains distinct from the latest
    // eligible knowledge time. No call is stamped with the host's clock.
    let logical_at = inputs
        .values()
        .map(|v| txt(&v["known_at"]))
        .max()
        .or(cutoff.as_deref())
        .unwrap_or("1970-01-01T00:00:00.000000Z")
        .to_owned();
    let event_seq = relevant
        .iter()
        .filter(|x| txt(&x["known_at"]) <= logical_at.as_str())
        .count() as u64;
    let prior = prior_states(t, &p, &logical_at);
    let id = format!("tr-{}", t["next"].as_u64().unwrap_or(0) + 1);
    let r = Run {
        project: project.clone(),
        run: id.clone(),
        plan: &p,
        inputs,
        logical_at,
        event_seq,
        sequence: t["seq"].as_u64().unwrap_or(0),
        committed: BTreeMap::new(),
        cache: cache(t),
        cancel_after: a["stop_after"].as_u64().map(|n| n as usize),
        cancel,
        suppress_effects: suppresses(&mode),
        review_effects: mode == "observe",
        ledger: if suppresses(&mode) {
            BTreeMap::new()
        } else {
            ledger(t)
        },
    };
    let out = engine::execute_with_state(r, cat, &Timing::Measured, prior);
    if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::SeqCst)) {
        return Err("RUN_INTERRUPTED".into());
    }
    let added = t["inputs"].as_array_mut().unwrap().split_off(start);
    let mut extra = json!({"revision":revision.as_str().map_or(s["revision"].clone(), |r| json!(r)),"hypothetical":hypothetical,
        "candidate_digest":if candidate_def {doc["team_digest"].clone()} else {Value::Null},
        "of":null,"resumed_from":null,"overrides":overrides,"later":later});
    if worker {
        extra["worker"] = json!({"run":s["run"],"generation":s["generation"],"revision":s["revision"],
            "triggers":a["inputs"].as_array().into_iter().flatten()
                .map(|x|json!({"name":x["name"],"revision":x["revision"],"corrects":x["corrects"]})).collect::<Vec<_>>()});
    }
    Ok(Computed {
        plan: p,
        out,
        extra,
        added,
    })
}

/// Continue a cancelled run from its checkpoint without calling committed nodes.
fn resume(
    root: &Path,
    s: &mut Value,
    prior: &str,
    a: &Value,
    cat: &dyn Catalogue,
    project: &str,
) -> R {
    if a.as_object().is_some_and(|o| {
        o.keys()
            .any(|k| !matches!(k.as_str(), "resume" | "stop_after"))
    }) {
        return Err(wire(fault(
            "UNSUPPORTED_DRAFT",
            "/args",
            json!({"reason":"resume takes only the run id (and stop_after). The run continues with its own plan, inputs and mode."}),
        )));
    }
    if worker_owns_log(s)
        && matches!(
            txt(&s["team"]["runs"][prior]["mode"]),
            "once" | "observe" | "watch"
        )
    {
        return Err("BUSY".into());
    }
    let t = state(s);
    let old = t["runs"][prior].clone();
    if old.is_null() {
        return Err("NOT_FOUND".into());
    }
    if old["status"] != "cancelled" {
        return Err(wire(fault(
            "JOB_TERMINAL",
            "/args/resume",
            json!({"reason":"Only a cancelled run can be resumed.","status":old["status"]}),
        )));
    }
    let p = t["plans"][txt(&old["plan_digest"])].clone();
    // A later state commit can have the very same event time as this
    // checkpoint. Compare its source receipt as well as the state value,
    // before executing or delivering anything from an outdated checkpoint.
    if matches!(txt(&old["mode"]), "once" | "watch") {
        for (id, node) in p["nodes"].as_object().into_iter().flatten() {
            if node["muted"] == true || node["shadow"] == true {
                continue;
            }
            let now = &t["node_states"][id];
            let then = &old["prior_states"][id];
            if (then.is_object() || now["scope"] == state_scope(node)) && now != then {
                return Err(wire(fault(
                    "STALE_REV",
                    "/args/resume",
                    json!({
                        "node":id, "reason":"The node state changed after this checkpoint. Start a new run to use the committed state."
                    }),
                )));
            }
        }
    }
    let mut committed = BTreeMap::new();
    for d in old["receipts"].as_array().into_iter().flatten() {
        let rc = t["receipts"][txt(d)].clone();
        committed.insert(txt(&rc["node"]).to_owned(), rc);
    }
    let mode = txt(&old["mode"]).to_owned();
    let id = format!("tr-{}", t["next"].as_u64().unwrap_or(0) + 1);
    let r = Run {
        project: project.into(),
        run: id,
        plan: &p,
        inputs: recorded_inputs(t, &old)?,
        logical_at: txt(&old["logical_at"]).into(),
        event_seq: old["event_seq"].as_u64().unwrap_or(0),
        sequence: t["seq"].as_u64().unwrap_or(0),
        committed,
        cache: cache(t),
        cancel_after: a["stop_after"].as_u64().map(|n| n as usize),
        cancel: None,
        suppress_effects: suppresses(&mode),
        review_effects: mode == "observe",
        ledger: if suppresses(&mode) {
            BTreeMap::new()
        } else {
            ledger(t)
        },
    };
    let out = engine::execute_with_state(r, cat, &Timing::Measured, old["prior_states"].clone());
    let extra = json!({"revision":old["revision"],"hypothetical":old["hypothetical"],"candidate_digest":old["candidate_digest"],
        "of":null,"resumed_from":prior,"overrides":old["overrides"],"later":old["later"]});
    persist(root, s, &p, out, extra, None)
}

/// Re-execute an earlier run with its exact plan, input revisions, overrides
/// and recorded call costs, calling every node again (no cache), and say
/// whether every output and receipt content digest is reproduced.
fn replay_of(
    root: &Path,
    s: &mut Value,
    prior: &str,
    a: &Value,
    cat: &dyn Catalogue,
    project: &str,
) -> R {
    if a.as_object()
        .is_some_and(|o| o.keys().any(|k| !matches!(k.as_str(), "of" | "mode")))
        || a.get("mode").is_some_and(|m| m != "replay")
    {
        return Err(wire(fault(
            "UNSUPPORTED_DRAFT",
            "/args",
            json!({"reason":"of takes only the run id and mode replay. The replay uses the run's own plan, inputs and cutoff."}),
        )));
    }
    let t = state(s);
    let old = t["runs"][prior].clone();
    if old.is_null() {
        return Err("NOT_FOUND".into());
    }
    let p = t["plans"][txt(&old["plan_digest"])].clone();
    let before: Vec<Value> = old["receipts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| t["receipts"][txt(d)].clone())
        .collect();
    // Recorded logical cost per (node, attempt). A timed-out attempt is
    // replayed one millisecond over its limit, so it times out again.
    let mut costs: BTreeMap<(String, u32), u64> = BTreeMap::new();
    for rc in &before {
        for at in rc["attempts"].as_array().into_iter().flatten() {
            let span = at["clock_end_ms"]
                .as_u64()
                .unwrap_or(0)
                .saturating_sub(at["clock_start_ms"].as_u64().unwrap_or(0));
            let c = if at["outcome"] == "timeout" {
                span + 1
            } else {
                span
            };
            costs.insert(
                (
                    txt(&rc["node"]).to_owned(),
                    at["attempt"].as_u64().unwrap_or(1) as u32,
                ),
                c,
            );
        }
    }
    let cost = move |node: &str, attempt: u32| {
        costs.get(&(node.to_owned(), attempt)).copied().unwrap_or(0)
    };
    let id = format!("tr-{}", t["next"].as_u64().unwrap_or(0) + 1);
    let r = Run {
        project: project.into(),
        run: id,
        plan: &p,
        inputs: recorded_inputs(t, &old)?,
        logical_at: txt(&old["logical_at"]).into(),
        event_seq: old["event_seq"].as_u64().unwrap_or(0),
        sequence: t["seq"].as_u64().unwrap_or(0),
        committed: BTreeMap::new(),
        cache: BTreeMap::new(),
        cancel_after: None,
        cancel: None,
        suppress_effects: true,
        review_effects: false,
        ledger: BTreeMap::new(),
    };
    let out =
        engine::execute_with_state(r, cat, &Timing::Virtual(&cost), old["prior_states"].clone());
    let mut differences = vec![];
    for b in &before {
        let node = txt(&b["node"]);
        match out.receipts.iter().find(|x| x["node"] == node) {
            Some(x) if x["content_digest"] == b["content_digest"] => {}
            Some(x) => {
                let fields: Vec<&str> = [
                    "input_hash",
                    "pin",
                    "status",
                    "output_digest",
                    "reasons",
                    "unknowns",
                    "absent",
                    "missing",
                    "late",
                    "clock_start_ms",
                    "clock_end_ms",
                    "review_taint",
                    "detail",
                    "state",
                    "prior_state_digest",
                ]
                .into_iter()
                .filter(|k| x[*k] != b[*k])
                .collect();
                differences.push(json!({"node":node,"fields":fields,"before":b["content_digest"],"after":x["content_digest"]}));
            }
            None => differences.push(
                json!({"node":node,"fields":["missing"],"before":b["content_digest"],"after":null}),
            ),
        }
    }
    let same_outputs = old["outputs_digest"] == out.run["outputs_digest"];
    let reproduced = differences.is_empty() && same_outputs && old["status"] == out.run["status"];
    let extra = json!({"revision":old["revision"],"hypothetical":old["hypothetical"],"candidate_digest":old["candidate_digest"],
        "of":prior,"resumed_from":null,"overrides":old["overrides"],"later":old["later"]});
    let check =
        json!({"reproduced":reproduced,"differences":differences,"outputs_same":same_outputs});
    persist(root, s, &p, out, extra, Some(check))
}

fn persist(
    root: &Path,
    s: &mut Value,
    p: &Value,
    out: engine::Outcome,
    extra: Value,
    check: Option<Value>,
) -> R {
    let dir = root.join("projects").join(txt(&s["id"]));
    let t = state(s);
    let pd = txt(&p["plan_digest"]).to_owned();
    if t["plans"].get(&pd).is_none() {
        t["plans"][&pd] = p.clone();
    }
    for rc in &out.receipts {
        let d = txt(&rc["digest"]).to_owned();
        if t["receipts"].get(&d).is_none() {
            t["receipts"][&d] = rc.clone();
        }
        if rc["outcome"] == "called" && !rc["values"].is_null() && rc["cache_key"].is_string() {
            t["cache"][txt(&rc["cache_key"])] = json!(d);
        }
    }
    let mut run = out.run;
    for (k, v) in extra.as_object().unwrap() {
        run[k] = v.clone();
    }
    // The append-only log can grow even at the same known_at. A replay or
    // resume must retain its ancestor's boundary, never take a fresh one.
    let parent = run["of"].as_str().or_else(|| run["resumed_from"].as_str());
    run["input_log_len"] = match parent {
        Some(id) => t["runs"][id]["input_log_len"].clone(),
        None => json!(t["inputs"].as_array().map_or(0, Vec::len)),
    };
    run["contents"] = json!(
        out.receipts
            .iter()
            .map(|r| r["content_digest"].clone())
            .collect::<Vec<_>>()
    );
    if let Some(c) = &check {
        run["reproduced"] = c["reproduced"].clone();
    }
    let id = txt(&run["run"]).to_owned();
    if run["of"].is_null()
        && run["hypothetical"] != true
        && run["status"] == "complete"
        && matches!(txt(&run["mode"]), "once" | "watch")
    {
        for rc in &out.receipts {
            if rc["shadow"] == true || rc["status"] != "ok" || rc.get("state").is_none() {
                continue;
            }
            let name = txt(&rc["node"]);
            let saved = &t["node_states"][name];
            if txt(&saved["known_at"]) > txt(&run["logical_at"]) {
                continue;
            }
            t["node_states"][name] = json!({"scope":state_scope(&p["nodes"][name]),
                "state":rc["state"],"known_at":run["logical_at"],"receipt":rc["digest"]});
        }
    }
    // The ledger holds only intents that can be delivered: `intended` and
    // `awaiting_review`. Suppressed intents stay with their run.
    for i in &out.intents {
        let key = txt(&i["intent"]).to_owned();
        if matches!(txt(&i["state"]), "intended" | "awaiting_review")
            && t["effects"].get(&key).is_none()
        {
            let mut x = i.clone();
            x.as_object_mut().unwrap().remove("duplicate");
            t["effects"][&key] = x;
        }
    }
    // Deliver what this run intends, journal first (section 5.4). A
    // duplicate of an earlier intent that is still undelivered is retried
    // here too, after the same lookup; `unknown` waits for output.reconcile.
    let ids: Vec<String> = out
        .intents
        .iter()
        .filter(|i| i["state"] == "intended")
        .map(|i| txt(&i["intent"]).to_owned())
        .collect();
    let worker = run["worker"].is_object();
    if !worker {
        effects::deliver_all(&dir, t, &ids);
    }
    t["intents"][&id] = json!(out.intents);
    t["seq"] = run["commit"]["to"].clone();
    t["next"] = json!(t["next"].as_u64().unwrap_or(0) + 1);
    t["runs"][&id] = run.clone();
    if worker {
        s["worker"]["delivery"] = json!(ids);
    }
    // The evidence chain (ruling R7): inputs, receipts, intents, then the run.
    let chain = super::record::place_run(s, &id);
    s["team"]["runs"][&id]["chain"] = chain;
    let mut next = vec![json!({"op":"team.inspect","args":{"run":id,"part":"receipts"}})];
    if run["status"] == "cancelled" {
        next.insert(0, json!({"op":"team.run","args":{"resume":id}}));
    }
    let outputs: Map<String, Value> = run["outputs"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| {
            (
                k.clone(),
                json!({"value":v["value"],"digest":v["digest"],"status":v["status"]}),
            )
        })
        .collect();
    let mut reply = json!({"run":id,"status":run["status"],"mode":run["mode"],"cutoff":run["cutoff"],"revision":run["revision"],
        "hypothetical":run["hypothetical"],"outputs":outputs,"missing":run["missing"],"retry_scope":run["retry_scope"],
        "plan_digest":run["plan_digest"],"outputs_digest":run["outputs_digest"],"receipts":run["receipts"].as_array().map_or(0, Vec::len),
        "effects":run["effects"],"checkpoint":run["checkpoint"],"later":run["later"],"next":next});
    if let Some(c) = check {
        for (k, v) in c.as_object().unwrap() {
            reply[k] = v.clone();
        }
    }
    Ok(reply)
}

/// Treat only exact run-clock echoes as stamps. An observation, deadline,
/// source time, status, free text or changed judgment remains a difference.
/// A historical cutoff is an explicit request, not the team's input clock.
fn stamp_only(before: &Value, after: &Value, c: &Value, d: &Value) -> bool {
    fn matches_clock(a: &Value, b: &Value, c: &Value, d: &Value) -> bool {
        if a == b {
            return true;
        }
        match (a, b) {
            (Value::Object(a), Value::Object(b)) if a.len() == b.len() => a.iter().all(|(k, x)| {
                let Some(y) = b.get(k) else { return false };
                let clock = k == "logical_at"
                    || k == "evaluated_at"
                    || (k == "cutoff" && c["cutoff"].is_null() && d["cutoff"].is_null());
                (clock && *x == c["logical_at"] && *y == d["logical_at"])
                    || matches_clock(x, y, c, d)
            }),
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                a.iter().zip(b).all(|(x, y)| matches_clock(x, y, c, d))
            }
            _ => false,
        }
    }
    before != after && c["logical_at"] != d["logical_at"] && matches_clock(before, after, c, d)
}

/// Node-by-node comparison of two runs in the control's plan order, naming
/// the cause of each difference (contract 5.6).
fn compare(a: &Value, s: &mut Value) -> R {
    require_team(s)?;
    let t = state(s).clone();
    let get = |k: &str| -> R<Value> {
        let r = &t["runs"][txt(&a[k])];
        if r.is_null() {
            Err("NOT_FOUND".into())
        } else {
            Ok(r.clone())
        }
    };
    let (c, d) = (get("control")?, get("candidate")?);
    let by_node = |r: &Value| -> BTreeMap<String, Value> {
        r["receipts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| {
                let rc = t["receipts"][txt(x)].clone();
                (txt(&rc["node"]).to_owned(), rc)
            })
            .collect()
    };
    let (rc, rd) = (by_node(&c), by_node(&d));
    let pc = &t["plans"][txt(&c["plan_digest"])];
    let pd = &t["plans"][txt(&d["plan_digest"])];
    let mut order: Vec<String> = pc["order"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| txt(x).to_owned())
        .collect();
    for x in pd["order"].as_array().into_iter().flatten() {
        if !order.iter().any(|y| y == txt(x)) {
            order.push(txt(x).to_owned());
        }
    }
    let mut same = vec![];
    let mut nodes = vec![];
    let mut explained = vec![];
    let mut first = Value::Null;
    let mut node_stamps = 0;
    let mut output_stamps = 0;
    for id in &order {
        let (x, y) = (rc.get(id), rd.get(id));
        let (nc, nd) = (&pc["nodes"][id], &pd["nodes"][id]);
        let mut causes = vec![];
        if nc.is_null() || nd.is_null() {
            causes.push(json!({"cause":if nc.is_null(){"node-added"}else{"node-removed"}}));
        } else {
            if nc["pin"] != nd["pin"] {
                causes.push(
                    json!({"cause":"pin","before":nc["pin"]["version"],"after":nd["pin"]["version"],
                    "artifact_changed":nc["pin"]["artifact_digest"]!=nd["pin"]["artifact_digest"]}),
                );
            }
            if nc["config_digest"] != nd["config_digest"] {
                causes.push(json!({"cause":"config","before":nc["config"],"after":nd["config"]}));
            }
            if nc["inputs"] != nd["inputs"] {
                causes.push(json!({"cause":"wiring","before":nc["inputs"],"after":nd["inputs"]}));
            }
            for flag in ["muted", "optional", "shadow"] {
                if nc[flag] != nd[flag] {
                    causes.push(json!({"cause":flag,"before":nc[flag],"after":nd[flag]}));
                }
            }
            if let (Some(x), Some(y)) = (x, y) {
                if x["absent"] != y["absent"] {
                    causes.push(json!({"cause":"fan-in","before":x["absent"],"after":y["absent"]}));
                }
                if x["input_hash"] != y["input_hash"] && causes.is_empty() {
                    causes.push(json!({"cause":"upstream-or-input","detail":"The node was called with different inputs."}));
                }
            }
        }
        let differs = match (x, y) {
            (Some(x), Some(y)) => {
                x["output_digest"] != y["output_digest"] || x["status"] != y["status"]
            }
            _ => true,
        };
        if !differs {
            same.push(json!(id));
            continue;
        }
        let stamp = match (x, y) {
            (Some(x), Some(y)) => {
                x["status"] == y["status"]
                    && x["review_taint"] == y["review_taint"]
                    && x["absent"] == y["absent"]
                    && x["unknowns"] == y["unknowns"]
                    && stamp_only(&x["values"], &y["values"], &c, &d)
            }
            _ => false,
        };
        if stamp {
            node_stamps += 1;
            causes.retain(|cause| cause["cause"] != "upstream-or-input");
            causes.push(json!({"cause":"logical-time-only","before":c["logical_at"],"after":d["logical_at"]}));
        }
        let entry = json!({"node":id,"stamp_only":stamp,"before":x.map(|r|json!({"status":r["status"],"output_digest":r["output_digest"],"outcome":r["outcome"]})),
            "after":y.map(|r|json!({"status":r["status"],"output_digest":r["output_digest"],"outcome":r["outcome"]})),"causes":causes});
        if !stamp && first.is_null() {
            first = entry.clone();
        }
        if !entry["causes"].as_array().unwrap().is_empty() {
            explained.push(json!({"node":id,"causes":entry["causes"]}));
        }
        nodes.push(entry);
    }
    // Run-level causes: cutoff, input revisions, overrides.
    let mut run_causes = vec![];
    if c["cutoff"] != d["cutoff"] {
        run_causes.push(json!({"cause":"cutoff","before":c["cutoff"],"after":d["cutoff"]}));
    }
    let used = |r: &Value| -> BTreeMap<String, Value> {
        r["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| (txt(&x["name"]).to_owned(), x.clone()))
            .collect()
    };
    let (uc, ud) = (used(&c), used(&d));
    for name in uc.keys().chain(ud.keys()).collect::<BTreeSet<_>>() {
        let (x, y) = (uc.get(name), ud.get(name));
        if x != y {
            run_causes.push(json!({"cause":"input-revision","input":name,"before":x.map(|v|v["revision"].clone()),"after":y.map(|v|v["revision"].clone())}));
        }
    }
    if c["overrides"] != d["overrides"] {
        run_causes
            .push(json!({"cause":"overrides","before":c["overrides"],"after":d["overrides"]}));
    }
    let mut changes = vec![];
    let names: BTreeSet<&String> = c["outputs"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k)
        .chain(
            d["outputs"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(k, _)| k),
        )
        .collect();
    for name in names {
        let (x, y) = (&c["outputs"][name], &d["outputs"][name]);
        if x["digest"] != y["digest"] || x["status"] != y["status"] {
            let stamp = x["status"] == y["status"] && stamp_only(&x["value"], &y["value"], &c, &d);
            if stamp {
                output_stamps += 1;
            }
            changes.push(json!({"output":name,"stamp_only":stamp,"before":{"value":x["value"],"digest":x["digest"],"status":x["status"]},
                "after":{"value":y["value"],"digest":y["digest"],"status":y["status"]}}));
        }
    }
    Ok(
        json!({"control":a["control"],"candidate":a["candidate"],"first":first,"changes":changes,"nodes":nodes,"same":same,
        "explained":explained,"run_causes":run_causes,"status":{"control":c["status"],"candidate":d["status"]},
        "denominators":{"nodes_compared":order.len(),"nodes_same":same.len(),"nodes_different":nodes.len(),"outputs_different":changes.len(),
            "nodes_stamp_only":node_stamps,"outputs_stamp_only":output_stamps,
            "nodes_non_stamp":nodes.len()-node_stamps,"outputs_non_stamp":changes.len()-output_stamps}}),
    )
}

/// `system.describe` for the team operations (ruling R28): an example that
/// succeeds as written in a bootstrapped home after the starter journey
/// (`team.plan` with no draft, `plan.create`, `project.create`), and for
/// each value that depends on an earlier answer, `substitute`: where it
/// goes (`path` in the example), which answer gives it (`from.op`,
/// `from.pointer` into that whole reply) and why.
pub fn describe(op: &str, d: &mut Value) {
    let project = super::demo::starter();
    let id = project_id(&project);
    let from = |op: &str, pointer: &str| json!({"op":op,"pointer":pointer});
    let the_project = json!({"path":"/project","from":from("project.create","/result/project"),
        "why":"The team project. team.plan with no draft answers a starter draft and the request that creates a project from it."});
    let the_run = |path: &str| json!({"path":path,"from":from("team.run","/result/run"),"why":"A run of this project, as team.run answered it."});
    let (example, substitute) = match op {
        "team.plan" => (
            json!({"api":1,"op":"team.plan","args":{},"request_id":"req-1"}),
            json!([]),
        ),
        "team.run" => {
            let step = first_run(&project, &id);
            (
                json!({"api":1,"op":"team.run","project":id,"args":step["args"],"request_id":"req-1","key":"first-run-1"}),
                json!([the_project]),
            )
        }
        "team.inspect" => (
            json!({"api":1,"op":"team.inspect","project":id,"args":{"run":"tr-1","part":"receipts"},"request_id":"req-1"}),
            json!([the_project, the_run("/args/run")]),
        ),
        "team.compare" => {
            let mut candidate = the_run("/args/candidate");
            candidate["why"] = json!(
                "A second run to compare with the control. Naming the same run twice compares it with itself; team.run with of replays a run to give a second one."
            );
            (
                json!({"api":1,"op":"team.compare","project":id,"args":{"control":"tr-1","candidate":"tr-1"},"request_id":"req-1","key":"compare-1"}),
                json!([the_project, the_run("/args/control"), candidate]),
            )
        }
        _ => return,
    };
    d["examples"] = json!([example]);
    d["substitute"] = substitute;
}
