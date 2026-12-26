//! A dollar sign in a terminal. Typed as $98.4, a number reaches the program as
//! 8.4 from bash and .4 from zsh, and PowerShell drops $98 altogether. Read as
//! it came, it can turn a yes into a no. The page takes a $ as it is, so this
//! is only for the program.
use super::*;
use decimal::Number;
use line::{ends, holds, words_in};

const LEFT: &str = "the terminal removed it along with the start of the number";

const UNITS: [&str; 9] = [
    "dollars", "dollar", "usd", "cad", "aud", "bucks", "cents", "cent", "money",
];
/// What's measured, when it can only be money. "Sales" can be homes, tickets or
/// a percent, so it isn't here.
const MEASURES: [&str; 24] = [
    "price",
    "prices",
    "cost",
    "costs",
    "fee",
    "fees",
    "fare",
    "fares",
    "rent",
    "wage",
    "wages",
    "salary",
    "bid",
    "budget",
    "revenue",
    "gross",
    "earnings",
    "raised",
    "donations",
    "profit",
    "spending",
    "valuation",
    "jackpot",
    "prize",
];
/// Two words that mean money only side by side.
const PAIRS: [[&str; 2]; 2] = [["box", "office"], ["market", "cap"]];
/// With one of these beside it, a price or a cost is a percent or a count.
const NOT_MONEY: [&str; 12] = [
    "living",
    "index",
    "percent",
    "growth",
    "rate",
    "margin",
    "product",
    "consumer",
    "producer",
    "inflation",
    "votes",
    "count",
];

/// Whether this rule counts money. Its unit says so. Only a rule with no unit,
/// or none but "million", goes by what's measured.
fn money(measure: &str, unit: &str) -> bool {
    let unit = words_in(unit);
    let has = |list: &[&str], w: &String| list.contains(&w.as_str());
    let scale = |w: &String| super::counts::says_many(w);
    if unit.iter().any(|w| has(&UNITS, w)) || !unit.iter().all(scale) {
        return unit.iter().any(|w| has(&UNITS, w));
    }
    let measure = words_in(measure);
    !measure.iter().any(|w| has(&NOT_MONEY, w))
        && (measure.iter().any(|w| has(&MEASURES, w) || has(&UNITS, w))
            || measure.windows(2).any(|two| {
                PAIRS
                    .iter()
                    .any(|pair| two[0] == pair[0] && two[1] == pair[1])
            }))
}
fn counts_money(w: &Value) -> bool {
    money(st(&w["measure"]), &decimal::unit_of(w).name)
}
/// A $ that arrived was not dropped, as in "1500 $" or from Windows' older window.
fn arrived(words: &[String]) -> bool {
    words.iter().any(|w| w.contains('$'))
}
/// "at least 0 dollars" and the like, which $50 can turn into.
fn only_zero(goal: &Value) -> bool {
    ends(goal).iter().all(|end| *end == Number::ZERO)
}

/// A number with its start missing: 050 from $1050, .4 from $98.4, ",500" from
/// $1,500, "bash.50" from $0.50, and nothing at all.
fn no_start(word: &str) -> bool {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let mut all = word.chars();
    let first = all.next();
    let next = all.next();
    matches!(first, Some('.' | ',')) && digit(next)
        || first == Some('0') && (digit(next) || next == Some(','))
        || word.contains("sh.")
        || !word.contains(|c: char| c.is_ascii_digit())
}

/// Why a number can't be taken, when its start is missing.
fn cut(word: &str) -> String {
    let whole = match word.strip_prefix('.') {
        Some(rest) => format!(" For a number below 1, include the zero. Write 0.{rest}."),
        None => String::new(),
    };
    line::screen(&format!(
        "{word} looks incomplete. Nothing was saved.\nIf you typed a $, {LEFT}.\nType the full number again without the $.{whole}"
    ))
}

/// The refusal for a number that may have lost its start, with the question
/// first. 8.4M is refused with "write 8.4", and $98.4M arrives as 8.4M.
fn asks(refusal: String) -> String {
    line::once(&format!(
        "{}\n\n{refusal}",
        line::screen(&format!(
            "Nothing was saved. If you typed a $, {LEFT}.\nIn that case, type the full number again without the $. Otherwise, read on."
        ))
    ))
}

