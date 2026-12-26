//! Fictional notices only. A later revision published before its predecessor
//! reached this desk merits a chronology check. Clock values are supplied by Core.
mod author;
use serde_json::{Value as V, json};
use std::collections::BTreeSet;

fn classify(base: &V, tip: &V) -> (&'static str, &'static str) {
    let unknown = ("WAIT", "order-unknown");
    if !base["approval_id"].is_string() || base["status"] != "complete" || tip["status"] != "complete" {
        return unknown;
    }
    // The host validates normalized UTC timestamps to six fractional digits.
    let (Some(posted), Some(received)) = (tip["published_at"].as_str(), base["received_at"].as_str()) else {
        return unknown;
    };
    if posted < received {
        return ("REVIEW", "crossed-notices");
    }
    #[cfg(feature = "eligibility")]
    {
        let Some(eligible) = base["eligible_at"].as_str() else { return unknown };
        if posted < eligible {
            return ("REVIEW", "pending-approval");
        }
    }
    ("STABLE", "in-order")
}

fn decide(d: &V) -> V {
    let (base, tip) = (&d["baseline"], &d["current"]);
    let (status, reason) = classify(base, tip);
    let evidence: BTreeSet<_> = [base, tip].into_iter()
        .filter_map(|v| v["evidence_id"].as_str()).collect();
    let mut affected = BTreeSet::new();
    if status == "REVIEW" {
        for link in d["comparisons"].as_array().expect("links") {
            assert_eq!(link["contract_id"], d["contract_id"]);
            affected.insert(link["comparison_id"].as_str().expect("comparison"));
        }
    }
    json!({"status":status,"reason":reason,"comparison_ids":affected,"evidence_ids":evidence,
        "previous_source":base["source_id"],"observed_source":tip["source_id"],
        "baseline_revision":base["revision_id"],"current_revision":tip["revision_id"]})
}

fn main() {
    author::serve_named("notice-overlap", decide);
}

#[test]
fn strictly_earlier_only() {
    let base = json!({"approval_id":"approved","status":"complete","received_at":"2026-01-01T00:01:00.000000Z",
        "eligible_at":"2026-01-01T00:02:00.000000Z"});
    let mut tip = json!({"status":"complete"});
    assert_eq!(classify(&base,&tip).0, "WAIT");
    tip["published_at"] = base["received_at"].clone();
    assert_eq!(classify(&base,&tip).1, if cfg!(feature="eligibility") {"pending-approval"} else {"in-order"});
    tip["published_at"] = base["eligible_at"].clone();
    assert_eq!(classify(&base,&tip).0, "STABLE");
    tip["published_at"] = json!("2026-01-01T00:00:59.999999Z");
    assert_eq!(classify(&base,&tip).0, "REVIEW");
    for disposition in ["ambiguous","stale","withdrawn"] {
        tip["status"] = json!(disposition);
        assert_eq!(classify(&base,&tip).0, "WAIT");
    }
}
