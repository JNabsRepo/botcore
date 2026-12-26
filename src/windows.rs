//! A worker commit owns only its new rows. A control transaction checkpoints
//! these rows and drops the old chain atomically. Older readers fail closed
//! while a worker owns the uncheckpointed format.
use super::*;
use redb::ReadableTable;
pub(super) const WINDOWS: TableDefinition<u64, &[u8]> = TableDefinition::new("worker_windows");
const ARRAYS: [&str; 3] = ["observations", "commits", "traces"];
const SCALARS: &[&str] = &[
    "actor",
    "head",
    "seq",
    "minute",
    "rescan",
    "source_backlog",
    "last_ok",
    "last_sync",
    "scan_generation",
    "deferred_peak",
    "pending",
    "capture_commit_us",
    "decision_tally",
    "observation_root",
];
pub(super) struct Window {
    head: Value,
    seq: u64,
    offsets: [usize; 3],
    pub files: Vec<String>,
}
fn copy(p: &mut Value, s: &Value, field: &str, key: &str) {
    if let Some(entry) = s[field].get(key) {
        p["rows"][field][key] = entry.clone();
    }
}
impl Window {
    pub fn begin(s: &Value) -> Self {
        Self {
            head: s["head"].clone(),
            seq: num(&s["seq"]),
            offsets: ARRAYS.map(|k| s[k].as_array().unwrap().len()),
            files: vec![],
        }
    }
    fn patch(self, s: &Value) -> R {
        let mut p = json!({"prior":self.head,"start":self.seq,"id":s["id"],"rows":{},"scalar":{}});
        for &k in SCALARS {
            if let Some(v) = s.get(k) {
                p["scalar"][k] = v.clone()
            }
        }
        for (k, n) in ARRAYS.into_iter().zip(self.offsets) {
            p[k] = json!(&s[k].as_array().ok_or("INTEGRITY")?[n..]);
        }
        for o in &s["observations"].as_array().unwrap()[self.offsets[0]..] {
            copy(&mut p, s, "records", st(&o["ref_id"]));
        }
        for file in self.files {
            let h = hash(file.as_bytes());
            copy(&mut p, s, "captured", &file);
            copy(&mut p, s, "dead", &h);
            copy(&mut p, s, "reviews", &h);
        }
        for t in &s["traces"].as_array().unwrap()[self.offsets[2]..] {
            let d = &t["writes"];
            match st(&t["op"]) {
                "input.submit" => {
                    if let Some(n) = d["delivery"].as_str() {
                        copy(&mut p, s, "deliveries", n);
                        copy(&mut p, s, "reviews", n);
                        copy(&mut p, s, "records", st(&d["receipt"]));
                    }
                }
                "decision" => {
                    for id in d["decisions"].as_array().ok_or("INTEGRITY")? {
                        let key = digest(&json!([
                            s.get("origin_project").unwrap_or(&s["id"]),
                            s["run"],
                            id,
                            "journal",
                            s["revision"]
                        ]));
                        copy(&mut p, s, "effects", &key);
                        copy(&mut p, s, "decisions", st(id));
                        copy(&mut p, s, "reviews", st(id));
                    }
                }
                "journal.ack" => {
                    for k in d.as_array().ok_or("INTEGRITY")? {
                        copy(&mut p, s, "effects", st(k));
                        copy(&mut p, s, "decisions", st(&s["effects"][st(k)]["decision"]));
                    }
                }
                _ => return Err("INTEGRITY".into()),
            }
        }
        Ok(p)
    }
    pub fn commit(self, root: &Path, db: &Database, w: &Value, id: &str) -> R<()> {
        let s = &w["projects"][id];
        if s["storage"]["profile"] == "postgres"
            || s["storage"]["active"]
                .as_str()
                .is_some_and(|a| a != "local")
        {
            return save(root, db, w);
        }
        let mut p = self.patch(s)?;
        let mut tx = db.begin_write().map_err(ioerr)?;
        tx.set_durability(redb::Durability::Immediate)
            .map_err(ioerr)?;
        {
            let mut t = tx.open_table(STATE).map_err(ioerr)?;
            let mut rows = tx.open_table(WINDOWS).map_err(ioerr)?;
            let mut old = String::new();
            if let Some(v) = t.get("tip").map_err(ioerr)? {
                old = String::from_utf8(v.value().to_vec()).map_err(ioerr)?;
            } else {
                let (from, to) = if t.get("v3").map_err(ioerr)?.is_some() {
                    ("v3", "base3")
                } else {
                    ("v1", "base2")
                };
                let base = t
                    .remove(from)
                    .map_err(ioerr)?
                    .ok_or("INTEGRITY")?
                    .value()
                    .to_vec();
                t.insert(to, base.as_slice()).map_err(ioerr)?;
            }
            p["previous"] = json!(old);
            let b = serde_json::to_vec(&p).map_err(ioerr)?;
            if b.len() > 96 * 1024 * 1024 {
                return Err("QUOTA".into());
            }
            let h = hash(&b);
            if rows
                .insert(num(&s["seq"]), b.as_slice())
                .map_err(ioerr)?
                .is_some()
            {
                return Err("INTEGRITY".into());
            }
            t.insert("tip", h.as_bytes()).map_err(ioerr)?;
        }
        tx.commit().map_err(ioerr)
    }
}
pub(super) fn recover(root: &Path, tx: &redb::ReadTransaction) -> R {
    let start = Instant::now();
    let t = tx.open_table(STATE).map_err(ioerr)?;
    let tip = t.get("tip").map_err(ioerr)?;
    let mut base = None;
    for key in ["v1", "v3", "base2", "base3"] {
        if let Some(k) = t.get(key).map_err(ioerr)? {
            if key.starts_with("base") != tip.is_some() || base.is_some() {
                return Err("INTEGRITY".into());
            }
            base = Some(k);
        }
    }
    let mut w: Value =
        serde_json::from_slice(base.ok_or("INTEGRITY")?.value()).map_err(|_| "INTEGRITY")?;
    profile::stage("checkpoint_decode", start);
    let Some(tip) = tip else { return Ok(w) };
    let replay = Instant::now();
    let mut prev = String::new();
    let windows = tx.open_table(WINDOWS).map_err(|_| "INTEGRITY")?;
    for item in windows.iter().map_err(ioerr)? {
        let (seq, v) = item.map_err(ioerr)?;
        let mut p: Value = serde_json::from_slice(v.value()).map_err(|_| "INTEGRITY")?;
        let id = st(&p["id"]);
        let s = w["projects"].get_mut(id).ok_or("INTEGRITY")?;
        if p["start"] != s["seq"]
            || p["prior"] != s["head"]
            || p["previous"] != prev
            || p["scalar"]["seq"] != seq.value()
            || num(&s["seq"]) >= seq.value()
        {
            return Err("INTEGRITY".into());
        }
        prev = hash(v.value());
        let ack = p["traces"]
            .as_array()
            .and_then(|a| a.last())
            .is_some_and(|tr| tr["op"] == "journal.ack");
        for k in ARRAYS {
            s[k].as_array_mut()
                .ok_or("INTEGRITY")?
                .append(p[k].as_array_mut().ok_or("INTEGRITY")?);
        }
        for (k, rows) in p["rows"].as_object_mut().ok_or("INTEGRITY")? {
            if !matches!(
                k.as_str(),
                "records"
                    | "captured"
                    | "dead"
                    | "reviews"
                    | "deliveries"
                    | "decisions"
                    | "effects"
            ) {
                return Err("INTEGRITY".into());
            }
            let dest = s[k].as_object_mut().ok_or("INTEGRITY")?;
            for (key, row) in std::mem::take(rows.as_object_mut().ok_or("INTEGRITY")?) {
                dest.insert(key, row);
            }
        }
        for (key, row) in std::mem::take(p["scalar"].as_object_mut().ok_or("INTEGRITY")?) {
            if !SCALARS.contains(&key.as_str()) {
                return Err("INTEGRITY".into());
            }
            s[key] = row;
        }
        if ack {
            history::rotate(root, s)?;
        }
    }
    profile::stage("window_replay_and_state", replay);
    if prev.is_empty() || tip.value() != prev.as_bytes() {
        return Err("INTEGRITY".into());
    }
    Ok(w)
}
