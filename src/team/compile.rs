//! Compile a canonical team into `bc.team-plan/1`. Writes nothing. Every
//! check runs before a run can start, in the order the contract states, and
//! the first failure wins so the same draft always gives the same answer.
use super::doc::{
    LOCAL_EFFECTS, REFUSED_EFFECTS, canonical, has_cutoff, in_range, port, valid_version,
};
use super::{Candidate, Catalogue, Fault, T, dg, fault, is_team_id, txt};
use crate::registry::valid_time;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub name: &'static str,
    pub max_nodes: usize,
    pub max_fanout: usize,
    pub max_depth: usize,
    pub max_inputs: usize,
    pub concurrency: usize,
    pub queue_bound: usize,
}
pub const STANDARD: Profile = Profile {
    name: "standard",
    max_nodes: 16,
    max_fanout: 8,
    max_depth: 8,
    max_inputs: 16,
    concurrency: 4,
    queue_bound: 32,
};
pub const LARGE: Profile = Profile {
    name: "large",
    max_nodes: 64,
    max_fanout: 8,
    max_depth: 16,
    max_inputs: 32,
    concurrency: 4,
    queue_bound: 64,
};
pub fn profile(name: &str) -> Profile {
    if name == "large" { LARGE } else { STANDARD }
}

/// Check the fields the runtime relies on in a `bc.capability/2` descriptor.
/// Returns the descriptor's ports with defaults filled in.
pub fn descriptor(d: &Value, path: &str) -> T<(Vec<Value>, Vec<Value>)> {
    let bad = |what: &str| fault("INVALID_CAPABILITY", path, json!({"field":what}));
    if d["schema"] != "bc.capability/2" {
        return Err(bad("schema"));
    }
    if !is_team_id(txt(&d["name"])) {
        return Err(bad("name"));
    }
    if valid_version(txt(&d["version"])).is_none() {
        return Err(bad("version"));
    }
    // Ruling R3: the kind lives in `execution.kind`; there is no top-level kind.
    let kind = txt(&d["execution"]["kind"]);
    if !matches!(kind, "builtin" | "data" | "module") || d.get("kind").is_some() {
        return Err(bad("execution/kind"));
    }
    if d["reasons"]
        .as_array()
        .is_none_or(|r| r.iter().any(|x| !is_team_id(txt(x))))
    {
        return Err(bad("reasons"));
    }
    let l = &d["limits"];
    for (k, max) in [
        ("input_bytes", 32768),
        ("output_bytes", 8192),
        ("state_bytes", 4096),
        ("wall_ms", 2000),
        ("memory_mib", 64),
    ] {
        if l[k].as_u64().is_none_or(|n| n > max) {
            return Err(bad(&format!("limits/{k}")));
        }
    }
    // Ruling R4: package capabilities are effect-free in v1. Only host
    // builtin sink nodes request effects.
    if d["effects"]
        .as_array()
        .is_none_or(|e| kind != "builtin" && !e.is_empty())
    {
        return Err(bad("effects"));
    }
    if !matches!(d.get("clock").map(txt), None | Some("none" | "logical")) {
        return Err(bad("clock"));
    }
    let mut sides = vec![];
    for (side, input) in [("inputs", true), ("outputs", false)] {
        let mut seen = BTreeSet::new();
        let mut ports = vec![];
        for (i, p) in d[side]
            .as_array()
            .ok_or_else(|| bad(side))?
            .iter()
            .enumerate()
        {
            let mut p = p.clone();
            if !input && let Some(o) = p.as_object_mut() {
                o.remove("required");
            }
            let c = port(&p, &format!("{path}/{side}/{i}"), "port", input)
                .map_err(|_| bad(&format!("{side}/{i}")))?;
            if kind != "builtin" && c["type_digest"].is_null() {
                return Err(bad(&format!("{side}/{i}/type_digest")));
            }
            if !seen.insert(txt(&c["port"]).to_owned()) {
                return Err(bad(&format!("{side}/{i}/port")));
            }
            ports.push(c);
        }
        sides.push(ports);
    }
    let outputs = sides.pop().unwrap();
    let inputs = sides.pop().unwrap();
    // A capability can't make its results less sensitive than what it reads.
    for (i, o) in outputs.iter().enumerate() {
        let out = txt(&o["classification"]);
        if inputs
            .iter()
            .any(|p| !derives(txt(&p["classification"]), out))
        {
            return Err(bad(&format!("outputs/{i}/classification")));
        }
    }
    Ok((inputs, outputs))
}

