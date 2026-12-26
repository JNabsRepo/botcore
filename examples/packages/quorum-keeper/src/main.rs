//! Worked example for the Bot Core author kit: a licensed capability with
//! state. A club records attendance at each meeting; the capability says
//! whether the meeting had quorum and how many meetings in a row have missed it.
use bc_kit::{Call, Outcome, Record, Result, Time};

fn quorum(call: &Call) -> Result<Outcome> {
    let meeting: Record = call.input("meeting")?;
    let present: i64 = meeting.get("present")?;
    let members: i64 = meeting.get("members")?;
    let held: Time = meeting.get("held_at")?;
    let percent: i64 = call.config("quorum_percent")?; // 50 unless the owner sets it

    // State from this node's previous call: misses in a row and the last meeting seen.
    let prior: Option<Record> = call.prior_state()?;
    let (mut misses, last): (i64, Option<Time>) = match &prior {
        Some(p) => (p.get("misses")?, p.get("last_meeting")?),
        None => (0, None),
    };

    if members == 0 {
        return Ok(Outcome::review()
            .because("no-members", "The roll lists no members, so quorum cannot be judged.")
            .unknown_until("meeting.members", "the roll is empty", "a roll that lists the members"));
    }
    // A meeting older than the last one seen is out of order: do not count it twice.
    if last.as_ref().is_some_and(|l| &held <= l) {
        return Ok(Outcome::review()
            .because("out-of-order", "This meeting is not later than the last one counted.")
            .unknown_until("meeting.held_at", "an earlier or repeated meeting arrived", "a meeting held after the last one counted")
            .state(prior.map(|p| p.value().clone())));
    }
    let met = present * 100 >= percent * members;
    misses = if met { 0 } else { misses + 1 };
    let state = bc_kit::json!({"misses": misses, "last_meeting": held.as_str()});
    // An alert for the owner's team to send through a host sink, from the
    // second miss in a row. The key names the meeting, so the same alert is
    // never sent twice. Nothing to send is null.
    let alert = if misses >= 2 {
        let day = &held.as_str()[..10];
        bc_kit::summary(&format!("Quorum missed {misses} meetings in a row."), Some(&format!("quorum-missed-{day}")))
    } else {
        bc_kit::Value::Null
    };
    Ok(Outcome::ok()
        .output("quorum", met)
        .output("missed_in_a_row", misses)
        .output("alert", alert)
        .because(if met { "quorum-met" } else { "quorum-missed" }, if met { "Enough members were present." } else { "Too few members were present." })
        .state(state))
}

fn main() {
    bc_kit::serve(&[("quorum", quorum)]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bc_kit::json;
    fn call(present: i64, prior: bc_kit::Value) -> Call {
        Call::new(json!({"config":{"quorum_percent":50},"prior_state":prior,
            "inputs":{"meeting":{"present":present,"members":10,"held_at":"2026-11-05T19:00:00.000000Z"}}}), json!({}))
    }
    #[test]
    fn counts_misses_in_a_row_and_resets() {
        let r = quorum(&call(3, json!({"misses":1,"last_meeting":"2026-10-29T19:00:00.000000Z"}))).unwrap().to_result();
        assert_eq!((r["outputs"]["quorum"].clone(), r["outputs"]["missed_in_a_row"].clone()), (json!(false), json!(2)));
        let r = quorum(&call(5, json!({"misses":2,"last_meeting":"2026-10-29T19:00:00.000000Z"}))).unwrap().to_result();
        assert_eq!(r["outputs"]["missed_in_a_row"], 0);
    }
}