/// The rule's line, before it's read. `read` is what reading it gave.
pub(crate) fn rule(words: &[String], read: R) -> R {
    let words = words.iter().map(|w| line::plain(w)).collect::<Vec<_>>();
    let tail = words.get(3..).unwrap_or_default();
    let counts = tail.iter().map(String::as_str).collect::<Vec<_>>();
    let money = words
        .get(2)
        .is_some_and(|measure| money(measure, &unit_in(&counts)));
    let figures = |w: &&&str| w.contains(|c: char| c.is_ascii_digit());
    let numbers = counts.iter().filter(figures).collect::<Vec<_>>();
    if !money || arrived(&words) {
        return read;
    }
    match (read, numbers.iter().find(|w| no_start(w))) {
        (Ok(_), Some(word)) => Err(cut(word)),
        // $50 arrives as 0, and nearly every price is at least 0. A price below
        // 0 has happened, so that rule is made, and `made` asks about its 0.
        (Ok(goal), None) if goal["rule"]["op"] == "gte" && only_zero(&goal) => Err(cut("0")),
        (Err(refusal), short) => {
            let letter = numbers.iter().any(|w| line::in_many(w).is_some());
            let two = counts.iter().any(|w| ["between", "and"].contains(w));
            Err(
                match short.is_some() || letter || two || numbers.is_empty() {
                    true => asks(refusal),
                    false => refusal,
                },
            )
        }
        (read, None) => read,
    }
}

/// The words after the comparison that aren't numbers, as one unit.
fn unit_in(words: &[&str]) -> String {
    const OTHER: [&str; 14] = [
        "at",
        "least",
        "most",
        "at-least",
        "at-most",
        "more",
        "less",
        "than",
        "more-than",
        "less-than",
        "exactly",
        "between",
        "and",
        "to",
    ];
    let unit = words
        .iter()
        .filter(|w| !OTHER.contains(w) && !w.contains(|c: char| c.is_ascii_digit()));
    unit.copied().collect::<Vec<_>>().join("-")
}

/// Said once, when a bot about money is made. Nothing else can show that its
/// number lost a digit.
pub(crate) fn made(goal: &Value, words: &[String]) -> Option<String> {
    let check = match only_zero(goal) {
        true => "This rule's number is 0.",
        false => "Check the number in this rule.",
    };
    (counts_money(&goal["watch"]) && !arrived(words)).then(|| {
        line::screen(&format!(
            "{check} If you typed a $, {LEFT}.\nIf the number is wrong, make a bot with another name.\nUse the full number without the $."
        ))
    })
}

/// A report's line. `read` is what reading it gave.
pub(crate) fn report<T>(d: &Value, words: &[String], read: R<T>) -> R<T> {
    let value = words.iter().skip(1).find(|w| !w.starts_with("--"));
    let value = value.map(|w| line::minus(w.trim())).unwrap_or_default();
    if !counts_money(&d["watch"]) || arrived(words) || words.is_empty() {
        return read;
    }
    match read {
        Ok(_) if no_start(&value) => Err(cut(&value)),
        Err(refusal) if no_start(&value) || line::in_many(&value).is_some() => Err(asks(refusal)),
        read => read,
    }
}

/// 8.4 to a bot that needs 50 is a no, and 98.4 is a yes. It only asks when a
/// digit in front would change the answer, or when the rule's own number is 0.
/// `first` is the report this one replaces. If that number had the question too,
/// this is the person's answer, so it's taken.
pub(crate) fn told(
    d: &Value,
    r: &Value,
    first: Option<&Value>,
    words: &[String],
    name: &str,
) -> Option<String> {
    let w = &d["watch"];
    let same = r["unit"].is_null() || r["unit"] == w["unit"];
    let counts = r["status"] == "final" && r["source"] == w["source"] && same;
    if !counts || !counts_money(w) || decimal::unit_of(w).parts || arrived(words) {
        return None;
    }
    if only_zero(d) {
        // Once is enough. It's about the rule, and no report changes that.
        let once = st(&r["id"]).strip_prefix(st(&r["source"])) == Some("-1");
        return once.then(|| {
            line::screen(&format!(
                "The number in this rule is 0. If you typed a $ in the rule, {LEFT}.\nIf 0 is wrong, make a bot with another name.\nUse the full number without the $."
            ))
        });
    }
    let value = words.iter().skip(1).find(|w| !w.starts_with("--"))?.trim();
    let n = Number::read(value)?;
    let asked = first.is_some_and(|o| {
        let read = decimal::text(&decimal::said(&o["value"], &decimal::unit_of(o)));
        o["status"] == "final" && o["source"] == r["source"] && shorter(d, &read)
    });
    (!asked && shorter(d, value)).then(|| {
        line::screen(&format!(
            "Your bot read {n}. If you typed a $, {LEFT}.\nTo correct it, send the full number without the $.\n./botcore --bot tell {name} {} NUMBER --replaces {}",
            st(&r["source"]),
            st(&r["id"])
        ))
    })
}

/// Whether one more digit in front of this number would change the answer.
fn shorter(d: &Value, value: &str) -> bool {
    let answer = |n| holds(&d["rule"], &ends(d), n);
    let read = Number::read(value).filter(|n| *n >= Number::ZERO);
    read.is_some_and(|n| {
        (1..=9)
            .filter_map(|digit| Number::read(&format!("{digit}{value}")))
            .any(|more| answer(more) != answer(n))
    })
}
