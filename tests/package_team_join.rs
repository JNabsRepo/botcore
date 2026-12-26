//! Packages joined to teams in the stock host, through the `botcore` program
//! and JSON only (W05 handback 02, PROOFS.md "what must exist first"): a
//! package installed with `package.preview` and `package.apply` is a node of
//! a `team/1` draft beside a host sink; `team.plan` compiles it through the
//! package-binding catalogue, `team.run` runs it and every node leaves a
//! receipt. Then the separate answers: a config default filled (R21), a
//! licensed release whose right is gone (`RIGHT_MISSING`) and a withdrawn
//! binding (`COMPONENT_WITHDRAWN`, R5), each restored. Synthetic data, no
//! sleeps, no network.
mod common;
mod pkg;
use common::Session;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use std::fs;

const P: &str = "author-one-synthetic";
const KEY_ID: &str = "author-one-synthetic-0011223344556677";

/// A data package: a level reading in, a nullable `bc.type/summary-1` out
/// (null when the reading is within the limit, ruling R18). The limit is a
/// config field with a default (ruling R21).
fn level_alert(version: &str, access: &str) -> Vec<u8> {
    let level = json!({"schema":"bc.type-schema/1","id":format!("{P}.type/level-1"),
        "shape":{"kind":"object","fields":{"value":{"kind":"integer","min":-100000,"max":100000},"at":{"kind":"time"}}}});
    let policy = json!({"schema":"bc.type-schema/1","id":format!("{P}.type/alert-policy-1"),
        "shape":{"kind":"object","fields":{"limit":{"kind":"integer","min":-100000,"max":100000,"default":30,
            "description":"Readings above this value raise an alert."}}}});
    let rules = json!({"schema":"bc.rules/1","rules":[
        {"id":"late","when":[{"left":"$.inputs.reading.at","op":"gt","right":"$.effective_at"}],
         "status":"incomplete","outputs":{"summary":null},
         "reasons":[{"code":"after-time","message":"The reading was taken after the time asked about."}],
         "unknowns":[{"fact":"reading.at","why":"taken after the time asked about","resolve":"a reading taken by then"}]},
        {"id":"above","when":[{"left":"$.inputs.reading.value","op":"gt","right":"$.config.limit"}],
         "status":"ok","outputs":{"summary":{"text":"The reading is above the limit.","key":"level-above"}},
         "reasons":[{"code":"above-limit","message":"The reading is above the limit."}]}],
        "otherwise":{"status":"ok","outputs":{"summary":null},
         "reasons":[{"code":"within-limit","message":"The reading is within the limit, so there is nothing to send."}]}});
    let call = |value: i64, config: Value| {
        json!({"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","config":config,
               "inputs":{"reading":{"value":value,"at":"2026-10-01T13:00:00.000000Z"}}})
    };
    let cases = json!({"schema":"bc.cases/1","capability":"level-alert","cases":[
        {"id":"above-default","kind":"golden","call":call(31,json!({})),
         "expect":{"status":"ok","outputs":{"summary":{"text":"The reading is above the limit.","key":"level-above"}},"reasons":["above-limit"]}},
        {"id":"within","kind":"golden","call":call(31,json!({"limit":40})),
         "expect":{"status":"ok","outputs":{"summary":null},"reasons":["within-limit"]}},
        {"id":"limit-is-text","kind":"negative","call":call(31,json!({"limit":"40"})),
         "expect":{"refused_by_host":"CONFIG_TYPE"}}]});
    let mut summary = pkg::port("summary", "bc.type/summary-1");
    summary["nullable"] = json!(true);
    let cap = json!({"schema":"bc.capability/2","name":"level-alert","version":"1.0.0",
        "execution":{"kind":"data","part":"rules"},
        "inputs":[pkg::port("reading",&format!("{P}.type/level-1"))],"outputs":[summary],
        "config":{"type":format!("{P}.type/alert-policy-1")},
        "reasons":["above-limit","within-limit","after-time"],"state":{"bytes":0,"migrates_from":[]},
        "permissions":pkg::permissions(),"limits":pkg::limits(),"effects":[]});
    let m = json!({"schema":"bc.package/1","publisher":P,"id":"level-alert","version":version,"edition":1,
        "name":"Level alert","summary":"Raises an alert when a reading is above a limit.",
        "host":{"api":1,"core":{"min":"0.1.0-rc.1","max":"1.0.0"}},"targets":["any"],
        "parts":[{"name":"rules","role":"data","file":"rules.json"},{"name":"cases","role":"test-pack","file":"cases.json"},
                 {"name":"terms","role":"terms","file":"TERMS.md"}],
        "types":[level,policy],"capabilities":[cap],
        "rights":{"access":access,"use":"personal-local","redistribution":false,"terms":"terms"},
        "explanation":{"does":"Compares one reading with a limit and raises an alert above it.","cannot":["Fetch readings"]},
        "evaluation":{"suite":"cases","golden":2,"negative":1},
        "rollback":{"to":"prior-binding","state":"retained"},
        "support":{"route":"local author","boundary":"Synthetic local use only."},"isolation":"inert"});
    pkg::assemble(
        m,
        &[
            ("rules.json", rules.to_string().into_bytes()),
            ("cases.json", cases.to_string().into_bytes()),
            ("TERMS.md", b"Synthetic package for local tests.\n".to_vec()),
        ],
    )
}

