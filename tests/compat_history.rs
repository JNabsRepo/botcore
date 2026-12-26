//! Local comparison persistence across independent CLI invocations.
mod common;
use common::Session;
use serde_json::{Value, json};

fn request(cases: &[&str], answers: &[(&str, &str)], lineage: Option<&str>) -> Value {
    let case = |id: &str| json!({"id":id,"rule":{"version":"clock-v1","event":"Bell","source":"Custodian","measure":"notes","comparison":"exactly","target":1},"cutoff":4,"reports":[]});
    let expected: Vec<_> = cases
        .iter()
        .map(|id| {
            let mut c = case(id);
            c["expected"] = json!({"verdict":"WAIT","visibleIds":[]});
            c
        })
        .collect();
    let inputs: Vec<_> = answers.iter().map(|(id, _)| case(id)).collect();
    let results: Vec<_> = answers
        .iter()
        .map(|(id, v)| json!({"id":id,"verdict":v,"visibleIds":[]}))
        .collect();
    let mut suite = json!({"schema":"ss.replay.vectors/1","cases":expected,"freeIds":cases});
    if let Some(name) = lineage {
        suite["lineage"] = json!(name)
    }
    json!({"suite":suite,"expected":"embedded","actual":{"schema":"ss.replay.results/1","inputs":inputs,"results":results},"coverage":"full"})
}
fn interleaved(labelled: bool) {
    let mut s = Session::new();
    s.setup();
    let mut collections = vec![];
    for (id, v) in [("A", "WAIT"), ("X", "WAIT"), ("A", "YES")] {
        let name = format!("clock-{id}");
        let r = s.call(
            "collection.compare",
            request(&[id], &[(id, v)], labelled.then_some(name.as_str())),
        );
        let report = &r["report"];
        let row = &report["rows"][0];
        println!(
            "labelled={labelled} {id} actual={v} verified={} prior={} change={} status={}",
            row["verified"], row["prior"], row["change"], report["status"]
        );
        assert_eq!(row["verified"], true);
        if v == "YES" {
            assert_eq!(report["status"], 1);
            assert_eq!(row["change"], "regressed");
            assert_eq!(row["prior"]["verdict"], "WAIT");
        } else {
            assert_eq!(report["status"], 0);
            assert_eq!(row["change"], "new");
            assert!(row["prior"].is_null());
        }
        collections.push(r["collection"].clone());
    }
    if collections[0].is_string() {
        assert_eq!(collections[0], collections[2]);
        assert_ne!(collections[0], collections[1]);
    }
}
#[test]
fn interleaved_unlabelled() {
    interleaved(false)
}
#[test]
fn interleaved_labelled() {
    interleaved(true)
}

#[cfg(unix)]
#[test]
fn interrupted_comparison_reply_recovers_only_the_original_repair() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    for second in ["YES", "WAIT"] {
        let mut s = Session::new();
        s.setup();
        let initial = request(&["A", "B"], &[("A", "YES"), ("B", second)], Some("bells"));
        let old = s.call("collection.compare", initial.clone());
        let q = s.req(
            "collection.compare",
            request(&["A", "B"], &[("A", "WAIT")], Some("bells")),
        );
        let mut child = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", &s.root)
            .arg("collection.compare")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        child
            .stdin
            .take()
            .unwrap()
            .write_all(q.to_string().as_bytes())
            .unwrap();
        let lost = child.wait_with_output().unwrap();
        assert_eq!(lost.status.code(), Some(7));
        assert!(String::from_utf8_lossy(&lost.stderr).contains("receipt.get"));
        let found = s.call(
            "receipt.get",
            json!({"operation":"collection.compare","original_key":q["key"]}),
        );
        let report = &found["receipt"]["result"]["report"];
        assert_eq!(report["historyUpdates"], json!(["A"]));
        assert_eq!(report["status"], 2);
        assert_eq!(report["rows"][0]["change"], "fixed");
        assert_eq!(report["history"][1], old["report"]["history"][1]);
        let retry = s.cli(&q);
        assert_eq!(botcore::exit_code(&retry), 2);
        assert_eq!(retry["result"]["report"], *report);
        let mut conflict = q.clone();
        conflict["args"] = initial.clone();
        assert_eq!(s.cli(&conflict)["error"]["code"], "KEY_REUSED");
        let again = s.call("collection.compare", initial);
        assert_eq!(again["report"]["rows"][0]["change"], "regressed");
        assert_eq!(again["report"]["rows"][1]["change"], "unchanged");
        println!(
            "B={second} closed=7 reconciled=2 exact_retry=2 changed_intent=KEY_REUSED A=regressed B=unchanged"
        );
    }
}

