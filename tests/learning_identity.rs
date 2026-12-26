//! Generated practice opportunities exercise preselection without live inputs.
mod common;
use common::Session;
use serde_json::{Value, json};

fn row(i: u64) -> Value {
    let time = format!("2026-01-01T00:{i:02}:00.000000Z");
    json!({
        "group":format!("g{i}"), "family":format!("f{i}"),
        "upstream":format!("u{i}"), "source":"s", "snapshot":format!("d{i}"),
        "risk":"ordinary", "seq":i, "cutoff":time,
        "features":{"prior":"X","current":"X","old_title":"a","title":"b",
                    "mapping":"m1","received":time,"seq":i}
    })
}
fn registration(rows: Vec<Value>) -> Value {
    json!({"phase":"register","study":{
        "hypothesis":"Ignore cosmetic changes","endpoint":"requires-review",
        "baseline":"title","candidate":"canonical","mapping":"m1",
        "reviewer":"owner","strata":["s"],"budget_ms":100,"cpu_limit":1000,
        "bytes_limit":300000,
        "window":{"start":"2026-01-01T00:00:00.000000Z","end":"2026-01-08T00:00:00.000000Z"},
        "opportunities":rows
    }})
}
#[test]
fn later_tuned_alias_excludes_earlier_transitive_family() {
    let mut x = Session::new();
    x.setup();
    let mut alias = row(2);
    alias["family"] = json!("f1");
    let mut tuned = row(3);
    tuned["upstream"] = json!("u2");
    tuned["tuning"] = json!(true);
    let reg = x.call(
        "evaluation.run",
        registration(vec![alias, row(1), tuned, row(4)]),
    );
    println!(
        "Later tuning member, planned {}, exclusions {}",
        reg["planned"], reg["excluded"]
    );
    assert_eq!(reg["planned"], 1);
    assert_eq!(reg["excluded"].as_array().unwrap().len(), 3);
    x.call(
        "evaluation.run",
        json!({"phase":"predict","study":reg["study"]}),
    );
    let report = x.call(
        "evaluation.run",
        json!({"phase":"score","study":reg["study"]}),
    );
    let page = x.call(
        "record.get",
        json!({"record":report["summary"]["evidence"][0]}),
    );
    let evidence = page["value"]["body"].as_array().unwrap();
    assert_eq!(evidence.len(), 4);
    assert_eq!(evidence[1]["exclusion"], "development");
    assert_eq!(evidence[2]["opportunity"]["tuning"], true);
    for r in &evidence[..3] {
        assert!(r["exclusion"].is_string());
        assert!(r["prediction"].is_null() && r["label"].is_null());
    }
    assert_eq!(evidence[3]["opportunity"]["group"], "g4");
    assert!(evidence[3]["exclusion"].is_null());
}
#[test]
fn cannot_rebrand_a_previously_excluded_alias_as_an_independent_test() {
    let mut x = Session::new();
    x.setup();
    let mut alias = row(2);
    alias["family"] = json!("f1");
    let reg = x.call("evaluation.run", registration(vec![alias, row(1)]));
    assert_eq!(reg["planned"], 1);
    let mut other = row(3);
    other["upstream"] = json!("u2");
    let replay = x.raw("evaluation.run", registration(vec![other]));
    println!(
        "Reused excluded alias u2, status {}, error {}",
        replay["status"], replay["error"]["code"]
    );
    assert_eq!(replay["error"]["code"], "TEST_REUSE");
}