fn draft(free_only: bool, limit: Option<i64>) -> Value {
    let config = limit.map_or(json!({}), |l| json!({"limit":l}));
    let mut d = json!({"template":"team/1","project":"Level watch","team":{"schema":"bc.team/1",
        "purpose":"Alert when a reading is above a limit, through an installed package and the host preview sink",
        "mode":"once","inputs":[{"name":"reading","type":format!("{P}.type/level-1")}],
        "nodes":[
            {"id":"check","use":{"package":format!("{P}/level-alert"),"capability":"level-alert","range":{"min":"1.0.0","max":"2.0.0"}},
             "in":{"reading":"input:reading"},"config":config},
            {"id":"preview","use":{"package":"bc-host/project-preview","capability":"project-preview","range":"1.0.0"},
             "in":{"summary":"check.summary"}}],
        "outputs":[{"name":"alert","from":"check.summary"},{"name":"preview","from":"preview.intent","required":false}],
        "effects":["project_preview"],"forbidden":["external_write","payment","telemetry"]}});
    if free_only {
        d["free_only"] = json!(true);
    }
    d
}

fn reading(rev: &str, value: i64) -> Value {
    json!({"schema":"bc.team-input/1","name":"reading","revision":rev,"known_at":"2026-10-01T13:00:00.000000Z",
           "corrects":null,"value":{"value":value,"at":"2026-10-01T13:00:00.000000Z"}})
}

/// A practice home with a `team/1` project and both package files tested.
fn team_home(d: Value) -> Session {
    let mut x = Session::new();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let c = x.apply("project.create", json!({"root":"practice-root","draft":d}));
    x.project = c["project"].as_str().unwrap().into();
    pkg::put(
        &x.root,
        "level-alert-1.0.0.bcpkg",
        &level_alert("1.0.0", "free"),
    );
    pkg::put(
        &x.root,
        "level-alert-1.1.0.bcpkg",
        &level_alert("1.1.0", "licensed"),
    );
    for alias in ["level-alert-1.0.0.bcpkg", "level-alert-1.1.0.bcpkg"] {
        let t = x.call("package.test", json!({"source":alias,"target":pkg::TARGET}));
        assert_eq!(t["status"], "passed", "{t}");
    }
    x
}

/// Preview, then apply through a plan; returns the preview.
fn change(x: &mut Session, changes: Value) -> Value {
    let p = x.call("package.preview", json!({"changes":changes}));
    assert_eq!(p["ok"], true, "{p}");
    x.apply("package.apply", json!({"changes":changes,"lock":p["lock"]}));
    p
}

/// A synthetic publisher key pinned by the owner, and an entitlement for
/// edition 1 signed with it, as `bc-kit keygen` and `bc-kit grant` make them.
fn entitle(x: &Session) -> &'static str {
    let key = SigningKey::from_bytes(&[7u8; 32]);
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let dir = x.root.join("publishers");
    fs::create_dir_all(&dir).unwrap();
    let pin = json!({"schema":"bc.publisher-key/1","publisher":P,"public_key":hex(key.verifying_key().as_bytes()),
                     "expires":"2099-01-01T00:00:00.000000Z","revoked":false});
    fs::write(dir.join(KEY_ID), pin.to_string()).unwrap();
    let mut e = json!({"schema":"bc.entitlement/1","package":format!("{P}/level-alert"),"publisher":P,"edition":1,
                       "expires":"2099-01-01T00:00:00.000000Z","key_id":KEY_ID});
    let sig = key.sign(e.to_string().as_bytes());
    e["signature"] = json!(hex(&sig.to_bytes()));
    let dir = x.root.join("entitlements");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("level-alert-edition-1"), e.to_string()).unwrap();
    "level-alert-edition-1"
}

