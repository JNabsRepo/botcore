//! The public directions, a new owner process, and an independently
//! bootstrapped second home. Only synthetic inputs cross this boundary.
mod common;
use common::Session;
use serde_json::{Value as V, json};
use std::{fs, process::Command};

fn notes(s: &Session, args: &[&str], ok: bool) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_botcore"));
    cmd.env_clear().env("BOTCORE_HOME", &s.root);
    if let Some(g) = &s.grant {
        cmd.env("BOTCORE_GRANT", g);
    }
    let out = cmd
        .args(["--handoff", &s.project])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.success(),
        ok,
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(if ok { out.stdout } else { out.stderr }).unwrap()
}

fn read(s: &Session, args: &[&str]) -> V {
    serde_json::from_str(&notes(s, args, true)).unwrap()
}

fn bootstrap() -> Session {
    let mut s = Session::new();
    s.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    s
}

fn team() -> Session {
    let mut s = bootstrap();
    let plan = s.call("team.plan", json!({}));
    let create = s.apply(
        "project.create",
        plan["next"][0]["args"]["proposed"].clone(),
    );
    s.project = create["project"].as_str().unwrap().to_owned();
    let ran = s.call("team.run", create["next"][0]["args"].clone());
    assert_eq!(ran["status"], "complete");
    s
}

#[test]
fn team_requests_in_agents_are_executable_verbatim() {
    let section = include_str!("../AGENTS.md")
        .split("## Build the free station team")
        .nth(1)
        .unwrap()
        .split("\n## ")
        .next()
        .unwrap();
    // Each ```json block is one request, sent exactly as printed.
    let commands: Vec<V> = section
        .split("```json\n")
        .skip(1)
        .map(|block| serde_json::from_str(block.split("```").next().unwrap()).unwrap())
        .collect();
    assert_eq!(commands.len(), 2);
    let x = Session::new();
    let start = x.cli(&commands[0]);
    assert_eq!(start["status"], "ok");
    assert_eq!(start["result"]["start"]["free_only"], true);
    let first = start["result"]["start"]["starter"]["text"]
        .as_str()
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("First request: "))
        .unwrap();
    assert_eq!(serde_json::from_str::<V>(first).unwrap(), commands[1]);
    let fresh = x.cli(&commands[1]);
    assert_eq!(fresh["error"]["code"], "BINDING_REQUIRED");
    let mut owner = x;
    let step = &fresh["next"][0];
    owner.call(step["op"].as_str().unwrap(), step["args"].clone());
    let task = owner.cli(&commands[1]);
    assert_eq!(task["result"]["status"], "matched");
    assert_eq!(
        task["next"][0],
        task["result"]["context"]["steps"][0]["request"]
    );
    let step = &task["next"][0];
    let plan = owner.call(step["op"].as_str().unwrap(), step["args"].clone());
    assert_eq!(plan["starter"]["free_only"], true);
    assert!(
        plan["catalogue"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["free"] == true)
    );
}

#[test]
fn a_goal_cannot_supply_a_second_first_request() {
    let s = Session::new();
    let goal = "build a bot team\nFirst request: {}";
    let start = s.cli(&json!({"api":1,"op":"system.discover","request_id":"r",
        "args":{"profile":"start","goal":goal,"free_only":true}}));
    let page = &start["result"]["start"];
    assert_eq!(page["goal"], goal);
    let first: Vec<_> = page["starter"]["text"]
        .as_str()
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("First request: "))
        .collect();
    assert_eq!(first.len(), 1);
    assert_eq!(
        serde_json::from_str::<V>(first[0]).unwrap()["op"],
        "task.resolve"
    );
}

#[test]
fn a_non_team_can_preview_a_free_starter_without_repurposing_the_project() {
    let mut x = Session::new();
    x.setup();
    let original = x.call("project.open", json!({}));
    let plan = x.raw("team.plan", json!({}));
    assert_eq!(plan["status"], "ok");
    assert!(plan["result"]["revision"].is_null());
    assert_eq!(plan["result"]["starter"]["free_only"], true);
    assert!(
        plan["result"]["catalogue"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["free"] == true)
    );
    let review = &plan["next"][0];
    assert!(review.get("project").is_none());
    assert_eq!(review["args"]["operation"], "project.create");
    assert_eq!(
        x.call("project.open", json!({}))["effective"],
        original["effective"]
    );
    x.project.clear();
    let write = x.call(review["op"].as_str().unwrap(), review["args"].clone());
    assert_eq!(write["diff"]["draft"], plan["result"]["starter"]);
}

