mod common;
#[allow(dead_code)]
#[path = "../tools/lake_reader.rs"]
mod reader;
use common::Session;
use serde_json::{Value as V, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

// Recreate the public synthetic volume workload byte for byte. No private fixtures.
fn seal(x: &Session, index: u64) {
    let key = format!("probe-{index:06}");
    let mut row = if index % 2 == 0 {
        json!({"schema":"bc.observation/1","source":"HarborDesk","source_record":key,"source_rev":"1","event":"Field-2026-07-12","status":"final","measure":"high-F","unit":"F","station":"Field","value":79,"provenance":"fictional"})
    } else {
        json!({"schema":"bc.observation/1","source":"Festival","source_record":key,"source_rev":"1","event":"NorthPier-Day1","status":"final","measure":"acts","unit":"acts","value":10,"provenance":"fictional"})
    };
    row["published"] = json!(9 + index);
    row["received"] = json!(10 + index);
    let mut bytes = row.to_string().into_bytes();
    bytes.resize(4096, b' ');
    if let Some(dir) = std::env::var_os("BC_PROBE_COMPARE") {
        assert_eq!(
            fs::read(std::path::Path::new(&dir).join(format!("{key}.json"))).unwrap(),
            bytes
        );
    }
    let dir = x.root.join("projects/P/inbox");
    let staged = dir.join(format!("{key}.part"));
    fs::write(&staged, bytes).unwrap();
    fs::rename(staged, dir.join(format!("{key}.json"))).unwrap();
}
fn pages(x: &mut Session, op: &str) -> V {
    let input = op == "source.inspect";
    let args = if input {
        json!({"source":"inbox"})
    } else {
        json!({})
    };
    let mut combined = if input { json!({}) } else { json!([]) };
    let mut high = None;
    let mut seen = std::collections::BTreeSet::new();
    let mut page = json!({"limit":1});
    loop {
        let mut q = x.req(op, args.clone());
        q["page"] = page.clone();
        let r = x.cli(&q);
        assert_eq!(r["status"], "ok", "{r}");
        if let Some(value) = high {
            assert_eq!(r["high_water"], value);
        }
        high = r["high_water"].as_u64();
        let count = if input {
            let set = r["result"]["receipts"].as_object().unwrap();
            for (k, v) in set {
                assert!(
                    combined
                        .as_object_mut()
                        .unwrap()
                        .insert(k.clone(), v.clone())
                        .is_none()
                );
            }
            set.len()
        } else {
            let set = r["result"]["effects"].as_array().unwrap();
            combined.as_array_mut().unwrap().extend(set.iter().cloned());
            set.len()
        };
        if high.is_some() {
            assert!(count as u64 <= page["limit"].as_u64().unwrap());
        }
        let Some(cursor) = r["cursor"].as_str() else {
            break;
        };
        assert!(count > 0 && seen.insert(cursor.to_owned()));
        page = json!({"limit":if input{500}else{1},"cursor":cursor});
    }
    combined
}
fn closure(n: u64) {
    let mut x = Session::new();
    x.setup();
    let q=x.plan("run.start",json!({"revision":"R1","worker_grant":"w-P","mode":"continuous","launch":"foreground","clock":"practice"}));
    let mut worker = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .arg("run.start")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    worker
        .stdin
        .take()
        .unwrap()
        .write_all(q.to_string().as_bytes())
        .unwrap();
    let start = Instant::now();
    while !x.root.join("ready").exists() {
        assert!(start.elapsed() < Duration::from_secs(10));
        sleep(Duration::from_millis(10));
    }
    for c in ["A", "B", "C", "D", "E", "F", "G", "H"] {
        x.call(
            "practice.deliver",
            json!({"scenario":"practice","cue":c,"delivery":format!("cue-{c}")}),
        );
    }
    for i in 1..=n {
        seal(&x, i);
    }
    let expected = (n + 8) as usize;
    loop {
        sleep(Duration::from_millis(800));
        let receipts = pages(&mut x, "source.inspect");
        let rows = receipts.as_object().unwrap();
        if rows.len() == expected {
            assert!(
                rows.values()
                    .all(|v| v["receipt"]["disposition"] == "accepted")
            );
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "{} admitted",
            rows.len()
        );
    }
    x.advance(10 + n);
    let h = x.call("health.get", json!({}));
    assert_eq!(h["backlog"], 0);
    assert_eq!(h["pending_effects"], 0);
    let outputs = pages(&mut x, "output.list");
    assert_eq!(outputs.as_array().unwrap().len(), 2);
    assert!(
        outputs
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["state"] == "acknowledged")
    );
    let stopped = x.call(
        "run.stop",
        json!({"run":"run-1","reason":"review snapshot"}),
    );
    assert_eq!(stopped["state"], "Stopped");
    assert!(worker.wait_with_output().unwrap().status.success());
    eprintln!(
        "accepted={expected} step={} backlog=0 pending=0 acknowledged=2 state=Stopped worker=joined",
        n + 10
    );
    let reply = x.raw("snapshot.create", json!({"purpose":"practice"}));
    if reply["status"] != "ok" {
        let retry = x.raw("snapshot.create", json!({"purpose":"practice"}));
        eprintln!("first={} retry={}", reply["error"], retry["error"]);
    }
    assert_eq!(reply["status"], "ok", "{reply}");
    let snap = &reply["result"];
    let lake = x.root.join("lake/local/P");
    let manifest = fs::read(lake.join(format!(
        "manifests/{}.json",
        snap["manifest"].as_str().unwrap()
    )))
    .unwrap();
    let m: V = serde_json::from_slice(&manifest).unwrap();
    eprintln!(
        "manifest_bytes={} segments={} through={} manifest={} state_root={}",
        manifest.len(),
        m["segments"].as_array().unwrap().len(),
        m["through"],
        snap["manifest"],
        m["state_root"]
    );
    let v = x.call(
        "snapshot.verify",
        json!({"snapshot":snap["snapshot"],"depth":"semantic"}),
    );
    assert_eq!(v["integrity"], "verified");
    assert_eq!(v["missing"], json!([]));
    assert_eq!(v["diff"], json!([]));
    assert_eq!(v["state_root"], snap["state_root"]);
    assert_eq!(
        v["withdrawal_check"]["record"]["manifest"],
        snap["manifest"]
    );
    let b = x.apply(
        "backup.create",
        json!({"snapshot":snap["snapshot"],"dest":"copy"}),
    );
    assert_eq!(b["manifest"], snap["manifest"]);
    assert_eq!(b["verified"], true);
    x.project.clear();
    let restored = x.apply(
        "backup.restore",
        json!({"backup":"copy","binding":"local","dest":"new"}),
    );
    assert_eq!(restored["report"]["state_root"], v["state_root"]);
    x.project = "new".into();
    let open = x.call("project.open", json!({}));
    assert_eq!(open["state"], "Stopped");
    assert!(open["worker_grant"].is_null());
    let restored_outputs = pages(&mut x, "output.list");
    assert_eq!(outputs, restored_outputs);
    eprintln!(
        "accepted={expected} semantic=verified backup=verified restored=Stopped grant=null effects=identical"
    );
    let local = reader::decode_for_test(&x.root.join("files/copy"), snap);
    assert_eq!(local["state_root"], v["state_root"]);
    assert_eq!(local["commit_root"], snap["commit_root"]);
    assert_eq!(local["inputs"]["accepted"], expected);
    assert_eq!(local["effects"]["acknowledged"], 2);
    assert_eq!(local["decisions_replayed"], 2);
    if let Some(bin) = std::env::var_os("BC_TEST_READER") {
        let out = Command::new(bin)
            .arg(x.root.join("files/copy"))
            .args([
                snap["signer"].as_str().unwrap(),
                snap["manifest"].as_str().unwrap(),
                "P",
                "P",
                &snap["through"].to_string(),
                "0",
                "practice",
                "clear",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let decoded: V = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(decoded, local);
        assert_eq!(decoded["state_root"], v["state_root"]);
        assert_eq!(decoded["commit_root"], snap["commit_root"]);
        assert_eq!(decoded["decisions_replayed"], 2);
        eprintln!(
            "reader=verified decisions=2 inputs={} effects={}",
            decoded["inputs"], decoded["effects"]
        );
    }
}
#[test]
fn single_boundary_108() {
    closure(100)
}
#[test]
fn single_boundary_1008() {
    closure(1000)
}

#[test]
fn successor_requires_prior_retirement_and_new_grant() {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x.deliver("A");
    x.advance(1);
    x.deliver("B");
    x.deliver("F");
    x.advance(2);
    x.deliver("G");
    x.advance(5);
    x.deliver("C");
    x.advance(6);
    x.deliver("D");
    x.call(
        "practice.deliver",
        json!({"scenario":"practice","cue":"H","delivery":"next-minute"}),
    );
    x.advance(8);
    // Advancing through 8 proves D was admitted. H belongs to minute 9,
    // so the advance cannot serve as its capture barrier. Wait for its
    // actual receipt without making the later evidence eligible early.
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let receipts = pages(&mut x, "source.inspect");
        if receipts["next-minute.json"]["receipt"]["disposition"] == "accepted" {
            assert_eq!(receipts.as_object().unwrap().len(), 7);
            break;
        }
        assert!(Instant::now() < until, "missing receipt for future H");
        sleep(Duration::from_millis(25));
    }
    let before = x.call("health.get", json!({}));
    assert_eq!(before["minute"], 8);
    assert_eq!(before["pending_effects"], 0);
    x.stop();
    let expected = x.call("output.list", json!({}))["effects"].clone();
    assert_eq!(expected.as_array().unwrap().len(), 10);
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}))["snapshot"].clone();
    x.apply("backup.create", json!({"snapshot":snap,"dest":"copy"}));
    x.project.clear();
    x.apply(
        "backup.restore",
        json!({"backup":"copy","binding":"local","dest":"new"}),
    );
    x.project = "new".into();
    let run = json!({"revision":"R1","worker_grant":"w-P","mode":"continuous","launch":"detached","clock":"practice"});
    let grant = json!({"subject":"w-new","change":{"successor_of":"P","snapshot":snap,"generation":1},"reason":"explicit local handoff"});
    let retire = json!({"subject":"w-P","change":{"retire_to":"new","snapshot":snap,"generation":1},"reason":"explicit local handoff"});
    let q = x.plan("run.start", run.clone());
    assert_eq!(x.cli(&q)["error"]["code"], "FORBIDDEN");
    let q = x.plan("access.change", grant.clone());
    assert_eq!(x.cli(&q)["status"], "rejected");
    x.project = "P".into();
    let stale = x.plan("run.start", run.clone());
    let unknown = x.root.join("projects/P/inbox/unseen.json");
    fs::write(&unknown, b"{}").unwrap();
    let denied = x.plan("access.change", retire.clone());
    assert_eq!(x.cli(&denied)["error"]["code"], "SUCCESSION_HELD");
    // Even a byte-identical valid H under a fresh filename needs a
    // capture receipt before the successor may assume this project.
    let original = x.root.join("projects/P/inbox/next-minute.json");
    fs::copy(original, &unknown).unwrap();
    let unadmitted = x.plan("access.change", retire.clone());
    assert_eq!(x.cli(&unadmitted)["error"]["code"], "SUCCESSION_HELD");
    fs::remove_file(unknown).unwrap();
    assert_eq!(x.call("project.open", json!({}))["worker_grant"], "w-P");
    x.apply("access.change", retire);
    assert_ne!(x.cli(&stale)["status"], "ok");
    x.project = "new".into();
    assert_eq!(x.call("project.open", json!({}))["worker_grant"], V::Null);
    let sink = x
        .root
        .join("projects/P/journal")
        .join(format!("{}.json", expected[0]["key"].as_str().unwrap()));
    let saved = fs::read(&sink).unwrap();
    fs::write(&sink, b"unknown receipt").unwrap();
    let denied = x.plan("access.change", grant.clone());
    assert_eq!(x.cli(&denied)["error"]["code"], "SUCCESSION_HELD");
    assert_eq!(x.call("project.open", json!({}))["worker_grant"], V::Null);
    fs::write(sink, saved).unwrap();
    let issued = x.apply("access.change", grant);
    assert_eq!(issued["grant"], "w-new");
    assert_eq!(x.call("health.get", json!({}))["state"], "Stopped");
    let q = x.plan("run.start", run.clone());
    assert_eq!(x.cli(&q)["error"]["code"], "FORBIDDEN");
    let mut fresh = run;
    fresh["worker_grant"] = issued["grant"].clone();
    let started = x.apply("run.start", fresh);
    assert!(started["generation"].as_u64().unwrap() > 1);
    x.deliver("C");
    for _ in 0..100 {
        let r = x.call("source.inspect", json!({"source":"inbox"}));
        if r["receipts"]
            .as_object()
            .unwrap()
            .values()
            .any(|j| j["receipt"]["disposition"] == "duplicate")
        {
            break;
        }
        sleep(Duration::from_millis(35));
    }
    assert!(
        x.call("source.inspect", json!({"source":"inbox"}))["receipts"]
            .as_object()
            .unwrap()
            .values()
            .any(|j| j["receipt"]["disposition"] == "duplicate")
    );
    assert_eq!(x.call("output.list", json!({}))["effects"], expected);
    x.deliver("E");
    x.advance(9);
    x.call("run.stop", json!({"run":started["run"],"reason":"done"}));
    let after = x.call("output.list", json!({}))["effects"].clone();
    let rows = after.as_array().unwrap();
    assert_eq!(rows.len(), 12);
    assert!(
        expected
            .as_array()
            .unwrap()
            .iter()
            .all(|v| rows.contains(v))
    );
    assert!(rows.iter().all(|v| v["state"] == "acknowledged"));
    for (id, verdict) in [
        ("d-6", "YES"),
        ("d-8", "REVIEW"),
        ("d-9", "YES"),
        ("field-9", "NO"),
    ] {
        assert_eq!(
            x.call("decision.explain", json!({"decision":id}))["minimal"]["verdict"],
            verdict
        );
    }
    eprintln!(
        "successor r1 generation={} inactive before explicit start, duplicate C unchanged 10 effects, E only new input gives d-9 YES field-9 NO, 12 acknowledged",
        started["generation"]
    );
}
