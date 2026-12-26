//! Real public responses from a fresh process for each command. No client
//! implementation of routing, recipe construction or package resolution.
mod common;
use common::Session;
use serde_json::{Value, json};

const RULE: &str = "Can you build me something that catches rule changes before I rely on the wrong comparison? Keep it free.";
const HISTORY: &str = "I compare two contracts on the same event. Tell me when the rules change in a way that matters. Show me what I would have known yesterday. Let me change my mind without losing my work. Free only.";
const MODES: [&str; 5] = ["teach", "together", "check", "challenge", "delegate"];
const AT: &str = "2026-10-01T14:00:00.000000Z";
const LATER: &str = "2026-10-02T10:00:00.000000Z";
fn begin(s: &Session, goal: &str, mode: &str, free: bool) -> Value {
    let r = s.cli(&json!({"api":1,"op":"system.discover","request_id":"first","args":{"profile":"start","goal":goal,"mode":mode,"free_only":free}}));
    assert_eq!(r["status"], "ok", "{r}");
    let start = &r["result"]["start"];
    let text = start["starter"]["text"].as_str().unwrap();
    println!(
        "{mode} {goal} response={} starter={}",
        r.to_string().len() + 1,
        text.len()
    );
    assert!(r.to_string().len() + 1 <= 8192 && text.len() <= 2048);
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("First request: "))
        .unwrap();
    serde_json::from_str(line).unwrap()
}

#[test]
fn a_request_for_changed_rules_precedes_the_generic_build_or_history_route() {
    let s = Session::new();
    for goal in [
        RULE,
        HISTORY,
        "Deadlines shifted. Keep these two contracts comparable for free.",
        "Keep it free. Watch for amendments to the terms of my markets.",
        "Before comparing, flag revised closing times for these contracts.",
        "Do not buy a paid package. Compare the contracts’ revised deadlines.",
        "Never buy. Alert me if the two deadlines change.",
        "Watch these amended rules without paying.",
    ] {
        for mode in MODES {
            let q = begin(&s, goal, mode, true);
            assert_eq!(q["op"], "task.resolve");
            assert_eq!(q["args"]["task"], "rule", "{q}");
            assert_eq!(q["args"]["goal"], goal);
            assert_eq!(q["args"]["budget"], "free");
            assert_eq!(q["args"]["mode"], mode);
        }
    }
    assert!(!s.root.exists());
}

#[test]
fn check_never_proposes_creating_a_new_home_project_or_plan() {
    let mut s = Session::new();
    for goal in ["build a bot team", RULE, HISTORY] {
        let q = begin(&s, goal, "check", true);
        let r = s.cli(&q);
        assert!(
            r["next"]
                .as_array()
                .unwrap()
                .iter()
                .all(|x| !botcore::registry::lookup(x["op"].as_str().unwrap())
                    .unwrap()
                    .durable()),
            "{r}"
        );
        assert!(!s.root.exists());
    }
    s.setup();
    for goal in ["build a bot team", RULE, HISTORY] {
        let q = begin(&s, goal, "check", true);
        let r = s.cli(&q);
        assert_eq!(r["writes"], json!([]));
        assert_eq!(r["next"][0]["op"], "project.list");
        assert_eq!(r["next"][0]["review"], true);
    }
}

#[test]
fn spending_denials_are_free_only_and_scoped_to_their_own_instruction() {
    let mut s = Session::new();
    s.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    for denial in [
        "I cannot spend a cent.",
        "Nothing paid.",
        "I can't spend a penny.",
        "We won’t pay anything.",
        "You mustn't purchase a paid upgrade.",
        "I will not be buying anything.",
        "I can’t afford to pay.",
        "I don't want to spend money.",
        "You may not use paid services.",
        "I wouldn't subscribe.",
        "I shouldn't have to pay.",
        "I can not buy or subscribe.",
        "No spending.",
        "Spend zero dollars.",
        "Spend $0.00.",
        "Without spending any money.",
    ] {
        let goal = format!(
            "Before I compare these two contracts, flag any change to a closing deadline. {denial}"
        );
        for flag in [true, false] {
            let q = begin(&s, &goal, "together", flag);
            assert_eq!(q["args"]["budget"], "free", "{goal}");
            let r = s.cli(&q);
            assert_eq!(r["result"]["status"], "incomplete", "{goal} {r}");
            assert_eq!(r["result"]["free_only"], true);
            assert_eq!(r["result"]["lookup"], false);
            assert_eq!(r["writes"], json!([]));
        }
    }
}

