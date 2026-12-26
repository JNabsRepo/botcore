//! Verify a change: shadow evidence, owner-approved scoped promotion that only
//! ever produces a successor team revision proposal, monitoring, regression
//! cases and reversion. A running team is never rewired from here.
use super::{R, V, digest, enqueue, json, millis, n, named, owner, save, text};

fn lineage(s: &V, sid: &str) -> String {
    let mut cur = sid.to_owned();
    for _ in 0..64 {
        let p = &s["learning"]["forecast"]["studies"][&cur]["parent"];
        match p.as_str() {
            Some(x) => cur = x.to_owned(),
            None => break,
        }
    }
    cur
}
fn active(s: &V, root: &str) -> Option<String> {
    s["learning"]["forecast"]["lineages"][root]["active"]
        .as_str()
        .map(str::to_owned)
}

/// Withdraw every dependent surface that carries a recommendation derived
/// from `source` (a successor or a lesson). Returns the affected list.
pub fn withdraw(s: &mut V, source: &str, why: &str) -> Vec<V> {
    let mut affected = vec![];
    let keys: Vec<String> = s["learning"]["surfaces"]
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    for k in keys {
        let row = s["learning"]["surfaces"][&k].clone();
        if row["state"] == "applied" && (row["source"] == source || row["lineage"] == source) {
            s["learning"]["surfaces"][&k]["state"] = json!("withdrawn");
            s["learning"]["surfaces"][&k]["withdrawn_because"] = json!(why);
            let rec = save(
                s,
                "surface-update",
                json!({"surface":row["surface"],"target":row["target"],"lesson":row["lesson"],"source":source,
                    "state":"withdrawn","reason":why,"before":row["after"],"after":row["before"]}),
            );
            affected.push(json!({"surface":row["surface"],"target":row["target"],"update":rec,"state":"withdrawn"}));
        }
    }
    affected
}

/// After any score: a failing pilot or monitoring block under an active
/// successor opens a linked regression case, holds the successor and removes
/// its recommendation from every dependent surface.
pub fn after_score(s: &mut V, sid: &str, rid: &str, summary: &V) -> R<()> {
    let kind = text(&summary["kind"]);
    if !matches!(kind, "pilot" | "monitor") || summary["verdict"]["verdict"] != "reject" {
        return Ok(());
    }
    let root = lineage(s, sid);
    let Some(succ) = active(s, &root) else {
        return Ok(());
    };
    if s["learning"]["forecast"]["regressions"].get(rid).is_some() {
        return Ok(());
    }
    let affected = withdraw(s, &succ, "regression");
    let case = save(
        s,
        "regression",
        json!({"study":sid,"report":rid,"successor":succ,"reasons":summary["verdict"]["reasons"],
            "counterexample":summary["paired"]["counterexample"],"affected":affected,
            "next":"forecast.revert with the successor id, then requalify on fresh families"}),
    );
    let review = enqueue(s, &case, "regression", "monitoring-regression", true);
    s["learning"]["forecast"]["successors"][&succ]["state"] = json!("held");
    s["learning"]["forecast"]["regressions"][rid] =
        json!({"case":case,"review":review,"successor":succ});
    Ok(())
}

fn approval(s: &V, a: &V) -> R<String> {
    let id = named(&s["approval"])
        .map_err(|_| "REVIEW_REQUIRED")?
        .to_owned();
    let appl = &s["learning"]["approvals"][&id];
    if appl["used"] != false
        || appl["epoch"] != s["learning"]["epoch"]
        || appl["policy"] != s["policy_rev"]
        || appl["project"] != s["id"]
        || appl["lock"] != s["lock"]
        || appl["payload"] != digest(a)
        || n(&appl["expiry"]) <= millis()
        || appl["rollback"] != true
    {
        return Err("REVIEW_REQUIRED".into());
    }
    Ok(id)
}

/// The change list uses team-node-v1 §10.1's record form: one `replace` of a
/// node's whole `/config`, with `from` equal to the current value, so the
/// host's `project.diff` and `project.apply` read it exactly like a human edit.
fn config_change(team: &V, nodes: &[String], method: &V) -> R<Vec<V>> {
    let list = team["team"]["nodes"].as_array().ok_or("INVALID_TEAM")?;
    nodes
        .iter()
        .map(|nd| {
            let x = list
                .iter()
                .find(|x| x["id"] == nd.as_str())
                .ok_or("UNKNOWN_NODE")?;
            let from = x.get("config").cloned().unwrap_or_else(|| json!({}));
            let mut to = from.clone();
            to["method"] = method.clone();
            Ok(json!({"op":"replace","node":nd,"path":"/config","from":from,"to":to}))
        })
        .collect()
}

