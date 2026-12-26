//! The browser page (browser-bot) and the program answer the same lines in
//! the same words. Both compile the same rule and wording files, and this
//! test hands both the same bots and compares everything a person is shown.
#![cfg(target_os = "linux")]
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

#[path = "../browser-bot/src/lib.rs"]
mod page;

/// Someone's home folder, with their bots stopped and removed at the end.
struct Home(PathBuf);
impl Home {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("bc-page-{}-{name}", std::process::id()));
        fs::create_dir(&home).unwrap();
        Self(home)
    }
    /// What the program prints after `--bot`, and whether it accepted it.
    fn types(&self, words: &[String]) -> (String, bool) {
        let out = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("HOME", &self.0)
            .arg("--bot")
            .args(words)
            .output()
            .unwrap();
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        (said, out.status.success())
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.types(&["stop".into(), "my-bot".into()]);
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn words(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_owned).collect()
}
/// What a person sees, without the saved answer's number, which is a time.
fn shown(text: &str) -> String {
    text.lines()
        .filter(|l| !l.starts_with("Saved answer "))
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned()
}
fn ask(rule: &[String], reports: &[Vec<String>]) -> Result<Value, String> {
    told(rule, reports).map_err(|told| told.0)
}
/// The same, typing the last report now. When it refuses, the numbers it gives
/// a line for: the one on its button, or each way to read what was typed.
fn told(rule: &[String], reports: &[Vec<String>]) -> Result<Value, (String, Vec<String>)> {
    let new = reports.len().saturating_sub(1);
    page::answer(
        &json!({"schema":"bc.bot.web/1","name":"my-bot","rule":rule,"reports":reports,"new":new}),
    )
    .map_err(|told| {
        (
            told.text,
            told.send.into_iter().chain(told.either).collect(),
        )
    })
}

/// The one difference between the program and the page, on purpose: only a
/// terminal drops a $, so only the program asks about one (src/guides/shell.rs).
/// This takes off that paragraph when it's word for word one of `asks`, and
/// says whether it did. Everything else still has to match.
fn without_dollar_note(said: &str, asks: &[&str]) -> (String, bool) {
    let last = said.trim_end().rsplit_once("\n\n").filter(|(_, last)| {
        let last = last.split_whitespace().collect::<Vec<_>>().join(" ");
        asks.contains(&&*last)
    });
    match last {
        Some((rest, _)) => (rest.to_owned(), true),
        None => (said.to_owned(), false),
    }
}
/// The other difference: where the page has a button that sends a number, or a
/// box to type it in, the program gives the line to type. This takes the lines
/// off, and returns what each sends.
fn without_line(said: &str) -> (String, Vec<String>) {
    let leads = [
        "send it",
        "send that",
        "send the first",
        "make that",
        "make the first",
    ]
    .map(|what| format!("\nTo {what}, type this line."));
    let Some(at) = leads.iter().find_map(|lead| said.find(lead)) else {
        return (said.to_owned(), vec![]);
    };
    let sends = said[at..].lines().filter_map(|line| {
        let line = line.strip_prefix("./botcore --bot tell my-bot ")?;
        let line = line.split(" --").next()?;
        Some(line.split_once(' ')?.1.to_owned())
    });
    (said[..at].to_owned(), sends.collect())
}
const DROPPED: &str = "the terminal removed it along with the start of the number.";

