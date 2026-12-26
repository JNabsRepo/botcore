//! Ruling R7: the team runtime's records (`bc.team-input/1`,
//! `bc.team-run/1`, `bc.node-receipt/1`, `bc.effect-intent/1`, contract
//! team-node-v1 sections 5.3 to 5.5) through the one record shape.
//!
//! The runtime's record is the body, unchanged. The envelope adds what the
//! chain needs: family (`sense` for inputs, `decide` for runs and receipts,
//! `act` for effect intents), deterministic ids, `tags.component` (node id,
//! or `team` for a run), `tags.release` (the pinned package version, or the
//! team revision for a run), `tags.outcome`, knowledge time and lineage.
//! `ctx` carries what the runtime's shapes do not: `rights` and
//! `classification` (required for inputs, because unknown rights refuse
//! use), `known` (commit time; defaults to now), `policy`, and `inputs`
//! (`[{name, revision}]`, the input revisions a receipt or intent was built
//! from). A run's own `inputs` (ruling R17: `[{name, revision, digest}]`)
//! names its input revisions; `ctx.inputs` is used only when it is absent.
use super::*;

const RUN: &str = "bc.team-run/1";
const RECEIPT: &str = "bc.node-receipt/1";
const INTENT: &str = "bc.effect-intent/1";
const INPUT: &str = "bc.team-input/1";

fn input_id(name: &str, revision: &str) -> String {
    safe_id("ti", &[name, revision])
}
fn latest(s: &Value, rid: &str) -> R<String> {
    let rev = latest_rev(s, rid);
    need(rev > 0, "MISSING_PARENT")?;
    Ok(format!("{rid}@{rev}"))
}
fn tag(tags: &mut Value, k: &str, v: &Value) {
    if let Some(x) = v.as_str().filter(|x| valid(x)) {
        tags[k] = json!(x);
    }
}
fn text<'a>(v: &'a Value, k: &str) -> R<&'a str> {
    v[k].as_str()
        .filter(|x| !x.is_empty())
        .ok_or_else(|| INVALID.into())
}
/// An input revision is a name ("in-3") or a whole number (R17 shows `2`).
fn revision(v: &Value) -> R<String> {
    match v {
        Value::String(x) if !x.is_empty() => Ok(x.clone()),
        Value::Number(x) if x.is_u64() => Ok(x.to_string()),
        _ => Err(INVALID.into()),
    }
}

