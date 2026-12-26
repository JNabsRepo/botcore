//! Historical decisions can share an immutable evidence prefix. Materialising
//! an earlier answer must match the compact sink and immutable lake copy.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::fs;
#[test]
fn every_projection_reconstructs_the_exact_acknowledged_evidence() {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x.until6();
    for i in 0..41 {
        let record = json!({"schema":"bc.observation/1","source":"Festival","source_record":format!("proof-{i}"),"source_rev":"1","event":"NorthPier-Day1","measure":"acts","unit":"acts","status":"final","published":5,"received":7,"value":10,"provenance":"fictional"});
        let receipt = x.call(
            "input.submit",
            json!({"source":"inbox","delivery":format!("arrival-{i}"),"record":record}),
        );
        assert_eq!(receipt["disposition"], "accepted");
    }
    x.advance(7);
    x.deliver("D");
    x.advance(8);
    x.deliver("E");
    x.deliver("H");
    x.advance(9);
    x.stop();
    let mut records = Vec::new();
    for key in (b'A'..=b'H')
        .map(|c| (c as char).to_string())
        .chain((0..41).map(|i| format!("proof-{i}")))
    {
        records.push(x.call("record.get", json!({"record":key}))["value"].clone());
    }
    records.sort_by_key(|row| row["seq"].as_u64().unwrap());
    let rows = x.call("output.list", json!({"state":"acknowledged"}));
    for (m, verdict) in [(7, "YES"), (8, "REVIEW"), (9, "YES")] {
        let id = format!("d-{m}");
        let r = rows["effects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["decision"] == id)
            .unwrap();
        let bytes = fs::read(
            x.root
                .join("projects/P/journal")
                .join(format!("{}.json", r["key"].as_str().unwrap())),
        )
        .unwrap();
        let mut expected: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(expected["verdict"], verdict);
        assert_eq!(botcore::hash(&bytes), r["payload_digest"]);
        assert!(expected.get("_basis").is_none());
        let prefix: Vec<_> = records
            .iter()
            .filter(|v| v["seq"].as_u64().unwrap() < r["seq"].as_u64().unwrap())
            .collect();
        let root = prefix.iter().fold(String::new(), |prev, row| {
            botcore::digest(&json!([prev, row]))
        });
        assert_eq!(
            expected["_prefix"],
            json!({"count":prefix.len(),"root":root})
        );
        assert!(bytes.len() < 1024);
        expected.as_object_mut().unwrap().remove("_prefix");
        let visible = prefix
            .iter()
            .filter(|v| v["event"] == "NorthPier-Day1")
            .map(|v| &v["ref_id"])
            .collect::<Vec<_>>();
        let used: Vec<_> = visible
            .iter()
            .copied()
            .filter(|id| *id != "A" && *id != "B" && (m < 9 || *id != "D"))
            .collect();
        let values = used
            .iter()
            .map(|id| if *id == "D" { 11 } else { 10 })
            .collect::<Vec<_>>();
        for field in ["visible", "used", "values", "excluded"] {
            assert!(expected.get(field).is_none());
        }
        expected["visible"] = json!(visible);
        expected["used"] = json!(used);
        expected["values"] = json!(values);
        expected["excluded"] = json!({"A":"source","B":"measure"});
        if m == 9 {
            expected["excluded"]["D"] = json!("replaced");
        }
        let d = x.call("decision.explain", json!({"decision":id}));
        assert_eq!(d["minimal"], expected);
        assert_eq!(
            x.call("record.get", json!({"record":id}))["value"],
            expected
        );
        assert_eq!(
            x.call(
                "evidence.query",
                json!({"event":"NorthPier-Day1","boundary":{"minute":m}})
            )["decision"],
            expected
        );
    }
    let before = x.call("decision.explain", json!({"decision":"d-7"}));
    let snapshot = x.call("snapshot.create", json!({"purpose":"practice"}));
    let s = &snapshot["snapshot"];
    x.call("snapshot.verify", json!({"snapshot":s,"depth":"semantic"}));
    x.apply("project.fork", json!({"snapshot":s,"dest":"copy"}));
    x.project = "copy".into();
    assert_eq!(
        x.call("decision.explain", json!({"decision":"d-7"})),
        before
    );
}
