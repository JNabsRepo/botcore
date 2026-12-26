//! The rule, and the answer it gives for the reports received so far. Nothing
//! here reads a clock, a file or a store, so the browser build (browser-bot)
//! compiles this same file and gives the same answers.
use super::{TEMPLATE, decimal, num, st};
use serde_json::{Value, json};
pub const PIER: &str = "NorthPier-Day1";
pub const FIELD: &str = "Field-2026-07-12";
pub(crate) const INLINE: usize = 32;

pub(crate) struct Rule<'a> {
    pub(crate) event: &'a str,
    pub(crate) source: &'a str,
    pub(crate) measure: &'a str,
    pub(crate) unit: &'a str,
    pub(crate) station: Option<&'a str>,
    pub(crate) name: &'a str,
    pub(crate) target: i64,
    /// The higher end of a "between" rule. Both ends count.
    pub(crate) to: Option<i64>,
    pub(crate) op: &'a str,
}

pub(crate) fn rule<'a>(draft: &'a Value, event: &str) -> Option<Rule<'a>> {
    if draft["template"] == TEMPLATE {
        let w = &draft["watch"];
        if w["event"] != event {
            return None;
        }
        return Some(Rule {
            event: w["event"].as_str()?,
            source: w["source"].as_str()?,
            measure: w["measure"].as_str()?,
            unit: w["unit"].as_str()?,
            station: Some(w["station"].as_str()?),
            name: "watch-v1",
            op: draft["rule"]["op"].as_str()?,
            target: draft["rule"]["target"].as_i64()?,
            to: draft["rule"]["to"].as_i64(),
        });
    }
    match event {
        PIER => Some(Rule {
            event: PIER,
            source: "Festival",
            measure: "acts",
            unit: "acts",
            station: None,
            name: "pier-v1",
            target: draft["target"].as_i64().unwrap_or(10),
            to: None,
            op: "eq",
        }),
        FIELD => Some(Rule {
            event: FIELD,
            source: "HarborDesk",
            measure: "high-F",
            unit: "F",
            station: Some("Field"),
            name: "harbor-v1",
            target: 80,
            to: None,
            op: "gte",
        }),
        _ => None,
    }
}

pub fn decision_id(draft: &Value, event: &str, minute: u64) -> Option<String> {
    let prefix = if rule(draft, event)?.name == "harbor-v1" {
        "field"
    } else {
        "d"
    };
    Some(format!("{prefix}-{minute}"))
}

