//! Cancel after actual files arrive, lose the initial reply, restart and
//! finish from the same verified cut. Never promote partial work to HEAD.
mod common;
use common::Session;
use serde_json::json;
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
fn example() -> (Session, serde_json::Value) {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x.until6();
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}));
    let q = x.plan(
        "project.export",
        json!({"snapshot":snap["snapshot"],"purpose":"practice","dest":"traveller","batch_size":1}),
    );
    (x, q)
}
#[test]
fn cancelled_export_survives_dead_worker_and_lost_reply() {
    let (mut x, q) = example();
    // Hold the live worker still while the export starts, so the cancel always
    // lands on a running job, however loaded the machine is. The call itself
    // copies the first batch; the paused worker copies nothing more.
    let pause = x.call(
        "run.pause",
        json!({"run":"run-1","reason":"hold the export"}),
    );
    let mut client = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .arg("project.export")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    client
        .stdin
        .take()
        .unwrap()
        .write_all(q.to_string().as_bytes())
        .unwrap();
    assert!(client.wait().unwrap().success());
    let first = x.call(
        "receipt.get",
        json!({"operation":"project.export","original_key":q["key"]}),
    )["receipt"]
        .clone();
    assert_eq!(first, x.cli(&q));
    let j = first["result"]["job"].clone();
    let a = json!({"job":j});
    let dir = x.root.join("files/traveller");
    let state = x.call("job.get", a.clone());
    assert!(state["completed"].as_u64().unwrap() > 0);
    assert_eq!(state["state"], "running");
    assert!(dir.join("COPY").is_file());
    assert!(!dir.join("HEAD").exists());
    x.call("job.cancel", json!({"job":j,"reason":"pause-exit"}));
    let at = x.call("job.get", a.clone());
    assert_eq!(at["state"], "cancelled");
    println!(
        "cancelled at {} / {} checkpoint {}",
        at["completed"], at["total"], at["checkpoint"]
    );
    // The worker runs again and must leave the cancelled export alone.
    x.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":pause["checkpoint"]}),
    );
    sleep(Duration::from_millis(300));
    assert_eq!(x.call("job.get", a.clone()), at);
    x.kill();
    assert_eq!(x.call("job.get", a.clone()), at);
    assert_eq!(first, x.cli(&q));
    assert_eq!(
        x.raw("job.resume", json!({"job":j,"checkpoint":"old"}))["error"]["code"],
        "STALE_REV"
    );
    x.call("run.recover", json!({"run":"run-1","mode":"repair"}));
    x.call("job.resume", json!({"job":j,"checkpoint":at["checkpoint"]}));
    let start = Instant::now();
    loop {
        let v = x.call("job.get", a.clone());
        if v["state"] != "running" {
            assert_eq!(v["state"], "succeeded", "{v}");
            assert_eq!(v["completed"], v["total"]);
            assert_eq!(v["attempts"], 2);
            assert_eq!(v["result"]["verified"], true);
            assert_eq!(
                fs::read_to_string(dir.join("HEAD")).unwrap(),
                v["result"]["manifest"]
            );
            println!("verified {} files and HEAD", v["completed"]);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(28));
        sleep(Duration::from_millis(40));
    }
    x.stop();
}
#[test]
fn resume_rejects_changed_intent() {
    let (mut x, q) = example();
    let j = x.cli(&q)["result"]["job"].clone();
    x.call("job.cancel", json!({"job":j,"reason":"hold"}));
    let at = x.call("job.get", json!({"job":j}));
    let dir = x.root.join("files/traveller");
    fs::write(dir.join("COPY"), b"mismatch").unwrap();
    let r = x.raw("job.resume", json!({"job":j,"checkpoint":at["checkpoint"]}));
    assert_eq!(r["error"]["code"], "DESTINATION_BUSY", "{r}");
    assert_eq!(at, x.call("job.get", json!({"job":j})));
    assert!(!dir.join("HEAD").exists());
    x.stop();
}
