mod common;
#[test]
fn imported_invalid_report_is_never_eligible() {
    let mut s = Session::new();
    s.setup();
    let mut c = sample("bad");
    c["reports"][1]["received"] = json!(-1);
    std::fs::create_dir_all(s.root.join("files")).unwrap();
    std::fs::write(
        s.root.join("files/batch.json"),
        json!({"schema":"ss.replay.vectors/1","cases":[c]}).to_string(),
    )
    .unwrap();
    let stored = s.apply(
        "legacy.import",
        json!({"source":"batch.json","dest":"review"}),
    );
    let d = s.call(
        "replay.run",
        json!({"source":stored["revision"],"boundary":{"view":"known"},"lock":"practice-v1"}),
    );
    assert_eq!(d["decisions"][0]["reason"], "report");
    let got =
        botcore::compat::evaluate(&json!({"schema":"ss.replay.vectors/1","cases":[c]})).unwrap();
    let test = s.call(
        "case.test",
        json!({"case":c,"expected":{"verdict":"INVALID","visibleIds":[]},"actual":got}),
    );
    assert_eq!(test["verified"], true);
}
use common::Session;
use serde_json::{Value, json};
fn sample(id: &str) -> Value {
    json!({"id":id,"rule":{"source":"Gazette","event":"Fair","measure":"books","version":"fair-v1","comparison":"at-least","target":47},"cutoff":6,"reports":[{"source":"Gazette","id":"A","event":"Fair","measure":"books","value":47,"status":"final","published":1,"received":6},{"source":"Gazette","id":"X","event":"Fair","measure":"books","value":46,"status":"final","published":1,"received":7}]})
}
fn run(s: &mut Session, c: &Value, b: Value) -> Value {
    s.call("replay.run",json!({"source":{"schema":"ss.replay.vectors/1","cases":[c,sample("neighbor")]},"boundary":b,"lock":"practice-v1"}))
}
#[test]
fn validate_import_before_selecting_a_prefix() {
    let mut s = Session::new();
    s.setup();
    for t in [
        json!(-1),
        json!("7"),
        json!(4294967296u64),
        json!(null),
        json!(true),
        json!({}),
    ] {
        let mut c = sample("bad");
        let x = &mut c["reports"][1];
        if t.is_object() {
            x.as_object_mut().unwrap().remove("received");
        } else {
            x["received"] = t;
        }
        for boundary in [json!({}), json!({"view":"known"})] {
            let result = run(&mut s, &c, boundary);
            let a = &result["decisions"][0];
            assert_eq!(a["verdict"], "INVALID", "{result}");
            assert_eq!(a["reason"], "report");
            assert_eq!(a["visible"], json!([]));
            assert_eq!(a["trace"]["rows"], json!([]));
            assert_eq!(result["decisions"][1]["verdict"], "YES");
        }
        assert_ne!(s.raw("case.add", json!({"case":c}))["status"], "ok");
    }
}
#[test]
fn later_valid_reports_do_not_rekey_known_replay() {
    let mut s = Session::new();
    s.setup();
    let mut c = sample("test");
    let known = json!({"view":"known"});
    let a = run(&mut s, &c, known.clone());
    assert_eq!(a["decisions"][0]["visible"], json!(["A"]));
    c["reports"][1]["value"] = json!(22);
    c["reports"][1]["received"] = json!(99);
    let b = run(&mut s, &c, known.clone());
    assert_eq!(a["run"], b["run"]);
    assert_eq!(a["decisions"], b["decisions"]);
    c["reports"][1]["received"] = json!(6);
    assert_eq!(run(&mut s, &c, known)["decisions"][0]["verdict"], "REVIEW");
}

#[test]
fn fractional_wire_is_rejected_but_legacy_import_isolates_the_case() {
    let mut s = Session::new();
    s.setup();
    let mut c = sample("bad");
    c["reports"][1]["received"] = json!(1.5);
    let batch = json!({"schema":"ss.replay.vectors/1","cases":[c,sample("sibling")]});
    for b in [json!({}), json!({"view":"known"})] {
        assert_eq!(
            s.raw(
                "replay.run",
                json!({"source":batch,"boundary":b,"lock":"practice-v1"})
            )["error"]["code"],
            "MALFORMED"
        );
    }
    std::fs::create_dir_all(s.root.join("files")).unwrap();
    std::fs::write(s.root.join("files/decimal.json"), batch.to_string()).unwrap();
    let stored = s.apply(
        "legacy.import",
        json!({"source":"decimal.json","dest":"review"}),
    );
    let d = s.call(
        "replay.run",
        json!({"source":stored["revision"],"boundary":{"view":"known"},"lock":"practice-v1"}),
    );
    assert_eq!(d["decisions"][0]["reason"], "report");
    assert_eq!(d["decisions"][1]["verdict"], "YES");
}
