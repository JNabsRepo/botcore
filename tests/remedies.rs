//! Owner recovery through public CLI operations in disposable Linux projects.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use serde_json::{Value, json};
use std::{fs, thread, time::Duration};

fn setup() -> Session {
    let mut x = Session::new();
    x.setup();
    x
}

// Successful mutations must leave an independently readable receipt.
// Losing that response and trying the same key must not do the work again.
fn commit(x: &mut Session, mut q: Value) -> Value {
    let reply = x.cli(&q);
    assert_eq!(reply["status"], "ok", "{reply}");
    let receipt = x.call(
        "receipt.get",
        json!({"operation":q["op"],"original_key":q["key"]}),
    );
    assert_eq!(receipt["state"], "committed");
    assert_eq!(receipt["receipt"], reply);
    q["request_id"] = json!("fresh-client");
    assert_eq!(x.cli(&q), reply);
    let trace = x.call("trace.get", json!({"trace_id":reply["trace_id"]}));
    let rows = trace["records"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["op"], q["op"]);
    assert_eq!(rows[0]["seq"], reply["seq"]);
    reply["result"].clone()
}

#[test]
fn journal_loss_requires_verified_confirmation_or_a_safe_retry() {
    let mut x = setup();
    x.start("practice");
    let dir = x.root.join("projects/P");
    let journal = dir.join("journal");
    for cue in ["A", "B", "F", "G", "C"] {
        x.deliver(cue)
    }
    fs::rename(&journal, dir.join("offline")).unwrap();
    let batch = x.advance(6);
    let b = &batch["boundary"];
    let evidence = x.call(
        "evidence.query",
        json!({"event":"NorthPier-Day1","boundary":b}),
    );
    assert_eq!(evidence["eligible"], json!(["C"]));
    assert_eq!(evidence["excluded"], json!({"A":"source","B":"measure"}));
    assert_eq!(evidence["decision"]["verdict"], "YES");
    let observation = x.call("record.get", json!({"record":"C","boundary":b}));
    assert_eq!(observation["value"]["received"], 6);
    assert_eq!(observation["value"]["published"], 3);
    assert_eq!(
        observation["digest"],
        botcore::digest(&observation["value"])
    );
    let health = x.call("health.get", json!({}));
    assert_eq!(health["state"], "Held", "{health}");
    assert_eq!(health["pending_effects"], 2);
    let out = x.call("output.list", json!({"state":"pending"}));
    let entries = out["effects"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    x.kill();
    assert_eq!(x.call("health.get", json!({}))["state"], "Interrupted");
    fs::rename(dir.join("offline"), &journal).unwrap();
    let by_id = |name: &str| entries.iter().find(|e| e["decision"] == name).unwrap();
    let pier = by_id("d-6");
    let field = by_id("field-6");
    let path = |e: &Value| journal.join(format!("{}.json", e["key"].as_str().unwrap()));
    let reconcile =
        |e: &Value, choice: &str| json!({"effect":e["key"],"basis":e["decision"],"choice":choice});
    // Exercise the unknown-outcome path with a local recipient fixture.
    // An existing record with different bytes cannot support either choice.
    fs::write(path(pier), b"{}").unwrap();
    for choice in ["confirm", "retry"] {
        let q = x.plan("output.reconcile", reconcile(pier, choice));
        assert_eq!(x.cli(&q)["error"]["code"], "INTEGRITY");
        assert_eq!(fs::read(path(pier)).unwrap(), b"{}");
    }
    let bytes = evidence["decision"].to_string().into_bytes();
    assert_eq!(botcore::hash(&bytes), pier["payload_digest"]);
    fs::write(path(pier), &bytes).unwrap();
    let q = x.plan("output.reconcile", reconcile(pier, "confirm"));
    let ack = commit(&mut x, q);
    assert_eq!(ack["status"], "acknowledged");
    assert_eq!(ack["receipt"], pier["key"]);
    assert!(!path(field).exists());
    let q = x.plan("output.reconcile", reconcile(field, "retry"));
    let retry = commit(&mut x, q);
    assert_eq!(retry["status"], "pending");
    assert_eq!(retry["receipt"], field["key"]);
    x.call("run.recover", json!({"run":"run-1","mode":"repair"}));
    for _ in 0..40 {
        if x.call("health.get", json!({}))["pending_effects"] == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let delivered = x.call("output.list", json!({"state":"acknowledged"}));
    assert_eq!(delivered["effects"].as_array().unwrap().len(), 2);
    for e in entries {
        assert_eq!(
            botcore::hash(&fs::read(path(e)).unwrap()),
            e["payload_digest"]
        );
    }
    assert_eq!(fs::read_dir(&journal).unwrap().count(), 2);
    let q = x.plan("output.reconcile", reconcile(pier, "retry"));
    assert_eq!(x.cli(&q)["error"]["code"], "NOT_PENDING");
    x.stop();
}

#[test]
fn quarantine_retry_keeps_the_original_rejection_and_captures_repaired_input() {
    let mut x = setup();
    let path = x.root.join("projects/P/inbox/repair.json");
    let bad = br#"{"schema":"bc.unknown/1"}"#;
    fs::write(&path, bad).unwrap();
    x.start("utc");
    let mut dead = Value::Null;
    for _ in 0..40 {
        dead = x.call("deadletter.list", json!({}));
        if dead["items"].as_object().is_some_and(|m| !m.is_empty()) {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let rows = dead["items"].as_object().unwrap();
    assert_eq!(rows.len(), 1);
    let (key, row) = rows.iter().next().unwrap();
    assert_eq!(row["status"], "open");
    assert_eq!(row["file"], "repair.json");
    assert_eq!(row["reason"], "INVALID_OBSERVATION");
    assert_eq!(row["hash"], botcore::hash(bad));
    let paused = x.call("run.pause", json!({"run":"run-1","reason":"review-input"}));
    let corrected=json!({"schema":"bc.observation/1","source":"Festival","source_record":"guest","source_rev":"1","event":"NorthPier-Day1","measure":"acts","unit":"acts","value":12,"published":1,"status":"final","provenance":"fictional"}).to_string();
    fs::write(path.with_extension("part"), &corrected).unwrap();
    fs::rename(path.with_extension("part"), &path).unwrap();
    let q = x.plan(
        "deadletter.resolve",
        json!({"item":key,"basis":row["hash"],"disposition":"retry"}),
    );
    let resolved = commit(&mut x, q);
    assert_eq!(resolved["receipt"]["status"], "resolved");
    assert_eq!(resolved["receipt"]["hash"], row["hash"]);
    x.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":paused["checkpoint"]}),
    );
    let mut captured = Value::Null;
    for _ in 0..40 {
        let source = x.call("source.inspect", json!({"source":"inbox"}));
        captured = source["receipts"]["repair.json"].clone();
        if !captured.is_null() {
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(captured["hash"], botcore::hash(corrected.as_bytes()));
    assert_eq!(captured["receipt"]["disposition"], "accepted");
    assert_eq!(
        x.call("deadletter.list", json!({}))["items"][key],
        resolved["receipt"]
    );
    assert_eq!(
        x.call("record.get", json!({"record":"guest"}))["value"]["value"],
        12
    );
    x.stop();
}

fn partial(x: &mut Session, alias: &str) -> (Value, Value) {
    let input = json!({"id":"one","rule":{"source":"Registry","event":"Fair","measure":"acts","target":2,"comparison":"exactly","version":"fair-v1"},"reports":[{"id":"r","source":"Registry","event":"Fair","measure":"acts","value":2,"published":1,"received":1,"status":"final"}],"cutoff":1});
    let mut case = input.clone();
    case["expected"] = json!({"verdict":"YES","visibleIds":["r"]});
    let suite =
        json!({"schema":"ss.replay.vectors/1","lineage":alias,"freeIds":["one"],"cases":[case]});
    let args = json!({"suite":suite,"expected":"embedded","actual":{"files":[{"path":"test.json","file":alias}]},"coverage":"full"});
    let r = x.raw("collection.compare", args);
    assert_eq!(r["status"], "partial", "{r}");
    let job = x.call("job.get", json!({"job":r["result"]["job"]}));
    assert_eq!(job["state"], "partial");
    assert_eq!(job["attempts"], 1);
    assert_eq!(job["result"]["report"]["historyUpdates"], json!([]));
    let file = json!({"schema":"ss.replay.results/1","inputs":[input],"results":[{"id":"one","verdict":"YES","visibleIds":["r"]}]});
    (job, file)
}

#[test]
fn missing_collection_input_can_resume_or_cancel_at_its_checkpoint() {
    let mut x = setup();
    let (j, file) = partial(&mut x, "arriving.json");
    let bad = x.raw("job.resume", json!({"job":j["job"],"checkpoint":"other"}));
    assert_eq!(bad["error"]["code"], "STALE_REV");
    fs::write(x.root.join("files/arriving.json"), file.to_string()).unwrap();
    let q = x.req(
        "job.resume",
        json!({"job":j["job"],"checkpoint":j["checkpoint"]}),
    );
    let resumed = commit(&mut x, q);
    assert_eq!(resumed["status"], "succeeded");
    let done = x.call("job.get", json!({"job":j["job"]}));
    assert_eq!(done["attempts"], 2);
    assert_eq!(done["state"], "succeeded");
    assert_eq!(done["result"]["report"]["matched"], 1);
    assert_eq!(done["result"]["report"]["historyUpdates"], json!(["one"]));
    let (j, file) = partial(&mut x, "cancelled.json");
    let q = x.req(
        "job.cancel",
        json!({"job":j["job"],"reason":"owner-stopped"}),
    );
    let stopped = commit(&mut x, q);
    assert_eq!(stopped["state"], "cancelled");
    assert_eq!(stopped["preserved"], json!([j["digest"]]));
    fs::write(x.root.join("files/cancelled.json"), file.to_string()).unwrap();
    let denied = x.raw(
        "job.resume",
        json!({"job":j["job"],"checkpoint":j["checkpoint"]}),
    );
    assert_eq!(denied["error"]["code"], "JOB_TERMINAL");
    let after = x.call("job.get", json!({"job":j["job"]}));
    assert_eq!(after["state"], "cancelled");
    assert_eq!(after["attempts"], 1);
    assert_eq!(after["result"], j["result"]);
}

#[test]
fn revert_records_a_new_revision_and_keeps_both_previous_definitions() {
    let mut x = setup();
    let projects = x.call("project.list", json!({}));
    assert_eq!(projects["projects"], json!(["P"]));
    let original = x.call("project.open", json!({"revision":"R1"}));
    let mut draft = original["effective"].clone();
    draft["source"]["poll_ms"] = json!(1250);
    let preview = x.call("project.diff", json!({"base":"R1","candidate":draft}));
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    assert_eq!(preview["changes"][0]["path"], "/source");
    let changed = x.apply(
        "project.apply",
        json!({"base":"R1","draft":draft,"lock":original["lock"]}),
    );
    assert_eq!(changed["revision"], "R2");
    let q = x.plan(
        "project.revert",
        json!({"prior":"R1","reason":"restore-cadence"}),
    );
    let restored = commit(&mut x, q);
    assert_eq!(restored["revision"], "R3");
    assert_eq!(
        x.call("project.open", json!({}))["effective"],
        original["effective"]
    );
    assert_eq!(
        x.call("project.open", json!({"revision":"R2"}))["effective"],
        draft
    );
    assert_eq!(
        x.call("project.diff", json!({"base":"R1","candidate":"R3"}))["changes"],
        json!([])
    );
    assert_eq!(
        x.call("project.diff", json!({"base":"R1","candidate":"R2"}))["changes"],
        preview["changes"]
    );
}
