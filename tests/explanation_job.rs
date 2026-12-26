mod common;
use common::Session;
use serde_json::json;
#[test]
fn rationale_then_cancel_resume_and_recheck_identity() {
    let mut s = Session::new();
    s.setup();
    s.start("practice");
    s.until6();
    let before = s.call("decision.explain", json!({"decision":"d-6"}))["minimal"].clone();
    let a = json!({"source":{"schema":"bc.explanation/1","decision":"d-6","limit":1},"lock":"practice-v1","boundary":{"view":"known"}});
    let req = s.req("replay.run", a.clone());
    let first = s.cli(&req)["result"].clone();
    assert_eq!(first["job_state"], "queued", "{first}");
    assert_eq!(first["decisions"][0]["verdict"], before["verdict"]);
    let j = &first["job"];
    let receipt = s.call(
        "receipt.get",
        json!({"operation":"replay.run","original_key":req["key"]}),
    );
    assert_eq!(receipt["receipt"]["result"]["job"], *j);
    s.deliver("D");
    s.advance(8);
    let mut ids = vec![];
    loop {
        let old = s.call("job.get", json!({"job":j}));
        if old["state"] == "succeeded" {
            break;
        }
        if ids.len() == 1 {
            s.call("job.cancel", json!({"job":j,"reason":"interruption"}));
            s.stop();
            assert_eq!(s.call("job.get", json!({"job":j}))["state"], "cancelled");
        }
        let args = json!({"job":j,"checkpoint":old["checkpoint"]});
        let q = s.req("job.resume", args.clone());
        let v = s.cli(&q);
        assert_eq!(v["status"], "ok", "{v}");
        assert_eq!(v["result"], s.cli(&q)["result"]);
        assert_ne!(s.raw("job.resume", args)["status"], "ok");
        let now = s.call("job.get", json!({"job":j}));
        let p = &now["result"]["page"];
        assert_eq!(
            p["evidence_window"]["decision_digest"],
            botcore::digest(&before)
        );
        ids.push(p["visible"][0].clone());
        assert!(ids.len() <= 10);
    }
    assert_eq!(before["visible"], json!(ids));
    s.apply("access.change",json!({"subject":"observer","reason":"grant job only","change":{"project":"P","operations":["job.get","replay.run","record.get"]}}));
    s.grant = Some("observer".into());
    for (op, b) in [
        ("replay.run", a),
        ("job.get", json!({"job":j})),
        ("record.get", json!({"record":j})),
    ] {
        assert_eq!(s.raw(op, b)["error"]["code"], "FORBIDDEN");
    }
}