#[test]
fn growth_omissions_baseline_change_and_ambiguous_identity() {
    let mut s = Session::new();
    s.setup();
    let first = request(&["A"], &[("A", "WAIT")], None);
    let r = s.call("collection.compare", first.clone());
    let name = r["collection"].as_str().unwrap();
    let mut enlarged = request(&["B", "A"], &[("A", "YES"), ("B", "WAIT")], None);
    enlarged["suite"]["name"] = json!("New display title");
    let g = s.call("collection.compare", enlarged.clone());
    assert_eq!(g["collection"], name);
    assert_eq!(g["report"]["rows"][0]["change"], "new");
    assert_eq!(g["report"]["rows"][1]["change"], "regressed");

    // A structural error cannot record A's verified repair.
    let mut invalid = request(&["A", "B"], &[("A", "WAIT"), ("B", "WAIT")], None);
    invalid["actual"]["results"][1]["verdict"] = json!("BAD");
    let bad = s.raw("collection.compare", invalid);
    assert_eq!(bad["status"], "partial");
    assert_eq!(bad["result"]["report"]["history"], g["report"]["history"]);
    assert_eq!(bad["result"]["report"]["historyUpdates"], json!([]));
    assert_eq!(bad["result"]["report"]["rows"][0]["change"], "unrecorded");

    // Omit B's answer. A full request must signal incomplete coverage,
    // yet commit the verified correction exactly once.
    let q = s.req(
        "collection.compare",
        request(&["A", "B"], &[("A", "WAIT")], None),
    );
    let fix = s.cli(&q);
    assert_eq!(botcore::exit_code(&fix), 2);
    let f = &fix["result"]["report"];
    assert_eq!(f["status"], 2);
    assert_eq!(f["historyUpdates"], json!(["A"]));
    assert_eq!(f["missing"], json!(["B"]));
    assert_eq!(f["history"][1], g["report"]["history"][1]);
    assert_eq!(f["rows"][0]["change"], "fixed");
    let stale = s.cli(&q);
    assert_eq!(stale["result"], fix["result"]);
    // Even when the suite temporarily omits B, a verified B is preserved.
    s.call("collection.compare", first.clone());
    let both = s.call("collection.compare", enlarged.clone());
    assert_eq!(both["report"]["rows"][0]["change"], "unchanged");
    assert_eq!(both["report"]["rows"][1]["change"], "regressed");
    // A replayed old request must not switch the active head.
    assert_eq!(s.cli(&q)["result"], fix["result"]);
    let after = s.call("collection.compare", enlarged.clone());
    assert_eq!(after["report"]["rows"][1]["change"], "unchanged");
    assert_eq!(
        s.call("record.get", json!({"record":r["attempt"]}))["value"],
        r["report"]
    );

    // A's expectation metadata changes, even though only B is supplied.
    let mut changed = request(&["A", "B"], &[("B", "WAIT")], None);
    changed["suite"]["cases"][0]["expected"]["reason"] = json!("Updated review");
    let incomplete = s.raw("collection.compare", changed);
    let history = &incomplete["result"]["report"]["history"];
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(history[0]["id"], "B");
    let new = s.call("collection.compare", first.clone());
    assert_eq!(new["report"]["rows"][0]["change"], "new");
    assert_eq!(new["collection"], name);

    // X already has an unrelated collection. Never merge it on overlap.
    let x = s.call(
        "collection.compare",
        request(&["X"], &[("X", "WAIT")], None),
    );
    assert_ne!(x["collection"], name);
    for ids in [["A", "X"], ["A", "Y"]] {
        let conflict = s.raw("collection.compare", request(&ids, &[("A", "YES")], None));
        assert_eq!(
            conflict["error"]["code"], "AMBIGUOUS_COLLECTION",
            "{conflict}"
        );
    }
    let mut stale = first.clone();
    stale["prior"] = r["attempt"].clone();
    assert_eq!(
        s.raw("collection.compare", stale)["error"]["code"],
        "STALE_PRIOR"
    );
    let mut anchored = request(
        &["A", "B", "X"],
        &[("A", "YES"), ("B", "WAIT"), ("X", "YES")],
        Some(name),
    );
    anchored["prior"] = new["attempt"].clone();
    let joined = s.call("collection.compare", anchored);
    assert_eq!(joined["report"]["rows"][0]["change"], "regressed");
    assert_eq!(joined["report"]["rows"][2]["change"], "new");
    let unaffected = s.call(
        "collection.compare",
        request(
            &["X"],
            &[("X", "YES")],
            Some(x["collection"].as_str().unwrap()),
        ),
    );
    assert_eq!(unaffected["report"]["rows"][0]["change"], "regressed");
}

