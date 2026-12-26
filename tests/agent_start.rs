//! AC-06 · The small start. One page under 8 KiB with a short ranked set,
//! the five modes and how to switch, stable pagination, every operation the
//! caller can use, and a copyable starter under 2 KiB. Bound to a grant
//! through access.inspect. The literal legacy request keeps its full answer.
mod common;
use common::Session;
use serde_json::{Value as V, json};

const LITERAL: &str = r#"{"api":1,"request_id":"discover-1","op":"system.discover","args":{"goal":"watch-evidence","free_only":true}}"#;
/// Ruling R8: the 25 operations reserved for this build.
const RESERVED: [&str; 25] = [
    "team.plan",
    "team.run",
    "team.inspect",
    "team.compare",
    "team.fork",
    "team.rollback",
    "lake.append",
    "lake.query",
    "lake.withdraw",
    "forecast.run",
    "forecast.label",
    "forecast.promote",
    "forecast.revert",
    "miss.classify",
    "lesson.propose",
    "lesson.apply",
    "lesson.route",
    "lesson.revert",
    "teaching.run",
    "package.inspect",
    "package.test",
    "package.preview",
    "package.apply",
    "package.list",
    "package.invoke",
];
const MODES: [&str; 5] = ["teach", "together", "check", "challenge", "delegate"];

fn keep(name: &str, body: &str) {
    if let Some(dir) = std::env::var_os("AGENT_EVIDENCE_OUT") {
        let dir = std::path::PathBuf::from(dir).join("start");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), body).unwrap();
    }
}
/// Through the real program, as a client would see it.
fn discover(x: &Session, args: V) -> (usize, V) {
    let q = json!({"api":1,"request_id":"discover-1","op":"system.discover","args":args});
    let r = x.cli(&q);
    (r.to_string().len(), r)
}
fn listed(start: &V) -> Vec<String> {
    let mut all = vec![];
    for (area, names) in start["operations"]["areas"].as_object().unwrap() {
        for n in names.as_array().unwrap() {
            all.push(format!("{area}.{}", n.as_str().unwrap()));
        }
    }
    all
}
/// Bytes the page would grow once every reserved name is registered, and
/// once every ranked slot holds a full entry.
fn growth(start: &V, ranked: usize) -> usize {
    let have = listed(start);
    let names: usize = RESERVED
        .iter()
        .filter(|r| !have.iter().any(|h| h == *r))
        .map(|r| r.len() + 4)
        .sum();
    names + 3 * 12 + (6 - ranked) * 450
}

#[test]
fn literal_request_keeps_its_full_answer() {
    let x = Session::new();
    let r = x.cli(&serde_json::from_str(LITERAL).unwrap());
    assert_eq!(r["status"], "ok");
    let caps = r["result"]["capabilities"].as_array().unwrap();
    assert_eq!(
        caps.len(),
        botcore::registry::ENTRIES.len(),
        "the legacy list stays complete"
    );
    assert!(r["result"].get("start").is_none());
    keep("legacy-literal.json", &r.to_string());
}

