//! The `team/1` document: strict shape, defaults, canonical form and the
//! semantic diff. Every edit path (a person editing `working.json`, an
//! assistant generating JSON, `project.apply`) passes through `canonical`, so
//! the same intent always gives the same definition and the same digest.
use super::{T, dg, fault, is_hex64, is_team_id, txt};
use crate::registry::valid_time;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const TEMPLATE: &str = "team/1";
pub const MODES: [&str; 6] = ["once", "replay", "what_if", "observe", "watch", "shadow"];
/// The modes that read the input log at a cutoff (contract 5.1, ruling R20).
/// Every other mode has `cutoff: null` and runs at its `logical_at`.
pub fn has_cutoff(mode: &str) -> bool {
    matches!(mode, "replay" | "what_if")
}
pub const PROFILES: [&str; 2] = ["standard", "large"];
/// Effects a local host can deliver when a team allows them.
pub const LOCAL_EFFECTS: [&str; 4] = [
    "local_digest",
    "local_file",
    "project_preview",
    "review_queue",
];
/// Effects this host always refuses.
pub const REFUSED_EFFECTS: [&str; 4] =
    ["external_write", "notify_external", "payment", "telemetry"];
pub const CLASSIFICATIONS: [&str; 4] = ["public", "fictional", "private", "licensed"];
pub const CARDINALITIES: [&str; 3] = ["one", "optional", "many"];

fn obj<'a>(v: &'a Value, path: &str) -> T<&'a Map<String, Value>> {
    v.as_object()
        .ok_or_else(|| fault("UNSUPPORTED_DRAFT", path, json!({"expected":"object"})))
}
/// Reject unknown keys and missing required keys.
fn only<'a>(
    v: &'a Value,
    path: &str,
    allowed: &[&str],
    required: &[&str],
) -> T<&'a Map<String, Value>> {
    let m = obj(v, path)?;
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(fault(
                "UNSUPPORTED_DRAFT",
                format!("{path}/{k}"),
                json!({"unknown":k,"allowed":allowed,"required":required}),
            ));
        }
    }
    for k in required {
        if !m.contains_key(*k) {
            return Err(fault(
                "UNSUPPORTED_DRAFT",
                format!("{path}/{k}"),
                json!({"missing":k,"allowed":allowed,"required":required}),
            ));
        }
    }
    Ok(m)
}
fn bad(path: &str, why: &str) -> super::Fault {
    fault("UNSUPPORTED_DRAFT", path, json!({"invalid":why}))
}
fn id_at(v: &Value, path: &str) -> T<String> {
    let s = txt(v);
    if is_team_id(s) {
        Ok(s.to_owned())
    } else {
        Err(bad(path, "id"))
    }
}
fn boolean(v: Option<&Value>, path: &str, default: bool) -> T<bool> {
    match v {
        None => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(bad(path, "bool")),
    }
}
pub fn valid_type(s: &str) -> bool {
    let Some((owner, rest)) = s.split_once(".type/") else {
        return false;
    };
    (owner == "bc" || is_team_id(owner))
        && !rest.is_empty()
        && rest.len() <= 95
        && rest.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_' | b'.')
        })
}
pub fn valid_unit(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && s.bytes().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'/' | b'%' | b'-'))
}
fn valid_zone(s: &str) -> bool {
    matches!(s, "utc" | "logical" | "none")
        || (s.contains('/')
            && s.len() <= 64
            && s.split('/').all(|p| {
                !p.is_empty()
                    && p.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'+' | b'-'))
            }))
}
pub fn valid_version(s: &str) -> Option<[u64; 3]> {
    let mut v = [0; 3];
    let mut parts = s.split('.');
    for i in &mut v {
        let p = parts.next()?;
        *i = p.parse().ok()?;
        if i.to_string() != p {
            return None;
        }
    }
    parts.next().is_none().then_some(v)
}
pub fn in_range(version: &str, range: &Value) -> bool {
    if let Some(exact) = range.as_str() {
        return exact == version;
    }
    match (
        valid_version(version),
        valid_version(txt(&range["min"])),
        valid_version(txt(&range["max"])),
    ) {
        (Some(v), Some(lo), Some(hi)) => lo <= v && v < hi,
        _ => false,
    }
}
fn package_ok(s: &str) -> bool {
    s.split_once('/')
        .is_some_and(|(p, i)| is_team_id(p) && is_team_id(i))
}

