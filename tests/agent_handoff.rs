//! AC-05 · Whole-comparison handoff. After exit, a brand-new session with no
//! earlier output restores the complete parent operation, both comparison
//! groups (12 shared and 18 additional), each partial rerun and each distinct
//! saved edit. `changes --text` prints a short human report and the JSON view
//! stays lossless. Fixture: contracts/Examples.json key `handoff`, with a newly
//! authored synthetic pack (the licensed 1.0.105 bytes are not supplied).
use serde_json::{Value as V, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Home {
    root: PathBuf,
    file: PathBuf,
    pin: String,
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
/// Twelve shared and eighteen additional fictional Harbor Lantern checks.
/// One additional check is an expected invalid input. Answers are authored
/// here and recomputed by the evaluator. No licensed content is recreated.
fn synthetic_pack() -> V {
    let mut cases = vec![];
    let mut shared = vec![];
    for i in 0..30u64 {
        let id = format!("harbor-{i:02}");
        let value = 4 + (i % 12) as i64;
        let mut report = json!({"id":"A","source":"HarborDesk","event":"LanternNight","measure":"lanterns","status":"final","value":value,"published":3,"received":5});
        let mut expected = json!({"verdict":if value >= 10 {"YES"} else {"NO"},"visibleIds":["A"],"reason":"Synthetic authored answer","reviewer":"w01-synthetic"});
        if i == 29 {
            report["status"] = json!("rumour");
            expected = json!({"verdict":"INVALID","visibleIds":[],"reason":"Unsupported report status","reviewer":"w01-synthetic"});
        }
        if i < 12 {
            shared.push(json!(id));
        }
        cases.push(json!({"id":id,"cutoff":6,"rule":{"version":"harbor-v1","source":"HarborDesk","event":"LanternNight","measure":"lanterns","comparison":"at-least","target":10},"reports":[report],"expected":expected}));
    }
    json!({"product":"replay-test-pack","publisher":"author-one-synthetic","version":"9.0.1","edition":1,"tutor_revision":1,
        "source":"fiction","revision":"w01-synthetic-1","reviewed_at":"2026-12-18T20:00:00.000000Z",
        "review":"4fe55611b54ba19a11aadc98a314618156ffd9ef1294a2f4b370a693215d65f0","access":"licensed",
        "terms":"Private synthetic rehearsal only. No transfer.",
        "lesson":"Compare each harbor check against its authored answer.",
        "vectors":{"schema":"ss.replay.vectors/1","cases":cases,"freeIds":shared,"lineage":"w01-synthetic-pack"}})
}
/// Set AGENT_EVIDENCE_OUT to a folder to keep each transcript for review.
fn keep(name: &str, body: &str) {
    if let Some(dir) = std::env::var_os("AGENT_EVIDENCE_OUT") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }
}
impl Home {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "agent-handoff-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let mut h = Self {
            file: root.join("Synthetic-Pack.bc"),
            root,
            pin: String::new(),
        };
        let mut w = h
            .bare()
            .args(["--lesson", "write"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        w.stdin
            .take()
            .unwrap()
            .write_all(synthetic_pack().to_string().as_bytes())
            .unwrap();
        let out = w.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        fs::write(&h.file, &out.stdout).unwrap();
        h.pin = botcore::hash(&out.stdout);
        h
    }
    fn bare(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"));
        c.env_clear().env("BOTCORE_HOME", self.root.join("home"));
        c
    }
    fn owner(&self) -> Command {
        let mut c = self.bare();
        c.env("BOTCORE_LESSON_FILE", &self.file)
            .env("BOTCORE_LESSON_PIN", &self.pin)
            .env("BOTCORE_LESSON_ALLOW", format!("P:{}", self.pin))
            .env("BOTCORE_LESSON_ENTITLED", format!("P:{}", self.pin));
        c
    }
    fn run(mut c: Command, a: &[&str]) -> (i32, String) {
        let out = c.args(a).stdin(Stdio::null()).output().unwrap();
        (
            out.status.code().unwrap(),
            String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr),
        )
    }
    fn ok(&self, a: &[&str]) -> V {
        let (code, out) = Self::run(self.owner(), a);
        keep(
            &format!("{}.json", a.join("_").replace(['-', '/'], "")),
            &out,
        );
        assert!(code == 0 || code == 2, "{a:?} {code} {out}");
        serde_json::from_str(&out).unwrap_or_else(|_| panic!("{a:?} {out}"))
    }
}

