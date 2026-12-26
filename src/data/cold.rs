//! Manifest v3. An ordered series of verified closed ranges precedes a
//! conventional lake tail. No page location is supplied by the manifest.
use super::*;
const ARRAYS: [&str; 3] = ["observations", "commits", "traces"];
const MAPS: [&str; 5] = ["records", "deliveries", "captured", "decisions", "effects"];
pub(super) const LIMIT: usize = 32 * MB;
pub(super) fn parts(s: &Value) -> R<&[Value]> {
    match s.get("_history") {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .filter(|a| !a.is_empty())
            .map(Vec::as_slice)
            .ok_or(BAD.into()),
    }
}
pub(super) fn page(path: &Path, h: &Value) -> R<Vec<u8>> {
    let d = sha(&h["digest"])?;
    let raw = read(&path.join(d), LIMIT)?;
    need(hash(&raw) == d, BAD)?;
    Ok(raw)
}
pub(super) fn extent(s: &Value, m: &Value, objects: &BTreeMap<&str, &Value>) -> R<u64> {
    let parts = parts(s)?;
    need((m["reader_min"] == 3) != parts.is_empty(), BAD)?;
    let mut descriptors: BTreeSet<_> = objects
        .iter()
        .filter_map(|(d, o)| (o["name"] == "history-part").then_some(*d))
        .collect();
    let mut previous = &Value::Null;
    let mut through = 0_u64;
    for p in parts {
        let first = through.checked_add(1).ok_or(BAD)?;
        through = p["through"].as_u64().ok_or(BAD)?;
        need(
            descriptors.remove(sha(&p["digest"])?)
                && p["start"] == first
                && through >= first
                && through <= n(&s["seq"])
                && &p["prior"] == previous
                && p["counts"]["commits"] == through - first + 1
                && p["counts"]["traces"] == p["counts"]["commits"],
            BAD,
        )?;
        sha(&p["head"])?;
        previous = &p["head"];
    }
    need(descriptors.is_empty(), BAD)?;
    Ok(through)
}

// A retained snapshot can end in the middle of a later closed page.
// Authenticate the common pages by digest, then compare the exact tail.
pub(super) fn extends(old: &Value, next: &Value, path: &Path) -> R<()> {
    const ERR: &str = "DIVERGED_HISTORY";
    let previous = parts(old)?;
    let current = parts(next)?;
    need(current.starts_with(previous), ERR)?;
    let mut tail = old["commits"].as_array().ok_or(ERR)?.as_slice();
    for h in &current[previous.len()..] {
        if tail.is_empty() {
            return Ok(());
        }
        let v = canonical(&page(path, h)?)?;
        let commands = v["commits"].as_array().ok_or(ERR)?;
        let take = tail.len().min(commands.len());
        need(tail[..take] == commands[..take], ERR)?;
        tail = &tail[take..];
    }
    need(
        next["commits"]
            .as_array()
            .is_some_and(|c| c.starts_with(tail)),
        ERR,
    )
}

