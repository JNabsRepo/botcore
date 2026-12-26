//! Cross-publisher type ownership checked through the stock program. The kit
//! walkthrough independently builds a package using the same contract.
mod common;
mod pkg;
use common::Session;
use serde_json::{Value, json};

const OWNER: &str = "author-one-synthetic/deadline-diff";
const ID: &str = "author-one-synthetic.type/diff-1";
const POLICY: &str = "author-one-synthetic.type/policy-1";

fn provider(version: &str, edition: u8, changed: bool) -> Value {
    let (mut m, _) = pkg::deadline_package(version);
    m["edition"] = json!(edition);
    let field = json!({"kind":"boolean","default":changed,"description":"Include equal dates."});
    m["types"].as_array_mut().unwrap().push(json!({"schema":"bc.type-schema/1","id":POLICY,"shape":{"kind":"object","fields":{"equal":field}}}));
    m["capabilities"][0]["config"] = json!({"type":POLICY});
    m
}

fn consumer(producer: &Value) -> Value {
    let (mut m, _) = pkg::hour_package("1.0.0");
    m["dependencies"] =
        json!([{"package":OWNER,"range":{"min":"1.0.0","max":"2.0.0"},"optional":false}]);
    m["imports"] = json!(producer["types"].as_array().unwrap().iter().skip(1).map(|t| {
        json!({"package":OWNER,"edition":producer["edition"],"digest":pkg::digest(t),"definition":t})
    }).collect::<Vec<_>>());
    m["capabilities"][0]["config"] = json!({"type":POLICY});
    m["capabilities"][0]["inputs"].as_array_mut().unwrap().push(
        json!({"port":"delta","type":ID,"required":false,"time_domain":"utc","purpose":"review"}),
    );
    m
}
fn test(x: &mut Session, alias: &str) {
    let r = x.call("package.test", json!({"source":alias,"target":pkg::TARGET}));
    assert_eq!(r["status"], "passed", "{r}");
}
fn change(x: &mut Session, changes: Value) {
    let p = x.call("package.preview", json!({"changes":changes}));
    assert_eq!(p["ok"], true, "{p}");
    x.apply("package.apply", json!({"changes":changes,"lock":p["lock"]}));
}
fn preview(x: &mut Session, action: Value) -> Value {
    x.call("package.preview", json!({"changes":[action]}))
}
fn refused(p: &Value, code: &str) {
    assert_eq!(p["ok"], false, "{p}");
    assert!(
        p["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["code"] == code),
        "{p}"
    );
}

#[test]
fn dependency_must_vouch_for_a_port_and_a_config() {
    let mut x = Session::new();
    let d = json!({"template":"team/1","project":"Dates","team":{"schema":"bc.team/1",
        "purpose":"Compare two dates and verify the event time","mode":"once",
        "inputs":[{"name":"dates","type":"author-one-synthetic.type/deadlines-1"},{"name":"event","type":"author-two-synthetic.type/event-1"}],
        "nodes":[{"id":"dates","use":{"package":OWNER,"capability":"deadline-diff","range":"1.0.0"},"in":{"deadlines":"input:dates"}},
                 {"id":"label","use":{"package":"author-two-synthetic/hour-label","capability":"hour-label","range":"1.0.0"},"in":{"event":"input:event","delta":"dates.diff"}}],
        "outputs":[{"name":"label","from":"label.label"}],"effects":[],"forbidden":["payment","telemetry","external_write"]}});
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    x.project = x.apply("project.create", json!({"root":"practice-root","draft":d}))["project"]
        .as_str()
        .unwrap()
        .to_owned();
    let m = provider("1.0.0", 1, false);
    let c = consumer(&m);
    let f = pkg::deadline_package("1.0.0").1;
    let g = pkg::hour_package("1.0.0").1;
    pkg::put(&x.root, "producer", &pkg::assemble(m.clone(), &f));
    pkg::put(&x.root, "consumer", &pkg::assemble(c.clone(), &g));
    let add = pkg::install("second", "consumer");
    refused(&preview(&mut x, add.clone()), "MISSING_DEPENDENCY");
    assert_eq!(
        x.raw(
            "package.test",
            json!({"source":"consumer","target":pkg::TARGET})
        )["error"]["code"],
        "MISSING_DEPENDENCY"
    );
    test(&mut x, "producer");
    change(&mut x, json!([pkg::install("first", "producer")]));
    // An imported declaration cannot claim ownership of a shape the dependency never exported.
    let mut forged = c.clone();
    forged["imports"][1]["definition"]["shape"]["fields"]["equal"]["default"] = json!(true);
    forged["imports"][1]["digest"] = json!(pkg::digest(&forged["imports"][1]["definition"]));
    pkg::put(&x.root, "forged", &pkg::assemble(forged, &g));
    assert_eq!(
        x.raw(
            "package.test",
            json!({"source":"forged","target":pkg::TARGET})
        )["error"]["code"],
        "TYPE_DIGEST_MISMATCH"
    );
    let mut orphan = c.clone();
    orphan["dependencies"] = json!([]);
    pkg::put(&x.root, "orphan", &pkg::assemble(orphan, &g));
    assert_eq!(
        x.raw("package.inspect", json!({"source":"orphan"}))["error"]["code"],
        "MISSING_DEPENDENCY"
    );
    let mut paid = c.clone();
    paid["rights"]["access"] = json!("licensed");
    pkg::put(&x.root, "paid", &pkg::assemble(paid, &g));
    test(&mut x, "paid");
    refused(
        &preview(&mut x, pkg::install("second", "paid")),
        "ENTITLEMENT_REQUIRED",
    );
    test(&mut x, "consumer");
    change(&mut x, json!([add]));
    let list = x.call("package.list", json!({}));
    for name in ["first", "second"] {
        for (i, ty) in [ID, POLICY].iter().enumerate() {
            assert_eq!(
                list["bindings"][name]["types"][*ty], c["imports"][i]["digest"],
                "{list}"
            );
        }
    }
    let plan = x.call("team.plan", json!({}));
    let item = plan["catalogue"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["package"] == "author-two-synthetic/hour-label")
        .expect("installed capability in discovery");
    assert_eq!(item["config"][0]["field"], "equal");
    assert_eq!(item["config"][0]["default"], false);
    let nodes = &plan["plan"]["nodes"];
    assert_eq!(
        nodes["label"]["pin"]["type_digests"]["delta"], c["imports"][0]["digest"],
        "{plan}"
    );
    let a = "2026-10-01T16:00:00.000000Z";
    let b = "2026-10-01T17:00:00.000000Z";
    let input = |name: &str, value: Value| json!({"schema":"bc.team-input/1","name":name,"revision":"r1","corrects":null,"value":value,"known_at":"2026-10-01T14:00:00.000000Z"});
    let result=x.call("team.run",json!({"inputs":[input("dates",json!({"a_closes":a,"b_closes":b})),input("event",json!({"at":a,"closes":b}))]}));
    assert_eq!(result["status"], "complete", "{result}");
    assert_eq!(result["receipts"], 2);
    assert_eq!(result["outputs"]["label"]["value"], "counts");
    refused(
        &preview(&mut x, json!({"action":"remove","name":"first"})),
        "MISSING_DEPENDENCY",
    );
    for (name, edition, changed, code) in [
        ("policy", 1, true, "TYPE_DIGEST_MISMATCH"),
        ("edition", 2, false, "EDITION_MISMATCH"),
    ] {
        pkg::put(
            &x.root,
            name,
            &pkg::assemble(provider("1.1.0", edition, changed), &f),
        );
        test(&mut x, name);
        let p = preview(
            &mut x,
            json!({"action":"upgrade","name":"first","source":name,"approve":pkg::approve()}),
        );
        refused(&p, code);
        if changed {
            for alias in ["first", "second"] {
                assert!(
                    p["diff"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|d| d["name"] == alias && d["types_changed"] == json!([POLICY])),
                    "{p}"
                );
            }
        }
    }
    assert_eq!(x.call("package.list", json!({}))["lock"], list["lock"]);
}

#[test]
fn errors_identify_the_input_and_offer_a_free_route() {
    let mut x = Session::new();
    x.setup();
    let (m, f) = pkg::deadline_package("1.0.0");
    pkg::put(&x.root, "source", &pkg::assemble(m, &f));
    test(&mut x, "source");
    let changes = json!([pkg::install("provider", "source")]);
    let p = x.call("package.preview", json!({"changes":changes}));
    let open = x.call("project.open", json!({}));
    let q = json!({"operation":"package.apply","base":open["rev"],"target":"R500","proposed":{"changes":changes,"lock":p["lock"]}});
    let r = x.raw("plan.create", q.clone());
    assert_eq!(r["error"]["field"], "/args/target", "{r}");
    let call = json!({"binding":"provider","capability":"deadline-diff","call":{"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","config":{},"inputs":{}}});
    for code in ["BINDING_REQUIRED", "COMPONENT_WITHDRAWN"] {
        let r = x.raw("package.invoke", call.clone());
        assert_eq!(r["error"]["code"], code, "{r}");
        assert!(
            r["error"]["remedy"].is_string() && r["error"]["free_path"].is_string(),
            "{r}"
        );
        if code == "BINDING_REQUIRED" {
            change(&mut x, changes.clone());
            change(
                &mut x,
                json!([{"action":"withdraw","name":"provider","reason":"Review in progress."}]),
            );
        }
    }
    let list = x.call("package.list", json!({}));
    assert_eq!(list["bindings"]["provider"]["state"], "withdrawn");
    assert_eq!(list["bindings"]["provider"]["enabled"], false);
    let mut q = q;
    q["target"] = x.call("project.open", json!({}))["revision"].clone();
    let r = x.raw("plan.create", q);
    assert_eq!(r["error"]["field"], "/args/base", "{r}");
}
