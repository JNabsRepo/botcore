//! Independent read-only verifier for the fictional offline two-event practice profile.
//! Requires Rust 2024, serde_json (default sorted maps), sha2 and ed25519_dalek.
//! Usage: reader ROOT OWNER_PUBLIC_KEY EXPECTED_HEAD PROJECT ORIGIN THROUGH 0 practice clear [--state]
//! Obtain all pins and the current withdrawal status independently of the supplied directory.
//! "clear" is the caller's fresh assertion for that origin. A missing or withdrawn status denies access.
//! Use immutable, trusted local media. No rights, accuracy or currency are inferred from a signature.
//! The reader emits one JSON report after all checks. Optional state is offline evidence only.
//! It never installs a project, writes files, invokes a controller or runs recorded commands.
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::{Map, Value as V, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
type Rows = BTreeMap<(u64, u64), String>;
struct Objects<'a> {
    root: &'a Path,
    index: BTreeMap<String, (String, u64)>,
    remaining: u64,
}
impl Objects<'_> {
    fn bytes(&self, pin: &V, role: &str) -> Result<Vec<u8>> {
        let digest = text(pin)?;
        let (kind, len) = self.index.get(digest).ok_or("unlisted object")?;
        require(kind == role, "object role mismatch")?;
        let bytes = read(self.root, &format!("objects/sha256/{digest}"), *len)?;
        require(
            bytes.len() as u64 == *len && sha(&bytes) == digest,
            "object integrity",
        )?;
        Ok(bytes)
    }
}
const MIB: u64 = 1024 * 1024;
const ROW_SCHEMA: &str = "bc.lake-row/1";
const PIER: &str = "NorthPier-Day1";
const FIELD: &str = "Field-2026-07-12";

fn require(ok: bool, reason: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(reason.into()) }
}

fn text(v: &V) -> Result<&str> {
    v.as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "expected nonempty string".into())
}
fn num(v: &V) -> Result<u64> {
    v.as_u64()
        .ok_or_else(|| "expected nonnegative integer".into())
}
fn array(v: &V) -> Result<&Vec<V>> {
    v.as_array().ok_or_else(|| "expected array".into())
}
fn object(v: &V) -> Result<&Map<String, V>> {
    v.as_object().ok_or_else(|| "expected object".into())
}
fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn digest(v: &V) -> Result<String> {
    Ok(sha(&serde_json::to_vec(v)?))
}
fn hex32(s: &str) -> Result<[u8; 32]> {
    require(
        s.len() == 64
            && s.bytes()
                .all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x)),
        "invalid SHA-256 or key",
    )?;
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)?;
    }
    Ok(out)
}
fn integers(v: &V) -> bool {
    match v {
        V::Number(n) => n.is_i64() || n.is_u64(),
        V::Array(a) => a.iter().all(integers),
        V::Object(o) => o.values().all(integers),
        _ => true,
    }
}
fn canonical(bytes: &[u8]) -> Result<V> {
    let v: V = serde_json::from_slice(bytes)?;
    require(
        integers(&v) && serde_json::to_vec(&v)? == bytes,
        "noncanonical JSON, duplicate key or unsupported number",
    )?;
    Ok(v)
}

// Require an immutable input root. Reject link components, special files and oversized payloads.
fn read(root: &Path, name: &str, limit: u64) -> Result<Vec<u8>> {
    require(
        Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_))),
        "invalid relative path",
    )?;
    let mut path = PathBuf::new();
    for c in root.join(name).components() {
        require(!matches!(c, Component::ParentDir), "unexpected parent path")?;
        path.push(c);
        require(
            !path.symlink_metadata()?.is_symlink(),
            "links are unsupported",
        )?;
    }
    let md = path.symlink_metadata()?;
    require(
        md.is_file() && md.len() <= limit,
        "unexpected file type or size",
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        require(md.nlink() == 1, "hard links are unsupported")?;
    }
    let mut buf = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut buf)?;
    require(buf.len() as u64 == md.len(), "file changed during read")?;
    Ok(buf)
}

struct Pins<'a> {
    root: &'a Path,
    signer: &'a str,
    head: &'a str,
    project: &'a str,
    origin: &'a str,
    through: u64,
    watermark: u64,
    purpose: &'a str,
    status: &'a str,
}

fn signed_manifest(p: &Pins) -> Result<V> {
    require(
        p.purpose == "practice" && p.status == "clear" && p.watermark == 0,
        "practice permission or current withdrawal clearance unavailable",
    )?;
    require(
        p.project
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            && !p.project.is_empty()
            && !p.origin.is_empty(),
        "invalid project or origin",
    )?;
    let owner = VerifyingKey::from_bytes(&hex32(p.signer)?).map_err(|_| "invalid owner key")?;
    hex32(p.head)?;
    let head = read(p.root, "HEAD", 64)?;
    require(head == p.head.as_bytes(), "unexpected HEAD")?;
    let body = read(p.root, &format!("manifests/{}.json", p.head), MIB)?;
    require(sha(&body) == p.head, "manifest digest")?;
    let sig = read(p.root, &format!("manifests/{}.sig", p.head), 64)?;
    owner
        .verify_strict(
            &body,
            &Signature::from_slice(&sig).map_err(|_| "invalid signature length")?,
        )
        .map_err(|_| "manifest signature invalid")?;
    let m = canonical(&body)?;
    require(
        m["signer"] == p.signer
            && ((m["schema"] == "bc.manifest/1"
                && m["reader_min"] == 1
                && m.get("membership_pages").is_none())
                || (m["schema"] == "bc.manifest/2" && m["reader_min"] == 2)
                || (m["schema"] == "bc.manifest/3"
                    && m["reader_min"] == 3
                    && m["projection"] == "receipt-sequence/1"))
            && (m["replay_grade"] == "fictional" || m["replay_grade"] == "owner-private"),
        "unsupported signed manifest",
    )?;
    require(
        m["project"] == p.project
            && m["origin"] == p.origin
            && m["from"] == 1
            && m["through"] == p.through
            && p.through > 0,
        "project or sequence mismatch",
    )?;
    require(
        m["deletion_watermark"] == p.watermark
            && m["receipt_complete"].is_boolean()
            && m["excluded"] == json!([])
            && m["gaps"] == json!([]),
        "incomplete or excluded evidence",
    )?;
    Ok(m)
}