#[test]
fn an_installed_package_runs_as_a_team_node_beside_a_host_sink() {
    let mut x = team_home(draft(false, None));
    // Before the package is installed the team cannot resolve its node.
    let r = x.raw("team.plan", json!({}));
    assert_eq!(r["error"]["code"], "MISSING_DEPENDENCY", "{r}");
    assert_eq!(r["error"]["path"], "/team/nodes/check/use", "{r}");
    // The current project still needs its package. Its refusal links to
    // a separate working, free starter, never an invalid active graph.
    let step = &r["next"][0];
    assert!(step.get("project").is_none());
    let project = std::mem::take(&mut x.project);
    let starter = x.call(step["op"].as_str().unwrap(), step["args"].clone());
    assert_eq!(starter["starter"]["free_only"], true);
    x.project = project;

    // Install through preview and apply. Preview shows the config policy (R21).
    let p = change(
        &mut x,
        json!([pkg::install("level", "level-alert-1.0.0.bcpkg")]),
    );
    let field = &p["diff"][0]["config"]["level-alert"]["fields"][0];
    assert_eq!(
        (&field["field"], &field["default"]),
        (&json!("limit"), &json!(30)),
        "{p}"
    );
    assert_eq!(
        field["description"],
        "Readings above this value raise an alert."
    );

    // The team compiles through the package-binding catalogue.
    let plan = x.call("team.plan", json!({}));
    assert_eq!(plan["plan"]["order"], json!(["check", "preview"]), "{plan}");
    let pin = &plan["plan"]["nodes"]["check"]["pin"];
    assert_eq!(pin["package"], format!("{P}/level-alert"));
    assert_eq!(
        (&pin["version"], &pin["kind"], &pin["free"]),
        (&json!("1.0.0"), &json!("data"), &json!(true))
    );
    let list = x.call("package.list", json!({}));
    assert_eq!(
        pin["artifact_digest"], list["bindings"]["level"]["manifest"],
        "the plan pins the bound release"
    );
    assert!(
        pin["type_digests"]["reading"].is_string() && pin["type_digests"]["summary"].is_string(),
        "{pin}"
    );

    // The node's config is {}: the host fills limit 30, so 31 raises an alert.
    let run = x.call("team.run", json!({"inputs":[reading("in-1", 31)]}));
    assert_eq!(run["status"], "complete", "{run}");
    assert_eq!(run["receipts"], 2);
    assert_eq!(
        run["outputs"]["alert"]["value"],
        json!({"text":"The reading is above the limit.","key":"level-above"}),
        "{run}"
    );
    assert_eq!(
        run["outputs"]["preview"]["value"]["kind"],
        "project_preview"
    );
    assert_eq!(run["effects"].as_array().unwrap().len(), 1, "{run}");
    let receipts = x.call("team.inspect", json!({"run":run["run"],"part":"receipts"}));
    let receipts = receipts["receipts"].as_array().unwrap();
    assert_eq!(
        receipts
            .iter()
            .map(|r| r["node"].clone())
            .collect::<Vec<_>>(),
        vec![json!("check"), json!("preview")]
    );
    assert!(
        receipts
            .iter()
            .all(|r| r["outcome"] == "called" && r["content_digest"].is_string()),
        "{receipts:?}"
    );
    let check = x.call("team.inspect", json!({"run":run["run"],"node":"check"}));
    assert_eq!(
        check["receipts"][0]["values"]["summary"]["text"], "The reading is above the limit.",
        "{check}"
    );

    // Within the limit: the package answers a null summary and the sink sends nothing (R18).
    let quiet = x.call("team.run", json!({"inputs":[reading("in-2", 12)]}));
    assert_eq!(quiet["status"], "complete", "{quiet}");
    assert_eq!(quiet["outputs"]["alert"]["value"], Value::Null, "{quiet}");
    assert_eq!(quiet["effects"], json!([]), "{quiet}");

    // An explicit config value is used as given: 31 is within a limit of 40.
    let forty = x.call(
        "team.run",
        json!({"draft":draft(false, Some(40)),"mode":"shadow","inputs":[reading("in-3", 31)]}),
    );
    assert_eq!(forty["outputs"]["alert"]["value"], Value::Null, "{forty}");
    assert_eq!(forty["hypothetical"], true);

    // A replay of the first run calls the package again and reproduces it.
    let rep = x.call("team.run", json!({"of":run["run"],"mode":"replay"}));
    assert_eq!(rep["reproduced"], true, "{rep}");
    assert_eq!(rep["outputs_digest"], run["outputs_digest"]);
}

