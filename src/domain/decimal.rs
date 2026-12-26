//! Numbers with a point in them, for an engine that counts in whole ones.
//!
//! A bot's unit says where the point goes. A value of 550000 in `1e-5.goals`
//! is 5.5 goals. People type 5.5 and read 5.5, and only the record has the
//! other form. Nothing here reads a clock, a file or a store, so the browser
//! build (browser-bot) compiles this same file.
//!
//! A bot made before this kept 5.5 goals as 55 `tenths-of-goals`. It still
//! reads the numbers it's given as it did, so its answers stay the same, and
//! it shows them as 5.5 goals.
use super::st;
use serde_json::{Value, json};
use std::{cmp::Ordering, fmt};

/// The whole numbers the engine takes.
const LIMIT: u64 = 1 << 53;
/// The most digits a rule's own number can have after its point.
const TYPED: usize = 8;
/// A place for "more than 40" in a range, one step above 40. The engine's
/// ranges count both ends, so a range that leaves one out starts a step later.
/// Two places nobody can type in a rule keep the step apart from a number.
const STEP: usize = 2;
/// The most places a marked unit has.
pub(crate) const MOST: usize = TYPED + STEP;

/// A number as someone gave it: 5.5 is 55 with one place. No zeros at the end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Number {
    digits: i64,
    places: usize,
}
impl Number {
    pub(crate) const ZERO: Number = Number {
        digits: 0,
        places: 0,
    };
    fn new(mut digits: i64, mut places: usize) -> Self {
        while places > 0 && digits % 10 == 0 {
            (digits, places) = (digits / 10, places - 1);
        }
        Number { digits, places }
    }
    /// 5, -10.5 or .5, and nothing else.
    pub(crate) fn read(word: &str) -> Option<Self> {
        let bare = word.strip_prefix(['-', '+']).unwrap_or(word);
        let (whole, part) = bare.split_once('.').unwrap_or((bare, ""));
        let digits = format!("{whole}{part}");
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n = digits.parse::<i64>().ok()?;
        let n = if word.starts_with('-') { -n } else { n };
        Some(Number::new(n, part.len())).filter(|n| n.digits.unsigned_abs() < LIMIT)
    }
    /// How many of a unit with this many places: 5.5 is 550000 of `1e-5`.
    /// None when the number has more places, or when it comes out too big.
    pub(crate) fn at(self, places: usize) -> Option<i64> {
        let more = places.checked_sub(self.places)?;
        let n = 10i64.checked_pow(u32::try_from(more).ok()?)?;
        let n = self.digits.checked_mul(n)?;
        (n.unsigned_abs() < LIMIT).then_some(n)
    }
    pub(crate) fn places(self) -> usize {
        self.places
    }
    /// This many of it, or None when that's too big.
    pub(crate) fn times(self, many: u64) -> Option<Self> {
        let n = self.digits.checked_mul(i64::try_from(many).ok()?)?;
        Some(Number::new(n, self.places)).filter(|n| n.digits.unsigned_abs() < LIMIT)
    }
    /// About how big it is. This only chooses what to ask a person about, and
    /// never what a bot answers.
    pub(crate) fn size(self) -> f64 {
        self.digits.unsigned_abs() as f64 / 10f64.powi(self.places as i32)
    }
    /// As JSON: 6 is a number, and 5.5 is text, because a record has no point.
    fn value(self) -> Value {
        match self.places {
            0 => json!(self.digits),
            _ => json!(self.to_string()),
        }
    }
}
impl PartialOrd for Number {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Number {
    fn cmp(&self, other: &Self) -> Ordering {
        let most = self.places.max(other.places);
        let at = |n: &Self| i128::from(n.digits) * 10i128.pow((most - n.places) as u32);
        at(self).cmp(&at(other))
    }
}
impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&point(self.digits, self.places))
    }
}

/// 55 with one place is 5.5, and 60 is 6.0.
fn point(digits: i64, places: usize) -> String {
    let sign = if digits < 0 { "-" } else { "" };
    let n = format!("{:0>width$}", digits.unsigned_abs(), width = places + 1);
    match n.split_at(n.len() - places) {
        (whole, "") => format!("{sign}{whole}"),
        (whole, part) => format!("{sign}{whole}.{part}"),
    }
}

