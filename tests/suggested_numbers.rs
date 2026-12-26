//! Whenever a bot says "send 8.4", or the page offers a button that does, 8.4
//! must give the answer the report itself would give. This makes tens of
//! thousands of rules and reports, works out each report's true size without
//! any of Bot Core's code, reads every number the bot suggests, sends it, and
//! compares the answers. A suggestion in words this file can't read fails too,
//! so a new kind of message has to be added here before it can ship.
use serde_json::{Value, json};
use std::{cmp::Ordering, collections::HashMap};

#[allow(dead_code)]
#[path = "../browser-bot/src/lib.rs"]
mod page;

/// An exact fraction. The bottom is above zero.
#[derive(Clone, Copy, Debug)]
struct F(i128, i128);
impl F {
    fn new(top: i128, under: i128) -> F {
        let (mut a, mut b) = (top.abs(), under);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        F(top / a.max(1), under / a.max(1))
    }
    /// 8.4, -0.5 or 8400000.
    fn read(n: &str) -> Option<F> {
        let (sign, digits) = match n.strip_prefix('-') {
            Some(rest) => (-1, rest),
            None => (1, n),
        };
        let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
        let all = format!("{whole}{part}");
        let fine = !whole.is_empty() && all.bytes().all(|b| b.is_ascii_digit());
        let n = all.parse::<i128>().ok().filter(|_| fine)?;
        Some(F::new(sign * n, 10i128.pow(part.len() as u32)))
    }
    fn times(self, other: F) -> F {
        F::new(self.0 * other.0, self.1 * other.1)
    }
    fn plus(self, other: F) -> F {
        F::new(self.0 * other.1 + other.0 * self.1, self.1 * other.1)
    }
    fn cmp(self, other: F) -> Ordering {
        (self.0 * other.1).cmp(&(other.0 * self.1))
    }
    fn same(self, other: F) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
const ONE: F = F(1, 1);

/// A temperature by its last word, with a word for a change in it too. The bot
/// can't know which one the rule counts.
const EITHER: [&str; 2] = ["peak-warming-temperature", "low-after-the-drop"];

/// What a unit measures. A report in one kind is never a number of another.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Length,
    Weight,
    Time,
    Speed,
    Heat,
    /// Money of one country. Each has its own word.
    Money(&'static str),
    Percent,
    Volume,
    Area,
}
/// Every word for a unit in this file, with its kind, how many of the smallest
/// one it is, and what to add. Written from the definitions, not from Bot Core.
fn known(word: &str) -> Option<(Kind, F, F)> {
    use Kind::*;
    let zero = F(0, 1);
    let size = |kind, top, under| Some((kind, F::new(top, under), zero));
    match word.to_ascii_lowercase().as_str() {
        "mm" => size(Length, 1, 1),
        "cm" | "centimeters" => size(Length, 10, 1),
        "inches" | "inch" | "in" => size(Length, 254, 10),
        "feet" | "foot" | "ft" => size(Length, 3048, 10),
        "yards" => size(Length, 9144, 10),
        "meters" | "metres" => size(Length, 1_000, 1),
        "km" | "kilometers" => size(Length, 1_000_000, 1),
        "miles" => size(Length, 1_609_344, 1),
        "g" | "grams" => size(Weight, 1, 1),
        "kg" | "kilograms" => size(Weight, 1000, 1),
        "lb" | "lbs" | "pounds" | "pound" => size(Weight, 45_359_237, 100_000),
        "oz" | "ounces" | "ounce" => size(Weight, 45_359_237, 1_600_000),
        "seconds" | "second" => size(Time, 1, 1),
        "minutes" | "minute" => size(Time, 60, 1),
        "hours" | "hour" => size(Time, 3600, 1),
        "days" | "day" => size(Time, 86_400, 1),
        "km/h" | "km-h" => size(Speed, 1000, 3600),
        "mph" => size(Speed, 1_609_344, 3_600_000),
        "knots" => size(Speed, 1852, 3600),
        "m/s" | "m-s" => size(Speed, 1, 1),
        "f" => Some((Heat, ONE, zero)),
        "c" => Some((Heat, F(9, 5), F(32, 1))),
        "kelvin" => Some((Heat, F(9, 5), F(-45_967, 100))),
        "dollars" | "dollar" => size(Money("dollars"), 1, 1),
        "usd" => size(Money("usd"), 1, 1),
        "euros" | "euro" => size(Money("euros"), 1, 1),
        "yen" => size(Money("yen"), 1, 1),
        "cents" => size(Money("cents"), 1, 1),
        "percent" => size(Percent, 1, 1),
        "tonnes" => size(Weight, 1_000_000, 1),
        "ml" => size(Volume, 1, 1),
        "liters" => size(Volume, 1000, 1),
        "hectares" => size(Area, 1, 1),
        _ => None,
    }
}
/// Units that measure the same kind of thing as each other, in a size that
/// isn't the same everywhere, or that Bot Core doesn't work out. So many of one
/// is never so many of another.
fn apart(a: &str, b: &str) -> bool {
    use Kind::*;
    let kind = |word: &str| match word.to_ascii_lowercase().as_str() {
        "gallons" => Some(Volume),
        "tons" => Some(Weight),
        "acres" => Some(Area),
        word => known(word).map(|k| k.0),
    };
    let odd = ["gallons", "tons", "acres"];
    (odd.contains(&a) || odd.contains(&b)) && a != b && kind(a).is_some() && kind(b).is_some()
}
fn scale(word: &str) -> Option<i128> {
    match word {
        "dozen" => Some(12),
        "hundred" => Some(100),
        "K" | "thousand" => Some(1_000),
        "lakh" => Some(100_000),
        "M" | "million" | "mil" => Some(1_000_000),
        "crore" => Some(10_000_000),
        "B" | "billion" => Some(1_000_000_000),
        "trillion" => Some(1_000_000_000_000),
        _ => None,
    }
}
/// A hundred thousand is both, multiplied.
fn scales(words: &str) -> i128 {
    words.split(['-', ' ']).filter_map(scale).product()
}

/// So many of something, as a person says it: "8.4 million viewers" is
/// 8400000 of "viewers". Hours and minutes together are seconds.
#[derive(Clone, Debug)]
struct Said {
    n: F,
    of: String,
}
/// Reads an amount in words. `own` is the unit when it names none.
fn amount(text: &str) -> Option<Said> {
    let text = text.trim().replace(['−', '–'], "-");
    let (below, text) = match text.strip_suffix(" below zero") {
        Some(rest) => (-1, rest.to_owned()),
        None => (1, text),
    };
    let (money, text) = match text.chars().next()? {
        '$' => ("dollars", &text[1..]),
        '€' => ("euros", &text['€'.len_utf8()..]),
        _ => ("", &text[..]),
    };
    // "84F" and "13cm", with a space put back.
    let mut spaced = String::new();
    let mut last = ' ';
    for c in text.chars() {
        if (last.is_ascii_digit() && c.is_alphabetic()) || c == '%' {
            spaced.push(' ');
        }
        spaced.push_str(&if c == '%' {
            "percent".into()
        } else {
            c.to_string()
        });
        last = c;
    }
    let words = spaced
        .split([' ', '-'])
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>();
    let minus = if spaced.starts_with('-') { -1 } else { 1 };
    let figure = |w: &str| w.starts_with(|c: char| c.is_ascii_digit() || c == '.');
    let mut parts: Vec<(F, String)> = vec![];
    let mut i = 0;
    while i < words.len() {
        let digits = words[i].replace(',', "");
        let mut n = F::read(&digits)?;
        i += 1;
        let mut unit = vec![];
        while i < words.len() && !figure(words[i]) {
            match scale(words[i]) {
                Some(many) => n = n.times(F(many, 1)),
                None if words[i] != "and" => unit.push(words[i]),
                None => {}
            }
            i += 1;
        }
        parts.push((n, unit.join("-")));
    }
    let sign = F(minus * below, 1);
    match parts.as_slice() {
        [(n, unit)] => Some(Said {
            n: n.times(sign),
            of: if unit.is_empty() {
                money.into()
            } else {
                unit.clone()
            },
        }),
        // 4 hours 45 minutes, in the smaller unit.
        [(a, big), (b, small)] => {
            let (one, two) = (known(big)?, known(small)?);
            (one.0 == two.0).then(|| Said {
                n: a.times(one.1)
                    .times(F::new(two.1.1, two.1.0))
                    .plus(*b)
                    .times(sign),
                of: small.clone(),
            })
        }
        _ => None,
    }
}

/// A bot's rule, and what it counts.
#[derive(Clone, Debug)]
struct Bot {
    measure: &'static str,
    op: &'static str,
    ends: Vec<String>,
    unit: &'static str,
}
/// Whether a report's unit is what the bot counts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Match {
    /// The same thing, in the same size or another.
    Same,
    /// Only the person knows.
    Ask,
    /// 8 euros is never so many dollars, and 5 miles is never so many pounds.
    Never,
}
impl Bot {
    fn many(&self) -> i128 {
        scales(self.unit)
    }
    /// 10 for a bot that says 45 for 4.5, and reads a 6 with no point as 0.6.
    fn parts(&self) -> i128 {
        if self.unit.starts_with("tenths-of-") {
            10
        } else {
            1
        }
    }
    /// What it counts, without "million".
    fn thing(&self) -> String {
        let unit = match self.unit {
            "tenths-of-an-inch" => "inches",
            unit => unit.trim_start_matches("tenths-of-"),
        };
        let rest = unit.split('-').filter(|w| scale(w).is_none());
        match rest.collect::<Vec<_>>().join("-") {
            none if none.is_empty() => self.measure.into(),
            unit => unit,
        }
    }
    /// The rule's numbers, in the bot's own unit and size.
    fn ends(&self) -> Vec<F> {
        let end = |end: &String| F::read(end).unwrap().times(F(1, self.parts()));
        self.ends.iter().map(end).collect()
    }
    /// A number typed with no unit, which is in the bot's own unit and size.
    fn bare(&self, n: &str) -> Option<Said> {
        let part = if n.contains('.') { 1 } else { self.parts() };
        Some(Said {
            n: F::read(&n.replace(',', ""))?.times(F::new(self.many(), part)),
            of: self.thing(),
        })
    }
    fn line(&self) -> Vec<String> {
        let mut line = vec!["Office", "Friday", self.measure, self.op];
        line.push(&self.ends[0]);
        if let Some(to) = self.ends.get(1) {
            line.extend(["and", to]);
        }
        line.push(self.unit);
        line.retain(|w| !w.is_empty());
        line.into_iter().map(str::to_owned).collect()
    }
    /// 8,400,000 to a bot that counts million viewers is 8400000 million as the
    /// bot reads it, and 8.4 as people write it. So it can't be sure which.
    fn size_is_clear(&self, typed: &str, real: &Said) -> Result<(), String> {
        let alone = !named(typed);
        let counts = self.size(real);
        let size = |n: F| n.0.unsigned_abs() as f64 / n.1.unsigned_abs() as f64;
        let end = self.ends().into_iter().map(size).fold(0.0, f64::max);
        let odd = alone && self.many() > 1 && size(counts) >= 1000.0 && size(counts) > 20.0 * end;
        match odd {
            true => Err("the size isn't clear, and it doesn't ask".into()),
            false => Ok(()),
        }
    }
    fn matches(&self, of: &str) -> Match {
        let thing = self.thing();
        let bare = |w: &str| w.to_ascii_lowercase().trim_end_matches('s').to_owned();
        if of.is_empty() || bare(of) == bare(&thing) || bare(of) == bare(self.measure) {
            return Match::Same;
        }
        if apart(of, &thing) {
            return Match::Never;
        }
        match (known(of), known(&thing)) {
            (Some((Kind::Money(a), ..)), Some((Kind::Money(b), ..))) => {
                match [a, b].iter().all(|m| ["dollars", "usd"].contains(m)) {
                    true => Match::Ask,
                    false => Match::Never,
                }
            }
            (Some(a), Some(b)) if a.0 == b.0 => Match::Same,
            (Some(_), Some(_)) => Match::Never,
            _ => Match::Ask,
        }
    }
    /// What to add to a temperature. A change in one has nothing to add: 9 F of
    /// it is 5 C.
    fn zero(&self, add: F) -> F {
        let moves = ["change", "drop", "rise", "minus"];
        let still = EITHER.contains(&self.measure);
        match !still && moves.iter().any(|w| self.measure.contains(w)) {
            true => F(0, 1),
            false => add,
        }
    }
    /// 5 degrees above normal is a change, and the air above the lake isn't. The
    /// bot can't know which this is.
    fn unclear(&self, of: &str) -> bool {
        let heat = |unit: &str| known(unit).is_some_and(|k| k.0 == Kind::Heat);
        let vague = self.measure.contains("above")
            || self.measure == "reading"
            || EITHER.contains(&self.measure);
        let own = self.thing();
        vague && heat(of) && heat(&own) && !of.eq_ignore_ascii_case(&own)
    }
    /// This amount as a number in the bot's own unit and size.
    fn size(&self, said: &Said) -> F {
        let many = F(1, self.many());
        match (known(&said.of), known(&self.thing())) {
            (Some(a), Some(b)) if a.0 == b.0 => {
                let (add, less) = (self.zero(a.2), self.zero(b.2));
                let least = said.n.times(a.1).plus(add);
                let less = F(-less.0, less.1);
                least.plus(less).times(F::new(b.1.1, b.1.0)).times(many)
            }
            _ => said.n.times(many),
        }
    }
    /// The answer for a number in the bot's own unit and size.
    fn says(&self, n: F) -> &'static str {
        let ends = self.ends();
        let ends = ends.iter().map(|end| n.cmp(*end)).collect::<Vec<_>>();
        let yes = match self.op {
            "at-least" => ends[0].is_ge(),
            "more-than" => ends[0].is_gt(),
            "at-most" => ends[0].is_le(),
            "less-than" => ends[0].is_lt(),
            "between" => ends[0].is_ge() && ends[1].is_le(),
            _ => ends[0].is_eq(),
        };
        if yes { "YES" } else { "NO" }
    }
}

