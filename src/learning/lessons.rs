//! A private lesson registry. A lesson is proposed with its evidence, reviewed
//! through the shared review service, injected only when reviewed, current and
//! an exact context match, routed to teaching surfaces as exported records,
//! and rolled back with every affected surface listed.
//!
//! A lesson can change how something is explained. It can never change a
//! user's result, an editorial conclusion, rights, a grant or a price, and it
//! can never be routed to a commercial surface.
use super::{R, V, digest, enqueue, json, named, owner, save, text};

pub const SURFACES: [&str; 4] = ["tutor", "agents-card", "edge-reference", "editorial-queue"];
const MUST_NEVER: [&str; 4] = [
    "user-results",
    "editorial-conclusions",
    "rights-and-grants",
    "prices-and-offers",
];

fn allowed(v: &V, list: &str) -> R<()> {
    let o = v.as_object().ok_or("INVALID_FIELD")?;
    if o.keys().all(|k| list.split_whitespace().any(|z| z == k)) {
        Ok(())
    } else {
        Err("UNKNOWN_FIELD".into())
    }
}
fn nonempty(v: &V) -> R<&str> {
    v.as_str()
        .filter(|t| !t.trim().is_empty() && t.len() <= 4096)
        .ok_or("INVALID_FIELD".into())
}
fn ids(s: &V, v: &V, may_be_empty: bool) -> R<Vec<String>> {
    let a = v.as_array().ok_or("EVIDENCE_REQUIRED")?;
    if (!may_be_empty && a.is_empty()) || a.len() > 100 {
        return Err("EVIDENCE_REQUIRED".into());
    }
    a.iter()
        .map(|x| {
            let id = named(x)?;
            if super::known(s, id) {
                Ok(id.to_owned())
            } else {
                Err("EVIDENCE_REQUIRED".into())
            }
        })
        .collect()
}

pub fn propose(s: &mut V, l: &V) -> R {
    allowed(
        l,
        "name action owner scope applies_to never_affect supporting opposing contrary_search excluded_uses \
         risk expires test rollback revisit content supersedes",
    )?;
    let name = named(&l["name"])?.to_owned();
    nonempty(&l["action"])?;
    let lesson_owner = named(&l["owner"])?;
    let scope = l["scope"]
        .as_object()
        .filter(|o| !o.is_empty() && o.len() <= 12)
        .ok_or("INVALID_SCOPE")?;
    if scope.values().any(|v| named(v).is_err()) {
        return Err("INVALID_SCOPE".into());
    }
    let applies: Vec<&str> = l["applies_to"]
        .as_array()
        .ok_or("INVALID_FIELD")?
        .iter()
        .map(text)
        .collect();
    if applies.is_empty() {
        return Err("INVALID_FIELD".into());
    }
    if applies.iter().any(|a| !SURFACES.contains(a)) {
        return Err("FORBIDDEN_SURFACE".into());
    }
    let never: Vec<&str> = l["never_affect"]
        .as_array()
        .ok_or("INVALID_FIELD")?
        .iter()
        .map(text)
        .collect();
    if MUST_NEVER.iter().any(|m| !never.contains(m)) {
        return Err("NEVER_AFFECT_REQUIRED".into());
    }
    let excluded: Vec<&str> = l["excluded_uses"]
        .as_array()
        .ok_or("INVALID_FIELD")?
        .iter()
        .map(text)
        .collect();
    if !excluded.contains(&"sales-prompts") || !excluded.contains(&"model-training") {
        return Err("EXCLUSION_REQUIRED".into());
    }
    let supporting = ids(s, &l["supporting"], false)?;
    let opposing = ids(s, &l["opposing"], true)?;
    if opposing.is_empty() {
        // No contrary case found is a claim, so it needs the search record.
        let c = named(&l["contrary_search"]).map_err(|_| "CONTRARY_SEARCH_REQUIRED")?;
        if s["records"][c]["body"]["phase"] != "contrary" {
            return Err("CONTRARY_SEARCH_REQUIRED".into());
        }
    }
    let risk = text(&l["risk"]);
    if !matches!(risk, "low" | "material" | "high") {
        return Err("INVALID_FIELD".into());
    }
    super::date(&l["expires"])?;
    let test = named(&l["test"])?;
    if s["records"][test]["schema"] != "bc.teaching-run/1"
        && s["records"][test]["schema"] != "bc.forecast-report/1"
    {
        return Err("TEST_REQUIRED".into());
    }
    allowed(&l["rollback"], "restore note")?;
    nonempty(&l["revisit"])?;
    l["content"].as_object().ok_or("INVALID_FIELD")?;
    let fixture = match l["content"].get("explanation") {
        Some(e) => Some(fixture(s, l, e, &supporting, &opposing, test)?),
        None => None,
    };
    let rows = &s["learning"]["lessons"]["latest"][&name];
    let previous = rows.as_str().map(str::to_owned);
    if l.get("supersedes").cloned().unwrap_or(V::Null)
        != previous.clone().map(V::from).unwrap_or(V::Null)
    {
        return Err("STALE_REV".into());
    }
    let version = previous
        .as_ref()
        .map(|p| {
            s["learning"]["lessons"]["rows"][p]["version"]
                .as_u64()
                .unwrap_or(0)
                + 1
        })
        .unwrap_or(1);
    let fixture_id = fixture.map(|mut f| {
        f["lesson_name"] = json!(name);
        f["version"] = json!(version);
        save(s, "regression-fixture", f)
    });
    let body = json!({"name":name,"version":version,"lesson":l,"previous":previous,"owner":lesson_owner,
        "content_digest":digest(&l["content"]),"supporting":supporting,"opposing":opposing,"fixture":fixture_id});
    let id = save(s, "lesson", body);
    let review = enqueue(s, &id, "lesson", "lesson-review", risk == "high");
    s["learning"]["lessons"]["rows"][&id] = json!({"name":name,"version":version,"state":"proposed","review":review,
        "previous":previous,"expires":l["expires"],"scope":l["scope"],"applies_to":l["applies_to"],
        "content":l["content"],"content_digest":digest(&l["content"]),"action":l["action"],
        "fixture":fixture_id,"never_affect":l["never_affect"],"revisit":l["revisit"]});
    s["learning"]["lessons"]["latest"][&name] = json!(id);
    let mut out = json!({"lesson":id,"version":version,"review":review,"previous":previous});
    if let Some(f) = fixture_id {
        out["fixture"] = json!(f);
    }
    Ok(out)
}

