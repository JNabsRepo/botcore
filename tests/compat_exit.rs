//! Independently generated offline archive fixtures. No product content.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::fs;

// Uncompressed single-disk ZIP subset consumed by the public reader.
fn archive(files: Vec<(&str, String)>) -> Vec<u8> {
    let mut out = vec![];
    let mut index = vec![];
    let count = files.len() as u16;
    for (name, body) in files {
        let start = out.len() as u32;
        let mut crc = u32::MAX;
        for byte in body.bytes() {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb88320 & (crc & 1).wrapping_neg());
            }
        }
        let mut h = [0u8; 26];
        h[0] = 20;
        h[8] = 33;
        h[10..14].copy_from_slice(&(!crc).to_le_bytes());
        for i in [14, 18] {
            h[i..i + 4].copy_from_slice(&(body.len() as u32).to_le_bytes())
        }
        h[22..24].copy_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(h);
        out.extend(name.bytes());
        out.extend(body.bytes());
        index.extend(b"PK\x01\x02");
        index.extend([20u8, 0]);
        index.extend(h);
        index.extend([0u8; 10]);
        index.extend(start.to_le_bytes());
        index.extend(name.bytes());
    }
    let offset = out.len() as u32;
    let size = index.len() as u32;
    out.extend(index);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        out.extend(count.to_le_bytes());
    }
    out.extend(size.to_le_bytes());
    out.extend(offset.to_le_bytes());
    out.extend([0u8; 2]);
    out
}
fn fixture(received: u64) -> Value {
    let report = |id: &str, value: u64, minute: u64| json!({"id":id,"source":"Caretaker","event":"Belfry","measure":"bells","value":value,"published":3,"received":minute,"status":"final"});
    json!({"schema":"ss.replay.vectors/1","cases":[{"id":"clock","rule":{"version":"bells-v1","source":"Caretaker","event":"Belfry","measure":"bells","comparison":"exactly","target":2},"reports":[report("r1",2,4),report("r2",3,received)],"cutoff":6}]})
}
fn package(product: &str, rev: u64, tutor: u64, conflict: bool) -> Vec<u8> {
    let metadata = json!({"schema":"ss.catalogue.component/1","edition":1,"id":product,"version":format!("1.0.0-rc.{rev}"),"tutor":{"edition":1,"revision":tutor},"network":"none","requires":[],"offer":{"purchasable":false}});
    archive(vec![
        ("component.json", metadata.to_string()),
        ("Tutor.md", "Synthetic exercise".into()),
        ("case.json", fixture(8).to_string()),
        ("selected.json", fixture(6).to_string()),
        (
            "edited.json",
            fixture(if conflict { 8 } else { 6 }).to_string(),
        ),
        ("observed.json", "{} ".into()),
    ])
}

#[test]
fn free_selection_survives_removing_private_study_and_site_inputs() {
    let mut s = Session::new();
    s.setup();
    let files = s.root.join("files");
    fs::create_dir_all(&files).unwrap();
    let free = "market-replay";
    let pack = "replay-test-pack";
    for id in [free, pack] {
        for rev in 3..=6 {
            let name = format!("{id}-{rev}.zip");
            let data = package(id, rev, rev, false);
            fs::write(files.join(&name), &data).unwrap();
            let result = s.raw("legacy.inspect", json!({"source":name}));
            if rev <= 4 || (id == pack && rev == 5) {
                assert_eq!(result["status"], "ok", "{result}");
                assert_eq!(result["result"]["can_import"], id == free);
                if id == free {
                    let imported = s.apply(
                        "legacy.import",
                        json!({"source":name,"dest":format!("copy-{rev}")}),
                    );
                    let value = s.call("record.get", json!({"record":imported["revision"]}));
                    assert_eq!(value["value"], fixture(6));
                }
            } else {
                assert_eq!(result["error"]["code"], "UNSUPPORTED_VERSION");
            }
            assert_eq!(fs::read(files.join(&name)).unwrap(), data);
            if id == pack {
                fs::remove_file(files.join(&name)).unwrap()
            }
        }
    }
    for (tutor, conflict, code) in [(3, false, "STALE_TUTOR"), (4, true, "SELECTION_CONFLICT")] {
        fs::write(files.join("bad.zip"), package(free, 4, tutor, conflict)).unwrap();
        assert_eq!(
            s.raw("legacy.inspect", json!({"source":"bad.zip"}))["error"]["code"],
            code
        );
    }

    // Only the disposable test home and the service-free executable are
    // visible to the CLI. No actual licensed material or site is involved.
    let study = s.root.join("education/sample/files");
    fs::create_dir_all(&study).unwrap();
    fs::write(study.join("inputs.json"), b"fictional placeholder").unwrap();
    fs::remove_dir_all(s.root.join("education")).unwrap();
    assert!(!s.root.join("website").exists());
    let unavailable = s.raw(
        "exercise.check",
        json!({"exercise":"study-sample","inputs":botcore::hash(b"absent")}),
    );
    assert_ne!(unavailable["status"], "ok");
    let current = s.call(
        "replay.run",
        json!({"source":"selected","boundary":{"minute":6},"lock":"practice-v1"}),
    );
    let d = &current["decisions"][0];
    assert_eq!(d["verdict"], "REVIEW");
    assert_eq!(d["reason"], "conflicting-finals");
    let saved = s.apply(
        "legacy.export",
        json!({"revision":"selected","dialect":"ss.replay.vectors/1","dest":"offline"}),
    );
    assert_eq!(saved["case_hash"], botcore::digest(&fixture(6)["cases"][0]));
    let offline = files.join("offline");
    assert_eq!(
        fs::read_to_string(offline.join("free-only.txt")).unwrap(),
        "yes"
    );
    let a = fs::read(offline.join("edited.json")).unwrap();
    let b = fs::read(offline.join("selected.json")).unwrap();
    assert_eq!(a, b);
    assert_eq!(serde_json::from_slice::<Value>(&a).unwrap(), fixture(6));
    let actual: Value =
        serde_json::from_slice(&fs::read(offline.join("observed.json")).unwrap()).unwrap();
    assert_eq!(actual["traces"][0], d["trace"]);
    let mut other = Session::new();
    other.setup();
    let clean = other.root.join("files");
    fs::create_dir_all(&clean).unwrap();
    fs::write(clean.join("selected.json"), a).unwrap();
    other.apply(
        "legacy.import",
        json!({"source":"selected.json","dest":"local"}),
    );
    let opened = other.call(
        "replay.run",
        json!({"source":"selected","boundary":{"minute":6},"lock":"practice-v1"}),
    );
    assert_eq!(opened["decisions"], current["decisions"]);
    let mut suite = fixture(6);
    suite["freeIds"] = json!(["clock"]);
    suite["cases"][0]["expected"] = json!({"verdict":"REVIEW","visibleIds":["r1","r2"]});
    let result = other.call(
        "collection.compare",
        json!({"suite":suite,"actual":actual,"coverage":"full","expected":"embedded"}),
    );
    assert_eq!(result["report"]["matched"], 1);
    assert_eq!(result["report"]["scope"], "free");
    assert_eq!(result["report"]["status"], 0);
    assert!(!other.root.join("education").exists());
    assert!(!other.root.join("website").exists());
}