/// Gives one bot to both, a report at a time, and compares every screen. Each
/// answer comes back with a $ after it when the program asked about one, and a
/// $ comes first when it asked as the bot was made.
fn same(home: &Home, rule: &str, reports: &[&str]) -> Vec<String> {
    let rule = words(rule);
    let (said, made) = home.types(&[words("new my-bot"), rule.clone()].concat());
    let first = match ask(&rule, &[]) {
        Ok(first) => first,
        Err(why) => {
            // The program gives the line for each way to write a time of day.
            let (said, _) = without_line(&said);
            assert_eq!((said.trim_end(), made), (&*why, false), "{rule:?}");
            return vec![];
        }
    };
    assert!(made, "{rule:?}\n{said}");
    let another = "make a bot with another name. Use the full number without the $.";
    let (said, dollar) = without_dollar_note(
        &said,
        &[
            &format!(
                "Check the number in this rule. If you typed a $, {DROPPED} If the number is wrong, {another}"
            ),
            &format!(
                "The number in this rule is 0. If you typed a $ in the rule, {DROPPED} If 0 is wrong, {another}"
            ),
        ],
    );
    assert!(!said.contains('$'), "{rule:?}\n{said}");
    assert_eq!(said.lines().nth(1), first["question"].as_str(), "{rule:?}");
    // Whatever it says to check once it's made, such as 45 for 4.5, comes after
    // where it's saved, and both say it alike.
    let check = said.trim_end().split_once("\nSaved in\n").unwrap().1;
    let check = check.split_once("\n\n").map(|(_, check)| check);
    let page = first["note"].as_str().or(first["misread"].as_str());
    assert_eq!(check, page, "{rule:?}");
    let mut given: Vec<Vec<String>> = vec![];
    let mut verdicts = vec!["$".to_owned(); usize::from(dollar)];
    for report in reports {
        let next = [given.clone(), vec![words(report)]].concat();
        let (said, took) = home.types(&[words("tell my-bot"), words(report)].concat());
        let (said, line) = without_line(&said);
        let there = match told(&rule, &next) {
            Ok(there) => there,
            Err((why, send)) => {
                assert_eq!((said.trim_end(), took), (&*why, false), "{rule:?} {next:?}");
                assert_eq!(line, send, "{rule:?} {next:?}");
                continue;
            }
        };
        assert!(took, "{rule:?} {next:?}\n{said}");
        let step = there["steps"].as_array().unwrap().last().unwrap().clone();
        // A report that's kept has no line when it replaced another.
        if !next.last().unwrap().contains(&"--replaces".to_owned()) {
            let button = step["send"].as_str().map(str::to_owned);
            let either = button.is_none() && line.len() == 2;
            assert!(
                either || line == Vec::from_iter(button),
                "{rule:?} {next:?}\n{line:?}"
            );
        }
        let (who, id) = (step["who"].as_str().unwrap(), &step["id"]);
        let value = step["value"].to_string();
        let (said, dollar) = without_dollar_note(
            &said,
            &[&format!(
                "Your bot read {}. If you typed a $, {DROPPED} To correct it, send the full number without the $. ./botcore --bot tell my-bot {who} NUMBER --replaces {}",
                value.trim_matches('"'),
                id.as_str().unwrap_or_default()
            )],
        );
        assert_eq!(
            shown(&said),
            shown(step["message"].as_str().unwrap()),
            "{rule:?} {next:?}"
        );
        let answer = match step["repeat"] == true {
            true => "again",
            false => step["verdict"].as_str().unwrap(),
        };
        verdicts.push(format!("{answer}{}", if dollar { "$" } else { "" }));
        given = next;
        // The page keeps each name and number as the reply gives it. Those
        // words, typed again, are the same bot.
        let kept = |v: &Value| match v {
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        // As the page types it: more-than 40 and at-most 45, or between them.
        let r = |k: &str| kept(&there["rule"][k]);
        let (first, second) = match r("comparison").split_once(' ') {
            Some((first, second)) => (first.to_owned(), second.to_owned()),
            None => (r("comparison"), String::new()),
        };
        let and = if r("to").is_empty() { "" } else { "and" }.to_owned();
        let rule_kept = [
            r("source"),
            r("event"),
            r("measure"),
            first,
            r("target"),
            and,
            second,
            r("to"),
            r("unit"),
        ]
        .into_iter()
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>();
        let steps = there["steps"].as_array().unwrap();
        let reports_kept = given
            .iter()
            .zip(steps)
            .map(|(typed, step)| {
                let mut words = typed.clone();
                words[0] = kept(&step["who"]);
                words[1] = kept(&step["value"]);
                if words.get(2).is_some_and(|w| !w.starts_with("--")) {
                    match step["unit"].as_str() {
                        Some(unit) => words[2] = unit.to_owned(),
                        None => drop(words.remove(2)),
                    }
                }
                words
            })
            .collect::<Vec<_>>();
        if steps.iter().all(|s| s["repeat"] != true) {
            let again = ask(&rule_kept, &reports_kept).unwrap();
            assert_eq!(again, there);
        }
    }
    verdicts
}

#[test]
fn the_questions_people_brought_get_the_same_answers() {
    for (name, rule, reports, verdicts) in [
        (
            "snow",
            "TownOffice MapleHollow-Friday snowfall at-least 5 inches",
            &[
                "NeighborBlog 8",
                "TownOffice 6",
                "TownOffice 4",
                "TownOffice 4 --replaces TownOffice-1",
            ][..],
            "WAIT YES REVIEW NO",
        ),
        (
            "club",
            "LibraryOffice Summer-Club sign-ups more-than 200 kids",
            &["Parent 220", "libraryoffice 200", "LibraryOffice 201 Kids"],
            "WAIT NO REVIEW",
        ),
        (
            "cans",
            "SchoolOffice Food-Drive donations exactly 300 cans",
            &["Poster 310", "SchoolOffice 300"],
            "WAIT YES",
        ),
        (
            "river",
            "RiverOffice Monday river-stage at least 75 tenths of a foot",
            &[
                "Neighbor 80",
                "RiverOffice 76 --draft",
                "RiverOffice 7.6 --draft",
                "RiverOffice 74 feet",
                "RiverOffice 74",
                "RiverOffice 7.4",
            ],
            "WAIT WAIT WAIT NO",
        ),
        (
            "price",
            "BoxOffice Saturday price at-most 40",
            &["BoxOffice 40", "BoxOffice 41", "boxoffice 40 price"],
            "$ YES$ REVIEW again",
        ),
        (
            "gross",
            "Studio Weekend box-office at-least 50 million",
            &["Blog 60", "Studio 8.4", "Studio 98.4 --replaces Studio-1"],
            "$ WAIT NO$ YES",
        ),
        (
            "homes",
            "Agency March home-sales at-least 4.1 million",
            &["Agency 3.9", "Agency 0.9 --replaces Agency-1"],
            "NO NO",
        ),
        // Set aside with what to do next, in a unit neither of them knows.
        (
            "usd",
            "Shop Friday price at-most 40 dollars",
            &["Shop 38 USD", "Shop 38"],
            "$ WAIT YES$",
        ),
        (
            "no-unit",
            "Shop Friday thing at-most 40",
            &["Shop 38 dollars", "Shop 38"],
            "WAIT YES",
        ),
        // Two things to check: which way is below, and then the $.
        (
            "oil",
            "Exchange Monday price at-most -5 dollars",
            &[
                "Exchange 45",
                "Exchange +45",
                "Exchange -37.63 --replaces Exchange-1",
            ],
            "$ NO YES",
        ),
        (
            "cold",
            "Station Night low less-than -3 degrees",
            // The second minus sign is the one web pages use.
            &["Station -3", "Station −4 --replaces Station-1"],
            "NO YES",
        ),
        // Names as people write them. Quotes, marks and accents go, in a rule
        // and in a report, so the two still match.
        (
            "names",
            "Treasurer,-Mrs.-O'Brien Kid’s/bake-sale raised at-least 1500 $",
            &[
                "Principal(Mr.-Lee) 1600",
                "treasurer-mrs.-obrien 1400 dollars",
                "Treasurer,-Mrs.-O’Brien 1550 $ --replaces Treasurer,-Mrs.-O'Brien-1",
            ],
            "WAIT NO$ YES",
        ),
        (
            "accents",
            "Oficina-del-Clima Pueblo-Sol-miércoles lluvia at-least 20 milímetros",
            &["Peña 25", "oficina-del-clima 18 milimetros"],
            "WAIT NO",
        ),
        // Everything a person kept, pasted twice, then a number that went back.
        (
            "twice",
            "TownOffice Friday snowfall at-least 5 inches",
            &[
                "Blog 8",
                "TownOffice 4",
                "TownOffice 6 --replaces TownOffice-1",
                "Blog 8",
                "TownOffice 4",
                "TownOffice 6 --replaces TownOffice-1",
                "TownOffice 4 --replaces TownOffice-2",
            ],
            "WAIT NO YES again again again NO",
        ),
        // Numbers as they were said, with a decimal or without one.
        (
            "goals",
            "League Saturday goals more-than 5.5 goals",
            &[
                "League 6",
                "League 6.0",
                "League 5.5 --replaces League-1",
                "League 5 goals --replaces League-2",
                "Blog 60",
            ],
            "YES again NO NO NO",
        ),
        (
            "points",
            "League Sunday points less-than 220.5",
            &[
                "League 220",
                "League 221 --replaces League-1",
                "League 220.49 points --replaces League-2",
            ],
            "YES NO YES",
        ),
        (
            "part",
            "Station Friday high more-than 40.5 and at-most 45 degrees",
            &[
                "Station 40.5",
                "Station 41 --replaces Station-1",
                "Station 45 --replaces Station-2",
                "Station 45.1 --replaces Station-3",
            ],
            "NO YES YES NO",
        ),
        // From before 5.5 could be typed. Its 7 goals stays out, as it did.
        (
            "older",
            "League Saturday goals more-than 55 tenths-of-goals",
            &[
                "League 60",
                "League 6.0",
                "League 7 goals",
                "Blog 7",
                "League 54 --replaces League-1",
                "League 5.4 --replaces League-1",
            ],
            "YES YES YES NO",
        ),
        // The lead's case: 43 may be 4.3 inches here and in the program, or 43.
        (
            "inch",
            "TownOffice Friday snowfall at-least 45 tenths-of-an-inch",
            &[
                "TownOffice 43",
                "TownOffice 4.3",
                "TownOffice 43.0 --replaces TownOffice-1",
                "TownOffice 6 inches",
                "TownOffice 4.4 inches --replaces TownOffice-2",
                "TownOffice 46 tenths-of-an-inch --replaces TownOffice-4",
            ],
            "NO YES YES NO YES",
        ),
        (
            "bare",
            "League Saturday goals more-than 55 tenths",
            &[
                "League 7 goals",
                "League 60",
                "League 6.0",
                "League 7 GOALS",
            ],
            "WAIT YES YES",
        ),
        // Two ends in one bot. Both count.
        (
            "between",
            "Station Friday high between 40 and 45 degrees",
            &[
                "Blog 43",
                "Station 40",
                "Station 45 --replaces Station-1",
                "Station 46 --replaces Station-2",
                "Station 39 --replaces Station-3",
                "Station 42 --replaces Station-4",
                "Station 44",
            ],
            "WAIT YES YES NO NO YES REVIEW",
        ),
        (
            "range",
            "Station Friday low between -10--5",
            &["Station -10", "Station -11 --replaces Station-1"],
            "YES NO",
        ),
        // Only a final that disagrees comes with a line to settle it, and the
        // line keeps the unit that was typed.
        (
            "settle",
            "TownOffice Friday snowfall at-least 5 inches",
            &[
                "TownOffice 4",
                "TownOffice 6 Inches",
                "TownOffice 7 cm",
                "TownOffice 7 --draft",
                "Blog 7",
                "TownOffice 6 --replaces TownOffice-1",
            ],
            "NO REVIEW REVIEW REVIEW REVIEW YES",
        ),
    ] {
        let home = Home::new(name);
        assert_eq!(same(&home, rule, reports).join(" "), verdicts, "{name}");
    }
}

/// The page's button sends a number in one press. It's there only for the same
/// amount in the bot's unit, or the person's own number tidied. Everything else
/// is a question the words ask, and it has no button.
/// A number typed now that can be read two ways gets a question before it's
/// recorded, so nobody reads a YES and stops there. A bot that already had it
/// opens with the answer it gave before, and the question beside it.
#[test]
fn an_odd_size_gets_a_question() {
    let reply = |rule: &[String], report: &str, new: usize| {
        let typed = report.split_once(' ').unwrap();
        let q = json!({"schema":"bc.bot.web/1","name":"my-bot","rule":rule,
            "reports":[[typed.0, typed.1]],"new":new});
        page::request(q.to_string().as_bytes())
    };
    for (rule, report, asks, had) in [
        (
            "viewers at-least 9 million-viewers",
            "Me 8400000",
            "send 8.4. If 8400000 million viewers is right, send 8400000 million viewers.",
            "YES",
        ),
        // Both sizes say yes, and the wrong one would still be on record.
        (
            "viewers at-least 9 million-viewers",
            "Me 9800000",
            "send 9.8. If 9800000 million viewers is right, send 9800000 million viewers.",
            "YES",
        ),
        (
            "viewers at-least 9 million-viewers",
            "Me 9400",
            "far from the number in your rule. Check the report, then send the number in million viewers. If 9400 million viewers is right, send 9400 million viewers.",
            "YES",
        ),
        (
            "share at-least 60 percent",
            "Me 0.61",
            "that's 61 percent, so send 61. If 0.61 percent is right, send 0.61 percent.",
            "NO",
        ),
        (
            "share at-least 0.6",
            "Me 59",
            "that's 0.59, so send 0.59. If 59 share is right, send 59 share.",
            "YES",
        ),
        (
            "viewers at-least 9",
            "Me 8400000",
            "If you meant 9000000, make a new bot with 9000000. If the rule is right, send 8400000.0 viewers.",
            "YES",
        ),
        // Its unit doesn't say whether the rule lost its million.
        (
            "viewers at-least 9",
            "Me 8400000 viewers",
            "If the rule is right, send 8400000.0 viewers.",
            "YES",
        ),
        (
            "viewers at-least 9 m",
            "Me 8400000",
            "If you meant 9000000,",
            "YES",
        ),
        (
            "viewers at-least 9 mil",
            "Me 8400000",
            "that's 8.4 mil",
            "YES",
        ),
        (
            "tickets at-least 45",
            "Me 44000",
            "If you meant 45000,",
            "YES",
        ),
        ("eggs at-least 3 dozen", "Me 33", "that's 2.75 dozen", "YES"),
        (
            "low at-most -5 F",
            "Me 7 F",
            "send -7. If 7 F is right, send +7 F.",
            "NO",
        ),
        (
            "wait at-most 4.5 hours",
            "Me 4.45 hours",
            "send 4.75. If 4.45 hours is right, send 4.450 hours.",
            "YES",
        ),
        (
            "snow at-least 45 tenths-of-an-inch",
            "Me 6",
            "If the report said 6, send 6.0. If it said 0.6, send 0.6.",
            "NO",
        ),
        // Nothing odd about these.
        ("share at-least 60 percent", "Me 61", "", ""),
        ("share at-least 5 percent", "Me 0.6", "", ""),
        ("share at-least 0.6", "Me 0.59", "", ""),
        ("viewers at-least 9", "Me 12", "", ""),
        ("eggs at-least 3 dozen", "Me 5", "", ""),
        ("jump at-least 8 m", "Me 8.4", "", ""),
        // 98.498 is close to the rule, and 98498 isn't.
        (
            "viewers between 98.4 and 147.6 million-viewers",
            "Me 98.498",
            "",
            "",
        ),
        // Each of these says the number is right as it is.
        (
            "viewers at-least 9 million-viewers",
            "Me 8400000 million viewers",
            "",
            "",
        ),
        ("viewers at-least 9", "Me 8400000.0 viewers", "", ""),
        ("low at-most -5 F", "Me +7", "", ""),
        ("wait at-most 4.5 hours", "Me 4.450 hours", "", ""),
        // 4.45 hours and 4:45 are both over 4.
        ("wait at-most 4 hours", "Me 4.45", "", ""),
    ] {
        let rule = words(&format!("Me Friday {rule}"));
        let said = reply(&rule, report, 0);
        if asks.is_empty() {
            let step = &said["result"]["steps"][0];
            let note = step["message"].as_str().unwrap_or("If ");
            assert!(!note.contains("If "), "{rule:?} {report}: {said:#}");
            assert!(step["asks"].is_null(), "{rule:?} {report}: {said:#}");
            continue;
        }
        let note = said["message"].as_str().unwrap_or_default();
        let note = note.replace('\n', " ");
        assert!(note.contains(asks), "{rule:?} {report}: {said:#}");
        assert!(note.starts_with("Nothing was recorded. "), "{note}");
        assert_eq!((&said["asks"], &said["send"]), (&json!(true), &Value::Null));
        // The same report in a bot that was saved before it asked first.
        let kept = reply(&rule, report, 1);
        let step = &kept["result"]["steps"][0];
        assert_eq!(step["verdict"], had, "{rule:?} {report}: {kept:#}");
        let beside = step["asks"].as_str().unwrap();
        assert!(step["message"].as_str().unwrap().ends_with(beside));
        // Told again, it's the one the bot has.
        let twice = json!({"schema":"bc.bot.web/1","name":"my-bot","rule":rule,
            "reports":[words(report), words(report)],"new":1});
        let twice = page::request(twice.to_string().as_bytes());
        assert_eq!(twice["result"]["steps"][1]["repeat"], true, "{twice:#}");
    }
    // With commas or without, the words are the same.
    let rule = words("Me Friday viewers at-least 9 million-viewers");
    let [bare, commas] = ["Me 8400000", "Me 8,400,000"].map(|n| reply(&rule, n, 0));
    assert_eq!(bare, commas);
}

/// The page writes each report as the person typed it, in what it keeps, its
/// copied lines and its links. A number they were asked about and confirmed has
/// to come back that way, or the program would ask again and record nothing.
#[test]
fn a_confirmed_number_is_kept_the_way_it_was_confirmed() {
    for (rule, bare, sure) in [
        ("share at-least 0.4", "38", "38 share"),
        ("viewers at-least 9000000", "8.4", "8.4 viewers"),
        ("viewers at-least 9", "8400000", "8400000.0 viewers"),
        ("viewers at-least 9 million", "8400000", "8400000 million"),
        ("low at-most -10 F", "12", "+12 F"),
        ("wait less-than 4.4 hours", "4.3", "4.300 hours"),
        ("share at-least 60 percent", "0.62", "0.62 percent"),
        ("wait at-most 3 days", "72", "72 days"),
    ] {
        let rule = words(&format!("Me Friday {rule}"));
        let (_, ways) = told(&rule, &[words(&format!("Me {bare}"))]).unwrap_err();
        assert!(ways.iter().any(|way| way == sure), "{rule:?}: {ways:?}");
        let said = ask(&rule, &[words(&format!("Me {sure}"))]).unwrap();
        let step = &said["steps"][0];
        assert!(step["asks"].is_null(), "{step:#}");
        let kept = [&step["who"], &step["value"], &step["unit"]];
        let kept = kept.iter().filter_map(|w| w.as_str().map(str::to_owned));
        let kept = kept.collect::<Vec<_>>();
        // Typed as new, it's taken and nothing is asked.
        let again = ask(&rule, &[kept.clone()]).unwrap_or_else(|e| panic!("{kept:?}: {e}"));
        assert!(again["steps"][0]["asks"].is_null(), "{again:#}");
        assert_eq!(again["steps"][0]["verdict"], step["verdict"]);
    }
    // A number nobody asked about stays bare.
    let said = ask(
        &words("Me Friday share at-least 0.4"),
        &[words("Me 0.38 share")],
    )
    .unwrap();
    assert!(said["steps"][0]["unit"].is_null(), "{said:#}");
}

/// When only one reading of a comma is anywhere near the rule, it comes first.
#[test]
fn the_likely_reading_of_a_comma_comes_first() {
    for (rule, report, first) in [
        (
            "rain at-least 4.5 inches",
            "4,512",
            "Nothing was recorded. If that comma is a decimal point, send 4.512. ",
        ),
        (
            "rain at-least 5 inches",
            "4,512",
            "Nothing was recorded. If that comma is a decimal point, send 4.512. ",
        ),
        (
            "fee at-least 1.5 dollars",
            "1,500",
            "Nothing was recorded. If that comma is a decimal point, send 1.5. ",
        ),
        (
            "fee at-least 1500 dollars",
            "1,500",
            "Nothing was recorded. Bot Core needs just the number here. Write 1500 instead of 1,500.",
        ),
        (
            "tickets at-least 60",
            "4,512",
            "Nothing was recorded. Bot Core needs just the number here. Write 4512 instead of 4,512.",
        ),
    ] {
        let rule = words(&format!("Me Friday {rule}"));
        let said = ask(&rule, &[words(&format!("Me {report}"))]).unwrap_err();
        let said = said.replace('\n', " ");
        assert!(said.starts_with(first), "{rule:?} {report}: {said}");
    }
}

#[test]
fn a_button_needs_a_certain_number() {
    for (rule, report, send) in [
        // The same amount in another size.
        ("high less-than 30 C", "Me 84 F", "28.89"),
        ("high less-than 30 C", "Me 84F", "28.89"),
        ("snow at-least 5 inches", "Me 13 cm", "5.12"),
        ("finish less-than 7800 seconds", "Me 2:09:41", "7781"),
        (
            "gross at-least 10 million-dollars",
            "Me 8400000 dollars",
            "8.4",
        ),
        // The unit has the measure's name, and the bot still counts millions.
        (
            "viewers at-least 9 million-viewers",
            "Me 8400000 viewers",
            "8.4",
        ),
        ("viewers at-least 9 million", "Me 8400000 viewers", "8.4"),
        ("tickets at-least 9 million", "Me 8400000 tickets", "8.4"),
        (
            "viewers at-least 9 million-viewers",
            "Me 8,412,000 viewers",
            "8.412",
        ),
        ("snow at-least 5 cm", "Me 5_1/2 inches", "13.97"),
        // Two size words are multiplied. A report of 45000 is 0.45 of these.
        (
            "viewers at-least 9 hundred-thousand",
            "Me 45000 viewers",
            "0.45",
        ),
        (
            "viewers at-least 9 million",
            "Me 84 hundred-thousand",
            "8.4",
        ),
        ("viewers at-least 9 mil", "Me 8400000 viewers", "8.4"),
        ("people at-least 12 lakh", "Me 1.1 million", "11"),
        ("eggs at-least 36 eggs", "Me 3 dozen", "36"),
        ("eggs at-least 3 dozen", "Me 30 eggs", "2.5"),
        ("gdp at-least 2 trillion-dollars", "Me $1.9T", "1.9"),
        (
            "oil at-least 5 million-barrels-per-day",
            "Me 4800000 barrels-per-day",
            "4.8",
        ),
        ("wheat at-least 5 tonnes", "Me 4800 kg", "4.8"),
        ("water at-least 5 liters", "Me 4800 ml", "4.8"),
        ("fuel at-most 5 gallons", "Me 4 gal", "4"),
        ("land at-least 500 sq-ft", "Me 480 square-feet", "480"),
        ("fare at-most 5 pounds", "Me £4", "4"),
        ("length at-least 900 cm", "Me 12_345 mm", "1234.5"),
        // The person's own number, tidied.
        ("gross at-least 10 million-dollars", "Me $8.4M", "8.4"),
        ("raised more-than 12000 dollars", "Me $12.4K", "12400"),
        ("raised more-than 12000 dollars", "Me $12,400", "12400"),
        ("votes at-least 4440 votes", "Me 4,512", "4512"),
        (
            "gross at-least 10 million-dollars",
            "Me 8.4M dollars",
            "8.4",
        ),
        ("views at-least 1000000 views", "Me 999K", "999000"),
        ("yes-votes at-least 6 votes", "Me 6 for", "6"),
        // The same thing? Only the person knows.
        (
            "viewers at-least 9 million-viewers",
            "Me 8400000 people",
            "",
        ),
        ("gross at-least 10 million-dollars", "Me 8400000 USD", ""),
        ("gross at-least 9 thousand-dollars", "Me 8400 USD", ""),
        ("gross at-least 10 million-dollars", "Me 8400000 euros", ""),
        ("gross at-least 10 million-dollars", "Me 8400000 cents", ""),
        ("gross at-least 10 million-dollars", "Me 8.4 billion", ""),
        ("gross at-least 100000000", "Me $98.4M", ""),
        ("tickets at-least 50 percent", "Me 200 tickets", ""),
        ("score more-than 40 points", "Me 27-20", ""),
        // As people write it, and as the bot counts it. The first says NO to
        // 9 million, and the second YES.
        ("viewers at-least 9 million-viewers", "Me 8,400,000", ""),
        ("viewers at-least 9 million", "Me 8.400.000", ""),
        ("jobs at-least 150 thousand-jobs", "Me 227,000", ""),
        ("viewers at-least 9 million-viewers", "Me 9,400", ""),
        ("views at-least 9000000 views", "Me 9,4", ""),
        // It fell 6.2%, or it rose.
        ("change at-most -5 percent", "Me 6.2%", ""),
        // $9.5 million, or $9.5. 5 meters, or 5 miles.
        ("gross at-least 9 million-dollars", "Me $9.5", ""),
        ("gross at-least 9 million-dollars", "Me 9.5 dollars", ""),
        ("distance at-least 5 km", "Me 5 m", ""),
        // Two amounts, not 8 of a billion.
        (
            "viewers at-least 5 billion",
            "Me 8 million-400-thousand",
            "",
        ),
        (
            "viewers at-least 9 million",
            "Me 8 million-400-thousand",
            "",
        ),
        // One of every thousand, and one of every million.
        (
            "deaths at-least 5 deaths-per-million",
            "Me 0.2 deaths-per-thousand",
            "",
        ),
        // A gallon depends on the country.
        ("water at-least 5 liters", "Me 5 gallons", ""),
        ("wheat at-least 5 tonnes", "Me 5 tons", ""),
        // A £ is never a weight, and "bags" doesn't say which pounds.
        ("weight at-most 5 pounds", "Me £4", ""),
        ("bags at-most 5 pounds", "Me £4", ""),
        ("price at-most 5 pounds", "Me 4 lb", ""),
        // Million what?
        ("gross at-least 10 million-dollars", "Me 8.4 million", ""),
        ("gross at-least 10 million-dollars", "Me 8.4M", ""),
        (
            "gross at-least 10 million-dollars",
            "Me 8.4 million-usd",
            "",
        ),
        (
            "gross at-least 10 million-dollars",
            "Me 8.4 million-euros",
            "",
        ),
        ("gross at-least 10 million-dollars", "Me €8.4M", ""),
        ("gross at-least 10 million", "Me 8.4 million-dollars", ""),
        // The unit typed after it, as a terminal gives it.
        ("gross at-least 10 million-dollars", "Me 8.4M euros", ""),
        ("gross at-least 10000000 dollars", "Me 8.4M cad", ""),
        ("views at-least 1000000 views", "Me 999K likes", ""),
        ("votes at-least 4440 votes", "Me 4,512 people", ""),
        ("snow at-least 2000 mm", "Me 2,125 cm", ""),
        ("raised more-than 12000 dollars", "Me 12.4K", ""),
        ("raised more-than 12000 dollars", "Me 12400 usd", ""),
        // A comma that can be a decimal point.
        ("growth at-least 2 percent", "Me 2,125", ""),
        ("price at-least 1.5 euros", "Me €1,459", ""),
        ("distance at-least 1000 km", "Me 1,250", ""),
        // Not surely what the rule counts.
        ("rain at-least 5 inches", "Me 6 inches-of-snow", ""),
        ("total-votes at-least 6 votes", "Me 6 for", ""),
        ("views at-least 1000000 views", "Me 999K-likes", ""),
        // It read the number, and asks if that's what the report said.
        ("people at-least 1200 people", "Me 1.350", ""),
        ("wait at-most 3 days", "Me 72", ""),
        ("high at-least 30 C", "Me 84", ""),
        ("snow at-least 45 tenths-of-an-inch", "Me 6", ""),
        ("rain at-least 1 days", "Me T", ""),
        ("rain at-least 0.5 inches", "Me T", ""),
        // Another source can't count, whatever its unit.
        ("high less-than 30 C", "Blog 84 F", ""),
    ] {
        let rule = words(&format!("Me Friday {rule}"));
        // 5_1/2 is typed with its space.
        let typed = words(report).into_iter().map(|w| w.replace('_', " "));
        let typed = typed.collect::<Vec<_>>();
        let raw = json!({"schema":"bc.bot.web/1","name":"my-bot","rule":rule,"reports":[typed]});
        let reply = page::request(raw.to_string().as_bytes());
        let one = match reply["ok"] == true {
            true => &reply["result"]["steps"][0],
            false => &reply,
        };
        assert_eq!(
            one["send"].as_str().unwrap_or_default(),
            send,
            "{rule:?} {report}\n{reply:#}"
        );
        // What it sends is taken, counts, and asks nothing more.
        if !send.is_empty() {
            let there = ask(&rule, &[words(&format!("Me {send}"))]).unwrap();
            let step = &there["steps"][0];
            assert_ne!(step["verdict"], "WAIT", "{rule:?} {send}");
            assert!(step["send"].is_null(), "{rule:?} {send}\n{step:#}");
        }
    }
}

#[test]
fn both_refuse_the_same_lines() {
    let home = Home::new("refuse");
    for rule in [
        "TownOffice Friday",
        "TownOffice Friday snow about 5",
        "TownOffice Friday snow at-least 4,5",
        "TownOffice Friday snow at-least 0.123456789",
        "TownOffice Friday snow at-least 4.5 tenths-of-an-inch",
        "TownOffice Friday snow at-most $40",
        "TownOffice Friday snow at-least 1,200",
        "東京 Friday snow at-least 5",
        "TownOffice ??? snow at-least 5",
        "ESPN+ Friday snow at-least 5",
        "TownOffice Friday snow between 45 and 40",
        "TownOffice Friday snow between 40 and 40",
        "TownOffice Friday snow between 40",
        "TownOffice Friday snow between 40 inches",
        "TownOffice Friday snow between 6 and 4.5",
        "TownOffice Friday snow at-least 40 and-at-most-45-inches",
        "NWS* Friday snow at-least 5",
        "TownOffice Friday snow at-least 41F",
        "TownOffice Friday snow at-least 5k",
        "TownOffice Friday snow at-least .5in",
        "TownOffice Friday snow at-least −10.5F",
    ] {
        same(&home, rule, &[]);
        assert!(!home.0.join("botcore-bots/my-bot").exists(), "{rule}");
    }
    let verdicts = same(
        &home,
        "TownOffice Friday snow at-least 5 inches",
        &[
            "TownOffice",
            "TownOffice six",
            "TownOffice 4.5in",
            "TownOffice 0.12345678",
            "TownOffice 1,2",
            "TownOffice $40",
            "TownOffice 6in",
            "TownOffice 6feet",
            "TownOffice+ 6",
            "TownOffice* 6",
            "TownOffice? 6",
            "TownOffice 6 ???",
            "TownOffice 6 --replaces",
            "TownOffice 6 --replaces TownOffice-9",
            "東京 6",
            "TownOffice 3 --draft",
            "TownOffice 6inches",
            "TownOffice 7 --replaces TownOffice-1",
            "Blog 7 --replaces TownOffice-2",
            "TownOffice 7 cm --replaces TownOffice-2",
            "TownOffice 7 --draft --replaces TownOffice-2",
            "TownOffice 7 --replaces TownOffice-2",
            "TownOffice 8 --replaces TownOffice-2",
        ],
    );
    assert_eq!(verdicts, ["WAIT", "YES", "YES"]);
}

/// The page's box holds "1:15 PM ET" as one word, and a link "1:15-PM-ET". All
/// three ways to give one are asked about in the same words, and none is kept.
#[test]
fn a_time_of_day_is_asked_about_wherever_its_typed() {
    let forms = |typed: &str| {
        let boxed = vec![typed.to_owned()];
        [words(typed), boxed, vec![typed.replace(' ', "-")]]
    };
    let about = words("City Show start-time");
    for (typed, said, ways) in [
        ("1:15 PM", "1:15 PM is a time of day", &["795"][..]),
        ("1:15 PM ET", "This leaves out ET.", &["795"]),
        ("10:30AM EST", "This leaves out EST.", &["630"]),
        ("1:15 p", "Bot Core can't read 1:15 p as a time.", &[]),
        (
            "1:15 in the afternoon",
            "Bot Core can't read 1:15 in the afternoon as a time.",
            &[],
        ),
        (
            "1:15 o'clock",
            "Bot Core can't read 1:15 o'clock as a time.",
            &[],
        ),
        ("1:60 PM", "Bot Core can't read 1:60 PM as a time.", &[]),
        ("0 PM", "Bot Core can't read 0 PM as a time.", &[]),
        ("12 AM", "Which midnight was it?", &["1440", "0"]),
        ("12:00 AM", "Which midnight was it?", &["1440", "0"]),
        ("12 midnight", "Which midnight was it?", &["1440", "0"]),
        ("12 noon", "12 PM is a time of day", &["720"]),
        ("noon ET", "This leaves out ET.", &["720"]),
        ("9 o'clock", "Bot Core can't read 9 o'clock as a time.", &[]),
        (
            "9 at night",
            "Bot Core can't read 9 at night as a time.",
            &[],
        ),
        ("5:59 AM", "For the next day, send 1799.", &["359", "1799"]),
    ] {
        let rule = "City Show start-time less-than 630 minutes";
        let line = format!("City {typed}");
        assert_eq!(
            same(&Home::new("clock"), rule, &[&line]),
            [""; 0],
            "{typed}"
        );
        for report in forms(typed) {
            let report = [words("City"), report].concat();
            let (text, sends) = told(&words(rule), std::slice::from_ref(&report)).unwrap_err();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(
                text.starts_with("Nothing was recorded. "),
                "{report:?} {text}"
            );
            assert!(text.contains(said), "{report:?} {text}");
            assert_eq!(sends, ways, "{report:?} {text}");
        }
    }
    for (comparison, typed, said) in [
        (
            "less-than",
            "1:15 PM ET",
            "Write 795 minutes. Use the same unit for every report. This leaves out ET.",
        ),
        (
            "less-than",
            "1:15 p",
            "Bot Core can't read 1:15 p as a time.",
        ),
        (
            "at-most",
            "1:60 PM",
            "Bot Core can't read 1:60 PM as a time.",
        ),
        (
            "less-than",
            "noon ET",
            "12 PM is 720 minutes after midnight. Write 720 minutes. Use the same unit for every report. This leaves out ET.",
        ),
        (
            "at-most",
            "12 AM",
            "Which midnight do you mean? The day ends 1440 minutes after midnight. It starts at 0. Write the number you mean in minutes.",
        ),
        (
            "less-than",
            "12:30 AM",
            "12:30 AM is 30 minutes after midnight. If your rule starts the day before, it's 1470.",
        ),
    ] {
        for number in forms(typed) {
            let rule = [about.clone(), words(comparison), number].concat();
            let text = ask(&rule, &[]).unwrap_err();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(text.contains(said), "{rule:?} {text}");
        }
        // The page's two boxes, with the time in one and the rest in the other.
        if let Some((time, rest)) = typed.split_once(' ') {
            let boxes = vec![time.to_owned(), rest.replace(' ', "-")];
            let rule = [about.clone(), words(comparison), boxes].concat();
            let text = ask(&rule, &[]).unwrap_err();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(text.contains(said), "{rule:?} {text}");
        }
        same(
            &Home::new("clock-rule"),
            &format!("City Show start-time {comparison} {typed}"),
            &[],
        );
    }
    for (low, high) in [("9", "11 PM"), ("9:00", "11:30 PM"), ("9 PM", "11")] {
        let rule = [
            about.clone(),
            vec!["between".into(), low.into(), "and".into(), high.into()],
        ];
        let text = ask(&rule.concat(), &[]).unwrap_err();
        assert!(
            one_line(&text).starts_with("Nothing was recorded. Include AM or PM with both times,"),
            "{text}"
        );
    }
    for (low, high) in [("10 PM", "2 AM"), ("10pm", "2am"), ("10-PM", "2-AM")] {
        let rule = [
            about.clone(),
            vec!["between".into(), low.into(), "and".into(), high.into()],
        ];
        let text = ask(&rule.concat(), &[]).unwrap_err();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            text.contains("Write between 1320 and 1560 minutes."),
            "{text}"
        );
    }
    same(
        &Home::new("clock-night"),
        "City Show start-time between 10 PM and 2 AM",
        &[],
    );
}

