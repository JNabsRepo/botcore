//! Ruling R28, the runtime half: in a new bootstrapped home the program
//! itself says what a team may be built from, gives a starter that compiles
//! as written, and each team answer names the next request. Every request
//! here is taken from an answer (`next`, `system.describe` examples and their
//! `substitute` list), never written from knowledge of the source tree.
//! Free nodes only, fictional data, no sleeps.
mod common;
use common::*;
use serde_json::{Value, json};

/// Send a request exactly as an answer gave it, adding only the envelope
/// fields every request carries.
fn send(x: &mut Session, step: &Value, n: &mut usize) -> Value {
    *n += 1;
    let mut q = json!({"api":1,"op":step["op"],"args":step["args"],"request_id":format!("req-{n}"),"key":format!("key-{n}")});
    for k in ["project", "plan", "expected_rev"] {
        if let Some(v) = step.get(k) {
            q[k] = v.clone();
        }
    }
    let r = x.cli(&q);
    wired(x, &r);
    r
}

/// Every reply matches the published schema of its operation.
fn wired(x: &mut Session, r: &Value) {
    let d = describe(x, r["op"].as_str().unwrap());
    common::wire::validate(&d, r);
}

fn describe(x: &mut Session, op: &str) -> Value {
    let r = x.cli(&json!({"api":1,"op":"system.describe","args":{"operation":op,"api":1},"request_id":"describe"}));
    assert_eq!(r["status"], "ok", "{r}");
    r["result"].clone()
}

/// Fill an example from the newest ok reply of each operation it names.
fn fill(d: &Value, replies: &[(String, Value)]) -> Value {
    let mut q = d["examples"][0].clone();
    for s in d["substitute"].as_array().unwrap() {
        let op = s["from"]["op"].as_str().unwrap();
        let (_, reply) = replies
            .iter()
            .rev()
            .find(|(o, r)| o == op && r["status"] == "ok")
            .unwrap_or_else(|| panic!("no {op} reply"));
        let value = reply
            .pointer(s["from"]["pointer"].as_str().unwrap())
            .unwrap_or_else(|| panic!("{s}"))
            .clone();
        *q.pointer_mut(s["path"].as_str().unwrap())
            .unwrap_or_else(|| panic!("{s}")) = value;
        assert!(s["why"].as_str().is_some_and(|w| !w.is_empty()));
    }
    q
}