/// What the bot says to a report typed now.
fn reply(bot: &Bot, report: &[String]) -> Value {
    said(bot, report, 0)
}
/// What it says to one it already had, as when a saved bot opens.
fn kept(bot: &Bot, report: &[String]) -> Value {
    said(bot, report, 1)
}
fn said(bot: &Bot, report: &[String], new: usize) -> Value {
    let q = json!({"schema":"bc.bot.web/1","name":"my-bot","rule":bot.line(),"reports":[report],"new":new});
    let reply = page::request(q.to_string().as_bytes());
    match reply["ok"] == true {
        true => reply["result"]["steps"][0].clone(),
        false => reply,
    }
}
fn answers(step: &Value) -> bool {
    !step["used"].as_array().is_none_or(Vec::is_empty)
}

/// The number at the start of these words, without a full stop after it.
fn leading(text: &str) -> Option<&str> {
    let end = text.find(|c: char| !(c.is_ascii_digit() || "+-.,".contains(c)));
    let n = text[..end.unwrap_or(text.len())].trim_end_matches(['.', ',']);
    n.contains(|c: char| c.is_ascii_digit()).then_some(n)
}
/// The same with the unit after it, as a person would copy it.
fn to_copy(text: &str) -> Option<&str> {
    let n = leading(text)?;
    let rest = &text[n.len()..];
    let stops = [". ", ", ", " instead", " if ", " or ", " [", " for "];
    let end = stops.iter().filter_map(|stop| rest.find(stop)).min();
    let rest = rest[..end.unwrap_or(rest.len())].trim_end_matches(['.', ',']);
    Some(&text[..n.len() + rest.len()])
}
/// Whether an amount says what it's of.
fn named(text: &str) -> bool {
    text.contains(|c: char| c.is_alphabetic() || "$€%".contains(c))
}
/// Every sentence that tells a person to send or write a number, with it.
fn told(message: &str) -> Vec<(String, String)> {
    let mut lines = vec![];
    let mut words = String::new();
    for line in message.lines() {
        // The line to type goes with the sentence before it.
        match line.strip_prefix("./botcore --bot tell my-bot Office ") {
            Some(n) => words += &format!(" [send {n}]"),
            None if line.starts_with("./botcore") => {}
            None => words += &format!(" {line}"),
        }
    }
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    // A sentence ends at a full stop with a capital after it.
    let mut start = 0;
    let marks = words.as_bytes();
    for i in 0..marks.len() {
        let end = i + 1 == marks.len()
            || marks[i] == b'.' && marks[i + 1] == b' ' && marks[i + 2].is_ascii_uppercase();
        if end {
            lines.push(words[start..=i].trim().to_owned());
            start = i + 1;
        }
    }
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        let low = line.to_lowercase();
        for way in [
            "send only ",
            "send it again as ",
            "write only ",
            "write ",
            "send ",
        ] {
            for (at, _) in low.match_indices(way) {
                let part = at > 0 && low.as_bytes()[at - 1].is_ascii_alphabetic();
                let rest = &line[at + way.len()..];
                // "Write 4 minutes 45 seconds as 285 seconds." suggests the second.
                let rest = rest
                    .split_once(" as ")
                    .filter(|(_, n)| to_copy(n).is_some())
                    .map_or(rest, |(_, n)| n);
                if let Some(n) = to_copy(rest).filter(|_| !part) {
                    // The line to type belongs to the question before it, and so
                    // does "For a temperature, that's 5 degrees. Send 5."
                    let before = i.checked_sub(1).map_or("", |i| &lines[i]);
                    let whole = match line.starts_with("Send it again and say so")
                        || line.starts_with("Send ") && before.starts_with("For a ")
                    {
                        true => format!("{before} {line}"),
                        false => line.clone(),
                    };
                    out.push((n.to_owned(), whole));
                }
            }
        }
    }
    out
}

