//! Changing a team without rewiring a running one (contract sections 5.6
//! and 10): `project.diff`, `project.apply` and `project.revert` on a
//! `team/1` project, `team.rollback` and `team.fork`.
//!
//! Every change makes a new revision. Before anything is written the new
//! definition is compiled against the project's composed catalogue, so a
//! change that would break wiring is refused with the compile fault and
//! nothing changes. Earlier revisions, runs, receipts and effects are never
//! touched. Each revision's origin is kept in `team.revisions`.
use super::api::{
    candidate, issues, log, require_team, resolve_draft, state, wire, with_catalogue,
};
use super::{canonical, compile, fault, semantic_diff, txt};
use serde_json::{Value, json};
use std::path::Path;

type R<X = Value> = Result<X, String>;

/// Compile `next` against this project's catalogue: the plan, or the fault.
fn compiles(root: &Path, s: &Value, next: &Value) -> R<Value> {
    with_catalogue(root, s, None, |cat| {
        compile(next, cat, None, None).map_err(wire)
    })
}

/// Resolve a candidate in any accepted form against this project.
fn resolve(root: &Path, s: &Value, d: &Value) -> R {
    with_catalogue(root, s, None, |cat| candidate(root, s, d, cat))
}

fn working(dir: &Path) -> R<Vec<u8>> {
    crate::read(&dir.join("working.json"), 262144)
}

/// `project.diff`, `project.apply` and `project.revert` for a team project.
/// The candidate may be a whole `team/1` document, a `bc.team-successor/1`
/// change list, `"working"` or a revision name. `changes` is the semantic
/// diff; `project.diff` also lists `risks`: what the candidate leaves muted
/// or incomplete, or the compile fault that stops it.
pub fn definition(root: &Path, dir: &Path, s: &mut Value, a: &Value, op: &str) -> R {
    let base = txt(if op == "project.revert" {
        &a["prior"]
    } else {
        &a["base"]
    })
    .to_owned();
    if s["definitions"][&base].is_null() {
        return Err("STALE_REV".into());
    }
    let original = canonical(if op == "project.revert" {
        &s["draft"]
    } else {
        &s["definitions"][&base]
    })
    .map_err(wire)?;
    let given = match op {
        "project.diff" => a["candidate"].clone(),
        "project.revert" => json!(base),
        _ => a["draft"].clone(),
    };
    let next = resolve(root, s, &given)?;
    let changes = semantic_diff(&original, &next);
    let work = working(dir)?;
    if op == "project.diff" {
        let risks = match compiles(root, s, &next) {
            Ok(p) => issues(&p),
            Err(e) => {
                let (code, extra) = super::split(&e);
                vec![
                    json!({"code":code,"path":extra.as_ref().map(|x| x["path"].clone()),"message":extra.map(|x| x["message"].clone())}),
                ]
            }
        };
        return Ok(
            json!({"changes":changes,"risks":risks,"lock":s["lock"],"working_digest":crate::hash(&work),"grant_delta":[]}),
        );
    }
    if op == "project.apply" && (a["lock"] != s["lock"] || base != txt(&s["revision"])) {
        return Err("STALE_REV".into());
    }
    if op == "project.apply" {
        crate::learning::verify_forecast_draft(s, &given)?;
    }
    let source = match op {
        "project.revert" => json!({"kind":"revert","prior":base,"reason":a["reason"]}),
        _ if given["schema"] == "bc.team-successor/1" => json!({"kind":"successor","record":given}),
        _ => {
            json!({"kind":"draft","given":if given.is_string() {given.clone()} else {json!("document")}})
        }
    };
    commit(root, dir, s, next, changes, source, &work)
}

/// Write `next` as the project's new revision after the same checks for
/// every route: it compiles, no watch worker is running, and the label and
/// template stay (a different project is a new project, not a revision).
fn commit(
    root: &Path,
    dir: &Path,
    s: &mut Value,
    next: Value,
    changes: Vec<Value>,
    source: Value,
    work: &[u8],
) -> R {
    let plan = compiles(root, s, &next)?;
    if !matches!(txt(&s["state"]), "Paused" | "Stopped")
        || s["pending"].as_object().is_some_and(|p| !p.is_empty())
    {
        return Err("BUSY".into());
    }
    if !crate::authoring::same_scope(&s["draft"], &next)
        || crate::guides::deadlines::saved(s).is_some() && next["free_only"] != true
    {
        return Err("REVIEW_REQUIRED".into());
    }
    let rev = s["rev"].as_u64().unwrap_or(1) + 1;
    let name = format!("R{rev}");
    let from = s["revision"].clone();
    s["revision"] = json!(name);
    s["rev"] = json!(rev);
    s["definitions"][&name] = next.clone();
    s["draft"] = next.clone();
    // The same bookkeeping of working.json as any project definition change.
    if crate::registry::parse(work)
        .and_then(|x| resolve_draft(&x))
        .is_ok_and(|d| d == next)
    {
        s["working_hash"] = json!(crate::hash(work));
        s["retained_working"] = Value::Null;
    } else {
        if s["working_hash"] == crate::hash(work) {
            s["retained_working"] = s["working_hash"].clone();
        }
        s["working_hash"] = json!(crate::digest(&next));
    }
    let _ = dir;
    state(s)["revisions"][&name] = json!({"from":from,"source":source,"team_digest":next["team_digest"],"plan_digest":plan["plan_digest"],"at_seq":s["seq"]});
    Ok(json!({"revision":name,"effective_seq":s["seq"],"changes":changes}))
}

