//! Exhaustive coverage for the optional members of a synthetic 14-case suite.
//! A always participates in the targeted repair. B is always deliberately omitted.
use botcore::compat::compare;
use serde_json::{Value, json};

fn build() -> (Value, Value, Value) {
    let ids: Vec<_> = ('A'..='N').map(|ch| ch.to_string()).collect();
    let mut cases = Vec::new();
    let mut inputs = Vec::new();
    let mut results = Vec::new();
    for id in &ids {
        let mut row = json!({"id":id,"rule":{"version":"clock-v1","event":"Bell","source":"Custodian","measure":"notes","comparison":"exactly","target":1},"cutoff":4,"reports":[]});
        inputs.push(row.clone());
        row["expected"] = json!({"verdict":"WAIT","visibleIds":[]});
        cases.push(row);
        results.push(json!({"id":id,"verdict":"WAIT","visibleIds":[]}));
    }
    let suite =
        json!({"schema":"ss.replay.vectors/1","lineage":"clock","cases":cases,"freeIds":ids});
    let good = json!({"schema":"ss.replay.results/1","inputs":inputs,"results":results});
    let mut first = good.clone();
    first["results"][0]["verdict"] = json!("YES");
    let history = compare(&suite, &[first], true, &Value::Null, &[]).unwrap()["report"].clone();
    assert_eq!(history["status"], 1);
    (suite, good, history)
}

#[test]
fn every_targeted_repair_keeps_omitted_history() {
    let (suite, good, old) = build();
    let mut failed = good.clone();
    failed["results"][0]["verdict"] = json!("NO");
    for mask in 0..4096u32 {
        let mut next = good.clone();
        for i in (1..14).rev() {
            if i == 1 || mask & (1 << (i - 2)) == 0 {
                for tag in ["inputs", "results"] {
                    next[tag].as_array_mut().unwrap().remove(i);
                }
            }
        }
        let expected = next["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["id"].clone())
            .collect::<Vec<_>>();
        let compared = compare(&suite, &[next], true, &old, &[]).unwrap();
        let fix = &compared["report"];
        assert_eq!(fix["status"], 2);
        assert_eq!(fix["missing"][0], "B");
        assert_eq!(fix["history"][1], old["history"][1]);
        assert_eq!(fix["history"].as_array().unwrap().len(), 14);
        assert_eq!(fix["historyUpdates"], json!(expected));
        assert_eq!(fix["rows"][0]["change"], "fixed");
        assert!(
            compared["retest"]["cases"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v.get("expected").is_none())
        );
        let regression = compare(&suite, std::slice::from_ref(&failed), true, fix, &[]).unwrap();
        assert_eq!(regression["report"]["rows"][0]["change"], "regressed");
        assert_eq!(regression["report"]["rows"][1]["change"], "unchanged");
    }
    println!("4096 targeted verified repairs and 4096 subsequent regressions");
}

#[test]
fn structural_failures_block_otherwise_verified_members() {
    let (suite, good, old) = build();
    for version in [3, 4, 5] {
        let mut prior = old.clone();
        prior["version"] = json!(format!("1.0.0-rc.{version}"));
        for defect in 0..8 {
            let mut next = good.clone();
            let mut other = vec![];
            match defect {
                0 => next["results"][1]["verdict"] = json!("MAYBE"),
                1 => next["results"][1]["id"] = json!("Unknown"),
                2 => next["results"][1]["visibleIds"] = json!(["r", "r"]),
                3 => next["results"][1]["id"] = json!("C"),
                4 => next["inputs"][1]["cutoff"] = json!(2),
                5 => next["inputs"][1]["rule"]["measure"] = json!("volume"),
                6 => other.push(json!({"schema":"invalid"})),
                _ => other.push(json!({"schema":"ss.replay.results/1","results":[]})),
            }
            other.push(next);
            let got = compare(&suite, &other, true, &prior, &[]).unwrap();
            let r = &got["report"];
            assert_eq!(r["status"], 2);
            assert_eq!(r["history"], old["history"]);
            assert_eq!(r["historyUpdates"], json!([]));
            assert_eq!(r["rows"][0]["change"], "unrecorded");
        }
    }
    println!("24 rejected structural batches, no verified history changes");
}