/// What one report is, in words this file can read, and how the bot took it.
struct Report {
    words: Vec<String>,
    /// "8.4 million viewers", however it was typed.
    typed: String,
    /// Its other reading, when its comma can be a decimal point.
    point: Option<String>,
}
#[derive(Default)]
struct Tally {
    reports: usize,
    numbers: usize,
    buttons: usize,
    /// Reports it asked about before it recorded anything.
    asked: usize,
    /// Numbers it suggested and then asked about.
    again: usize,
    wrong: Vec<String>,
}
/// One bot, and the answer it gives to each number sent to it.
struct Trial<'a> {
    bot: &'a Bot,
    /// Reports made so far, and how many to make for each one tried.
    made: usize,
    each: usize,
    /// The answer, or the question in place of one.
    gives: HashMap<String, Given>,
    tally: Tally,
}
/// What a number gives when it's sent.
#[derive(Clone)]
enum Given {
    Answer(String),
    /// It asks once more, and this is what to send if the number is right.
    Asks(String),
    Nothing,
}
impl Trial<'_> {
    fn gives(&mut self, n: &str) -> Given {
        let given = self.gives.entry(n.to_owned()).or_insert_with(|| {
            let said = reply(self.bot, &["Office".into(), n.into()]);
            let last = || told(said["message"].as_str()?).pop();
            match (answers(&said), said["asks"] == true) {
                (true, _) => Given::Answer(said["verdict"].as_str().unwrap().to_owned()),
                (false, true) => last().map_or(Given::Nothing, |(n, _)| Given::Asks(n)),
                (false, false) => Given::Nothing,
            }
        });
        given.clone()
    }
    /// Sends this number, and compares the answer with the one `meant` has.
    fn same(&mut self, n: &str, meant: &Said, what: &str) -> Result<(), String> {
        let want = self.bot.says(self.bot.size(meant));
        let got = match self.gives(n) {
            Given::Asks(again) if what.contains("button") => {
                return Err(format!(
                    "{what}: {n}, and then the bot asks about it: {again}"
                ));
            }
            // "If the rule means feet too, send only 5.5" may be asked about, as
            // any 5.5 is. Its own way out has to give the answer.
            Given::Asks(again) => {
                self.tally.again += 1;
                self.gives(&again)
            }
            got => got,
        };
        match got {
            Given::Answer(got) if got == want => Ok(()),
            Given::Answer(got) => Err(format!("{what}: {n} gives {got}, and it should be {want}")),
            Given::Asks(again) => Err(format!("{what}: {n} is asked about twice: {again}")),
            Given::Nothing => Err(format!(
                "{what}: {n} gives nothing, and it should be {want}"
            )),
        }
    }
    fn try_one(&mut self, report: &Report) {
        self.made += 1;
        if !self.made.is_multiple_of(self.each) {
            return;
        }
        self.tally.reports += 1;
        if let Err(why) = self.check(report) {
            let (rule, said) = (self.bot.line()[2..].join(" "), report.words.join(" | "));
            self.tally
                .wrong
                .push(format!("{rule} <- {said}\n    {why}"));
        }
    }
    /// Checks everything the bot suggests for one report.
    fn check(&mut self, report: &Report) -> Result<(), String> {
        let bot = self.bot;
        let mut line = vec!["Office".to_owned()];
        line.extend(report.words.iter().cloned());
        let said = reply(bot, &line);
        let message = said["message"].as_str().unwrap_or_default();
        let read = |text: &str| match named(text) {
            true => amount(text),
            false => bot.bare(text),
        };
        let real = read(&report.typed).ok_or("this test can't read its own report")?;
        let fits = bot.matches(&real.of);
        if said["asks"] == true {
            self.tally.asked += 1;
            // A bot that already had it still opens, with the same answer as
            // ever and the question beside it.
            let had = kept(bot, &line);
            let want = bot.says(bot.size(&real));
            if answers(&had) && (had["verdict"] != want || !had["asks"].is_string()) {
                return Err(format!("a saved bot gives {} for it", had["verdict"]));
            }
        }
        // Counted as it was typed, so there's no question left to ask.
        if answers(&said) {
            let (want, got) = (bot.says(bot.size(&real)), &said["verdict"]);
            if fits != Match::Same || got != want {
                return Err(format!("it counted this as {got}, and it should be {want}"));
            }
            if !said["asks"].is_null() || message.contains("If ") {
                return Err(format!("it answers {got}, and then it asks"));
            }
            // A report of 0.61 can be a share of 1.
            let whole = real.n.times(F(100, 1));
            let part = !named(&report.typed) && bot.unit == "percent" && real.n.cmp(ONE).is_lt();
            let end = bot.ends().iter().any(|end| {
                let times = whole
                    .times(F(1, 1))
                    .times(F::new(end.1, end.0.abs().max(1)));
                times.cmp(F(1, 2)).is_gt() && times.cmp(F(2, 1)).is_lt()
            });
            let turns = bot.says(whole) != want;
            if part && end && turns {
                return Err("it doesn't ask whether this is a share of 1".into());
            }
        }
        if let Some(n) = said["send"].as_str() {
            self.tally.buttons += 1;
            if fits != Match::Same || message.contains("If ") || bot.unclear(&real.of) {
                return Err(format!("a button for {n}, and only the person knows"));
            }
            // 5 3/8 is 5.375, and never 5375.
            let what = match named(&report.typed) || report.words[0].contains('/') {
                true => "the button",
                false => "the button for a number alone",
            };
            self.same(n, &real, what)?;
            self.bot.size_is_clear(&report.typed, &real)?;
        }
        // "8.4B usually means 8400 million dollars" gives no number to send, and it
        // still has to be the right size.
        let flat = message.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some((_, rest)) = flat.split_once("usually means ") {
            let n = leading(rest).and_then(F::read).ok_or("usually what?")?;
            if fits != Match::Never && !n.same(bot.size(&real)) {
                return Err(format!("it isn't usually that: {flat}"));
            }
        }
        for (n, words) in told(message) {
            self.tally.numbers += 1;
            self.sentence(&n, &words, &real, fits, report)?;
        }
        Ok(())
    }
    /// Checks one number in one sentence.
    fn sentence(
        &mut self,
        n: &str,
        words: &str,
        real: &Said,
        fits: Match,
        report: &Report,
    ) -> Result<(), String> {
        let bot = self.bot;
        let until = |from: &str, to: &str| {
            let (_, rest) = words.split_once(from)?;
            Some(rest.split_once(to)?.0.to_owned())
        };
        let read = |text: Option<String>| text.as_deref().and_then(amount);
        let bad = |why: &str| Err(format!("{why}: {words}"));
        if words.starts_with("For a change in temperature, ") {
            // The rule may be read either way, so this is another rule's number.
            let change = Bot {
                measure: "temperature-change",
                ..bot.clone()
            };
            let meant = Said {
                n: change.size(real).times(F(bot.many(), 1)),
                of: bot.thing(),
            };
            return self.same(n, &meant, "as a change");
        }
        let right = [
            " is right, send ",
            "If it rose, send ",
            "If it said ",
            "If the comma separates thousands, send ",
        ];
        if words.starts_with("If ") && right.iter().any(|w| words.contains(w)) {
            return self.same(n, real, "if it's right");
        }
        let same = [
            "If your rule counts from midnight, send ",
            " on the day your rule starts, send ",
            "For the start of the day, send ",
        ];
        if same.iter().any(|w| words.contains(w)) {
            return self.same(n, real, "from midnight");
        }
        let next = ["For the next day, send ", "For the end of the day, send "];
        if next.iter().any(|w| words.contains(w)) {
            let meant = Said {
                n: real.n.plus(F(1440, 1)),
                of: real.of.clone(),
            };
            return self.same(n, &meant, "a day later");
        }
        if words.contains(" below zero, ") {
            let below = Said {
                n: F(-real.n.0, real.n.1),
                of: real.of.clone(),
            };
            return self.same(n, &below, "if it's below zero");
        }
        if words.contains("If the report gave a share of 1") {
            let whole = Said {
                n: real.n.times(F(100, 1)),
                of: real.of.clone(),
            };
            return self.same(n, &whole, "as a share of 1");
        }
        if words.contains("If the report said ") {
            let mut meant = read(until("If the report said ", ", "))
                .ok_or(format!("this test can't read that amount: {words}"))?;
            // 59 percent is a share of 0.59.
            if bot.measure == "vote-share" && meant.of == "percent" {
                (meant.n, meant.of) = (meant.n.times(F(1, 100)), String::new());
            }
            if bot.matches(&meant.of) != Match::Same {
                return bad("it asks about a unit the bot doesn't count");
            }
            return self.same(n, &meant, "if the report said that");
        }
        if let Some((_, n)) = words
            .strip_prefix("Write ")
            .and_then(|w| w.split_once(" as "))
        {
            // Two units made one, in the smaller of them, whatever the bot counts.
            let one = to_copy(n).and_then(amount).ok_or("unread amount")?;
            let sizes = known(&one.of).zip(known(&real.of));
            let (one_is, real_is) = sizes.ok_or("this test doesn't know the units")?;
            if one_is.0 != real_is.0 || !one.n.times(one_is.1).same(real.n.times(real_is.1)) {
                return bad("the one number isn't the same size");
            }
            return Ok(());
        }
        if words.starts_with("For a temperature, ") {
            return self.same(n, real, "as a temperature");
        }
        if words.starts_with("For ") {
            let meant = read(until("For ", ", write")).ok_or(format!("unread: {words}"))?;
            return self.same(n, &meant, "for that time");
        }
        if fits == Match::Never {
            return bad("this unit is never what the bot counts");
        }
        if words.contains(" comma is a decimal point, ") {
            let point = report.point.as_deref().ok_or("there's no comma")?;
            let point = match point.contains(char::is_alphabetic) {
                true => amount(point),
                false => bot.bare(point),
            };
            return self.same(n, &point.ok_or("unread point")?, "as a decimal point");
        }
        if let Some(p) = read(until("If ", " is the same as ")) {
            let q = read(until(" is the same as ", ", send only")).ok_or("no second amount")?;
            // Whatever the two units are, the sizes have to agree.
            let sizes = |s: &Said| match (known(&s.of), known(&bot.thing())) {
                (Some(a), Some(b)) if a.0 == b.0 => bot.size(s),
                _ => s.n.times(F(1, bot.many())),
            };
            if !sizes(&p).same(sizes(&q)) || !sizes(&p).same(sizes(real)) {
                return bad("the two amounts aren't the same size");
            }
            return self.same(n, &p, "if they're the same thing");
        }
        if words.contains("If your rule counts how far it fell") {
            let fell = Said {
                n: F(-real.n.0, real.n.1),
                of: real.of.clone(),
            };
            return self.same(n, &fell, "as a fall");
        }
        if words.starts_with("If ") || words.contains(" If ") {
            return bad("a question this test can't read");
        }
        if fits != Match::Same {
            return bad("it's sure, and only the person knows");
        }
        bot.size_is_clear(&report.typed, real)?;
        self.same(n, real, "as it says")
    }
}