#[derive(Default)]
struct Chain {
    seq: u64,
    head: Value,
    inputs: usize,
    root: String,
    count: usize,
    seen: BTreeMap<String, (String, u64, u64)>,
    deliveries: BTreeMap<String, String>,
    decisions: BTreeSet<String>,
}
impl Chain {
    fn rows(&mut self, v: &Value, pin: Option<&Value>) -> R<()> {
        for k in ARRAYS.into_iter().chain(MAPS) {
            let len = if ARRAYS.contains(&k) {
                v[k].as_array().ok_or(BAD)?.len()
            } else {
                v[k].as_object().ok_or(BAD)?.len()
            };
            self.count = self.count.checked_add(len).ok_or(BAD)?;
            need(self.count <= ROW_LIMIT, "LAKE_EXCEEDS_2000000_ROWS")?;
            if let Some(h) = pin {
                need(n(&h["counts"][k]) == len as u64, BAD)?;
            }
        }
        if let Some(h) = pin {
            need(
                h["start"] == self.seq + 1
                    && h["prior"] == self.head
                    && v.as_object()
                        .is_some_and(|obj| obj.len() == ARRAYS.len() + MAPS.len()),
                BAD,
            )?;
        }
        Ok(())
    }
    fn validate(&mut self, s: &Value, v: &Value, pin: Option<&Value>) -> R<()> {
        self.rows(v, pin)?;
        let start = self.seq + 1;
        let commands = v["commits"].as_array().ok_or(BAD)?;
        let traces = v["traces"].as_array().ok_or(BAD)?;
        need(commands.len() == traces.len(), BAD)?;
        for (c, t) in commands.iter().zip(traces) {
            self.seq += 1;
            let mut body = c.clone();
            let d = body
                .as_object_mut()
                .ok_or(BAD)?
                .remove("digest")
                .ok_or(BAD)?;
            need(
                c["seq"] == self.seq
                    && c["previous"] == self.head
                    && d == digest(&body)
                    && t["seq"] == self.seq
                    && t["trace_id"] == c["trace_id"]
                    && c["trace_digest"] == digest(t)
                    && t["op"] == c["op"]
                    && t["writes"] == c["writes"],
                BAD,
            )?;
            self.head = d;
        }
        let inputs = v["observations"].as_array().ok_or(BAD)?;
        let mut roots = vec![self.root.clone()];
        let mut previous = start - 1;
        for o in inputs {
            let seq = o["seq"].as_u64().ok_or(BAD)?;
            let name = id(o.get("ref_id").unwrap_or(&o["source_record"]))?;
            let mut body = o.clone();
            for k in ["seq", "raw_hash", "digest", "ref_id"] {
                body.as_object_mut().ok_or(BAD)?.remove(k);
            }
            if s["clock"] == "utc" {
                body.as_object_mut().ok_or(BAD)?.remove("received");
            }
            need(
                seq > previous
                    && seq <= self.seq
                    && o["schema"] == "bc.observation/1"
                    && crate::domain::known_origin(o)
                    && o["digest"] == digest(&body)
                    && v["records"][name] == *o
                    && self
                        .seen
                        .insert(
                            name.to_owned(),
                            (
                                sha(&o["digest"])?.into(),
                                seq,
                                o["received"].as_u64().ok_or(BAD)?,
                            ),
                        )
                        .is_none(),
                BAD,
            )?;
            previous = seq;
            self.root = digest(&json!([self.root, o]));
            roots.push(self.root.clone());
        }
        for (name, d) in v["deliveries"].as_object().ok_or(BAD)? {
            need(
                self.deliveries
                    .insert(name.clone(), sha(d)?.into())
                    .is_none(),
                BAD,
            )?;
        }
        let mut accepted = BTreeSet::new();
        for (name, r) in v["records"].as_object().ok_or(BAD)? {
            if r["schema"] != "bc.receipt/1" {
                continue;
            }
            let seq = n(&r["seq"]);
            let delivery = id(&r["delivery"])?;
            need(
                r["receipt"] == *name && seq >= start && seq <= self.seq,
                BAD,
            )?;
            if r["disposition"] == "conflict" {
                continue;
            }
            let d = self.deliveries.get(delivery).ok_or(BAD)?;
            let source = id(&r["source_key"])?;
            let reference = if self.seen.get(source).is_some_and(|x| &x.0 == d) {
                source.to_owned()
            } else {
                format!("obs-{d}")
            };
            let (fingerprint, received_at, minute) = self.seen.get(&reference).ok_or(BAD)?;
            need(
                fingerprint == d
                    && seq >= *received_at
                    && (r["received"] == *minute
                        || (s["clock"] == "utc" && r["disposition"] == "duplicate")),
                BAD,
            )?;
            if r["disposition"] == "accepted" {
                need(
                    *received_at == seq
                        && r["observed_hash"] == v["records"][&reference]["raw_hash"]
                        && accepted.insert(reference),
                    BAD,
                )?;
            } else {
                need(r["disposition"] == "duplicate", BAD)?;
            }
        }
        need(accepted.len() == inputs.len(), BAD)?;
        for (name, item) in v["captured"].as_object().ok_or(BAD)? {
            let r = &item["receipt"];
            if r["schema"] == "bc.receipt/1" {
                need(
                    name.strip_suffix(".json") == r["delivery"].as_str()
                        && v["records"][id(&r["receipt"])?] == *r
                        && item["hash"] == r["observed_hash"],
                    BAD,
                )?;
            }
        }
        let decisions = v["decisions"].as_object().ok_or(BAD)?;
        let effects = v["effects"].as_object().ok_or(BAD)?;
        need(effects.len() == decisions.len(), BAD)?;
        let mut acks = BTreeSet::new();
        for (name, d) in decisions {
            let seq = d["seq"].as_u64().ok_or(BAD)?;
            need(
                d["id"] == *name
                    && d["schema"] == "bc.decision/1"
                    && seq >= start
                    && seq <= self.seq
                    && self.decisions.insert(name.clone()),
                BAD,
            )?;
            if let Some(p) = d.get("_prefix") {
                let here = inputs.partition_point(|o| n(&o["seq"]) <= seq);
                need(
                    *p == json!({"count":self.inputs+here,"root":roots[here]})
                        && ["visible", "used", "values", "excluded", "_basis"]
                            .iter()
                            .all(|k| d.get(*k).is_none()),
                    BAD,
                )?;
            }
            let key = digest(&json!([
                origin(s)?,
                d["run"],
                name,
                "journal",
                d["revision"]
            ]));
            let e = effects.get(&key).ok_or(BAD)?;
            need(
                e["decision"] == *name
                    && e["sink"] == "journal"
                    && e["key"] == key
                    && e["seq"] == seq
                    && e["payload_digest"] == digest(d),
                BAD,
            )?;
            if e["state"] == "acknowledged" {
                let ack = n(&e["ack_seq"]);
                need(
                    ack > seq
                        && ack <= self.seq
                        && acks.insert(ack)
                        && e["acknowledged_at"].is_string(),
                    BAD,
                )?;
                let c = &commands[(ack - start) as usize];
                need(
                    (c["op"] == "journal.ack" && c["writes"] == json!([key]))
                        || (c["op"] == "output.reconcile" && e.get("proof").is_some()),
                    BAD,
                )?;
            } else {
                need(
                    pin.is_none() && matches!(e["state"].as_str(), Some("pending" | "abandoned")),
                    BAD,
                )?;
            }
        }
        self.inputs += inputs.len();
        if let Some(h) = pin {
            let low = decisions
                .values()
                .filter_map(|d| d["minute"].as_u64())
                .min();
            let high = decisions
                .values()
                .filter_map(|d| d["minute"].as_u64())
                .max();
            let guided = ["A", "B", "C", "D", "E", "F", "G", "H"]
                .iter()
                .any(|k| v["records"].get(*k).is_some());
            need(
                h["through"] == self.seq
                    && h["head"] == self.head
                    && h["obs_root"] == self.root
                    && h["min_minute"] == json!(low)
                    && h["max_minute"] == json!(high)
                    && h["guided"] == guided
                    && (h["run"].is_null() || decisions.values().all(|d| d["run"] == h["run"])),
                BAD,
            )?;
        }
        Ok(())
    }
}
pub(super) fn verify(b: &Bundle) -> R<()> {
    let s = &b.state;
    let mut chain = Chain::default();
    for h in parts(s)? {
        let p = canonical(&page(&b.pack.dir.join("objects/sha256"), h)?)?;
        chain.validate(s, &p, Some(h))?;
    }
    chain.validate(s, s, None)?;
    need(
        s["seq"] == chain.seq && s["head"] == chain.head && s["observation_root"] == chain.root,
        BAD,
    )
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../tools/lake_reader.rs"]
mod reader;

#[cfg(test)]
#[test]
fn immutable_prefix_tail_compact_duplicate_and_offline_restore() {
    use super::tests::Scratch;
    use crate::{append, domain, history};
    fn commit(s: &mut Value, op: &str, writes: Value) {
        let trace =
            json!({"seq":s["seq"],"trace_id":format!("trace-{}",s["seq"]),"op":op,"writes":writes});
        append(s, op, &trace);
    }
    let input = |m: u64| {
        let mut row = domain::scenario(if m % 2 == 1 { "C" } else { "H" }).unwrap();
        row["source_record"] = json!(format!("v{m}"));
        row["received"] = json!(m);
        row["published"] = json!(m - 1);
        row
    };
    let home = Scratch::new();
    let root = &home.0;
    let mut s = crate::project("P", json!({"template":"two-events/1","target":10}));
    mkdir(&root.join("projects")).unwrap();
    crate::install(root, &mut s, None).unwrap();
    s["checkpoint"] = json!("cp-1");
    s["generation"] = json!(1);
    s["clock"] = json!("practice");
    s["run"] = json!("alpha");
    s["actor"] = json!("owner");
    let mut index = history::Index::default();
    let mut receipt = PathBuf::new();
    for m in 1..=257 {
        let row = input(m);
        let delivery = format!("v{m}");
        let raw = digest(&row);
        s["seq"] = json!(n(&s["seq"]) + 1);
        let r = domain::capture_indexed(&mut s, &delivery, row, &raw, &index).unwrap();
        s["captured"][format!("{delivery}.json")] = json!({"hash":raw,"receipt":r,"seq":s["seq"]});
        commit(&mut s, "input.submit", r);
        s["seq"] = json!(n(&s["seq"]) + 1);
        let decided = domain::decide(&mut s, m).unwrap();
        commit(&mut s, "practice.advance", decided);
        let pending = s["effects"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, e)| e["state"] == "pending")
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        assert_eq!(pending.len(), 2);
        for k in pending {
            let d = s["effects"][&k]["decision"].as_str().unwrap();
            let file = root.join("projects/P/journal").join(format!("{k}.json"));
            fs::write(&file, s["decisions"][d].to_string()).unwrap();
            if m == 1 {
                receipt = file;
            }
            s["seq"] = json!(n(&s["seq"]) + 1);
            s["effects"][&k]["state"] = json!("acknowledged");
            s["effects"][&k]["ack_seq"] = s["seq"].clone();
            s["effects"][&k]["acknowledged_at"] = json!(now());
            commit(&mut s, "journal.ack", json!([k]));
        }
        if m == 70 {
            let old = handle("snapshot.create", &json!({}), &mut s, root).unwrap();
            assert_eq!(pinned(root, &s, &old).unwrap().manifest["reader_min"], 2);
        }
        if m == 256 {
            assert!(history::rotate(root, &mut s).unwrap());
            index.sync(root, &s).unwrap();
            let empty = handle("snapshot.create", &json!({}), &mut s, root).unwrap();
            assert_eq!(empty["through"], 1024);
            assert_eq!(pinned(root, &s, &empty).unwrap().manifest["reader_min"], 3);
        }
    }
    let first = input(1);
    let raw = digest(&first);
    s["seq"] = json!(n(&s["seq"]) + 1);
    let r = domain::capture_indexed(&mut s, "again", first, &raw, &index).unwrap();
    assert_eq!(r["disposition"], "duplicate");
    commit(&mut s, "input.submit", r);
    let snap = handle("snapshot.create", &json!({}), &mut s, root).unwrap();
    let mut args =
        json!({"snapshot":snap["snapshot"],"depth":"semantic","dest":"copy","partitions":["all"]});
    handle("snapshot.verify", &args, &mut s, root).unwrap();
    let compact = handle("lake.compact", &args, &mut s, root).unwrap();
    assert_eq!(compact["equivalence"], snap["commit_root"]);
    args["snapshot"] = compact["replacement"].clone();
    let meta = s["snapshots"][id(&args["snapshot"]).unwrap()].clone();
    assert_eq!(meta["state_root"], snap["state_root"]);
    handle("backup.create", &args, &mut s, root).unwrap();
    let copy = root.join("files/copy");
    let result = reader::decode_for_test(&copy, &meta);
    assert_eq!(result["history_pages"], 1);
    assert_eq!(result["inputs"]["accepted"], 257);
    assert_eq!(result["inputs"]["duplicate"], 1);
    assert_eq!(result["decisions_replayed"], 514);
    assert_eq!(result["effects"]["acknowledged"], 514);
    assert_eq!(result["history"].as_array().unwrap().len(), 32);
    let d = sha(&s["_history"][0]["digest"]).unwrap();
    let local = root.join("history").join(d);
    let object = copy.join("objects/sha256").join(d);
    let original = fs::read(&object).unwrap();
    fs::remove_file(&local).unwrap();
    let restore = json!({"backup":"copy","binding":"local","dest":"Q"});
    fs::write(&object, b"altered").unwrap();
    assert!(handle("backup.restore", &restore, &mut json!({}), root).is_err());
    assert!(!local.exists());
    fs::write(&object, &original).unwrap();
    let mut restored = handle("backup.restore", &restore, &mut json!({}), root).unwrap();
    let mut q = restored["_project"].take();
    assert_eq!(fs::read(&local).unwrap(), original);
    assert_eq!(q["offline"], true);
    assert_eq!(q["state"], "Stopped");
    assert!(q["worker_grant"].is_null());
    assert_eq!(q["_history"], s["_history"]);
    assert_eq!(q["decision_tally"], s["decision_tally"]);
    crate::install(root, &mut q, restored["_working"].as_str()).unwrap();
    let mut world = json!({"projects":{"P":s,"Q":q},"policy":1,"grants":{}});
    let retire = json!({"subject":"w-P","change":{"retire_to":"Q","snapshot":meta["snapshot"],"generation":1},"reason":"handover"});
    let accept = json!({"subject":"w-Q","change":{"successor_of":"P","snapshot":meta["snapshot"],"generation":1},"reason":"handover"});
    s["seq"] = json!(n(&s["seq"]) + 1);
    successor(root, &mut world, &mut s, &retire).unwrap();
    commit(&mut s, "access.change", json!([]));
    world["projects"]["P"] = s.clone();
    q["actor"] = json!("owner");
    q["seq"] = json!(n(&q["seq"]) + 1);
    let before = fs::read(&receipt).unwrap();
    // No mixture of a different owner state, lake pointer or page may
    // consume activation authority. A failed check must leave both untouched.
    let target_before = q.clone();
    let world_before = world.clone();
    let mut mixed = q.clone();
    mixed["_history"][0]["digest"] = json!(hash(b"different history"));
    let mixed_before = mixed.clone();
    assert!(successor(root, &mut world, &mut mixed, &accept).is_err());
    assert_eq!(mixed, mixed_before);
    assert_eq!(world, world_before);
    world["projects"]["Q"] = mixed.clone();
    let mismatched_db = world.clone();
    assert!(successor(root, &mut world, &mut mixed, &accept).is_err());
    assert_eq!(world, mismatched_db);
    assert_eq!(mixed, mixed_before);
    world = world_before.clone();
    let lake_head = lake(root, &s).unwrap().join("HEAD");
    let correct_head = fs::read(&lake_head).unwrap();
    fs::write(&lake_head, hash(b"another copy")).unwrap();
    assert!(successor(root, &mut world, &mut q, &accept).is_err());
    assert_eq!(q, target_before);
    assert_eq!(world, world_before);
    fs::write(&lake_head, correct_head).unwrap();
    fs::write(&local, b"inconsistent page").unwrap();
    assert!(successor(root, &mut world, &mut q, &accept).is_err());
    assert_eq!(q, target_before);
    assert_eq!(world, world_before);
    assert_eq!(fs::read(&local).unwrap(), b"inconsistent page");
    fs::write(&local, &original).unwrap();
    fs::write(&receipt, b"broken receipt").unwrap();
    assert_eq!(
        successor(root, &mut world, &mut q, &accept).unwrap_err(),
        "SUCCESSION_HELD"
    );
    assert!(q["worker_grant"].is_null());
    fs::write(receipt, before).unwrap();
    successor(root, &mut world, &mut q, &accept).unwrap();
    assert_eq!(q["worker_grant"], "w-Q");
    assert_eq!(
        q["local_authority"]["ranges"],
        json!([{"holder":"P","through":meta["through"]}])
    );
}