/// Bots nobody chose by hand, from a fixed seed so a failure repeats.
#[test]
fn eighty_made_up_bots_get_the_same_answers() {
    // Reports answered, repeated and refused, so each kind is really covered.
    let mut all = [0; 3];
    std::thread::scope(|s| {
        let parts = (0..4u64).map(|part| {
            s.spawn(move || {
                let mut tally = [0; 3];
                let mut n = 0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(part + 1);
                let mut roll = |sides: u64| {
                    n ^= n << 13;
                    n ^= n >> 7;
                    n ^= n << 17;
                    n % sides
                };
                for bot in 0..20 {
                    let home = Home::new(&format!("{part}-{bot}"));
                    let word = [
                        "at-least",
                        "exactly",
                        "more-than",
                        "at-most",
                        "less-than",
                        "between",
                    ][roll(6) as usize];
                    let target = roll(9) as i64 - 4;
                    let to = match word {
                        "between" => format!(" and {}", target + 1 + roll(2) as i64),
                        _ => String::new(),
                    };
                    let rule = format!(
                        "Office Day thing {word} {target}{to}{}",
                        ["", " units"][roll(2) as usize]
                    );
                    // Few enough numbers that some reports repeat, and any
                    // earlier ID, so some corrections are refused.
                    let mut reports = vec![];
                    for _ in 0..2 + roll(5) {
                        let value = target + roll(4) as i64 - 2;
                        let old = 1 + roll(3);
                        reports.push(match roll(7) {
                            0 => format!("Blog {value}"),
                            1 => format!("Office {value} --draft"),
                            2 => format!("Office {value} other"),
                            3 | 4 => format!("Office {value} --replaces Office-{old}"),
                            _ => format!("Office {value}"),
                        });
                    }
                    let reports = reports.iter().map(String::as_str).collect::<Vec<_>>();
                    let verdicts = same(&home, &rule, &reports);
                    let again = verdicts.iter().filter(|v| *v == "again").count();
                    tally[0] += verdicts.len() - again;
                    tally[1] += again;
                    tally[2] += reports.len() - verdicts.len();
                }
                tally
            })
        });
        for part in parts.collect::<Vec<_>>() {
            let tally = part.join().unwrap();
            (0..3).for_each(|i| all[i] += tally[i]);
        }
    });
    println!("{all:?} answered, repeated and refused");
    assert!(all[0] > 120 && all[1] > 10 && all[2] > 20, "{all:?}");
}