/// The rule numbers and units to try. A bot for "viewers" counts what its unit
/// says, or viewers when it has none.
const BOTS: [(&str, &str, &[&str]); 71] = [
    ("viewers", "", &["9", "4500", "9000000"]),
    ("viewers", "viewers", &["9", "4500", "9000000"]),
    ("viewers", "million-viewers", &["9", "0.5", "98.4"]),
    ("viewers", "thousand-viewers", &["9", "8500", "1.25"]),
    ("viewers", "million", &["9", "0.5", "98.4"]),
    ("tickets", "million", &["9", "12.5"]),
    ("tickets", "thousand", &["9", "450"]),
    ("tickets", "tickets", &["200", "4500", "9000000"]),
    ("people", "people", &["12", "1200", "1000000"]),
    ("votes", "votes", &["6", "4440", "250000"]),
    ("points", "points", &["7", "47.5", "1000"]),
    ("revenue", "dollars", &["0", "12.5", "1000", "9000000"]),
    ("revenue", "thousand-dollars", &["9", "9000", "2.5"]),
    ("revenue", "million-dollars", &["9", "0.75", "98.4"]),
    ("revenue", "billion-dollars", &["9", "1.2"]),
    ("revenue", "million-usd", &["9", "98.4"]),
    ("revenue", "euros", &["1.5", "1000", "9000000"]),
    ("revenue", "million-euros", &["9", "0.75"]),
    ("snowfall", "inches", &["0", "5", "0.25"]),
    ("snowfall", "cm", &["13", "2.5"]),
    ("rainfall", "mm", &["25", "2000"]),
    ("height", "feet", &["6", "5.5", "1000"]),
    ("distance", "miles", &["26.2", "3"]),
    ("distance", "km", &["5", "42.195", "1000"]),
    ("distance", "meters", &["100", "1500"]),
    ("weight", "kg", &["2", "90.5"]),
    ("weight", "pounds", &["7", "200", "4.4"]),
    ("weight", "ounces", &["12", "100"]),
    ("high-temperature", "F", &["90", "32", "-5"]),
    ("high-temperature", "C", &["30", "0", "-10", "37.5"]),
    ("temperature-change", "C", &["3", "-2.5"]),
    ("temperature-drop", "F", &["9"]),
    ("temperature-rise", "C", &["12"]),
    ("high-minus-low", "F", &["20"]),
    ("change-in-the-high", "C", &["3"]),
    ("peak-warming-temperature", "C", &["3"]),
    ("low-after-the-drop", "F", &["20"]),
    ("degrees-above-normal", "C", &["3"]),
    ("reading", "F", &["70"]),
    ("temperature", "kelvin", &["300"]),
    ("vote-share", "", &["0.6"]),
    ("wind", "mph", &["40", "74"]),
    ("wind", "km-h", &["65", "118.5"]),
    ("wait", "hours", &["4.5", "2", "48"]),
    ("wait", "minutes", &["90", "130", "4.5"]),
    ("wait", "seconds", &["7800", "10"]),
    ("wait", "days", &["3", "0.5"]),
    ("growth", "percent", &["5", "2.5", "60", "-5"]),
    ("price-drop", "percent", &["5", "0.5"]),
    ("price-change", "percent", &["-5", "-0.5"]),
    ("price-drop", "dollars", &["10", "2500"]),
    ("snowfall", "tenths-of-an-inch", &["45", "120"]),
    ("goals", "tenths-of-goals", &["55"]),
    ("minutes", "", &["90", "4.5"]),
    ("revenue", "M-dollars", &["9", "98.4"]),
    ("viewers", "M", &["9", "98.4"]),
    ("viewers", "K", &["9", "8500"]),
    ("tickets", "percent", &["50"]),
    ("viewers", "mil", &["9"]),
    ("revenue", "trillion-dollars", &["2"]),
    ("viewers", "hundred-thousand", &["9"]),
    ("viewers", "lakh-viewers", &["9"]),
    ("viewers", "crore", &["9", "1.5"]),
    ("tickets", "hundred-tickets", &["3"]),
    ("tickets", "dozen", &["3", "250"]),
    ("water", "liters", &["5", "9000000"]),
    ("water", "ml", &["750"]),
    ("water", "gallons", &["15"]),
    ("weight", "tonnes", &["5"]),
    ("weight", "tons", &["5"]),
    ("size", "acres", &["5"]),
];
/// The units a report comes in, and whether it's typed as thousands, millions
/// or billions of them.
const REPORTS: [(&str, &[&str]); 43] = [
    ("", &["", "thousand", "million", "billion"]),
    (
        "viewers",
        &[
            "",
            "hundred",
            "thousand",
            "hundred-thousand",
            "lakh",
            "million",
            "mil",
            "crore",
            "billion",
        ],
    ),
    ("viewer", &[""]),
    ("tickets", &["", "dozen", "hundred", "thousand", "million"]),
    ("people", &["", "thousand", "million"]),
    ("likes", &["", "million"]),
    ("votes", &["", "thousand"]),
    ("points", &[""]),
    (
        "dollars",
        &["", "thousand", "million", "billion", "trillion"],
    ),
    ("USD", &["", "million"]),
    ("euros", &["", "million"]),
    ("cents", &[""]),
    ("yen", &["", "million"]),
    ("inches", &[""]),
    ("feet", &[""]),
    ("yards", &[""]),
    ("mm", &[""]),
    ("cm", &[""]),
    ("meters", &[""]),
    ("km", &[""]),
    ("miles", &[""]),
    ("grams", &[""]),
    ("kg", &[""]),
    ("lb", &[""]),
    ("oz", &[""]),
    ("F", &[""]),
    ("C", &[""]),
    ("kelvin", &[""]),
    ("mph", &[""]),
    ("km-h", &[""]),
    ("knots", &[""]),
    ("days", &[""]),
    ("hours", &[""]),
    ("minutes", &[""]),
    ("seconds", &[""]),
    ("percent", &[""]),
    ("tons", &["", "thousand"]),
    ("tonnes", &["", "thousand"]),
    ("ml", &[""]),
    ("liters", &["", "million"]),
    ("gallons", &["", "million"]),
    ("acres", &[""]),
    ("hectares", &[""]),
];

