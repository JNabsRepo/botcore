//! Reads one number from one web page and tells a Bot Core bot.
//!
//! Bot Core fetches nothing. This separate program does, beside it. In a Railway
//! copy a timer runs it. On the owner's own computer, the window it was started
//! in is the timer.
//! Its rule is that a wrong number is worse than none. A number counts only when
//! the page marks it as finished. A number the page doesn't mark goes in as an
//! early one, which never counts. Anything less clear isn't sent, and it says
//! why.
//!
//! It opens public pages only, once an hour at most however it's started, says
//! what it is, and stays out of any page the site's robots.txt closes to it. It
//! never signs in.
use std::{
    cell::Cell,
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::ErrorKind,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const NAME: &str = "read-page";
const AGENT: &str = "read-page/0.1 (one person's Bot Core copy, reads a page once an hour at most)";
/// Ten seconds under the hour, so an hourly timer that starts a moment early
/// still reads the page.
const HOUR: u64 = 60 * 60 - 10;
/// A computer that has just woken often has no network yet. Then the window looks
/// again this soon, this many times, before it waits an hour.
const SOON: u64 = 5 * 60;
const TRIES: usize = 5;
/// Ways to write one unit. This never converts, so a page in another unit is
/// refused.
const UNITS: [&[&str]; 24] = [
    &["inches", "inch", "in.", "in", "\"", "″", "”"],
    &["feet", "foot", "ft.", "ft", "'", "′", "’"],
    &["yards", "yard", "yd"],
    &["miles", "mile", "mi"],
    &[
        "millimeters",
        "millimetres",
        "millimeter",
        "millimetre",
        "mm",
    ],
    &[
        "centimeters",
        "centimetres",
        "centimeter",
        "centimetre",
        "cm",
    ],
    &["meters", "metres", "meter", "metre", "m"],
    &["kilometers", "kilometres", "kilometer", "kilometre", "km"],
    &["mph", "miles per hour", "mi/h"],
    &[
        "kph",
        "km/h",
        "kmh",
        "kilometers per hour",
        "kilometres per hour",
    ],
    &["knots", "knot", "kts", "kt"],
    &[
        "F",
        "°F",
        "° F",
        "ºF",
        "degrees F",
        "degrees Fahrenheit",
        "Fahrenheit",
    ],
    &[
        "C",
        "°C",
        "° C",
        "ºC",
        "degrees C",
        "degrees Celsius",
        "Celsius",
    ],
    &["percent", "%", "per cent", "pct"],
    &["dollars", "dollar", "USD"],
    &["cents", "cent", "¢"],
    &["pounds", "pound", "lbs.", "lbs", "lb.", "lb"],
    &["ounces", "ounce", "oz.", "oz"],
    &["kilograms", "kilogram", "kg"],
    &["grams", "gram", "g"],
    &["seconds", "second", "secs", "sec", "s"],
    &["minutes", "minute", "mins", "min"],
    &["hours", "hour", "hrs", "hr", "h"],
    &["days", "day"],
];
const SIZES: [&str; 9] = [
    "hundred", "thousand", "million", "billion", "trillion", "k", "m", "bn", "b",
];
/// Marks that point to a note, such as "* Estimated".
const MARKS: [char; 7] = ['*', '†', '‡', '^', '¹', '²', '³'];
/// Words that make a number less than the whole answer, when the page has no
/// word for a finished one. These count after the number, in its own sentence. A
/// space at the end means the whole word.
const PARTS: [&str; 6] = [
    " partial",
    " incomplete ",
    " at least ",
    " to ",
    " or ",
    " and ",
];
/// These count anywhere on its line.
const SO_FAR: [&str; 19] = [
    " so far ",
    " as of ",
    " to date ",
    " through ",
    " thru ",
    " since ",
    " until ",
    " till ",
    " up to ",
    " counting ",
    " running total ",
    " current",
    " still ",
    " latest ",
    " early ",
    " expected ",
    " forecast",
    " projected ",
    " ytd ",
];
/// Words after the finished word that take it back, on the same line.
const DOUBTS: [&str; 12] = [
    " not ",
    " subject to ",
    " prelim",
    " provisional",
    " pending ",
    " estimat",
    " revis",
    " correct",
    " may change ",
    " to change ",
    " unconfirmed ",
    " unofficial",
];
const MARK: &str = "# Written by read-page. To stop it, run read-page stop with the bot's name.";
/// The host in a Railway copy. Its timer runs what `start` saves.
const HOST: &str = "/app/botcore-host";
const STAYS: &str =
    "Keep this window open and your computer awake.\nread-page checks the page every hour.";
const OTHER: &str = "Your other window now reads this page every hour too.\nKeep that window open. You can close this one.";
const HELP: &str = "\
Read one number from a public page and tell your bot every hour.

read-page try BOT PAGE WORDS FINAL         See the number. Send nothing
read-page start BOT PAGE WORDS FINAL       Start reading now and every hour
read-page list                             See what's being read
read-page stop BOT                         Stop reading for this bot
read-page watch                            Resume after closing the window

BOT    The name of a bot you made with botcore
PAGE   The address of the source's own page
WORDS  The words just before the number, in quotes
FINAL  The word that follows the number and unit when the report is final

Use - for FINAL if the page shows only final numbers.
The page and bot must use the same unit. If the page leaves the unit out,
add - at the end of the line.

Example
read-page start snow-bot https://www.example.com/snow \"Friday snowfall:\" final

Check that the site's terms allow this. read-page never signs in.
It reads each page at most once an hour. If you run try or start sooner,
it uses the last copy. A number already final when you start isn't sent.";

/// What the owner asked for, saved as one small file for each bot.
#[derive(Clone, Debug, PartialEq)]
struct Job {
    bot: String,
    page: String,
    words: String,
    last: String,
    unit: String,
    /// A finished number the page already showed at the start, if it still does.
    /// It may be last time's, so it isn't sent.
    old: String,
    read: u64,
}

/// What the page says after the words.
#[derive(Debug, PartialEq)]
enum Found {
    Number {
        value: String,
        finished: bool,
        next: String,
        /// The word that takes "finished" back, if there's one.
        doubt: Option<&'static str>,
    },
    None {
        says: String,
    },
}

// ---------------------------------------------------------------- the page

fn starts(text: &str, with: &str) -> bool {
    text.get(..with.len())
        .is_some_and(|t| t.eq_ignore_ascii_case(with))
}

/// Tags with nothing inside them, so nothing to skip.
const VOID: [&str; 13] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// Where a tag ends. A `>` inside quotes doesn't end it.
fn tag_end(text: &str) -> usize {
    let (mut quote, mut value) = (None, false);
    for (at, c) in text.char_indices() {
        match quote {
            Some(q) if q == c => quote = None,
            Some(_) => {}
            None if c == '>' => return at + 1,
            None if value && matches!(c, '"' | '\'') => quote = Some(c),
            None => {}
        }
        if !c.is_whitespace() {
            value = c == '=';
        }
    }
    text.len()
}

fn tag_name(tag: &str) -> String {
    tag.trim_start_matches(['<', '/'])
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Whether the tag itself hides what's in it. A stylesheet can hide it too, and
/// this can't see that.
fn hidden(tag: &str) -> bool {
    let gap = |c: char| c.is_whitespace() || matches!(c, '/' | '>');
    let mut rest = tag.trim_start_matches(|c: char| !gap(c));
    loop {
        rest = rest.trim_start_matches(gap);
        let end = rest.find(|c| gap(c) || c == '=').unwrap_or(rest.len());
        if end == 0 && !rest.starts_with('=') {
            return false;
        }
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(more) = rest.strip_prefix('=') {
            let more = more.trim_start();
            let (open, close) = match more.chars().next() {
                Some(q @ ('"' | '\'')) => (1, more[1..].find(q).map(|at| at + 1)),
                _ => (0, more.find(gap)),
            };
            let close = close.unwrap_or(more.len());
            value = &more[open..close];
            rest = more.get(close + open..).unwrap_or("");
        }
        let value = value
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        if name == "hidden"
            || name == "aria-hidden" && value == "true"
            || name == "style"
                && (value.contains("display:none") || value.contains("visibility:hidden"))
        {
            return true;
        }
    }
}

/// The text after the tag that closes `name`. With no such tag, nothing: the
/// words then aren't found, and nothing is sent.
fn past<'a>(text: &'a str, name: &str, nested: bool) -> &'a str {
    let mut deep = 1;
    for (at, _) in text.match_indices('<') {
        let tag = &text[at..];
        if tag_name(&tag[..tag.len().min(tag_end(tag))]) != name {
            continue;
        }
        if tag.starts_with("</") {
            deep -= 1;
        } else if nested {
            deep += 1;
        }
        if deep == 0 {
            return &tag[tag_end(tag)..];
        }
    }
    ""
}

