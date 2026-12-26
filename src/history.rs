//! Fully acknowledged local journal spans leave the mutable checkpoint.
//! Page bytes and directory entries reach storage before the redb root.
//! A failed publication can leave an unreferenced page. The previous root
//! remains authoritative until the complete replacement transaction commits.
mod admission;
mod evidence;
pub(crate) use evidence::{Fact, Views, expand};
mod projected;
mod report;
pub(crate) mod retrieval;
use super::*;
pub(crate) use report::narrow;
use std::collections::{HashMap, HashSet};
const BAD: &str = "INTEGRITY";
const FIELDS: [&str; 8] = [
    "observations",
    "commits",
    "traces",
    "decisions",
    "effects",
    "records",
    "captured",
    "deliveries",
];
pub(crate) fn pages(s: &Value) -> &[Value] {
    s.get("_history")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}
pub(crate) fn count(s: &Value, field: &str) -> usize {
    pages(s)
        .iter()
        .map(|v| num(&v["counts"][field]) as usize)
        .sum()
}
fn path(root: &Path, d: &Value) -> R<PathBuf> {
    let h = st(&d["digest"]);
    let dir = root.join("history");
    if h.len() != 64
        || !h.bytes().all(|c| c.is_ascii_hexdigit())
        || !dir.symlink_metadata().is_ok_and(|m| m.is_dir())
    {
        return Err(BAD.into());
    }
    Ok(dir.join(h))
}
fn counts(v: &Value) -> R {
    let mut out = json!({});
    for k in FIELDS {
        out[k] = json!(match k {
            "commits" | "observations" | "traces" => v[k].as_array().ok_or(BAD)?.len(),
            _ => v[k].as_object().ok_or(BAD)?.len(),
        })
    }
    Ok(out)
}
fn verified_bytes(root: &Path, d: &Value) -> R<Vec<u8>> {
    let bytes = read(&path(root, d)?, 32 << 20).map_err(|_| BAD)?;
    if hash(&bytes) != d["digest"] {
        return Err(BAD.into());
    }
    Ok(bytes)
}
pub(crate) fn read_page(root: &Path, d: &Value) -> R {
    let bytes = verified_bytes(root, d)?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| BAD)?;
    let first = &v["commits"][0];
    let last = v["commits"].as_array().and_then(|a| a.last()).ok_or(BAD)?;
    if counts(&v)? != d["counts"]
        || first["seq"] != d["start"]
        || first["previous"] != d["prior"]
        || last["seq"] != d["through"]
        || last["digest"] != d["head"]
    {
        return Err(BAD.into());
    }
    Ok(v)
}
pub(super) fn validate(root: &Path, s: &Value) -> R<()> {
    if s.get("_history").is_none() {
        return Ok(());
    }
    if pages(s).is_empty() {
        return Err(BAD.into());
    }
    let mut prior = &Value::Null;
    let mut start = 1;
    for d in pages(s) {
        let last = num(&d["through"]);
        if d["start"] != start
            || d["prior"] != *prior
            || last < start
            || d["counts"]["commits"] != last - start + 1
            || d["counts"]["traces"] != d["counts"]["commits"]
            || !path(root, d)?
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= 32 << 20)
        {
            return Err(BAD.into());
        }
        start = last.checked_add(1).ok_or(BAD)?;
        prior = &d["head"];
    }
    let suffix = s["commits"].as_array().ok_or(BAD)?;
    if let Some(first) = suffix.first() {
        if first["previous"] != *prior || first["seq"] != start {
            return Err(BAD.into());
        }
    } else if s["head"] != *prior || num(&s["seq"]) != start - 1 {
        return Err(BAD.into());
    }
    Ok(())
}
pub(super) fn rotate(root: &Path, s: &mut Value) -> R<bool> {
    if s["commits"].as_array().ok_or(BAD)?.len() < 1024
        || !matches!(
            st(&s["draft"]["template"]),
            "two-events/1" | authoring::TEMPLATE
        )
        || s["storage"]["active"]
            .as_str()
            .is_some_and(|n| n != "local")
        || s["storage"]["profile"] == "postgres"
        || s["offline"] == true
        || !s["pending"].as_object().ok_or(BAD)?.is_empty()
        || !s["decision_tally"].is_object()
        || s["decision_tally"]
            .as_object()
            .unwrap()
            .values()
            .any(|x| x.get("indices").is_some() || num(&x["through"]) > num(&s["minute"]))
        || s["effects"].as_object().ok_or(BAD)?.values().any(|e| {
            e["state"] != "acknowledged"
                || e["sink"] != "journal"
                || !e["ack_seq"]
                    .as_u64()
                    .is_some_and(|n| n > 0 && n <= num(&s["seq"]))
        })
        || s["decisions"].as_object().ok_or(BAD)?.is_empty()
    {
        return Ok(false);
    }
    let mut part = json!({});
    for k in FIELDS {
        if k == "records" {
            let mut records = serde_json::Map::new();
            s[k].as_object_mut().ok_or(BAD)?.retain(|name, v| {
                if matches!(st(&v["schema"]), "bc.observation/1" | "bc.receipt/1") {
                    records.insert(name.to_owned(), v.take());
                    false
                } else {
                    true
                }
            });
            part[k] = Value::Object(records);
        } else {
            let empty = if s[k].is_array() {
                json!([])
            } else {
                json!({})
            };
            part[k] = std::mem::replace(&mut s[k], empty);
        }
    }
    let rows = part["commits"].as_array().ok_or(BAD)?;
    let first = rows.first().ok_or(BAD)?;
    let last = rows.last().ok_or(BAD)?;
    if last["digest"] != s["head"] || last["seq"] != s["seq"] {
        return Err(BAD.into());
    }
    let ds = part["decisions"].as_object().ok_or(BAD)?;
    let low = ds.values().map(|d| num(&d["minute"])).min();
    let high = ds.values().map(|d| num(&d["minute"])).max();
    let run = if ds.values().all(|d| d["run"] == s["run"]) {
        s["run"].clone()
    } else {
        Value::Null
    };
    let bytes = serde_json::to_vec(&part).map_err(ioerr)?;
    if bytes.len() > 32 << 20 {
        return Err("HISTORY_PAGE_TOO_LARGE".into());
    }
    let h = hash(&bytes);
    let dir = root.join("history");
    if !dir.try_exists().map_err(ioerr)? {
        fs::create_dir(&dir).map_err(ioerr)?;
        platform::sync_dir(root).map_err(ioerr)?;
    }
    let guided = ["A", "B", "C", "D", "E", "F", "G", "H"]
        .iter()
        .any(|&c| part["records"].get(c).is_some());
    for tally in s["decision_tally"].as_object_mut().ok_or(BAD)?.values_mut() {
        tally.as_object_mut().ok_or(BAD)?.remove("cuts");
    }
    let desc = json!({"guided":guided,"tally":s["decision_tally"],"digest":h,"start":first["seq"],"through":last["seq"],"head":last["digest"],"prior":first["previous"],"counts":counts(&part)?,"obs_root":s["observation_root"],"run":run,"min_minute":low,"max_minute":high});
    let p = path(root, &desc)?;
    if p.try_exists().map_err(ioerr)? {
        if read(&p, bytes.len())? != bytes {
            return Err(BAD.into());
        }
    } else {
        publish(&p, &bytes, false)?
    }
    if s.get("_history").is_none() {
        s["_history"] = json!([]);
    }
    let mut desc = desc;
    admission::seal(root, &part, &mut desc, s)?;
    s["_history"].as_array_mut().ok_or(BAD)?.push(desc);
    Ok(true)
}
pub(crate) struct Final {
    pub value: i64,
    pub published: u64,
    pub received: u64,
}
#[derive(Default)]
pub(crate) struct Index {
    pub views: Views,
    scope: Value,
    pins: Vec<Value>,
    files: Vec<admission::Stamp>,
    pub captured: HashMap<String, String>,
    pub deliveries: HashMap<String, String>,
    pub records: HashSet<String>,
    sources: HashMap<[u8; 32], String>,
    pub finals: HashMap<String, Final>,
}
fn source_key(x: &Value) -> [u8; 32] {
    Sha256::digest(
        json!([x["source"], x["source_record"], x["source_rev"]])
            .to_string()
            .as_bytes(),
    )
    .into()
}
impl Index {
    pub fn previous(&self, x: &Value) -> Option<&str> {
        if self.pins.is_empty() {
            return None;
        }
        self.sources.get(&source_key(x)).map(String::as_str)
    }
}
pub(crate) fn lookup(root: &Path, s: &Value, field: &str, k: &str) -> R<Option<Value>> {
    if let Some(row) = s[field].get(k) {
        return Ok(Some(row.clone()));
    }
    if !FIELDS.contains(&field) {
        return Ok(None);
    }
    for d in pages(s).iter().rev() {
        if field == "decisions"
            && let Some(m) = k.rsplit('-').next().and_then(|n| n.parse::<u64>().ok())
            && (d["min_minute"].as_u64().is_some_and(|lo| m < lo)
                || d["max_minute"].as_u64().is_some_and(|hi| m > hi))
        {
            continue;
        }
        let mut v = read_page(root, d)?;
        if let Some(row) = v[field].as_object_mut().and_then(|map| map.remove(k)) {
            return Ok(Some(row));
        }
    }
    Ok(None)
}
pub fn boundary(root: &Path, s: &Value, b: &Value) -> R<u64> {
    if let Some(m) = b["minute"].as_u64()
        && !pages(s).is_empty()
    {
        let row = lookup(root, s, "decisions", &format!("d-{m}"))?.ok_or("NOT_FOUND")?;
        return Ok(row["seq"]
            .as_u64()
            .ok_or(BAD)?
            .min(b["seq"].as_u64().unwrap_or(u64::MAX)));
    }
    control::boundary(s, b)
}
pub fn explain(root: &Path, s: &Value, id: &str) -> R {
    let row = lookup(root, s, "decisions", id)?.ok_or("NOT_FOUND")?;
    if pages(s).is_empty() || (row.get("_prefix").is_none() && row.get("_basis").is_none()) {
        return full_decision(s, &row);
    }
    let count = row.get("_prefix").unwrap_or(&row["_basis"])["count"]
        .as_u64()
        .ok_or(BAD)? as usize;
    let mut data = json!({"definitions":s["definitions"],"observations":[]});
    let vec = data["observations"].as_array_mut().ok_or(BAD)?;
    for desc in pages(s) {
        if vec.len() >= count {
            break;
        }
        let mut page = projected::read(root, desc, false)?;
        vec.append(page["observations"].as_array_mut().ok_or(BAD)?);
    }
    if vec.len() < count {
        vec.extend(
            s["observations"]
                .as_array()
                .ok_or(BAD)?
                .iter()
                .take(count - vec.len())
                .cloned(),
        );
    }
    full_decision(&data, &row)
}
pub fn checkpoint(root: &Path, db: &Database, w: &mut Value, id: &str) -> R<()> {
    if rotate(root, &mut w["projects"][id])? {
        save(root, db, w)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod checks;
