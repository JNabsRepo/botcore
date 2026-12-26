//! What a person types, as a rule or a report: `Maple-Hollow-Office Maple-Hollow-Friday
//! snowfall at-least 5 inches` and `Maple-Hollow-Office 6`. The program and the browser
//! build (browser-bot) read these lines, and rule files, with this same file.
pub(crate) use super::counts::{ends, in_many, words_in};
use super::{
    answer::COMPARISONS,
    authoring,
    counts::{
        self, AGAINST, Counts, DAY, FALLS, FOR, Given, MEASURES, SIZES, Send, Size, bare, counted,
        counts, counts_things, near, on_magnitude, ours, own_scale, seconds_in, shown, sized,
    },
    decimal::{self, Ends, Number},
    st, valid, words,
};
use serde_json::{Value, json};

type R<T = Value> = Result<T, String>;

/// Words for a person, and the number the page can send for them in one press.
/// It has one only when the words leave nothing to decide: the same amount in
/// the bot's unit, or the person's own number tidied.
#[derive(Debug)]
pub(crate) struct Told {
    pub(crate) text: String,
    /// The page's button sends it, and the program gives the line to type.
    pub(crate) send: Option<String>,
    /// What to type after the source for each way to read a number, when it was
    /// asked about before anything was recorded. Neither is on a button.
    pub(crate) either: Vec<String>,
}
impl Told {
    /// Words that offer a number, unless the bot would then ask about that very
    /// number. Those say both ways to read it, and offer neither.
    fn sure(bot: Option<&Value>, unit: Unit, text: impl Fn(&str) -> String, send: &Send) -> Self {
        if let Some(both) = bot.and_then(|d| doubt(d, unit, send)) {
            return both;
        }
        let send = bot.map_or_else(|| send.to_string(), |d| sure_of(d, send));
        Told {
            text: screen(&text(&in_words(&send))),
            send: Some(send),
            either: vec![],
        }
    }
    fn asks(text: &str) -> Self {
        screen(text).into()
    }
}
/// Whether the person gave a unit. A number alone may be of another size.
#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Said,
    Not,
}
impl From<String> for Told {
    fn from(text: String) -> Self {
        Told {
            text,
            send: None,
            either: vec![],
        }
    }
}
impl From<&str> for Told {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

/// A refusal can quote another one, and both say that nothing was kept. The
/// first time is enough.
pub(crate) fn once(text: &str) -> String {
    const SAID: [&str; 2] = ["Nothing was recorded.", "Nothing was saved."];
    let next = |text: &str| {
        let found = SAID.iter().filter_map(|s| Some((text.find(s)?, s.len())));
        found.min().map(|(at, len)| at + len)
    };
    let Some(first) = next(text) else {
        return text.to_owned();
    };
    let (kept, mut rest) = text.split_at(first);
    let mut kept = kept.to_owned();
    while let Some(end) = next(rest) {
        let start = SAID.iter().find_map(|s| rest[..end].strip_suffix(s));
        kept += start.unwrap_or_default();
        rest = &rest[end..];
        match rest.strip_prefix([' ', '\n']) {
            Some(more) => rest = more,
            None if rest.is_empty() => kept.truncate(kept.trim_end().len()),
            None => {}
        }
    }
    kept + rest
}

/// Words that tell a person what to do next, each command on its own line.
/// Prose lines are wrapped at 80 columns; commands, paths and IDs stay whole.
pub(crate) fn screen(text: &str) -> String {
    once(text)
        .lines()
        .map(|line| {
            if line.starts_with("./botcore") || line.starts_with("export ") {
                line.to_string()
            } else {
                words::wrap(line, 80)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn fields(v: &Value, what: &str, required: &[&str], optional: &[&str]) -> R<()> {
    let o = v
        .as_object()
        .ok_or_else(|| format!("Use a JSON object for the {what}."))?;
    if let Some(k) = o
        .keys()
        .find(|k| !required.contains(&k.as_str()) && !optional.contains(&k.as_str()))
    {
        let takes = required.iter().chain(optional).copied().collect::<Vec<_>>();
        let (last, rest) = takes.split_last().expect("fields");
        return Err(screen(&format!(
            "The {what} doesn't accept \"{k}\". Use only {} and {last}.",
            rest.join(", ")
        )));
    }
    if let Some(k) = required.iter().find(|k| !o.contains_key(**k)) {
        return Err(format!("The {what} needs \"{k}\"."));
    }
    Ok(())
}
pub(crate) fn id_field(v: &Value, k: &str, what: &str) -> R<String> {
    let s = st(&v[k]);
    if !valid(s) {
        return Err(screen(&format!(
            "For \"{k}\" in the {what}, use a short name like office-1. Start and end with a letter or digit. Inside, use letters, digits, dots, dashes or underscores."
        )));
    }
    Ok(s.to_string())
}

/// The rule file, checked, as a watch/1 goal.
pub(crate) fn goal(spec: &Value) -> R {
    fields(
        spec,
        "rule file",
        &["rule"],
        &["project", "unit", "station"],
    )?;
    let r = &spec["rule"];
    fields(
        r,
        "rule",
        &["source", "event", "measure", "comparison", "target"],
        &["version", "to"],
    )?;
    for k in ["source", "event", "measure"] {
        id_field(r, k, "rule")?;
    }
    let (_, op, _) = COMPARISONS
        .iter()
        .find(|(word, _, _)| r["comparison"] == *word)
        .ok_or(
            "That comparison won't work. Nothing was saved.\nSet \"comparison\" to at-least, exactly, more-than, at-most, less-than or between.",
        )?;
    let (target, to) = (&r["target"], r.get("to"));
    let low = in_file(target).ok_or(
        "The rule needs a number for \"target\". Nothing was saved.\nWrite a number such as 85. Put decimals in quotes, as in \"85.5\".",
    )?;
    let mut ends = Ends::one(low);
    match (*op == "between", to) {
        (true, to) => {
            let to = to.and_then(in_file).filter(|to| *to > low);
            ends.high = Some(to.ok_or("A range needs two numbers. Nothing was saved. For between, put the lower\nnumber in \"target\" and the higher one in \"to\". Both count.")?);
        }
        (false, Some(_)) => return Err(
            "This comparison needs one number. Nothing was saved.\nUse \"to\" only with between."
                .into(),
        ),
        _ => {}
    }
    let project = if spec.get("project").is_some() {
        id_field(spec, "project", "rule file")?
    } else {
        "MyBot".into()
    };
    let mut unit = match spec.get("unit") {
        Some(_) => id_field(spec, "unit", "rule file")?,
        None => String::new(),
    };
    let station = if spec.get("station").is_some() {
        id_field(spec, "station", "rule file")?
    } else {
        "main".into()
    };
    // A rule with its number in quotes can have a decimal, and so can its
    // reports. One without keeps the whole numbers it always did.
    let (target, to) = if target.is_string() || to.is_some_and(Value::is_string) {
        let (places, target, to) = kept(&ends)?;
        unit = decimal::mark(&unit, places);
        (target, to)
    } else {
        ends.stepped(0)
            .ok_or("This rule needs a whole number. Nothing was saved.\nCheck \"target\" and enter a whole number.")?
    };
    if unit.is_empty() {
        unit = st(&r["measure"]).into();
    }
    let mut kept = json!({"op":op,"target":target});
    if let Some(to) = to {
        kept["to"] = json!(to);
    }
    Ok(json!({
        "project":project,
        "watch":{"event":r["event"],"source":r["source"],"measure":r["measure"],"unit":unit,"station":station},
        "rule":kept
    }))
}

/// A number in a rule or report file: 5, or "5.5" in quotes.
pub(crate) fn in_file(n: &Value) -> Option<Number> {
    match n.as_str() {
        Some(text) => Number::read(text),
        None => Number::read(&authoring::integer(n)?.to_string()),
    }
}
/// How a new bot keeps these numbers: with how many places, and what in them.
fn kept(ends: &Ends) -> R<(usize, i64, Option<i64>)> {
    ends.kept().ok_or_else(|| {
        screen(&format!(
            "Nothing was recorded.\n{ends} is too long. Use fewer digits."
        ))
    })
}

/// Labelled, because it makes a different bot from the one being typed.
pub(crate) const EXAMPLE: &str = "For example
./botcore --bot new example-bot Maple-Hollow-Office Maple-Hollow-Friday snowfall at-least 5 inches";

/// Names have no spaces. "Town Office" in quotes becomes Town-Office.
pub(crate) fn plain(word: &str) -> String {
    word.split_whitespace().collect::<Vec<_>>().join("-")
}

fn dash(c: char) -> bool {
    "-−–—".contains(c)
}
/// `plain`, for a word that should be a number. A space between two digits
/// stays: "12 345 people" is `12 345-people`, one number in groups, where
/// 12-345 may be two. "3 - 1" is 3-1.
fn numbered(word: &str) -> String {
    let digit = |c: char| c.is_ascii_digit();
    let mut out = String::new();
    for part in word.split_whitespace() {
        let before = out.trim_end_matches(dash).len();
        let (after, dashed) = (out[..before].ends_with(digit), before < out.len());
        let bare = part.trim_start_matches(dash);
        if after && (bare.is_empty() || (bare.starts_with(digit) && bare.len() < part.len())) {
            // A dash with a space on either side of it.
            out.push_str(if dashed { "" } else { "-" });
            out.push_str(bare);
        } else {
            let digits = after && bare.starts_with(digit);
            out.push_str(match (out.is_empty(), digits, dashed) {
                (true, _, _) | (_, true, true) => "",
                (_, true, false) => " ",
                _ => "-",
            });
            out.push_str(part);
        }
    }
    out
}
/// These parts as one number: groups of three after the first, as in 12 345.
fn threes(parts: &[&str]) -> Option<String> {
    let [first, rest @ ..] = parts else {
        return None;
    };
    let digits = |n: &str| n.bytes().all(|b| b.is_ascii_digit());
    let groups = !rest.is_empty() && rest.iter().all(|n| n.len() == 3 && digits(n));
    (groups && (1..=3).contains(&first.len()) && digits(first) && !first.starts_with('0'))
        .then(|| parts.concat())
}
/// `12 345-people` with no space in its number, or None when the space doesn't
/// group thousands. A point or a comma may follow the last group.
fn in_groups(word: &str) -> Option<String> {
    let start = word.find(|c: char| c.is_ascii_digit())?;
    let (sign, rest) = word.split_at(start);
    let end = rest.find(|c: char| !c.is_ascii_digit() && !" .,".contains(c));
    let (number, unit) = rest.split_at(end.unwrap_or(rest.len()));
    let (whole, part) = number.split_at(number.find(['.', ',']).unwrap_or(number.len()));
    let whole = threes(&whole.split(' ').collect::<Vec<_>>())?;
    (!part.contains(' ')).then(|| format!("{sign}{whole}{part}{unit}"))
}
/// In a terminal, 12 345 without quotes arrives as two words, and "3 - 1" as
/// three. Together they're one number or a mistake, never a number and a unit.
/// Two numbers with "between" and no "and" are its two ends, so those stay apart.
fn regroup(words: &mut Vec<String>, from: usize) {
    let mut i = from;
    while i + 1 < words.len() {
        let lone = words[i + 1].chars().all(dash) && i + 2 < words.len();
        let end = i + 1 + usize::from(lone);
        if figures(&words[i]) && figures(&words[end]) {
            let one = numbered(&words[i..=end].join(" "));
            words.splice(i..=end, [one]);
        } else {
            i += 1;
        }
    }
}
/// A word made only of digits and what stands between them, such as 5, .5 or
/// 1/2.
fn figures(word: &str) -> bool {
    let bare = word.trim_start_matches(dash);
    let bare = bare.strip_prefix('.').unwrap_or(bare);
    bare.starts_with(|c: char| c.is_ascii_digit())
        && bare
            .chars()
            .all(|c| c.is_ascii_digit() || " .,/".contains(c))
}
/// `5 1/2-inches` as `5.5-inches`, for a fraction that has a last digit.
fn halves(word: &str) -> Option<String> {
    let end = word.find(|c: char| c.is_alphabetic());
    let (number, unit) = word.split_at(end.unwrap_or(word.len()));
    let (whole, part) = number.trim_end_matches(dash).split_once([' ', '-'])?;
    let whole = whole.parse::<u32>().ok()?;
    let part = fraction(part)?;
    let unit = if unit.is_empty() {
        ""
    } else {
        &format!("-{unit}")
    };
    Some(format!("{whole}{}{unit}", part.strip_prefix('0')?))
}
/// 1/2 as 0.5, for the fractions on a ruler.
fn fraction(word: &str) -> Option<String> {
    let (a, b) = word.split_once('/')?;
    let n = |n: &str| {
        Some(n)
            .filter(|n| (1..=2).contains(&n.len()))?
            .parse::<u64>()
            .ok()
    };
    let (a, b) = (n(a)?, n(b)?);
    (0 < a && a < b && [2, 4, 8, 16].contains(&b))
        .then(|| format!("0.{:04}", a * 10_000 / b))
        .map(|n| n.trim_end_matches('0').to_owned())
}

/// Letters with marks, and the plain letter a name keeps instead.
const MARKED: [(&str, char); 26] = [
    ("áàâäãåā", 'a'),
    ("ÁÀÂÄÃÅĀ", 'A'),
    ("çćč", 'c'),
    ("ÇĆČ", 'C'),
    ("éèêëēę", 'e'),
    ("ÉÈÊËĒĘ", 'E'),
    ("íìîïī", 'i'),
    ("ÍÌÎÏĪ", 'I'),
    ("ñńň", 'n'),
    ("ÑŃŇ", 'N'),
    ("óòôöõøō", 'o'),
    ("ÓÒÔÖÕØŌ", 'O'),
    ("úùûüū", 'u'),
    ("ÚÙÛÜŪ", 'U'),
    ("śšşș", 's'),
    ("ŚŠŞȘ", 'S'),
    ("ýÿ", 'y'),
    ("ÝŸ", 'Y'),
    ("źžż", 'z'),
    ("ŹŽŻ", 'Z'),
    ("ğ", 'g'),
    ("Ğ", 'G'),
    ("ł", 'l'),
    ("Ł", 'L'),
    ("ț", 't'),
    ("Ț", 'T'),
];

/// A name as Bot Core keeps it. "Mrs. O'Brien" is Mrs.-OBrien, "Rain/Snow" is
/// Rain-Snow and Montréal is Montreal, in a rule and in a report alike, so the
/// two still match. A name it can already keep never changes. Only spaces,
/// quotes, marks on letters and plain separators are tidied. Any other sign
/// can mean another source, as ESPN+ isn't ESPN and NWS* may be an early
/// number, so that name comes back as typed, for `cannot_name`.
pub(crate) fn label(word: &str) -> String {
    let typed = plain(word);
    if valid(&typed) {
        return typed;
    }
    if let Some(unit) = sign(&typed) {
        return unit.into();
    }
    let mut name = String::new();
    for c in typed.chars() {
        let c = MARKED
            .iter()
            .find(|(marked, _)| marked.contains(c))
            .map_or(c, |(_, bare)| *bare);
        // Quotes go, and so does a mark typed as its own character.
        if "'’‘ʼ\"“”`".contains(c) || ('\u{300}'..='\u{36f}').contains(&c) {
            continue;
        }
        match c {
            _ if c.is_ascii_alphanumeric() || "._".contains(c) => name.push(c),
            '-' | '–' | '—' | '/' | ',' | '&' | '(' | ')' | '°' => {
                if !name.ends_with('-') {
                    name.push('-');
                }
            }
            _ => return typed,
        }
    }
    let name = name.trim_matches(['.', '-', '_']);
    if valid(name) { name.into() } else { typed }
}
/// What a rule is about and what it measures. A report never names these, so
/// "Snow on Friday?" can lose its question mark without meaning another one.
fn subject(word: &str) -> String {
    let bare = word.replace(['?', '!'], " ").replace([':', ';'], "-");
    let name = label(&bare);
    if valid(&name) { name } else { plain(word) }
}
/// A sign that is a unit by itself.
pub(crate) fn sign(word: &str) -> Option<&'static str> {
    [
        ("%", "percent"),
        ("$", "dollars"),
        ("€", "euros"),
        ("£", "pounds"),
    ]
    .iter()
    .find_map(|(sign, unit)| (*sign == word).then_some(*unit))
}
fn cannot_name(word: &str) -> String {
    format!(
        "{word} won't work. Use up to 96 characters.\nUse letters a to z, digits, dots, dashes or underscores."
    )
}

/// The unit written onto a number: "in" in 5in, "dollars" in $5.
fn unit_on(word: &str) -> Option<String> {
    let bare = word.trim_start_matches(['-', '−', '–', '—']);
    let first = bare.chars().next()?;
    if let Some(unit) = sign(first.encode_utf8(&mut [0; 4])) {
        return Some(unit.into());
    }
    let digits = |c: char| c.is_ascii_digit() || ".,".contains(c);
    let after = bare.trim_start_matches(digits);
    (first.is_ascii_digit() || first == '.')
        .then(|| after.trim_start_matches(['-', '+']))
        .filter(|unit| !unit.is_empty() && !unit.contains(|c: char| c.is_ascii_digit()))
        .map(label)
}

/// A number below zero copied from a web page often has a longer minus sign.
pub(crate) fn minus(word: &str) -> String {
    match word.strip_prefix(['−', '–', '—']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit() || c == '.') => {
            format!("-{rest}")
        }
        _ => word.to_owned(),
    }
}
/// A number as it was said, 5 or 5.5. `bot` is the one a report is for. A rule
/// has none yet, because its unit can still change. A report's can't, so there
/// "write 5" would turn 5in into 5 centimeters.
fn number(word: &str, bot: Option<&Value>) -> Result<Number, Told> {
    let word = &minus(word);
    if let Some(n) = Number::read(word) {
        return Ok(n);
    }
    let said = as_said(word);
    let one = only_one(bot);
    // 1 234 is how some countries write 1,234, and "5 1/2" is 5.5. Any other
    // space is between two numbers.
    let (half, group) = (halves(word), in_groups(word));
    let spaced = word.contains(' ') && half.is_none();
    let word = &match half.or(group.filter(|_| spaced)) {
        Some(n) => n,
        None if spaced => {
            return Err(Told::asks(&format!(
                "Nothing was recorded.\n{said} isn't one number. Write {one}."
            )));
        }
        None => word.to_owned(),
    };
    if let Some(one) = as_one(word, bot) {
        return Err(one);
    }
    // The page's box takes "6 for 3 against" whole, and a terminal cuts it up.
    let cut = word.find([' ', '-']).filter(|at| *at > 0);
    if let Some(one) = cut.and_then(|at| said_in_words(&word[..at], &label(&word[at + 1..]), bot)) {
        return Err(one);
    }
    let below = below_zero(word);
    let signed = below.as_ref().unwrap_or(word);
    let unit = match bot {
        None => rule_in_many(word, "").map(|text| Told::asks(&text)),
        Some(d) => with_unit(d, signed, &said),
    };
    if let Some(told) = unit {
        return Err(told);
    }
    if let Some(which) = several(word, bot) {
        return Err(which);
    }
    // "$5" and "10+" are 5 and 10. The rule's words say whether more counts.
    let bare = signed.trim_matches(['$', '€', '£', '%', '+']);
    // "41F" and "5 inches" are 41 and 5. "5k" isn't 5, so ask.
    let bare = match bare.find(|c: char| c.is_alphabetic() || c == '°') {
        Some(at) if !bare[at..].contains(|c: char| c.is_ascii_digit()) => {
            let unit = bare[at..].to_lowercase();
            match counts::says_many(unit.split('-').next().unwrap_or("")) {
                true => bare,
                false => bare[..at].trim_end_matches(['-', '$', '€', '£', '%']),
            }
        }
        _ => bare,
    };
    let long = bare.len() > 15
        && bare
            .bytes()
            .all(|b| b.is_ascii_digit() || b"-.,".contains(&b));
    let (grouped, point) = readings(bare);
    // 4,512 votes to a rule about 4440 of them.
    let money = word.contains(['$', '€', '£']);
    let likely = |d: &Value, point: &Send, grouped: &Send| {
        let ends = ends(d);
        let whole = counts_things(&d["watch"], money) && ends.iter().all(|end| end.places() == 0);
        !whole && near(&ends, point.number()) && !near(&ends, grouped.number())
    };
    let groups = |n, point| {
        bot.is_some_and(|d| {
            let ends = ends(d);
            counts_things(&d["watch"], money) && near(&ends, n) && !near(&ends, point)
        })
    };
    let point = point.filter(|point| !grouped.is_some_and(|n| groups(n, *point)));
    if let Some(n) = grouped.or(point) {
        takes(bot, n)?;
    }
    let (grouped, point) = (
        grouped.and_then(|n| takes(bot, n).ok()),
        point.map(|n| takes(bot, n).ok()),
    );
    let tidy = |n: &Send, or: &str| {
        let both = bot.and_then(|d| doubt(d, Unit::Not, n));
        let told = both.unwrap_or_else(|| {
            Told::asks(&format!(
                "Nothing was recorded.\nBot Core needs just the number here. Write {n} instead of {said}."
            ))
        });
        Told {
            text: screen(&format!("{} {or}", told.text.replace('\n', " "))),
            ..told
        }
    };
    Err(match (grouped, point) {
        // 4,512 inches of rain to a rule about 4.5 of them.
        (Some(n), Some(Some(point))) if bot.is_some_and(|d| likely(d, &point, &n)) => {
            let doubt = bot.and_then(|d| doubt(d, Unit::Not, &n));
            let (rest, mut either) = match doubt {
                Some(told) => {
                    let text = told.text.replace('\n', " ");
                    let text = text.trim_start_matches("Nothing was recorded. ").to_owned();
                    (text, told.either)
                }
                None => (
                    format!("If the comma separates thousands, send {n}."),
                    vec![n.to_string()],
                ),
            };
            let point = bot.map_or_else(|| point.to_string(), |d| sure_of(d, &point));
            either.insert(0, point.clone());
            Told {
                text: screen(&format!(
                    "Nothing was recorded. If that comma is a decimal point, send {}. {rest}",
                    in_words(&point)
                )),
                send: None,
                either,
            }
        }
        (Some(n), Some(point)) => {
            let or = match point {
                Some(point) => match bot {
                    Some(d) => format!("write {}", in_words(&sure_of(d, &point))),
                    None => format!("write {point}"),
                },
                None => "this bot can't take it".into(),
            };
            tidy(&n, &format!("If that comma is a decimal point, {or}."))
        }
        (Some(n), None) if spaced => tidy(&n, &format!("If that's two numbers, write {one}.")),
        (Some(n), None) => Told::sure(
            bot,
            Unit::Not,
            |n| {
                format!(
                    "Nothing was recorded.\nBot Core needs just the number here. Write {n} instead of {said}."
                )
            },
            &n,
        ),
        (None, Some(Some(point))) => Told::sure(
            bot,
            Unit::Not,
            |n| format!("Nothing was recorded.\nUse a decimal point. Write {n} instead of {said}."),
            &point,
        ),
        _ if long => Told::asks(&format!(
            "Nothing was recorded.\n{said} is too long. Use fewer digits."
        )),
        _ if split(bare) => Told::asks(&format!(
            "Nothing was recorded.\nWrite {said} as one number, with no space or dash in it."
        )),
        _ => Told::asks(&format!(
            "Nothing was recorded.\nBot Core can't read {said} as a number. Try a number like 6 or 5.5."
        )),
    })
}

/// "88F", "$98.4M" and "8,400,000 viewers" in a report: the number to send for
/// it, or why there's none. None when it has no unit, or the bot's own.
fn with_unit(d: &Value, word: &str, said: &str) -> Option<Told> {
    let w = &d["watch"];
    let ours = ours(w);
    // A £ is never a weight, and "pounds" can be one.
    let weight = word.contains('£') && !counts::priced(w);
    if unit_on(word).is_some_and(|unit| unit.eq_ignore_ascii_case(&counted(w)))
        && in_many(word).is_none()
        && !weight
    {
        return None;
    }
    let (figures, given) = counts::split(word)?;
    let (all, point) = match Number::read(&figures) {
        Some(n) => (Some(n), None),
        None => readings(&figures),
    };
    let no_match = || Told::asks(&no_match(said, &ours));
    let n = match (all, point) {
        (Some(n), None) | (None, Some(n)) => n,
        (Some(all), Some(point)) => {
            let ends = ends(d);
            let worth = |n| counts(d, n, &given);
            return Some(match (worth(all), worth(point)) {
                (Counts::Is(all), point)
                    if counts_things(w, false)
                        && near(&ends, all.number())
                        && match &point {
                            Counts::Is(point) => !near(&ends, point.number()),
                            Counts::Far(_) => true,
                            _ => false,
                        } =>
                {
                    Told::sure(
                        Some(d),
                        Unit::Said,
                        |n| {
                            format!(
                                "Nothing was recorded.\nThis bot counts {ours}. Write {n} instead of {said}."
                            )
                        },
                        &all,
                    )
                }
                (Counts::Is(all), Counts::Is(point)) => Told::asks(&format!(
                    "Nothing was recorded.\nThis bot counts {ours}. Write {} instead of {said}.\nIf the comma is a decimal point, write {}.",
                    in_words(&sure_of(d, &all)),
                    in_words(&sure_of(d, &point))
                )),
                // 5,200 ml is 5.2 liters, and 5.2 ml is hardly any.
                (Counts::Is(all), Counts::Far(_)) => Told::asks(&format!(
                    "Nothing was recorded.\nThis bot counts {ours}. Write {} instead of {said}.\nIf the comma is a decimal point, check the report.",
                    in_words(&sure_of(d, &all))
                )),
                _ => no_match(),
            });
        }
        (None, None) => return None,
    };
    let theirs = shown(&given.of);
    Some(match counts(d, n, &given) {
        Counts::Is(send) if send.plain() => Told::sure(
            Some(d),
            Unit::Said,
            |n| {
                format!(
                    "Nothing was recorded.\nThis bot counts {ours}. Write {n} instead of {said}."
                )
            },
            &send,
        ),
        Counts::Is(send) => {
            let from = match given.each {
                1 => format!("{n} {theirs}"),
                _ => said.to_owned(),
            };
            Told::sure(
                Some(d),
                Unit::Said,
                |n| {
                    format!(
                        "Nothing was recorded. This bot counts {ours}.\n{from} is {}. Send it again as {n}.",
                        send.is()
                    )
                },
                &send,
            )
        }
        Counts::Either(all, part) => {
            let (text, either) = heat_or_change(d, &all, &part);
            Told {
                text: screen(&format!(
                    "Nothing was recorded. This bot counts {ours}. {text}"
                )),
                send: None,
                either,
            }
        }
        Counts::If(send, true) if decimal::unit_of(w).name.is_empty() && !theirs.is_empty() => {
            Told::asks(&format!(
                "Nothing was recorded. Your rule has no unit.\nIf the rule also uses {theirs}, send just {send}."
            ))
        }
        Counts::If(send, true) => Told::asks(&format!(
            "Nothing was recorded. This bot counts {ours}. {}",
            same_thing(said, &send, &ours)
        )),
        // 5 m can be 5 miles, and $8.4 can be $8.4 million.
        Counts::Far(send) if given.each == 1 => Told::asks(&format!(
            "Nothing was recorded. {n} {theirs} is {}, far from the number in your rule.\nCheck the report, then write the number in {ours}.",
            send.is()
        )),
        // 5k can be 5 kilometers, or the wrong letter.
        Counts::Far(send) if counts::own(w).each == 1 => Told::asks(&format!(
            "Nothing was recorded. {said} usually means {send}, far from the number\nin your rule. This bot counts {ours}. Check the report, then write\nthe number in full."
        )),
        Counts::Far(send) => Told::asks(&format!(
            "Nothing was recorded. {said} usually means {send} {ours}, far from the\nnumber in your rule. Check the report, then write the number in {ours}."
        )),
        Counts::Close(end) => Told::asks(&format!(
            "Nothing was recorded. {said} is so close to {} that rounding could\nchange the answer. Send it in {ours} with every decimal place.",
            amount(&end.to_string(), &ours)
        )),
        Counts::No if given.each > 1 && on_magnitude(w) => Told::asks(&format!(
            "Nothing was recorded. Your bot counts {ours}, so it can't read {said}\nas millions. Send just the number in the report, with no letters after it."
        )),
        Counts::If(_, false) | Counts::No => no_match(),
    })
}

/// What a number with commas or more than one point is: with its thousands
/// grouped, and with a comma for its point. 3,125 can be both, so the person is
/// asked. 1,234.5 and 1.234,5 are one number, written in two countries.
fn readings(bare: &str) -> (Option<Number>, Option<Number>) {
    let (sign, digits) = match bare.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", bare),
    };
    let read = |n: &str| Number::read(&format!("{sign}{n}"));
    // 1,200 and 1,000,000, but not 1,23,456 or 0,125.
    let grouped = |n: &str, by: char| {
        let (first, rest) = n.split_once(by)?;
        let threes = rest.split(by).all(|group| group.len() == 3);
        (threes && (1..=3).contains(&first.len()) && !first.starts_with('0'))
            .then(|| n.replace(by, ""))
    };
    match (digits.rfind(','), digits.rfind('.')) {
        // The last of the two is the point, and the other groups thousands.
        (Some(comma), Some(point)) => {
            let (by, at) = if comma > point {
                ('.', comma)
            } else {
                (',', point)
            };
            let part = &digits[at + 1..];
            let n = grouped(&digits[..at], by)
                .filter(|_| !part.is_empty())
                .and_then(|whole| read(&format!("{whole}.{part}")));
            (n, None)
        }
        (Some(_), None) => {
            let thousands = grouped(digits, ',').and_then(|n| read(&n));
            let point = digits
                .split_once(',')
                .filter(|(whole, part)| !whole.is_empty() && !part.is_empty())
                // 1,000 with a decimal point would be 1, and nobody writes that.
                .filter(|(_, part)| thousands.is_none() || part.bytes().any(|b| b != b'0'))
                .and_then(|(whole, part)| read(&format!("{whole}.{part}")));
            (thousands, point)
        }
        (None, Some(_)) => {
            let n = grouped(digits, '.').and_then(|n| read(&n));
            (read(digits).or(n), None)
        }
        (None, None) => (read(digits), None),
    }
}

/// Digits in groups with a space or a dash between them.
fn split(bare: &str) -> bool {
    let bare = bare.trim_start_matches('-');
    let digit = |b: u8| b.is_ascii_digit();
    bare.contains('-')
        && bare.bytes().all(|b| digit(b) || b"-.,".contains(&b))
        && bare.bytes().next().is_some_and(digit)
        && bare.bytes().last().is_some_and(digit)
}

/// A word as the person typed it. Its spaces arrive as dashes.
fn as_said(word: &str) -> String {
    let chars = word.chars().collect::<Vec<_>>();
    let letter = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(|c| c.is_alphabetic())
    };
    let mut said = String::new();
    for (i, c) in chars.iter().enumerate() {
        let space = letter(i.checked_sub(1)) || letter(Some(i + 1)) || (i == 1 && dash(chars[0]));
        said.push(if *c == '-' && i > 0 && space { ' ' } else { *c });
    }
    said
}

/// A rule's number. Its comma can be a decimal point.
fn typed_in(word: &str) -> R<Number> {
    number(word, None).map_err(|told| told.text)
}
/// This number as a rule or this bot takes it, or why it can't.
fn takes(bot: Option<&Value>, n: Number) -> R<Send> {
    match bot {
        None => counts::in_rule(n, 1, 1).ok_or_else(|| {
            screen(&format!(
                "Nothing was recorded.\n{n} is too long. Use fewer digits."
            ))
        }),
        Some(d) => bare(d, n).ok_or_else(|| {
            let own = decimal::unit_of(&d["watch"]);
            cannot_keep(d, &own, n, n.places() > 0, false)
        }),
    }
}

/// "minus 20" and "- 20", which arrive with dashes for their spaces.
fn below_zero(word: &str) -> Option<String> {
    let low = word.to_ascii_lowercase();
    let rest = ["minus-", "negative-", "--", "−-", "–-", "—-"]
        .iter()
        .find_map(|sign| low.strip_prefix(sign))?;
    rest.starts_with(|c: char| c.is_ascii_digit())
        .then(|| format!("-{rest}"))
}

/// 4-hours-45-minutes, 4h45m, 4h45 or 5'6", as how many of its smallest unit
/// it is. None for one number with its unit, or for anything else.
fn in_two_units(word: &str) -> Option<(&'static [Size], u64, Size)> {
    let low = word.to_lowercase();
    let low = match low.split_once(['\'', '’', '′']) {
        Some((feet, _)) if feet.bytes().all(|b| b.is_ascii_digit()) => low
            .replace(['\'', '’', '′'], "ft")
            .replace(['"', '”', '″'], "in"),
        _ => low,
    };
    let mut rest = low.as_str();
    let mut parts: Vec<(u64, &str)> = Vec::new();
    while !rest.is_empty() {
        let end = |s: &str, digit: bool| {
            s.find(|c: char| c.is_ascii_digit() != digit)
                .unwrap_or(s.len())
        };
        let (n, after) = rest.split_at(end(rest, true));
        let (unit, after) = after.split_at(end(after, false));
        let unit = unit.trim_matches(|c| dash(c) || " ,.".contains(c));
        let unit = unit
            .strip_suffix("and")
            .map_or(unit, |unit| unit.trim_end_matches([' ', '-', ',']));
        parts.push((n.parse().ok().filter(|n| *n < 1_000_000)?, unit));
        rest = after;
    }
    let sizes = SIZES
        .into_iter()
        .find(|sizes| sized(sizes, parts.first().map_or("", |p| p.1)).is_some())?;
    let (mut all, mut last) = (0, None::<Size>);
    for (n, unit) in &parts {
        // 4h45 leaves out its last unit, which is the next one down.
        let next = || {
            let last = last?;
            sizes.iter().find(|s| s.2 < last.2).copied()
        };
        let size = if unit.is_empty() {
            next()
        } else {
            sized(sizes, unit)
        }?;
        if last.is_some_and(|last| size.2 >= last.2) {
            return None;
        }
        all += n * size.2;
        last = Some(size);
    }
    (parts.len() > 1).then_some((sizes, all, last?))
}

/// What to write for 4 hours 45 minutes, in what the bot counts.
fn as_one(word: &str, bot: Option<&Value>) -> Option<Told> {
    let word = word.trim_end_matches('-');
    let (_, all, (small, _, each)) = in_two_units(word)?;
    let (said, all) = (as_said(word).replace('-', " "), whole_number(all / each)?);
    let Some(d) = bot else {
        let n = counts::in_rule(all, 1, 1)?;
        return Some(Told::asks(&format!(
            "Nothing was recorded.\nUse one unit. Write {n} instead of {said}, with {small} as the unit.\nGive every report in {small} too."
        )));
    };
    let ours = ours(&d["watch"]);
    Some(match counts(d, all, &Given::new(small)) {
        Counts::Is(n) if n.exact() => Told::sure(
            Some(d),
            Unit::Said,
            |n| {
                format!(
                    "Nothing was recorded.\nThis bot counts {ours}. Write {n} instead of {said}."
                )
            },
            &n,
        ),
        Counts::Is(_) => Told::asks(&format!(
            "Nothing was recorded.\n{said} is {all} {small}. Your bot counts {ours}.\nMake a new bot that counts {small}."
        )),
        _ => Told::asks(&format!(
            "Nothing was recorded.\nYour bot counts {ours} and needs one number.\nWrite {said} as {all} {small}."
        )),
    })
}
fn whole_number(n: u64) -> Option<Number> {
    Number::read(&n.to_string())
}

/// The question in place of a number to send: is it the same thing?
fn same_thing(said: &str, send: &Send, ours: &str) -> String {
    format!("If {said} is the same as {send} {ours}, send only {send}.")
}

/// What to write in a rule for $98.4M, or for 98.4M with dollars after it. A
/// rule can still choose its unit. 5k is also how people say 5 kilometers.
fn rule_in_many(word: &str, unit: &str) -> Option<String> {
    let (n, each, money) = in_many(word)?;
    let said = as_said(word);
    let (all, n) = (counts::in_rule(n, each, 1), counts::in_rule(n, 1, 1)?);
    let name = match each {
        1_000 if !money && unit.is_empty() => {
            return Some(format!(
                "Nothing was recorded.\nWrite {} instead of {said}.\nIf you mean {n} kilometers, write {n} with km as the unit.",
                all?
            ));
        }
        1_000_000 => "million",
        1_000_000_000 => "billion",
        1_000_000_000_000 => "trillion",
        _ => {
            return Some(format!(
                "Nothing was recorded.\nWrite {} instead of {said}.",
                all?
            ));
        }
    };
    let unit = match unit {
        "" if money && !word.starts_with(['€', '£']) => "dollars",
        unit => unit,
    };
    let unit = format!("{name}-{unit}");
    let unit = unit.trim_end_matches('-');
    let both = match all {
        Some(all) => format!("Write {all} instead of {said}, or {n} with {unit} as the unit."),
        // Two trillion has more digits than a rule can keep.
        None => format!("Write {n} instead of {said}, with {unit} as the unit."),
    };
    Some(format!(
        "Nothing was recorded.\n{both} Give every report the same way."
    ))
}

fn no_match(said: &str, counts: &str) -> String {
    format!(
        "Nothing was recorded. {said} doesn't match your bot's unit, {counts}.\nGive the number in {counts} without attaching the unit."
    )
}

/// Whether the rule is about rain or snow, by the words in it. A height in
/// inches isn't, and neither is a train.
fn falls_wet(w: &Value) -> bool {
    let wet = |w: &String| {
        ["rain", "snow", "precip", "drizzle", "sleet", "flurr"]
            .iter()
            .any(|start| w.starts_with(start) && !w.starts_with("rainbow"))
            || ["hail", "showers", "shower", "liquid", "wet"].contains(&w.as_str())
    };
    ["measure", "event", "unit"]
        .iter()
        .any(|k| words_in(st(&w[*k])).iter().any(wet))
}

/// In a terminal, "4 hours 45 minutes" and "5 of 7 votes" arrive as a number and
/// a unit. The unit has another number in it, so this is what to write instead.
fn said_in_words(value: &str, unit: &str, bot: Option<&Value>) -> Option<Told> {
    // 4.0 hours 45 minutes is the same slip.
    let value = &Number::read(value).map_or(value.to_owned(), |n| n.to_string());
    let number = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit());
    let words = unit
        .split('-')
        .filter(|w| number(w) || ["of", "to"].contains(w));
    let two = match words.collect::<Vec<_>>().as_slice() {
        [link, n] if number(value) && number(n) && !number(link) => {
            several(&format!("{value}-{link}-{n}"), bot)
        }
        _ => None,
    };
    // "6 for 3 against" and "6 yes, 3 no" are votes. "3 in 24 hours" is one count.
    let votes = || {
        let low = unit.to_ascii_lowercase();
        let words = low.split(['-', ',', ' ']).filter(|w| !w.is_empty());
        let words = words.collect::<Vec<_>>();
        let (last, rest) = words.split_last()?;
        let one = rest.iter().filter(|w| number(w)).count() == 1 && !number(rest.first()?);
        // Either side can come first: "6 no 3 yes".
        let sides = [&FOR[..], &AGAINST[..]];
        let of = |w: &str| sides.iter().position(|side| side.contains(&w));
        let both =
            of(last).is_some_and(|last| rest.iter().any(|w| of(w).is_some_and(|w| w != last)));
        (number(value) && one && (both || AGAINST.contains(last))).then(|| {
            Told::asks(&format!(
                "{value} {} is two numbers. Write {}.",
                unit.replace('-', " "),
                only_one(bot)
            ))
        })
    };
    two.or_else(|| as_one(&format!("{value}-{unit}"), bot))
        .or_else(votes)
}
/// "1 hour" and "4.5 hours".
fn amount(n: &str, unit: &str) -> String {
    match (n, unit) {
        ("1", "feet") => "1 foot".into(),
        ("1", "inches") => "1 inch".into(),
        ("1", _) => format!("1 {}", unit.trim_end_matches('s')),
        _ => format!("{n} {unit}"),
    }
}
/// "1 hour 27 minutes", without a part that's zero.
fn lasting(a: u64, big: &str, b: u64, small: &str) -> String {
    let some = |n: u64, unit: &str| amount(&n.to_string(), unit);
    match (a, b) {
        (0, _) => some(b, small),
        (_, 0) => some(a, big),
        _ => format!("{} {}", some(a, big), some(b, small)),
    }
}

