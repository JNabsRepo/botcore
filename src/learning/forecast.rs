//! Binary forecast studies: register before the answer, seal forecasts, record
//! independent outcome vintages, score exactly, compare fairly, stress the
//! conclusion and export the evidence.
//!
//! State lives at `s.learning.forecast`. Records (seals, labels, reports,
//! misses, exports, successors) live in `s.records` so `record.get` and the
//! project export carry them.
use super::exact::{Frac, SCALE, SQ, median_trim, wilson_bps};
use super::{R, V, date, digest, enqueue, json, named, owner, save, sign, text};
use std::collections::{BTreeMap as Map, BTreeSet as Set};

pub const MISS_CLASSES: [&str; 12] = [
    "data-error",
    "mapping",
    "stale-input",
    "rule",
    "unavailable-evidence",
    "misunderstanding",
    "preference",
    "policy",
    "rights",
    "runtime",
    "intervention",
    "unknown",
];
const SEALED_ARMS: [&str; 3] = ["baseline", "challenger", "market"];
const KINDS: [&str; 6] = [
    "study",
    "shadow",
    "pilot",
    "monitor",
    "transfer",
    "requalify",
];
const UNRESOLVED: [&str; 5] = ["pending", "missing", "disputed", "void", "unlabelled"];

fn nn(v: &V) -> u64 {
    v.as_u64().unwrap_or_default()
}
fn allowed(v: &V, list: &str) -> R<()> {
    let o = v.as_object().ok_or("INVALID_FIELD")?;
    if o.keys().all(|k| list.split_whitespace().any(|z| z == k)) {
        Ok(())
    } else {
        Err("UNKNOWN_FIELD".into())
    }
}
fn bounded_text(v: &V) -> R<&str> {
    v.as_str()
        .filter(|t| !t.trim().is_empty() && t.len() <= 4096)
        .ok_or("INVALID_FIELD".into())
}
pub(super) fn secs(t: &str) -> i128 {
    // Microsecond UTC instants as an integer count for exact comparisons.
    // Valid times were checked already, so the slices parse.
    let p = |a: usize, b: usize| t[a..b].parse::<i128>().unwrap_or(0);
    let (y, m, d) = (p(0, 4), p(5, 7), p(8, 10));
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * mm + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    ((days * 86_400 + p(11, 13) * 3600 + p(14, 16) * 60 + p(17, 19)) * 1_000_000) + p(20, 26)
}
fn study<'a>(s: &'a V, id: &str) -> R<&'a V> {
    let st = &s["learning"]["forecast"]["studies"][id];
    if st.is_null() {
        Err("UNKNOWN_STUDY".into())
    } else {
        Ok(st)
    }
}
fn study_id(a: &V) -> R<String> {
    Ok(named(&a["study"]).map_err(|_| "UNKNOWN_STUDY")?.to_owned())
}

// ---------- registration ----------

struct Dsu(Vec<usize>);
impl Dsu {
    fn find(&mut self, i: usize) -> usize {
        let mut r = i;
        while self.0[r] != r {
            r = self.0[r]
        }
        let mut x = i;
        while self.0[x] != r {
            let nx = self.0[x];
            self.0[x] = r;
            x = nx
        }
        r
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b)
        }
    }
}

fn names(e: &V) -> Vec<String> {
    let mut v = vec![
        format!("event:{}", text(&e["id"])),
        format!("family:{}", text(&e["family"])),
    ];
    for r in e["related"].as_array().into_iter().flatten() {
        v.push(format!("related:{}", text(r)))
    }
    v
}

fn check_plan(p: &V, parent: Option<&V>) -> R<()> {
    allowed(
        p,
        "hypothesis registered_at target outcome_source label_policy scoring cohort eligibility arms comparator \
         minimum_effect_bps2 tolerable_harm_bps2 min_independent_families cost stopping cutoff windows events \
         data_class parent kind subject",
    )?;
    for k in [
        "hypothesis",
        "target",
        "outcome_source",
        "cohort",
        "eligibility",
        "stopping",
    ] {
        bounded_text(&p[k])?;
    }
    if p["label_policy"] != "latest-adjudicated-at-cutoff" || p["scoring"] != "brier-bps/1" {
        return Err("UNSUPPORTED_POLICY".into());
    }
    if p["comparator"] != "baseline" {
        return Err("UNSUPPORTED_POLICY".into());
    }
    if !p
        .get("data_class")
        .is_none_or(|c| matches!(text(c), "synthetic" | "fictional" | "real"))
    {
        return Err("INVALID_FIELD".into());
    }
    let reg = date(&p["registered_at"])?;
    let cut = date(&p["cutoff"])?;
    if cut < reg || reg > crate::now().as_str() {
        return Err("CLOCK_REVIEW".into());
    }
    for k in ["minimum_effect_bps2", "tolerable_harm_bps2"] {
        if !p[k].is_u64() {
            return Err("INVALID_FIELD".into());
        }
    }
    if !p["min_independent_families"]
        .as_u64()
        .is_some_and(|n| (1..=100_000).contains(&n))
    {
        return Err("INVALID_FIELD".into());
    }
    allowed(
        &p["cost"],
        "currency per_forecast_minor value_bps2_per_minor",
    )?;
    bounded_text(&p["cost"]["currency"])?;
    let arms = p["arms"].as_object().ok_or("INVALID_FIELD")?;
    for (name, arm) in arms {
        match name.as_str() {
            "baseline" | "challenger" => {
                allowed(arm, "version producer binding")?;
                if let Some(b) = arm.get("binding") {
                    allowed(b, "node use config")?;
                    named(&b["node"])?;
                    if !b["use"].is_object() || !b["config"].is_object() {
                        return Err("INVALID_FIELD".into());
                    }
                }
                named(&arm["version"])?;
                named(&arm["producer"])?;
            }
            "prior" => {
                allowed(arm, "kind bps")?;
                match text(&arm["kind"]) {
                    "fixed" if arm["bps"].as_u64().is_some_and(|b| b <= 10_000) => {}
                    "base-rate" if arm.get("bps").is_none() => {}
                    _ => return Err("INVALID_FIELD".into()),
                }
            }
            "market" => {
                allowed(arm, "max_staleness_s producer")?;
                named(&arm["producer"])?;
                if arm["max_staleness_s"]
                    .as_u64()
                    .is_none_or(|n| n > 31_536_000)
                {
                    return Err("INVALID_FIELD".into());
                }
            }
            _ => return Err("UNKNOWN_ARM".into()),
        }
    }
    if !arms.contains_key("baseline") || !arms.contains_key("challenger") {
        return Err("MISSING_FIELD".into());
    }
    if arms["baseline"]["producer"] == arms["challenger"]["producer"]
        && arms["baseline"]["version"] == arms["challenger"]["version"]
    {
        return Err("IDENTICAL_ARMS".into());
    }
    // Optional executable arms must differ by the one specified config.
    // Freeze both with the study. Child studies cannot swap either method.
    let (old, new) = (&arms["baseline"]["binding"], &arms["challenger"]["binding"]);
    if (!old.is_null() || !new.is_null())
        && (old["node"] != new["node"]
            || old["use"] != new["use"]
            || old["config"] == new["config"])
    {
        return Err("INVALID_SCOPE".into());
    }
    // Chronological, half-open, non-overlapping windows.
    let w = &p["windows"];
    allowed(w, "train validation evaluation")?;
    let mut last = String::new();
    for k in ["train", "validation", "evaluation"] {
        if w[k].is_null() {
            if k == "evaluation" {
                return Err("MISSING_FIELD".into());
            }
            continue;
        }
        allowed(&w[k], "start end")?;
        let (a, b) = (date(&w[k]["start"])?, date(&w[k]["end"])?);
        if a >= b || a < last.as_str() {
            return Err("WINDOW_ORDER".into());
        }
        last = b.to_owned();
    }
    if let Some(parent) = parent {
        let pw = &parent["plan"]["windows"]["evaluation"];
        if text(&w["evaluation"]["start"]) < text(&pw["end"]) {
            return Err("WINDOW_ORDER".into());
        }
        for arm in ["baseline", "challenger"] {
            if p["arms"][arm] != parent["plan"]["arms"][arm] {
                return Err("VERSION_MISMATCH".into());
            }
        }
    }
    let events = p["events"].as_array().ok_or("INVALID_FIELD")?;
    if events.is_empty() || events.len() > 5000 {
        return Err("INVALID_RANGE".into());
    }
    let mut ids = Set::new();
    for e in events {
        allowed(e, "id family related resolves quality subject critical")?;
        let id = named(&e["id"])?;
        named(&e["family"])?;
        date(&e["resolves"])?;
        if !ids.insert(id.to_owned()) {
            return Err("DUPLICATE_EVENT".into());
        }
        if let Some(r) = e.get("related") {
            let list = r.as_array().ok_or("INVALID_FIELD")?;
            if list.len() > 50 || list.iter().any(|x| named(x).is_err()) {
                return Err("INVALID_FIELD".into());
            }
        }
        if !e
            .get("quality")
            .is_none_or(|q| matches!(text(q), "ok" | "low"))
        {
            return Err("INVALID_FIELD".into());
        }
        if e.get("subject").is_some_and(|q| named(q).is_err())
            || e.get("critical").is_some_and(|c| !c.is_boolean())
        {
            return Err("INVALID_FIELD".into());
        }
    }
    Ok(())
}

