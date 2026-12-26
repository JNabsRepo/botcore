//! Isolated CLI clients. The watcher remains alive after the setup client exits.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    thread,
    time::{Duration, Instant},
};

fn home() -> Session {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    x
}
fn draft() -> Value {
    json!({"template":"watch/1","project":"atlas","source":{"poll_ms":250},
        "watch":{"event":format!("IceGarden-{}",std::process::id()),"source":"HillCouncil",
        "measure":"overnightLow","unit":"C","station":"Garden"},
        "rule":{"op":"lte","target":-5}})
}
fn record(id: &str, n: i64) -> Value {
    let mut doc = draft()["watch"].clone();
    doc.as_object_mut().unwrap().extend(
        json!({"schema":"bc.observation/1","source_record":id,
        "source_rev":"1","published":1,"value":n,"status":"final","provenance":"fictional"})
        .as_object()
        .unwrap()
        .clone(),
    );
    doc
}
fn submit(id: &str, r: &Value) -> Value {
    json!({"source":"inbox","delivery":id,"record":r})
}
fn effects(x: &mut Session, n: usize) -> Value {
    let until = Instant::now() + Duration::from_secs(6);
    loop {
        let e = x.call("output.list", json!({"state":"acknowledged"}))["effects"].clone();
        let count = e.as_array().unwrap().len();
        if count == n {
            return e;
        }
        assert!(count < n && Instant::now() < until, "{e}");
        thread::sleep(Duration::from_millis(25));
    }
}
fn check(x: &mut Session, n: usize, verdict: &str, revision: &str) -> Value {
    let id = effects(x, n)[n - 1]["decision"].clone();
    let d = x.call("decision.explain", json!({"decision":id}))["minimal"].clone();
    println!("boundary {d}");
    assert_eq!(d["event"], draft()["watch"]["event"]);
    assert_eq!(d["verdict"], verdict);
    assert_eq!(d["revision"], revision);
    assert_eq!(d["criterion"]["watch"], draft()["watch"]);
    let b = json!({"minute":d["minute"],"seq":d["seq"],"view":"known"});
    assert_eq!(
        x.call("evidence.query", json!({"event":d["event"],"boundary":b}))["decision"],
        d
    );
    d
}
#[test]
fn discover_and_validate_a_closed_draft() {
    let mut x = home();
    let d = x.call("system.discover", json!({"goal":"start","free_only":true}));
    println!("templates {}", d["templates"]);
    let mut legacy = json!({"template":"two-events/1","source":{"poll_ms":250},"target":13});
    assert_eq!(
        x.call("project.validate", json!({"draft":legacy}))["resolved"]["target"],
        13
    );
    legacy["event"] = json!("CornerFair");
    assert_eq!(
        x.raw("project.validate", json!({"draft":legacy}))["error"]["code"],
        "UNSUPPORTED_DRAFT"
    );
    let example = &d["authoring"]["draft"];
    assert_eq!(example["template"], "watch/1");
    x.call("project.validate", json!({"draft":example}));
    for op in ["eq", "gt", "lt", "gte", "lte"] {
        let mut def = draft();
        def["rule"]["op"] = json!(op);
        x.call("project.validate", json!({"draft":def}));
    }
    for (ptr, value) in [
        ("/watch/event", json!("../a")),
        ("/watch/station", Value::Null),
        ("/project", json!("path/to/id")),
        ("/rule/op", json!("exec")),
        ("/rule/target", json!("9")),
    ] {
        let mut def = draft();
        *def.pointer_mut(ptr).unwrap() = value;
        assert_eq!(
            x.raw("project.validate", json!({"draft":def}))["status"],
            "rejected"
        );
    }
    let mut def = draft();
    def["rule"]["command"] = json!("noop");
    assert_eq!(
        x.raw("project.validate", json!({"draft":def}))["status"],
        "rejected"
    );
}

