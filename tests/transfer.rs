mod common;
use common::*;
use serde_json::json;
#[test]
fn closed_snapshot_to_offline_project() {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x.until6();
    x.deliver("D");
    x.advance(8);
    x.stop();
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}))["snapshot"].clone();
    x.call(
        "snapshot.verify",
        json!({"snapshot":snap,"depth":"semantic"}),
    );
    x.apply("backup.create", json!({"snapshot":snap,"dest":"recovery"}));
    x.apply("project.fork", json!({"snapshot":snap,"dest":"copy"}));
    x.project = "copy".into();
    let p = x.call("project.open", json!({}));
    assert_eq!(p["state"], "Stopped");
    assert_eq!(
        x.call("decision.explain", json!({"decision":"d-6"}))["minimal"]["verdict"],
        "YES"
    );
    x.project.clear();
    x.apply(
        "backup.restore",
        json!({"backup":"recovery","dest":"restored","binding":"local"}),
    );
    x.project = "restored".into();
    assert_eq!(
        x.call("decision.explain", json!({"decision":"d-8"}))["minimal"]["verdict"],
        "REVIEW"
    );
}
#[test]
fn edited_d_reopens_and_target_copy_returns_no() {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x.until6();
    x.deliver("D");
    x.advance(8);
    x.stop();
    let snap = x.call("snapshot.create", json!({"purpose":"practice"}))["snapshot"].clone();
    for (dest, path, value, verdict) in [
        ("early", "/reports/3/received", 6, "REVIEW"),
        ("target", "/rule/target", 11, "NO"),
    ] {
        x.project = "P".into();
        x.apply("project.fork", json!({"snapshot":snap,"dest":dest}));
        x.project = dest.into();
        let p = x.call("project.open", json!({}));
        let base = &p["cases"]["festival"]["base_hash"];
        let change=x.apply("case.edit",json!({"case":"festival","change":[{"kind":"replace","path":path,"base_hash":base,"value":value}]}));
        println!("{change}");
        let replay = x.call(
            "replay.run",
            json!({"source":"selected","lock":p["lock"],"boundary":{"minute":6}}),
        );
        assert_eq!(replay["decisions"][0]["verdict"], verdict);
        let compare = x.call(
            "replay.compare",
            json!({"before":"original","after":"selected"}),
        );
        assert_eq!(compare["after"]["result"]["verdict"], verdict, "{compare}");
        assert_eq!(compare["evidence_delta"], dest == "early");
        if dest == "early" {
            let edit = x.call("snapshot.create", json!({"purpose":"practice"}));
            x.apply(
                "project.export",
                json!({"snapshot":edit["snapshot"],"dest":"portable","purpose":"practice"}),
            );
            x.project.clear();
            x.apply(
                "project.import",
                json!({"source":"portable","dest":"away","bindings":[]}),
            );
            x.project = "away".into();
            let v = x.call("project.open", json!({}));
            assert_eq!(v["revision"], "R2");
            let tutor=x.call("tutor.open",json!({"context":"local","case":"festival","mode":"teach","edition":"1","revision":"R2"}));
            assert_eq!(tutor["problem"]["reports"][3]["received"], 6, "{tutor}");
        }
    }
    x.project = "P".into();
    assert_eq!(
        x.call("decision.explain", json!({"decision":"d-6"}))["minimal"]["verdict"],
        "YES"
    );
}