fn window_of(p: &V, t: &str) -> Option<&'static str> {
    ["train", "validation", "evaluation"].into_iter().find(|k| {
        let w = &p["windows"][*k];
        !w.is_null() && text(&w["start"]) <= t && t < text(&w["end"])
    })
}

/// Rebuild identity links from the frozen inputs. Earlier stores only indexed
/// the selected member of a family. Include excluded siblings and indirect
/// aliases, even when an intermediate link came from another registration.
fn known_groups(s: &V, before: u64) -> (Map<String, usize>, Set<usize>) {
    let mut graph = Dsu(vec![]);
    let mut names_to_group = Map::new();
    let mut exposed = vec![];
    for (_, st) in s["learning"]["forecast"]["studies"]
        .as_object()
        .into_iter()
        .flatten()
    {
        let planned: Set<_> = st["planned"]
            .as_array()
            .into_iter()
            .flatten()
            .map(text)
            .collect();
        let scored = st["reports"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(_, id)| nn(&s["records"][text(id)]["seq"]) < before);
        for ev in st["plan"]["events"].as_array().into_iter().flatten() {
            let i = graph.0.len();
            graph.0.push(i);
            let event = text(&ev["id"]);
            for name in names(ev) {
                if let Some(old) = names_to_group.insert(name, i) {
                    graph.join(old, i);
                }
            }
            let learned = st["labels"][event]
                .as_array()
                .into_iter()
                .flatten()
                .any(|id| {
                    let r = &s["records"][text(id)];
                    r["body"]["status"] == "final" && nn(&r["seq"]) < before
                });
            if learned || (scored && planned.contains(event)) {
                exposed.push(i);
            }
        }
    }
    for index in names_to_group.values_mut() {
        *index = graph.find(*index);
    }
    let opened = exposed.into_iter().map(|i| graph.find(i)).collect();
    (names_to_group, opened)
}

fn prior_exposure(s: &V, st: &V, before: u64) -> bool {
    let (groups, opened) = known_groups(s, before);
    let mut used = Set::new();
    st["planned"].as_array().into_iter().flatten().any(|id| {
        groups
            .get(&format!("event:{}", text(id)))
            .is_none_or(|root| opened.contains(root) || !used.insert(*root))
    })
}

// Scores remain available for research. A closed event, or an outcome
// already known at the last seal, cannot substantiate a prospective gain.
fn time_leak(s: &V, st: &V, at: &str, cutoff: &str) -> bool {
    let planned: Set<_> = st["planned"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|id| text(&st["family"][text(id)]))
        .collect();
    st["plan"]["events"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|event| {
            let id = text(&event["id"]);
            if !planned.contains(text(&st["family"][id])) {
                return false;
            }
            text(&event["resolves"]) <= at
                || st["labels"][id]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|rid| {
                        let l = &s["records"][text(rid)]["body"];
                        l["status"] == "final"
                            && text(&l["known_at"]) <= at
                            && text(&l["known_at"]) <= cutoff
                    })
        })
}

/// Group events transitively by family, related contracts and repeated
/// reports. Each linked group is one independent unit, kept only in its
/// earliest window, first member by resolution time then id. Every other
/// member is excluded with its reason. A name already opened by an earlier
/// scored holdout makes the whole group development data.
fn freeze(
    p: &V,
    opened: &Set<String>,
    aliases: &Map<String, usize>,
) -> (Vec<V>, Vec<V>, Vec<V>, Map<String, String>) {
    let events: Vec<&V> = p["events"]
        .as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let mut order: Vec<usize> = (0..events.len()).collect();
    order.sort_by(|a, b| {
        (text(&events[*a]["resolves"]), text(&events[*a]["id"]))
            .cmp(&(text(&events[*b]["resolves"]), text(&events[*b]["id"])))
    });
    let mut dsu = Dsu((0..events.len()).collect());
    let mut seen: Map<String, usize> = Map::new();
    for &i in &order {
        for name in names(events[i]) {
            let name = aliases
                .get(&name)
                .map_or(name, |root| format!("known:{root}"));
            if let Some(&j) = seen.get(&name) {
                dsu.join(i, j)
            } else {
                seen.insert(name, i);
            }
        }
    }
    let mut first_window: Map<usize, &str> = Map::new();
    let mut unit_of: Map<usize, usize> = Map::new();
    let mut reused: Set<usize> = Set::new();
    for &i in &order {
        let root = dsu.find(i);
        if names(events[i]).iter().any(|n| opened.contains(n)) {
            reused.insert(root);
        }
        if let Some(w) = window_of(p, text(&events[i]["resolves"])) {
            first_window.entry(root).or_insert(w);
            if first_window[&root] == w {
                unit_of.entry(root).or_insert(i);
            }
        }
    }
    let (mut planned, mut development, mut excluded) = (vec![], vec![], vec![]);
    let mut family = Map::new();
    for &i in &order {
        let root = dsu.find(i);
        let e = events[i];
        let id = text(&e["id"]).to_owned();
        let key = text(&events[*unit_of.get(&root).unwrap_or(&root)]["family"]).to_owned();
        family.insert(id.clone(), key.clone());
        let reason = match window_of(p, text(&e["resolves"])) {
            None => Some("outside-window"),
            Some(w) if first_window.get(&root) != Some(&w) => Some("family-overlap"),
            Some(_) if unit_of.get(&root) != Some(&i) => Some("duplicate-family"),
            Some("evaluation") if reused.contains(&root) => Some("reused-holdout"),
            Some("evaluation") => None,
            Some(w) => {
                development.push(json!({"event":id,"window":w,"family":key}));
                continue;
            }
        };
        match reason {
            None => planned.push(json!(id)),
            Some(r) => {
                // A holdout already opened by a scored study is no longer
                // sealed evidence: it stays usable, as development data only.
                if r == "reused-holdout" {
                    development.push(json!({"event":id,"window":"reused-holdout","family":key}));
                }
                excluded.push(json!({"event":id,"reason":r,"family":key}))
            }
        }
    }
    (planned, development, excluded, family)
}

pub fn register(s: &mut V, a: &V) -> R {
    let p = a["study"].clone();
    let parent = match p.get("parent") {
        None => None,
        Some(x) => Some(study(s, named(x)?)?.clone()),
    };
    let kind = p.get("kind").map(text).unwrap_or("study");
    if !KINDS.contains(&kind) || (kind == "study") != parent.is_none() {
        return Err("INVALID_KIND".into());
    }
    check_plan(&p, parent.as_ref())?;
    let mut opened: Set<String> = s["learning"]["forecast"]["opened"]
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let (aliases, prior) = known_groups(s, u64::MAX);
    opened.extend(
        aliases
            .iter()
            .filter(|(_, root)| prior.contains(root))
            .map(|(name, _)| name.clone()),
    );
    let (planned, development, excluded, family) = freeze(&p, &opened, &aliases);
    let plan_digest = digest(&p);
    let id = format!(
        "fstudy-{}",
        digest(&json!([s["id"], plan_digest, s["seq"]]))
    );
    let rec = json!({"schema":"bc.forecast-study/1","id":id,"project":s["id"],"kind":kind,
        "parent":p.get("parent"),"plan":p,"plan_digest":plan_digest,"planned":planned,
        "development":development,"excluded":excluded,"family":family,"seq":s["seq"],
        "recorded_at":crate::now(),"actor":s["actor"]});
    s["records"][&id] = rec.clone();
    s["learning"]["forecast"]["studies"][&id] = json!({"plan":p,"kind":kind,"parent":p.get("parent"),
        "digest":plan_digest,"planned":planned,"development":development,"excluded":excluded,
        "family":family,"seals":{},"labels":{},"reports":{},"seq":s["seq"]});
    Ok(
        json!({"study":id,"digest":plan_digest,"planned":planned.len(),"excluded":excluded,
        "development":development.iter().map(|d| d["event"].clone()).collect::<Vec<_>>(),"next":"seal"}),
    )
}