fn read_objects<'a>(root: &'a Path, m: &V) -> Result<Objects<'a>> {
    let mut objects = Objects {
        root,
        index: BTreeMap::new(),
        remaining: 1024 * MIB,
    };
    for item in array(&m["objects"])? {
        let id = text(&item["digest"])?;
        hex32(id)?;
        let n = num(&item["bytes"])?;
        let role = text(&item["name"])?;
        let limit = match role {
            "working.json" | "membership-part" => MIB,
            "membership" | "value" => 64 * MIB,
            "history-part" if m["reader_min"] == 3 => 32 * MIB,
            _ => return Err("unrecognized object role".into()),
        };
        require(n <= limit, "object too large")?;
        if role == "working.json" || role == "membership" {
            require(
                m[if role == "working.json" {
                    "working"
                } else {
                    role
                }] == id,
                "misbound evidence object",
            )?;
        }
        objects.remaining = objects
            .remaining
            .checked_sub(n)
            .ok_or("object budget exceeded")?;
        require(
            objects
                .index
                .insert(id.to_owned(), (role.to_owned(), n))
                .is_none(),
            "repeated object",
        )?;
        objects.bytes(&item["digest"], role)?;
    }
    Ok(objects)
}
fn stream(field: &str) -> &'static str {
    match field {
        "commits" => "commits",
        "observations" | "deliveries" | "captured" => "observations",
        "decisions" => "decisions",
        "effects" | "receipts" => "effects",
        "reviews" | "governance" | "traces" => "governance",
        "learning" | "evaluation" | "outcomes" => "learning",
        _ => "derived",
    }
}

