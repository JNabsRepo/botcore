use super::*;
use authoring::TEMPLATE;
pub(crate) mod decimal;
mod verdict;
pub use verdict::*;
// Logical UTC receipt clock only in the in-process Rust test harness.
// Incoming UTC observations still cannot set their receipt time.
#[cfg(test)]
thread_local! {
    pub(crate) static TEST_ARRIVAL: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}
pub fn scenario(c: &str) -> R {
    let (time, published, source, measure, value, event, station, status) = match c {
        "A" => (1, 0, "FanBlog", "acts", 11, PIER, "Pier", "final"),
        "B" => (2, 1, "Festival", "minutes", 60, PIER, "Pier", "final"),
        "C" => (6, 3, "Festival", "acts", 10, PIER, "Pier", "final"),
        "D" => (8, 6, "Festival", "acts", 11, PIER, "Pier", "final"),
        "E" => (9, 9, "Festival", "acts", 10, PIER, "Pier", "final"),
        "F" => (2, 2, "HarborDesk", "high-F", 81, FIELD, "Airport", "final"),
        "G" => (5, 5, "HarborDesk", "high-F", 78, FIELD, "Field", "draft"),
        "H" => (9, 9, "HarborDesk", "high-F", 79, FIELD, "Field", "final"),
        _ => return Err("UNKNOWN_CUE".into()),
    };
    let mut x = json!({"schema":"bc.observation/1","source":source,"source_record":c,"source_rev":"1","event":event,"measure":measure,"unit":if event==FIELD{"F"}else{measure},"value":value,"station":station,"status":status,"published":published,"received":time,"provenance":"fictional"});
    if c == "E" {
        x["supersedes"] = json!("D");
    }
    Ok(x)
}

// Commit all observations in ingress order. This includes the assigned
// receipt clocks and sequence. Filtering for a known minute is a separate
// operation; never reveal a future ID or prefix through an explanation.
fn extend(root: &str, o: &Value) -> String {
    digest(&json!([root, o]))
}
fn observation_root(rows: &[Value]) -> String {
    rows.iter()
        .fold(String::new(), |prev, row| extend(&prev, row))
}

