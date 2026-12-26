//! Construct a complete authenticated closure. Only the current stream windows,
//! row references and descriptor index stay resident. No previous file is replaced.
use super::*;
use sha2::{Digest, Sha256};
use std::borrow::Cow;

type Fields<'a> = BTreeMap<&'a str, Cow<'a, Value>>;

/// Preserve exact package identities for inspection and a new local review.
/// A lock document also names the original permissions, entitlement and
/// source file. Neither it nor the original qualification can cross homes.
pub(super) fn portable_packages(packages: &Value) -> Value {
    let prior = &packages["portable"];
    let mut locks = json!({});
    let mut add = |lock: &str, entries: &Value| {
        let mut pins = json!({});
        for (name, b) in entries.as_object().into_iter().flatten() {
            let mut pin = json!({});
            for key in [
                "name",
                "kind",
                "package",
                "version",
                "edition",
                "manifest",
                "download",
                "access",
                "types",
                "capabilities",
                "dependencies",
            ] {
                if let Some(value) = b.get(key) {
                    pin[key] = value.clone();
                }
            }
            pin["withdrawn"] = json!(b["withdrawn"].is_object() || b["withdrawn"] == true);
            pins[name] = pin;
        }
        locks[lock] = pins;
    };
    for (lock, entries) in prior["locks"].as_object().into_iter().flatten() {
        add(lock, entries);
    }
    for row in packages["history"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(_, v)| v)
        .chain([packages])
    {
        if let Some(lock) = row["lock"].as_str() {
            add(lock, &row["bindings"]);
        }
    }
    let current = packages["lock"]
        .as_str()
        .or_else(|| prior["current"].as_str());
    json!({"portable":{"schema":"bc.package-pins/1","current":current,"locks":locks}})
}

/// A team that has been given private or licensed inputs. The evidence chain
/// withholds each such record, but a hypothetical run never reaches the
/// chain, so the input log and the runs themselves decide.
fn withheld_team(s: &Value) -> bool {
    let t = &s["team"];
    let used = t["inputs"].as_array().is_some_and(|x| !x.is_empty())
        || t["runs"].as_object().is_some_and(|x| !x.is_empty());
    used && t["plans"]
        .as_object()
        .into_iter()
        .flat_map(|p| p.values())
        .flat_map(|p| p["inputs"].as_array().into_iter().flatten())
        .any(|p| matches!(p["classification"].as_str(), Some("private" | "licensed")))
}