fn segment_path(s: &V, project: &str) -> Result<String> {
    let name = text(&s["stream"])?;
    require(
        matches!(
            name,
            "commits"
                | "observations"
                | "decisions"
                | "effects"
                | "governance"
                | "learning"
                | "derived"
        ),
        "unknown stream",
    )?;
    let date = text(&s["date"])?;
    require(
        date.len() == 10
            && date.bytes().enumerate().all(|(i, b)| {
                if i == 4 || i == 7 {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            }),
        "invalid partition date",
    )?;
    let id = text(&s["digest"])?;
    hex32(id)?;
    let first = num(&s["first"])?;
    let last = num(&s["last"])?;
    let path = format!("v1/{project}/{name}/{date}/{first}-{last}-{id}.jsonl");
    require(
        s["path"] == path && s["schema"] == ROW_SCHEMA,
        "unexpected segment path or schema",
    )?;
    Ok(path)
}

fn rows_from_segments(p: &Pins, m: &V, objects: &Objects) -> Result<(Rows, V)> {
    let mut rows = Rows::new();
    let mut counts = BTreeMap::<&str, u64>::new();
    let mut budget = objects.remaining;
    let mut expanded = 1024 * MIB;
    let containers = object(&m["containers"])?;
    let mut state = json!({});
    let mut pending = BTreeMap::<&str, BTreeMap<u64, V>>::new();
    let mut scalars = BTreeSet::new();
    for (name, kind) in containers {
        state[name] = match text(kind)? {
            "array" => json!([]),
            "object" => json!({}),
            "scalar" => {
                scalars.insert(name.as_str());
                V::Null
            }
            _ => return Err("unknown container kind".into()),
        };
    }
    for s in array(&m["segments"])? {
        let path = segment_path(s, p.project)?;
        let bytes = read(p.root, &path, 8 * MIB)?;
        budget = budget
            .checked_sub(bytes.len() as u64)
            .ok_or("segment budget exceeded")?;
        require(
            s["bytes"] == bytes.len() && s["digest"] == sha(&bytes),
            "segment length or digest",
        )?;
        let body = bytes.strip_suffix(b"\n").ok_or("missing final LF")?;
        let mut boundaries = BTreeSet::new();
        for line in body.split(|&b| b == b'\n') {
            require(
                !line.is_empty() && line.len() as u64 <= MIB,
                "unexpected line size",
            )?;
            let mut row = canonical(line)?;
            require(
                row["schema"] == ROW_SCHEMA && row["project"] == p.project,
                "row schema or project mismatch",
            )?;
            let name = stream(text(&row["field"])?);
            require(s["stream"] == name, "row in wrong stream")?;
            let pos = (num(&row["seq"])?, num(&row["ordinal"])?);
            require(
                (1..=p.through).contains(&pos.0),
                "row sequence out of range",
            )?;
            let claim = row
                .as_object_mut()
                .ok_or("row object")?
                .remove("digest")
                .ok_or("row digest absent")?;
            require(claim == digest(&row)?, "row digest mismatch")?;
            require(rows.len() < 2_000_000, "row quota exceeded")?;
            require(
                rows.insert(pos, text(&claim)?.to_owned()).is_none(),
                "duplicate row position",
            )?;
            require(
                boundaries.last().is_none_or(|&last| last < pos),
                "non-increasing segment",
            )?;
            boundaries.insert(pos);
            let v = match (
                row.as_object_mut().ok_or("row")?.remove("value"),
                row.get("blob"),
            ) {
                (Some(value), None) => value,
                (None, Some(pin)) => {
                    let bytes = objects.bytes(pin, "value")?;
                    expanded = expanded
                        .checked_sub(bytes.len() as u64)
                        .ok_or("expanded object budget exceeded")?;
                    canonical(&bytes)?
                }
                _ => return Err("expected exactly one of value or blob".into()),
            };
            let (f, kind) = containers
                .get_key_value(text(&row["field"])?)
                .ok_or("unknown state field")?;
            let key = row.get("key").ok_or("missing row key")?;
            if f == "_history" {
                require(
                    m["reader_min"] == 3 && v["start"] == pos.0,
                    "history row mispositioned",
                )?;
            }
            if matches!(
                f.as_str(),
                "observations" | "decisions" | "commits" | "effects" | "records"
            ) {
                require(
                    v["seq"] == pos.0
                        || (f == "records"
                            && v["record"]["schema"] == "bc.governance/1"
                            && v["record"]["id"] == key.clone()),
                    "embedded sequence mismatch",
                )?;
            }
            match text(kind)? {
                "scalar" => {
                    require(
                        key.is_null() && scalars.remove(f.as_str()),
                        "invalid or duplicate scalar",
                    )?;
                    state[f] = v;
                }
                "array" => require(
                    pending.entry(f).or_default().insert(num(key)?, v).is_none(),
                    "duplicate array index",
                )?,
                "object" => require(
                    state[f]
                        .as_object_mut()
                        .ok_or("object")?
                        .insert(text(key)?.to_owned(), v)
                        .is_none(),
                    "duplicate object key",
                )?,
                _ => return Err("unsupported container".into()),
            }
            *counts.entry(name).or_default() += 1;
        }
        let first = boundaries.first().ok_or("empty segment")?;
        let last = boundaries.last().ok_or("empty segment")?;
        require(
            s["lines"] == boundaries.len()
                && s["first"] == first.0
                && s["last"] == last.0
                && s["ordinal_start"] == first.1
                && s["ordinal_end"] == last.1,
            "segment counts or bounds",
        )?;
    }
    require(m["counts"] == json!(counts), "stream totals mismatch")?;
    require(scalars.is_empty(), "missing scalar")?;
    for (field, slots) in pending {
        require(
            slots.keys().copied().eq(0..slots.len() as u64),
            "sparse array",
        )?;
        state[field] = V::Array(slots.into_values().collect());
    }
    require(
        m["state_root"] == digest(&state)?
            && state["id"] == m["project"]
            && state["seq"] == m["through"],
        "state root or identity mismatch",
    )?;
    Ok((rows, state))
}

fn verify_membership(m: &V, rows: Rows, objects: &Objects, cold_end: u64) -> Result<()> {
    let mut root = Sha256::new();
    let mut previous = (0u64, 0u64);
    let mut actual = rows.into_iter();
    let (pages, role) = if let Some(pages) = m.get("membership_pages") {
        require(
            m["membership"].is_null() && array(pages)?.len() > 1,
            "bad membership partitions",
        )?;
        (array(pages)?.as_slice(), "membership-part")
    } else {
        (std::slice::from_ref(&m["membership"]), "membership")
    };
    for pin in pages {
        let bytes = objects.bytes(pin, role)?;
        let membership = canonical(&bytes)?;
        let triples = array(&membership)?;
        require(!triples.is_empty(), "empty membership page")?;
        for triple in triples {
            let ((seq, ordinal), row) = actual.next().ok_or("excess membership")?;
            let contiguous = if seq == previous.0 {
                ordinal == previous.1 + 1
            } else {
                (seq == previous.0 + 1 || seq <= cold_end.saturating_add(1)) && ordinal == 0
            };
            require(
                contiguous && *triple == json!([seq, ordinal, row]),
                "sequence, ordinal or membership mismatch",
            )?;
            root.update(row.as_bytes());
            previous = (seq, ordinal);
        }
    }
    require(
        actual.next().is_none()
            && m["through"] == previous.0.max(cold_end)
            && m["commit_root"] == format!("{:x}", root.finalize()),
        "commit root or extent mismatch",
    )
}

fn check_commits(state: &V) -> Result<usize> {
    let commits = array(&state["commits"])?;
    let mut previous = &V::Null;
    for (i, c) in commits.iter().enumerate() {
        let mut header = object(c)?.clone();
        let claim = header.remove("digest").ok_or("missing command digest")?;
        require(
            c["seq"] == i + 1 && &c["previous"] == previous && claim == digest(&V::Object(header))?,
            "command chain mismatch",
        )?;
        previous = &c["digest"];
    }
    require(
        &state["head"] == previous && state["seq"] == commits.len(),
        "command head mismatch",
    )?;
    Ok(commits.len())
}
// Earlier v1 practice snapshots used source_record directly. A snapshot with
// explicit references must supply them consistently for every observation.
fn observation_id(row: &V) -> Result<&str> {
    let source = text(&row["source_record"])?;
    let Some(reference) = row.get("ref_id") else {
        return Ok(source);
    };
    let id = text(reference)?;
    require(
        id == source || id == format!("obs-{}", text(&row["digest"])?),
        "invalid observation reference",
    )?;
    Ok(id)
}

fn reserved_observation(state: &V, source: &str) -> bool {
    state["draft"]["template"] == "watch/1"
        && (["d-", "input-", "obs-"]
            .iter()
            .any(|p| source.starts_with(p))
            || source
                .strip_prefix('R')
                .is_some_and(|n| n.parse::<u64>().is_ok())
            || source.len() == 64 && source.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn receipts(state: &V) -> Result<V> {
    let records = object(&state["records"])?;
    let deliveries = object(&state["deliveries"])?;
    let mut observed = BTreeSet::new();
    let observations = array(&state["observations"])?;
    let explicit = observations.iter().any(|o| o.get("ref_id").is_some());
    for row in observations {
        require(
            !explicit || row.get("ref_id").is_some(),
            "missing observation reference",
        )?;
        let id = observation_id(row)?;
        let source = text(&row["source_record"])?;
        if id != source && !reserved_observation(state, source) {
            let prior = records.get(source).ok_or("reference without collision")?;
            require(
                num(&prior["seq"])? <= num(&row["seq"])? && prior["digest"] != row["digest"],
                "invalid reference collision",
            )?;
        }
        let mut payload = object(row)?.clone();
        for k in ["seq", "raw_hash", "digest", "ref_id"] {
            payload.remove(k);
        }
        if state["clock"] == "utc" {
            payload.remove("received");
        }
        hex32(text(&row["raw_hash"])?)?;
        require(
            row["schema"] == "bc.observation/1"
                && (row["provenance"] == "fictional" || row["provenance"] == "owner-private")
                && observed.insert(id)
                && records.get(id) == Some(row)
                && row["digest"] == digest(&V::Object(payload))?,
            "observation identity or digest",
        )?;
    }
    let mut accepted = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut duplicates = 0;
    for (id, r) in records {
        if r["schema"] == "bc.observation/1" {
            require(observed.contains(id.as_str()), "orphan observation")?;
            continue;
        }
        if r["record"]["schema"] == "bc.governance/1" {
            let owner = VerifyingKey::from_bytes(&hex32(text(&r["signer"])?)?)
                .map_err(|_| "invalid signer")?;
            let sig = text(&r["signature"])?;
            require(
                sig.len() == 128 && sig.is_ascii(),
                "bad governance signature",
            )?;
            let raw = [hex32(&sig[..64])?, hex32(&sig[64..])?].concat();
            owner
                .verify_strict(
                    &serde_json::to_vec(&r["record"])?,
                    &Signature::from_slice(&raw).map_err(|_| "bad governance signature")?,
                )
                .map_err(|_| "bad governance signature")?;
            require(r["record"]["id"] == *id, "bad governance record")?;
            continue;
        }
        let key = text(&r["source_key"])?;
        let delivery = text(&r["delivery"])?;
        let o = records.get(key).ok_or("unknown source in receipt")?;
        require(
            r["schema"] == "bc.receipt/1"
                && r["receipt"] == *id
                && observed.contains(key)
                && deliveries.get(delivery) == Some(&o["digest"])
                && (r["received"] == o["received"]
                    || (state["clock"] == "utc" && r["disposition"] == "duplicate")),
            "receipt binding",
        )?;
        hex32(text(&r["observed_hash"])?)?;
        seen.insert(delivery);
        match text(&r["disposition"])? {
            "accepted" => require(
                accepted.insert(key) && o["raw_hash"] == r["observed_hash"] && o["seq"] == r["seq"],
                "invalid acceptance",
            )?,
            "duplicate" => {
                require(num(&o["seq"])? <= num(&r["seq"])?, "premature duplicate")?;
                duplicates += 1;
            }
            _ => return Err("unsupported or conflicting receipt".into()),
        }
    }
    require(
        accepted == observed && seen.len() == deliveries.len(),
        "incomplete receipts",
    )?;
    Ok(
        json!({"observations":observed.len(),"deliveries":seen.len(),"accepted":accepted.len(),"duplicate":duplicates}),
    )
}

fn exclusion(o: &V, event: &str, draft: &V) -> Result<Option<&'static str>> {
    let (source, measure, unit, station) = if draft["template"] == "watch/1" {
        let watch = &draft["watch"];
        (
            text(&watch["source"])?,
            text(&watch["measure"])?,
            text(&watch["unit"])?,
            Some(text(&watch["station"])?),
        )
    } else if event == PIER {
        ("Festival", "acts", "acts", None)
    } else {
        ("HarborDesk", "high-F", "F", Some("Field"))
    };
    Ok(if o["source"] != source {
        Some("source")
    } else if o["measure"] != measure {
        Some("measure")
    } else if o["unit"] != unit {
        Some("unit")
    } else if station.is_some_and(|s| o["station"] != s) {
        Some("station")
    } else if o["status"] != "final" {
        Some("status")
    } else if num(&o["published"])? > num(&o["received"])? {
        Some("clock")
    } else {
        None
    })
}

// Each decision carries a knowledge position and a clock cutoff. Advance
// both gates independently, preserving input order even for delayed reports.
#[derive(Default)]
struct Frame<'a> {
    next: usize,
    through: u64,
    queued: BTreeSet<(u64, usize)>,
    visible: BTreeMap<usize, &'a V>,
    excluded: BTreeMap<&'a str, &'static str>,
    values: BTreeMap<i64, usize>,
}
impl<'a> Frame<'a> {
    fn replay(&mut self, state: &'a V, d: &V, draft: &V, prefixes: &[String]) -> Result<V> {
        let t = num(&d["minute"])?;
        let seq = num(&d["seq"])?;
        let event = text(&d["event"])?;
        let authored = draft["template"] == "watch/1";
        let (op, target) = if authored {
            require(
                d["rule"] == "watch-v1"
                    && d["criterion"] == json!({"watch":draft["watch"],"rule":draft["rule"]})
                    && draft["watch"]["event"] == event,
                "unsupported watch rule",
            )?;
            (
                text(&draft["rule"]["op"])?,
                draft["rule"]["target"].as_i64().ok_or("invalid rule")?,
            )
        } else if event == PIER && d["rule"] == "pier-v1" {
            (
                "eq",
                match draft.get("target") {
                    Some(v) => v.as_i64().ok_or("invalid target")?,
                    None => 10,
                },
            )
        } else if event == FIELD && d["rule"] == "harbor-v1" {
            ("gte", 80)
        } else {
            return Err("unsupported event or rule".into());
        };
        require(t >= self.through, "backwards decision clock")?;
        self.through = t;
        let records = array(&state["observations"])?;
        while self.next < records.len() && num(&records[self.next]["seq"])? <= seq {
            let o = &records[self.next];
            if o["event"] == event {
                self.queued.insert((num(&o["received"])?, self.next));
            }
            self.next += 1;
        }
        while self.queued.first().is_some_and(|(time, _)| *time <= t) {
            let (_, index) = self.queued.pop_first().ok_or("missing observation")?;
            let o = &records[index];
            let id = observation_id(o)?;
            self.visible.insert(index, o);
            if let Some(reason) = exclusion(o, event, draft)? {
                require(o["supersedes"].is_null(), "ineligible supersession")?;
                self.excluded.insert(id, reason);
                continue;
            }
            if !o["supersedes"].is_null() {
                let prior_id = text(&o["supersedes"])?;
                let prior = &state["records"][prior_id];
                require(
                    prior["event"] == event
                        && observation_id(prior)? == prior_id
                        && num(&prior["seq"])? < num(&o["seq"])?
                        && num(&prior["received"])? <= num(&o["received"])?
                        && exclusion(prior, event, draft)?.is_none()
                        && self.excluded.insert(prior_id, "replaced").is_none(),
                    "invalid correction identity",
                )?;
                if authored {
                    require(
                        prior["provenance"] == o["provenance"]
                            && num(&o["published"])? >= num(&prior["published"])?
                            && text(&o["correction_reason"]).is_ok(),
                        "invalid correction",
                    )?;
                } else {
                    require(
                        event == PIER
                            && o["source_record"] == "E"
                            && prior_id == "D"
                            && o["value"] == 10
                            && o["received"] == 9
                            && o["published"] == 9
                            && prior["value"] == 11
                            && prior["received"] == 8
                            && prior["published"] == 6,
                        "unapproved correction",
                    )?;
                }
                let n = prior["value"].as_i64().ok_or("invalid prior")?;
                let count = self.values.get_mut(&n).ok_or("missing previous final")?;
                *count -= 1;
                if *count == 0 {
                    self.values.remove(&n);
                }
            }
            *self
                .values
                .entry(o["value"].as_i64().ok_or("integer observation required")?)
                .or_default() += 1;
        }
        let (verdict, reason) = match self.values.len() {
            0 => ("WAIT", "no-final"),
            1 => {
                let &x = self.values.keys().next().ok_or("missing final")?;
                let yes = match op {
                    "eq" => x == target,
                    "gt" => x > target,
                    "gte" => x >= target,
                    "lt" => x < target,
                    "lte" => x <= target,
                    _ => return Err("unknown comparator".into()),
                };
                (if yes { "YES" } else { "NO" }, "agreed-final")
            }
            _ => ("REVIEW", "conflicting-finals"),
        };
        let mut outcome =
            json!({"event":event,"minute":t,"seq":seq,"verdict":verdict,"reason":reason});
        if let Some(pin) = d.get("_prefix") {
            require(
                self.visible.len() > 32
                    && ["visible", "used", "values", "excluded", "_basis"]
                        .iter()
                        .all(|field| d.get(*field).is_none()),
                "invalid compact evidence",
            )?;
            outcome["_prefix"] =
                json!({"count":self.next,"root":prefixes.get(self.next).ok_or("missing prefix")?});
            require(
                *pin == outcome["_prefix"],
                "observation commitment mismatch",
            )?;
        } else {
            let mut visible = Vec::new();
            let mut used = Vec::new();
            let mut values = Vec::new();
            for o in self.visible.values() {
                let id = observation_id(o)?;
                visible.push(id);
                if !self.excluded.contains_key(id) {
                    used.push(id);
                    values.push(&o["value"]);
                }
            }
            outcome["visible"] = json!(visible);
            outcome["used"] = json!(used);
            outcome["values"] = json!(values);
            outcome["excluded"] = json!(self.excluded);
        }
        for (k, v) in object(&outcome)? {
            require(d.get(k) == Some(v), "decision replay mismatch")?;
        }
        Ok(outcome)
    }
}

fn history(state: &V, m: &V) -> Result<(Vec<V>, V)> {
    let mut timeline = BTreeMap::new();
    let decisions = object(&state["decisions"])?;
    let mut prefixes = vec![String::new()];
    let mut prior = 0;
    for o in array(&state["observations"])? {
        let seq = num(&o["seq"])?;
        require(seq >= prior, "out-of-order observation sequence")?;
        prior = seq;
        prefixes.push(digest(&json!([prefixes.last(), o]))?);
    }
    let mut frames = BTreeMap::<(&str, &str), Frame>::new();
    let mut ordered: Vec<_> = decisions.iter().collect();
    ordered.sort_by_key(|(_, d)| d["seq"].as_u64());
    for (id, d) in ordered {
        let revision = text(&d["revision"])?;
        let event = text(&d["event"])?;
        let draft = if let Some(v) = state["definitions"].get(revision) {
            v
        } else if d["revision"] == state["revision"] {
            &state["draft"]
        } else {
            return Err("missing historical rule".into());
        };
        require(
            d["id"] == *id
                && d["schema"] == "bc.decision/1"
                && text(&d["run"]).is_ok()
                && (d.get("_prefix").is_none() || m["reader_min"] == 2),
            "unsupported decision identity or rule revision",
        )?;
        let mut row = frames
            .entry((event, revision))
            .or_default()
            .replay(state, d, draft, &prefixes)?;
        row["id"] = json!(id);
        let pos = (num(&d["seq"])?, num(&d["minute"])?, event);
        require(timeline.insert(pos, row).is_none(), "duplicate decision")?;
    }
    let mut seen = BTreeSet::new();
    let mut pending = Vec::new();
    for (key, e) in object(&state["effects"])? {
        let id = text(&e["decision"])?;
        let d = decisions.get(id).ok_or("unknown effect decision")?;
        let expected = digest(&json!([
            m["origin"],
            d["run"],
            id,
            "journal",
            d["revision"]
        ]))?;
        require(
            e["sink"] == "journal"
                && *key == expected
                && e["key"] == expected
                && e["payload_digest"] == digest(d)?
                && e["seq"] == d["seq"]
                && seen.insert(id),
            "journal identity, payload or multiplicity",
        )?;
        match text(&e["state"])? {
            "pending" => pending.push(id),
            "acknowledged" => (),
            _ => return Err("unknown journal state".into()),
        }
    }
    require(
        seen.len() == decisions.len() && m["receipt_complete"] == pending.is_empty(),
        "journal completeness mismatch",
    )?;
    let effects = json!({"acknowledged":seen.len()-pending.len(),"pending":pending.len(),"pending_decisions":pending,"journal_only":true});
    Ok((timeline.into_values().collect(), effects))
}

// V3 journal receipts close within the same chunk as their decisions.
// Retain compact input facts and indexes for cross-chunk replay. Never retain
// all JSON commands, decision bodies or projected journal rows in memory.
struct Fact {
    name: String,
    source: String,
    seq: u64,
    received: u64,
    published: u64,
    pier: bool,
    value: i64,
    exclusion: Option<&'static str>,
    supersedes: Option<String>,
    digest: String,
    root: String,
}
#[derive(Default)]
struct Gate {
    next: usize,
    through: u64,
    queued: BTreeSet<(u64, usize)>,
    visible: Vec<usize>,
    reasons: BTreeMap<String, &'static str>,
    values: BTreeMap<i64, usize>,
}
impl Gate {
    fn replay(
        &mut self,
        inputs: &[Fact],
        refs: &BTreeMap<String, usize>,
        d: &V,
        draft: &V,
    ) -> Result<V> {
        let authored = draft["template"] == "watch/1";
        let pier = authored || d["event"] == PIER;
        let minute = num(&d["minute"])?;
        let seq = num(&d["seq"])?;
        require(
            minute >= self.through
                && if authored {
                    d["event"] == draft["watch"]["event"]
                        && d["rule"] == "watch-v1"
                        && d["criterion"] == json!({"watch":draft["watch"],"rule":draft["rule"]})
                } else {
                    draft["template"] == "two-events/1"
                        && ((pier && d["rule"] == "pier-v1")
                            || (d["event"] == FIELD && d["rule"] == "harbor-v1"))
                }
                && d["id"] == format!("{}-{minute}", if pier { "d" } else { "field" }),
            "unsupported historical event or rule",
        )?;
        self.through = minute;
        // Committed and received are separate gates. Several future reports
        // may be committed before the first eligible clock boundary.
        while self.next < inputs.len() && inputs[self.next].seq <= seq {
            if inputs[self.next].pier == pier {
                self.queued.insert((inputs[self.next].received, self.next));
            }
            self.next += 1;
        }
        while self.queued.first().is_some_and(|(ts, _)| *ts <= minute) {
            let (_, i) = self
                .queued
                .pop_first()
                .ok_or("missing scheduled observation")?;
            let o = &inputs[i];
            self.visible.push(i);
            if let Some(reason) = o.exclusion {
                require(o.supersedes.is_none(), "invalid correction")?;
                self.reasons.insert(o.name.clone(), reason);
                continue;
            }
            if let Some(old) = &o.supersedes {
                let prior = &inputs[*refs.get(old).ok_or("missing predecessor")?];
                require(
                    pier && prior.pier
                        && prior.exclusion.is_none()
                        && prior.seq < o.seq
                        && if authored {
                            prior.published <= o.published && prior.received <= o.received
                        } else {
                            prior.name == "D"
                                && prior.value == 11
                                && prior.received == 8
                                && prior.published == 6
                                && o.source == "E"
                                && o.value == 10
                                && o.received == 9
                                && o.published == 9
                        }
                        && self.reasons.insert(old.clone(), "replaced").is_none(),
                    "unsupported correction",
                )?;
                let n = self
                    .values
                    .get_mut(&prior.value)
                    .ok_or("unseen predecessor")?;
                *n = n.checked_sub(1).ok_or("already corrected")?;
                if *n == 0 {
                    self.values.remove(&prior.value);
                }
            }
            *self.values.entry(o.value).or_default() += 1;
        }
        let (verdict, reason) = match self.values.len() {
            0 => ("WAIT", "no-final"),
            1 => {
                let &x = self.values.keys().next().ok_or("value missing")?;
                let yes = if authored {
                    let target = draft["rule"]["target"].as_i64().ok_or("watch target")?;
                    match text(&draft["rule"]["op"])? {
                        "eq" => x == target,
                        "gt" => x > target,
                        "gte" => x >= target,
                        "lt" => x < target,
                        "lte" => x <= target,
                        _ => return Err("unknown watch comparator".into()),
                    }
                } else if pier {
                    x == match draft.get("target") {
                        Some(n) => n.as_i64().ok_or("target")?,
                        None => 10,
                    }
                } else {
                    x >= 80
                };
                (if yes { "YES" } else { "NO" }, "agreed-final")
            }
            _ => ("REVIEW", "conflicting-finals"),
        };
        let mut row = json!({"id":d["id"],"event":d["event"],"minute":minute,"seq":seq,"verdict":verdict,"reason":reason});
        if d.get("_prefix").is_some() {
            require(
                self.visible.len() > 32
                    && self.next > 0
                    && ["visible", "used", "values", "excluded", "_basis"]
                        .iter()
                        .all(|k| d.get(*k).is_none()),
                "compact proof",
            )?;
            row["_prefix"] = json!({"count":self.next,"root":inputs[self.next-1].root});
        } else {
            let mut used = vec![];
            let mut visible = vec![];
            let mut values = vec![];
            self.visible.sort_unstable();
            for &i in &self.visible {
                let o = &inputs[i];
                visible.push(&o.name);
                if !self.reasons.contains_key(&o.name) {
                    used.push(&o.name);
                    values.push(o.value);
                }
            }
            row["visible"] = json!(visible);
            row["used"] = json!(used);
            row["values"] = json!(values);
            row["excluded"] = json!(self.reasons);
        }
        for (k, v) in object(&row)? {
            require(d.get(k) == Some(v), "historical replay mismatch")?
        }
        Ok(row)
    }
}

#[derive(Default)]
struct PagedReplay {
    seq: u64,
    head: V,
    rows: usize,
    observations: Vec<Fact>,
    refs: BTreeMap<String, usize>,
    deliveries: BTreeMap<String, String>,
    claimed: BTreeSet<String>,
    duplicates: usize,
    ids: BTreeSet<String>,
    pending: Vec<String>,
    frames: BTreeMap<(bool, String), Gate>,
    timeline: Vec<V>,
    digest: Sha256,
}
impl PagedReplay {
    fn record_inputs(&mut self, state: &V, v: &V, first: u64) -> Result<()> {
        let records = object(&v["records"])?;
        let inputs = array(&v["observations"])?;
        let mut previous = first - 1;
        let mut accepted = BTreeSet::new();
        for o in inputs {
            let name = observation_id(o)?;
            let seq = num(&o["seq"])?;
            let source = text(&o["source_record"])?;
            let event = text(&o["event"])?;
            let d = text(&o["digest"])?;
            let authored = state["draft"]["template"] == "watch/1";
            if source != name && !reserved_observation(state, source) {
                require(
                    self.refs
                        .get(source)
                        .is_some_and(|&i| self.observations[i].digest != d)
                        || state["records"]
                            .get(source)
                            .is_some_and(|r| r["seq"].as_u64().is_some_and(|s| s < seq)),
                    "unproven name collision",
                )?;
            }
            let mut body = object(o)?.clone();
            for k in ["seq", "raw_hash", "digest", "ref_id"] {
                body.remove(k);
            }
            if state["clock"] == "utc" {
                body.remove("received");
            }
            require(
                o["schema"] == "bc.observation/1"
                    && (o["provenance"] == "fictional" || o["provenance"] == "owner-private")
                    && if authored {
                        event == state["draft"]["watch"]["event"]
                            && (o.get("supersedes").is_none()
                                || text(&o["correction_reason"]).is_ok())
                    } else {
                        matches!(event, PIER | FIELD)
                    }
                    && seq > previous
                    && seq <= self.seq
                    && records.get(name) == Some(o)
                    && self
                        .refs
                        .insert(name.to_owned(), self.observations.len())
                        .is_none()
                    && digest(&V::Object(body))? == d,
                "observation identity, order or digest",
            )?;
            hex32(text(&o["raw_hash"])?)?;
            let prev = self
                .observations
                .last()
                .map(|v| v.root.as_str())
                .unwrap_or("");
            self.observations.push(Fact {
                name: name.into(),
                source: source.into(),
                seq,
                received: num(&o["received"])?,
                published: num(&o["published"])?,
                pier: authored || event == PIER,
                value: o["value"].as_i64().ok_or("integer value")?,
                exclusion: exclusion(o, event, &state["draft"])?,
                supersedes: o
                    .get("supersedes")
                    .map(text)
                    .transpose()?
                    .map(str::to_owned),
                digest: d.to_owned(),
                root: digest(&json!([prev, o]))?,
            });
            previous = seq;
        }
        for (k, d) in object(&v["deliveries"])? {
            require(
                self.deliveries.insert(k.clone(), text(d)?.into()).is_none(),
                "duplicate delivery",
            )?;
        }
        for (k, r) in records {
            if r["schema"] == "bc.observation/1" {
                require(
                    self.refs
                        .get(k)
                        .is_some_and(|&i| self.observations[i].seq >= first),
                    "orphan observation",
                )?;
                continue;
            }
            if r["record"]["schema"] == "bc.governance/1" {
                let owner = VerifyingKey::from_bytes(&hex32(text(&r["signer"])?)?)
                    .map_err(|_| "governance signer")?;
                let sig = text(&r["signature"])?;
                require(
                    sig.len() == 128 && sig.is_ascii() && r["record"]["id"] == *k,
                    "governance identity",
                )?;
                let bytes = [hex32(&sig[..64])?, hex32(&sig[64..])?].concat();
                owner
                    .verify_strict(
                        &serde_json::to_vec(&r["record"])?,
                        &Signature::from_slice(&bytes).map_err(|_| "governance length")?,
                    )
                    .map_err(|_| "governance signature")?;
                continue;
            }
            let delivery = text(&r["delivery"])?;
            let source = text(&r["source_key"])?;
            let d = self.deliveries.get(delivery).ok_or("missing delivery")?;
            let i = self
                .refs
                .get(source)
                .filter(|&&i| self.observations[i].digest == *d)
                .or_else(|| self.refs.get(&format!("obs-{d}")))
                .ok_or("missing receipt record")?;
            let o = &self.observations[*i];
            let seq = num(&r["seq"])?;
            require(
                r["schema"] == "bc.receipt/1"
                    && r["receipt"] == *k
                    && (first..=self.seq).contains(&seq)
                    && seq >= o.seq
                    && source == o.source
                    && *d == o.digest
                    && (r["received"] == o.received
                        || (state["clock"] == "utc" && r["disposition"] == "duplicate")),
                "receipt binding",
            )?;
            hex32(text(&r["observed_hash"])?)?;
            self.claimed.insert(delivery.to_owned());
            match text(&r["disposition"])? {
                "accepted" => require(
                    seq == o.seq
                        && accepted.insert(*i)
                        && records[&o.name]["raw_hash"] == r["observed_hash"],
                    "invalid acceptance",
                )?,
                "duplicate" => self.duplicates += 1,
                _ => return Err("unresolved receipt".into()),
            }
        }
        require(accepted.len() == inputs.len(), "missing acceptance")?;
        for (k, r) in object(&v["captured"])? {
            let x = &r["receipt"];
            if x["schema"] == "bc.receipt/1" {
                require(
                    k.strip_suffix(".json") == x["delivery"].as_str()
                        && records.get(text(&x["receipt"])?) == Some(x)
                        && r["hash"] == x["observed_hash"],
                    "capture binding",
                )?;
            }
        }
        Ok(())
    }

    fn chunk(&mut self, state: &V, m: &V, v: &V, pin: Option<&V>) -> Result<()> {
        let first = self.seq + 1;
        let commits = array(&v["commits"])?;
        let traces = array(&v["traces"])?;
        require(commits.len() == traces.len(), "missing trace")?;
        for k in [
            "commits",
            "traces",
            "observations",
            "records",
            "captured",
            "deliveries",
            "decisions",
            "effects",
        ] {
            let count = match k {
                "commits" | "traces" | "observations" => array(&v[k])?.len(),
                _ => object(&v[k])?.len(),
            };
            self.rows = self.rows.checked_add(count).ok_or("row overflow")?;
            require(self.rows <= 2_000_000, "row budget")?;
            if let Some(p) = pin {
                require(p["counts"][k] == count, "history count")?;
            }
        }
        if let Some(p) = pin {
            require(
                p["start"] == first
                    && p["prior"] == self.head
                    && !commits.is_empty()
                    && object(v)?.len() == 8,
                "history page start",
            )?;
        }
        for (c, t) in commits.iter().zip(traces) {
            self.seq += 1;
            let mut body = object(c)?.clone();
            let expected = body.remove("digest").ok_or("command digest")?;
            require(
                c["seq"] == self.seq
                    && c["previous"] == self.head
                    && digest(&V::Object(body))? == expected
                    && t["seq"] == self.seq
                    && c["trace_digest"] == digest(t)?
                    && c["trace_id"] == t["trace_id"]
                    && t["op"] == c["op"]
                    && t["writes"] == c["writes"],
                "history command or trace",
            )?;
            self.head = expected;
        }
        self.record_inputs(state, v, first)?;
        let decisions = object(&v["decisions"])?;
        let effects = object(&v["effects"])?;
        require(effects.len() == decisions.len(), "decision count")?;
        if let Some(p) = pin {
            let lower = decisions
                .values()
                .filter_map(|r| r["minute"].as_u64())
                .min();
            let upper = decisions
                .values()
                .filter_map(|r| r["minute"].as_u64())
                .max();
            let guided = ["A", "B", "C", "D", "E", "F", "G", "H"]
                .iter()
                .any(|&k| v["records"].get(k).is_some());
            require(
                p["through"] == self.seq
                    && p["head"] == self.head
                    && p["min_minute"] == json!(lower)
                    && p["max_minute"] == json!(upper)
                    && p["guided"] == guided
                    && (p["run"].is_null() || decisions.values().all(|d| d["run"] == p["run"]))
                    && self
                        .observations
                        .last()
                        .is_some_and(|o| p["obs_root"] == o.root),
                "history page end or indexes",
            )?;
        }
        let mut ordered = decisions.iter().collect::<Vec<_>>();
        ordered
            .sort_by_key(|(_, d)| (d["seq"].as_u64(), d["minute"].as_u64(), d["event"].as_str()));
        let mut seen_acks = BTreeSet::new();
        for (id, d) in ordered {
            let revision = text(&d["revision"])?;
            let draft = state["definitions"]
                .get(revision)
                .ok_or("missing revision")?;
            let seq = num(&d["seq"])?;
            require(
                (first..=self.seq).contains(&seq)
                    && d["id"] == *id
                    && d["schema"] == "bc.decision/1"
                    && text(&d["run"]).is_ok()
                    && self.ids.insert(id.clone()),
                "decision identity",
            )?;
            let gate = self
                .frames
                .entry((
                    draft["template"] == "watch/1" || d["event"] == PIER,
                    revision.to_owned(),
                ))
                .or_default();
            let row = gate.replay(&self.observations, &self.refs, d, draft)?;
            let k = digest(&json!([m["origin"], d["run"], id, "journal", revision]))?;
            let e = effects.get(&k).ok_or("missing output")?;
            require(
                e["key"] == k
                    && e["sink"] == "journal"
                    && e["decision"] == *id
                    && e["payload_digest"] == digest(d)?
                    && e["seq"] == seq,
                "output identity",
            )?;
            match text(&e["state"])? {
                "acknowledged" => {
                    let ack = num(&e["ack_seq"])?;
                    require(
                        ack > seq
                            && ack <= self.seq
                            && seen_acks.insert(ack)
                            && text(&e["acknowledged_at"]).is_ok(),
                        "ack position",
                    )?;
                    let cmd = &commits[(ack - first) as usize];
                    require(
                        (cmd["op"] == "journal.ack" && cmd["writes"] == json!([k]))
                            || (cmd["op"] == "output.reconcile" && e.get("proof").is_some()),
                        "missing ack",
                    )?;
                }
                "pending" if pin.is_none() => self.pending.push(id.to_owned()),
                _ => return Err("journal state".into()),
            }
            self.digest.update(serde_json::to_vec(&row)?);
            self.digest.update(b"\n");
            if self.timeline.len() == 32 {
                self.timeline.remove(16);
            }
            self.timeline.push(row);
        }
        Ok(())
    }
}

// Evidence chain records (bc.record/1) carried in the `ledger` field. This is
// an independent check written against the published contract only: keys,
// digests, contiguous revisions, supersession, parents, lineage, tombstones
// and lawful omissions, which must each be named in the manifest exclusions.
fn ledger(state: &V, m: &V, origin: &str) -> Result<Option<V>> {
    let Some(book) = state.get("ledger") else {
        return Ok(None);
    };
    let book = object(book)?;
    const FAMILIES: [&str; 7] = [
        "purpose",
        "sense",
        "interpret",
        "decide",
        "act",
        "learn",
        "govern",
    ];
    const CLASSES: [&str; 5] = [
        "fictional",
        "public",
        "owner-private",
        "licensed",
        "restricted",
    ];
    let excluded: BTreeSet<&str> = array(&m["excluded"])?
        .iter()
        .filter_map(V::as_str)
        .collect();
    let mut revs: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    let mut families: BTreeMap<&str, u64> = BTreeMap::new();
    let (mut verified, mut omitted, mut tombstones, mut withdrawals, mut invalidations) =
        (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut root = Sha256::new();
    for (key, r) in book {
        require(r["schema"] == "bc.record/1", "unknown record schema")?;
        let id = text(&r["id"])?;
        let rev = num(&r["rev"])?;
        require(rev >= 1 && *key == format!("{id}@{rev}"), "record key")?;
        require(r["project"] == origin, "record from another lineage")?;
        let family = text(&r["family"])?;
        require(FAMILIES.contains(&family), "record family")?;
        let d = text(&r["digest"])?;
        hex32(d)?;
        if let Some(o) = r.get("omitted") {
            // A lawful omission keeps identity and digest, never the body.
            let reason = text(&o["reason"])?;
            require(
                r.get("body").is_none() && excluded.contains(format!("{reason}-{id}").as_str()),
                "omission not disclosed by the manifest",
            )?;
            omitted += 1;
        } else {
            let mut c = r.clone();
            object(&c)?;
            c.as_object_mut().ok_or("record")?.remove("digest");
            require(digest(&c)? == d, "record digest")?;
            for (ptr, class) in object(&r["classification"])? {
                require(
                    ptr.starts_with('/') && class.as_str().is_some_and(|x| CLASSES.contains(&x)),
                    "field classification",
                )?;
            }
            require(
                r["rights"]["purposes"].is_array() && r["rights"]["transfer"].is_boolean(),
                "record rights",
            )?;
            if r["tombstone"] == true {
                require(
                    r["body"] == json!({}) && r["reason"] == "retraction",
                    "tombstone",
                )?;
                tombstones += 1;
            }
            match r["body_schema"].as_str() {
                Some("bc.withdrawal/1") => withdrawals += 1,
                Some("bc.invalidation/1") => invalidations += 1,
                _ => {}
            }
            verified += 1;
        }
        require(
            !text(&r["times"]["known"]["utc"])?.is_empty(),
            "knowledge time",
        )?;
        for p in array(&r["parents"])? {
            require(book.contains_key(text(p)?), "missing parent")?;
        }
        if let Some(sup) = r.get("supersedes") {
            let sup = text(sup)?;
            require(book.contains_key(sup), "superseded record missing")?;
            if rev > 1 {
                require(sup == format!("{id}@{}", rev - 1), "revision chain")?;
            }
        } else {
            require(rev == 1, "revision without supersession")?;
        }
        revs.entry(id).or_default().push(rev);
        *families.entry(family).or_default() += 1;
        root.update(key.as_bytes());
        root.update(b"\n");
        root.update(d.as_bytes());
        root.update(b"\n");
    }
    for v in revs.values_mut() {
        v.sort_unstable();
        require(v.iter().copied().eq(1..=v.len() as u64), "revision gap")?;
    }
    let vintages = revs.values().map(Vec::len).max().unwrap_or(0);
    Ok(Some(
        json!({"records":book.len(),"ids":revs.len(),"digests_verified":verified,"omitted":omitted,
        "tombstones":tombstones,"withdrawals":withdrawals,"invalidations":invalidations,"max_vintages":vintages,
        "families":families,"ledger_root":format!("{:x}", root.finalize())}),
    ))
}

fn verify(p: &Pins, include_state: bool) -> Result<V> {
    let m = signed_manifest(p)?;
    let objects = read_objects(p.root, &m)?;
    let (rows, state) = rows_from_segments(p, &m, &objects)?;
    let count = rows.len();
    let mut parts = objects
        .index
        .iter()
        .filter_map(|(d, (kind, _))| (kind == "history-part").then_some(d.as_str()))
        .collect::<BTreeSet<_>>();
    let mut sample = None;
    let (commands, inputs, effects, decisions, timeline) = if m["reader_min"] == 3 {
        let entries = array(&state["_history"])?;
        let end = num(&entries.last().ok_or("missing history pages")?["through"])?;
        require(
            end <= p.through && !parts.is_empty(),
            "impossible history extent",
        )?;
        verify_membership(&m, rows, &objects, end)?;
        let mut replay = PagedReplay::default();
        for pin in entries {
            require(
                parts.remove(text(&pin["digest"])?),
                "duplicate or unknown page",
            )?;
            let raw = objects.bytes(&pin["digest"], "history-part")?;
            let chunk = canonical(&raw)?;
            drop(raw);
            replay.chunk(&state, &m, &chunk, Some(pin))?;
        }
        replay.chunk(&state, &m, &state, None)?;
        require(
            replay.head == state["head"]
                && replay.seq == p.through
                && replay
                    .observations
                    .last()
                    .is_some_and(|o| state["observation_root"] == o.root)
                && replay.claimed.len() == replay.deliveries.len(),
            "history extent or root",
        )?;
        let n = replay.ids.len();
        let inputs = json!({"observations":replay.observations.len(),"deliveries":replay.deliveries.len(),"accepted":replay.observations.len(),"duplicate":replay.duplicates});
        let effects = json!({"acknowledged":n-replay.pending.len(),"pending":replay.pending.len(),"pending_decisions":replay.pending,"journal_only":true});
        sample = Some((entries.len(), format!("{:x}", replay.digest.finalize())));
        (replay.seq as usize, inputs, effects, n, replay.timeline)
    } else {
        require(state.get("_history").is_none(), "missing page version")?;
        verify_membership(&m, rows, &objects, 0)?;
        let commands = check_commits(&state)?;
        let inputs = receipts(&state)?;
        let (timeline, effects) = history(&state, &m)?;
        (commands, inputs, effects, timeline.len(), timeline)
    };
    require(parts.is_empty(), "unreferenced history page")?;
    require(
        m["receipt_complete"] == (effects["pending"] == 0),
        "receipt completeness mismatch",
    )?;
    let working = objects.bytes(&m["working"], "working.json")?;
    let mut report = json!({
        "profile":"fictional offline practice","head":p.head,"project":p.project,"origin":p.origin,
        "through":p.through,"segments":array(&m["segments"])?.len(),"rows":count,"counts":m["counts"],
        "state_root":m["state_root"],"commit_root":m["commit_root"],"command_headers":commands,
        "working_sha256":m["working"],"effective_target":state["draft"]["target"],
        "inputs":inputs,"effects":effects,"decisions_replayed":decisions,"history":timeline,
        "receipt_complete":m["receipt_complete"],"live_authority":false
    });
    if let Some(chain) = ledger(&state, &m, p.origin)? {
        report["chain"] = chain;
    }
    if let Some((pages, digest)) = sample {
        report["history_sampled"] = json!(decisions > 32);
        report["history_jsonl_sha256"] = json!(digest);
        report["history_pages"] = json!(pages);
    }
    if include_state {
        report["state"] = state;
        report["working_bytes"] = json!(working);
    }
    Ok(report)
}

#[cfg(test)]
pub fn decode_for_test(root: &Path, snap: &V) -> V {
    decode_for_project(root, snap, "P")
}
#[cfg(test)]
pub fn decode_for_project(root: &Path, snap: &V, project: &str) -> V {
    try_decode_for_project(root, snap, project).unwrap()
}
#[cfg(test)]
pub fn try_decode_for_project(root: &Path, snap: &V, project: &str) -> Result<V> {
    verify(
        &Pins {
            root,
            signer: snap["signer"].as_str().unwrap(),
            head: snap["manifest"].as_str().unwrap(),
            project,
            origin: project,
            through: snap["through"].as_u64().unwrap(),
            watermark: 0,
            purpose: "practice",
            status: "clear",
        },
        false,
    )
}
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    require(
        args.len() == 10 || (args.len() == 11 && args[10] == "--state"),
        "usage: reader ROOT OWNER_PUBLIC_KEY EXPECTED_HEAD PROJECT ORIGIN THROUGH 0 practice clear [--state]",
    )?;
    let p = Pins {
        root: Path::new(&args[1]),
        signer: &args[2],
        head: &args[3],
        project: &args[4],
        origin: &args[5],
        through: args[6].parse()?,
        watermark: args[7].parse()?,
        purpose: &args[8],
        status: &args[9],
    };
    println!("{}", verify(&p, args.len() == 11)?);
    Ok(())
}