/// `team.rollback {scope, target?, prior, reason}`: a successor revision in
/// which one node (`node`), the nodes of one recipe (`recipe`) or the whole
/// team (`project`) takes its definition from revision `prior`. A node that
/// did not exist in `prior` is removed; one that exists only there returns.
pub fn rollback(root: &Path, dir: &Path, s: &mut Value, a: &Value) -> R {
    require_team(s)?;
    let prior = txt(&a["prior"]).to_owned();
    if s["definitions"][&prior].is_null() {
        return Err(wire(fault(
            "NOT_FOUND",
            "/args/prior",
            json!({"reason":"No revision with this name.","prior":prior}),
        )));
    }
    let current = canonical(&s["definitions"][txt(&s["revision"])]).map_err(wire)?;
    let old = canonical(&s["definitions"][&prior]).map_err(wire)?;
    let scope = txt(&a["scope"]).to_owned();
    let target = a["target"].as_str();
    let next = match (scope.as_str(), target) {
        ("project", None) => old.clone(),
        ("node", Some(t)) | ("recipe", Some(t)) => {
            let pick = |n: &Value| {
                if scope == "node" {
                    n["id"] == t
                } else {
                    n["recipe"] == t
                }
            };
            let nodes = |d: &Value| d["team"]["nodes"].as_array().cloned().unwrap_or_default();
            let (now, then) = (nodes(&current), nodes(&old));
            if !now.iter().chain(then.iter()).any(pick) {
                return Err(wire(fault(
                    "NOT_FOUND",
                    "/args/target",
                    json!({"reason":format!("Neither the current revision nor {prior} has this {scope}."),"target":t}),
                )));
            }
            let mut kept: Vec<Value> = now.into_iter().filter(|n| !pick(n)).collect();
            kept.extend(then.into_iter().filter(pick));
            let mut d = current.clone();
            d["team"]["nodes"] = json!(kept);
            d.as_object_mut().unwrap().remove("team_digest");
            resolve_draft(&d)?
        }
        _ => {
            let reason = "scope is node or recipe with a target, or project without one.";
            return Err(wire(fault(
                "INVALID_FIELD",
                "/args/scope",
                json!({"reason":reason,"scope":scope}),
            )));
        }
    };
    let changes = super::semantic_diff(&current, &next);
    if changes.is_empty() {
        let reason = format!(
            "The current revision already has this {scope} as in {prior}. Nothing was written."
        );
        return Err(wire(fault(
            "NO_CHANGE",
            "/args/prior",
            json!({"reason":reason}),
        )));
    }
    let work = working(dir)?;
    let source =
        json!({"kind":"rollback","scope":scope,"target":target,"prior":prior,"reason":a["reason"]});
    commit(root, dir, s, next, changes, source, &work)
}

/// `team.fork {run, dest}`: a new project with the run's revision as R1 and
/// the input revisions known at the run's logical time; no runs, receipts or
/// effects. The fork's first run in the same mode reproduces the run's
/// outputs. The new project goes to Core in `_project`, as for project.fork.
pub fn fork(s: &mut Value, a: &Value) -> R {
    require_team(s)?;
    let id = txt(&a["run"]).to_owned();
    let t = state(s).clone();
    let run = &t["runs"][&id];
    if run.is_null() {
        return Err("NOT_FOUND".into());
    }
    if run["hypothetical"] == true {
        let reason = "A hypothetical run has no revision of its own to fork. Fork a run of a project revision.";
        return Err(wire(fault(
            "FORBIDDEN",
            "/args/run",
            json!({"reason":reason}),
        )));
    }
    let dest = txt(&a["dest"]).to_owned();
    if !crate::registry::valid_id(&dest) {
        return Err("INVALID_ID".into());
    }
    let revision = txt(&run["revision"]).to_owned();
    let def = s["definitions"][&revision].clone();
    if def.is_null() {
        return Err("STALE_REV".into());
    }
    let at = txt(&run["logical_at"]).to_owned();
    // Older runs record the count of eligible entries, before the
    // physical log length was recorded. The log is append-only.
    let log = log(&t);
    let end = run["input_log_len"].as_u64().unwrap_or(log.len() as u64);
    if end > log.len() as u64 {
        return Err("INTEGRITY".into());
    }
    let limit = if run["input_log_len"].is_null() {
        run["event_seq"].as_u64().ok_or("INTEGRITY")?
    } else {
        end
    };
    let inputs: Vec<Value> = log
        .into_iter()
        .take(end as usize)
        .filter(|x| txt(&x["known_at"]) <= at.as_str())
        .take(limit as usize)
        .collect();
    if run["input_log_len"].is_null() && inputs.len() as u64 != limit {
        return Err("INTEGRITY".into());
    }
    let n = inputs.len();
    let mut p = crate::project(&dest, def);
    p["lock"] = s["lock"].clone();
    p["actor"] = s["actor"].clone();
    p["seq"] = json!(1);
    p["parent"] = json!({"project":s["id"],"revision":revision,"run":id});
    p["team"] = json!({"inputs":inputs,"fork":{"project":s["id"],"revision":revision,"run":id,"logical_at":at,
        "cutoff":run["cutoff"],"mode":run["mode"],"outputs_digest":run["outputs_digest"]}});
    if run["prior_states"].is_object() {
        p["team"]["node_states"] = run["prior_states"].clone();
    }
    Ok(json!({"project":dest,"revision":"R1","parent":s["id"],"run":id,"inputs":n,"_project":p}))
}