/// Map one team runtime record to a `bc.record/1` revision and append it.
pub(crate) fn append_team(s: &mut Value, rec: &Value, ctx: &Value) -> R {
    let project = lineage(s)?.to_owned();
    let schema = rec["schema"].as_str().ok_or(INVALID)?;
    let own = |k: &str, fallback: Value| {
        ctx.get(k)
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or(fallback)
    };
    let input_parents = |s: &Value| -> R<Vec<String>> {
        ctx["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| latest(s, &input_id(text(i, "name")?, &revision(&i["revision"])?)))
            .collect()
    };
    let host = |s: &Value, rid: &str, family: &str, subject: String, known: Value| {
        json!({"id":rid,"family":family,"body_schema":schema,"project":project,
            "producer":{"kind":"host","name":"core.team","version":"1"},
            "run":rec["run"].as_str().filter(|r| valid(r)),"subject":subject,"times":{"known":known},
            "classification":own("classification", json!({"/":"owner-private"})),
            "policy":own("policy", json!("team-runtime/1")),"rights":own("rights", practice_rights(s)),
            "tags":{},"body":rec})
    };
    let known = own("known", json!({"at": now()}));
    let known = if known.is_string() {
        json!({"at": known})
    } else {
        known
    };
    match schema {
        INPUT => {
            let name = text(rec, "name")?;
            let revision = revision(&rec["revision"])?;
            let revision = revision.as_str();
            let rights = ctx
                .get("rights")
                .filter(|r| r.is_object())
                .ok_or("RIGHTS_UNCLEAR")?;
            let class = ctx
                .get("classification")
                .filter(|c| c.is_object())
                .ok_or(INVALID)?;
            let mut r = json!({"id":input_id(name, revision),"family":"sense","body_schema":schema,"project":project,
                "producer":{"kind":"adapter","name":"core.team-input","version":"1"},
                "subject":format!("input/{name}"),"times":{"known":{"at":text(rec, "known_at")?}},
                "classification":class,"policy":own("policy", json!("team-runtime/1")),"rights":rights,
                "dedupe":{"scope":project,"operation":"adapter.team-input/1","source_revision":format!("{name}/{revision}")},
                "body":rec});
            if !rec["corrects"].is_null() {
                let c = self::revision(&rec["corrects"])?;
                r["supersedes"] = json!(format!("{}@1", input_id(name, &c)));
                r["reason"] = json!("correction");
            }
            append(s, r)
        }
        RECEIPT => {
            let (run, node) = (text(rec, "run")?, text(rec, "node")?);
            let rid = safe_id("nr", &[run, node]);
            let mut r = host(s, &rid, "decide", format!("run/{run}/node/{node}"), known);
            r["parents"] = json!(input_parents(s)?);
            tag(&mut r["tags"], "component", &rec["node"]);
            tag(&mut r["tags"], "release", &rec["pin"]["version"]);
            tag(&mut r["tags"], "outcome", &rec["outcome"]);
            append(s, r)
        }
        INTENT => {
            let (run, node, key) = (text(rec, "run")?, text(rec, "node")?, text(rec, "key")?);
            let scope = text(rec, "scope")?;
            need(
                scope.split('/').next() == Some(project.as_str()),
                "FOREIGN_PROJECT",
            )?;
            let intent = text(rec, "intent")?;
            need(
                intent.len() == 64 && intent.bytes().all(|b| b.is_ascii_hexdigit()),
                INVALID,
            )?;
            let rid = format!("ei-{}", &intent[..40]);
            let subject = format!("effect/{scope}/{key}");
            let subject = if subject.len() <= 256 {
                subject
            } else {
                format!("effect/{intent}")
            };
            let mut r = host(s, &rid, "act", subject, known);
            r["parents"] = json!(input_parents(s)?);
            tag(&mut r["tags"], "component", &rec["node"]);
            tag(&mut r["tags"], "outcome", &rec["state"]);
            if let Ok(rr) = record_ref(s, &safe_id("nr", &[run, node])) {
                tag(&mut r["tags"], "release", &rr["body"]["pin"]["version"]);
            }
            vintage(s, &rid, r, true)
        }
        RUN => {
            let run = text(rec, "run")?;
            need(
                rec["project"].as_str() == Some(project.as_str()),
                "FOREIGN_PROJECT",
            )?;
            let rid = safe_id("run", &[run]);
            let mut r = host(s, &rid, "decide", format!("run/{run}"), known);
            if let Some(c) = rec["cutoff"]
                .as_str()
                .filter(|c| crate::registry::valid_time(c))
            {
                r["times"]["effective"] = json!({"at": c});
            }
            // Ruling R17: the run lists the input revisions it used as
            // `inputs: [{name, revision, digest}]`, ordered by name. A map of
            // name -> {revision, ...} is read the same way. `ctx.inputs` is
            // the fallback for runs written before the field existed.
            let mut parents = match &rec["inputs"] {
                Value::Array(a) => a
                    .iter()
                    .map(|i| latest(s, &input_id(text(i, "name")?, &revision(&i["revision"])?)))
                    .collect::<R<Vec<_>>>()?,
                Value::Object(m) => m
                    .iter()
                    .map(|(name, i)| latest(s, &input_id(name, &revision(&i["revision"])?)))
                    .collect::<R<Vec<_>>>()?,
                Value::Null => input_parents(s)?,
                _ => return Err(INVALID.into()),
            };
            let book = ledger(s);
            for d in rec["receipts"].as_array().into_iter().flatten() {
                // A resumed run carries forward the original receipt by
                // digest. Accept that link only when the cancelled parent
                // actually committed the same receipt, even across resumes.
                let prior = &s["team"]["runs"][rec["resumed_from"].as_str().unwrap_or("")];
                let carried = prior["status"] == "cancelled"
                    && prior["plan_digest"] == rec["plan_digest"]
                    && prior["inputs_digest"] == rec["inputs_digest"]
                    && prior["receipts"]
                        .as_array()
                        .is_some_and(|ds| ds.contains(d));
                let found = book
                    .into_iter()
                    .flat_map(|b| b.values())
                    .filter(|x| {
                        x["body_schema"] == RECEIPT
                            && (x["body"]["run"] == run || carried)
                            && x["body"]["digest"] == *d
                    })
                    .max_by_key(|x| n(&x["rev"]))
                    .ok_or("MISSING_PARENT")?;
                parents.push(reference(found));
            }
            for e in rec["effects"].as_array().into_iter().flatten() {
                let e = e.as_str().filter(|e| e.len() == 64).ok_or(INVALID)?;
                parents.push(latest(s, &format!("ei-{}", &e[..40]))?);
            }
            r["parents"] = json!(parents);
            tag(&mut r["tags"], "component", &json!("team"));
            tag(&mut r["tags"], "release", &rec["revision"]);
            tag(&mut r["tags"], "outcome", &rec["status"]);
            vintage(s, &rid, r, false)
        }
        _ => Err("UNSUPPORTED_VERSION".into()),
    }
}

/// A state change of the same run or intent is a new vintage that
/// supersedes the last one; the same state again is a duplicate. For an
/// live intent, a different payload fingerprint under the same scope and
/// key is KEY_REUSED. A suppressed prediction never reserved a live key.
fn vintage(s: &mut Value, rid: &str, mut r: Value, intent: bool) -> R {
    let last = latest_rev(s, rid);
    if last == 0 {
        return append(s, r);
    }
    let old = s["ledger"][format!("{rid}@{last}")].clone();
    let first_live = intent
        && old["body"]["state"] == "suppressed"
        && matches!(
            r["body"]["state"].as_str(),
            Some("intended" | "delivered" | "unknown" | "awaiting_review")
        )
        && ["intent", "scope", "key", "kind"]
            .iter()
            .all(|k| old["body"][*k] == r["body"][*k]);
    if intent
        && !first_live
        && old.get("omitted").is_none()
        && old["body"]["fingerprint"] != r["body"]["fingerprint"]
    {
        return quarantine(s, r, "KEY_REUSED");
    }
    if old.get("omitted").is_none() && old["body"] == r["body"] {
        r["rev"] = json!(last);
        for k in ["supersedes", "reason", "parents"] {
            if let Some(v) = old.get(k) {
                r[k] = v.clone();
            }
        }
    } else {
        r["rev"] = json!(last + 1);
        r["supersedes"] = json!(format!("{rid}@{last}"));
        r["reason"] = json!("transition");
    }
    append(s, r)
}