#[test]
fn delegated_fresh_event_correct_change_recover_and_revert() {
    let mut x = home();
    x.apply("access.change",json!({"subject":"author","reason":"offline review","change":{
        "project":"atlas","operations":["project.validate","project.create","project.open","project.diff","project.apply","project.revert","plan.create","run.start","run.pause","run.resume","run.recover","run.stop","output.list","decision.explain","evidence.query","health.get","input.submit","record.get"]}}));
    x.grant = Some("author".into());
    let mut def = x.call("project.validate", json!({"draft":draft()}))["resolved"].clone();
    let mut other = def.clone();
    other["project"] = json!("other");
    assert_eq!(x.raw("plan.create",json!({"operation":"project.create","target":"practice-root","proposed":{"root":"practice-root","draft":other}}))["error"]["code"],"FORBIDDEN");
    let c = x.apply(
        "project.create",
        json!({"root":"practice-root","draft":def}),
    );
    assert_eq!(c["project"], "atlas");
    x.project = c["project"].as_str().unwrap().to_string();
    let start = json!({"revision":c["revision"],"worker_grant":c["worker_grant"],"mode":"continuous","launch":"detached","clock":"utc"});
    let mut invalid = start.clone();
    invalid["clock"] = json!("practice");
    let q = x.plan("run.start", invalid);
    assert_eq!(x.cli(&q)["error"]["code"], "CLOCK_FORBIDDEN");
    let run = x.apply("run.start", start)["run"].clone();

    // Every invocation above closed. Publish a new immutable file only now.
    let mut wrong = record("blog", 5);
    wrong["source"] = json!("FanJournal");
    let inbox = x.root.join("projects/atlas/inbox");
    let mut file = fs::File::create_new(inbox.join("notice.part")).unwrap();
    file.write_all(wrong.to_string().as_bytes()).unwrap();
    file.sync_all().unwrap();
    drop(file);
    fs::rename(inbox.join("notice.part"), inbox.join("notice.json")).unwrap();
    assert_eq!(check(&mut x, 1, "WAIT", "R1")["excluded"]["blog"], "source");
    let first = record("early", -5);
    x.call("input.submit", submit("one", &first));
    let original = check(&mut x, 2, "YES", "R1");
    x.kill();
    assert_eq!(x.call("health.get", json!({}))["state"], "Interrupted");
    x.call("run.recover", json!({"run":run,"mode":"inspect"}));
    x.call("run.recover", json!({"run":run,"mode":"repair"}));
    let h = x.call("health.get", json!({}));
    assert_eq!(h["generation"], 2);
    assert_eq!(
        x.call("input.submit", submit("repeat", &first))["disposition"],
        "duplicate"
    );
    x.call("input.submit", submit("two", &record("late", -1)));
    let conflict = check(&mut x, 3, "REVIEW", "R1");
    let mut replacement = record("corrected", -5);
    replacement["supersedes"] = json!("late");
    assert_eq!(
        x.raw("input.submit", submit("unexplained", &replacement))["error"]["code"],
        "REVIEW_REQUIRED"
    );
    replacement["correction_reason"] = json!("transcription");
    for (key, value) in [
        ("source", "Wrong"),
        ("station", "Other"),
        ("measure", "rain"),
        ("unit", "F"),
        ("status", "draft"),
        ("supersedes", "never"),
        ("supersedes", "blog"),
    ] {
        let mut bad = replacement.clone();
        bad[key] = json!(value);
        let r = x.raw("input.submit", submit("invalid", &bad));
        assert_eq!(r["error"]["code"], "REVIEW_REQUIRED", "{r}");
        assert_eq!(r["writes"], json!([]));
    }
    x.call("input.submit", submit("three", &replacement));
    let corrected = check(&mut x, 4, "YES", "R1");
    assert_eq!(corrected["used"], json!(["early", "corrected"]));
    assert_eq!(corrected["excluded"]["late"], "replaced");
    let mut stale = record("again", -1);
    stale["supersedes"] = json!("late");
    stale["correction_reason"] = json!("retry");
    assert_eq!(
        x.raw("input.submit", submit("stale", &stale))["error"]["code"],
        "REVIEW_REQUIRED"
    );

    let pause = x.call("run.pause", json!({"run":run,"reason":"test another rule"}));
    let opened = x.call("project.open", json!({}));
    let mut swapped = def.clone();
    swapped["watch"]["source"] = json!("Another");
    let q = x.plan(
        "project.apply",
        json!({"base":opened["revision"],"lock":opened["lock"],"draft":swapped}),
    );
    assert_eq!(x.cli(&q)["error"]["code"], "REVIEW_REQUIRED");
    def["rule"] = json!({"op":"gt","target":0});
    let delta = x.call(
        "project.diff",
        json!({"base":opened["revision"],"candidate":def}),
    );
    assert_eq!(delta["changes"][0]["path"], "/rule");
    let applied = x.apply(
        "project.apply",
        json!({"base":opened["revision"],"lock":opened["lock"],"draft":def}),
    );
    assert_eq!(applied["revision"], "R2");
    assert_eq!(
        x.call("project.open", json!({}))["drift"],
        json!(["previous-revision"])
    );
    x.apply(
        "run.resume",
        json!({"run":run,"checkpoint":pause["checkpoint"]}),
    );
    x.call("input.submit", submit("four", &record("extra", -5)));
    let edited = check(&mut x, 5, "NO", "R2");
    assert_eq!(edited["criterion"]["rule"], def["rule"]);
    let pause = x.call("run.pause", json!({"run":run,"reason":"restore rule"}));
    x.apply(
        "project.revert",
        json!({"prior":"R1","reason":"comparison complete"}),
    );
    x.apply(
        "run.resume",
        json!({"run":run,"checkpoint":pause["checkpoint"]}),
    );
    x.call("input.submit", submit("five", &record("last", -5)));
    check(&mut x, 6, "YES", "R3");
    for old in [original, conflict, edited] {
        assert_eq!(
            x.call("decision.explain", json!({"decision":old["id"]}))["minimal"],
            old
        );
    }
    x.stop();
}