#[test]
fn fresh_session_restores_every_group_rerun_and_distinct_edit() {
    let h = Home::new();
    let start = h.ok(&["--replay", "start"]);
    assert_eq!(start["six"]["verdict"], "REVIEW");
    assert_eq!(start["seven"]["verdict"], "YES");
    let eight = h.ok(&["--replay", "festival", "8"]);
    assert_eq!(eight["verdict"], "YES");
    let edits = [
        &start["six"]["edit"],
        &start["seven"]["edit"],
        &eight["edit"],
    ];
    assert_ne!(edits[1], edits[2], "two late edits keep distinct revisions");
    assert_eq!(
        start["seven"]["run"], eight["run"],
        "and share one decision"
    );
    h.ok(&["--replay", "install"]);
    let parent = h.ok(&["--replay", "compare"]);
    let groups = parent["steps"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0]["total"], 12);
    assert_eq!(groups[1]["total"], 18);
    assert_eq!(groups[1]["invalid"], 1);
    let rerun = h.ok(&["--replay", "compare", "shared", "1"]);
    assert_eq!(rerun["steps"][0]["matched"], 1);
    assert_eq!(rerun["steps"][0]["missing"], 11);
    assert_eq!(rerun["steps"][0]["complete"], false);

    // A brand-new process with no lesson environment and no earlier output.
    let (code, raw) = Home::run(h.bare(), &["--handoff", "P"]);
    keep("fresh-handoff.json", &raw);
    assert_eq!(code, 0, "{raw}");
    let note: V = serde_json::from_str(&raw).unwrap();
    let replay = &note["replay"];
    // Three distinct saved edits, the two late ones sharing a decision.
    let saved = replay["edits"].as_array().unwrap();
    assert_eq!(saved.len(), 3);
    for e in edits {
        assert!(saved.iter().any(|s| s["edit"] == *e), "{e}");
    }
    let verdicts: Vec<_> = edits
        .iter()
        .map(|e| saved.iter().find(|s| s["edit"] == **e).unwrap()["verdict"].clone())
        .collect();
    assert_eq!(verdicts, [json!("REVIEW"), json!("YES"), json!("YES")]);
    // The complete parent operation with both groups, then the partial rerun.
    let ops = replay["comparisons"]
        .as_array()
        .expect("comparisons in handoff");
    assert_eq!(ops.len(), 2, "{replay:#}");
    let full = &ops[0];
    assert_eq!(full["kind"], "complete");
    assert_eq!(full["run"], parent["run"]);
    let g = full["groups"].as_array().unwrap();
    assert_eq!(g.len(), 2);
    assert_eq!(g[0]["group"], "shared");
    assert_eq!(g[0]["total"], 12);
    assert_eq!(g[0]["matched"], 12);
    assert_eq!(g[1]["group"], "extra");
    assert_eq!(g[1]["total"], 18);
    assert_eq!(g[1]["invalid"], 1);
    // Lossless: each group carries the exact summary the session printed.
    assert_eq!(g[0]["summary"], groups[0]);
    assert_eq!(g[1]["summary"], groups[1]);
    let partial = &ops[1];
    assert_eq!(partial["kind"], "partial");
    assert_eq!(partial["parent"], full["operation"]);
    assert_eq!(partial["groups"][0]["group"], "shared");
    assert_eq!(partial["groups"][0]["case"], 1);
    assert_eq!(partial["groups"][0]["summary"], rerun["steps"][0]);
    // The old single-group field is kept for older readers.
    assert_eq!(replay["lastComparison"], rerun["steps"][0]);
    // Parent and child receipt IDs: every child call's key was printed by the
    // session that ran it and is still committed for a new process.
    assert_eq!(full["operation"], parent["operation"]);
    assert_eq!(partial["operation"], rerun["operation"]);
    let printed: Vec<_> = parent["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .chain(rerun["receipts"].as_array().unwrap())
        .filter(|r| r["op"] == "collection.compare")
        .map(|r| r["key"].clone())
        .collect();
    let children: Vec<_> = g
        .iter()
        .chain(partial["groups"].as_array().unwrap())
        .collect();
    assert_eq!(children.len(), 3);
    for child in &children {
        let key = child["receipt"]["key"].as_str().expect("child receipt key");
        assert!(printed.contains(&json!(key)), "{key} not printed");
        let (code, raw) = Home::run(
            h.bare(),
            &["--replay", "receipt", "collection.compare", key],
        );
        assert_eq!(code, 0, "{raw}");
        let r: V = serde_json::from_str(&raw).unwrap();
        assert_eq!(r["state"], "committed");
        assert_eq!(r["summary"], child["summary"]);
    }

    // The human view names both groups, the rerun and every edit.
    let (code, text) = Home::run(h.bare(), &["--handoff", "P", "--text"]);
    keep("fresh-handoff.txt", &text);
    assert_eq!(code, 0);
    for needle in [
        "shared 12/12",
        "extra",
        "17 valid",
        "1 invalid",
        "rerun",
        "REVIEW",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
    for e in edits {
        assert!(text.contains(e.as_str().unwrap()), "{text}");
    }
}

#[test]
fn changes_text_is_a_short_report_and_json_is_lossless() {
    let h = Home::new();
    let start = h.ok(&["--replay", "start"]);
    let eight = h.ok(&["--replay", "festival", "8"]);
    let a = start["seven"]["edit"].as_str().unwrap();
    let b = eight["edit"].as_str().unwrap();
    let json_view = h.ok(&["--replay", "changes", a, b]);
    assert_eq!(json_view["sameVisibleRun"], true);
    assert_eq!(json_view["edits"], json!([a, b]));
    assert_eq!(json_view["changes"][0]["field"], "received");
    let (code, text) = Home::run(h.bare(), &["--replay", "changes", a, b, "--text"]);
    keep("changes.txt", &text);
    assert_eq!(code, 0, "{text}");
    assert!(!text.trim_start().starts_with('{'), "printed JSON:\n{text}");
    assert!(text.len() <= 700, "{} bytes", text.len());
    // Full references typed in are shown back as version numbers: the
    // original D-at-7 is version 2 and the D-at-8 try is version 3.
    for needle in [
        "Report D · Received 7 to 8",
        "7",
        "8",
        "YES",
        "same visible decision",
        "./botcore --replay open 2 --text",
        "./botcore --replay open 3 --text",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in\n{text}");
    }
}

/// A direct API caller can name a parent operation too. A malformed or reused
/// descriptor is refused before any comparison runs, so the index never holds
/// an ambiguous parent.
#[test]
fn comparison_descriptor_is_checked_before_work() {
    let h = Home::new();
    h.ok(&["--replay", "start"]);
    let core = botcore::Core::owner(&h.root.join("home"));
    let mut cases = vec![];
    for value in [9, 10] {
        cases.push(json!({"id":format!("lantern-{value}"),"cutoff":6,
            "rule":{"version":"river-v1","source":"BridgeDesk","event":"RiverFair","measure":"lanterns","comparison":"at-least","target":10},
            "reports":[{"id":"A","source":"BridgeDesk","event":"RiverFair","measure":"lanterns","value":value,"received":5,"published":4,"status":"final"}],
            "expected":{"verdict":if value >= 10 {"YES"} else {"NO"},"visibleIds":["A"]}}));
    }
    let suite = json!({"schema":"ss.replay.vectors/1","cases":cases,"lineage":"w01-descriptor"});
    let mut n = 0;
    let mut call = |op: &str, args: V| {
        n += 1;
        core.call(op, json!({"api":1,"request_id":format!("q{n}"),"key":format!("k{n}"),"project":"P","op":op,"args":args}))
    };
    let run = call(
        "replay.run",
        json!({"source":suite,"boundary":{},"lock":"practice-v1"}),
    );
    let run_id = run["result"]["run"].clone();
    let gold = call("record.get", json!({"record":run_id}))["result"]["value"].clone();
    let actual = json!({"schema":gold["schema"],"inputs":gold["inputs"],"results":gold["results"]});
    let compare = |op: V| json!({"suite":suite,"expected":"embedded","coverage":"full","actual":actual,"operation":op});
    let good = json!({"id":"cmp-0123456789abcdef01234567","kind":"demo","group":"demo","step":1,"run":run_id});
    let before = call("project.open", json!({}))["result"]["rev"].clone();
    for bad in [
        json!({"id":"cmp-x","kind":"demo","group":"demo","step":1,"run":run_id}),
        json!({"id":"cmp-0123456789abcdef01234567","kind":"complete","group":"demo","step":1,"run":run_id}),
        json!({"id":"cmp-0123456789abcdef01234567","kind":"partial","group":"shared","case":13,"run":run_id,
            "lesson":{"slot":"lesson-replay-test-pack","version":"9.0.1","manifest":"0".repeat(64)}}),
        json!({"id":"cmp-0123456789abcdef01234567","kind":"demo","group":"demo","step":1,"run":run_id,"note":"free text"}),
        json!({"id":"cmp-0123456789abcdef01234567","kind":"demo","group":"demo","step":1,"run":"anything"}),
    ] {
        let r = call("collection.compare", compare(bad.clone()));
        assert_eq!(r["error"]["code"], "INVALID_FIELD", "{bad} {r}");
    }
    assert_eq!(
        call("project.open", json!({}))["result"]["rev"],
        before,
        "nothing written"
    );
    let (_, raw) = Home::run(h.bare(), &["--handoff", "P"]);
    let untouched: V = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        untouched["replay"]["lastComparison"],
        V::Null,
        "no comparison ran"
    );
    assert_eq!(untouched["replay"]["comparisons"], json!([]));
    let first = call("collection.compare", compare(good.clone()));
    assert_eq!(first["status"], "ok", "{first}");
    assert_eq!(first["result"]["summary"]["group"], "demo");
    let again = call("collection.compare", compare(good.clone()));
    assert_eq!(again["error"]["code"], "IDENTITY_CONFLICT", "{again}");
    let mut next = good.clone();
    next["step"] = json!(2);
    assert_eq!(call("collection.compare", compare(next))["status"], "ok");
    // Without a descriptor the legacy behaviour is unchanged: no index entry.
    let legacy = call(
        "collection.compare",
        json!({"suite":suite,"expected":"embedded","coverage":"full","actual":actual}),
    );
    assert_eq!(legacy["status"], "ok");
    assert!(legacy["result"]["summary"].get("group").is_none());
    let (code, raw) = Home::run(h.bare(), &["--handoff", "P"]);
    assert_eq!(code, 0, "{raw}");
    let note: V = serde_json::from_str(&raw).unwrap();
    let ops = note["replay"]["comparisons"].as_array().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0]["groups"].as_array().unwrap().len(), 2);
    assert!(
        note["files"]["BOT-HANDOFF.md"]
            .as_str()
            .unwrap()
            .contains("Simulated demo cmp-0123456789abcdef01234567")
    );
}