/// A lesson that changes an explanation must arrive as a minimized,
/// rights-cleared regression fixture: its cause (a diagnosis with a reason
/// code), the reproduced failing items, the proposed remedy, the contrary
/// case or the search that found none, and an unaided retest on another
/// subject that the new explanation passes without losing to the old one.
fn fixture(s: &V, l: &V, e: &V, supporting: &[String], opposing: &[String], test: &str) -> R {
    super::teaching::check_explanation(e)?;
    let run = |id: &str, phase: &str| {
        let r = &s["records"][id];
        r["schema"] == "bc.teaching-run/1" && r["body"]["phase"] == phase
    };
    let diagnose = supporting
        .iter()
        .find(|id| {
            run(id, "diagnose")
                && s["records"][id.as_str()]["body"]["result"]["reason_code"] != "NONE"
        })
        .ok_or("CAUSE_REQUIRED")?;
    let reproduce = supporting
        .iter()
        .find(|id| {
            run(id, "reproduce")
                && s["records"][id.as_str()]["body"]["result"]["reproduced"] == true
        })
        .ok_or("REPRODUCTION_REQUIRED")?;
    let rep = &s["records"][reproduce.as_str()]["body"]["result"];
    if rep["fixture_ready"] != true {
        return Err("RIGHTS_UNCLEAR".into());
    }
    let d = digest(e);
    let t = &s["records"][test]["body"];
    let retest_ok = run(test, "transfer")
        && t["result"]["new"]["explanation"]["digest"] == d.as_str()
        && t["result"]["new"]["correct"] == t["result"]["new"]["total"]
        && (t["result"]["old"].is_null()
            || t["result"]["new"]["correct"].as_u64() >= t["result"]["old"]["correct"].as_u64());
    if !retest_ok {
        return Err("TEST_REQUIRED".into());
    }
    let search = match opposing.is_empty() {
        true => {
            let c = text(&l["contrary_search"]);
            let b = &s["records"][c]["body"];
            if digest(&b["args"]["explanation"]) != d || b["result"]["none_found"] != true {
                return Err("CONTRARY_SEARCH_REQUIRED".into());
            }
            json!(c)
        }
        false => V::Null,
    };
    let dg = &s["records"][diagnose.as_str()]["body"]["result"];
    Ok(
        json!({"cause":{"diagnose":diagnose,"reason_code":dg["reason_code"],"miss_class":dg["miss_class"],"label":dg["label"]},
        "items":rep["minimized"],"minimized_from":rep["total"],"rights":"cleared","reproduce":reproduce,
        "remedy":{"action":l["action"],"explanation":{"id":e["id"],"version":e["version"],"digest":d},
            "previous":e.get("previous").map(|p| json!({"id":p["id"],"version":p["version"],"digest":digest(p)}))},
        "contrary":{"opposing":opposing,"search":search},"retest":test,
        "consumer":"a regression suite reruns these items; teaching.run phase=regression"}),
    )
}