/// Where data of one classification may be wired. A port accepts its own
/// class or a less sensitive one: fictional, then public, then private.
/// Licensed data moves only between licensed ports. Wiring never widens rights.
pub fn flows(from: &str, to: &str) -> bool {
    from == to
        || matches!(
            (from, to),
            ("fictional", "public" | "private") | ("public", "private")
        )
}

/// Whether a capability that reads `input` may label a result `output`.
/// Results are never less sensitive than their inputs. A licensed result may
/// be computed from fictional or public data, never from private data, and
/// anything computed from licensed data stays licensed.
pub fn derives(input: &str, output: &str) -> bool {
    flows(input, output) || (output == "licensed" && matches!(input, "fictional" | "public"))
}

struct Resolved {
    cand: Candidate,
    inputs: BTreeMap<String, Value>,
    outputs: BTreeMap<String, Value>,
}

fn pick(cands: Vec<Candidate>, node: &Value, path: &str) -> T<Candidate> {
    let u = &node["use"];
    let detail = json!({"package":u["package"],"capability":u["capability"],"range":u["range"]});
    if cands.is_empty() {
        return Err(fault("MISSING_DEPENDENCY", path, detail));
    }
    let mut fit: Vec<Candidate> = cands
        .iter()
        .filter(|c| in_range(&c.version, &u["range"]))
        .cloned()
        .collect();
    if fit.is_empty() {
        let mut d = detail;
        d["available"] = json!(
            cands
                .iter()
                .map(|c| c.version.clone())
                .collect::<BTreeSet<_>>()
        );
        return Err(fault("INCOMPATIBLE_DEPENDENCY", path, d));
    }
    fit.sort_by_key(|c| std::cmp::Reverse(valid_version(&c.version)));
    for w in fit.windows(2) {
        if w[0].version == w[1].version && w[0].artifact_digest != w[1].artifact_digest {
            return Err(fault(
                "IDENTITY_CONFLICT",
                path,
                json!({"package":u["package"],"version":w[0].version}),
            ));
        }
    }
    match fit.iter().find(|c| !c.withdrawn) {
        Some(c) => Ok(c.clone()),
        None => Err(fault(
            "COMPONENT_WITHDRAWN",
            path,
            json!({"package":u["package"],"version":fit[0].version}),
        )),
    }
}

fn edge_check(producer: &Value, consumer: &Value, from: &str, to: &str, path: &str) -> T<()> {
    let mismatch = |code: &'static str, k: &str| {
        Err(fault(
            code,
            path,
            json!({"producer":from,"consumer":to,"field":k,"expected":consumer[k],"actual":producer[k]}),
        ))
    };
    if producer["type"] != consumer["type"] {
        return mismatch("PORT_TYPE_MISMATCH", "type");
    }
    if !producer["type_digest"].is_null()
        && !consumer["type_digest"].is_null()
        && producer["type_digest"] != consumer["type_digest"]
    {
        return mismatch("PORT_TYPE_MISMATCH", "type_digest");
    }
    for (k, code) in [
        ("unit", "UNIT_MISMATCH"),
        ("currency", "CURRENCY_MISMATCH"),
        ("time_domain", "TIME_DOMAIN_MISMATCH"),
    ] {
        if producer[k] != consumer[k] {
            return mismatch(code, k);
        }
    }
    if producer["nullable"] == true && consumer["nullable"] != true {
        return mismatch("NULLABILITY_MISMATCH", "nullable");
    }
    let ok = matches!(
        (txt(&producer["cardinality"]), txt(&consumer["cardinality"])),
        ("one", "one") | ("one", "optional") | ("optional", "optional") | ("many", "many")
    );
    if !ok {
        return mismatch("CARDINALITY_MISMATCH", "cardinality");
    }
    if !flows(
        txt(&producer["classification"]),
        txt(&consumer["classification"]),
    ) {
        return mismatch("CLASSIFICATION_MISMATCH", "classification");
    }
    if producer["purpose"] != consumer["purpose"] {
        return mismatch("PURPOSE_MISMATCH", "purpose");
    }
    Ok(())
}

