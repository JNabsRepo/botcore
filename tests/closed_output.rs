//! Closing the reply reader is not consent to repeat a mutation.
#![cfg(unix)]
use std::{
    io::Write,
    process::{Command, Stdio},
};
#[test]
fn closed_discovery_reader_reports_transport_failure_without_a_panic() {
    let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .arg("system.discover")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The process cannot produce the response until stdin is closed.
    drop(c.stdout.take());
    c.stdin.take().unwrap().write_all(br#"{"api":1,"op":"system.discover","request_id":"truncated","args":{"goal":"watch-evidence","free_only":true}}"#).unwrap();
    let out = c.wait_with_output().unwrap();
    let msg = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(7), "{msg}");
    assert!(
        msg.contains("receipt.get") && !msg.contains("panicked"),
        "{msg}"
    );
}