#[test]
fn compact_utc_evidence_reopens_only_after_authorized_local_copy() {
    let mut x = home();
    let def = draft();
    let c = x.apply(
        "project.create",
        json!({"root":"practice-root","draft":def}),
    );
    x.project = c["project"].as_str().unwrap().to_owned();
    x.apply(
        "storage.bind",
        json!({"role":"backup","binding":"vault","profile":"local"}),
    );
    x.apply("run.start",json!({"revision":c["revision"],"worker_grant":c["worker_grant"],"mode":"continuous","launch":"detached","clock":"utc"}));
    for i in 0..33 {
        let id = format!("entry-{i}");
        x.call("input.submit", submit(&id, &record(&id, -5)));
    }
    let before = check(&mut x, 33, "YES", "R1");
    x.stop();
    let mut changed = def;
    changed["rule"] = json!({"op":"lt","target":-5});
    x.apply(
        "project.apply",
        json!({"base":"R1","lock":c["lock"],"draft":changed}),
    );
    assert_eq!(
        x.raw("snapshot.create", json!({"purpose":"practice"}))["error"]["code"],
        "RIGHTS_HELD"
    );
    x.apply("rights.record",json!({"target":"source","grant":{"local":true,"transfer":true},"reason":"Owner-generated fictional records in disposable local test"}));
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}));
    assert_eq!(
        x.call(
            "snapshot.verify",
            json!({"snapshot":snap["snapshot"],"depth":"semantic"})
        )["integrity"],
        "verified"
    );
    let backup = x.apply(
        "backup.create",
        json!({"snapshot":snap["snapshot"],"dest":"checkpoint"}),
    );
    x.project.clear();
    x.apply(
        "backup.restore",
        json!({"backup":backup["backup"],"binding":"vault","dest":"check"}),
    );
    x.project = "check".into();
    let open = x.call("project.open", json!({}));
    assert_eq!(open["effective"]["rule"], changed["rule"]);
    assert_eq!(open["state"], "Stopped");
    assert!(open["worker_grant"].is_null());
    assert_eq!(
        x.call("decision.explain", json!({"decision":before["id"]}))["minimal"],
        before
    );
    let q=x.plan("run.start",json!({"revision":open["revision"],"worker_grant":c["worker_grant"],"mode":"continuous","launch":"detached","clock":"utc"}));
    assert_eq!(x.cli(&q)["error"]["code"], "FORBIDDEN");
}