/// The other half of "the page and the program agree": the WebAssembly in a
/// built page against a native build. Part of the release checks.
#[test]
#[ignore = "release check: needs Node and the wasm32-unknown-unknown target"]
fn the_built_page_answers_byte_for_byte() {
    let page = std::env::temp_dir().join(format!("bc-page-{}.html", std::process::id()));
    let out = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/browser-bot/check.sh"))
        .arg(&page)
        .env_remove("RUSTFLAGS")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.contains("all with the same bytes"),
        "{said}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::remove_file(page).unwrap();
}

/// Sums a person does before they type, and a report in another unit. The page
/// and the front page show the same ones, and the bot agrees with each.
#[test]
fn the_worked_examples_are_true() {
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    // The page's words, without its tags.
    let html = include_str!("../browser-bot/page.html");
    let html: String = html
        .split('<')
        .map(|part| part.split_once('>').map_or(part, |(_, words)| words))
        .collect();
    let html = flat(&html);
    let readme = flat(include_str!("../README.md"));
    for (has, shown) in [
        (
            &html,
            "For 1.5 inches on one day and 3 on the next, send 4.5.",
        ),
        (&readme, "1.5 plus 3 gives `4.5` inches."),
        (&html, "Add 84, 88 and 86, then divide by 3. Type 86."),
        (&readme, "The average of 7.5, 8 and 9 is about `8.17`."),
        (
            &html,
            "From $1,200 to $1,260 is up $60. Divide 60 by 1200 and multiply by 100. Type 5 and use percent.",
        ),
        (&readme, "From $1,200 to $1,260 is `5` in `percent`."),
        (
            &html,
            "at least 5% above $1,200 means at least 1260. More than 5% means more than 1260.",
        ),
        (
            &readme,
            "`at-least 1260 dollars` or, to exclude equality, `more-than 1260 dollars`.",
        ),
        (&html, "Type 36 knots. Press Tell my bot, then Send 41.43."),
        (&readme, "enter `36 knots` and press **Send 41.43**."),
        (&html, "For 31 C and a rule in F, press Send 87.8."),
        (
            &readme,
            "`84 F` gives `28.89` in C. `31 C` gives `87.8` in F.",
        ),
        (&html, "Type 4.2 lb. Press Tell my bot, then Send 1.91."),
        (
            &html,
            "For a span from 11 PM Friday to 3 AM Saturday, use 1380 to 1620. Add 1440 to Saturday’s minutes. At 1:20 AM Saturday, that’s 1520.",
        ),
        (
            &readme,
            "From 11 PM Friday to 3 AM Saturday is `between 1380 and 1620 minutes`. At 1:20 AM Saturday send `1520`.",
        ),
        (
            &html,
            "Multiply the feet by 12, then add the inches. For 21 feet 10 inches, that’s 252 plus 10.",
        ),
        (&readme, "For 21 feet 10 inches send `262` inches."),
        (&html, "Choose more than to beat a high. A tie gives NO."),
        (
            &html,
            "Four hours is 14400 seconds. For 2:09:41, add 7200 seconds for the hours, 540 for the minutes and 41 for the seconds.",
        ),
        (&readme, "Send `14301` for 3:58:21."),
        (&html, "$9,870,000. In millions, that’s 9.87."),
    ] {
        assert!(has.contains(shown), "{shown}");
    }
    // The box for many bots is behind one more button once a bot is open.
    assert!(html.contains("If a bot is open, press Make or bring back another bot."));
    assert!(readme.contains("press **Make or bring back another bot** if a bot is open."));
    let one = |rule: &str, number: &str| {
        let report = vec![words(rule)[0].clone(), number.to_owned()];
        ask(&words(rule), &[report])
    };
    for (rule, number, verdict) in [
        ("Office Storm snowfall at-least 4.5 inches", "4.5", "YES"),
        ("Shop Monday price-rise at-least 5 percent", "5", "YES"),
        ("Shop Monday price-rise more-than 5 percent", "5", "NO"),
        // A rise of exactly 5 percent: the price keeps the question's own words.
        ("Shop Monday price at-least 1260 dollars", "1260", "YES"),
        ("Shop Monday price more-than 1260 dollars", "1260", "NO"),
        ("Station Friday gust at-least 41.43 mph", "41.43", "YES"),
        // 11 PM on the first day to 3 AM on the next, both counted.
        (
            "Utility Friday power-back between 1380 1620 minutes",
            "1380",
            "YES",
        ),
        (
            "Utility Friday power-back between 1380 1620 minutes",
            "1520",
            "YES",
        ),
        (
            "Utility Friday power-back between 1380 1620 minutes",
            "1620",
            "YES",
        ),
        (
            "Utility Friday power-back between 1380 1620 minutes",
            "80",
            "NO",
        ),
        ("Judge Final jump more-than 262 inches", "262", "NO"),
        ("Judge Final jump at-least 262 inches", "262", "YES"),
        (
            "League Jets-at-Bills total-points more-than 44.5 points",
            "51",
            "YES",
        ),
    ] {
        let said = one(rule, number).unwrap();
        assert_eq!(said["steps"][0]["verdict"], verdict, "{rule}");
    }
    let why = flat(&one("Station Friday gust at-least 40 mph", "36 knots").unwrap_err());
    assert!(why.ends_with("Send it again as 41.43."), "{why}");
    let why = flat(&one("Station Friday high at-least 88 F", "31 C").unwrap_err());
    assert!(why.ends_with("Send it again as 87.8."), "{why}");
    // What the page's table of units says to type, and a few more of its sums.
    for (rule, typed, send) in [
        ("City Run time at-least 1 minutes", "4 hours", "240"),
        ("City Run time at-least 1 seconds", "2 h 9 min 41 s", "7781"),
        ("City Run time at-least 1 seconds", "3:58:21", "14301"),
        ("City Show start-time at-least 1 minutes", "10:30 AM", "630"),
        ("City Show start-time at-least 1 minutes", "1:15 PM", "795"),
        ("City Fair raised at-least 9000 dollars", "12.4K", "12400"),
        (
            "City Film gross at-least 90 million-dollars",
            "98.4M",
            "98.4",
        ),
        ("Judge Final jump at-least 200 inches", "21 ft 10 in", "262"),
        ("City Friday high at-least 20 C", "84 F", "28.89"),
        ("City Friday high at-least 80 F", "31 C", "87.8"),
        ("City Friday weight less-than 2 kg", "4.2 lb", "1.91"),
        ("City Friday snow at-least 4 inches", "13 cm", "5.12"),
    ] {
        let why = flat(&one(rule, typed).unwrap_err());
        let gives = |to: &str| why.split(' ').any(|w| w.trim_end_matches(['.', ',']) == to);
        assert!(gives(send), "{typed}: {why}");
    }
    let night = "Utility Friday power-back between 1380 1620 minutes";
    let why = flat(&one(night, "1:20 AM").unwrap_err());
    assert!(why.contains("For the next day, send 1520."), "{why}");
    let jump = "Judge Final jump more-than 262 inches";
    let why = flat(&one(jump, "21 ft 10 in").unwrap_err());
    assert!(
        why.starts_with(
            "Nothing was recorded. This bot counts inches. Write 262 instead of 21 ft 10 in."
        ),
        "{why}"
    );
}