/// 1234567.5 with its thousands grouped.
fn grouped(n: &str) -> String {
    let (sign, digits) = n.strip_prefix('-').map_or(("", n), |n| ("-", n));
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    let point = if part.is_empty() { "" } else { "." };
    format!("{sign}{out}{point}{part}")
}
/// A fraction to this many places, as people round.
fn round(n: F, places: u32) -> Option<String> {
    let ten = 10i128.pow(places);
    let twice = n.0 * ten * 2 + n.1 * n.0.signum();
    let all = twice / (2 * n.1);
    let digits = format!("{:0>1$}", all.abs(), places as usize + 1);
    let (whole, part) = digits.split_at(digits.len() - places as usize);
    let sign = if all < 0 { "-" } else { "" };
    let n = match part.trim_end_matches('0') {
        "" => format!("{sign}{whole}"),
        part => format!("{sign}{whole}.{part}"),
    };
    (whole.len() <= 10 && n != "0" || all == 0).then_some(n)
}

/// Every way of typing `n` of these: apart, in one box, and joined.
fn ways(n: &str, many: &str, unit: &str) -> Vec<Report> {
    let join = |words: &[&str], by: &str| {
        let words = words.iter().filter(|w| !w.is_empty()).copied();
        words.collect::<Vec<_>>().join(by)
    };
    let typed = join(&[n, many, unit], " ");
    let mut all = vec![];
    let mut add = |words: &[&str], point: Option<String>| {
        let words = words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        all.push(Report {
            words,
            typed: typed.clone(),
            point,
        });
    };
    let after = join(&[many, unit], "-");
    if after.is_empty() {
        add(&[n], None);
    } else {
        add(&[n, &after], None);
        add(&[&typed], None);
        if many.is_empty() && unit.len() <= 2 {
            add(&[&format!("{n}{unit}")], None);
        }
    }
    let letter = match many {
        "thousand" => "K",
        "million" => "M",
        "billion" => "B",
        _ => "",
    };
    if !letter.is_empty() {
        if unit.is_empty() {
            add(&[&format!("{n}{letter}")], None);
            add(&[n, letter], None);
        } else {
            add(&[&format!("{n}{letter}"), unit], None);
            add(&[&format!("{n}{letter} {unit}")], None);
            add(&[n, &format!("{letter}-{unit}")], None);
        }
    }
    // 8 million 400 thousand is one amount, and it has two size words.
    if let ("million", Some((whole, part))) = (many, n.split_once('.'))
        && part.len() <= 3
        && whole != "0"
    {
        let part = format!("{part:0<3}");
        let part = part.trim_start_matches('0');
        let both = join(&[whole, "million", part, "thousand", unit], " ");
        add(&[&both], None);
        add(&[whole, &both[whole.len() + 1..].replace(' ', "-")], None);
    }
    let short = many.is_empty() || !letter.is_empty();
    if unit == "dollars" && short && !n.starts_with('-') {
        add(&[&format!("${n}{letter}")], None);
    }
    let commas = grouped(n);
    if commas != n && many.is_empty() {
        // 4,512 can be 4.512. 1,234,567 and 4,512.5 can't.
        let point = (commas.matches(',').count() == 1 && !commas.contains('.'))
            .then(|| join(&[&commas.replace(',', "."), unit], " "));
        if unit.is_empty() {
            add(&[&commas], point);
        } else {
            add(&[&format!("{commas} {unit}")], point.clone());
            add(&[&commas, unit], point);
        }
    }
    all
}

