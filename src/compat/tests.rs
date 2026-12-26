use super::*;
fn example(id: &str) -> Value {
    json!({"id":id,"rule":{"version":"chorus-v1","source":"Council","event":"Finale","measure":"parts","comparison":"exactly","target":3},"reports":[{"id":"R,1","source":"Council","event":"Finale","measure":"parts","value":3,"status":"final","published":1,"received":2},{"id":"R2","source":"Council","event":"Finale","measure":"parts","value":4,"status":"final","published":2,"received":3}],"cutoff":2,"expected":{"verdict":"YES","visibleIds":["R,1"],"reason":"on time"}})
}
fn suite() -> Value {
    json!({"schema":VECTORS,"lineage":"fixture","cases":[example("A"),example("B")],"freeIds":["A","B"]})
}
fn answers(ids: &[&str], good: bool, proof: bool) -> Value {
    let mut d = evaluate(
        &json!({"schema":VECTORS,"cases":ids.iter().map(|id|example(id)).collect::<Vec<_>>()}),
    )
    .unwrap();
    if !good {
        d["results"][0]["verdict"] = json!("NO");
    }
    if !proof {
        d.as_object_mut().unwrap().remove("inputs");
    }
    d
}
fn cmp(files: &[Value], all: bool, prev: &Value) -> Value {
    compare(&suite(), files, all, prev, &[]).unwrap()["report"].clone()
}
#[test]
fn rc5_persist_partial_fix_preserve_b() {
    let fail = answers(&["A", "B"], false, true);
    let only = answers(&["A"], true, true);
    let old = cmp(&[fail.clone()], true, &Value::Null);
    assert_eq!(old["status"], 1);
    let repaired = cmp(&[only.clone()], true, &old);
    assert_eq!(repaired["status"], 2);
    assert_eq!(repaired["missing"], json!(["B"]));
    assert_eq!(repaired["rows"][0]["change"], "fixed");
    assert_eq!(repaired["historyUpdates"], json!(["A"]));
    assert_eq!(repaired["history"][1], old["history"][1]);
    assert_eq!(
        cmp(&[fail.clone()], true, &repaired)["rows"][0]["change"],
        "regressed"
    );
    let mut bad = only.clone();
    bad["inputs"][0]["cutoff"] = json!(1);
    let mut alien = only.clone();
    alien["results"][0]["id"] = json!("C");
    let mut invalid = only.clone();
    invalid["results"][0]["visibleIds"] = json!(["a", "a"]);
    for last in [only.clone(), bad, alien, invalid, json!({})] {
        let rejected = cmp(&[only.clone(), last], true, &old);
        assert_eq!(rejected["status"], 2);
        assert_eq!(rejected["history"], old["history"]);
        assert_eq!(rejected["historyUpdates"], json!([]));
        assert_ne!(rejected["rows"][0]["change"], "fixed");
    }
}
#[test]
fn provisional_proof_is_never_a_fix_across_versions() {
    for revision in [3, 4, 5] {
        let mut prior = Value::Null;
        for (ok, proof, change, status) in [
            (false, true, "new", 1),
            (true, false, "unverified", 0),
            (false, true, "unchanged", 1),
            (true, true, "fixed", 0),
            (false, true, "regressed", 1),
        ] {
            let report = cmp(&[answers(&["A"], ok, proof)], false, &prior);
            assert_eq!(report["rows"][0]["change"], change);
            assert_eq!(report["status"], status);
            if !proof {
                assert!(report["rows"][0]["prior"].is_null());
                assert_eq!(report["history"], prior["history"])
            }
            prior = report;
            prior["version"] = json!(format!("1.0.0-rc.{revision}"));
        }
    }
}
#[test]
fn variant_removes_stale_history_before_carrying() {
    let old = cmp(&[answers(&["A", "B"], false, true)], true, &Value::Null);
    let mut variant = suite();
    variant["cases"][0]["displayCents"] = json!(32);
    let out = compare(&variant, &[answers(&["B"], true, true)], true, &old, &[]).unwrap();
    assert_eq!(arr(&out["report"]["history"]).len(), 1);
    assert_eq!(out["report"]["history"][0]["id"], "B");
}
#[test]
fn personal_review_preserves_literal_punctuation() {
    let proposed = json!({"one":replay::input(&example("one"))});
    let mut row = json!({"id":"mine","source":"one","reviewed":true,"reviewer":"owner","verdict":"YES","reason":"first receipt","visibleIds":["R,1"]});
    let doc = |r: &Value| json!({"schema":"ss.replay.review/1","tests":[r]});
    let p = compare::review(&proposed, &Value::Null, &doc(&row)).unwrap();
    let got = evaluate(&p).unwrap();
    assert_eq!(
        compare(&p, &[got.clone()], true, &Value::Null, &[]).unwrap()["report"]["matched"],
        1
    );
    let bare = json!({"schema":RESULTS,"results":got["results"]});
    assert_eq!(
        compare(&p, &[bare], false, &Value::Null, &[]).unwrap()["report"]["status"],
        2
    );
    row["visibleIds"] = json!(["R", "1"]);
    assert!(compare::review(&proposed, &p, &doc(&row)).is_err());
}
#[test]
fn exact_numbers_and_duplicate_keys() {
    for token in ["1e1", "10.000", "0.1e2", "10e0", "1.00e1"] {
        assert_eq!(wire::parse_exact(token.as_bytes(), true).unwrap(), 10)
    }
    for token in [
        "1e-500",
        "10.000000000000001",
        "9007199254740992",
        "00",
        "1e",
        "1e+-1",
        "-01",
        "0.",
        "[1 1]",
        r#"{"key":1,"k\u0065y":2}"#,
    ] {
        assert!(
            wire::parse_exact(token.as_bytes(), true).is_err(),
            "{token}"
        )
    }
    assert_eq!(wire::parse_exact(b"-0", true).unwrap(), 0);
    assert_eq!(
        wire::parse_exact(b"[1e-500]", false).unwrap(),
        json!([null])
    );
}
#[test]
fn order_visibility_identity_and_clocks() {
    let mut c = example("A");
    let a = replay::single(&c);
    assert_eq!(a["result"]["visibleIds"], json!(["R,1"]));
    assert!(!a.to_string().contains("R2"));
    let first = c["reports"][0].clone();
    c["reports"].as_array_mut().unwrap().push(first.clone());
    assert_eq!(a, replay::single(&c));
    c["reports"][2]["value"] = json!(4);
    assert_eq!(replay::single(&c)["trace"]["reason"], "inconsistent-record");
    c["reports"][2]["source"] = json!("Unofficial");
    assert_eq!(replay::single(&c)["trace"]["rows"][1]["reason"], "source");
    c["reports"][0]["published"] = json!(9);
    assert_eq!(replay::single(&c)["trace"]["rows"][0]["reason"], "clock");
    c["reports"][1]["status"] = json!("broken");
    assert_eq!(replay::single(&c)["result"]["verdict"], "INVALID");
    let x = example("A");
    let two = evaluate(&json!({"schema":VECTORS,"cases":[x,x]})).unwrap();
    assert!(
        arr(&two["results"])
            .iter()
            .all(|r| r["verdict"] == "INVALID")
    );
    let mut y = x.clone();
    y["cutoff"] = json!(3);
    y["rule"]["comparison"] = json!("at-least");
    assert_eq!(replay::single(&y)["trace"]["reason"], "conflicting-finals");
    y = x.clone();
    y["displayCents"] = json!(100);
    assert_eq!(replay::diff(&x, &y).unwrap()["evidence_delta"], false);
}
#[test]
fn offline_edit_reopens_and_challenge_does_not_reveal() {
    let root = Path::new(".");
    let mut s = json!({"offline":true,"rev":1,"revision":"R1","id":"fixture","actor":"student","lock":"base","compat":{"selected":replay::input(&example("A"))}});
    let old = digest(&s["compat"]["selected"]);
    let req = json!({"case":"selected","change":[{"kind":"replace","path":"/reports/1/received","base_hash":old,"value":2}]});
    let out = handle("case.edit", &req, &mut s, root).unwrap();
    assert_eq!(out["revision"], "R2");
    assert_eq!(out["diff"]["first"]["eligible"], json!([false, true]));
    assert!(handle("case.edit", &req, &mut s, root).is_err());
    let args = json!({"source":"selected","boundary":{"minute":2},"lock":"base"});
    assert_eq!(
        handle("replay.run", &args, &mut s, root).unwrap()["decisions"][0]["verdict"],
        "REVIEW"
    );
    let open=handle("tutor.open",&json!({"context":"local","mode":"challenge","case":"selected","revision":"R2","edition":"1"}),&mut s,root).unwrap();
    assert!(!open.to_string().contains("REVIEW"));
    assert!(handle("replay.run", &args, &mut s, root).is_err());
    let mut step = json!({"session":open["session"],"step":open["step"],"action":"reveal"});
    assert!(handle("tutor.step", &step, &mut s, root).is_err());
    step["action"] = json!("attempt");
    step["answer"] = json!("REVIEW because both reports qualify");
    let next = handle("tutor.step", &step, &mut s, root).unwrap();
    assert!(!next.to_string().contains("verdict"));
    step["step"] = next["step"].clone();
    step["action"] = json!("reveal");
    assert_eq!(
        handle("tutor.step", &step, &mut s, root).unwrap()["feedback"]["result"]["verdict"],
        "REVIEW"
    );
}
#[test]
fn rule_pair_mapping_and_task_recovery() {
    let mut x = json!({"choices":{"source":"Panel","event":"Show","period":"Friday","zone":"UTC","unit":"parts","comparison":"exactly","target":4,"cutoff":5}});
    let pair = evaluate(&replay::mapping(&x).unwrap()["preview"]).unwrap();
    assert_eq!(pair["results"][0]["verdict"], "YES");
    assert_eq!(pair["results"][1]["verdict"], "WAIT");
    x["choices"]["comparison"] = json!("above");
    assert!(replay::mapping(&x).is_err());
    // AC-04: "Lost my receipt" may mean evidence or a purchase. Ask which.
    // A purchase under a free budget keeps the neutral contact route first.
    let recover = teach::resolve(
        &Value::Null,
        &json!({"task":"Lost my receipt","budget":"free"}),
    )
    .unwrap();
    assert_eq!(recover["action"], "clarify");
    assert_eq!(
        recover["choices"],
        json!(["evidence-receipt", "purchase-receipt"])
    );
    let purchase = teach::resolve(
        &Value::Null,
        &json!({"task":"Lost my purchase receipt","budget":"free"}),
    )
    .unwrap();
    assert_eq!(purchase["choices"][0], "/contact");
    assert_eq!(purchase["lookup"], false);
    for task in ["replay", "practice", "rule"] {
        for mode in ["teach", "together", "challenge", "check", "delegate"] {
            for depth in ["quick", "detail"] {
                for budget in ["free", "any"] {
                    let q = json!({"task":task,"budget":budget,"depth":depth,"mode":mode});
                    let out = teach::resolve(&Value::Null, &q).unwrap();
                    if mode == "challenge" {
                        assert!(out.get("return_url").is_none());
                        assert!(!out.to_string().contains("http"))
                    } else {
                        assert_eq!(out["context"]["free_only"], budget == "free");
                    }
                }
            }
        }
    }
}
#[test]
fn label_isolation_and_subset_grading() {
    let mut row = json!({"terms":{"cutoff":"2026-01-01T00:05:00Z","outcome":"YES"},"records":[{"received":"2026-01-01T00:05:00Z","value":50},{"received":"2026-01-01T00:05:01Z","value":88}]});
    let choice = exercise::prediction(&row).unwrap();
    row["terms"]["outcome"] = json!("NO");
    assert_eq!(choice, 50);
    assert_eq!(exercise::prediction(&row).unwrap(), choice);
    let key = json!({"schema":"ss.wbl.results.v1","edition":"1.0.5","rows":[{"example_id":"W01-A","state":"WAIT"},{"example_id":"W01-B","state":"YES"}]});
    assert_eq!(
        exercise::grade(&key, &key, Some(&json!(["W01-B"]))).unwrap()["passed"],
        1
    );
    let mut bad = key.clone();
    bad["rows"][0]["state"] = json!(false);
    assert_eq!(
        exercise::grade(&key, &bad, None).unwrap()["rows"][0]["status"],
        "malformed"
    );
    for list in [json!([]), json!(["W12-D"]), json!(["W01-A", "W01-A"])] {
        assert!(exercise::grade(&key, &key, Some(&list)).is_err())
    }
    bad["rows"][0]["example_id"] = json!("W01-B");
    assert!(exercise::grade(&key, &bad, None).is_err());
}
#[test]
fn known_prefix_survives_later_corrections_without_digest_or_tutor_drift() {
    let mut s = json!({"id":"P","actor":"owner","seq":1,"revision":"R1","lock":"base","observations":[
 {"source_record":"C","event":"NorthPier-Day1","measure":"acts","source":"Festival","status":"final","published":3,"received":6,"value":10}]});
    let req = json!({"source":"festival","boundary":{"minute":6},"lock":"base"});
    let tutor =
        json!({"case":"festival","mode":"teach","context":"local","edition":"1","revision":"R1"});
    let root = Path::new(".");
    let early = handle("replay.run", &req, &mut s, root).unwrap();
    let start = handle("tutor.open", &tutor, &mut s, root).unwrap();
    for record in [
        json!({"source_record":"D","event":"NorthPier-Day1","measure":"acts","source":"Festival","status":"final","published":6,"received":8,"value":11}),
        json!({"source_record":"E","event":"NorthPier-Day1","measure":"acts","source":"Festival","status":"final","published":9,"received":9,"value":10,"supersedes":"D"}),
    ] {
        s["observations"].as_array_mut().unwrap().push(record);
        let later = handle("replay.run", &req, &mut s, root).unwrap();
        assert_eq!(early, later);
        assert_eq!(later["decisions"][0]["verdict"], "YES");
        assert_eq!(
            s["records"][txt(&early["run"])]["inputs"][0]["reports"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(start, handle("tutor.open", &tutor, &mut s, root).unwrap());
    }
    assert_eq!(arr(&native(&s, "festival", 6)["reports"]).len(), 3);
}
#[test]
fn structural_error_marks_other_verified_rows_unrecorded() {
    for rev in [3, 4, 5] {
        let mut prior = cmp(&[answers(&["A", "B"], false, true)], true, &Value::Null);
        prior["version"] = json!(format!("1.0.0-rc.{rev}"));
        let report = cmp(
            &[answers(&["A"], true, true), json!({"schema":"bad"})],
            true,
            &prior,
        );
        assert_eq!(report["rows"][0]["change"], "unrecorded");
        assert_eq!(report["historyUpdates"], json!([]));
        assert_eq!(report["history"], prior["history"]);
        let fix = cmp(&[answers(&["A"], true, true)], true, &report);
        assert_eq!(fix["version"], "1.0.0-rc.5");
        assert_eq!(fix["errors"], json!(["Incomplete suite"]));
        assert_eq!(fix["historyUpdates"], json!(["A"]));
        assert_eq!(fix["history"][1], prior["history"][1]);
        assert_eq!(
            cmp(&[answers(&["A"], false, true)], true, &fix)["rows"][0]["change"],
            "regressed"
        );
    }
}

#[test]
fn native_supersession_requires_an_intact_earlier_source_qualified_target() {
    let target = json!({"source_record":"D","event":"NorthPier-Day1","measure":"acts","source":"Festival","status":"final","published":6,"received":8,"value":11});
    let correction = json!({"source_record":"E","event":"NorthPier-Day1","measure":"acts","source":"Festival","status":"final","published":9,"received":9,"value":10,"supersedes":"D"});
    for defect in [
        "missing",
        "ambiguous",
        "source",
        "measure",
        "draft",
        "clock",
        "reversed",
        "self",
        "null",
    ] {
        let mut rows = vec![target.clone(), correction.clone()];
        match defect {
            "missing" => {
                rows.remove(0);
            }
            "ambiguous" => rows.insert(0, target.clone()),
            "source" => rows[0]["source"] = json!("Another"),
            "measure" => rows[0]["measure"] = json!("minutes"),
            "draft" => rows[0]["status"] = json!("draft"),
            "clock" => rows[0]["received"] = json!(10),
            "reversed" => rows.reverse(),
            "self" => rows[1]["supersedes"] = json!("E"),
            "null" => rows[1]["supersedes"] = json!(""),
            _ => unreachable!(),
        }
        let mut s = json!({"revision":"R2","lock":"fixed","observations":rows});
        let c = native(&s, "festival", 9);
        s["compat"]["selected"] = c.clone();
        let id = remember(&mut s, "case", &c);
        for src in ["selected", &id] {
            let request = json!({"source":src,"boundary":{"minute":9},"lock":"fixed"});
            let before = s.clone();
            assert_eq!(
                run(&mut s, &request).unwrap_err(),
                "INVALID_SUPERSESSION",
                "{defect}: {src}"
            );
            assert_eq!(before, s);
        }
    }
}

#[test]
fn watch_playback_is_pinned_to_the_known_historical_decision() {
    let m = 1_796_040_000_000u64;
    let row = json!({"schema":"bc.decision/1","id":format!("d-{m}"),"rule":"watch-v1","lock":"watch-v1","revision":"R1","event":"Opening","seq":14,"minute":m,"verdict":"YES","visible":["one"],"used":["one"]});
    let mut s = json!({"lock":"watch-v1","draft":{"template":"watch/1","rule":{"target":20}},"revision":"R2",
        "definitions":{"R1":{"template":"watch/1","watch":{"event":"Opening"},"rule":{"target":10}}},
        "decisions":{},"observations":[{"source_record":"later","received":m+1}]});
    s["decisions"][format!("d-{m}")] = row.clone();
    let mut q =
        json!({"source":"watch","boundary":{"minute":m,"view":"known","seq":14},"lock":"watch-v1"});
    let out = run(&mut s, &q).unwrap();
    assert_eq!(out["profile"], "frozen-watch");
    assert_eq!(out["decisions"][0], row);
    assert_eq!(
        lookup(&s, &out["run"]).unwrap()["decision_digest"],
        digest(&row)
    );
    q["boundary"]["seq"] = json!(13);
    assert_eq!(run(&mut s, &q).unwrap_err(), "BOUNDARY_MISMATCH");
    q["boundary"]["view"] = json!("full");
    assert_eq!(run(&mut s, &q).unwrap_err(), "INVALID_BOUNDARY");
    assert_eq!(choose(&s, &json!("festival")).unwrap_err(), "UNKNOWN_CASE");
}

#[test]
fn surviving_rc1_anonymous_head_is_adopted_once() {
    let mut s = json!({"seq":6,"records":{},"compat":{}});
    let mut a = suite();
    a.as_object_mut().unwrap().remove("lineage");
    let prior = compare(
        &a,
        &[answers(&["A", "B"], true, true)],
        true,
        &Value::Null,
        &[],
    )
    .unwrap()["report"]
        .clone();
    let id = remember(&mut s, "report", &prior);
    s["compat"]["history"]["suite-"] = json!(id);
    let mut other = a.clone();
    other["cases"] = json!([example("X")]);
    other["freeIds"] = json!(["X"]);
    let req = |suite: &Value, selected: &[&str], correct| json!({"suite":suite,"expected":"embedded","actual":answers(selected,correct,true),"coverage":"full"});
    let x = collection(&mut s, &req(&other, &["X"], true), Path::new(".")).unwrap();
    s["seq"] = json!(7);
    let again = collection(&mut s, &req(&a, &["A", "B"], false), Path::new(".")).unwrap();
    assert_eq!(again["report"]["rows"][0]["change"], "regressed");
    assert_ne!(x["collection"], again["collection"]);
    assert_eq!(lookup(&s, &json!(id)).unwrap(), prior);
    assert_eq!(s["compat"]["collections"].as_object().unwrap().len(), 2);
}
#[test]
fn versions_saved_by_an_earlier_build_get_the_next_numbers() {
    // Two numbered versions, then a rolled-back build saved x and then y
    // (the index is newest first) without numbering them.
    let s = json!({"compat":{
        "log":[{"n":1,"edit":"edit-a"},{"n":2,"edit":"edit-b"}],
        "edits":[{"edit":"edit-y","verdict":"NO","time":"t4","run":"r4"},
                 {"edit":"edit-x","verdict":"YES","time":"t3","run":"r3"},
                 {"edit":"edit-b","n":2},{"edit":"edit-a","n":1}]}});
    let numbered = |s: &Value| {
        version_log(s)
            .iter()
            .map(|e| (e["n"].as_u64().unwrap(), txt(&e["edit"]).to_string()))
            .collect::<Vec<_>>()
    };
    let want = |v: &[(u64, &str)]| {
        v.iter()
            .map(|(n, e)| (*n, e.to_string()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        numbered(&s),
        want(&[(1, "edit-a"), (2, "edit-b"), (3, "edit-x"), (4, "edit-y")])
    );
    assert_eq!(version_log(&s)[3]["verdict"], "NO");
    // A home with no log at all numbers its index oldest first, as before.
    let legacy = json!({"compat":{"edits":[{"edit":"edit-b"},{"edit":"edit-a"}]}});
    assert_eq!(numbered(&legacy), want(&[(1, "edit-a"), (2, "edit-b")]));
    // Nothing to add: the log is returned as it is.
    let s = json!({"compat":{"log":[{"n":1,"edit":"edit-a","case":"c"}],"edits":[{"edit":"edit-a","n":1}]}});
    assert_eq!(version_log(&s), arr(&s["compat"]["log"]).to_vec());
}
