//! The team scheduler (contract section 5.2).
//!
//! One coordinator per project run. Ready nodes are dispatched to a bounded
//! set of worker slots, round-robin across the runs it serves, and every
//! completed node is committed under one sequence. Fan-in decisions use only
//! the run's logical clock. Wall durations measure resource use and enforce
//! timeouts. They never decide the arrival order of successful answers.
//!
//! Computation is separate from delivery: this module returns effect intents,
//! it never delivers them (see `effects`).
use super::{Catalogue, dg, txt};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub const HOST_REASONS: [&str; 5] = [
    "missing-required-input",
    "unsupported-clause",
    "not-licensed",
    "input-expired",
    "nothing-to-send",
];

/// How long each call takes on the run's clock.
pub enum Timing<'a> {
    /// Logical milliseconds per (node, attempt). Deterministic.
    Virtual(&'a (dyn Fn(&str, u32) -> u64 + Sync)),
    /// Backwards-compatible spelling of Measured.
    Wall,
    /// One logical millisecond per call. Elapsed microseconds for budget
    /// enforcement and diagnostics only. Replay uses the recorded costs.
    Measured,
}

/// One project run handed to the scheduler.
pub struct Run<'a> {
    pub project: String,
    pub run: String,
    pub plan: &'a Value,
    /// Input name -> `{"revision","known_at","value"}` chosen for this run.
    pub inputs: BTreeMap<String, Value>,
    pub logical_at: String,
    /// The event number passed to every node as the call's `sequence`: the
    /// number of input revisions the project knew at `logical_at`. Part of
    /// the input hash, so a replay passes the original value.
    pub event_seq: u64,
    /// The last committed sequence; receipts take the next numbers.
    pub sequence: u64,
    /// Resume: node -> committed receipt (with `values`).
    pub committed: BTreeMap<String, Value>,
    /// cache_key -> `{"run","node","digest","values"}` from earlier receipts.
    pub cache: BTreeMap<String, Value>,
    /// Deterministic cancellation after this many commits (tests and `job.cancel`).
    pub cancel_after: Option<usize>,
    pub cancel: Option<&'a AtomicBool>,
    /// replay, what_if and shadow modes record intents as `suppressed`.
    pub suppress_effects: bool,
    /// observe mode records intents as `awaiting_review`.
    pub review_effects: bool,
    /// Existing intents in the project ledger: intent id -> fingerprint.
    pub ledger: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub run: Value,
    /// In plan order.
    pub receipts: Vec<Value>,
    pub intents: Vec<Value>,
}

#[derive(Clone, PartialEq, Debug)]
enum St {
    Waiting,
    Ready,
    Running,
    Done,
}

struct Node {
    id: String,
    entry: Value,
    st: St,
    /// When its required inputs became available (clock ms).
    ready_at: u64,
    started: u64,
    // Earliest logical completion, independent of the wall clock. A
    // previous failure's retry starts no earlier than this bound.
    earliest: u64,
    attempt: u32,
    attempts: Vec<Value>,
    call: Value,
    input_hash: String,
    cache_key: Option<String>,
    absent: Map<String, Value>,
    /// Port -> value, when done with outputs available.
    values: Option<Map<String, Value>>,
    next_state: Value,
    /// The node result's status, or the host outcome for skipped and failed nodes.
    status: String,
    review_taint: bool,
    reasons: Value,
    unknowns: Value,
    deferred: bool,
    receipt: Option<Value>,
}

struct Job {
    run: usize,
    node: usize,
    attempt: u32,
    pin: Value,
    call: Value,
}
struct Done {
    run: usize,
    node: usize,
    attempt: u32,
    /// The catalogue's wording for a refusal, if it sent any (ruling R27).
    wording: Option<Value>,
    /// Ok(result) | Err(outcome code)
    result: Result<Value, String>,
    duration_us: u64,
    end: u64,
}

struct State<'a> {
    r: Run<'a>,
    prior_states: Value,
    nodes: Vec<Node>,
    by_id: BTreeMap<String, usize>,
    queue: VecDeque<usize>,
    queue_peak: usize,
    deferred: u64,
    commits: usize,
    seq: u64,
    cancelled: bool,
    retries: u64,
    cached: u64,
    calls: u64,
    bytes_in: u64,
    bytes_out: u64,
    wall_us: u64,
    intents: Vec<Value>,
    rejected: Vec<Value>,
}

fn source(s: &str) -> (&str, &str) {
    match s.strip_prefix("input:") {
        Some(n) => ("input:", n),
        None => s.split_once('.').unwrap_or((s, "")),
    }
}

fn descriptor_ports(entry: &Value, cat: &dyn Catalogue) -> Option<Value> {
    let pin = &entry["pin"];
    cat.candidates(txt(&pin["package"]), txt(&pin["capability"]))
        .into_iter()
        .find(|c| c.artifact_digest == txt(&pin["artifact_digest"]))
        .map(|c| c.descriptor)
}

/// Core's wire carries exact safe integers only (no fractions, no exponents,
/// magnitude at most 2^53 - 1) and at most 32 levels of nesting. A node result
/// that a strict client could not read back is refused, not rounded.
pub fn wire_safe(v: &Value, depth: u8) -> bool {
    const MAX: u64 = (1 << 53) - 1;
    match v {
        Value::Number(n) => {
            n.as_u64().is_some_and(|x| x <= MAX)
                || n.as_i64().is_some_and(|x| x.unsigned_abs() <= MAX)
        }
        Value::Array(a) => depth > 0 && a.iter().all(|x| wire_safe(x, depth - 1)),
        Value::Object(m) => depth > 0 && m.values().all(|x| wire_safe(x, depth - 1)),
        _ => true,
    }
}