// A disposable, bounded summary per event. For small events save at most
// INLINE positions, so an idle second event never scans the busy first one.
fn include(cache: &mut Value, r: &Rule<'_>, i: usize, o: &Value, replaced: bool) {
    let t = &mut cache[r.event];
    let n = num(&t["visible"]) + 1;
    t["visible"] = json!(n);
    t["through"] = json!(num(&t["through"]).max(num(&o["received"])));
    if n <= INLINE as u64 {
        if n == 1 {
            t["indices"] = json!([]);
        }
        t["indices"].as_array_mut().unwrap().push(json!(i));
    } else if n == INLINE as u64 + 1 {
        t.as_object_mut().unwrap().remove("indices");
    }
    if !replaced && r.excluded(o).is_none() {
        if t["first"].is_null() {
            t["first"] = o["value"].clone();
        } else if t["first"] != o["value"] {
            t["conflict"] = json!(true);
        }
    }
}
fn warm(s: &mut Value) -> R<()> {
    if !history::pages(s).is_empty()
        && (!s["observation_root"].is_string() || !s["decision_tally"].is_object())
    {
        // A suffix alone is never sufficient to recreate sealed history.
        return Err("INTEGRITY".into());
    }
    let rows = s["observations"].as_array().ok_or("INTEGRITY")?;
    if !s["observation_root"].is_string() {
        let root = observation_root(rows);
        s["observation_root"] = json!(root);
    }
    if s["decision_tally"].is_object() {
        return Ok(());
    }
    let rows = s["observations"].as_array().ok_or("INTEGRITY")?;
    let replaced = rows
        .iter()
        .filter_map(|o| o["supersedes"].as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let mut tally = json!({});
    for (i, o) in rows.iter().enumerate() {
        let r = rule(&s["draft"], st(&o["event"])).ok_or("INTEGRITY")?;
        include(&mut tally, &r, i, o, replaced.contains(observation_id(o)));
    }
    s["decision_tally"] = tally;
    Ok(())
}
fn append_observation(s: &mut Value, x: Value, archive: &history::Index) -> R<()> {
    warm(s)?;
    s["observation_root"] = json!(extend(st(&s["observation_root"]), &x));
    if x.get("supersedes").is_some() && !history::pages(s).is_empty() {
        // A replacement may be in the same delivery batch as an earlier
        // boundary. Save only the changes to the archived tally per cutoff.
        // The next rotation folds these into the sealed cumulative tally.
        let mut tally = corrected_tally(s, &x, archive)?;
        std::mem::swap(&mut s["decision_tally"], &mut tally);
    } else if x.get("supersedes").is_some() {
        // Recompute qualifications at the next boundary or next input.
        s["decision_tally"] = Value::Null;
    } else {
        let i = s["observations"].as_array().ok_or("INTEGRITY")?.len();
        let mut cache = std::mem::take(&mut s["decision_tally"]);
        let r = rule(&s["draft"], st(&x["event"])).ok_or("INTEGRITY")?;
        include(&mut cache, &r, i, &x, false);
        s["decision_tally"] = cache;
    }
    s["observations"].as_array_mut().ok_or("INTEGRITY")?.push(x);
    Ok(())
}

/// Made-up practice reports, or a person's own. Both are checked the same way.
/// What a person types is theirs, so it's never saved as made up.
pub(crate) fn known_origin(x: &Value) -> bool {
    matches!(st(&x["provenance"]), "fictional" | "owner-private")
}

pub(crate) fn eligible_watch(draft: &Value, x: &Value) -> bool {
    draft["template"] == authoring::TEMPLATE
        && known_origin(x)
        && rule(draft, st(&x["event"])).is_some_and(|r| r.excluded(x).is_none())
}

fn corrected_tally(s: &Value, x: &Value, archive: &history::Index) -> R {
    let event = st(&x["event"]);
    let r = rule(&s["draft"], event).ok_or("INTEGRITY")?;
    let rows = s["observations"].as_array().ok_or("INTEGRITY")?;
    let replaced = rows
        .iter()
        .chain([x])
        .filter_map(|o| o["supersedes"].as_str())
        .collect::<std::collections::HashSet<_>>();
    let mut base = history::pages(s).last().ok_or("INTEGRITY")?["tally"].clone();
    // Match the exact admission order even when several distinct finals
    // remain after correction. The map is for membership only.
    let mut values = archive
        .views
        .iter()
        .flat_map(|page| page.iter())
        .filter(|fact| !replaced.contains(fact.0.as_str()))
        .filter_map(|fact| archive.finals.get(&fact.0).map(|f| f.value));
    let first = values.next();
    let conflict = values.any(|v| Some(v) != first);
    base[event]["first"] = json!(first);
    base[event]["conflict"] = json!(conflict);
    let mut cuts = s["decision_tally"][event]
        .get("cuts")
        .cloned()
        .unwrap_or_else(|| json!({}));
    cuts[num(&x["received"]).to_string()] = json!([first, conflict]);
    base[event]["cuts"] = cuts;
    for (i, o) in rows.iter().chain([x]).enumerate() {
        include(&mut base, &r, i, o, replaced.contains(observation_id(o)));
    }
    Ok(base)
}

fn at_boundary(s: &Value, event: &str, m: u64) -> R {
    let draft = &s["draft"];
    let r = rule(draft, event).ok_or("INTEGRITY")?;
    let tally = &s["decision_tally"][event];
    let rows = s["observations"].as_array().ok_or("INTEGRITY")?;
    let mut d = if num(&tally["visible"]) <= INLINE as u64 {
        let listed = tally["indices"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|pos| rows.get(num(pos) as usize))
            .filter(|o| num(&o["received"]) <= m);
        return Ok(describe_rows(draft, &r, m, listed));
    } else if num(&tally["through"]) <= m {
        r.decision(
            draft,
            m,
            tally["first"].as_i64(),
            tally["conflict"] == true,
            None,
        )
    } else if let Some(last) = history::pages(s).last() {
        // Future receipts in this batch cannot change the sealed prefix.
        let mut base = last["tally"].clone();
        if !base.is_object() || num(&base[event]["through"]) > m {
            return Err("INTEGRITY".into());
        }
        if let Some((_, values)) = tally["cuts"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(ts, values)| Some((ts.parse::<u64>().ok()?, values)))
            .filter(|(ts, _)| *ts <= m)
            .max_by_key(|(ts, _)| *ts)
        {
            base[event]["first"] = values[0].clone();
            base[event]["conflict"] = values[1].clone();
        }
        let replaced = rows
            .iter()
            .filter(|row| num(&row["received"]) <= m)
            .filter_map(|row| row["supersedes"].as_str())
            .collect::<std::collections::HashSet<_>>();
        for (i, row) in rows.iter().enumerate() {
            if row["event"] == event && num(&row["received"]) <= m {
                include(
                    &mut base,
                    &r,
                    i,
                    row,
                    replaced.contains(observation_id(row)),
                );
            }
        }
        r.decision(
            draft,
            m,
            base[event]["first"].as_i64(),
            base[event]["conflict"] == true,
            None,
        )
    } else {
        // An out-of-order practice batch can include later receipts. Resolve
        // them using both gates, never the end-of-batch totals.
        let mut d = judge_prefix(s, draft, &r, m, rows.len());
        if d["visible"].as_array().is_some_and(|v| v.len() <= INLINE) {
            return Ok(d);
        }
        for k in ["visible", "used", "values", "excluded"] {
            d.as_object_mut().ok_or("INTEGRITY")?.remove(k);
        }
        d
    };
    if d.is_null() {
        return Err("INTEGRITY".into());
    }
    d["_prefix"] =
        json!({"count":rows.len()+history::count(s,"observations"),"root":s["observation_root"]});
    Ok(d)
}

fn correction(s: &Value, x: &Value, archive: &history::Index) -> R<()> {
    let prior = st(&x["supersedes"]);
    let rows = s["observations"].as_array().ok_or("INTEGRITY")?;
    if s["draft"]["template"] != authoring::TEMPLATE {
        if s["clock"] == "practice"
            && scenario("E")? == *x
            && s["records"]["D"]["digest"] == digest(&scenario("D")?)
        {
            return Ok(());
        }
        return Err("REVIEW_REQUIRED".into());
    }
    let r = rule(&s["draft"], st(&x["event"])).ok_or("INVALID_OBSERVATION")?;
    let old = &s["records"][prior];
    if !valid(prior)
        || !valid(st(&x["correction_reason"]))
        || r.excluded(x).is_some()
        || rows.iter().any(|o| o["supersedes"] == prior)
        || rows
            .iter()
            .any(|o| o.get("supersedes").is_some() && num(&o["received"]) > num(&x["received"]))
    {
        return Err("REVIEW_REQUIRED".into());
    }
    if old.is_null() {
        let f = archive.finals.get(prior).ok_or("REVIEW_REQUIRED")?;
        if num(&x["published"]) < f.published || num(&x["received"]) < f.received {
            return Err("REVIEW_REQUIRED".into());
        }
    } else if old["schema"] != "bc.observation/1"
        || old["ref_id"] != prior
        || old["event"] != x["event"]
        || !known_origin(old)
        || r.excluded(old).is_some()
        || num(&x["published"]) < num(&old["published"])
        || num(&x["received"]) < num(&old["received"])
    {
        return Err("REVIEW_REQUIRED".into());
    }
    Ok(())
}
#[cfg(test)]
pub fn capture(s: &mut Value, delivery: &str, x: Value, raw: &str) -> R {
    capture_indexed(s, delivery, x, raw, &history::Index::default())
}
pub fn capture_indexed(
    s: &mut Value,
    delivery: &str,
    mut x: Value,
    raw: &str,
    archive: &history::Index,
) -> R {
    let authored = s["draft"]["template"] == authoring::TEMPLATE;
    if !valid(delivery)
        || x["schema"] != "bc.observation/1"
        || rule(&s["draft"], st(&x["event"])).is_none()
        || authored && (!valid(st(&x["station"])) || !known_origin(&x))
        || x.get("correction_reason").is_some() && (!authored || x.get("supersedes").is_none())
        || !matches!(st(&x["status"]), "final" | "draft")
        || [
            "source",
            "source_record",
            "source_rev",
            "measure",
            "unit",
            "provenance",
        ]
        .iter()
        .any(|k| !valid(st(&x[*k])))
        || x.as_object().unwrap().keys().any(|k| {
            !matches!(
                k.as_str(),
                "schema"
                    | "source"
                    | "source_record"
                    | "source_rev"
                    | "event"
                    | "status"
                    | "unit"
                    | "measure"
                    | "value"
                    | "received"
                    | "published"
                    | "station"
                    | "provenance"
                    | "supersedes"
                    | "correction_reason"
            )
        })
    {
        return Err("INVALID_OBSERVATION".into());
    }
    if x["value"].is_object() {
        let t = st(&x["value"]["coefficient"]);
        let n = t.parse::<i64>().map_err(|_| "INVALID_MEASURE")?;
        if n.to_string() != t
            || x["value"]["scale"] != 0
            || x["value"].as_object().is_none_or(|obj| obj.len() != 2)
        {
            return Err("INVALID_MEASURE".into());
        }
        x["value"] = json!(n)
    }
    if authoring::integer(&x["value"]).is_none() {
        return Err("INVALID_MEASURE".into());
    }
    let id = st(&x["source_record"]).to_owned();
    let utc = s["clock"] == "utc";
    if utc && x.get("received").is_some() {
        return Err("CLOCK_FORBIDDEN".into());
    }
    let d = digest(&x);
    // A source record usually maps directly to its first observation. Only
    // alias collisions or additional source revisions need a full lookup.
    let reserved = authored
        && (id.starts_with("d-")
            || id.starts_with("input-")
            || id.starts_with("obs-")
            || id
                .strip_prefix('R')
                .is_some_and(|v| v.parse::<u64>().is_ok())
            || id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()));
    let matches_key = |o: &Value| {
        o["source_record"] == id && o["source"] == x["source"] && o["source_rev"] == x["source_rev"]
    };
    let old = match s["records"].get(&id) {
        None if !reserved && !archive.records.contains(&id) => None,
        Some(o) if matches_key(o) => Some(o),
        _ => s["observations"]
            .as_array()
            .ok_or("INTEGRITY")?
            .iter()
            .find(|o| matches_key(o)),
    };
    let archived = archive.previous(&x);
    let disposition = if archive.deliveries.get(delivery).is_some_and(|v| v != &d)
        || archived.is_some_and(|prior| prior != d)
        || s["deliveries"].get(delivery).is_some_and(|v| *v != d)
        || old.is_some_and(|o| o["digest"] != d)
    {
        "conflict"
    } else if old.is_some() || archived.is_some() {
        "duplicate"
    } else {
        "accepted"
    };
    if utc {
        #[cfg(test)]
        let arrival = TEST_ARRIVAL.take().unwrap_or_else(millis);
        #[cfg(not(test))]
        let arrival = millis();
        x["received"] = json!(arrival);
    }
    let m = x["received"].as_u64().ok_or("INVALID_CLOCK")?;
    if x["published"].as_u64().is_none_or(|p| p > m) {
        return Err("CLOCK_REVIEW".into());
    }
    if disposition == "accepted" {
        if !utc
            && m <= num(&s["minute"])
            && (!s["decisions"].as_object().unwrap().is_empty() || !history::pages(s).is_empty())
        {
            return Err("CLOSED_MINUTE".into());
        }
        if utc && m <= num(&s["minute"]) {
            return Err("CLOCK_REVIEW".into());
        }
        if x.get("supersedes").is_some() {
            if !authored && !history::pages(s).is_empty() {
                return Err("REVIEW_REQUIRED".into());
            }
            correction(s, &x, archive)?;
        }
        x["digest"] = json!(d);
        x["seq"] = s["seq"].clone();
        x["raw_hash"] = json!(raw);
        let reference =
            if reserved || archive.records.contains(&id) || s["records"].get(&id).is_some() {
                format!("obs-{d}")
            } else {
                id.clone()
            };
        if archive.records.contains(&reference) || s["records"].get(&reference).is_some() {
            return Err("IDENTITY_CONFLICT".into());
        }
        x["ref_id"] = json!(reference);
        s["records"][&reference] = x.clone();
        append_observation(s, x, archive)?;
        if utc {
            s["pending"][&reference] = json!(m)
        }
    } else if disposition == "conflict" {
        review(s, delivery, "IDENTITY_CONFLICT", &id);
    }
    if disposition != "conflict" && !archive.deliveries.contains_key(delivery) {
        s["deliveries"][delivery] = json!(d)
    }
    let receipt = format!("input-{}-{}", s["seq"], &hash(delivery.as_bytes())[..16]);
    let result = json!({"schema":"bc.receipt/1","delivery":delivery,"receipt":receipt,"disposition":disposition,"source_key":id,"observed_hash":raw,"received":m,"ingested":now(),"seq":s["seq"]});
    s["records"][&receipt] = result.clone();
    Ok(result)
}
pub fn review(s: &mut Value, id: &str, kind: &str, target: &str) {
    s["reviews"][id] = json!({"id":id,"rev":1,"kind":kind,"target":target,"status":"open","risk":"material","seq":s["seq"],"created":millis()})
}
pub fn decide(s: &mut Value, m: u64) -> R {
    if m < num(&s["minute"]) {
        return Err("CLOSED_MINUTE".into());
    }
    let mut ids = vec![];
    warm(s)?;
    let draft = s["draft"].clone();
    let events = if draft["template"] == authoring::TEMPLATE {
        vec![st(&draft["watch"]["event"])]
    } else {
        vec![PIER, FIELD]
    };
    for event in events {
        let id = decision_id(&draft, event, m).ok_or("INTEGRITY")?;
        if s["decisions"].get(&id).is_some()
            || (num(&s["minute"]) == m
                && history::pages(s)
                    .last()
                    .is_some_and(|d| d["max_minute"] == m))
        {
            ids.push(id);
            continue;
        }
        let mut d = at_boundary(s, event, m)?;
        d["seq"] = s["seq"].clone();
        d["id"] = json!(id);
        d["run"] = s["run"].clone();
        d["lock"] = s["lock"].clone();
        d["revision"] = s["revision"].clone();
        if d["verdict"] == "REVIEW" {
            review(s, &id, "conflicting-finals", &id)
        }
        let key = digest(&json!([
            s.get("origin_project").unwrap_or(&s["id"]),
            s["run"],
            id,
            "journal",
            s["revision"]
        ]));
        s["effects"][&key] = json!({"key":key,"state":"pending","decision":id,"sink":"journal","payload_digest":digest(&d),"writer_generation":s["generation"],"seq":s["seq"]});
        s["decisions"][&id] = d;
        ids.push(id);
    }
    s["minute"] = json!(m);
    Ok(json!({"boundary":{"minute":m,"seq":s["seq"]},"decisions":ids}))
}