/// Deterministic cycle report: the first cycle found walking ids ascending,
/// rotated to start at its smallest id.
fn find_cycle(succ: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
    fn walk(
        n: &str,
        succ: &BTreeMap<String, BTreeSet<String>>,
        stack: &mut Vec<String>,
        done: &mut BTreeSet<String>,
    ) -> Option<Vec<String>> {
        if let Some(i) = stack.iter().position(|x| x == n) {
            return Some(stack[i..].to_vec());
        }
        if done.contains(n) {
            return None;
        }
        stack.push(n.to_owned());
        for m in succ.get(n).into_iter().flatten() {
            if let Some(c) = walk(m, succ, stack, done) {
                return Some(c);
            }
        }
        stack.pop();
        done.insert(n.to_owned());
        None
    }
    let mut done = BTreeSet::new();
    for n in succ.keys() {
        if let Some(mut c) = walk(n, succ, &mut vec![], &mut done) {
            let i = (0..c.len()).min_by_key(|i| c[*i].clone()).unwrap_or(0);
            c.rotate_left(i);
            return c;
        }
    }
    vec![]
}

fn split_source(s: &str) -> (&str, &str) {
    match s.strip_prefix("input:") {
        Some(name) => ("input:", name),
        None => s.split_once('.').unwrap_or((s, "")),
    }
}

