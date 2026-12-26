mod common;
use common::Session;
use serde_json::{Value, json};

#[test]
fn local_free_exit_five_modes_and_mapping() {
    let mut x = Session::new();
    x.setup();
    assert_eq!(
        x.call(
            "project.validate",
            json!({"draft":{"template":"two-events/1","source":{"poll_ms":1000}}})
        )["valid"],
        true
    );
    for mode in ["teach", "together", "delegate", "challenge", "check"] {
        let task = x.call(
            "task.resolve",
            json!({"task":"replay","mode":mode,"depth":"detail","budget":"free"}),
        );
        if mode == "challenge" {
            assert_eq!(task["context"], "local");
            assert!(task["sidecar"].is_null());
        } else {
            let side = x.apply(
                "task.export",
                json!({"context":task["context"],"dest":format!("take-{mode}")}),
            );
            assert_eq!(side["sidecar"]["free_only"], true);
        }
        let open = x.call(
            "tutor.open",
            json!({"mode":mode,"context":"local","revision":"R1","edition":"1","case":"festival"}),
        );
        assert!(open["allowed"].as_array().unwrap().contains(&json!("end")));
        x.call(
            "tutor.step",
            json!({"session":open["session"],"step":open["step"],"action":"end"}),
        );
    }
    let map=x.call("rule.map",json!({"terms":"fiction","choices":{"source":"Panel","event":"Show","period":"Friday","zone":"UTC","unit":"parts","comparison":"exactly","target":4,"cutoff":5},"evidence":["terms-A"]}));
    assert_eq!(map["blockers"], json!(["review-required"]));
    assert_eq!(map["preview"]["cases"].as_array().unwrap().len(), 2);
    let case = json!({"id":"abc","rule":{"version":"show-v1","source":"Festival","event":"Show","measure":"acts","comparison":"exactly","target":3},"cutoff":3,"reports":[]});
    let c = x.call("case.add", json!({"case":case}));
    let r=x.call("case.test",json!({"case":c["case"],"actual":{"schema":"ss.replay.results/1","results":[{"id":"abc","verdict":"WAIT","visibleIds":[]}],"inputs":[case]},"expected":{"verdict":"WAIT","visibleIds":[]}}));
    assert_eq!(r["verified"], true);
    assert_eq!(r["report"]["status"], 0);
}
#[test]
fn synthetic_exercises_cover_missing_conflicts_duplicates_and_cutoff() {
    let mut x = Session::new();
    x.setup();
    let time = "2026-05-05T00:00:00Z";
    let mut sample = json!({"id":"one","source":"Gauge","station":"West","unit":"F","status":"Final","day":"2026-05-05","revision":1,"observed":time,"published":time,"received":time,"value":79});
    let mut tests = vec![];
    for (id, which, expected) in [
        ("missing", 0, "WAIT"),
        ("lower", 1, "NO"),
        ("equal", 2, "YES"),
        ("different", 3, "REVIEW"),
        ("late", 4, "WAIT"),
    ] {
        let mut r = vec![];
        match which {
            0 => {}
            1 => {
                r.push(sample.clone());
                r.push(sample.clone())
            }
            2 => {
                sample["value"] = json!(80);
                r.push(sample.clone())
            }
            3 => {
                r.push(sample.clone());
                sample["id"] = json!("second");
                sample["value"] = json!(78);
                r.push(sample.clone())
            }
            _ => {
                sample["received"] = json!("2026-05-05T00:00:01Z");
                r.push(sample.clone())
            }
        }
        tests.push(json!({"id":id,"records":r,"expected":expected}));
    }
    let v: Value = json!({"edition":"1.0.2","synthetic":true,"rule":{"issuer":"Gauge","station":"West","unit":"F","day":"2026-05-05","cutoff":time,"op":">=","threshold":80},"tests":tests});
    let check = x.call(
        "exercise.check",
        json!({"exercise":v,"inputs":botcore::digest(&v)}),
    );
    assert_eq!(check["counts"]["passed"], 5, "{check}");
}
