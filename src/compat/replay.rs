//! The legacy exercise has a fictional integer clock. Only the native
//! scenario path accepts an explicit, validated correction.
use super::*;
fn printable(v: &Value, token: bool) -> bool {
    v.as_str().is_some_and(|t| {
        !t.trim().is_empty()
            && t.len() <= if token { 128 } else { 160 }
            && t.bytes()
                .all(|b| (if token { 33 } else { 32 }..=126).contains(&b))
    })
}
pub(super) fn token(v: &Value) -> bool {
    printable(v, true)
}
fn dimensions(v: &Value) -> bool {
    ["source", "event", "measure"]
        .iter()
        .all(|k| printable(&v[k], false))
}
fn minute(v: &Value) -> bool {
    v.as_u64().is_some_and(|i| i <= u32::MAX as u64)
}
pub(super) fn integer(v: &Value) -> bool {
    v.as_i64()
        .is_some_and(|i| i.unsigned_abs() <= 9_007_199_254_740_991)
}
fn validate(c: &Value, unique: bool, native: bool) -> Result<(), &'static str> {
    if !unique || !token(&c["id"]) {
        return Err("case-id");
    }
    let r = &c["rule"];
    if !dimensions(r)
        || !token(&r["version"])
        || !txt(&r["version"]).ends_with("-v1")
        || !matches!(txt(&r["comparison"]), "exactly" | "at-least")
        || !integer(&r["target"])
    {
        return Err("rule");
    }
    if !minute(&c["cutoff"]) {
        return Err("cutoff");
    }
    if c.get("displayCents")
        .is_some_and(|v| v.as_u64().is_none_or(|n| n > 100))
    {
        return Err("display");
    }
    for r in c["reports"].as_array().ok_or("report")? {
        if !dimensions(r)
            || !token(&r["id"])
            || !matches!(txt(&r["status"]), "draft" | "final")
            || !integer(&r["value"])
            || !minute(&r["published"])
            || !minute(&r["received"])
            || !native && r.get("supersedes").is_some()
        {
            return Err("report");
        }
    }
    Ok(())
}
fn project(v: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .map(|k| (k.to_string(), v[*k].clone()))
            .collect(),
    )
}
pub(super) fn input(c: &Value) -> Value {
    let mut x = c.clone();
    if let Some(o) = x.as_object_mut() {
        o.remove("expected");
    }
    x
}
fn one(c: &Value, unique: bool, replaced: Option<&BTreeSet<(&str, &str)>>) -> (Value, Value) {
    let id = if token(&c["id"]) {
        c["id"].clone()
    } else {
        Value::Null
    };
    if let Err(reason) = validate(c, unique, replaced.is_some()) {
        return (
            json!({"id":id,"verdict":"INVALID","visibleIds":[]}),
            json!({"id":id,"reason":reason,"rows":[]}),
        );
    }
    let rule = project(
        &c["rule"],
        &[
            "version",
            "source",
            "event",
            "measure",
            "comparison",
            "target",
        ],
    );
    let mut seen = BTreeSet::new();
    let mut counts = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut reports = vec![];
    for x in arr(&c["reports"]) {
        if x["received"].as_u64() > c["cutoff"].as_u64() {
            continue;
        }
        let mut r = project(
            x,
            &[
                "source",
                "id",
                "event",
                "measure",
                "published",
                "received",
                "value",
                "status",
            ],
        );
        if let Some(target) = x.get("supersedes") {
            r["supersedes"] = target.clone();
        }
        if !seen.insert(r.to_string()) {
            continue;
        }
        ids.insert(txt(&r["id"]).to_string());
        *counts
            .entry((txt(&r["source"]).to_string(), txt(&r["id"]).to_string()))
            .or_insert(0) += 1;
        reports.push(r);
    }
    let mut inconsistent = false;
    let mut values = BTreeSet::new();
    let mut rows = vec![];
    for r in reports {
        let reason =
            if replaced.is_some_and(|set| set.contains(&(txt(&r["source"]), txt(&r["id"])))) {
                "replaced"
            } else if let Some(reason) = ["source", "event", "measure"]
                .into_iter()
                .find(|k| r[k] != rule[k])
            {
                reason
            } else if r["published"].as_u64() > r["received"].as_u64() {
                inconsistent = true;
                "clock"
            } else if counts[&(txt(&r["source"]).into(), txt(&r["id"]).into())] > 1 {
                inconsistent = true;
                "reused-id"
            } else if r["status"] == "draft" {
                "draft"
            } else {
                values.insert(r["value"].as_i64().unwrap());
                "candidate"
            };
        rows.push(json!({"report":r,"reason":reason}));
    }
    let (verdict, reason) = if inconsistent {
        ("REVIEW", "inconsistent-record")
    } else if values.len() > 1 {
        ("REVIEW", "conflicting-finals")
    } else if let Some(&v) = values.first() {
        let target = rule["target"].as_i64().unwrap();
        (
            if v == target || rule["comparison"] == "at-least" && v > target {
                "YES"
            } else {
                "NO"
            },
            "agreed-final",
        )
    } else {
        ("WAIT", "no-final")
    };
    (
        json!({"id":id,"verdict":verdict,"visibleIds":ids}),
        json!({"id":id,"reason":reason,"rows":rows,"cutoff":c["cutoff"],"rule":rule}),
    )
}
pub fn evaluate(v: &Value) -> R {
    let cases = v["cases"]
        .as_array()
        .filter(|cs| cs.len() <= 500 && v["schema"] == VECTORS)
        .ok_or("INVALID_VECTORS")?;
    let mut counts = BTreeMap::new();
    for c in cases {
        *counts.entry(txt(&c["id"])).or_insert(0) += 1;
    }
    let mut results = vec![];
    let mut traces = vec![];
    let mut inputs = vec![];
    for c in cases {
        let original = input(c);
        let (result, trace) = one(&original, counts[txt(&c["id"])] == 1, None);
        results.push(result);
        traces.push(trace);
        inputs.push(original);
    }
    Ok(json!({"schema":RESULTS,"results":results,"traces":traces,"inputs":inputs}))
}
pub(super) fn checked(c: &Value) -> Result<(), String> {
    validate(c, true, false).map_err(|r| format!("INVALID_{}", r.to_uppercase()))
}
pub(super) fn single(c: &Value) -> Value {
    let (result, trace) = one(c, true, None);
    json!({"result":result,"trace":trace})
}
pub(super) fn corrected(c: &Value) -> bool {
    arr(&c["reports"])
        .iter()
        .any(|r| r.get("supersedes").is_some())
}

