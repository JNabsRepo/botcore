#![cfg(target_os = "linux")]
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
#[test]
fn once_persists_completion_and_removes_ready() {
    let mut s = Session::new();
    s.setup();
    let ob = json!({"schema":"bc.observation/1","source":"Festival","source_record":"new","source_rev":"1","event":"NorthPier-Day1","status":"final","measure":"acts","unit":"acts","value":10,"published":1,"provenance":"fictional"});
    fs::write(s.root.join("projects/P/inbox/start.json"), ob.to_string()).unwrap();
    let r=s.apply("run.start",json!({"mode":"once","clock":"utc","launch":"foreground","revision":"R1","worker_grant":"w-P"}));
    let h = s.call("health.get", json!({}));
    println!(
        "start={r} final={h} ready={}",
        s.root.join("ready").exists()
    );
    assert_eq!(h["state"], "Stopped");
    assert_eq!(
        s.call("output.list", json!({}))["effects"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(!s.root.join("ready").exists());
    assert!(h["checkpoint"].is_string());
    assert_eq!(r["state"], "Starting"); // immutable start receipt, never use as final status
    assert_eq!(h["pending_effects"], 0);
}
#[test]
fn interrupted_worker_never_exposes_a_live_scan() {
    let mut s = Session::new();
    s.setup();
    s.start("utc");
    sleep(Duration::from_millis(310));
    let before = s.call("health.get", json!({}));
    s.kill();
    let dead = s.call("health.get", json!({}));
    println!("live={before} after={dead}");
    assert_eq!(dead["state"], "Interrupted");
    assert_eq!(dead["desired"], "Running");
    assert!(before["live_scan_ms"].is_number());
    assert!(dead["live_scan_ms"].is_null());
    assert_eq!(dead["freshness"], "unknown");
    assert!(dead["guidance"].as_str().unwrap().contains("foreground"));
    assert!(dead.get("last_durable_scan_ms").is_some());
    assert!(dead["last_durable_seq"].is_number());
    s.call("run.recover", json!({"run":"run-1","mode":"repair"}));
    s.stop();
    let h = s.call("health.get", json!({}));
    assert_eq!(h["generation"], 2);
    assert_eq!(h["desired"], "Stopped");
}
#[test]
fn sigterm_of_foreground_preserves_pause_and_repair_can_choose_foreground() {
    let mut s = Session::new();
    s.setup();
    s.start("practice");
    let p = s.call("run.pause", json!({"run":"run-1","reason":"pin"}));
    s.kill();
    let q = s.req(
        "run.recover",
        json!({"run":"run-1","mode":"repair","launch":"foreground"}),
    );
    let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &s.root)
        .arg("run.recover")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin
        .take()
        .unwrap()
        .write_all(q.to_string().as_bytes())
        .unwrap();
    let started = Instant::now();
    loop {
        if c.try_wait().unwrap().is_some() {
            panic!(
                "foreground recovery exited early {}",
                String::from_utf8_lossy(&c.wait_with_output().unwrap().stdout)
            )
        }
        if started.elapsed() > Duration::from_secs(8) {
            c.kill().unwrap();
            c.wait().unwrap();
            panic!("no paused generation")
        }
        sleep(Duration::from_millis(70));
        let h = s.raw("health.get", json!({}));
        if h["result"]["generation"] == 2 && h["result"]["state"] == "Paused" {
            break;
        }
    }
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // SAFETY: target is our own unreaped foreground child process only.
    assert_eq!(unsafe { kill(i32::try_from(c.id()).unwrap(), 15) }, 0);
    assert!(!c.wait().unwrap().success());
    let dead = s.call("health.get", json!({}));
    assert_eq!(dead["state"], "Interrupted");
    assert_eq!(dead["desired"], "Paused");
    assert_eq!(dead["checkpoint"], p["checkpoint"]);
    s.call(
        "run.recover",
        json!({"run":"run-1","mode":"repair","launch":"detached"}),
    );
    let h = s.call("health.get", json!({}));
    assert_eq!(h["state"], "Paused");
    assert_eq!(h["checkpoint"], p["checkpoint"]);
    s.stop();
}
#[test]
fn delegated_shortcut_points_to_existing_project_path() {
    let mut s = Session::new();
    s.setup();
    let before = s.call("project.open", json!({}));
    let resp = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &s.root)
        .env("BOTCORE_GRANT", "student")
        .arg("--practice")
        .output()
        .unwrap();
    assert!(!resp.status.success());
    assert_eq!(before, s.call("project.open", json!({})));
    let e = String::from_utf8_lossy(&resp.stderr);
    assert!(
        e.contains("system.discover") && e.contains("project.list"),
        "{e}"
    );
}