/// A lesson counts as reviewed only through an accepted, closed `lesson`
/// review. Disputed or deferred reviews stay open and do not count.
fn reviewed(s: &V, id: &str) -> bool {
    let r = &s["reviews"][text(&s["learning"]["lessons"]["rows"][id]["review"])];
    r["kind"] == "lesson" && r["status"] == "closed" && r["disposition"] == "accept"
}

fn usable(s: &V, id: &str, ctx: &V) -> Result<(), V> {
    let row = &s["learning"]["lessons"]["rows"][id];
    let at = text(&ctx["at"]);
    let mut mismatch = vec![];
    for (k, v) in row["scope"].as_object().into_iter().flatten() {
        if ctx[k] != *v {
            mismatch.push(json!({"key":k,"lesson":v,"context":ctx[k]}));
        }
    }
    let why = if matches!(text(&row["state"]), "reverted" | "held") {
        json!({"reason":text(&row["state"])})
    } else if !reviewed(s, id) {
        json!({"reason":"unreviewed"})
    } else if at >= text(&row["expires"]) {
        json!({"reason":"expired","expires":row["expires"],"at":at})
    } else if !mismatch.is_empty() {
        json!({"reason":"context-mismatch","differences":mismatch})
    } else if !row["applies_to"]
        .as_array()
        .is_some_and(|a| a.iter().any(|x| *x == ctx["surface"]))
    {
        json!({"reason":"surface-not-covered"})
    } else {
        return Ok(());
    };
    Err(why)
}

pub fn apply(s: &mut V, ctx: &V) -> R {
    let o = ctx.as_object().ok_or("INVALID_FIELD")?;
    if o.len() > 16 || o.values().any(|v| !v.is_string()) {
        return Err("INVALID_FIELD".into());
    }
    super::date(&ctx["at"])?;
    if !SURFACES.contains(&text(&ctx["surface"])) {
        return Err("FORBIDDEN_SURFACE".into());
    }
    let latest: Vec<String> = s["learning"]["lessons"]["latest"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, v)| v.as_str().map(str::to_owned))
        .collect();
    let (mut applied, mut refused) = (vec![], vec![]);
    for id in latest {
        // The newest version that is usable wins. Walk back through reverted
        // versions to the reviewed one they restored.
        let mut cur = Some(id.clone());
        let mut first_refusal = None;
        while let Some(c) = cur {
            match usable(s, &c, ctx) {
                Ok(()) => {
                    let row = &s["learning"]["lessons"]["rows"][&c];
                    applied.push(json!({"lesson":c,"name":row["name"],"version":row["version"],"action":row["action"],"content":row["content"]}));
                    first_refusal = None;
                    break;
                }
                Err(why) => {
                    let row = &s["learning"]["lessons"]["rows"][&c];
                    let walk = row["state"] == "reverted";
                    if first_refusal.is_none() {
                        first_refusal = Some(
                            json!({"lesson":c,"name":row["name"],"version":row["version"],"why":why}),
                        );
                    }
                    cur = if walk {
                        row["previous"].as_str().map(str::to_owned)
                    } else {
                        None
                    };
                }
            }
        }
        if let Some(r) = first_refusal {
            refused.push(r)
        }
    }
    let use_id = save(
        s,
        "lesson-use",
        json!({"context":ctx,"applied":applied.iter().map(|a| a["lesson"].clone()).collect::<Vec<_>>(),
        "refused":refused.iter().map(|r| json!([r["lesson"], r["why"]["reason"]])).collect::<Vec<_>>()}),
    );
    Ok(json!({"applied":applied,"refused":refused,"use":use_id}))
}