/// One port, from a capability descriptor (`key` = "port") or a team input
/// (`key` = "name"). Returns the port with every default filled in.
pub fn port(v: &Value, path: &str, key: &str, input: bool) -> T {
    let mut allowed = vec![
        key,
        "type",
        "type_digest",
        "cardinality",
        "unit",
        "currency",
        "time_domain",
        "nullable",
        "classification",
        "purpose",
    ];
    if input {
        allowed.push("required");
    }
    let m = only(v, path, &allowed, &[key, "type"])?;
    let name = id_at(&v[key], &format!("{path}/{key}"))?;
    let ty = txt(&v["type"]);
    if !valid_type(ty) {
        return Err(bad(&format!("{path}/type"), "type"));
    }
    let digest = match m.get("type_digest") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(s)) if is_hex64(s) => json!(s),
        _ => return Err(bad(&format!("{path}/type_digest"), "hex64")),
    };
    let pick = |k: &str, d: &str, ok: &dyn Fn(&str) -> bool| -> T<String> {
        match m.get(k) {
            None => Ok(d.to_owned()),
            Some(Value::String(s)) if ok(s) => Ok(s.clone()),
            _ => Err(bad(&format!("{path}/{k}"), k)),
        }
    };
    let card = pick("cardinality", "one", &|s| CARDINALITIES.contains(&s))?;
    let unit = pick("unit", "none", &valid_unit)?;
    let currency = pick("currency", "none", &|s| {
        s == "none" || (s.len() == 3 && s.bytes().all(|c| c.is_ascii_uppercase()))
    })?;
    let zone = pick("time_domain", "utc", &valid_zone)?;
    let class = pick("classification", "fictional", &|s| {
        CLASSIFICATIONS.contains(&s)
    })?;
    let purpose = pick("purpose", "review", &is_team_id)?;
    let nullable = boolean(m.get("nullable"), &format!("{path}/nullable"), false)?;
    let mut out = json!({key:name,"type":ty,"type_digest":digest,"cardinality":card,"unit":unit,
        "currency":currency,"time_domain":zone,"nullable":nullable,"classification":class,"purpose":purpose});
    if input {
        out["required"] = json!(boolean(
            m.get("required"),
            &format!("{path}/required"),
            true
        )?);
    }
    Ok(out)
}