fn projection(s: &Value) -> R<(Fields<'_>, Vec<String>)> {
    let mut fields = Fields::new();
    let mut losses = Vec::new();
    need(!withheld_team(s), "RIGHTS_HELD")?;
    need(
        s["clock"] != "utc" || s["governance"]["source"]["transfer"] == true,
        "RIGHTS_HELD",
    )?;
    for (name, v) in s.as_object().ok_or(BAD)? {
        let mut value = Cow::Borrowed(v);
        match name.as_str() {
            "decision_tally" | "observation_root" if s.get("_history").is_some() => (),
            "admission" | "trace_id" | "correlation" | "actor" | "approval" | "plans"
            | "grants" | "worker_grant" | "bindings" | "storage" | "storage_profile"
            | "snapshots" | "kit" | "telemetry" | "diagnostics" | "launch" | "token" | "secret"
            | "consent" | "_postgres" | "_migration" | "_tally" | "decision_tally"
            | "observation_root" | "active_grants" | "component_trust" | "approvals"
            | "service" | "worker" | "resume" | "retirement" | "local_authority" => continue,
            "decisions"
                if v.as_object()
                    .is_some_and(|rows| rows.values().any(|d| d.get("_basis").is_some())) =>
            {
                for row in value
                    .to_mut()
                    .as_object_mut()
                    .ok_or(BAD)?
                    .values_mut()
                    .filter(|d| d.get("_basis").is_some())
                {
                    *row = crate::domain::full_decision(s, row)?;
                }
            }
            "learning" | "compat" if v.is_object() => {
                let remove: &[&str] = if name == "learning" {
                    &["approvals", "slot", "active"]
                } else {
                    &[
                        "sessions", "blind", "licensed", "private", "rejoin", "active",
                    ]
                };
                let map = value.to_mut().as_object_mut().ok_or(BAD)?;
                for &k in remove {
                    if map.remove(k).is_some() && matches!(k, "licensed" | "private") {
                        losses.push(format!("excluded-{k}"));
                    }
                }
            }
            "components" if v.is_object() => {
                let map = value.to_mut().as_object_mut().ok_or(BAD)?;
                map.remove("tested");
                if let Some(active) = map.get_mut("active").and_then(Value::as_object_mut) {
                    active.insert("enabled".into(), json!(false));
                }
            }
            "packages" if v.is_object() => value = Cow::Owned(portable_packages(v)),
            "records"
                if v.as_object().is_some_and(|rows| {
                    rows.values().any(|r| r["schema"] == "bc.package-lock/1")
                }) =>
            {
                value
                    .to_mut()
                    .as_object_mut()
                    .ok_or(BAD)?
                    .retain(|_, r| r["schema"] != "bc.package-lock/1");
            }
            "ledger" if v.is_object() => {
                // Lawful omission: withdrawn or non-transferable records keep
                // identity, digest and knowledge time, never the body.
                if let Some((stubs, lost)) = super::chain::omit_for_export(v)? {
                    // A team also keeps inputs, outputs, job arguments and
                    // receipts outside this index. Stubbing the row alone
                    // would disclose a withheld body through those copies.
                    need(
                        s["draft"]["template"] != crate::team::TEMPLATE,
                        "RIGHTS_HELD",
                    )?;
                    value = Cow::Owned(stubs);
                    losses.extend(lost);
                }
            }
            "jobs" if v.is_object() => {
                for j in value.to_mut().as_object_mut().ok_or(BAD)?.values_mut() {
                    if j["kind"] == "package.test"
                        && let Some(args) = j["arguments"].as_object_mut()
                    {
                        args.remove("source");
                    }
                    if let Some(result) = j["result"].as_object_mut() {
                        result.remove("withdrawal_check");
                    }
                }
            }
            _ => {}
        }
        fields.insert(name, value);
    }
    Ok((fields, losses))
}
#[cfg(test)]
pub(super) fn portable(s: &Value) -> R<(Value, Vec<String>)> {
    let (v, l) = projection(s)?;
    Ok((json!(v), l))
}

pub(super) fn root_digest(value: &impl serde::Serialize) -> R<String> {
    struct Sink(Sha256);
    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut sink = std::io::BufWriter::new(Sink(Sha256::new()));
    serde_json::to_writer(&mut sink, value).map_err(|_| BAD)?;
    Ok(format!(
        "{:x}",
        sink.into_inner().map_err(|_| BAD)?.0.finalize()
    ))
}

#[derive(Default)]
pub(super) struct Pack {
    pub(super) dir: PathBuf,
    pub(super) head: String,
    pub(super) files: BTreeMap<String, usize>,
    pub(super) objects: BTreeMap<String, Value>,
    pub(super) total: usize,
}
impl Pack {
    pub(super) fn remember(&mut self, name: &str, len: usize) -> R<()> {
        self.total = self.total.checked_add(len).ok_or(BAD)?;
        need(self.total <= CLOSURE_LIMIT, "LAKE_CLOSURE_EXCEEDS_1_GIB")?;
        need(self.files.insert(name.to_owned(), len).is_none(), BAD)
    }
    fn seal(&mut self, name: &str, contents: &[u8]) -> R<()> {
        self.remember(name, contents.len())?;
        put(&self.dir.join(name), contents, false)?;
        Ok(())
    }
    fn object(&mut self, name: &str, raw: &[u8]) -> R<String> {
        need(raw.len() <= MAX, "LAKE_OBJECT_EXCEEDS_64_MIB")?;
        let d = hash(raw);
        if let Some(old) = self.objects.get(&d) {
            need(old["name"] == name, BAD)?;
        } else {
            self.seal(&format!("objects/sha256/{d}"), raw)?;
            self.objects
                .insert(d.clone(), json!({"name":name,"digest":d,"bytes":raw.len()}));
        }
        Ok(d)
    }
}