/// The front page names the browser page's own boxes and buttons, and its
/// example gives the answers the front page says it does.
#[test]
fn the_front_page_describes_the_browser_page() {
    let readme = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/front-page/write.sh"))
        .arg("show")
        .output()
        .unwrap();
    let readme = String::from_utf8(readme.stdout).unwrap();
    let html = include_str!("../browser-bot/page.html");
    let part = readme
        .split_once("\n## Use it in your browser\n")
        .unwrap()
        .1;
    let part = part.split_once("\n## ").unwrap().0;
    let shown: Vec<_> = part.split("```text\n").skip(1).collect();
    let part = part.split_whitespace();
    let part = part.collect::<Vec<_>>().join(" ");
    let names: Vec<&str> = part.split("**").skip(1).step_by(2).collect();
    let on_page: Vec<_> = names
        .iter()
        // A few words of the front page's own start each note.
        .filter(|n| !n.ends_with('.') || html.contains(*n))
        // What we ran, not a button.
        .filter(|n| **n != "Tested")
        // This button has the bot's own names in it. The next test makes it.
        .filter(|n| !n.contains(" corrects "))
        .collect();
    assert!(on_page.len() > 10, "{on_page:?}");
    for name in on_page {
        assert!(html.contains(*name), "the page has no {name:?}");
    }
    // The page names the button it gives for 84 F, and both work the number out.
    let heat = words("Airport Sunday high less-than 30 C");
    let sent = vec!["Airport".to_owned(), "84 F".to_owned()];
    let why = ask(&heat, &[sent]).unwrap_err();
    let why = why.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(why.ends_with("Send it again as 28.89."), "{why}");
    assert!(html.contains("then <strong>Send 28.89</strong>."));
    assert!(readme.contains("**Send 28.89**"));
    for value in [
        "Maple Hollow Office",
        "Maple Hollow Friday",
        "snowfall",
        "5",
        "inches",
    ] {
        assert!(part.contains(&format!("| {value} |")), "{value}");
        assert!(html.contains(&format!("\"{value}\"")), "{value}");
    }
    let rule: Vec<String> = [
        "Maple Hollow Office",
        "Maple Hollow Friday",
        "snowfall",
        "at-least",
        "5",
        "inches",
    ]
    .map(str::to_owned)
    .into();
    let report = |who: &str, n: &str| vec![who.to_owned(), n.to_owned()];
    let told = [
        report("Neighbor Blog", "8"),
        report("Maple Hollow Office", "6"),
    ];
    let said = ask(&rule, &told).unwrap();
    let steps = said["steps"].as_array().unwrap();
    assert_eq!((steps.len(), shown.len()), (2, 2));
    // The two answers it shows are the ones the page gives.
    for (step, shown) in steps.iter().zip(shown) {
        let (verdict, why) = shown.split_once('\n').unwrap();
        assert_eq!(step["verdict"], verdict);
        let why = why.split_once("```").unwrap().0;
        let said = step["message"].as_str().unwrap();
        assert!(said.contains(&format!("\n{why}")), "{said}");
    }
    let mut exactly = rule.clone();
    exactly[3] = "exactly".into();
    let said = ask(&exactly, &told).unwrap();
    assert_eq!(said["steps"][1]["verdict"], "NO");
}

