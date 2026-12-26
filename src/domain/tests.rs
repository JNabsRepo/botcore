use super::*;

fn base() -> Value {
    let mut s = project("P", draft(&json!({"template":"two-events/1"})).unwrap());
    s["run"] = json!("unit");
    s["clock"] = json!("practice");
    s
}
fn ingest(s: &mut Value, x: Value) {
    let id = st(&x["source_record"]).to_owned();
    s["seq"] = json!(num(&s["seq"]) + 1);
    let raw = digest(&x);
    assert_eq!(capture(s, &id, x, &raw).unwrap()["disposition"], "accepted");
}
fn call(s: &mut Value, m: u64) -> Value {
    s["seq"] = json!(num(&s["seq"]) + 1);
    decide(s, m).unwrap();
    s["decisions"][format!("d-{m}")].clone()
}

#[test]
fn out_of_order_and_supersession_respect_both_historical_gates() {
    let mut s = base();
    for c in ["F", "C", "D", "E", "G", "B", "A", "H"] {
        ingest(&mut s, scenario(c).unwrap());
    }
    for i in 0..35 {
        let mut x = scenario("C").unwrap();
        x["source_record"] = json!(format!("a{i}"));
        ingest(&mut s, x);
    }
    for (m, v) in [(1, "WAIT"), (6, "YES"), (8, "REVIEW"), (9, "YES")] {
        let row = call(&mut s, m);
        let d = full_decision(&s, &row).unwrap();
        assert_eq!(d["verdict"], v);
        assert!(d.get("_prefix").is_none());
        if m == 6 {
            assert_eq!(row["_prefix"]["count"], 43);
            assert_eq!(d["visible"].as_array().unwrap().len(), 38);
            assert!(!d["visible"].as_array().unwrap().contains(&json!("D")));
        }
        if m == 8 {
            assert_eq!(d["excluded"]["D"], Value::Null);
            assert!(!d["visible"].as_array().unwrap().contains(&json!("E")));
        }
        if m == 9 {
            assert_eq!(d["excluded"]["D"], "replaced");
        }
        assert_eq!(
            s["decisions"][format!("field-{m}")]["verdict"],
            if m < 9 { "WAIT" } else { "NO" }
        );
    }
    let mut altered = s["decisions"]["d-6"].clone();
    altered["verdict"] = json!("NO");
    assert_eq!(full_decision(&s, &altered).unwrap_err(), "INTEGRITY");
    s["observations"][0]["raw_hash"] = json!("different");
    assert_eq!(
        full_decision(&s, &s["decisions"]["d-6"]).unwrap_err(),
        "INTEGRITY"
    );
}

#[test]
fn bounded_incremental_and_regenerated_summaries_match_and_rc1_basis_stays_readable() {
    let mut s = base();
    for m in 1..=128 {
        let mut x = scenario("C").unwrap();
        x["source_record"] = json!(format!("r{m}"));
        x["received"] = json!(m);
        x["published"] = json!(1);
        ingest(&mut s, x);
        if m == 65 {
            s.as_object_mut().unwrap().remove("decision_tally");
            s.as_object_mut().unwrap().remove("observation_root");
        }
        let row = call(&mut s, m);
        assert_eq!(row["verdict"], "YES");
        assert_eq!(row.get("_prefix").is_some(), m > 32);
        assert!(s["decision_tally"].to_string().len() < 512);
        if m > 32 {
            assert!(row.to_string().len() < 1024);
        }
    }
    let row = &s["decisions"]["d-65"];
    let d = full_decision(&s, row).unwrap();
    assert_eq!(d["used"].as_array().unwrap().len(), 65);
    let mut old = row.clone();
    old.as_object_mut().unwrap().remove("_prefix");
    old["_basis"] = json!({"count":65,"digest":digest(&d)});
    assert_eq!(full_decision(&s, &old).unwrap(), d);
    old["_basis"]["digest"] = json!("changed");
    assert_eq!(full_decision(&s, &old).unwrap_err(), "INTEGRITY");
}

#[test]
fn name_collision_never_selects_a_practice_rule_or_observation() {
    let mut def = authoring::discovery()["draft"].clone();
    def["watch"]["event"] = json!(FIELD);
    let mut s = project("P", draft(&def).unwrap());
    let mut x = authoring::discovery()["input_submit"]["record"].clone();
    x["event"] = json!(FIELD);
    x["source_record"] = json!("d-9");
    x["received"] = json!(9);
    ingest(&mut s, x);
    let d = call(&mut s, 9);
    assert_eq!(d["verdict"], "YES");
    assert_eq!(d["rule"], "watch-v1");
    assert!(st(&d["used"][0]).starts_with("obs-"));
    assert_eq!(s["effects"].as_object().unwrap().len(), 1);
}