fn source_ok(s: &str) -> bool {
    if let Some(name) = s.strip_prefix("input:") {
        return is_team_id(name);
    }
    s.split_once('.')
        .is_some_and(|(n, p)| is_team_id(n) && is_team_id(p))
}
fn range(v: &Value, path: &str) -> T {
    if let Some(s) = v.as_str() {
        return valid_version(s)
            .map(|_| json!(s))
            .ok_or_else(|| bad(path, "version"));
    }
    only(v, path, &["min", "max"], &["min", "max"])?;
    match (valid_version(txt(&v["min"])), valid_version(txt(&v["max"]))) {
        (Some(lo), Some(hi)) if lo < hi => Ok(json!({"min":v["min"],"max":v["max"]})),
        _ => Err(bad(path, "range")),
    }
}
fn node(v: &Value, path: &str) -> T {
    let m = only(
        v,
        path,
        &[
            "id", "recipe", "use", "in", "config", "optional", "muted", "shadow", "wait",
        ],
        &["id", "use"],
    )?;
    let id = id_at(&v["id"], &format!("{path}/id"))?;
    let recipe = match m.get("recipe") {
        None | Some(Value::Null) => Value::Null,
        Some(r) => json!(id_at(r, &format!("{path}/recipe"))?),
    };
    let u = &v["use"];
    only(
        u,
        &format!("{path}/use"),
        &["package", "capability", "range"],
        &["package", "capability", "range"],
    )?;
    if !package_ok(txt(&u["package"])) {
        return Err(bad(&format!("{path}/use/package"), "package"));
    }
    let cap = id_at(&u["capability"], &format!("{path}/use/capability"))?;
    let rng = range(&u["range"], &format!("{path}/use/range"))?;
    let mut wired = Map::new();
    if let Some(i) = m.get("in") {
        for (port, src) in obj(i, &format!("{path}/in"))? {
            if !is_team_id(port) {
                return Err(bad(&format!("{path}/in/{port}"), "port"));
            }
            if !src.as_str().is_some_and(source_ok) {
                return Err(bad(&format!("{path}/in/{port}"), "source"));
            }
            wired.insert(port.clone(), src.clone());
        }
    }
    let config = match m.get("config") {
        None => json!({}),
        Some(c @ Value::Object(_)) if c.to_string().len() <= 4096 => c.clone(),
        _ => return Err(bad(&format!("{path}/config"), "config")),
    };
    let wait = match m.get("wait") {
        None => 0,
        Some(w) => {
            only(
                w,
                &format!("{path}/wait"),
                &["optional_ms"],
                &["optional_ms"],
            )?;
            w["optional_ms"]
                .as_u64()
                .filter(|n| *n <= 86_400_000)
                .ok_or_else(|| bad(&format!("{path}/wait/optional_ms"), "ms"))?
        }
    };
    Ok(
        json!({"id":id,"recipe":recipe,"use":{"package":u["package"],"capability":cap,"range":rng},
        "in":wired,"config":config,
        "optional":boolean(m.get("optional"),&format!("{path}/optional"),false)?,
        "muted":boolean(m.get("muted"),&format!("{path}/muted"),false)?,
        "shadow":boolean(m.get("shadow"),&format!("{path}/shadow"),false)?,
        "wait":{"optional_ms":wait}}),
    )
}
fn effect_list(v: Option<&Value>, path: &str) -> T<Vec<String>> {
    let mut out = BTreeSet::new();
    if let Some(v) = v {
        for (i, e) in v
            .as_array()
            .ok_or_else(|| bad(path, "list"))?
            .iter()
            .enumerate()
        {
            let s = txt(e);
            if !LOCAL_EFFECTS.contains(&s) && !REFUSED_EFFECTS.contains(&s) {
                return Err(fault(
                    "UNSUPPORTED_EFFECT",
                    format!("{path}/{i}"),
                    json!({"effect":e}),
                ));
            }
            out.insert(s.to_owned());
        }
    }
    Ok(out.into_iter().collect())
}

