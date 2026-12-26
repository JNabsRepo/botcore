//! Durable effect intents and the host's four local sinks (contract section 5.4).
//!
//! The engine only computes intents. This module delivers the ones the
//! project ledger holds as `intended`, in three steps, each safe to repeat:
//!
//! 1. The intent is journalled at `projects/<id>/team/intents/<intent>.json`
//!    before anything is delivered. The journal holds only the fields that
//!    define the intent, so every run that makes the same intent writes the
//!    same bytes, and a different payload under a used key cannot be written.
//! 2. The node's sink file is looked up: if it already
//!    holds this delivery, the intent is `delivered` and nothing is written
//!    again. If it holds anything else, the honest state is `unknown`.
//! 3. Otherwise the delivery is published with Core's create-only write.
//!
//! An `unknown` intent stays so, and counts in the project's pending effects,
//! until `output.reconcile` confirms, retries or abandons it. An intent of an
//! `observe` run waits for `review.record` with kind `team-effect`.
//! The host never claims exactly-once delivery beyond these local sinks.
use super::{fault, sha, txt};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The review kind that approves or declines an `observe` run's intent.
pub const REVIEW_KIND: &str = "team-effect";

/// The project folder each local effect kind is delivered into.
pub fn sink_dir(kind: &str) -> Option<&'static str> {
    match kind {
        "project_preview" => Some("preview"),
        "review_queue" => Some("review"),
        "local_digest" => Some("digest"),
        "local_file" => Some("files"),
        _ => None,
    }
}

fn team_dir(dir: &Path) -> PathBuf {
    dir.join("team")
}

/// The bytes that define an intent, identical from every run that makes it.
fn journal_bytes(i: &Value) -> Vec<u8> {
    json!({"schema":"bc.effect-intent/1","intent":i["intent"],"kind":i["kind"],"scope":i["scope"],
        "key":i["key"],"fingerprint":i["fingerprint"],"payload":i["payload"]})
    .to_string()
    .into_bytes()
}

/// What the sink holds once the effect is delivered. A local digest keeps
/// only the fingerprint of the summary; the other sinks keep the summary.
pub fn delivery_bytes(i: &Value) -> Vec<u8> {
    let mut v = json!({"schema":"bc.effect-delivery/1","intent":i["intent"],"kind":i["kind"],"key":i["key"],
        "fingerprint":i["fingerprint"]});
    if i["kind"] == "local_digest" {
        v["digest"] = i["fingerprint"].clone();
    } else {
        v["payload"] = i["payload"].clone();
    }
    v.to_string().into_bytes()
}

/// The sink file of an intent, relative to the project folder. Scope the
/// key to its node as in the logical id. Preserve the conventional path
/// for the node named after the sink (e.g. preview).
pub fn sink_path(i: &Value) -> Option<String> {
    let key = txt(&i["key"]);
    let sink = sink_dir(txt(&i["kind"]))?;
    let node = txt(&i["node"]);
    if !crate::registry::valid_id(key) || !super::is_team_id(node) {
        return None;
    }
    Some(if node == sink {
        format!("team/{sink}/{key}.json")
    } else {
        format!("team/{sink}/by-node/{node}/{key}.json")
    })
}

// A retry after upgrading may already have landed under the old path.
// Reuse an exact match (including intent), never overwrite or duplicate it.
fn delivery_path(dir: &Path, i: &Value) -> Option<String> {
    let path = sink_path(i)?;
    let sink = sink_dir(txt(&i["kind"]))?;
    if txt(&i["node"]) != sink {
        let old = format!("team/{sink}/{}.json", txt(&i["key"]));
        if matches!(look(&dir.join(&old), &delivery_bytes(i)), Found::Same) {
            return Some(old);
        }
    }
    Some(path)
}

enum Found {
    Absent,
    Same,
    Other,
    Unreadable,
}

fn look(p: &Path, bytes: &[u8]) -> Found {
    match p.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Found::Absent,
        Err(_) => Found::Unreadable,
        Ok(_) => match crate::read(p, 1 << 20) {
            Ok(b) if b == bytes => Found::Same,
            Ok(_) => Found::Other,
            Err(_) => Found::Unreadable,
        },
    }
}

fn write_new(p: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(p.parent().ok_or("BINDING_REQUIRED")?)
        .map_err(|_| "STORE_UNAVAILABLE".to_owned())?;
    crate::publish(p, bytes, false)
}