fn apply_change(team: &V, change: &[V]) -> R<V> {
    let mut t = team.clone();
    for c in change {
        let node = text(&c["node"]);
        let nodes = t["team"]["nodes"].as_array_mut().ok_or("INVALID_TEAM")?;
        let x = nodes
            .iter_mut()
            .find(|x| x["id"] == node)
            .ok_or("UNKNOWN_NODE")?;
        if c["path"] != "/config"
            || x.get("config").cloned().unwrap_or_else(|| json!({})) != c["from"]
        {
            return Err("STALE_REV".into());
        }
        x["config"] = c["to"].clone();
    }
    Ok(t)
}

pub fn promote(s: &mut V, a: &V) -> R {
    owner(s)?;
    let appl = approval(s, a)?;
    let sid = named(&a["study"])?.to_owned();
    let rid = named(&a["report"])?.to_owned();
    let stage = text(&a["stage"]);
    if text(&a["reason"]).trim().is_empty() {
        return Err("REASON_REQUIRED".into());
    }
    let st = s["learning"]["forecast"]["studies"][&sid].clone();
    let report = s["records"][&rid].clone();
    if st.is_null() || report["schema"] != "bc.forecast-report/1" || report["study"] != sid.as_str()
    {
        return Err("UNKNOWN_RESOURCE".into());
    }
    // The report must be the newest for its study and still promotable.
    if !super::forecast::report_current(s, &sid, &rid)
        || report["summary"]["verdict"]["promote"] != true
    {
        return Err("REVIEW_REQUIRED".into());
    }
    let root = lineage(s, &sid);
    let lin = s["learning"]["forecast"]["lineages"][&root].clone();
    let kind = text(&st["kind"]);
    match stage {
        "pilot" => {
            let reverted = n(&lin["reverted_seq"]);
            let ok = match kind {
                "shadow" => reverted == 0,
                "requalify" => reverted > 0 && n(&st["seq"]) > reverted,
                _ => false,
            };
            if !ok || !lin["active"].is_null() {
                return Err("REQUALIFY_REQUIRED".into());
            }
        }
        "full" => {
            let act = lin["active"].as_str().unwrap_or_default();
            let cur = &s["learning"]["forecast"]["successors"][act];
            if kind != "pilot" || cur["stage"] != "pilot" || cur["state"] != "proposed" {
                return Err("STALE_REV".into());
            }
        }
        _ => return Err("INVALID_STAGE".into()),
    }
    let scope = &a["scope"];
    let nodes: Vec<String> = scope["nodes"]
        .as_array()
        .filter(|x| !x.is_empty() && x.len() <= 20)
        .ok_or("INVALID_SCOPE")?
        .iter()
        .map(|x| named(x).map(str::to_owned))
        .collect::<R<_>>()?;
    let expires = super::date(&scope["expires"])?.to_owned();
    // Forecast cutoffs are historical. Permission to propose or apply a
    // future revision is evaluated against the host's actual UTC clock.
    if expires <= crate::now() {
        return Err("REVIEW_REQUIRED".into());
    }
    if nodes.iter().collect::<super::Set<_>>().len() != nodes.len() {
        return Err("INVALID_SCOPE".into());
    }
    // Where the successor applies: the project's effective revision and the
    // plan digest of that revision (team-node-v1 §10.1). Optional here; the
    // host refuses the record with STALE_REV if they do not match.
    let mut base = serde_json::Map::new();
    for k in ["base_revision", "base_plan_digest"] {
        if let Some(v) = scope.get(k) {
            base.insert(k.into(), json!(named(v)?));
        }
    }
    if scope.as_object().is_some_and(|o| {
        o.keys().any(|k| {
            !matches!(
                k.as_str(),
                "nodes" | "expires" | "base_revision" | "base_plan_digest"
            )
        })
    }) {
        return Err("INVALID_SCOPE".into());
    }
    let plan = &st["plan"]["arms"];
    let to =
        json!({"producer":plan["challenger"]["producer"],"version":plan["challenger"]["version"]});
    // The successor always names the whole team it applies to, so the change
    // can carry the node's current config as `from`.
    let base_team = match (stage, a.get("team")) {
        ("full", None) => {
            let act = text(&lin["active"]);
            s["learning"]["forecast"]["successors"][act]["team"].clone()
        }
        (_, Some(t)) if t["team"]["schema"] == "bc.team/1" => t.clone(),
        (_, Some(_)) => return Err("INVALID_TEAM".into()),
        _ => return Err("TEAM_REQUIRED".into()),
    };
    // A scored config must not become a change to an unrelated node or
    // a descriptive "method" field ignored by the executable capability.
    // Applying still goes through the normal reviewed project transition.
    let binding = &plan["baseline"]["binding"];
    let change: Vec<V> = if binding.is_object() {
        if nodes.len() != 1 || nodes[0] != text(&binding["node"]) || base.len() != 2 {
            return Err("INVALID_SCOPE".into());
        }
        let matches = base_team["team"]["nodes"]
            .as_array()
            .ok_or("INVALID_TEAM")?
            .iter()
            .filter(|n| n["id"] == binding["node"])
            .collect::<Vec<_>>();
        if matches.len() != 1
            || matches[0]["use"] != binding["use"]
            || matches[0]["config"] != binding["config"]
        {
            return Err("STALE_REV".into());
        }
        vec![json!({"op":"replace","node":nodes[0],"path":"/config",
            "from":binding["config"],"to":plan["challenger"]["binding"]["config"]})]
    } else {
        config_change(&base_team, &nodes, &to)?
            .into_iter()
            .filter(|c| c["from"] != c["to"])
            .collect()
    };
    let team = apply_change(&base_team, &change)?;
    // The team before the first successor of this lineage, which a
    // reversion restores whatever stage it is at.
    let origin = match stage {
        "full" => {
            let act = text(&lin["active"]);
            s["learning"]["forecast"]["successors"][act]["origin_team"].clone()
        }
        _ => base_team.clone(),
    };
    let monitor = json!({"block_families":50,"metrics":["brier","coverage","calibration","critical-misses"],
        "revert_on":["critical-miss","harm on one block","coverage loss","two consecutive blocks without improvement"],
        "register":"forecast.run phase=register with kind monitor (or pilot) and parent set to this lineage's latest study"});
    let mut body = json!({"schema":"bc.team-successor/1","project":s["id"],"stage":stage,"lineage":root,
        "base_team":base_team,"origin_team":origin,"team":team,"change":change,
        "scope":{"stage":stage,"nodes":nodes,"projects":[s["id"]],"expires":expires},
        "evidence":{"study":sid,"report":rid,"approval":appl},
        "rollback":{"trigger":["critical-miss","regression","coverage-loss"],"restores":"origin_team"},
        "monitor":monitor,"state":"proposed",
        "note":"A proposal only. A person applies it through the ordinary plan and apply path. No running team was changed."});
    for (k, v) in base {
        body[k] = v;
    }
    let id = save(s, "team-successor", body.clone());
    s["learning"]["approvals"][&appl]["used"] = json!(true);
    if stage == "full" {
        let prev = text(&lin["active"]).to_owned();
        s["learning"]["forecast"]["successors"][&prev]["state"] = json!("superseded");
    }
    s["learning"]["forecast"]["successors"][&id] = body;
    s["learning"]["forecast"]["lineages"][&root]["active"] = json!(id);
    Ok(
        json!({"successor":id,"stage":stage,"state":"proposed","change":change,"team":team,"monitor":monitor}),
    )
}