/// Check a `bc.node-result/1` against its descriptor (contract 4.2).
/// Err carries the precise cause for `BAD_RESULT`.
pub fn check_result(d: &Value, r: &Value) -> Result<(), String> {
    let ok_status = ["ok", "incomplete", "review", "refused", "error"];
    if r["schema"] != "bc.node-result/1"
        || !ok_status.contains(&txt(&r["status"]))
        || !r["outputs"].is_object()
    {
        return Err("OUTPUT_TYPE".into());
    }
    if !wire_safe(r, 32) {
        return Err("UNSAFE_NUMBER".into());
    }
    let limit = d["limits"]["output_bytes"].as_u64().unwrap_or(8192) as usize;
    if r.to_string().len() > limit {
        return Err("OUTPUT_LIMIT".into());
    }
    let outs: BTreeMap<&str, &Value> = d["outputs"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| (txt(&p["port"]), p))
        .collect();
    for k in r["outputs"].as_object().unwrap().keys() {
        if !outs.contains_key(k.as_str()) {
            return Err("UNDECLARED_PORT".into());
        }
    }
    if r["status"] == "ok" {
        for (k, p) in &outs {
            let v = &r["outputs"][*k];
            if r["outputs"].get(*k).is_none() {
                if p["cardinality"] == "optional" {
                    continue;
                }
                return Err("MISSING_OUTPUT".into());
            }
            if v.is_null() && p["nullable"] != true {
                return Err("MISSING_OUTPUT".into());
            }
            if p["cardinality"] == "many" && !v.is_array() {
                return Err("OUTPUT_TYPE".into());
            }
        }
    }
    // The host's own closed type (rulings R25 and R26), whatever the status.
    for (k, p) in &outs {
        let v = &r["outputs"][*k];
        if p["type"] == super::SUMMARY && !v.is_null() && !super::summary_ok(v) {
            return Err("SUMMARY_SHAPE".into());
        }
    }
    let reasons: BTreeSet<&str> = d["reasons"]
        .as_array()
        .into_iter()
        .flatten()
        .map(txt)
        .collect();
    for x in r["reasons"].as_array().ok_or("OUTPUT_TYPE")? {
        let c = txt(&x["code"]);
        if !reasons.contains(c) && !HOST_REASONS.contains(&c) {
            return Err("UNDECLARED_REASON".into());
        }
    }
    let unknowns = r["unknowns"].as_array().ok_or("OUTPUT_TYPE")?;
    if matches!(txt(&r["status"]), "incomplete" | "review") && unknowns.is_empty() {
        return Err("MISSING_UNKNOWN".into());
    }
    let effects: BTreeSet<&str> = d["effects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(txt)
        .collect();
    for i in r["intents"].as_array().ok_or("OUTPUT_TYPE")? {
        if !effects.contains(txt(&i["kind"])) || !i["payload"].is_object() {
            return Err("UNDECLARED_EFFECT".into());
        }
        // The idempotency key is a Core id (ruling R26): it names the sink file.
        if !crate::registry::valid_id(txt(&i["key"])) {
            return Err("INTENT_KEY".into());
        }
    }
    let state_limit = d["limits"]["state_bytes"].as_u64().unwrap_or(0) as usize;
    if !r["state"].is_null() && r["state"].to_string().len() > state_limit {
        return Err("OUTPUT_LIMIT".into());
    }
    Ok(())
}

impl<'a> State<'a> {
    fn new(r: Run<'a>, prior_states: Value) -> Self {
        let plan = r.plan;
        let mut nodes = vec![];
        let mut by_id = BTreeMap::new();
        for (idx, id) in plan["order"].as_array().unwrap().iter().enumerate() {
            let _ = idx;
            let id = txt(id).to_owned();
            by_id.insert(id.clone(), idx);
            nodes.push(Node {
                entry: plan["nodes"][&id].clone(),
                id,
                st: St::Waiting,
                ready_at: 0,
                started: 0,
                earliest: 0,
                attempt: 0,
                attempts: vec![],
                call: Value::Null,
                input_hash: String::new(),
                cache_key: None,
                absent: Map::new(),
                values: None,
                next_state: Value::Null,
                status: String::new(),
                review_taint: false,
                reasons: json!([]),
                unknowns: json!([]),
                deferred: false,
                receipt: None,
            });
        }
        let seq = r.sequence;
        Self {
            r,
            prior_states,
            nodes,
            by_id,
            queue: VecDeque::new(),
            queue_peak: 0,
            deferred: 0,
            commits: 0,
            seq,
            cancelled: false,
            retries: 0,
            cached: 0,
            calls: 0,
            bytes_in: 0,
            bytes_out: 0,
            wall_us: 0,
            intents: vec![],
            rejected: vec![],
        }
    }

    fn stop_requested(&self) -> bool {
        self.r.cancel_after.is_some_and(|n| self.commits >= n)
            || self.r.cancel.is_some_and(|c| c.load(Ordering::SeqCst))
    }

    fn finite(&self) -> bool {
        matches!(txt(&self.r.plan["mode"]), "once" | "replay" | "what_if")
    }

    /// Availability of one wired source at clock `now`:
    /// Some(Ok((value, taint))), Some(Err(reason)) = settled absent, None = not yet known.
    fn source_state(&self, src: &str) -> Option<Result<(Value, bool), String>> {
        let (owner, port) = source(src);
        if owner == "input:" {
            return Some(match self.r.inputs.get(port) {
                Some(v) => Ok((v["value"].clone(), false)),
                None => Err("not_known_at_cutoff".into()),
            });
        }
        let n = &self.nodes[self.by_id[owner]];
        if n.st != St::Done {
            return None;
        }
        match &n.values {
            Some(v) => Some(
                v.get(port)
                    .map(|x| (x.clone(), n.review_taint))
                    .ok_or_else(|| "incomplete".into()),
            ),
            None => Some(Err(match n.status.as_str() {
                "muted" => "muted",
                "incomplete" | "skipped" => "incomplete",
                "refused" => "refused",
                "cancelled" => "cancelled",
                _ => "failed",
            }
            .into())),
        }
    }
    fn producer_done_at(&self, src: &str) -> Option<u64> {
        let (owner, _) = source(src);
        if owner == "input:" {
            return Some(0);
        }
        let n = &self.nodes[self.by_id[owner]];
        (n.st == St::Done).then(|| {
            n.receipt
                .as_ref()
                .and_then(|r| r["clock_end_ms"].as_u64())
                .unwrap_or(0)
        })
    }
}

fn cache_key(entry: &Value, call: &Value, plan: &Value) -> String {
    let pin = &entry["pin"];
    let mut clock = json!({"cutoff":call["cutoff"]});
    if pin["clock"] == "logical" {
        clock["logical_at"] = call["logical_at"].clone();
    }
    dg(
        &json!({"artifact_digest":pin["artifact_digest"],"descriptor_digest":pin["descriptor_digest"],
        "capability_version":pin["capability_version"],"config_digest":entry["config_digest"],
        "node":call["node"],"policy_digest":dg(&plan["policy"]),"inputs_digest":dg(&json!({"inputs":call["inputs"],"absent":call["absent"]})),
        "rights":{"free":pin["free"],"entitled":true},"clock":clock}),
    )
}

/// Run several project runs on one pool of `slots` workers, dispatching
/// round-robin across runs so a large team cannot starve a small one.
pub fn execute_many<'a>(
    runs: Vec<Run<'a>>,
    cat: &dyn Catalogue,
    slots: usize,
    timing: &Timing,
) -> Vec<Outcome> {
    execute_pool(runs, cat, slots, usize::MAX, timing)
}

