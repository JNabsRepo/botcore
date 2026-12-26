//! The foreground worker uses the ordinary project log, writer, DAG and
//! effect ledger. Admission, graph commit and sink acknowledgement are
//! separate durable cuts. A request cannot opt itself into this profile.
use super::{api, compile, dg, effects, txt};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

type Result<T = Value> = std::result::Result<T, String>;

fn mode(s: &Value) -> &'static str {
    if s["mode"] == "once" { "once" } else { "watch" }
}

/// Pin the effective revision, including the invoked packages, before
/// accepting a file. Revalidate on recovery and after a paused change.
pub(crate) fn bind(root: &Path, s: &mut Value) -> Result<()> {
    api::require_team(s)?;
    let plan = api::with_catalogue(root, s, None, |cat| {
        compile(&s["draft"], cat, Some(mode(s)), None).map_err(api::wire)
    })?;
    let pending = s["pending"].as_object().is_some_and(|p| !p.is_empty());
    let prev = &s["worker"];
    if (pending || (prev["run"] == s["run"] && prev["revision"] == s["revision"]))
        && prev["plan"] != plan["plan_digest"]
    {
        return Err("PLAN_MISMATCH".into());
    }
    if prev["run"] != s["run"] || prev["revision"] != s["revision"] {
        s["worker"] = json!({"run":s["run"],"revision":s["revision"],"plan":plan["plan_digest"]});
    }
    Ok(())
}

