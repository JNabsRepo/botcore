//! Words for the evidence card, from messages/card-words.json. The Market
//! Replay page builds its card from the same file, so the terminal and the
//! browser say the same thing about the same answer. The engine decides the
//! answer and each report's disposition; these words only describe them.

use serde_json::Value;
use std::sync::LazyLock;

static WORDS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../messages/card-words.json"))
        .expect("messages/card-words.json is valid JSON")
});

fn st(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn word(path: &[&str]) -> &'static str {
    let mut v: &'static Value = &WORDS;
    for p in path {
        v = &v[*p];
    }
    v.as_str().unwrap_or("")
}

/// Put values into a template's {slots}. A slot with no value stays as it
/// is, so a missing value shows instead of vanishing.
pub fn fill(template: &str, pairs: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (k, v) in pairs {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Prose wrapped at word boundaries to at most `width` characters a line.
/// A word longer than the width (a path or reference) keeps its own line
/// whole, so it can still be copied.
pub fn wrap(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut line = 0;
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let n = word.chars().count();
        if line > 0 && line + 1 + n > width {
            out.push('\n');
            line = 0;
        } else if line > 0 {
            out.push(' ');
            line += 1;
        }
        out += word;
        line += n;
    }
    out
}

/// A reader label for a known event, or the event's own ID. Names are never
/// inferred from an ID.
pub fn label(event: &str) -> String {
    WORDS["labels"][event]
        .as_str()
        .map_or_else(|| event.to_string(), str::to_string)
}

/// A measure that reads as a unit after a number ("10 acts"). Anything else
/// is shown as "measure = value".
pub fn natural(measure: &str) -> bool {
    !measure.is_empty() && measure.bytes().all(|b| b.is_ascii_lowercase())
}
pub fn with_unit(value: &Value, measure: &str) -> String {
    if natural(measure) {
        format!("{value} {measure}")
    } else {
        format!("{measure} = {value}")
    }
}
fn target_with_unit(rule: &Value) -> String {
    let measure = st(&rule["measure"]);
    if natural(measure) {
        format!("{} {measure}", rule["target"])
    } else {
        rule["target"].to_string()
    }
}
pub fn comparison(c: &str) -> String {
    WORDS["comparison"][c].as_str().unwrap_or(c).to_string()
}

/// The question in words, or the field line when the measure isn't a plain
/// unit. The event's label goes on the line above, so it isn't repeated.
pub fn question(rule: &Value, cutoff: u64) -> String {
    let source = st(&rule["source"]).to_string();
    let c = comparison(st(&rule["comparison"]));
    if natural(st(&rule["measure"])) {
        fill(
            word(&["question"]),
            &[
                ("source", source),
                ("comparison", c),
                ("target_with_unit", target_with_unit(rule)),
                ("cutoff", cutoff.to_string()),
            ],
        )
    } else {
        fill(
            word(&["field_line"]),
            &[
                ("source", source),
                ("measure", st(&rule["measure"]).to_string()),
                ("comparison", c),
                ("target", rule["target"].to_string()),
                ("cutoff", cutoff.to_string()),
            ],
        )
    }
}

fn and_list(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Record problems in the trace, in order: (report ID, kind).
fn defects(d: &Value) -> Vec<(String, String)> {
    let mut out = vec![];
    for row in d["trace"]["rows"].as_array().into_iter().flatten() {
        let r = st(&row["reason"]);
        if r == "clock" || r == "reused-id" {
            let item = (st(&row["report"]["id"]).to_string(), r.to_string());
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out
}

fn state(d: &Value) -> &'static str {
    match (st(&d["verdict"]), st(&d["reason"])) {
        ("YES", _) => "YES",
        ("NO", _) => "NO",
        ("WAIT", _) => "WAIT",
        ("REVIEW", "conflicting-finals") => "REVIEW-conflict",
        ("REVIEW", _) => "REVIEW-record",
        _ => "",
    }
}

/// Why the answer came out this way: one of the five reason lines.
pub fn reason(d: &Value, rule: &Value, cutoff: u64) -> String {
    let source = st(&rule["source"]).to_string();
    let measure = st(&rule["measure"]);
    let mut values = d["values"]
        .as_array()
        .map(|v| v.to_vec())
        .unwrap_or_default();
    values.dedup();
    let finals = d["used"].as_array().map_or(0, Vec::len);
    let key = state(d);
    let fact = || {
        let first = values.first().cloned().unwrap_or(Value::Null);
        if finals > 1 {
            fill(
                word(&["final_fact", "many"]),
                &[
                    ("n", finals.to_string()),
                    ("source", source.clone()),
                    ("value_with_unit", with_unit(&first, measure)),
                ],
            )
        } else {
            fill(
                word(&["final_fact", "one"]),
                &[
                    ("source", source.clone()),
                    ("value_with_unit", with_unit(&first, measure)),
                ],
            )
        }
    };
    match key {
        "YES" | "NO" => fill(
            word(&["reason", key]),
            &[
                ("final_fact", fact()),
                ("comparison", comparison(st(&rule["comparison"]))),
                ("target_with_unit", target_with_unit(rule)),
            ],
        ),
        "WAIT" => fill(
            word(&["reason", key]),
            &[("source", source), ("cutoff", cutoff.to_string())],
        ),
        "REVIEW-conflict" => fill(
            word(&["reason", key]),
            &[
                ("source", source),
                (
                    "values_with_units",
                    and_list(
                        &values
                            .iter()
                            .map(|v| with_unit(v, measure))
                            .collect::<Vec<_>>(),
                    ),
                ),
            ],
        ),
        "REVIEW-record" => {
            let lines = defects(d)
                .iter()
                .map(|(id, kind)| fill(word(&["defect", kind]), &[("report_id", id.clone())]))
                .collect::<Vec<_>>();
            fill(word(&["reason", key]), &[("defects", lines.join(" "))])
        }
        _ => st(&d["message"]).to_string(),
    }
}

/// The general "What could change the answer" line for this state.
pub fn change(d: &Value, cutoff: u64) -> String {
    let key = state(d);
    let field = defects(d)
        .first()
        .map(|(_, kind)| word(&["defect_field", kind]).to_string())
        .unwrap_or_else(|| "the record".into());
    if key.is_empty() {
        return st(&d["reversal"]).to_string();
    }
    fill(
        word(&["change", key]),
        &[("cutoff", cutoff.to_string()), ("field", field)],
    )
}

/// One "What could change the answer" sentence for a check that ran on a
/// changed copy: `kind` is final, target or comparison, and `same` says the
/// copy gave the same answer. A REVIEW result adds that a person decides.
pub fn check(kind: &str, same: bool, pairs: &[(&str, String)]) -> String {
    let line = fill(
        word(&["check", kind, if same { "same" } else { "changed" }]),
        pairs,
    );
    if pairs.iter().any(|(k, v)| *k == "answer" && v == "REVIEW") {
        format!("{line} {}", word(&["check", "review"]))
    } else {
        line
    }
}

/// The target with its unit, as the question shows it.
pub fn amount(value: &Value, measure: &str) -> String {
    with_unit(value, measure)
}

/// Every report in its original order, each as its row and the engine's
/// disposition on the next line. With the saved input, late reports and
/// exact copies are listed too; without it, only what the engine read.
pub fn rows(d: &Value, input: Option<&Value>, rule: &Value, cutoff: u64) -> Vec<String> {
    let trace = d["trace"]["rows"].as_array().cloned().unwrap_or_default();
    let reports = input.and_then(|i| i["cases"][0]["reports"].as_array());
    let row_line = |r: &Value| {
        fill(
            word(&["row"]),
            &[
                ("id", st(&r["id"]).to_string()),
                ("source", st(&r["source"]).to_string()),
                ("value_with_unit", with_unit(&r["value"], st(&r["measure"]))),
                ("status", st(&r["status"]).to_string()),
                ("received", r["received"].to_string()),
            ],
        )
    };
    let all: Vec<Value> = reports
        .cloned()
        .unwrap_or_else(|| trace.iter().map(|row| row["report"].clone()).collect());
    let replacement = |id: &str| {
        all.iter()
            .chain(trace.iter().map(|row| &row["report"]))
            .find(|r| r["supersedes"] == id)
            .map(|r| st(&r["id"]).to_string())
    };
    let disposition = |r: &Value, reason: &str| -> String {
        let p = |k: &str| st(&r[k]).to_string();
        match reason {
            "candidate" => word(&["disposition", "candidate"]).into(),
            "source" => fill(
                word(&["disposition", "source"]),
                &[("required_source", st(&rule["source"]).into())],
            ),
            "event" => fill(
                word(&["disposition", "event"]),
                &[
                    ("actual_event", p("event")),
                    ("required_event", st(&rule["event"]).into()),
                ],
            ),
            "measure" => fill(
                word(&["disposition", "measure"]),
                &[
                    ("actual_measure", p("measure")),
                    ("required_measure", st(&rule["measure"]).into()),
                ],
            ),
            "draft" => word(&["disposition", "draft"]).into(),
            "replaced" => match replacement(st(&r["id"])) {
                Some(id) => fill(
                    word(&["disposition", "replaced"]),
                    &[("replacement_id", id)],
                ),
                None => word(&["disposition", "replaced-unnamed"]).into(),
            },
            "clock" => fill(
                word(&["disposition", "clock"]),
                &[
                    ("published", r["published"].to_string()),
                    ("received", r["received"].to_string()),
                ],
            ),
            "reused-id" => fill(word(&["disposition", "reused-id"]), &[("id", p("id"))]),
            other => other.to_string(),
        }
    };
    let mut out = vec![];
    if reports.is_none() {
        for row in &trace {
            out.push(row_line(&row["report"]));
            out.push(format!(
                "   {}",
                disposition(&row["report"], st(&row["reason"]))
            ));
        }
    } else {
        // Match each saved report to the engine's row for it, in order.
        let mut queue: std::collections::BTreeMap<String, std::collections::VecDeque<&Value>> =
            Default::default();
        for row in &trace {
            queue
                .entry(st(&row["report"]["id"]).to_string())
                .or_default()
                .push_back(row);
        }
        let mut seen = std::collections::BTreeSet::new();
        for r in &all {
            let received = r["received"].as_u64().unwrap_or(0);
            if received > cutoff {
                out.push(fill(
                    word(&["row_unread"]),
                    &[
                        ("id", st(&r["id"]).to_string()),
                        ("received", received.to_string()),
                    ],
                ));
                out.push(format!(
                    "   {}",
                    fill(
                        word(&["disposition", "late"]),
                        &[("cutoff", cutoff.to_string())]
                    )
                ));
            } else if !seen.insert(r.to_string()) {
                out.push(fill(
                    word(&["row_copy"]),
                    &[("id", st(&r["id"]).to_string())],
                ));
                out.push(format!("   {}", word(&["disposition", "duplicate"])));
            } else {
                let row = queue.get_mut(st(&r["id"])).and_then(|q| q.pop_front());
                out.push(row_line(r));
                if let Some(row) = row {
                    out.push(format!("   {}", disposition(r, st(&row["reason"]))));
                }
            }
        }
    }
    if out.is_empty() {
        out.push(word(&["no_reports"]).into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_slot_in_the_words_has_a_filler() {
        // Each template's slots are ones this module fills.
        let known = [
            "source",
            "comparison",
            "target_with_unit",
            "cutoff",
            "measure",
            "target",
            "n",
            "value_with_unit",
            "final_fact",
            "values_with_units",
            "defects",
            "report_id",
            "field",
            "id",
            "status",
            "received",
            "required_source",
            "actual_event",
            "required_event",
            "actual_measure",
            "required_measure",
            "replacement_id",
            "published",
            "other_value",
            "answer",
            "new_target",
            "other_comparison",
        ];
        fn walk(v: &Value, known: &[&str]) {
            match v {
                Value::String(s) => {
                    let mut rest = s.as_str();
                    while let Some(i) = rest.find('{') {
                        let j = rest[i..].find('}').unwrap() + i;
                        assert!(known.contains(&&rest[i + 1..j]), "{}", &rest[i..=j]);
                        rest = &rest[j + 1..];
                    }
                }
                Value::Object(m) => m.values().for_each(|x| walk(x, known)),
                _ => {}
            }
        }
        walk(&WORDS, &known);
    }

    #[test]
    fn wrapping_keeps_words_whole() {
        assert_eq!(wrap("a bb ccc", 4), "a bb\nccc");
        let long = "x".repeat(90);
        assert_eq!(
            wrap(&format!("see {long} now"), 80),
            format!("see\n{long}\nnow")
        );
    }

    #[test]
    fn units_and_questions() {
        let rule = json!({"source":"Festival","event":"NorthPier-Day1","measure":"acts","comparison":"exactly","target":10});
        assert_eq!(
            question(&rule, 6),
            "Did Festival report exactly 10 acts by minute 6?"
        );
        assert_eq!(
            label("NorthPier-Day1"),
            "North Pier Festival, day 1 (fictional)"
        );
        assert_eq!(label("Lake-2"), "Lake-2");
        let opaque =
            json!({"source":"S","event":"E","measure":"hiF","comparison":"at-least","target":80});
        assert_eq!(question(&opaque, 3), "S · hiF · at least 80 · by minute 3");
        assert_eq!(with_unit(&json!(79), "hiF"), "hiF = 79");
    }
}
