//! What a report counts as in a bot's own unit and size: 8400000 viewers is 8.4
//! to a bot that counts million viewers. Every number a bot tells a person to
//! send, in words or on the page's button, is a `Send`, and only this file can
//! make one. So no message can print a number worked out some other way.
//! tests/suggested_numbers.rs sends what's suggested and compares the answers.
use super::{
    decimal::{self, Ends, Number},
    line::{label, sign},
    st,
};
use serde_json::Value;
use std::fmt;

/// A number for a person to send, already in the bot's own unit and size.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Send {
    n: Number,
    exact: bool,
    /// Only its size moved, as from feet to inches or dollars to millions.
    plain: bool,
    /// The bot reads 6 as 0.6, so it needs 6.0.
    point: bool,
    /// What it's a number of.
    unit: String,
}
impl fmt::Display for Send {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let whole = self.point && self.n.places() == 0 && self.n != Number::ZERO;
        write!(f, "{}{}", self.n, if whole { ".0" } else { "" })
    }
}
impl Send {
    /// To compare with a rule's number. To show it, print the `Send`.
    pub(crate) fn number(&self) -> Number {
        self.n
    }
    pub(crate) fn exact(&self) -> bool {
        self.exact
    }
    pub(crate) fn plain(&self) -> bool {
        self.plain && self.exact
    }
    /// "about 5.12 inches" or "5 inches".
    pub(crate) fn is(&self) -> String {
        let about = if self.exact { "" } else { "about " };
        format!("{about}{self} {}", self.unit)
    }
}

/// What an amount is to a bot.
pub(crate) enum Counts {
    /// This, whatever the person meant.
    Is(Send),
    /// This, if its unit is what the bot counts. Only the person knows. The
    /// flag says whether anything but that hope points to it.
    If(Send, bool),
    /// This, but it's so far from the rule's number that "5k" may not be 5000
    /// and "5 m" may be miles.
    Far(Send),
    /// This as a temperature, and that as a change in one. The rule's words
    /// don't say which it counts.
    Either(Send, Send),
    /// Almost exactly the rule's own number, so rounding would decide.
    Close(Number),
    /// Another kind of thing, or a number the bot can't keep.
    No,
}
impl Counts {
    /// The number when nothing was rounded, for words that name its unit: "For 4
    /// minutes, write 4."
    pub(crate) fn exact(self) -> Option<Send> {
        match self {
            Counts::Is(send) | Counts::Far(send) if send.exact => Some(send),
            _ => None,
        }
    }
    /// The number, for a question that names the unit itself.
    pub(crate) fn asked(self) -> Option<Send> {
        match self {
            Counts::Is(send) | Counts::If(send, _) | Counts::Either(send, _) => Some(send),
            _ => None,
        }
    }
}

/// A unit as a report gives it: how many each one is, and of what. "8.4 million
/// viewers" is a million each of "viewers", and "8.4 million" doesn't say.
pub(crate) struct Given {
    pub(crate) each: u64,
    pub(crate) of: String,
    /// Places its number moves for tenths or hundredths of it.
    parts: usize,
    /// It came with a £, so its pounds are never a weight.
    money: bool,
    /// It was K, which is kelvin to a bot that counts heat and thousands to one
    /// that counts things.
    kelvin: bool,
}
impl Given {
    pub(crate) fn new(unit: &str) -> Self {
        let part = decimal::unit(unit);
        let (parts, unit) = match part.parts {
            true => (part.places, part.name.as_str()),
            false => (0, unit),
        };
        let (each, of) = letter(unit, false).unwrap_or_else(|| unit_of_many(unit));
        Given {
            each,
            of,
            parts,
            money: false,
            kelvin: unit == "K",
        }
    }
    /// So many percent, for a rule that counts a share of 1.
    pub(crate) fn percent(of: &str) -> Self {
        Given {
            parts: 2,
            ..Self::many(1, of)
        }
    }
    pub(crate) fn many(each: u64, of: &str) -> Self {
        Given {
            each,
            of: of.into(),
            parts: 0,
            money: false,
            kelvin: false,
        }
    }
}
/// "M" and "M-dollars" as a million each. A small m or b is only a million or a
/// billion after a $. A mil is also how thick a sheet is, so a bot that counts
/// one of these is asked what it measures first.
fn letter(unit: &str, money: bool) -> Option<(u64, String)> {
    let (first, of) = unit.split_once('-').unwrap_or((unit, ""));
    let each = short(first, money)?;
    let (more, of) = unit_of_many(of);
    Some((each.checked_mul(more)?, of))
}
fn short(word: &str, money: bool) -> Option<u64> {
    match word {
        "k" | "K" => Some(1_000),
        "M" => Some(1_000_000),
        "B" => Some(1_000_000_000),
        "m" if money => Some(1_000_000),
        "b" if money => Some(1_000_000_000),
        "T" | "t" if money => Some(1_000_000_000_000),
        _ => match word.to_ascii_lowercase().as_str() {
            "thou" => Some(1_000),
            "mil" | "mill" | "mils" => Some(1_000_000),
            "bil" | "bill" | "bils" => Some(1_000_000_000),
            _ => None,
        },
    }
}