pub fn route(s: &mut V, a: &V) -> R {
    let id = named(&a["lesson"])?.to_owned();
    let row = s["learning"]["lessons"]["rows"][&id].clone();
    if row.is_null() {
        return Err("UNKNOWN_RESOURCE".into());
    }
    if !reviewed(s, &id) || row["state"] != "proposed" && row["state"] != "routed" {
        return Err("REVIEW_REQUIRED".into());
    }
    let list = a["surfaces"]
        .as_array()
        .filter(|x| !x.is_empty() && x.len() <= 20)
        .ok_or("INVALID_FIELD")?;
    let mut updates = vec![];
    let mut records = vec![];
    for x in list {
        allowed(x, "surface target")?;
        let surface = text(&x["surface"]);
        let target = named(&x["target"])?;
        if !SURFACES.contains(&surface) {
            return Err("FORBIDDEN_SURFACE".into());
        }
        if !row["applies_to"]
            .as_array()
            .is_some_and(|l| l.iter().any(|y| y == surface))
        {
            return Err("SURFACE_NOT_COVERED".into());
        }
        let key = format!("{surface}:{target}");
        let before = s["learning"]["surfaces"][&key]["after"].clone();
        let rec = save(
            s,
            "surface-update",
            json!({"surface":surface,"target":target,"lesson":id,"name":row["name"],"version":row["version"],
                "state":"applied","before":before,"after":id,"content":row["content"],
                "never_affect":MUST_NEVER,"consumer":"site renders this record; Core never edits site content"}),
        );
        s["learning"]["surfaces"][&key] = json!({"surface":surface,"target":target,"lesson":id,"source":id,
            "lineage":row["name"],"state":"applied","before":before,"after":id,"record":rec});
        updates.push(
            json!({"surface":surface,"target":target,"record":rec,"before":before,"after":id}),
        );
        records.push(json!(rec));
    }
    s["learning"]["lessons"]["rows"][&id]["state"] = json!("routed");
    let d = text(&row["content_digest"]).to_owned();
    let mut by: Vec<V> = s["learning"]["lessons"]["by_digest"][&d]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if !by.contains(&json!(id)) {
        by.push(json!(id));
    }
    // Index by the explanation's own digest too, so a regression run on the
    // explanation finds every lesson carrying it.
    if let Some(e) = row["content"].get("explanation") {
        let ed = digest(e);
        let mut by2: Vec<V> = s["learning"]["lessons"]["by_digest"][&ed]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if !by2.contains(&json!(id)) {
            by2.push(json!(id));
        }
        s["learning"]["lessons"]["by_digest"][&ed] = json!(by2);
    }
    s["learning"]["lessons"]["by_digest"][&d] = json!(by);
    Ok(json!({"updates":updates,"records":records}))
}

pub fn revert(s: &mut V, a: &V) -> R {
    owner(s)?;
    let id = named(&a["lesson"])?.to_owned();
    nonempty(&a["reason"]).map_err(|_| "REASON_REQUIRED")?;
    let row = s["learning"]["lessons"]["rows"][&id].clone();
    if row.is_null() {
        return Err("UNKNOWN_RESOURCE".into());
    }
    if row["state"] == "reverted" {
        return Err("STALE_REV".into());
    }
    // Restore the previous version only if it was itself reviewed.
    let restored = row["previous"]
        .as_str()
        .filter(|p| reviewed(s, p))
        .map(str::to_owned);
    let mut affected = vec![];
    let keys: Vec<String> = s["learning"]["surfaces"]
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    for k in keys {
        let surf = s["learning"]["surfaces"][&k].clone();
        if surf["after"] != json!(id) {
            continue;
        }
        let (state, after) = match &restored {
            Some(p) => ("restored", json!(p)),
            None => ("withdrawn", V::Null),
        };
        let rec = save(
            s,
            "surface-update",
            json!({"surface":surf["surface"],"target":surf["target"],"lesson":id,"state":state,"before":id,"after":after,
                "reason":a["reason"]}),
        );
        s["learning"]["surfaces"][&k]["after"] = after.clone();
        s["learning"]["surfaces"][&k]["lesson"] = after.clone();
        s["learning"]["surfaces"][&k]["source"] = after.clone();
        s["learning"]["surfaces"][&k]["state"] = json!(if restored.is_some() {
            "applied"
        } else {
            "withdrawn"
        });
        s["learning"]["surfaces"][&k]["record"] = json!(rec);
        affected.push(json!({"surface":surf["surface"],"target":surf["target"],"record":rec,"state":state,"was":id,"now":after}));
    }
    let case = match row["case"].as_str() {
        Some(c) => c.to_owned(),
        None => save(
            s,
            "regression",
            json!({"lesson":id,"reason":a["reason"],"affected":affected}),
        ),
    };
    s["learning"]["lessons"]["rows"][&id]["state"] = json!("reverted");
    if let Some(p) = &restored {
        s["learning"]["lessons"]["latest"][text(&row["name"])] = json!(id);
        s["learning"]["lessons"]["rows"][p]["state"] = json!("routed");
    }
    Ok(json!({"lesson":id,"restored":restored,"affected":affected,"case":case}))
}