/// The page has the front page's own words for an AI chat, and knows every line
/// of the front page's example, so it can leave out one that a chat copied.
/// Whoever changes either on the front page changes page.html as well.
#[test]
fn the_page_has_the_front_pages_recipe_and_example() {
    let source = include_str!("../front-page/source.txt");
    let html = include_str!("../browser-bot/page.html");
    let one = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let recipe = source.split_once("\n> Make me one link ").unwrap().1;
    let recipe = recipe.split_once("\n\n").unwrap().0.replace("\n> ", " ");
    let on_page = html.split_once(">Make me one link ").unwrap().1;
    let on_page = on_page.split_once("</pre>").unwrap().0;
    assert_eq!(one(&on_page.replace("&amp;", "&")), one(&recipe));

    let example = html.split_once("const README = ").unwrap().1;
    let example: Vec<String> = serde_json::from_str(example.split_once(';').unwrap().0).unwrap();
    let help = Home::new("help").types(&["help".into()]).0;
    let text = format!("{source}\n{help}");
    let mut shown: Vec<&str> = vec![];
    for line in text.split("./botcore --bot ").skip(1) {
        let line = line.split(['`', '\n']).next().unwrap();
        let theirs = ["example-bot ", "office-bot ", "airport-bot "]
            .map(|name| ["new ", "tell "].map(|what| format!("{what}{name}")));
        let theirs = theirs.as_flattened();
        if theirs.iter().any(|t| line.starts_with(t.as_str())) && !shown.contains(&line) {
            shown.push(line);
        }
    }
    assert_eq!(shown, example);
}