// ---------- seals ----------

fn sealable(plan: &V) -> Vec<&'static str> {
    SEALED_ARMS
        .into_iter()
        .filter(|a| !plan["arms"][*a].is_null())
        .collect()
}
/// Development labels (train and validation) are legitimately known before a
/// forecast. Any label on an evaluation event, planned or excluded, is not.
fn evaluation_event(st: &V, e: &str) -> bool {
    !st["development"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|d| d["event"] == e)
}
fn any_label(st: &V) -> bool {
    st["labels"].as_object().is_some_and(|m| {
        m.iter()
            .any(|(e, v)| evaluation_event(st, e) && v.as_array().is_some_and(|a| !a.is_empty()))
    })
}

pub fn seal(s: &mut V, a: &V) -> R {
    let sid = study_id(a)?;
    let st = study(s, &sid)?.clone();
    let plan = &st["plan"];
    let arm = text(&a["arm"]);
    if !sealable(plan).contains(&arm) {
        return Err("UNKNOWN_ARM".into());
    }
    // Any outcome already recorded for this study could have informed the
    // forecast. That is look-ahead whatever logical time is claimed.
    if any_label(&st) || prior_exposure(s, &st, u64::MAX) {
        return Err("LOOKAHEAD".into());
    }
    if !st["seals"][arm].is_null() {
        return Err("SEALED".into());
    }
    let at = date(&a["at"])?;
    if at > text(&plan["cutoff"]) {
        return Err("LOOKAHEAD".into());
    }
    if at < text(&plan["registered_at"]) || at > crate::now().as_str() {
        return Err("CLOCK_REVIEW".into());
    }
    if a.get("version")
        .is_some_and(|v| *v != plan["arms"][arm]["version"])
    {
        return Err("VERSION_MISMATCH".into());
    }
    if a.get("effects")
        .is_some_and(|e| !e.as_array().is_some_and(|x| x.is_empty()))
    {
        return Err("EFFECTS_FORBIDDEN".into());
    }
    for input in a["inputs"].as_array().into_iter().flatten() {
        allowed(input, "ref known_at")?;
        let r = named(&input["ref"])?;
        let schema = text(&s["records"][r]["schema"]);
        if matches!(
            schema,
            "bc.forecast-label/1" | "bc.outcome/1" | "bc.forecast-report/1"
        ) || s["learning"]["forecast"]["label_ids"].get(r).is_some()
        {
            return Err("OUTCOME_LEAKAGE".into());
        }
        if date(&input["known_at"])? > at {
            return Err("LOOKAHEAD".into());
        }
    }
    let events: Set<&str> = plan["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| text(&e["id"]))
        .collect();
    let forecasts = a["forecasts"].as_object().ok_or("INVALID_FIELD")?;
    if forecasts.len() > events.len() {
        return Err("INVALID_RANGE".into());
    }
    for (e, f) in forecasts {
        if !events.contains(e.as_str()) {
            return Err("UNKNOWN_EVENT".into());
        }
        // Anything shaped like an outcome inside a forecast is leakage.
        if ["label", "outcome", "result", "resolved"]
            .iter()
            .any(|k| f.get(*k).is_some())
        {
            return Err("OUTCOME_LEAKAGE".into());
        }
        let ok = match (arm, f) {
            (_, V::Null) => true,
            ("market", q) => {
                allowed(q, "bps quoted_at").is_ok()
                    && q["bps"].as_u64().is_some_and(|b| b <= 10_000)
                    && date(&q["quoted_at"]).is_ok()
            }
            (_, V::Number(b)) => b.as_u64().is_some_and(|b| b <= 10_000),
            (_, o) => {
                allowed(o, "bps override").is_ok()
                    && o["bps"].as_u64().is_some_and(|b| b <= 10_000)
                    && allowed(&o["override"], "by reason").is_ok()
                    && bounded_text(&o["override"]["reason"]).is_ok()
                    && named(&o["override"]["by"]).is_ok()
            }
        };
        if !ok {
            return Err("INVALID_FORECAST".into());
        }
    }
    let body = json!({"study":sid,"arm":arm,"at":at,"version":plan["arms"][arm]["version"],
        "producer":plan["arms"][arm]["producer"],"forecasts":a["forecasts"],"inputs":a.get("inputs")});
    let digest_ = digest(&body);
    let id = save(s, "forecast-seal", body);
    s["learning"]["forecast"]["studies"][&sid]["seals"][arm] =
        json!({"record":id,"digest":digest_,"seq":s["seq"]});
    Ok(json!({"study":sid,"seal":{"arm":arm,"record":id,"digest":digest_}}))
}

// ---------- labels ----------

pub fn label(s: &mut V, l: &V) -> R {
    owner(s)?;
    allowed(
        l,
        "study event status value known_at source supersedes reason class rights",
    )?;
    let sid = study_id(l)?;
    let st = study(s, &sid)?.clone();
    let plan = &st["plan"];
    let event = named(&l["event"])?;
    if !plan["events"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|e| e["id"] == event)
    {
        return Err("UNKNOWN_EVENT".into());
    }
    if evaluation_event(&st, event) && sealable(plan).iter().any(|a| st["seals"][*a].is_null()) {
        return Err("SEAL_REQUIRED".into());
    }
    let status = text(&l["status"]);
    match status {
        "final" if matches!(l["value"].as_u64(), Some(0 | 1)) => {}
        "pending" | "missing" | "disputed" | "void" if l.get("value").is_none_or(V::is_null) => {}
        _ => return Err("INVALID_LABEL".into()),
    }
    let known = date(&l["known_at"])?;
    if known < text(&plan["registered_at"]) || known > crate::now().as_str() {
        return Err("CLOCK_REVIEW".into());
    }
    let src = &l["source"];
    allowed(src, "issuer kind record")?;
    if matches!(
        text(&src["kind"]),
        "market-price" | "price" | "quote" | "odds"
    ) {
        return Err("PRICE_NOT_LABEL".into());
    }
    let issuer = named(&src["issuer"]).map_err(|_| "INDEPENDENT_LABEL_REQUIRED")?;
    named(&src["record"])?;
    if plan["arms"]
        .as_object()
        .into_iter()
        .flatten()
        .any(|(_, a)| a["producer"] == issuer)
    {
        return Err("INDEPENDENT_LABEL_REQUIRED".into());
    }
    if l.get("rights").is_some_and(|r| r != "cleared") {
        return Err("RIGHTS_UNCLEAR".into());
    }
    let history = st["labels"][event].as_array().cloned().unwrap_or_default();
    let prior = history.last().cloned().unwrap_or(V::Null);
    if l.get("supersedes").cloned().unwrap_or(V::Null) != prior {
        return Err("STALE_REV".into());
    }
    if !prior.is_null() {
        bounded_text(&l["reason"]).map_err(|_| "REASON_REQUIRED")?;
        if known < text(&s["records"][text(&prior)]["body"]["known_at"]) {
            return Err("CLOCK_REVIEW".into());
        }
    }
    if let Some(c) = l.get("class") {
        if !MISS_CLASSES.contains(&text(c)) {
            return Err("INVALID_CLASS".into());
        }
        // A preference never rewrites a fact.
        if c == "preference" {
            return Err("PREFERENCE_NOT_FACT".into());
        }
    }
    let vintage = history.len() as u64 + 1;
    let mut body = l.clone();
    body["vintage"] = json!(vintage);
    let id = save(s, "forecast-label", body);
    s["learning"]["forecast"]["label_ids"][&id] = json!(sid);
    s["learning"]["forecast"]["studies"][&sid]["labels"][event] = {
        let mut h = history;
        h.push(json!(id));
        json!(h)
    };
    // Preserve the historical view before the correction became known.
    // Refresh every indexed cutoff that can see it, including one scored
    // before its first label arrived. Several earlier reports can share a
    // single restatement at known_at.
    let mut affected = vec![];
    let mut refresh = Set::new();
    for (cutoff, r) in st["reports"].as_object().into_iter().flatten() {
        let rid = text(r);
        let Some(used) = s["records"][rid]["summary"]["vintage"].get(event) else {
            continue;
        };
        // A missing outcome is itself the previously used vintage.
        // Its first arrival can overturn an already actionable report.
        if cutoff.as_str() >= known || used == &prior {
            let target = cutoff.as_str().max(known);
            affected.push((cutoff, rid, target));
            refresh.insert(target);
        }
    }
    if !refresh.is_empty() {
        super::invalidate(s, "label-changed");
    }
    for target in refresh {
        store(s, &sid, target)?;
    }
    let mut out = vec![];
    for (cutoff, rid, target) in affected {
        let restated = &s["learning"]["forecast"]["studies"][&sid]["reports"][target];
        out.push(json!({"report":rid,"cutoff":cutoff,"restated":restated,
            "impact":s["records"][text(restated)]["summary"]["impact"]}));
    }
    Ok(json!({"label":id,"vintage":vintage,"affected":out}))
}

// ---------- scoring ----------

#[derive(Default, Clone)]
pub struct Scenario {
    pub name: String,
    pub outcome_delay_s: u64,
    pub seal_delay_s: u64,
    pub exclude_low_quality: bool,
    pub censor: Option<String>,
    pub drop_best: u64,
    pub cost: Map<String, u64>,
}

#[derive(Clone)]
struct Row {
    event: String,
    family: String,
    subject: String,
    critical: bool,
    label: Option<u64>,
    status: String,
    label_id: V,
    f: Map<String, Result<u64, String>>,
}

fn forecasts(s: &V, st: &V, sc: &Scenario) -> Map<String, Map<String, Result<u64, String>>> {
    let plan = &st["plan"];
    let cutoff = text(&plan["cutoff"]);
    let mut out: Map<String, Map<String, Result<u64, String>>> = Map::new();
    for arm in sealable(plan) {
        let seal = &s["records"][text(&st["seals"][arm]["record"])]["body"];
        let late = secs(text(&seal["at"])) > secs(cutoff) - sc.seal_delay_s as i128 * 1_000_000;
        let mut m = Map::new();
        for (e, f) in seal["forecasts"].as_object().into_iter().flatten() {
            let v = match f {
                V::Null => Err("abstained".to_owned()),
                _ if late => Err("late".to_owned()),
                V::Number(n) => Ok(n.as_u64().unwrap_or_default()),
                o if arm == "market" => {
                    let q = text(&o["quoted_at"]);
                    let stale = nn(&plan["arms"]["market"]["max_staleness_s"]) as i128 * 1_000_000;
                    if q > cutoff {
                        Err("lookahead-quote".to_owned())
                    } else if secs(cutoff) - secs(q) > stale {
                        Err("stale-quote".to_owned())
                    } else {
                        Ok(nn(&o["bps"]))
                    }
                }
                _ => Err("overridden".to_owned()),
            };
            m.insert(e.clone(), v);
        }
        out.insert(arm.to_owned(), m);
    }
    // The simple prior: fixed, or the base rate of final development labels
    // already known at the forecast cutoff (never a later one).
    let prior = &plan["arms"]["prior"];
    let base = match text(&prior["kind"]) {
        "fixed" => Some(nn(&prior["bps"])),
        "base-rate" => {
            let (mut pos, mut tot) = (0u64, 0u64);
            for d in st["development"].as_array().into_iter().flatten() {
                if let Some((Some(v), _, _)) = latest(s, st, text(&d["event"]), cutoff) {
                    tot += 1;
                    pos += v;
                }
            }
            // Half-even rounding of pos/tot in basis points.
            (tot > 0).then(|| {
                let q = pos * 10_000 / tot;
                let r = pos * 10_000 % tot;
                q + u64::from(r * 2 > tot || (r * 2 == tot && q % 2 == 1))
            })
        }
        _ => None,
    };
    if !prior.is_null() {
        let mut m = Map::new();
        for e in st["planned"].as_array().into_iter().flatten() {
            m.insert(
                text(e).to_owned(),
                base.ok_or_else(|| "unavailable".to_owned()),
            );
        }
        out.insert("prior".into(), m);
    }
    out
}

/// Latest label known at `cutoff`: (value if final, status, label id).
fn latest(s: &V, st: &V, event: &str, cutoff: &str) -> Option<(Option<u64>, String, V)> {
    let mut best: Option<(String, V)> = None;
    for id in st["labels"][event].as_array().into_iter().flatten() {
        let body = &s["records"][text(id)]["body"];
        let k = text(&body["known_at"]);
        if k <= cutoff && best.as_ref().is_none_or(|(bk, _)| k >= bk.as_str()) {
            best = Some((k.to_owned(), id.clone()));
        }
    }
    let (_, id) = best?;
    let body = &s["records"][text(&id)]["body"];
    let status = text(&body["status"]).to_owned();
    Some(((status == "final").then(|| nn(&body["value"])), status, id))
}

fn latest_by(s: &V, st: &V, event: &str, limit: i128) -> Option<(Option<u64>, String, V)> {
    let mut best: Option<(i128, V)> = None;
    for id in st["labels"][event].as_array().into_iter().flatten() {
        let k = secs(text(&s["records"][text(id)]["body"]["known_at"]));
        if k <= limit && best.as_ref().is_none_or(|(bk, _)| k >= *bk) {
            best = Some((k, id.clone()));
        }
    }
    let (_, id) = best?;
    let body = &s["records"][text(&id)]["body"];
    let status = text(&body["status"]).to_owned();
    Some(((status == "final").then(|| nn(&body["value"])), status, id))
}

fn rows(s: &V, st: &V, cutoff: &str, sc: &Scenario) -> (Vec<Row>, Vec<V>) {
    let f = forecasts(s, st, sc);
    let shift = secs(cutoff) - sc.outcome_delay_s as i128 * 1_000_000;
    let mut quality = vec![];
    let mut out = vec![];
    let events: Map<&str, &V> = st["plan"]["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| (text(&e["id"]), e))
        .collect();
    for e in st["planned"].as_array().into_iter().flatten() {
        let e = text(e);
        let ev = events[e];
        if sc.exclude_low_quality && ev["quality"] == "low" {
            quality.push(json!({"event":e,"reason":"low-quality-input"}));
            continue;
        }
        let mut label = None;
        let mut status = "unlabelled".to_owned();
        let mut label_id = V::Null;
        // Outcome delay: the view at the cutoff is what had arrived by
        // (cutoff - delay). A label known only later is "delayed".
        if latest(s, st, e, cutoff).is_some() {
            match latest_by(s, st, e, shift) {
                Some((v, stt, id)) => (label, status, label_id) = (v, stt, id),
                None => status = "delayed".into(),
            }
        }
        let mut fm = Map::new();
        for (arm, m) in &f {
            fm.insert(
                arm.clone(),
                m.get(e).cloned().unwrap_or_else(|| Err("abstained".into())),
            );
        }
        out.push(Row {
            event: e.into(),
            family: text(&st["family"][e]).into(),
            subject: ev.get("subject").map(text).unwrap_or("all").into(),
            critical: ev["critical"] == true,
            label,
            status,
            label_id,
            f: fm,
        });
    }
    (out, quality)
}

fn err(f: u64, y: u64) -> i128 {
    let d = f as i128 - y as i128 * SCALE;
    d * d
}

fn arm_stats(rows: &[Row], arm: &str) -> V {
    let (mut sum, mut scored, mut forecast) = (0i128, 0u64, 0u64);
    let mut reasons: Map<String, u64> = Map::new();
    let mut bands = vec![(0u64, 0u64, 0u64); 10];
    let mut misses = vec![];
    for r in rows {
        match &r.f[arm] {
            Ok(f) => {
                forecast += 1;
                if let Some(y) = r.label {
                    scored += 1;
                    sum += err(*f, y);
                    let b = ((*f / 1000) as usize).min(9);
                    bands[b].0 += 1;
                    bands[b].1 += *f;
                    bands[b].2 += y;
                    if (*f as i128 - y as i128 * SCALE).abs() > SCALE / 2 {
                        misses.push(
                            json!({"event":r.event,"family":r.family,"forecast_bps":f,"label":y,
                            "loss_bps2":err(*f, y) as u64,"critical":r.critical}),
                        );
                    }
                }
            }
            Err(why) => *reasons.entry(why.clone()).or_default() += 1,
        }
    }
    let calibration: Vec<V> = bands
        .iter()
        .enumerate()
        .map(|(i, (n, fs, pos))| {
            let lo = i as u64 * 1000;
            let hi = if i == 9 { 10_001 } else { lo + 1000 };
            let interval = wilson_bps(*pos, *n).map(|(a, b)| json!([a, b]));
            json!({"band":[lo,hi.min(10_000)],"support":n,"positives":pos,
                "mean_forecast_bps":Frac::new(*fs as i128, *n as u128).map(|f| f.json()),
                "observed":Frac::new(*pos as i128, *n as u128).map(|f| f.json()),
                "observed_interval_bps":interval})
        })
        .collect();
    json!({"brier":Frac::brier(sum, scored).map(|f| f.json()).unwrap_or(json!({"unavailable":true})),
        "sum_bps2":sum.to_string(),"scored":scored,"forecast":forecast,
        "abstained":reasons.get("abstained").copied().unwrap_or(0),
        "overridden":reasons.get("overridden").copied().unwrap_or(0),
        "invalid":reasons.iter().filter(|(k, _)| !matches!(k.as_str(), "abstained" | "overridden")).map(|(k, v)| (k.clone(), json!(v))).collect::<serde_json::Map<_, _>>(),
        "calibration":calibration,"misses":misses})
}

fn compare(rows: &[Row], a: &str, b: &str, sc: &Scenario) -> V {
    // Paired by independent family: one planned unit per family. A row
    // counts only when both arms forecast and the label is final.
    let mut diffs: Vec<(i128, &Row)> = vec![];
    let mut incomplete = 0u64;
    let mut imputed = 0u64;
    for r in rows {
        match (&r.f[a], &r.f[b]) {
            (Ok(fa), Ok(fb)) => match r.label {
                Some(y) => diffs.push((err(*fa, y) - err(*fb, y), r)),
                None if sc.censor.is_some() && UNRESOLVED.contains(&r.status.as_str())
                    || r.status == "delayed" && sc.censor.is_some() =>
                {
                    let d0 = err(*fa, 0) - err(*fb, 0);
                    let d1 = err(*fa, 1) - err(*fb, 1);
                    let worst = sc.censor.as_deref() == Some("worst");
                    diffs.push((if worst { d0.max(d1) } else { d0.min(d1) }, r));
                    imputed += 1;
                }
                None => {}
            },
            (Ok(_), Err(_)) | (Err(_), Ok(_)) => incomplete += 1,
            _ => {}
        }
    }
    if sc.drop_best > 0 {
        // Coverage-loss stress: remove the families most favourable to `a`.
        diffs.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.event.cmp(&y.1.event)));
        let k = (sc.drop_best as usize).min(diffs.len());
        diffs.drain(..k);
    }
    let n = diffs.len() as u64;
    let sum: i128 = diffs.iter().map(|d| d.0).sum();
    let wins = diffs.iter().filter(|d| d.0 < 0).count() as u64;
    let losses = diffs.iter().filter(|d| d.0 > 0).count() as u64;
    let (pass, p) = sign(wins, losses);
    let mut sorted: Vec<i128> = diffs.iter().map(|d| d.0).collect();
    sorted.sort();
    let ci = median_trim(n).map(|k| {
        json!([
            sorted[k as usize - 1].to_string(),
            sorted[(n - k) as usize].to_string()
        ])
    });
    let mut slices: Map<&str, (i128, u64)> = Map::new();
    for (d, r) in &diffs {
        let e = slices.entry(r.subject.as_str()).or_default();
        e.0 += d;
        e.1 += 1;
    }
    let worst = slices
        .iter()
        .filter_map(|(k, (sum, c))| Frac::new(*sum, *c as u128 * SQ as u128).map(|f| (k, f, c)))
        .max_by(|x, y| x.1.cmp(&y.1).then(y.0.cmp(x.0)));
    let counter = diffs
        .iter()
        .max_by(|x, y| x.0.cmp(&y.0).then(y.1.event.cmp(&x.1.event)))
        .filter(|d| d.0 > 0)
        .map(|(d, r)| {
            json!({"event":r.event,"family":r.family,"subject":r.subject,"delta_bps2":d.to_string(),
                "label":r.label,a:r.f[a].as_ref().ok(),b:r.f[b].as_ref().ok()})
        });
    json!({"arms":[a,b],"families":n,"wins":wins,"losses":losses,"ties":n-wins-losses,
        "incomplete_pairs":incomplete,"imputed":imputed,
        "mean_diff":Frac::brier(sum, n).map(|f| f.json()).unwrap_or(json!({"unavailable":true})),
        "sum_diff_bps2":sum.to_string(),
        "sign_test":{"one_sided_p":p,"at_most_0_025":pass},
        "median_ci_bps2":ci,
        "worst_slice":worst.map(|(k, f, c)| json!({"subject":k,"families":c,"mean_diff":f.json()})),
        "counterexample":counter})
}