/// As `execute_many`, with a pool-wide bound on ready work. A node whose
/// inputs are settled while the pool is full stays waiting and is counted as
/// deferred (backpressure); nothing is dropped.
pub fn execute_pool<'a>(
    runs: Vec<Run<'a>>,
    cat: &dyn Catalogue,
    slots: usize,
    pool_bound: usize,
    timing: &Timing,
) -> Vec<Outcome> {
    schedule(
        runs.into_iter()
            .map(|r| State::new(r, Value::Null))
            .collect(),
        cat,
        slots,
        pool_bound,
        timing,
    )
}

/// The stock host supplies the snapshot captured before this run.
pub(super) fn execute_with_state(
    r: Run,
    cat: &dyn Catalogue,
    timing: &Timing,
    prior: Value,
) -> Outcome {
    let slots = r.plan["profile"]["concurrency"].as_u64().unwrap_or(4) as usize;
    schedule(vec![State::new(r, prior)], cat, slots, usize::MAX, timing)
        .pop()
        .unwrap()
}

fn schedule(
    mut states: Vec<State<'_>>,
    cat: &dyn Catalogue,
    slots: usize,
    pool_bound: usize,
    timing: &Timing,
) -> Vec<Outcome> {
    let t0 = Instant::now();
    let mut now: u64 = 0;
    let mut running: usize = 0;
    let mut rr = 0usize;
    let slots = slots.clamp(1, 64);
    let pool_bound = pool_bound.max(1);
    let (send, finished) = std::sync::mpsc::sync_channel::<Done>(slots);
    std::thread::scope(|scope| {
        // Restore committed nodes (resume) before anything runs.
        for s in states.iter_mut() {
            let committed = s.r.committed.clone();
            for (id, rc) in committed {
                if let Some(&i) = s.by_id.get(&id) {
                    let n = &mut s.nodes[i];
                    n.st = St::Done;
                    n.status = txt(&rc["status"]).to_owned();
                    n.values = rc["values"].as_object().cloned();
                    n.review_taint = rc["review_taint"] == true;
                    n.receipt = Some(rc.clone());
                    n.absent = rc["absent"].as_object().cloned().unwrap_or_default();
                    now = now.max(rc["clock_end_ms"].as_u64().unwrap_or(0));
                    s.seq = s.seq.max(rc["seq"].as_u64().unwrap_or(0));
                }
            }
        }
        loop {
            // 1. Promote waiting nodes whose inputs are settled.
            let mut pool_ready: usize = states.iter().map(|s| s.queue.len()).sum();
            // Each unfinished run gets an equal share of the pool's ready bound.
            let active = states
                .iter()
                .filter(|s| !s.cancelled && s.nodes.iter().any(|n| n.st != St::Done))
                .count()
                .max(1);
            let share = if pool_bound == usize::MAX {
                usize::MAX
            } else {
                (pool_bound / active).max(1)
            };
            // Admission must follow the dispatch cursor too when the pool
            // has fewer ready places than there are active projects.
            for k in 0..states.len() {
                let ri = (rr + k) % states.len();
                let s = &mut states[ri];
                if s.cancelled {
                    continue;
                }
                let mut progressed = true;
                while progressed {
                    progressed = false;
                    for i in 0..s.nodes.len() {
                        if s.stop_requested() {
                            break;
                        }
                        // A requested checkpoint is a prefix of the plan, not
                        // the first N answers a particular CPU happens to return.
                        if let Some(limit) = s.r.cancel_after
                            && s.nodes[..i]
                                .iter()
                                .filter(|n| !s.r.committed.contains_key(&n.id))
                                .count()
                                >= limit
                        {
                            break;
                        }
                        if s.nodes[i].st != St::Waiting {
                            continue;
                        }
                        let entry = s.nodes[i].entry.clone();
                        if entry["muted"] == true {
                            let n = &mut s.nodes[i];
                            n.st = St::Done;
                            n.status = "muted".into();
                            n.ready_at = 0;
                            commit(s, i, 0, "muted", None, vec![]);
                            progressed = true;
                            continue;
                        }
                        let ins = entry["inputs"].as_object().unwrap();
                        let mut missing = vec![];
                        let mut all_required = true;
                        let mut req_ready = 0u64;
                        for (p, w) in ins {
                            if w["required"] != true {
                                continue;
                            }
                            if let Some(end) = s.producer_done_at(txt(&w["from"])) {
                                req_ready = req_ready.max(end);
                            }
                            match s.source_state(txt(&w["from"])) {
                                None => all_required = false,
                                Some(Err(reason)) => {
                                    missing.push(json!({"port":p,"from":w["from"],"reason":reason}))
                                }
                                Some(Ok(_)) => {}
                            }
                        }
                        // Wait for every wired producer in a finite plan, including
                        // one that may ultimately produce no value. A time budget
                        // makes sense only when inputs can keep arriving.
                        if !all_required
                            || (s.finite()
                                && ins
                                    .values()
                                    .any(|w| s.producer_done_at(txt(&w["from"])).is_none()))
                        {
                            continue;
                        }
                        // Measured completion order can free a worker, never
                        // decide a join. Only a dependency can advance the
                        // causal clock. A finite run has no optional deadline.
                        let wait = entry["fan_in"]["optional_ms"].as_u64().unwrap_or(0);
                        let deadline = if s.finite() {
                            u64::MAX
                        } else {
                            req_ready.saturating_add(wait)
                        };
                        let mut ready_at = req_ready;
                        let mut expired = BTreeSet::new();
                        let mut open = false;
                        for (port, w) in ins.iter().filter(|(_, w)| w["required"] != true) {
                            let src = txt(&w["from"]);
                            let completed = s.producer_done_at(src);
                            let earliest = completed
                                .unwrap_or_else(|| s.nodes[s.by_id[source(src).0]].earliest);
                            if earliest > deadline {
                                expired.insert(port);
                                ready_at = deadline;
                            } else if completed.is_some() {
                                ready_at = ready_at.max(earliest);
                            } else {
                                open = true;
                            }
                        }
                        if !missing.is_empty() {
                            let n = &mut s.nodes[i];
                            n.st = St::Done;
                            n.status = "skipped".into();
                            // Streaming nodes need no optional values if a required input failed.
                            let at = if deadline == u64::MAX {
                                ready_at
                            } else {
                                req_ready
                            };
                            n.ready_at = at;
                            commit(s, i, at, "skipped", None, missing);
                            progressed = true;
                            continue;
                        }
                        if open {
                            continue;
                        }
                        // Build the call with exactly what is settled now.
                        let mut inputs = Map::new();
                        let mut absent = Map::new();
                        let mut taint = false;
                        for (p, w) in ins {
                            if expired.contains(p) {
                                inputs.insert(p.clone(), Value::Null);
                                absent.insert(p.clone(), json!("expired"));
                                continue;
                            }
                            match s.source_state(txt(&w["from"])) {
                                Some(Ok((v, t))) => {
                                    taint |= t;
                                    inputs.insert(p.clone(), v);
                                }
                                Some(Err(reason)) => {
                                    inputs.insert(p.clone(), Value::Null);
                                    absent.insert(p.clone(), json!(reason));
                                }
                                None => {
                                    inputs.insert(p.clone(), Value::Null);
                                    absent.insert(p.clone(), json!("expired"));
                                }
                            }
                        }
                        let pin = &entry["pin"];
                        let call = json!({"schema":"bc.node-call/1","node":s.nodes[i].id,"capability":pin["capability"],
                            "capability_version":pin["capability_version"],"cutoff":s.r.plan["cutoff"],"logical_at":s.r.logical_at,
                            "sequence":s.r.event_seq,"config":entry["config"],"inputs":inputs,"absent":absent,
                            "prior_state":s.prior_states[&s.nodes[i].id]["state"]});
                        let n = &mut s.nodes[i];
                        n.input_hash = dg(&call);
                        n.absent = absent;
                        n.review_taint = taint;
                        n.ready_at = ready_at;
                        // A state transition must run even if its ordinary input
                        // matches a previous call. Never replay it from a value cache.
                        if entry["pure"] == true
                            && descriptor_ports(&entry, cat)
                                .is_some_and(|d| d["limits"]["state_bytes"] == 0)
                        {
                            let key = cache_key(&entry, &call, s.r.plan);
                            n.cache_key = Some(key.clone());
                            if let Some(hit) = s.r.cache.get(&key).cloned() {
                                n.call = call;
                                n.st = St::Done;
                                n.status = txt(&hit["status"]).to_owned();
                                n.values = hit["values"].as_object().cloned();
                                n.reasons = hit["reasons"].clone();
                                n.unknowns = hit["unknowns"].clone();
                                s.cached += 1;
                                commit(s, i, ready_at, "cached", Some(hit), vec![]);
                                progressed = true;
                                continue;
                            }
                        }
                        n.call = call;
                        // Bounded ready queue: excess stays waiting (backpressure).
                        if s.queue.len()
                            >= s.r.plan["profile"]["queue_bound"].as_u64().unwrap_or(32) as usize
                            || pool_ready >= pool_bound
                            || s.queue.len() >= share
                        {
                            if !s.nodes[i].deferred {
                                s.deferred += 1;
                                s.nodes[i].deferred = true;
                            }
                            continue;
                        }
                        pool_ready += 1;
                        s.nodes[i].st = St::Ready;
                        s.queue.push_back(i);
                        s.queue_peak = s.queue_peak.max(s.queue.len());
                    }
                }
            }
            // Cancellation.
            for s in states.iter_mut() {
                if s.stop_requested() {
                    s.cancelled = true;
                    for i in s.queue.drain(..).collect::<Vec<_>>() {
                        s.nodes[i].st = St::Waiting;
                    }
                }
            }
            // 2. Dispatch round-robin across runs.
            let mut batch: Vec<Job> = vec![];
            while running + batch.len() < slots {
                let n = states.len();
                let mut picked = None;
                for k in 0..n {
                    let ri = (rr + k) % n;
                    let state = &states[ri];
                    let active = state.nodes.iter().filter(|n| n.st == St::Running).count();
                    let cap = state.r.plan["profile"]["concurrency"].as_u64().unwrap_or(4) as usize;
                    if !state.cancelled
                        && !state.stop_requested()
                        && active < cap
                        && !state.queue.is_empty()
                    {
                        picked = Some(ri);
                        break;
                    }
                }
                let Some(ri) = picked else { break };
                rr = (ri + 1) % n;
                let s = &mut states[ri];
                let i = s.queue.pop_front().unwrap();
                let node = &mut s.nodes[i];
                node.st = St::Running;
                node.attempt += 1;
                node.started = node.ready_at.max(node.earliest);
                // A single slot is explicitly serial, including other projects.
                if slots == 1 {
                    node.started = node.started.max(now);
                }
                let cost = match timing {
                    Timing::Virtual(cost) => cost(&node.id, node.attempt),
                    _ => 1,
                };
                node.earliest = node.started.saturating_add(cost);
                s.calls += 1;
                s.bytes_in += node.call.to_string().len() as u64;
                batch.push(Job {
                    run: ri,
                    node: i,
                    attempt: node.attempt,
                    pin: node.entry["pin"].clone(),
                    call: node.call.clone(),
                });
            }
            // Physical slots are freed by completion, not by a batch
            // join. No worker can mutate project state or deliver effects.
            for job in batch {
                let tx = send.clone();
                let limits = descriptor_ports(&states[job.run].nodes[job.node].entry, cat)
                    .map(|d| d["limits"].clone())
                    .unwrap_or(Value::Null);
                let cap = limits["input_bytes"].as_u64().unwrap_or(32768) as usize;
                let limit = limits["wall_ms"].as_u64().unwrap_or(2000).min(2000);
                let n = &mut states[job.run].nodes[job.node];
                let over = n.earliest.saturating_sub(n.started) > limit;
                let start = n.started;
                n.earliest = n.earliest.min(start.saturating_add(limit));
                let end = n.earliest;
                running += 1;
                scope.spawn(move || {
                    let mut d = call_one(cat, job, cap);
                    if over
                        || d.duration_us > limit * 1000
                        || d.result.as_ref().err().map(String::as_str) == Some("TIMEOUT")
                    {
                        d.result = Err("timeout".into());
                        d.end = start.saturating_add(limit);
                    } else {
                        d.end = end;
                    }
                    tx.send(d).expect("coordinator available");
                });
            }
            if running == 0 {
                for s in &mut states {
                    s.cancelled |= s.stop_requested();
                }
                break;
            }
            let d = finished.recv().expect("one response per dispatched node");
            running -= 1;
            now = now.max(d.end);
            let s = &mut states[d.run];
            s.nodes[d.node].earliest = d.end;
            finish(s, d, cat);
        }
    });
    let wall = t0.elapsed().as_micros() as u64;
    states.into_iter().map(|s| conclude(s, now, wall)).collect()
}

