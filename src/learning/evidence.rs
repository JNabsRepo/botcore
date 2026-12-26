//! The evaluator owns this view. The classifier only receives features.
//! Page IDs are signed into the immutable report after predictions are sealed.
use super::*;

pub(super) const IDENTITY: [&str; 4] = ["group", "family", "upstream", "snapshot"];

pub(crate) fn check_reader(s: &V, name: &str, row: &V) -> R<()> {
    // Binary error flags also disclose targets when paired with decisions.
    let kind = match text(&row["schema"]) {
        "bc.evaluation-evidence/1" => "evaluation-evidence",
        "bc.evaluation-ledger/1" => "evaluation-ledger",
        "bc.outcome/1" => "outcome",
        _ => return Ok(()),
    };
    owner(s)?;
    let mut unsigned = row.clone();
    unsigned
        .as_object_mut()
        .ok_or("INTEGRITY")?
        .remove("digest");
    if digest(&unsigned) != row["digest"] || row["id"] != name {
        return Err("INTEGRITY".into());
    }
    unsigned.as_object_mut().ok_or("INTEGRITY")?.remove("id");
    if name != format!("{kind}-{}", digest(&unsigned)) {
        return Err("INTEGRITY".into());
    }
    Ok(())
}

// Keep original ordering for independent regrouping. Selected rows are already
// held by group. Store only their keys, retaining every excluded row in full.
pub(super) fn inventory(plan: &V, excluded: &V) -> R {
    let rows = plan["opportunities"].as_array().ok_or("LEDGER_REQUIRED")?;
    let mut items: Vec<V> = rows.iter().map(|r| r["group"].clone()).collect();
    for x in excluded.as_array().ok_or("INTEGRITY")? {
        let i = x["index"].as_u64().ok_or("INTEGRITY")? as usize;
        let row = rows.get(i).ok_or("INTEGRITY")?;
        items[i] = json!({"row":row,"reason":x["reason"]});
    }
    Ok(V::Array(items))
}

// Do not discard aliases when preselection keeps only a representative.
// A committed practice or shadow window reserves all identities, even if
// the scorer never reached a verdict or a new request key is supplied.
pub(super) fn require_fresh(s: &V, plan: &V) -> R<()> {
    let mut incoming = Set::new();
    for row in plan["opportunities"].as_array().ok_or("LEDGER_REQUIRED")? {
        if s["learning"]["outcomes"].get(text(&row["group"])).is_some() {
            return Err("TEST_REUSE".into());
        }
        for k in IDENTITY {
            incoming.insert((k, named(&row[k])?));
        }
    }
    let overlaps = |r: &V| {
        IDENTITY
            .iter()
            .any(|k| incoming.contains(&(*k, text(&r[*k]))))
    };
    let check = |study: &V| -> R<()> {
        if study["groups"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .any(overlaps)
            || study["inventory"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|i| i.is_object() && overlaps(&i["row"]))
        {
            return Err("TEST_REUSE".into());
        }
        // An older registration with discarded aliases cannot certify
        // disjointness. Existing reports remain readable.
        if study["inventory"].is_null()
            && [&study["policy"]["exclusions"], &study["exclusions"]]
                .iter()
                .any(|v| v.as_array().is_some_and(|a| !a.is_empty()))
        {
            return Err("REVIEW_REQUIRED".into());
        }
        Ok(())
    };
    for study in s["learning"]["studies"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        check(study)?;
    }
    for record in s["records"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
    {
        let body = &record["body"];
        match text(&record["schema"]) {
            "bc.shadow/1" if body["phase"] == "practice" => check(body)?,
            "bc.evaluation-evidence/1"
                if body
                    .as_array()
                    .ok_or("INTEGRITY")?
                    .iter()
                    .any(|r| overlaps(&r["opportunity"])) =>
            {
                return Err("TEST_REUSE".into());
            }
            "bc.evaluation-ledger/1"
                if body.as_array().ok_or("INTEGRITY")?.iter().any(overlaps) =>
            {
                return Err("TEST_REUSE".into());
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) struct Freeze<'a> {
    pub plan: &'a V,
    pub groups: &'a V,
    pub inventory: &'a V,
    pub predictions: &'a V,
    pub prediction_seal: &'a V,
    pub labels: &'a V,
}

impl Freeze<'_> {
    pub fn score(self, phase: &str, simulated: bool) -> R {
        let Self {
            plan,
            groups,
            inventory,
            predictions,
            prediction_seal,
            labels,
        } = self;
        check_seal(predictions, prediction_seal)?;
        let mut policy = plan.clone();
        policy
            .as_object_mut()
            .ok_or("INTEGRITY")?
            .remove("opportunities");
        let mut result = assess(&policy, groups, predictions, labels, phase, simulated)?;
        let mut rows = vec![];
        let mut selected = Set::new();
        let kind = if simulated {
            "synthetic-group"
        } else {
            "local-group"
        };
        for item in inventory.as_array().ok_or("INTEGRITY")? {
            if let Some(g) = item.as_str() {
                if !selected.insert(g) || groups[g]["group"] != g {
                    return Err("INTEGRITY".into());
                }
                rows.push(json!({"group_ref":{"kind":kind,"id":g},"opportunity":groups[g],"prediction":predictions[g],
                    "label":labels[g],"exclusion":null}));
            } else {
                rows.push(json!({"group_ref":{"kind":kind,"id":item["row"]["group"]},"opportunity":item["row"],"prediction":null,
                    "label":null,"exclusion":item["reason"]}));
            }
        }
        if selected.len() != groups.as_object().ok_or("INTEGRITY")?.len() {
            return Err("INTEGRITY".into());
        }
        result["plan"] = policy;
        result["groups_digest"] = json!(digest(groups));
        result["prediction_seal"] = prediction_seal.clone();
        result["labels_digest"] = json!(digest(labels));
        result["evidence"] = V::Array(rows);
        result["evidence_digest"] = json!(digest(&result["evidence"]));
        Ok(result)
    }
}

// Content-addressed pages keep the sealed report and record.get bounded.
// label_ref resolves to an evidence page. The unique selected group on that
// page names the precise label and its original revision (including nulls).
pub(super) fn publish(s: &mut V, result: &mut V, ledger: &mut V) -> R<()> {
    let rows = result
        .as_object_mut()
        .ok_or("INTEGRITY")?
        .remove("evidence")
        .ok_or("INTEGRITY")?;
    let mut lookup = Map::new();
    let mut pages = vec![];
    for page in rows.as_array().ok_or("INTEGRITY")?.chunks(50) {
        let id = save(s, "evaluation-evidence", json!(page));
        for row in page.iter().filter(|r| r["exclusion"].is_null()) {
            let g = named(&row["opportunity"]["group"])?;
            if lookup.insert(g, id.clone()).is_some() {
                return Err("INTEGRITY".into());
            }
        }
        pages.push(id);
    }
    for item in ledger.as_array_mut().ok_or("INTEGRITY")? {
        let id = lookup.remove(named(&item["group"])?).ok_or("INTEGRITY")?;
        item["label_revision"] = item["label_ref"].take();
        item["label_ref"] = json!(id);
    }
    if !lookup.is_empty() {
        return Err("INTEGRITY".into());
    }
    result["evidence"] = json!(pages);
    result["frozen_seq"] = s["seq"].clone();
    result["frozen_at"] = json!(crate::now());
    Ok(())
}