fn verdict(st: &V, prim: &V, base: &V, chal: &V, integrity: &[String]) -> V {
    let plan = &st["plan"];
    let kind = text(&st["kind"]);
    let mut reasons: Vec<&str> = vec![];
    let lookahead = integrity
        .iter()
        .any(|r| r.contains("lookahead") || r == "reused-holdout");
    if lookahead {
        reasons.push("integrity failure");
    }
    if nn(&chal["scored"]) < nn(&base["scored"]) {
        reasons.push("coverage loss");
    }
    if nn(&prim["incomplete_pairs"]) > 0
        && matches!(kind, "shadow" | "pilot" | "monitor" | "requalify")
    {
        reasons.push("incomplete pairs");
    }
    let families = nn(&prim["families"]);
    let enough = families >= nn(&plan["min_independent_families"]);
    if !enough {
        reasons.push("insufficient independent events");
    }
    let n = families as i128;
    let sum: i128 = text(&prim["sum_diff_bps2"]).parse().unwrap_or(0);
    // Compare the mean difference with registered effect and harm limits in
    // exact integers: sum/n against -effect and +harm (all in bps²).
    let effect = nn(&plan["minimum_effect_bps2"]) as i128;
    let harm = nn(&plan["tolerable_harm_bps2"]) as i128;
    let improved = n > 0 && sum <= -effect * n && sum < 0;
    let harmful = n > 0 && sum > harm * n;
    let transfer = kind == "transfer";
    if harmful {
        reasons.push(if transfer { "transfer harm" } else { "harm" });
    } else if !improved && !transfer {
        reasons.push("no demonstrated improvement");
    }
    let ci_upper_below_zero = prim["median_ci_bps2"][1]
        .as_str()
        .and_then(|x| x.parse::<i128>().ok())
        .is_some_and(|u| u < 0);
    if !transfer
        && improved
        && enough
        && !(prim["sign_test"]["at_most_0_025"] == true && ci_upper_below_zero)
    {
        reasons.push("uncertain");
    }
    let worst = &prim["worst_slice"]["mean_diff"]["fraction"];
    if let Some((num, den)) = text(worst).split_once('/') {
        let (num, den) = (
            num.parse::<i128>().unwrap_or(0),
            den.parse::<i128>().unwrap_or(1),
        );
        // num/den is a probability²; compare against harm bps² / 10^8.
        if num * SQ > harm * den {
            reasons.push("slice harm");
        }
    }
    // Compare the same event on each arm. A baseline failure elsewhere
    // cannot offset a new critical error, even if average loss improved.
    let baseline_critical: Set<_> = base["misses"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["critical"] == true)
        .map(|m| text(&m["event"]))
        .collect();
    if chal["misses"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|m| m["critical"] == true && !baseline_critical.contains(text(&m["event"])))
    {
        reasons.push("critical miss");
    }
    let promote = reasons.is_empty();
    let rejected = reasons.iter().any(|r| {
        matches!(
            *r,
            "integrity failure" | "coverage loss" | "critical miss" | "transfer harm"
        ) || (enough && matches!(*r, "harm" | "slice harm"))
    });
    let label = if promote {
        match kind {
            "study" => "eligible-for-shadow",
            "shadow" | "requalify" => "eligible-for-promotion-review",
            "pilot" => "eligible-for-full-review",
            "monitor" => "monitoring-pass",
            _ => "transfer-confirmed",
        }
    } else if rejected {
        "reject"
    } else if reasons.contains(&"no demonstrated improvement") && enough {
        "no-winner"
    } else {
        "hold"
    };
    json!({"promote":promote,"verdict":label,"reason":reasons.first().copied().unwrap_or("all gates passed"),"reasons":reasons})
}