// Call only on native project cases. A flat vectors/1 document cannot
// establish a replacement, even if its payload resembles a practice case.
pub(super) fn scenario(c: &Value) -> R {
    if !corrected(c) {
        return Ok(single(c));
    }
    validate(c, true, true).map_err(|r| format!("INVALID_{}", r.to_uppercase()))?;
    let reports = arr(&c["reports"]);
    let mut by_id = BTreeMap::new();
    for (i, row) in reports.iter().enumerate() {
        let k = (txt(&row["source"]), txt(&row["id"]));
        by_id
            .entry(k)
            .and_modify(|entry| *entry = None)
            .or_insert(Some(i));
    }
    let mut replaced = BTreeSet::new();
    let mut targets = BTreeSet::new();
    for (i, row) in reports.iter().enumerate() {
        let Some(target) = row.get("supersedes") else {
            continue;
        };
        let source = txt(&row["source"]);
        let k = (source, txt(target));
        let j = by_id
            .get(&k)
            .copied()
            .flatten()
            .ok_or("INVALID_SUPERSESSION")?;
        let prior = &reports[j];
        if j >= i
            || by_id[&(source, txt(&row["id"]))] != Some(i)
            || !targets.insert(k)
            || ["source", "event", "measure"]
                .iter()
                .any(|field| prior[field] != row[field] || row[field] != c["rule"][field])
            || prior["status"] != "final"
            || row["status"] != "final"
            || prior["published"].as_u64() > prior["received"].as_u64()
            || row["published"].as_u64() > row["received"].as_u64()
            || prior["published"].as_u64() > row["published"].as_u64()
            || prior["received"].as_u64() > row["received"].as_u64()
        {
            return Err("INVALID_SUPERSESSION".into());
        }
        if row["received"].as_u64() <= c["cutoff"].as_u64() {
            replaced.insert(k);
        }
    }
    let (result, trace) = one(c, true, Some(&replaced));
    Ok(json!({"result":result,"trace":trace}))
}

