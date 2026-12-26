//! Fixed logical boundaries. These tests exercise the same admission, decision,
//! sealed page, and replay implementations as the real-clock worker.
use super::*;

fn record(m: u64, rewrite: Option<&str>) -> Value {
    let mut row = authoring::discovery()["input_submit"]["record"].clone();
    row["source_record"] = json!(format!("count-{m}"));
    row["received"] = json!(m);
    row["published"] = json!(m);
    row["value"] = json!(if m == 2 { 11 } else { 12 });
    if let Some(old) = rewrite {
        row["supersedes"] = json!(old);
        row["correction_reason"] = json!("recount");
    }
    row
}

fn commit(s: &mut Value, op: &str, writes: Value) {
    let trace =
        json!({"seq":s["seq"],"trace_id":format!("trace-{}",s["seq"]),"op":op,"writes":writes});
    append(s, op, &trace);
}

fn offer(s: &mut Value, archive: &Index, m: u64, rewrite: Option<&str>) {
    let row = record(m, rewrite);
    s["seq"] = json!(num(&s["seq"]) + 1);
    let delivery = format!("count-{m}");
    let receipt = capture_indexed(s, &delivery, row.clone(), &digest(&row), archive).unwrap();
    assert_eq!(receipt["disposition"], "accepted");
    commit(s, "input.submit", receipt);
}

fn finish(s: &mut Value, m: u64) {
    s["seq"] = json!(num(&s["seq"]) + 1);
    let r = decide(s, m).unwrap();
    commit(s, "decision", r);
    let k = digest(&json!([
        s["id"],
        s["run"],
        format!("d-{m}"),
        "journal",
        s["revision"]
    ]));
    assert_eq!(s["effects"][&k]["state"], "pending");
    s["seq"] = json!(num(&s["seq"]) + 1);
    s["effects"][&k]["state"] = json!("acknowledged");
    s["effects"][&k]["ack_seq"] = s["seq"].clone();
    s["effects"][&k]["acknowledged_at"] = json!(now());
    commit(s, "journal.ack", json!([k]));
}

pub(crate) fn fixture() -> (PathBuf, Value) {
    let root = std::env::temp_dir().join(uid());
    fs::create_dir(&root).unwrap();
    let mut spec = authoring::discovery()["draft"].clone();
    spec["project"] = json!("Winter");
    let mut s = project("Winter", draft(&spec).unwrap());
    s["run"] = json!("local");
    s["lock"] = json!("watch-v1");
    s["clock"] = json!("practice");
    s["generation"] = json!(1);
    s["actor"] = json!("owner");
    let index = Index::default();
    for m in 1..=342 {
        offer(&mut s, &index, m, None);
        finish(&mut s, m);
        if m == 341 {
            assert!(!rotate(&root, &mut s).unwrap());
        }
    }
    (root, s)
}