pub fn compute(s: &V, sid: &str, cutoff: &str, sc: &Scenario) -> R {
    let st = study(s, sid)?;
    let plan = &st["plan"];
    if sealable(plan).iter().any(|a| st["seals"][*a].is_null()) {
        return Err("SEAL_REQUIRED".into());
    }
    let (rows, quality) = rows(s, st, cutoff, sc);
    let mut arms = serde_json::Map::new();
    let names: Vec<String> = rows
        .first()
        .map(|r| r.f.keys().cloned().collect())
        .unwrap_or_default();
    for arm in &names {
        arms.insert(arm.clone(), arm_stats(&rows, arm));
    }
    let mut unresolved: Map<&str, u64> = UNRESOLVED.iter().map(|k| (*k, 0)).collect();
    let mut delayed = 0;
    for r in &rows {
        if r.label.is_none() {
            if r.status == "delayed" {
                delayed += 1
            } else {
                *unresolved.entry(r.status.as_str()).or_default() += 1
            }
        }
    }
    let primary = if names.iter().any(|a| a == "challenger") {
        compare(&rows, "challenger", "baseline", sc)
    } else {
        json!({})
    };
    let mut comparisons = serde_json::Map::new();
    for (a, b) in [
        ("challenger", "prior"),
        ("challenger", "market"),
        ("baseline", "prior"),
        ("baseline", "market"),
    ] {
        if names.iter().any(|x| x == b) {
            comparisons.insert(
                format!("{a}-vs-{b}"),
                compare(&rows, a, b, &Scenario::default()),
            );
        }
    }
    let mut integrity: Vec<String> = arms
        .get("challenger")
        .and_then(|c| c["invalid"].as_object())
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    let seals = st["seals"].as_object().ok_or("SEAL_REQUIRED")?;
    let last = seals
        .values()
        .map(|arm| nn(&arm["seq"]))
        .max()
        .ok_or("SEAL_REQUIRED")?;
    let at = seals
        .values()
        .map(|arm| text(&s["records"][text(&arm["record"])]["body"]["at"]))
        .max()
        .ok_or("SEAL_REQUIRED")?;
    if prior_exposure(s, st, last) {
        integrity.push("reused-holdout".into());
    }
    if time_leak(s, st, at, cutoff) {
        integrity.push("lookahead".into());
    }
    let mut v = verdict(
        st,
        &primary,
        &arms["baseline"],
        &arms["challenger"],
        &integrity,
    );
    if integrity
        .iter()
        .any(|reason| matches!(reason.as_str(), "reused-holdout" | "lookahead"))
    {
        v["integrity"] = json!(integrity);
    }
    let vintage: serde_json::Map<String, V> = rows
        .iter()
        .map(|r| (r.event.clone(), r.label_id.clone()))
        .collect();
    let final_count = rows.iter().filter(|r| r.label.is_some()).count();
    let mut costs = serde_json::Map::new();
    for arm in &names {
        let per = sc
            .cost
            .get(arm)
            .copied()
            .unwrap_or_else(|| nn(&plan["cost"]["per_forecast_minor"]));
        costs.insert(arm.clone(), json!({"per_forecast_minor":per,"total_minor":per * nn(&arms[arm]["forecast"]),"currency":plan["cost"]["currency"]}));
    }
    Ok(
        json!({"study":sid,"kind":st["kind"],"cutoff":cutoff,"plan_digest":st["digest"],
        "evidence_class":plan.get("data_class").cloned().unwrap_or(json!("unknown")),
        "seals":st["seals"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v["record"].clone())).collect::<serde_json::Map<_, _>>()),
        "vintage_digest":digest(&V::Object(vintage.clone())),"vintage":vintage,
        "denominator":{"registered":plan["events"].as_array().map_or(0, |a| a.len()),"planned":rows.len()+quality.len(),
            "scored":final_count,"unresolved":unresolved,"delayed":delayed,
            "excluded":st["excluded"],"development":st["development"].as_array().map_or(0, |a| a.len()),
            "quality_excluded":quality},
        "arms":arms,"paired":primary,"comparisons":comparisons,"costs":costs,"verdict":v,
        "scenario":{"name":sc.name,"outcome_delay_s":sc.outcome_delay_s,"seal_delay_s":sc.seal_delay_s,
            "exclude_low_quality":sc.exclude_low_quality,"censor":sc.censor,"drop_best":sc.drop_best}}),
    )
}

