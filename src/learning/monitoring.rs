//! A bounded sequence of synthetic windows. Block identity is independent of
//! request keys, the chosen fault, and the resulting decisions.
use super::*;

const UNITS: u64 = 50;
const MAX_BLOCKS: u64 = 10_000 / UNITS;

pub(super) fn group(block: u64, stratum: u64, index: u64) -> String {
    if block == 1 {
        format!("A-block-{stratum}-{index:03}")
    } else {
        format!("A-block-{block}-{stratum}-{index:03}")
    }
}

fn request(a: &V) -> R<(&str, u64)> {
    if a.get("labels").is_some() {
        return Err("LEAKAGE".into());
    }
    let arg = &a["predictions"];
    if let Some(trial) = arg.as_str() {
        return Ok((trial, 1));
    }
    if !fields(arg, "trial block") {
        return Err("INVALID_TRIAL".into());
    }
    let block = n(&arg["block"]);
    if !(1..=MAX_BLOCKS).contains(&block) {
        return Err("INVALID_RANGE".into());
    }
    Ok((named(&arg["trial"])?, block))
}

fn assess_window(s: &V, trial: &str, block: u64) -> R {
    let (plan, mut pred, _) = fixture_at("A", "block", block, true, false)?;
    let (groups, excluded) = freeze(&plan)?;
    if groups.as_object().ok_or("INTEGRITY")?.len() as u64 != UNITS || excluded != json!([]) {
        return Err("ELIGIBILITY_CHANGED".into());
    }
    evidence::require_fresh(s, &plan)?;
    let inventory = evidence::inventory(&plan, &excluded)?;
    // Inject synthetic classifier faults before sealing, never after joining.
    match trial {
        "critical-miss" => pred[group(block, 0, 1)]["candidate"]["decision"] = json!("STABLE"),
        "excess-latency" | "slow-p95" => {
            for p in pred.as_object_mut().ok_or("INTEGRITY")?.values_mut() {
                // The 150 ms scenario also misses critical changes. The
                // 60 ms scenario isolates relative p95 with all pairs timely.
                p["candidate"]["ms"] = json!(if trial == "slow-p95" { 60 } else { 150 });
            }
        }
        "higher-error" => {
            for i in 8..=10 {
                pred[group(block, 0, i)]["candidate"]["decision"] = json!("REVIEW");
            }
        }
        "normal" | "drift" => {}
        _ => return Err("INVALID_TRIAL".into()),
    }
    let seal = attest(&pred)?;
    let mut labels = fixture_at("A", "block", block, false, true)?.2;
    if trial == "drift" {
        for stratum in 0..=1 {
            labels[group(block, stratum, 1)] = json!({"status":"missing"});
        }
    }
    let mut result = evidence::Freeze {
        plan: &plan,
        groups: &groups,
        inventory: &inventory,
        predictions: &pred,
        prediction_seal: &seal,
        labels: &labels,
    }
    .score("block", true)?;
    result["exclusions"] = excluded;
    Ok(result)
}

pub(super) fn monitor(s: &mut V, id: &str, a: &V) -> R {
    let (trial, block) = request(a)?;
    let key = block.to_string();
    let history = &s["learning"]["monitors"][id];
    let slot = s["learning"]["slot"].clone();
    let prior = &history[&key];
    if !prior.is_null() {
        if prior["trial"] != trial {
            return Err("TEST_REUSE".into());
        }
        return Ok(
            json!({"study":id,"report":prior["report"],"review":prior["review"],
            "transition":prior["transition"],"binding":slot}),
        );
    }
    if slot["stage"] != "full" || slot["study"] != id || slot["held"] != false {
        return Err("REVIEW_REQUIRED".into());
    }
    let count = history.as_object().map_or(0, |m| m.len() as u64);
    if block != count + 1 {
        return Err("INVALID_SEQUENCE".into());
    }
    if count == 0 && slot.get("bad").is_some() {
        // Old practice slots did not retain a disjoint block history.
        return Err("REVIEW_REQUIRED".into());
    }
    let mut result = assess_window(s, trial, block)?;
    let harmful = result["reject"]
        .as_array()
        .ok_or("INTEGRITY")?
        .iter()
        .any(|r| r == "critical-miss")
        || result["added_misses"].as_array().ok_or("INTEGRITY")?.len() >= 2;
    let complete = result["totals"]["labelled"] == UNITS && result["paired"] == UNITS;
    let totals = &result["totals"];
    let p95 = n(&totals["candidate"]["latency_ms"]["p95"]);
    let bad = n(&totals["candidate"]["errors"]) > n(&totals["baseline"]["errors"])
        || p95 > n(&result["plan"]["budget_ms"])
        || 4 * p95 > 5 * n(&totals["baseline"]["latency_ms"]["p95"]);
    let previous = n(&slot["bad"]);
    let streak = match (complete, bad) {
        (false, _) => previous,
        (true, true) => previous + 1,
        (true, false) => 0,
    };
    let revert = harmful || streak >= 2 || n(&slot["expires"]) <= millis();
    let drift = !complete
        || result["hold"]
            .as_array()
            .ok_or("INTEGRITY")?
            .iter()
            .any(|v| v == "stratum-support" || v == "coverage" || v == "unresolved-critical");
    result["monitor"] = json!({"block":block,"trial":trial,"complete":complete,
        "streak":streak,"harmful":harmful,"reference":slot["report"],
        "previous":history[count.to_string()]["report"]});
    let out = report(s, id, result)?;
    let mut review = V::Null;
    let mut transition = V::Null;
    if revert || drift {
        review = json!(enqueue(s, "practice-routing", "monitoring", trial, true));
        s["learning"]["slot"]["held"] = json!(true);
        if revert
            && slot["rollback"] == true
            && !s["effects"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.values())
                .any(|e| e["state"] != "acknowledged")
        {
            let old =
                json!({"stage":"reverted","owner":"title","binding":"title","scope":"simulated"});
            transition = json!(save(
                s,
                "rollback",
                json!({"from":slot,"to":old,"reason":trial,"report":out["report"],"review":review,"effective":n(&s["seq"])+1})
            ));
            s["learning"]["slot"] = old;
        }
    } else {
        s["learning"]["slot"]["bad"] = json!(streak)
    }
    s["learning"]["monitors"][id][key] = json!({"trial":trial,"report":out["report"],
        "review":review,"transition":transition});
    Ok(
        json!({"study":id,"report":out["report"],"review":review,"transition":transition,
        "binding":s["learning"]["slot"]}),
    )
}
