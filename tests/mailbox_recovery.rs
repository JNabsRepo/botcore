//! Exercise the real API 1 queue deadline. Only the synthetic owner's
//! consumer is stalled, so the reproduction does not depend on machine load.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::fs;

#[test]
fn relative_home_names_are_not_mailbox_lanes() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    // A single relative component has an empty path as its parent. The
    // worker must never try to lease that parent when publishing ready.
    for name in ["requests", "replies", "ordinary", "./requests"] {
        for (mode, launch) in [("once", "foreground"), ("continuous", "detached")] {
            let workspace = Session::new();
            fs::create_dir(&workspace.root).unwrap();
            let mut x = Session::new();
            x.root = workspace.root.join(name);
            x.setup();
            let q = x.plan(
                "run.start",
                json!({"revision":"R1","worker_grant":"w-P","mode":mode,"launch":launch,"clock":"utc"}),
            );
            let mut child = Command::new(env!("CARGO_BIN_EXE_botcore"))
                .current_dir(&workspace.root)
                .env_clear()
                .env("BOTCORE_HOME", name)
                .arg("run.start")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(q.to_string().as_bytes())
                .unwrap();
            let out = child.wait_with_output().unwrap();
            let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(reply["status"], "ok", "{name} {launch} {reply}");
            assert!(out.status.success());
            if launch == "detached" {
                assert_eq!(x.call("health.get", json!({}))["state"], "Running");
                x.stop();
            }
            assert_eq!(x.call("health.get", json!({}))["state"], "Stopped");
            assert!(!x.root.join("ready").exists());
        }
    }
}

#[test]
fn loaded_health_timeout_never_sends_a_reader_to_a_write_receipt() {
    let mut x = Session::new();
    x.setup();
    let queued = fs::File::open(x.root.join("writer.lock")).unwrap();
    queued.lock().unwrap();
    fs::write(
        x.root.join("ready"),
        br#"{"project":"P","generation":1,"run":"run-1"}"#,
    )
    .unwrap();
    let q = json!({"api":1,"op":"health.get","project":"P","request_id":"measure-128","key":"measure-key-128","args":{}});
    let reply = x.cli(&q);
    eprintln!("stalled reader {reply}");
    drop(queued);
    assert_eq!(reply["status"], "held");
    assert_eq!(reply["error"]["code"], "DEADLINE");
    assert_eq!(reply["next"][0], q);
    assert_eq!(x.cli(&reply["next"][0])["result"]["state"], "Stopped");
}

#[test]
fn recovery_is_scoped_and_never_discards_read_options() {
    let q = json!({"api":1,"op":"team.inspect","project":"P","grant":"alice","review":true,"expected_rev":3,
        "request_id":"check","page":{"limit":1,"cursor":"abc"},"args":{"part":"effects"}});
    for read in [q.clone(), {
        let mut keyed = q.clone();
        keyed["key"] = json!("measure-key-128");
        keyed
    }] {
        for code in ["DEADLINE", "STORE_UNAVAILABLE", "ACK_UNKNOWN"] {
            let r = botcore::reject(&read, code);
            assert_eq!(r["next"][0], read, "{r}");
            assert_ne!(r["error"]["code"], "ACK_UNKNOWN");
        }
    }
    let expired = json!({"api":1,"op":"health.get","project":"P","request_id":"time","deadline":"2020-01-01T00:00:00.000000Z","args":{}});
    assert_eq!(botcore::reject(&expired, "DEADLINE")["next"], json!([]));
}

#[test]
fn lost_write_lookup_is_scoped_and_unknown_is_not_a_commit() {
    let mut x = Session::new();
    x.setup();
    let q=x.req("plan.create",json!({"operation":"run.start","base":1,"target":"R1","proposed":{"revision":"R1","worker_grant":"w-P","mode":"continuous","launch":"detached","clock":"utc"}}));
    let err = botcore::reject(&q, "ACK_UNKNOWN");
    let lookup = &err["next"][0];
    assert_eq!(lookup["project"], "P");
    assert_eq!(lookup["op"], "receipt.get");
    assert_eq!(lookup["args"]["original_key"], q["key"]);
    assert_eq!(x.cli(lookup)["result"]["state"], "unknown");
    // The original queued write commits after our first lookup. Simulate
    // losing that acknowledgement, reopen twice, and check exact idempotence.
    let committed: Value = x.cli(&q);
    assert_eq!(committed["status"], "ok", "{committed}");
    assert_eq!(x.cli(lookup)["result"]["receipt"], committed);
    assert_eq!(x.cli(&q), committed);
    let mut other = q.clone();
    other["args"]["target"] = json!("R2");
    assert_eq!(x.cli(&other)["error"]["code"], "KEY_REUSED");
}