fn ordering(sum: &V) -> &'static str {
    if nn(&sum["paired"]["families"]) == 0 {
        return "unknown";
    }
    match text(&sum["paired"]["sum_diff_bps2"])
        .parse::<i128>()
        .unwrap_or(0)
    {
        x if x < 0 => "challenger",
        0 => "tie",
        _ => "baseline",
    }
}

// Restatement links describe how a conclusion changed. They must survive
// an exact replay, even if additional, earlier cutoffs have since been scored.
fn same_evidence(stored: &V, computed: &V) -> bool {
    computed.as_object().is_some_and(|fields| {
        fields
            .iter()
            .all(|(key, value)| stored.get(key) == Some(value))
    })
}

// A report can describe an earlier information set faithfully while being
// unsuitable for a decision now. Include every recorded label's known time,
// including a first outcome that arrived after the last scored cutoff.
fn review_cutoff<'a>(s: &'a V, sid: &str, cutoff: &'a str) -> &'a str {
    s["learning"]["forecast"]["studies"][sid]["labels"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(_, ids)| ids.as_array().into_iter().flatten())
        .map(|id| text(&s["records"][text(id)]["body"]["known_at"]))
        .fold(cutoff, std::cmp::max)
}

/// Older workspaces may still point to a passing report whose inputs or
/// verdict no longer match the evidence. Never use that report for review.
pub(super) fn report_current(s: &V, sid: &str, rid: &str) -> bool {
    let reports = &s["learning"]["forecast"]["studies"][sid]["reports"];
    let Some((cutoff, newest)) = reports
        .as_object()
        .and_then(|m| m.iter().max_by_key(|(c, _)| *c))
    else {
        return false;
    };
    newest == rid
        && review_cutoff(s, sid, cutoff) == cutoff
        && compute(s, sid, cutoff, &Scenario::default())
            .is_ok_and(|computed| same_evidence(&s["records"][rid]["summary"], &computed))
}