/// Validate a `team/1` draft and return its canonical form.
pub fn canonical(d: &Value) -> T {
    // `team_digest` is accepted and recomputed, so the canonical form is a
    // fixed point: canonical(canonical(d)) == canonical(d).
    let m = only(
        d,
        "",
        &["template", "project", "free_only", "team", "team_digest"],
        &["template", "team"],
    )?;
    if d["template"] != TEMPLATE {
        return Err(bad("/template", "template"));
    }
    let label = match m.get("project") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(s))
            if !s.is_empty() && s.chars().count() <= 96 && !s.chars().any(char::is_control) =>
        {
            json!(s)
        }
        _ => return Err(bad("/project", "label")),
    };
    let free_only = match m.get("free_only") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        _ => return Err(bad("/free_only", "free_only must be true, false or absent")),
    };
    let t = &d["team"];
    let tm = only(
        t,
        "/team",
        &[
            "schema",
            "purpose",
            "mode",
            "cutoff",
            "profile",
            "inputs",
            "nodes",
            "outputs",
            "policy",
            "effects",
            "forbidden",
        ],
        &["schema", "purpose", "mode", "nodes", "outputs"],
    )?;
    if t["schema"] != "bc.team/1" {
        return Err(bad("/team/schema", "schema"));
    }
    let purpose = txt(&t["purpose"]);
    if purpose.is_empty() || purpose.chars().count() > 280 || purpose.chars().any(char::is_control)
    {
        return Err(bad("/team/purpose", "purpose"));
    }
    let mode = txt(&t["mode"]);
    if !MODES.contains(&mode) {
        return Err(bad("/team/mode", "mode"));
    }
    let cutoff = match tm.get("cutoff") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(s)) if valid_time(s) => json!(s),
        _ => return Err(bad("/team/cutoff", "time")),
    };
    if cutoff.is_null() && has_cutoff(mode) {
        return Err(fault(
            "UNSUPPORTED_DRAFT",
            "/team/cutoff",
            json!({"missing":"cutoff","mode":mode}),
        ));
    }
    // R20: once, observe, watch and shadow run at their logical time, never at a cutoff.
    if !cutoff.is_null() && !has_cutoff(mode) {
        return Err(fault(
            "UNSUPPORTED_DRAFT",
            "/team/cutoff",
            json!({"reason":"cutoff-without-replay","mode":mode}),
        ));
    }
    let profile = match tm.get("profile") {
        None => "standard",
        Some(Value::String(s)) if PROFILES.contains(&s.as_str()) => s.as_str(),
        _ => return Err(bad("/team/profile", "profile")),
    };
    // Every name has exactly one producer. Report the duplicate where it was written.
    let mut inputs = BTreeMap::new();
    for (i, x) in tm
        .get("inputs")
        .map_or(Ok(&vec![]), |v| {
            v.as_array().ok_or_else(|| bad("/team/inputs", "list"))
        })?
        .iter()
        .enumerate()
    {
        let p = port(x, &format!("/team/inputs/{i}"), "name", true)?;
        let name = txt(&p["name"]).to_owned();
        if inputs.insert(name.clone(), p).is_some() {
            return Err(fault(
                "SECOND_PRODUCER",
                format!("/team/inputs/{i}/name"),
                json!({"name":format!("input:{name}"),"kind":"input"}),
            ));
        }
    }
    let mut nodes = BTreeMap::new();
    for (i, x) in t["nodes"]
        .as_array()
        .ok_or_else(|| bad("/team/nodes", "list"))?
        .iter()
        .enumerate()
    {
        let n = node(x, &format!("/team/nodes/{i}"))?;
        let id = txt(&n["id"]).to_owned();
        if nodes.insert(id.clone(), n).is_some() {
            return Err(fault(
                "SECOND_PRODUCER",
                format!("/team/nodes/{i}/id"),
                json!({"name":id,"kind":"node"}),
            ));
        }
    }
    if nodes.is_empty() {
        return Err(bad("/team/nodes", "at least one node"));
    }
    let mut outputs = BTreeMap::new();
    for (i, x) in t["outputs"]
        .as_array()
        .ok_or_else(|| bad("/team/outputs", "list"))?
        .iter()
        .enumerate()
    {
        let path = format!("/team/outputs/{i}");
        let om = only(x, &path, &["name", "from", "required"], &["name", "from"])?;
        let name = id_at(&x["name"], &format!("{path}/name"))?;
        let from = txt(&x["from"]);
        if from.starts_with("input:") || !source_ok(from) {
            return Err(bad(&format!("{path}/from"), "node.port"));
        }
        let o = json!({"name":name,"from":from,"required":boolean(om.get("required"),&format!("{path}/required"),true)?});
        if outputs.insert(name.clone(), o).is_some() {
            return Err(fault(
                "SECOND_PRODUCER",
                format!("{path}/name"),
                json!({"name":name,"kind":"output"}),
            ));
        }
    }
    if outputs.is_empty() {
        return Err(bad("/team/outputs", "at least one output"));
    }
    let policy = match tm.get("policy") {
        None => default_policy(),
        Some(p) => {
            if p != &default_policy() {
                return Err(fault(
                    "UNSUPPORTED_POLICY",
                    "/team/policy",
                    json!({"supported":default_policy()}),
                ));
            }
            p.clone()
        }
    };
    let effects = effect_list(tm.get("effects"), "/team/effects")?;
    let forbidden = effect_list(tm.get("forbidden"), "/team/forbidden")?;
    if let Some(e) = effects.iter().find(|e| forbidden.contains(e)) {
        return Err(fault(
            "FORBIDDEN_EFFECT",
            "/team/effects",
            json!({"effect":e,"node":null}),
        ));
    }
    let mut out = json!({"template":TEMPLATE,"project":label,"free_only":free_only,
        "team":{"schema":"bc.team/1","purpose":purpose,"mode":mode,"cutoff":cutoff,"profile":profile,
        "inputs":inputs.into_values().collect::<Vec<_>>(),"nodes":nodes.into_values().collect::<Vec<_>>(),
        "outputs":outputs.into_values().collect::<Vec<_>>(),"policy":policy,"effects":effects,"forbidden":forbidden}});
    out["team_digest"] = json!(dg(&out["team"]));
    Ok(out)
}
pub fn default_policy() -> Value {
    json!({"on_missing_required":"incomplete","on_unsupported_clause":"review","on_unlicensed":"refuse_affected_use"})
}