// The canonical membership table is split on deterministic row boundaries.
// A small, single-page table preserves the v1 representation byte for byte.
pub(super) struct Members {
    pub(super) page: Vec<u8>,
    pub(super) hashes: Sha256,
    pub(super) seen: usize,
}
impl Default for Members {
    fn default() -> Self {
        Self {
            page: vec![b'['],
            hashes: Sha256::new(),
            seen: 0,
        }
    }
}
impl Members {
    pub(super) fn full(&self) -> bool {
        self.page.len() > MB - 128
    }
    pub(super) fn push(&mut self, seq: u64, ord: u64, d: &str) -> R<()> {
        self.seen += 1;
        need(self.seen <= ROW_LIMIT, "LAKE_EXCEEDS_2000000_ROWS")?;
        if self.page.len() != 1 {
            self.page.push(b',');
        }
        write!(self.page, "[{seq},{ord},\"{d}\"]").map_err(|_| BAD)?;
        self.hashes.update(d.as_bytes());
        Ok(())
    }
    pub(super) fn close(&mut self) -> Vec<u8> {
        self.page.push(b']');
        std::mem::replace(&mut self.page, vec![b'['])
    }
}

#[derive(Default)]
struct Segment {
    bytes: Vec<u8>,
    first: u64,
    last: u64,
    start: u64,
    end: u64,
    lines: u64,
    date: String,
}
impl Segment {
    fn append(&mut self, seq: u64, ord: u64, row: &Value) -> R<()> {
        let pos = self.bytes.len();
        serde_json::to_writer(&mut self.bytes, row).map_err(|_| BAD)?;
        self.bytes.push(b'\n');
        need(self.bytes.len() - pos <= MB, "LAKE_ROW_EXCEEDS_1_MIB")?;
        need(
            self.bytes.len() <= 8 * MB,
            "LAKE_STREAM_COMMIT_EXCEEDS_8_MIB",
        )?;
        if self.lines == 0 {
            self.first = seq;
            self.start = ord;
        }
        self.last = seq;
        self.end = ord;
        self.lines += 1;
        Ok(())
    }
    fn merge(&mut self, mut block: Segment, date: &str) {
        if self.lines == 0 {
            block.date = date.to_owned();
            *self = block;
        } else {
            self.end = block.end;
            self.last = block.last;
            self.lines += block.lines;
            self.bytes.append(&mut block.bytes);
        }
    }
    fn seal(self, kind: &str, project: &str, pack: &mut Pack) -> R {
        let d = hash(&self.bytes);
        let Self {
            date,
            bytes,
            first,
            last,
            start,
            end,
            lines,
        } = self;
        let path = format!("v1/{project}/{kind}/{date}/{first}-{last}-{d}.jsonl");
        pack.seal(&path, &bytes)?;
        Ok(
            json!({"path":path,"schema":"bc.lake-row/1","stream":kind,"date":date,"first":first,"last":last,"digest":d,"bytes":bytes.len(),"lines":lines,"ordinal_start":start,"ordinal_end":end}),
        )
    }
}

