//! Forecast scoring through the CLI: the `learning` fixture of the completion
//! package's Examples.json, scored in exact integer arithmetic.
//!
//! All labels here are synthetic and fictional. They exercise control flow
//! only and say nothing about real forecasting skill.
mod common;
use common::Session;
use serde_json::{Value, json};

/// The `learning` key of contracts/Examples.json, copied verbatim so the
/// test does not depend on the package path.
const FIXTURE: &str = r#"{
  "unit": "probabilities in basis points",
  "metric": "mean((forecast_bps/10000 - label)^2)",
  "label_policy": "latest adjudicated value known at requested cutoff",
  "cohort": "four distinct fictional events with forecasts locked before any outcomes",
  "baseline": [5000, 5000, 5000, 5000],
  "challenger": [9000, 5000, 5000, 5000],
  "min_independent_events_for_this_fixture": 20,
  "snapshots": [
    {"known_at": "2026-10-04T00:00:00Z", "labels": [1, 1, 0, 0],
     "expected": {"baseline": 0.25, "challenger": 0.19, "promote": false,
                  "reason": "insufficient independent events"}},
    {"known_at": "2026-10-05T00:00:00Z", "labels": [0, 1, 0, 0],
     "correction": "first event superseded by adjudicator",
     "expected": {"baseline": 0.25, "challenger": 0.39, "promote": false,
                  "reason": "insufficient independent events"}}
  ]
}"#;

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).unwrap()
}
/// Core times carry microseconds. The fixture's whole-second UTC times map
/// to the same instant.
fn micros(t: &str) -> String {
    t.replace("Z", ".000000Z")
}
fn decimal(v: &Value) -> String {
    // 0.25 -> "0.25": the fixture writes floats; Core answers exact strings.
    let s = v.to_string();
    s.trim_end_matches('0').to_owned()
}

pub fn register(x: &mut Session, f: &Value) -> Value {
    let events: Vec<Value> = (1..=4)
        .map(|i| json!({"id":format!("e{i}"),"family":format!("f{i}"),"resolves":"2026-10-03T00:00:00.000000Z"}))
        .collect();
    x.call(
        "forecast.run",
        json!({"phase":"register","study":{
            "hypothesis":"The challenger's first-event view improves the Brier score",
            "registered_at":"2026-10-01T00:00:00.000000Z",
            "target":"binary outcome of each fictional event",
            "outcome_source":"fictional adjudicator",
            "label_policy":"latest-adjudicated-at-cutoff",
            "scoring":"brier-bps/1",
            "cohort":f["cohort"],
            "eligibility":"every registered event",
            "arms":{"baseline":{"version":"baseline-1","producer":"method-baseline"},
                    "challenger":{"version":"challenger-1","producer":"method-challenger"}},
            "comparator":"baseline",
            "minimum_effect_bps2":1000000,
            "tolerable_harm_bps2":0,
            "min_independent_families":f["min_independent_events_for_this_fixture"],
            "cost":{"currency":"USD","per_forecast_minor":0},
            "stopping":"fixed-sample",
            "cutoff":"2026-10-02T00:00:00.000000Z",
            "windows":{"evaluation":{"start":"2026-10-02T00:00:00.000000Z","end":"2026-10-06T00:00:00.000000Z"}},
            "events":events
        }}),
    )
}
fn seal(x: &mut Session, study: &Value, arm: &str, values: &Value) -> Value {
    let mut forecasts = json!({});
    for (i, v) in values.as_array().unwrap().iter().enumerate() {
        forecasts[format!("e{}", i + 1)] = v.clone();
    }
    x.call(
        "forecast.run",
        json!({"phase":"seal","study":study,"arm":arm,"forecasts":forecasts,"at":"2026-10-01T12:00:00.000000Z"}),
    )
}
fn label(
    x: &mut Session,
    study: &Value,
    event: usize,
    value: u64,
    at: &str,
    supersedes: Value,
) -> Value {
    let mut l = json!({"study":study,"event":format!("e{event}"),"status":"final","value":value,
        "known_at":micros(at),"source":{"issuer":"fictional-adjudicator","kind":"adjudication","record":format!("adj-{event}-{value}")}});
    if !supersedes.is_null() {
        l["supersedes"] = supersedes;
        l["reason"] = json!("first event superseded by adjudicator");
        l["class"] = json!("data-error");
    }
    x.call("forecast.label", json!({"label":l}))
}
fn score(x: &mut Session, study: &Value, cutoff: &str) -> Value {
    x.call(
        "forecast.run",
        json!({"phase":"score","study":study,"cutoff":micros(cutoff)}),
    )
}
fn check(report: &Value, expected: &Value) {
    let arms = &report["summary"]["arms"];
    assert_eq!(
        arms["baseline"]["brier"]["decimal"],
        decimal(&expected["baseline"]),
        "{report}"
    );
    assert_eq!(
        arms["challenger"]["brier"]["decimal"],
        decimal(&expected["challenger"]),
        "{report}"
    );
    assert_eq!(arms["baseline"]["brier"]["exact"], true);
    assert_eq!(report["summary"]["verdict"]["promote"], expected["promote"]);
    assert_eq!(report["summary"]["verdict"]["reason"], expected["reason"]);
}