#[test]
fn every_mode_fits_the_small_path() {
    let x = Session::new();
    for goal in [
        "watch-evidence",
        "build a free bot team that watches rule changes",
        "what would I have known yesterday",
        "Lost my receipt",
        "teach me the festival lesson",
    ] {
        for mode in MODES {
            let (bytes, r) = discover(
                &x,
                json!({"goal":goal,"free_only":true,"profile":"start","mode":mode}),
            );
            assert_eq!(r["status"], "ok", "{goal} {mode} {r}");
            let s = &r["result"]["start"];
            let ranked = s["ranked"].as_array().unwrap().len();
            assert!(bytes <= 8192, "{goal} {mode}: {bytes} bytes");
            assert!(
                bytes + growth(s, ranked) <= 8192,
                "{goal} {mode}: {bytes} bytes leave no room for the reserved operations"
            );
            let starter = s["starter"]["text"].as_str().unwrap();
            assert!(starter.len() <= 2048 && s["starter"]["bytes"] == starter.len());
            assert!(ranked >= 1 && ranked <= 6);
            assert_eq!(s["mode"], mode);
            assert_eq!(s["bound"], "owner");
            // Free only is a hard filter: every action this page offers keeps it.
            for action in [
                &s["page"]["args"],
                &s["switch"]["args"],
                &s["expand"]["full"]["args"],
            ] {
                assert_eq!(action["free_only"], true, "{action}");
            }
            assert!(starter.contains("Free only: a hard rule"));
            if mode == "check" {
                // Review without writing: nothing ranked writes.
                for e in s["ranked"].as_array().unwrap() {
                    assert_eq!(e["why"], "Reads only.", "{e}");
                }
            }
            let name = format!(
                "{}-{mode}.json",
                goal.split(' ').next().unwrap().to_lowercase()
            );
            keep(&name, &r.to_string());
        }
    }
}

#[test]
fn switching_mode_keeps_the_goal_and_the_free_rule() {
    let x = Session::new();
    let (_, first) = discover(
        &x,
        json!({"goal":"watch-evidence","free_only":true,"profile":"start","mode":"teach"}),
    );
    let s = &first["result"]["start"];
    let mut args = s["switch"]["args"].clone();
    assert_eq!(s["switch"]["vary"], "mode");
    args["mode"] = json!("check");
    let (_, second) = discover(&x, args);
    let t = &second["result"]["start"];
    assert_eq!(t["goal"], s["goal"]);
    assert_eq!(t["free_only"], true);
    assert_eq!(t["mode"], "check");
    assert_ne!(t["ranked"], s["ranked"]);
    // The recipe's own spelling of a mode is accepted.
    let (_, r) = discover(
        &x,
        json!({"goal":"watch-evidence","profile":"start","mode":"build_with_me"}),
    );
    assert_eq!(r["result"]["start"]["mode"], "together");
    let (_, r) = discover(
        &x,
        json!({"goal":"watch-evidence","profile":"start","mode":"guess"}),
    );
    assert_eq!(r["error"]["code"], "INVALID_FIELD");
}

#[test]
fn pagination_is_stable_and_bound_to_the_request() {
    let x = Session::new();
    let args = json!({"goal":"watch-evidence","free_only":true,"profile":"start","mode":"teach"});
    let (_, a) = discover(&x, args.clone());
    let (_, b) = discover(&x, args.clone());
    assert_eq!(a["result"], b["result"], "same request, same page");
    let s = &a["result"]["start"];
    let cursor = s["cursor"].as_str().expect("a second page");
    let mut next = s["page"]["args"].clone();
    next["cursor"] = json!(cursor);
    let (_, p2) = discover(&x, next.clone());
    let (_, again) = discover(&x, next.clone());
    assert_eq!(p2["result"], again["result"]);
    let one: Vec<_> = s["ranked"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["op"].clone())
        .collect();
    for e in p2["result"]["start"]["ranked"].as_array().unwrap() {
        assert!(!one.contains(&e["op"]), "{e} repeated");
    }
    // A cursor belongs to its own goal, mode and free rule.
    let mut other = next.clone();
    other["goal"] = json!("replay");
    let (_, r) = discover(&x, other);
    assert_eq!(r["error"]["code"], "INVALID_CURSOR");
    let mut forged = next;
    forged["cursor"] = json!("s1.0.000000000000");
    let (_, r) = discover(&x, forged);
    assert_eq!(r["error"]["code"], "INVALID_CURSOR");
}