/// A catalogue refusal is a host code, optionally followed by `SEP` and a
/// JSON object of wording (ruling R27: explanation, remedy, free path). The
/// code is what attempts and causes record; the wording is kept unchanged.
pub fn split_refusal(e: &str) -> (String, Option<Value>) {
    match e.split_once(super::SEP) {
        Some((code, extra)) => (
            code.to_owned(),
            serde_json::from_str::<Value>(extra)
                .ok()
                .filter(Value::is_object),
        ),
        None => (e.to_owned(), None),
    }
}

/// The words a team run gives for a call-time refusal (ruling R27): the
/// catalogue's own wording when it sent one, unchanged, else the words the
/// team preview (`team.plan`) gives for the same code and package.
fn refusal_words(code: &str, wording: Option<Value>, entry: &Value) -> Value {
    if let Some(w) = wording {
        return w;
    }
    let pin = &entry["pin"];
    let f = super::fault(
        match code {
            "COMPONENT_WITHDRAWN" => "COMPONENT_WITHDRAWN",
            "RIGHT_MISSING" => "RIGHT_MISSING",
            "FREE_ONLY" => "FREE_ONLY",
            "ENTITLEMENT_REQUIRED" => "ENTITLEMENT_REQUIRED",
            "BINDING_REQUIRED" => "BINDING_REQUIRED",
            "HOST_INCOMPATIBLE" => "HOST_INCOMPATIBLE",
            "MISSING_DEPENDENCY" => "MISSING_DEPENDENCY",
            _ => return Value::Null,
        },
        "",
        json!({"package":pin["package"],"version":pin["version"],"capability":pin["capability"]}),
    );
    json!({"explanation":f.message(),"remedy":f.remedy()})
}