#[test]
fn examples_learning_fixture_scores_exactly_and_correction_flips_order_without_promotion() {
    let f = fixture();
    let mut x = Session::new();
    x.setup();
    let reg = register(&mut x, &f);
    let study = reg["study"].clone();
    assert!(reg["digest"].is_string(), "{reg}");
    // Scoring before both arms are sealed is refused.
    let early = x.raw(
        "forecast.run",
        json!({"phase":"score","study":study,"cutoff":"2026-10-04T00:00:00.000000Z"}),
    );
    assert_eq!(early["error"]["code"], "SEAL_REQUIRED", "{early}");
    seal(&mut x, &study, "baseline", &f["baseline"]);
    seal(&mut x, &study, "challenger", &f["challenger"]);

    let first = &f["snapshots"][0];
    let mut label_ids = vec![];
    for (i, v) in first["labels"].as_array().unwrap().iter().enumerate() {
        let r = label(
            &mut x,
            &study,
            i + 1,
            v.as_u64().unwrap(),
            first["known_at"].as_str().unwrap(),
            Value::Null,
        );
        label_ids.push(r["label"].clone());
    }
    let r1 = score(&mut x, &study, first["known_at"].as_str().unwrap());
    println!("SNAPSHOT1 {r1}");
    check(&r1, &first["expected"]);
    assert_eq!(
        r1["summary"]["arms"]["challenger"]["brier"]["fraction"],
        "19/100"
    );
    assert_eq!(r1["summary"]["denominator"]["planned"], 4);
    assert_eq!(r1["summary"]["denominator"]["scored"], 4);
    assert_eq!(r1["summary"]["paired"]["families"], 4);

    // The adjudicator supersedes the first event's label a day later.
    let second = &f["snapshots"][1];
    let corrected = label(
        &mut x,
        &study,
        1,
        0,
        second["known_at"].as_str().unwrap(),
        label_ids[0].clone(),
    );
    assert_eq!(
        corrected["affected"][0]["report"], r1["report"],
        "{corrected}"
    );
    let r2 = score(&mut x, &study, second["known_at"].as_str().unwrap());
    println!("CORRECTION {corrected}");
    println!("SNAPSHOT2 {r2}");
    check(&r2, &second["expected"]);
    assert_eq!(
        r2["summary"]["arms"]["challenger"]["brier"]["fraction"],
        "39/100"
    );
    assert_eq!(r2["summary"]["restates"], r1["report"]);
    assert_eq!(r2["summary"]["impact"]["ordering_changed"], true);

    // The earlier vintage stays explainable: scoring at the first cutoff again
    // reproduces the first report exactly.
    let again = score(&mut x, &study, first["known_at"].as_str().unwrap());
    assert_eq!(again["report"], r1["report"]);
    assert_eq!(again["summary"], r1["summary"]);
}

#[test]
fn a_forecast_sealed_after_an_outcome_is_known_is_refused() {
    let f = fixture();
    let mut x = Session::new();
    x.setup();
    let study = register(&mut x, &f)["study"].clone();
    seal(&mut x, &study, "baseline", &f["baseline"]);
    // Labels cannot be recorded before every registered arm is sealed.
    let l = json!({"study":study,"event":"e1","status":"final","value":1,"known_at":"2026-10-04T00:00:00.000000Z",
        "source":{"issuer":"fictional-adjudicator","kind":"adjudication","record":"adj-1"}});
    let refused = x.raw("forecast.label", json!({"label":l}));
    assert_eq!(refused["error"]["code"], "SEAL_REQUIRED", "{refused}");
    seal(&mut x, &study, "challenger", &f["challenger"]);
    x.call("forecast.label", json!({"label":l}));
    // A second seal for an arm after an outcome exists is look-ahead.
    let late = x.raw(
        "forecast.run",
        json!({"phase":"seal","study":study,"arm":"challenger","forecasts":{"e1":9900,"e2":5000,"e3":5000,"e4":5000},"at":"2026-10-01T12:00:00.000000Z"}),
    );
    assert_eq!(late["error"]["code"], "LOOKAHEAD", "{late}");
}

#[test]
fn a_market_price_is_never_an_outcome_label() {
    let f = fixture();
    let mut x = Session::new();
    x.setup();
    let study = register(&mut x, &f)["study"].clone();
    seal(&mut x, &study, "baseline", &f["baseline"]);
    seal(&mut x, &study, "challenger", &f["challenger"]);
    let l = json!({"study":study,"event":"e1","status":"final","value":1,"known_at":"2026-10-04T00:00:00.000000Z",
        "source":{"issuer":"fictional-venue","kind":"market-price","record":"quote-1"}});
    let refused = x.raw("forecast.label", json!({"label":l}));
    assert_eq!(refused["error"]["code"], "PRICE_NOT_LABEL", "{refused}");
    // A forecasting arm cannot certify its own outcome either.
    let l = json!({"study":study,"event":"e1","status":"final","value":1,"known_at":"2026-10-04T00:00:00.000000Z",
        "source":{"issuer":"method-challenger","kind":"adjudication","record":"self"}});
    let refused = x.raw("forecast.label", json!({"label":l}));
    assert_eq!(
        refused["error"]["code"], "INDEPENDENT_LABEL_REQUIRED",
        "{refused}"
    );
}
