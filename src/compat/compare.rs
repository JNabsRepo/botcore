//! Input-bound history. Batch validity, coverage and agreement are independent.
use super::*;
use replay::{checked, input, single, token};
fn valid_answer(x: &Value) -> bool {
    matches!(
        txt(&x["verdict"]),
        "YES" | "NO" | "WAIT" | "REVIEW" | "INVALID"
    ) && x["visibleIds"].as_array().is_some_and(|ids| {
        let mut set = BTreeSet::new();
        ids.iter().all(|v| token(v) && set.insert(txt(v)))
    })
}
fn ids(v: &Value) -> BTreeSet<&str> {
    arr(&v["visibleIds"]).iter().map(txt).collect()
}
fn normalized(v: &Value) -> Value {
    json!({"verdict":v["verdict"],"visibleIds":ids(v)})
}
fn matches(a: &Value, b: &Value) -> bool {
    a["verdict"] == b["verdict"] && ids(a) == ids(b)
}
pub(super) fn validate(suite: &Value) -> Result<(), String> {
    if suite["schema"] != VECTORS
        || arr(&suite["cases"]).is_empty()
        || arr(&suite["cases"]).len() > 500
    {
        return Err("INVALID_SUITE".into());
    }
    let mut used = BTreeSet::new();
    for c in arr(&suite["cases"]) {
        let e = &c["expected"];
        if !token(&c["id"]) || !used.insert(txt(&c["id"])) || !valid_answer(e) {
            return Err("INVALID_BASELINE".into());
        }
        if suite["scope"] == "personal" {
            checked(c)?;
            if e["verdict"] == "INVALID"
                || e["reviewed"] != true
                || e["reviewedInput"] != input(c)
                || ["reviewer", "reason"]
                    .iter()
                    .any(|k| txt(&e[k]).trim().is_empty())
                || ids(e)
                    .iter()
                    .any(|id| !arr(&c["reports"]).iter().any(|r| r["id"] == *id))
            {
                return Err("REVIEW_REQUIRED".into());
            }
        }
    }
    Ok(())
}
pub(super) fn review(proposed: &Value, suite: &Value, doc: &Value) -> R {
    if doc["schema"] != "ss.replay.review/1" || arr(&doc["tests"]).is_empty() {
        return Err("REVIEW_REQUIRED".into());
    }
    let mut cases = arr(&suite["cases"]).to_vec();
    for row in arr(&doc["tests"]) {
        let source = txt(&row["source"]);
        let id = txt(&row["id"]);
        let mut c = input(&proposed[source]);
        checked(&c)?;
        if proposed.get(id).is_some() || id == source {
            return Err("IDENTITY_CONFLICT".into());
        }
        c["id"] = json!(id);
        c["expected"] = json!({"verdict":row["verdict"],"visibleIds":row["visibleIds"],"reason":row["reason"],"reviewer":row["reviewer"],"reviewed":row["reviewed"],"reviewedInput":c.clone(),"derivedFrom":source});
        cases.push(c);
    }
    let p = json!({"schema":VECTORS,"scope":"personal","cases":cases});
    validate(&p)?;
    Ok(p)
}
fn previous(
    prior: &Value,
    base: &BTreeMap<&str, &Value>,
) -> Result<BTreeMap<String, Value>, String> {
    let mut old = BTreeMap::new();
    if prior.is_null() {
        return Ok(old);
    }
    if prior["schema"] != "ss.replay.comparison/1"
        || prior["edition"] != 1
        || !matches!(
            txt(&prior["version"]),
            "1.0.0-rc.3" | "1.0.0-rc.4" | "1.0.0-rc.5"
        )
    {
        return Err("UNSUPPORTED_PRIOR".into());
    }
    for k in ["history", "rows"] {
        let mut unique = BTreeSet::new();
        for h in prior[k].as_array().ok_or("INVALID_PRIOR")? {
            let id = txt(&h["id"]);
            if !token(&h["id"])
                || !unique.insert(id)
                || !valid_answer(&h["actual"])
                || h["baseline"]["id"] != id
                || !h["verified"].is_boolean()
                || k == "history" && h["verified"] != true
            {
                return Err("INVALID_PRIOR".into());
            }
            if k == "history" && base.get(id) == Some(&&h["baseline"]) {
                old.insert(id.to_owned(), h.clone());
            }
        }
    }
    Ok(old)
}
pub fn compare(
    suite: &Value,
    submissions: &[Value],
    all: bool,
    prior: &Value,
    omitted: &[String],
) -> R {
    validate(suite)?;
    let cases = arr(&suite["cases"]);
    let base: BTreeMap<_, _> = cases.iter().map(|c| (txt(&c["id"]), c)).collect();
    let mut history = previous(prior, &base)?;
    let personal = suite["scope"] == "personal";
    let mut seen = BTreeSet::new();
    let mut actual = BTreeMap::new();
    let mut variants = vec![];
    let mut unverified = BTreeSet::new();
    let mut errors: Vec<String> = omitted.iter().map(|n| format!("omitted {n}")).collect();
    let mut discrepancies = vec![];
    let mut files = vec![];
    for (i, file) in submissions.iter().enumerate() {
        files.push(digest(file));
        let rs = arr(&file["results"]);
        if file["schema"] != RESULTS
            || rs.is_empty()
            || rs.len() > 500
            || file
                .get("inputs")
                .is_some_and(|a| !a.is_array() || arr(a).len() != rs.len())
        {
            errors.push(format!("invalid results or copies in file {i}"));
            continue;
        }
        for (j, r) in rs.iter().enumerate() {
            let id = txt(&r["id"]);
            let Some(c) = base.get(id) else {
                errors.push(format!("unknown case {id}"));
                continue;
            };
            if !seen.insert(id) {
                actual.remove(id);
                errors.push(format!("duplicate {id}"));
                continue;
            }
            if !valid_answer(r) {
                errors.push(format!("invalid {id}"));
                continue;
            }
            let proof = file.get("inputs").is_some();
            if proof && input(&file["inputs"][j]) != input(c) {
                errors.push(format!("variant {id}"));
                variants.push(id);
                continue;
            }
            if !proof && personal {
                errors.push(format!("missing input {id}"));
                continue;
            }
            if let Some(t) = file["traces"].get(j) {
                let reference = single(c);
                if t != &reference["trace"] {
                    discrepancies.push(id);
                    if !proof
                        && (t["id"] != id
                            || ["rule", "cutoff", "rows"]
                                .iter()
                                .any(|k| t.get(*k).is_some_and(|v| v != &reference["trace"][k])))
                    {
                        errors.push(format!("trace conflict {id}"));
                        variants.push(id);
                        continue;
                    }
                }
            }
            if !proof {
                unverified.insert(id);
            }
            actual.insert(id, normalized(r));
        }
    }
    let free: BTreeSet<_> = arr(&suite["freeIds"]).iter().map(txt).collect();
    let scope = if personal {
        "personal"
    } else if !seen.is_empty() && seen.is_subset(&free) {
        "free"
    } else if seen.is_disjoint(&free) {
        "pack"
    } else {
        "mixed"
    };
    if all && scope == "mixed" {
        errors.push("separate full batches required".into())
    }
    if all && !unverified.is_empty() {
        errors.push("missing input proofs".into())
    }
    if actual.is_empty() {
        errors.push("no comparable rows".into())
    }
    let structural = !errors.is_empty();
    let mut rows = vec![];
    let mut missing = vec![];
    let mut updates = vec![];
    let mut retest = vec![];
    let mut first = None;
    let (mut verified_n, mut matched, mut provisional, mut valid) = (0, 0, 0, 0);
    for &c in base_order(cases, scope, &free).iter() {
        let id = txt(&c["id"]);
        let Some(got) = actual.get(id) else {
            missing.push(id);
            retest.push(input(c));
            continue;
        };
        let e = &c["expected"];
        let agreement = matches(got, e);
        let verified = !unverified.contains(id);
        let prior = if verified {
            history.get(id).map(|h| h["actual"].clone())
        } else {
            None
        };
        let change = if !verified {
            if agreement {
                provisional += 1;
            }
            "unverified"
        } else {
            verified_n += 1;
            if agreement {
                matched += 1;
                if e["verdict"] != "INVALID" {
                    valid += 1
                }
            } else if first.is_none() {
                first = Some(id)
            }
            if structural {
                "unrecorded"
            } else {
                history.insert(
                    id.to_string(),
                    json!({"id":id,"verified":true,"baseline":c,"actual":got}),
                );
                updates.push(id);
                match prior.as_ref() {
                    None => "new",
                    Some(old) if matches(old, e) == agreement => "unchanged",
                    Some(_) if agreement => "fixed",
                    _ => "regressed",
                }
            }
        };
        if !verified || !agreement {
            retest.push(input(c));
        }
        let extra = &ids(got) - &ids(e);
        let absent = &ids(e) - &ids(got);
        let evidence:Vec<_>=arr(&c["reports"]).iter().filter(|r|extra.contains(txt(&r["id"]))||absent.contains(txt(&r["id"]))).map(|r|json!({"id":r["id"],"source":r["source"],"received":r["received"],"published":r["published"],"cutoff":c["cutoff"]})).collect();
        let next = if structural {
            "Resolve the file errors and rerun before updating history."
        } else if !verified {
            "Supply aligned input copies."
        } else if agreement {
            "Keep this test."
        } else if !extra.is_empty() {
            "Check receipt against cutoff."
        } else {
            "Check visible IDs, rule and final status."
        };
        rows.push(json!({"id":id,"verified":verified,"agreement":agreement,"match":verified.then_some(agreement),"baseline":c,"actual":got,"expected":normalized(e),"extra":extra,"absent":absent,"reason":e["reason"],"reviewer":e["reviewer"],"evidence":evidence,"next":next,"rejected":got["verdict"]=="INVALID","prior":prior,"change":change}));
    }
    if all && !missing.is_empty() {
        errors.push("Incomplete suite".to_owned())
    }
    let status = if structural || all && !missing.is_empty() {
        2
    } else if rows.iter().any(|r| r["agreement"] != true) {
        1
    } else {
        0
    };
    let report = json!({"schema":"ss.replay.comparison/1","edition":1,"version":"1.0.0-rc.5","basis":"Saved data only. No bot executed.","scope":scope,
 "coverage":if all{"full"}else{"submitted"},"files":files,"omitted":omitted,"missing":missing,"errors":errors,"unverified":unverified,"variants":variants,"first":first,"rows":rows,
 "verified":verified_n,"provisionalMatches":provisional,"matched":matched,"validReplays":valid,"status":status,
 "history":history.into_values().collect::<Vec<_>>(),"historyUpdates":updates,"traceDiscrepancies":discrepancies});
    Ok(json!({"report":report,"retest":{"schema":VECTORS,"cases":retest}}))
}
fn base_order<'a>(cases: &'a [Value], scope: &str, free: &BTreeSet<&str>) -> Vec<&'a Value> {
    cases
        .iter()
        .filter(|c| {
            matches!(scope, "personal" | "mixed")
                || free.contains(txt(&c["id"])) == (scope == "free")
        })
        .collect()
}
