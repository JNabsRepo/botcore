//! Explicitly gated because these cases need dedicated local scratch capacity.
//! They measure pressure on the sealed source, outside the process heap.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use serde_json::json;
use std::{
    fs,
    thread::sleep,
    time::{Duration, Instant},
};
fn staged(count: usize, bytes: usize) -> Session {
    let mut s = Session::new();
    s.setup();
    s.start("practice");
    let pause = s.call(
        "run.pause",
        json!({"run":"run-1","reason":"prepare a sealed burst"}),
    );
    let dir = s.root.join("projects/P/inbox");
    for n in 0..count {
        let mut b=json!({"schema":"bc.observation/1","source":"Festival","source_record":format!("record-{n}"),"source_rev":"1","event":"NorthPier-Day1","measure":"acts","unit":"acts","status":"final","published":1,"received":2,"value":10,"provenance":"fictional"}).to_string().into_bytes();
        if bytes > b.len() {
            b.resize(bytes, b' ');
        }
        let part = dir.join("new.part");
        fs::write(&part, b).unwrap();
        fs::rename(part, dir.join(format!("input-{n}.json"))).unwrap();
    }
    s.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":pause["checkpoint"]}),
    );
    s
}
fn end(s: &mut Session, records: usize) {
    let start = Instant::now();
    let stopped = s.call(
        "run.stop",
        json!({"run":"run-1","reason":"bounded pressure test"}),
    );
    println!("offered {records} stop_ms {}", start.elapsed().as_millis());
    assert_eq!(stopped["state"], "Stopped");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(
        fs::read_dir(s.root.join("projects/P/inbox"))
            .unwrap()
            .count(),
        records
    );
}
#[test]
#[ignore = "Needs capacity for 10,001 files"]
fn pressure_by_count_holds_without_admission() {
    let mut s = staged(10_001, 0);
    let start = Instant::now();
    loop {
        let state = s.call("health.get", json!({}));
        if state["state"] == "Held" {
            assert_eq!(state["holds"], json!(["QUOTA"]));
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        sleep(Duration::from_millis(80));
    }
    assert_eq!(
        s.call("source.inspect", json!({"source":"inbox"}))["receipts"],
        json!({})
    );
    end(&mut s, 10_001)
}
#[test]
#[ignore = "Needs at least 160 MiB of disposable input capacity"]
fn pressure_by_payload_defers_and_drains_without_loss() {
    for count in [65, 513] {
        let mut s = staged(count, 262144);
        let start = Instant::now();
        let mut observed = false;
        loop {
            let state = s.call("health.get", json!({}));
            assert_eq!(state["state"], "Running");
            let lag = state["backlog"].as_u64().unwrap();
            let peak = lag.max(state["deferred_peak"].as_u64().unwrap_or(0));
            if peak > 0 && !observed {
                println!("observed peak deferred {peak} of {count}");
                observed = true;
            }
            if lag == 0 {
                let receipts = s.inbox_receipts();
                let admitted = receipts.as_object().unwrap();
                if admitted.len() == count {
                    assert!(
                        admitted
                            .values()
                            .all(|v| v["receipt"]["disposition"] == "accepted")
                    );
                    break;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(100));
            sleep(Duration::from_millis(80));
        }
        println!(
            "unique inputs {count}, bytes {}, elapsed_ms {}",
            count * 262144,
            start.elapsed().as_millis()
        );
        assert!(observed);
        end(&mut s, count)
    }
}