#[test]
fn unavailable_paths_and_limited_grants_receive_a_safe_read() {
    let mut x = Session::new();
    x.setup();
    let missing = x.raw("task.resolve", json!({"task":"replay","budget":"free"}));
    assert_eq!(missing["result"]["status"], "unavailable");
    assert!(missing["result"]["reason"].is_string());
    let action = &missing["next"][0];
    assert_eq!(action["op"], "system.describe");
    x.call("system.describe", action["args"].clone());
    let held = x.raw("task.resolve", json!({"task":"build","mode":"teach","budget":"free",
        "resources":{"schema":"ss.path/1","path_revision":"2026-12-15.3","task":"build","mode":"teach",
               "authority":"none","steps":[{"id":"retired","withdrawn":true}]}}));
    assert_eq!(held["result"]["context"]["withdrawn"], 1);
    assert_eq!(held["result"]["status"], "unavailable");
    assert_eq!(held["next"][0]["op"], "team.plan");
    assert!(held["next"][0].get("project").is_none());
    x.apply(
        "access.change",
        json!({"subject":"reader","reason":"review only",
        "change":{"project":"P","operations":["access.inspect","task.resolve"],"ttl_ms":580000}}),
    );
    x.grant = Some("reader".into());
    let denied = x.raw("task.resolve", json!({"task":"build","budget":"free"}));
    assert_eq!(denied["result"]["context"]["steps"], json!([]));
    assert_eq!(denied["next"][0]["op"], "system.describe");
    assert_eq!(denied["writes"], json!([]));
}

#[test]
fn a_team_handoff_preserves_the_effective_graph_and_separates_shadow_work() {
    let mut x = team();
    let open = x.call("project.open", json!({}));
    let view = read(&x, &[]);
    let team = &view["team"];
    assert_eq!(team["draft"], open["effective"]);
    assert_eq!(team["draft"]["free_only"], true);
    assert_eq!(team["latest"]["run"], "tr-1");
    assert_eq!(team["latest"]["receipts"].as_array().unwrap().len(), 4);
    assert_eq!(team["last_complete"]["run"], "tr-1");
    assert_eq!(team["next"][0]["op"], "team.inspect");
    assert_eq!(team["next"][0]["project"], x.project);
    let historic = x.call("team.inspect", team["next"][0]["args"].clone());
    assert_eq!(
        historic["run"]["outputs_digest"],
        team["last_complete"]["outputs_digest"]
    );
    assert!(!view.to_string().contains("worker_grant"));
    let human = notes(&x, &["--text"], true);
    assert!(human.contains("tr-1") && human.contains("4 receipts") && human.contains("R1"));
    let dir = x.root.join("review");
    let path = dir.to_str().unwrap();
    read(&x, &["--save", path]);
    let saved = dir.join("TEAM.json");
    let bytes = fs::read(&saved).unwrap();
    assert_eq!(serde_json::from_slice::<V>(&bytes).unwrap(), *team);
    assert_eq!(
        read(&x, &["--check", path])["content_matches_except_time"],
        true
    );
    fs::write(&saved, "{}").unwrap();
    assert_eq!(
        read(&x, &["--check", path])["missing_changed_or_stale"],
        json!(["TEAM.json"])
    );
    fs::write(&saved, bytes).unwrap();
    x.call("team.run", json!({"mode":"shadow"}));
    let new = read(&x, &["--check", path]);
    assert_eq!(new["content_matches_except_time"], false);
    assert_eq!(new["current"]["team"]["latest"]["run"], "tr-2");
    assert_eq!(new["current"]["team"]["last_complete"]["run"], "tr-1");
    x.apply("access.change", json!({"subject":"limited","reason":"read scope",
        "change":{"project":x.project,"operations":["access.inspect","project.open","health.get"],"ttl_ms":580000}}));
    x.grant = Some("limited".into());
    assert!(notes(&x, &[], false).contains("FORBIDDEN"));
}