/// The page as a person would read it. A new block starts a new line, so words
/// in the next paragraph can't be taken for words about this number.
fn plain(page: &str) -> String {
    let html = page
        .match_indices('<')
        .any(|(at, _)| page[at + 1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '!'));
    let mut out = String::with_capacity(page.len() / 2);
    let (mut rest, mut pre) = (page, !html);
    while let Some(c) = rest.chars().next() {
        if html && c == '<' {
            if rest.starts_with("<!--") {
                rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
                continue;
            }
            let (tag, opens) = (&rest[..tag_end(rest)], !rest.starts_with("</"));
            let name = tag_name(tag);
            rest = &rest[tag.len()..];
            // What a reader doesn't see, or sees crossed out.
            if opens && matches!(name.as_str(), "script" | "style" | "template" | "noscript") {
                rest = past(rest, &name, false);
            } else if opens
                && !VOID.contains(&name.as_str())
                && (hidden(tag) || matches!(name.as_str(), "del" | "s" | "strike"))
            {
                rest = past(rest, &name, true);
            }
            // A raised figure or star is a note's mark, or a fraction. "8th" runs on.
            if name == "sup" {
                if opens && !rest.starts_with(|c: char| c.is_alphabetic()) {
                    out.push('^');
                }
                continue;
            }
            if name == "pre" {
                pre = opens;
            }
            match name.as_str() {
                // Bold or slanted text runs on. A cell or a label may not, so it
                // gets a space, and two numbers side by side stay two.
                "b" | "em" | "font" | "i" | "mark" | "strong" | "u" => {}
                "a" | "abbr" | "data" | "code" | "del" | "img" | "label" | "s" | "small"
                | "span" | "strike" | "sub" | "sup" | "td" | "th" | "time" => {
                    out.push(' ');
                }
                _ => out.push('\n'),
            }
            continue;
        }
        if html
            && c == '&'
            && let Some((letter, length)) = entity(rest)
        {
            out.push(letter);
            rest = &rest[length..];
            continue;
        }
        out.push(if c == '\n' && !pre { ' ' } else { c });
        rest = &rest[c.len_utf8()..];
    }
    // One space between words and one line end between lines.
    let mut tidy = String::with_capacity(out.len());
    for c in out.chars() {
        let c = if c == '\n' {
            '\n'
        } else if c.is_whitespace() {
            ' '
        } else {
            c
        };
        match (tidy.chars().next_back(), c) {
            (None | Some(' ' | '\n'), ' ') | (None | Some('\n'), '\n') => {}
            (Some(' '), '\n') => {
                tidy.pop();
                if !tidy.ends_with('\n') {
                    tidy.push('\n');
                }
            }
            (Some(' '), ':') => {
                tidy.pop();
                tidy.push(':');
            }
            _ => tidy.push(c),
        }
    }
    tidy
}

fn entity(text: &str) -> Option<(char, usize)> {
    let end = text.char_indices().take(12).find(|(_, c)| *c == ';')?.0;
    let name = &text[1..end];
    let letter = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "deg" => '°',
        "minus" => '−',
        "ndash" => '–',
        "mdash" => '—',
        _ => {
            let code = name.strip_prefix('#')?;
            let code = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => code.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((letter, end + 1))
}

/// A number at the start of the text, without its thousands commas, and what
/// follows it. A number this can't read whole is no number.
fn number(text: &str) -> Option<(String, &str)> {
    let (sign, digits) = match text.strip_prefix(['-', '−']) {
        Some(rest) => ("-", rest),
        None => ("", text),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit() && c != ',' && c != '.')
        .unwrap_or(digits.len());
    // A comma or a full stop after the number belongs to the sentence.
    let whole = digits[..end].trim_end_matches([',', '.']);
    let rest = &digits[whole.len()..];
    let (big, small) = whole.split_once('.').unwrap_or((whole, "0"));
    let groups = big.split(',').collect::<Vec<_>>();
    let grouped = groups.len() == 1
        || (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|g| g.len() == 3);
    let figures = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !grouped || !groups.iter().all(|g| figures(g)) || !figures(small) {
        return None;
    }
    Some((format!("{sign}{}", whole.replace(',', "")), rest))
}

/// The text after `unit`, if the text starts with it, spelled any way we know.
fn after_unit<'a>(text: &'a str, unit: &str) -> Option<&'a str> {
    let mut ways = match UNITS.iter().find(|ways| spelled(ways, unit)) {
        Some(ways) => ways.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>(),
        None => {
            let unit = unit.replace('-', " ");
            let one = unit.strip_suffix('s').filter(|u| u.len() > 1);
            let mut ways = vec![format!("{unit}s"), format!("{unit}es"), unit.clone()];
            ways.extend(one.map(str::to_owned));
            ways.extend(one.and_then(|u| u.strip_suffix('e')).map(str::to_owned));
            ways
        }
    };
    ways.sort_by_key(|w| std::cmp::Reverse(w.len()));
    ways.iter().find_map(|way| {
        let rest = text.get(way.len()..)?;
        let runs_on = way.ends_with(|c: char| c.is_alphanumeric())
            && rest.starts_with(|c: char| c.is_alphanumeric());
        // A raised figure is a note's mark, not more of the word.
        let runs_on = runs_on && !rest.starts_with(MARKS);
        // Miles aren't miles per hour.
        let power = rest
            .strip_prefix('^')
            .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
        let rate = power
            || rest.starts_with(['/', '²', '³'])
            || ["per ", "an hour", "a day"]
                .iter()
                .any(|w| starts(rest.trim_start(), w));
        (starts(text, way) && !runs_on && !rate).then_some(rest)
    })
}

fn spelled(ways: &[&str], unit: &str) -> bool {
    ways.iter().any(|w| w.eq_ignore_ascii_case(unit))
}

/// Whether two words are one unit.
fn alike(one: &str, other: &str) -> bool {
    after_unit(other, one).is_some_and(str::is_empty)
}

fn any_unit(text: &str) -> bool {
    text.starts_with(['°', 'º', '%'])
        || UNITS.iter().any(|ways| after_unit(text, ways[0]).is_some())
}

fn other(value: &str, more: &str, own: &str) -> String {
    let says = says(more);
    if says.is_empty() {
        return format!(
            "There's no unit after {value}. Your bot counts {own}.\nIf the page also means {own}, add - at the end of the line."
        );
    }
    format!(
        "After {value} the page says “{says}”. Your bot counts {own}.\nread-page can't convert units. Make a bot that uses the page's unit.\nIf the page gives no unit and means {own}, add - at the end of the line."
    )
}

/// The first few words, to show the owner what the page says there.
fn says(text: &str) -> String {
    let line = text.trim_start().lines().next().unwrap_or("").trim_end();
    let line = &line.replace('^', "");
    let short = line.chars().take(40).collect::<String>();
    if short.len() < line.len() {
        format!("{short}…")
    } else {
        short
    }
}

/// The words alone, in small letters, with a space on both sides.
fn words_of(line: &str) -> String {
    let words = line
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    format!(" {words} ")
}

