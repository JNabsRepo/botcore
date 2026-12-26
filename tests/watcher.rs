mod common;
use common::*;
use serde_json::json;
#[test]
fn close_setup_crash_then_recover() {
    let mut x = Session::new();
    let d = x.call(
        "system.discover",
        json!({"goal":"watch-evidence","free_only":true}),
    );
    assert!(d["capabilities"].as_array().unwrap().len() >= 98);
    x.setup();
    assert_eq!(
        x.raw(
            "project.validate",
            json!({"draft":{"template":"two-events/1","source":{"poll_ms":50}}})
        )["error"]["suggested"],
        1000
    );
    x.start("practice");
    assert_eq!(
        x.call("run.status", json!({"run":"run-1"}))["state"],
        "Running"
    );
    x.until6();
    x.kill();
    assert_eq!(x.call("health.get", json!({}))["state"], "Interrupted");
    x.call("run.recover", json!({"run":"run-1","mode":"repair"}));
    x.deliver("C");
    x.deliver("D");
    x.advance(8);
    for (id, verdict) in [
        ("d-5", "WAIT"),
        ("d-6", "YES"),
        ("d-8", "REVIEW"),
        ("field-8", "WAIT"),
    ] {
        let d = x.call("decision.explain", json!({"decision":id}));
        println!("{d}");
        assert_eq!(d["minimal"]["verdict"], verdict);
        if id == "d-6" {
            assert_eq!(d["minimal"]["visible"], json!(["A", "B", "C"]))
        }
    }
    let e = x.call("output.list", json!({}));
    assert_eq!(
        e["effects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["decision"] == "d-6" && e["state"] == "acknowledged")
            .count(),
        1
    );
    assert_eq!(
        x.call("review.list", json!({}))["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    x.deliver("E");
    x.deliver("H");
    x.advance(9);
    for (id, v) in [("d-9", "YES"), ("field-9", "NO"), ("d-8", "REVIEW")] {
        assert_eq!(
            x.call("decision.explain", json!({"decision":id}))["minimal"]["verdict"],
            v
        )
    }
    x.stop();
}

#[test]
fn interruption_before_publication_and_verified_retry() {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    for c in ["A", "B", "F", "G", "C"] {
        x.deliver(c)
    }
    let dir = x.root.join("projects/P");
    std::fs::rename(dir.join("journal"), dir.join("standby")).unwrap();
    x.advance(6);
    let effects = x.call("output.list", json!({}))["effects"].clone();
    assert!(
        effects
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["state"] == "pending")
    );
    x.kill();
    std::fs::rename(dir.join("standby"), dir.join("journal")).unwrap();
    x.call("run.recover", json!({"run":"run-1","mode":"repair"}));
    std::thread::sleep(std::time::Duration::from_millis(80));
    let ack = x.call("output.list", json!({"state":"acknowledged"}));
    assert_eq!(ack["effects"].as_array().unwrap().len(), 2);
    for e in effects.as_array().unwrap() {
        let bytes = std::fs::read(
            dir.join("journal")
                .join(format!("{}.json", e["key"].as_str().unwrap())),
        )
        .unwrap();
        assert_eq!(botcore::hash(&bytes), e["payload_digest"])
    }
    x.stop()
}
#[test]
fn grants_and_retry_before_plan_recheck() {
    let mut x = Session::new();
    x.setup();
    let mut q=x.plan("access.change",json!({"subject":"reader","reason":"test","change":{"project":"P","operations":["access.inspect","project.open"]}}));
    let r = x.cli(&q);
    assert_eq!(r["status"], "ok", "{r}");
    q["request_id"] = json!("lost");
    assert_eq!(x.cli(&q), r);
    q["args"]["reason"] = json!("altered");
    assert_eq!(x.cli(&q)["error"]["code"], "KEY_REUSED");
    x.grant = Some("reader".into());
    x.call("project.open", json!({}));
    assert_eq!(
        x.raw("run.stop", json!({"run":"run-1","reason":"test"}))["error"]["code"],
        "FORBIDDEN"
    );
    x.grant = None;
    x.call(
        "access.revoke",
        json!({"grant_id":"reader","reason":"test"}),
    );
    x.grant = Some("reader".into());
    assert_eq!(
        x.raw("project.open", json!({}))["error"]["code"],
        "FORBIDDEN"
    );
}
#[test]
fn real_clock_new_owner_file_and_pause() {
    let mut x = Session::new();
    x.setup();
    x.start("utc");
    let pause = x.call("run.pause", json!({"run":"run-1","reason":"manual"}));
    let dir = x.root.join("projects/P/inbox");
    let x1 = json!({"schema":"bc.observation/1","source":"Festival","source_record":"guest","source_rev":"1","event":"NorthPier-Day1","measure":"acts","unit":"acts","value":13,"published":1,"status":"final","provenance":"fictional"});
    std::fs::write(dir.join("guest.part"), x1.to_string()).unwrap();
    std::fs::rename(dir.join("guest.part"), dir.join("guest.json")).unwrap();
    assert_eq!(x.call("output.list", json!({}))["effects"], json!([]));
    x.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":pause["checkpoint"]}),
    );
    std::thread::sleep(std::time::Duration::from_millis(510));
    let effects = x.call("output.list", json!({}));
    let d = effects["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["decision"].as_str().unwrap().starts_with("d-"))
        .unwrap();
    assert_eq!(
        x.call("decision.explain", json!({"decision":d["decision"]}))["minimal"]["verdict"],
        "NO"
    );
    x.stop()
}