#[test]
fn every_registered_operation_is_listed_for_the_owner() {
    let x = Session::new();
    let (_, r) = discover(&x, json!({"goal":"watch-evidence","profile":"start"}));
    let all = listed(&r["result"]["start"]);
    for e in botcore::registry::ENTRIES.iter().filter(|e| e.available()) {
        assert!(all.iter().any(|a| a == e.op), "{} missing", e.op);
    }
    // Ruling R8: each reserved name appears as soon as its owner registers it.
    for name in RESERVED {
        if botcore::registry::lookup(name).is_some_and(|e| e.available()) {
            assert!(
                all.iter().any(|a| a == name),
                "{name} registered but not listed"
            );
        }
    }
}

#[test]
fn a_grant_sees_only_what_it_holds_until_revoked() {
    let mut x = Session::new();
    x.setup();
    x.apply("access.change",json!({"subject":"reader","reason":"start page","change":{"project":"P","operations":["access.inspect","task.resolve","project.open"],"ttl_ms":580000}}));
    // Unbound: system.discover cannot see the grant and says how to bind.
    x.grant = Some("reader".into());
    let q = x.req(
        "system.discover",
        json!({"goal":"Lost my receipt","free_only":true,"profile":"start"}),
    );
    let unbound = x.cli(&q);
    assert_eq!(unbound["result"]["start"]["bound"], "unbound");
    // Its starter's first request asks for the bound page with the grant.
    let first = first_request(&unbound["result"]["start"]);
    assert_eq!(
        (&first["op"], &first["grant"]),
        (&json!("access.inspect"), &json!("reader"))
    );
    let bound = x.cli(&first);
    assert_eq!(
        bound["result"]["discovery"]["start"]["bound"], "grant",
        "{bound}"
    );
    // The bound starter's first request runs as written under the grant.
    let first = first_request(&bound["result"]["discovery"]["start"]);
    assert_eq!(first["grant"], "reader");
    let r = x.cli(&first);
    assert_eq!(r["status"], "ok", "{first} -> {r}");
    // Bound: the same page through access.inspect lists exactly the grant.
    let r = x.raw(
        "access.inspect",
        json!({"discover":{"goal":"Lost my receipt","free_only":true,"mode":"check"}}),
    );
    assert_eq!(r["status"], "ok", "{r}");
    let s = &r["result"]["discovery"]["start"];
    assert_eq!(s["bound"], "grant");
    let mut all = listed(s);
    all.sort();
    assert_eq!(all, ["access.inspect", "project.open", "task.resolve"]);
    assert!(r.to_string().len() <= 8192);
    keep("bound-grant.json", &r.to_string());
    // Revoked: nothing is offered any more.
    x.grant = None;
    x.call(
        "access.revoke",
        json!({"grant_id":"reader","reason":"done"}),
    );
    x.grant = Some("reader".into());
    let r = x.raw(
        "access.inspect",
        json!({"discover":{"goal":"Lost my receipt","free_only":true}}),
    );
    assert_eq!(r["status"], "rejected");
    assert_eq!(r["error"]["code"], "FORBIDDEN");
    assert!(r["result"].get("discovery").is_none());
    keep("revoked-grant.json", &r.to_string());
}

/// The one complete request a starter carries, checked against the envelope.
fn first_request(start: &V) -> V {
    let starter = start["starter"]["text"].as_str().unwrap();
    let line = starter
        .lines()
        .find_map(|l| l.strip_prefix("First request: "))
        .expect("first request line");
    let q: V = serde_json::from_str(line).unwrap();
    assert!(
        botcore::registry::envelope(q["op"].as_str().unwrap(), &q).is_ok(),
        "{line}"
    );
    q
}