/// The first of these that the line says. One that ends in a space is whole. The
/// others may be the start of a longer word.
fn said(line: &str, these: &[&'static str]) -> Option<&'static str> {
    let line = words_of(line);
    these.iter().copied().find(|this| line.contains(this))
}

/// The line as far as its first sentence goes. A full stop ends one only before a
/// capital, so "6 in. or more" stays whole.
fn sentence(line: &str) -> &str {
    let end = line.char_indices().find(|&(at, c)| {
        let more = &line[at + c.len_utf8()..];
        match c {
            '?' | '!' => more.is_empty() || more.starts_with(' '),
            '.' => more
                .strip_prefix(' ')
                .is_some_and(|m| m.starts_with(char::is_uppercase)),
            _ => false,
        }
    });
    end.map_or(line, |(at, _)| &line[..at])
}

/// What takes a finished word back: more words or a mark on its line, or words
/// that open the line below.
fn doubt(line: &str, below: &str) -> Option<&'static str> {
    let below_opens = |this: &&'static str| words_of(below).starts_with(*this);
    said(line, &DOUBTS)
        .or_else(|| DOUBTS.iter().copied().find(below_opens))
        .or_else(|| line.contains(MARKS).then_some("*"))
}

fn find(text: &str, words: &str, last: &str, unit: &str) -> Result<Found, String> {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    // ASCII letters only, so every place in one is the same place in the other.
    let (low, want) = (
        text.replace('\n', " ").to_ascii_lowercase(),
        words.to_ascii_lowercase(),
    );
    let places = low
        .match_indices(&want)
        .map(|(at, _)| at)
        .filter(|&at| {
            !low[..at].ends_with(|c: char| c.is_alphanumeric())
                || !want.starts_with(|c: char| c.is_alphanumeric())
        })
        .collect::<Vec<_>>();
    let at = match places[..] {
        [at] => at + want.len(),
        [] => {
            return Err(format!(
                "read-page couldn't find “{words}”. Copy the words just before the number.\nread-page can't see numbers that appear only after a page opens."
            ));
        }
        _ => {
            return Err(format!(
                "“{words}” appears {} times. To identify one number,\ninclude more of the words just before it.",
                places.len()
            ));
        }
    };
    let mut rest = &text[at..];
    let runs_on = |c: char| c.is_alphanumeric();
    if want.ends_with(runs_on) && rest.starts_with(runs_on)
        || want.ends_with(['.', ',']) && rest.starts_with(|c: char| c.is_ascii_digit())
    {
        return Err(format!(
            "“{words}” ends partway through a word or number.\nCopy the whole word or number."
        ));
    }
    let none = Found::None { says: says(rest) };
    // A colon, an equals sign or a dash with a space may stand before the number.
    rest = rest.trim_start();
    if let Some(more) = rest.strip_prefix([':', '=']) {
        rest = more.trim_start();
    }
    for dash in ["- ", "– ", "— "] {
        rest = rest.strip_prefix(dash).unwrap_or(rest);
    }
    // `-` stands for no unit: alone for a bot without one, and before the bot's
    // own when the owner says the page gives none.
    let (bare, own) = match unit.strip_prefix('-') {
        Some(own) => (true, own),
        None => (false, unit),
    };
    let dollars = alike("dollars", own) && rest.starts_with('$');
    if dollars {
        rest = &rest[1..];
    }
    let Some((value, more)) = number(rest) else {
        return Ok(none);
    };
    let follows = more.trim_start();
    let whole = |ok: bool| {
        if ok {
            return Ok(());
        }
        Err(format!(
            "“{}” follows {value}, so {value} may be incomplete.\nCheck the number on the page.",
            says(more)
        ))
    };
    let unit = (!own.is_empty())
        .then(|| after_unit(follows, own))
        .flatten();
    let after = match unit {
        Some(after) => after,
        None if bare || dollars => {
            whole(
                more.is_empty()
                    || more.starts_with(|c: char| c.is_whitespace() || "(),;.°".contains(c)),
            )?;
            whole(!SIZES.iter().any(|size| after_unit(follows, size).is_some()))?;
            match follows.strip_prefix('°') {
                Some(after) if matches!(own, "F" | "C") && !any_unit(after.trim_start()) => after,
                _ if !own.is_empty() && any_unit(follows) => {
                    return Err(other(&value, more, own));
                }
                _ => more,
            }
        }
        None => return Err(other(&value, more, own)),
    };
    // 6 feet 5 inches isn't 6 feet, and 6 of 8 isn't 6.
    whole(
        !after
            .trim_start_matches([' ', '.', ',', ';', '(', '-', '–', '/', '^'])
            .starts_with(|c: char| c.is_ascii_digit()),
    )?;
    let line = after.lines().next().unwrap_or("");
    let next = says(line);
    // Only a word right beside the number, on its own line, is about the number.
    // A star or a small figure in between points to a note, so it isn't skipped.
    let beside = line.trim_start_matches([' ', '(', '[', ',', ':', '-', '–', '—']);
    let below = after.lines().nth(1).unwrap_or("");
    let before = text[..at].rsplit('\n').next().unwrap_or("");
    let (marked, doubt) = if last == "-" {
        (
            true,
            doubt(line, below)
                .or_else(|| said(sentence(line), &PARTS))
                .or_else(|| said(line, &SO_FAR))
                .or_else(|| said(before, &SO_FAR))
                .or_else(|| said(below, &SO_FAR).filter(|w| words_of(below).starts_with(w))),
        )
    } else if starts(beside, last) {
        let more = &beside[last.len()..];
        let ends = more.chars().next().is_none_or(|c| ")],.;".contains(c));
        (ends, doubt(more, below))
    } else {
        (false, None)
    };
    let finished = marked && doubt.is_none();
    Ok(Found::Number {
        value,
        finished,
        next,
        doubt: doubt.filter(|_| marked),
    })
}

// ---------------------------------------------------------------- the web

/// Host and path of a public web address.
fn address(page: &str) -> Result<(String, String), String> {
    let wrong = || {
        format!(
            "read-page can't open {page}. Use a public web address\nthat starts with https:// or http://."
        )
    };
    let (scheme, rest) = page.split_once("://").ok_or_else(wrong)?;
    if !matches!(scheme, "http" | "https")
        || page.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(wrong());
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    if host.is_empty() {
        return Err(wrong());
    }
    if host.contains('@') {
        return Err("The address includes a username or password.\nUse a public page that needs no sign-in.".into());
    }
    let path = path.split('#').next().unwrap_or("");
    let path = if path.starts_with('/') {
        path.into()
    } else {
        format!("/{path}")
    };
    Ok((format!("{scheme}://{host}"), path))
}

struct Answer {
    code: u16,
    on: String,
    body: String,
}

fn get(url: &str) -> Result<Answer, String> {
    let out = Command::new("curl")
        .args(["--disable", "--silent", "--show-error", "--globoff"])
        // Older copies of the curl that comes with Windows refuse this.
        .args(cfg!(unix).then_some("--compressed"))
        .args([
            "--proto",
            "=http,https",
            "--max-time",
            "30",
            "--max-filesize",
            "5000000",
        ])
        .args([
            "--user-agent",
            AGENT,
            "--write-out",
            "\n%{http_code} %{redirect_url}",
            "--url",
            url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|why| format!("curl didn't start ({why}). Check that curl is installed."))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        let why = why.lines().next().unwrap_or("").trim();
        return Err(why.trim_start_matches("curl: ").to_owned());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, end) = text.rsplit_once('\n').unwrap_or(("", &text));
    let (code, on) = end.split_once(' ').unwrap_or((end, ""));
    Ok(Answer {
        code: code.parse().unwrap_or(0),
        on: on.trim().into(),
        body: body.into(),
    })
}

/// Follows the site's own redirects, a few at most.
fn follow(url: &str, open: &dyn Fn(&str) -> Result<(), String>) -> Result<Answer, String> {
    let mut url = url.to_owned();
    for _ in 0..6 {
        open(&url)?;
        let got = get(&url)?;
        if !(300..400).contains(&got.code) || got.on.is_empty() {
            return Ok(got);
        }
        url = got.on;
    }
    Err("the address keeps changing. Check the page's current address.".into())
}

/// Whether robots.txt opens this path to us (RFC 9309). Rules for `read-page`
/// win over rules for everyone. The longest rule that fits decides.
fn allowed(robots: &str, path: &str) -> bool {
    let (mut mine, mut all) = (None::<Vec<(bool, String)>>, None::<Vec<(bool, String)>>);
    let (mut to_mine, mut to_all, mut naming) = (false, false, false);
    for line in robots.trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
        match key.as_str() {
            "user-agent" => {
                if !naming {
                    (to_mine, to_all) = (false, false);
                }
                naming = true;
                let name = value.split(['/', ' ']).next().unwrap_or("");
                if name.eq_ignore_ascii_case(NAME) {
                    to_mine = true;
                    mine.get_or_insert_default();
                } else if name == "*" {
                    to_all = true;
                    all.get_or_insert_default();
                }
            }
            "allow" | "disallow" => {
                naming = false;
                if value.is_empty() {
                    continue;
                }
                let rule = (key == "allow", value.to_owned());
                if to_mine {
                    mine.get_or_insert_default().push(rule.clone());
                }
                if to_all {
                    all.get_or_insert_default().push(rule);
                }
            }
            _ => {}
        }
    }
    let path = one_way(path);
    mine.or(all)
        .unwrap_or_default()
        .into_iter()
        .map(|(allow, rule)| (allow, one_way(&rule)))
        .filter(|(_, rule)| fits(rule, &path))
        .max_by_key(|(allow, rule)| (rule.len(), *allow))
        .is_none_or(|(allow, _)| allow)
}