fn call_one(cat: &dyn Catalogue, j: Job, cap: usize) -> Done {
    let t = Instant::now();
    let r = catch_unwind(AssertUnwindSafe(|| {
        if j.call.to_string().len() > cap {
            return Err("INPUT_LIMIT".into());
        }
        cat.invoke(&j.pin, &j.call)
    }));
    let (result, wording) = match r {
        Ok(Ok(v)) => (Ok(v), None),
        Ok(Err(e)) => {
            let (code, wording) = split_refusal(&e);
            (Err(code), wording)
        }
        Err(_) => (Err("crash".into()), None),
    };
    Done {
        run: j.run,
        node: j.node,
        attempt: j.attempt,
        result,
        wording,
        duration_us: t.elapsed().as_micros() as u64,
        end: 0,
    }
}

fn finish(s: &mut State, mut d: Done, cat: &dyn Catalogue) {
    if s.cancelled || s.stop_requested() {
        s.cancelled = true;
        // Results arriving after cancellation are discarded, not committed.
        s.nodes[d.node].st = St::Waiting;
        s.nodes[d.node].attempt = 0;
        return;
    }
    let i = d.node;
    let outcome = match &d.result {
        Ok(_) => "ok",
        Err(e) if matches!(e.as_str(), "crash" | "MODULE_FAILED") => "crash",
        Err(e) if e == "timeout" => "timeout",
        Err(_) => "host_error",
    };
    let started = s.nodes[i].started;
    s.nodes[i].attempts.push(json!({"attempt":d.attempt,"outcome":outcome,"duration_us":d.duration_us,"clock_start_ms":started,"clock_end_ms":d.end,
        "error":d.result.as_ref().err()}));
    s.wall_us += d.duration_us;
    // One retry with the same input hash for a crash or a timeout.
    if matches!(outcome, "crash" | "timeout") && d.attempt < 2 {
        s.retries += 1;
        s.nodes[i].st = St::Ready;
        s.queue.push_front(i);
        return;
    }
    let n = &mut s.nodes[i];
    n.st = St::Done;
    let (status, values, label, cause) = match d.result {
        Ok(r) => {
            let check = descriptor_ports(&n.entry, cat)
                .ok_or_else(|| "MISSING_DEPENDENCY".to_owned())
                .and_then(|desc| check_result(&desc, &r));
            match check {
                Err(cause) => ("error".to_owned(), None, "bad_result", Some(cause)),
                Ok(()) => {
                    let st = txt(&r["status"]).to_owned();
                    s.bytes_out += r.to_string().len() as u64;
                    // Intents: identity, idempotency and suppression.
                    let mut bad = None;
                    let mut mine = vec![];
                    for x in r["intents"].as_array().into_iter().flatten() {
                        let scope = format!("{}/{}/{}", s.r.project, n.id, txt(&x["kind"]));
                        let key = txt(&x["key"]).to_owned();
                        let intent = super::sha(format!("{scope}\n{key}").as_bytes());
                        let fp = dg(&x["payload"]);
                        let suppressed = s.r.suppress_effects || n.entry["shadow"] == true;
                        if !suppressed
                            && let Some(old) = s.r.ledger.get(&intent)
                            && *old != fp
                        {
                            bad = Some("KEY_REUSED".to_owned());
                            break;
                        }
                        let state = if suppressed {
                            "suppressed"
                        } else if s.r.review_effects {
                            "awaiting_review"
                        } else {
                            "intended"
                        };
                        let duplicate = !suppressed && s.r.ledger.contains_key(&intent);
                        mine.push(json!({"schema":"bc.effect-intent/1","intent":intent,"kind":x["kind"],"scope":scope,"key":key,
                            "fingerprint":fp,"payload":x["payload"],"run":s.r.run,"node":n.id,"state":state,"receipt":null,
                            "attempts":[],"duplicate":duplicate}));
                    }
                    match bad {
                        Some(cause) => ("error".to_owned(), None, "bad_result", Some(cause)),
                        None => {
                            s.intents.extend(mine);
                            let flows = matches!(st.as_str(), "ok" | "review");
                            if st == "review" {
                                n.review_taint = true;
                            }
                            n.reasons = r["reasons"].clone();
                            n.unknowns = r["unknowns"].clone();
                            if st == "ok" {
                                n.next_state = r["state"].clone();
                            }
                            let v = if flows {
                                r["outputs"].as_object().cloned()
                            } else {
                                None
                            };
                            (st, v, "called", None)
                        }
                    }
                }
            }
        }
        Err(e) => {
            let label = match e.as_str() {
                "crash" | "MODULE_FAILED" => "crash",
                "timeout" => "timeout",
                _ => "host_error",
            };
            let cause = match label {
                "timeout" => "TIMEOUT".to_string(),
                "crash" => "MODULE_FAILED".to_string(),
                _ => e,
            };
            if matches!(
                cause.as_str(),
                "INPUT_LIMIT" | "QUEUE_FULL" | "RIGHT_MISSING" | "COMPONENT_WITHDRAWN"
            ) {
                s.rejected
                    .push(json!({"node":n.id,"code":cause,"input_hash":n.input_hash}));
            }
            ("error".to_owned(), None, label, Some(cause))
        }
    };
    let n = &mut s.nodes[i];
    n.status = status;
    n.values = values;
    let end = d.end;
    let missing = cause
        .map(|c| {
            // A call-time refusal explains itself as the preview does (ruling R27).
            let words = if label == "host_error" {
                refusal_words(&c, d.wording.take(), &n.entry)
            } else {
                Value::Null
            };
            vec![json!({"cause":c,"words":words})]
        })
        .unwrap_or_default();
    commit(s, i, end, label, None, missing);
}