#[test]
fn a_no_tools_client_can_start_from_the_starter_alone() {
    // A brand-new home: BOTCORE_HOME names a folder that does not exist yet.
    let x = Session::new();
    let goals = [
        "build a bot team",
        "replay what changed",
        "resume a handoff",
        "learn with a lesson",
        "improve my forecast",
        "watch-evidence",
    ];
    let mut firsts = vec![];
    for goal in goals {
        for mode in MODES {
            for free in [true, false] {
                let (_, r) = discover(
                    &x,
                    json!({"goal":goal,"free_only":free,"profile":"start","mode":mode}),
                );
                let start = &r["result"]["start"];
                if goal == "watch-evidence" && mode == "teach" && free {
                    keep("starter.txt", start["starter"]["text"].as_str().unwrap());
                }
                firsts.push(first_request(start));
            }
        }
    }
    assert!(!x.root.exists(), "discovery wrote nothing");
    // The first request in a new home names the owner action, not a lost store.
    let fresh = x.cli(&firsts[0]);
    assert_eq!(
        (&fresh["status"], &fresh["error"]["code"]),
        (&json!("rejected"), &json!("BINDING_REQUIRED")),
        "{fresh}"
    );
    assert_eq!(
        fresh["error"]["allowed"]["owner_action"],
        "access.bootstrap"
    );
    assert_eq!(
        fresh["next"],
        json!([{"op":"access.bootstrap","args":{"root":"practice-root","policy":"practice"},"scope":"O"}])
    );
    assert!(!x.root.exists(), "a refused first request writes nothing");
    keep("fresh-home.json", &fresh.to_string());
    // The person agrees. The suggested bootstrap, with a new key, then every
    // starter's first request works as written.
    let boot = json!({"api":1,"op":"access.bootstrap","request_id":"boot-1","key":"boot-1","args":fresh["next"][0]["args"]});
    assert_eq!(x.cli(&boot)["status"], "ok");
    for q in &firsts {
        let r = x.cli(q);
        assert_eq!(r["status"], "ok", "{q} -> {r}");
    }
    keep(
        "fresh-home-after-bootstrap.json",
        &x.cli(&firsts[0]).to_string(),
    );
}

#[test]
fn a_home_without_a_workspace_names_the_owner_action() {
    let ask = |x: &mut Session| {
        let q = x.req(
            "task.resolve",
            json!({"task":"build","mode":"together","depth":"quick","budget":"free"}),
        );
        x.cli(&q)
    };
    // A new folder made with the usual permissions, still empty.
    let mut x = Session::new();
    std::fs::create_dir(&x.root).unwrap();
    let r = ask(&mut x);
    assert_eq!(r["error"]["code"], "BINDING_REQUIRED", "{r}");
    assert_eq!(r["next"][0]["op"], "access.bootstrap");
    // A folder that already holds other files: never offered a bootstrap.
    std::fs::write(x.root.join("notes.txt"), "not a workspace").unwrap();
    let r = ask(&mut x);
    assert_eq!(r["error"]["code"], "BINDING_REQUIRED", "{r}");
    assert_eq!(r["next"], json!([]));
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("other files")
    );
    // A delegated assistant in a home with no workspace: no owner action.
    let mut d = Session::new();
    d.grant = Some("reader".into());
    let r = ask(&mut d);
    assert_eq!(r["error"]["code"], "BINDING_REQUIRED", "{r}");
    assert_eq!(r["next"], json!([]));
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("cannot create one")
    );
    assert!(!d.root.exists());
    keep("delegate-no-home.json", &r.to_string());
    // A bound home keeps its own answers.
    let mut b = Session::new();
    b.setup();
    assert_eq!(ask(&mut b)["status"], "ok");
}

#[test]
fn a_held_read_repeats_and_a_held_write_asks_for_its_receipt() {
    let read = json!({"api":1,"op":"task.resolve","request_id":"r1","args":{"task":"build","budget":"free"}});
    let r = botcore::reject(&read, "STORE_UNAVAILABLE");
    assert_eq!(r["status"], "held");
    assert_eq!(
        r["next"],
        json!([{"op":"task.resolve","args":{"task":"build","budget":"free"}}])
    );
    let write = json!({"api":1,"op":"project.create","request_id":"r2","key":"k2","args":{}});
    let r = botcore::reject(&write, "STORE_UNAVAILABLE");
    assert_eq!(
        r["next"],
        json!([{"op":"receipt.get","args":{"operation":"project.create","original_key":"k2"}}])
    );
}
