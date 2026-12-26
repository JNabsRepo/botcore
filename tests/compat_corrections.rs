//! Fork, edit and reopen a practice case with a native correction.
mod common;
use common::Session;
use serde_json::{Value, json};

fn fork() -> Session {
    let mut s = Session::new();
    s.setup();
    s.start("practice");
    s.until6();
    s.deliver("D");
    s.advance(8);
    s.deliver("E");
    s.deliver("H");
    s.advance(9);
    s.stop();
    let snap = s.call("snapshot.create", json!({"purpose":"practice"}))["snapshot"].clone();
    s.apply("project.fork", json!({"snapshot":snap,"dest":"branch"}));
    s.project = "branch".into();
    s
}
fn query(source: &Value, minute: u64) -> Value {
    json!({"source":source,"lock":"practice-v1","boundary":{"minute":minute}})
}
fn edit(s: &mut Session, path: &str, value: u64) -> Value {
    let p = s.call("project.open", json!({}));
    s.apply("case.edit",json!({"case":"festival","change":[{"kind":"replace","path":path,"base_hash":p["cases"]["festival"]["base_hash"],"value":value}]}))
}
#[test]
fn late_correction_survives_both_native_selectors() {
    let mut s = fork();
    let base = s.call("replay.run", query(&json!("festival"), 9));
    assert_eq!(base["decisions"][0]["verdict"], "YES");
    let modified = edit(&mut s, "/reports/3/received", 6);
    for (minute, want) in [(5, "WAIT"), (6, "REVIEW"), (7, "REVIEW"), (8, "REVIEW")] {
        let r = s.call("replay.run", query(&json!("selected"), minute));
        println!(
            "selected minute={minute} verdict={}",
            r["decisions"][0]["verdict"]
        );
        assert_eq!(r["decisions"][0]["verdict"], want);
        assert!(!r.to_string().contains("\"E\""));
    }
    let replies = [json!("selected"), modified["case"].clone()].map(|src| {
        let r = s.raw("replay.run", query(&src, 9));
        println!(
            "minute=9 source={src} verdict={} error={}",
            r["result"]["decisions"][0]["verdict"], r["error"]["code"]
        );
        r
    });
    s.project = "P".into();
    assert_eq!(
        s.call("decision.explain", json!({"decision":"d-9"}))["minimal"]["verdict"],
        "YES"
    );
    for r in &replies {
        let d = &r["result"]["decisions"][0];
        assert_eq!(d["verdict"], "YES", "{r}");
        assert_eq!(d["reason"], "agreed-final");
        assert_eq!(
            d["excluded"],
            json!({"A":"source","B":"measure","D":"replaced"})
        );
        assert_eq!(d["used"], json!(["C", "E"]));
        assert_eq!(d["visible"], json!(["A", "B", "C", "D", "E"]));
        assert_eq!(d["trace"]["rows"][3]["report"]["received"], 6);
        assert_eq!(d["trace"]["rows"][4]["report"]["supersedes"], "D");
    }
    assert_eq!(replies[0]["result"]["run"], replies[1]["result"]["run"]);
}

