//! The five agent cards in guides/agents/ compiled into grants and enforced
//! by Core's own access check, operation by operation, through the CLI.
//! Delegation narrows to the intersection; expiry, revocation and the
//! project boundary hold.
mod common;
use common::Session;
use serde_json::{Value, json};

const CARDS: [&str; 5] = [
    "strategy-assistant",
    "local-runner",
    "scorer-and-tutor",
    "product-editorial-analyst",
    "commercial-analyst",
];

fn card(id: &str) -> Value {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("guides/agents")
        .join(format!("{id}.json"));
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}
fn grant(x: &mut Session, compiled: &Value) -> String {
    let args = json!({"subject":compiled["subject"],"change":compiled["change"],"reason":compiled["reason"]});
    let g = x.apply("access.change", args);
    g["grant"].as_str().unwrap().to_owned()
}
/// Call `op` with its documented example arguments as `subject`, and return
/// the error code (or "ok").
fn attempt(x: &mut Session, subject: Option<&str>, op: &str) -> String {
    let e = botcore::registry::lookup(op).unwrap();
    let mut q = botcore::registry::example(e);
    // A plan can only name an operation the subject holds: plan run.start,
    // which is the one planned operation the local runner holds.
    if op == "plan.create" {
        let open = x.call("project.open", json!({}));
        let start = botcore::registry::example(botcore::registry::lookup("run.start").unwrap());
        q["args"] = json!({"operation":"run.start","proposed":start["args"],"target":open["revision"],"base":open["rev"]});
    }
    x.seq += 1;
    q["request_id"] = json!(format!("r{}", x.seq));
    q["key"] = json!(format!("k{}", x.seq));
    if q.get("project").is_some() {
        q["project"] = json!(x.project);
    }
    x.grant = subject.map(str::to_owned);
    match subject {
        Some(s) => q["grant"] = json!(s),
        None => {
            q.as_object_mut().unwrap().remove("grant");
        }
    }
    let r = x.cli(&q);
    x.grant = None;
    if r["status"] == "ok" {
        "ok".into()
    } else {
        r["error"]["code"].as_str().unwrap_or("none").to_owned()
    }
}
fn evidence(name: &str, v: &Value) {
    println!("EVIDENCE {name} {v}");
    if let Some(dir) = std::env::var_os("W04_EVIDENCE") {
        let p = std::path::Path::new(&dir).join(format!("{name}.json"));
        std::fs::write(p, serde_json::to_vec_pretty(v).unwrap()).unwrap();
    }
}

#[test]
fn every_card_compiles_to_exactly_the_grant_core_enforces() {
    let mut x = Session::new();
    x.setup();
    let all: Vec<&str> = botcore::registry::ENTRIES
        .iter()
        .map(|e| e.op)
        .filter(|o| !o.starts_with("system."))
        .collect();
    let mut matrix = json!({});
    let mut inconclusive = vec![];
    for id in CARDS {
        let c = card(id);
        assert_eq!(c["schema"], "bc.agent-card/1");
        for k in [
            "purpose",
            "accountable_owner",
            "autonomy_tier",
            "memory_boundary",
            "escalation",
            "evals",
            "telemetry",
            "expires",
            "reuse_scope",
        ] {
            assert!(!c[k].is_null(), "{id} names {k}");
        }
        let compiled = botcore::agents::compile(&c, None, &x.project).unwrap();
        let subject = grant(&mut x, &compiled);
        let permitted: Vec<String> = compiled["change"]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o.as_str().unwrap().to_owned())
            .collect();
        let mut row = json!({});
        for op in &all {
            let code = attempt(&mut x, Some(&subject), op);
            let listed = permitted.iter().any(|p| p == op);
            if listed {
                if code == "FORBIDDEN" {
                    // A domain refusal, not the grant: the owner gets the
                    // same answer for the same example (an unknown job id).
                    assert_eq!(attempt(&mut x, None, op), "FORBIDDEN", "{id} may call {op}");
                    inconclusive.push(json!([id, op]));
                }
            } else {
                assert_eq!(code, "FORBIDDEN", "{id} may not call {op}");
            }
            row[op] = json!(code);
        }
        for f in c["forbidden"].as_array().unwrap() {
            assert_eq!(row[f.as_str().unwrap()], "FORBIDDEN", "{id} forbids {f}");
        }
        matrix[id] = json!({"grant":compiled,"results":row});
    }
    matrix["owner_also_refused"] = json!(inconclusive);
    // With the documented example arguments, four permitted operations are
    // refused by the domain for the owner and the agent alike (an unknown
    // job, no running watch, no open tutor session). For those the grant
    // check passing is not separately visible here; the other permitted
    // operations all pass it, and every unlisted one is refused by it.
    let domain = ["job.cancel", "job.resume", "input.submit", "tutor.step"];
    assert!(
        inconclusive
            .iter()
            .all(|p| domain.contains(&p[1].as_str().unwrap())),
        "{inconclusive:?}"
    );
    evidence("g01-agent-enforcement-matrix", &matrix);
}