enum Slot<'a> {
    Index(usize),
    Key(&'a str),
    Scalar,
}
type Rows<'a> = BTreeMap<u64, Vec<(&'a str, Slot<'a>, &'a Value)>>;
fn slots<'a>(v: &'a Fields<'a>, through: u64, legacy: bool) -> R<(Value, Rows<'a>)> {
    let mut containers = json!({});
    let mut entries = Rows::new();
    // Large captured and delivery indexes belong with the corresponding receipt.
    // Leaving every key at 'through' would invent one oversized final commit.
    let mut receipts = BTreeMap::new();
    if !legacy {
        if let Some(rows) = v.get("records").and_then(|v| v.as_object()) {
            for r in rows
                .values()
                .filter(|r| r["schema"] == "bc.receipt/1" && r["disposition"] != "conflict")
            {
                if let (Some(delivery), Some(seq)) = (r["delivery"].as_str(), r["seq"].as_u64()) {
                    let first = receipts.entry(delivery).or_insert(seq);
                    *first = (*first).min(seq);
                }
            }
        }
    }
    let mut count = 0;
    for (&name, field) in v {
        let mut add = |index: Slot<'a>, x: &'a Value| -> R<()> {
            count += 1;
            need(count <= ROW_LIMIT, "LAKE_EXCEEDS_2000000_ROWS")?;
            let seq = match (name, &index) {
                ("_history", _) => x["start"].as_u64(),
                ("deliveries", Slot::Key(k)) if !legacy => receipts.get(k).copied(),
                ("captured", _) if !legacy => x["receipt"]["seq"].as_u64(),
                _ => x["seq"].as_u64(),
            }
            .unwrap_or(through)
            .clamp(1, through);
            entries.entry(seq).or_default().push((name, index, x));
            Ok(())
        };
        containers[name] = match field.as_ref() {
            Value::Array(a) => {
                for (i, x) in a.iter().enumerate() {
                    add(Slot::Index(i), x)?;
                }
                json!("array")
            }
            Value::Object(m) => {
                for (k, x) in m {
                    add(Slot::Key(k), x)?;
                }
                json!("object")
            }
            x => {
                add(Slot::Scalar, x)?;
                json!("scalar")
            }
        };
    }
    Ok((containers, entries))
}

