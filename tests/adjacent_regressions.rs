//! Related cases for known-time projections, independent edits and external restore.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::fs;

fn through_six() -> Session {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x.until6();
    x
}

fn no_future(v: &Value) {
    if v["status"] == "ok" {
        let data = &v["result"];
        for reference in ["D", "d-8", "field-8"] {
            assert!(
                !data.to_string().contains(&json!(reference).to_string()),
                "{data}"
            );
        }
    } else {
        assert!(
            matches!(
                v["error"]["code"].as_str(),
                Some(
                    "NOT_FOUND"
                        | "INVALID_BOUNDARY"
                        | "BOUNDARY_MISMATCH"
                        | "BOUNDARY_UNAVAILABLE"
                        | "BOUNDARY_REQUIRED"
                        | "STALE_REV"
                )
            ),
            "{v}"
        );
    }
}

#[test]
fn known_view_intersects_time_and_sequence_on_every_lookup() {
    let mut x = through_six();
    let d6 = x.call("decision.explain", json!({"decision":"d-6"}));
    let b = json!({"minute":6,"view":"known","seq":d6["minimal"]["seq"]});
    let mismatch = json!({"minute":8,"view":"known","seq":d6["minimal"]["seq"]});
    x.deliver("D");
    let a = x.advance(8);
    no_future(&x.raw(
        "evidence.query",
        json!({"event":"NorthPier-Day1","boundary":mismatch}),
    ));
    no_future(&x.raw(
        "replay.run",
        json!({"source":"festival","lock":"practice-v1","boundary":mismatch}),
    ));
    let full = x.call(
        "replay.run",
        json!({"source":"festival","lock":"practice-v1","boundary":{"minute":8,"view":"known"}}),
    );
    assert_eq!(full["decisions"][0]["verdict"], "REVIEW");
    for record in [&full["run"], &a["job"]] {
        no_future(&x.raw("record.get", json!({"record":record,"boundary":b})));
    }
    x.stop();
}

#[test]
fn editing_another_event_keeps_festival_in_the_replay_and_tutor() {
    let mut x = through_six();
    x.deliver("D");
    x.advance(8);
    x.stop();
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}));
    x.apply(
        "project.fork",
        json!({"snapshot":snap["snapshot"],"dest":"branch"}),
    );
    x.project = "branch".into();
    for (name, path, value) in [
        ("festival", "/reports/3/received", 6),
        ("weather", "/rule/target", 79),
    ] {
        let p = x.call("project.open", json!({}));
        let c = &p["cases"][name];
        x.apply("case.edit",json!({"case":name,"change":[{"kind":"replace","path":path,"base_hash":c["base_hash"],"value":value}]}));
    }
    let open = x.call("project.open", json!({}));
    assert_eq!(
        open["cases"]["festival"]["input"]["reports"][3]["received"],
        6
    );
    let chk = x.call(
        "replay.run",
        json!({"source":"festival","lock":"practice-v1","boundary":{"minute":6}}),
    );
    assert_eq!(chk["decisions"][0]["verdict"], "REVIEW");
    let t = x.call(
        "tutor.open",
        json!({"context":"local","case":"festival","mode":"teach","edition":"1","revision":"R3"}),
    );
    assert_eq!(t["problem"]["reports"][3]["received"], 6);
}

#[test]
fn clean_owner_restore_requires_current_clearance_and_unchanged_rights() {
    let mut x = through_six();
    x.stop();
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}));
    x.apply(
        "project.export",
        json!({"snapshot":snap["snapshot"],"dest":"archive","purpose":"practice"}),
    );
    let mut y = Session::new();
    y.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    fs::rename(x.root.join("files/archive"), y.root.join("files/archive")).unwrap();
    let q = y.plan(
        "project.import",
        json!({"source":"archive","dest":"away","bindings":[]}),
    );
    assert_eq!(y.cli(&q)["error"]["code"], "UNTRUSTED_SIGNER");
    let signer = snap["signer"].as_str().unwrap();
    fs::create_dir_all(y.root.join(".data/trust")).unwrap();
    fs::copy(
        x.root.join(".data/public"),
        y.root.join(".data/trust").join(signer),
    )
    .unwrap();
    assert_eq!(
        y.cli(&q)["error"]["code"],
        "CURRENT_WITHDRAWAL_CHECK_REQUIRED"
    );
    let v = json!({"snapshot":snap["snapshot"],"depth":"semantic"});
    let check = x.call("snapshot.verify", v.clone());
    let current = y.root.join(".data/current").join(signer);
    fs::create_dir_all(&current).unwrap();
    fs::write(
        current.join(snap["manifest"].as_str().unwrap()),
        check["withdrawal_check"].to_string(),
    )
    .unwrap();
    let reply = y.cli(&q);
    assert_eq!(reply["status"], "ok", "{reply}");
    y.project = "away".into();
    assert_eq!(
        y.call("decision.explain", json!({"decision":"d-6"}))["minimal"]["verdict"],
        "YES"
    );
    x.apply(
        "rights.record",
        json!({"target":"Festival","grant":{"local":true,"transfer":false},"reason":"withdrawn"}),
    );
    let after = x.raw("snapshot.verify", v);
    assert!(after["result"]["withdrawal_check"].is_null(), "{after}");
}