/// Score at `cutoff`, keep the report immutable and content-addressed, and
/// link it to the earlier report whose label vintage it restates.
pub fn store(s: &mut V, sid: &str, cutoff: &str) -> R {
    let mut summary = compute(s, sid, cutoff, &Scenario::default())?;
    let st = study(s, sid)?.clone();
    let mut previous: Option<(String, String)> = None;
    for (c, r) in st["reports"].as_object().into_iter().flatten() {
        if c.as_str() > cutoff {
            continue;
        }
        let old = &s["records"][text(r)]["summary"];
        if c == cutoff {
            if same_evidence(old, &summary) {
                return Ok(json!({"study":sid,"report":r,"summary":old}));
            }
            // A corrected cutoff restates its own original, even when an
            // earlier report also contains a superseded label.
            previous = Some((c.clone(), text(r).to_owned()));
            break;
        }
        let restated = old["vintage"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(e, id)| {
                (id.is_null() && !summary["vintage"][e].is_null())
                    || (!id.is_null()
                        && summary["vintage"][e] != *id
                        && s["records"][text(id)]["body"]["status"].is_string()
                        && st["labels"][e].as_array().is_some_and(|h| {
                            h.iter().position(|x| x == id)
                                < h.iter().position(|x| *x == summary["vintage"][e])
                        }))
            });
        if restated && previous.as_ref().is_none_or(|(pc, _)| c > pc) {
            previous = Some((c.clone(), text(r).to_owned()));
        }
    }
    if let Some((_, rid)) = &previous {
        let old = &s["records"][rid]["summary"];
        let mut changed = vec![];
        for (e, id) in old["vintage"].as_object().into_iter().flatten() {
            if summary["vintage"][e] != *id {
                changed.push(json!(e));
            }
        }
        let mut arms = serde_json::Map::new();
        for arm in summary["arms"]
            .as_object()
            .map(|m| m.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            let before = &old["arms"][&arm]["brier"];
            let after = &summary["arms"][&arm]["brier"];
            let delta = match (Frac::parse(before), Frac::parse(after)) {
                (Some(b), Some(a)) => {
                    Frac::new(a.num * b.den as i128 - b.num * a.den as i128, a.den * b.den)
                        .map(|f| f.json())
                }
                _ => None,
            };
            arms.insert(arm, json!({"before":before,"after":after,"delta":delta}));
        }
        summary["restates"] = json!(rid);
        summary["impact"] = json!({"events_changed":changed,"arms":arms,
            "ordering_before":ordering(old),"ordering_after":ordering(&summary),
            "ordering_changed":ordering(old) != ordering(&summary),
            "verdict_before":old["verdict"]["verdict"],"verdict_after":summary["verdict"]["verdict"],
            "promote_changed":old["verdict"]["promote"] != summary["verdict"]["promote"]});
    } else {
        summary["restates"] = V::Null;
        summary["impact"] = V::Null;
    }
    let rid = format!(
        "freport-{}",
        digest(&json!({"study":sid,"cutoff":cutoff,"summary":summary}))
    );
    if s["records"][&rid].is_null() {
        s["records"][&rid] = json!({"schema":"bc.forecast-report/1","id":rid,"project":s["id"],"study":sid,
            "cutoff":cutoff,"summary":summary,"digest":digest(&summary),"seq":s["seq"],
            "recorded_at":crate::now(),"actor":s["actor"]});
        s["learning"]["reports"][&rid] =
            json!({"study":sid,"phase":"forecast","epoch":s["learning"]["epoch"]});
    }
    s["learning"]["forecast"]["studies"][sid]["reports"][cutoff] = json!(rid);
    // Persist every alias of the selected unit, including excluded siblings.
    let families: Set<_> = st["planned"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|id| text(&st["family"][text(id)]))
        .collect();
    for ev in st["plan"]["events"].as_array().into_iter().flatten() {
        if families.contains(text(&st["family"][text(&ev["id"])])) {
            for name in names(ev) {
                let slot = &mut s["learning"]["forecast"]["opened"][&name];
                if slot.is_null() {
                    *slot = json!(sid);
                }
            }
        }
    }
    let summary = s["records"][&rid]["summary"].clone();
    super::promotion::after_score(s, sid, &rid, &summary)?;
    Ok(json!({"study":sid,"report":rid,"summary":summary}))
}

impl Frac {
    pub fn parse(v: &V) -> Option<Self> {
        let (a, b) = text(&v["fraction"]).split_once('/')?;
        Self::new(a.parse().ok()?, b.parse().ok()?)
    }
}

pub fn scenario(v: &V) -> R<Scenario> {
    allowed(
        v,
        "name outcome_delay_s seal_delay_s quality censor drop_best cost",
    )?;
    let name = named(&v["name"])?.to_owned();
    let get = |k: &str| -> R<u64> {
        match v.get(k) {
            None => Ok(0),
            Some(x) => x
                .as_u64()
                .filter(|n| *n <= 31_536_000)
                .ok_or("INVALID_FIELD".into()),
        }
    };
    let censor = match v.get("censor").map(text) {
        None => None,
        Some(c @ ("worst" | "best")) => Some(c.to_owned()),
        _ => return Err("INVALID_FIELD".into()),
    };
    let mut cost = Map::new();
    for (k, x) in v["cost"].as_object().into_iter().flatten() {
        cost.insert(k.clone(), x.as_u64().ok_or("INVALID_FIELD")?);
    }
    Ok(Scenario {
        name,
        outcome_delay_s: get("outcome_delay_s")?,
        seal_delay_s: get("seal_delay_s")?,
        exclude_low_quality: match v.get("quality").map(text) {
            None => false,
            Some("exclude-low") => true,
            _ => return Err("INVALID_FIELD".into()),
        },
        censor,
        drop_best: get("drop_best")?,
        cost,
    })
}

/// Which conclusions survive cost, delay, quality, censoring and coverage
/// assumptions. Each scenario is scored from the same frozen inputs.
pub fn stress(s: &V, sid: &str, cutoff: &str, scenarios: &V) -> R {
    let list = scenarios.as_array().ok_or("INVALID_FIELD")?;
    if list.is_empty() || list.len() > 20 {
        return Err("INVALID_RANGE".into());
    }
    let base = compute(
        s,
        sid,
        cutoff,
        &Scenario {
            name: "as-registered".into(),
            ..Default::default()
        },
    )?;
    let plan = &study(s, sid)?["plan"];
    let value = plan["cost"]["value_bps2_per_minor"].as_u64();
    let row = |sum: &V, sc: &Scenario| -> V {
        let diff: i128 = text(&sum["paired"]["sum_diff_bps2"]).parse().unwrap_or(0);
        let extra = sum["costs"]["challenger"]["total_minor"]
            .as_u64()
            .unwrap_or(0) as i128
            - sum["costs"]["baseline"]["total_minor"]
                .as_u64()
                .unwrap_or(0) as i128;
        let worth = match value {
            None => json!("unknown"),
            Some(v) => json!(-diff >= extra * v as i128),
        };
        json!({"name":sc.name,"baseline":sum["arms"]["baseline"]["brier"],"challenger":sum["arms"]["challenger"]["brier"],
            "families":sum["paired"]["families"],"mean_diff":sum["paired"]["mean_diff"],"ordering":ordering(sum),
            "promote":sum["verdict"]["promote"],"verdict":sum["verdict"]["verdict"],"reason":sum["verdict"]["reason"],
            "extra_cost_minor":extra.to_string(),"worth_cost":worth,"unresolved":sum["denominator"]["unresolved"],
            "delayed":sum["denominator"]["delayed"]})
    };
    let base_row = row(
        &base,
        &Scenario {
            name: "as-registered".into(),
            ..Default::default()
        },
    );
    let mut table = vec![base_row.clone()];
    for v in list {
        let sc = scenario(v)?;
        let sum = compute(s, sid, cutoff, &sc)?;
        table.push(row(&sum, &sc));
    }
    let survives = |k: &str| table.iter().all(|r| r[k] == base_row[k]);
    Ok(json!({"study":sid,"cutoff":cutoff,"scenarios":table,
        "survives":{"ordering":survives("ordering"),"promote":survives("promote"),"verdict":survives("verdict"),
            "worth_cost":survives("worth_cost")},
        "base":{"ordering":base_row["ordering"],"verdict":base_row["verdict"]}}))
}

// ---------- misses ----------

