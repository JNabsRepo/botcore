//! A bot's rule and answer in words for a person. The program prints these,
//! and the browser build (browser-bot) shows them, from this same file.
use super::{decimal, st, words};
use serde_json::Value;

/// The comparisons a bot understands, as written in a rule file, with the
/// watcher's own operator. Replay's engine knows the first two.
pub(crate) const COMPARISONS: &[(&str, &str, &str)] = &[
    ("at-least", "gte", "at least"),
    ("exactly", "eq", "exactly"),
    ("more-than", "gt", "more than"),
    ("at-most", "lte", "at most"),
    ("less-than", "lt", "less than"),
    ("between", "between", "between"),
];

/// A plain project's unit and station, or None where the rule left them out.
/// One without a station is stored with "main", so that reads as absent here.
pub(crate) fn unit_station(d: &Value) -> (Option<&str>, Option<&str>) {
    let w = &d["watch"];
    let unit = Some(st(&w["unit"])).filter(|u| !u.is_empty());
    let station = Some(st(&w["station"])).filter(|s| !s.is_empty() && *s != "main");
    (unit, station)
}

/// The comparison and its number, from a plain rule: "at least 5.5", "between
/// 40 and 45", or "more than 40 and at most 45".
pub(crate) fn compared(rule: &Value) -> String {
    let words = COMPARISONS.iter().find(|(_, op, _)| rule["op"] == *op);
    let words = words.map_or("?", |c| c.2);
    let target = decimal::text(&rule["target"]);
    let Some(to) = rule.get("to").map(decimal::text) else {
        return format!("{words} {target}");
    };
    match (rule["above"] == true, rule["below"] == true) {
        (false, false) => format!("{words} {target} and {to}"),
        (above, below) => format!(
            "{} {target} and {} {to}",
            if above { "more than" } else { "at least" },
            if below { "less than" } else { "at most" }
        ),
    }
}
/// Which ends of a range count, to say after the rule. Nothing for one number.
fn both(rule: &Value) -> String {
    let Some(to) = rule.get("to").map(decimal::text) else {
        return String::new();
    };
    let target = decimal::text(&rule["target"]);
    match (rule["above"] == true, rule["below"] == true) {
        (false, false) => format!(" Both {target} and {to} count."),
        (true, true) => format!(" {target} and {to} don't count."),
        (true, false) => format!(" {to} counts. {target} doesn't."),
        (false, true) => format!(" {target} counts. {to} doesn't."),
    }
}

/// "{value} {unit}", or the bare value when there's no unit.
pub(crate) fn amount(value: impl std::fmt::Display, unit: Option<&str>) -> String {
    match unit {
        Some(u) => format!("{value} {u}"),
        None => value.to_string(),
    }
}

/// The rule in one line, from the project's own definition:
/// {source} at {station} · {event} · {measure} · {comparison} {target} {unit}
pub(crate) fn question(d: &Value) -> String {
    let d = &decimal::plain(d);
    let w = &d["watch"];
    let (unit, station) = unit_station(d);
    format!(
        "{}{} · {} · {} · {}",
        st(&w["source"]),
        station.map(|s| format!(" at {s}")).unwrap_or_default(),
        st(&w["event"]),
        st(&w["measure"]),
        amount(compared(&d["rule"]), unit)
    )
}

pub(crate) fn items(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// The words inside the parentheses after a set-aside report, for each
/// reason the bot stores.
pub(crate) fn aside_label(reason: &str) -> &str {
    match reason {
        "source" => "other source",
        "measure" => "other measure",
        "unit" => "other unit",
        "station" => "other station",
        "status" => "draft",
        "clock" => "published after receipt",
        "replaced" => "replaced by a later final",
        "duplicate" => "exact copy",
        _ => "record problem",
    }
}

/// The numbers in the stored message after `after`, in order: the counted
/// value of a YES or NO ("… reported 86 …"), or the disagreeing
/// finals of a REVIEW ("… disagree. Values [86, 84] …").
pub(crate) fn numbers_after<'a>(message: &'a str, after: &str) -> Option<Vec<&'a str>> {
    let (_, rest) = message.split_once(after)?;
    let found = match rest.strip_prefix('[') {
        Some(list) => list.split(']').next()?.split(',').map(str::trim).collect(),
        None => vec![rest.split(' ').next()?],
    };
    found
        .iter()
        .all(|w| {
            !w.is_empty()
                && w.trim_start_matches('-')
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b == b'.')
        })
        .then_some(found)
}