/// Which of two numbers to give: a rule's isn't settled yet, and a report's is.
fn only_one(bot: Option<&Value>) -> &'static str {
    match bot {
        None => "only the one your rule needs",
        Some(_) => "only the one your rule counts",
    }
}

/// 3-1 is a score, 4 of 7 a vote and 3:58 a time. A rule and a report take one
/// number, and only the person knows which, so this says what each would be.
fn several(word: &str, bot: Option<&Value>) -> Option<Told> {
    let low = word
        .to_ascii_lowercase()
        .replace("-to-", ":")
        .replace("-out-of-", "/")
        .replace("-of-", "/")
        .replace(['–', '—', '-'], ":");
    let cut = if low.contains('/') { '/' } else { ':' };
    let parts = low
        .split(cut)
        .map(|n| match n.len() {
            1..=4 if n.bytes().all(|b| b.is_ascii_digit()) => n.parse::<u64>().ok(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let said = as_said(word);
    let one = only_one(bot);
    let timed = word.contains(':')
        && word.split(':').skip(1).all(|n| n.len() == 2)
        && parts[1..].iter().all(|n| *n < 60);
    // 3:58 is hours or minutes, and never days.
    let unit = bot.and_then(|d| seconds_in(&counted(&d["watch"])));
    let unit = unit.filter(|each| *each < DAY);
    let seconds = |n: u64| counts(bot?, whole_number(n)?, &Given::new("seconds")).exact();
    let of_time = |n: u64| Some(in_words(&sure_of(bot?, &seconds(n)?)));
    let send = |n: Number| takes(bot, n).ok();
    // 12-345 may be 12 345 with a dash for its space, as in a link. 110-105 may
    // be that or a basketball score.
    let one_number = threes(&word.split('-').collect::<Vec<_>>())
        .and_then(|n| Number::read(&n))
        .and_then(send);
    // A bot that counts millions has no use for a game's scores.
    let score = |a: u64, b: u64| {
        let small = counts::own(&bot?["watch"]).each == 1;
        let (total, won) = (whole_number(a + b)?, whole_number(a.abs_diff(b))?);
        let (total, won) = (send(total)?, send(won)?);
        small.then(|| format!(
            "For a game's total, write {total}. For the difference, write {won}.\nFor one team's score, write just that score."
        ))
    };
    let text = match (parts.as_slice(), timed, bot, unit) {
        ([h, m, s], true, None, _) => {
            let all = h * 3600 + m * 60 + s;
            let or = match s {
                0 => format!(", or {} minutes", all / 60),
                _ => String::new(),
            };
            format!(
                "Nothing was recorded.\nYour rule needs one number. Write {said} as {all} seconds{or}.\nInclude the unit and use it for every report."
            )
        }
        ([a, b], true, None, _) => {
            let all = a * 60 + b;
            format!(
                "Nothing was recorded.\nYour rule needs one number. What does {said} mean?\nFor hours and minutes, write {all} minutes.\nFor minutes and seconds, write {all} seconds.\nInclude the unit and use it for every report."
            )
        }
        ([h, m, s], true, Some(_), unit) => {
            let all = h * 3600 + m * 60 + s;
            match unit {
                Some(each) => {
                    let (own, a) = match each {
                        1 => ("seconds", ""),
                        60 => ("minutes", "minute"),
                        _ => ("hours", "hour"),
                    };
                    match seconds(all) {
                        Some(n) => {
                            return Some(Told::sure(
                                bot,
                                Unit::Said,
                                |n| {
                                    format!(
                                        "Nothing was recorded.\nThis bot counts {own}. Write {n} instead of {said}."
                                    )
                                },
                                &n,
                            ));
                        }
                        None => format!(
                            "Nothing was recorded.\n{said} is {all} seconds. This bot counts {own}.\nMake a new bot that counts seconds. Use {each} seconds for each {a}."
                        ),
                    }
                }
                None => format!(
                    "{said} needs to be one number. If your rule counts seconds, write {all}.\nOtherwise, make a bot that counts seconds."
                ),
            }
        }
        ([a, b], true, Some(_), Some(3600)) => match seconds(a * 3600 + b * 60) {
            Some(n) => {
                return Some(Told::sure(
                    bot,
                    Unit::Said,
                    |n| {
                        format!(
                            "Nothing was recorded.\nYour bot counts hours. {said} is {}. Write {n}.",
                            lasting(*a, "hours", *b, "minutes")
                        )
                    },
                    &n,
                ));
            }
            None => format!(
                "Nothing was recorded.\nYour bot counts hours and needs one number for {said}.\nMake a bot that counts minutes. Then {said} is {} and each hour is 60.",
                a * 60 + b
            ),
        },
        ([a, b], true, Some(_), Some(60)) => {
            let all = a * 60 + b;
            let (long, short) = (
                lasting(*a, "hours", *b, "minutes"),
                lasting(*a, "minutes", *b, "seconds"),
            );
            let short = match of_time(all) {
                Some(n) => format!("For {short}, write {n}."),
                None => {
                    format!("For {short}, make a new bot that counts seconds, where it's {all}.")
                }
            };
            let all = of_time(all * 60)?;
            format!(
                "Nothing was recorded.\nThis bot counts minutes. For {long}, write {all}. {short}"
            )
        }
        ([a, b], true, Some(_), Some(_)) => {
            let all = a * 60 + b;
            format!(
                "Nothing was recorded.\nThis bot counts seconds. For {}, write {}. For {}, write {}.",
                lasting(*a, "minutes", *b, "seconds"),
                of_time(all)?,
                lasting(*a, "hours", *b, "minutes"),
                of_time(all * 60)?
            )
        }
        ([a, b], false, _, _) if one_number.is_some() => {
            // Three digits on both sides are a score only in basketball.
            let game = [a, b].iter().all(|n| (50..200).contains(*n));
            let two = game.then_some((*a, *b));
            let two = two.and_then(|(a, b)| score(a, b));
            let two = two.unwrap_or_else(|| format!("If you meant two numbers, write {one}."));
            format!(
                "Nothing was recorded.\nIf {said} is one number, write {}. {two}",
                one_number?
            )
        }
        ([_, _], _, _, _) if cut == '/' => {
            // One word's slash can be a fraction. "5 of 7" is a vote.
            let part = (!word.contains('-')).then_some(word);
            let part = part.and_then(fraction).and_then(|n| Number::read(&n));
            match part.and_then(send) {
                Some(n) => format!(
                    "Nothing was recorded.\nIf {said} is a fraction, write {n}.\nIf you meant two numbers, write {one}."
                ),
                None => format!("Nothing was recorded.\n{said} is two numbers. Write {one}."),
            }
        }
        ([_, _], _, None, _) => {
            format!("Nothing was recorded.\n{said} is two numbers. Write {one}.")
        }
        ([a, b], timed, _, _) => match score(*a, *b) {
            Some(two) => format!(
                "Nothing was recorded.\n{said} gives two numbers. A report needs one. {two}{}",
                match whole_number(a * 60 + b).filter(|_| timed).and_then(send) {
                    Some(n) => format!(
                        " For a time, write {n} if you count in the smaller unit\n(minutes for hours and minutes, seconds for minutes and seconds)."
                    ),
                    None => String::new(),
                }
            ),
            None => format!("Nothing was recorded.\n{said} is two numbers. Write {one}."),
        },
        // 1-234-567, from a link.
        _ => {
            let n = one_number?;
            return Some(Told::sure(
                bot,
                Unit::Not,
                |n| {
                    format!(
                        "Nothing was recorded.\nBot Core needs just the number here. Write {n} instead of {said}."
                    )
                },
                &n,
            ));
        }
    };
    Some(Told::asks(&text))
}

/// Every unit of time a rule can count in, and its seconds.
const TIMES: [(u64, &str); 4] = [
    (DAY, "days"),
    (3600, "hours"),
    (60, "minutes"),
    (1, "seconds"),
];

/// A time on a clock, such as 1:15 PM, 10:42 a.m. or 1pm. The 1:15 alone would be
/// 75 minutes, and it's 795 after midnight.
struct OnTheClock {
    said: String,
    /// Seconds after midnight.
    at: u64,
}
/// A time before 6 AM is often the end of the night before.
const EARLY: u64 = 6 * 3600;

/// The words after a rule's comparison or a report's source, one by one. The
/// page's one box holds "10:30 AM EST" as one word, and a link "10:30-AM-EST".
/// Its unit box makes "AM EST" into "AM-EST", and PM-10 is dust.
fn apiece(words: &[String]) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for w in words.iter().flat_map(|w| w.split_whitespace()) {
        // "noon-ET" is a time, and the unit of "5 midnight-snacks" isn't.
        let named = || {
            let before = all.last();
            starts_at_noon(w) && before.is_none_or(|before| starts_the_rest(before))
        };
        let joined = w.starts_with(|c: char| c.is_ascii_digit()) || half_a_day(w) || named();
        let parts = w.split(|c: char| joined && c == '-');
        let parts = parts.filter(|w| !w.is_empty()).map(str::to_owned);
        let parts = parts.collect::<Vec<_>>();
        all.extend(parts);
    }
    all
}
/// The hour an AM or a PM starts from, however it's written.
fn am_or_pm(word: &str) -> Option<u64> {
    let low = word.to_ascii_lowercase().replace(".m", "m");
    match low.trim_end_matches('.') {
        "am" => Some(0),
        "pm" => Some(12),
        _ => None,
    }
}
/// Noon is 12 PM, and midnight is 12 AM.
fn noon_or_midnight(word: &str) -> Option<u64> {
    match word.to_ascii_lowercase().as_str() {
        "midnight" => Some(0),
        "noon" => Some(12),
        _ => None,
    }
}
/// "noon-ET" in a link, and "noon ET" in a page's box.
fn starts_at_noon(words: &str) -> bool {
    let first = words.split(['-', ' ']).next();
    first.is_some_and(|word| noon_or_midnight(word).is_some())
}
/// A number with AM or PM on it or after it, or noon or midnight: the number, the
/// 0 or the 12, and how many words that took.
fn halved(words: &[String]) -> Option<(&str, u64, usize)> {
    let one = words.first()?;
    if let Some(half) = noon_or_midnight(one) {
        return Some(("12", half, 1));
    }
    if !one.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let end = one.find(|c: char| !(c.is_ascii_digit() || ":.".contains(c)));
    match end {
        Some(end) => Some((&one[..end], am_or_pm(&one[end..])?, 1)),
        // "1:15 PM", and never the "1 1PM" of one 1 PM ferry.
        None => {
            let next = words.get(1)?;
            let half = am_or_pm(next).or_else(|| noon_or_midnight(next));
            Some((one, half?, 2))
        }
    }
}
/// The time these words start with, and how many of them it took.
fn on_the_clock(words: &[String]) -> Option<(OnTheClock, usize)> {
    let (time, half, used) = halved(words)?;
    let named = noon_or_midnight(&words[used - 1]).is_some();
    if named && !["12", "12:00"].contains(&time) {
        return None;
    }
    let whole = |s: &str| {
        let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        s.parse::<u64>().ok().filter(|_| digits)
    };
    let mut parts = time.split([':', '.']);
    let h = whole(parts.next()?).filter(|h| (1..=12).contains(h))?;
    let mut at = (h % 12 + half) * 3600;
    let (mut said, mut each) = (h.to_string(), 60);
    for part in parts {
        let n = whole(part).filter(|n| *n < 60 && part.len() == 2 && each > 0)?;
        at += n * each;
        each /= 60;
        said += &format!(":{part}");
    }
    let half = if half == 0 { "AM" } else { "PM" };
    let said = format!("{said} {half}");
    Some((OnTheClock { said, at }, used))
}
/// What to say to "1:15 p", "9 o'clock", "9 at night", "1:60 PM" and "0 PM".
/// Their numbers alone would be something else.
fn no_such_time(words: &[String], own: &str) -> Option<String> {
    let clock = |w: &str| {
        let parts = w.split(':').collect::<Vec<_>>();
        let digits = |p: &&str| (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
        (2..=3).contains(&parts.len())
            && parts.iter().all(digits)
            && parts[1..].iter().all(|p| p.len() == 2)
    };
    let after = words.get(1).filter(|w| {
        w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '(')
            && !starts_the_rest(w)
            && seconds_in(w).is_none()
            && !label(&words[1..].join("-")).eq_ignore_ascii_case(own)
    });
    // "9 at night", and never 30 of them.
    let hour = |w: &str| {
        let hour = w.split(['.', ':']).next().and_then(|h| h.parse().ok());
        hour.is_some_and(|h: u64| (1..=12).contains(&h))
    };
    let part_of_a_day = || {
        let rest = label(&words[1..].join("-")).to_ascii_lowercase();
        let parts = [
            "oclock",
            "at-night",
            "in-the-morning",
            "in-the-afternoon",
            "in-the-evening",
        ];
        parts.iter().any(|part| {
            let rest = rest.strip_prefix(part);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
    };
    let said = match halved(words) {
        Some((.., used)) => words[..used].join(" "),
        None if clock(words.first()?) && after.is_some() => words.join(" "),
        None if hour(words.first()?) && after.is_some() && part_of_a_day() => words.join(" "),
        None => return None,
    };
    Some(format!(
        "Nothing was recorded.\nBot Core can't read {said} as a time. For a time of day, include AM or PM,\nas in 1:15 PM. For how long something took, write just the number."
    ))
}
/// "Between 9 and 11 PM" leaves the 9 to guess, and so does "9 PM and 11".
const BOTH: &str = "Nothing was recorded.\nInclude AM or PM with both times, as in between 10 PM and 2 AM.\nFor how long something took, write just the numbers.";
/// Whether a second time comes after a first number that isn't one.
fn only_second(all: &[String], range: bool) -> bool {
    let number =
        |w: &String| w.starts_with(|c: char| c.is_ascii_digit()) || noon_or_midnight(w).is_some();
    let Some(at) = all.iter().skip(1).position(number).map(|i| i + 1) else {
        return false;
    };
    let joined = range && at == 1 || all.get(1).is_some_and(|w| starts_the_rest(w));
    let time = || halved(&all[at..]).is_some() || no_such_time(&all[at..], "").is_some();
    joined && time()
}
/// Whether a word joins a second number to the first, as in "10 AM and 2 PM".
fn starts_the_rest(word: &str) -> bool {
    ["and", "to"].contains(&word) || COMPARISONS.iter().any(|(name, ..)| *name == word)
}
/// Words no number can carry, such as a time zone. They're never dropped without
/// a word, because they can change the answer.
fn left_out(rest: &[&[String]], unit: &str) -> String {
    let rest = rest.iter().flat_map(|words| words.iter());
    let own = seconds_in(unit);
    let rest = rest.filter(|w| own.is_none() || seconds_in(w) != own);
    let rest = rest.cloned();
    match rest.collect::<Vec<_>>().join(" ") {
        none if none.is_empty() => none,
        rest => format!(
            " This leaves out {rest}. If it changes the time, adjust the rule\nand every report the same way."
        ),
    }
}
/// So many seconds in minutes, when every one of `times` is a whole number of
/// them.
fn in_minutes(times: &[u64]) -> (u64, &'static str) {
    match times.iter().all(|at| at.is_multiple_of(60)) {
        true => (60, "minutes"),
        false => (1, "seconds"),
    }
}

/// "1 minute", and "2 minutes".
fn one_or_more(n: u64, unit: &str) -> &str {
    match n {
        1 => unit.trim_end_matches('s'),
        _ => unit,
    }
}

/// A rule about a time of day, in words, and each way to write it as a number.
struct AtATime {
    text: String,
    /// The times as numbers, when only the person knows which of two days it is.
    which: String,
    ways: Vec<String>,
}
/// Midnight ends one day and starts the next, and a night runs from one into the
/// other. So a number can be a day more, and only the person knows which day.
fn at_a_time(words: &[String]) -> Option<AtATime> {
    let number = |w: &&String| w.contains(|c: char| c.is_ascii_digit()) || starts_at_noon(w);
    let from = 3 + words.iter().skip(3).take_while(|w| !number(w)).count();
    let comparison = words.get(3..from)?.join("-");
    let all = apiece(&words[from..]);
    let range = comparison == "between";
    let only = |text| AtATime {
        text,
        which: String::new(),
        ways: vec![],
    };
    let Some((first, used)) = on_the_clock(&all) else {
        let both = only_second(&all, range).then(|| BOTH.to_owned());
        return both.or_else(|| no_such_time(&all, "")).map(only);
    };
    let after = &all[used..];
    // "less-than 40 trips by 5 PM" has only one number, and 5 PM isn't it.
    let ends = after
        .iter()
        .position(|w| starts_the_rest(w) || range && number(&w));
    let (rest, more) = after.split_at(ends.unwrap_or(after.len()));
    let second = (0..more.len()).find_map(|i| {
        let (end, used) = on_the_clock(&more[i..])?;
        let joined = more[..i].join("-");
        let other = joined.trim_start_matches("and-").to_owned();
        Some((end, other, &more[i + used..]))
    });
    let range_of_two = second.is_some();
    if !range_of_two && (range || !more.is_empty()) {
        return Some(only(BOTH.into()));
    }
    let (is, ways, unit, alone, rest) = match second {
        None => {
            let ways = |unit, ns: &[u64]| {
                let known = COMPARISONS.iter().any(|(name, ..)| *name == comparison);
                let ways = ns.iter().map(|n| format!("{comparison} {n} {unit}"));
                ways.filter(|_| known).collect()
            };
            let (by, unit) = in_minutes(&[first.at]);
            let (n, later, said) = (first.at / by, (first.at + DAY) / by, &first.said);
            let (is, ways): (_, Vec<_>) = match first.at {
                0 => (
                    format!(
                        "Which midnight do you mean? The day ends {later} {unit} after midnight.\nIt starts at {n}."
                    ),
                    ways(unit, &[later, n]),
                ),
                1..EARLY => (
                    format!(
                        "{said} is {n} {} after midnight.\nIf your rule starts the day before, it's {later}.",
                        one_or_more(n, unit)
                    ),
                    ways(unit, &[n, later]),
                ),
                _ => (
                    format!("{said} is {n} {unit} after midnight."),
                    ways(unit, &[n]),
                ),
            };
            let alone = (first.at >= EARLY).then(|| format!("{n} {unit}"));
            (is, ways, unit, alone, left_out(&[after], unit))
        }
        Some((end, other, last)) => {
            // "at-most 2 PM and at-least 10 AM" starts at 10 AM.
            let upper = |word: &str| ["at-most", "less-than"].contains(&word);
            let lower = |word: &str| ["at-least", "more-than"].contains(&word);
            let (first, end, words) = match upper(&comparison) && lower(&other) {
                true => (end, first, Some((other.as_str(), &*comparison))),
                false if lower(&comparison) && upper(&other) => {
                    (first, end, Some((&*comparison, other.as_str())))
                }
                false => (first, end, range.then_some(("between", ""))),
            };
            if first.at == end.at {
                return Some(only(format!(
                    "Both times are {}. Nothing was saved.\nUse two different times, such as between 10 PM and 2 AM.",
                    end.said
                )));
            }
            let (by, unit) = in_minutes(&[first.at, end.at]);
            let (next, at) = match end.at <= first.at {
                true if end.at == 0 => (" at the end of the day", DAY),
                true => (" the next day", end.at + DAY),
                false => ("", end.at),
            };
            // "between 1 AM and 5 AM" can be a night that starts the day before.
            let early = at < EARLY;
            let days: &[u64] = if early { &[0, DAY] } else { &[0] };
            let ways = days.iter().filter_map(|day| {
                let (low, high) = words?;
                let (a, b) = ((first.at + day) / by, (at + day) / by);
                let way = format!("{low} {a} and {high} {b} {unit}");
                Some(way.replace("  ", " "))
            });
            let (a, b) = (first.at / by, at / by);
            let mut is = format!(
                "{} is {a} {} after midnight, and {}{next} is {b}.",
                first.said,
                one_or_more(a, unit),
                end.said
            );
            if early {
                let day = DAY / by;
                is += &format!(
                    " If your rule starts the day before, they're {} and {}.",
                    a + day,
                    b + day
                );
            }
            (
                is,
                ways.collect(),
                unit,
                None,
                left_out(&[rest, last], unit),
            )
        }
    };
    let write = match ways.as_slice() {
        _ if alone.is_some() => alone.unwrap_or_default(),
        [one] => one.clone(),
        [_, _] if range_of_two => format!("both numbers in {unit}"),
        [_, _] => format!("the number you mean in {unit}"),
        _ => format!("the rule in {unit}"),
    };
    Some(AtATime {
        text: format!(
            "Nothing was recorded.\nYour rule needs a number for the time of day. {is}\nWrite {write}. Use the same unit for every report.{rest}"
        ),
        which: if ways.len() > 1 { is } else { String::new() },
        ways,
    })
}
/// The lines for a rule about a time of day, one for each way to read it. HINTS
/// in browser-bot/page.html has the words before them.
fn lines_for(ways: &[String], new: &str) -> String {
    let leads: &[&str] = match ways.len() {
        1 => &["To make that, type this line."],
        _ => &[
            "To make the first, type this line.",
            "To make the second, type this line.",
        ],
    };
    let lines = leads.iter().zip(ways);
    lines
        .map(|(lead, way)| format!("\n{lead}\n./botcore --bot new {new} {way}"))
        .collect()
}
/// Those lines for a rule just typed.
#[allow(dead_code)]
pub(crate) fn timed_lines(name: &str, words: &[String]) -> String {
    let words = as_typed(words);
    match (at_a_time(&words), words.as_slice()) {
        (Some(time), [source, event, measure, ..]) => {
            let about = [label(source), subject(event), subject(measure)].join(" ");
            lines_for(&time.ways, &format!("{name} {about}"))
        }
        _ => String::new(),
    }
}

impl OnTheClock {
    /// What to say to a report of one. Only the person knows whether the rule
    /// counts from midnight, and which day an early hour was on.
    fn in_report(&self, d: &Value, rest: &[String]) -> Told {
        let (w, said, mut either) = (&d["watch"], &self.said, vec![]);
        let (by, unit) = in_minutes(&[self.at]);
        let (n, later) = (self.at / by, (self.at + DAY) / by);
        let own = counted(w);
        let each = seconds_in(&own);
        let past = each.is_some_and(|each| {
            // "less-than 1440" is kept as the number just under it.
            let (rule, day) = (decimal::plain(d), DAY as f64 / each as f64);
            let end = |k: &str| Number::read(&decimal::short(&rule["rule"][k]));
            let last = end("to").or_else(|| end("target"));
            last.is_some_and(|end| end.size() >= day)
        });
        let two_days = past || self.at < EARLY;
        let or = match (self.at, two_days) {
            (0, _) => format!(" for the start of the day, or {later} for the end of it"),
            (_, true) => format!(", or {later} if it was the next day"),
            _ => String::new(),
        };
        let text = if half_a_day(&own) {
            format!(
                "Your bot treats {own} as a unit, so it can't put times in order.\nMake a bot that counts {unit} after midnight. Then {said} is {n}{or}."
            )
        } else if each.is_some() {
            let mut send = |seconds| {
                let n = whole_number(seconds)?;
                let send = sure_of(d, &counts(d, n, &Given::new("seconds")).exact()?);
                either.push(send.clone());
                Some(in_words(&send))
            };
            let same = send(self.at);
            let after = same.as_ref().filter(|_| two_days);
            let after = after.and_then(|_| send(self.at + DAY));
            let away = "If your rule starts at another time, count from that time instead.";
            let night = match past && self.at < EARLY {
                true => format!(
                    " Your rule runs to midnight or later. On that night, {said} falls the next day."
                ),
                false => String::new(),
            };
            match (same, after) {
                (Some(start), Some(end)) if self.at == 0 => format!(
                    "Which midnight was it? For the end of the day, send {end}.\nFor the start of the day, send {start}. {away}"
                ),
                (Some(same), Some(after)) => format!(
                    "For {said} on the day your rule starts, send {same}.\nFor the next day, send {after}.{night} {away}"
                ),
                (Some(same), None) => format!(
                    "{said} is a time of day. If your rule counts from midnight, send {same}. {away}"
                ),
                (None, _) => format!(
                    "{said} is a time of day. If you're counting from midnight, make a bot\nthat counts {unit}. For this time, use {n}{or}."
                ),
            }
        } else if decimal::unit_of(w).name.is_empty() {
            format!(
                "{said} is a time of day. In {unit} after midnight, it's {n}{or}.\nGive the number in the unit you intended."
            )
        } else {
            format!(
                "{said} is a time of day. Give the number in {}, the unit your bot counts.",
                ours(w)
            )
        };
        if self.at == 0 {
            either.reverse();
        }
        Told {
            text: screen(&format!(
                "Nothing was recorded. {text}{}",
                left_out(&[rest], &own)
            )),
            send: None,
            either,
        }
    }
}
/// What to say to a report with a time of day in it.
fn time_in_report(d: &Value, words: &[String]) -> Option<Told> {
    let all = apiece(words);
    match on_the_clock(&all) {
        Some((time, used)) => Some(time.in_report(d, &all[used..])),
        None => {
            let said = no_such_time(&all, &decimal::unit_of(&d["watch"]).name)?;
            Some(screen(&format!("Nothing was recorded. {said}")).into())
        }
    }
}
/// A unit called AM or PM, from a rule such as "less-than 1 PM ET" in an older
/// bot. PM-10 is dust.
fn half_a_day(unit: &str) -> bool {
    let mut parts = unit.split('-');
    let half = parts.next().is_some_and(|half| am_or_pm(half).is_some());
    half && parts.all(|word| !word.contains(|c: char| c.is_ascii_digit()))
}
/// What an older bot like that got wrong, and how to make it again.
fn kept_time(name: &str, spare: &str, saved: &Value) -> Option<String> {
    let rule = boxes(&decimal::plain(saved));
    let word = |k: &str| st(&rule[k]).to_owned();
    let unit = word("unit");
    if !half_a_day(&unit) {
        return None;
    }
    let half = unit.split('-').next()?.replace('.', "");
    let half = half.to_ascii_uppercase();
    let spaced = unit.replace('-', " ");
    let comparison = word("comparison");
    let (low, high) = comparison.split_once(' ').unwrap_or((&comparison, ""));
    let mut line = ["source", "event", "measure"].map(word).to_vec();
    let about = line.join(" ");
    line.extend([low.to_owned(), word("target"), spaced.clone()]);
    if !word("to").is_empty() {
        line.extend(["and".into(), high.to_owned(), word("to"), spaced]);
    }
    line.retain(|w| !w.is_empty());
    let time = at_a_time(&line);
    let (which, ways) = time.map(|time| (time.which, time.ways)).unwrap_or_default();
    let text = screen(
        format!(
            "{name} treats {unit} as a unit, so it reads 12 {half} as later than 1 {half}.\nIts answers may be wrong. Make a new bot that counts minutes after\nmidnight, then give it your reports. {which}"
        )
        .trim_end(),
    );
    Some(text + &lines_for(&ways, &format!("{spare} {about}")))
}

/// A finish time with no unit. 4.5 could be hours and 4.45 could be 4:45, so
/// the numbers alone can't say which is less.
fn time_with_no_unit(w: &Value) -> bool {
    let name = st(&w["measure"]).to_ascii_lowercase();
    let words = name.split('-').collect::<Vec<_>>();
    // Goals at half time are goals.
    let part = ["half", "full", "part", "extra", "first", "over"];
    let time = |w: &str| ["time", "duration"].contains(&w);
    decimal::unit_of(w).name.is_empty()
        && match words.as_slice() {
            [.., before, last] if time(last) => !part.contains(before),
            [first, ..] => time(first),
            [] => false,
        }
}

/// 4.45 as the 4 and 45 of 4:45, for a person who typed a point. 4.3 could be
/// 4:30, and 4.5 is how people say half.
fn clock_parts(word: &str) -> Option<(u64, u64)> {
    let (whole, part) = word.split_once('.')?;
    let a = whole.parse::<u64>().ok().filter(|a| *a < 10_000)?;
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match (part.len(), part.parse::<u64>().ok()?) {
        (1, tenths @ 1..=4) => Some((a, tenths * 10)),
        (2, b @ 1..=59) => Some((a, b)),
        _ => None,
    }
}

/// 3.58 hours isn't 3 hours 58 minutes. It's a real number of hours, so it
/// counts, and the person is told what it was read as.
struct Clock {
    /// "3.58 hours is about 3 hours 35 minutes."
    read: String,
    /// "3 hours 58 minutes", which they may have meant.
    meant: String,
    /// That in the rule's own unit, when it's exact.
    write: Option<Send>,
    /// Or a rule in a smaller one.
    remake: String,
    /// About how many of the rule's own unit it is.
    size: f64,
}
fn clock(d: &Value, word: &str) -> Option<Clock> {
    let (big, small) = match seconds_in(&counted(&d["watch"]))? {
        3600 => ("hours", "minutes"),
        60 => ("minutes", "seconds"),
        _ => return None,
    };
    let (a, b) = clock_parts(word)?;
    Some(two_sizes(d, word, (a, big), (b, small, 60), b))
}

/// 7.8 pounds isn't 7 pounds 8 ounces, and 5.11 feet isn't 5 feet 11 inches.
/// It's the same slip as a clock's, though 7.8 pounds is an ordinary weight.
fn on_a_scale(d: &Value, word: &str) -> Option<Clock> {
    let w = &d["watch"];
    let unit = decimal::unit_of(w).name;
    let (big, small, each) = SIZES[1..].iter().find_map(|sizes| {
        let big = sized(sizes, &unit).filter(|s| s.2 > 1)?;
        Some((big.0, sizes.last()?.0, big.2))
    })?;
    // A river gauge gives feet in tenths, so 12.8 there is only 12.8.
    if big == "feet" && about_water(w) {
        return None;
    }
    let (whole, part) = word.split_once('.')?;
    let a = whole.parse().ok().filter(|a| (1..=100).contains(a))?;
    let b = part.parse().ok().filter(|b| (1..each).contains(b))?;
    let hundredths = match (part.len(), b) {
        // 7.5 is how people say seven and a half.
        (1, 5) => return None,
        (1, _) => b * 10,
        (2, _) => b,
        _ => return None,
    };
    Some(two_sizes(d, word, (a, big), (b, small, each), hundredths))
}

/// Whether a rule is about how high water is. Gauges give tenths of a foot.
fn about_water(w: &Value) -> bool {
    const WATER: [&str; 22] = [
        "swell",
        "river",
        "rivers",
        "creek",
        "stream",
        "bayou",
        "canal",
        "lake",
        "reservoir",
        "water",
        "gauge",
        "gage",
        "stage",
        "crest",
        "level",
        "tide",
        "tides",
        "flood",
        "flooding",
        "surge",
        "wave",
        "waves",
    ];
    ["measure", "event", "source"].iter().any(|k| {
        let name = st(&w[*k]).to_ascii_lowercase();
        name.split(['-', '_', '.']).any(|w| WATER.contains(&w))
    })
}

/// `word` as `a` of the big unit and `hundredths` of one, when it may have been
/// meant as `a` of the big unit and `b` of the small one.
fn two_sizes(
    d: &Value,
    word: &str,
    (a, big): (u64, &str),
    (b, small, each): (u64, &str, u64),
    hundredths: u64,
) -> Clock {
    let about = match hundredths * each % 100 {
        0 => "",
        _ => "about ",
    };
    let meant = lasting(a, big, b, small);
    let all = a * each + b;
    Clock {
        read: format!(
            "{word} {big} is {about}{}.",
            lasting(a, big, (hundredths * each + 50) / 100, small)
        ),
        write: whole_number(all).and_then(|n| counts(d, n, &Given::new(small)).exact()),
        remake: format!(
            "If you meant {meant}, make a new bot that counts {small}, where that's {all}."
        ),
        size: all as f64 / each as f64,
        meant,
    }
}

/// Whether a number fits a rule with these ends. It only chooses what to ask a
/// person about. The bot's own answer comes from `verdict`.
fn fits(rule: &Value, ends: &[Number], n: f64) -> bool {
    let end = |i: usize| ends.get(i).map_or(f64::NAN, |end| end.size());
    match st(&rule["op"]) {
        "gte" => n >= end(0),
        "gt" => n > end(0),
        "lte" => n <= end(0),
        "lt" => n < end(0),
        "between" => n >= end(0) && n <= end(1),
        _ => n == end(0),
    }
}

/// Many places write 1200 as 1.200, which is a little over 1 here. The number
/// it would be there.
fn grouped_with_a_point(word: &str) -> Option<String> {
    let (whole, part) = word.split_once('.')?;
    let first = whole.strip_prefix('-').unwrap_or(whole);
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let three = (1..=3).contains(&first.len()) && part.len() == 3;
    (three && digits(first) && digits(part) && !first.starts_with('0'))
        .then(|| format!("{whole}{part}"))
}

/// Two ways to write one number, such as 1.200 and 1.2.
#[allow(dead_code)]
pub(crate) fn same_number(a: &str, b: &str) -> bool {
    Number::read(&minus(a.trim())).is_some_and(|n| Number::read(b) == Some(n))
}

/// What a rule's own numbers were read as, when that may not be what was meant.
pub(crate) fn misread(goal: &Value, words: &[String]) -> Option<String> {
    if time_with_no_unit(&goal["watch"]) {
        return Some(screen(
            "This rule has no unit. Make a new bot. Put days, hours, minutes or seconds\nafter the number and use that unit for every report.",
        ));
    }
    let ends = words.iter().skip(3).map(|word| minus(word.trim()));
    let read = ends.into_iter().find_map(|word| {
        let time = clock(goal, &word).or_else(|| on_a_scale(goal, &word));
        let time = time.map(|time| match time.write {
            Some(n) => format!(
                "{} If you meant {}, make a new bot with {n}.",
                time.read, time.meant
            ),
            None => format!("{} {}", time.read, time.remake),
        });
        let read = time.or_else(|| {
            let meant = grouped_with_a_point(&word)?;
            let n = Number::read(&word)?;
            Some(format!(
                "Your bot reads {word} as {n}.\nIf you meant {meant}, make a new bot with {meant}."
            ))
        })?;
        Some(screen(&read))
    });
    read.or_else(|| below_zero_rule(goal).map(|text| screen(&text)))
}

/// A number with a second way to read it, or one that doesn't fit its rule.
struct Question {
    /// "It read 72 as 72 days. If the report said 72 hours," and then what to
    /// send. When there's no number for that, it says what to do instead.
    read: String,
    meant: Option<Send>,
    right: Right,
}
/// How a person says that an odd number is right as it is.
#[derive(Clone, Copy, PartialEq)]
enum Right {
    /// With its unit, since 84 C is never 84 F.
    Unit,
    /// With three digits after the point: 4.450 hours is never 4:45.
    Digits,
    /// With a plus: +7 is never 7 below zero.
    Above,
    /// What rose didn't fall, so its fall is 0.
    Rose,
    /// The rule may be the slip. 8400000.0 says that it isn't.
    Rule,
}
impl Right {
    /// What to type to say so, before the unit.
    fn figures(self, n: &str) -> String {
        match (self, n.split_once('.')) {
            (Right::Unit, _) => n.into(),
            (Right::Above, _) => format!("+{}", n.trim_start_matches('+')),
            (Right::Rose, _) => "0".into(),
            (Right::Digits | Right::Rule, None) => format!("{n}.0"),
            (Right::Digits, Some((whole, part))) => format!("{whole}.{part:0<3}"),
            (Right::Rule, Some(_)) => format!("{n}0"),
        }
    }
}
impl Question {
    fn new(read: String, meant: Option<Send>, right: Right) -> Self {
        Question { read, meant, right }
    }
    /// Before anything is recorded: both ways to read it, and what to type for
    /// each.
    fn first(&self, d: &Value, n: &str) -> Told {
        let w = &d["watch"];
        let read = match self.read.strip_prefix("It read ") {
            Some(read) => format!("This bot would read {read}"),
            None => self.read.replace("so it read ", "so it would read "),
        };
        let meant = self.meant.as_ref().map(|meant| sure_of(d, meant));
        let send = match &meant {
            Some(meant) => format!(" send {}.", in_words(meant)),
            None => String::new(),
        };
        let sure = match self.right {
            Right::Rose => "0".into(),
            right => format!("{} {}", right.figures(n), counted(w)),
        };
        let right = match self.right {
            Right::Rose => "it rose".into(),
            Right::Rule => "the rule is right".into(),
            _ => format!("{n} {} is right", ours(w)),
        };
        let mut told = Told::asks(&format!(
            "Nothing was recorded. {read}{send} If {right}, send {}.",
            in_words(&sure)
        ));
        told.either = meant.into_iter().chain([sure]).collect();
        told
    }
    /// Beside an answer the bot already gave for it. `id` is the report's, for a
    /// final from the rule's own source.
    fn after(&self, d: &Value, name: &str, source: &str, id: Option<&str>) -> String {
        let (read, Some(meant)) = (&self.read, &self.meant) else {
            return screen(&self.read);
        };
        let meant = sure_of(d, meant);
        // The page shows no line to type, so the number is in the words too.
        let figures = |c: char| !(c.is_ascii_digit() || c == '-' || c == '.');
        let named = read
            .split(figures)
            .any(|n| n.trim_end_matches('.') == meant);
        let send = match named {
            true => "send",
            false => &format!("write {}. Send", in_words(&meant)),
        };
        screen(&match id {
            None => format!("{read} send it again as {}.", in_words(&meant)),
            Some(id) => format!(
                "{read} {send} it again and say so.\n./botcore --bot tell {name} {source} {meant} --replaces {id}"
            ),
        })
    }
}

/// -5.2 million-viewers as "-5.2 million viewers".
fn in_words(typed: &str) -> String {
    match typed.split_once(' ') {
        Some((n, unit)) => format!("{n} {}", shown(unit)),
        None => typed.into(),
    }
}
/// What to type for a number that isn't in doubt, so the bot takes it without a
/// question: 23 F for -5 C, and 4.450 hours for 267 minutes.
fn sure_of(d: &Value, send: &Send) -> String {
    let (mut word, mut given) = (send.to_string(), false);
    while let Some(asked) = question(d, &word, given) {
        let more = asked.right.figures(&word);
        if asked.right == Right::Rose || (given && more == word) {
            break;
        }
        (word, given) = (more, true);
    }
    match given {
        true => format!("{word} {}", counted(&d["watch"])),
        false => word,
    }
}

/// What to ask about a report's number, if anything. It's the only place that
/// decides. One that's far from the rule and close to it in another unit or
/// size gets a question. An ordinary one, such as 4.45 hours, only gets one when
/// the other way to read it would change the answer. `given` says the unit was
/// named, and `word` is the number as it was typed.
fn question(d: &Value, word: &str, given: bool) -> Option<Question> {
    let (w, rule) = (&d["watch"], &d["rule"]);
    let above = word.starts_with('+');
    let word = word.trim_start_matches('+');
    // 8400000.0 was typed that way to say it's right.
    let exact = word.contains('.') && word.ends_with('0');
    let n = Number::read(word)?;
    let ends = ends(d);
    if let Some((unit, larger)) = another_time(w, &ends, n).filter(|_| !given) {
        let each = seconds_in(&counted(w))?;
        let small = TIMES.iter().find(|(s, _)| s * 60 == unit);
        let (meant, all, of) = match clock_parts(word).zip(small) {
            Some(((a, b), (_, small))) => (
                lasting(a, larger, b, small),
                whole_number(a * 60 + b)?,
                *small,
            ),
            None => (amount(word, larger), n, larger),
        };
        let read = format!(
            "It read {word} as {}. If the report said {meant},",
            amount(word, TIMES.iter().find(|(s, _)| *s == each)?.1)
        );
        return Some(match counts(d, all, &Given::new(of)).exact() {
            Some(n) => Question::new(read, Some(n), Right::Unit),
            None => Question::new(
                format!("{read} make a new bot that counts {larger}."),
                None,
                Right::Unit,
            ),
        });
    }
    if let Some((a, b)) = clock_parts(word).filter(|_| !given && time_with_no_unit(w)) {
        return Some(Question::new(
            format!(
                "Your rule has no unit. Your bot reads {word} as a plain number.\nIf the report said {a}:{b:02}, make a bot that counts in the smaller unit\n(minutes or seconds). In that unit, {a}:{b:02} is {}.",
                a * 60 + b
            ),
            None,
            Right::Unit,
        ));
    }
    // 4.45 hours and 7.8 pounds are often just that.
    let turns = |meant: &Clock| fits(rule, &ends, meant.size) != fits(rule, &ends, n.size());
    if let Some(time) = clock(d, word).or_else(|| on_a_scale(d, word)).filter(turns) {
        let read = match time.write {
            Some(_) => format!("{} If the report said {},", time.read, time.meant),
            None => format!("{} {}", time.read, time.remake),
        };
        return Some(Question::new(read, time.write, Right::Digits));
    }
    if let Some((read, meant)) = maybe_other_sign(d, n, &ends).filter(|_| !above) {
        let right = match n < Number::ZERO {
            true => Right::Rose,
            false => Right::Above,
        };
        return Some(Question::new(format!("It read {read}"), Some(meant), right));
    }
    let other = || {
        maybe_other_scale(d, n, &ends)
            // 1.350 is more likely 1350 than 1.35 thousand, and that comes below.
            .or_else(|| maybe_many(d, n, &ends).filter(|_| grouped_with_a_point(word).is_none()))
            .or_else(|| maybe_share(d, n, &ends))
    };
    if let Some((read, meant)) = (!given).then(other).flatten() {
        let read = format!("It read {read}");
        return Some(Question::new(read, Some(meant), Right::Unit));
    }
    // 9400 to a bot that counts million viewers isn't 9400 million, and it may
    // not be 9400 either.
    let ours = ours(w);
    if !given && counts::own(w).each > 1 && n.size() >= 1_000.0 && !near(&ends, n) {
        return Some(Question::new(
            format!(
                "Your bot read {n} as {n} {ours}, far from the number in your rule.\nCheck the report, then send the number in {ours}."
            ),
            None,
            Right::Unit,
        ));
    }
    if let Some(read) = maybe_many_in_rule(d, n, &ends).filter(|_| !exact) {
        return Some(Question::new(read, None, Right::Rule));
    }
    // The rule was typed as 1.200, kept as 1.2, and hears 900. 4.5 minutes and
    // 605 of them are both just that.
    let timed = seconds_in(&counted(w)).is_some();
    if let Some((end, meant)) = ends.iter().filter(|_| !timed).find_map(|end| {
        let far = n.size() / end.size();
        let short = (1.0..1000.0).contains(&end.size()) && end.places() > 0;
        let meant = end.times(1000)?;
        (short && n.places() == 0 && n.size() >= 100.0 && (32.0..32_000.0).contains(&far))
            .then_some((end, meant))
            .filter(|(_, meant)| meant.places() == 0 && !exact)
    }) {
        return Some(Question::new(
            format!("This rule says {end}. If you meant {meant}, make a new bot with {meant}."),
            None,
            Right::Rule,
        ));
    }
    // 98.498 to a rule of 98.4 is only that. 5375 tickets is 5.375 thousand.
    let far = !near(&ends, n) && counts::own(w).each == 1;
    if given || !far || !ends.iter().any(|end| end.size() >= 100.0) {
        return None;
    }
    let meant = bare(d, Number::read(&grouped_with_a_point(word)?)?)?;
    let read = format!("It read {word} as {n}. If the report said {meant},");
    Some(Question::new(read, Some(meant), Right::Unit))
}

/// The revision of a report whose number the bot asked about first, and the
/// person said it was right. Any other report from a person is revision "1".
#[allow(dead_code)]
pub(crate) const SURE: &str = "confirmed";

/// The question beside a report the bot already has, as an older one may hold
/// 8400000 to a bot that counts million viewers. `o` is the report on record.
#[allow(dead_code)]
pub(crate) fn on_record(d: &Value, o: &Value, name: &str) -> Option<String> {
    let (w, own) = (&d["watch"], decimal::unit_of(&d["watch"]));
    let sure = o["source_rev"] == SURE;
    if sure || own.parts || o["unit"] != w["unit"] || o["source"] != w["source"] {
        return None;
    }
    let said = decimal::text(&decimal::said(&o["value"], &own));
    let id = o["source_record"].as_str()?;
    Some(question(d, &said, false)?.after(d, name, st(&o["source"]), Some(id)))
}

/// Whether the rule says yes to this number. It only chooses what to ask a
/// person about. The bot's own answer comes from `verdict`.
pub(crate) fn holds(rule: &Value, ends: &[Number], n: Number) -> bool {
    match (st(&rule["op"]), ends) {
        ("gte", [end, ..]) => n >= *end,
        ("gt", [end, ..]) => n > *end,
        ("lte", [end, ..]) => n <= *end,
        ("lt", [end, ..]) => n < *end,
        ("between", [low, high, ..]) => n >= *low && n <= *high,
        (_, [end, ..]) => n == *end,
        _ => false,
    }
}

/// 84 to a bot that asks for 30 C or more is far from it, and 84 F is 28.89 C.
/// It only asks when the other scale is close to the rule and the answer turns
/// on it, so a real 10 F to a rule of 32 F isn't questioned.
fn maybe_other_scale(d: &Value, n: Number, ends: &[Number]) -> Option<(String, Send)> {
    let own = decimal::unit_of(&d["watch"]).name;
    let (other, far, near) = match own_scale(&d["watch"])? {
        'F' => ("C", 4_000, 2_000),
        'C' => ("F", 2_200, 1_100),
        _ => return None,
    };
    let meant = counts(d, n, &Given::new(other)).asked()?;
    let off = |n: Number| {
        let gap = |end: &Number| {
            let places = n.places().max(end.places()).max(2);
            let gap = i128::from(n.at(places)?) - i128::from(end.at(places)?);
            Some(gap.abs() / 10i128.pow(places as u32 - 2))
        };
        ends.iter().filter_map(gap).min()
    };
    let apart = off(n)? >= far && off(meant.number())? <= near;
    let turns = holds(&d["rule"], ends, n) != holds(&d["rule"], ends, meant.number());
    (apart && turns).then(|| {
        (
            format!(
                "{n} as {n} {}. {n} {other} is {}. If the report said {n} {other},",
                own.replace('-', " "),
                meant.is()
            ),
            meant,
        )
    })
}

/// 98400000 to a bot that counts millions, and 120 to one that asks for
/// 100000000.
fn maybe_many(d: &Value, n: Number, ends: &[Number]) -> Option<(String, Send)> {
    let (ours, own) = (ours(&d["watch"]), counts::own(&d["watch"]));
    let close = |meant: &Send| near(ends, meant.number());
    if own.each > 1 {
        // 5 is five dozen to a bot that needs 3, and 40 may be 40 eggs.
        let end = ends.iter().map(|end| end.size()).fold(0.0, f64::max);
        if n.size() < end * (own.each as f64).sqrt() {
            return None;
        }
        let meant = counts(d, n, &Given::many(1, &own.of))
            .asked()
            .filter(close)?;
        // A unit that's only "million" has no word for what they are.
        let named = words_in(&counted(&d["watch"])).len() > 1;
        let said = match named {
            true => format!("{n} {}", shown(&own.of)),
            false => n.to_string(),
        };
        let read =
            format!("{n} as {n} {ours}. If the report said {said}, that's {meant} {ours}, so");
        return Some((read, meant));
    }
    // 5.2 for 5200 has a point, and a count of 5 may well be 5.
    let end = ends.iter().map(|end| end.size()).fold(0.0, f64::max);
    let short = end >= 1_000_000.0 || (end >= 1_000.0 && n.places() > 0);
    let names = [
        (1_000, "thousand"),
        (1_000_000, "million"),
        (1_000_000_000, "billion"),
    ];
    let (meant, name) = names.into_iter().find_map(|(each, name)| {
        let meant = counts(d, n, &Given::many(each, &own.of)).asked();
        Some((meant.filter(close)?, name))
    })?;
    (short && n.size() < 1_000.0 && n.size() < end / 100.0).then(|| {
        (
            format!(
                "{n} as {n}. It won't treat that as {n} {name}. If the report said {n} {name},"
            ),
            meant,
        )
    })
}

/// 8400000 to a rule of 9, whose "million" got lost.
fn maybe_many_in_rule(d: &Value, n: Number, ends: &[Number]) -> Option<String> {
    let w = &d["watch"];
    let end = ends.iter().map(|end| end.size()).fold(0.0, f64::max);
    if !counts::may_count_things(w)
        || counts::own(w).each > 1
        || end > 1_000.0
        || n.size() < 10_000.0
    {
        return None;
    }
    let times = |each| {
        let meant = |end: &Number| Some(counts::in_rule(*end, each, 1)?.number());
        ends.iter().map(meant).collect::<Option<Vec<_>>>()
    };
    let near = |ends: &Vec<Number>| {
        let end = ends.iter().map(|end| end.size()).fold(0.0, f64::max);
        (0.2..=5.0).contains(&(n.size() / end))
    };
    let meant = [1_000, 1_000_000, 1_000_000_000]
        .into_iter()
        .filter_map(times)
        .find(near)?;
    let list = |ends: &[Number]| {
        let ends = ends.iter().map(Number::to_string).collect::<Vec<_>>();
        ends.join(" to ")
    };
    (holds(&d["rule"], ends, n) != holds(&d["rule"], &meant, n)).then(|| {
        let (ends, meant) = (list(ends), list(&meant));
        format!(
            "Your rule says {ends}. That's far from {n}.\nIf you meant {meant}, make a new bot with {meant}."
        )
    })
}

/// 0.61 to a rule about 60 percent, for a report that gives a share of 1, and
/// 59 to a rule about a share of 0.6.
fn maybe_share(d: &Value, n: Number, ends: &[Number]) -> Option<(String, Send)> {
    let w = &d["watch"];
    let end = ends.iter().map(|end| end.size()).fold(0.0, f64::max);
    let part = |end: &Number| end.size() > 0.0 && end.size() <= 1.0;
    let share = [
        "share",
        "rate",
        "ratio",
        "turnout",
        "approval",
        "chance",
        "probability",
        "odds",
    ];
    let share = words_in(st(&w["measure"]))
        .iter()
        .any(|w| share.contains(&w.as_str()));
    if share && decimal::unit_of(w).name.is_empty() && ends.iter().all(part) {
        let meant = counts(d, n, &Given::percent(&counted(w))).exact()?;
        let turns = holds(&d["rule"], ends, n) != holds(&d["rule"], ends, meant.number());
        return ((1.0..=100.0).contains(&n.size()) && n != whole_number(1)? && turns).then(|| {
            (
                format!("{n} as {n} on a scale where 1 is the whole.\nIf the report said {n} percent, that's {meant}, so"),
                meant,
            )
        });
    }
    if ours(&d["watch"]) != "percent" || n.places() == 0 || !(0.0..1.0).contains(&n.size()) {
        return None;
    }
    let meant = bare(d, n.times(100)?)?;
    // 0.6 to a rule of 5 percent is more likely 0.6 percent.
    let closer = n.size() * 10.0 < end;
    let turns = holds(&d["rule"], ends, n) != holds(&d["rule"], ends, meant.number());
    (closer && turns && near(ends, meant.number())).then(|| {
        (
            format!(
                "{n} as {n} percent. If the report gave a share of 1, that's {meant} percent, so"
            ),
            meant,
        )
    })
}

/// Both ways to read a number the bot is about to offer, if there are two:
/// 8,400,000 to a bot that counts million viewers is 8400000 or 8.4 of them.
fn doubt(d: &Value, unit: Unit, send: &Send) -> Option<Told> {
    let said = unit == Unit::Said;
    let asked = question(d, &send.to_string(), said)?;
    // 267 minutes is 4.45 hours and never 4:45, and -5 C is 23 F and never 23
    // below zero.
    let heat = own_scale(&d["watch"]).is_some();
    let sure = said && (asked.right == Right::Digits || asked.right == Right::Above && heat);
    (!sure).then(|| asked.first(d, &send.to_string()))
}

/// -5.2 to a rule about a drop of 5 or more says no, and so does 12 to one that
/// needs 10 below zero. It only asks when the answer turns on the sign. A
/// temperature with a minus is what it says.
fn maybe_other_sign(d: &Value, n: Number, ends: &[Number]) -> Option<(String, Send)> {
    let below = n < Number::ZERO;
    // "Profit at least 5" told -5.2 is a loss, and a temperature can be below
    // zero. Only a rule about a drop may have its reports the other way up.
    let measure = st(&d["watch"]["measure"]).to_ascii_lowercase();
    let drop = |w: &str| FALLS.contains(&w);
    if (below && !measure.split(['-', '_', '.']).any(drop)) || ends.is_empty() {
        return None;
    }
    let across = |end: &Number| match below {
        true => *end > Number::ZERO,
        false => *end < Number::ZERO,
    };
    let meant = match below {
        true => Number::read(n.to_string().trim_start_matches('-'))?,
        false => Number::read(&format!("-{n}"))?,
    };
    let turns = holds(&d["rule"], ends, n) != holds(&d["rule"], ends, meant);
    let meant = bare(d, meant)?;
    (n != Number::ZERO && ends.iter().all(across) && turns).then(|| {
        let read = match below {
            true => format!("{n} as below zero. If your rule counts how far it fell,"),
            false => format!("{n} as above zero. If the report said {n} below zero,"),
        };
        (read, meant)
    })
}

/// At least -5 is -5 and up, so it says yes to 3. A fall of 5 or more is at most
/// -5. People often write the first and mean the second.
fn below_zero_rule(goal: &Value) -> Option<String> {
    let end = *ends(goal).first().filter(|end| **end < Number::ZERO)?;
    let step = |by: i64| {
        let one = 10i64.checked_pow(u32::try_from(end.places()).ok()?)?;
        let n = end.at(end.places())?.checked_add(by * one)?;
        let sign = if n < 0 { "-" } else { "" };
        let digits = format!("{:0>1$}", n.unsigned_abs(), end.places() + 1);
        let (whole, part) = digits.split_at(digits.len() - end.places());
        Number::read(&format!("{sign}{whole}.{part}"))
    };
    let (up, down) = (step(1)?, step(-1)?);
    let (above, below) = ("and anything above it", "and anything below it");
    Some(match st(&goal["rule"]["op"]) {
        "gte" => format!(
            "At least {end} means {end} {above}. That includes {up}.\nIf you meant {end} {below}, such as {down}, make a bot with at-most {end}."
        ),
        "gt" => format!(
            "More than {end} means above {end}. That includes {up}.\nFor numbers below it, such as {down}, make a bot with less-than {end}."
        ),
        "lte" => format!(
            "At most {end} means {end} {below}. That includes {down}.\nIf you meant {end} {above}, such as {up}, make a bot with at-least {end}."
        ),
        "lt" => format!(
            "Less than {end} means below {end}. That includes {down}.\nFor numbers above it, such as {up}, make a bot with more-than {end}."
        ),
        _ => return None,
    })
}

/// The unit of time a report seems to be in, when a bot counts another: 270 to
/// a rule of 4.5 hours is minutes. In the bot's own unit it's twenty times the
/// rule or more, or a twentieth or less, and in this one it's the closest.
fn another_time(w: &Value, ends: &[Number], n: Number) -> Option<(u64, &'static str)> {
    let each = seconds_in(&counted(w))?;
    let off = |unit: u64| {
        let n = n.size() * unit as f64;
        let far = ends.iter().map(|end| {
            let end = end.size() * each as f64;
            if n > end { n / end } else { end / n }
        });
        far.fold(f64::INFINITY, f64::min)
    };
    // A 40-hour week told 2 is two hours. 48 hours told 2 may be two days.
    let day = |t: &(u64, _)| t.0 < DAY || each == DAY || off(each) >= 24.0;
    let best = TIMES
        .into_iter()
        .filter(day)
        .min_by(|a, b| off(a.0).total_cmp(&off(b.0)))?;
    (best.0 != each && off(best.0).is_finite() && off(each) >= 20.0).then_some(best)
}

/// "between 40 - 45" and "between 40- 45" are 40 to 45. "between 40 -45" could
/// be either sign, so that dash stays and `between` asks.
fn dashed_range(words: &mut Vec<String>) {
    if words.get(3).is_none_or(|w| w != "between") {
        return;
    }
    let number = |w: &String| {
        w.trim_start_matches(dash)
            .starts_with(|c: char| c.is_ascii_digit())
    };
    let lone = |w: &String| w.chars().all(dash);
    for i in 5..words.len().saturating_sub(1) {
        let (before, after) = (number(&words[i - 1]), number(&words[i + 1]));
        if lone(&words[i]) && before && after {
            words[i] = "to".into();
            return;
        }
        // "40 and - 45" has a space after its minus.
        if lone(&words[i]) && after {
            let minus = words.remove(i);
            words[i].insert_str(0, &minus);
            return;
        }
    }
    let ends = |w: &String| number(w) && w.ends_with(dash);
    if let Some(i) = (4..words.len().saturating_sub(1)).find(|i| ends(&words[*i]))
        && number(&words[i + 1])
    {
        words[i] = words[i].trim_end_matches(dash).into();
        words.insert(i + 1, "to".into());
    }
}

/// Puts "between 40 and 45" in the same six words however it was typed:
/// `between 40 45`, `between 40-45`, or one name with dashes from a link.
fn two_ends(words: &mut Vec<String>) {
    let Some(word) = words.get(3) else { return };
    if let Some(rest) = word.strip_prefix("between-") {
        let rest = rest.to_owned();
        words.splice(3..4, ["between".into(), rest]);
    }
    if words[3] != "between" || words.len() < 5 {
        return;
    }
    let both = &words[4];
    // In "between 12-345 and 15-000", 12-345 isn't the range.
    let second = |w: &String| ["and", "to"].contains(&w.split('-').next().unwrap_or(""));
    let alone = !words.get(5).is_some_and(second);
    let range = both.char_indices().filter(|_| alone).find(|(i, c)| {
        let after = both[i + c.len_utf8()..].chars().next();
        (dash(*c) || *c == ' ')
            && both[..*i].ends_with(|c: char| c.is_ascii_digit())
            && after.is_some_and(|c| c.is_ascii_digit() || dash(c))
    });
    let split = both
        .split_once("-and-")
        .or_else(|| both.split_once("-to-"))
        .or_else(|| range.map(|(i, c)| (&both[..i], &both[i + c.len_utf8()..])))
        .map(|(low, high)| [low.to_owned(), high.to_owned()]);
    if let Some(split) = split {
        words.splice(4..5, split);
    } else if words.get(5).is_some_and(|w| w == "and" || w == "to") {
        words.remove(5);
    } else if let Some(high) = words
        .get(5)
        .and_then(|w| w.strip_prefix("and-").or_else(|| w.strip_prefix("to-")))
        .map(str::to_owned)
    {
        words[5] = high;
    }
}
/// Both ends of "between", low then high, or what to type instead.
fn between(low: &str, high: Option<&String>) -> R<Ends> {
    let digit = |w: &&String| w.contains(|c: char| c.is_ascii_digit());
    let high = high
        .filter(digit)
        .ok_or_else(|| screen("Give both numbers, such as between 40 and 45. Both count."))?;
    let (l, h) = (typed_in(low)?, typed_in(high)?);
    match l.cmp(&h) {
        std::cmp::Ordering::Less => Ok(Ends {
            high: Some(h),
            ..Ends::one(l)
        }),
        std::cmp::Ordering::Equal => Err(screen(&format!(
            "Both ends are {l}. Nothing was saved.\nFor one number, write exactly {l}."
        ))),
        std::cmp::Ordering::Greater => {
            let first = format!(
                "The range starts above its end. Nothing was saved.\nPut the lower number first. Write between {h} and {l}."
            );
            // In "between 40 -45" the dash can be a minus or the word "to".
            let plain = Number::read(h.to_string().trim_start_matches('-'))
                .filter(|n| h < Number::ZERO && l > Number::ZERO && *n != l);
            Err(screen(&match plain {
                Some(n) => format!(
                    "Nothing was recorded.\nIs that {n} or {h}? Write between {} and {}, or between {h} and {l}.",
                    n.min(l),
                    n.max(l)
                ),
                None => first,
            }))
        }
    }
}

/// The second half of "at-least 40 and at-most 45 degrees", as it stands in
/// the words after the first number.
struct Half {
    comparison: &'static str,
    number: String,
    /// "or" between the halves. Either one is enough, so it isn't a range.
    either: bool,
    /// The one unit both halves use, or the two that differ.
    unit: Result<String, [String; 2]>,
}
/// None when those words are only a unit. A unit may have "and" in it, or a
/// comparison without a number, such as less-than-truckload.
fn second_half(tail: &str) -> Option<Half> {
    let said = format!("-{tail}-");
    COMPARISONS.iter().find_map(|(comparison, _, _)| {
        let (before, after) = said.split_once(&format!("-{comparison}-"))?;
        let minus = usize::from(after.starts_with(['-', '−', '–', '—']));
        let sign = after.chars().take(minus).map(char::len_utf8).sum();
        let end = after[sign..].find('-').map_or(after.len(), |i| i + sign);
        let (number, unit) = after.split_at(end);
        if !number[sign..].starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let first = before.trim_matches('-');
        let (first, link) = ["and", "but", "or"]
            .iter()
            .find_map(|w| {
                let first = first.strip_suffix(w)?;
                (first.is_empty() || first.ends_with('-')).then_some((first, *w))
            })
            .unwrap_or((first, ""));
        let first = first.trim_matches('-');
        let unit = unit.trim_matches('-');
        let unit = match (first, unit) {
            (a, "") => Ok(a.to_owned()),
            ("", b) => Ok(b.to_owned()),
            (a, b) if a.eq_ignore_ascii_case(b) => Ok(a.to_owned()),
            (a, b) => Err([a.to_owned(), b.to_owned()]),
        };
        Some(Half {
            comparison,
            number: number.to_owned(),
            either: link == "or",
            unit,
        })
    })
}
/// "at least" for at-least.
fn spoken(comparison: &str) -> &str {
    let mut all = COMPARISONS.iter();
    all.find(|(word, _, _)| *word == comparison)
        .map_or(comparison, |(_, _, spoken)| spoken)
}
/// Two halves as one range. None when they don't make a low end and a high end.
fn joined(comparison: &str, target: &str, half: &Half) -> Option<R<Ends>> {
    let low = |c: &str| ["at-least", "more-than"].contains(&c);
    let high = |c: &str| ["at-most", "less-than"].contains(&c);
    let (first, second) = ((comparison, target), (half.comparison, &*half.number));
    let (low, high) = match () {
        () if low(first.0) && high(second.0) => (first, second),
        () if high(first.0) && low(second.0) => (second, first),
        () => return None,
    };
    if (low.0, high.0) == ("at-least", "at-most") {
        return Some(between(low.1, Some(&high.1.to_owned())));
    }
    let ends = || {
        let (from, to) = (typed_in(low.1)?, typed_in(high.1)?);
        if from >= to {
            return Err(screen(&format!(
                "No number is {} {from} and {} {to}. Nothing was saved.\nCheck both numbers.",
                spoken(low.0),
                spoken(high.0)
            )));
        }
        Ok(Ends {
            low: from,
            high: Some(to),
            above: low.0 == "more-than",
            below: high.0 == "less-than",
        })
    };
    Some(ends())
}
/// A range as someone types it: "between 40 and 45", where both count, or
/// "more-than 40 and at-most 45".
fn ranged(ends: &Ends) -> String {
    let both = !ends.above && !ends.below;
    let mut said = ends.to_string();
    for (word, _, spoken) in COMPARISONS.iter().filter(|_| !both) {
        said = said.replace(spoken, word);
    }
    said
}

/// An older "at-least 40 and at-most 45 degrees" made a bot that checks only
/// at least 40 and has the rest as its unit. This is what to tell its owner,
/// with the line that makes `spare`, a bot for what they meant. None for every
/// other bot.
pub(crate) fn kept_half(name: &str, spare: &str, saved: &Value) -> Option<String> {
    let (watch, rule) = (&saved["watch"], &saved["rule"]);
    let Some(half) = second_half(st(&watch["unit"])) else {
        return kept_time(name, spare, saved).or_else(|| kept_part(name, spare, saved));
    };
    let mut all = COMPARISONS.iter();
    let (comparison, _, first) = all.find(|(_, op, _)| rule["op"] == *op)?;
    let target = rule["target"].to_string();
    let second = format!("{} {}", spoken(half.comparison), half.number);
    let unit = half.unit.as_ref().map_or("", |u| u);
    let (what, again) = match joined(comparison, &target, &half) {
        _ if half.either => (
            "make a second bot for that half",
            format!("{} {}", half.comparison, half.number),
        ),
        Some(Ok(ends)) => (
            "make it again as one range, then give it your reports",
            ranged(&ends),
        ),
        _ => return None,
    };
    let line = [
        st(&watch["source"]),
        st(&watch["event"]),
        st(&watch["measure"]),
    ]
    .join(" ");
    let line = format!("./botcore --bot new {spare} {line} {again} {unit}");
    Some(format!(
        "{}\n{}",
        screen(&format!(
            "{name} checks only “{first} {target}”. It reads “{second}” as a unit.\nTo check both, {what}."
        )),
        line.trim_end()
    ))
}

/// A number that an earlier version cut in two, with the rest of it as the unit:
/// 3 and `1-2-cups` for 3 1/2 cups, 12 and `345.6-dollars` for 12 345.6, or 5
/// and `feet-6-inches`. This is the whole number and its unit.
fn cut_number(target: &str, unit: &str) -> Option<(String, String)> {
    // 2.0 is kept as 2.
    let target = Number::read(target)?.to_string();
    if !target.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if let Some((_, all, (small, _, each))) = in_two_units(&format!("{target}-{unit}")) {
        return Some(((all / each).to_string(), small.into()));
    }
    let (first, rest) = unit.split_once('-').unwrap_or((unit, ""));
    if let Some((second, rest)) = Some(rest.split_once('-').unwrap_or((rest, "")))
        && let Some(n) = halves(&format!("{target} {first}/{second}"))
    {
        return Some((n, rest.into()));
    }
    // 5 100-meter-laps may be five of those laps.
    (first.contains('.') || !rest.contains('-'))
        .then(|| in_groups(&format!("{target} {first}")))
        .flatten()
        .filter(|n| Number::read(n).is_some())
        .map(|n| (n, rest.into()))
}

/// What to tell the owner of a bot whose number was cut in two, with the line
/// that makes `spare` from all of it. None for every other bot.
fn kept_part(name: &str, spare: &str, saved: &Value) -> Option<String> {
    let rule = boxes(&decimal::plain(saved));
    let word = |k: &str| st(&rule[k]);
    if !word("to").is_empty() {
        return None;
    }
    let (n, unit) = cut_number(word("target"), word("unit"))?;
    let (comparison, target) = (word("comparison"), word("target"));
    let line = [word("source"), word("event"), word("measure"), comparison].join(" ");
    let whole = match unit.as_str() {
        "" => "all of it".into(),
        unit => format!("all of it in {}", unit.replace('-', " ")),
    };
    Some(format!(
        "{}\n{}",
        screen(&format!(
            "{name} checks only “{} {target}”. It reads “{}” as a unit.\nTo check {whole}, make a new bot, then give it your reports.",
            spoken(comparison),
            word("unit")
        )),
        format!("./botcore --bot new {spare} {line} {n} {unit}").trim_end()
    ))
}

/// Whether these words are the line this program gives for a saved bot. That
/// line always works, even when a new bot couldn't be made from it.
pub(crate) fn is_own(saved: &Value, words: &[String]) -> bool {
    let words = words.iter().map(|w| w.trim()).collect::<Vec<_>>();
    typed(saved).eq_ignore_ascii_case(&words.join(" "))
}

/// A saved rule as the words that make it again. A bot made with 45 for 4.5
/// keeps that line, because it reads 6 as 0.6 and the plain line doesn't.
pub(crate) fn typed(saved: &Value) -> String {
    match decimal::unit_of(&saved["watch"]).parts {
        true => spelled(saved),
        false => spelled(&decimal::plain(saved)),
    }
}
/// The number in a bot's own line, or both of them.
pub(crate) fn target(saved: &Value) -> String {
    let rule = match decimal::unit_of(&saved["watch"]).parts {
        true => boxes(saved),
        false => boxes(&decimal::plain(saved)),
    };
    match (st(&rule["target"]), st(&rule["to"])) {
        (one, "") => one.to_owned(),
        (low, high) => format!("{low} and {high}"),
    }
}
/// A plain rule as the words after `--bot new NAME`.
fn spelled(d: &Value) -> String {
    let rule = boxes(d);
    let word = |k: &str| st(&rule[k]);
    let (first, second) = word("comparison").split_once(' ').unzip();
    let mut words = vec![word("source"), word("event"), word("measure")];
    words.push(first.unwrap_or(word("comparison")));
    words.push(word("target"));
    if !word("to").is_empty() {
        words.push("and");
        words.extend(second);
        words.push(word("to"));
    }
    words.push(word("unit"));
    words.join(" ").trim_end().to_owned()
}
/// A plain rule for the page's form, one word for each box. Its comparison is
/// "more-than at-most" for a range that leaves its low end out.
pub(crate) fn boxes(d: &Value) -> Value {
    let (watch, rule) = (&d["watch"], &d["rule"]);
    let word = COMPARISONS.iter().find(|(_, op, _)| rule["op"] == *op);
    let comparison = match (rule["above"] == true, rule["below"] == true) {
        (false, false) => word.map_or("", |(word, _, _)| word),
        (true, false) => "more-than at-most",
        (false, true) => "at-least less-than",
        (true, true) => "more-than less-than",
    };
    let to = rule.get("to").filter(|to| !to.is_null());
    json!({"source":watch["source"],"event":watch["event"],"measure":watch["measure"],
        "comparison":comparison,"target":decimal::short(&rule["target"]),
        "to":to.map(decimal::short).unwrap_or_default(),"unit":watch["unit"]})
}

/// The words of a rule, with dashes and spaces from a phone or a web page made
/// plain.
fn as_typed(words: &[String]) -> Vec<String> {
    let plain = |(i, w): (usize, &String)| if i < 3 { plain(w) } else { numbered(w) };
    words.iter().enumerate().map(plain).collect()
}

/// The rule in one line, as the same goal a rule file gives.
pub(crate) fn rule(name: &str, words: &[String]) -> R {
    let mut words = as_typed(words);
    if let Some(time) = at_a_time(&words) {
        return Err(screen(&time.text));
    }
    // "at least 5" reads the same as "at-least 5".
    if let Some(two) = words
        .get(3)
        .zip(words.get(4))
        .map(|(a, b)| format!("{a}-{b}"))
        && COMPARISONS.iter().any(|(word, _, _)| *word == two)
    {
        words.splice(3..5, [two]);
    }
    dashed_range(&mut words);
    let both = |w: &String| ["and", "to"].contains(&w.as_str());
    if words.get(3).is_some_and(|w| w != "between") || words.iter().skip(5).any(both) {
        regroup(&mut words, 4);
    }
    two_ends(&mut words);
    let [source, event, measure, comparison, target, unit @ ..] = words.as_slice() else {
        return Err(screen(&format!(
            "The rule is incomplete. Nothing was saved. Put the whole rule on one line.\nInclude who reports, the event, what to measure, how to compare,\nthe number and, if needed, its unit.\n{EXAMPLE}"
        )));
    };
    let (source, event, measure) = (label(source), subject(event), subject(measure));
    if comparison == "between" && unit.get(1).is_some_and(|w| figures(w)) {
        return Err(screen(
            "This range has more than two numbers. Remove spaces inside each number.\nFor example, write between 12000 and 15000.",
        ));
    }
    // Nobody writes a magnitude in millions, so an M after one is only a letter.
    // $4.4M raised after a quake has a unit of its own.
    let range = comparison == "between";
    let spelled = unit.get(usize::from(range)..).unwrap_or_default().join("-");
    let about = json!({"event":event,"measure":measure,"unit":label(&spelled)});
    let numbers = [Some(target), unit.first().filter(|_| range)];
    if on_magnitude(&about) && numbers.into_iter().flatten().any(|n| in_many(n).is_some()) {
        return Err(screen(&format!(
            "Nothing was recorded.\nThis rule is about {}. Write just the number, such as 4.5.\nLeave out any letters after it.",
            measure.replace('-', " ")
        )));
    }
    if !range
        && !spelled.is_empty()
        && counts_things(&about, target.starts_with(['$', '€', '£']))
        && let Some(text) = rule_in_many(target, about["unit"].as_str().unwrap_or(""))
    {
        return Err(screen(&text));
    }
    let ends = (comparison == "between").then(|| between(target, unit.first()));
    let unit = &unit[usize::from(ends.is_some()).min(unit.len())..];
    // "at-least 40 and at-most 45" is one range, never a rule with a long unit.
    let mut long = unit.join("-");
    if ends.is_none()
        && let Some(one) = said_in_words(target, &long, None)
    {
        return Err(one.text);
    }
    let mut comparison = comparison.as_str();
    if ends.is_none()
        && let Some((n, rest)) = cut_number(target, &long)
    {
        let whole = format!("{comparison} {n} {rest}");
        return Err(screen(&format!(
            "A bot made from this line checked only “{} {target}”.\nTo check the full amount, write {}.",
            spoken(comparison),
            whole.trim_end()
        )));
    }
    let mut ends = ends;
    if let Some(half) = second_half(&long) {
        if half.either {
            let first = match ends.transpose()? {
                Some(ends) => ends.to_string(),
                None => format!("{} {target}", spoken(comparison)),
            };
            let second = format!("{} {}", spoken(half.comparison), half.number);
            return Err(screen(&format!(
                "Nothing was recorded.\nOne bot checks one number or range. For {first} or {second}, make two bots,\none per rule. Your condition holds if either bot says YES."
            )));
        }
        let range = joined(comparison, target, &half);
        if let (Some(_), Err([one, two])) = (&range, &half.unit) {
            return Err(screen(&format!(
                "Nothing was recorded.\nYour rule mixes units. {target} is in {one} and {} is in {two}.\nWrite both numbers in {one}. Give every report in {one} too.",
                half.number
            )));
        }
        // A third number is one too many for a range.
        let counts = half.unit.ok().filter(|u| second_half(u).is_none());
        let (range, counts) = range.zip(counts).ok_or_else(|| {
            screen("Your rule has two ends. Write between 40 and 45 with your own numbers.\nBoth ends count.")
        })?;
        // Older lines kept the second half as one long unit, and that bot
        // checked only the first. Its owner decides what it should be now.
        if unit.len() == 1 {
            let range = ranged(&range?);
            let counts = if counts.is_empty() {
                counts
            } else {
                format!(" {counts}")
            };
            return Err(screen(&format!(
                "A bot made from this line checked only “{} {target}”.\nTo check both ends, write {range}{counts}.",
                spoken(comparison)
            )));
        }
        (comparison, long, ends) = ("between", counts, Some(range));
    }
    // People say "inclusive" to be sure. Both ends always count.
    if comparison == "between" {
        let mut words = long.split('-').collect::<Vec<_>>();
        let said = |w: &str| w.trim_matches(['(', ')', ',']).to_lowercase();
        if words.iter().any(|w| said(w) == "exclusive") {
            return Err(screen(
                "With between, both ends count. To leave out the lower end, write\nmore-than 40 and at-most 45 with your own numbers.\nIn this example, 45 counts and 40 doesn't.",
            ));
        }
        words.retain(|w| said(w) != "inclusive");
        long = words.join("-");
    }
    let unit = label(&long);
    let named = match COMPARISONS.iter().any(|(word, _, _)| *word == comparison) {
        true => 4,
        // The words are out of order, so the comparison is what to fix first.
        false => 0,
    };
    for (what, word) in [
        ("who reports the number", &source),
        ("the event", &event),
        ("what's being measured", &measure),
        ("the unit", &unit),
    ]
    .into_iter()
    .take(named)
    {
        if !valid(word) && (!word.is_empty() || what != "the unit") {
            return Err(screen(&format!(
                "Nothing was recorded.\nUse a short name for {what}. {}",
                cannot_name(word)
            )));
        }
    }
    let ends = match ends {
        Some(ends) => ends?,
        None => Ends::one(typed_in(target)?),
    };
    // "At least 45 tenths of an inch" is how this was typed before 4.5 worked.
    // Those lines still make the bot they always did.
    let own = decimal::unit(&unit);
    let point = |w: &String| w.contains('.') && w.contains(|c: char| c.is_ascii_digit());
    if own.parts && words[4..].iter().any(point) {
        return Err(screen(&format!(
            "Nothing was recorded.\nWrite the number and its unit as people say them, such as at-least 4.5 {}.",
            if own.name.is_empty() {
                "inches"
            } else {
                &own.name
            }
        )));
    }
    let (unit, target, to) = match own.parts {
        true => {
            let long = || {
                screen(&format!(
                    "Nothing was recorded.\n{ends} is too long. Use fewer digits."
                ))
            };
            let (target, to) = ends.stepped(0).ok_or_else(long)?;
            (unit, target, to)
        }
        false => {
            let (places, target, to) = kept(&ends)?;
            (decimal::mark(&unit, places), target, to)
        }
    };
    if !unit.is_empty() && !valid(&unit) {
        return Err(screen(
            "The unit and measure are too long together. Shorten their names.",
        ));
    }
    // Only whole numbers fit in a rule this big, or in one from an old line.
    if to.is_some_and(|to| to <= target) {
        return Err(screen(&match to {
            Some(to) if to == target => format!(
                "Just one whole number, {to}, is {ends}. Nothing was saved.\nWrite exactly {to}."
            ),
            _ => format!("No whole number is {ends}. Check both numbers."),
        }));
    }
    let mut spec = json!({"project":name,"rule":{"source":source,"event":event,"measure":measure,"comparison":comparison,"target":target}});
    if let Some(to) = to {
        spec["rule"]["to"] = json!(to);
    }
    if !unit.is_empty() {
        spec["unit"] = json!(unit);
    }
    goal(&spec)
}

/// One report in one line. The event, measure and unit are the rule's; the ID
/// is the source with the next free number. A report that says exactly what an
/// earlier one says keeps that one's ID, so pasting kept lines twice adds
/// nothing. `d` has the bot's watch and rule, and `known` gives the report
/// already recorded under an ID.
///
/// `new` says the person is typing this report now. Then a number it would ask
/// about isn't taken, so nobody reads a YES and stops before the question under
/// it. One the bot has had since before that keeps its answer.
pub(crate) fn report(
    d: &Value,
    name: &str,
    words: &[String],
    new: bool,
    mut known: impl FnMut(&str) -> R<Option<Value>>,
) -> Result<Heard, Told> {
    let w = &d["watch"];
    let mut words = words
        .iter()
        .enumerate()
        .map(|(i, w)| if i < 1 { plain(w) } else { numbered(w) })
        .collect::<Vec<_>>();
    let mut flag = |f: &str| words.iter().position(|w| w == f).map(|i| words.remove(i));
    let draft = flag("--draft").is_some();
    let replaces = words.iter().position(|w| w == "--replaces").map(|i| {
        words.remove(i);
        (i < words.len()).then(|| words.remove(i))
    });
    let time = time_in_report(d, words.get(1..).unwrap_or_default());
    regroup(&mut words, 1);
    // "41.4 mph" in one box, to a bot that counts mph, is 41.4.
    let whole_box = match words.as_slice() {
        [_, value] => in_its_own_unit(w, value),
        _ => None,
    };
    let in_box = whole_box.is_some();
    if let Some(number) = whole_box {
        words[1] = number;
    }
    let [source, value, unit @ ..] = words.as_slice() else {
        return Err(screen(&format!(
            "Nothing was recorded. Give the source and the number, in that order.\n./botcore --bot tell {name} SOURCE NUMBER"
        ))
        .into());
    };
    let source = &label(source);
    if !valid(source) {
        return Err(screen(&format!(
            "Nothing was recorded. Use a short name for the source. {}",
            cannot_name(source)
        ))
        .into());
    }
    // An older bot may hold "1 PM" as 1 of a unit called PM. It keeps that.
    let held = in_box || !unit.is_empty() && Number::read(value).is_some();
    let time = match time {
        Some(time) if !held => return Err(time),
        time => time,
    };
    let own = decimal::unit_of(w);
    let given = match unit.is_empty() {
        true => None,
        false => {
            let unit = label(&unit.join("-"));
            if !valid(&unit) {
                return Err(screen(&format!(
                    "Nothing was recorded. After the source, give just the number and its unit.\n./botcore --bot tell {name} {source} NUMBER UNIT"
                ))
                .into());
            }
            Some(unit)
        }
    };
    let other = given
        .as_deref()
        .filter(|unit| !unit.eq_ignore_ascii_case(&own.name));
    if let Some(one) = other.and_then(|unit| said_in_words(value, unit, Some(d))) {
        return Err(one);
    }
    // Weather reports write T for a trace of rain or snow.
    if falls_wet(w) && ["t", "trace"].contains(&value.to_ascii_lowercase().as_str()) {
        return Err(screen(&format!(
            "Nothing was recorded. T means a trace. Too little fell to measure.\n{}",
            trace(d)
        ))
        .into());
    }
    // "8.4M euros", "2,125 cm" and "5 1/2 miles" are read whole, as the page's
    // one box gives them. The number alone would lose the unit, and it isn't
    // the bot's.
    let one = in_many(value).is_some() || value.contains(',');
    let one = one || halves(value).is_some() || in_groups(value).is_some();
    let all = other
        .filter(|_| one && Number::read(&minus(value)).is_none())
        .map(|unit| format!("{value}-{unit}"));
    let (value, given, other) = match &all {
        Some(all) => (all, None, None),
        None => (value, given.as_ref(), other),
    };
    let point = value.contains('.');
    let typed = minus(value);
    let said = number(over(&typed).unwrap_or(&typed), Some(d))?;
    let (value, unit) = in_unit(w, said, point, given.map(String::as_str))
        .ok_or_else(|| cannot_keep(d, &own, said, point, given.is_some()))?;
    // The person's own bot: "townoffice" is the source the rule names.
    let source = if st(&w["source"]).eq_ignore_ascii_case(source) {
        st(&w["source"])
    } else {
        source
    };
    let mut r = json!({"source":source,"event":w["event"],"measure":w["measure"],"status":if draft {"draft"} else {"final"},"value":value});
    // "6 inches" is the rule's own unit. Any other unit is kept as given, so
    // the bot sets that report aside and says why.
    let apart = unit.as_ref().is_some_and(|u| u != st(&w["unit"]));
    if let Some(unit) = unit {
        r["unit"] = json!(unit);
    }
    // Another source's report is set aside, whatever its number.
    let theirs = r["source"] != w["source"];
    let short = decimal::short(&decimal::said(&r["value"], &own));
    let odd = |word: &str, given| !own.parts && !theirs && question(d, word, given).is_some();
    let unit_given = given.is_some() || in_box;
    // "38 share" says that 38 is right, so the page keeps the word.
    if unit_given && !apart && (odd(&typed, false) || odd(&short, false)) {
        r["unit"] = w["unit"].clone();
    }
    let sure = !apart && odd(&short, false) && !odd(&typed, unit_given);
    let as_typed = odd(&typed, unit_given) || odd(&short, unit_given);
    match replaces {
        Some(Some(id)) => r["replaces"] = json!(label(&id)),
        Some(None) => {
            return Err(screen(&format!(
                "Nothing was recorded. Add the earlier report's ID after --replaces.\nCheck the latest answer to find the ID.\n./botcore --bot check {name}"
            ))
            .into());
        }
        None => {}
    }
    let now = observed(w, &r);
    let (mut n, mut had) = (1, false);
    while let Some(old) = known(&format!("{source}-{n}"))? {
        if same_report(&old, &now) {
            had = true;
            break;
        }
        n += 1;
    }
    let id = format!("{source}-{n}");
    let first = new && !had;
    let note = match other.filter(|_| apart) {
        // Another source's report can't count in any unit.
        _ if theirs => None,
        _ if first && time.is_some() => {
            return Err(
                time.ok_or("The report's time is unclear. Nothing was recorded. Check the time.")?
            );
        }
        _ if first && half_a_day(&own.name) => {
            return Err(screen(&format!(
                "Nothing was recorded. Your bot treats {} as a unit and can't put\ntimes in order. Make a bot that counts minutes after midnight.",
                own.name
            ))
            .into());
        }
        Some(unit) => Some(set_aside(d, said, unit)),
        None if own.parts && !point && said != Number::ZERO && first && !unit_given => {
            return Err(tenths_or_whole(d, said).ok_or("Check the number.")?);
        }
        None if own.parts && !point && said != Number::ZERO => {
            whole(d, &r, said, name, &id).map(Told::from)
        }
        None if apart => None,
        None => match question(d, &typed, unit_given) {
            Some(asked) if first => return Err(asked.first(d, &typed)),
            asked => {
                let id = (!draft).then_some(&*id);
                asked.map(|asked| asked.after(d, name, source, id).into())
            }
        },
    };
    r["id"] = json!(id);
    Ok(Heard {
        report: r,
        note,
        typed: as_typed.then_some(typed),
        sure,
    })
}
/// One report, as the bot takes it.
pub(crate) struct Heard {
    pub(crate) report: Value,
    /// What to say beside the answer.
    pub(crate) note: Option<Told>,
    /// The number as it was typed, when that says more than its value: 1.350 may
    /// be 1350, and +7 is surely above zero.
    #[allow(dead_code)]
    pub(crate) typed: Option<String>,
    /// The person said that a number the bot would ask about is right.
    #[allow(dead_code)]
    pub(crate) sure: bool,
}
/// The 7 of "+7".
fn over(word: &str) -> Option<&str> {
    word.strip_prefix('+')
        .filter(|n| n.starts_with(|c: char| c.is_ascii_digit() || c == '.'))
        .filter(|n| Number::read(n).is_some())
}
/// A bot made with 45 for 4.5 reads 6 as 0.6. Both ways to say it, before
/// anything is recorded.
fn tenths_or_whole(d: &Value, said: Number) -> Option<Told> {
    let own = decimal::unit_of(&d["watch"]);
    let read = |n: &Value| decimal::text(&decimal::said(n, &own));
    let target = &d["rule"]["target"];
    let less = bare(d, Number::read(&read(&json!(said.at(0)?)))?)?.to_string();
    let more = bare(d, said)?.to_string();
    let mut told = Told::asks(&format!(
        "Nothing was recorded. Your bot uses {target} for {}, so it would read\n{said} as {less}. If the report said {said}, send {more}.\nIf it said {less}, send {less}.",
        read(target)
    ));
    told.either = vec![more, less];
    Some(told)
}

/// Both numbers for 9 F, to a bot whose rule may count a temperature or how far
/// one moved, and what to type for each.
fn heat_or_change(d: &Value, all: &Send, part: &Send) -> (String, Vec<String>) {
    let either = vec![sure_of(d, all), sure_of(d, part)];
    let text = format!(
        "For a temperature, that's {}. Send {}.\nFor a change in temperature, that's {}. Send {}.",
        all.is(),
        in_words(&either[0]),
        part.is(),
        in_words(&either[1])
    );
    (text, either)
}

/// What to add when a report in another unit is set aside: the number to send,
/// or the question only the person can answer.
fn set_aside(d: &Value, said: Number, unit: &str) -> Told {
    let w = &d["watch"];
    let (ours, given) = (ours(w), Given::new(unit));
    let theirs = format!("{said} {}", shown(unit));
    let aside = format!("This bot counts {ours}, so it set “{theirs}” aside.");
    let none = decimal::unit_of(w).name.is_empty() && !given.of.is_empty();
    match counts(d, said, &given) {
        Counts::Is(send) if send.plain() => {
            let text = |n: &str| format!("{aside} Send it again as {n}.");
            Told::sure(Some(d), Unit::Said, text, &send)
        }
        Counts::Is(send) => Told::sure(
            Some(d),
            Unit::Said,
            |n| format!("{aside} That's {}. Send it again as {n}.", send.is()),
            &send,
        ),
        Counts::Either(all, part) => {
            let (text, either) = heat_or_change(d, &all, &part);
            Told {
                text: screen(&format!("{aside} {text}")),
                send: None,
                either,
            }
        }
        Counts::If(send, _) if none => Told::asks(&format!(
            "Your rule has no unit, so your bot set “{theirs}” aside.\nIf you meant “{}” in the rule too, send just {send}.",
            shown(&given.of)
        )),
        Counts::If(send, _) => {
            Told::asks(&format!("{aside} {}", same_thing(&theirs, &send, &ours)))
        }
        Counts::Far(send) if given.each == 1 => Told::asks(&format!(
            "{aside} That's {}, far from the number in your rule.\nCheck the report, then send the number in {ours}.",
            send.is()
        )),
        Counts::Far(send) => Told::asks(&format!(
            "{aside} That usually means {send} {ours}, far from the number in your rule.\nCheck the report, then send the number in {ours}."
        )),
        Counts::Close(end) => Told::asks(&format!(
            "{aside} That's so close to {} that rounding could change the answer.\nSend it again in {ours} with every decimal place.",
            amount(&end.to_string(), &ours)
        )),
        Counts::No if given.each > 1 && on_magnitude(w) => Told::asks(&format!(
            "{aside} Check the report, then send only the number."
        )),
        Counts::No => Told::asks(&format!("{aside} Send the number in {ours}.")),
    }
}

/// What to send for a trace, which depends on what the rule counts.
fn trace(d: &Value) -> String {
    let w = &d["watch"];
    let unit = decimal::unit_of(w).name.to_ascii_lowercase();
    let what = words_in(&format!("{}-{unit}", st(&w["measure"])));
    let has = |words: &[&str]| what.iter().any(|w| words.contains(&w.as_str()));
    if has(&["day", "days"]) {
        return "Your bot counts days. If a trace counts, send 1 for the day.\nIf you need a measurable amount, send 0.".into();
    }
    let deep = MEASURES[0].iter().any(|size| size.0.contains(&&*unit));
    let amount = [
        "rainfall",
        "snowfall",
        "precipitation",
        "amount",
        "total",
        "depth",
        "accumulation",
    ];
    if !unit.is_empty() && !deep {
        return format!(
            "Your bot counts {}. T gives no number. Check the report for one.",
            shown(&unit)
        );
    }
    if unit.is_empty() && !has(&amount) {
        return "This rule has no unit. For a measured amount, such as inches, send 0.\nIf you count whether any fell, send 1 if a trace counts and 0 otherwise.".into();
    }
    let (rule, ends) = (&d["rule"], ends(d));
    let some = Number::read("0.001").map(|n| holds(rule, &ends, n));
    let none = Number::read("0").map(|n| holds(rule, &ends, n));
    let snow = ["snow", "sleet", "flurr"];
    let snow = what.iter().any(|w| snow.iter().any(|s| w.starts_with(s)));
    // A bot in inches can't hold "some, too little to measure". One that counts
    // days can, so each way of counting a trace has a number to send.
    match some.filter(|_| some != none) {
        Some(yes) => format!(
            "If you need a measurable amount, send 0. If a trace counts, the answer\nis {}. To show that, make a bot that counts days with {}.\nUse {} and send 1.",
            if yes { "yes" } else { "no" },
            if snow { "snow" } else { "rain" },
            if yes { "at least 1" } else { "exactly 0" }
        ),
        None => "Send 0 for it.".into(),
    }
}

/// The number in "41.4 mph", when the bot counts mph and nothing else is there.
/// A rule with no unit counts what it measures.
fn in_its_own_unit(w: &Value, value: &str) -> Option<String> {
    let own = decimal::unit_of(w);
    let at = value.find(|c: char| c.is_alphabetic() || c == '°')?;
    let (number, unit) = value.split_at(at);
    let number = minus(number.trim_end_matches([' ', '-']));
    let plain = over(&number).unwrap_or(&number);
    // A bot that counts m isn't told 4.4M, which can be millions.
    let same = unit == own.name || unit.len() > 1 && label(unit).eq_ignore_ascii_case(&counted(w));
    (!own.parts && same && Number::read(plain).is_some()).then_some(number)
}

/// What to add when a bot made with 45 for 4.5 gets a whole number. It reads 6
/// as 0.6, as it always did, and it sets 6 inches aside because that's unclear.
fn whole(d: &Value, r: &Value, said: Number, name: &str, id: &str) -> Option<String> {
    let (w, rule) = (&d["watch"], &d["rule"]);
    let own = decimal::unit_of(w);
    let read = |n: &Value| decimal::text(&decimal::said(n, &own));
    let line = format!(
        "Your bot uses {} for {}, so",
        rule["target"],
        read(&rule["target"])
    );
    let less = bare(d, Number::read(&read(&r["value"]))?)?;
    let more = bare(d, said)?;
    let given = st(&r["unit"]);
    if !own.name.is_empty() && given.eq_ignore_ascii_case(&own.name) {
        return Some(screen(&format!(
            "{line} {said} {given} could mean {said} or {less}.\nThis report didn't count. Send it again as {more} or {less}."
        )));
    }
    if !given.is_empty() {
        return None;
    }
    let read = format!("{line} it read {said} as {less}. If the report said {said},");
    let read = if r["status"] == "draft" || r["source"] != w["source"] {
        format!("{read} send it again as {more}.")
    } else {
        format!(
            "{read} write {more}. Send it again and say so.\n./botcore --bot tell {name} {} {more} --replaces {id}",
            st(&r["source"])
        )
    };
    Some(screen(&format!("{read}\n{}", in_plain_numbers(d))))
}

/// How a bot that says 45 for 4.5 reads a number. None for any other bot.
/// The page and the program both say it when such a bot is made.
pub(crate) fn in_parts(d: &Value) -> Option<String> {
    let own = decimal::unit_of(&d["watch"]);
    if !own.parts {
        return None;
    }
    let read = |n: &Value| decimal::text(&decimal::said(n, &own));
    let target = &d["rule"]["target"];
    Some(screen(&format!(
        "Your bot uses {target} for {}. It reads 6 as {} and 6.0 as 6.\n{}",
        read(target),
        read(&json!(6)),
        in_plain_numbers(d)
    )))
}
fn in_plain_numbers(d: &Value) -> String {
    format!(
        "To type plain numbers, make a new bot with a different name.\n./botcore --bot new ANOTHER-NAME {}",
        spelled(&decimal::plain(d))
    )
}

/// Whether these are the same rule when both are written in plain numbers.
/// The source and unit match without regard to capitals.
pub(crate) fn same_in_plain(a: &Value, b: &Value) -> bool {
    let plain = |d: &Value| {
        let mut rule = boxes(&decimal::plain(d));
        if st(&rule["unit"]).is_empty() {
            rule["unit"] = rule["measure"].clone();
        }
        for k in ["source", "unit"] {
            rule[k] = json!(st(&rule[k]).to_lowercase());
        }
        rule
    };
    plain(a) == plain(b)
}

/// A report's number as the bot keeps it, with the unit it keeps it in when
/// one was given. "6 inches" and "6" are the same to a bot that counts inches.
/// `point` says whether the number was typed with one, as 6.0 is. None when
/// the bot can't keep the number whole.
pub(crate) fn in_unit(
    w: &Value,
    said: Number,
    point: bool,
    given: Option<&str>,
) -> Option<(i64, Option<String>)> {
    let own = decimal::unit_of(w);
    let kept = st(&w["unit"]);
    let Some(given) = given else {
        // A bot made with 45 for 4.5 reads 6 as 0.6, and 6.0 as 6.
        let places = if own.parts && !point { 0 } else { own.places };
        return Some((said.at(places)?, None));
    };
    if own.parts && given.eq_ignore_ascii_case(kept) {
        // Five and a half of a tenth, or 5.5? Only the person knows.
        let n = (!point).then(|| said.at(0)).flatten()?;
        return Some((n, Some(kept.into())));
    }
    // A rule without a unit counts in what it measures.
    let same = given.eq_ignore_ascii_case(&own.name) && (point || !own.parts);
    if same || (own.name.is_empty() && !own.parts && given.eq_ignore_ascii_case(st(&w["measure"])))
    {
        return Some((said.at(own.places)?, Some(kept.into())));
    }
    // 60 tenths-of-goals is 6 to a bot that counts goals.
    let other = decimal::unit(given);
    if own.places > 0
        && !own.name.is_empty()
        && other.parts
        && !point
        && other.name.eq_ignore_ascii_case(&own.name)
    {
        let n = said.at(own.places.checked_sub(other.places)?)?;
        return Some((n, Some(kept.into())));
    }
    let places = Some(said.places()).filter(|n| *n <= decimal::MOST)?;
    Some((said.at(places)?, Some(decimal::mark(given, places))))
}

/// Why this bot can't take a number, and the line for one that can.
fn cannot_keep(d: &Value, own: &decimal::Unit, said: Number, point: bool, given: bool) -> String {
    if own.parts && point && given {
        let only = match bare(d, said) {
            Some(send) => format!(" If they said {said}, send only {send}."),
            None => String::new(),
        };
        return screen(&format!(
            "Nothing was recorded. This rule has no unit. Leave out the unit.{only}"
        ));
    }
    if said.places() <= own.places {
        return screen(&format!(
            "Nothing was recorded. {said} is too long for this bot. Check the number."
        ));
    }
    let takes = match own.places {
        0 => "takes whole numbers only".into(),
        1 => "keeps 1 decimal place".into(),
        n => format!("keeps {n} decimal places"),
    };
    let why = format!(
        "Nothing was recorded. This bot {takes}. It can't accept {said}.\nCheck the number against the original report."
    );
    // A bot from an older Bot Core kept fewer than the same line gives now.
    let plain = decimal::plain(d);
    let more = own.parts || decimal::could_keep(&plain).is_some_and(|n| n >= said.places());
    screen(&if more {
        format!(
            "{why} To use decimals, make a bot with another name, then give it your reports.\n./botcore --bot new ANOTHER-NAME {}",
            spelled(&plain)
        )
    } else {
        why
    })
}

/// A report as the bot records it, with the rule's unit and station where the
/// report names none. Its ID and times are added when it's handed in.
pub(crate) fn observed(w: &Value, r: &Value) -> Value {
    let mut o = json!({"schema":"bc.observation/1","provenance":"owner-private",
        "source":r["source"],"event":r["event"],"measure":r["measure"],
        "unit":r.get("unit").unwrap_or(&w["unit"]),
        "station":r.get("station").unwrap_or(&w["station"]),
        "status":r["status"],"value":r["value"]});
    if let Some(prior) = r.get("replaces") {
        o["supersedes"] = prior.clone();
    }
    o
}

/// Whether the recorded report `old` says exactly what `new` says, apart from
/// its ID and when it arrived.
pub(crate) fn same_report(old: &Value, new: &Value) -> bool {
    [
        "source", "event", "measure", "unit", "station", "status", "value",
    ]
    .iter()
    .all(|k| old[*k] == new[*k])
        && old.get("supersedes") == new.get("supersedes")
}

/// There's no report under the ID a correction names.
pub(crate) fn no_report(prior: &str, place: &str, record: &str) -> String {
    format!(
        "Nothing was recorded. There's no report named {prior} to replace.\nCheck the id in the {place}.\n{record}"
    )
}

/// Why this correction can't be recorded, in words for a person. The engine
/// checks the same conditions again when it's handed in. `now` gives the
/// report in force in place of `prior`, when a later final replaced it.
pub(crate) fn cannot_replace(
    w: &Value,
    new: &Value,
    prior: &str,
    old: &Value,
    now: impl FnOnce() -> R<Option<String>>,
) -> R<()> {
    let counts = |o: &Value| {
        ["source", "event", "measure", "unit", "station"]
            .iter()
            .all(|k| o[*k] == w[*k])
            && o["status"] == "final"
    };
    let say = |text: String| Err(screen(&format!("{text} Nothing was recorded.")));
    if !counts(new) {
        return say(format!(
            "A correction must be a final report from {} that matches the rule.\nCheck the source and the rule, then send the final report.",
            st(&w["source"])
        ));
    }
    if !counts(old) {
        return say(format!(
            "{prior} never counted, so there's nothing to replace.\nLeave out --replaces and the earlier report's ID when you send it."
        ));
    }
    match now()? {
        Some(now) => say(format!(
            "{prior} was already replaced by {now}. To correct it again, replace {now}."
        )),
        None => Ok(()),
    }
}

/// The report in force in place of `id`, from each correction's ID by the ID
/// it replaced.
pub(crate) fn in_force(
    mut by: std::collections::BTreeMap<String, String>,
    id: &str,
) -> Option<String> {
    let mut now = by.remove(id);
    while let Some(next) = now.as_ref().and_then(|one| by.remove(one)) {
        now = Some(next);
    }
    now
}

/// What the bot says to a report it already has. `back` names the final that
/// has replaced it, for a bot whose IDs come from what its reports say: there,
/// the source going back to a number it had replaced looks the same as a
/// repeat. Only the person knows, so say how that's recorded.
pub(crate) fn repeated(id: &str, value: &str, back: Option<&str>, check: &str) -> String {
    let back = back.map_or_else(String::new, |now| {
        format!(
            "\n{now} replaced it. If you repeated an old line, no change is needed.\nIf the number went back to {value}, send a new final that replaces {now}."
        )
    });
    screen(&format!(
        "Your bot already has this copy of {id}. Nothing new was recorded.\nThe answer hasn't changed. Check it here.\n{check}{back}"
    ))
}