pub fn classify(s: &mut V, m: &V) -> R {
    allowed(m, "study report event arm class note evidence settle")?;
    let sid = study_id(m)?;
    study(s, &sid)?;
    let rid = named(&m["report"])?;
    let report = &s["records"][rid];
    if report["schema"] != "bc.forecast-report/1" || report["study"] != sid.as_str() {
        return Err("UNKNOWN_RESOURCE".into());
    }
    let arm = text(&m["arm"]);
    let event = text(&m["event"]);
    let miss = report["summary"]["arms"][arm]["misses"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["event"] == event)
        .cloned()
        .ok_or("NOT_A_MISS")?;
    let class = text(&m["class"]);
    if !MISS_CLASSES.contains(&class) {
        return Err("INVALID_CLASS".into());
    }
    bounded_text(&m["settle"]).map_err(|_| "SETTLE_REQUIRED")?;
    if class == "unknown" || class == "preference" {
        bounded_text(&m["note"]).map_err(|_| "REASON_REQUIRED")?;
    }
    for e in m["evidence"].as_array().into_iter().flatten() {
        let id = named(e)?;
        if !super::known(s, id) {
            return Err("EVIDENCE_REQUIRED".into());
        }
    }
    let prior = s["learning"]["forecast"]["misses"][rid][arm][event].clone();
    let factual = matches!(
        class,
        "data-error" | "mapping" | "stale-input" | "rule" | "unavailable-evidence"
    );
    let route = if factual {
        "correction-review"
    } else if matches!(class, "rights" | "policy") {
        "owner-review-urgent"
    } else {
        "owner-review"
    };
    let id = save(
        s,
        "miss",
        json!({"study":sid,"report":rid,"event":event,"arm":arm,"class":class,"note":m.get("note"),
            "evidence":m.get("evidence"),"settle":m["settle"],"loss_bps2":miss["loss_bps2"],
            "classified_by":s["actor"],"previous":prior,"route":route,
            "rewrites_fact":false}),
    );
    let review = enqueue(s, &id, "miss", route, matches!(class, "rights" | "policy"));
    s["learning"]["forecast"]["misses"][rid][arm][event] = json!(id);
    Ok(json!({"miss":id,"review":review,"route":route,"previous":prior}))
}

// ---------- export and inspect ----------

pub fn export(s: &mut V, sid: &str) -> R {
    let index = &study(s, sid)?["reports"];
    if let Some((cutoff, rid)) = index
        .as_object()
        .and_then(|m| m.iter().max_by_key(|(c, _)| *c))
        && !report_current(s, sid, text(rid))
    {
        let cutoff = review_cutoff(s, sid, cutoff).to_owned();
        super::invalidate(s, "report-changed");
        store(s, sid, &cutoff)?;
    }
    let st = study(s, sid)?.clone();
    let rec = |id: &V| s["records"][text(id)].clone();
    let mut labels = serde_json::Map::new();
    for (e, h) in st["labels"].as_object().into_iter().flatten() {
        labels.insert(
            e.clone(),
            V::Array(h.as_array().into_iter().flatten().map(rec).collect()),
        );
    }
    // The cutoff index only tracks current reports. The immutable record
    // ledger also includes every original referenced by a restatement.
    let mut reports: Vec<V> = s["records"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, r)| r)
        .filter(|r| r["schema"] == "bc.forecast-report/1" && r["study"] == sid)
        .cloned()
        .collect();
    reports.sort_by_cached_key(|r| {
        (
            text(&r["cutoff"]).to_owned(),
            st["reports"][text(&r["cutoff"])] == r["id"],
            nn(&r["seq"]),
            text(&r["id"]).to_owned(),
        )
    });
    let seals: serde_json::Map<String, V> = st["seals"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), rec(&v["record"])))
        .collect();
    let misses: Vec<V> = s["learning"]["forecast"]["misses"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(_, arms)| {
            arms.as_object().into_iter().flatten().flat_map(|(_, ev)| {
                ev.as_object()
                    .into_iter()
                    .flatten()
                    .map(|(_, id)| id.clone())
            })
        })
        .map(|id| rec(&id))
        .filter(|m| m["body"]["study"] == sid)
        .collect();
    let decision = super::decision::forecast(s, sid, &reports);
    let body = json!({"schema":"bc.forecast-export/1","study":s["records"][sid],"seals":seals,"labels":labels,
        "reports":reports,"misses":misses,"decision":decision,"arithmetic":"integers in basis points; squared errors in bps²; means as reduced fractions",
        "recompute":"For each report: take vintage[event] label (final value 0/1) and the sealed forecast for that event; Brier = Σ(f − 10000·y)² / (n·10^8)."});
    let d = digest(&body);
    let id = format!("fexport-{d}");
    if s["records"][&id].is_null() {
        s["records"][&id] =
            json!({"schema":"bc.forecast-export/1","id":id,"body":body,"digest":d,"seq":s["seq"]});
    }
    Ok(json!({"study":sid,"export":{"record":id,"digest":d,"body":body}}))
}

pub fn inspect(s: &V, sid: &str) -> R {
    let st = study(s, sid)?;
    let labels: serde_json::Map<String, V> = st["labels"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), json!(v.as_array().map_or(0, |a| a.len()))))
        .collect();
    Ok(
        json!({"study":sid,"digest":st["digest"],"summary":{"kind":st["kind"],"parent":st["parent"],"planned":st["planned"],
        "excluded":st["excluded"],"development":st["development"],"seals":st["seals"],"labels":labels,"reports":st["reports"]}}),
    )
}

pub fn run(s: &mut V, a: &V) -> R {
    let phase = text(&a["phase"]);
    if phase == "register" {
        if !a["study"].is_object() {
            return Err("INVALID_FIELD".into());
        }
        return register(s, a);
    }
    let sid = study_id(a)?;
    match phase {
        "seal" => seal(s, a),
        "score" => store(s, &sid, date(&a["cutoff"])?),
        "stress" => stress(s, &sid, date(&a["cutoff"])?, &a["scenarios"]),
        "export" => export(s, &sid),
        "inspect" => inspect(s, &sid),
        _ => Err("INVALID_PHASE".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn microsecond_instants_compare_exactly() {
        let a = secs("2026-10-01T14:00:00.000000Z");
        let b = secs("2026-10-01T13:00:00.000001Z");
        assert_eq!(a - b, 3_599_999_999);
        assert_eq!(secs("1970-01-01T00:00:00.000000Z"), 0);
        assert_eq!(
            secs("2024-03-01T00:00:00.000000Z") - secs("2024-02-28T00:00:00.000000Z"),
            2 * 86_400_000_000
        );
    }

    #[test]
    fn opening_a_family_also_opens_excluded_and_indirect_aliases() {
        let study = json!({"plan":{"events":[
            {"id":"primary","family":"line"},
            {"id":"sibling","family":"line","related":["harbor"]}]},
            "planned":["primary"],"reports":{"2026":"r"}});
        let other = json!({"plan":{"events":[
            {"id":"bridge","family":"bus","related":["harbor","loop"]},
            {"id":"renamed","family":"rail","related":["loop"]},
            {"id":"fresh","family":"ferry"}]},
            "planned":["renamed"]});
        let state = json!({"records":{"r":{"seq":12}},"learning":{"forecast":{
            "opened":{"event:primary":"parent"},
            "studies":{"parent":study,"child":other}}}});
        assert!(!prior_exposure(&state, &other, 11));
        assert!(prior_exposure(&state, &other, 13));
        let (classes, exposed) = known_groups(&state, u64::MAX);
        assert!(exposed.contains(&classes["event:renamed"]));
        assert!(!exposed.contains(&classes["event:fresh"]));
        let v = verdict(
            &other,
            &json!({}),
            &json!({}),
            &json!({}),
            &["reused-holdout".into()],
        );
        assert_eq!(v["promote"], false);
        assert_eq!(v["reason"], "integrity failure");
    }
    #[test]
    fn last_seal_must_precede_both_resolution_and_the_first_known_outcome() {
        let mut st = json!({"plan":{"events":[{"id":"rail","family":"route","resolves":"10"}]},
            "family":{"rail":"route"},"planned":["rail"],"labels":{"rail":["l1","l2"]}});
        let state = json!({"records":{"l1":{"body":{"known_at":"07","status":"final"}},
            "l2":{"body":{"known_at":"11","status":"final"}}}});
        assert!(!time_leak(&state, &st, "06", "12"));
        assert!(time_leak(&state, &st, "07", "12"));
        st["labels"] = json!({});
        assert!(!time_leak(&state, &st, "09", "12"));
        assert!(time_leak(&state, &st, "10", "12"));
    }
}
