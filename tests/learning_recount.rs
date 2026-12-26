//! Regression recount through the owner CLI. A separate reviewer should
//! independently check these synthetic exercises on the packaged binary.
mod common;
use common::Session;
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn hash(value: &V) -> String {
    format!("{:x}", Sha256::digest(value.to_string().as_bytes()))
}

#[test]
fn every_worked_group_resolves_and_rescores_without_flags() {
    let mut x = Session::new();
    x.setup();
    let mut count = 0;
    let mut final_count = 0;
    for t in ["A", "B", "C"] {
        let reg = x.call(
            "evaluation.run",
            json!({"phase":"register","study":{"trial":t}}),
        );
        let study = &reg["study"];
        let predictions = x.call("evaluation.run", json!({"phase":"predict","study":study}));
        let score = x.call("evaluation.run", json!({"phase":"score","study":study}));
        let summary = &score["summary"];
        let mut rows = vec![];
        let mut groups = json!({});
        let mut pairs = json!({});
        let mut labels = json!({});
        let mut pages = BTreeMap::new();
        let mut counts = [[0usize; 4]; 2]; // TP, FN, FP, TN
        let mut missing = BTreeMap::new();
        let mut fixes = vec![];
        let mut regressions = vec![];
        let mut added_misses = vec![];
        for page in summary["evidence"].as_array().unwrap() {
            let record = x.call("record.get", json!({"record":page}));
            assert_eq!(record["schema"], "bc.evaluation-evidence/1");
            assert_eq!(record["value"]["seq"], summary["frozen_seq"]);
            let chunk = record["value"]["body"].as_array().unwrap();
            assert!((1..=50).contains(&chunk.len()));
            rows.extend_from_slice(chunk);
            for row in chunk {
                assert!(row.get("errors").is_none());
                assert!(row["exclusion"].is_null());
                let op = &row["opportunity"];
                let group = op["group"].as_str().unwrap();
                assert_eq!(
                    row["group_ref"],
                    json!({"kind":"synthetic-group","id":group})
                );
                assert!(pages.insert(group.to_string(), page).is_none());
                count += 1;
                groups[group] = op.clone();
                pairs[group] = row["prediction"].clone();
                labels[group] = row["label"].clone();
                for arm in ["baseline", "candidate"] {
                    assert_eq!(pairs[group][arm]["frame"], hash(&op["features"]));
                }
                let label = &labels[group];
                if label["status"] != "final" {
                    assert!(label["value"].is_null());
                    *missing
                        .entry(label["status"].as_str().unwrap().to_owned())
                        .or_insert(0usize) += 1;
                    continue;
                }
                final_count += 1;
                let target = label["value"].as_bool().unwrap();
                let mut errors = [false; 2];
                for (i, arm) in ["baseline", "candidate"].iter().enumerate() {
                    let p = &pairs[group][*arm];
                    assert!(p["ms"].as_u64().unwrap() <= 100);
                    let yes = match p["decision"].as_str().unwrap() {
                        "REVIEW" => true,
                        "STABLE" => false,
                        _ => panic!("unexpected decision"),
                    };
                    counts[i][2 * usize::from(!target) + usize::from(!yes)] += 1;
                    errors[i] = yes != target;
                }
                if errors == [true, false] {
                    fixes.push(group.to_owned());
                }
                if errors == [false, true] {
                    regressions.push(group.to_owned());
                    if target {
                        added_misses.push(group.to_owned());
                    }
                }
            }
        }
        let n = fixes.len() + regressions.len();
        let mut term = 1u64;
        let mut numerator = term;
        for k in 1..=regressions.len() {
            term = term * (n - k + 1) as u64 / k as u64;
            numerator += term;
        }
        println!(
            "Trial {t} from {} frozen rows, TP/FN/FP/TN {counts:?} missing {missing:?}, fixes {}, regressions {}, sign {}/{}",
            rows.len(),
            fixes.len(),
            regressions.len(),
            numerator,
            1u64 << n
        );
        assert_eq!(hash(&V::Array(rows)), summary["evidence_digest"]);
        assert_eq!(hash(&groups), summary["groups_digest"]);
        assert_eq!(hash(&pairs), predictions["prediction_seal"]["digest"]);
        assert_eq!(hash(&pairs), summary["prediction_seal"]["digest"]);
        assert_eq!(hash(&labels), summary["labels_digest"]);
        assert_eq!(json!(missing), summary["missing"]);
        assert_eq!(json!(fixes), summary["fixes"]);
        assert_eq!(json!(regressions), summary["regressions"]);
        assert_eq!(json!(added_misses), summary["added_misses"]);
        assert_eq!(
            json!({"numerator":numerator.to_string(),"denominator":(1u64<<n).to_string()}),
            summary["sign"]
        );
        for (arm, bins) in ["baseline", "candidate"].iter().zip(counts) {
            let r = &summary["totals"][*arm];
            for (k, value) in ["tp", "fn", "fp", "tn"].iter().zip(bins) {
                assert_eq!(r[*k], value);
            }
            assert_eq!(r["u"], 0);
            assert_eq!(r["errors"], bins[1] + bins[2]);
        }
        // Open the ledger only after counting. Verify the actual label_ref
        // join on every row without using any precomputed error flags.
        for chunk in summary["chunks"].as_array().unwrap() {
            let r = x.call("record.get", json!({"record":chunk}));
            for row in r["value"]["body"].as_array().unwrap() {
                let g = row["group"].as_str().unwrap();
                assert_eq!(pages.remove(g).unwrap(), &row["label_ref"]);
                assert_eq!(row["label"], labels[g]["status"]);
                for arm in ["baseline", "candidate"] {
                    assert_eq!(row[arm], pairs[g][arm]["decision"]);
                }
            }
        }
        assert!(pages.is_empty());
    }
    assert_eq!((count, final_count), (500, 498));
}