/// 5.125 written the way half the world writes it, which is also how the other
/// half writes 5125.
fn with_a_comma(n: &str, unit: &str) -> Vec<Report> {
    let digits = n.strip_prefix('-').unwrap_or(n);
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    if part.len() != 3 || whole.len() > 3 || whole == "0" {
        return vec![];
    }
    let (comma, all) = (n.replace('.', ","), n.replace('.', ""));
    let mut words = vec![vec![format!("{comma} {unit}").trim().to_owned()]];
    if !unit.is_empty() {
        words.push(vec![comma, unit.to_owned()]);
    }
    let report = |words| Report {
        words,
        typed: format!("{all} {unit}").trim().to_owned(),
        point: Some(format!("{n} {unit}").trim().to_owned()),
    };
    words.into_iter().map(report).collect()
}

/// Every rule, with the number of a range's far end.
fn bots() -> Vec<Bot> {
    let mut all = vec![];
    for (measure, unit, targets) in BOTS {
        for target in targets {
            let end = F::read(target).unwrap();
            let above = end.plus(F::new(end.0.abs().max(1), end.1 * 2));
            // Tenths are typed whole.
            let above = round(above, if unit.starts_with("tenths") { 0 } else { 3 }).unwrap();
            for op in [
                "at-least",
                "more-than",
                "at-most",
                "less-than",
                "exactly",
                "between",
            ] {
                let mut ends = vec![(*target).to_owned()];
                if op == "between" {
                    ends.push(above.clone());
                }
                all.push(Bot {
                    measure,
                    op,
                    ends,
                    unit,
                });
            }
        }
    }
    all
}
/// Runs `each` on every bot, a few at a time, and adds up what it found.
/// It tries one report in five, a different one for each rule, so it takes
/// seconds. BC_EVERY=1 tries them all, for a release check, and BC_WRONG=NAME
/// writes everything that's wrong to files with that name.
fn try_all(name: &str, all_of: fn(&mut Trial)) -> Tally {
    let bots = bots();
    let each = if std::env::var("BC_EVERY").is_ok() {
        1
    } else {
        5
    };
    let numbered = bots.iter().enumerate().collect::<Vec<_>>();
    let some = bots
        .len()
        .div_ceil(std::thread::available_parallelism().map_or(2, usize::from));
    let tallies = std::thread::scope(|all| {
        let work = numbered.chunks(some).map(|bots| {
            all.spawn(move || {
                let tried = bots.iter().map(|(i, bot)| {
                    let (gives, tally) = (HashMap::new(), Tally::default());
                    let made = i % each;
                    let mut trial = Trial {
                        bot,
                        made,
                        each,
                        gives,
                        tally,
                    };
                    all_of(&mut trial);
                    trial.tally
                });
                tried.collect::<Vec<_>>()
            })
        });
        let work = work.collect::<Vec<_>>();
        let done = work.into_iter().flat_map(|w| w.join().unwrap());
        done.collect::<Vec<_>>()
    });
    let mut all = Tally::default();
    for mut one in tallies {
        all.reports += one.reports;
        all.numbers += one.numbers;
        all.buttons += one.buttons;
        all.asked += one.asked;
        all.again += one.again;
        all.wrong.append(&mut one.wrong);
    }
    println!(
        "{name}: {} rules, {} reports, {} asked about first, {} numbers suggested, {} buttons, {} asked about again",
        bots.len(),
        all.reports,
        all.asked,
        all.numbers,
        all.buttons,
        all.again
    );
    if let Ok(file) = std::env::var("BC_WRONG") {
        let wrong = all
            .wrong
            .iter()
            .map(|w| format!("{w}\n"))
            .collect::<String>();
        std::fs::write(format!("{file}-{name}.txt"), wrong).unwrap();
    }
    let show = all
        .wrong
        .iter()
        .take(40)
        .map(String::as_str)
        .collect::<Vec<_>>();
    assert!(
        all.wrong.is_empty(),
        "{} wrong:\n{}",
        all.wrong.len(),
        show.join("\n")
    );
    all
}