pub(super) fn build(s: &Value, root: &Path, dir: &Path, source: Option<&Bundle>) -> R<Pack> {
    let project = id(&s["id"])?;
    let through = n(&s["seq"]).max(1);
    let (v, mut losses) = projection(s)?;
    let legacy = source.is_some_and(|b| b.manifest.get("projection").is_none());
    if let Some(b) = source {
        losses = serde_json::from_value(b.manifest["excluded"].clone()).map_err(|_| BAD)?;
    }
    let mut pack = Pack {
        dir: dir.to_owned(),
        ..Default::default()
    };
    let parts = cold::parts(s)?;
    if !parts.is_empty() {
        let from = source.map_or_else(
            || root.join("history"),
            |b| b.pack.dir.join("objects/sha256"),
        );
        for part in parts {
            let raw = cold::page(&from, part)?;
            need(pack.object("history-part", &raw)? == part["digest"], BAD)?;
        }
    }
    let working = root.join("projects").join(project).join("working.json");
    let work = if let Some(b) = source {
        b.working.clone()
    } else {
        read(&working, MB)?
    };
    let work_hash = pack.object("working.json", &work)?;
    let (containers, entries) = slots(&v, through, legacy)?;
    let dates = s["commits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some((n(&c["seq"]), c["recorded_at"].as_str()?.get(..10)?)))
        .collect::<BTreeMap<_, _>>();
    let closed = now();
    let mut members = Members::default();
    let mut pages = vec![];
    let mut active = BTreeMap::<&str, Segment>::new();
    let mut segments = Vec::new();
    let mut counts = json!({});
    let threshold = if source.is_some() { 4 * MB } else { MB };
    for (seq, items) in entries {
        let date = dates.get(&seq).copied().unwrap_or(&closed[..10]);
        need(
            date.len() == 10 && date.bytes().all(|b| b.is_ascii_digit() || b == b'-'),
            BAD,
        )?;
        let mut batch = BTreeMap::<&str, Segment>::new();
        for (ord, (field, index, x)) in items.into_iter().enumerate() {
            let key = match index {
                Slot::Key(k) => json!(k),
                Slot::Index(i) => json!(i),
                Slot::Scalar => Value::Null,
            };
            let mut row = json!({"schema":"bc.lake-row/1","project":project,"seq":seq,"ordinal":ord,"field":field,"key":key});
            let raw = serde_json::to_vec(x).map_err(|_| BAD)?;
            if raw.len() > MB / 2 {
                row["blob"] = json!(pack.object("value", &raw)?);
            } else {
                row["value"] = x.clone();
            }
            let d = digest(&row);
            if members.full() && !legacy {
                pages.push(pack.object("membership-part", &members.close())?);
            }
            members.push(seq, ord as u64, &d)?;
            row["digest"] = Value::String(d);
            let kind = stream(field);
            counts[kind] = json!(n(&counts[kind]) + 1);
            batch
                .entry(kind)
                .or_default()
                .append(seq, ord as u64, &row)?;
        }
        for (kind, block) in batch {
            let slot = active.entry(kind).or_default();
            if slot.lines > 0
                && (slot.bytes.len() >= threshold
                    || slot.bytes.len() + block.bytes.len() > 8 * MB
                    || slot.date != date)
            {
                segments.push(std::mem::take(slot).seal(kind, project, &mut pack)?);
            }
            slot.merge(block, date);
        }
    }
    for (kind, segment) in active {
        segments.push(segment.seal(kind, project, &mut pack)?);
    }
    segments.sort_by(|a, b| {
        a["stream"]
            .as_str()
            .cmp(&b["stream"].as_str())
            .then_with(|| n(&a["first"]).cmp(&n(&b["first"])))
    });
    let membership = if pages.is_empty() {
        json!(pack.object("membership", &members.close())?)
    } else {
        pages.push(pack.object("membership-part", &members.close())?);
        Value::Null
    };
    let sk = key(root)?;
    let snapshot = format!("snap-{}", hex(&random()?[..16]));
    let mut m = json!({"schema":"bc.manifest/1","reader_min":1,"project":project,"origin":origin(s)?,"branch":project,
 "snapshot":snapshot,"from":1,"through":through,"closed_at":closed,"generation":s["generation"],
 "commit_root":format!("{:x}",members.hashes.finalize()),"state_root":root_digest(&v)?,"config":digest(&s["draft"]),"component":digest(&s["lock"]),
 "policy":s["policy_rev"],"rights":digest(&s["governance"]),"deletion_watermark":0,
 "segments":segments,"objects":pack.objects.values().collect::<Vec<_>>(),"working":work_hash,"membership":membership,
 "excluded":losses,"counts":counts,"gaps":[],"receipt_complete":s["effects"].as_object().is_some_and(|m|m.values().all(|e|e["state"]=="acknowledged")),
 "replay_grade":super::chain::grade(s),"containers":containers,"signer":hex(sk.verifying_key().as_bytes())});
    if !legacy {
        m["projection"] = json!("receipt-sequence/1");
    }
    if !pages.is_empty()
        || s["decisions"]
            .as_object()
            .is_some_and(|ds| ds.values().any(|d| d.get("_prefix").is_some()))
    {
        m["schema"] = json!("bc.manifest/2");
        m["reader_min"] = json!(2);
        if !pages.is_empty() {
            m["membership_pages"] = json!(pages);
        }
    }
    if !parts.is_empty() {
        m["schema"] = json!("bc.manifest/3");
        m["reader_min"] = json!(3);
    }
    let bytes = serde_json::to_vec(&m).map_err(|_| BAD)?;
    need(bytes.len() <= MB, "MANIFEST_EXCEEDS_1_MIB")?;
    let d = hash(&bytes);
    pack.seal(&format!("manifests/{d}.sig"), &sk.sign(&bytes).to_bytes())?;
    pack.seal(&format!("manifests/{d}.json"), &bytes)?;
    pack.head = d;
    Ok(pack)
}

#[test]
fn oversized_commit_is_held_at_its_stream_boundary() {
    let line = json!("a".repeat(MB / 2));
    let mut pending = Segment::default();
    for i in 0..15 {
        pending.append(1, i, &line).unwrap();
    }
    assert_eq!(
        pending.append(1, 15, &line).unwrap_err(),
        "LAKE_STREAM_COMMIT_EXCEEDS_8_MIB"
    );
    let mut large = Segment::default();
    assert_eq!(
        large.append(1, 0, &json!("b".repeat(MB))).unwrap_err(),
        "LAKE_ROW_EXCEEDS_1_MIB"
    );
}