/// A rule's number, or both ends of its range.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Ends {
    pub(crate) low: Number,
    pub(crate) high: Option<Number>,
    /// "More than" the low end, which then doesn't count itself.
    pub(crate) above: bool,
    /// "Less than" the high end.
    pub(crate) below: bool,
}
impl Ends {
    pub(crate) fn one(low: Number) -> Self {
        Ends {
            low,
            high: None,
            above: false,
            below: false,
        }
    }
    /// The places to keep for this rule, and its numbers in them. There's room
    /// for reports with more places than the rule, and for far bigger ones. A
    /// rule in the billions of billions keeps none. None when it's too long.
    pub(crate) fn kept(&self) -> Option<(usize, i64, Option<i64>)> {
        let typed = self.low.places.max(self.high.map_or(0, |n| n.places));
        if typed > TYPED {
            return None;
        }
        let fits = |places: usize, room: u64| {
            let fits = |n: Number| {
                n.at(places)
                    .is_some_and(|n| n.unsigned_abs() < LIMIT / room)
            };
            fits(self.low) && self.high.is_none_or(fits)
        };
        let most = (typed + STEP).max(5);
        [100, 1]
            .iter()
            .find_map(|room| (typed + STEP..=most).rev().find(|p| fits(*p, *room)))
            .or_else(|| (typed == 0).then_some(0))
            .and_then(|places| {
                let (low, high) = self.stepped(places)?;
                Some((places, low, high))
            })
    }
    /// The first and the last number that count, in these places.
    pub(crate) fn stepped(&self, places: usize) -> Option<(i64, Option<i64>)> {
        let low = self.low.at(places)? + i64::from(self.above);
        let high = match self.high {
            Some(n) => Some(n.at(places)? - i64::from(self.below)),
            None => None,
        };
        Some((low, high))
    }
    /// The ends as they were given, from a rule kept with these places.
    fn of(rule: &Value, places: usize) -> Option<Self> {
        let (low, high) = (rule["target"].as_i64()?, rule["to"].as_i64());
        let step = |n: i64| {
            let one = 10i64.pow(STEP as u32);
            match n.rem_euclid(one) {
                1 if places >= STEP => 1,
                n if places >= STEP && n == one - 1 => -1,
                _ => 0,
            }
        };
        let (above, below) = match high {
            Some(high) => (step(low) == 1, step(high) == -1),
            None => (false, false),
        };
        Some(Ends {
            low: Number::new(low - i64::from(above), places),
            high: high.map(|high| Number::new(high + i64::from(below), places)),
            above,
            below,
        })
    }
}

/// What a stored unit says: its name for a person, and where the point goes.
pub(crate) struct Unit {
    /// Empty when the rule was typed without one.
    pub(crate) name: String,
    pub(crate) places: usize,
    /// Its bot was made with 45 for 4.5, so it reads 6 as 0.6.
    pub(crate) parts: bool,
}

/// The unit a bot keeps for a number with this many places. A rule typed
/// without a unit keeps only the places.
pub(crate) fn mark(name: &str, places: usize) -> String {
    match places {
        0 => name.into(),
        _ if name.is_empty() => format!("1e-{places}"),
        _ => format!("1e-{places}.{name}"),
    }
}
fn marked(unit: &str) -> Option<(usize, &str)> {
    let rest = unit.strip_prefix("1e-")?;
    let (places, name) = rest.split_once('.').unwrap_or((rest, ""));
    let places = places.parse().ok().filter(|p| (1..=MOST).contains(p))?;
    Some((places, name))
}

/// A unit as someone typed it or a bot kept it.
pub(crate) fn unit(stored: &str) -> Unit {
    if let Some((places, name)) = marked(stored) {
        return Unit {
            name: name.into(),
            places,
            parts: false,
        };
    }
    let mut words = stored.split('-');
    let first = words.next().unwrap_or_default().to_lowercase();
    let places = match first.as_str() {
        "tenths" => 1,
        "hundredths" => 2,
        _ => {
            return Unit {
                name: stored.into(),
                places: 0,
                parts: false,
            };
        }
    };
    // tenths-of-an-inch is a part of inches, and tenths-of-goals of goals.
    let mut rest = words.skip_while(|w| *w == "of").collect::<Vec<_>>();
    let many;
    if rest.len() > 1 && ["a", "an"].contains(&rest[0]) {
        rest.remove(0);
        many = plural(rest[0]);
        rest[0] = &many;
    }
    Unit {
        name: rest.join("-"),
        places,
        parts: true,
    }
}
fn plural(one: &str) -> String {
    match one {
        "foot" => "feet".into(),
        "percent" => "percent".into(),
        _ if one.ends_with(['s', 'x']) || one.ends_with("ch") || one.ends_with("sh") => {
            format!("{one}es")
        }
        _ => format!("{one}s"),
    }
}

/// The unit of a watch or a report. A rule with only whole numbers that was
/// typed without a unit is kept with what it measures as its unit.
pub(crate) fn unit_of(w: &Value) -> Unit {
    let stored = st(&w["unit"]);
    if stored == st(&w["measure"]) {
        return Unit {
            name: String::new(),
            places: 0,
            parts: false,
        };
    }
    unit(stored)
}