/// Ordinary change records keep their opaque metadata (team-node-v1 §10).
/// A forecast record additionally claims a specific local learning decision.
/// Recheck that claim on the write, never on historical reads or shadow runs.
pub(crate) fn verify_forecast_draft(s: &V, d: &V) -> R<()> {
    if d["schema"] != "bc.team-successor/1"
        || !(text(&d["lineage"]).starts_with("fstudy-")
            || text(&d["evidence"]["study"]).starts_with("fstudy-")
            || text(&d["reverts"]).starts_with("team-successor-"))
    {
        return Ok(());
    }
    if d["project"] != s["id"] {
        return Err("REVIEW_REQUIRED".into());
    }
    let f = &s["learning"]["forecast"];
    if d["stage"] == "revert" {
        let old = &f["successors"][text(&d["reverts"])];
        let back = &s["records"][text(&old["reverse"])]["body"];
        // A fresh, separately planned undo remains available after expiry.
        if old["state"] != "reverted" || back != d || d["state"] != "proposed" {
            return Err("REVIEW_REQUIRED".into());
        }
        return Ok(());
    }
    let id = active(s, text(&d["lineage"])).ok_or("REVIEW_REQUIRED")?;
    let approval_id = text(&d["evidence"]["approval"]);
    let appl = &s["learning"]["approvals"][approval_id];
    let sid = text(&d["evidence"]["study"]);
    let rid = text(&d["evidence"]["report"]);
    if super::date(&d["scope"]["expires"])? <= crate::now().as_str()
        || f["successors"][&id] != *d
        || d["state"] != "proposed"
        || appl["used"] != true
        || appl["epoch"] != s["learning"]["epoch"]
        || appl["policy"] != s["policy_rev"]
        || appl["lock"] != s["lock"]
        || n(&appl["expiry"]) <= millis()
        || !super::forecast::report_current(s, sid, rid)
        || s["records"][rid]["summary"]["verdict"]["promote"] != true
    {
        return Err("REVIEW_REQUIRED".into());
    }
    Ok(())
}

