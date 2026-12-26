use super::*;
pub(crate) mod work;
pub fn access(w: &mut Value, s: &mut Value, a: &Value, op: &str) -> R {
    let rev = num(&w["policy"]) + 1;
    if op == "access.revoke" {
        let id = st(&a["grant_id"]);
        if s["actor"] != "owner" && id != s["actor"] {
            return Err("FORBIDDEN".into());
        }
        if id == s["worker_grant"] {
            s["revoked"] = json!(true);
            s["holds"] = json!(["FORBIDDEN"]);
            s["desired"] = json!("Stopped");
            s["state"] = json!("Stopped");
        } else if !w["grants"][id].is_null() {
            w["grants"][id]["revoked"] = json!(true)
        } else {
            return Err("NOT_FOUND".into());
        }
        w["policy"] = json!(rev);
        return Ok(json!({"policy_rev":rev,"halted":[id]}));
    }
    let c = &a["change"];
    let subject = st(&a["subject"]);
    if let Some(enabled) = c["telemetry"].as_bool() {
        if c.as_object().is_none_or(|o| o.len() != 1) || subject != "owner" {
            return Err("FORBIDDEN".into());
        }
        learning::consent(s, enabled)?;
        w["policy"] = json!(rev);
        return Ok(json!({"grant":"diagnostics","policy_rev":rev}));
    }
    if subject == "owner"
        || subject.starts_with("w-")
        || c.as_object().is_none_or(|o| {
            o.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "operations" | "project" | "ttl_ms" | "telemetry"
                )
            })
        })
    {
        return Err("FORBIDDEN".into());
    }
    let ops = c["operations"].as_array().ok_or("INVALID_GRANT")?;
    for o in ops {
        let e = registry::lookup(st(o)).ok_or("UNKNOWN_OPERATION")?;
        if !e.delegable() {
            return Err("FORBIDDEN".into());
        }
    }
    let project = c["project"].as_str().unwrap_or("P");
    if !valid(project) {
        return Err("INVALID_ID".into());
    }
    let ttl = c["ttl_ms"].as_u64().unwrap_or(3600000);
    if !(1..=86400000).contains(&ttl) {
        return Err("INVALID_RANGE".into());
    }
    w["grants"][subject] = json!({"operations":ops,"project":project,"revoked":false,"expires":millis()+ttl,"issuer":"owner","purpose":"practice","network":false,"cost":0,"revision":rev});
    w["policy"] = json!(rev);
    Ok(json!({"grant":subject,"policy_rev":rev}))
}
pub fn definition(dir: &Path, s: &mut Value, a: &Value, op: &str) -> R {
    // A team project: semantic diff, the successor form, compile first.
    if s["draft"]["template"] == crate::team::TEMPLATE {
        let root = dir
            .parent()
            .and_then(Path::parent)
            .ok_or("BINDING_REQUIRED")?;
        return crate::team::revise::definition(root, dir, s, a, op);
    }
    let base = if op == "project.revert" {
        &a["prior"]
    } else {
        &a["base"]
    };
    let original = &s["definitions"][st(base)];
    if original.is_null() {
        return Err("STALE_REV".into());
    }
    let candidate = match op {
        "project.diff" => &a["candidate"],
        "project.revert" => original,
        _ => &a["draft"],
    };
    let working = read(&dir.join("working.json"), 262144)?;
    let next = if candidate == "working" {
        draft(&registry::parse(&working)?)?
    } else if candidate.is_string() {
        draft(&s["definitions"][st(candidate)])?
    } else {
        draft(candidate)?
    };
    let mut changed=next.as_object().unwrap().keys().filter(|k|next[*k]!=original[*k]).map(|k|json!({"kind":"replace","path":format!("/{k}"),"base_hash":digest(original),"value":next[k]})).collect::<Vec<_>>();
    if op == "project.diff" {
        if candidate.is_string() && candidate != "working" {
            let editions = &s["compat"]["editions"];
            for (key, case) in editions[st(candidate)].as_object().into_iter().flatten() {
                let before = &editions[st(base)][key];
                if before != case {
                    changed.push(json!({"kind":"replace","path":format!("/cases/{key}"),"base_hash":digest(before),"before":before,"value":case}));
                }
            }
        }
        return Ok(
            json!({"changes":changed,"risks":[],"lock":s["lock"],"working_digest":hash(&working),"grant_delta":[]}),
        );
    }
    if !matches!(st(&s["state"]), "Paused" | "Stopped") {
        return Err("BUSY".into());
    }
    if op == "project.apply" && (a["lock"] != s["lock"] || *base != s["revision"]) {
        return Err("STALE_REV".into());
    }
    if !authoring::same_scope(&s["draft"], &next)
        || (s["offline"] != true && s["draft"]["target"] != next["target"])
    {
        return Err("REVIEW_REQUIRED".into());
    }
    if s["draft"]["template"] == authoring::TEMPLATE
        && s["pending"].as_object().is_none_or(|p| !p.is_empty())
    {
        // Already admitted UTC evidence belongs to its original revision.
        return Err("BUSY".into());
    }
    let rev = num(&s["rev"]) + 1;
    let name = format!("R{rev}");
    let previous = if op == "project.revert" {
        st(&a["prior"])
    } else {
        st(&s["revision"])
    };
    let cases = s["compat"]["editions"][previous].clone();
    if op == "project.revert" && s["compat"]["selected"].is_object() {
        let key = st(&s["compat"]["selected"]["id"]);
        s["compat"]["selected"] = cases[key].clone();
    }
    if cases.is_object() {
        s["compat"]["editions"][&name] = cases;
    }
    s["revision"] = json!(name);
    s["rev"] = json!(rev);
    s["definitions"][&name] = next.clone();
    s["draft"] = next.clone();
    if registry::parse(&working)
        .and_then(|x| draft(&x))
        .is_ok_and(|d| d == next)
    {
        s["working_hash"] = json!(hash(&working));
        s["retained_working"] = Value::Null;
    } else {
        if s["working_hash"] == hash(&working) {
            s["retained_working"] = s["working_hash"].clone();
        }
        s["working_hash"] = json!(digest(&next));
    }
    Ok(json!({"revision":name,"effective_seq":s["seq"],"changes":changed}))
}
pub fn boundary(s: &Value, b: &Value) -> R<u64> {
    let mut limit = num(&s["seq"]);
    if let Some(m) = b["minute"].as_u64() {
        limit = s["decisions"][format!("d-{m}")]["seq"]
            .as_u64()
            .ok_or("NOT_FOUND")?
    }
    Ok(limit.min(b["seq"].as_u64().unwrap_or(u64::MAX)))
}
pub fn remediate(s: &mut Value, a: &Value, dir: &Path, op: &str) -> R {
    match op {
        "deadletter.resolve" => {
            let id = st(&a["item"]);
            let row = s["dead"][id].clone();
            if row["status"] != "open" {
                return Err("NOT_FOUND".into());
            }
            let file = st(&row["file"]);
            match st(&a["disposition"]) {
                "retry" => {
                    s["captured"].as_object_mut().unwrap().remove(file);
                }
                "replace" => {
                    let alias = st(&a["replacement"]);
                    if !valid(alias) {
                        return Err("BINDING_REQUIRED".into());
                    }
                    let b = read(&dir.join("inbox").join(format!("{alias}.json")), 262144)?;
                    registry::parse(&b)?;
                }
                _ => {}
            }
            s["dead"][id]["status"] = json!("resolved");
            s["dead"][id]["basis"] = a["basis"].clone();
            s["reviews"][id]["status"] = json!("closed");
            Ok(json!({"receipt":s["dead"][id],"linked":[a["replacement"]]}))
        }
        "output.reconcile" => {
            let key = st(&a["effect"]);
            // A team run's effect intent lives in the team ledger, by intent id.
            if s["effects"][key].is_null() && !s["team"]["effects"][key].is_null() {
                return crate::team::effects::reconcile(s, a, dir);
            }
            let effect = &s["effects"][key];
            if !valid(key) || effect.is_null() || effect["state"] == "acknowledged" {
                return Err("NOT_PENDING".into());
            }
            // A missing destination does not establish that its object is absent.
            let dest = dir.join("journal");
            if effect["sink"] != "journal" || !work::directory(&dest) {
                return Err("INTEGRITY".into());
            }
            let p = dest.join(format!("{key}.json"));
            let state = match st(&a["choice"]) {
                "confirm" if hash(&read(&p, 1048576)?) == effect["payload_digest"] => {
                    "acknowledged"
                }
                "retry" if effect["state"] == "pending" && work::absent(&p) => "pending",
                "abandon" if s["actor"] == "owner" => "abandoned",
                _ => return Err("INTEGRITY".into()),
            };
            s["effects"][key]["state"] = json!(state);
            s["effects"][key]["proof"] = a["basis"].clone();
            if state == "acknowledged" {
                s["effects"][key]["ack_seq"] = s["seq"].clone();
                s["effects"][key]["acknowledged_at"] = json!(now());
            }
            Ok(json!({"receipt":key,"status":state}))
        }
        "source.reconcile" => {
            let src = st(&a["source"]);
            if src != "rules" || s["feed"]["gap"].is_null() || s["feed"]["gap"] != a["gap"] {
                return Err("NOT_FOUND".into());
            }
            if a["disposition"] == "backfill" {
                let expected = s["feed"]["missing_to"].clone();
                let page = feed(s, &a["replay"])?;
                if page["disposition"] != "accepted" || page["cursor"] != expected {
                    return Err("MISSING_INPUT".into());
                }
            } else if s["actor"] != "owner" {
                return Err("REVIEW_REQUIRED".into());
            }
            s["feed"]["gap"] = Value::Null;
            s["feed"]["continuity"] = a["disposition"].clone();
            Ok(json!({"receipt":s["feed"],"unresolved":[]}))
        }
        _ => Err("UNKNOWN_OPERATION".into()),
    }
}
pub fn feed(s: &mut Value, page: &Value) -> R {
    if page["schema"] != "bc.rules-page/1" || page.to_string().len() > 1048576 {
        return Err("UNSUPPORTED_VERSION".into());
    }
    let rows = page["rows"]
        .as_array()
        .filter(|a| a.len() <= 100)
        .ok_or("INVALID_PAGE")?;
    let cursor = num(&s["feed"]["cursor"]);
    if page["from"] != cursor {
        let gap = digest(page);
        s["feed"]["missing_to"] = page["from"].clone();
        s["feed"]["gap"] = json!(gap);
        review(s, &gap, "stale-source", "rules");
        return Ok(json!({"receipt":gap,"disposition":"gap","status":"partial"}));
    }
    for (i, r) in rows.iter().enumerate() {
        if num(&r["revision"]) != cursor + 1 + i as u64 || !valid(st(&r["source"])) {
            return Err("INVALID_PAGE".into());
        }
    }
    for r in rows {
        s["records"][format!("rule-{}", r["revision"])] = r.clone()
    }
    s["feed"]["cursor"] = json!(cursor + rows.len() as u64);
    s["feed"]["last_ok"] = json!(millis());
    Ok(json!({"receipt":digest(page),"disposition":"accepted","cursor":s["feed"]["cursor"]}))
}