#[test]
fn every_suggested_number_gives_the_reports_own_answer() {
    let all = try_all("units", |trial| {
        let bot = trial.bot;
        let end = bot.ends()[0].times(F(bot.many(), 1));
        for (unit, sizes) in REPORTS {
            for many in sizes {
                // The rule's own amount in this unit, then a little and a lot
                // to either side of it.
                let one = F(1, scales(many));
                let line = match (known(unit), known(&bot.thing())) {
                    (Some(a), Some(b)) if a.0 == b.0 => {
                        let (less, add) = (bot.zero(a.2), bot.zero(b.2));
                        let less = F(-less.0, less.1);
                        end.times(b.1)
                            .plus(add)
                            .plus(less)
                            .times(F::new(a.1.1, a.1.0))
                    }
                    _ => end,
                };
                let line = line.times(one);
                let near = [
                    (F(93, 100), 1),
                    (ONE, 0),
                    (F(1001, 1000), 3),
                    (F(107, 100), 2),
                    (F(-6, 5), 1),
                ];
                let mut typed = near
                    .into_iter()
                    .filter_map(|(part, places)| round(line.times(part), places))
                    .collect::<Vec<_>>();
                // The rule's own digits, whatever the size.
                typed.push(bot.ends[0].clone());
                // 0.61 for 61 percent.
                if bot.unit == "percent" && unit.is_empty() {
                    let part = |by| round(line.times(F(by, 10_000)), 4);
                    typed.extend([93, 107].into_iter().filter_map(part));
                }
                typed.sort();
                typed.dedup();
                // 90K is kelvin to a bot that counts heat.
                let heat = known(&bot.thing()).is_some_and(|k| k.0 == Kind::Heat);
                let kelvin = |r: &Report| heat && unit.is_empty() && r.words.concat().contains('K');
                let reports = typed.iter().flat_map(|n| ways(n, many, unit));
                for report in reports.filter(|r| !kelvin(r)) {
                    trial.try_one(&report);
                }
                for part in [F(1031, 1000), F(937, 1000)] {
                    let close = round(line.times(part), 3).filter(|_| many.is_empty());
                    for report in close.iter().flat_map(|n| with_a_comma(n, unit)) {
                        trial.try_one(&report);
                    }
                }
            }
        }
    });
    assert!(all.reports > 50_000 && all.numbers > 10_000 && all.buttons > 1_000);
}

/// 4:45, 4h45m, 5 1/2 feet and the like, which aren't one number as typed.
#[test]
fn every_time_and_fraction_gives_the_reports_own_answer() {
    let all = try_all("times", |trial| {
        let mut add = |words: &[&str], typed: String| {
            let words = words.iter().map(|w| (*w).to_owned()).collect();
            trial.try_one(&Report {
                words,
                typed,
                point: None,
            });
        };
        for (a, b) in [
            (4, 45),
            (1, 30),
            (3, 58),
            (0, 45),
            (2, 10),
            (26, 6),
            (10, 5),
            (7, 8),
            (5, 0),
        ] {
            for (big, small, short) in [
                ("hours", "minutes", ("h", "m")),
                ("minutes", "seconds", ("m", "s")),
            ] {
                if b < 60 {
                    let typed = format!("{a} {big} {b} {small}");
                    add(&[&typed], typed.clone());
                    add(&[&a.to_string(), big, &b.to_string(), small], typed.clone());
                    add(&[&format!("{a}{}{b}{}", short.0, short.1)], typed);
                }
            }
            if b < 12 {
                let typed = format!("{a} feet {b} inches");
                add(&[&typed], typed.clone());
                add(&[&format!("{a}ft{b}in")], typed);
            }
            if b < 16 {
                let typed = format!("{a} lb {b} oz");
                add(&[&typed], typed.clone());
                add(&[&a.to_string(), "lb", &b.to_string(), "oz"], typed);
            }
        }
        // A time of day, as the minutes from midnight to it.
        for minutes in [0, 10, 59, 60, 455, 630, 642, 720, 750, 795, 1080, 1439] {
            let (hour, minute) = (minutes / 60, minutes % 60);
            let (h, half) = ((hour + 11) % 12 + 1, ["AM", "PM"][hour / 12]);
            let low = half.to_lowercase();
            let typed = format!("{minutes} minutes");
            let clock = format!("{h}:{minute:02}");
            add(&[&format!("{clock} {half}")], typed.clone());
            add(&[&clock, half], typed.clone());
            add(&[&format!("{clock}{low}")], typed.clone());
            add(&[&clock, &format!("{}.m.", &low[..1])], typed.clone());
            if minute == 0 {
                add(&[&format!("{h}{low}")], typed.clone());
                add(&[&h.to_string(), half], typed);
            }
        }
        for (part, n) in [("1/2", "5"), ("1/4", "25"), ("3/8", "375")] {
            for unit in [
                "", "inches", "feet", "miles", "hours", "points", "percent", "viewers",
            ] {
                let typed = format!("5.{n} {unit}").trim().to_owned();
                add(&[format!("5 {part} {unit}").trim()], typed.clone());
                if !unit.is_empty() {
                    add(&[&format!("5 {part}"), unit], typed);
                }
            }
        }
    });
    assert!(all.reports > 10_000 && all.numbers > 1_000 && all.buttons > 500);
}