/// "$98.4M", "6in" and "8.4M-euros" as the figures and their unit. None when
/// there's no unit, or a second number.
pub(crate) fn split(word: &str) -> Option<(String, Given)> {
    let below = word.starts_with('-');
    let rest = word.strip_prefix('-').unwrap_or(word);
    let first = rest.chars().next()?;
    let money = sign(first.encode_utf8(&mut [0; 4]));
    let rest = match money {
        Some(_) => &rest[first.len_utf8()..],
        None => rest,
    };
    let below = below || money.is_some() && rest.starts_with('-');
    let rest = rest.trim_start_matches('-');
    let end = rest.find(|c: char| !(c.is_ascii_digit() || ".,".contains(c)));
    let (figures, unit) = rest.split_at(end.unwrap_or(rest.len()));
    if !figures.contains(|c: char| c.is_ascii_digit())
        || unit.contains(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let unit = match unit.trim_start_matches(['-', '+', ' ']) {
        "" => String::new(),
        unit => label(unit),
    };
    let mut given = Given::new(&unit);
    if let Some((each, of)) = letter(&unit, money.is_some()) {
        (given.each, given.of) = (each, of);
    }
    given.kelvin &= money.is_none();
    if let Some(money) = money.filter(|_| given.of.is_empty()) {
        (given.of, given.money) = (money.into(), true);
    }
    let none = given.each == 1 && given.of.is_empty();
    (!none).then(|| (format!("{}{figures}", if below { "-" } else { "" }), given))
}

/// What a rule counts: its unit, or what it measures when it has none.
pub(crate) fn counted(w: &Value) -> String {
    match decimal::unit_of(w).name {
        none if none.is_empty() => st(&w["measure"]).into(),
        name => name,
    }
}
/// The same, for a sentence.
pub(crate) fn ours(w: &Value) -> String {
    shown(&counted(w))
}
/// The size and the thing a bot counts: a million each of "dollars". One whose
/// unit is only "million" counts what it measures.
pub(crate) fn own(w: &Value) -> Given {
    let name = counted(w);
    // "At least 9 M" of views is millions, and of a distance it's meters.
    let short = letter(&name, false).filter(|_| things(w, "", false));
    let (each, of) = short.unwrap_or_else(|| unit_of_many(&name));
    let of = match of.is_empty() {
        true => st(&w["measure"]).into(),
        false => of,
    };
    Given::many(each, &of)
}

/// This number as the bot reads it with no unit. None when it can't keep it.
pub(crate) fn bare(d: &Value, n: Number) -> Option<Send> {
    let own = decimal::unit_of(&d["watch"]);
    n.at(own.places)?;
    Some(Send {
        n,
        exact: true,
        plain: true,
        point: own.parts,
        unit: ours(&d["watch"]),
    })
}
/// So many of `up`, in a rule that counts each `down` of them.
pub(crate) fn in_rule(n: Number, up: u64, down: u64) -> Option<Send> {
    let (top, under) = (i128::from(n.at(n.places())?) * i128::from(up), 10i128);
    let under = under.pow(n.places() as u32) * i128::from(down);
    let n = (0..=decimal::MOST).find_map(|places| {
        let (n, exact) = rounded(top, under, places)?;
        exact.then_some(n)
    })?;
    Ends::one(n).kept()?;
    Some(Send {
        n,
        exact: true,
        plain: true,
        point: false,
        unit: String::new(),
    })
}

/// Words for a fall, in what a rule measures.
pub(crate) const FALLS: [&str; 22] = [
    "drop",
    "drops",
    "dropped",
    "fall",
    "falls",
    "fell",
    "decline",
    "declines",
    "declined",
    "decrease",
    "decreased",
    "down",
    "loss",
    "losses",
    "lost",
    "dip",
    "slide",
    "slump",
    "cut",
    "cuts",
    "reduction",
    "shortfall",
];
/// Words for how far a temperature moved, or how far apart two are. 9 F of that
/// is 5 C, and a temperature of 9 F is -12.78 C.
const MOVES: [&str; 33] = [
    "change",
    "changes",
    "changed",
    "rise",
    "rises",
    "rose",
    "gain",
    "gains",
    "gained",
    "increase",
    "increases",
    "increased",
    "jump",
    "jumps",
    "jumped",
    "climb",
    "climbed",
    "swing",
    "swings",
    "difference",
    "differences",
    "gap",
    "spread",
    "range",
    "anomaly",
    "departure",
    "deviation",
    "warming",
    "cooling",
    "margin",
    "error",
    "minus",
    "delta",
];
/// Words that may say so: 5 degrees above normal, or the air above the ground.
/// A fall is also a season.
const MAY_MOVE: [&str; 14] = [
    "above", "below", "over", "under", "than", "versus", "vs", "from", "off", "warmer", "colder",
    "cooler", "fall", "falls",
];
/// Words for a temperature itself.
const HOT: [&str; 26] = [
    "temp",
    "temps",
    "temperature",
    "temperatures",
    "high",
    "highs",
    "low",
    "lows",
    "heat",
    "hottest",
    "warmest",
    "coldest",
    "weather",
    "fever",
    "max",
    "maximum",
    "min",
    "minimum",
    "peak",
    "chill",
    "dew",
    "dewpoint",
    "feels",
    "thermometer",
    "freeze",
    "freezing",
];
/// What comes before one of these is the thing itself: the high after the drop,
/// or the rise in the high.
const BEFORE: [&str; 12] = [
    "in", "of", "after", "on", "before", "during", "at", "since", "for", "by", "from", "between",
];
/// Whether a rule about heat counts a change in it. None when its words don't
/// say, and only the person knows.
fn moves(w: &Value) -> Option<bool> {
    let (measure, event) = (words_in(st(&w["measure"])), words_in(st(&w["event"])));
    let has = |all: &[String], some: &[&str]| all.iter().any(|w| some.contains(&w.as_str()));
    let may = has(&measure, &MAY_MOVE) || has(&event, &MOVES);
    let hot = has(&measure, &HOT);
    // "Peak warming temperature" is a temperature, or how far one rose.
    if hot && (has(&measure, &MOVES) || has(&measure, &FALLS)) {
        let mut named = measure.split(|w| BEFORE.contains(&w.as_str()));
        let last = named.next().unwrap_or(&[]).iter().rev();
        let last = last
            .map(String::as_str)
            .find(|w| HOT.contains(w) || MOVES.contains(w) || FALLS.contains(w));
        if last.is_some_and(|w| HOT.contains(&w)) && !measure.iter().any(|w| w == "minus") {
            return None;
        }
    }
    match has(&measure, &MOVES) || !may && has(&measure, &FALLS) {
        true => Some(true),
        false if may => None,
        false => (hot || has(&event, &HOT)).then_some(false),
    }
}
/// So many of a two-hundredth of a degree that each degree is, and where its
/// zero is in them, on Celsius's.
fn degree(scale: char) -> (i128, i128) {
    match scale {
        'F' => (100, -3_200),
        'K' => (180, -49_167),
        _ => (180, 0),
    }
}

/// So much of a unit, as the bot's own number. This is the only way from a
/// report in another unit or size to a number to send.
pub(crate) fn counts(d: &Value, said: Number, given: &Given) -> Counts {
    let w = &d["watch"];
    // 300 K is a temperature, to a bot that counts one.
    let kelvin = Given::many(1, "kelvin");
    let given = match given.kelvin && own_scale(w).is_some() {
        true => &kelvin,
        false => given,
    };
    let fit = fit(w, given, &own(w));
    if fit.heat.is_none() {
        return worth(d, said, given, &fit, false);
    }
    if let Some(moves) = moves(w) {
        return worth(d, said, given, &fit, moves);
    }
    let both = [false, true].map(|moves| worth(d, said, given, &fit, moves));
    match both {
        [Counts::Is(all), Counts::Is(part)] if all.n == part.n => Counts::Is(all),
        [Counts::Is(all), Counts::Is(part)] => Counts::Either(all, part),
        _ => Counts::No,
    }
}
fn worth(d: &Value, said: Number, given: &Given, fit: &Fit, moves: bool) -> Counts {
    let (w, ends) = (&d["watch"], ends(d));
    let (unit, own) = (decimal::unit_of(w), own(w));
    if fit.sure == Sure::No {
        return Counts::No;
    }
    let amount = || {
        let n = i128::from(said.at(said.places())?).checked_mul(given.each.into())?;
        let one = 10i128.checked_pow(u32::try_from(said.places() + given.parts).ok()?)?;
        let (top, under) = match fit.heat {
            Some((from, to)) => {
                let ((up, zero), (down, less)) = (degree(from), degree(to));
                // A change has no freezing point to start from.
                let zero = if moves { 0 } else { zero - less };
                (
                    n.checked_mul(up)?.checked_add(one.checked_mul(zero)?)?,
                    down,
                )
            }
            None => (n.checked_mul(fit.up)?, fit.down),
        };
        Some((top, one.checked_mul(under)?.checked_mul(own.each.into())?))
    };
    let Some((top, under)) = amount() else {
        return Counts::No;
    };
    let send = |n, exact| Send {
        n,
        exact,
        plain: fit.plain,
        point: unit.parts,
        unit: shown(&counted(w)),
    };
    let at =
        |places: usize| rounded(top, under, places).filter(|(n, _)| n.at(unit.places).is_some());
    // Nothing is rounded when only the size moves and the bot can keep it all.
    let all = |places: usize| at(places).and_then(|(n, whole)| whole.then_some(n));
    let whole = (0..=unit.places).filter(|_| fit.plain).find_map(all);
    // At least as many decimals as the rule, and more when it would land on the
    // rule's own number, so 86.005 F is 30.003 and still over 30.
    let least = ends
        .iter()
        .map(|end| end.places())
        .max()
        .unwrap_or(0)
        .max(2);
    let most = unit.places.min(6).max(least);
    let mut close = None;
    let near_enough = || {
        (least..=most.min(unit.places)).find_map(|places| {
            let (n, exact) = at(places)?;
            // 5 m is 0.005 km, and two decimals would call it 0.01.
            let digits = n.size() * 10f64.powi(places as i32);
            let short = fit.heat.is_none() && digits < 99.5 && places < most.min(unit.places);
            if !exact && ends.contains(&n) {
                close = Some(n);
                return None;
            }
            (exact || !short && n != Number::ZERO).then_some((n, exact))
        })
    };
    let found = whole
        .map(|n| (n, true))
        .or_else(near_enough)
        .or_else(|| (0..least).find_map(all).map(|n| (n, true)));
    let Some((n, exact)) = found else {
        return close.map_or(Counts::No, Counts::Close);
    };
    let send = send(n, exact);
    // Degrees have no size to be far in, and none of a thing is none.
    let zero = |n: &Number| *n == Number::ZERO;
    let moved = own.each > 1 || fit.up != fit.down;
    let measured = fit.heat.is_none() && !zero(&n) && !ends.iter().all(zero);
    let far = (given.each > 1 || moved && measured) && !near(&ends, n);
    match fit.sure {
        // A question says two amounts are the same, so neither can be rounded.
        Sure::Maybe(_) if !exact => Counts::No,
        _ if far && !exact && given.each.max(own.each) > 1 => Counts::No,
        _ if far => Counts::Far(send),
        Sure::Yes => Counts::Is(send),
        Sure::Maybe(named) => Counts::If(send, named),
        Sure::No => Counts::No,
    }
}

/// This fraction to so many places, and whether that's all of it.
fn rounded(top: i128, under: i128, places: usize) -> Option<(Number, bool)> {
    let one = 10i128.checked_pow(u32::try_from(places).ok()?)?;
    let top = top.checked_mul(one)?;
    let n = (top.checked_mul(2)?.checked_add(under * top.signum())?) / under.checked_mul(2)?;
    let sign = if n < 0 { "-" } else { "" };
    let (whole, part) = (n.abs() / one, n.abs() % one);
    let n = Number::read(&format!("{sign}{whole}.{part:0places$}"))?;
    Some((n, top % under == 0))
}

#[derive(Clone, Copy, PartialEq)]
enum Sure {
    Yes,
    /// Whether anything but hope says it's the same thing.
    Maybe(bool),
    No,
}
/// How a report's unit stands to what a bot counts.
struct Fit {
    sure: Sure,
    /// One of the report's is this many of the bot's, over that many.
    up: i128,
    down: i128,
    /// The scale that was given and the bot's own, when they differ.
    heat: Option<(char, char)>,
    plain: bool,
}
impl Fit {
    fn same(sure: Sure) -> Self {
        Fit {
            sure,
            up: 1,
            down: 1,
            heat: None,
            plain: true,
        }
    }
}

/// One word or two for the same thing: Viewer and viewers.
fn same(a: &str, b: &str) -> bool {
    let bare = |unit: &str| unit.to_ascii_lowercase().trim_end_matches('s').to_owned();
    !a.is_empty() && bare(a) == bare(b)
}
/// "votes" in "votes-for" and nothing in "for": what's left of a unit without
/// its side of the vote. None when it takes no side.
fn side(unit: &str) -> Option<String> {
    let low = unit.to_ascii_lowercase();
    let rest = FOR.iter().find_map(|side| low.strip_suffix(side))?;
    (rest.is_empty() || rest.ends_with('-')).then(|| rest.trim_end_matches('-').to_owned())
}

fn fit(w: &Value, given: &Given, own: &Given) -> Fit {
    let measure = st(&w["measure"]);
    if given.each > 1 && on_magnitude(w) {
        return Fit::same(Sure::No);
    }
    if given.of.is_empty() {
        // "8.4 million", with no word for what they are.
        return Fit::same(match (counts_things(w, false), currency(&own.of)) {
            (false, _) => Sure::No,
            (_, true) => Sure::Maybe(true),
            _ => Sure::Yes,
        });
    }
    if let Some(sure) = other_pounds(w, given, own) {
        return Fit::same(sure);
    }
    if same(&given.of, &own.of) {
        return Fit::same(Sure::Yes);
    }
    if given.of.split('-').take_while(|w| *w != "per").any(figure) {
        return Fit::same(Sure::No);
    }
    // One of every thousand is never one of every million.
    if let Some((a, b)) = per(&given.of).zip(per(&own.of))
        && !same(a.1, b.1)
    {
        return Fit::same(Sure::No);
    }
    // "6 inches of snow" is inches, and "6 votes in favor" is votes.
    let about = words_in(&format!("{measure}-{}", st(&w["event"])));
    let (unit, of) = given.of.split_once("-of-").unwrap_or((&given.of, ""));
    let named = |word: &str| {
        about
            .iter()
            .any(|w| w.starts_with(word) || word.starts_with(&**w))
    };
    let of = of.split('-').filter(|w| w.len() > 2).all(named);
    let counts = words_in(&format!("{measure}-{}", own.of));
    let has = |words: &[&str]| words.iter().any(|w| counts.iter().any(|own| own == w));
    let (mine, _) = own.of.split_once("-of-").unwrap_or((&own.of, ""));
    let mine = side(mine)
        .filter(|rest| !rest.is_empty())
        .unwrap_or(mine.to_owned());
    let favor = side(unit);
    let yes = about.iter().any(|w| {
        ["yes", "aye", "yea", "for", "favor", "favour"].contains(&w.trim_end_matches('s'))
            || w == "yes"
    });
    // "6 for" is 6 votes to a bot that counts the votes for something, and one
    // that counts those against may not want them.
    let vote = has(&["vote", "votes", "yes", "ayes", "favor", "favour"]);
    let unit = match &favor {
        Some(_) if has(&AGAINST) => return Fit::same(Sure::Maybe(false)),
        Some(rest) if rest.is_empty() && vote => &mine,
        Some(rest) => rest,
        None => unit,
    };
    let sure = match of && (favor.is_none() || yes) {
        true => Sure::Yes,
        false => Sure::Maybe(true),
    };
    let known = apart(unit).is_some_and(|at| apart(&mine) == Some(at));
    if same(unit, &mine) || known {
        return Fit::same(sure);
    }
    // 84 F to a bot that counts C.
    let heat = own_scale(w);
    if let Some((from, to)) = scale_of(unit).zip(heat) {
        let heat = (to != from).then_some((from, to));
        return Fit {
            heat,
            plain: heat.is_none(),
            ..Fit::same(sure)
        };
    }
    if let Some((up, down, plain)) = rate(unit, &mine) {
        return Fit {
            up,
            down,
            plain,
            ..Fit::same(sure)
        };
    }
    // "5 yes votes" to a rule about yes votes that counts votes.
    if same(&given.of, measure) {
        let inside = words_in(&mine).iter().all(|w| about.contains(w));
        return Fit::same(match inside {
            true => Sure::Yes,
            false => Sure::Maybe(true),
        });
    }
    let (theirs, kept) = (kinds(unit), kinds(&mine));
    let kept = kept
        .into_iter()
        .filter(|k| *k != Kind::Heat || heat.is_some());
    let kept = kept.collect::<Vec<_>>();
    // 200 tickets is never 200 percent.
    let share = theirs == [Kind::Percent] || kept == [Kind::Percent];
    if !share && (theirs.is_empty() || kept.is_empty()) {
        // "38 dollars" to a rule that has no unit.
        let none = decimal::unit_of(w).name.is_empty() && !theirs.is_empty();
        return Fit::same(Sure::Maybe(none));
    }
    let both = theirs
        .iter()
        .filter(|k| kept.contains(k))
        .collect::<Vec<_>>();
    Fit::same(match both.as_slice() {
        [] => Sure::No,
        // $8 can be 8 dollars of another country, and is never 8 euros.
        [Kind::Money] => match money(unit) == money(&mine) {
            true => Sure::Maybe(true),
            false => Sure::No,
        },
        // "5 m" to a bot that counts miles can be miles. A gallon isn't a liter,
        // and how many it is depends on the country.
        [one] if **one != Kind::Percent && unit != "m" && mine != "m" => Sure::No,
        _ => Sure::Maybe(false),
    })
}
/// What a unit counts and what it's out of: "deaths" and "million".
fn per(unit: &str) -> Option<(&str, &str)> {
    unit.split_once("-per-")
}
/// £4 to a bot about a weight in pounds, or 4 lb to one about a price in them.
fn other_pounds(w: &Value, given: &Given, own: &Given) -> Option<Sure> {
    let weight = |unit: &str| ["lbs", "lb"].contains(&unit.to_ascii_lowercase().as_str());
    let pounds = |unit: &str| weight(unit) || same(unit, "pounds");
    if !pounds(&given.of) || !pounds(&own.of) {
        return None;
    }
    let weighed = weight(&own.of)
        || words_in(st(&w["measure"]))
            .iter()
            .any(|w| w.starts_with("weigh"));
    match given.money {
        true if weighed => Some(Sure::No),
        true if !priced(w) => Some(Sure::Maybe(true)),
        false if weight(&given.of) && priced(w) => Some(Sure::No),
        _ => None,
    }
}
/// Whether what a rule measures can only be money.
pub(crate) fn priced(w: &Value) -> bool {
    let priced = [
        "price", "cost", "fee", "fare", "rent", "wage", "salary", "bid", "budget", "revenue",
        "gross", "profit", "sale", "raised", "bill",
    ];
    let about = words_in(st(&w["measure"]));
    let one =
        |w: &str| priced.contains(&w) || w.strip_suffix('s').is_some_and(|w| priced.contains(&w));
    about.iter().any(|w| one(w))
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Time,
    Length,
    Speed,
    Weight,
    Heat,
    Money,
    Percent,
    Volume,
    Area,
}
/// What a unit can measure. "m" is minutes or meters, and pounds are money or a
/// weight. Empty for a word that isn't here.
fn kinds(unit: &str) -> Vec<Kind> {
    let low = unit.to_ascii_lowercase();
    let part = ["percent", "percentage", "pct"];
    let has = |sizes: &[Measure]| sizes.iter().any(|size| size.0.contains(&&*low));
    let other = apart(unit).map(|at| APART[at].0);
    [
        (Kind::Time, sized(SIZES[0], unit).is_some()),
        (Kind::Length, has(MEASURES[0])),
        (Kind::Speed, has(MEASURES[1])),
        (
            Kind::Weight,
            has(MEASURES[2]) || has(BULK[0]) || other == Some(Kind::Weight),
        ),
        (Kind::Volume, has(BULK[1]) || other == Some(Kind::Volume)),
        (Kind::Area, other == Some(Kind::Area)),
        (Kind::Heat, scale_of(unit).is_some()),
        (Kind::Money, currency(unit)),
        (
            Kind::Percent,
            words_in(unit).iter().any(|w| part.contains(&w.as_str())),
        ),
    ]
    .into_iter()
    .filter_map(|(kind, is)| is.then_some(kind))
    .collect()
}
/// How many of `own` one of `given` is, as a fraction, and whether people write
/// the two together, as feet and inches.
fn rate(given: &str, own: &str) -> Option<(i128, i128, bool)> {
    let (given, own) = (given.to_ascii_lowercase(), own.to_ascii_lowercase());
    let beside = SIZES
        .iter()
        .find_map(|sizes| sized(sizes, &given).zip(sized(sizes, &own)));
    if let Some((a, b)) = beside {
        return Some((a.2.into(), b.2.into(), true));
    }
    // "5m" for a bot that counts miles is as likely to be miles.
    if given == "m" && own.starts_with("mi") {
        return None;
    }
    let weights = [MEASURES[2], BULK[0]].concat();
    let lists = [MEASURES[0], MEASURES[1], &weights, BULK[1]];
    lists.iter().find_map(|sizes| {
        let find = |unit: &str| Some(sizes.iter().find(|size| size.0.contains(&unit))?.1);
        let (up, down) = (find(&given)?, find(&own)?);
        Some((up, down, up == down))
    })
}

pub(crate) const DAY: u64 = 86_400;
/// How many seconds a unit of time has.
pub(crate) fn seconds_in(unit: &str) -> Option<u64> {
    match unit.to_ascii_lowercase().as_str() {
        "days" | "day" => Some(DAY),
        "hours" | "hour" | "hrs" | "hr" | "h" => Some(3600),
        "minutes" | "minute" | "mins" | "min" => Some(60),
        "seconds" | "second" | "secs" | "sec" => Some(1),
        _ => None,
    }
}

/// One unit: how it's written out, other ways people write it, and how many of
/// the smallest unit beside it one of it is.
pub(crate) type Size = (&'static str, &'static [&'static str], u64);
/// Units people use two of at once, as in 4 hours 45 minutes.
pub(crate) const SIZES: [&[Size]; 3] = [
    &[
        ("days", &["day"], DAY),
        ("hours", &["hour", "hrs", "hr", "h"], 3600),
        ("minutes", &["minute", "mins", "min", "m"], 60),
        ("seconds", &["second", "secs", "sec", "s"], 1),
    ],
    &[
        ("feet", &["foot", "ft"], 12),
        ("inches", &["inch", "in"], 1),
    ],
    &[
        ("pounds", &["pound", "lbs", "lb"], 16),
        ("ounces", &["ounce", "oz"], 1),
    ],
];
pub(crate) fn sized(sizes: &[Size], unit: &str) -> Option<Size> {
    let unit = unit.to_ascii_lowercase();
    let known = |s: &&Size| s.0 == unit || s.1.contains(&unit.as_str());
    sizes.iter().find(known).copied()
}

/// Dozens, thousands and millions, as people and news pages write them.
fn many(word: &str) -> Option<u64> {
    match word.to_ascii_lowercase().as_str() {
        "dozen" | "dozens" => Some(12),
        "hundred" | "hundreds" => Some(100),
        "thousand" | "thousands" => Some(1_000),
        "lakh" | "lakhs" | "lac" | "lacs" => Some(100_000),
        "mn" | "mln" | "million" | "millions" => Some(1_000_000),
        "crore" | "crores" => Some(10_000_000),
        "bn" | "bln" | "billion" | "billions" => Some(1_000_000_000),
        "tn" | "trn" | "trillion" | "trillions" => Some(1_000_000_000_000),
        _ => None,
    }
}
/// Whether a word only says how many: million, k or mil.
pub(crate) fn says_many(word: &str) -> bool {
    many(word).is_some() || short(word, true).is_some()
}

fn figure(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
}
/// "million-dollars" is a million of "dollars", "hundred-thousand" is both
/// multiplied, and "dollars" is one. In "deaths-per-million" a million is what
/// it's out of, so that's one of them.
fn unit_of_many(unit: &str) -> (u64, String) {
    let words = unit.split('-').collect::<Vec<_>>();
    let end = words.iter().position(|w| w.eq_ignore_ascii_case("per"));
    let (counts, per) = words.split_at(end.unwrap_or(words.len()));
    // "8 million 400 thousand" is two numbers, not 8 of a billion.
    if counts.iter().any(|w| figure(w)) {
        return (1, unit.into());
    }
    let each = counts
        .iter()
        .filter_map(|w| many(w))
        .try_fold(1u64, u64::checked_mul);
    let Some(each) = each else {
        return (1, unit.into());
    };
    let rest = counts.iter().filter(|w| many(w).is_none()).chain(per);
    (each, rest.copied().collect::<Vec<_>>().join("-"))
}

/// $98.4M, 5k and "2 billion" as the number, how many each one is, and whether
/// it's money. A small m or b is only a million or a billion after a $.
pub(crate) fn in_many(word: &str) -> Option<(Number, u64, bool)> {
    let bare = word.trim_start_matches(['$', '€', '£']);
    let money = bare.len() < word.len();
    let at = bare.find(|c: char| !c.is_ascii_digit() && !".-".contains(c))?;
    let (n, rest) = bare.split_at(at);
    let unit = rest.trim_start_matches([' ', '-']).replace(' ', "-");
    let (each, _) = letter(&unit, money).unwrap_or_else(|| unit_of_many(&unit));
    let n = Number::read(n.trim_end_matches('-'))?;
    (each > 1).then_some((n, each, money))
}

/// The country a unit's money is from, as far as its name says.
fn money(unit: &str) -> &'static str {
    let words = words_in(unit);
    let has = |names: &[&str]| {
        words
            .iter()
            .any(|w| names.contains(&w.strip_suffix('s').unwrap_or(w)))
    };
    let names = CURRENCIES.iter().find(|names| has(names));
    names.map_or("", |names| names[0])
}

/// Money by country, each with its other names.
const CURRENCIES: [&[&str]; 14] = [
    &["dollar", "usd", "cad", "aud", "nzd", "buck"],
    &["euro", "eur"],
    &["pound", "gbp"],
    &["peso"],
    &["yen"],
    &["yuan"],
    &["rupee"],
    &["real", "reais"],
    &["franc"],
    &["krona"],
    &["krone"],
    &["won"],
    &["cent"],
    &["money"],
];
/// Whether a unit is money. A $ says so, and without one, "8.4 million" can be
/// tickets, or dollars of another country.
fn currency(unit: &str) -> bool {
    !money(unit).is_empty()
}

/// The words of a name or a unit, in small letters.
pub(crate) fn words_in(name: &str) -> Vec<String> {
    let low = name.to_ascii_lowercase();
    let words = low.split(['-', '_', '.']).filter(|w| !w.is_empty());
    words.map(str::to_owned).collect()
}

/// Whether the rule is about how strong an earthquake is. Those are written
/// with an M, and 4.4M is never 4400000 of them.
pub(crate) fn on_magnitude(w: &Value) -> bool {
    let quake = |name: &str| {
        words_in(name).iter().any(|w| {
            ["magnitude", "magnitudes", "mag", "richter", "seismic"].contains(&w.as_str())
                || w.starts_with("quake")
                || w.starts_with("earthquake")
        })
    };
    let own = decimal::unit_of(w).name;
    // With a unit of its own, a quake in the event can be dollars or people.
    quake(st(&w["measure"])) || quake(&own) || (own.is_empty() && quake(st(&w["event"])))
}

/// Whether 5k can be 5000 to this bot and 4.4M can be 4400000: it counts money
/// or plain things. 5k on a distance is 5 kilometers, and no share or
/// temperature is in the thousands.
pub(crate) fn counts_things(w: &Value, money: bool) -> bool {
    things(w, &own(w).of, money)
}
/// The same for a rule of "9 m", which can be 9 million of what it measures.
pub(crate) fn may_count_things(w: &Value) -> bool {
    let own = decimal::unit_of(w).name.to_ascii_lowercase();
    match ["m", "mm", "b"].contains(&own.as_str()) {
        true => things(w, "", false),
        false => counts_things(w, false),
    }
}
/// The same, for what the unit says without its "million".
fn things(w: &Value, own: &str, money: bool) -> bool {
    if on_magnitude(w) {
        return false;
    }
    // "£5k" to a bot that counts pounds.
    if money && ["pounds", "pound"].contains(&own.to_ascii_lowercase().as_str()) {
        return true;
    }
    let size = |unit: &str| {
        SIZES.iter().any(|sizes| sized(sizes, unit).is_some())
            || MEASURES
                .iter()
                .any(|sizes| sizes.iter().any(|size| size.0.contains(&unit)))
    };
    let not = [
        "distance",
        "length",
        "height",
        "width",
        "depth",
        "weight",
        "elevation",
        "altitude",
        "thickness",
        "thick",
        "speed",
        "pace",
        "run",
        "race",
        "temperature",
        "temp",
        "degrees",
        "degree",
        "celsius",
        "fahrenheit",
        "percent",
        "percentage",
        "pct",
        "share",
        "rate",
        "ratio",
        "yard",
        "yards",
    ];
    let about = words_in(&format!("{}-{own}", st(&w["measure"])));
    let low = own.to_ascii_lowercase();
    !size(&low)
        && !about
            .iter()
            .any(|w| not.contains(&w.as_str()) || size(w) && w.len() > 1)
}

/// Whether a number is anywhere near the rule's. Further off, reading it as
/// thousands or millions is a guess.
pub(crate) fn near(ends: &[Number], n: Number) -> bool {
    let end = ends.iter().map(|end| end.size()).fold(0.0, f64::max);
    (0.05..=20.0).contains(&(n.size() / end))
}

/// The words for the two sides of a vote.
pub(crate) const FOR: [&str; 7] = ["for", "yes", "aye", "ayes", "yea", "in-favor", "in-favour"];
pub(crate) const AGAINST: [&str; 5] = ["against", "no", "nay", "nays", "opposed"];

/// 'F' for F, °F, degrees-F and Fahrenheit, 'C' for the same in Celsius, and 'K'
/// for kelvin. K by itself is left to `counts`, since it can be thousands.
/// "Degrees" alone could be either.
fn scale_of(unit: &str) -> Option<char> {
    let low = unit.to_ascii_lowercase();
    let bare = ["degrees", "degree", "deg", "°"]
        .into_iter()
        .find_map(|d| low.strip_prefix(d))
        .unwrap_or(&low);
    match bare.trim_matches(['-', ' ', '°']) {
        "f" | "fahrenheit" => Some('F'),
        "c" | "celsius" | "centigrade" => Some('C'),
        "kelvin" | "kelvins" => Some('K'),
        _ => None,
    }
}

/// The scale a rule counts in. "At least 30 c" is as likely to be cents or cups,
/// so a letter on its own is only degrees when the rule is about how hot it is.
pub(crate) fn own_scale(w: &Value) -> Option<char> {
    let own = decimal::unit_of(w).name;
    let scale = scale_of(&own)?;
    let names = format!("{}-{}", st(&w["measure"]), st(&w["event"])).to_ascii_lowercase();
    let about = |words: &[&str]| names.split(['-', '_', '.']).any(|w| words.contains(&w));
    let hot = [
        "temp",
        "temps",
        "temperature",
        "temperatures",
        "high",
        "highs",
        "low",
        "lows",
        "heat",
        "hottest",
        "warmest",
        "coldest",
        "weather",
        "fever",
    ];
    let not = [
        "price", "prices", "cost", "costs", "cents", "odds", "fee", "fees", "cups", "flour",
        "sugar", "grade",
    ];
    (own.len() > 1 || about(&hot) || (own != own.to_ascii_lowercase() && !about(&not)))
        .then_some(scale)
}

/// Units a report and a rule often disagree on, and how many of one small part
/// each is: a tenth of a millimeter, that an hour, and a sixteenth of a
/// hundredth of a milligram. An inch is 25.4 mm and a pound 0.45359237 kg, both
/// exactly.
pub(crate) type Measure = (&'static [&'static str], i128);
pub(crate) const MEASURES: [&[Measure]; 3] = [
    &[
        (
            &[
                "millimeters",
                "millimetres",
                "millimeter",
                "millimetre",
                "mm",
            ],
            10,
        ),
        (
            &[
                "centimeters",
                "centimetres",
                "centimeter",
                "centimetre",
                "cm",
                "cms",
            ],
            100,
        ),
        (&["meters", "metres", "meter", "metre", "m"], 10_000),
        (
            &[
                "kilometers",
                "kilometres",
                "kilometer",
                "kilometre",
                "km",
                "kms",
            ],
            10_000_000,
        ),
        (&["inches", "inch", "in"], 254),
        (&["feet", "foot", "ft"], 3_048),
        (&["yards", "yard", "yd", "yds"], 9_144),
        (&["miles", "mile", "mi"], 16_093_440),
    ],
    &[
        (
            &["mph", "miles-per-hour", "miles-an-hour", "mi-h"],
            16_093_440,
        ),
        (
            &[
                "km-h",
                "kph",
                "kmh",
                "kmph",
                "kilometers-per-hour",
                "kilometres-per-hour",
            ],
            10_000_000,
        ),
        (&["knots", "knot", "kt", "kts", "kn"], 18_520_000),
        (
            &["m-s", "mps", "meters-per-second", "metres-per-second"],
            36_000_000,
        ),
    ],
    &[
        (&["grams", "gram", "g"], 1_600_000),
        (
            &["kilograms", "kilogram", "kilos", "kilo", "kg", "kgs"],
            1_600_000_000,
        ),
        (&["ounces", "ounce", "oz"], 45_359_237),
        (&["pounds", "pound", "lbs", "lb"], 725_747_792),
        (&["stone", "stones", "st"], 10_160_469_088),
    ],
];

/// Units sold in the thousands, so 5k of them is 5000: weights beside the ones
/// above, and how much a thing holds, in milliliters.
const BULK: [&[Measure]; 2] = [
    &[(
        &[
            "tonnes",
            "tonne",
            "metric-tons",
            "metric-ton",
            "metric-tonnes",
        ],
        1_600_000_000_000,
    )],
    &[
        (
            &[
                "milliliters",
                "millilitres",
                "milliliter",
                "millilitre",
                "ml",
            ],
            1,
        ),
        (&["liters", "litres", "liter", "litre", "l"], 1_000),
    ],
];
/// Units whose size isn't the same everywhere, or that nothing here works out,
/// each with its other names. Ten of one are never ten of another.
const APART: [(Kind, &[&str]); 14] = [
    (Kind::Weight, &["tons", "ton"]),
    (Kind::Volume, &["gallons", "gallon", "gal"]),
    (Kind::Volume, &["quarts", "quart", "qt"]),
    (Kind::Volume, &["pints", "pint", "pt"]),
    (Kind::Volume, &["cups", "cup"]),
    (Kind::Volume, &["barrels", "barrel", "bbl"]),
    (Kind::Volume, &["fluid-ounces", "fluid-ounce", "fl-oz"]),
    (Kind::Area, &["acres", "acre"]),
    (Kind::Area, &["hectares", "hectare", "ha"]),
    (
        Kind::Area,
        &["square-feet", "square-foot", "sq-ft", "sqft", "sq-feet"],
    ),
    (
        Kind::Area,
        &["square-meters", "square-metres", "sq-m", "sqm"],
    ),
    (Kind::Area, &["square-miles", "square-mile", "sq-mi"]),
    (
        Kind::Area,
        &["square-kilometers", "square-kilometres", "sq-km"],
    ),
    (Kind::Area, &["square-yards", "square-yard", "sq-yd"]),
];
/// Which of those a unit is.
fn apart(unit: &str) -> Option<usize> {
    let unit = unit.to_ascii_lowercase();
    APART.iter().position(|(_, names)| names.contains(&&*unit))
}

/// A unit as people write it. A name can't keep the slash in km/h.
pub(crate) fn shown(unit: &str) -> String {
    match unit {
        "km-h" => "km/h".into(),
        "m-s" => "m/s".into(),
        _ => unit.replace('-', " "),
    }
}

/// The rule's own number, or both when it has two.
pub(crate) fn ends(d: &Value) -> Vec<Number> {
    let own = decimal::unit_of(&d["watch"]);
    let end = |k: &&str| match &d["rule"][*k] {
        Value::Null => None,
        end => Number::read(&decimal::text(&decimal::said(end, &own))),
    };
    ["target", "to"].iter().filter_map(end).collect()
}