fn keyed<'a>(v: &'a Value, key: &str) -> BTreeMap<String, &'a Value> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|x| (txt(&x[key]).to_owned(), x))
        .collect()
}
fn entry(kind: &str, path: String, before: &Value, after: &Value, base: &Value) -> Value {
    json!({"kind":kind,"path":path,"before":before,"after":after,"base_hash":base})
}
/// Semantic changes between two canonical drafts, sorted by path.
pub fn semantic_diff(a: &Value, b: &Value) -> Vec<Value> {
    let base = &a["team_digest"];
    let mut out = vec![];
    let (ta, tb) = (&a["team"], &b["team"]);
    if a["project"] != b["project"] {
        out.push(entry(
            "label-changed",
            "/project".into(),
            &a["project"],
            &b["project"],
            base,
        ));
    }
    if a["free_only"] != b["free_only"] {
        out.push(entry(
            "policy-changed",
            "/free_only".into(),
            &a["free_only"],
            &b["free_only"],
            base,
        ));
    }
    for (k, kind) in [
        ("purpose", "purpose-changed"),
        ("mode", "mode-changed"),
        ("cutoff", "cutoff-changed"),
        ("profile", "profile-changed"),
        ("policy", "policy-changed"),
        ("effects", "effects-changed"),
        ("forbidden", "effects-changed"),
    ] {
        if ta[k] != tb[k] {
            out.push(entry(kind, format!("/team/{k}"), &ta[k], &tb[k], base));
        }
    }
    for (list, key, word) in [("inputs", "name", "input"), ("outputs", "name", "output")] {
        let (x, y) = (keyed(&ta[list], key), keyed(&tb[list], key));
        for (name, v) in &x {
            match y.get(name) {
                None => out.push(entry(
                    &format!("{word}-removed"),
                    format!("/team/{list}/{name}"),
                    v,
                    &Value::Null,
                    base,
                )),
                Some(w) if w != v => out.push(entry(
                    &format!("{word}-changed"),
                    format!("/team/{list}/{name}"),
                    v,
                    w,
                    base,
                )),
                _ => {}
            }
        }
        for (name, w) in &y {
            if !x.contains_key(name) {
                out.push(entry(
                    &format!("{word}-added"),
                    format!("/team/{list}/{name}"),
                    &Value::Null,
                    w,
                    base,
                ));
            }
        }
    }
    let (x, y) = (keyed(&ta["nodes"], "id"), keyed(&tb["nodes"], "id"));
    for (id, n) in &x {
        let Some(m) = y.get(id) else {
            out.push(entry(
                "node-removed",
                format!("/team/nodes/{id}"),
                n,
                &Value::Null,
                base,
            ));
            continue;
        };
        let p = |k: &str| format!("/team/nodes/{id}/{k}");
        if n["use"] != m["use"] {
            out.push(entry(
                "node-use-changed",
                p("use"),
                &n["use"],
                &m["use"],
                base,
            ));
        }
        if n["config"] != m["config"] {
            out.push(entry(
                "node-config-changed",
                p("config"),
                &n["config"],
                &m["config"],
                base,
            ));
        }
        for k in ["optional", "muted", "shadow", "recipe", "wait"] {
            if n[k] != m[k] {
                out.push(entry("node-flags-changed", p(k), &n[k], &m[k], base));
            }
        }
        let ports: BTreeSet<&String> = n["in"]
            .as_object()
            .into_iter()
            .chain(m["in"].as_object())
            .flat_map(|o| o.keys())
            .collect();
        for port in ports {
            if n["in"][port] != m["in"][port] {
                out.push(entry(
                    "node-wiring-changed",
                    format!("/team/nodes/{id}/in/{port}"),
                    &n["in"][port],
                    &m["in"][port],
                    base,
                ));
            }
        }
    }
    for (id, m) in &y {
        if !x.contains_key(id) {
            out.push(entry(
                "node-added",
                format!("/team/nodes/{id}"),
                &Value::Null,
                m,
                base,
            ));
        }
    }
    out.sort_by(|p, q| {
        txt(&p["path"])
            .cmp(txt(&q["path"]))
            .then(txt(&p["kind"]).cmp(txt(&q["kind"])))
    });
    out
}