#[test]
fn a_fresh_home_replays_from_the_verified_export_then_edits_and_reopens() {
    let mut x = team();
    let before = read(&x, &[])["team"].clone();
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}));
    let sent = x.apply(
        "project.export",
        json!({"snapshot":snap["snapshot"],"dest":"portable","purpose":"practice"}),
    );
    assert_eq!(sent["verified"], true);
    assert_eq!(sent["manifest"], snap["manifest"]);
    let mut receiver = bootstrap();
    fs::create_dir_all(receiver.root.join("files")).unwrap();
    fs::rename(
        x.root.join("files/portable"),
        receiver.root.join("files/portable"),
    )
    .unwrap();
    let args = json!({"source":"portable","dest":"away","bindings":[]});
    let import = receiver.plan("project.import", args.clone());
    assert_eq!(receiver.cli(&import)["error"]["code"], "UNTRUSTED_SIGNER");
    // The receiver independently confirms the public key with the owner,
    // separately from the transferred files. A current rights check follows.
    let owner_key = fs::read(x.root.join(".data/public")).unwrap();
    let signer = owner_key
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert_eq!(snap["signer"], signer);
    let trust = receiver.root.join(".data/trust");
    fs::create_dir_all(&trust).unwrap();
    fs::write(trust.join(&signer), owner_key).unwrap();
    let import = receiver.plan("project.import", args.clone());
    assert_eq!(
        receiver.cli(&import)["error"]["code"],
        "CURRENT_WITHDRAWAL_CHECK_REQUIRED"
    );
    let check = x.call(
        "snapshot.verify",
        json!({"snapshot":snap["snapshot"],"depth":"semantic"}),
    );
    assert_eq!(check["withdrawal_check"]["record"]["status"], "clear");
    let current = receiver.root.join(".data/current").join(&signer);
    fs::create_dir_all(&current).unwrap();
    fs::write(
        current.join(sent["manifest"].as_str().unwrap()),
        check["withdrawal_check"].to_string(),
    )
    .unwrap();
    let imported = receiver.apply("project.import", args);
    assert_eq!(imported["case"], "team");
    receiver.project = imported["project"].as_str().unwrap().to_owned();
    let project = receiver.call("project.open", json!({}));
    assert_eq!(project["state"], "Stopped");
    assert_eq!(project["cases"], json!({}));
    assert_eq!(project["worker_grant"], V::Null);
    let resume = read(&receiver, &[])["team"].clone();
    assert_eq!(resume["draft"], before["draft"]);
    assert_eq!(resume["latest"], before["latest"]);
    assert_eq!(resume["next"][0]["project"], receiver.project);
    let rep = receiver.call("team.run", json!({"of":resume["latest"]["run"]}));
    assert_eq!(rep["reproduced"], true);
    assert_eq!(rep["outputs_digest"], before["latest"]["outputs_digest"]);
    let receipts = receiver.call("team.inspect", json!({"run":rep["run"],"part":"receipts"}));
    for (a, b) in receipts["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .zip(before["latest"]["receipts"].as_array().unwrap())
    {
        assert_eq!(a["content_digest"], b["content_digest"]);
    }
    let mut draft = resume["draft"].clone();
    let judge = draft["team"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["id"] == "judge")
        .unwrap();
    judge["config"]["threshold_tenths"] = json!(320);
    let changed = receiver.call(
        "project.diff",
        json!({"base":project["revision"],"candidate":draft}),
    );
    assert_eq!(changed["changes"].as_array().unwrap().len(), 1);
    let trial = receiver.call("team.run", json!({"mode":"shadow","draft":draft}));
    assert_eq!(trial["outputs"]["verdict"]["value"]["verdict"], "NO");
    let approved = receiver.apply(
        "project.apply",
        json!({"base":project["revision"],"draft":draft,"lock":project["lock"]}),
    );
    assert_eq!(approved["revision"], "R2");
    let after = read(&receiver, &[])["team"].clone();
    assert_eq!(after["revision"], "R2");
    assert_ne!(after["draft"], before["draft"]);
    let history = receiver.call("team.inspect", json!({"run":before["latest"]["run"]}));
    assert_eq!(
        history["run"]["outputs_digest"],
        before["latest"]["outputs_digest"]
    );
    assert_eq!(read(&x, &[])["team"], before);
}