/// Compile a `team/1` draft. `mode` and `cutoff` override the document's.
pub fn compile(draft: &Value, cat: &dyn Catalogue, mode: Option<&str>, cutoff: Option<&str>) -> T {
    let c = canonical(draft)?;
    let t = &c["team"];
    let prof = profile(txt(&t["profile"]));
    let mode = mode.unwrap_or(txt(&t["mode"]));
    if !super::doc::MODES.contains(&mode) {
        return Err(fault(
            "UNSUPPORTED_DRAFT",
            "/args/mode",
            json!({"invalid":"mode"}),
        ));
    }
    let cutoff = match cutoff {
        Some(_) if !has_cutoff(mode) => {
            return Err(fault(
                "UNSUPPORTED_DRAFT",
                "/args/cutoff",
                json!({"reason":"cutoff-without-replay","mode":mode}),
            ));
        }
        Some(x) if valid_time(x) => json!(x),
        Some(_) => {
            return Err(fault(
                "UNSUPPORTED_DRAFT",
                "/args/cutoff",
                json!({"invalid":"time"}),
            ));
        }
        // A per-run mode without a cutoff drops the document's cutoff; the plan records null.
        None if !has_cutoff(mode) => Value::Null,
        None => t["cutoff"].clone(),
    };
    if cutoff.is_null() && has_cutoff(mode) {
        return Err(fault(
            "UNSUPPORTED_DRAFT",
            "/team/cutoff",
            json!({"missing":"cutoff","mode":mode}),
        ));
    }
    let nodes: BTreeMap<String, &Value> = t["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (txt(&n["id"]).to_owned(), n))
        .collect();
    let inputs: BTreeMap<String, &Value> = t["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| (txt(&n["name"]).to_owned(), n))
        .collect();

    // 2. Graph shape.
    if nodes.len() > prof.max_nodes {
        return Err(fault(
            "GRAPH_TOO_LARGE",
            "/team/nodes",
            json!({"profile":prof.name,"limit":format!("nodes <= {}",prof.max_nodes),"actual":nodes.len()}),
        ));
    }
    if inputs.len() > prof.max_inputs {
        return Err(fault(
            "GRAPH_TOO_LARGE",
            "/team/inputs",
            json!({"profile":prof.name,"limit":format!("inputs <= {}",prof.max_inputs),"actual":inputs.len()}),
        ));
    }
    let mut preds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut succ: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut fan: BTreeMap<String, usize> = BTreeMap::new();
    for (id, n) in &nodes {
        preds.entry(id.clone()).or_default();
        succ.entry(id.clone()).or_default();
        for (p, src) in n["in"].as_object().unwrap() {
            let s = txt(src);
            let (owner, _) = split_source(s);
            let path = format!("/team/nodes/{id}/in/{p}");
            if owner == "input:" {
                if !inputs.contains_key(split_source(s).1) {
                    return Err(fault(
                        "DANGLING_INPUT",
                        path,
                        json!({"consumer":format!("{id}.{p}"),"source":s}),
                    ));
                }
            } else if !nodes.contains_key(owner) {
                return Err(fault(
                    "DANGLING_INPUT",
                    path,
                    json!({"consumer":format!("{id}.{p}"),"source":s}),
                ));
            } else {
                preds.get_mut(id).unwrap().insert(owner.to_owned());
                succ.entry(owner.to_owned()).or_default().insert(id.clone());
            }
            let count = fan.entry(s.to_owned()).or_default();
            *count += 1;
            if *count > prof.max_fanout {
                return Err(fault(
                    "FANOUT_LIMIT",
                    path,
                    json!({"source":s,"limit":prof.max_fanout}),
                ));
            }
        }
    }
    for o in t["outputs"].as_array().unwrap() {
        let (owner, p) = split_source(txt(&o["from"]));
        if !nodes.contains_key(owner) {
            return Err(fault(
                "DANGLING_OUTPUT",
                format!("/team/outputs/{}/from", txt(&o["name"])),
                json!({"node":owner,"port":p}),
            ));
        }
    }
    let mut order = vec![];
    let mut left = preds.clone();
    let mut ready: BTreeSet<String> = left
        .iter()
        .filter(|(_, p)| p.is_empty())
        .map(|(k, _)| k.clone())
        .collect();
    while let Some(n) = ready.pop_first() {
        left.remove(&n);
        for m in succ.get(&n).into_iter().flatten() {
            if let Some(p) = left.get_mut(m) {
                p.remove(&n);
                if p.is_empty() {
                    ready.insert(m.clone());
                }
            }
        }
        order.push(n);
    }
    if !left.is_empty() {
        let rest: BTreeMap<String, BTreeSet<String>> = succ
            .iter()
            .filter(|(k, _)| left.contains_key(*k))
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.iter()
                        .filter(|x| left.contains_key(*x))
                        .cloned()
                        .collect(),
                )
            })
            .collect();
        let cycle = find_cycle(&rest);
        return Err(fault(
            "GRAPH_CYCLE",
            format!("/team/nodes/{}", cycle.first().map_or("", |s| s.as_str())),
            json!({"cycle":cycle}),
        ));
    }
    let mut layer: BTreeMap<String, usize> = BTreeMap::new();
    for n in &order {
        let l = preds[n].iter().map(|p| layer[p] + 1).max().unwrap_or(0);
        layer.insert(n.clone(), l);
    }
    let depth = layer.values().max().map_or(0, |m| m + 1);
    if depth > prof.max_depth {
        return Err(fault(
            "GRAPH_TOO_LARGE",
            "/team/nodes",
            json!({"profile":prof.name,"limit":format!("depth <= {}",prof.max_depth),"actual":depth}),
        ));
    }

    // 3. Resolution.
    let mut resolved: BTreeMap<String, Option<Resolved>> = BTreeMap::new();
    let mut unresolved: BTreeMap<String, Fault> = BTreeMap::new();
    for (id, n) in &nodes {
        let path = format!("/team/nodes/{id}/use");
        let muted = n["muted"] == true;
        let attempt = (|| -> T<Resolved> {
            let cand = pick(
                cat.candidates(txt(&n["use"]["package"]), txt(&n["use"]["capability"])),
                n,
                &path,
            )?;
            if !muted && !cand.entitled {
                return Err(fault(
                    "RIGHT_MISSING",
                    &path,
                    json!({"package":cand.package,"version":cand.version}),
                ));
            }
            if !muted && c["free_only"] == true && !cand.free {
                return Err(fault(
                    "FREE_ONLY",
                    &path,
                    json!({"package":cand.package,"version":cand.version}),
                ));
            }
            let (ins, outs) = descriptor(&cand.descriptor, &path)?;
            if cand.descriptor["name"] != n["use"]["capability"] {
                return Err(fault(
                    "MISSING_CAPABILITY",
                    &path,
                    json!({"package":cand.package,"capability":n["use"]["capability"]}),
                ));
            }
            Ok(Resolved {
                inputs: ins
                    .into_iter()
                    .map(|p| (txt(&p["port"]).to_owned(), p))
                    .collect(),
                outputs: outs
                    .into_iter()
                    .map(|p| (txt(&p["port"]).to_owned(), p))
                    .collect(),
                cand,
            })
        })();
        match attempt {
            Ok(r) => {
                resolved.insert(id.clone(), Some(r));
            }
            // A muted node may be missing entirely: the free project stays valid.
            Err(f) if muted => {
                unresolved.insert(id.clone(), f);
                resolved.insert(id.clone(), None);
            }
            Err(f) => return Err(f),
        }
    }

    // 4. Wiring.
    let producer_port = |s: &str| -> Option<Value> {
        let (owner, p) = split_source(s);
        if owner == "input:" {
            let mut x = inputs[p].clone();
            x["port"] = x["name"].clone();
            return Some(x);
        }
        resolved[owner]
            .as_ref()
            .and_then(|r| r.outputs.get(p).cloned())
    };
    for id in &order {
        let n = nodes[id];
        let Some(r) = &resolved[id] else { continue };
        if n["muted"] == true {
            continue;
        }
        for (p, port) in &r.inputs {
            if port["required"] == true && n["in"].get(p).is_none() {
                return Err(fault(
                    "MISSING_INPUT",
                    format!("/team/nodes/{id}/in/{p}"),
                    json!({"node":id,"port":p}),
                ));
            }
        }
        for (p, src) in n["in"].as_object().unwrap() {
            let s = txt(src);
            let path = format!("/team/nodes/{id}/in/{p}");
            let Some(consumer) = r.inputs.get(p) else {
                return Err(fault(
                    "DANGLING_INPUT",
                    path,
                    json!({"consumer":format!("{id}.{p}"),"source":s,"port":p}),
                ));
            };
            let (owner, op) = split_source(s);
            if owner != "input:" && resolved[owner].is_none() {
                continue; // muted and unresolved: absent at run time
            }
            let Some(producer) = producer_port(s) else {
                return Err(fault(
                    "DANGLING_OUTPUT",
                    path,
                    json!({"node":owner,"port":op}),
                ));
            };
            edge_check(&producer, consumer, s, &format!("{id}.{p}"), &path)?;
        }
    }
    for o in t["outputs"].as_array().unwrap() {
        let (owner, p) = split_source(txt(&o["from"]));
        if let Some(r) = &resolved[owner]
            && !r.outputs.contains_key(p)
        {
            return Err(fault(
                "DANGLING_OUTPUT",
                format!("/team/outputs/{}/from", txt(&o["name"])),
                json!({"node":owner,"port":p}),
            ));
        }
    }

    // 5. Optional reach and mute reach.
    let mut maybe_absent: BTreeMap<String, bool> = BTreeMap::new();
    let mut mute_reach: BTreeMap<String, bool> = BTreeMap::new();
    for id in &order {
        let n = nodes[id];
        let mut absent = n["optional"] == true;
        let mut muted = n["muted"] == true;
        if let Some(r) = &resolved[id] {
            for (p, src) in n["in"].as_object().unwrap() {
                let s = txt(src);
                let (owner, iname) = split_source(s);
                let required = r.inputs.get(p).is_some_and(|x| x["required"] == true);
                if !required {
                    continue;
                }
                let up_absent = if owner == "input:" {
                    inputs[iname]["required"] == false
                } else {
                    maybe_absent[owner]
                };
                let up_muted = owner != "input:" && mute_reach[owner];
                if up_absent && n["optional"] != true && !muted {
                    return Err(fault(
                        "AMBIGUOUS_JOIN",
                        format!("/team/nodes/{id}/in/{p}"),
                        json!({"producer":s,"consumer":format!("{id}.{p}")}),
                    ));
                }
                absent |= up_absent;
                muted |= up_muted;
            }
        }
        maybe_absent.insert(id.clone(), absent);
        mute_reach.insert(id.clone(), muted);
    }
    for o in t["outputs"].as_array().unwrap() {
        let (owner, _) = split_source(txt(&o["from"]));
        if o["required"] == true && maybe_absent[owner] {
            return Err(fault(
                "AMBIGUOUS_JOIN",
                format!("/team/outputs/{}/from", txt(&o["name"])),
                json!({"producer":o["from"],"consumer":format!("output:{}",txt(&o["name"]))}),
            ));
        }
    }

    // 6. Shadow nodes feed only shadow nodes.
    for id in &order {
        let n = nodes[id];
        if n["shadow"] == true {
            continue;
        }
        for (p, src) in n["in"].as_object().unwrap() {
            let (owner, _) = split_source(txt(src));
            if owner != "input:" && nodes[owner]["shadow"] == true {
                return Err(fault(
                    "SHADOW_FEEDS_LIVE",
                    format!("/team/nodes/{id}/in/{p}"),
                    json!({"producer":src,"consumer":format!("{id}.{p}")}),
                ));
            }
        }
    }
    for o in t["outputs"].as_array().unwrap() {
        let (owner, _) = split_source(txt(&o["from"]));
        if nodes[owner]["shadow"] == true {
            return Err(fault(
                "SHADOW_FEEDS_LIVE",
                format!("/team/outputs/{}/from", txt(&o["name"])),
                json!({"producer":o["from"],"consumer":format!("output:{}",txt(&o["name"]))}),
            ));
        }
    }

    // 7. Effects.
    let allowed: BTreeSet<&str> = t["effects"].as_array().unwrap().iter().map(txt).collect();
    let forbidden: BTreeSet<&str> = t["forbidden"].as_array().unwrap().iter().map(txt).collect();
    if let Some(e) = allowed.iter().find(|e| REFUSED_EFFECTS.contains(e)) {
        return Err(fault(
            "FORBIDDEN_EFFECT",
            "/team/effects",
            json!({"effect":e,"node":null,"reason":"refused by this host"}),
        ));
    }
    for id in &order {
        let Some(r) = &resolved[id] else { continue };
        if nodes[id]["muted"] == true {
            continue;
        }
        for e in r.cand.descriptor["effects"].as_array().unwrap() {
            let e = txt(e);
            let path = format!("/team/nodes/{id}/use");
            if !LOCAL_EFFECTS.contains(&e) && !REFUSED_EFFECTS.contains(&e) {
                return Err(fault(
                    "UNSUPPORTED_EFFECT",
                    path,
                    json!({"node":id,"effect":e}),
                ));
            }
            if forbidden.contains(e) || REFUSED_EFFECTS.contains(&e) {
                return Err(fault(
                    "FORBIDDEN_EFFECT",
                    path,
                    json!({"node":id,"effect":e}),
                ));
            }
            if !allowed.contains(e) {
                return Err(fault("HIDDEN_EFFECT", path, json!({"node":id,"effect":e})));
            }
        }
    }

    // Plan.
    let mut layers: Vec<Vec<String>> = vec![vec![]; depth];
    for n in &order {
        layers[layer[n]].push(n.clone());
    }
    let mut plan_nodes = Map::new();
    let mut graph_nodes = Map::new();
    let mut budget = [0u64; 4];
    for id in &order {
        let n = nodes[id];
        let r = resolved[id].as_ref();
        let pin = r.map(|r| {
            let d = &r.cand.descriptor;
            let mut types = Map::new();
            for (p, x) in r.inputs.iter().chain(r.outputs.iter()) {
                types.insert(p.clone(), x["type_digest"].clone());
            }
            json!({"package":r.cand.package,"version":r.cand.version,"kind":r.cand.kind,
                "artifact_digest":r.cand.artifact_digest,"descriptor_digest":dg(d),
                "capability":d["name"],"capability_version":d["version"],"free":r.cand.free,
                "clock":d.get("clock").cloned().unwrap_or(json!("none")),"type_digests":types})
        });
        let mut ins = Map::new();
        let (mut req, mut opt) = (vec![], vec![]);
        for (p, src) in n["in"].as_object().unwrap() {
            let required = r.is_none_or(|r| r.inputs.get(p).is_some_and(|x| x["required"] == true));
            ins.insert(p.clone(), json!({"from":src,"required":required}));
            if required {
                req.push(p.clone())
            } else {
                opt.push(p.clone())
            }
        }
        let effects = r.map_or(json!([]), |r| r.cand.descriptor["effects"].clone());
        if let (Some(r), false) = (r, n["muted"] == true) {
            let l = &r.cand.descriptor["limits"];
            budget[0] += 1;
            budget[1] += l["wall_ms"].as_u64().unwrap_or(0);
            budget[2] += l["input_bytes"].as_u64().unwrap_or(0);
            budget[3] += l["output_bytes"].as_u64().unwrap_or(0);
        }
        let wait = if matches!(mode, "once" | "replay" | "what_if") {
            "all_wired"
        } else {
            "all_required"
        };
        let entry = json!({"pin":pin,"inputs":ins,
            "fan_in":{"required":req,"optional":opt,"order":n["in"].as_object().unwrap().keys().collect::<Vec<_>>(),"wait":wait,"optional_ms":n["wait"]["optional_ms"]},
            "optional":n["optional"],"muted":n["muted"],"shadow":n["shadow"],"recipe":n["recipe"],"config":n["config"],"config_digest":dg(&n["config"]),
            "effects":effects.clone(),"pure":effects.as_array().is_some_and(|e|e.is_empty()),
            "outputs":r.map_or(json!([]),|r|json!(r.outputs.keys().collect::<Vec<_>>())),
            "may_be_absent":maybe_absent[id],"blocked_by_mute":mute_reach[id] && n["muted"]!=true,
            "unresolved":unresolved.get(id).map(|f|f.to_json())});
        graph_nodes.insert(id.clone(), json!({"pin":entry["pin"],"inputs":n["in"],"optional":n["optional"],"muted":n["muted"],"shadow":n["shadow"],"config_digest":entry["config_digest"]}));
        plan_nodes.insert(id.clone(), entry);
    }
    let graph_digest = dg(&json!({"nodes":graph_nodes,"outputs":t["outputs"]}));
    let mut plan = json!({"schema":"bc.team-plan/1","team_digest":c["team_digest"],"graph_digest":graph_digest,
        "profile":{"name":prof.name,"max_nodes":prof.max_nodes,"max_fanout":prof.max_fanout,"max_depth":prof.max_depth,
                   "max_inputs":prof.max_inputs,"concurrency":prof.concurrency,"queue_bound":prof.queue_bound},
        "mode":mode,"cutoff":cutoff,"order":order,"layers":layers,"nodes":plan_nodes,
        "inputs":t["inputs"],"outputs":t["outputs"],"policy":t["policy"],
        "effects":{"allowed":t["effects"],"forbidden":t["forbidden"]},
        "budget":{"nodes":budget[0],"calls_per_event":budget[0],"wall_ms_per_event":budget[1],"input_bytes_per_event":budget[2],"output_bytes_per_event":budget[3]},
        "writes":["bc.team-run/1","bc.node-receipt/1","bc.effect-intent/1"]});
    plan["plan_digest"] = json!(dg(&plan));
    Ok(plan)
}

