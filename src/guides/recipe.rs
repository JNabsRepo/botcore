//! Ruling R6 · the documented step from a semantic recipe to a `team/1` draft.
//!
//! A recipe (contracts/Examples.json `recipe`) names what each node does
//! (`rule_reader`) and where its inputs come from, in order. A `team/1` draft
//! names an exact package, a version range and one source per input port. This
//! step turns the first into the second using only the capability descriptors
//! the assistant can already see, and refuses to guess: anything it cannot
//! settle is returned as an unknown and the draft is withheld, which is the
//! recipe's own `on_missing_required: incomplete`. It reads nothing and
//! writes nothing. `team.plan` (or `team::compile`) then checks the draft.
use serde_json::{Map, Value, json};

/// One capability an assistant can see: `{package, version, free, descriptor}`
/// with a `bc.capability/2` descriptor, as package listings and the host's
/// builtin catalogue describe it.
pub type Available = Value;

fn txt(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn unknown(fact: String, why: String, resolve: &str) -> Value {
    json!({"fact":fact,"why":why,"resolve":resolve})
}
fn major_after(version: &str) -> Option<String> {
    let v = crate::team::doc::valid_version(version)?;
    Some(format!("{}.0.0", v[0] + 1))
}

/// The capabilities the host serves itself, in the same shape.
pub fn builtins() -> Vec<Available> {
    crate::team::demo::BUILTINS
        .iter()
        .map(|b| json!({"package":b.package,"version":b.version,"free":b.free,"descriptor":(b.descriptor)()}))
        .collect()
}

pub fn draft(recipe: &Value, available: &[Available], cutoff: Option<&str>) -> Value {
    let mut unknowns = vec![];
    let free_only = recipe["free_only"] == true;
    let nodes = list(&recipe["nodes"]);
    if recipe["node_types_are_semantic"] != true || nodes.is_empty() {
        unknowns.push(unknown(
            "recipe.nodes".into(),
            "This step reads recipes whose nodes name semantic capabilities.".into(),
            "Set node_types_are_semantic to true, or write the team/1 draft directly.",
        ));
    }
    // 1. Pick one package per semantic name. Never choose between two.
    let mut chosen: Map<String, Value> = Map::new();
    for n in nodes {
        let id = txt(&n["id"]);
        let semantic = txt(&n["capability"]);
        let name = semantic.replace('_', "-");
        let mut fits: Vec<&Value> = available
            .iter()
            .filter(|c| c["descriptor"]["name"] == name.as_str())
            .filter(|c| !free_only || c["free"] == true)
            .filter(|c| n.get("package").is_none() || c["package"] == n["package"])
            .collect();
        // The newest version of each package; packages stay distinct.
        fits.sort_by_key(|c| {
            crate::team::doc::valid_version(txt(&c["version"])).unwrap_or_default()
        });
        let mut by_package: Map<String, Value> = Map::new();
        for c in fits {
            by_package.insert(txt(&c["package"]).into(), c.clone());
        }
        match by_package.len() {
            1 => {
                let c = by_package.values().next().unwrap().clone();
                chosen.insert(id.into(), c);
            }
            0 => unknowns.push(unknown(
                format!("{id}.capability"),
                format!(
                    "No {}package you can use provides {name}.",
                    if free_only { "free " } else { "" }
                ),
                "Install a package that provides it, or drop the node and accept an incomplete answer.",
            )),
            _ => unknowns.push(unknown(
                format!("{id}.capability"),
                format!(
                    "More than one package provides {name}: {}.",
                    by_package.keys().cloned().collect::<Vec<_>>().join(", ")
                ),
                "Choose one: add \"package\" to this recipe node.",
            )),
        }
    }
    // 2. Wire each node: node outputs by type, then outside inputs in order.
    let mut team_inputs: Vec<(String, String)> = vec![];
    let mut consumed: Vec<String> = vec![];
    let mut team_nodes = vec![];
    for n in nodes {
        let id = txt(&n["id"]);
        let Some(c) = chosen.get(id) else { continue };
        let d = &c["descriptor"];
        let ports = list(&d["inputs"]);
        let mut wiring: Map<String, Value> = Map::new();
        let mut outside = vec![];
        for source in list(&n["inputs"]).iter().map(txt) {
            let Some((from, port)) = source
                .split_once('.')
                .filter(|(f, _)| chosen.contains_key(*f) || nodes.iter().any(|m| m["id"] == *f))
            else {
                outside.push(source);
                continue;
            };
            consumed.push(source.into());
            let Some(producer) = chosen.get(from) else {
                unknowns.push(unknown(
                    format!("{id}.{source}"),
                    format!("{from} is not settled, so {source} has no type yet."),
                    "Settle that node first.",
                ));
                continue;
            };
            let Some(kind) = list(&producer["descriptor"]["outputs"])
                .iter()
                .find(|o| o["port"] == port)
                .map(|o| txt(&o["type"]).to_owned())
            else {
                unknowns.push(unknown(
                    format!("{id}.{source}"),
                    format!("{from} has no output named {port}."),
                    "Use one of that capability's outputs.",
                ));
                continue;
            };
            let open: Vec<&Value> = ports
                .iter()
                .filter(|p| p["type"] == kind.as_str() && !wiring.contains_key(txt(&p["port"])))
                .collect();
            match open.as_slice() {
                [p] => {
                    wiring.insert(txt(&p["port"]).into(), json!(source));
                }
                [] => unknowns.push(unknown(
                    format!("{id}.{source}"),
                    format!("{id} has no free input that takes {kind}."),
                    "Check the recipe's inputs against the capability.",
                )),
                _ => unknowns.push(unknown(
                    format!("{id}.{source}"),
                    format!("{id} has more than one input that takes {kind}."),
                    "Name the input port in the team/1 draft.",
                )),
            }
        }
        let rest: Vec<&Value> = ports
            .iter()
            .filter(|p| !wiring.contains_key(txt(&p["port"])))
            .collect();
        if rest.len() != outside.len() {
            unknowns.push(unknown(
                format!("{id}.inputs"),
                format!(
                    "{id} needs {} more inputs but the recipe gives {}.",
                    rest.len(),
                    outside.len()
                ),
                "List one source per input of the capability, in its order.",
            ));
        }
        for (p, name) in rest.iter().zip(outside) {
            let kind = txt(&p["type"]).to_owned();
            match team_inputs.iter().find(|(n, _)| n == name) {
                Some((_, k)) if *k != kind => unknowns.push(unknown(
                    format!("input.{name}"),
                    format!("{name} is used as {k} and as {kind}."),
                    "Use a separate input for each type.",
                )),
                Some(_) => {}
                None => team_inputs.push((name.into(), kind)),
            }
            wiring.insert(txt(&p["port"]).into(), json!(format!("input:{name}")));
        }
        for out in list(&n["outputs"]).iter().map(txt) {
            if !list(&d["outputs"]).iter().any(|o| o["port"] == out) {
                unknowns.push(unknown(
                    format!("{id}.{out}"),
                    format!("{} has no output named {out}.", txt(&d["name"])),
                    "Use one of that capability's outputs.",
                ));
            }
        }
        let version = txt(&c["version"]);
        let range = json!({"min":version,"max":major_after(version).unwrap_or_default()});
        team_nodes.push(json!({"id":id,"use":{"package":c["package"],"capability":d["name"],"range":range},"in":wiring}));
    }
    // 3. What leaves the team: each listed output no other node reads.
    let mut outputs = vec![];
    for n in nodes {
        let id = txt(&n["id"]);
        for out in list(&n["outputs"]).iter().map(txt) {
            let from = format!("{id}.{out}");
            if !consumed.contains(&from) && chosen.contains_key(id) {
                let name = if outputs.iter().any(|o: &Value| o["name"] == out) {
                    format!("{id}_{out}")
                } else {
                    out.to_owned()
                };
                outputs.push(json!({"from":from,"name":name}));
            }
        }
    }
    let mode = recipe["mode_of_operation"].as_str().unwrap_or("replay");
    // Core times carry microseconds. Accept the common whole-second form too.
    let cutoff = match cutoff
        .map(str::to_owned)
        .or_else(|| recipe["cutoff"].as_str().map(str::to_owned))
    {
        Some(t) if t.len() == 20 && t.ends_with('Z') => json!(format!("{}.000000Z", &t[..19])),
        Some(t) => json!(t),
        None => Value::Null,
    };
    if cutoff.is_null() && matches!(mode, "replay" | "what_if") {
        unknowns.push(unknown(
            "team.cutoff".into(),
            "A replay answers as of a moment, and the recipe does not say which.".into(),
            "Give the cutoff time in UTC, for example yesterday 14:00.",
        ));
    }
    let mut policy = json!({});
    for k in [
        "on_missing_required",
        "on_unsupported_clause",
        "on_unlicensed",
    ] {
        if recipe.get(k).is_some() {
            policy[k] = recipe[k].clone();
        }
    }
    let resolved: Vec<Value> = nodes
        .iter()
        .filter_map(|n| {
            let c = chosen.get(txt(&n["id"]))?;
            Some(json!({"node":n["id"],"semantic":n["capability"],"package":c["package"],"version":c["version"],"free":c["free"]}))
        })
        .collect();
    let team = json!({"schema":"bc.team/1","purpose":recipe["job"],"mode":mode,"cutoff":cutoff,
        "effects":recipe["effects"],"forbidden":recipe["forbidden"],
        "inputs":team_inputs.iter().map(|(n, t)| json!({"name":n,"type":t})).collect::<Vec<_>>(),
        "nodes":team_nodes,"outputs":outputs,"policy":policy});
    let ready = unknowns.is_empty();
    json!({
        "schema":"bc.recipe-plan/1",
        "status": if ready { "ready" } else { "incomplete" },
        "assist_mode": recipe["mode"],
        "draft": if ready { json!({"template":"team/1","free_only":free_only,"team":team}) } else { Value::Null },
        "resolved": resolved,
        "unknowns": unknowns,
        "checks": recipe["compile_requirements"],
        "next": if ready {
            "Send the draft to team.plan. It pins each package's digest and version, checks every typed port and the allowed effects, and grants nothing."
        } else {
            "Settle each unknown, then run this step again. No draft is offered while a required node is unsettled."
        }
    })
}