// RC2 journals commit exactly the stored bytes before dispatch. RC1
// pending deliveries remain full rows, preserving their original digest.
pub fn compact_ack(s: &mut Value, key: &str) -> R<()> {
    let effect = &s["effects"][key];
    if effect["sink"] == "journal" {
        let d = &s["decisions"][effect["decision"].as_str().ok_or("INTEGRITY")?];
        if d.is_null() || digest(d) != effect["payload_digest"] {
            return Err("INTEGRITY".into());
        }
    }
    Ok(())
}

pub fn full_decision(s: &Value, row: &Value) -> R {
    if row.is_null() {
        return Err("NOT_FOUND".into());
    }
    let Some(basis) = row.get("_prefix").or_else(|| row.get("_basis")) else {
        return Ok(row.clone());
    };
    let count =
        usize::try_from(basis["count"].as_u64().ok_or("INTEGRITY")?).map_err(|_| "INTEGRITY")?;
    let prefix = s["observations"]
        .as_array()
        .and_then(|v| v.get(..count))
        .ok_or("INTEGRITY")?;
    let legacy = row.get("_basis").is_some();
    if !legacy && basis["root"] != observation_root(prefix) {
        return Err("INTEGRITY".into());
    }
    let draft = s["definitions"]
        .get(st(&row["revision"]))
        .ok_or("INTEGRITY")?;
    let r = rule(draft, st(&row["event"])).ok_or("INTEGRITY")?;
    let rebuilt = judge_prefix(s, draft, &r, num(&row["minute"]), count);
    let mut d = row.clone();
    d.as_object_mut()
        .ok_or("INTEGRITY")?
        .remove(if legacy { "_basis" } else { "_prefix" });
    if !legacy {
        for (k, v) in rebuilt.as_object().ok_or("INTEGRITY")? {
            if !matches!(k.as_str(), "visible" | "used" | "excluded" | "values") && &row[k] != v {
                return Err("INTEGRITY".into());
            }
        }
    }
    for k in ["visible", "used", "excluded", "values"] {
        d[k] = rebuilt[k].clone();
    }
    if legacy && digest(&d) != basis["digest"] {
        return Err("INTEGRITY".into());
    }
    Ok(d)
}