/// Every link the front page shows for an AI chat to copy makes the bot it
/// says. The page's own script reads a link the same way: a word per slash,
/// with the reports after the rule.
#[test]
fn the_links_on_the_front_page_make_bots() {
    let readme = Command::new(concat!(env!("CARGO_MANIFEST_DIR"), "/front-page/write.sh"))
        .arg("show")
        .output()
        .unwrap();
    let readme = String::from_utf8(readme.stdout).unwrap();
    let mut said = vec![];
    for link in readme
        .split("https://sloppystakes.co/edge/bot-core/try#")
        .skip(1)
    {
        let link = link.split([')', '\n', ' ']).next().unwrap();
        let mut parts = link
            .split('&')
            .map(|part| part.split('/').map(str::to_owned).collect::<Vec<_>>());
        let rule = parts.next().unwrap();
        assert_eq!(rule[0], "new", "{link}");
        let reports: Vec<_> = parts
            .map(|part| {
                assert_eq!(part[0], "tell", "{link}");
                part[1..].to_vec()
            })
            .collect();
        let bot = ask(&rule[1..], &reports).unwrap();
        let last = bot["steps"].as_array().unwrap().last();
        said.push(format!(
            "{} {}",
            last.map_or("-", |s| s["verdict"].as_str().unwrap()),
            bot["question"].as_str().unwrap()
        ));
    }
    let snow = "Maple-Hollow-Office · Maple-Hollow-Friday · snowfall · at least 5 inches";
    assert_eq!(
        said,
        [
            format!("- {snow}"),
            "- Weather-Office · Pine-Harbor-Friday · high-temperature · at least 90 degrees".into(),
            "- League-Final-Sheet · Pine-Harbor-Saturday · goals · more than 2 goals".into(),
            "- Quake-Center · Cedar-Bay-Friday · magnitude · at least 4.5".into(),
            format!("YES {snow}"),
        ]
    );
    // The correction the recipe shows, added to its own link, gives one answer.
    let fixed =
        "&tell/Maple-Hollow-Office/6&tell/Maple-Hollow-Office/4/replaces/Maple-Hollow-Office-1";
    assert!(readme.contains(fixed));
    let reports: Vec<_> = fixed
        .split("&tell/")
        .skip(1)
        .map(|report| words(&report.replace("/replaces", "/--replaces").replace('/', " ")))
        .collect();
    let rule = words("Maple-Hollow-Office Maple-Hollow-Friday snowfall at-least 5 inches");
    let bot = ask(&rule, &reports).unwrap();
    assert_eq!(bot["steps"][1]["verdict"], "NO");
    // Without the correction, the front page names the button for it.
    let both = ["Maple-Hollow-Office 6", "Maple-Hollow-Office 4"].map(words);
    let bot = ask(&rule, &both).unwrap();
    let last = &bot["steps"][1];
    assert_eq!(last["reason"], "conflicting-finals");
    let button = "**Maple-Hollow-Office-2 (4) corrects Maple-Hollow-Office-1 (6)**";
    let one_line = readme.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(one_line.contains(button));
}