/// One way to write a path, so %61 and a are the same (RFC 9309, 2.2.2).
fn one_way(path: &str) -> String {
    let (bytes, mut out, mut at) = (path.as_bytes(), String::new(), 0);
    while at < bytes.len() {
        let code = path
            .get(at + 1..at + 3)
            .filter(|_| bytes[at] == b'%')
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        let byte = code.unwrap_or(bytes[at]);
        at += if code.is_some() { 3 } else { 1 };
        let same = byte.is_ascii_alphanumeric() || b"-._~".contains(&byte);
        if same || code.is_none() && byte.is_ascii() {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A robots.txt path, where * is anything and $ at the end is the end.
fn fits(rule: &str, path: &str) -> bool {
    let (rule, ends) = rule.strip_suffix('$').map_or((rule, false), |r| (r, true));
    let mut parts = rule.split('*');
    let Some(mut rest) = path.strip_prefix(parts.next().unwrap_or("")) else {
        return false;
    };
    let parts = parts.collect::<Vec<_>>();
    for (n, part) in parts.iter().enumerate() {
        if ends && n + 1 == parts.len() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    !ends || rest.is_empty()
}

/// `answered` is set once the site says anything at all.
fn robots(url: &str, answered: &Cell<bool>) -> Result<(), String> {
    let (site, path) = address(url)?;
    let at = format!("{site}/robots.txt");
    let got = follow(&at, &|url| address(url).map(|_| ())).map_err(|why| {
        format!("read-page couldn't open {at} ({why}).\nIt can't tell if the site allows this. Check the site's terms.")
    })?;
    answered.set(true);
    match got.code {
        200..=299 if !allowed(&got.body, &path) => Err(format!(
            "{at} asks programs to stay out, so read-page didn't open this page.\nRead the number yourself or ask the site for a page or feed it allows."
        )),
        200..=299 | 400..=499 => Ok(()),
        code => Err(format!(
            "{at} gave error {code}. read-page can't tell if the site allows this.\nCheck the site's terms."
        )),
    }
}

/// How far opening a page got.
#[derive(PartialEq)]
enum Reached {
    /// Nothing answered.
    Nothing,
    /// The site answered, and it wasn't asked for the page.
    Site,
    Page,
}

fn open(page: &str) -> (Reached, Result<String, String>) {
    let (answered, asked) = (Cell::new(false), Cell::new(false));
    let got = follow(page, &|url| {
        robots(url, &answered).inspect(|()| asked.set(true))
    });
    let got = got.and_then(|got| match got.code {
        200..=299 => Ok(plain(&got.body)),
        401 | 403 => Err(format!(
            "The page gave error {}. It needs a sign-in or blocks programs.\nUse a public page the site lets programs read.",
            got.code
        )),
        code => Err(format!("The page gave error {code}. Check the address and try again.")),
    });
    let reached = match (asked.get(), answered.get()) {
        (true, _) => Reached::Page,
        (false, true) => Reached::Site,
        (false, false) => Reached::Nothing,
    };
    (reached, got)
}

// ---------------------------------------------------------------- the bot

/// The botcore in this program's own folder, or the one on the path.
fn beside() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "botcore.exe"
    } else {
        "botcore"
    };
    let at = env::current_exe().ok()?.with_file_name(name);
    at.exists().then_some(at)
}

/// A program's name as the owner types it here.
fn typed(name: &str) -> String {
    match (beside().is_some(), cfg!(windows)) {
        (true, true) => format!(".\\{name}.exe"),
        (true, false) => format!("./{name}"),
        (false, _) => name.to_owned(),
    }
}

/// Whether something else runs `every` on a timer. If not, the window does.
fn timer() -> bool {
    Path::new(HOST).exists() || env::var_os("READ_PAGE_TIMER").is_some()
}

fn botcore(words: &[&str]) -> Result<(bool, String), String> {
    let out = Command::new(beside().unwrap_or_else(|| "botcore".into()))
        .args(words)
        .stdin(Stdio::null())
        .output()
        .map_err(|why| format!("botcore didn't start ({why}).\nCheck that botcore and read-page are in the same folder."))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), text.trim().to_owned()))
}

/// The unit at the end of a rule such as "between 4 and 5 inches", or -.
fn unit_in(rule: &str) -> Option<String> {
    let mut rest = rule.split(' ');
    for _ in 0..if rule.starts_with("between ") { 2 } else { 1 } {
        rest.find(|w| number(w).is_some_and(|(_, more)| more.is_empty()))?;
    }
    let unit = rest.collect::<Vec<_>>().join(" ");
    Some(if unit.is_empty() { "-".into() } else { unit })
}

/// The bot's own source and unit, from the line that states its rule, so the
/// owner doesn't type them twice. Once there's an answer, it stands before them.
fn rule(bot: &str) -> Result<(String, String), String> {
    let (well, text) = botcore(&["--bot", "check", bot])?;
    if !well {
        return Err(text);
    }
    text.lines()
        .find_map(|line| {
            let parts = line.split(" · ").collect::<Vec<_>>();
            let ([source, _, _, rule] | [_, source, _, _, rule]) = parts[..] else {
                return None;
            };
            Some((source.to_owned(), unit_in(rule)?))
        })
        .ok_or_else(|| {
            format!("read-page couldn't read the rule for {bot}. Check the bot's name and rule.")
        })
}

// ---------------------------------------------------------------- the owner's files

struct Look {
    at: u64,
    /// Nothing answered at all, so this may be a computer with no network.
    offline: bool,
    got: Result<String, String>,
}