/// A stored number as a person reads it: 6, or "5.5" as text. A bot that reads
/// 6 as 0.6 shows "6.0", so a number typed again as it's shown is the same one.
pub(crate) fn said(n: &Value, unit: &Unit) -> Value {
    let Some(whole) = n.as_i64().filter(|_| unit.places > 0) else {
        return n.clone();
    };
    if unit.parts {
        return json!(point(whole, unit.places));
    }
    Number::new(whole, unit.places).value()
}
/// The text of a number from `said`, without quotes.
pub(crate) fn text(n: &Value) -> String {
    n.as_str().map_or_else(|| n.to_string(), str::to_owned)
}

/// The same, always in its shortest form: 6 and not 6.0.
pub(crate) fn short(n: &Value) -> String {
    let n = text(n);
    Number::read(&n).map_or(n, |n| n.to_string())
}

/// A project's rule in a person's own numbers and unit. A range that leaves an
/// end out has "above" or "below", with the end as it was given.
pub(crate) fn plain(d: &Value) -> Value {
    let unit = unit_of(&d["watch"]);
    let mut d = d.clone();
    d["watch"]["unit"] = json!(unit.name);
    if unit.places == 0 {
        return d;
    }
    let rule = &mut d["rule"];
    let ends = Ends::of(rule, unit.places).filter(|_| !unit.parts);
    for (key, left_out) in [("target", "above"), ("to", "below")] {
        let Some(n) = rule.get(key).filter(|n| !n.is_null()) else {
            continue;
        };
        let (n, out) = match (&ends, key) {
            (Some(ends), "target") => (ends.low.value(), ends.above),
            (Some(ends), _) => (ends.high.map_or(Value::Null, Number::value), ends.below),
            (None, _) => (said(n, &unit), false),
        };
        rule[key] = n;
        if out {
            rule[left_out] = json!(true);
        }
    }
    d
}

/// How many places a new bot would keep for this plain rule.
pub(crate) fn could_keep(plain: &Value) -> Option<usize> {
    let read = |n: &Value| Number::read(&text(n));
    let rule = &plain["rule"];
    let high = rule.get("to").filter(|to| !to.is_null());
    let ends = Ends {
        high: match high {
            Some(to) => Some(read(to)?),
            None => None,
        },
        ..Ends::one(read(&rule["target"])?)
    };
    ends.kept().map(|(places, ..)| places)
}

/// How the same rule was kept before units had places, for a rule with only
/// whole numbers in it. A range that leaves 40 out started at 41.
pub(crate) fn before(goal: &Value) -> Option<Value> {
    let unit = unit_of(&goal["watch"]);
    if unit.places == 0 || unit.parts {
        return None;
    }
    let (low, high) = Ends::of(&goal["rule"], unit.places)?.stepped(0)?;
    let mut old = goal.clone();
    old["watch"]["unit"] = match unit.name.as_str() {
        "" => goal["watch"]["measure"].clone(),
        name => json!(name),
    };
    old["rule"]["target"] = json!(low);
    if let Some(high) = high {
        old["rule"]["to"] = json!(high);
    }
    Some(old)
}

/// A decision's numbers, its rule's numbers and the unit, for its message. A
/// record made before units had places keeps the words it was made with.
pub(crate) struct Words {
    unit: Unit,
    old: bool,
}
impl Words {
    pub(crate) fn of(stored: &str) -> Self {
        Words {
            unit: unit(stored),
            old: marked(stored).is_none(),
        }
    }
    /// The unit's name. A rule without one counts in what it measures.
    pub(crate) fn unit<'a>(&'a self, stored: &'a str, measure: &'a str) -> &'a str {
        match self.unit.name.as_str() {
            _ if self.old => stored,
            "" => measure,
            name => name,
        }
    }
    pub(crate) fn number(&self, n: i64) -> String {
        if self.old {
            n.to_string()
        } else {
            text(&said(&json!(n), &self.unit))
        }
    }
    /// "between 40 and 45", and whether both ends count.
    pub(crate) fn range(&self, low: i64, high: i64) -> (String, bool) {
        let rule = json!({"target":low,"to":high});
        match Ends::of(&rule, self.unit.places).filter(|e| !self.old && (e.above || e.below)) {
            Some(ends) => (ends.to_string(), false),
            None => (
                format!("between {} and {}", self.number(low), self.number(high)),
                true,
            ),
        }
    }
}
/// "between 40 and 45" or "more than 40 and at most 45".
impl fmt::Display for Ends {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let low = self.low;
        match self.high {
            None => write!(f, "{low}"),
            Some(high) if !self.above && !self.below => write!(f, "between {low} and {high}"),
            Some(high) => write!(
                f,
                "{} {low} and {} {high}",
                if self.above { "more than" } else { "at least" },
                if self.below { "less than" } else { "at most" }
            ),
        }
    }
}
