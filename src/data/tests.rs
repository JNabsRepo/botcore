use super::*;
use crate::domain::{capture, decide, scenario};
pub(super) struct Scratch(pub(super) PathBuf);
impl Scratch {
    pub(super) fn new() -> Self {
        let p = std::env::temp_dir().join(format!("lake-{}", hex(&random().unwrap()[..12])));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub(super) fn fictional(root: &Path) -> Value {
    let mut s = json!({"id":"P","generation":1,"revision":"R1","actor":"owner","seq":1,"minute":0,"draft":{"template":"two-events/1","free_only":true,"target":10},"lock":"practice-v1","state":"Stopped","desired":"Stopped","run":"demo","clock":"practice","observations":[],"records":{},"decisions":{},"effects":{},"commits":[],"reviews":{},"deliveries":{},"worker_grant":"not-portable","approval":"not-portable","bindings":{"sensitive":"not-portable"}});
    put(
        &root.join("projects/P/working.json"),
        br#"{"template":"two-events/1","target":11}"#,
        false,
    )
    .unwrap();
    for (m, cues) in [(1, "A"), (2, "BF"), (5, "G"), (6, "C"), (8, "D")] {
        for cue in cues.chars() {
            let c = cue.to_string();
            let report = scenario(&c).unwrap();
            let h = digest(&report);
            capture(&mut s, &c, report, &h).unwrap();
        }
        decide(&mut s, m).unwrap();
        let mut row = json!({"seq":s["seq"],"previous":s["head"],"recorded_at":now(),"op":"practice.advance"});
        row["digest"] = json!(digest(&row));
        s["head"] = row["digest"].clone();
        s["commits"].as_array_mut().unwrap().push(row);
        s["seq"] = json!(n(&s["seq"]) + 1);
    }
    for e in s["effects"].as_object_mut().unwrap().values_mut() {
        e["state"] = json!("acknowledged")
    }
    s
}
fn snap(root: &Path, s: &mut Value) -> Value {
    handle("snapshot.create", &json!({"purpose":"practice"}), s, root).unwrap()
}
#[test]
fn closed_export_reopen_fresh_owner_and_correction() {
    let a = Scratch::new();
    let b = Scratch::new();
    let mut s = fictional(&a.0);
    let first = snap(&a.0, &mut s);
    handle(
        "snapshot.verify",
        &json!({"snapshot":first["snapshot"],"depth":"semantic"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    let export = handle(
        "project.export",
        &json!({"snapshot":first["snapshot"],"dest":"transfer","purpose":"practice"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    assert_eq!(export["manifest"], first["manifest"]);
    let signer = read(&a.0.join(".data/public"), 32).unwrap();
    fs::rename(a.0.join("files"), b.0.join("files")).unwrap();
    let args = json!({"source":"transfer","dest":"P2","bindings":[]});
    assert_eq!(
        handle("project.import", &args, &mut json!({}), &b.0).unwrap_err(),
        "UNTRUSTED_SIGNER"
    );
    put(&b.0.join(".data/trust").join(hex(&signer)), &signer, false).unwrap();
    assert_eq!(
        handle("project.import", &args, &mut json!({}), &b.0).unwrap_err(),
        "CURRENT_WITHDRAWAL_CHECK_REQUIRED"
    );
    let receipt = handle(
        "snapshot.verify",
        &json!({"snapshot":first["snapshot"],"depth":"semantic"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    let check = receipt["withdrawal_check"].clone();
    let check_path =
        b.0.join(".data/current")
            .join(hex(&signer))
            .join(sha(&first["manifest"]).unwrap());
    put(&check_path, check.to_string().as_bytes(), false).unwrap();
    let mut copy = handle("project.import", &args, &mut json!({}), &b.0).unwrap();
    assert!(copy["_working"].as_str().unwrap().contains("11"));
    let p = &mut copy["_project"];
    assert!(!p.to_string().contains("not-portable"));
    assert_eq!(p["decisions"], s["decisions"]);
    assert_eq!(p["effects"], s["effects"]);
    assert_eq!(p["decisions"]["d-6"]["verdict"], "YES");
    assert_eq!(p["decisions"]["d-8"]["verdict"], "REVIEW");
    assert_eq!(p["offline"], true);
    let c = scenario("C").unwrap();
    let r = capture(p, "C2", c.clone(), &digest(&c)).unwrap();
    assert_eq!(r["disposition"], "duplicate");
    assert_eq!(p["effects"], s["effects"]);
    for alias in ["E", "H"] {
        let e = scenario(alias).unwrap();
        capture(p, alias, e.clone(), &digest(&e)).unwrap();
    }
    decide(p, 9).unwrap();
    assert_eq!(p["decisions"]["d-9"]["verdict"], "YES");
    assert_eq!(p["decisions"]["field-9"]["verdict"], "NO");
    assert_eq!(p["decisions"]["d-8"]["verdict"], "REVIEW");
}
#[test]
fn external_clearance_binds_owner_head_current_status_and_expiry() {
    let a = Scratch::new();
    let b = Scratch::new();
    let mut s = fictional(&a.0);
    let first = snap(&a.0, &mut s);
    let d = sha(&first["manifest"]).unwrap();
    let pack = pinned(&a.0, &s, &first).unwrap();
    let m = &pack.manifest;
    let pk = key(&a.0).unwrap().verifying_key();
    let sig = hex(pk.as_bytes());
    put(&b.0.join(".data/trust").join(&sig), pk.as_bytes(), false).unwrap();
    // Copying the public half to the local key path must not create local authority.
    put(&b.0.join(".data/public"), pk.as_bytes(), false).unwrap();
    let path = b.0.join(".data/current").join(sig).join(d);
    let dir = lake(&a.0, &s).unwrap();
    for bad in [
        clearance(&a.0, m, d, 1).unwrap(),
        clearance(&a.0, m, &"0".repeat(64), crate::millis()).unwrap(),
        clearance(&a.0, m, d, crate::millis() + 100_000).unwrap(),
        {
            let mut forged = clearance(&a.0, m, d, crate::millis()).unwrap();
            forged["record"]["origin"] = json!("other");
            forged
        },
    ] {
        put(&path, bad.to_string().as_bytes(), true).unwrap();
        assert_eq!(
            load_bundle(&b.0, &dir, d).err().unwrap(),
            "CURRENT_WITHDRAWAL_CHECK_REQUIRED"
        );
    }
    handle(
        "rights.record",
        &json!({"target":"C","grant":{"local":true,"transfer":false},"reason":"withdrawn"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    assert_eq!(
        clearance(&a.0, m, d, crate::millis()).unwrap_err(),
        "RIGHTS_HELD"
    );
    let r = handle(
        "snapshot.verify",
        &json!({"snapshot":first["snapshot"],"depth":"semantic"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    assert!(r.get("withdrawal_check").is_none());
}
#[test]
fn interrupted_copy_compaction_and_corruption() {
    let a = Scratch::new();
    let mut s = fictional(&a.0);
    let first = snap(&a.0, &mut s);
    let args = json!({"snapshot":first["snapshot"],"dest":"sync"});
    let dir = a.0.join("files/sync");
    let b = pinned(&a.0, &s, &args).unwrap();
    let path = b.manifest["segments"][0]["path"].as_str().unwrap();
    put(
        &dir.join(path),
        &read(&b.pack.dir.join(path), b.pack.files[path]).unwrap(),
        false,
    )
    .unwrap();
    assert!(head(&dir).is_err());
    let receipt = handle("lake.sync", &args, &mut s, &a.0).unwrap();
    assert_eq!(receipt["reused"], 1);
    let compact = handle(
        "lake.compact",
        &json!({"snapshot":first["snapshot"],"partitions":["all"]}),
        &mut s,
        &a.0,
    )
    .unwrap();
    assert_eq!(compact["equivalence"], first["commit_root"]);
    pinned(&a.0, &s, &args).unwrap();
    s["seq"] = json!(7);
    let next = snap(&a.0, &mut s);
    let mut delta = json!({"snapshot":next["snapshot"],"dest":"sync"});
    assert_eq!(
        handle("lake.sync", &delta, &mut s, &a.0).unwrap_err(),
        "STALE_REV"
    );
    delta["parent"] = receipt["manifest"].clone();
    let sync = handle("lake.sync", &delta, &mut s, &a.0).unwrap();
    assert!(n(&sync["reused"]) > 0);
    let dir = lake(&a.0, &s).unwrap();
    let segment = dir.join(path);
    let bytes = read(&segment, MB).unwrap();
    fs::write(&segment, [0]).unwrap();
    assert!(pinned(&a.0, &s, &args).is_err());
    fs::remove_file(&segment).unwrap();
    assert!(pinned(&a.0, &s, &args).is_err());
    put(&segment, &bytes, false).unwrap();
    pinned(&a.0, &s, &args).unwrap();
}
#[test]
fn stale_backup_and_retention() {
    let a = Scratch::new();
    let mut s = fictional(&a.0);
    let first = snap(&a.0, &mut s);
    handle(
        "backup.create",
        &json!({"snapshot":first["snapshot"],"dest":"spare"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    let args = json!({"backup":"spare","dest":"P2","binding":"local"});
    let cp = handle("backup.restore", &args, &mut json!({}), &a.0).unwrap();
    handle(
        "rights.record",
        &json!({"grant":{"transfer":false,"local":true},"target":"C","reason":"withdraw"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    assert_eq!(
        handle("backup.restore", &args, &mut json!({}), &a.0).unwrap_err(),
        "RIGHTS_HELD"
    );
    let r = handle(
        "retention.apply",
        &json!({"mode":"purge","scope":["C"],"basis":"owner","policy":"test"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    assert_eq!(r["status"], "partial");
    assert!(s["records"].get("C").is_none());
    assert!(allowed(&a.0, &cp["_project"], "decision.explain").is_err());
    assert!(allowed(&a.0, &s, "run.stop").is_ok());
}
#[test]
fn local_cutover_fences_corrupt_replacement() {
    let a = Scratch::new();
    let mut s = fictional(&a.0);
    handle(
        "storage.bind",
        &json!({"role":"state","profile":"local","binding":"new"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    let first = snap(&a.0, &mut s);
    handle("storage.migrate",&json!({"source":"local","target":"new","snapshot":first["snapshot"],"profile":"local","schema":"bc.project/1"}),&mut s,&a.0).unwrap();
    let w = json!({"projects":{"P":s}});
    let mut v = store(&a.0, &w).unwrap();
    assert_ne!(v, w);
    let d = v["projects"]["P"]["digest"].as_str().unwrap().to_string();
    fetch(&a.0, &mut v).unwrap();
    assert_eq!(w, v);
    let mut cursor = store(&a.0, &v).unwrap();
    fs::remove_file(a.0.join("state/new/P").join(d)).unwrap();
    assert!(fetch(&a.0, &mut cursor).is_err());
}

#[test]
fn head_before_cursor_recovery_and_private_backup_resume() {
    let a = Scratch::new();
    let mut s = fictional(&a.0);
    handle(
        "storage.bind",
        &json!({"role":"backup","profile":"local","binding":"other"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    let mut lost = s.clone();
    let first = snap(&a.0, &mut lost);
    assert_eq!(first["through"], 5);
    assert!(s["lake_head"].is_null());
    let second = snap(&a.0, &mut s);
    assert_eq!(
        s["snapshots"][first["snapshot"].as_str().unwrap()]["recovered"],
        true
    );
    let q = json!({"snapshot":second["snapshot"],"dest":"cold"});
    let b = pinned(&a.0, &s, &q).unwrap();
    let dir = a.0.join("backup/other/cold");
    put(&dir.join("COPY"), b.pack.head.as_bytes(), false).unwrap();
    let path = b.manifest["segments"][0]["path"].as_str().unwrap();
    put(
        &dir.join(path),
        &read(&b.pack.dir.join(path), b.pack.files[path]).unwrap(),
        false,
    )
    .unwrap();
    let r = handle("backup.create", &q, &mut s, &a.0).unwrap();
    assert_eq!(r["binding"], "other");
    assert_eq!(r["reused"], 1);
    assert!(!a.0.join("files/cold").exists());
    let replay = handle(
        "backup.restore",
        &json!({"backup":"cold","binding":"other","dest":"return"}),
        &mut json!({}),
        &a.0,
    )
    .unwrap();
    assert_eq!(replay["_project"]["decisions"], s["decisions"]);
    // The recovered snapshot is the first one. Prove idempotent copy,
    // then use a genuinely different closure to test destination exclusion.
    assert_eq!(first, second);
    assert_eq!(
        handle("backup.create", &q, &mut s, &a.0).unwrap()["copied"],
        0
    );
    let another = snap(&a.0, &mut s);
    assert_ne!(first["snapshot"], another["snapshot"]);
    let prior = json!({"snapshot":another["snapshot"],"dest":"cold"});
    assert_eq!(
        handle("backup.create", &prior, &mut s, &a.0).unwrap_err(),
        "DESTINATION_BUSY"
    );
}

#[test]
fn never_resume_old_sessions_or_native_approvals_from_export() {
    let mut s = json!({"compat":{"blind":{"agent":true},"rejoin":{"reopen":"cid"},"active":{"agent":"cid"},"sessions":{"cid":{}}},"components":{"tested":{"a":"report"},"active":{"enabled":true,"alias":"kit"}},"learning":{"approvals":{"owner":"v1"},"active":true},"diagnostics":{"private":1}});
    let (mut copy, losses) = portable(&s).unwrap();
    assert!(losses.is_empty());
    assert_eq!(copy["compat"], json!({}));
    assert_eq!(copy["learning"], json!({}));
    assert_eq!(copy["components"]["active"]["enabled"], false);
    assert!(copy["diagnostics"].is_null());
    s["compat"]["private"] = json!("hidden");
    copy = portable(&s).unwrap().0;
    assert!(!copy.to_string().contains("hidden"));
}
#[test]
fn published_snapshot_lost_before_store_commit_reuses_exact_closure() {
    let a = Scratch::new();
    let mut s = fictional(&a.0);
    let mut lost = s.clone();
    lost["trace_id"] = json!("first-attempt");
    lost["correlation"] = json!("first-transport");
    let first = snap(&a.0, &mut lost);
    s["trace_id"] = json!("retry");
    s["correlation"] = json!("other-transport");
    let second = snap(&a.0, &mut s);
    assert_eq!(first["state_root"], second["state_root"]);
    assert_eq!(first, second);
    assert_eq!(s["snapshots"].as_object().unwrap().len(), 1);
    assert_eq!(s["lake_head"], first["manifest"]);
    assert!(
        pinned(&a.0, &s, &first)
            .unwrap()
            .state
            .get("trace_id")
            .is_none()
    );
}
#[test]
fn changed_working_bytes_must_not_adopt_interrupted_head() {
    let a = Scratch::new();
    let mut s = fictional(&a.0);
    let first = snap(&a.0, &mut s.clone());
    put(
        &a.0.join("projects/P/working.json"),
        br#"{"template":"two-events/1","target":12}"#,
        true,
    )
    .unwrap();
    let second = snap(&a.0, &mut s);
    assert_ne!(first["manifest"], second["manifest"]);
    assert_eq!(s["snapshots"].as_object().unwrap().len(), 2);
}

#[test]
fn membership_pages_are_bounded_reused_and_authenticated() {
    let a = Scratch::new();
    let mut s = fictional(&a.0);
    s["evidence"] = Value::Array((0..15_000).map(|i| json!({"seq":1+i/3000,"v":i})).collect());
    let first = snap(&a.0, &mut s);
    let b = pinned(&a.0, &s, &first).unwrap();
    let pages = b.manifest["membership_pages"].as_array().unwrap();
    assert_eq!(b.manifest["reader_min"], 2);
    assert_eq!(pages.len(), 2);
    assert!(b.manifest["membership"].is_null());
    assert!(
        b.manifest["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| n(&v["bytes"]) <= 8 * MB as u64)
    );
    for pin in pages {
        assert!(b.pack.files[&format!("objects/sha256/{}", pin.as_str().unwrap())] <= MB);
    }
    let d = sha(&pages[0]).unwrap();
    let path = b.pack.dir.join(format!("objects/sha256/{d}"));
    let raw = read(&path, MB).unwrap();
    let mut tampered = raw.clone();
    tampered[2] ^= 1;
    fs::write(&path, tampered).unwrap();
    assert!(pinned(&a.0, &s, &first).is_err());
    fs::write(&path, raw).unwrap();
    let compact = handle(
        "lake.compact",
        &json!({"snapshot":first["snapshot"],"partitions":["all"]}),
        &mut s,
        &a.0,
    )
    .unwrap();
    let replacement = pinned(&a.0, &s, &json!({"snapshot":compact["replacement"]})).unwrap();
    assert_eq!(
        replacement.manifest["membership_pages"],
        b.manifest["membership_pages"]
    );
    assert_eq!(replacement.manifest["state_root"], first["state_root"]);
    assert_eq!(replacement.manifest["commit_root"], first["commit_root"]);
}

#[test]
fn compact_receipt_commits_order_and_position() {
    let a = Scratch::new();
    let mut s = fictional(&a.0);
    let count = s["observations"].as_array().unwrap().len();
    let mut root = String::new();
    for o in s["observations"].as_array().unwrap() {
        root = digest(&json!([root, o]));
    }
    let d = &mut s["decisions"]["d-8"];
    for k in ["used", "visible", "excluded", "values"] {
        d.as_object_mut().unwrap().remove(k);
    }
    d["_prefix"] = json!({"root":root,"count":count});
    let payload = digest(d);
    let key = s["effects"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, e)| e["decision"] == "d-8")
        .unwrap()
        .0
        .clone();
    s["effects"][&key]["payload_digest"] = json!(payload);
    s["seq"] = json!(5);
    verify_history(&s).unwrap();
    let first = snap(&a.0, &mut s);
    let b = pinned(&a.0, &s, &first).unwrap();
    assert_eq!(b.manifest["schema"], "bc.manifest/2");
    assert_eq!(b.state["decisions"]["d-8"]["_prefix"]["root"], root);
    s["observations"][0]["value"] = json!(99);
    assert_eq!(verify_history(&s).unwrap_err(), BAD);
}

thread_local! {
    pub(super) static READS: std::cell::Cell<(u64,u64)> = const { std::cell::Cell::new((0,0)) };
    pub(super) static SPACE: std::cell::RefCell<Option<(PathBuf,u64)>> = const { std::cell::RefCell::new(None) };
}
pub(super) struct SpaceReturn;
impl Drop for SpaceReturn {
    fn drop(&mut self) {
        SPACE.with(|v| *v.borrow_mut() = None);
    }
}
pub(super) fn quota(path: &Path, bytes: u64) -> SpaceReturn {
    SPACE.with(|v| *v.borrow_mut() = Some((path.to_owned(), bytes)));
    SpaceReturn
}

#[test]
fn inbox_api_preserves_control_reserve() {
    let a = Scratch::new();
    let root = &a.0;
    let mut s = fictional(root);
    s["state"] = json!("Running");
    let before = s.clone();
    let q = json!({"source":"inbox","delivery":"extra","record":scenario("E").unwrap()});
    let hold = quota(root, 128 * 1024 * 1024 - 1);
    let response = crate::handle(root, "input.submit", &q, &mut s, &mut json!({}), None, None);
    println!("low water submit {response:?}");
    assert_eq!(response.unwrap_err(), "LOW_DISK");
    assert_eq!(before, s);
    drop(hold);
    let r = crate::handle(root, "input.submit", &q, &mut s, &mut json!({}), None, None).unwrap();
    assert_eq!(r["disposition"], "accepted");
}

#[test]
fn destination_space_checked_before_copy_marker() {
    let a = Scratch::new();
    let root = &a.0;
    let mut s = fictional(root);
    let x = snap(root, &mut s);
    let args = json!({"dest":"bridge","snapshot":x["snapshot"],"batch_size":1});
    let dir = root.join("files");
    mkdir(&dir).unwrap();
    let hold = quota(&dir, 128 * 1024 * 1024);
    let r = handle("project.export", &args, &mut s, root);
    println!("destination at reserve {r:?}");
    assert_eq!(r.unwrap_err(), "LOW_DISK");
    assert!(!dir.join("bridge").exists());
    drop(hold);
    let step = handle("project.export", &args, &mut s, root).unwrap();
    assert_eq!(step["state"], "running");
    let _pressure = quota(&dir, 0);
    assert_eq!(batch(root, &s, &args, 1).unwrap_err(), "LOW_DISK");
    assert!(!dir.join("bridge/HEAD").exists());
}

#[cfg(unix)]
#[test]
fn measured_export_widths() {
    use std::os::unix::fs::MetadataExt;
    use std::time::Instant;
    fn footprint(path: &Path) -> (u64, u64) {
        let m = fs::metadata(path).unwrap();
        if !m.is_dir() {
            return (m.len(), m.blocks() * 512);
        }
        fs::read_dir(path)
            .unwrap()
            .map(|e| footprint(&e.unwrap().path()))
            .fold((0, m.blocks() * 512), |(a, b), (c, d)| (a + c, b + d))
    }
    let scratch = Scratch::new();
    let explicit = std::env::var_os("BC_EXPORT_TEST_ROOT").map(PathBuf::from);
    let root = explicit.as_ref().unwrap_or(&scratch.0);
    let state = root.join("test_state.json");
    let (s, x): (Value, Value) = if state.exists() {
        serde_json::from_slice(&read(&state, MB).unwrap()).unwrap()
    } else {
        let mut s = fictional(root);
        // Exercise several immutable date partitions without a large allocation.
        for day in 1..=28 {
            let mut row = json!({"seq":s["seq"],"previous":s["head"],"recorded_at":format!("2026-02-{day:02}T00:00:00Z"),"op":"review.record"});
            row["digest"] = json!(digest(&row));
            s["head"] = row["digest"].clone();
            s["commits"].as_array_mut().unwrap().push(row);
            s["seq"] = json!(n(&s["seq"]) + 1);
        }
        let x = snap(root, &mut s);
        put(&state, &serde_json::to_vec(&(&s, &x)).unwrap(), false).unwrap();
        (s, x)
    };
    let records = if explicit.is_some() { 3 } else { 1 };
    for pass in 1..=records {
        for width in [1, 16, 256] {
            let dest = format!("copy-{}", hex(&random().unwrap()[..8]));
            let dir = root.join("files").join(&dest);
            let args = json!({"dest":dest,"snapshot":x["snapshot"],"batch_size":width});
            let mut offset = 0;
            let mut slices = 0;
            let mut max_us = 0;
            let mut peak_bytes = 0;
            let mut elapsed_us = 0;
            READS.with(|v| v.set((0, 0)));
            loop {
                let tick = Instant::now();
                let step = batch(root, &s, &args, offset).unwrap();
                let micros = tick.elapsed().as_micros();
                elapsed_us += micros;
                max_us = max_us.max(micros);
                peak_bytes = peak_bytes.max(footprint(&dir).1);
                slices += 1;
                let new = n(&step["completed"]);
                assert!(new > offset && new <= offset + width);
                offset = new;
                if step["state"] == "succeeded" {
                    assert_eq!(step["result"]["manifest"], x["manifest"]);
                    assert_eq!(offset, n(&step["total"]));
                    break;
                }
                assert_eq!(step["state"], "running");
                assert!(!dir.join("HEAD").exists());
            }
            let (calls, bytes) = READS.with(|v| v.get());
            assert_eq!(head(&dir).unwrap(), x["manifest"]);
            let verified = load_bundle(root, &dir, sha(&x["manifest"]).unwrap()).unwrap();
            assert_eq!(verified.manifest["state_root"], x["state_root"]);
            println!(
                "{}",
                json!({"width":width,"slices":slices,"pass":pass,"source":x["manifest"],"files":offset,"read_calls":calls,"bytes_read":bytes,"elapsed_us":elapsed_us,"largest_slice_us":max_us,"allocated_high_water_end_of_slice":peak_bytes,"logical":footprint(&dir).0})
            );
        }
    }
}

thread_local! {
    pub(super) static CUT_AFTER_HEAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[test]
fn process_cut_after_manifest_before_cursor() {
    use crate::Core;
    fn request(op: &str, args: Value, key: &str) -> Value {
        json!({"api":1,"op":op,"args":args,"request_id":key,"key":key})
    }
    let mut q = request(
        "snapshot.create",
        json!({"purpose":"practice"}),
        "cut-snapshot",
    );
    q["project"] = json!("P");
    if let Some(path) = std::env::var_os("BC_MANIFEST_CHILD_TEST") {
        let root = PathBuf::from(path);
        assert!(
            root.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("lake-")
        );
        assert!(root.join("test-child-authorised").is_file());
        CUT_AFTER_HEAD.set(true);
        let failed = Core::owner(&root).call("snapshot.create", q);
        panic!("cut missed {failed}");
    }
    for i in 1..=20 {
        let home = Scratch::new();
        let root = &home.0;
        let client = Core::owner(root);
        let start = client.call(
            "access.bootstrap",
            request(
                "access.bootstrap",
                json!({"root":"practice-root","policy":"practice"}),
                "boot",
            ),
        );
        assert_eq!(start["status"], "ok", "{start}");
        let create = json!({"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":1000}}});
        let plan = client.call(
            "plan.create",
            request(
                "plan.create",
                json!({"target":"practice-root","operation":"project.create","proposed":create}),
                "plan",
            ),
        );
        let mut creation = request("project.create", create, "create");
        creation["plan"] = plan["result"]["plan"].clone();
        let opened = client.call("project.create", creation);
        assert_eq!(opened["status"], "ok", "{opened}");
        let dir = root.join("lake/local/P");
        let marker = root.join("test-child-authorised");
        fs::write(&marker, b"isolated synthetic process cut").unwrap();
        assert!(!dir.join("HEAD").exists());
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .env_clear()
            .env("BC_MANIFEST_CHILD_TEST", root)
            .args([
                "--exact",
                "data::tests::process_cut_after_manifest_before_cursor",
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert_eq!(
            child.status.code(),
            Some(85),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        fs::remove_file(marker).unwrap();
        let orphan = head(&dir).unwrap();
        let prior = {
            let db = redb::Database::open(root.join("owner.redb")).unwrap();
            crate::load(root, &db).unwrap()
        };
        assert!(prior["projects"]["P"]["lake_head"].is_null());
        let new_client = Core::owner(root);
        let recovered = new_client.call("snapshot.create", q.clone());
        assert_eq!(recovered["status"], "ok", "{recovered}");
        assert_eq!(recovered["result"]["manifest"], orphan);
        assert_eq!(new_client.call("snapshot.create", q.clone()), recovered);
        let x = load_bundle(root, &dir, &orphan).unwrap();
        verify_bundle_history(&x).unwrap();
        println!(
            "{}",
            json!({"cut":"manifest-ahead","hit":i,"child_exit":85,"head":orphan,"owner_cursor_at_cut":null,"after":recovered["result"]["manifest"],"through":recovered["result"]["through"],"same_key_reply_identical":true})
        );
    }
}

#[test]
fn sliced_export_refuses_a_replaced_prefix_with_no_false_head() {
    for fault in ["changed", "missing", "revoked", "source"] {
        let home = Scratch::new();
        let root = &home.0;
        let mut s = fictional(root);
        let first = snap(root, &mut s);
        let input = json!({"dest":"review","snapshot":first["snapshot"],"batch_size":1});
        let b = pinned(root, &s, &input).unwrap();
        let dest = root.join("files/review");
        let step = batch(root, &s, &input, 0).unwrap();
        let first_file = b.pack.files.keys().next().unwrap();
        let first_path = dest.join(first_file);
        let mut offset = n(&step["completed"]);
        assert_eq!(offset, 1);
        match fault {
            "changed" => fs::write(&first_path, b"altered").unwrap(),
            "missing" => fs::remove_file(&first_path).unwrap(),
            "revoked" => {
                handle("rights.record",&json!({"target":"C","grant":{"local":true,"transfer":false},"reason":"revoke"}),&mut s,root).unwrap();
            }
            "source" => fs::write(b.pack.dir.join(first_file), b"altered").unwrap(),
            _ => unreachable!(),
        }
        let failure = loop {
            assert!(!dest.join("HEAD").exists());
            match batch(root, &s, &input, offset) {
                Ok(v) => {
                    assert_eq!(v["state"], "running");
                    offset = n(&v["completed"]);
                }
                Err(error) => break error,
            }
        };
        if fault == "revoked" {
            assert_eq!(failure, "RIGHTS_HELD");
            assert_eq!(offset, 1);
        }
        assert!(!dest.join("HEAD").exists());
        if fault == "changed" {
            assert_eq!(fs::read(first_path).unwrap(), b"altered");
        }
        if fault == "missing" {
            assert!(!dest.join(first_file).exists());
        }
        println!("sliced defect={fault} reason={failure} prior={offset} published=false");
    }
}

#[test]
fn paging_and_migration_eligibility_precede_backend_activation() {
    let home = Scratch::new();
    let mut s = fictional(&home.0);
    s["storage"]["targets"]["isolated"] = json!({"role":"state","profile":"postgres"});
    s["_history"] = json!([{"digest":hash(b"other page")}]);
    let before = s.clone();
    let view = handle(
        "storage.inspect",
        &json!({"binding":"isolated"}),
        &mut s,
        &home.0,
    )
    .unwrap();
    assert_eq!(
        view["capacity"]["migration_preflight"],
        "PAGED_HISTORY_REQUIRES_LOCAL"
    );
    assert_eq!(view["free_bytes_scope"], "local");
    assert!(view["capacity"]["server_free_bytes"].is_null());
    assert_eq!(handle("storage.migrate",&json!({"profile":"postgres","target":"isolated","source":"local","schema":"bc.project/1","snapshot":"unavailable"}),&mut s,&home.0).unwrap_err(),"PROFILE_UNAVAILABLE");
    assert_eq!(before, s);
}

#[test]
fn package_pins_survive_copy_without_the_source_authority() {
    let private = "source-private-reference";
    let one = json!({"name":"watch","kind":"package","package":"a/watch","version":"1.2.0",
        "edition":1,"manifest":"m","download":"d","permissions":[private],"entitlement_ref":private,
        "authenticity":private,"enabled":true,"source":private,"withdrawn":{"reason":private}});
    let old = json!({"lock":"old","bindings":{"watch":one}});
    let s = json!({"packages":{"lock":"now","history":{"R1":old},"bindings":{"watch":one},"matrix":{"result":private}},
        "records":{"keep":{"schema":"example"},"old":{"schema":"bc.package-lock/1","entries":[one]}},
        "jobs":{"test":{"kind":"package.test","arguments":{"source":private}}}});
    let (out, _) = portable(&s).unwrap();
    assert!(!out.to_string().contains(private));
    assert_eq!(out["records"], json!({"keep":{"schema":"example"}}));
    let p = &out["packages"];
    assert!(p.get("bindings").is_none() && p.get("history").is_none() && p.get("matrix").is_none());
    assert_eq!(p["portable"]["current"], "now");
    assert_eq!(p["portable"]["locks"]["now"]["watch"]["manifest"], "m");
    assert_eq!(p["portable"]["locks"]["old"]["watch"]["download"], "d");
    assert_eq!(p["portable"]["locks"]["old"]["watch"]["withdrawn"], true);
    assert_eq!(portable(&out).unwrap().0, out);
}

#[test]
fn package_pins_do_not_make_withheld_team_data_portable() {
    // Even after stubbing a ledger row the raw report would still be in
    // team.inputs, job arguments, generated values and old receipts.
    let s = json!({"draft":{"template":"team/1"},"team":{"inputs":[{"value":"private"}]},
        "ledger":{"one":{"id":"one","rev":1,"body_schema":"bc.team-input/1","body":{"value":"private"},
        "rights":{"transfer":false}}}});
    assert_eq!(portable(&s).unwrap_err(), "RIGHTS_HELD");
}

#[test]
fn a_team_given_private_inputs_stays_put_even_when_the_chain_never_saw_them() {
    // A hypothetical run is never placed in the chain, so no ledger row
    // names the withheld input. The plan's own port class does.
    let team = |class: &str, log: Value, runs: Value| {
        json!({"draft":{"template":"team/1"},"ledger":{},"team":{"inputs":log,"runs":runs,
            "plans":{"p":{"inputs":[{"name":"open","classification":"public"},{"name":"own","classification":class}]}}}})
    };
    let one = json!([{"name":"own","value":"mine"}]);
    for class in ["private", "licensed"] {
        for s in [
            team(class, one.clone(), json!({})),
            team(class, json!([]), json!({"tr-1":{"hypothetical":true}})),
        ] {
            assert_eq!(portable(&s).unwrap_err(), "RIGHTS_HELD", "{class}");
        }
        // Nothing has been handed over yet, so the plan alone may travel.
        assert!(portable(&team(class, json!([]), json!({}))).is_ok());
    }
    assert!(portable(&team("public", one, json!({}))).is_ok());
}