struct Files {
    home: PathBuf,
}
impl Files {
    fn new() -> Result<Self, String> {
        let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let home = env::var_os(name)
            .filter(|h| !h.is_empty())
            .ok_or_else(|| format!("{name} is missing. Set it and try again."))?;
        Ok(Self { home: home.into() })
    }
    /// Not named after the program, which may be in the same place.
    fn folder(&self) -> PathBuf {
        self.home.join("read-page-bots")
    }
    fn at(&self, bot: &str) -> PathBuf {
        self.folder().join(bot)
    }
    fn save(&self, job: &Job) -> Result<(), String> {
        let at = self.at(&job.bot);
        let text = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n",
            job.page, job.words, job.last, job.unit, job.old, job.read
        );
        let new = at.with_extension("new");
        fs::create_dir_all(self.folder())
            .and_then(|()| fs::write(&new, text))
            .and_then(|()| fs::rename(&new, &at))
            .map_err(|why| {
                format!(
                    "Couldn't save {} ({why}). Check that you can save files in this folder.",
                    at.display()
                )
            })
    }
    fn jobs(&self) -> Result<Vec<Job>, String> {
        let folder = match fs::read_dir(self.folder()) {
            Ok(folder) => folder,
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(vec![]),
            Err(why) => return Err(why.to_string()),
        };
        let mut jobs = vec![];
        for file in folder.flatten().filter(|f| f.path().extension().is_none()) {
            let bot = file.file_name().to_string_lossy().into_owned();
            let text = match fs::read_to_string(file.path()) {
                Ok(text) => text,
                // Stopped just now, in another window.
                Err(why) if why.kind() == ErrorKind::NotFound => continue,
                Err(why) => return Err(format!("{bot}: {why}")),
            };
            let lines = text.lines().map(str::to_owned).collect::<Vec<_>>();
            let [page, words, last, unit, old, read] = &lines[..] else {
                return Err(format!(
                    "The saved list in {} is incomplete. Stop {bot} and start it again.",
                    file.path().display()
                ));
            };
            jobs.push(Job {
                bot,
                page: page.clone(),
                words: words.clone(),
                last: last.clone(),
                unit: unit.clone(),
                old: old.clone(),
                read: read.parse().unwrap_or(0),
            });
        }
        jobs.sort_by(|a, b| a.bot.cmp(&b.bot));
        Ok(jobs)
    }
    /// The page, and when it was read. Within the hour, that's the saved copy, so
    /// nothing here can read a page more often.
    fn read(&self, page: &str) -> Result<Look, String> {
        let folder = self.home.join("read-page-copies");
        let mut name = DefaultHasher::new();
        page.hash(&mut name);
        let at = folder.join(format!("{:016x}", name.finish()));
        if let Ok(text) = fs::read_to_string(&at)
            && let [time, of, well, copy] = text.splitn(4, '\n').collect::<Vec<_>>()[..]
            && let Ok(time) = time.parse()
            && (of, true) == (page, recent(time))
        {
            let copy = copy.to_owned();
            return Ok(Look {
                at: time,
                offline: false,
                got: if well == "read" { Ok(copy) } else { Err(copy) },
            });
        }
        let now = clock();
        let (reached, got) = open(page);
        if reached == Reached::Page {
            let (well, text) = match &got {
                Ok(text) => ("read", text),
                Err(why) => ("refused", why),
            };
            fs::create_dir_all(&folder)
                .and_then(|()| {
                    // Old copies have done their job.
                    for old in fs::read_dir(&folder)?.flatten() {
                        let old = old.path();
                        let time = fs::read_to_string(&old)
                            .ok()
                            .and_then(|t| t.lines().next().and_then(|t| t.parse().ok()));
                        if !time.is_some_and(recent) {
                            fs::remove_file(old)?;
                        }
                    }
                    fs::write(&at, format!("{now}\n{page}\n{well}\n{text}"))
                })
                .map_err(|why| {
                    format!(
                        "Couldn't save {} ({why}). Check that you can save files in this folder.",
                        at.display()
                    )
                })?;
        }
        Ok(Look {
            at: now,
            offline: reached == Reached::Nothing,
            got,
        })
    }
    /// Changes a job, unless it was stopped or started again since it was read.
    fn change(&self, job: &mut Job, how: impl Fn(&mut Job)) -> Result<bool, String> {
        let _changing = self.changing();
        let same = self.jobs()?.contains(job);
        if same {
            how(job);
            self.save(job)?;
        }
        Ok(same)
    }
    /// Held while a job is checked and saved, started or stopped, so nothing falls
    /// in between. A disk with no locks goes without.
    fn changing(&self) -> Option<fs::File> {
        fs::create_dir_all(self.folder()).ok()?;
        let file = self.lock("change.lock").ok()?;
        file.lock().ok()?;
        Some(file)
    }
    /// An empty file to lock. It's never cut short, which Windows may refuse while
    /// another window holds it.
    fn lock(&self, name: &str) -> std::io::Result<fs::File> {
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.folder().join(name))
    }
    /// Held for as long as this window is the timer. None while another one is.
    fn window(&self) -> Result<Option<fs::File>, String> {
        let at = self.folder().join("window.lock");
        let file = self.lock("window.lock").map_err(|why| {
            format!(
                "Couldn't save {} ({why}). Check that you can save files in this folder.",
                at.display()
            )
        })?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(why)) => Err(format!(
                "Couldn't save {} ({why}). Check that you can save files in this folder.",
                at.display()
            )),
        }
    }
    fn feed(&self) -> PathBuf {
        self.home.join("feed")
    }
    /// The file the timer runs.
    fn save_feed(&self) -> Result<(), String> {
        let feed = self.feed();
        let new = feed.with_extension("new");
        fs::write(&new, format!("#!/bin/sh\n{MARK}\nexec {NAME} every\n"))
            .and_then(|()| {
                #[cfg(unix)]
                fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
                fs::rename(&new, &feed)
            })
            .map_err(|why| {
                format!(
                    "Couldn't save {} ({why}). Check that you can save files in this folder.",
                    feed.display()
                )
            })
    }
    /// Our own timer file, someone else's, or none.
    fn ours(&self) -> Option<bool> {
        fs::read(self.feed())
            .ok()
            .map(|t| String::from_utf8_lossy(&t).contains(MARK))
    }
}

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

/// Whether that was within the last hour. A clock that was put back a little
/// doesn't make it longer ago.
fn recent(at: u64) -> bool {
    clock().abs_diff(at) < HOUR
}

/// What the page says for this job, in words, and what would be told.
fn look(job: &Job, page: &str) -> Result<(String, Option<(String, bool)>), String> {
    let (words, last) = (&job.words, &job.last);
    Ok(match find(page, words, last, &job.unit)? {
        Found::None { says } if says.is_empty() => (
            format!("Nothing comes after “{words}” yet. No number."),
            None,
        ),
        Found::None { says } => (
            format!("After “{words}” the page says “{says}”. No number yet."),
            None,
        ),
        Found::Number {
            value,
            finished: true,
            ..
        } => (
            format!("The page shows {value} after “{words}”. That number is final."),
            Some((value, true)),
        ),
        Found::Number {
            value,
            doubt: Some(doubt),
            ..
        } => (
            format!(
                "The page shows {value} after “{words}”. The label “{}” means\nthe number is still a draft. Drafts don't count.",
                doubt.trim()
            ),
            Some((value, false)),
        ),
        Found::Number { value, next, .. } => {
            let next = if next.trim().is_empty() {
                "nothing".into()
            } else {
                format!("“{}”", next.trim())
            };
            (
                format!(
                    "The page shows {value} after “{words}”, followed by {next}.\nWithout “{last}” on its own, this is a draft. Drafts don't count."
                ),
                Some((value, false)),
            )
        }
    })
}

/// Shows the whole line, so the owner can see whose number it is.
fn show_line(page: &str, words: &str) {
    let words = words.to_ascii_lowercase();
    if let Some(line) = page
        .lines()
        .find(|l| l.to_ascii_lowercase().contains(&words))
    {
        let short = line
            .trim()
            .replace('^', "")
            .chars()
            .take(160)
            .collect::<String>();
        println!("The line on the page: {short}");
    }
}

/// Tells the bot. The bot ignores an exact repeat by itself.
fn tell(job: &Job, source: &str, value: &str, finished: bool) -> Result<String, String> {
    let mut words = vec!["--bot", "tell", &job.bot, source, value];
    if !finished {
        words.push("--draft");
    }
    match botcore(&words)? {
        (true, text) => Ok(text),
        (false, text) => Err(text),
    }
}

