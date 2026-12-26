//! Independently written from the public source monitor author kit and synthetic inputs.
//! Local, fictional, same-user evaluation only. No licence or redistribution rights implied.
//! Stable rustc 1.91.1, Linux x86_64, supplied author.rs and serde_json 1.0.145.
//! rustc --edition=2024 -L dependency="$DEPS" --extern serde_json="$JSON" main.rs -o "$OUT"
//! Append --cfg v11 for 1.1.0. Omit it for 1.0.0. Append --test for the unit suite.
//! Expected change in 1.1.0 is the ambiguous alias conflict reason only.
//! The host controls eligibility, approval and scoping. Proposals have no write authority.
mod author;

use serde_json::{Value, json};
use std::collections::BTreeSet;

fn main() {
    author::serve(decide);
}

fn decide(dossier: &Value) -> Value {
    let before = &dossier["baseline"];
    let now = &dossier["current"];
    let contract = dossier["contract_id"].as_str().expect("contract");
    let mut evidence = BTreeSet::new();
    for revision in [before, now].into_iter().filter(|r| !r.is_null()) {
        assert_eq!(revision["contract_id"], contract, "revision scope");
        evidence.insert(revision["evidence_id"].as_str().expect("evidence"));
    }

    let (status, reason) = if before["status"] != "complete" || before["approval_id"].is_null() {
        ("REVIEW", "baseline-needed")
    } else if now.is_null() || now["status"] == "stale" {
        ("WAIT", "source-unavailable")
    } else if now["status"] == "withdrawn" {
        ("REVIEW", "source-withdrawn")
    } else if cfg!(v11) && now["status"] == "ambiguous" && now["alias_conflict"] == true {
        ("REVIEW", "alias-ambiguous")
    } else if before["source_id"].is_null()
        || now["source_id"].is_null()
        || now["status"] == "ambiguous"
    {
        ("REVIEW", "source-ambiguous")
    } else if before["source_id"] == now["source_id"] {
        ("STABLE", "source-same")
    } else {
        ("REVIEW", "source-changed")
    };

    let mut comparisons = BTreeSet::new();
    for link in dossier["comparisons"].as_array().expect("comparisons") {
        assert_eq!(link["contract_id"], contract, "comparison scope");
        if status == "REVIEW" {
            comparisons.insert(link["comparison_id"].as_str().expect("comparison"));
        }
    }

    json!({
        "status": status,
        "reason": reason,
        "comparison_ids": comparisons,
        "evidence_ids": evidence,
        "previous_source": before["source_id"],
        "observed_source": now["source_id"],
        "baseline_revision": before["revision_id"],
        "current_revision": now["revision_id"]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> Value {
        json!({
            "contract_id":"C1",
            "baseline":{"contract_id":"C1","revision_id":"R1","source_id":"Oak",
                "status":"complete","approval_id":"A1","evidence_id":"E9"},
            "current":{"contract_id":"C1","revision_id":"R3","source_id":"Elm",
                "status":"complete","evidence_id":"E2"},
            "comparisons":[{"contract_id":"C1","comparison_id":"P8"},
                {"contract_id":"C1","comparison_id":"P7"},
                {"contract_id":"C1","comparison_id":"P8"}]
        })
    }

    #[test]
    fn changed_cites_both_revisions_and_sorted_distinct_links_reproducibly() {
        let expected = json!({"status":"REVIEW","reason":"source-changed",
            "comparison_ids":["P7","P8"],"evidence_ids":["E2","E9"],
            "previous_source":"Oak","observed_source":"Elm",
            "baseline_revision":"R1","current_revision":"R3"});
        assert_eq!(decide(&pair()), expected);
        assert_eq!(decide(&pair()), expected);
    }

    #[test]
    fn same_source_deduplicates_shared_evidence_and_omits_links() {
        let mut p = pair();
        p["current"]["source_id"] = json!("Oak");
        p["current"]["evidence_id"] = json!("E9");
        let out = decide(&p);
        assert_eq!(out["status"], "STABLE");
        assert_eq!(out["reason"], "source-same");
        assert_eq!(out["comparison_ids"], json!([]));
        assert_eq!(out["evidence_ids"], json!(["E9"]));
    }

    #[test]
    fn incomplete_or_unapproved_baseline_takes_precedence_over_unavailable_source() {
        let mut p = pair();
        p["current"] = Value::Null;
        p["baseline"]["status"] = json!("ambiguous");
        assert_eq!(decide(&p)["reason"], "baseline-needed");
        p["baseline"]["status"] = json!("complete");
        p["baseline"].as_object_mut().unwrap().remove("approval_id");
        assert_eq!(decide(&p)["reason"], "baseline-needed");
        p["baseline"] = Value::Null;
        assert_eq!(
            decide(&p),
            json!({"status":"REVIEW","reason":"baseline-needed",
            "comparison_ids":["P7","P8"],"evidence_ids":[],
            "previous_source":null,"observed_source":null,
            "baseline_revision":null,"current_revision":null})
        );
    }

    #[test]
    fn withdrawn_and_stale_take_precedence_over_missing_identity() {
        let mut p = pair();
        p["current"]["source_id"] = Value::Null;
        p["current"]["status"] = json!("withdrawn");
        assert_eq!(decide(&p)["reason"], "source-withdrawn");
        p["current"]["status"] = json!("stale");
        let out = decide(&p);
        assert_eq!(out["reason"], "source-unavailable");
        assert_eq!(out["status"], "WAIT");
        assert_eq!(out["comparison_ids"], json!([]));
        p["current"] = Value::Null;
        let out = decide(&p);
        assert_eq!(out["reason"], "source-unavailable");
        assert_eq!(out["current_revision"], Value::Null);
        assert_eq!(out["evidence_ids"], json!(["E9"]));
    }

    #[test]
    fn absent_source_or_ambiguous_current_requires_review() {
        for side in ["baseline", "current"] {
            let mut p = pair();
            p[side]["source_id"] = Value::Null;
            let out = decide(&p);
            assert_eq!(out["reason"], "source-ambiguous");
            assert_eq!(out["status"], "REVIEW");
        }
        let mut p = pair();
        p["current"]["status"] = json!("ambiguous");
        assert_eq!(decide(&p)["reason"], "source-ambiguous");
    }

    #[test]
    fn alias_conflict_changes_only_ambiguous_reason_in_v11() {
        let mut p = pair();
        p["current"]["alias_conflict"] = json!(true);
        assert_eq!(decide(&p)["reason"], "source-changed");
        p["current"]["status"] = json!("ambiguous");
        let out = decide(&p);
        assert_eq!(out["status"], "REVIEW");
        #[cfg(v11)]
        assert_eq!(out["reason"], "alias-ambiguous");
        #[cfg(not(v11))]
        assert_eq!(out["reason"], "source-ambiguous");
    }

    #[test]
    #[should_panic(expected = "comparison scope")]
    fn rejects_cross_contract_comparison() {
        let mut p = pair();
        p["comparisons"][0]["contract_id"] = json!("C9");
        decide(&p);
    }
}
