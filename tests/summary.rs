//! A handoff is one read at one cut, irrespective of the caller or worker state.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn view() -> Value {
    json!({"revision":{"view":"current-handoff"}})
}

fn restricted(x: &Session, grant: &str, ok: bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .env("BOTCORE_GRANT", grant)
        .args(["--handoff", "P"])
        .output()
        .unwrap();
    assert_eq!(out.status.success(), ok);
    if ok {
        let g: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(g["client_save_allowed"], false);
        assert_eq!(g["project"], "P");
    } else {
        assert!(String::from_utf8_lossy(&out.stderr).contains("FORBIDDEN"));
        assert!(out.stdout.is_empty());
    }
}

fn verify(x: &mut Session, state: &str) {
    let health = x.call("health.get", json!({}));
    let v = x.raw("project.open", view());
    assert_eq!(v["status"], "ok", "{}", v["error"]);
    let g = &v["result"]["guides"];
    let snap = &g["snapshot"];
    assert_eq!(g["state"], state);
    assert_eq!(g["checkpoint"], health["checkpoint"]);
    assert_eq!(snap["high_water"], health["last_durable_seq"]);
    assert_eq!(snap["generation"], health["generation"]);
    assert_eq!(snap["head"], health["head"]);
    assert_eq!(snap["revision"], v["result"]["revision"]);
    assert_eq!(snap["archive_pages_read"], 0);
    let output = x.raw("output.list", json!({"state":"acknowledged"}));
    assert_eq!(snap["high_water"], output["high_water"]);
    let last = output["result"]["effects"].as_array().unwrap().last();
    if let Some(e) = last {
        let d = x.call("decision.explain", json!({"decision":e["decision"]}));
        let a = &snap["latest"];
        for k in ["ack_seq", "payload_digest", "decision", "seq"] {
            assert_eq!(a[k], e[k]);
        }
        assert_eq!(a["effect"], e["key"]);
        for k in ["minute", "verdict", "revision", "run"] {
            assert_eq!(a[k], d["minimal"][k]);
        }
    } else {
        assert!(snap["latest"].is_null());
    }
    let mut stale = x.req("project.open", view());
    stale["expected_rev"] = json!(9999);
    assert_eq!(x.cli(&stale)["error"]["code"], "STALE_REV");
}

#[test]
fn last_by_effect_order_is_stable_during_start_and_after_stop() {
    let mut x = Session::new();
    x.setup();
    verify(&mut x, "Stopped");
    x.start("practice");
    x.until6();
    for _ in 0..100 {
        if x.call("output.list", json!({"state":"acknowledged"}))["effects"]
            .as_array()
            .unwrap()
            .len()
            == 4
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    assert_eq!(
        x.call("output.list", json!({"state":"acknowledged"}))["effects"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    verify(&mut x, "Running");
    x.stop();
    verify(&mut x, "Stopped");
}

#[test]
fn practice_requires_current_scoped_authority() {
    let mut x = Session::new();
    x.setup();
    x.project.clear();
    let ops = [
        "project.open",
        "health.get",
        "access.inspect",
        "output.list",
        "decision.explain",
        "record.get",
    ];
    for (name, n, ttl) in [
        ("limited", 5, 60000),
        ("returner", 6, 60000),
        ("expired", 6, 1),
    ] {
        x.apply("access.change",json!({"subject":name,"change":{"project":"P","operations":&ops[..n],"ttl_ms":ttl},"reason":"resume"}));
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
    x.project = "P".into();
    for name in ["unknown", "limited", "expired"] {
        x.grant = Some(name.into());
        assert_eq!(x.raw("project.open", view())["error"]["code"], "FORBIDDEN");
        restricted(&x, name, false);
    }
    restricted(&x, "returner", true);
    x.grant = Some("returner".into());
    let g = x.call("project.open", view())["guides"].clone();
    assert_eq!(g["client_save_allowed"], false);
    assert!(g["replay"]["note"].is_string());
    assert_eq!(g["replay"]["note"], g["files"]["BOT-HANDOFF.md"]);
    assert!(!g.to_string().contains("returner"));
    let dest = x.root.join("new notes");
    assert!(
        botcore::guides::save_notes(&botcore::Core::restricted(&x.root, "returner"), "P", &dest)
            .is_err()
    );
    assert!(!dest.exists());
    x.grant = None;
    x.call(
        "access.revoke",
        json!({"grant_id":"returner","reason":"finished"}),
    );
    x.grant = Some("returner".into());
    assert_eq!(x.raw("project.open", view())["error"]["code"], "FORBIDDEN");
    restricted(&x, "returner", false);
}

#[test]
fn private_watch_reads_the_acknowledged_checkpoint_from_another_process() {
    let mut x = Session::new();
    x.root.set_file_name(format!(
        "{} with spaces",
        x.root.file_name().unwrap().to_str().unwrap()
    ));
    let ex = botcore::guides::discover()["routes"]["new-watch"]["example"].clone();
    let mut child = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .args(["--watch-rule", "--exercise"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(ex.to_string().as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
    x.project = ex["project"].as_str().unwrap().to_owned();
    verify(&mut x, "Stopped");
}