fn job(words: &[String]) -> Result<(Job, String), String> {
    let (bot, page, words, last, unit) = match words {
        [bot, page, words, last] => (bot, page, words, last, None),
        [bot, page, words, last, unit] => (bot, page, words, last, Some(unit)),
        _ => {
            return Err(format!(
                "Parts after the command · {}. Check the bot's name and the page\naddress. Put the words before the number in quotes, then add the word\nfor a final number.\n\n{HELP}",
                words.len()
            ));
        }
    };
    if bot.is_empty() || bot.contains(['/', '.']) || bot.starts_with('-') {
        return Err(format!(
            "The name {bot} won't work.\nUse letters, digits, dots, dashes or underscores."
        ));
    }
    address(page)?;
    for (what, text) in [
        ("words before the number", words),
        ("word for a final number", last),
    ] {
        if text.trim().is_empty() || text.contains(['\n', '\r']) {
            return Err(format!(
                "The {what} must fit on one line. Fill it in without any line breaks."
            ));
        }
    }
    let (source, own) = rule(bot)?;
    let unit = match unit.map(|u| u.trim()) {
        None => own,
        Some("") => return Err("The unit can't be empty. Write - if the page gives none.".into()),
        Some("-") if own == "-" => own,
        Some("-") => format!("-{own}"),
        Some(page) if own == "-" => page.to_owned(),
        Some(page) if alike(&own, page) => own,
        Some(page) => {
            return Err(format!(
                "Your bot counts {own}. The page uses {page}.\nread-page can't convert units. Make a bot that counts {page}."
            ));
        }
    };
    Ok((
        Job {
            bot: bot.clone(),
            page: page.clone(),
            words: words.trim().into(),
            last: last.trim().into(),
            unit,
            old: String::new(),
            read: 0,
        },
        source,
    ))
}

/// What the timer runs. A page that was read within the hour waits its turn.
/// It counts the bots that got no report. A window also keeps the bots whose last
/// tries found no network.
fn every(files: &Files, mut window: Option<&mut Vec<String>>) -> Result<usize, String> {
    let mut bad = 0;
    for mut job in files.jobs()? {
        if recent(job.read) {
            if window.is_none() {
                println!(
                    "{} was read less than an hour ago. Skipping it until the next check.",
                    job.bot
                );
            }
            continue;
        }
        // Another bot may have read this page within the hour. Then its copy does.
        let Look { at, offline, got } = files.read(&job.page)?;
        let (mut read, mut next) = (at, String::new());
        if let Some(tries) = &mut window {
            let before = tries.iter().filter(|bot| **bot == job.bot).count();
            if offline && before < TRIES {
                let more = TRIES - before;
                let s = if more == 1 { "" } else { "s" };
                next = format!(" It tries again in five minutes. {more} more attempt{s} left.");
                read = at.saturating_sub(HOUR - SOON);
                tries.push(job.bot.clone());
            } else {
                if offline {
                    next = " It tries again in an hour.".into();
                }
                tries.retain(|bot| *bot != job.bot);
            }
        }
        // Stopped or started again while the page was being read.
        if !files.change(&mut job, |job| job.read = read)? {
            continue;
        }
        let done = got.and_then(|page| {
            let (saw, number) = look(&job, &page)?;
            println!("{}: {saw}", job.bot);
            if !job.old.is_empty() {
                if number == Some((job.old.clone(), true)) {
                    println!(
                        "Nothing was sent. The page already showed {} when you started.\nread-page is waiting for the next number.",
                        job.old
                    );
                    return Ok(());
                }
                if !files.change(&mut job, |job| job.old.clear())? {
                    return Ok(());
                }
            }
            let Some((value, finished)) = number else {
                return Ok(());
            };
            let (source, _) = rule(&job.bot)?;
            tell(&job, &source, &value, finished).map(|text| println!("{text}"))
        });
        if let Err(why) = done {
            println!("{}: nothing was sent. {why}{next}", job.bot);
            bad += 1;
        }
    }
    Ok(bad)
}

/// The page for a person at the keyboard, who's told when it's a copy.
fn first_look(files: &Files, page: &str) -> Result<(u64, String), String> {
    let now = clock();
    let Look { at, got, .. } = files.read(page)?;
    if at < now {
        println!(
            "read-page uses a copy from {} ago.\nIt reads each page at most once an hour.",
            match (now - at).div_ceil(60) {
                1 => "a minute".into(),
                more => format!("{more} minutes"),
            }
        );
    }
    Ok((at, got?))
}

fn start(files: &Files, words: &[String]) -> Result<(), String> {
    let timer = timer();
    if timer && files.ours() == Some(false) {
        return Err(format!(
            "The timer can run one program. There's already one at {}.\nMove that program before starting read-page.",
            files.feed().display()
        ));
    }
    let (mut job, source) = job(words)?;
    let (at, page) = first_look(files, &job.page)?;
    show_line(&page, &job.words);
    let (saw, number) = look(&job, &page)?;
    println!("{saw}");
    match number {
        Some((value, true)) => {
            println!(
                "\nNothing was sent. The number was already final when you started.\nIt could be an older report. If {value} is the number you want, run\n{} --bot tell {} {source} {value}\nOtherwise, wait. Your bot will get the next final number.\n",
                typed("botcore"),
                job.bot
            );
            job.old = value;
        }
        Some((value, false)) => println!("\n{}\n", tell(&job, &source, &value, false)?),
        None => println!("Nothing was sent."),
    }
    job.read = at;
    {
        let _changing = files.changing();
        files.save(&job)?;
    }
    let (bot, botcore, me) = (&job.bot, typed("botcore"), typed(NAME));
    if timer {
        files.save_feed()?;
        println!(
            "The timer reads the page every hour while this computer is awake.\nSee the answer\n{botcore} --bot check {bot}\nStop reading\n{me} stop {bot}"
        );
        return Ok(());
    }
    let window = files.window()?;
    println!(
        "{}\nOpen another window in the same folder.\nSee the answer\n{botcore} --bot check {bot}\nStop reading\n{me} stop {bot}\nResume after closing the reading window\n{me} watch\n",
        if window.is_some() { STAYS } else { OTHER }
    );
    window.map_or(Ok(()), |window| watch(files, &window))
}

/// In the older Windows console, a click in the window holds up whatever is
/// printed next until someone presses Esc. Then no page would be read. So that's
/// off while this window is the timer.
#[cfg(windows)]
mod clicks {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleMode(console: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(console: *mut c_void, mode: u32) -> i32;
    }
    const QUICK_EDIT: u32 = 0x40;
    const EXTENDED_FLAGS: u32 = 0x80;
    /// The window's own way, put back at the end.
    pub struct Off(u32);
    impl Off {
        pub fn new() -> Option<Self> {
            let console = std::io::stdin().as_raw_handle();
            let mut mode = 0;
            // SAFETY: the handle is this program's own and `mode` outlives the call.
            // Input that isn't a console is refused.
            if unsafe { GetConsoleMode(console, &mut mode) } == 0 {
                return None;
            }
            // SAFETY: as above. The call takes no memory of ours.
            unsafe { SetConsoleMode(console, mode & !QUICK_EDIT | EXTENDED_FLAGS) };
            Some(Self(mode))
        }
    }
    impl Drop for Off {
        fn drop(&mut self) {
            // SAFETY: as above.
            unsafe { SetConsoleMode(std::io::stdin().as_raw_handle(), self.0 | EXTENDED_FLAGS) };
        }
    }
}

/// The timer on the owner's own computer: this window, until no page is left.
/// It goes by the clock, so a computer that was asleep catches up when it wakes.
fn watch(files: &Files, _window: &fs::File) -> Result<(), String> {
    #[cfg(windows)]
    let _clicks = clicks::Off::new();
    let pause = env::var("READ_PAGE_LOOKS_EVERY").ok();
    let pause = pause.and_then(|ms| ms.parse().ok()).unwrap_or(20_000);
    let (mut stuck, mut tries) = (0, vec![]);
    loop {
        let jobs = files.jobs()?;
        if jobs.is_empty() {
            println!("There are no more pages to read. read-page has stopped.");
            return Ok(());
        }
        if !recent(stuck)
            && jobs.iter().any(|job| !recent(job.read))
            && let Err(why) = every(files, Some(&mut tries))
        {
            // It couldn't write down that it read a page. Don't ask again at once.
            println!("{why} It tries again in an hour.");
            stuck = clock();
        }
        thread::sleep(Duration::from_millis(pause));
    }
}

fn stop(files: &Files, bot: &str) -> Result<(), String> {
    if !files.jobs()?.iter().any(|j| j.bot == bot) {
        return Err(format!(
            "No page is set for {bot}. See which pages are active with {} list.",
            typed(NAME)
        ));
    }
    {
        let _changing = files.changing();
        fs::remove_file(files.at(bot)).map_err(|why| why.to_string())?;
    }
    if files.jobs()?.is_empty() && files.ours() == Some(true) {
        fs::remove_file(files.feed()).map_err(|why| why.to_string())?;
    }
    println!("Stopped reading for {bot}. Your bot and its answers are saved.");
    Ok(())
}