#[test]
fn conflicting_cost_or_unspecified_terms_require_clarification() {
    let mut s = Session::new();
    s.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    for goal in [
        "Check changes in the rules and buy a package. Free only.",
        "No purchases. Buy the paid edition and compare the two contracts’ revised closing deadlines.",
        "Buy the upgrade for changed rules. Do not spend anything.",
        "Never buy, but subscribe to updates on the revised deadlines.",
        "Do not pay. Pay to compare the changed rules.",
        "No paid services. Purchase a rule comparison.",
        "I cannot spend a cent. Buy a package and compare changed rules.",
        "Buy a paid upgrade for rule changes. I can’t spend money.",
        "I won't pay but subscribe to the revised rules.",
        "You mustn't buy a paid edition. Order the new rules.",
        "Do these two contracts still close together after the latest rule change? Use the paid kit if needed. Free only.",
        "I can’t. Buy a package and compare changed rules for free.",
        "Watch deadline changes for free. Spend $0.99.",
        "Free only. Pay 0.05 to compare changed deadlines.",
        "Compare revised rules. Free only. Spend 0 or 1 dollar.",
        "No spending. Pay 0,01 to watch changed rules.",
        "Compare my contracts. Which rules?",
        "Help me compare two markets",
    ] {
        let first = begin(&s, goal, "delegate", false);
        let r = s.cli(&first);
        assert_eq!(r["result"]["action"], "clarify", "{goal} {r}");
        assert_eq!(r["writes"], json!([]));
        assert_eq!(r["next"], json!([]));
        assert_eq!(r["result"]["lookup"], false);
    }
}

const EXPIRES: &str = "2099-01-01T00:00:00.000000Z";