pub fn revert(s: &mut V, a: &V) -> R {
    owner(s)?;
    let id = named(&a["successor"])?.to_owned();
    if text(&a["reason"]).trim().is_empty() {
        return Err("REASON_REQUIRED".into());
    }
    let cur = s["learning"]["forecast"]["successors"][&id].clone();
    if cur.is_null() {
        return Err("UNKNOWN_RESOURCE".into());
    }
    if !matches!(text(&cur["state"]), "proposed" | "held") {
        return Err("STALE_REV".into());
    }
    // Every node whose config differs between the successor and the team
    // before the lineage's first successor goes back, in the same record form.
    let team = cur["origin_team"].clone();
    let now: Vec<V> = cur["team"]["team"]["nodes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut change = vec![];
    for x in &now {
        let before = team["team"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|y| y["id"] == x["id"]);
        let (from, to) = (
            x.get("config").cloned().unwrap_or_else(|| json!({})),
            before
                .and_then(|y| y.get("config"))
                .cloned()
                .unwrap_or_else(|| json!({})),
        );
        if before.is_some() && from != to {
            change
                .push(json!({"op":"replace","node":x["id"],"path":"/config","from":from,"to":to}));
        }
    }
    let root = text(&cur["lineage"]).to_owned();
    let affected = withdraw(s, &id, "reverted");
    // A detached study can withdraw a recommendation but cannot manufacture
    // revision pins. Only undo a matching application at the effective head.
    let revision = &s["team"]["revisions"][text(&s["revision"])];
    let applied = &revision["source"]["record"];
    let bound = revision["source"]["kind"] == "successor"
        && !applied.is_null()
        && *applied == s["records"][&id]["body"];
    if bound {
        // Reverse only actual configuration changes. Never infer an edit
        // from unrelated differences between two owner-supplied drafts.
        let previous = &s["team"]["revisions"][text(&revision["from"])]["source"]["record"];
        let mut edits = vec![];
        if applied["stage"] == "full" && previous["stage"] == "pilot" && previous["lineage"] == root
        {
            edits.extend(previous["change"].as_array().into_iter().flatten().cloned());
        }
        edits.extend(applied["change"].as_array().into_iter().flatten().cloned());
        change = edits.into_iter().rev().map(|c| {
            json!({"op":"replace","node":c["node"],"path":"/config","from":c["to"],"to":c["from"]})
        }).collect();
    }
    let state = if bound { "proposed" } else { "withdrawn" };
    let mut body = json!({"schema":"bc.team-successor/1","project":s["id"],"stage":"revert",
        "lineage":root,"reverts":id,"team":team,"change":change,"reason":a["reason"],
        "state":state,"affected":affected});
    if bound {
        body["base_revision"] = s["revision"].clone();
        body["base_plan_digest"] = revision["plan_digest"].clone();
        body["note"] = json!(
            "Inspect project.diff, then plan and apply the exact reverse record. Existing results remain unchanged."
        );
    } else {
        body["note"] = json!(
            "Recommendation withdrawn. No matching applied successor at the current revision. Inspect the project before planning any manual change."
        );
    }
    let back = save(s, "team-successor", body);
    s["learning"]["forecast"]["successors"][&id]["reverse"] = json!(back);
    s["learning"]["forecast"]["successors"][&id]["state"] = json!("reverted");
    s["learning"]["forecast"]["lineages"][&root]["active"] = V::Null;
    s["learning"]["forecast"]["lineages"][&root]["reverted_seq"] = s["seq"].clone();
    Ok(
        json!({"successor":back,"reverts":id,"state":state,"change":change,"team":team,"affected":affected}),
    )
}