const A_DAY: i32 = 1440;
/// A time on a clock, as people write it. A whole hour can leave out its 00.
fn clock(minute: i32, how: usize) -> String {
    let (hour, minute) = (minute % A_DAY / 60, minute % 60);
    let (h, half) = ((hour + 11) % 12 + 1, usize::from(hour > 11));
    let time = match minute == 0 && how % 2 == 1 {
        true => h.to_string(),
        false => format!("{h}:{minute:02}"),
    };
    if minute == 0 && hour % 12 == 0 && how % 4 < 2 {
        let name = ["midnight", "noon"][half];
        return if how % 4 == 0 {
            name.into()
        } else {
            format!("12 {name}")
        };
    }
    let halves = [[" AM", " PM"], ["am", "pm"], [" a.m.", " p.m."]];
    format!("{time}{}", halves[how % 3][half])
}
/// The words between two others, once.
fn within<'a>(text: &'a str, from: &str, to: &str) -> Option<&'a str> {
    Some(text.split_once(from)?.1.split_once(to)?.0)
}
/// A rule about a time of day as someone writes it: one or two comparisons, each
/// with a time in minutes, in the order they happen.
struct Window {
    ops: Vec<&'static str>,
    times: Vec<i32>,
}
impl Window {
    /// Whether a moment is in the window, counted from midnight on the day it
    /// starts. A window whose end comes first on a clock ends the next day.
    fn holds(&self, moment: i32, days: i32) -> bool {
        let from = self.times[0];
        self.ops.iter().zip(&self.times).all(|(op, time)| {
            let next = self.times.len() == 2 && *time == self.times[1] && *time <= from;
            let time = time + days * A_DAY + if next { A_DAY } else { 0 };
            match *op {
                "at-least" => moment >= time,
                "more-than" => moment > time,
                "at-most" => moment <= time,
                "less-than" => moment < time,
                _ => moment == time,
            }
        })
    }
    /// The same in words, the way each of three people would type it: one word
    /// at a time, in a page's boxes, or in a link.
    fn typed(&self, how: usize, zone: &str) -> Vec<String> {
        let mut words = vec![];
        let between = self.ops == ["at-least", "at-most"] && how.is_multiple_of(2);
        let parts = self.ops.iter().zip(&self.times).enumerate();
        let mut parts = parts
            .map(|(i, (op, time))| (*op, format!("{}{zone}", clock(*time, how + i))))
            .collect::<Vec<_>>();
        if between {
            words.push("between".to_owned());
        } else if how % 5 == 3 {
            // "at-most 2 PM and at-least 10 AM" is the same window.
            parts.reverse();
        }
        for (i, (op, time)) in parts.into_iter().enumerate() {
            if i > 0 {
                words.push("and".into());
            }
            if !between {
                words.push(op.into());
            }
            match how / 2 % 3 {
                0 => words.extend(time.split(' ').map(str::to_owned)),
                1 => words.push(time),
                _ => words.push(time.replace(' ', "-")),
            }
        }
        words
    }
}
fn ask_page(rule: &[String], report: &[String]) -> Value {
    let about = ["City", "Show", "start-time"].map(str::to_owned);
    let rule = [&about[..], rule].concat();
    let reports = match report {
        [] => vec![],
        words => vec![[&["City".to_owned()], words].concat()],
    };
    let q = json!({"schema":"bc.bot.web/1","name":"my-bot","rule":rule,"reports":reports,"new":0});
    page::request(q.to_string().as_bytes())
}
fn message(reply: &Value) -> String {
    let text = reply["message"].as_str();
    let text = text.unwrap_or_else(|| panic!("{reply}"));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A bot counts a time of day as minutes after midnight, so a person types what
/// it says to. This reads the numbers it gives for a rule, makes that bot, and
/// tells it times through that day and the next in the numbers it gives for
/// those. Every answer must be the one the window as written gives, whichever
/// day the person says it was.
#[test]
fn every_window_of_the_day_answers_as_it_was_written() {
    let every = std::env::var("BC_EVERY").is_ok();
    let times = [
        0, 1, 30, 120, 300, 359, 360, 540, 630, 720, 795, 1020, 1260, 1320, 1439,
    ];
    let mut windows = vec![];
    for time in times {
        for op in ["at-least", "more-than", "at-most", "less-than", "exactly"] {
            windows.push(Window {
                ops: vec![op],
                times: vec![time],
            });
        }
        for end in times.into_iter().filter(|end| *end != time) {
            for ops in [
                ["at-least", "at-most"],
                ["more-than", "less-than"],
                ["at-least", "less-than"],
                ["more-than", "at-most"],
            ] {
                windows.push(Window {
                    ops: ops.to_vec(),
                    times: vec![time, end],
                });
            }
        }
    }
    let (mut made, mut told, mut wrong) = (0, 0, vec![]);
    for (i, window) in windows.iter().enumerate() {
        if !every && window.times.len() == 2 && i % 7 != 0 {
            continue;
        }
        let zone = [" ET", "", ""][i % 3];
        let typed = window.typed(i, zone);
        let said = message(&ask_page(&typed, &[]));
        let said = said.replace(" 1 minute after", " 1 minutes after");
        let line = format!("{}: {said}", typed.join(" "));
        if said.contains("This leaves out ET") != (zone == " ET") {
            wrong.push(format!("a zone, {line}"));
        }
        // Each number or pair it gives, and how many days after the first.
        let mut rules: Vec<(String, i32)> = vec![];
        let op = window.ops[0];
        let one = |n: &str| format!("{op} {n} minutes");
        if let Some(end) = within(&said, "The day ends ", " minutes after midnight") {
            let start = within(&said, "It starts at ", ".").unwrap();
            rules.extend([(one(end), 1), (one(start), 0)]);
        } else if let Some(later) = within(&said, "starts the day before, it's ", ".") {
            let same = within(&said, " is ", " minutes after midnight").unwrap();
            rules.extend([(one(same), 0), (one(later), 1)]);
        } else if let Some(later) = within(&said, "starts the day before, they're ", ".") {
            let (a, b) = later.split_once(" and ").unwrap();
            let first = within(&said, " is ", " minutes after midnight").unwrap();
            let rest = said.split_once(" minutes after midnight, and ").unwrap().1;
            let last = within(rest, " is ", ".").unwrap();
            let [low, high] = window.ops[..] else {
                panic!("{line}")
            };
            let two = |a: &str, b: &str| format!("{low} {a} and {high} {b} minutes");
            rules.extend([(two(first, last), 0), (two(a, b), 1)]);
        } else {
            let rule = within(&said, "Write ", ". Use the same unit for every report.");
            let rule = rule.unwrap_or_else(|| panic!("{line}"));
            let whole = window.times.len() == 2;
            rules.push((
                if whole {
                    rule.into()
                } else {
                    format!("{op} {rule}")
                },
                0,
            ));
        }
        // A time that only one of two days could mean is asked about as well.
        let early = window.times.iter().all(|time| *time < 360);
        let night = window.times.len() == 2 && window.times[1] < window.times[0];
        if (rules.len() == 2) != (early && !night) {
            wrong.push(format!("both days, {line}"));
        }
        for (rule, days) in rules {
            made += 1;
            let rule = rule.split(' ').map(str::to_owned).collect::<Vec<_>>();
            let new = ask_page(&rule, &[]);
            if new["ok"] != true {
                wrong.push(format!("{} isn't a rule: {new}", rule.join(" ")));
                continue;
            }
            let near = window.times.iter().flat_map(|t| [t - 1, *t, t + 1]);
            let near = near.flat_map(|t| [t, t + A_DAY]);
            let mut moments = near.chain((i as i32 % 90..2 * A_DAY).step_by(210));
            let mut moments = moments.by_ref().filter(|t| (0..=2 * A_DAY - 1).contains(t));
            let mut moments = moments.by_ref().collect::<Vec<_>>();
            moments.sort_unstable();
            moments.dedup();
            for moment in moments {
                let time = clock(moment, i + moment as usize);
                let split = time.split(' ').map(str::to_owned).collect::<Vec<_>>();
                let asked = ask_page(&rule, &split);
                let line = format!("{} told {time}", rule.join(" "));
                if asked["ok"] == true {
                    wrong.push(format!("{line} has an answer: {asked}"));
                    continue;
                }
                let said = message(&asked);
                let (day, minute) = (moment / A_DAY, moment % A_DAY);
                let send = match (minute, day) {
                    // Midnight is where one day ends and the next starts.
                    (0, 0) => within(&said, "For the start of the day, send ", "."),
                    (0, _) => within(&said, "For the end of the day, send ", "."),
                    (_, 0) => within(&said, "on the day your rule starts, send ", ".")
                        .or_else(|| within(&said, "counts from midnight, send ", ".")),
                    _ => within(&said, "For the next day, send ", "."),
                };
                let Some(send) = send else {
                    // A window that ends the same day can't be about the next.
                    let ends = window.times.iter().any(|t| t + days * A_DAY >= A_DAY);
                    if day == 0 || minute < 360 || ends || night {
                        wrong.push(format!("{line} says {said}"));
                    }
                    continue;
                };
                told += 1;
                let send = send.split(' ').map(str::to_owned).collect::<Vec<_>>();
                let step = ask_page(&rule, &send);
                let step = &step["result"]["steps"][0];
                let want = if window.holds(moment, days) {
                    "YES"
                } else {
                    "NO"
                };
                if step["verdict"] != want {
                    let got = &step["verdict"];
                    let typed = typed.join(" ");
                    wrong.push(format!(
                        "{typed}, as {line} on day {day}, sent {}: {got}, not {want}",
                        send.join(" ")
                    ));
                }
            }
        }
    }
    println!(
        "windows: {} written, {made} bots, {told} times",
        windows.len()
    );
    let show = wrong.iter().take(30).cloned().collect::<Vec<_>>();
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        show.join("\n")
    );
    assert!(made > 150 && told > 3_000, "{made} {told}");
}