fn run(words: &[String]) -> Result<(), String> {
    let files = Files::new()?;
    match (
        words.first().map(String::as_str),
        words.get(1..).unwrap_or(&[]),
    ) {
        (Some("try"), rest) => {
            let (job, _) = job(rest)?;
            let page = first_look(&files, &job.page)?.1;
            show_line(&page, &job.words);
            println!(
                "{}\nNothing was sent. If that's the right line, change try to start\nto read the page every hour.",
                look(&job, &page)?.0
            );
            Ok(())
        }
        (Some("start"), rest) => start(&files, rest),
        (Some("stop"), [bot]) => stop(&files, bot),
        (Some("every"), []) => match every(&files, None)? {
            0 => Ok(()),
            bad => Err(format!("Bots that got no report this time · {bad}")),
        },
        (Some("watch"), []) if timer() => {
            println!("This computer's timer reads every hour. There's no window to keep open.");
            Ok(())
        }
        (Some("watch"), []) => match files.jobs()?.is_empty() {
            true => Err(format!(
                "No pages are active. To start reading a page, use {} start.",
                typed(NAME)
            )),
            false => match files.window()? {
                Some(window) => {
                    println!("{STAYS}");
                    watch(&files, &window)
                }
                None => {
                    println!("{OTHER}");
                    Ok(())
                }
            },
        },
        (Some("list"), []) => {
            let jobs = files.jobs()?;
            if jobs.is_empty() {
                println!("No pages are active.");
            }
            for j in jobs {
                println!("{}: {} after “{}”", j.bot, j.page, j.words);
            }
            Ok(())
        }
        (None | Some("help" | "--help" | "-h"), _) => {
            println!("{HELP}");
            Ok(())
        }
        _ => Err(HELP.into()),
    }
}

fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            println!("{why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(page: &str, words: &str, last: &str, unit: &str) -> Result<Found, String> {
        find(&plain(page), words, last, unit)
    }
    fn number_is(page: &str, unit: &str) -> Option<(String, bool)> {
        match seen(page, "Friday snowfall:", "final", unit) {
            Ok(Found::Number {
                value, finished, ..
            }) => Some((value, finished)),
            _ => None,
        }
    }
    fn yes(value: &str) -> Option<(String, bool)> {
        Some((value.into(), true))
    }
    fn early(value: &str) -> Option<(String, bool)> {
        Some((value.into(), false))
    }

    #[test]
    fn it_reads_the_number_beside_the_words() {
        for page in [
            "Friday snowfall: 6.5 inches (final)",
            "<p>Friday <b>snowfall</b>: 6.5&nbsp;inches (Final).</p>",
            "<tr><td>Friday snowfall:</td><td>6.5 inches</td><td>Final</td></tr>",
            "<p>Friday\n  snowfall: 6.5 inches, final</p>",
            "<span>Friday snowfall</span>: 6.<i>5</i> inches (final)",
            "<p>January 8<sup>th</sup>, Friday snowfall: 6.5 inches (final)</p>",
            "<script>var a='Friday snowfall: 1 inches (final)'</script>Friday snowfall: 6.5 inches (final)",
            "<!-- Friday snowfall: 1 inches (final) --><p>Friday snowfall: 6.5 inches (final, measured 7 AM)</p>",
            "<p>Friday snowfall: <del>1 inches (final)</del> <s class=x>2 inches (final)</s> <span>6.5 inches (final)</span></p>",
            "<p>Friday snowfall: 6.5 inches (final)</p><p>Saturday isn't final. It's not in yet.</p>",
        ] {
            assert_eq!(number_is(page, "inches"), yes("6.5"), "{page}");
        }
        assert_eq!(
            number_is("Friday snowfall: 1 inch (final)", "inches"),
            yes("1")
        );
        assert_eq!(
            number_is("Friday snowfall: 1,204 mm (final)", "mm"),
            yes("1204")
        );
        assert_eq!(number_is("Friday snowfall: -5 °F (final)", "F"), yes("-5"));
        assert_eq!(
            number_is("Friday snowfall: 55% (final)", "percent"),
            yes("55")
        );
        assert_eq!(
            number_is("Friday snowfall: $3.06 (final)", "dollars"),
            yes("3.06")
        );
    }

    #[test]
    fn the_unit_has_to_be_the_bots_own() {
        for (page, unit) in [
            ("6 in (final)", "inches"),
            ("6 in. (final)", "inches"),
            ("6&quot; (final)", "inches"),
            ("6 inches (final)", "in"),
            ("6 boxes (final)", "box"),
            ("6 °F (final)", "F"),
            ("6 degrees Fahrenheit (final)", "F"),
            ("6 percent (final)", "percent"),
            ("6 million viewers (final)", "million-viewers"),
            ("6 km/h (final)", "kph"),
        ] {
            let page = format!("<p>Friday snowfall: {page}</p>");
            assert_eq!(number_is(&page, unit), yes("6"), "{page} {unit}");
        }
        for (page, unit) in [
            ("6 cm (final)", "inches"),
            ("6 °C (final)", "F"),
            ("6° (final)", "F"),
            ("6 viewers (final)", "million-viewers"),
            ("6 m (final)", "minutes"),
            ("6 ft 5 in (final)", "feet"),
            ("6 hours 20 minutes (final)", "hours"),
            // The owner said the page gives no unit, and it does.
            ("6 cm (final)", "-inches"),
            ("6% (final)", "-inches"),
        ] {
            let page = format!("<p>Friday snowfall: {page}</p>");
            let found = seen(&page, "Friday snowfall:", "final", unit);
            assert!(found.is_err(), "{page} {unit}: {found:?}");
        }
        assert_eq!(number_is("Friday snowfall: 6 (final)", "-inches"), yes("6"));
        assert_eq!(
            number_is("Friday snowfall: 6 in (final)", "-inches"),
            yes("6")
        );
        assert_eq!(number_is("Friday snowfall: 6° (final)", "-F"), yes("6"));
        for page in ["$6 million (final)", "$6/gallon (final)"] {
            let found = seen(
                &format!("Friday snowfall: {page}"),
                "Friday snowfall:",
                "final",
                "dollars",
            );
            assert!(found.is_err(), "{page}: {found:?}");
        }
        assert_eq!(
            unit_in("at least 8 million-viewers"),
            Some("million-viewers".into())
        );
        assert_eq!(unit_in("between 1000 and 2000 mm"), Some("mm".into()));
        assert_eq!(unit_in("between 40 and 45"), Some("-".into()));
        assert_eq!(unit_in("less than 50 PM2.5"), Some("PM2.5".into()));
    }

    #[test]
    fn what_a_reader_cant_see_doesnt_count() {
        for hidden in [
            "<span hidden>(final)</span>",
            "<span class=\"a > b\" HIDDEN=''>(final)</span>",
            "<span aria-hidden=\"true\">(final)</span>",
            "<span style=\"color:red; display : none\">(final)</span>",
            "<b style='visibility:hidden'><b>(</b>final)</b>",
            "<sup>*</sup> final",
            "* final",
            "† (final)",
            "<sup>1</sup> final",
            "(final)*",
            "(final)<sup>1</sup>",
            "(final) ‡",
            "(final), revised to 7 inches",
        ] {
            let page = format!("<div>Friday snowfall: 6 inches {hidden}</div><p>* Estimated</p>");
            assert_ne!(number_is(&page, "inches"), yes("6"), "{page}");
        }
        for page in [
            "<p>Friday snowfall: <span hidden>1 inches (final)</span><i hidden><i>2</i></i>6 inches <img hidden src=a>(final)</p>",
            "<p aria-hidden=false>Friday snowfall: 6 inches <img hidden src=b/>(final)</p>",
        ] {
            assert_eq!(number_is(page, "inches"), yes("6"), "{page}");
        }
    }

    #[test]
    fn a_mark_makes_a_number_early_and_isnt_called_a_unit() {
        let page = "<p>Friday snowfall: 6 inches<sup>*</sup> final</p>";
        let Ok(Found::Number { finished, next, .. }) =
            seen(page, "Friday snowfall:", "final", "inches")
        else {
            panic!("{page}");
        };
        assert_eq!((finished, next.as_str()), (false, "* final"));
    }

    #[test]
    fn without_a_finished_word_a_number_in_doubt_is_early() {
        for (after, finished) in [
            ("6 inches", true),
            ("6 inches at the airport", true),
            ("6 inches so far", false),
            ("6 inches through 5 PM", false),
            ("6 inches thru Friday", false),
            ("6 inches since midnight", false),
            ("6 inches until 5 PM", false),
            ("6 inches (to date)", false),
            ("6 inches as of 5 PM", false),
            ("6 inches and counting", false),
            ("6 inches</p><p>Through 5 PM", false),
            ("6 inches</p><p>Preliminary", false),
            ("6 inches</p><p>Saturday snowfall: 2 inches so far", true),
            ("6 inches to 8 inches", false),
            ("6 inches or more", false),
            ("6 inches, est. or more", false),
            ("6 in. to 8 in.", false),
            (
                "6 inches of snow on Friday? Try this or write your own.",
                true,
            ),
            ("6 inches. Snow and ice closed two roads.", true),
            ("6 inches. The count may change.", false),
            ("6 inches (preliminary)", false),
            ("6 inches expected", false),
            ("6 inches*", false),
            ("6 inches<sup>a</sup>", false),
            ("6 inches<sup>2</sup>", false),
            ("6.<sup>5</sup> inches", false),
        ] {
            let page = format!("<p>Friday snowfall: {after}</p>");
            let found = seen(&page, "Friday snowfall:", "-", "inches");
            match found {
                Ok(Found::Number { finished: f, .. }) => assert_eq!(f, finished, "{page}"),
                _ => assert!(!finished, "{page}: {found:?}"),
            }
        }
        // The same words before the number.
        for (line, words) in [
            ("Snowfall so far: 6 inches", "Snowfall so far:"),
            (
                "Through 5 PM, Friday snowfall: 6 inches",
                "Friday snowfall:",
            ),
        ] {
            let found = seen(line, words, "-", "inches");
            let early = matches!(
                found,
                Ok(Found::Number {
                    finished: false,
                    ..
                })
            );
            assert!(early, "{line}: {found:?}");
        }
    }

    #[test]
    fn a_number_the_page_doesnt_mark_finished_is_early() {
        for page in [
            "Friday snowfall: 4.5 inches (preliminary)",
            "Friday snowfall: 4.5 inches",
            "Friday snowfall: 4.5 inches (not final)",
            "Friday snowfall: 4.5 inches. Final total on Sunday.",
            "Friday snowfall: 4.5 inches, final total on Sunday",
            "Friday snowfall: 4.5 inches (finalizing)",
            "<p>Friday snowfall: 4.5 inches</p><h2>Final</h2>",
            "Friday snowfall: 4.5 inches\nFinal",
            "<li>Friday snowfall: 4.5 inches (preliminary)</li><li>Saturday snowfall: 3 inches (final)</li>",
            "Friday snowfall: 4.5 inches (final, subject to revision)",
            "Friday snowfall: 4.5 inches (final). Not checked yet.",
            "<p>Friday snowfall: 4.5 inches (final)</p><p>Subject to revision.</p>",
            "Friday snowfall: 4.5 inches¹ (final)",
        ] {
            assert_eq!(number_is(page, "inches"), early("4.5"), "{page}");
        }
        let found = seen(
            "Friday snowfall: 912 boxes",
            "Friday snowfall:",
            "-",
            "boxes",
        );
        assert!(
            matches!(found, Ok(Found::Number { finished: true, .. })),
            "{found:?}"
        );
    }

    #[test]
    fn no_number_yet_is_not_zero() {
        for page in [
            "Friday snowfall: not measured yet",
            "Friday snowfall:",
            "<p>Friday snowfall:</p><p>Saturday snowfall: 3 inches (final)</p>",
            "Friday snowfall: T inches (final)",
            "Friday snowfall: 1.2.3 inches (final)",
            "Friday snowfall: 12,3 inches (final)",
        ] {
            let found = seen(page, "Friday snowfall:", "final", "inches");
            assert!(matches!(found, Ok(Found::None { .. })), "{page}: {found:?}");
        }
    }

    #[test]
    fn anything_it_cant_be_sure_of_is_refused_with_a_reason() {
        for (page, unit, why) in [
            (
                "Saturday snowfall: 6 inches (final)",
                "inches",
                "couldn't find “Friday snowfall:”",
            ),
            (
                "Friday snowfall: 6 inches. Friday snowfall: 7 inches",
                "inches",
                "2 times",
            ),
            (
                "Friday snowfall: 6 cm (final)",
                "inches",
                "Your bot counts inches",
            ),
            (
                "Friday snowfall: 4-6 inches (final)",
                "inches",
                "“-6 inches (final)”",
            ),
            (
                "Friday snowfall: 6 1/2 inches (final)",
                "inches",
                "“ 1/2 inches".trim_start(),
            ),
            ("Friday snowfall: 6. 5 (final)", "-", "may be incomplete"),
            ("Friday snowfall: 6-7 (final)", "-", "may be incomplete"),
            (
                "Friday snowfall: <span>6</span><span>5 hours ago</span>",
                "-",
                "may be incomplete",
            ),
            ("Friday snowfall: 6 1/2 (final)", "-", "may be incomplete"),
        ] {
            let got = seen(page, "Friday snowfall:", "final", unit);
            assert!(
                got.as_ref()
                    .is_err_and(|e| e.contains(why.trim_start_matches("“ "))),
                "{page}: {got:?}"
            );
        }
        assert!(seen("Station 12: 6 inches", "Station 1", "final", "inches").is_err());
        assert!(seen("Version 1.103.0", "Version 1.", "-", "-").is_err());
        assert!(seen("BlackFriday: 6 inches", "Friday:", "final", "inches").is_err());
    }

    #[test]
    fn it_stays_out_of_pages_robots_txt_closes() {
        let robots = "User-agent: *\nDisallow: /private\nAllow: /private/open\nDisallow: /*.csv$\nDisallow: /search?\n\nUser-agent: other\nDisallow: /\n";
        for (path, open) in [
            ("/snow", true),
            ("/private/x", false),
            ("/private/open/x", true),
            ("/a/b.csv", false),
            ("/a/b.csv?x", true),
            ("/search?q=1", false),
        ] {
            assert_eq!(allowed(robots, path), open, "{path}");
        }
        // A byte-order mark, and another way to write the same path.
        assert!(!allowed("\u{feff}User-agent: *\nDisallow: /\n", "/x"));
        for (rule, path) in [
            ("/p%61ge", "/page"),
            ("/page", "/p%61ge"),
            ("/caf%c3%a9", "/café"),
            ("/café", "/caf%C3%A9"),
        ] {
            assert!(
                !allowed(&format!("User-agent: *\nDisallow: {rule}\n"), path),
                "{rule} {path}"
            );
        }
        assert!(allowed("User-agent: *\nDisallow: /a%2Fb\n", "/a/b"));
        assert!(allowed("", "/x") && allowed("User-agent: *\nDisallow:\n", "/x"));
        assert!(!allowed("User-agent: *\nDisallow: /\n", "/x"));
        // Rules that name this program are the only ones it follows.
        let named =
            "User-agent: *\nDisallow: /\n\nUser-agent: a\nUser-agent: Read-Page/2\nDisallow: /x\n";
        assert!(allowed(named, "/snow") && !allowed(named, "/x"));
    }

    #[test]
    fn it_opens_public_addresses_only() {
        assert_eq!(
            address("https://a.example/snow?x=1#top").unwrap(),
            ("https://a.example".into(), "/snow?x=1".into())
        );
        assert_eq!(address("http://a.example").unwrap().1, "/");
        for bad in [
            "file:///etc/passwd",
            "a.example/snow",
            "https://me:pass@a.example/",
            "https:///x",
            "https://a.example/a b",
        ] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }
}