#[test]
fn delegation_expiry_revocation_and_the_project_boundary_hold() {
    let mut x = Session::new();
    x.setup();
    let strategy = card("strategy-assistant");
    let scorer = card("scorer-and-tutor");
    // Alone, the scorer may run forecast studies.
    let alone = botcore::agents::compile(&scorer, None, &x.project).unwrap();
    let alone_subject = grant(&mut x, &alone);
    assert_ne!(
        attempt(&mut x, Some(&alone_subject), "forecast.run"),
        "FORBIDDEN"
    );
    // Delegated by the strategy assistant, it gets only what both allow.
    let via = botcore::agents::compile(&scorer, Some(&strategy), &x.project).unwrap();
    evidence("g02-delegated-grant", &via);
    assert_eq!(
        via["change"]["operations"],
        json!(["lesson.apply", "record.get", "review.list"])
    );
    let via_subject = grant(&mut x, &via);
    assert_eq!(
        attempt(&mut x, Some(&via_subject), "forecast.run"),
        "FORBIDDEN"
    );
    assert_eq!(
        attempt(&mut x, Some(&via_subject), "teaching.run"),
        "FORBIDDEN"
    );
    assert_ne!(
        attempt(&mut x, Some(&via_subject), "lesson.apply"),
        "FORBIDDEN"
    );
    // A card that does not list the delegate cannot delegate to it.
    assert_eq!(
        botcore::agents::compile(&strategy, Some(&scorer), &x.project).unwrap_err(),
        "DELEGATION_FORBIDDEN"
    );

    // Expiry: a one-millisecond grant is refused once it has passed.
    let mut short = card("commercial-analyst");
    short["max_grant_ms"] = json!(1);
    let c = botcore::agents::compile(&short, None, &x.project).unwrap();
    let s = grant(&mut x, &c);
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert_eq!(attempt(&mut x, Some(&s), "record.get"), "FORBIDDEN");

    // Revocation stops the agent at once.
    let runner = botcore::agents::compile(&card("local-runner"), None, &x.project).unwrap();
    let r = grant(&mut x, &runner);
    assert_ne!(attempt(&mut x, Some(&r), "run.status"), "FORBIDDEN");
    x.call("access.revoke", json!({"grant_id":r,"reason":"rehearsal"}));
    assert_eq!(attempt(&mut x, Some(&r), "run.status"), "FORBIDDEN");

    // The grant names one project: another project is out of bounds.
    let analyst =
        botcore::agents::compile(&card("product-editorial-analyst"), None, "another-project")
            .unwrap();
    let a = grant(&mut x, &analyst);
    assert_eq!(attempt(&mut x, Some(&a), "record.get"), "FORBIDDEN");

    // A card that asks for an owner-only operation never compiles.
    let mut greedy = card("product-editorial-analyst");
    greedy["permitted"]["operations"]
        .as_array_mut()
        .unwrap()
        .push(json!("lesson.revert"));
    greedy["permitted"]["writes"]
        .as_array_mut()
        .unwrap()
        .push(json!("lesson.revert"));
    assert_eq!(
        botcore::agents::compile(&greedy, None, &x.project).unwrap_err(),
        "NOT_GRANTABLE:lesson.revert"
    );
}