impl Rule<'_> {
    pub(crate) fn excluded(&self, o: &Value) -> Option<&'static str> {
        if o["source"] != self.source {
            Some("source")
        } else if o["measure"] != self.measure {
            Some("measure")
        } else if o["unit"] != self.unit {
            Some("unit")
        } else if self.station.is_some_and(|station| o["station"] != station) {
            Some("station")
        } else if o["status"] != "final" {
            Some("status")
        } else if num(&o["published"]) > num(&o["received"]) {
            Some("clock")
        } else {
            None
        }
    }

    pub(crate) fn decision(
        &self,
        draft: &Value,
        minute: u64,
        first: Option<i64>,
        conflict: bool,
        detail: Option<&[i64]>,
    ) -> Value {
        let target = self.target;
        // 550000 of 1e-5.goals reads as 5.5 goals.
        let words = decimal::Words::of(self.unit);
        let (unit, said) = (words.unit(self.unit, self.measure), |n: i64| {
            words.number(n)
        });
        let (verdict, reason, message) = match first {
            None => (
                "WAIT",
                "no-final",
                match self.name {
                    "pier-v1" => "Waiting for a final act count from Festival.".to_owned(),
                    "harbor-v1" => "Waiting for a final Field high in Fahrenheit.".to_owned(),
                    _ => format!(
                        "Waiting for a final {} in {} from {} at {}.",
                        self.measure,
                        unit,
                        self.source,
                        self.station.unwrap_or_default()
                    ),
                },
            ),
            Some(_) if conflict => (
                "REVIEW",
                "conflicting-finals",
                match detail {
                    Some(values) => {
                        let values = values.iter().map(|n| said(*n)).collect::<Vec<_>>();
                        format!(
                            "Matching final reports disagree. Values [{}]. No report takes priority.",
                            values.join(", ")
                        )
                    }
                    None => "Qualifying finals disagree. Neither takes priority.".to_owned(),
                },
            ),
            Some(n) => {
                let (yes, comparison) = match (self.op, self.to) {
                    ("eq", None) => (n == target, "exactly"),
                    ("gte", None) => (n >= target, "at least"),
                    ("lte", None) => (n <= target, "at most"),
                    ("gt", None) => (n > target, "more than"),
                    ("lt", None) => (n < target, "less than"),
                    ("between", Some(to)) => ((target..=to).contains(&n), ""),
                    _ => return Value::Null,
                };
                let (comparison, both) = match self.to {
                    Some(to) => words.range(target, to),
                    None => (format!("{comparison} {}", said(target)), false),
                };
                (
                    if yes { "YES" } else { "NO" },
                    "agreed-final",
                    match self.name {
                        "pier-v1" => {
                            format!("Festival reported {n} acts. Exactly {target} required.")
                        }
                        "harbor-v1" => format!("Field recorded {n} F. At least 80 F required."),
                        _ => format!(
                            "{} reported {} {unit} for {} at {}. The rule is {comparison} {unit}{}.",
                            self.source,
                            said(n),
                            self.measure,
                            self.station.unwrap_or_default(),
                            if both { ", both included" } else { "" }
                        ),
                    },
                )
            }
        };
        let mut d = json!({"schema":"bc.decision/1","minute":minute,"event":self.event,"rule":self.name,"verdict":verdict,"reason":reason,"message":message,
            "reversal":"A conflicting final requires review. A verified replacement can resolve it."});
        if self.name == "watch-v1" {
            d["criterion"] = json!({"watch":draft["watch"],"rule":draft["rule"]});
        }
        d
    }
}

pub(crate) fn observation_id(o: &Value) -> &str {
    o["ref_id"]
        .as_str()
        .unwrap_or_else(|| st(&o["source_record"]))
}

pub fn judge(s: &Value, event: &str, minute: u64) -> Value {
    let draft = &s["draft"];
    let Some(r) = rule(draft, event) else {
        return Value::Null;
    };
    judge_prefix(s, draft, &r, minute, usize::MAX)
}
pub(crate) fn judge_prefix(
    s: &Value,
    draft: &Value,
    r: &Rule<'_>,
    minute: u64,
    count: usize,
) -> Value {
    let rows = s["observations"]
        .as_array()
        .into_iter()
        .flatten()
        .take(count)
        .filter(|o| o["event"] == r.event && num(&o["received"]) <= minute);
    describe_rows(draft, r, minute, rows)
}
pub(crate) fn describe_rows<'a>(
    draft: &Value,
    r: &Rule<'_>,
    minute: u64,
    rows: impl Iterator<Item = &'a Value> + Clone,
) -> Value {
    let replaced = rows
        .clone()
        .filter_map(|o| o["supersedes"].as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let mut excluded = json!({});
    let mut used = vec![];
    let mut values = vec![];
    let mut visible = vec![];
    for o in rows {
        let id = observation_id(o);
        visible.push(id);
        if replaced.contains(id) {
            excluded[id] = json!("replaced");
        } else if let Some(reason) = r.excluded(o) {
            excluded[id] = json!(reason);
        } else {
            used.push(id);
            values.push(o["value"].as_i64().unwrap_or_default());
        }
    }
    let first = values.first().copied();
    let conflict = values.iter().any(|n| Some(*n) != first);
    let mut d = r.decision(
        draft,
        minute,
        first,
        conflict,
        (visible.len() <= INLINE).then_some(&values),
    );
    if d.is_object() {
        d["visible"] = json!(visible);
        d["used"] = json!(used);
        d["values"] = json!(values);
        d["excluded"] = excluded;
    }
    d
}