#[test]
fn labelled_duplicates_are_disjoint_and_profile_changes_retire_old_evidence() {
    let mut s = Session::new();
    s.setup();
    let a = request(&["A"], &[("A", "WAIT")], Some("A-1"));
    let b = request(&["A"], &[("A", "YES")], Some("A-2"));
    let old = s.call("collection.compare", a.clone());
    let mut crossed = b.clone();
    crossed["prior"] = old["attempt"].clone();
    assert_eq!(
        s.raw("collection.compare", crossed)["error"]["code"],
        "STALE_PRIOR"
    );
    let independent = s.call("collection.compare", b);
    assert_eq!(independent["report"]["rows"][0]["change"], "new");
    for v in [
        json!(null),
        json!(12),
        json!(""),
        json!("two ids"),
        json!("a".repeat(129)),
    ] {
        let mut invalid = a.clone();
        invalid["suite"]["lineage"] = v;
        assert_eq!(
            s.raw("collection.compare", invalid)["error"]["code"],
            "INVALID_LINEAGE"
        );
    }
    let mut changed = a.clone();
    changed["suite"]["freeIds"] = json!([]);
    assert_eq!(
        s.call("collection.compare", changed)["report"]["rows"][0]["change"],
        "new"
    );
    assert_eq!(
        s.call("collection.compare", a)["report"]["rows"][0]["change"],
        "new"
    );
}

#[test]
fn supported_legacy_priors_preserve_provisional_and_structural_controls() {
    for rev in [3, 4] {
        let mut s = Session::new();
        s.setup();
        let bad = request(&["A", "B"], &[("A", "YES"), ("B", "WAIT")], Some("bell"));
        let rows:Vec<_>=(0..2).map(|n|json!({"id":bad["suite"]["cases"][n]["id"],"verified":true,"baseline":bad["suite"]["cases"][n],"actual":{"verdict":bad["actual"]["results"][n]["verdict"],"visibleIds":[]}})).collect();
        let prior = json!({"schema":"ss.replay.comparison/1","edition":1,"version":format!("1.0.0-rc.{rev}"),"scope":"free","coverage":"full","history":rows,"rows":rows});
        let mut provisional = request(&["A", "B"], &[("A", "WAIT")], Some("bell"));
        provisional["coverage"] = json!("submitted");
        provisional["actual"]
            .as_object_mut()
            .unwrap()
            .remove("inputs");
        provisional["prior"] = prior.clone();
        let mut malformed = provisional.clone();
        malformed["prior"]["history"][0]["verified"] = json!(false);
        assert_eq!(
            s.raw("collection.compare", malformed)["error"]["code"],
            "INVALID_PRIOR"
        );
        let mut unsupported = provisional.clone();
        unsupported["prior"]["version"] = json!("1.0.0-rc.2");
        assert_eq!(
            s.raw("collection.compare", unsupported)["error"]["code"],
            "UNSUPPORTED_PRIOR"
        );
        let out = s.call("collection.compare", provisional);
        assert_eq!(out["report"]["history"], prior["history"]);
        assert_eq!(out["report"]["historyUpdates"], json!([]));
        assert_eq!(out["report"]["rows"][0]["change"], "unverified");
        assert_eq!(
            s.call("collection.compare", bad.clone())["report"]["rows"][0]["change"],
            "unchanged"
        );
        let mut repair = request(&["A", "B"], &[("A", "WAIT")], Some("bell"));
        repair["coverage"] = json!("submitted");
        let r = s.call("collection.compare", repair);
        assert_eq!(r["report"]["version"], "1.0.0-rc.5");
        assert_eq!(r["report"]["status"], 0);
        assert_eq!(r["report"]["historyUpdates"], json!(["A"]));
        assert_eq!(r["report"]["history"][1], prior["history"][1]);
        assert_eq!(r["report"]["rows"][0]["change"], "fixed");
        assert_eq!(
            s.call("collection.compare", bad)["report"]["rows"][0]["change"],
            "regressed"
        );
    }
}