#[test]
fn rights_and_withdrawal_are_separate_answers_for_a_team() {
    let mut x = team_home(draft(false, None));
    let ent = entitle(&x);
    let mut install = pkg::install("level", "level-alert-1.1.0.bcpkg");
    install["entitlement"] = json!(ent);
    change(&mut x, json!([install]));
    let plan = x.call("team.plan", json!({}));
    assert_eq!(plan["plan"]["nodes"]["check"]["pin"]["version"], "1.1.0");
    assert_eq!(plan["plan"]["nodes"]["check"]["pin"]["free"], false);
    let run = x.call("team.run", json!({"inputs":[reading("in-1", 31)]}));
    assert_eq!(run["status"], "complete", "{run}");

    // A free-only team refuses the licensed release even while it is entitled.
    let free = x.raw("team.plan", json!({"draft":draft(true, None)}));
    assert_eq!(free["error"]["code"], "FREE_ONLY", "{free}");

    // The right is gone (the owner's entitlement file was removed): no new plan or run.
    let file = x.root.join("entitlements").join(ent);
    let kept = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    let r = x.raw("team.plan", json!({}));
    assert_eq!(r["error"]["code"], "RIGHT_MISSING", "{r}");
    assert_eq!(r["error"]["path"], "/team/nodes/check/use", "{r}");
    let r = x.raw("team.run", json!({"inputs":[reading("in-2", 31)]}));
    assert_eq!(r["error"]["code"], "RIGHT_MISSING", "{r}");
    // Earlier runs and receipts stay readable.
    let old = x.call("team.inspect", json!({"run":run["run"],"part":"receipts"}));
    assert_eq!(old["receipts"].as_array().unwrap().len(), 2);
    fs::write(&file, kept).unwrap();
    assert_eq!(
        x.call("team.plan", json!({}))["plan"]["nodes"]["check"]["pin"]["version"],
        "1.1.0"
    );

    // Withdrawn through package.apply (R5): the binding and history stay, no new plan or run.
    change(
        &mut x,
        json!([{"action":"withdraw","name":"level","reason":"Withdrawn by its publisher."}]),
    );
    let list = x.call("package.list", json!({}));
    assert_eq!(
        list["bindings"]["level"]["withdrawn"],
        json!({"reason":"Withdrawn by its publisher."})
    );
    let r = x.raw("team.plan", json!({}));
    assert_eq!(r["error"]["code"], "COMPONENT_WITHDRAWN", "{r}");
    let r = x.raw("team.run", json!({"inputs":[reading("in-3", 31)]}));
    assert_eq!(r["error"]["code"], "COMPONENT_WITHDRAWN", "{r}");
    let old = x.call("team.inspect", json!({"run":run["run"]}));
    assert_eq!(
        old["run"]["status"], "complete",
        "the earlier run is still readable"
    );
    // Restored, the same team plans and runs again.
    change(&mut x, json!([{"action":"restore","name":"level"}]));
    let again = x.call("team.run", json!({"inputs":[reading("in-4", 31)]}));
    assert_eq!(again["status"], "complete", "{again}");
    assert_eq!(
        again["outputs"]["alert"]["value"]["text"],
        "The reading is above the limit."
    );
}

#[test]
fn portable_team_preserves_receipts_but_needs_a_new_package_approval() {
    let mut x = team_home(draft(true, None));
    let p = change(
        &mut x,
        json!([pkg::install("level", "level-alert-1.0.0.bcpkg")]),
    );
    let run = x.call("team.run", json!({"inputs":[reading("in-1", 31)]}));
    let source = x.call("package.list", json!({}));
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}));
    x.apply(
        "project.export",
        json!({"snapshot":snap["snapshot"],"dest":"portable","purpose":"practice"}),
    );
    x.project.clear();
    let copy = x.apply(
        "project.import",
        json!({"source":"portable","dest":"away","bindings":[]}),
    );
    assert!(
        copy["blocked"]
            .as_array()
            .unwrap()
            .contains(&json!("PACKAGE_REVIEW_REQUIRED"))
    );
    assert_eq!(copy["report"]["package_lock"], p["lock"]);
    let locks = &copy["report"]["package_pins"];
    assert_eq!(
        locks["level"]["download"],
        source["bindings"]["level"]["download"]
    );
    assert!(locks["level"].get("permissions").is_none());
    x.project = "away".into();
    assert_eq!(x.call("package.list", json!({}))["bindings"], json!({}));
    assert_eq!(
        x.raw("team.plan", json!({}))["error"]["code"],
        "MISSING_DEPENDENCY"
    );
    let old = x.call("team.inspect", json!({"run":run["run"]}));
    assert_eq!(old["run"]["outputs_digest"], run["outputs_digest"]);
}
