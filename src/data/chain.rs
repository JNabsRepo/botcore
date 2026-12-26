//! Evidence chain records (`bc.record/1`): one owner-local, append-only ledger
//! of revisions with supersession, vintages, lineage and purpose limits.
//!
//! The ledger lives in project state under `ledger` (keyed `<id>@<rev>`), so
//! it travels through the existing lake rows, manifests, snapshots, exports,
//! backups and storage migrations unchanged. Indexes are never stored: they
//! are rebuilt from the records on every read, including after a restore.
use super::*;
use std::collections::VecDeque;
mod team;
pub(crate) use team::append_team;

pub(crate) const SCHEMA: &str = "bc.record/1";
const FAMILIES: [&str; 7] = [
    "purpose",
    "sense",
    "interpret",
    "decide",
    "act",
    "learn",
    "govern",
];
const CLOCKS: [&str; 7] = [
    "event",
    "published",
    "effective",
    "received",
    "ingested",
    "known",
    "corrected",
];
const CLASSES: [&str; 5] = [
    "fictional",
    "public",
    "owner-private",
    "licensed",
    "restricted",
];
const REASONS: [&str; 6] = [
    "correction",
    "restatement",
    "late-report",
    "retraction",
    "owner-edit",
    // A host-made record's own state moved on (an effect intent delivered, a run resumed).
    "transition",
];
const PRODUCERS: [&str; 5] = ["adapter", "host", "person", "agent", "module"];
const TAGS: [&str; 4] = ["component", "release", "outcome", "error"];
const EXCLUSIONS: [&str; 8] = [
    "not_yet_known",
    "retracted",
    "omitted",
    "purpose",
    "actor",
    "expired",
    "withdrawn",
    "dependency_withdrawn",
];
const WITHDRAWAL: &str = "bc.withdrawal/1";
const INVALIDATION: &str = "bc.invalidation/1";
pub(crate) const DEFAULT_LIMIT: usize = 100;
pub(crate) const MAX_LIMIT: usize = 500;
const MAX_DEPTH: usize = 16;
const INVALID: &str = "INVALID_RECORD";
/// The practice clock counts minutes from this instant.
const PRACTICE_EPOCH_US: u64 = 1_767_225_600_000_000;

// ---------------------------------------------------------------- clocks