#[test]
fn watch_correction_replays_both_sides_of_the_archive_boundary() {
    let (root, mut s) = fixture();
    let before = history::explain(&root, &s, "d-342").unwrap();
    assert_eq!(before["verdict"], "REVIEW");
    assert!(
        rotate(&root, &mut s).unwrap(),
        "watch crossed 1024 commits without rotating"
    );
    let mut index = Index::default();
    index.sync(&root, &s).unwrap();
    assert_eq!(history::explain(&root, &s, "d-342").unwrap(), before);
    // Replacing the first leaves the 11 as the earliest eligible value.
    // Unordered lookup must not choose one of the 340 subsequent 12s.
    let mut disputed = s.clone();
    offer(&mut disputed, &index, 343, Some("count-1"));
    finish(&mut disputed, 343);
    assert_eq!(disputed["decisions"]["d-343"]["verdict"], "REVIEW");
    assert_eq!(disputed["decision_tally"]["WinterShow"]["first"], 11);
    offer(&mut s, &index, 343, None);
    offer(&mut s, &index, 344, Some("count-2"));
    offer(&mut s, &index, 345, None);
    for (m, expected) in [(343, "REVIEW"), (344, "YES"), (345, "YES")] {
        finish(&mut s, m);
        let d = history::explain(&root, &s, &format!("d-{m}")).unwrap();
        assert_eq!(d["verdict"], expected);
        assert_eq!(d["excluded"]["count-2"] == "replaced", m >= 344);
        assert_eq!(d["visible"].as_array().unwrap().len(), m as usize);
    }
    assert_eq!(history::explain(&root, &s, "d-342").unwrap(), before);
    let arg = json!({"source":"watch","lock":"watch-v1","boundary":{"view":"known","minute":342}});
    assert_eq!(
        compat::handle("replay.run", &arg, &mut s, &root).unwrap()["decisions"][0],
        before
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn reference_index_and_query_timings() {
    let root = std::env::temp_dir().join(uid());
    fs::create_dir(&root).unwrap();
    let mut s = project("Bar", json!({"template":"two-events/1","target":10}));
    s["clock"] = json!("practice");
    s["run"] = json!("local");
    s["generation"] = json!(1);
    s["actor"] = json!("owner");
    let mut worker = Index::default();
    for m in 1..=1024 {
        let mut row = scenario(if m % 2 == 0 { "H" } else { "C" }).unwrap();
        row["received"] = json!(m);
        row["published"] = json!(m);
        row["source_record"] = json!(format!("f{m}"));
        let delivery = format!("f{m}");
        s["seq"] = json!(num(&s["seq"]) + 1);
        let r = capture_indexed(&mut s, &delivery, row.clone(), &digest(&row), &worker).unwrap();
        commit(&mut s, "input.submit", r);
        s["seq"] = json!(num(&s["seq"]) + 1);
        let r = decide(&mut s, m).unwrap();
        commit(&mut s, "decision", r.clone());
        for id in r["decisions"].as_array().unwrap() {
            let key = digest(&json!(["Bar", "local", id, "journal", "R1"]));
            s["seq"] = json!(num(&s["seq"]) + 1);
            s["effects"][&key]["state"] = json!("acknowledged");
            s["effects"][&key]["ack_seq"] = s["seq"].clone();
            commit(&mut s, "journal.ack", json!([key]));
        }
        if rotate(&root, &mut s).unwrap() {
            worker.sync(&root, &s).unwrap();
        }
    }
    assert_eq!(pages(&s).len(), 4);
    for sample in 1..=5 {
        let t = Instant::now();
        let mut api = Index::default();
        api.sync(&root, &s).unwrap();
        let rebuild_us = t.elapsed().as_micros();
        let t = Instant::now();
        worker.sync(&root, &s).unwrap();
        let warm_us = t.elapsed().as_micros();
        let t = Instant::now();
        let reply = history::explain(&root, &s, "d-1024").unwrap();
        let full_us = t.elapsed().as_micros();
        let t = Instant::now();
        worker.ensure(&root, &s).unwrap();
        let expanded = history::expand(&root, &s, "d-1024", Some(&worker.views)).unwrap();
        worker.ensure(&root, &s).unwrap();
        let indexed_us = t.elapsed().as_micros();
        assert_eq!(reply, expanded);
        let t = Instant::now();
        let cold = history::expand(&root, &s, "d-1024", None).unwrap();
        let cold_us = t.elapsed().as_micros();
        assert_eq!(reply, cold);
        assert_eq!(reply["used"].as_array().unwrap().len(), 512);
        assert_eq!(reply["verdict"], "YES");
        assert_eq!(api.records, worker.records);
        eprintln!(
            "sample={sample} rebuild_us={rebuild_us} warm_sync_us={warm_us} full_us={full_us} decisions=2048 indexed_us={indexed_us} cached_cold_us={cold_us}"
        );
    }
    fs::remove_dir_all(&root).unwrap();
}

#[allow(dead_code)]
#[path = "../../tools/lake_reader.rs"]
mod independent;

#[test]
fn archived_correction_survives_restart_rule_edit_and_independent_replay() {
    let (root, mut s) = fixture();
    fs::create_dir(root.join("projects")).unwrap();
    fs::create_dir(root.join("files")).unwrap();
    install(&root, &mut s, None).unwrap();
    s["checkpoint"] = json!("anchor");
    let mut index = Index::default();
    assert!(rotate(&root, &mut s).unwrap());
    index.sync(&root, &s).unwrap();
    let before = history::explain(&root, &s, "d-342").unwrap();
    for (k, v, code) in [
        ("source", json!("other"), "REVIEW_REQUIRED"),
        ("unit", json!("other"), "REVIEW_REQUIRED"),
        ("provenance", json!("other"), "INVALID_OBSERVATION"),
        ("published", json!(1), "REVIEW_REQUIRED"),
        ("status", json!("draft"), "REVIEW_REQUIRED"),
    ] {
        let mut row = record(343, Some("count-2"));
        row[k] = v;
        assert_eq!(
            capture_indexed(&mut s, "negative", row, "hash", &index).unwrap_err(),
            code
        );
    }
    // Same sealed item accepted no more than once, even on another ingress route.
    let old = record(2, None);
    s["seq"] = json!(num(&s["seq"]) + 1);
    let receipt = capture_indexed(&mut s, "retry", old.clone(), &digest(&old), &index).unwrap();
    assert_eq!(receipt["disposition"], "duplicate");
    commit(&mut s, "input.submit", receipt);
    let mut conflict = old.clone();
    conflict["value"] = json!(999);
    assert_eq!(
        capture_indexed(&mut s.clone(), "different", conflict, "x", &index).unwrap()["disposition"],
        "conflict"
    );
    offer(&mut s, &index, 343, Some("count-2"));
    finish(&mut s, 343);
    assert_eq!(s["decisions"]["d-343"]["verdict"], "YES");
    s["draft"]["rule"]["op"] = json!("gt");
    s["definitions"]["R2"] = s["draft"].clone();
    s["rev"] = json!(2);
    s["revision"] = json!("R2");
    s["seq"] = json!(num(&s["seq"]) + 1);
    commit(&mut s, "project.apply", json!({"revision":"R2"}));
    for m in 344..=684 {
        offer(&mut s, &index, m, None);
        finish(&mut s, m);
    }
    assert!(rotate(&root, &mut s).unwrap());
    let db = Database::create(root.join("owner.redb")).unwrap();
    save(&root, &db, &json!({"projects":{"Winter":s}})).unwrap();
    let mut s = load(&root, &db).unwrap()["projects"]["Winter"].take();
    let mut fresh = Index::default();
    fresh.sync(&root, &s).unwrap();
    assert_eq!(history::explain(&root, &s, "d-342").unwrap(), before);
    assert_eq!(
        history::explain(&root, &s, "d-343").unwrap()["verdict"],
        "YES"
    );
    assert_eq!(
        history::explain(&root, &s, "d-344").unwrap()["verdict"],
        "NO"
    );
    let again = record(685, Some("count-2"));
    assert_eq!(
        capture_indexed(&mut s, "again", again, "x", &fresh).unwrap_err(),
        "REVIEW_REQUIRED"
    );
    offer(&mut s, &fresh, 685, Some("count-343"));
    finish(&mut s, 685);
    let d = history::explain(&root, &s, "d-685").unwrap();
    for id in ["d-1", "d-342", "d-343", "d-344", "d-685"] {
        let original = history::explain(&root, &s, id).unwrap();
        let accelerated = history::expand(&root, &s, id, Some(&fresh.views)).unwrap();
        assert_eq!(original, accelerated);
        assert_eq!(original, history::expand(&root, &s, id, None).unwrap());
    }
    assert_eq!(d["excluded"]["count-343"], "replaced");
    assert_eq!(d["excluded"]["count-2"], "replaced");
    let snap = data::handle("snapshot.create", &json!({}), &mut s, &root).unwrap();
    let args = json!({"snapshot":snap["snapshot"],"depth":"semantic","dest":"mirror","partitions":["all"]});
    data::handle("snapshot.verify", &args, &mut s, &root).unwrap();
    data::handle("backup.create", &args, &mut s, &root).unwrap();
    let meta = &s["snapshots"][st(&snap["snapshot"])];
    let report = independent::decode_for_project(&root.join("files/mirror"), meta, "Winter");
    assert_eq!(report["effects"]["acknowledged"], 685);
    assert_eq!(report["history_pages"], 2);
    assert_eq!(report["inputs"]["duplicate"], 1);
    drop(db);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn disposable_index_never_overrides_the_committed_history_or_writer_epoch() {
    let (root, mut s) = fixture();
    assert!(rotate(&root, &mut s).unwrap());
    let part = &pages(&s)[0];
    let canonical = path(&root, part).unwrap();
    let file = root.join("admission-v1").join(st(&part["admission_v1"]));
    let original = fs::read(&file).unwrap();
    assert_eq!(hash(&original), part["admission_v1"]);
    let mut hot = Index::default();
    hot.sync(&root, &s).unwrap();
    hot.ensure(&root, &s).unwrap();
    let mut moved = s.clone();
    moved["id"] = json!("Another");
    assert!(hot.ensure(&root, &moved).is_err());
    moved = s.clone();
    moved["generation"] = json!(2);
    assert!(hot.ensure(&root, &moved).is_err());
    moved = s.clone();
    moved["_history"][0]["prior"] = json!("wrong");
    assert!(hot.sync(&root, &moved).is_err());
    assert!(hot.records.is_empty());
    for (attempt, bytes) in [None, Some(&original[..4]), Some(b"[]".as_slice())]
        .into_iter()
        .enumerate()
    {
        match bytes {
            None => fs::remove_file(&file).unwrap(),
            Some(payload) => fs::write(&file, payload).unwrap(),
        }
        hot = Index::default();
        let start = Instant::now();
        hot.sync(&root, &s).unwrap();
        eprintln!(
            "rebuild={attempt} elapsed_us={} sidecar_bytes={}",
            start.elapsed().as_micros(),
            original.len()
        );
        assert_eq!(fs::read(&file).unwrap(), original);
        assert_eq!(hot.records.len(), 684);
        assert_eq!(hot.finals.len(), 342);
        let r = record(2, None);
        assert_eq!(
            capture_indexed(&mut s.clone(), "again", r.clone(), &digest(&r), &hot).unwrap()["disposition"],
            "duplicate"
        );
    }
    let mut damaged = fs::read(&canonical).unwrap();
    damaged[0] ^= 1;
    fs::write(&canonical, &damaged).unwrap();
    assert!(hot.ensure(&root, &s).is_err());
    assert!(Index::default().sync(&root, &s).is_err());
    fs::remove_dir_all(&root).unwrap();
}