#[cfg(test)]
mod tests;

pub(crate) fn archived_fact(draft: &Value, row: &Value, prev: &str) -> R<history::Fact> {
    let event = row["event"].as_str().ok_or("INTEGRITY")?;
    let r = rule(draft, event).ok_or("INTEGRITY")?;
    Ok((
        observation_id(row).to_owned(),
        event.to_owned(),
        row["received"].as_u64().ok_or("INTEGRITY")?,
        row["value"].as_i64().ok_or("INTEGRITY")?,
        r.excluded(row).map(str::to_owned),
        row["supersedes"].as_str().map(str::to_owned),
        extend(prev, row),
    ))
}

pub(crate) fn verified_from_facts<'a>(
    s: &Value,
    row: &Value,
    count: usize,
    facts: impl Iterator<Item = &'a history::Fact> + Clone,
) -> R {
    let draft = s["definitions"]
        .get(st(&row["revision"]))
        .ok_or("INTEGRITY")?;
    let r = rule(draft, st(&row["event"])).ok_or("INTEGRITY")?;
    let m = num(&row["minute"]);
    let mut root = "";
    let mut n = 0;
    let mut replaced = std::collections::HashSet::new();
    for f in facts.clone() {
        n += 1;
        root = &f.6;
        if f.1 == r.event
            && f.2 <= m
            && let Some(target) = f.5.as_deref()
        {
            replaced.insert(target);
        }
    }
    if n != count || row["_prefix"]["root"] != root {
        return Err("INTEGRITY".into());
    }
    let mut visible = vec![];
    let mut values = vec![];
    let mut used = vec![];
    let mut excluded = json!({});
    for f in facts.filter(|f| f.1 == r.event && f.2 <= m) {
        let id = &f.0;
        visible.push(id);
        if replaced.contains(id.as_str()) {
            excluded[id] = json!("replaced");
        } else if let Some(reason) = &f.4 {
            excluded[id] = json!(reason);
        } else {
            used.push(id);
            values.push(f.3);
        }
    }
    let first = values.first().copied();
    let conflict = values.iter().any(|n| Some(*n) != first);
    let rebuilt = r.decision(
        draft,
        m,
        first,
        conflict,
        (visible.len() <= INLINE).then_some(&values),
    );
    for (k, v) in rebuilt.as_object().ok_or("INTEGRITY")? {
        if &row[k] != v {
            return Err("INTEGRITY".into());
        }
    }
    let mut out = row.clone();
    out.as_object_mut().ok_or("INTEGRITY")?.remove("_prefix");
    out["visible"] = json!(visible);
    out["used"] = json!(used);
    out["values"] = json!(values);
    out["excluded"] = excluded;
    Ok(out)
}