#[test]
fn owner_and_restricted_views_show_different_deltas() {
    let mut s = fork();
    let early = s.call("replay.run", query(&json!("festival"), 6));
    let original_late = s.call("replay.run", query(&json!("festival"), 9));
    let changed = edit(&mut s, "/reports/3/received", 6);
    let revised = s.call("replay.run", query(&changed["case"], 6));
    let revised_late = s.call("replay.run", query(&changed["case"], 9));
    let filtered = s.call(
        "replay.compare",
        json!({"before":early["run"],"after":revised["run"]}),
    );
    assert_eq!(filtered["mode"], "known-prefix");
    assert_eq!(filtered["first"]["id"], "D");
    assert!(filtered["first"]["before"].is_null());
    assert_eq!(filtered["first"]["after"], 6);
    assert!(!filtered.to_string().contains("\"E\""));
    assert!(!filtered["before"].to_string().contains("\"D\""));
    assert!(!filtered.to_string().contains("\"received\":8"));
    let late = s.call(
        "replay.compare",
        json!({"before":original_late["run"],"after":revised_late["run"]}),
    );
    assert_eq!(late["mode"], "known-prefix");
    assert_eq!(late["first"]["before"], 8);
    assert_eq!(late["first"]["after"], 6);
    assert_eq!(late["after"]["trace"]["rows"][3]["reason"], "replaced");
    let pair = json!({"before":changed["previous"],"after":changed["case"]});
    let scenario = s.call("replay.compare", pair.clone());
    assert_eq!(scenario["mode"], "full-scenario");
    assert_eq!(scenario["changes"].as_array().unwrap().len(), 1);
    assert_eq!(
        scenario["first"],
        json!({"id":"D","field":"received","index":3,"before":8,"after":6,"eligible":[false,true]})
    );
    assert_eq!(scenario["first_effect"]["field"], "eligibility");
    assert_eq!(scenario["first_effect"]["after"]["reason"], "candidate");
    assert_eq!(scenario["before"]["result"]["verdict"], "YES");
    assert_eq!(scenario["after"]["result"]["verdict"], "REVIEW");
    assert_eq!(scenario["after"]["trace"]["reason"], "conflicting-finals");
    s.apply("access.change",json!({"subject":"reader","reason":"compare known inputs","change":{"project":"branch","operations":["replay.compare"]}}));
    s.grant = Some("reader".into());
    let restricted = s.call("replay.compare", pair);
    assert_eq!(restricted["mode"], "known-prefix");
    assert_eq!(restricted["changes"], filtered["changes"]);
    assert!(!restricted.to_string().contains("\"E\""));
    assert!(!restricted["before"].to_string().contains("\"D\""));
}

#[test]
fn selected_rule_controls_late_result_and_export_stays_lossless_or_refused() {
    let mut s = fork();
    let moved = edit(&mut s, "/cutoff", 9);
    let changed = edit(&mut s, "/rule/target", 11);
    for (src, verdict) in [
        (&moved["case"], "YES"),
        (&changed["case"], "NO"),
        (&json!("selected"), "NO"),
    ] {
        let r = s.call("replay.run", query(src, 9));
        let d = &r["decisions"][0];
        assert_eq!(d["verdict"], verdict);
        assert_eq!(d["excluded"]["D"], "replaced");
        let plan = s.plan(
            "legacy.export",
            json!({"revision":src,"dialect":"ss.replay.vectors/1","dest":"flat"}),
        );
        assert_eq!(s.cli(&plan)["error"]["code"], "NATIVE_CORRECTION");
        assert!(!s.root.join("files/flat").exists());
    }
    let diff = s.call(
        "replay.compare",
        json!({"before":moved["case"],"after":changed["case"]}),
    );
    assert_eq!(
        diff["first_effect"],
        json!({"field":"verdict","before":"YES","after":"NO"})
    );
    assert_eq!(diff["evidence_delta"], false);
    let t=s.call("tutor.open",json!({"mode":"check","case":"selected","context":"local","edition":"1","revision":changed["revision"]}));
    let checked = s.call(
        "tutor.step",
        json!({"session":t["session"],"step":t["step"],"action":"check","answer":"NO"}),
    );
    assert_eq!(checked["feedback"]["agrees"], true);
    assert_eq!(
        checked["feedback"]["observation"]["trace"]["rows"][3]["reason"],
        "replaced"
    );
    let p = s.call("project.open", json!({}));
    for (index, received) in [(3, 10), (4, 8)] {
        let reject=s.raw("plan.create",json!({"operation":"case.edit","target":p["revision"],"base":p["rev"],"proposed":{"case":"selected","change":[{"kind":"replace","path":format!("/reports/{index}/received"),"base_hash":p["cases"]["festival"]["base_hash"],"value":received}]}}));
        assert_eq!(reject["error"]["code"], "INVALID_SUPERSESSION", "{reject}");
    }
    assert_eq!(
        s.call("project.open", json!({}))["revision"],
        changed["revision"]
    );
}