fn attempt(e: &mut Value, step: &str, outcome: &str) {
    let n = e["attempts"].as_array().map_or(0, Vec::len) + 1;
    if !e["attempts"].is_array() {
        e["attempts"] = json!([]);
    }
    e["attempts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"n":n,"step":step,"outcome":outcome,"at":crate::now()}));
}

fn delivered(e: &mut Value, rel: &str, bytes: &[u8], found: bool) {
    e["state"] = json!("delivered");
    e["receipt"] = json!({"sink":e["kind"],"path":rel,"digest":sha(bytes),"found":found});
}

/// Deliver one ledger entry (state `intended`) to its local sink. `dir` is
/// the project folder. The entry's `state`, `receipt` and `attempts` change.
pub fn deliver(dir: &Path, e: &mut Value) {
    let Some(rel) = delivery_path(dir, e) else {
        attempt(e, "sink", "unsupported");
        e["state"] = json!("unknown");
        return;
    };
    let journal = team_dir(dir)
        .join("intents")
        .join(format!("{}.json", txt(&e["intent"])));
    let jb = journal_bytes(e);
    match look(&journal, &jb) {
        Found::Same => {}
        Found::Absent => {
            if write_new(&journal, &jb).is_err() {
                // Nothing was delivered: the journal comes first.
                attempt(e, "journal", "unavailable");
                return;
            }
        }
        Found::Other => {
            attempt(e, "journal", "conflict");
            e["state"] = json!("unknown");
            return;
        }
        Found::Unreadable => {
            attempt(e, "journal", "unreadable");
            e["state"] = json!("unknown");
            return;
        }
    }
    let p = dir.join(&rel);
    let bytes = delivery_bytes(e);
    match look(&p, &bytes) {
        Found::Same => {
            attempt(e, "sink", "found-delivered");
            delivered(e, &rel, &bytes, true);
        }
        Found::Absent => match write_new(&p, &bytes) {
            Ok(()) => {
                attempt(e, "sink", "delivered");
                delivered(e, &rel, &bytes, false);
            }
            Err(_) => {
                attempt(e, "sink", "unavailable");
                e["state"] = json!("unknown");
            }
        },
        Found::Other => {
            attempt(e, "sink", "conflict");
            e["state"] = json!("unknown");
        }
        Found::Unreadable => {
            attempt(e, "sink", "unreadable");
            e["state"] = json!("unknown");
        }
    }
}

/// Deliver every ledger entry in `ids` that is still `intended`.
pub fn deliver_all(dir: &Path, t: &mut Value, ids: &[String]) {
    for id in ids {
        if t["effects"][id]["state"] == "intended" {
            deliver(dir, &mut t["effects"][id]);
        }
    }
}

/// `output.reconcile` for a team intent (`effect` = intent id). `confirm`
/// accepts a sink file that holds exactly this delivery; `retry` delivers
/// again only when the sink holds nothing under the key; `abandon` is the
/// owner's. Anything else is `INTEGRITY`, as for watch effects.
pub fn reconcile(s: &mut Value, a: &Value, dir: &Path) -> Result<Value, String> {
    let id = txt(&a["effect"]).to_owned();
    let e = &mut s["team"]["effects"][&id];
    if !matches!(txt(&e["state"]), "unknown" | "intended") {
        return Err("NOT_PENDING".into());
    }
    let rel = delivery_path(dir, e).ok_or("INTEGRITY")?;
    let p = dir.join(&rel);
    let bytes = delivery_bytes(e);
    let owner = s["actor"] == "owner";
    let e = &mut s["team"]["effects"][&id];
    match (txt(&a["choice"]), look(&p, &bytes)) {
        ("confirm", Found::Same) => {
            attempt(e, "reconcile", "confirmed");
            delivered(e, &rel, &bytes, true);
        }
        ("retry", Found::Absent) => {
            e["state"] = json!("intended");
            deliver(dir, e);
        }
        ("abandon", _) if owner => {
            attempt(e, "reconcile", "abandoned");
            e["state"] = json!("abandoned");
        }
        _ => return Err("INTEGRITY".into()),
    }
    e["proof"] = a["basis"].clone();
    let state = e["state"].clone();
    transition(s, &id);
    Ok(json!({"receipt":id,"status":state}))
}

/// `review.record` with kind `team-effect`: `target` is an intent awaiting
/// review, `scope` the run that made it, `disposition` `deliver` or `decline`.
pub fn review(s: &mut Value, a: &Value, dir: &Path) -> Result<Value, String> {
    let id = txt(&a["target"]).to_owned();
    let by = s["actor"].clone();
    let e = &mut s["team"]["effects"][&id];
    if e["state"] != "awaiting_review" {
        return Err("NOT_PENDING".into());
    }
    if a["scope"] != e["run"] {
        let reason = "scope names the run that made this intent.";
        return Err(fault(
            "INVALID_FIELD",
            "/args/scope",
            json!({"reason":reason,"run":e["run"]}),
        )
        .wire());
    }
    match txt(&a["disposition"]) {
        "deliver" => {
            attempt(e, "review", "approved");
            e["state"] = json!("intended");
            deliver(dir, e);
        }
        "decline" => {
            attempt(e, "review", "declined");
            e["state"] = json!("abandoned");
        }
        _ => {
            let reason = "disposition is deliver or decline.";
            return Err(fault(
                "INVALID_FIELD",
                "/args/disposition",
                json!({"reason":reason}),
            )
            .wire());
        }
    }
    e["review"] = json!({"by":by,"basis":a["basis"],"disposition":a["disposition"]});
    transition(s, &id);
    let e = &s["team"]["effects"][&id];
    let tasks = if e["state"] == "unknown" {
        vec![json!(format!("output.reconcile {id}"))]
    } else {
        vec![]
    };
    Ok(json!({"revision":id,"tasks":tasks}))
}

/// A delivery state change after the run: a new vintage in the evidence
/// chain, and a line in the team's transition log either way.
pub(super) fn transition(s: &mut Value, id: &str) {
    let placed = super::record::place_transition(s, id);
    if !s["team"]["transitions"].is_array() {
        s["team"]["transitions"] = json!([]);
    }
    let line = json!({"intent":id,"state":s["team"]["effects"][id]["state"],"chain":placed,"at":crate::now()});
    s["team"]["transitions"].as_array_mut().unwrap().push(line);
}

/// Pending team intents for the project's work report: queued (`intended`),
/// uncertain (`unknown`) and held (`awaiting_review`), each with its ids.
pub fn pending(s: &Value) -> [Vec<&String>; 3] {
    let mut out: [Vec<&String>; 3] = Default::default();
    for (id, e) in s["team"]["effects"].as_object().into_iter().flatten() {
        let slot = match txt(&e["state"]) {
            "intended" => 0,
            "unknown" => 1,
            "awaiting_review" => 2,
            _ => continue,
        };
        out[slot].push(id);
    }
    out
}
