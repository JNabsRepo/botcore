//! Offline interoperability. Imported instructions are always inert data.
use crate::{digest, hash};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
mod collections;
mod compare;
mod decimal;
#[cfg(feature = "education")]
mod education;
pub mod exercise;
mod interchange;
mod replay;
mod teach;
pub mod wire;
pub use compare::compare;
pub(crate) fn saved_delta(left: &Value, right: &Value) -> R {
    replay::comparison(left, right, true)
}
pub(crate) fn validate_suite(v: &Value) -> Result<(), String> {
    compare::validate(v)
}
pub use replay::{evaluate, native};
pub(crate) fn present(r: &Value, t: &Value) -> Value {
    replay::decision(r, t)
}
type R = Result<Value, String>;
const VECTORS: &str = "ss.replay.vectors/1";
const RESULTS: &str = "ss.replay.results/1";
fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn txt(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn remember(s: &mut Value, kind: &str, v: &Value) -> String {
    let id = format!("{kind}-{}", digest(v));
    s["records"][&id] = v.clone();
    id
}
fn lookup(s: &Value, r: &Value) -> R {
    if r.is_object() {
        return Ok(r.clone());
    }
    s["records"]
        .get(txt(r))
        .cloned()
        .ok_or("UNKNOWN_RESOURCE".into())
}
fn choose(s: &Value, r: &Value) -> R {
    let id = txt(r);
    let c = &s["compat"];
    if r.is_object() {
        return Ok(replay::input(r));
    }
    if id == "original" && c["original"].is_object() {
        return Ok(c["original"].clone());
    }
    if c["selected"].is_object()
        && (id == "selected"
            || id == "current"
            || id == c["selected"]["id"].as_str().unwrap_or("")
            || id == txt(&s["revision"]))
    {
        return Ok(c["selected"].clone());
    }
    if let Some(case) = c["proposals"].get(id) {
        return Ok(case.clone());
    }
    if let Some(edition) = c["editions"][txt(&s["revision"])].get(id) {
        return Ok(edition.clone());
    }
    if matches!(id, "festival" | "weather" | "selected" | "current") {
        if s["draft"]["template"] == "watch/1" {
            return Err("UNKNOWN_CASE".into());
        }
        return Ok(native(
            s,
            id.strip_prefix("weather")
                .map(|_| "weather")
                .unwrap_or("festival"),
            if id == "weather" { 9 } else { 6 },
        ));
    }
    let o = lookup(s, r)?;
    if o["rule"].is_object() {
        return Ok(replay::input(&o));
    }
    if o["case"].is_object() {
        return Ok(replay::input(&o["case"]));
    }
    if o["schema"] == VECTORS && arr(&o["cases"]).len() == 1 {
        return Ok(replay::input(&o["cases"][0]));
    }
    Err("UNKNOWN_CASE".into())
}
fn edit(s: &mut Value, a: &Value) -> R {
    if s["offline"] != true {
        return Err("FORK_REQUIRED".into());
    }
    let old = choose(s, &a["case"])?;
    let mut new = old.clone();
    let hash = digest(&old);
    let mut seen = BTreeSet::new();
    let changes = if a["change"].is_array() {
        arr(&a["change"])
    } else {
        std::slice::from_ref(&a["change"])
    };
    if changes.is_empty() || changes.len() > 100 {
        return Err("INVALID_CHANGE".into());
    }
    for change in changes {
        if change["base_hash"] != hash {
            return Err("STALE_REV".into());
        }
        let path = txt(&change["path"]);
        if change["kind"] != "replace" || !seen.insert(path) {
            return Err("INVALID_CHANGE".into());
        }
        let parts: Vec<_> = path.split('/').collect();
        match parts.as_slice() {
            ["", "reports", index, "received"] => {
                let ordinal = index.parse::<usize>().map_err(|_| "INVALID_CHANGE")?;
                let entry = &old["reports"][ordinal];
                if entry.is_null()
                    || arr(&old["reports"])
                        .iter()
                        .filter(|r| r["id"] == entry["id"] && r["source"] == entry["source"])
                        .count()
                        != 1
                {
                    return Err("IDENTITY_CONFLICT".into());
                }
            }
            ["", "rule", "target"] | ["", "cutoff"] | ["", "displayCents"] => {}
            _ => return Err("UNSUPPORTED_CHANGE".into()),
        }
        *new.pointer_mut(path).ok_or("INVALID_CHANGE")? =
            change.get("value").ok_or("INVALID_CHANGE")?.clone();
    }
    // No editable field can introduce a replacement edge. Validate the
    // full native archive on an edit, even if the cutoff precedes the edge.
    if replay::corrected(&new) {
        if !a["case"].is_string() || !native_case(s, &old) {
            return Err("NATIVE_CORRECTION".into());
        }
        replay::scenario(&new)?;
    } else {
        replay::checked(&new)?;
    }
    let change = replay::comparison(&old, &new, s["actor"] == "owner")?;
    let prior = remember(s, "case", &old);
    let case = remember(s, "case", &new);
    let mut saved = s["compat"]["editions"][txt(&s["revision"])].clone();
    let old_version = txt(&s["revision"]).to_owned();
    saved[txt(&old["id"])] = old.clone();
    s["compat"]["editions"][&old_version] = saved.clone();
    saved[txt(&new["id"])] = new.clone();
    s["compat"]["original"] = old;
    s["compat"]["selected"] = new.clone();
    s["compat"]["approval"] = Value::Null;
    let rev = s["rev"]
        .as_u64()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("INVALID_REV")?;
    let revision = format!("R{rev}");
    s["rev"] = json!(rev);
    s["revision"] = json!(revision);
    s["definitions"][&revision] = s["draft"].clone();
    s["compat"]["editions"][&revision] = saved;
    s["records"][&revision] = json!({"case":new,"previous":prior,"draft":s["draft"]});
    Ok(
        json!({"case":case,"revision":revision,"diff":change,"base_hash":digest(&new),"previous":prior}),
    )
}
mod prefix;
use prefix::prefix;
// Native provenance is anchored in the captured archive. Edits may change
// a receipt time, never a report identity, payload or replacement target.
/// The numbered version log, with any indexed version it lacks numbered
/// next, oldest first. An earlier build saves to the index but not the log:
/// a whole home from before numbering, or versions saved after a roll back.
/// The list shows these numbers before the next save, which then keeps them.
pub(crate) fn version_log(s: &Value) -> Vec<Value> {
    let mut log = arr(&s["compat"]["log"]).to_vec();
    for old in arr(&s["compat"]["edits"]).iter().rev() {
        if !log.iter().any(|e| e["edit"] == old["edit"]) {
            log.push(json!({"n":log.len() + 1,"edit":old["edit"],"run":old["run"],"verdict":old["verdict"],"time":old["time"]}));
        }
    }
    log
}
fn native_case(s: &Value, c: &Value) -> bool {
    let id = txt(&c["id"]);
    if !matches!(id, "festival" | "weather") {
        return false;
    }
    let archive = native(s, id, 0);
    let reports = arr(&c["reports"]);
    reports.len() == arr(&archive["reports"]).len()
        && reports
            .iter()
            .zip(arr(&archive["reports"]))
            .all(|(row, original)| {
                let mut copy = original.clone();
                copy["received"] = row["received"].clone();
                &copy == row
            })
}
#[cfg(test)]
fn run(s: &mut Value, a: &Value) -> R {
    run_at(Path::new("."), s, a)
}
fn run_at(root: &Path, s: &mut Value, a: &Value) -> R {
    if a["lock"] != s["lock"] {
        return Err("LOCK_MISMATCH".into());
    }
    let boundary = &a["boundary"];
    let src = &a["source"];
    if crate::history::retrieval::requested(a) {
        return crate::history::retrieval::start(root, s, a);
    }
    if src == "watch" && s["draft"]["template"] == "watch/1" {
        // Authored clocks use epoch milliseconds. Playback expands the
        // recorded prefix against its original revision, never today's draft.
        let m = boundary["minute"].as_u64().ok_or("BOUNDARY_REQUIRED")?;
        if boundary["view"] != "known" || boundary.get("cutoff").is_some() {
            return Err("INVALID_BOUNDARY".into());
        }
        let row = crate::history::explain(root, s, &format!("d-{m}"))?;
        if let Some(at) = boundary.get("seq") {
            let seq = at.as_u64().ok_or("INVALID_BOUNDARY")?;
            if row["seq"].as_u64().is_none_or(|n| n > seq) {
                return Err("BOUNDARY_MISMATCH".into());
            }
        }
        let draft = &s["definitions"][txt(&row["revision"])];
        if row["minute"] != m
            || row["lock"] != a["lock"]
            || row["rule"] != "watch-v1"
            || draft["template"] != "watch/1"
            || row["event"] != draft["watch"]["event"]
        {
            return Err("BOUNDARY_UNAVAILABLE".into());
        }
        let d = row;
        let name = remember(
            s,
            "replay",
            &json!({"schema":"bc.frozen-watch/1","decision":d["id"],"revision":d["revision"],"seq":d["seq"],"decision_digest":digest(&d)}),
        );
        return Ok(json!({"run":name,"decisions":[d],"gaps":[],"profile":"frozen-watch"}));
    }
    if let Some(at) = boundary.get("seq") {
        let seq = at.as_u64().ok_or("INVALID_BOUNDARY")?;
        let m = boundary["minute"].as_u64().ok_or("BOUNDARY_REQUIRED")?;
        if s["decisions"][format!("d-{m}")]["seq"]
            .as_u64()
            .is_none_or(|n| n > seq)
        {
            return Err("BOUNDARY_MISMATCH".into());
        }
        if !matches!(txt(src), "weather" | "festival")
            || s["compat"]["editions"][txt(&s["revision"])]
                .get(txt(src))
                .is_some()
        {
            return Err("BOUNDARY_UNAVAILABLE".into());
        }
    }
    let mut archived = false;
    let mut input = if src.get("lesson").is_some() {
        crate::lesson::read(s, src, false)?
    } else if let Ok(v) = lookup(s, src)
        && v["schema"] == VECTORS
    {
        v
    } else {
        let c = choose(s, src)?;
        archived = src.is_string() && native_case(s, &c);
        json!({"schema":VECTORS,"cases":[c]})
    };
    if let Some(m) = boundary.get("minute").or_else(|| boundary.get("cutoff")) {
        if m.as_u64().is_none_or(|n| n > u32::MAX as u64) {
            return Err("INVALID_CUTOFF".into());
        }
        for c in input["cases"].as_array_mut().ok_or("INVALID_VECTORS")? {
            if !c.is_object() {
                return Err("INVALID_VECTORS".into());
            }
            c["cutoff"] = m.clone();
        }
    }
    // A saved input is an independent, authorized private record. Never put
    // the unfiltered document in the decision, its trace or its digest.
    let edit = if (src["schema"] == VECTORS
        || txt(src).starts_with("case-")
        || s["compat"]["proposals"].get(txt(src)).is_some())
        && boundary["view"] == "known"
        && src.get("lesson").is_none()
        && crate::guides::replay::validate(&input).is_ok()
    {
        Some(input.clone())
    } else {
        None
    };
    // Adopting makes a saved input the project's current answer. Only a saved
    // input can be adopted, and a try without `adopt` never changes it.
    let adopt = a["adopt"] == true;
    if adopt && edit.is_none() {
        return Err("ADOPT_NEEDS_SAVED_INPUT".into());
    }
    if archived
        || matches!(
            txt(src),
            "festival" | "weather" | "selected" | "current" | "original"
        )
        || boundary["view"] == "known"
    {
        for c in input["cases"].as_array_mut().ok_or("INVALID_VECTORS")? {
            // A recorded scenario already passed admission. Imported data has
            // no such guarantee. Leave a malformed case intact for one() to
            // reject without losing its well-formed siblings.
            if archived || replay::checked(c).is_ok() {
                prefix(c);
            }
        }
    }
    if archived && arr(&input["cases"]).iter().any(replay::corrected) {
        let c = &input["cases"][0];
        let evaluated = replay::scenario(c)?;
        let mut d = replay::decision(&evaluated["result"], &evaluated["trace"]);
        d["schema"] = json!("bc.decision/1");
        d["minute"] = c["cutoff"].clone();
        d["event"] = c["rule"]["event"].clone();
        d["rule"] = c["rule"]["version"].clone();
        d["reversal"] =
            json!("A conflicting final requires review. A verified replacement can resolve it.");
        let name = remember(
            s,
            "replay",
            &json!({"schema":"bc.corrected-replay/1","decision":d,"inputs":[c]}),
        );
        return Ok(json!({"run":name,"decisions":[d],"gaps":[],"profile":"native-correction"}));
    }
    let mut v = evaluate(&input)?;
    if let Some(slot) = src.get("lesson") {
        let binding = &s["lessons"]["active"][txt(slot)];
        v["provenance"] = json!({"slot":slot,"edition":binding["edition"],"version":binding["version"],"manifest":binding["manifest"],"revision":s["revision"],"engine":env!("CARGO_PKG_VERSION")});
    }
    let name = remember(s, "replay", &v);
    let mut decisions = vec![];
    for (r, t) in arr(&v["results"]).iter().zip(arr(&v["traces"])) {
        let mut decision = replay::decision(r, t);
        if let Some(p) = v.get("provenance") {
            decision["provenance"] = p.clone();
        }
        decisions.push(decision);
    }
    let mut result = json!({"run":name,"decisions":decisions,"gaps":[]});
    if src.get("lesson").is_some() && input["freeIds"].is_array() {
        result["shared"] = input["freeIds"].clone();
    }
    if let Some(source) = edit {
        let id = remember(
            s,
            "edit",
            &json!({"source":source,"view":"known","run":name,"engine":env!("CARGO_PKG_VERSION"),"lock":s["lock"]}),
        );
        let mut entry = json!({"edit":id,"run":name,"verdict":decisions[0]["verdict"],"time":crate::now(),"revision":s["revision"]});
        // Every distinct saved version keeps one number for good, in saving
        // order. Saving the same input again keeps its number.
        let mut log = version_log(s);
        let n = match log.iter().find(|e| e["edit"] == id) {
            Some(e) => e["n"].clone(),
            None => {
                let n = json!(log.len() + 1);
                log.push(json!({"n":n,"edit":id,"run":name,"verdict":entry["verdict"],"time":entry["time"],"case":source["cases"][0]["id"]}));
                n
            }
        };
        s["compat"]["log"] = json!(log);
        entry["n"] = n;
        let mut index = arr(&s["compat"]["edits"]).to_vec();
        index.retain(|v| v["edit"] != id);
        index.insert(0, entry.clone());
        index.truncate(16);
        s["compat"]["edits"] = json!(index);
        if adopt && s["compat"]["current"]["edit"] != entry["edit"] {
            let mut current = entry.clone();
            current["adopted"] = json!(crate::now());
            // Append only: earlier answers stay as they were, with what each
            // adoption replaced. The oldest entries past 100 are counted.
            let mut history = arr(&s["compat"]["adoptions"]).to_vec();
            history.push(json!({"edit":entry["edit"],"run":entry["run"],"verdict":entry["verdict"],"time":current["adopted"],"replaced":s["compat"]["current"]["edit"]}));
            if history.len() > 100 {
                let dropped = history.len() - 100;
                history.drain(..dropped);
                s["compat"]["adoptionsDropped"] =
                    json!(s["compat"]["adoptionsDropped"].as_u64().unwrap_or(0) + dropped as u64);
            }
            s["compat"]["adoptions"] = json!(history);
            s["compat"]["current"] = current;
        }
        result["saved"] = entry;
    }
    if s["compat"]["current"].is_object() {
        result["current"] = s["compat"]["current"].clone();
    }
    Ok(result)
}
fn compare_runs(s: &Value, a: &Value) -> R {
    let inputs = |r: &Value| -> Result<(Vec<Value>, bool), String> {
        if let Ok(v) = lookup(s, r)
            && (v["schema"] == RESULTS || v["schema"] == "bc.corrected-replay/1")
        {
            if r.is_object() && arr(&v["inputs"]).iter().any(replay::corrected) {
                return Err("NATIVE_CORRECTION".into());
            }
            return Ok((arr(&v["inputs"]).to_vec(), true));
        }
        let c = choose(s, r)?;
        if replay::corrected(&c) && (!r.is_string() || !native_case(s, &c)) {
            return Err("NATIVE_CORRECTION".into());
        }
        Ok((vec![c], false))
    };
    let (left, run_a) = inputs(&a["before"])?;
    let (right, run_b) = inputs(&a["after"])?;
    if left.len() != right.len()
        || left.is_empty()
        || left.iter().zip(&right).any(|(x, y)| x["id"] != y["id"])
    {
        return Err("INCOMPATIBLE_RUNS".into());
    }
    // A frozen run never expands into its full source. Only paired case
    // references under the owner may reveal pre-edit future timestamps.
    let full = s["actor"] == "owner" && !run_a && !run_b;
    if left.len() == 1 {
        return replay::comparison(&left[0], &right[0], full);
    }
    let rows = left
        .iter()
        .zip(&right)
        .map(|(x, y)| replay::comparison(x, y, full))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(
        json!({"mode":rows[0]["mode"],"first":rows.iter().find(|v|!v["first"].is_null()),"first_effect":rows.iter().find(|v|!v["first_effect"].is_null()),"changes":rows,"gaps":[]}),
    )
}
fn collection(s: &mut Value, a: &Value, root: &Path) -> R {
    let operation = crate::guides::replay::comparison_op(s, &a["operation"])?;
    let suite = if a["suite"].get("lesson").is_some() {
        crate::lesson::read(s, &a["suite"], true)?
    } else if a["suite"] == "personal" {
        s["compat"]["personal"].clone()
    } else {
        lookup(s, &a["suite"])?
    };
    if a["expected"] != "embedded" && a["expected"] != a["suite"] {
        let e = lookup(s, &a["expected"])?;
        if e != suite {
            return Err("BASELINE_MISMATCH".into());
        }
    }
    let actual = lookup(s, &a["actual"])?;
    if actual.get("coverage").is_some() && actual["coverage"] != a["coverage"] {
        return Err("COVERAGE_MISMATCH".into());
    }
    let mut omitted = vec![];
    let mut docs = vec![];
    if actual["schema"] == RESULTS {
        docs.push(actual)
    } else if let Some(files) = actual["files"].as_array() {
        let mut files = files.clone();
        files.sort_by(|a, b| {
            txt(&a["path"])
                .encode_utf16()
                .cmp(txt(&b["path"]).encode_utf16())
        });
        for f in files {
            let name = txt(&f["path"]);
            if !name.to_ascii_lowercase().ends_with(".json")
                || name.starts_with('/')
                || name.contains('\\')
                || name
                    .split('/')
                    .any(|v| v.is_empty() || v == ".." || v == ".")
            {
                omitted.push(name.to_owned());
                continue;
            }
            let data = if f["data"].is_object() {
                Ok(f["data"].clone())
            } else {
                wire::read(root, txt(&f["file"]), 1_048_576)
                    .and_then(|b| wire::parse_exact(&b, true))
            };
            match data {
                Ok(d) => docs.push(d),
                Err(_) => omitted.push(name.to_owned()),
            }
        }
    } else {
        return Err("INVALID_SUBMISSION".into());
    }
    let collection = collections::Collection::open(s, a, &suite)?;
    let name = collection.name.clone();
    let mut outcome = compare(
        &suite,
        &docs,
        a["coverage"] == "full",
        &collection.prior,
        &omitted,
    )?;
    let attempt = collection.commit(s, &suite, &mut outcome["report"]);
    let report = &outcome["report"];
    let retest = remember(s, "retest", &outcome["retest"]);
    let mut result = json!({"collection":name,"report":report,"attempt":attempt,"retest":retest,"history":attempt,"legacy_status":report["status"]});
    let mut summary = crate::guides::replay::summary(report, &attempt);
    crate::guides::replay::index_comparison(s, operation, &mut summary);
    s["compat"]["lastComparison"] = summary.clone();
    result["summary"] = summary;
    if report["status"] == 2 {
        result["status"] = json!("partial")
    }
    Ok(result)
}
pub fn handle(op: &str, a: &Value, s: &mut Value, root: &Path) -> R {
    if s["compat"]["blind"][txt(&s["actor"])] == true && op != "tutor.step" {
        return Err("FORBIDDEN".into());
    }
    match op {
        "replay.run" => run_at(root, s, a),
        "replay.compare" => compare_runs(s, a),
        "case.add" => {
            let c = replay::input(&a["case"]);
            replay::checked(&c)?;
            let id = txt(&c["id"]);
            if s["compat"]["proposals"].get(id).is_some()
                || matches!(
                    id,
                    "original" | "selected" | "current" | "festival" | "weather"
                )
            {
                return Err("IDENTITY_CONFLICT".into());
            }
            let record = remember(s, "case", &c);
            s["compat"]["proposals"][id] = c.clone();
            Ok(json!({"case":record,"id":id,"lineage":s["id"],"base_hash":digest(&c)}))
        }
        "case.edit" => edit(s, a),
        "case.test" => {
            let case = choose(s, &a["case"])?;
            let got = lookup(s, &a["actual"])?;
            let expected = lookup(s, &a["expected"])?;
            let mut c = case.clone();
            c["expected"] = expected;
            let outcome = compare(
                &json!({"schema":VECTORS,"cases":[c]}),
                &[got],
                true,
                &Value::Null,
                &[],
            )?;
            Ok(
                json!({"verified":outcome["report"]["verified"]==1,"report":outcome["report"],"independent":false}),
            )
        }
        "rule.map" => {
            let v = replay::mapping(a)?;
            let id = remember(s, "mapping", &v);
            Ok(
                json!({"mapping":id,"digest":digest(&v),"preview":v["preview"],"blockers":["review-required"]}),
            )
        }
        "review.record" if a["kind"] == "mapping" => {
            let mapping = lookup(s, &a["target"])?;
            if a["disposition"] != "approve"
                || s["actor"] != "owner"
                || mapping["schema"] != "bc.rule-map/1"
                || !arr(&a["basis"]).contains(&json!(digest(&mapping)))
                || !a["target"].is_string()
            {
                return Err("REVIEW_REQUIRED".into());
            }
            s["compat"]["approval"] = a["target"].clone();
            Ok(json!({"revision":a["target"],"tasks":["fictional-only"]}))
        }
        "review.record" if a["kind"] == "test" => {
            if a["disposition"] != "approve" {
                return Err("REVIEW_REQUIRED".into());
            }
            let doc = lookup(s, &a["scope"])?;
            let suite = compare::review(&s["compat"]["proposals"], &s["compat"]["personal"], &doc)?;
            let id = remember(s, "suite", &suite);
            s["compat"]["personal"] = suite;
            Ok(json!({"revision":id,"tasks":["collection.compare"],"independent":false}))
        }
        "collection.compare" => collection(s, a, root),
        "task.resolve" => teach::resolve(s, a),
        "task.export" => teach::export(s, a, root),
        "tutor.open" => teach::open(s, a),
        "tutor.step" => teach::step(s, a),
        "exercise.check" => {
            if txt(&a["exercise"]).starts_with("study-") {
                #[cfg(feature = "education")]
                return education::check(a, s, root);
                #[cfg(not(feature = "education"))]
                return Err("PROFILE_UNAVAILABLE".into());
            }
            let x = lookup(s, &a["exercise"])?;
            if digest(&x) != a["inputs"] {
                return Err("INTEGRITY".into());
            }
            if a.get("result").is_some() || a.get("subset").is_some() {
                return Err("PROFILE_UNAVAILABLE".into());
            }
            let out = exercise::free(&x)?;
            Ok(json!({"counts":{"passed":out["passed"],"total":out["total"]},"report":out}))
        }
        "legacy.inspect" | "legacy.import" | "legacy.export" | "legacy.job" => {
            interchange::handle(op, a, s, root)
        }
        _ => Err("UNKNOWN_OPERATION".into()),
    }
}
#[cfg(test)]
mod tests;