fn commit(
    s: &mut State,
    i: usize,
    clock_end: u64,
    outcome: &str,
    cached_from: Option<Value>,
    missing: Vec<Value>,
) {
    s.seq += 1;
    s.commits += 1;
    let n = &mut s.nodes[i];
    let values = n.values.clone().map(Value::Object).unwrap_or(Value::Null);
    let outputs: Map<String, Value> = n
        .values
        .iter()
        .flatten()
        .map(|(k, v)| (k.clone(), json!(dg(v))))
        .collect();
    let (cause, words, missing) =
        if matches!(outcome, "bad_result" | "host_error" | "timeout" | "crash") {
            let first = missing.first();
            (
                first.map(|m| m["cause"].clone()).unwrap_or(Value::Null),
                first.map(|m| m["words"].clone()).unwrap_or(Value::Null),
                vec![],
            )
        } else {
            (Value::Null, Value::Null, missing)
        };
    let mut detail = Map::new();
    if !cause.is_null() {
        if let Some(w) = words.as_object() {
            detail.extend(w.clone());
        }
        // The code and the cause are the host's; wording never replaces them.
        detail.insert(
            "code".into(),
            if cause == "BAD_FRAME" {
                cause.clone()
            } else {
                json!("BAD_RESULT")
            },
        );
        detail.insert("cause".into(), cause.clone());
    }
    let mut r = json!({"schema":"bc.node-receipt/1","run":s.r.run,"node":n.id,"seq":s.seq,
        "status":if outcome=="skipped"||outcome=="muted" {json!(outcome)} else {json!(n.status)},"outcome":outcome,
        "input_hash":if n.input_hash.is_empty(){Value::Null}else{json!(n.input_hash)},
        "cache_key":n.cache_key,"pin":n.entry["pin"],
        "output_digest":if values.is_null(){Value::Null}else{json!(dg(&values))},"outputs":outputs,"values":values,
        "reasons":n.reasons,"unknowns":n.unknowns,
        "absent":n.absent,"missing":missing,"late":[],"cached_from":cached_from.as_ref().map(|c|json!({"run":c["run"],"node":c["node"],"digest":c["digest"]})),
        "attempts":n.attempts,"clock_start_ms":n.ready_at.min(clock_end),"clock_end_ms":clock_end,
        "review_taint":n.review_taint,"shadow":n.entry["shadow"],
        "detail":if cause.is_null(){Value::Null}else{Value::Object(detail)}});
    if !n.next_state.is_null() || !n.call["prior_state"].is_null() {
        r["state"] = n.next_state.clone();
        r["prior_state_digest"] = json!(dg(&n.call["prior_state"]));
    }
    if outcome == "cached" {
        r["status"] = cached_from
            .as_ref()
            .map_or(json!("ok"), |c| c["status"].clone());
    }
    n.receipt = Some(r);
    // Sequence and late edges are sealed in plan order at the one
    // commit boundary, after all causal clocks are known.
}

