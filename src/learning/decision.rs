//! Decision records for operator views (AC-32, Core half). Each learning loop
//! ends in one `bc.learning-decision/1` record that the site renders without
//! recomputing anything: the decision, its denominator, the strongest
//! counterexample, an evidence drill-down by record id, the corrections that
//! changed it and the one reversible action that would undo it.
//!
//! Two kinds come from Core. `usefulness` is a forecast study (Loop A): did
//! the challenger do the job better on the frozen population. `understanding`
//! is a lesson (Loop B): did a changed explanation transfer, unaided, to a
//! different subject. The third view, sustainable acquisition, belongs to the
//! site's revenue loop and is never derived from these records. No decision
//! here reads conversion, clicks or revenue.
use super::{R, V, digest, json, text};

fn content_id(prefix: &str, body: &V) -> String {
    format!("{prefix}-{}", digest(body))
}

/// Store a content-addressed record once. Same evidence, same id.
fn keep(s: &mut V, schema: &str, prefix: &str, body: V) -> String {
    let id = content_id(prefix, &body);
    if s["records"][&id].is_null() {
        s["records"][&id] = json!({"schema":schema,"id":id,"project":s["id"],"body":body,
            "digest":digest(&body),"seq":s["seq"]});
    }
    id
}

fn records_of(s: &V, schema: &str, pick: impl Fn(&V) -> bool) -> Vec<V> {
    let mut v: Vec<V> = s["records"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, r)| r)
        .filter(|r| r["schema"] == schema && pick(r))
        .cloned()
        .collect();
    v.sort_by(|a, b| {
        (a["seq"].as_u64(), text(&a["recorded_at"]), text(&a["id"])).cmp(&(
            b["seq"].as_u64(),
            text(&b["recorded_at"]),
            text(&b["id"]),
        ))
    });
    v
}

/// The usefulness decision for a forecast study: the newest report decides.
pub fn forecast(s: &mut V, sid: &str, reports: &[V]) -> V {
    let st = s["learning"]["forecast"]["studies"][sid].clone();
    let newest = st["reports"].as_object().and_then(|m| {
        m.iter()
            .max_by(|x, y| x.0.cmp(y.0))
            .map(|(_, r)| text(r).to_owned())
    });
    let Some(rid) = newest else {
        return json!({"schema":"bc.learning-decision/1","kind":"usefulness","study":sid,
            "decision":"no-report","reason":"nothing has been scored yet"});
    };
    let sum = s["records"][&rid]["summary"].clone();
    let mut corrections = vec![];
    for (e, h) in st["labels"].as_object().into_iter().flatten() {
        for id in h.as_array().into_iter().flatten().skip(1) {
            let b = &s["records"][text(id)]["body"];
            corrections.push(
                json!({"event":e,"label":id,"vintage":b["vintage"],"supersedes":b["supersedes"],
                "reason":b["reason"],"class":b["class"],"known_at":b["known_at"]}),
            );
        }
    }
    let restatements: Vec<V> = reports
        .iter()
        .filter(|r| !r["summary"]["restates"].is_null())
        .map(|r| json!({"report":r["id"],"restates":r["summary"]["restates"],"impact":r["summary"]["impact"]}))
        .collect();
    let root = {
        let mut cur = sid.to_owned();
        for _ in 0..64 {
            match s["learning"]["forecast"]["studies"][&cur]["parent"].as_str() {
                Some(p) => cur = p.to_owned(),
                None => break,
            }
        }
        cur
    };
    let active = s["learning"]["forecast"]["lineages"][&root]["active"].clone();
    let reversible = match active.as_str() {
        Some(a) => json!({"op":"forecast.revert","args":{"successor":a,"reason":"<why>"},
            "effect":"proposes the team before this lineage's first successor; applied only through plan and apply"}),
        None => {
            json!({"op":null,"why":"nothing from this lineage is promoted, so there is nothing to undo"})
        }
    };
    let mut evidence = vec![json!(sid), json!(rid)];
    for (_, v) in st["seals"].as_object().into_iter().flatten() {
        evidence.push(v["record"].clone());
    }
    for c in &corrections {
        evidence.push(c["label"].clone());
    }
    let denominator = json!({"study":sum["denominator"],"arms":sum["arms"].as_object().map(|m| m.iter().map(|(k, a)| (k.clone(),
        json!({"forecast":a["forecast"],"scored":a["scored"],"abstained":a["abstained"],"overridden":a["overridden"],"invalid":a["invalid"]}))).collect::<serde_json::Map<_, _>>())});
    let body = json!({"schema":"bc.learning-decision/1","kind":"usefulness","study":sid,"lineage":root,
        "question":st["plan"]["hypothesis"],"report":rid,"cutoff":sum["cutoff"],
        "decision":sum["verdict"]["verdict"],"promote":sum["verdict"]["promote"],"reasons":sum["verdict"]["reasons"],
        "scores":sum["arms"].as_object().map(|m| m.iter().map(|(k, a)| (k.clone(), a["brier"].clone())).collect::<serde_json::Map<_, _>>()),
        "paired":{"families":sum["paired"]["families"],"wins":sum["paired"]["wins"],"losses":sum["paired"]["losses"],
            "ties":sum["paired"]["ties"],"sign_test":sum["paired"]["sign_test"],"median_ci_bps2":sum["paired"]["median_ci_bps2"]},
        "denominator":denominator,
        "counterexample":sum["paired"]["counterexample"],"worst_slice":sum["paired"]["worst_slice"],
        "corrections":corrections,"restatements":restatements,"active_successor":active,
        "reversible_action":reversible,"evidence":evidence,
        "labels":"synthetic","evidence_class":sum["evidence_class"],
        "excluded_inputs":["conversion","clicks","revenue","acquisition"],
        "drill_down":"record.get on any id in evidence; forecast.run phase=export for the whole study"});
    let id = keep(s, "bc.learning-decision/1", "ldecision", body.clone());
    json!({"record":id,"body":body})
}

