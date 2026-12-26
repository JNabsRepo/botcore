use serde_json::{Value as V, json};
use std::{fs, path::PathBuf, process::Command};
struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "replay practice {} {:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn cmd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"));
        c.env_clear().env("BOTCORE_HOME", self.0.join("my project"));
        c
    }
    fn ok(&self, a: &[&str]) -> V {
        let x = self.cmd().args(a).output().unwrap();
        assert!(
            x.status.success(),
            "{a:?} {}",
            String::from_utf8_lossy(&x.stderr)
        );
        serde_json::from_slice(&x.stdout).unwrap()
    }
}
#[test]
fn replay_reopens_without_confusing_visible_and_edited() {
    let h = Home::new();
    h.ok(&["--replay", "plan"]);
    assert!(!h.0.join("my project").exists());
    let v = h.ok(&["--replay", "start"]);
    assert_eq!(v["six"]["verdict"], "REVIEW");
    assert_eq!(v["seven"]["verdict"], "YES");
    let e = h.ok(&["--replay", "festival", "8"]);
    assert_ne!(v["seven"]["edit"], e["edit"]);
    assert_eq!(v["seven"]["run"], e["run"]);
    let changes = h.ok(&[
        "--replay",
        "changes",
        v["seven"]["edit"].as_str().unwrap(),
        e["edit"].as_str().unwrap(),
    ]);
    assert_eq!(changes["sameVisibleRun"], true);
    assert_eq!(changes["changes"][0]["field"], "received");
    assert!(
        !h.cmd()
            .args(["--replay", "start"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let note = h.ok(&["--handoff", "P"]);
    assert_eq!(note["replay"]["edits"].as_array().unwrap().len(), 3);
    assert!(!note.to_string().contains("my project"));
    let edit = v["six"]["edit"].as_str().unwrap();
    let before = h.ok(&["--replay", "open", edit]);
    assert_eq!(before["verdict"], "REVIEW");
    let new = h.0.join("new copy");
    h.ok(&["--replay", "export", edit, new.to_str().unwrap()]);
    let d: V = serde_json::from_slice(&fs::read(&new).unwrap()).unwrap();
    assert_eq!(d["cases"][0]["reports"][3]["received"], 6);
    assert!(!d.to_string().contains("expected"));
    assert_eq!(
        h.ok(&["--replay", "try", new.to_str().unwrap()])["edit"],
        edit
    );
    assert!(
        !h.cmd()
            .args(["--replay", "export", edit, new.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success()
    );
    for flag in ["", "absent"] {
        assert!(
            !h.cmd()
                .env("BOTCORE_GRANT", flag)
                .args(["--handoff", "P"])
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}
#[test]
fn two_equal_scores_one_regression() {
    let h = Home::new();
    h.ok(&["--replay", "start"]);
    for _ in 0..2 {
        let v = h.ok(&["--replay", "demo"]);
        let s = &v["steps"];
        assert_eq!(s[0]["matched"], 11);
        assert_eq!(s[1]["matched"], 11);
        assert_eq!(s[1]["fixed"], 1);
        assert_eq!(s[1]["regressed"], 1);
        assert_eq!(s[1]["unchanged"], 10);
        assert_eq!(s[2]["fixed"], 1);
        assert_eq!(s[2]["status"], 2);
        assert_eq!(s[2]["complete"], false);
        assert_eq!(s[2]["requestedCoverage"], "full");
        assert_eq!(s[3]["complete"], true);
        assert_eq!(s[2]["missing"], 11);
        assert_eq!(s[2]["historySaved"], 1);
        assert_eq!(s[3]["matched"], 12);
        assert_eq!(s[3]["status"], 0);
        assert_eq!(s[3]["unverified"], 0);
    }
    assert_eq!(
        h.ok(&["--handoff", "P"])["replay"]["lastComparison"]["matched"],
        json!(12)
    );
}

#[test]
fn read_only_changes_and_receipt_only_actor() {
    let h = Home::new();
    let v = h.ok(&["--replay", "start"]);
    let root = h.0.join("my project");
    let core = botcore::Core::owner(&root);
    for (subject, ops) in [
        ("read", json!(["project.open", "record.get"])),
        ("receipt", json!(["receipt.get"])),
    ] {
        let a =
            json!({"subject":subject,"reason":"resume","change":{"project":"P","operations":ops}});
        let plan=core.call("plan.create",json!({"api":1,"key":format!("plan-key-{subject}"),"request_id":format!("plan-{subject}"),"op":"plan.create","project":"P","args":{"target":"R1","base":1,"operation":"access.change","proposed":a}}));
        let applied=core.call("access.change",json!({"api":1,"op":"access.change","request_id":subject,"key":subject,"project":"P","args":a,"expected_rev":1,"plan":plan["result"]["plan"]}));
        assert_eq!(applied["status"], "ok", "{}", applied["error"]);
    }
    let before = h.ok(&["--handoff", "P"]);
    let a = v["six"]["edit"].as_str().unwrap();
    let b = v["seven"]["edit"].as_str().unwrap();
    let change = h
        .cmd()
        .env("BOTCORE_GRANT", "read")
        .args(["--replay", "changes", a, b])
        .output()
        .unwrap();
    let key = v["receipts"].as_array().unwrap().last().unwrap()["key"]
        .as_str()
        .unwrap();
    let lookup = h
        .cmd()
        .env("BOTCORE_GRANT", "receipt")
        .args(["--replay", "receipt", "replay.run", key])
        .output()
        .unwrap();
    assert!(
        lookup.status.success(),
        "{}",
        String::from_utf8_lossy(&lookup.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<V>(&lookup.stdout).unwrap()["state"],
        "unknown"
    );
    assert_eq!(
        h.ok(&["--replay", "receipt", "replay.run", key])["state"],
        "committed"
    );
    assert!(
        change.status.success(),
        "{}",
        String::from_utf8_lossy(&change.stderr)
    );
    let changed: V = serde_json::from_slice(&change.stdout).unwrap();
    assert_eq!(changed["changes"][0]["field"], "received");
    assert!(changed.get("receipts").is_none());
    assert_eq!(before["snapshot"], h.ok(&["--handoff", "P"])["snapshot"]);
}