/// What a replay must reproduce: the receipt without its run id, commit
/// sequence, attempt log and whether it was served from the cache. Two runs
/// of the same plan on the same input revisions, on any machine, give the
/// same content digest per node when the capabilities are deterministic.
pub fn content_digest(r: &Value) -> String {
    let mut body = r.clone();
    if let Some(o) = body.as_object_mut() {
        for k in [
            "digest",
            "content_digest",
            "run",
            "seq",
            "attempts",
            "outcome",
            "cached_from",
        ] {
            o.remove(k);
        }
    }
    dg(&body)
}

/// A receipt's digest covers everything except measured wall durations, so
/// the same inputs and pins give the same digest on any machine (contract 5.3).
pub fn receipt_digest(r: &Value) -> String {
    let mut body = r.clone();
    if let Some(o) = body.as_object_mut() {
        o.remove("digest");
    }
    for a in body["attempts"].as_array_mut().into_iter().flatten() {
        if let Some(o) = a.as_object_mut() {
            o.remove("duration_us");
        }
    }
    dg(&body)
}

fn conclude(mut s: State, now: u64, wall_us: u64) -> Outcome {
    let plan = s.r.plan;
    let mut receipts = vec![];
    let mut seq = s.r.sequence;
    for n in &s.nodes {
        if let Some(r) = &n.receipt {
            let mut receipt = r.clone();
            if !s.r.committed.contains_key(&n.id) {
                seq += 1;
                receipt["seq"] = json!(seq);
                let end = receipt["clock_end_ms"].as_u64().unwrap_or(0);
                let mut lates = vec![];
                for m in s.nodes.iter().filter(|m| m.st == St::Done) {
                    for (p, why) in &m.absent {
                        if why == "expired" && source(txt(&m.entry["inputs"][p]["from"])).0 == n.id
                        {
                            lates.push(json!({"consumer":m.id,"port":p,"by_ms":end.saturating_sub(m.ready_at)}));
                        }
                    }
                }
                receipt["late"] = json!(lates);
                receipt["content_digest"] = json!(content_digest(&receipt));
                receipt["digest"] = json!(receipt_digest(&receipt));
            }
            receipts.push(receipt);
        }
    }
    s.intents.sort_by_key(|e| s.by_id[txt(&e["node"])]);
    s.rejected.sort_by_key(|r| s.by_id[txt(&r["node"])]);
    // Team outputs and the missing set.
    let mut outputs = Map::new();
    let mut missing = vec![];
    let mut review = false;
    for o in plan["outputs"].as_array().unwrap() {
        let (owner, port) = source(txt(&o["from"]));
        let n = &s.nodes[s.by_id[owner]];
        match (&n.values, n.st == St::Done) {
            (Some(v), true) if v.contains_key(port) => {
                let val = v[port].clone();
                review |= n.review_taint && o["required"] == true;
                outputs.insert(txt(&o["name"]).to_owned(), json!({"value":val,"digest":dg(&val),"from":o["from"],"status":if n.review_taint{"review"}else{"ok"}}));
            }
            _ => {
                if o["required"] == true {
                    missing.push(json!({"output":o["name"],"from":o["from"],"node":owner,
                        "reason":if n.st!=St::Done{json!("not_run")}else if n.values.is_some(){json!("incomplete")}else{json!(n.status)},
                        "evidence":n.receipt.as_ref().map(|r|r["missing"].clone()).unwrap_or(json!([]))}));
                } else {
                    outputs.insert(
                        txt(&o["name"]).to_owned(),
                        json!({"value":null,"digest":null,"from":o["from"],"status":"absent"}),
                    );
                }
            }
        }
    }
    // Each missing output names the call-time refusals upstream of it, with
    // their words, so the run answer explains itself as the preview does
    // (ruling R27). Ordered by node id.
    for m in missing.iter_mut() {
        let mut seen = BTreeSet::new();
        let mut stack = vec![txt(&m["node"]).to_owned()];
        let mut refusals = BTreeMap::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let n = &s.nodes[s.by_id[&id]];
            if let Some(r) = n.receipt.as_ref().filter(|r| r["outcome"] == "host_error") {
                let mut x = r["detail"].clone();
                x["node"] = json!(id);
                refusals.insert(id.clone(), x);
            }
            for w in n.entry["inputs"].as_object().unwrap().values() {
                let (owner, _) = source(txt(&w["from"]));
                if owner != "input:" {
                    stack.push(owner.to_owned());
                }
            }
        }
        if !refusals.is_empty() {
            m["refusals"] = json!(refusals.into_values().collect::<Vec<_>>());
        }
    }
    // Retry scope: the root causes of the missing outputs (nodes that did not
    // produce, other than by being skipped) and everything downstream of them.
    let mut ancestors = BTreeSet::new();
    let mut stack: Vec<String> = missing.iter().map(|m| txt(&m["node"]).to_owned()).collect();
    while let Some(id) = stack.pop() {
        if !ancestors.insert(id.clone()) {
            continue;
        }
        for w in s.nodes[s.by_id[&id]].entry["inputs"]
            .as_object()
            .unwrap()
            .values()
        {
            let (owner, _) = source(txt(&w["from"]));
            if owner != "input:" {
                stack.push(owner.to_owned());
            }
        }
    }
    let roots: BTreeSet<String> = s
        .nodes
        .iter()
        .filter(|n| {
            ancestors.contains(&n.id)
                && (n.st != St::Done || (n.values.is_none() && n.status != "skipped"))
        })
        .map(|n| n.id.clone())
        .collect();
    let mut scope = roots.clone();
    let mut grew = true;
    while grew {
        grew = false;
        for n in &s.nodes {
            if scope.contains(&n.id) {
                continue;
            }
            if n.entry["inputs"]
                .as_object()
                .unwrap()
                .values()
                .any(|w| scope.contains(source(txt(&w["from"])).0))
            {
                scope.insert(n.id.clone());
                grew = true;
            }
        }
    }
    let retry_scope: Vec<&String> = s
        .nodes
        .iter()
        .map(|n| &n.id)
        .filter(|id| scope.contains(*id))
        .collect();
    let status = if s.cancelled && s.nodes.iter().any(|n| n.st != St::Done) {
        "cancelled"
    } else if !missing.is_empty() {
        "incomplete"
    } else if review {
        "review"
    } else {
        "complete"
    };
    let committed: Vec<&String> = s
        .nodes
        .iter()
        .filter(|n| n.st == St::Done)
        .map(|n| &n.id)
        .collect();
    let digests: Vec<Value> = receipts.iter().map(|r| r["digest"].clone()).collect();
    let checkpoint = json!({"id":format!("cp-{}-{}",s.r.run,committed.len()),"committed":committed,"seq":s.seq,"digest":dg(&json!(digests))});
    // Ruling R17: one entry per input the run read, ordered by name.
    let inputs_used: Vec<Value> =
        s.r.inputs
            .iter()
            .map(|(k, v)| json!({"name":k,"revision":v["revision"],"digest":dg(&v["value"])}))
            .collect();
    let mut run = json!({"schema":"bc.team-run/1","run":s.r.run,"project":s.r.project,"plan_digest":plan["plan_digest"],
        "graph_digest":plan["graph_digest"],"team_digest":plan["team_digest"],"mode":plan["mode"],"cutoff":plan["cutoff"],"logical_at":s.r.logical_at,
        "inputs":inputs_used,"inputs_digest":dg(&json!(inputs_used)),"event_seq":s.r.event_seq,"status":status,"outputs":outputs,"missing":missing,"retry_scope":retry_scope,
        "commit":{"from":s.r.sequence+1,"to":s.seq},"receipts":digests,
        "effects":s.intents.iter().map(|i|i["intent"].clone()).collect::<Vec<_>>(),"rejected":s.rejected,"checkpoint":checkpoint,
        "accounting":{"calls":s.calls,"cached":s.cached,"retries":s.retries,"bytes_in":s.bytes_in,"bytes_out":s.bytes_out,
            "call_wall_us":s.wall_us,"run_wall_us":wall_us,"clock_ms":now,"queue_peak":s.queue_peak,"deferred":s.deferred,"rejected":s.rejected.len()}});
    run["outputs_digest"] = json!(dg(&run["outputs"]));
    if s.prior_states.as_object().is_some_and(|v| !v.is_empty()) {
        run["prior_states"] = s.prior_states;
    }
    Outcome {
        run,
        receipts,
        intents: s.intents,
    }
}

