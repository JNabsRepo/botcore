//! Narrow a verified, fully expanded answer. Offsets count visible observations
//! in admission order, including exclusions. The identity covers the entire
//! expanded decision, so a client can check all windows after reassembly.
use super::*;

pub(crate) fn narrow(mut decision: Value, view: &Value) -> R {
    let mode = match view.get("detail").map(Value::as_str) {
        None | Some(Some("full")) => {
            if view.get("offset").is_some() || view.get("limit").is_some() {
                return Err("INVALID_RANGE".into());
            }
            return Ok(decision);
        }
        Some(Some(m @ ("summary" | "page"))) => m,
        _ => return Err("INVALID_FIELD".into()),
    };
    let offset = usize::try_from(
        view.get("offset")
            .map_or(Some(0), Value::as_u64)
            .ok_or("INVALID_RANGE")?,
    )
    .map_err(|_| "INVALID_RANGE")?;
    let limit = view
        .get("limit")
        .map_or(Some(500), Value::as_u64)
        .filter(|n| (1..=5000).contains(n))
        .ok_or("INVALID_RANGE")? as usize;
    if mode == "summary" && (view.get("offset").is_some() || view.get("limit").is_some()) {
        return Err("INVALID_RANGE".into());
    }
    let full = digest(&decision);
    let visible = decision["visible"].as_array().ok_or(BAD)?;
    let used = decision["used"].as_array().ok_or(BAD)?;
    let values = decision["values"].as_array().ok_or(BAD)?;
    let excluded = decision["excluded"].as_object().ok_or(BAD)?;
    if offset > visible.len()
        || used.len() != values.len()
        || used.len() + excluded.len() != visible.len()
    {
        return Err("INVALID_RANGE".into());
    }
    let mut ids = Vec::new();
    let mut selected = Vec::new();
    let mut accepted = Vec::new();
    let mut skipped = json!({});
    let mut cursor = 0;
    let mut distinct = HashSet::new();
    let end = visible.len().min(offset.saturating_add(limit));
    for (position, id) in visible.iter().enumerate() {
        let key = id.as_str().ok_or(BAD)?;
        let on_page = (offset..end).contains(&position);
        if let Some(reason) = excluded.get(key) {
            if (mode == "page" && on_page)
                || (mode == "summary" && skipped.as_object().unwrap().len() < 4)
            {
                ids.push(id.clone());
                skipped[key] = reason.clone();
            }
        } else {
            if used.get(cursor) != Some(id) {
                return Err(BAD.into());
            }
            let n = values.get(cursor).ok_or(BAD)?;
            if (mode == "page" && on_page)
                || (mode == "summary"
                    && selected.len() < 4
                    && distinct.insert(n.as_i64().ok_or(BAD)?))
            {
                ids.push(id.clone());
                selected.push(id.clone());
                accepted.push(n.clone());
            }
            cursor += 1;
        }
    }
    if cursor != used.len() {
        return Err(BAD.into());
    }
    let next = (mode == "page" && end < visible.len()).then_some(end);
    let meta = json!({"detail":mode,"decision_digest":full,"offset":offset,
        "returned":ids.len(),"visible_total":visible.len(),"used_total":used.len(),
        "excluded_total":excluded.len(),"next_offset":next});
    decision["evidence_window"] = meta;
    decision["visible"] = Value::Array(ids);
    decision["used"] = Value::Array(selected);
    decision["values"] = Value::Array(accepted);
    decision["excluded"] = skipped;
    Ok(decision)
}

#[test]
fn large_windows_bind_every_included_and_excluded_reference() {
    let visible: Vec<_> = (0..10_021).map(|n| format!("h{n:07}")).collect();
    let used: Vec<_> = visible.iter().skip(1).cloned().collect();
    let values: Vec<_> = (0..used.len()).map(|n| n % 2).collect();
    let row =
        json!({"visible":visible,"used":used,"values":values,"excluded":{"h0000000":"draft"}});
    assert_eq!(narrow(row.clone(), &json!({})).unwrap(), row);
    let mut all = Vec::new();
    let mut start = 0;
    loop {
        let answer = narrow(
            row.clone(),
            &json!({"detail":"page","offset":start,"limit":5000}),
        )
        .unwrap();
        let meta = &answer["evidence_window"];
        assert_eq!(meta["decision_digest"], digest(&row));
        assert_eq!(meta["excluded_total"], 1);
        assert_eq!(meta["used_total"], 10_020);
        all.extend(answer["visible"].as_array().unwrap().iter().cloned());
        if meta["next_offset"].is_null() {
            break;
        }
        start = num(&meta["next_offset"]);
    }
    assert_eq!(Value::Array(all), row["visible"]);
    let example = narrow(row.clone(), &json!({"detail":"summary"})).unwrap();
    assert_eq!(example["values"], json!([0, 1]));
    assert_eq!(example["excluded"], row["excluded"]);
    for invalid in [
        json!({"detail":"page","limit":5001}),
        json!({"detail":"page","offset":10_022}),
        json!({"detail":"page","offset":-1}),
        json!({"detail":"page","limit":0}),
        json!({"detail":"summary","offset":1}),
    ] {
        assert!(narrow(row.clone(), &invalid).is_err());
    }
}