/// Why, in words for a person. The stored reason stays as it is in the
/// record; this line only describes it.
pub(crate) fn reason_line(m: &Value, d: &Value) -> String {
    // A bot made with 45 for 4.5 has 45 in its messages too.
    let kept = decimal::unit_of(&d["watch"]);
    let said = |n: &str| match n.parse::<i64>() {
        Ok(n) if kept.parts => decimal::text(&decimal::said(&n.into(), &kept)),
        _ => n.to_owned(),
    };
    let numbers = |message, after| {
        let found = numbers_after(message, after)?;
        Some(found.into_iter().map(said).collect::<Vec<_>>())
    };
    let d = &decimal::plain(d);
    let w = &d["watch"];
    let (unit, station) = unit_station(d);
    let (source, measure) = (st(&w["source"]), st(&w["measure"]));
    let at = station.map(|s| format!(" at {s}")).unwrap_or_default();
    let message = st(&m["message"]);
    match (st(&m["verdict"]), st(&m["reason"])) {
        ("WAIT", _) => format!(
            "No matching final report yet for {measure}{} from {source}{at}.",
            unit.map(|u| format!(" ({u})")).unwrap_or_default()
        ),
        ("YES" | "NO", _) => match numbers(message, " reported ") {
            Some(n) => format!(
                "For {measure}, {source} reported {}{at}. The rule requires {}.{}",
                amount(&n[0], unit),
                amount(compared(&d["rule"]), unit),
                both(&d["rule"])
            ),
            None => message.to_string(),
        },
        // An older record puts the values right after "disagree".
        ("REVIEW", "conflicting-finals") => {
            match numbers(message, "disagree. Values ").or_else(|| numbers(message, "disagree: ")) {
                Some(v) if v.len() > 2 => {
                    let (last, rest) = v.split_last().expect("values");
                    format!(
                        "Final reports disagree ({} and {last}). No report takes priority. A person decides.",
                        rest.join(", ")
                    )
                }
                Some(v) => format!(
                    "Final reports disagree ({}). Neither takes priority. A person decides.",
                    v.join(" and ")
                ),
                None => "Final reports disagree. Neither takes priority. A person decides.".into(),
            }
        }
        ("REVIEW", _) => format!(
            "A report from {source} needs review. Check the record before using it. A person decides."
        ),
        _ => message.to_string(),
    }
}

pub(crate) fn answer_text(m: &Value, d: &Value) -> String {
    let counted = items(&m["used"])
        .iter()
        .map(|v| st(v).to_string())
        .collect::<Vec<_>>();
    let aside = m["excluded"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| format!("{k} ({})", aside_label(st(v))))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let list = |l: Vec<String>| {
        if l.is_empty() {
            "none".to_string()
        } else {
            l.join(", ")
        }
    };
    format!(
        "{} · {}\n{}\nCounted    {}\nSet aside  {}\nSaved answer {}",
        st(&m["verdict"]),
        question(d),
        words::wrap(&reason_line(m, d), 80),
        list(counted),
        list(aside),
        st(&m["id"]),
    )
}

/// What the bot says when a report comes in: the report as recorded, the
/// answer now, and for a named bot how to settle two finals that disagree.
/// `unit` is the one typed with the report, and `value_of` gives the number in
/// an earlier report.
pub(crate) fn received(
    name: Option<&str>,
    id: &str,
    doc: &Value,
    unit: Option<&str>,
    answer: &Value,
    d: &Value,
    value_of: impl FnMut(&str) -> Option<Value>,
) -> String {
    // The receipt line: what was handed in, as the bot recorded it.
    let kept = decimal::unit_of(doc);
    let value = decimal::text(&decimal::said(&doc["value"], &kept));
    let shown = Some(&*kept.name).filter(|u| !u.is_empty());
    let mut receipt_line = format!(
        "Report {id} received. {} · {}",
        if doc["status"] == "final" {
            "Final"
        } else {
            "Draft"
        },
        amount(&value, shown)
    );
    if let Some(prior) = doc["supersedes"].as_str() {
        receipt_line += &format!(" · Replaces {prior}");
    }
    let correction = name.map_or_else(String::new, |name| {
        let typed = unit.and(Some(&*kept.name)).filter(|u| !u.is_empty());
        correction_hint(name, id, doc, &amount(&value, typed), answer, value_of)
    });
    format!("{receipt_line}\n\n{}{correction}", answer_text(answer, d))
}

/// When the report just sent is one of the finals that disagree, the line that
/// marks it as a correction. `typed` is its number, with its unit if one was
/// typed. The line repeats the report as it was typed, so running it never
/// records anything the person didn't say.
fn correction_hint(
    name: &str,
    id: &str,
    doc: &Value,
    typed: &str,
    answer: &Value,
    mut value_of: impl FnMut(&str) -> Option<Value>,
) -> String {
    let (finals, value) = (items(&answer["used"]), &doc["value"]);
    if answer["reason"] != "conflicting-finals" || !finals.iter().any(|one| one == id) {
        return String::new();
    }
    let other = finals
        .iter()
        .map(st)
        .find(|one| value_of(one).is_some_and(|n| n != *value));
    other.map_or_else(String::new, |other| {
        let number = typed.split(' ').next().unwrap_or(typed);
        format!(
            "\n\nIf {number} corrects {other}, send it again and say so.\n./botcore --bot tell {name} {} {typed} --replaces {other}",
            st(&doc["source"])
        )
    })
}