#[test]
fn a_new_home_reaches_a_run_and_its_receipts_from_the_program_alone() {
    let mut x = Session::new();
    let mut n = 0;
    let mut replies: Vec<(String, Value)> = vec![];
    let bootstrap = send(
        &mut x,
        &json!({"op":"access.bootstrap","args":{"root":"practice-root","policy":"practice"}}),
        &mut n,
    );
    assert_eq!(bootstrap["status"], "ok", "{bootstrap}");

    // team.plan's own example, sent as written.
    let d = describe(&mut x, "team.plan");
    assert_eq!(
        d["substitute"],
        json!([]),
        "the team.plan example needs nothing substituted"
    );
    n += 1;
    let plan = x.cli(&d["examples"][0]);
    assert_eq!(plan["status"], "ok", "{plan}");
    wired(&mut x, &plan);
    let p = &plan["result"];
    let catalogue = p["catalogue"].as_array().unwrap();
    for (package, capability) in [
        ("bc-demo/station-reader", "station-reader"),
        ("bc-host/project-preview", "project-preview"),
    ] {
        let c = catalogue
            .iter()
            .find(|c| c["package"] == package)
            .unwrap_or_else(|| panic!("{package} listed"));
        assert_eq!(
            (
                c["capability"].clone(),
                c["version"].clone(),
                c["free"].clone()
            ),
            (json!(capability), json!("1.0.0"), json!(true))
        );
        assert!(
            c["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["port"].is_string() && p["type"].is_string())
        );
        assert!(
            c["outputs"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["port"].is_string() && p["type"].is_string())
        );
    }
    let starter = p["starter"].clone();
    assert_eq!(
        (starter["template"].clone(), starter["free_only"].clone()),
        (json!("team/1"), json!(true))
    );
    assert_eq!(p["issues"], json!([]));
    let order = p["plan"]["order"].as_array().unwrap();
    assert_eq!(
        order.len(),
        4,
        "the starter's compiled plan is in the same answer"
    );
    assert!(
        order
            .iter()
            .all(|id| p["plan"]["nodes"][id.as_str().unwrap()]["pin"]["free"] == true),
        "free nodes only"
    );
    assert_eq!(p["plan"]["team_digest"], p["team_digest"]);
    let step = p["next"][0].clone();
    assert_eq!(
        (
            step["op"].clone(),
            step["args"]["proposed"]["draft"].clone()
        ),
        (json!("plan.create"), starter.clone())
    );

    // plan.create, then project.create with the planned arguments.
    let planned = send(&mut x, &step, &mut n);
    assert_eq!(planned["status"], "ok", "{planned}");
    let create = json!({"op":"project.create","args":step["args"]["proposed"],"plan":planned["result"]["plan"]});
    let created = send(&mut x, &create, &mut n);
    assert_eq!(created["status"], "ok", "{created}");
    replies.push(("project.create".into(), created.clone()));
    let project = created["result"]["project"].as_str().unwrap().to_owned();
    assert_eq!(project, "starter-team");

    // The first run, as project.create names it.
    let step = created["result"]["next"][0].clone();
    assert_eq!(
        (step["op"].clone(), step["project"].clone()),
        (json!("team.run"), json!(project))
    );
    assert!(
        step.get("substitute").is_none(),
        "the starter's input has an example value: {step}"
    );
    let ran = send(&mut x, &step, &mut n);
    assert_eq!(ran["status"], "ok", "{ran}");
    replies.push(("team.run".into(), ran.clone()));
    assert_eq!(
        (
            ran["result"]["status"].clone(),
            ran["result"]["receipts"].clone()
        ),
        (json!("complete"), json!(4)),
        "{ran}"
    );
    assert_eq!(
        ran["result"]["outputs"]["verdict"]["value"]["verdict"],
        "YES"
    );

    // Its receipts, as team.run names them: one per plan node.
    let step = ran["result"]["next"][0].clone();
    assert_eq!(
        step["args"],
        json!({"run":ran["result"]["run"],"part":"receipts"})
    );
    assert_eq!(step["project"], project);
    assert_eq!(ran["next"][0], step);
    let inspected = send(&mut x, &step, &mut n);
    assert_eq!(inspected["status"], "ok", "{inspected}");
    let receipts = inspected["result"]["receipts"].as_array().unwrap();
    let nodes: Vec<&str> = receipts
        .iter()
        .map(|r| r["node"].as_str().unwrap())
        .collect();
    assert_eq!(
        nodes,
        order
            .iter()
            .map(|o| o.as_str().unwrap())
            .collect::<Vec<_>>()
    );
    assert!(
        receipts
            .iter()
            .all(|r| r["content_digest"].as_str().is_some_and(|d| d.len() == 64))
    );
    assert_eq!(
        inspected["result"]["next"][0],
        json!({"op":"team.run","project":project,"args":{"of":ran["result"]["run"]}})
    );
    assert_eq!(inspected["next"], inspected["result"]["next"]);
    assert!(n <= 7, "{n} requests from bootstrap to receipts");

    // The other three examples work once their substitutes are filled from the answers above.
    for op in ["team.run", "team.inspect", "team.compare"] {
        let d = describe(&mut x, op);
        let q = fill(&d, &replies);
        let r = x.cli(&q);
        assert_eq!(r["status"], "ok", "{op}: {q} -> {r}");
        wired(&mut x, &r);
        if op == "team.run" {
            replies.push(("team.run".into(), r));
        }
    }

    // With a project and no draft, team.plan plans the project and still lists the catalogue and the starter.
    let r =
        x.cli(&json!({"api":1,"op":"team.plan","project":project,"args":{},"request_id":"again"}));
    assert_eq!(r["status"], "ok", "{r}");
    assert_eq!(r["result"]["revision"], "R1");
    assert!(
        r["result"]["catalogue"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
            && r["result"]["starter"] == starter
    );
    assert_eq!(r["result"]["next"][0]["op"], "team.run");
}

#[test]
fn a_refused_draft_names_the_fields_a_team_has_and_points_to_the_starter() {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    for (draft, path, word) in [
        (json!({"schema":"team/1"}), "/schema", "schema"),
        (json!({"template":"team/1"}), "/team", "team"),
        (
            json!({"template":"team/1","team":{"schema":"bc.team/1","purpose":"x","mode":"once","inputs":[],"nodes":[],"outputs":[],"colour":"red"}}),
            "/team/colour",
            "colour",
        ),
    ] {
        let r = x.raw("team.plan", json!({"draft":draft}));
        assert_eq!(
            (r["status"].clone(), r["error"]["code"].clone()),
            (json!("rejected"), json!("UNSUPPORTED_DRAFT")),
            "{r}"
        );
        let e = &r["error"];
        assert_eq!(e["path"], path, "{e}");
        let allowed = e["detail"]["allowed"].as_array().unwrap();
        assert!(
            !allowed.is_empty() && e["detail"]["required"].is_array(),
            "{e}"
        );
        let message = e["message"].as_str().unwrap();
        assert!(
            message.contains(word)
                && allowed
                    .iter()
                    .all(|f| message.contains(f.as_str().unwrap())),
            "{message}"
        );
        assert!(
            e["remedy"]
                .as_str()
                .unwrap()
                .contains("team.plan with no draft"),
            "{e}"
        );
        assert_eq!(e["next"], json!({"op":"team.plan","args":{}}));
        assert_eq!(r["next"][0], e["next"]);
    }
    // The error's next works as written and gives the starter.
    let r = x.raw("team.plan", json!({}));
    assert_eq!(r["status"], "ok", "{r}");
    assert!(r["result"]["starter"]["team"].is_object());
}
