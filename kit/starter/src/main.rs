//! Your capability: one typed Rust function. `bc_kit::serve` reads the host's
//! request frame, calls the function and writes the answer. Nothing else runs.
use bc_kit::{Call, Outcome, Record, Result, Time};

/// Says whether a reading is above the configured limit.
fn check_reading(call: &Call) -> Result<Outcome> {
    // Typed reads. The host has already checked these against package.json.
    let reading: Record = call.input("reading")?;
    let value: i64 = reading.get("value")?;
    let at: Time = reading.get("at")?;
    let limit: i64 = call.config("limit")?;

    // A reading from after the time we answer for was not known then. Say so; never guess.
    // effective_time() is the cutoff when there is one, otherwise the logical time.
    if at > call.effective_time() {
        return Ok(Outcome::incomplete()
            .because("after-cutoff", "The reading was taken after the cutoff.")
            .unknown_until("reading", "taken after the cutoff", "a reading taken at or before the cutoff"));
    }
    Ok(if value > limit {
        Outcome::ok().output("verdict", "above").because("above-limit", "The reading is above the limit.")
    } else {
        Outcome::ok().output("verdict", "at-or-below").because("within-limit", "The reading is at or below the limit.")
    })
}

fn main() {
    // One entry per capability in package.json: (capability name, function).
    bc_kit::serve(&[("{{id}}", check_reading)]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bc_kit::json;

    #[test]
    fn above_the_limit() {
        let call = Call::new(
            json!({"cutoff":"2026-10-01T14:00:00.000000Z","config":{"limit":30},
                   "inputs":{"reading":{"value":31,"at":"2026-10-01T13:00:00.000000Z"}}}),
            json!({}),
        );
        let r = check_reading(&call).unwrap().to_result();
        assert_eq!(r["outputs"]["verdict"], "above");
    }
}