#[cfg(test)]
mod classification_tests {
    use super::*;

    fn judge() -> Value {
        let f: Value = serde_json::from_str(include_str!("fixtures/three-bot-team.json")).unwrap();
        f["capabilities"][1]["descriptor"].clone()
    }
    fn port_of(class: &str) -> Value {
        json!({"type":"bc.type/verdict-1","type_digest":null,"cardinality":"one","unit":null,
            "currency":null,"time_domain":"utc","nullable":false,"classification":class,"purpose":"review"})
    }

    #[test]
    fn wiring_accepts_its_own_class_or_less_sensitive_data() {
        let ok = [
            ("fictional", "fictional"),
            ("fictional", "public"),
            ("fictional", "private"),
            ("public", "public"),
            ("public", "private"),
            ("private", "private"),
            ("licensed", "licensed"),
        ];
        let refused = [
            ("public", "fictional"),
            ("private", "public"),
            ("private", "fictional"),
            ("licensed", "public"),
            ("licensed", "private"),
            ("public", "licensed"),
            ("fictional", "licensed"),
            ("private", "licensed"),
        ];
        for (from, to) in ok {
            assert!(flows(from, to), "{from} -> {to} should be allowed");
            assert!(edge_check(&port_of(from), &port_of(to), "a.x", "b.y", "/p").is_ok());
        }
        for (from, to) in refused {
            assert!(!flows(from, to), "{from} -> {to} should be refused");
            let e = edge_check(&port_of(from), &port_of(to), "a.x", "b.y", "/p").unwrap_err();
            assert_eq!(e.code, "CLASSIFICATION_MISMATCH");
        }
    }

    #[test]
    fn results_are_never_less_sensitive_than_inputs() {
        // The fixture's defaults: fictional in, fictional out.
        assert!(descriptor(&judge(), "/c").is_ok());
        let with = |input: &str, output: &str| {
            let mut d = judge();
            d["inputs"][0]["classification"] = json!(input);
            d["outputs"][0]["classification"] = json!(output);
            descriptor(&d, "/c")
        };
        for (i, o) in [
            ("fictional", "public"),
            ("public", "private"),
            ("public", "licensed"),
            ("fictional", "licensed"),
            ("licensed", "licensed"),
            ("private", "private"),
        ] {
            assert!(with(i, o).is_ok(), "{i} in, {o} out should be allowed");
        }
        for (i, o) in [
            ("private", "public"),
            ("public", "fictional"),
            ("licensed", "public"),
            ("licensed", "private"),
            ("private", "licensed"),
        ] {
            let e = with(i, o).unwrap_err();
            assert_eq!(e.code, "INVALID_CAPABILITY", "{i} in, {o} out");
            assert_eq!(e.detail["field"], "outputs/0/classification");
        }
    }
}