/// One run on its own pool, with the plan's profile concurrency.
pub fn execute(r: Run, cat: &dyn Catalogue, timing: &Timing) -> Outcome {
    let slots = r.plan["profile"]["concurrency"].as_u64().unwrap_or(4) as usize;
    execute_many(vec![r], cat, slots, timing).pop().unwrap()
}

/// Choose, per input name, the latest revision known at or before the
/// cutoff (contract 5.5). Arrival order never matters: revisions are
/// ordered by `known_at`, then revision id.
pub fn select_inputs(log: &[Value], cutoff: Option<&str>) -> BTreeMap<String, Value> {
    select_refs(log.iter(), cutoff)
}

pub(super) fn select_refs<'a>(
    log: impl Iterator<Item = &'a Value>,
    cutoff: Option<&str>,
) -> BTreeMap<String, Value> {
    // Keep only borrowed candidates until the winner is known.
    let mut best: BTreeMap<&str, &Value> = BTreeMap::new();
    for x in log {
        let known = txt(&x["known_at"]);
        if cutoff.is_some_and(|c| known > c) {
            continue;
        }
        let name = txt(&x["name"]);
        let better = match best.get(name) {
            None => true,
            Some(b) => (known, txt(&x["revision"])) > (txt(&b["known_at"]), txt(&b["revision"])),
        };
        if better {
            best.insert(name, x);
        }
    }
    best.into_iter().map(|(name,x)|(name.to_owned(),json!({"revision":x["revision"],"known_at":x["known_at"],"value":x["value"],"corrects":x["corrects"]}))).collect()
}
