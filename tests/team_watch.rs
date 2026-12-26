//! Real foreground supervisor, with independent short-lived JSON clients.
mod common;
mod team_support;
use common::Session;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use team_support::*;

fn setup(draft: Value) -> Session {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let c = x.apply(
        "project.create",
        json!({"root":"practice-root","draft":draft}),
    );
    x.project = c["project"].as_str().unwrap().to_owned();
    x
}

fn foreground(x: &mut Session, recover: bool) -> Child {
    let req = if recover {
        x.req(
            "run.recover",
            json!({"run":"run-1","mode":"repair","launch":"foreground"}),
        )
    } else {
        x.plan("run.start",json!({"revision":"R1","worker_grant":format!("w-{}",x.project),"mode":"continuous","launch":"foreground","clock":"utc"}))
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .arg(req["op"].as_str().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(req.to_string().as_bytes())
        .unwrap();
    let start = Instant::now();
    loop {
        if let Ok(bytes) = fs::read(x.root.join("ready")) {
            let ready: Value = serde_json::from_slice(&bytes).unwrap();
            if ready["pid"] == child.id() {
                break;
            }
        }
        if child.try_wait().unwrap().is_some() {
            panic!(
                "Worker quit early: {}",
                String::from_utf8_lossy(&child.wait_with_output().unwrap().stdout)
            );
        }
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(5));
    }
    child
}

fn submission(
    delivery: &str,
    revision: &str,
    hour: u8,
    temp: i32,
    corrects: Option<&str>,
) -> Value {
    let at = format!("2026-10-01T{hour:02}:00:00.000000Z");
    json!({"source":"inbox","delivery":delivery,"record":{"schema":"bc.team-input/1","name":"report","revision":revision,"known_at":at,"corrects":corrects,
        "value":{"id":format!("rep-{revision}"),"station":"KXYZ","temp_tenths":temp,"observed":at}}})
}

fn wait_for_runs(x: &mut Session, n: usize) -> Value {
    let start = Instant::now();
    loop {
        let reply = x.call("team.inspect", json!({}));
        let count = reply["runs"].as_array().unwrap().len();
        if count >= n {
            assert_eq!(count, n);
            return reply;
        }
        if start.elapsed() > Duration::from_secs(3) {
            panic!("{reply}: {:?}", x.inbox_receipts());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn foreground_dispatches_revisions_and_recovers_on_the_same_graph() {
    let mut x = setup(three_draft());
    let plan = x.call("team.plan", json!({"mode":"watch"}))["plan"].clone();
    let mut worker = foreground(&mut x, false);
    let first = submission("first", "a", 9, 315, None);
    assert_eq!(
        x.call("input.submit", first.clone())["disposition"],
        "accepted"
    );
    wait_for_runs(&mut x, 1);
    let first_run = x.call("team.inspect", json!({"run":"tr-1"}))["run"].clone();
    assert_eq!(first_run["mode"], "watch");
    assert_eq!(first_run["plan_digest"], plan["plan_digest"]);
    assert_eq!(first_run["graph_digest"], plan["graph_digest"]);
    assert_eq!(said(&first_run), "YES");
    assert_eq!(first_run["inputs"][0]["revision"], "a");
    let inbox = x.root.join("projects/three-bots/inbox");
    let sealed = |name: &str, data: &Value| {
        fs::write(inbox.join("new"), data["record"].to_string()).unwrap();
        fs::rename(inbox.join("new"), inbox.join(format!("{name}.json"))).unwrap();
    };
    sealed("second", &submission("second", "b", 10, 260, None));
    wait_for_runs(&mut x, 2);
    assert_eq!(
        said(&x.call("team.inspect", json!({"run":"tr-2"}))["run"]),
        "NO"
    );
    assert_eq!(
        x.call("input.submit", submission("retry", "b", 10, 260, None))["disposition"],
        "duplicate"
    );
    assert_eq!(
        x.raw("input.submit", submission("clash", "b", 10, 390, None))["error"]["code"],
        "IDENTITY_CONFLICT"
    );
    let paused = x.call("run.pause", json!({"run":"run-1","reason":"verify"}));
    let late = submission("late", "c", 11, 320, Some("b"));
    assert_eq!(
        x.raw("input.submit", late.clone())["error"]["code"],
        "FORBIDDEN"
    );
    sealed("third", &late);
    let preview = x.root.join("projects/three-bots/team/preview");
    let clash = preview.join("at-2026-10-01t11-00-00.000000z.json");
    fs::write(&clash, b"unrecognized delivery").unwrap();
    worker.kill().unwrap();
    worker.wait().unwrap();
    assert_eq!(x.call("health.get", json!({}))["state"], "Interrupted");
    let worker = foreground(&mut x, true);
    assert_eq!(
        x.call("run.status", json!({"run":"run-1"}))["state"],
        "Paused"
    );
    assert_eq!(wait_for_runs(&mut x, 2)["input_count"], 2);
    x.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":paused["checkpoint"]}),
    );
    assert_eq!(wait_for_runs(&mut x, 3)["effect_count"], 3);
    let run = x.call("team.inspect", json!({"run":"tr-3"}))["run"].clone();
    assert_eq!(said(&run), "YES");
    assert_eq!(run["inputs"][0]["revision"], "c");
    assert_eq!(
        x.call("team.inspect", json!({"run":"tr-3","part":"inputs"}))["inputs"]["report"]["corrects"],
        "b"
    );
    let effect =
        x.call("team.inspect", json!({"run":"tr-3","part":"effects"}))["effects"][0].clone();
    assert_eq!(effect["state"], "unknown");
    assert_eq!(fs::read(&clash).unwrap(), b"unrecognized delivery");
    assert_eq!(x.call("health.get", json!({}))["pending_effects"], 1);
    fs::remove_file(&clash).unwrap();
    let reconcile = json!({"effect":effect["intent"],"choice":"retry","basis":"tr-3"});
    assert_eq!(
        x.apply("output.reconcile", reconcile)["status"],
        "delivered"
    );
    assert_eq!(
        fs::read(&clash).unwrap(),
        botcore::team::effects::delivery_bytes(&effect)
    );
    x.stop();
    assert!(worker.wait_with_output().unwrap().status.success());
    assert_eq!(x.call("health.get", json!({}))["state"], "Stopped");
    assert_eq!(
        x.call("team.inspect", json!({"run":"tr-1"}))["run"],
        first_run
    );
    for id in ["tr-1", "tr-2", "tr-3"] {
        let run = x.call("team.inspect", json!({"run":id}))["run"].clone();
        let receipts = x.call("team.inspect", json!({"run":id,"part":"receipts"}));
        let mut hashes = vec![];
        for r in receipts["receipts"].as_array().unwrap() {
            assert_eq!(r["run"], id);
            assert_eq!(r["digest"], botcore::team::engine::receipt_digest(r));
            hashes.push(r["digest"].clone());
        }
        assert_eq!(hashes.len(), 4);
        assert_eq!(run["receipts"], json!(hashes));
        println!(
            "watch {id} {} graph={} receipts={hashes:?} effects={}",
            said(&run),
            run["graph_digest"],
            run["effects"]
        );
    }
    assert_eq!(fs::read_dir(&preview).unwrap().count(), 3);
    assert_eq!(
        x.call("team.inspect", json!({"part":"effects"}))["effects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["state"] == "delivered")
            .count(),
        3
    );
}

#[test]
fn blocked_optional_cannot_fence_an_independent_required_successor() {
    use botcore::team::{
        demo,
        engine::{self, Timing},
    };
    use std::sync::{Condvar, Mutex};
    static GATE: (Mutex<(bool, bool)>, Condvar) = (Mutex::new((false, false)), Condvar::new());
    fn relay(call: &Value) -> Value {
        let (lock, cv) = &GATE;
        let mut bits = lock.lock().unwrap();
        match call["node"].as_str().unwrap() {
            "optional" => {
                let (mut bits, timeout) = cv
                    .wait_timeout_while(bits, Duration::from_millis(1000), |b| !b.0)
                    .unwrap();
                bits.1 = !timeout.timed_out();
            }
            "answer" => {
                bits.0 = true;
                cv.notify_one();
                drop(bits);
            }
            _ => {}
        }
        (demo::BUILTINS
            .iter()
            .find(|b| b.package == "bc-demo/relay")
            .unwrap()
            .run)(call)
    }
    let mut cat = host();
    cat.replace_run("bc-demo/relay", relay);
    let draft = json!({"template":"team/1","project":"Barrier","team":{"schema":"bc.team/1","purpose":"Required input must progress while optional is held","mode":"once","inputs":[{"name":"x","type":"bc.type/number-1"}],
        "nodes":[node("base","bc-demo/relay",json!({"x":"input:x"})),
        {"id":"optional","optional":true,"use":{"package":"bc-demo/relay","capability":"relay","range":"1.0.0"},"in":{"x":"input:x"}},
        node("answer","bc-demo/relay",json!({"x":"base.y"}))],
        "outputs":[{"name":"y","from":"answer.y"}],"effects":[],"forbidden":[]}});
    let p = plan(&draft, &cat, None, None);
    let input = std::collections::BTreeMap::from([(
        "x".to_owned(),
        json!({"revision":"a","known_at":"2026-10-01T09:00:00.000000Z","value":7}),
    )]);
    let o = engine::execute(run("barrier", "tr-1", &p, input), &cat, &Timing::Measured);
    assert_eq!(o.run["status"], "complete");
    assert!(
        GATE.0.lock().unwrap().1,
        "required successor waited for the unrelated optional branch, accounting={}",
        o.run["accounting"]
    );
}

fn wide(project: &str) -> Value {
    let mut nodes = vec![];
    for i in 0..25 {
        let source = if i < 5 {
            "input:x".to_owned()
        } else {
            format!("n{:02}.y", (i - 5) % 5)
        };
        nodes.push(node(
            &format!("n{i:02}"),
            "bc-demo/relay",
            json!({"x":source}),
        ));
    }
    json!({"template":"team/1","project":project,"team":{"schema":"bc.team/1","purpose":"Spot stale team outputs across workers","mode":"once","profile":"large",
        "inputs":[{"name":"x","type":"bc.type/number-1"}],"nodes":nodes,"outputs":[{"name":"y","from":"n24.y"}],"effects":[],"forbidden":[]}})
}

#[test]
fn three_isolated_foreground_projects_process_twenty_five_nodes_each() {
    // Set up all three real supervisors before the first submission.
    let clients: Vec<_> = (1..=3)
        .map(|i| {
            let project = format!("large-{i}");
            let mut x = setup(wide(&project));
            let worker = foreground(&mut x, false);
            (i, project, x, worker)
        })
        .collect();
    std::thread::scope(|scope| {
        for (i, project, mut x, worker) in clients {
            scope.spawn(move || {
                for j in 1..=4 {
                    let value=i*100+j;
                    let input=json!({"schema":"bc.team-input/1","name":"x","revision":format!("i-{j}"),"known_at":format!("2026-10-01T12:0{j}:00.000000Z"),"value":value});
                    let start=Instant::now();
                    let admitted=x.call("input.submit",json!({"source":"inbox","delivery":format!("sample-{j}"),"record":input}));
                    assert_eq!(admitted["disposition"],"accepted");
                    wait_for_runs(&mut x,j);
                    let elapsed=start.elapsed();
                    let id=format!("tr-{j}");
                    let row=x.call("team.inspect",json!({"run":id}))["run"].clone();
                    let a=&row["accounting"];
                    println!("project={project} revision={j} reply_us={} run={a} status={}",elapsed.as_micros(),row["status"]);
                    assert!(elapsed < Duration::from_secs(2));
                    assert_eq!(row["mode"],"watch");
                    assert_eq!(row["status"],"complete");
                    assert_eq!(row["outputs"]["y"]["value"],value);
                    assert_eq!(row["receipts"].as_array().unwrap().len(),25);
                    assert_eq!(row["chain"]["status"],"placed","{}",row["chain"]);
                    assert_eq!(a["calls"],25);
                    assert_eq!(a["retries"],0);
                    assert_eq!(a["rejected"],0);
                    assert!(a["queue_peak"].as_u64().unwrap() <= 32);
                    assert!(a["run_wall_us"].as_u64().unwrap()<2_000_000);
                    let receipts=x.call("team.inspect",json!({"run":id,"part":"receipts"}));
                    for (n,r) in receipts["receipts"].as_array().unwrap().iter().enumerate(){
                        assert_eq!(r["seq"],25*(j-1)+n+1);
                        assert_eq!(r["values"]["y"],value);
                    }
                }
                x.stop();
                assert!(worker.wait_with_output().unwrap().status.success());
                assert_eq!(x.call("team.inspect",json!({}))["input_count"],4);
            });
        }
    });
}

#[test]
fn synchronous_worker_reads_one_frozen_inbox_and_runs_once() {
    let mut x = setup(three_draft());
    let inbox = x.root.join("projects/three-bots/inbox");
    for (file, h, temp) in [("late", 10, 200), ("early", 9, 310)] {
        let data = submission(file, file, h, temp, None);
        fs::write(
            inbox.join(format!("{file}.json")),
            data["record"].to_string(),
        )
        .unwrap();
    }
    x.apply("run.start",json!({"revision":"R1","worker_grant":"w-three-bots","mode":"once","launch":"foreground","clock":"utc"}));
    let list = x.call("team.inspect", json!({}));
    assert_eq!(list["runs"].as_array().unwrap().len(), 1);
    assert_eq!(list["input_count"], 2);
    assert_eq!(list["effect_count"], 1);
    let row = x.call("team.inspect", json!({"run":"tr-1"}))["run"].clone();
    assert_eq!(row["mode"], "once");
    assert_eq!(said(&row), "NO");
    assert_eq!(row["worker"]["triggers"].as_array().unwrap().len(), 2);
    assert_eq!(x.call("health.get", json!({}))["state"], "Stopped");
}

#[test]
fn late_attempt_cannot_block_the_caller_or_be_consumed() {
    use botcore::team::{
        Builtin, demo,
        engine::{self, Timing},
    };
    use std::sync::{Condvar, Mutex};
    static GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
    fn held(call: &Value) -> Value {
        let lock = GATE.0.lock().unwrap();
        let _guard = GATE
            .1
            .wait_timeout_while(lock, Duration::from_millis(900), |open| !*open)
            .unwrap();
        (demo::BUILTINS
            .iter()
            .find(|b| b.package == "bc-demo/relay")
            .unwrap()
            .run)(call)
    }
    fn desc() -> Value {
        let mut d = demo::d_relay();
        d["limits"]["wall_ms"] = json!(35);
        d
    }
    let mut cat = host();
    cat.add(Builtin {
        package: "check/relay",
        version: "1.0.0",
        free: true,
        descriptor: desc,
        run: held,
    });
    let mut d = wide("bound");
    d["team"]["nodes"] = json!([node("n24", "check/relay", json!({"x":"input:x"}))]);
    let p = plan(&d, &cat, None, None);
    let input = std::collections::BTreeMap::from([(
        "x".to_owned(),
        json!({"revision":"a","known_at":"2026-10-01T09:00:00.000000Z","value":7}),
    )]);
    let start = Instant::now();
    let out = engine::execute(run("bound", "tr-1", &p, input), &cat, &Timing::Measured);
    let elapsed = start.elapsed();
    *GATE.0.lock().unwrap() = true;
    GATE.1.notify_all();
    assert_eq!(out.run["status"], "incomplete");
    let r = receipt(&out, "n24");
    assert_eq!(r["outcome"], "timeout");
    assert_eq!(r["detail"]["cause"], "TIMEOUT");
    assert_eq!(r["attempts"].as_array().unwrap().len(), 2);
    assert_eq!(r["clock_end_ms"], 70);
    assert!(out.intents.is_empty());
    println!("35ms x2 wall deadline, observed={elapsed:?}");
    assert!(
        elapsed < Duration::from_millis(700),
        "waited for late code {elapsed:?}"
    );
}

#[test]
fn paused_revision_change_rebinds_dag_and_worker_revocation_stops_it() {
    let mut x = setup(three_draft());
    let base = x.call("team.plan", json!({}));
    let worker = foreground(&mut x, false);
    let input = submission("first", "a", 9, 315, None);
    assert_eq!(
        x.raw("team.run", json!({"mode":"watch"}))["error"]["code"],
        "FORBIDDEN"
    );
    assert_eq!(
        x.raw(
            "team.run",
            json!({"mode":"once","inputs":[input["record"]]})
        )["error"]["code"],
        "BUSY"
    );
    x.call("input.submit", input);
    wait_for_runs(&mut x, 1);
    let first = x.call("team.inspect", json!({"run":"tr-1"}))["run"].clone();
    assert_eq!(said(&first), "YES");
    let p = x.call(
        "run.pause",
        json!({"run":"run-1","reason":"raise threshold"}),
    );
    let successor = json!({"schema":"bc.team-successor/1","base_revision":"R1","base_plan_digest":base["plan"]["plan_digest"],
      "change":[{"op":"replace","node":"judge","path":"/config","from":{"threshold_tenths":300},"to":{"threshold_tenths":320}}],
      "scope":"threshold","evidence":["synthetic-case-7"],"rollback":"R1"});
    let applied = x.apply(
        "project.apply",
        json!({"base":"R1","draft":successor,"lock":"team-v1"}),
    );
    assert_eq!(applied["revision"], "R2");
    x.apply(
        "run.resume",
        json!({"run":"run-1","checkpoint":p["checkpoint"]}),
    );
    let input = submission("second", "b", 10, 315, None);
    x.apply("access.change",json!({"subject":"reader","reason":"transient","change":{"operations":["input.submit"],"project":"three-bots","ttl_ms":1}}));
    std::thread::sleep(Duration::from_millis(2));
    x.grant = Some("reader".into());
    let e = x.raw("input.submit", input.clone());
    assert_eq!(e["error"]["code"], "FORBIDDEN", "{e}");
    x.grant = None;
    x.call("input.submit", input);
    wait_for_runs(&mut x, 2);
    let second = x.call("team.inspect", json!({"run":"tr-2"}))["run"].clone();
    assert_eq!(said(&second), "NO");
    assert_eq!(second["revision"], "R2");
    assert_ne!(first["graph_digest"], second["graph_digest"]);
    assert_eq!(x.call("team.inspect", json!({"run":"tr-1"}))["run"], first);
    x.call(
        "access.revoke",
        json!({"grant_id":"w-three-bots","reason":"done"}),
    );
    assert!(worker.wait_with_output().unwrap().status.success());
    assert_eq!(x.call("health.get", json!({}))["state"], "Stopped");
    assert_eq!(
        x.raw("input.submit", submission("lost", "c", 11, 310, None))["error"]["code"],
        "FORBIDDEN"
    );
    let req=x.plan("run.start",json!({"revision":"R2","worker_grant":"w-three-bots","mode":"continuous","launch":"foreground","clock":"utc"}));
    assert_eq!(x.cli(&req)["error"]["code"], "FORBIDDEN");
}

#[test]
fn an_active_worker_excludes_manual_resumption_with_effects() {
    let mut x = setup(three_draft());
    let record = submission("first", "a", 9, 315, None);
    let prior = x.call(
        "team.run",
        json!({"mode":"once","stop_after":1,"inputs":[record["record"]]}),
    );
    assert_eq!(prior["status"], "cancelled");
    let worker = foreground(&mut x, false);
    let r = x.raw("team.run", json!({"resume":prior["run"]}));
    x.stop();
    assert!(worker.wait_with_output().unwrap().status.success());
    assert_eq!(r["error"]["code"], "BUSY", "{r}");
    assert_eq!(x.call("team.inspect", json!({}))["effect_count"], 0);
}

#[test]
fn constrained_pool_rotates_admission_before_dispatch() {
    use botcore::team::engine::{self, Timing};
    let cat = host();
    let p = plan(&wide("big"), &cat, None, None);
    let input = std::collections::BTreeMap::from([(
        "x".to_owned(),
        json!({"revision":"a","known_at":"2026-10-01T09:00:00.000000Z","value":7}),
    )]);
    let runs = ["one", "two", "three"]
        .into_iter()
        .map(|id| run(id, "tr-1", &p, input.clone()))
        .collect();
    let out = engine::execute_pool(runs, &cat, 1, 1, &Timing::Virtual(&one_ms));
    for (i, o) in out.iter().enumerate() {
        assert_eq!(o.run["status"], "complete");
        assert_eq!(o.run["accounting"]["queue_peak"], 1);
        assert_eq!(
            o.receipts[0]["clock_end_ms"],
            i + 1,
            "project {} starved at admission",
            i + 1
        );
    }
}

#[test]
fn input_limit_rejection_is_receipted_without_invocation() {
    use botcore::team::{
        demo,
        engine::{self, Timing},
    };
    fn never(_: &Value) -> Value {
        panic!("input gate did not run first")
    }
    let mut cat = host();
    cat.replace_run("bc-demo/relay", never);
    let mut d = wide("bound");
    d["team"]["nodes"] = json!([node("n24", "bc-demo/relay", json!({"x":"input:x"}))]);
    let p = plan(&d, &cat, None, None);
    let input = std::collections::BTreeMap::from([(
        "x".to_owned(),
        json!({"revision":"a","known_at":"2026-10-01T09:00:00.000000Z","value":"x".repeat(32769)}),
    )]);
    let out = engine::execute(run("bound", "tr-1", &p, input), &cat, &Timing::Measured);
    assert_eq!(receipt(&out, "n24")["detail"]["cause"], "INPUT_LIMIT");
    assert_eq!(out.run["rejected"][0]["code"], "INPUT_LIMIT");
    assert_eq!(out.run["accounting"]["rejected"], 1);
    assert_eq!(out.run["accounting"]["retries"], 0);
    assert_eq!(demo::d_relay()["limits"]["input_bytes"], 32768);
}

#[test]
fn one_shot_refuses_excess_before_a_worker_can_block() {
    let mut x = setup(three_draft());
    let inbox = x.root.join("projects/three-bots/inbox");
    for i in 0..257 {
        let id = format!("data-{i}");
        fs::write(
            inbox.join(format!("{id}.json")),
            submission(&id, &id, 9, 310, None)["record"].to_string(),
        )
        .unwrap();
    }
    let req=x.plan("run.start",json!({"revision":"R1","worker_grant":"w-three-bots","mode":"once","launch":"foreground","clock":"utc"}));
    let mut child = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &x.root)
        .arg("run.start")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(req.to_string().as_bytes())
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if x.root.join("ready").exists() || start.elapsed() > Duration::from_secs(5) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("Accepted a one-shot inventory exceeding the 256-record pending capacity");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let reply: Value = serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap();
    assert_eq!(reply["error"]["code"], "QUOTA", "{reply}");
    assert_eq!(x.call("health.get", json!({}))["state"], "Stopped");
}