fn digits(s: &str, at: usize, len: usize) -> R<u64> {
    let part = s.get(at..at + len).ok_or("INVALID_TIME")?;
    need(part.bytes().all(|b| b.is_ascii_digit()), "INVALID_TIME")?;
    part.parse().map_err(|_| "INVALID_TIME".into())
}
fn leap(y: u64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}
/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days(y: u64, m: u64, d: u64) -> u64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
/// Normalise one clock. Input is `{"at": RFC 3339 with Z or ±HH:MM, "zone"?}`,
/// an already normalised `bc.time/1`, or `{"missing": reason}`. The original
/// local text, offset and zone name are kept. Core has no timezone database,
/// so a zone name is recorded and never used to guess an offset.
pub(crate) fn time(v: &Value) -> R {
    if let Some(reason) = v.get("missing") {
        let r = reason.as_str().ok_or("INVALID_TIME")?;
        need(
            !r.trim().is_empty() && r.len() <= 256 && v.as_object().is_some_and(|m| m.len() == 1),
            "INVALID_TIME",
        )?;
        return Ok(json!({"missing": r}));
    }
    let zone = match v.get("zone") {
        None | Some(Value::Null) => None,
        Some(z) => {
            let z = z.as_str().ok_or("INVALID_TIME")?;
            need(
                !z.is_empty()
                    && z.len() <= 64
                    && z.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b)),
                "INVALID_TIME",
            )?;
            Some(z)
        }
    };
    let text = if let Some(at) = v.get("at") {
        at.as_str().ok_or("INVALID_TIME")?.to_owned()
    } else {
        // Re-validate a stored value from its own local text and offset.
        let local = v["local"].as_str().ok_or("INVALID_TIME")?;
        let off = v["offset_minutes"].as_i64().ok_or("INVALID_TIME")?;
        let sign = if off < 0 { '-' } else { '+' };
        let a = off.unsigned_abs();
        let rebuilt = format!("{local}{sign}{:02}:{:02}", a / 60, a % 60);
        let out = time(&json!({"at": rebuilt, "zone": zone}))?;
        need(out == *v, "INVALID_TIME")?;
        return Ok(out);
    };
    // Date and time, then an optional fraction, then a mandatory offset.
    let s = text.as_str();
    need(s.is_ascii() && s.len() >= 16, "INVALID_TIME")?;
    let (y, mo, d) = (digits(s, 0, 4)?, digits(s, 5, 2)?, digits(s, 8, 2)?);
    need(
        &s[4..5] == "-" && &s[7..8] == "-" && &s[10..11] == "T",
        "INVALID_TIME",
    )?;
    let (h, mi) = (digits(s, 11, 2)?, digits(s, 14, 2)?);
    need(&s[13..14] == ":", "INVALID_TIME")?;
    let mut i = 16;
    let mut sec = 0;
    let mut micros = 0;
    let mut precision = "minute";
    if s.get(i..i + 1) == Some(":") {
        sec = digits(s, i + 1, 2)?;
        i += 3;
        precision = "second";
        if s.get(i..i + 1) == Some(".") {
            let start = i + 1;
            let mut end = start;
            while s.as_bytes().get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
            let frac = &s[start..end];
            need((1..=6).contains(&frac.len()), "INVALID_TIME")?;
            micros = format!("{frac:0<6}")
                .parse::<u64>()
                .map_err(|_| "INVALID_TIME")?;
            precision = match frac.len() {
                1..=3 => "millisecond",
                _ => "microsecond",
            };
            i = end;
        }
    }
    let local = &s[..i];
    let rest = &s[i..];
    let offset: i64 = match rest {
        "Z" => 0,
        "" => return Err("AMBIGUOUS_LOCAL_TIME".into()),
        o if o.len() == 6 && matches!(&o[..1], "+" | "-") && &o[3..4] == ":" => {
            let oh = digits(o, 1, 2)? as i64;
            let om = digits(o, 4, 2)? as i64;
            need(
                oh <= 18 && om < 60 && oh * 60 + om <= 18 * 60,
                "INVALID_TIME",
            )?;
            let total = oh * 60 + om;
            if &o[..1] == "-" { -total } else { total }
        }
        _ => return Err("INVALID_TIME".into()),
    };
    let month_days = [
        31,
        if leap(y) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    need(
        (1970..=9999).contains(&y)
            && (1..=12).contains(&mo)
            && d >= 1
            && d <= month_days[(mo - 1) as usize]
            && h < 24
            && mi < 60
            && sec < 60,
        "INVALID_TIME",
    )?;
    if matches!(zone, Some("UTC" | "Etc/UTC")) {
        need(offset == 0, "INCONSISTENT_OFFSET")?;
    }
    let local_us =
        ((days(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec) as i128) * 1_000_000 + micros as i128;
    let utc = local_us - offset as i128 * 60_000_000;
    need(utc >= 0, "INVALID_TIME")?;
    let mut out = json!({"utc": crate::stamp(utc as u64), "offset_minutes": offset, "local": local, "precision": precision});
    if let Some(z) = zone {
        out["zone"] = json!(z);
    }
    Ok(out)
}
fn utc(t: &Value) -> Option<&str> {
    t.get("utc").and_then(Value::as_str)
}
/// "Counts at or before" deadline semantics on UTC instants. An unknown
/// clock stays unknown: it never counts and never fails to count.
pub(crate) fn counts(event: &Value, deadline: &Value) -> R<bool> {
    let e = time(event)?;
    let at = time(&deadline["at"])?;
    let inclusive = deadline["inclusive"].as_bool().ok_or(INVALID)?;
    let (Some(e), Some(a)) = (utc(&e), utc(&at)) else {
        return Err("UNKNOWN_CLOCK".into());
    };
    Ok(if inclusive { e <= a } else { e < a })
}
fn practice_minute(m: u64) -> Value {
    let us = PRACTICE_EPOCH_US + m * 60_000_000;
    let stamp = crate::stamp(us);
    json!({"utc": stamp, "offset_minutes": 0, "local": &stamp[..16], "precision": "minute", "zone": "UTC"})
}

// ---------------------------------------------------------------- records

/// The lineage id: the original project across restore and local succession.
pub(crate) fn lineage(s: &Value) -> R<&str> {
    id(s.get("origin_project")
        .filter(|v| !v.is_null())
        .unwrap_or(&s["id"]))
}
fn reference(r: &Value) -> String {
    format!("{}@{}", r["id"].as_str().unwrap_or(""), n(&r["rev"]))
}
fn parse_ref(r: &str) -> R<(&str, u64)> {
    let (i, rev) = r.rsplit_once('@').ok_or(INVALID)?;
    need(valid(i), INVALID)?;
    let rev = rev.parse::<u64>().map_err(|_| INVALID)?;
    need(rev >= 1, INVALID)?;
    Ok((i, rev))
}
fn ledger(s: &Value) -> Option<&serde_json::Map<String, Value>> {
    s.get("ledger").and_then(Value::as_object)
}
fn opt_id(v: &Value) -> R<()> {
    if !v.is_null() {
        id(v).map_err(|_| INVALID)?;
    }
    Ok(())
}
fn ids(v: &Value) -> R<Vec<&str>> {
    v.as_array()
        .ok_or(INVALID)?
        .iter()
        .map(|x| id(x).map_err(|_| INVALID.into()))
        .collect()
}
/// Everything except the knowledge metadata that a retry may legitimately change.
fn content(r: &Value) -> String {
    let mut c = r.clone();
    if let Some(m) = c.as_object_mut() {
        m.remove("digest");
        m.remove("seq");
    }
    if let Some(t) = c["times"].as_object_mut() {
        for k in ["received", "ingested", "known"] {
            t.remove(k);
        }
    }
    digest(&c)
}
fn latest_rev(s: &Value, rid: &str) -> u64 {
    // Revisions start at one. normalise rejects gaps, and withdrawals
    // and redactions retain their earlier keys. Probe this id only.
    let Some(book) = ledger(s) else {
        return 0;
    };
    let present = |n| book.contains_key(&format!("{rid}@{n}"));
    let mut low = 0u64;
    let mut high = 1u64;
    while present(high) {
        low = high;
        high *= 2;
    }
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if present(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}
/// Validate and normalise a candidate revision against the current ledger.
/// Returns the record (without `seq` and `digest`) and review flags.
fn normalise(s: &Value, mut r: Value) -> R<(Value, Vec<&'static str>)> {
    let m = r.as_object_mut().ok_or(INVALID)?;
    m.remove("digest");
    m.remove("seq");
    m.remove("omitted");
    if let Some(x) = m.get("schema") {
        need(x == SCHEMA, "UNSUPPORTED_VERSION")?;
    }
    m.insert("schema".into(), json!(SCHEMA));
    let allowed = [
        "schema",
        "id",
        "rev",
        "family",
        "body_schema",
        "producer",
        "project",
        "parents",
        "run",
        "correlation",
        "tags",
        "subject",
        "times",
        "deadline",
        "classification",
        "policy",
        "rights",
        "supersedes",
        "reason",
        "tombstone",
        "dedupe",
        "body",
    ];
    need(m.keys().all(|k| allowed.contains(&k.as_str())), INVALID)?;
    m.entry("rev").or_insert(json!(1));
    m.entry("parents").or_insert(json!([]));
    m.entry("run").or_insert(Value::Null);
    m.entry("correlation").or_insert(Value::Null);
    m.entry("tags").or_insert(json!({}));
    m.entry("tombstone").or_insert(json!(false));
    let rid = id(&r["id"]).map_err(|_| INVALID)?.to_owned();
    need(
        r["project"].as_str() == Some(lineage(s)?),
        if r["project"].is_string() {
            "FOREIGN_PROJECT"
        } else {
            INVALID
        },
    )?;
    let rev = r["rev"].as_u64().filter(|v| *v >= 1).ok_or(INVALID)?;
    need(
        r["family"].as_str().is_some_and(|f| FAMILIES.contains(&f)),
        INVALID,
    )?;
    need(
        r["body_schema"].as_str().is_some_and(|b| {
            b.len() <= 96
                && b.split_once('/').is_some_and(|(name, v)| {
                    !name.is_empty()
                        && name
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
                        && !v.is_empty()
                        && v.bytes().all(|c| c.is_ascii_digit())
                })
        }),
        INVALID,
    )?;
    let p = &r["producer"];
    need(
        p.as_object().is_some_and(|o| o.len() == 3)
            && p["kind"].as_str().is_some_and(|k| PRODUCERS.contains(&k))
            && p["name"]
                .as_str()
                .is_some_and(|x| !x.is_empty() && x.len() <= 96)
            && p["version"]
                .as_str()
                .is_some_and(|x| !x.is_empty() && x.len() <= 32),
        INVALID,
    )?;
    opt_id(&r["run"])?;
    opt_id(&r["correlation"])?;
    let tags = r["tags"].as_object().ok_or(INVALID)?;
    for (k, v) in tags {
        need(TAGS.contains(&k.as_str()), INVALID)?;
        id(v).map_err(|_| INVALID)?;
    }
    if let Some(sub) = r.get("subject") {
        need(
            sub.as_str()
                .is_some_and(|x| !x.is_empty() && x.len() <= 256),
            INVALID,
        )?;
    }
    // Clocks.
    let times = r["times"].as_object().ok_or(INVALID)?.clone();
    let mut norm = serde_json::Map::new();
    for (k, v) in &times {
        need(CLOCKS.contains(&k.as_str()), INVALID)?;
        norm.insert(k.clone(), time(v)?);
    }
    need(
        norm.get("known").and_then(|t| utc(t)).is_some(),
        "KNOWLEDGE_TIME_REQUIRED",
    )?;
    let mut review = vec![];
    let clock = |k: &str| norm.get(k).and_then(|t| utc(t));
    if let (Some(p), Some(rc)) = (clock("published"), clock("received")) {
        if p > rc {
            review.push("PUBLISHED_AFTER_RECEIVED");
        }
    }
    if let (Some(rc), Some(k)) = (clock("received"), clock("known")) {
        need(rc <= k, "CLOCK_ORDER")?;
    }
    r["times"] = Value::Object(norm);
    if let Some(dl) = r.get("deadline").cloned() {
        need(
            dl.as_object().is_some_and(|o| o.len() == 2) && dl["inclusive"].is_boolean(),
            INVALID,
        )?;
        let at = time(&dl["at"])?;
        need(utc(&at).is_some(), INVALID)?;
        r["deadline"] = json!({"at": at, "inclusive": dl["inclusive"]});
    }
    let class = r["classification"].as_object().ok_or(INVALID)?;
    for (k, v) in class {
        need(
            k.starts_with('/') && v.as_str().is_some_and(|c| CLASSES.contains(&c)),
            INVALID,
        )?;
    }
    need(
        r["policy"]
            .as_str()
            .is_some_and(|x| !x.is_empty() && x.len() <= 96),
        INVALID,
    )?;
    let rights = &r["rights"];
    need(
        rights["ref"].as_str().is_some_and(|x| !x.is_empty())
            && rights["purposes"].as_array().is_some()
            && rights["transfer"].is_boolean()
            && rights["train"].is_boolean()
            && rights["sell"].is_boolean(),
        "RIGHTS_UNCLEAR",
    )?;
    ids(&rights["purposes"]).map_err(|_| "RIGHTS_UNCLEAR")?;
    if let Some(actors) = rights.get("actors") {
        ids(actors).map_err(|_| "RIGHTS_UNCLEAR")?;
    }
    if let Some(e) = rights.get("expires").filter(|e| !e.is_null()) {
        need(
            e.as_str().is_some_and(crate::registry::valid_time),
            "RIGHTS_UNCLEAR",
        )?;
    }
    if let Some(d) = r.get("dedupe") {
        need(
            d.as_object().is_some_and(|o| o.len() == 3)
                && ["scope", "operation", "source_revision"].iter().all(|k| {
                    d[*k]
                        .as_str()
                        .is_some_and(|x| !x.is_empty() && x.len() <= 256)
                }),
            INVALID,
        )?;
    }
    need(
        r["body"].is_object() && r["tombstone"].is_boolean(),
        INVALID,
    )?;
    // Parents must already be in this ledger (a lawful omission stub counts).
    let book = ledger(s);
    for p in r["parents"].as_array().ok_or(INVALID)? {
        let p = p.as_str().ok_or(INVALID)?;
        parse_ref(p)?;
        need(book.is_some_and(|b| b.contains_key(p)), "MISSING_PARENT")?;
    }
    // Supersession.
    let latest = latest_rev(s, &rid);
    match (r.get("supersedes"), rev) {
        (None, 1) => need(r.get("reason").is_none(), INVALID)?,
        (None, _) => return Err("SUPERSESSION_REQUIRED".into()),
        (Some(sup), _) => {
            let sup = sup.as_str().ok_or(INVALID)?;
            let (sid, srev) = parse_ref(sup)?;
            need(
                r["reason"].as_str().is_some_and(|x| REASONS.contains(&x)),
                INVALID,
            )?;
            if rev > 1 {
                need(sid == rid && srev == rev - 1, "SUPERSESSION_MISMATCH")?;
            } else {
                // Another id with the same logical subject.
                let old = book.and_then(|b| b.get(sup)).ok_or("MISSING_PARENT")?;
                need(
                    sid != rid
                        && r.get("subject").is_some()
                        && old.get("subject") == r.get("subject"),
                    "SUPERSESSION_MISMATCH",
                )?;
            }
        }
    }
    if rev > latest + 1 {
        return Err("REVISION_GAP".into());
    }
    if r["tombstone"] == true {
        need(
            r["reason"] == "retraction" && r["body"] == json!({}) && r.get("supersedes").is_some(),
            INVALID,
        )?;
    }
    Ok((r, review))
}
fn quarantine(s: &mut Value, r: Value, reason: &str) -> R {
    let d = digest(&r);
    let seq = s["seq"].clone();
    if !s["ledger_quarantine"].is_object() {
        s["ledger_quarantine"] = json!({});
    }
    let q = &mut s["ledger_quarantine"];
    if q.get(&d).is_none() {
        q[&d] = json!({"record": r, "reason": reason, "first_seen_seq": seq});
    }
    Ok(json!({"disposition":"conflict","reason":reason,"quarantine":d}))
}
fn insert(s: &mut Value, mut r: Value, seq: u64, review: Vec<&str>) -> R {
    r["seq"] = json!(seq);
    let d = digest(&r);
    r["digest"] = json!(d);
    let key = reference(&r);
    if !s["ledger"].is_object() {
        s["ledger"] = json!({});
    }
    s["ledger"][&key] = r;
    let mut out = json!({"disposition":"appended","ref":key,"digest":d,"seq":seq});
    if !review.is_empty() {
        out["review"] = json!(review);
    }
    Ok(out)
}
fn place(s: &mut Value, r: Value, seq: u64) -> R {
    let (r, review) = normalise(s, r)?;
    let key = reference(&r);
    let c = content(&r);
    // Same id and revision already present.
    if let Some(old) = ledger(s).and_then(|b| b.get(&key)) {
        if content(old) == c {
            return Ok(json!({"disposition":"duplicate","ref":key,"digest":old["digest"]}));
        }
        return quarantine(s, r, "CONFLICTING_REVISION");
    }
    if n(&r["rev"]) <= latest_rev(s, id(&r["id"])?) {
        return quarantine(s, r, "CONFLICTING_REVISION");
    }
    // Authorized retry: same scope, operation and stable source revision.
    if let Some(dk) = r.get("dedupe") {
        if let Some(old) = ledger(s)
            .into_iter()
            .flat_map(|b| b.values())
            .find(|o| o.get("dedupe") == Some(dk))
        {
            if content(old) == c {
                return Ok(
                    json!({"disposition":"duplicate","ref":reference(old),"digest":old["digest"]}),
                );
            }
            return quarantine(s, r, "DEDUPE_KEY_CONFLICT");
        }
    }
    insert(s, r, seq, review)
}
/// Append one revision at the current commit sequence. Conflicts are
/// quarantined, never written over. Identical retries are duplicates.
pub(crate) fn append(s: &mut Value, r: Value) -> R {
    let seq = n(&s["seq"]).max(1);
    place(s, r, seq)
}
/// The latest revision of an id, cloned.
pub(crate) fn record_ref(s: &Value, rid: &str) -> R {
    let rev = latest_rev(s, rid);
    need(rev > 0, "NOT_FOUND")?;
    Ok(s["ledger"][format!("{rid}@{rev}")].clone())
}
/// Record that a copy (export, backup, sync) contains everything through `through`.
pub(crate) fn note_copy(s: &mut Value, kind: &str, name: &str, through: u64) -> R<()> {
    need(valid(kind) && valid(name), INVALID)?;
    if !s["ledger_copies"].is_object() {
        s["ledger_copies"] = json!({});
    }
    s["ledger_copies"][name] = json!({"kind": kind, "through": through, "at": now()});
    Ok(())
}

// ---------------------------------------------------------------- index

struct Index<'a> {
    by_ref: BTreeMap<&'a str, &'a Value>,
    revisions: BTreeMap<&'a str, Vec<&'a Value>>,
    children: BTreeMap<&'a str, BTreeSet<&'a str>>,
    superseded_by: BTreeMap<&'a str, BTreeSet<&'a str>>,
    withdrawals: BTreeMap<&'a str, Vec<&'a Value>>,
    invalidations: BTreeMap<&'a str, Vec<&'a str>>,
}
fn governance(r: &Value) -> bool {
    matches!(r["body_schema"].as_str(), Some(WITHDRAWAL | INVALIDATION))
}
impl<'a> Index<'a> {
    fn build(s: &'a Value) -> Self {
        let mut ix = Index {
            by_ref: BTreeMap::new(),
            revisions: BTreeMap::new(),
            children: BTreeMap::new(),
            superseded_by: BTreeMap::new(),
            withdrawals: BTreeMap::new(),
            invalidations: BTreeMap::new(),
        };
        for (k, r) in ledger(s).into_iter().flatten() {
            ix.by_ref.insert(k.as_str(), r);
            if let Some(i) = r["id"].as_str() {
                ix.revisions.entry(i).or_default().push(r);
            }
            if let Some(sup) = r["supersedes"].as_str() {
                ix.superseded_by.entry(sup).or_default().insert(k.as_str());
            }
            if r["body_schema"] == WITHDRAWAL {
                if let Some(t) = r["body"]["target"].as_str() {
                    ix.withdrawals.entry(t).or_default().push(r);
                }
            } else if r["body_schema"] == INVALIDATION {
                if let Some(t) = r["body"]["target"].as_str() {
                    ix.invalidations.entry(t).or_default().push(k.as_str());
                }
            }
            if governance(r) {
                continue;
            }
            for p in r["parents"].as_array().into_iter().flatten() {
                if let Some(p) = p.as_str() {
                    ix.children.entry(p).or_default().insert(k.as_str());
                }
            }
        }
        for v in ix.revisions.values_mut() {
            v.sort_by_key(|r| n(&r["rev"]));
        }
        ix
    }
    fn refs_of(&self, r: &str) -> Vec<&'a str> {
        if r.contains('@') {
            self.by_ref
                .get_key_value(r)
                .map(|(k, _)| *k)
                .into_iter()
                .collect()
        } else {
            self.revisions
                .get(r)
                .into_iter()
                .flatten()
                .filter_map(|x| {
                    self.by_ref
                        .get_key_value(reference(x).as_str())
                        .map(|(k, _)| *k)
                })
                .collect()
        }
    }
    /// Breadth-first dependants, depth-bounded, deterministic.
    fn dependants(&self, start: &[&'a str]) -> Vec<(&'a str, usize, &'a str)> {
        let mut seen = BTreeSet::new();
        let mut out = vec![];
        let mut q: VecDeque<(&str, usize)> = start.iter().map(|s| (*s, 0)).collect();
        for s in start {
            seen.insert(*s);
        }
        while let Some((at, depth)) = q.pop_front() {
            if depth >= MAX_DEPTH {
                continue;
            }
            for c in self.children.get(at).into_iter().flatten() {
                if seen.insert(*c) {
                    out.push((*c, depth + 1, at));
                    q.push_back((*c, depth + 1));
                }
            }
        }
        out.sort_by(|a, b| (a.1, a.0).cmp(&(b.1, b.0)));
        out
    }
    fn ancestors(&self, r: &'a str) -> BTreeSet<&'a str> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![(r, 0)];
        while let Some((at, depth)) = stack.pop() {
            if depth >= MAX_DEPTH {
                continue;
            }
            for p in self
                .by_ref
                .get(at)
                .and_then(|x| x["parents"].as_array())
                .into_iter()
                .flatten()
            {
                if let Some((k, _)) = p.as_str().and_then(|p| self.by_ref.get_key_value(p)) {
                    if seen.insert(*k) {
                        stack.push((*k, depth + 1));
                    }
                }
            }
        }
        seen
    }
    /// May this revision serve `purpose` now? Its rights must allow it, and
    /// neither it nor anything it was built from may be withdrawn for it.
    fn usable(&self, r: &Value, purpose: &str) -> bool {
        let key = reference(r);
        let Some((k, _)) = self.by_ref.get_key_value(key.as_str()) else {
            return false;
        };
        purpose_ok(r, purpose)
            && !self.withdrawn(r["id"].as_str().unwrap_or(""), purpose)
            && !self.ancestors(k).iter().any(|a| {
                self.by_ref
                    .get(a)
                    .and_then(|x| x["id"].as_str())
                    .is_some_and(|i| self.withdrawn(i, purpose))
            })
    }
    /// Withdrawn for this purpose, by id. `*` withdraws every use.
    fn withdrawn(&self, rid: &str, purpose: &str) -> bool {
        self.withdrawals.get(rid).into_iter().flatten().any(|w| {
            w["body"]["purposes"]
                .as_array()
                .is_some_and(|p| p.iter().any(|x| x == purpose || x == "*"))
        })
    }
}
/// A deterministic digest of every index the ledger implies.
pub(crate) fn index_digest(s: &Value) -> R<String> {
    let ix = Index::build(s);
    let mut dims = BTreeMap::<String, BTreeSet<&str>>::new();
    for (k, r) in &ix.by_ref {
        for t in TAGS {
            if let Some(v) = r["tags"][t].as_str() {
                dims.entry(format!("{t}:{v}")).or_default().insert(k);
            }
        }
        for t in ["run", "correlation", "subject"] {
            if let Some(v) = r[t].as_str() {
                dims.entry(format!("{t}:{v}")).or_default().insert(k);
            }
        }
    }
    let revs: BTreeMap<_, Vec<String>> = ix
        .revisions
        .iter()
        .map(|(k, v)| (*k, v.iter().map(|r| reference(r)).collect()))
        .collect();
    let w: BTreeMap<_, Vec<String>> = ix
        .withdrawals
        .iter()
        .map(|(k, v)| (*k, v.iter().map(|r| reference(r)).collect()))
        .collect();
    Ok(digest(
        &json!({"schema":"bc.ledger-index/1","children":ix.children,"revisions":revs,
        "superseded_by":ix.superseded_by,"withdrawals":w,"invalidations":ix.invalidations,"dimensions":dims}),
    ))
}

// ---------------------------------------------------------------- withdrawal

/// Withdraw one record (all revisions) from the listed purposes. Appends a
/// durable `bc.withdrawal/1` and one `bc.invalidation/1` per dependant, so
/// the propagation survives backup and replay. Nothing is rewritten.
pub(crate) fn withdraw(s: &mut Value, a: &Value) -> R {
    let target = id(&a["target"])?.to_owned();
    let purposes = ids(&a["purposes"]).map_err(|_| "INVALID_SCOPE")?;
    need(!purposes.is_empty(), "INVALID_SCOPE")?;
    let purposes: Vec<String> = purposes.into_iter().map(String::from).collect();
    let reason = a["reason"]
        .as_str()
        .filter(|r| !r.is_empty() && r.len() <= 256)
        .ok_or(INVALID)?;
    let latest = record_ref(s, &target)?;
    let project = lineage(s)?.to_owned();
    let seq = n(&s["seq"]).max(1);
    let known = a.get("at").cloned().unwrap_or_else(|| json!({"at": now()}));
    let ordinal = {
        let ix = Index::build(s);
        ix.withdrawals.get(target.as_str()).map_or(0, Vec::len) + 1
    };
    let wid = format!("wd-{target}-{ordinal}");
    need(valid(&wid), INVALID)?;
    let gov = |rid: &str, schema: &str, body: Value| {
        json!({"id":rid,"family":"govern","body_schema":schema,"project":project,
            "producer":{"kind":"host","name":"core.ledger","version":"1"},
            "times":{"known":known},"classification":{"/":"owner-private"},"policy":"owner-control/1",
            "rights":{"ref":"owner","purposes":["governance"],"transfer":true,"train":false,"sell":false},
            "body":body})
    };
    let wd = place(
        s,
        gov(
            &wid,
            WITHDRAWAL,
            json!({"target":target,"purposes":purposes,"reason":reason,"latest":reference(&latest)}),
        ),
        seq,
    )?;
    need(wd["disposition"] == "appended", "CONFLICT")?;
    let (dependants, copies, min_seq) = {
        let ix = Index::build(s);
        let start = ix.refs_of(&target);
        let min_seq = start
            .iter()
            .filter_map(|r| ix.by_ref.get(r))
            .map(|r| n(&r["seq"]))
            .min()
            .unwrap_or(0);
        let deps: Vec<(String, String)> = ix
            .dependants(&start)
            .into_iter()
            .map(|(r, _, _)| {
                (
                    r.to_owned(),
                    ix.by_ref[r]["family"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect();
        let copies: Vec<Value> = s["ledger_copies"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, c)| n(&c["through"]) >= min_seq)
            .map(|(k, c)| json!({"name":k,"kind":c["kind"],"through":c["through"],"independent":true}))
            .collect();
        (deps, copies, min_seq)
    };
    let mut invalidated = vec![];
    let mut retracted = vec![];
    for (i, (dep, family)) in dependants.iter().enumerate() {
        let iid = format!("inv-{}-{ordinal}-{}", target, i + 1);
        let iid = if valid(&iid) {
            iid
        } else {
            format!("inv-{}", &digest(&json!([wid, dep]))[..40])
        };
        place(
            s,
            gov(
                &iid,
                INVALIDATION,
                json!({"target":dep,"cause":wd["ref"],"kind":"dependency_withdrawn","purposes":purposes}),
            ),
            seq,
        )?;
        invalidated.push(dep.clone());
        if matches!(family.as_str(), "interpret" | "decide" | "learn") {
            retracted.push(dep.clone());
        }
    }
    let lake = purposes.iter().any(|p| p == "transfer" || p == "*");
    Ok(
        json!({"withdrawal":wd["ref"],"target":target,"purposes":purposes,"invalidated":invalidated,
        "retracted_projections":retracted,"remaining_copies":copies,"first_seq":min_seq,
        "next_snapshot_omits":lake,
        "limits":["Copies made outside this project cannot be discovered. Their holders must be told separately.",
                  "Required service records are kept separately and are not deleted by a withdrawal."]}),
    )
}

/// Lawful omission for export: the stub keeps identity, digest and
/// knowledge time so the chain still verifies, without the body.
pub(super) fn omit_for_export(v: &Value) -> R<Option<(Value, Vec<String>)>> {
    let Some(book) = v.as_object() else {
        return Ok(None);
    };
    let wrapper = json!({"id":"_","ledger":v});
    let ix = Index::build(&wrapper);
    let mut out = serde_json::Map::new();
    let mut losses = vec![];
    let mut changed = false;
    for (k, r) in book {
        let rid = r["id"].as_str().unwrap_or("");
        let reason = if let Some(o) = r.get("omitted") {
            // An inherited omission is declared again: every copy says what it lacks.
            let loss = format!("{}-{rid}", o["reason"].as_str().unwrap_or("omitted"));
            if !losses.contains(&loss) {
                losses.push(loss);
            }
            None
        } else if ix.withdrawn(rid, "transfer") || r["rights"]["transfer"] == false {
            Some("no-transfer")
        } else if ix.withdrawn(rid, "*") {
            Some("withdrawn")
        } else {
            None
        };
        if let Some(reason) = reason {
            let mut stub = json!({"schema":SCHEMA,"id":r["id"],"rev":r["rev"],"family":r["family"],
                "body_schema":r["body_schema"],"project":r["project"],"seq":r["seq"],"digest":r["digest"],
                "parents":r["parents"],"times":{"known":r["times"]["known"]},"omitted":{"reason":reason}});
            if let Some(sup) = r.get("supersedes") {
                stub["supersedes"] = sup.clone();
            }
            out.insert(k.clone(), stub);
            let loss = format!("{reason}-{rid}");
            if !losses.contains(&loss) {
                losses.push(loss);
            }
            changed = true;
        } else {
            out.insert(k.clone(), r.clone());
        }
    }
    Ok((changed || !losses.is_empty()).then(|| (Value::Object(out), losses)))
}

// ---------------------------------------------------------------- queries

fn limit(q: &Value) -> R<(usize, usize)> {
    let l = match q.get("limit") {
        None | Some(Value::Null) => DEFAULT_LIMIT,
        Some(v) => v.as_u64().ok_or("LIMIT")? as usize,
    };
    need((1..=MAX_LIMIT).contains(&l), "LIMIT")?;
    let start = match q.get("next") {
        None | Some(Value::Null) => 0,
        Some(v) => v
            .as_str()
            .and_then(|x| x.strip_prefix("o:"))
            .and_then(|x| x.parse::<usize>().ok())
            .ok_or("CURSOR_INVALID")?,
    };
    Ok((l, start))
}
fn page(items: Vec<Value>, q: &Value, out: &mut Value, field: &str) -> R<()> {
    let (l, start) = limit(q)?;
    need(start <= items.len(), "CURSOR_INVALID")?;
    let end = (start + l).min(items.len());
    out["total"] = json!(items.len());
    out["truncated"] = json!(end < items.len());
    if end < items.len() {
        out["next"] = json!(format!("o:{end}"));
    }
    out[field] = Value::Array(items[start..end].to_vec());
    Ok(())
}
fn cutoff(q: &Value, key: &str) -> R<String> {
    let c = q[key].as_str().ok_or("INVALID_CUTOFF")?;
    if crate::registry::valid_time(c) {
        return Ok(c.to_owned());
    }
    let t = time(&json!({"at": c}))?;
    Ok(utc(&t).ok_or("INVALID_CUTOFF")?.to_owned())
}
fn known(r: &Value) -> &str {
    r["times"]["known"]["utc"].as_str().unwrap_or("")
}
fn scope(s: &Value, q: &Value) -> R<()> {
    if let Some(p) = q.get("project") {
        need(p.as_str() == Some(lineage(s)?), "FOREIGN_PROJECT")?;
    }
    Ok(())
}
fn visible_to(r: &Value, actor: &str) -> bool {
    r["rights"]
        .get("actors")
        .and_then(Value::as_array)
        .is_none_or(|a| a.iter().any(|x| x == actor))
}
fn purpose_ok(r: &Value, purpose: &str) -> bool {
    r["rights"]["purposes"]
        .as_array()
        .is_some_and(|p| p.iter().any(|x| x == purpose || x == "*"))
}
fn expired(r: &Value, at: &str) -> bool {
    r["rights"]["expires"].as_str().is_some_and(|e| e <= at)
}
fn summary(r: &Value) -> Value {
    json!({"ref":reference(r),"id":r["id"],"rev":r["rev"],"family":r["family"],"body_schema":r["body_schema"],
        "seq":r["seq"],"known":r["times"]["known"]["utc"],"digest":r["digest"]})
}
/// Bounded, read-only questions over the ledger. Indexes are rebuilt here.
pub(crate) fn query(s: &Value, q: &Value) -> R {
    scope(s, q)?;
    let ix = Index::build(s);
    let kind = q["kind"].as_str().ok_or("INVALID_QUERY")?;
    let mut out = json!({"kind": kind, "schema": "bc.ledger-answer/1"});
    match kind {
        "as_of" => {
            let actor = id(&q["actor"])?;
            let purpose = id(&q["purpose"])?;
            need(q.get("project").is_some(), "INVALID_QUERY")?;
            let at = cutoff(q, "cutoff")?;
            let through = q
                .get("through_seq")
                .map(|v| v.as_u64().ok_or("INVALID_QUERY"))
                .transpose()?;
            let today = now();
            let mut excluded = json!({});
            for k in EXCLUSIONS {
                excluded[k] = json!(0);
            }
            let mut bump = |k: &str| excluded[k] = json!(n(&excluded[k]) + 1);
            let mut records = vec![];
            let mut omitted = vec![];
            // Present-day restrictions that apply to the whole view.
            let blocked_ids: BTreeSet<&str> = ix
                .revisions
                .keys()
                .copied()
                .filter(|i| ix.withdrawn(i, purpose))
                .collect();
            for (rid, revs) in &ix.revisions {
                let pick = revs
                    .iter()
                    .rev()
                    .find(|r| known(r) <= at.as_str() && through.is_none_or(|t| n(&r["seq"]) <= t));
                let Some(r) = pick else {
                    bump("not_yet_known");
                    continue;
                };
                if governance(r) && purpose != "governance" {
                    // Governance records answer only governance questions.
                    bump("purpose");
                    continue;
                }
                if r["tombstone"] == true {
                    bump("retracted");
                    continue;
                }
                if r.get("omitted").is_some() {
                    bump("omitted");
                    omitted.push(json!({"ref":reference(r),"reason":r["omitted"]["reason"]}));
                    continue;
                }
                if !visible_to(r, actor) {
                    bump("actor");
                    continue;
                }
                // An owner's withdrawal is reported before any standing limit.
                if blocked_ids.contains(rid) {
                    bump("withdrawn");
                    continue;
                }
                let key = reference(r);
                let anc = ix.ancestors(
                    ix.by_ref
                        .get_key_value(key.as_str())
                        .map(|(k, _)| *k)
                        .unwrap_or(""),
                );
                if anc.iter().any(|a| {
                    ix.by_ref
                        .get(a)
                        .and_then(|x| x["id"].as_str())
                        .is_some_and(|i| blocked_ids.contains(i))
                }) {
                    bump("dependency_withdrawn");
                    continue;
                }
                if !purpose_ok(r, purpose) {
                    bump("purpose");
                    continue;
                }
                if expired(r, &today) {
                    bump("expired");
                    continue;
                }
                let mut view = (*r).clone();
                let later: Vec<&str> = ix
                    .superseded_by
                    .get(key.as_str())
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|x| ix.by_ref.get(x).is_some_and(|y| known(y) <= at.as_str()))
                    .collect();
                if !later.is_empty() {
                    view["_view"]["superseded_by"] = json!(later);
                }
                let retracted: Vec<&str> = anc
                    .iter()
                    .copied()
                    .filter(|a| {
                        ix.by_ref
                            .get(a)
                            .and_then(|x| x["id"].as_str())
                            .is_some_and(|i| {
                                ix.revisions[i]
                                    .iter()
                                    .any(|y| y["tombstone"] == true && known(y) <= at.as_str())
                            })
                    })
                    .collect();
                if !retracted.is_empty() {
                    view["_view"]["basis_retracted"] = json!(retracted);
                }
                records.push(view);
            }
            records.sort_by(|a, b| (n(&a["seq"]), reference(a)).cmp(&(n(&b["seq"]), reference(b))));
            out["actor"] = json!(actor);
            out["purpose"] = json!(purpose);
            out["cutoff"] = json!(at);
            if let Some(t) = through {
                out["through_seq"] = json!(t);
            }
            out["excluded"] = excluded;
            out["omitted"] = json!(omitted);
            page(records, q, &mut out, "records")?;
        }
        "known_at" => {
            let rid = id(&q["id"])?;
            let at = cutoff(q, "at")?;
            let revs = ix.revisions.get(rid).ok_or("NOT_FOUND")?;
            let r = revs
                .iter()
                .rev()
                .find(|r| known(r) <= at.as_str())
                .ok_or("NOT_YET_KNOWN")?;
            if let Some(p) = q.get("purpose") {
                let p = id(p)?;
                need(r.get("omitted").is_some() || ix.usable(r, p), "RIGHTS_HELD")?;
            }
            out["at"] = json!(at);
            out["record"] = (*r).clone();
            out["later_revisions"] = json!(
                revs.iter()
                    .filter(|x| n(&x["rev"]) > n(&r["rev"]))
                    .map(|x| reference(x))
                    .collect::<Vec<_>>()
            );
        }
        "deadline" => {
            // Does an event at `at` count under the deadline known at `cutoff`?
            let rid = id(&q["id"])?;
            let at = cutoff(q, "at")?;
            let by = cutoff(q, "cutoff")?;
            let revs = ix.revisions.get(rid).ok_or("NOT_FOUND")?;
            let r = revs
                .iter()
                .rev()
                .find(|r| known(r) <= by.as_str())
                .ok_or("NOT_YET_KNOWN")?;
            if let Some(p) = q.get("purpose") {
                let p = id(p)?;
                need(ix.usable(r, p), "RIGHTS_HELD")?;
            }
            need(
                r.get("omitted").is_none() && r["tombstone"] != true,
                "RIGHTS_HELD",
            )?;
            let dl = r.get("deadline").ok_or("NO_DEADLINE")?;
            out["ref"] = json!(reference(r));
            out["deadline"] = dl.clone();
            out["event"] = json!(at);
            out["cutoff"] = json!(by);
            out["counts"] = json!(counts(&json!({"at": at}), dl)?);
            out["later_revisions"] = json!(
                revs.iter()
                    .filter(|x| n(&x["rev"]) > n(&r["rev"]))
                    .map(|x| reference(x))
                    .collect::<Vec<_>>()
            );
        }
        "index" => {
            out["index_digest"] = json!(index_digest(s)?);
            out["record_count"] = json!(ix.by_ref.len());
            out["id_count"] = json!(ix.revisions.len());
            out["quarantined"] = json!(s["ledger_quarantine"].as_object().map_or(0, |q| q.len()));
            out["withdrawal_records"] = json!(ix.withdrawals.values().map(Vec::len).sum::<usize>());
            out["invalidation_records"] =
                json!(ix.invalidations.values().map(Vec::len).sum::<usize>());
        }
        "vintages" => {
            let rid = id(&q["id"])?;
            let revs = ix.revisions.get(rid).ok_or("NOT_FOUND")?;
            out["id"] = json!(rid);
            out["vintages"] = json!(revs.iter().map(|r| json!({"ref":reference(r),"rev":r["rev"],"known":r["times"]["known"]["utc"],
                "seq":r["seq"],"digest":r["digest"],"reason":r["reason"],"tombstone":r["tombstone"],"omitted":r.get("omitted").is_some()})).collect::<Vec<_>>());
        }
        "previous" => {
            let rid = id(&q["id"])?;
            let rev = q["rev"].as_u64().ok_or("INVALID_QUERY")?;
            let cur = ix
                .by_ref
                .get(format!("{rid}@{rev}").as_str())
                .ok_or("NOT_FOUND")?;
            let prev = cur["supersedes"].as_str().ok_or("NO_PREVIOUS")?;
            out["record"] = (*ix.by_ref.get(prev).ok_or("NOT_FOUND")?).clone();
            out["relation"] = json!(if rev > 1 { "revision" } else { "superseded" });
        }
        "why" => {
            let rid = id(&q["id"])?;
            let revs = ix.revisions.get(rid).ok_or("NOT_FOUND")?;
            let mut changes = vec![];
            for w in revs.windows(2) {
                let (a, b) = (w[0], w[1]);
                let mut changed = vec![];
                for f in [
                    "body",
                    "parents",
                    "rights",
                    "tags",
                    "classification",
                    "policy",
                    "subject",
                    "deadline",
                    "family",
                    "body_schema",
                ] {
                    diff(&format!("/{f}"), &a[f], &b[f], &mut changed);
                }
                changes.push(json!({"from":reference(a),"to":reference(b),"reason":b["reason"],"producer":b["producer"],
                    "known":b["times"]["known"]["utc"],"tombstone":b["tombstone"],"changed":changed}));
            }
            out["id"] = json!(rid);
            out["revisions"] = json!(revs.iter().map(|r| summary(r)).collect::<Vec<_>>());
            out["changes"] = json!(changes);
            if let Some(p) = revs[0].get("supersedes").filter(|p| p.is_string()) {
                out["supersedes"] = p.clone();
            }
            let by: BTreeSet<&str> = revs
                .iter()
                .flat_map(|r| {
                    ix.superseded_by
                        .get(reference(r).as_str())
                        .into_iter()
                        .flatten()
                        .copied()
                })
                .filter(|x| !x.starts_with(&format!("{rid}@")))
                .collect();
            out["superseded_by"] = json!(by);
        }
        "children" | "used_by" | "affected" => {
            let r = q["ref"].as_str().ok_or("INVALID_QUERY")?;
            let start = ix.refs_of(r);
            need(!start.is_empty(), "NOT_FOUND")?;
            let deps: Vec<_> = if kind == "children" {
                let mut d: Vec<_> = start
                    .iter()
                    .flat_map(|s| {
                        ix.children
                            .get(s)
                            .into_iter()
                            .flatten()
                            .map(move |c| (*c, 1usize, *s))
                    })
                    .collect();
                d.sort_by(|a, b| {
                    (n(&ix.by_ref[a.0]["seq"]), a.0).cmp(&(n(&ix.by_ref[b.0]["seq"]), b.0))
                });
                d.dedup_by(|a, b| a.0 == b.0);
                d
            } else {
                ix.dependants(&start)
            };
            if kind == "affected" {
                let mut fam = BTreeMap::<&str, Vec<&str>>::new();
                let mut releases = BTreeSet::new();
                let mut components = BTreeSet::new();
                let mut invalid = BTreeSet::new();
                let mut stale = vec![];
                for (d, _, _) in &deps {
                    let x = ix.by_ref[d];
                    fam.entry(x["family"].as_str().unwrap_or(""))
                        .or_default()
                        .push(d);
                    if let Some(v) = x["tags"]["release"].as_str() {
                        releases.insert(v);
                    }
                    if let Some(v) = x["tags"]["component"].as_str() {
                        components.insert(v);
                    }
                    for i in ix.invalidations.get(d).into_iter().flatten() {
                        invalid.insert(*i);
                    }
                    // A dependant whose direct basis has since been revised or superseded.
                    let outdated = x["parents"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .any(|p| {
                            ix.superseded_by.contains_key(p)
                                || parse_ref(p).is_ok_and(|(i, rev)| {
                                    ix.revisions
                                        .get(i)
                                        .is_some_and(|v| v.iter().any(|y| n(&y["rev"]) > rev))
                                })
                        });
                    if outdated {
                        stale.push(*d);
                    }
                }
                out["by_family"] = json!(fam);
                out["releases"] = json!(releases);
                out["components"] = json!(components);
                out["invalidations"] = json!(invalid);
                out["superseded_basis"] = json!(stale);
            }
            let items = deps
                .into_iter()
                .map(|(d, depth, via)| {
                    let mut x = summary(ix.by_ref[d]);
                    x["depth"] = json!(depth);
                    x["via"] = json!(via);
                    x
                })
                .collect();
            out["start"] = json!(start);
            page(items, q, &mut out, "records")?;
        }
        "select" => {
            need(q.get("project").is_some(), "INVALID_QUERY")?;
            let at = if q.get("cutoff").is_some() {
                Some(cutoff(q, "cutoff")?)
            } else {
                None
            };
            let mut items: Vec<&Value> = ix
                .by_ref
                .values()
                .copied()
                .filter(|r| at.as_deref().is_none_or(|c| known(r) <= c))
                .filter(|r| {
                    TAGS.iter()
                        .all(|t| q.get(*t).is_none_or(|v| r["tags"][*t] == *v))
                })
                .filter(|r| {
                    ["run", "correlation", "family", "subject", "body_schema"]
                        .iter()
                        .all(|t| q.get(*t).is_none_or(|v| r[*t] == *v))
                })
                .collect();
            items.sort_by(|a, b| (n(&a["seq"]), reference(a)).cmp(&(n(&b["seq"]), reference(b))));
            let items = items.into_iter().cloned().collect();
            page(items, q, &mut out, "records")?;
        }
        _ => return Err("INVALID_QUERY".into()),
    }
    Ok(out)
}
fn diff(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) if out.len() < 256 => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                diff(
                    &format!("{path}/{}", k.replace('~', "~0").replace('/', "~1")),
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                    out,
                );
            }
        }
        _ => out.push(path.to_owned()),
    }
}

