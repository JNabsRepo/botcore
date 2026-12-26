//! The writer owns a durable ledger. Its journal can also contain bytes from
//! a publication that ended before acknowledgement. Report both observations
//! without inferring successful delivery or permission to retry from either.
use super::*;

const SAMPLE: usize = 16;

pub(super) fn directory(p: &Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| m.is_dir())
}

pub(super) fn absent(p: &Path) -> bool {
    p.symlink_metadata()
        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

pub(crate) fn freshness(s: &Value) -> &'static str {
    if s["state"] != "Running"
        || s["scan_generation"] != s["generation"]
        || !s["source_backlog"].is_u64()
        || s["admission"]["deferred"] == true
    {
        return "unknown";
    }
    match s["last_ok"].as_u64().and_then(|t| millis().checked_sub(t)) {
        Some(age) if age <= (2 * num(&s["draft"]["source"]["poll_ms"])).max(45000) => "current",
        Some(_) => "stale",
        None => "unknown",
    }
}

pub(crate) fn report(root: &Path, w: &Value, s: &Value, actor: &str) -> Value {
    let project = st(&s["id"]);
    let can = |op| allowed(w, actor, op, project).is_ok() && data::allowed(root, s, op).is_ok();
    let journal = root.join("projects").join(project).join("journal");
    let mut availability = None;
    let mut queued = 0_usize;
    let mut uncertain = 0_usize;
    let mut held = 0_usize;
    let mut queued_refs = Vec::new();
    let mut unknown_refs = Vec::new();
    let mut held_refs = Vec::new();
    for (key, row) in s["effects"].as_object().into_iter().flatten() {
        let (refs, count) = match st(&row["state"]) {
            "acknowledged" => continue,
            "abandoned" | "held" => (&mut held_refs, &mut held),
            // A linked file without a committed ack needs digest verification.
            // The stage file alone is never a publication. Limit probes even
            // on overloaded stores. Unprobed intents stay unconfirmed.
            "pending"
                if queued + uncertain < 64
                    && row["sink"] == "journal"
                    && key == &row["key"]
                    && valid(key)
                    && *availability.get_or_insert_with(|| directory(&journal))
                    && absent(&journal.join(format!("{key}.json"))) =>
            {
                (&mut queued_refs, &mut queued)
            }
            _ => (&mut unknown_refs, &mut uncertain),
        };
        *count += 1;
        if refs.len() < SAMPLE {
            refs.push(key);
        }
    }
    // Team effect intents (contract section 5.4) count the same way.
    // Maintain separate visibility for the two ledgers, even on a
    // restored project containing both. Counts are health information.
    let visible = s["compat"]["blind"][actor] != true;
    let legacy = queued + uncertain + held;
    let show_legacy = legacy > 0 && visible && can("output.list");
    if !show_legacy {
        queued_refs.clear();
        unknown_refs.clear();
        held_refs.clear();
    }
    let [t_queued, t_unknown, t_held] = crate::team::effects::pending(s);
    let team_pending = t_queued.len() + t_unknown.len() + t_held.len();
    let show_team = team_pending > 0 && visible && can("team.inspect");
    for (list, refs, count) in [
        (t_queued, &mut queued_refs, &mut queued),
        (t_unknown, &mut unknown_refs, &mut uncertain),
        (t_held, &mut held_refs, &mut held),
    ] {
        *count += list.len();
        if show_team {
            refs.extend(list.into_iter().take(SAMPLE.saturating_sub(refs.len())));
        }
    }
    let pending = queued + uncertain + held;
    let source = freshness(s);
    let undecided = s["pending"].as_object().map_or(0, |p| p.len());
    let mut reasons = s["holds"].as_array().cloned().unwrap_or_default();
    if let Err(code) = data::allowed(root, s, "input.submit")
        && !reasons.iter().any(|c| c == &code)
    {
        reasons.push(json!(code));
    }
    let holds = reasons.len();
    let mut undecided_refs = Vec::new();
    if undecided > 0 && s["compat"]["blind"][actor] != true && can("source.inspect") {
        undecided_refs.extend(s["pending"].as_object().unwrap().keys().take(SAMPLE));
    }
    let delivery = match (uncertain, held, queued) {
        (1.., _, _) => "unresolved",
        (_, 1.., _) => "held",
        (_, _, 1..) => "queued",
        _ => "drained",
    };
    let (next, args) = if pending > 0 {
        if show_team {
            ("team.inspect", json!({"part":"effects"}))
        } else if show_legacy {
            ("output.list", json!({}))
        } else {
            ("ask-owner", json!({}))
        }
    } else if s["state"] == "Interrupted" && can("run.recover") {
        ("run.recover", json!({"run":s["run"],"mode":"inspect"}))
    } else if can("health.get") {
        ("health.get", json!({}))
    } else {
        ("ask-owner", json!({}))
    };
    json!({
        "project":project,"generation":s["generation"],"mode":s["mode"],"observed_at":now(),
        "source_freshness":source,"source_backlog":if source == "current" {
            &s["source_backlog"]
        } else {
            &Value::Null
        },
        "backlog_scope":"undecided plus last recorded folder count, not a live inventory",
        "undecided":undecided,"queued":queued,"unknown":uncertain,"held":held,
        "hold_count":holds,"hold_reasons":reasons,"pending_effects":pending,"delivery":delivery,
        "next":next,"next_args":args,"undecided_refs":undecided_refs,
        "queued_refs":queued_refs,"unknown_refs":unknown_refs,"held_refs":held_refs,
        "omitted_refs":pending - queued_refs.len() - unknown_refs.len() - held_refs.len(),
        "finite_complete":s["mode"] == "once" && s["state"] == "Stopped"
            && s["checkpoint"].is_string() && s["completed_once"] == s["generation"]
            && pending == 0 && undecided == 0 && holds == 0
    })
}