pub(super) fn decision(r: &Value, t: &Value) -> Value {
    let mut used = vec![];
    let mut values = vec![];
    let mut excluded = json!({});
    let mut exclusions = vec![];
    for row in arr(&t["rows"]) {
        let report = &row["report"];
        let id = txt(&report["id"]);
        if row["reason"] == "candidate" {
            used.push(id);
            values.push(&report["value"]);
        } else {
            excluded[id] = row["reason"].clone();
            exclusions.push(json!({"id":id,"source":report["source"],"reason":row["reason"]}));
        }
    }
    let message = match txt(&t["reason"]) {
        "agreed-final" => format!(
            "Qualifying finals agree on {}. The rule requires {} {}.",
            values[0],
            txt(&t["rule"]["comparison"]),
            t["rule"]["target"]
        ),
        "conflicting-finals" => {
            "Qualifying finals disagree. Review the conflicting evidence.".into()
        }
        "no-final" => "No qualifying final was received by the cutoff.".into(),
        "inconsistent-record" => "Check report clocks and reused source IDs.".into(),
        other => format!("Invalid input field {other}."),
    };
    let reversal = match txt(&r["verdict"]) {
        "WAIT" => "A matching final received by the cutoff could resolve this.",
        "YES" | "NO" => {
            "A conflicting eligible final would require review. A display price cannot change the evidence."
        }
        "REVIEW" => {
            "Reconcile conflicting records or correct their timing on a new revision before deciding."
        }
        _ => "Correct the invalid field and resubmit the case.",
    };
    json!({"id":r["id"],"verdict":r["verdict"],"reason":t["reason"],"message":message,"reversal":reversal,"visible":r["visibleIds"],"used":used,"values":values,"excluded":excluded,"exclusions":exclusions,"trace":t})
}
pub fn native(s: &Value, id: &str, minute: u64) -> Value {
    let weather = id == "weather";
    let event = if weather {
        "Field-2026-07-12"
    } else {
        "NorthPier-Day1"
    };
    let mut reports = vec![];
    for r in arr(&s["observations"]) {
        if r["event"] != event && !(weather && r["event"] == "Airport-2026-07-12") {
            continue;
        }
        let mut row = project(
            r,
            &[
                "source",
                "event",
                "measure",
                "published",
                "received",
                "value",
                "status",
            ],
        );
        row["id"] = r["source_record"].clone();
        if weather && r["station"] == "Airport" {
            row["event"] = json!("Airport-2026-07-12");
        }
        if r.get("supersedes").is_some_and(|v| !v.is_null()) {
            row["supersedes"] = r["supersedes"].clone();
        }
        reports.push(row);
    }
    let rule = if weather {
        json!({"version":"harbor-v1","event":event,"source":"HarborDesk","measure":"high-F","target":80,"comparison":"at-least"})
    } else {
        json!({"version":"pier-v1","source":"Festival","event":event,"measure":"acts","comparison":"exactly","target":s["draft"]["target"].as_i64().unwrap_or(10)})
    };
    json!({"id":id,"reports":reports,"rule":rule,"cutoff":minute})
}
pub(super) fn comparison(a: &Value, b: &Value, full: bool) -> R {
    let mut left = a.clone();
    let mut right = b.clone();
    if !full {
        prefix(&mut left);
        prefix(&mut right);
    }
    let mut difference = diff(&left, &right)?;
    difference["mode"] = json!(if full {
        "full-scenario"
    } else {
        "known-prefix"
    });
    Ok(difference)
}
pub(super) fn diff(a: &Value, b: &Value) -> R {
    let mut changes = vec![];
    for k in ["rule", "cutoff", "displayCents"] {
        if a[k] != b[k] {
            changes.push(json!({"field":k,"before":a[k],"after":b[k]}));
        }
    }
    for i in 0..arr(&a["reports"]).len().max(arr(&b["reports"]).len()) {
        let x = &a["reports"][i];
        let y = &b["reports"][i];
        for k in [
            "received",
            "published",
            "value",
            "status",
            "id",
            "source",
            "event",
            "measure",
            "supersedes",
        ] {
            if x[k] != y[k] {
                changes.push(json!({"field":k,"id":if x.is_null(){&y["id"]}else{&x["id"]},"index":i,"before":x[k],"after":y[k],"eligible":[!x.is_null() && x["received"].as_u64()<=a["cutoff"].as_u64(),!y.is_null() && y["received"].as_u64()<=b["cutoff"].as_u64()]}));
            }
        }
    }
    let frozen = |input: &Value| {
        let mut c = input.clone();
        super::prefix(&mut c);
        scenario(&c)
    };
    let left = frozen(a)?;
    let right = frozen(b)?;
    let l = &left["trace"]["rows"];
    let r = &right["trace"]["rows"];
    let first_effect = (0..arr(l).len().max(arr(r).len()))
        .find_map(|i| {
            let x = &l[i];
            let y = &r[i];
            (x["reason"] != y["reason"]
                || x["report"]["source"] != y["report"]["source"]
                || x["report"]["id"] != y["report"]["id"])
                .then(|| {
                    json!({
                        "field":"eligibility","index":i,"before":x,"after":y
                    })
                })
        })
        .or_else(|| {
            ["reason", "verdict"].into_iter().find_map(|key| {
                let group = if key == "reason" { "trace" } else { "result" };
                let x = &left[group][key];
                let y = &right[group][key];
                (x != y).then(|| json!({"field":key,"before":x,"after":y}))
            })
        });
    Ok(
        json!({"first":changes.first(),"first_effect":first_effect,"changes":changes,"gaps":[],"evidence_delta":l!=r,"before":left,"after":right}),
    )
}
pub(super) fn mapping(a: &Value) -> R {
    let p = &a["choices"];
    for k in ["source", "event", "period", "zone", "unit"] {
        if !printable(&p[k], false) || txt(&p[k]).len() > 150 {
            return Err(format!("INVALID_{}", k.to_uppercase()));
        }
    }
    let event = format!(
        "{} / {} / {}",
        txt(&p["event"]).trim(),
        txt(&p["period"]).trim(),
        txt(&p["zone"]).trim()
    );
    let minute = p["cutoff"]
        .as_u64()
        .filter(|m| *m < u32::MAX as u64)
        .ok_or("INVALID_CUTOFF")?;
    if !integer(&p["target"]) {
        return Err("INVALID_TARGET".into());
    }
    if event.len() > 160 || !matches!(txt(&p["comparison"]), "exactly" | "at-least") {
        return Err("INVALID_MAPPING".into());
    }
    let rule = json!({"event":event,"source":txt(&p["source"]).trim(),"version":"reviewed-v1","comparison":p["comparison"],"measure":txt(&p["unit"]).trim(),"target":p["target"]});
    let cases:Vec<_>=(0..2).map(|i|json!({"id":format!("mapped-{i}"),"rule":rule,"cutoff":minute,"reports":[{"id":"A","event":event,"source":rule["source"],"measure":rule["measure"],"status":"final","value":rule["target"],"published":minute,"received":minute+i}]})).collect();
    let preview = json!({"schema":VECTORS,"cases":cases});
    Ok(
        json!({"schema":"bc.rule-map/1","terms":a["terms"],"choices":p,"basis":a["evidence"],"pair_hash":digest(&preview),"preview":preview,"approved":false,"fictional":true}),
    )
}
