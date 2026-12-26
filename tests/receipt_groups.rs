//! Reconcile against the input ledger and receipt clock before reading outputs.
//! This test never infers a missing boundary from the observed journal length.
#![cfg(target_os = "linux")]
mod common;
use botcore::{digest, hash};
use common::Session;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, thread,
    time::{Duration, Instant},
};

fn observe(id: &str, value: i64) -> Value {
    json!({"schema":"bc.observation/1","event":"CandleFair","source":"TownClerk","measure":"lit","unit":"lanterns","station":"Plaza","source_record":id,"source_rev":"1","published":1,"value":value,"status":"final","provenance":"fictional"})
}
fn await_inputs(c: &mut Session, n: usize) {
    let until = Instant::now() + Duration::from_secs(90);
    loop {
        let h = c.call("health.get", json!({}));
        if h["work"]["source_backlog"] == 0
            && h["pending_effects"] == 0
            && h["work"]["undecided"] == 0
        {
            let mut q = c.req("source.inspect", json!({"source":"inbox"}));
            q["page"] = json!({"limit":1});
            let one = c.cli(&q);
            if one["status"] == "ok" {
                let mut cursor = one.get("cursor").cloned();
                let mut count = one["result"]["receipts"].as_object().unwrap().len();
                while let Some(next) = cursor {
                    let mut q = c.req("source.inspect", json!({"source":"inbox"}));
                    q["page"] = json!({"limit":100,"cursor":next});
                    let part = c.cli(&q);
                    if part["status"] != "ok" {
                        break;
                    }
                    count += part["result"]["receipts"].as_object().unwrap().len();
                    cursor = part.get("cursor").cloned();
                }
                if count == n {
                    return;
                }
            }
        }
        assert!(Instant::now() < until, "intake incomplete at {n}: {h}");
        thread::sleep(Duration::from_millis(60));
    }
}
#[test]
fn contiguous_receipts_map_to_one_effect_per_distinct_instant() {
    let n = std::env::var("REHEARSE_GROUPS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(60);
    assert!((10..=2000).contains(&n));
    let mut c = Session::new();
    c.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let d = json!({"template":"watch/1","project":"lamps","source":{"poll_ms":250},"watch":{"event":"CandleFair","source":"TownClerk","measure":"lit","unit":"lanterns","station":"Plaza"},"rule":{"op":"gte","target":37}});
    let p = c.apply("project.create", json!({"root":"practice-root","draft":d}));
    c.project = "lamps".into();
    let project = c.root.join("projects/lamps");
    let inbox = project.join("inbox");
    let mut ledger = BTreeMap::new();
    let mut put = |name: &str, raw: Value| {
        let bytes = raw.to_string();
        let file = format!("{name}.json");
        let part = inbox.join(format!("{name}.part"));
        fs::write(&part, bytes.as_bytes()).unwrap();
        fs::rename(part, inbox.join(&file)).unwrap();
        ledger.insert(
            file,
            (
                hash(bytes.as_bytes()),
                raw["source_record"].as_str().unwrap().to_owned(),
            ),
        );
    };
    // Seal before starting, so the worker admits an actual backlog.
    for i in 0..n {
        let id = format!("row-{i:04}");
        put(&id, observe(&id, if i == 0 { 36 } else { 37 }));
    }
    let launch = json!({"revision":"R1","worker_grant":p["worker_grant"],"mode":"continuous","clock":"utc","launch":"detached"});
    let run = c.apply("run.start", launch)["run"].clone();
    await_inputs(&mut c, n);
    let before = c.inbox_receipts();
    let last = before
        .as_object()
        .unwrap()
        .values()
        .map(|r| r["receipt"]["received"].as_u64().unwrap())
        .max()
        .unwrap();
    let params = json!({"decision":format!("d-{last}")});
    let old = c.call("decision.explain", params.clone())["minimal"].clone();
    assert_eq!(old["verdict"], "REVIEW");
    assert_eq!(old["visible"].as_array().unwrap().len(), n);
    let mut fix = observe("recount", 37);
    fix["supersedes"] = json!("row-0000");
    fix["correction_reason"] = json!("transcription");
    put("recount", fix.clone());
    await_inputs(&mut c, n + 1);
    put("repeat", fix);
    await_inputs(&mut c, n + 2);
    let stop = c.call("run.stop", json!({"run":run,"reason":"reconcile"}));
    assert!(stop["checkpoint"].is_string());
    let receipts = c.inbox_receipts();
    let mut groups = BTreeMap::<u64, Vec<String>>::new();
    for (name, (bytes, id)) in ledger {
        let item = &receipts[&name];
        let r = &item["receipt"];
        assert_eq!(item["hash"], bytes);
        assert_eq!(r["source_key"], id);
        let minute = r["received"].as_u64().unwrap();
        let duplicate = name == "repeat.json";
        assert_eq!(
            r["disposition"],
            if duplicate { "duplicate" } else { "accepted" }
        );
        if !duplicate {
            groups.entry(minute).or_default().push(id.clone());
        }
        if n >= 1000 {
            println!(
                "{}",
                json!({"input":name,"identity":id,"sha256":bytes,"received":minute,"duplicate":duplicate})
            );
        }
    }
    let mut expected = BTreeSet::new();
    for (minute, ids) in &groups {
        let decision = format!("d-{minute}");
        let key = digest(&json!(["lamps", run, decision, "journal", "R1"]));
        assert!(expected.insert(key.clone()));
        let path = project.join("journal").join(format!("{key}.json"));
        assert!(path.is_file());
        if n >= 1000 {
            println!(
                "{}",
                json!({"boundary":minute,"group":ids,"expected":key,"published_sha256":hash(&fs::read(path).unwrap())})
            );
        }
    }
    let mut cursor = None;
    let mut actual = BTreeSet::new();
    loop {
        let mut q = c.req("output.list", json!({"state":"acknowledged"}));
        q["page"] = json!({"limit":100});
        if let Some(next) = cursor {
            q["page"]["cursor"] = next;
        }
        let r = c.cli(&q);
        assert_eq!(r["status"], "ok");
        for row in r["result"]["effects"].as_array().unwrap() {
            assert_eq!(row["state"], "acknowledged");
            assert!(actual.insert(row["key"].as_str().unwrap().to_owned()));
        }
        cursor = r.get("cursor").cloned();
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(actual, expected);
    assert_eq!(
        fs::read_dir(project.join("journal")).unwrap().count(),
        expected.len()
    );
    assert_eq!(c.call("decision.explain", params)["minimal"], old);
    let corrected = c.call(
        "decision.explain",
        json!({"decision":format!("d-{}",groups.last_key_value().unwrap().0)}),
    );
    assert_eq!(corrected["minimal"]["verdict"], "YES");
    assert_eq!(corrected["minimal"]["excluded"]["row-0000"], "replaced");
    let max = groups.values().map(Vec::len).max().unwrap();
    println!(
        "sealed={} duplicate=1 accepted={} unique={} shared={} largest={} historical={} actual={} acknowledged={}",
        n + 2,
        n + 1,
        groups.len(),
        groups.values().filter(|v| v.len() > 1).count(),
        max,
        digest(&old),
        digest(&json!(actual)),
        expected.len()
    );
    if n >= 1000 {
        assert!(max > 1, "the real clock did not produce a shared boundary");
    }
}