fn first_at(s: &Session, goal: &str, mode: &str, at: &str) -> Value {
    let r=s.cli(&json!({"api":1,"op":"system.discover","request_id":"first","args":{"profile":"start","goal":goal,"mode":mode,"cutoff":at,"expires":EXPIRES}}));
    assert_eq!(r["status"], "ok", "{r}");
    assert!(
        r.to_string().len() + 1 <= 8192,
        "{} bytes",
        r.to_string().len() + 1
    );
    let start = &r["result"]["start"];
    for k in ["page", "switch"] {
        assert_eq!(start[k]["args"]["expires"], EXPIRES);
        assert_eq!(start[k]["args"]["cutoff"], at);
        assert_eq!(start[k]["args"]["free_only"], true);
    }
    let text = start["starter"]["text"].as_str().unwrap();
    let q: Value = serde_json::from_str(
        text.lines()
            .find_map(|l| l.strip_prefix("First request: "))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(q["deadline"], EXPIRES);
    q
}

fn next(s: &mut Session, r: &Value) -> Value {
    let mut q = r["next"][0].clone();
    assert!(
        q["op"].is_string() && q["args"].is_object(),
        "no next action on {}: {}",
        r["op"],
        r["error"]
    );
    assert!(q["substitute"].is_null());
    q.as_object_mut().unwrap().remove("scope");
    s.seq += 1;
    q["api"] = json!(1);
    q["request_id"] = json!(format!("request-{}", s.seq));
    q["key"] = json!(format!("intent-{}", s.seq));
    q
}

#[test]
fn the_job_is_bound_to_the_cutoff_mode_exact_plan_and_expiry() {
    let mut s = Session::new();
    s.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let q = first_at(&s, HISTORY, "together", LATER);
    let r = s.cli(&q);
    assert_eq!(r["result"]["status"], "incomplete", "{r}");
    let c = &r["result"]["context"];
    assert_eq!(c["missing"].as_array().unwrap().len(), 4);
    assert_eq!(c["goal"], HISTORY);
    assert_eq!(c["cutoff"], LATER);
    assert_eq!(c["free_only"], true);
    assert_eq!(r["writes"], json!([]));
    let mut plan = next(&mut s, &r);
    assert_eq!(plan["op"], "plan.create");
    assert_eq!(plan["deadline"], EXPIRES);
    plan["review"] = json!(true);
    assert_eq!(s.cli(&plan)["error"]["code"], "FORBIDDEN");
    plan.as_object_mut().unwrap().remove("review");
    let p = s.cli(&plan);
    assert_eq!(p["status"], "ok", "{p}");
    let create = next(&mut s, &p);
    let mut changed = create.clone();
    changed["args"]["brief"]["cutoff"] = json!(AT);
    assert_eq!(s.cli(&changed)["error"]["code"], "PLAN_MISMATCH");
    let mut stale = create.clone();
    stale["deadline"] = json!("2000-01-01T00:00:00.000000Z");
    assert_eq!(s.cli(&stale)["error"]["code"], "DEADLINE");
    let r = s.cli(&create);
    assert_eq!(r["status"], "ok", "{r}");
    s.project = r["result"]["project"].as_str().unwrap().into();
    let delivery = next(&mut s, &r);
    assert_eq!(delivery["op"], "package.inspect");
    assert_eq!(delivery["deadline"], EXPIRES);
    let absent = s.cli(&delivery);
    assert_eq!(absent["status"], "rejected", "{absent}");
    assert_eq!(absent["writes"], json!([]));
    let open = s.call("project.open", json!({}));
    assert_eq!(open["effective"]["team"]["cutoff"], LATER);
    assert_eq!(open["task_context"]["goal"], HISTORY);
    assert_eq!(open["task_context"]["expires"], EXPIRES);
    assert_eq!(open["task_context"]["free_only"], true);
    let mut resume = q.clone();
    resume["project"] = json!(s.project);
    let pending = s.cli(&resume);
    assert_eq!(pending["next"][0]["op"], "package.inspect", "{pending}");
    assert_eq!(pending["next"][0]["args"], delivery["args"]);
    let mut shadow = q;
    shadow["project"] = json!(s.project);
    shadow["args"]["mode"] = json!("challenge");
    let withheld = s.cli(&shadow);
    assert_eq!(withheld["writes"], json!([]));
    assert_eq!(withheld["next"], json!([]));
    for private in [
        "deadline_finding",
        "deadlines differ",
        "no deadline difference",
        "16:00Z",
        "17:00Z",
        "solutions",
    ] {
        assert!(!withheld.to_string().contains(private), "{withheld}");
    }
}

#[test]
#[ignore = "BC_RULE_DIR containing the shipped free .bcpkg files, release profile"]
fn first_question_to_offline_installed_team_receipts_and_reopened_check() {
    use std::{fs, path::PathBuf};
    let dir = PathBuf::from(
        std::env::var_os("BC_RULE_DIR")
            .expect("set BC_RULE_DIR to the verified free package directory"),
    );
    let bin = env!("CARGO_BIN_EXE_botcore");
    let hash = botcore::hash(&fs::read(bin).unwrap());
    println!("host digest {hash}");
    if let Some(expected) = std::env::var_os("BC_STOCK_HOST") {
        assert_eq!(botcore::hash(&fs::read(expected).unwrap()), hash);
    }
    for (question, mode) in [(RULE, "teach"), (RULE, "together"), (HISTORY, "delegate")] {
        let start = std::time::Instant::now();
        let mut s = Session::new();
        let first = first_at(&s, question, mode, AT);
        let refusal = s.cli(&first);
        assert_eq!(refusal["error"]["code"], "BINDING_REQUIRED");
        let boot = next(&mut s, &refusal);
        assert_eq!(boot["op"], "access.bootstrap");
        assert_eq!(s.cli(&boot)["status"], "ok");
        let mut r = s.cli(&first);
        let missing = r["result"]["context"]["missing"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(missing.len(), 4);
        let mut staged = false;
        let mut installed = 0;
        let mut runs = 0;
        let mut run = Value::Null;
        for _ in 0..32 {
            let action = next(&mut s, &r);
            let op = action["op"].as_str().unwrap();
            assert_eq!(action["deadline"], EXPIRES, "expiry lost on {op}");
            match op {
                "plan.create" => assert!(matches!(
                    action["args"]["operation"].as_str(),
                    Some("project.create" | "package.apply")
                )),
                "project.create" => {
                    assert_eq!(action["args"]["brief"]["goal"], question);
                    assert_eq!(action["args"]["draft"]["free_only"], true);
                    assert_eq!(
                        action["args"]["draft"]["team"]["nodes"]
                            .as_array()
                            .unwrap()
                            .len(),
                        5
                    );
                }
                "package.inspect" if !staged => {
                    fs::create_dir_all(s.root.join("files")).unwrap();
                    for p in &missing {
                        let file = p["source"].as_str().unwrap();
                        let bytes = fs::read(dir.join(file)).unwrap();
                        assert_eq!(p["expect"], botcore::hash(&bytes));
                        fs::write(s.root.join("files").join(file), bytes).unwrap();
                    }
                    staged = true;
                }
                "package.test" => {
                    assert!(r["result"]["findings"] == json!([]));
                    assert_eq!(r["result"]["manifest"]["rights"]["access"], "free");
                    assert_eq!(r["result"]["download"], action["args"]["expect"]);
                    if installed == 0 {
                        let mut swapped = action.clone();
                        swapped["args"]["expect"] = json!("0".repeat(64));
                        let err = s.cli(&swapped);
                        assert_eq!(err["error"]["code"], "DIGEST_MISMATCH", "{err}");
                        assert_eq!(err["writes"], json!([]));
                    }
                }
                "package.preview" => assert_eq!(r["result"]["status"], "passed"),
                "package.apply" => {
                    assert_eq!(action["plan"], r["result"]["plan"]);
                    assert_eq!(r["result"]["cost_usd_micros"], 0);
                    installed += 1;
                }
                "team.run" => {
                    assert_eq!(installed, 4);
                    assert_eq!(action["args"]["plan"], r["result"]["plan"]["plan_digest"]);
                    assert!(
                        r["result"]["plan"]["nodes"]
                            .as_object()
                            .unwrap()
                            .values()
                            .all(|n| n["pin"]["free"] == true)
                    );
                    runs += 1;
                }
                "team.inspect" | "package.inspect" | "team.plan" => {}
                _ => panic!("unexpected operation {op}"),
            }
            let response = s.cli(&action);
            assert_eq!(response["status"], "ok", "{op}: {}", response["error"]);
            println!(
                "{} {mode} {op} {} {:.2}s",
                s.seq,
                response["status"],
                start.elapsed().as_secs_f32()
            );
            r = response;
            if op == "project.create" {
                s.project = r["result"]["project"].as_str().unwrap().to_owned()
            }
            if op == "package.apply" {
                let mut again = first.clone();
                again["project"] = json!(s.project);
                let resumed = s.cli(&again);
                assert_eq!(
                    resumed["next"], r["next"],
                    "resume after module {installed}"
                );
            }
            if op == "team.run" {
                run = r["result"].clone();
                let out = &run["outputs"];
                println!(
                    "cutoff={} decision={} alert={} replay={} later={}",
                    run["cutoff"],
                    out["decision"]["value"]["deadline_finding"],
                    out["alert"]["value"]["text"],
                    out["replay"]["value"]["text"],
                    run["later"]
                );
                assert_eq!(run["status"], "complete", "{run}");
                assert_eq!(run["receipts"], 5);
                assert_eq!(run["cutoff"], AT);
                assert_eq!(run["later"][0]["name"], "correction");
                assert_eq!(
                    out["decision"]["value"]["deadline_finding"],
                    "deadlines differ"
                );
                assert_eq!(out["decision"]["value"]["equivalence_claim_allowed"], false);
                assert!(
                    out["alert"]["value"]["text"]
                        .as_str()
                        .unwrap()
                        .contains("one hour earlier")
                );
            }
            if op == "team.inspect" {
                let receipts = r["result"]["receipts"].as_array().unwrap();
                assert_eq!(receipts.len(), 5);
                assert_eq!(receipts[0]["absent"]["v3"], "not_known_at_cutoff");
                break;
            }
        }
        assert_eq!((installed, runs), (4, 1));
        for read_mode in MODES {
            let mut q = first_at(&s, question, read_mode, AT);
            q["project"] = json!(s.project);
            let reply = s.cli(&q);
            assert_eq!(reply["status"], "ok", "{read_mode} {reply}");
            assert_eq!(reply["writes"], json!([]));
            assert_eq!(reply["result"]["lookup"], false);
            if matches!(read_mode, "check" | "challenge") {
                for action in reply["next"].as_array().unwrap() {
                    assert!(action["review"] == true);
                    assert!(
                        !botcore::registry::lookup(action["op"].as_str().unwrap())
                            .unwrap()
                            .durable()
                    );
                }
            }
            println!(
                "installed goal={mode} reopen={read_mode} next={}",
                reply["next"][0]["op"]
            );
        }
        let mut review = first_at(&s, question, "check", AT);
        review["project"] = json!(s.project);
        let result = s.cli(&review);
        let read = next(&mut s, &result);
        assert_eq!(read["review"], true);
        assert_eq!(read["op"], "team.inspect");
        let runs = s.cli(&read);
        assert_eq!(
            runs["result"]["runs"][0]["outputs_digest"],
            run["outputs_digest"]
        );
        let receipts = next(&mut s, &runs);
        let again = s.cli(&receipts);
        assert_eq!(again["result"]["receipts"].as_array().unwrap().len(), 5);
        for step in again["next"].as_array().unwrap() {
            assert_eq!(step["review"], true);
            assert_ne!(step["op"], "team.run");
        }
        let opened = s.call("project.open", json!({}));
        assert_eq!(opened["task_context"]["goal"], question);
        assert_eq!(opened["task_context"]["cutoff"], AT);
        assert_eq!(opened["task_context"]["free_only"], true);
        assert_eq!(opened["task_context"]["expires"], EXPIRES);
        let later = s.call("team.run", json!({"mode":"replay","cutoff":LATER}));
        println!(
            "later cutoff={} decision={}",
            later["cutoff"], later["outputs"]["decision"]["value"]["deadline_finding"]
        );
        assert_eq!(
            later["outputs"]["decision"]["value"]["deadline_finding"],
            "no deadline difference known"
        );
        assert_eq!(
            later["outputs"]["decision"]["value"]["equivalence_claim_allowed"],
            false
        );
        assert_eq!(later["later"], json!([]));
        let back = s.call("team.run", json!({"of":run["run"]}));
        assert_eq!(back["outputs_digest"], run["outputs_digest"]);
        assert_eq!(back["reproduced"], true);
    }
}

#[test]
fn direct_question_and_envelope_expiry_survive_expansion() {
    let mut s = Session::new();
    s.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let mut discover = s.req(
        "system.discover",
        json!({"profile":"start","mode":"teach","goal":RULE,"cutoff":LATER}),
    );
    discover["deadline"] = json!(EXPIRES);
    let r = s.cli(&discover);
    let start = &r["result"]["start"];
    for args in [
        &start["page"]["args"],
        &start["switch"]["args"],
        &start["expand"]["full"]["args"],
    ] {
        assert_eq!(args["goal"], RULE);
        assert_eq!(args["cutoff"], LATER);
        assert_eq!(args["expires"], EXPIRES);
        assert_eq!(args["free_only"], true);
    }
    let mut q = s.req(
        "task.resolve",
        json!({"task":RULE,"mode":"teach","budget":"any"}),
    );
    q["deadline"] = json!(EXPIRES);
    let r = s.cli(&q);
    let b = &r["next"][0]["args"]["proposed"]["brief"];
    assert_eq!(b["goal"], RULE);
    assert_eq!(b["expires"], EXPIRES);
    assert_eq!(b["free_only"], true);
}

#[test]
fn a_nested_resource_neither_broadens_a_grant_nor_sends_free_work_to_paid_links() {
    let mut s = Session::new();
    s.setup();
    s.apply("access.change",json!({"subject":"reader","reason":"read the path","change":{"project":"P","operations":["access.inspect","task.resolve","project.open"]}}));
    s.grant = Some("reader".into());
    let path: Value =
        serde_json::from_str(include_str!("agent/path-replay-teach-free.json")).unwrap();
    let mut q = s.req(
        "task.resolve",
        json!({"task":"replay","budget":"free","mode":"teach","depth":"detail","resources":path}),
    );
    let r = s.cli(&q);
    assert_eq!(r["result"]["status"], "matched");
    let steps = r["result"]["context"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4);
    assert!(
        steps.iter().all(|s| s.get("request").is_none()),
        "{steps:?}"
    );
    for href in [
        "/for-agents/path-replay.json?mode=teach&depth=detail&budget=any",
        "/for-agents/path-build.json?mode=teach&depth=detail&budget=free",
        "/for-agents/path-replay.json?budget=free&budget=all",
    ] {
        q["args"]["resources"] = json!({"projection":"catalogue","path":{"rel":"ss.path","schema":"ss.path/1","href":href}});
        let r = s.cli(&q);
        assert_eq!(r["error"]["code"], "UNSUPPORTED_PATH");
        assert_eq!(r["next"], json!([]));
    }
}
