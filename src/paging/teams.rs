//! API 1 team inspection, using the worker's committed run ordinal as a
//! high-water mark. Borrow the history. Only selected rows are copied.
use super::*;
use crate::team::api;

pub(super) fn read(root: &Path, w: &Value, s: &Value, actor: &str, q: &Value, r: &mut Value) -> R {
    api::require_team(s)?;
    let mut view = View::open(root, w, s, actor, q, num(&s["team"]["next"]))?;
    if q.get("page").is_none() {
        view.limit = 500;
    }
    r["high_water"] = json!(view.high);
    let mut result = inspect(&q["args"], s, Some(&view), r)?;
    r["next"] = guides::start::actions(w, s, actor, q, &mut result);
    Ok(result)
}

// Embedders of the in-memory seam have no transport, home or cursor.
// The same projections and order are used for both paths.
pub(crate) fn local(a: &Value, s: &Value) -> R {
    api::require_team(s)?;
    inspect(a, s, None, &mut Value::Null)
}

fn page<T>(
    rows: &[T],
    view: Option<&View>,
    r: &mut Value,
    budget: usize,
    identity: impl Fn(&T) -> Value,
    project: impl Fn(&T) -> Value,
) -> R {
    let range = match view {
        None => 0..rows.len(),
        Some(v) => v.slice(rows, identity, |item| bytes(&project(item)), budget, r)?,
    };
    Ok(Value::Array(rows[range].iter().map(project).collect()))
}

fn ordinal(row: &Value) -> R<u64> {
    st(&row["run"])
        .strip_prefix("tr-")
        .and_then(|id| id.parse().ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| "INTEGRITY".into())
}

fn delivery_identity(row: &Value) -> Value {
    json!([
        row["intent"],
        row["fingerprint"],
        row["state"],
        row["receipt"]["digest"],
        row["attempts"].as_array().map(Vec::len)
    ])
}

fn summary(row: &Value) -> Value {
    json!({"run":row["run"],"status":row["status"],"mode":row["mode"],"cutoff":row["cutoff"],"revision":row["revision"],
        "hypothetical":row["hypothetical"],"of":row["of"],"resumed_from":row["resumed_from"],"outputs_digest":row["outputs_digest"],"reproduced":row["reproduced"]})
}

fn inspect(a: &Value, s: &Value, view: Option<&View>, r: &mut Value) -> R {
    let t = &s["team"];
    let high = view.map_or_else(|| num(&t["next"]), |v| v.high);
    let node = a["node"].as_str();
    let matches_node = |row: &Value| node.is_none_or(|n| row["node"] == n);
    let Some(id) = a["run"].as_str() else {
        if matches!(st(&a["part"]), "effects" | "pending") {
            // Retain API 1 intent-key order. A later delivery transition
            // invalidates the affected traversal rather than silently
            // skipping a row that has just left the pending set.
            let mut rows = Vec::new();
            for (_, row) in t["effects"].as_object().into_iter().flatten() {
                if ordinal(row)? <= high
                    && matches_node(row)
                    && (a["part"] != "pending"
                        || matches!(
                            st(&row["state"]),
                            "intended" | "unknown" | "awaiting_review"
                        ))
                {
                    rows.push(row);
                }
            }
            let effects = page(
                &rows,
                view,
                r,
                SPACE,
                |row| delivery_identity(row),
                |row| (*row).clone(),
            )?;
            return Ok(json!({"effects":effects}));
        }
        if node.is_some() || a.get("part").is_some() {
            return Err("MISSING_FIELD".into());
        }
        let mut rows = Vec::new();
        let mut input_count = 0;
        for n in 1..=high {
            let row = t["runs"].get(format!("tr-{n}")).ok_or(LOST)?;
            if ordinal(row)? != n {
                return Err(LOST.into());
            }
            input_count = input_count.max(num(&row["input_log_len"]));
            rows.push(row);
        }
        // A project fork can have inherited inputs before its first run.
        if high == num(&t["next"]) {
            input_count = t["inputs"].as_array().map_or(0, |log| log.len() as u64);
        }
        let effect_count = t["effects"]
            .as_object()
            .into_iter()
            .flatten()
            .try_fold(0usize, |n, (_, row)| {
                ordinal(row).map(|k| n + usize::from(k <= high))
            })?;
        let next = match rows.last() {
            Some(run) => json!([{"op":"team.inspect","args":{"run":run["run"],"part":"receipts"}}]),
            None => json!([api::first_run(&s["draft"], st(&s["id"]))]),
        };
        let runs = page(
            &rows,
            view,
            r,
            SPACE,
            |row| {
                json!([
                    row["run"],
                    row["outputs_digest"],
                    row["status"],
                    row["revision"]
                ])
            },
            |row| summary(row),
        )?;
        return Ok(
            json!({"project":s["id"],"revision":s["revision"],"runs":runs,
            "input_count":input_count,"effect_count":effect_count,"next":next}),
        );
    };
    let run = t["runs"].get(id).ok_or("NOT_FOUND")?;
    if ordinal(run)? > high {
        return Err(LOST.into());
    }
    let part = a["part"]
        .as_str()
        .unwrap_or(if node.is_some() { "receipts" } else { "run" });
    let mut out = match part {
        "run" => json!({"run":run}),
        "plan" => json!({"plan":t["plans"][st(&run["plan_digest"])]}),
        "receipts" => {
            let mut rows = vec![];
            for digest in run["receipts"].as_array().ok_or("INTEGRITY")? {
                let row = t["receipts"].get(st(digest)).ok_or("INTEGRITY")?;
                if row["digest"] != *digest {
                    return Err("INTEGRITY".into());
                }
                if matches_node(row) {
                    rows.push(row);
                }
            }
            if node.is_some() && rows.is_empty() {
                return Err("NOT_FOUND".into());
            }
            let receipts = page(
                &rows,
                view,
                r,
                SPACE,
                |row| row["digest"].clone(),
                |row| (*row).clone(),
            )?;
            json!({"receipts":receipts})
        }
        "effects" => {
            let rows = t["intents"][id]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| matches_node(row))
                .collect::<Vec<_>>();
            let ledger = |row: &Value| {
                t["effects"]
                    .get(st(&row["intent"]))
                    .filter(|_| row["state"] != "suppressed")
            };
            let effects = page(
                &rows,
                view,
                r,
                SPACE,
                |row| delivery_identity(ledger(row).unwrap_or(row)),
                |row| {
                    let mut x = (*row).clone();
                    if let Some(l) = ledger(row) {
                        for k in ["state", "receipt", "attempts"] {
                            x[k] = l[k].clone();
                        }
                        if l["run"] != row["run"] {
                            x["ledger_run"] = l["run"].clone();
                        }
                    }
                    x
                },
            )?;
            json!({"effects":effects})
        }
        "inputs" | "later" => {
            let mut out = if part == "inputs" {
                json!({"inputs":api::recorded_inputs(t,run)?})
            } else {
                json!({})
            };
            let rows = run["later"].as_array().ok_or("INTEGRITY")?;
            out["later"] = page(
                rows,
                view,
                r,
                SPACE.saturating_sub(bytes(&out)),
                Clone::clone,
                Clone::clone,
            )?;
            out
        }
        _ => return Err("INVALID_FIELD".into()),
    };
    out["next"] = json!([{"op":"team.run","args":{"of":id}},{"op":"team.inspect","args":{"run":id,"part":"effects"}}]);
    Ok(out)
}
