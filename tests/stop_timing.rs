//! Diagnostic only, gated like the pressure cases. Times a cooperative stop
//! under source pressure in three parts: from sending the request to the
//! worker's reply stamp (accepted and recorded), from that stamp to the call
//! returning (reply delivered and the writer released), and a fresh reopen
//! that must read Stopped. Prints one line per case for the trial record.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use serde_json::json;
use std::{
    fs,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

fn micros_now() -> i128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_micros() as i128
}
/// RFC 3339 UTC with microseconds, as the response envelope writes it.
fn micros_of(stamp: &str) -> i128 {
    let (date, time) = stamp.trim_end_matches('Z').split_once('T').unwrap();
    let d: Vec<i64> = date.split('-').map(|x| x.parse().unwrap()).collect();
    let (hms, frac) = time.split_once('.').unwrap_or((time, "0"));
    let t: Vec<i64> = hms.split(':').map(|x| x.parse().unwrap()).collect();
    let (y, m, day) = (d[0], d[1], d[2]);
    // Days from civil, Howard Hinnant's algorithm.
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    let frac = format!("{:0<6}", &frac[..frac.len().min(6)]);
    (days as i128 * 86400 + (t[0] * 3600 + t[1] * 60 + t[2]) as i128) * 1_000_000
        + frac.parse::<i128>().unwrap()
}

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
        let mut b = json!({"schema":"bc.observation/1","source":"Festival","source_record":format!("record-{n}"),"source_rev":"1","event":"NorthPier-Day1","measure":"acts","unit":"acts","status":"final","published":1,"received":2,"value":10,"provenance":"fictional"}).to_string().into_bytes();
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

fn timed_stop(label: &str, s: &mut Session) {
    let sent = micros_now();
    let start = Instant::now();
    let r = s.raw("run.stop", json!({"run":"run-1","reason":"timed stop"}));
    let returned = start.elapsed().as_micros() as i128;
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(r["result"]["state"], "Stopped");
    let stamped = micros_of(r["as_of"].as_str().unwrap()) - sent;
    let reopen = Instant::now();
    let h = s.call("health.get", json!({}));
    let reopen_ms = reopen.elapsed().as_millis();
    assert_eq!(h["state"], "Stopped");
    assert!(h["checkpoint"].is_string(), "{h}");
    println!(
        "STOP {label}: accepted_and_recorded_ms {:.1} released_ms {:.1} total_ms {:.1} reopen_ms {reopen_ms}",
        stamped as f64 / 1000.0,
        (returned - stamped) as f64 / 1000.0,
        returned as f64 / 1000.0
    );
}

#[test]
#[ignore = "Diagnostic: needs capacity for 10,001 files"]
fn stop_timing_under_count_pressure() {
    for round in 1..=3 {
        let mut s = staged(10_001, 0);
        timed_stop(&format!("count 10001 round {round}"), &mut s);
    }
}

#[test]
#[ignore = "Diagnostic: needs at least 160 MiB of disposable input capacity"]
fn stop_timing_under_payload_pressure() {
    for round in 1..=3 {
        for count in [65, 513] {
            let mut s = staged(count, 262144);
            timed_stop(&format!("payload {count}x256KiB round {round}"), &mut s);
        }
    }
}

#[test]
#[ignore = "Diagnostic"]
fn stop_timing_idle() {
    for round in 1..=3 {
        let mut s = staged(0, 0);
        timed_stop(&format!("idle round {round}"), &mut s);
    }
}