/// The page refuses a long link before it reads it, at the same number the
/// rule code does.
/// People paste a whole screen into the page. A line that Bot Core suggested
/// isn't one they typed, and the page knows it only by the words before it.
/// Whoever rewords one of those hints changes HINTS in page.html as well.
#[test]
fn the_page_knows_every_line_the_program_suggests() {
    let html = include_str!("../browser-bot/page.html");
    let hints = html.split_once("const HINTS = ").unwrap().1;
    let hints: Vec<String> = serde_json::from_str(hints.split_once(';').unwrap().0).unwrap();
    let home = Home::new("hints");
    // Bots as an older program kept them: two with half of the rule as a unit,
    // one that counts in tenths, and one that keeps whole numbers only.
    for (name, unit) in [
        ("old-and", "and-at-most-45-F"),
        ("old-or", "or-at-most-10"),
        ("old-tenths", "tenths-of-feet"),
        ("old-whole", "feet"),
        ("old-time", "PM"),
    ] {
        let folder = home.0.join("botcore-bots").join(name);
        fs::create_dir_all(folder.parent().unwrap()).unwrap();
        let file = home.0.join(format!("{name}.json"));
        let rule = json!({"project":name,"unit":unit,"rule":{"source":"A","event":"B",
            "measure":"c","comparison":"at-least","target":if unit == "PM" { 1 } else { 40 }}});
        fs::write(&file, rule.to_string()).unwrap();
        let made = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", &folder)
            .args(["--bot", "start", file.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
    let mut seen = vec![];
    for line in [
        "tell my-bot A 5",
        "list",
        "new my-bot A B",
        "new ../my-bot A B c at-least 5",
        "new my-bot A B c at-least 5 cm",
        "tell my-bot",
        "tell my-bot A",
        "tell my-bot A 5 in 6",
        "tell my-bot A 5in",
        "tell my-bot Z 9",
        "tell my-bot A 6",
        "tell my-bot A 4",
        "tell my-bot A 4",
        "check my-bot",
        "new my-bot A B c at-least 7 cm",
        "tell my-bot A 7",
        "new my-bot A B c at-least 5 cm",
        "tell old-and A 50",
        "check old-and",
        "new old-and A B c at-least 40 and at-most 45 F",
        "tell old-and A 50",
        "stop old-and",
        "tell old-or A 5",
        "check old-or",
        "stop old-or",
        "tell old-tenths A 74",
        "tell old-tenths A 7 feet",
        "tell old-tenths A 7.6",
        "check old-tenths",
        "tell old-whole A 4.5",
        "tell old-whole A 45",
        "new old-whole A B c at-least 4.5 feet",
        "new parts A B c at-least 45 tenths-of-feet",
        "tell parts A 43",
        "new parts A B c at-least 4.5 feet",
        "new plain A B c at-least 4.5 feet",
        "new plain A B c at-least 45 tenths-of-feet",
        "new timed A B c at-most 1 PM",
        "new timed A B c at-most 12 AM",
        "new timed A B c between 10 PM and 2 AM",
        "check old-time",
    ] {
        let (said, _) = home.types(&words(line));
        let mut before = String::new();
        for l in said.lines() {
            let Some(command) = l.strip_prefix("./botcore --bot ") else {
                before = format!("{before} {}", l.trim());
                continue;
            };
            let lead = before.trim().trim_end_matches(['.', ':']).to_lowercase();
            before.clear();
            let command = words(command);
            // NUMBER stands for one the person hasn't given yet.
            // ANOTHER-NAME stands for a name the person chooses.
            let blank = ["NUMBER", "ANOTHER-NAME"].map(str::to_owned);
            if !["new", "tell"].contains(&&*command[0]) || command.iter().any(|w| blank.contains(w))
            {
                continue;
            }
            assert!(
                lead.ends_with("example")
                    || hints.iter().any(|h| lead.ends_with(&h.to_lowercase())),
                "{line}\n{said}"
            );
            seen.push(command.contains(&"--replaces".into()));
        }
    }
    assert!(seen.contains(&true) && seen.contains(&false), "{seen:?}");
}
#[test]
fn the_page_and_its_rule_code_take_the_same_number_of_reports() {
    let html = include_str!("../browser-bot/page.html");
    let most = html.split_once("MOST = ").unwrap().1;
    let most: usize = most.split_once(';').unwrap().0.parse().unwrap();
    let rule = words("A B c at-least 5");
    let reports: Vec<_> = (0..=most).map(|i| words(&format!("Blog-{i} 6"))).collect();
    assert!(ask(&rule, &reports[..most]).is_ok());
    let said = ask(&rule, &reports).unwrap_err();
    assert_eq!(
        said,
        format!(
            "This page takes up to {most} reports per bot. Nothing was changed.\nTry again with fewer reports."
        )
    );
}