// ---------------------------------------------------------------- adapters

fn practice_time(s: &Value, v: &Value) -> Option<Value> {
    match v {
        Value::Number(m) if s["clock"] != "utc" => m.as_u64().map(practice_minute),
        Value::String(t) => time(&json!({"at": t})).ok(),
        _ => None,
    }
}
fn safe_id(prefix: &str, parts: &[&str]) -> String {
    let raw = format!("{prefix}-{}", parts.join("-"));
    if valid(&raw) {
        raw
    } else {
        format!("{prefix}-{}", &hash(raw.as_bytes())[..40])
    }
}
/// The most guarded class among a project's reports: a person's own, or made up.
pub(super) fn grade(s: &Value) -> &'static str {
    let own = |o: &Value| o["provenance"] != "fictional";
    if s["observations"]
        .as_array()
        .is_some_and(|x| x.iter().any(own))
    {
        "owner-private"
    } else {
        "fictional"
    }
}
/// A person's own reports stay in their project until they allow a copy.
fn own_rights(s: &Value) -> Value {
    json!({"ref":"owner-record","purposes":["practice","verification"],"transfer":s["governance"]["source"]["transfer"] == true,"train":false,"sell":false})
}
fn practice_rights(s: &Value) -> Value {
    let transfer = s["governance"]
        .as_object()
        .is_none_or(|g| g.values().all(|x| x["transfer"] != false));
    json!({"ref":"practice-sample","purposes":["practice","verification"],"transfer":transfer,"train":false,"sell":false})
}
/// Versioned adapters (`producer.version` "1") from existing Core state into
/// `bc.record/1`. Deterministic and idempotent through `dedupe`.
pub(crate) fn backfill(s: &mut Value) -> R {
    let project = lineage(s)?.to_owned();
    let top = n(&s["seq"]).max(1);
    // From the first report of a person's own, what comes after may show it.
    // Earlier rows keep their class, so a second pass finds them unchanged.
    let (rights, own_rights) = (practice_rights(s), own_rights(s));
    let own_from = s["observations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["provenance"] != "fictional")
        .map(|o| n(&o["seq"]))
        .min()
        .unwrap_or(u64::MAX);
    let kept = |own: bool| {
        if own {
            ("owner-private", &own_rights)
        } else {
            ("fictional", &rights)
        }
    };
    let mut appended = 0u64;
    let mut duplicates = 0u64;
    let mut conflicts = 0u64;
    let mut obs_ref = BTreeMap::<String, String>::new();
    let mut by_record = BTreeMap::<(String, String), String>::new();
    let observations = s["observations"].as_array().cloned().unwrap_or_default();
    let mut order: Vec<&Value> = observations.iter().collect();
    // Supersessions after the records they replace.
    order.sort_by_key(|o| (o.get("supersedes").is_some(), n(&o["seq"])));
    for o in order {
        let (src, rec, rev) = (
            st(&o["source"]),
            st(&o["source_record"]),
            o["source_rev"].as_str().unwrap_or("1"),
        );
        let rid = safe_id("obs", &[src, rec, rev]);
        let mut times = json!({});
        for (k, f) in [("received", "received"), ("published", "published")] {
            if let Some(t) = practice_time(s, &o[f]) {
                times[k] = t;
            }
        }
        times["event"] = json!({"missing":"practice reports carry no separate event clock"});
        times["known"] = times
            .get("received")
            .cloned()
            .unwrap_or_else(|| json!({"missing":"no receipt clock"}));
        if times["known"].get("missing").is_some() {
            conflicts += 1;
            continue;
        }
        let (class, rights) = kept(o["provenance"] != "fictional");
        let mut r = json!({"id":rid,"family":"sense","body_schema":o["schema"].as_str().unwrap_or("bc.observation/1"),"project":project,
            "producer":{"kind":"adapter","name":"core.observation","version":"1"},"run":s["run"].as_str().filter(|r| valid(r)),
            "subject":format!("{}/{}", st(&o["event"]), st(&o["measure"])),"times":times,
            "classification":{"/":class},"policy":s["lock"].as_str().filter(|x| !x.is_empty()).unwrap_or("unversioned"),"rights":rights,
            "dedupe":{"scope":project,"operation":"adapter.observation/1","source_revision":format!("{src}/{rec}/{rev}")},
            "body":o});
        if let Some(old) = o["supersedes"]
            .as_str()
            .and_then(|x| by_record.get(&(src.to_owned(), x.to_owned())))
        {
            r["supersedes"] = json!(old);
            r["reason"] = json!("correction");
        }
        let seq = n(&o["seq"]).clamp(1, top);
        let out = place(s, r, seq)?;
        tally(&out, &mut appended, &mut duplicates, &mut conflicts);
        if let Some(k) = out["ref"].as_str() {
            by_record.insert((src.to_owned(), rec.to_owned()), k.to_owned());
            obs_ref.insert(o["ref_id"].as_str().unwrap_or(rec).to_owned(), k.to_owned());
        }
    }
    let decisions = s["decisions"].as_object().cloned().unwrap_or_default();
    let mut dec_ref = BTreeMap::new();
    for (k, d) in &decisions {
        let full = if d.get("_basis").is_some() {
            crate::domain::full_decision(s, d)?
        } else {
            d.clone()
        };
        let rid = safe_id("dec", &[k]);
        let parents: BTreeSet<String> = full["used"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|u| obs_ref.get(u.as_str()?).cloned())
            .collect();
        let minute = full
            .get("minute")
            .or_else(|| full.get("at"))
            .cloned()
            .unwrap_or(Value::Null);
        let Some(at) = practice_time(s, &minute) else {
            conflicts += 1;
            continue;
        };
        let (class, rights) = kept(n(&d["seq"]) >= own_from);
        let r = json!({"id":rid,"family":"decide","body_schema":full["schema"].as_str().unwrap_or("bc.decision/1"),"project":project,
            "producer":{"kind":"adapter","name":"core.decision","version":"1"},"parents":parents,"run":s["run"].as_str().filter(|r| valid(r)),
            "tags":{"release":s["lock"].as_str().filter(|x| valid(x)).unwrap_or("unversioned"),"outcome":full["verdict"].as_str().filter(|x| valid(x)).unwrap_or("none")},
            "times":{"known":at,"event":{"missing":"a decision has no source event clock"}},
            "classification":{"/":class},"policy":s["lock"].as_str().filter(|x| !x.is_empty()).unwrap_or("unversioned"),"rights":rights,
            "dedupe":{"scope":project,"operation":"adapter.decision/1","source_revision":k},"body":full});
        let seq = n(&d["seq"]).clamp(1, top);
        let out = place(s, r, seq)?;
        tally(&out, &mut appended, &mut duplicates, &mut conflicts);
        if let Some(x) = out["ref"].as_str() {
            dec_ref.insert(k.clone(), x.to_owned());
        }
    }
    let effects = s["effects"].as_object().cloned().unwrap_or_default();
    for (k, e) in &effects {
        let rid = safe_id("eff", &[&k[..k.len().min(40)]]);
        let parents: Vec<String> = e["decision"]
            .as_str()
            .and_then(|d| dec_ref.get(d))
            .cloned()
            .into_iter()
            .collect();
        let known = parents
            .first()
            .and_then(|p| s["ledger"][p]["times"]["known"].as_object().cloned())
            .map(Value::Object);
        let Some(known) = known else {
            conflicts += 1;
            continue;
        };
        let (class, rights) = kept(n(&e["seq"]) >= own_from);
        let r = json!({"id":rid,"family":"act","body_schema":"bc.effect/1","project":project,
            "producer":{"kind":"adapter","name":"core.effect","version":"1"},"parents":parents,
            "times":{"known":known},"classification":{"/":class},"policy":"local-journal/1","rights":rights,
            "dedupe":{"scope":project,"operation":"adapter.effect/1","source_revision":k},"body":e});
        let seq = n(&e["seq"]).clamp(1, top);
        let out = place(s, r, seq)?;
        tally(&out, &mut appended, &mut duplicates, &mut conflicts);
    }
    if !s["ledger_quarantine"].is_object() {
        s["ledger_quarantine"] = json!({});
    }
    Ok(
        json!({"appended":appended,"duplicates":duplicates,"conflicts":conflicts,"adapter":"core/1"}),
    )
}
fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn tally(out: &Value, a: &mut u64, d: &mut u64, c: &mut u64) {
    match out["disposition"].as_str() {
        Some("appended") => *a += 1,
        Some("duplicate") => *d += 1,
        _ => *c += 1,
    }
}