/// A sealed file and an input.submit envelope enter the identical queue.
/// Delivery IDs identify immutable content. Distinct delivery IDs carrying
/// the same (name,revision) do not advance the graph a second time.
pub(crate) fn admit(s: &mut Value, delivery: &str, x: Value, raw: &str) -> Result {
    if !crate::valid(delivery) || s["state"] != "Running" || s["revoked"] == true {
        return Err("FORBIDDEN".into());
    }
    let names: BTreeSet<String> = s["draft"]["team"]["inputs"]
        .as_array()
        .ok_or("INTEGRITY")?
        .iter()
        .map(|v| txt(&v["name"]).to_string())
        .collect();
    let input = api::input_revision(&x, 0, &names)?;
    let fingerprint = dg(&input);
    if s["deliveries"]
        .get(delivery)
        .is_some_and(|v| v != &fingerprint)
    {
        return Err("IDENTITY_CONFLICT".into());
    }
    let existing = s["team"]["inputs"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(
            s["pending"]
                .as_object()
                .ok_or("INTEGRITY")?
                .keys()
                .map(|key| &s["records"][key]),
        )
        .find(|v| v["name"] == input["name"] && v["revision"] == input["revision"]);
    let disposition = match existing {
        Some(v) if *v != input => return Err("IDENTITY_CONFLICT".into()),
        Some(_) => "duplicate",
        None => "accepted",
    };
    let key = format!("team-input-{fingerprint}");
    if disposition == "accepted" {
        s["records"][&key] = input.clone();
        s["pending"][&key] = s["seq"].clone();
    }
    s["deliveries"][delivery] = json!(fingerprint);
    let receipt = format!(
        "input-{}-{}",
        s["seq"],
        &crate::hash(delivery.as_bytes())[..16]
    );
    let result = json!({"schema":"bc.receipt/1","delivery":delivery,"receipt":receipt,
        "disposition":disposition,"source_key":key,"observed_hash":raw,
        "received":crate::millis(),"ingested":crate::now(),"seq":s["seq"]});
    s["records"][&receipt] = result.clone();
    Ok(result)
}

/// Only the effective definition, scheduler state and pending records
/// cross the thread boundary. The evidence ledger and run history stay
/// with the writer, including the authoritative delivery state.
pub(crate) fn snapshot(s: &Value) -> Value {
    let mut copy = json!({"team":{}, "records":{}});
    for k in [
        "id",
        "mode",
        "revision",
        "run",
        "generation",
        "draft",
        "packages",
        "worker",
        "state",
        "pending",
        "worker_grant",
        "revoked",
        "source_backlog",
        "scan_generation",
        "admission",
    ] {
        copy[k] = s[k].clone();
    }
    let rev = txt(&s["revision"]);
    copy["definitions"][rev] = s["definitions"][rev].clone();
    for (k, _) in s["pending"].as_object().into_iter().flatten() {
        copy["records"][k] = s["records"][k].clone();
    }
    let t = &s["team"];
    let projected = &mut copy["team"];
    for k in ["seq", "next", "inputs", "node_states", "cache"] {
        if let Some(v) = t.get(k) {
            projected[k] = v.clone();
        }
    }
    for (_, d) in t["cache"].as_object().into_iter().flatten() {
        let id = txt(d);
        projected["receipts"][id] = t["receipts"][id].clone();
    }
    for (id, intent) in t["effects"].as_object().into_iter().flatten() {
        projected["effects"][id]["fingerprint"] = intent["fingerprint"].clone();
    }
    copy
}

pub(crate) struct Batch {
    graph: api::Computed,
    items: Vec<(u64, String)>,
    once: bool,
}

#[cfg(test)]
pub(crate) fn advance(
    root: &Path,
    s: &mut Value,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<Value>> {
    compute(root, s, cancel)?
        .map(|b| b.commit(root, s))
        .transpose()
}

/// One pending revision per continuous run. Once mode reads its entire
/// frozen set and executes exactly one graph even across interruption.
pub(crate) fn compute(
    root: &Path,
    s: &mut Value,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<Batch>> {
    let once = mode(s) == "once";
    let mut items: Vec<_> = s["pending"]
        .as_object()
        .ok_or("INTEGRITY")?
        .iter()
        .map(|(key, seq)| (crate::num(seq), key.clone()))
        .collect();
    if once {
        if s["worker"]["completed"].is_string()
            || s["source_backlog"] != 0
            || s["scan_generation"] != s["generation"]
            || s["admission"]["deferred"] == true
        {
            return Ok(None);
        }
    } else if items.is_empty() {
        return Ok(None);
    }
    items.sort();
    if !once {
        items.truncate(1);
    }
    if s["worker"]["revision"] != s["revision"]
        || s["worker"]["run"] != s["run"]
        || s["state"] != "Running"
        || !s["worker"]["plan"].is_string()
        || s["revoked"] == true
        || s["worker_grant"].is_null()
    {
        return Err("STALE_REV".into());
    }
    let inputs: Vec<_> = items.iter().map(|(_, k)| s["records"][k].clone()).collect();
    let args = json!({"mode":mode(s),"plan":s["worker"]["plan"],"inputs":inputs});
    let graph = api::watch(root, &args, s, cancel)?;
    Ok(Some(Batch { graph, items, once }))
}

impl Batch {
    pub(crate) fn commit(self, root: &Path, s: &mut Value) -> Result {
        s["actor"] = s["worker_grant"].clone();
        let reply = self.graph.commit(root, s)?;
        for (_, key) in self.items {
            s["pending"].as_object_mut().unwrap().remove(&key);
        }
        if self.once {
            s["worker"]["completed"] = reply["run"].clone();
        }
        let result = json!({"run":reply["run"],"plan_digest":reply["plan_digest"],"status":reply["status"],
        "outputs_digest":reply["outputs_digest"],"effects":reply["effects"]});
        Ok(result)
    }
}

/// The single writer calls this only after the graph transaction commits.
/// A kill between file creation and ack re-enters by exact intent identity.
/// Unknown and reviewed intents are never retried automatically.
pub(crate) fn acknowledge(dir: &Path, s: &mut Value) -> Result<Option<Value>> {
    let ids: Vec<String> = s["worker"]["delivery"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| txt(v).to_owned())
        .collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let mut changes = vec![];
    for id in ids {
        let e = &mut s["team"]["effects"][&id];
        if e["state"] == "intended" {
            effects::deliver(dir, e);
            if e["state"] == "intended" {
                return Err("STORE_UNAVAILABLE".into());
            }
            changes.push(json!({"effect":id,"state":e["state"]}));
            effects::transition(s, &id);
        }
    }
    s["worker"]["delivery"] = json!([]);
    Ok(Some(json!(changes)))
}

#[test]
fn staged_watch_drops_history_and_preserves_the_committed_chain() {
    use std::sync::atomic::AtomicBool;
    let root = Path::new(".");
    let draft = api::resolve_draft(&super::demo::starter()).unwrap();
    let mut s = crate::project("P", draft);
    s["state"] = json!("Running");
    s["mode"] = json!("continuous");
    s["run"] = json!("run-1");
    bind(root, &mut s).unwrap();
    let mut input = api::first_run(&s["draft"], "P")["args"]["inputs"][0].clone();
    s["seq"] = json!(1);
    admit(&mut s, "one", input.clone(), "raw").unwrap();
    let flag = AtomicBool::new(false);
    advance(root, &mut s, &flag).unwrap().unwrap();
    s["seq"] = json!(2);
    input["revision"] = json!("report-2");
    input["corrects"] = json!("report-1");
    admit(&mut s, "two", input, "raw").unwrap();
    let before = s.clone();
    let mut staged = snapshot(&s);
    assert!(staged.get("ledger").is_none());
    assert!(staged["team"].get("runs").is_none());
    assert_eq!(staged["records"].as_object().unwrap().len(), 1);
    let result = compute(root, &mut staged, &flag).unwrap().unwrap();
    assert_eq!(s, before);
    let mut direct = before.clone();
    let expected = advance(root, &mut direct, &flag).unwrap().unwrap();
    let reply = result.commit(root, &mut s).unwrap();
    assert_eq!(reply, expected);
    assert_eq!(s["team"]["inputs"], direct["team"]["inputs"]);
    assert_eq!(s["worker"], direct["worker"]);
    assert_eq!(
        s["team"]["runs"]["tr-2"]["chain"],
        direct["team"]["runs"]["tr-2"]["chain"]
    );
    assert_eq!(reply["run"], "tr-2");
    assert_eq!(s["team"]["runs"]["tr-1"], before["team"]["runs"]["tr-1"]);
    assert_eq!(s["team"]["runs"]["tr-2"]["chain"]["status"], "placed");
    assert_eq!(s["team"]["runs"]["tr-2"]["input_log_len"], 2);
    assert_eq!(s["pending"], json!({}));
}