/// The whole product loop for one lesson name, exported for the site, with
/// the understanding decision at its head.
pub fn lesson_export(s: &mut V, any: &str) -> R {
    let row = s["learning"]["lessons"]["rows"][any].clone();
    if row.is_null() {
        return Err("UNKNOWN_RESOURCE".into());
    }
    let name = text(&row["name"]).to_owned();
    let mut versions: Vec<(u64, String, V)> = s["learning"]["lessons"]["rows"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, r)| r["name"] == name.as_str())
        .map(|(id, r)| (r["version"].as_u64().unwrap_or(0), id.clone(), r.clone()))
        .collect();
    versions.sort_by_key(|v| v.0);
    let ids: Vec<String> = versions.iter().map(|v| v.1.clone()).collect();
    let rec = |id: &V| s["records"][text(id)].clone();
    let mut runs: Vec<String> = vec![];
    fn add(runs: &mut Vec<String>, v: &V) {
        if let Some(x) = v.as_str().filter(|x| !x.is_empty()) {
            if !runs.iter().any(|r| r == x) {
                runs.push(x.to_owned())
            }
        }
    }
    let mut out_versions = vec![];
    for (_, id, r) in &versions {
        let body = s["records"][id]["body"].clone();
        for x in body["supporting"].as_array().into_iter().flatten() {
            add(&mut runs, x);
        }
        for x in body["opposing"].as_array().into_iter().flatten() {
            add(&mut runs, x);
        }
        add(&mut runs, &body["lesson"]["contrary_search"]);
        add(&mut runs, &body["lesson"]["test"]);
        for x in r["results"].as_array().into_iter().flatten() {
            add(&mut runs, &x["run"]);
        }
        let review = s["reviews"][text(&r["review"])].clone();
        out_versions.push(
            json!({"lesson":id,"version":r["version"],"state":r["state"],"record":s["records"][id],
            "review":review,"review_record":rec(&review["revision"]),"fixture":rec(&r["fixture"]),
            "results":r["results"],"case":r["case"]}),
        );
    }
    let surfaces = records_of(s, "bc.surface-update/1", |x| {
        ids.iter().any(|i| x["body"]["lesson"] == i.as_str())
    });
    let cases: Vec<V> = versions
        .iter()
        .filter_map(|(_, _, r)| r["case"].as_str())
        .fold(vec![], |mut acc: Vec<String>, c| {
            if !acc.iter().any(|x| x == c) {
                acc.push(c.to_owned())
            }
            acc
        })
        .iter()
        .map(|c| s["records"][c].clone())
        .collect();
    let uses = records_of(s, "bc.lesson-use/1", |x| {
        x["body"]["applied"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|a| ids.iter().any(|i| a == i.as_str()))
            || x["body"]["refused"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|a| ids.iter().any(|i| a[0] == i.as_str()))
    });
    let run_records: Vec<V> = runs.iter().map(|r| s["records"][r].clone()).collect();
    let state: serde_json::Map<String, V> = s["learning"]["surfaces"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| {
            v["lineage"] == name.as_str()
                || ids
                    .iter()
                    .any(|i| v["lesson"] == i.as_str() || v["before"] == i.as_str())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    // The decision: which version stands now, and what measured it.
    let current = versions
        .iter()
        .rev()
        .find(|(_, _, r)| r["state"] == "routed")
        .map(|(_, id, r)| (id.clone(), r.clone()));
    let transfer = |r: &V| {
        r["results"]
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .find(|x| x["phase"] == "transfer")
            .map(|x| s["records"][text(&x["run"])]["body"]["result"].clone())
            .or_else(|| {
                let t = &s["records"][text(&s["records"][text(&r["fixture"])]["body"]["retest"])];
                t.get("body").map(|b| b["result"].clone())
            })
    };
    let mut counterexample = V::Null;
    for (_, _, r) in versions.iter().rev() {
        if let Some(c) = r["case"].as_str() {
            let run = text(&s["records"][c]["body"]["teaching_run"]);
            let res = &s["records"][run]["body"]["result"];
            if let Some(f) = res["failures"].as_array().and_then(|f| f.first()) {
                counterexample = json!({"source":"regression","run":run,"lesson":r["name"],"version":r["version"],
                    "learner":f["learner"],"after":f["after"],"errors":f["errors"]});
                break;
            }
        }
    }
    if counterexample.is_null() {
        for id in &runs {
            let b = &s["records"][id]["body"];
            if b["phase"] == "contrary" {
                if let Some(c) = b["result"]["contrary"].as_array().and_then(|c| c.first()) {
                    counterexample = json!({"source":"contrary-search","run":id,"case":c});
                    break;
                }
            }
        }
    }
    let corrections: Vec<V> = versions
        .iter()
        .filter(|(v, _, _)| *v > 1)
        .map(|(_, id, r)| json!({"lesson":id,"version":r["version"],"supersedes":r["previous"],"state":r["state"],"case":r["case"]}))
        .collect();
    let (decision, reversible, measured, denominator) = match &current {
        Some((id, r)) => {
            let m = transfer(r).unwrap_or(V::Null);
            (
                json!(format!("keep version {}", r["version"])),
                json!({"op":"lesson.revert","args":{"lesson":id,"reason":"<why>"},
                    "effect":"restores the previous reviewed version on every surface, or withdraws it there if none"}),
                json!({"subject":m["subject"],"explained_on":m["explained_on"],"new":{"correct":m["new"]["correct"],"total":m["new"]["total"],
                    "accuracy":m["new"]["accuracy"]},"old":if m["old"].is_null() {V::Null} else {json!({"correct":m["old"]["correct"],"total":m["old"]["total"]})},
                    "gain_items":m["gain_items"]}),
                json!({"items":m["new"]["total"],"unaided":true}),
            )
        }
        None => (
            json!("no lesson in use"),
            json!({"op":"lesson.propose","why":"every version is reverted, held or unreviewed; a new version needs its own evidence"}),
            V::Null,
            V::Null,
        ),
    };
    let mut evidence: Vec<V> = ids.iter().map(|i| json!(i)).collect();
    evidence.extend(runs.iter().map(|r| json!(r)));
    evidence.extend(surfaces.iter().map(|x| x["id"].clone()));
    let decision_body = json!({"schema":"bc.learning-decision/1","kind":"understanding","lesson":name,
        "question":"Does the changed explanation transfer, unaided, to a different subject without harm?",
        "decision":decision,"current":current.as_ref().map(|c| json!(c.0)),"measured":measured,"denominator":denominator,
        "counterexample":counterexample,"corrections":corrections,"reversible_action":reversible,
        "surfaces":state,"evidence":evidence,"labels":"synthetic","learner":"deterministic synthetic learner, not people",
        "excluded_inputs":["conversion","clicks","revenue","acquisition"],
        "drill_down":"record.get on any id in evidence; teaching.run phase=export for the whole loop"});
    let did = keep(
        s,
        "bc.learning-decision/1",
        "ldecision",
        decision_body.clone(),
    );
    let body = json!({"schema":"bc.lesson-export/1","lesson":name,"decision":{"record":did,"body":decision_body},
        "versions":out_versions,"runs":run_records,"surface_updates":surfaces,"surfaces":state,"cases":cases,"uses":uses,
        "consumers":{"tutor":"site tutor renders surface-update records for surface tutor",
            "agents-card":"For Agents card","edge-reference":"Edge reference note","editorial-queue":"editorial follow-up queue item"},
        "synthetic":true});
    let id = keep(s, "bc.lesson-export/1", "lexport", body.clone());
    Ok(
        json!({"phase":"export","result":{"export":{"record":id,"digest":digest(&body),"body":body}},"record":id}),
    )
}
