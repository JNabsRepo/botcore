//! A bot by name: no files to write and no folder to set. Every command here
//! is one a beginner can type, and the record underneath is the file form's.
#![cfg(target_os = "linux")]
use serde_json::Value as V;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

/// The same words on one line, wherever the screen wrapped them.
fn one_line(said: &str) -> String {
    said.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// A person with an empty home folder. Their bots stop when the test ends.
struct Person {
    home: PathBuf,
}
/// The words a shell would hand over. One in single quotes keeps its spaces.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::<String>::new();
    let mut open = false;
    for word in line.split(' ') {
        match words.last_mut().filter(|_| open) {
            Some(last) => *last += &format!(" {word}"),
            None => words.push(word.to_owned()),
        }
        let last = words.last_mut().unwrap();
        let quoted = last.starts_with('\'');
        open = quoted && !(last.len() > 1 && last.ends_with('\''));
        if quoted && !open {
            *last = last.trim_matches('\'').to_owned();
        }
    }
    words
}
impl Person {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let home = std::env::temp_dir().join(format!(
            "bc-named-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&home).unwrap();
        Self { home }
    }
    fn command(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_botcore"));
        c.env_clear()
            .env("HOME", &self.home)
            .current_dir(&self.home);
        c
    }
    /// What `./botcore --bot …` prints, and its exit code.
    fn types(&self, line: &str) -> (String, i32) {
        self.runs(self.command().arg("--bot").args(words(line)))
    }
    fn runs(&self, c: &mut Command) -> (String, i32) {
        let o = c.output().unwrap();
        let all = [o.stdout, o.stderr].concat();
        (String::from_utf8(all).unwrap(), o.status.code().unwrap())
    }
    fn sees(&self, line: &str, expected: &str) {
        let (said, code) = self.types(line);
        assert_eq!(code, 0, "{line}\n{said}");
        assert!(said.contains(expected), "{line}\n{said}");
    }
    /// Taken, with these words, wherever the screen wrapped them.
    fn reads(&self, line: &str, expected: &str) {
        let (said, code) = self.types(line);
        assert_eq!(code, 0, "{line}\n{said}");
        assert!(one_line(&said).contains(expected), "{line}\n{said}");
    }
    fn refused(&self, line: &str, expected: &str) {
        let (said, code) = self.types(line);
        assert_eq!(code, 3, "{line}\n{said}");
        assert!(
            one_line(&said).contains(&one_line(expected)),
            "{line}\n{said}"
        );
    }
    /// Asked about before anything is recorded, with these words and a line to
    /// type for each way to read it.
    fn asks_first(&self, line: &str, expected: &str, ways: &[&str]) {
        let (said, code) = self.types(line);
        assert_eq!(code, 3, "{line}\n{said}");
        let all = one_line(&said);
        assert!(all.starts_with("Nothing was recorded. "), "{line}\n{said}");
        assert!(all.contains(expected), "{line}\n{said}");
        let typed = said
            .lines()
            .filter_map(|l| l.strip_prefix("./botcore --bot "));
        assert_eq!(typed.collect::<Vec<_>>(), ways, "{line}\n{said}");
    }

    /// A named bot as an older Bot Core kept it, from the rule in its record.
    fn had(&self, rule: &str) {
        let name = rule.split('"').nth(3).unwrap();
        let folder = self.home.join("botcore-bots").join(name);
        fs::create_dir_all(folder.parent().unwrap()).unwrap();
        let file = self.home.join("rule.json");
        fs::write(&file, rule).unwrap();
        let mut start = self.command();
        start.env("BOTCORE_HOME", &folder);
        let (said, code) = self.runs(start.arg("--bot").arg("start").arg(&file));
        assert_eq!(code, 0, "{said}");
    }
}
impl Drop for Person {
    fn drop(&mut self) {
        if let Ok(bots) = fs::read_dir(self.home.join("botcore-bots")) {
            for bot in bots.flatten() {
                let name = bot.file_name().into_string().unwrap();
                let _ = self.command().args(["--bot", "stop", &name]).output();
            }
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}

/// The first command a reply offers, as `types` takes it.
fn suggested(said: &str) -> Option<&str> {
    said.lines()
        .find_map(|l| l.strip_prefix("./botcore --bot "))
}

const SNOW: &str = "new snow-bot TownOffice MapleHollow-Friday snowfall at-least 5 inches";

#[test]
fn one_line_makes_a_bot_and_one_line_tells_it_a_report() {
    let sam = Person::new();
    sam.sees(
        SNOW,
        "TownOffice · MapleHollow-Friday · snowfall · at least 5 inches",
    );
    sam.sees("tell snow-bot NeighborBlog 8", "WAIT · TownOffice");
    sam.sees("tell snow-bot TownOffice 3 --draft", "TownOffice-1 (draft)");
    sam.sees("tell snow-bot townoffice 6 Inches", "YES · TownOffice");
    sam.sees("record snow-bot", "includes 1 observation and excludes 2.");
    let (said, _) = sam.types("tell snow-bot TownOffice 4");
    assert!(said.contains("REVIEW · TownOffice"), "{said}");
    // The conflict comes with the command that settles it, ready to run.
    let fix = suggested(&said).unwrap();
    assert_eq!(fix, "tell snow-bot TownOffice 4 --replaces TownOffice-2");
    // Someone who comes back to a REVIEW sees what each report says.
    sam.sees(
        "check snow-bot",
        "\n\nTownOffice-2 says 6\nTownOffice-3 says 4\nIf 4 corrects 6, send it again and say so.\n./botcore --bot tell snow-bot TownOffice 4 --replaces TownOffice-2\nIf 6 corrects 4, send it again and say so.\n./botcore --bot tell snow-bot TownOffice 6 --replaces TownOffice-3\n\n",
    );
    sam.refused(
        "tell snow-bot TownOffice NUMBER --replaces ID",
        "Bot Core can't read NUMBER as a number.",
    );
    sam.sees(fix, "NO · TownOffice");
    sam.sees("check snow-bot", "NO · TownOffice");
    sam.sees("record snow-bot", "## Last confirmed answer");
    sam.sees("record snow-bot", "includes 2 observations and excludes 3.");
    sam.sees("list", "snow-bot  Running");
    sam.refused("check", "./botcore --bot check snow-bot");
    sam.sees("stop snow-bot", "./botcore --bot start snow-bot");
    sam.sees("list", "snow-bot  Stopped");
    sam.sees("start snow-bot", "snow-bot is running");
    sam.sees("check snow-bot --json", "\"verdict\":\"NO\"");
}

/// The README's promise about a report someone types.
#[test]
fn a_typed_report_is_saved_as_private_where_only_its_owner_can_read_it() {
    use std::os::unix::fs::PermissionsExt;
    let p = Person::new();
    p.sees(SNOW, "snow-bot");
    p.sees("tell snow-bot TownOffice 6", "YES");
    let bot = p.home.join("botcore-bots/snow-bot");
    let record = fs::read(bot.join("owner.redb")).unwrap();
    let marked = br#""provenance":"owner-private""#;
    assert!(record.windows(marked.len()).any(|w| w == marked));
    let mut left = vec![p.home.join("botcore-bots")];
    while let Some(path) = left.pop() {
        let about = fs::metadata(&path).unwrap();
        let others = about.permissions().mode() & 0o077;
        assert_eq!(others, 0, "{}", path.display());
        if about.is_dir() {
            left.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        }
    }
}

#[test]
fn words_with_spaces_and_plain_comparisons_work() {
    let sam = Person::new();
    let (said, code) = sam.runs(sam.command().args([
        "--bot",
        "new",
        "rain bot",
        "Town Office",
        "Friday",
        "rain",
        "more",
        "than",
        "-3",
        "dollars",
        "a",
        "ton",
    ]));
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("Town-Office · Friday · rain · more than -3 dollars-a-ton"),
        "{said}"
    );
    sam.sees("tell rain-bot Town-Office -3", "NO · Town-Office");
    // Another unit never counts as the rule's.
    sam.sees("tell rain-bot Town-Office 9 inches", "(other unit)");
}

/// People write names with quotes, marks and accents. Bot Core keeps a plain
/// one, and a report still finds its rule however the name is written.
#[test]
fn a_name_can_be_written_the_usual_way() {
    let sam = Person::new();
    let made = [
        "--bot",
        "new",
        "bake-bot",
        "Treasurer, Mrs. O'Brien",
        "Kid’s Bake/Sale",
        "raised",
        "at-least",
        "1500",
        "$",
    ];
    let (said, code) = sam.runs(sam.command().args(made));
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("Treasurer-Mrs.-OBrien · Kids-Bake-Sale · raised · at least 1500 dollars"),
        "{said}"
    );
    sam.sees("tell bake-bot treasurer-mrs.-o’brien 1400", "NO · Treas");
    sam.sees("tell bake-bot Peña 1600 $", "Report Pena-1 received");
    // Both ways to type a letter with a mark.
    for city in ["Montréal", "Montre\u{301}al", "Montreal"] {
        sam.sees(
            &format!("new city-bot {city} Friday snow at-least 5"),
            "Montreal · Friday · snow · at least 5",
        );
    }
}

/// A sign can be the only thing that tells two sources apart, so Bot Core
/// asks for a name it can keep instead of dropping the sign. A rule for ESPN
/// never counts what ESPN+ said.
#[test]
fn another_source_is_never_taken_for_the_trusted_one() {
    let sam = Person::new();
    for (bot, trusted, others) in [
        ("espn-bot", "ESPN", &["ESPN+", "+ESPN", "ESPN+?"][..]),
        ("disney-bot", "Disney", &["Disney+", "Disney±", "Disney^"]),
        (
            "nws-bot",
            "NWS",
            &[
                "NWS*",
                "NWS?",
                "NWS**",
                "NWS!",
                "~NWS",
                "NWS=",
                "NWS#",
                "@NWS",
                "NWS…",
                "NWS™",
                "NWS:",
                "NWS|",
                "NWS%",
                "[NWS]",
                "NWS\\",
                "NWS→",
                "NWS²",
                "NWS\u{200b}*",
            ],
        ),
    ] {
        sam.sees(
            &format!("new {bot} {trusted} Friday snowfall at-least 5 inches"),
            &format!("{trusted} · Friday · snowfall"),
        );
        for other in others {
            sam.refused(
                &format!("tell {bot} {other} 6"),
                &format!("{other} won't work"),
            );
            sam.refused(
                &format!("new other-bot {other} Friday snowfall at-least 5"),
                &format!("{other} won't work"),
            );
        }
        // Names that only look alike are other sources, and never count.
        sam.sees(&format!("tell {bot} {trusted}-Plus 6"), "(other source)");
        sam.sees(
            &format!("tell {bot} {trusted}. 4"),
            &format!("NO · {trusted}"),
        );
    }
    assert!(!sam.home.join("botcore-bots/other-bot").exists());
    // A report never names the event, so its question mark can go.
    sam.sees(
        "new ask-bot TownOffice Will-it-snow-Friday-5:30? snow! at-least 5",
        "TownOffice · Will-it-snow-Friday-5-30 · snow · at least 5",
    );
}

/// One bot answers "between 40 and 45", and both ends count.
#[test]
fn one_bot_checks_a_range_and_counts_both_ends() {
    let sam = Person::new();
    let line = "new range-bot Station Friday high between 40 and 45 degrees";
    sam.sees(line, "Station · Friday · high · between 40 and 45 degrees");
    for (n, (value, verdict)) in [
        (40, "YES"),
        (45, "YES"),
        (39, "NO"),
        (46, "NO"),
        (43, "YES"),
    ]
    .into_iter()
    .enumerate()
    {
        let fix = if n == 0 {
            String::new()
        } else {
            format!(" --replaces Station-{n}")
        };
        let (said, code) = sam.types(&format!("tell range-bot Station {value}{fix}"));
        assert_eq!(code, 0, "{said}");
        assert!(said.contains(&format!("\n{verdict} · Station")), "{said}");
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        let why = format!(
            "For high, Station reported {value} degrees. The rule requires between 40 and 45 degrees. Both 40 and 45 count."
        );
        assert!(said.contains(&why), "{said}");
    }
    // The same bot again, however it's typed.
    for same in [
        "between 40 45",
        "between 40-45",
        "between 40 to 45",
        "between-40-and-45",
        "between 40–45",
    ] {
        sam.sees(
            &format!("new range-bot station Friday high {same} Degrees"),
            "range-bot already has this rule.",
        );
    }
    sam.refused(
        "new range-bot Station Friday high between 40 and 46 degrees",
        "range-bot already has a different rule. Nothing changed.",
    );
    sam.refused(
        "new range-bot Station Friday high at-least 40 degrees",
        "range-bot already has a different rule. Nothing changed.",
    );
    // Below zero, and the assistant's full record.
    sam.sees(
        "new cold-bot Station Friday low between -10 and -5",
        "between -10 and -5",
    );
    sam.sees("tell cold-bot Station -10", "YES · Station");
    sam.sees(
        "record cold-bot",
        "If just one final report matches and it says -10 or -5, the answer is YES.",
    );
    for (typed, said) in [
        ("between 45 and 40", "Write between 40 and 45."),
        ("between -5 and -10", "Write between -10 and -5."),
        ("between 40 and 40", "write exactly 40"),
        ("between 40", "Give both numbers"),
        ("between 40 degrees", "Give both numbers"),
        ("between", "Put the whole rule on one line."),
        ("between 40 and 4.5", "Write between 4.5 and 40."),
        ("between 40F and 45F", "Write 40 instead of 40F"),
        (
            "between forty and 45",
            "Bot Core can't read forty as a number. Try a number like 6 or 5.5.",
        ),
        // Two halves are one range. These don't make one.
        ("at-least 40 and at-least 45", "two ends"),
        ("at-least 40 and exactly 45", "two ends"),
        (
            "at-least 40 F and at-most 45 C",
            "40 is in F and 45 is in C. Write both numbers in F.",
        ),
        ("at-least 40 and at-most 45 and less-than 50", "two ends"),
        (
            "between 40 and 45 degrees exclusive",
            "To leave out the lower end, write more-than 40 and at-most 45 with your own numbers.",
        ),
        // Either half is enough here, so it's the opposite of a range.
        (
            "at-least 40 or at-most 45",
            "For at least 40 or at most 45, make two bots",
        ),
        (
            "at-least 50 or at-most 10 degrees",
            "For at least 50 or at most 10, make two bots",
        ),
        (
            "between 40 and 45 or at-least 60",
            "For between 40 and 45 or at least 60, make two bots",
        ),
        ("between 40 and 45 and at-most 50", "two ends"),
        ("at-least 45 and at-most 40", "Write between 40 and 45."),
        (
            "more-than 40 and less-than 40",
            "No number is more than 40 and less than 40",
        ),
        ("at-least 45.5 and at-most 45", "Write between 45 and 45.5."),
        ("at-least 40 and at-most 45F", "Write 45 instead of 45F"),
        // An older line kept the second half as one long unit.
        (
            "at-least 40 and-at-most-45-degrees",
            "checked only “at least 40”. To check both ends, write between 40 and 45 degrees.",
        ),
        (
            "more-than 40 and-at-most-45-degrees",
            "To check both ends, write more-than 40 and at-most 45 degrees.",
        ),
    ] {
        sam.refused(&format!("new odd-bot Station Friday high {typed}"), said);
    }
    assert!(!sam.home.join("botcore-bots/odd-bot").exists());
    for (i, typed) in [
        "at-least 40 and at-most 45 degrees",
        "at least 40 and at most 45 degrees",
        "at-most 45 and at-least 40 degrees",
        "at-least 40 degrees and at-most 45 degrees",
        "at-least 40 at-most 45 degrees",
        "between 40 and 45 inclusive degrees",
        "between 40 and 45 degrees (inclusive)",
    ]
    .iter()
    .enumerate()
    {
        sam.sees(
            &format!("new range-{i} Station Friday high {typed}"),
            "Station · Friday · high · between 40 and 45 degrees",
        );
    }
    sam.sees(
        "new frost-bot Station Friday low at-least -10 and at-most -5 C",
        "between -10 and -5 C",
    );
    // A comparison or an "and" in a unit's own name is still only a name.
    sam.sees(
        "new freight-bot Depot Friday loads at-least 5 less-than-truckload",
        "at least 5 less-than-truckload",
    );
    sam.sees(
        "new meal-bot Cafe Friday sold at-least 5 fish-and-chips",
        "at least 5 fish-and-chips",
    );
}

/// Before ranges, "at-least 40 and at-most 45 F" made a bot that checked only
/// at least 40. It still answers as it did, and says so every time.
#[test]
fn a_bot_from_an_older_two_ended_line_says_what_it_checks() {
    let sam = Person::new();
    sam.had(
        r#"{"project":"old-bot","unit":"and-at-most-45-F","rule":{"source":"Station",
        "event":"Friday","measure":"high","comparison":"at-least","target":40}}"#,
    );
    let checks = "old-bot checks only “at least 40”. It reads “at most 45” as a unit.";
    let again = "./botcore --bot new old-bot-2 Station Friday high between 40 and 45 F";
    for line in ["tell old-bot Station 50", "check old-bot", "start old-bot"] {
        let (said, code) = sam.types(line);
        assert_eq!(code, 0, "{line}\n{said}");
        assert!(one_line(&said).contains(checks), "{line}\n{said}");
        assert!(said.contains(again), "{line}\n{said}");
    }
    sam.sees("check old-bot", "YES · Station");
    let same = "new old-bot Station Friday high at-least 40 and at-most 45 F";
    sam.refused(same, checks);
    sam.refused(same, again);
    // The older bot has no line of its own any more, only the one it needs.
    sam.refused(
        "tell old-bot Station 50",
        "This report might be for another bot, so",
    );
    sam.refused("tell old-bot Station 50", again);
    // The line it gives makes the bot they meant, and that one has no warning.
    sam.sees(
        again.strip_prefix("./botcore --bot ").unwrap(),
        "between 40 and 45 F",
    );
    let (said, _) = sam.types("tell old-bot-2 Station 50");
    assert!(
        said.contains("NO · Station") && !said.contains("checks only"),
        "{said}"
    );
}

/// On a slow computer another program can hold the bot's mailbox for a moment.
/// The line waits for it, so nobody reads BUSY.
#[cfg(unix)]
#[test]
fn a_busy_moment_is_waited_out() {
    let sam = Person::new();
    let (said, code) = sam.types("new snow-bot A B c at-least 5");
    assert_eq!(code, 0, "{said}");
    let mailbox = fs::File::open(sam.home.join("botcore-bots/snow-bot/requests")).unwrap();
    for line in ["tell snow-bot A 6", "check snow-bot"] {
        mailbox.lock().unwrap();
        thread::scope(|s| {
            s.spawn(|| {
                thread::sleep(std::time::Duration::from_secs(1));
                mailbox.unlock().unwrap();
            });
            let (said, code) = sam.types(line);
            assert_eq!(code, 0, "{said}");
            assert!(said.contains("YES"), "{said}");
        });
    }
}

/// A line pasted twice, or two lines an assistant sends at once. Each waits
/// for the one before it, so nobody meets a bot that's half made.
#[test]
fn commands_sent_at_the_same_moment_take_turns() {
    let sam = Person::new();
    let at_once = |lines: &[&str]| {
        thread::scope(|s| {
            let sent = lines.iter().map(|l| s.spawn(|| sam.types(l)));
            let sent = sent.collect::<Vec<_>>();
            sent.into_iter()
                .map(|one| one.join().unwrap())
                .collect::<Vec<_>>()
        })
    };
    let made = at_once(&["new snow-bot A B c at-least 5"; 4]);
    for (said, code) in &made {
        assert_eq!(*code, 0, "{said}");
    }
    let again = made
        .iter()
        .filter(|(s, _)| s.contains("already has this rule"));
    assert_eq!(again.count(), 3);
    let told = at_once(&[
        "tell snow-bot A 6",
        "tell snow-bot A 7",
        "tell snow-bot Blog 8",
        "check snow-bot",
        "new cold-bot A B c at-most 5",
    ]);
    for (said, code) in &told {
        assert_eq!(*code, 0, "{said}");
    }
    sam.sees("check snow-bot", "3 reports answered");
    // One that never finishes holds the rest up for a while, not for good.
    let held = fs::File::open(sam.home.join("botcore-bots")).unwrap();
    held.lock().unwrap();
    sam.refused(
        "tell snow-bot A 9",
        "Nothing was changed. Wait a few seconds",
    );
    drop(held);
    sam.sees("check snow-bot", "3 reports answered");
}

/// "Write 5" is wrong advice on a centimeter bot told 5 dollars or 5000.
#[test]
fn a_number_in_another_unit_is_never_cut_down_to_the_bare_number() {
    let sam = Person::new();
    sam.sees(
        "new cm-bot TownOffice Friday snowfall at-least 5 cm",
        "at least 5 cm",
    );
    let other = |line: &str, unit: &str| {
        let (said, code) = sam.types(line);
        let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_ne!(code, 0, "{said}");
        assert!(!said.contains("Write "), "{said}");
        assert!(said.starts_with("Nothing was recorded. "), "{said}");
        let want = format!(
            "doesn't match your bot's unit, {unit}. Give the number in {unit} without attaching the unit."
        );
        assert!(said.contains(&want), "{said}");
    };
    for number in ["$5", "5%", "41°F", "1O", "5k", "5lbs", "5mph"] {
        other(&format!("tell cm-bot TownOffice {number}"), "cm");
    }
    sam.sees("check cm-bot", "No answer yet");
    // The bot's own unit, written onto the number, is what it counts.
    for (i, number) in ["6cm", "7CM", "8-cm"].into_iter().enumerate() {
        let again = match i {
            0 => String::new(),
            _ => format!(" --replaces TownOffice-{i}"),
        };
        sam.reads(
            &format!("tell cm-bot TownOffice {number}{again}"),
            &format!("TownOffice reported {} cm.", 6 + i),
        );
    }
    sam.sees(
        "new cold-bot Station Friday low less-than 32.5 degrees",
        "less than 32.5 degrees",
    );
    other("tell cold-bot Station 41F", "degrees");
    sam.sees(
        "new cash-bot BoxOffice Friday price at-most 40 $",
        "at most 40 dollars",
    );
    sam.refused("tell cash-bot BoxOffice $40", "Write 40 instead of $40");
    other("tell cash-bot BoxOffice €40", "dollars");
}

/// People and their assistants guess at commands. The reply names the one that
/// works, and never sends the owner of a named bot off to choose a folder.
#[test]
fn a_guessed_command_gets_the_one_that_works() {
    let sam = Person::new();
    sam.refused("status snow-bot", "There's no status command.");
    sam.sees("new snow-bot A B c at-least 5", "is running");
    for word in ["status", "show", "answer", "run"] {
        let line = format!("{word} snow-bot");
        sam.refused(&line, &format!("There's no {word} command."));
        sam.refused(&line, "run ./botcore --bot check snow-bot");
    }
    sam.refused("snow-bot", "To see the latest answer for snow-bot, run ./botcore --bot check snow-bot See all bot commands ./botcore --bot help");
    sam.refused("snow-bot tell A 6", "./botcore --bot help");
    sam.refused("status other-bot", "./botcore --bot help");
    let (said, _) = sam.types("status snow-bot");
    assert!(!said.contains("folder"), "{said}");
    sam.sees("check snow-bot", "No answer yet");
}

#[test]
fn a_mistake_says_what_to_type_and_changes_nothing() {
    let sam = Person::new();
    sam.refused("check snow-bot", "no bot named snow-bot");
    sam.refused("new", "needs a valid name after new.");
    sam.refused(
        "new ../snow",
        "Bot Core needs a valid name after new. Use letters, digits, dots, dashes or underscores.",
    );
    sam.refused("new snow-bot TownOffice", "Put the whole rule on one line.");
    sam.refused("new snow-bot A B c about 5", "at-least, exactly");
    sam.refused("new snow-bot A B c at-least 4.5in", "Write 4.5 instead");
    sam.refused(
        "new snow-bot A B c at-most $1,200.50",
        "Write 1200.5 instead",
    );
    for (typed, said) in [
        ("4,5", "Write 4.5 instead of 4,5."),
        ("-2,75", "Write -2.75 instead of -2,75."),
        ("4,5F", "Write 4.5 instead of 4,5F."),
        (
            "1,2,3",
            "Bot Core can't read 1,2,3 as a number. Try a number like 6 or 5.5.",
        ),
        (
            ",5",
            "Bot Core can't read ,5 as a number. Try a number like 6 or 5.5.",
        ),
        // 3,125 is a little over 3 in one place and three thousand in another.
        (
            "3,125",
            "Write 3125 instead of 3,125. If that comma is a decimal point, write 3.125.",
        ),
    ] {
        sam.refused(&format!("new snow-bot A B c at-least {typed}"), said);
    }
    sam.refused("new snow-bot A B c at-most $40", "Write 40 instead of $40");
    sam.refused("new snow-bot A B c at-least 1,200", "Write 1200 instead");
    sam.refused(
        "new snow-bot A B c at-least 1.2.3",
        "Try a number like 6 or 5.5.",
    );
    sam.refused("new snow-bot A B c at-least 41F", "Write 41 instead of 41F");
    sam.refused("new snow-bot A B c at-least -40°C", "Write -40 instead");
    sam.refused(
        "new snow-bot A B c at-least 0.123456789",
        "0.123456789 is too long.",
    );
    sam.refused(
        "new snow-bot A B c at-least 12345678901234567",
        "12345678901234567 is too long.",
    );
    // 5k is 5000 to the person who typed it.
    sam.refused(
        "new snow-bot A B c at-least 5k",
        "Write 5000 instead of 5k.",
    );
    sam.refused("new snow-bot 東京 B c at-least 5", "東京 won't work");
    sam.refused("new snow-bot A ? c at-least 5", "for the event");
    assert!(!sam.home.join("botcore-bots/snow-bot").exists());
    sam.sees("list", "You haven't named a bot yet");
    sam.sees(SNOW, "snow-bot is running");
    sam.refused(
        "new snow-bot TownOffice MapleHollow-Friday snowfall at-least 6 inches",
        "snow-bot already has a different rule.",
    );
    sam.sees(SNOW, "already has this rule");
    sam.refused(
        "tell snow-bot 6",
        "Give the source and the number, in that order.",
    );
    sam.refused(
        "tell snow-bot TownOffice six",
        "as a number. Try a number like 6 or 5.5.",
    );
    sam.refused("tell snow-bot 東京 6", "東京 won't work");
    sam.refused(
        "tell snow-bot TownOffice 6 --replaces",
        "Add the earlier report's ID after --replaces.",
    );
    sam.refused(
        "tell snow-bot TownOffice 6 --replaces TownOffice-9",
        "no report named TownOffice-9",
    );
    sam.sees("check snow-bot", "No answer yet");
}

/// The number a refusal tells them to write, and the other way to read it.
fn offered(said: &str) -> Vec<&str> {
    let after = |lead: &str| {
        let (_, rest) = said.split_once(lead)?;
        Some(rest.split(' ').next()?.trim_end_matches('.'))
    };
    ["Write ", "point, write "]
        .iter()
        .filter_map(|lead| after(lead))
        .collect()
}

#[test]
fn a_number_it_suggests_is_the_one_they_meant_and_is_taken() {
    let sam = Person::new();
    sam.sees("new c-bot Office Fair depth at-least 500 mm", "is running");
    for (n, (typed, meant)) in [
        ("1.234,5", &["1234.5"][..]),
        ("4.500,25", &["4500.25"]),
        ("1.234.567,5", &["1234567.5"]),
        ("1,234.50", &["1234.5"]),
        ("1.234.567", &["1234567"]),
        ("0,125", &["0.125"]),
        ("-0,125", &["-0.125"]),
        ("0,500", &["0.5"]),
        ("12,5", &["12.5"]),
        ("1,000", &["1000"]),
        ("3,125", &["3125", "3.125"]),
        ("minus-20", &["-20"]),
        ("--20", &["-20"]),
        ("negative-4,5", &["-4.5"]),
        ("10+", &["10"]),
        // Nobody can tell what these are, so nothing is suggested.
        ("1,23,456", &[]),
        ("1.234,5,6", &[]),
        ("1,234.500,25", &[]),
        ("4,5.0", &[]),
        (",5", &[]),
        ("1-234", &[]),
        ("1-234,5", &[]),
        ("ten", &[]),
        ("0,123456789", &[]),
    ]
    .into_iter()
    .enumerate()
    {
        let (rule, code) = sam.types(&format!("new r{n}-bot A B c at-least {typed}"));
        let rule = one_line(&rule);
        assert_eq!(code, 3, "{typed} {rule}");
        let (report, code) = sam.types(&format!("tell c-bot Blog {typed}"));
        let report = one_line(&report);
        assert_eq!(code, 3, "{typed} {report}");
        // "Write 1-234 as one number" names no number.
        let numbers = |said: &str| match said.contains("as one number") {
            true => vec![],
            false => offered(said).into_iter().map(String::from).collect(),
        };
        assert_eq!(numbers(&rule), meant, "{typed} {rule}");
        assert_eq!(numbers(&report), meant, "{typed} {report}");
        for n in meant {
            let (said, code) = sam.types(&format!("tell c-bot Blog {n}"));
            assert_eq!(code, 0, "{typed} {said}");
        }
    }
    // To a rule about 5 of them, 3,125 is more likely a little over 3.
    sam.sees("new rain-bot Office Fair depth at-least 5 mm", "is running");
    sam.asks_first(
        "tell rain-bot Office 3,125",
        "If that comma is a decimal point, send 3.125.",
        &["tell rain-bot Office 3.125", "tell rain-bot Office 3125"],
    );
    sam.sees("tell rain-bot Office 3.125", "NO");
    let one = one_line(&sam.types("new z-bot A B c at-least 0,123456789").0);
    assert_eq!(
        one,
        "Nothing was recorded. 0.123456789 is too long. Use fewer digits."
    );
}

/// 1:15 PM is 795 minutes after midnight. The 1:15 alone is 75, and 75 comes
/// before a parade at 10:30 in the morning.
#[test]
fn a_time_of_day_is_never_read_as_how_long_something_took() {
    let sam = Person::new();
    sam.sees(
        "new parade-bot City Parade start-time less-than 630 minutes",
        "is running",
    );
    for typed in [
        "1:15 PM",
        "1:15 pm",
        "1:15pm",
        "1:15PM",
        "1:15 p.m.",
        "1:15 P.M.",
        "1.15pm",
        "1:15:00 PM",
    ] {
        sam.asks_first(
            &format!("tell parade-bot City {typed}"),
            "1:15",
            &["tell parade-bot City 795"],
        );
    }
    let asked =
        "Nothing was recorded. 1 PM is a time of day. If your rule counts from midnight, send 780.";
    for typed in ["1 PM", "1pm", "1 p.m."] {
        let line = format!("tell parade-bot City {typed}");
        sam.asks_first(&line, asked, &["tell parade-bot City 780"]);
    }
    for (typed, n) in [
        ("12:00 PM", "720"),
        ("noon", "720"),
        ("12 noon", "720"),
        ("Noon", "720"),
        ("6 AM", "360"),
        ("10:42 AM", "642"),
        ("11:59 PM", "1439"),
        ("10:42:30 AM", "642.5"),
    ] {
        let ways = format!("tell parade-bot City {n}");
        let line = format!("tell parade-bot City {typed}");
        sam.asks_first(&line, "midnight", &[&ways]);
    }
    // Early hours are often the end of the night before.
    for (typed, same, next) in [
        ("12:10 AM", "10 minutes", "1450"),
        ("5:59 AM", "359", "1799"),
    ] {
        let ways = [same, next].map(|n| format!("tell parade-bot City {n}"));
        let line = format!("tell parade-bot City {typed}");
        sam.asks_first(&line, "For the next day, send", &[&ways[0], &ways[1]]);
    }
    // Midnight is the end of one day and the start of the next.
    let which = "Which midnight was it? For the end of the day, send 1440. For the start of the day, send 0.";
    for typed in ["12 AM", "12:00 AM", "12am", "midnight", "12 midnight"] {
        let ways = ["tell parade-bot City 1440", "tell parade-bot City 0"];
        sam.asks_first(&format!("tell parade-bot City {typed}"), which, &ways);
    }
    // A word after the time can change it, and a number can't carry one.
    for (typed, left) in [
        ("1:15 PM EST", "EST"),
        ("1:15 pm et", "et"),
        ("1:15pm Eastern time", "Eastern time"),
        ("1:15-PM-ET", "ET"),
        ("1:15 PM tomorrow", "tomorrow"),
        ("1:15 PM (local)", "(local)"),
    ] {
        let line = format!("tell parade-bot City {typed}");
        let left = format!(
            "This leaves out {left}. If it changes the time, adjust the rule and every report the same way."
        );
        sam.asks_first(&line, &left, &["tell parade-bot City 795"]);
    }
    // These aren't times, and their numbers alone would be something else.
    for typed in [
        "1:15 p",
        "1:15 in the afternoon",
        "1:15 o'clock",
        "1:15 ET",
        "1:15-p",
        "1:60 PM",
        "12:75 AM",
        "0 PM",
        "13 PM",
        "13:15 PM",
        "1:5 PM",
        "9 o'clock",
        "9 at night",
        "9-at-night",
        "3 noon",
    ] {
        let said = "For a time of day, include AM or PM, as in 1:15 PM. For how long something took, write just the number.";
        sam.asks_first(&format!("tell parade-bot City {typed}"), said, &[]);
    }
    sam.sees("tell parade-bot City 642", "NO ·");

    // Whole hours can't say 10:41, and dollars can't say any of it.
    sam.sees(
        "new hour-bot City Race start-time at-most 11 hours",
        "is running",
    );
    sam.asks_first(
        "tell hour-bot City 1:15 PM",
        "send 13.25.",
        &["tell hour-bot City 13.25"],
    );
    sam.asks_first(
        "tell hour-bot City 10:41 AM",
        "If you're counting from midnight, make a bot that counts minutes. For this time, use 641.",
        &[],
    );
    sam.sees(
        "new cash-bot City Fair raised at-least 500 dollars",
        "is running",
    );
    sam.asks_first(
        "tell cash-bot City 1:15 PM",
        "1:15 PM is a time of day. Give the number in dollars, the unit your bot counts.",
        &[],
    );
    sam.sees(
        "new bare-bot City Walk finish-time less-than 630",
        "is running",
    );
    sam.asks_first(
        "tell bare-bot City 1:15 PM",
        "In minutes after midnight, it's 795. Give the number in the unit you intended.",
        &[],
    );
    // A window that runs past midnight, told a time on either side of it.
    sam.sees(
        "new night-bot City Show start-time between 1320 and 1560 minutes",
        "is running",
    );
    sam.asks_first(
        "tell night-bot City 1 AM",
        "For 1 AM on the day your rule starts, send 60 minutes. For the next day, send 1500. Your rule runs to midnight or later.",
        &["tell night-bot City 60 minutes", "tell night-bot City 1500"],
    );
    sam.sees("tell night-bot City 1500", "YES ·");
    // Without AM or PM, 1:15 can be how long it took.
    let (said, code) = sam.types("tell parade-bot City 1:15");
    assert_eq!(code, 3, "{said}");
    assert!(
        one_line(&said).contains("For 1 hour 15 minutes, write 75."),
        "{said}"
    );
}

#[test]
fn a_rule_about_a_time_of_day_says_how_to_count_it() {
    let sam = Person::new();
    for (typed, said) in [
        (
            "less-than 10:30 AM",
            "10:30 AM is 630 minutes after midnight. Write 630 minutes. Use the same unit for every report. To make that,",
        ),
        (
            "less-than 12:30pm",
            "12:30 PM is 750 minutes after midnight. Write 750 minutes. Use the same unit for every report.",
        ),
        (
            "at most 1 PM",
            "1 PM is 780 minutes after midnight. Write 780 minutes. Use the same unit for every report.",
        ),
        (
            "less-than 6:00:30 AM",
            "Write 21630 seconds. Use the same unit for every report.",
        ),
        (
            "between 10 AM and 2 PM",
            "Write between 600 and 840 minutes. Use the same unit for every report.",
        ),
        (
            "between 10am and 2:30pm",
            "Write between 600 and 870 minutes. Use the same unit for every report.",
        ),
        (
            "between 10:00:30 AM and 2 PM",
            "Write between 36030 and 50400 seconds. Use the same unit for every report.",
        ),
        // A night runs into the next day.
        (
            "between 10 PM and 2 AM",
            "10 PM is 1320 minutes after midnight, and 2 AM the next day is 1560. Write between 1320 and 1560 minutes. Use the same unit for every report.",
        ),
        (
            "between 9 PM and 12 AM",
            "12 AM at the end of the day is 1440. Write between 1260 and 1440 minutes. Use the same unit for every report.",
        ),
        (
            "more-than 10 PM and less-than 2 AM",
            "Write more-than 1320 and less-than 1560 minutes. Use the same unit for every report.",
        ),
        (
            "at-most 2 PM and at-least 10 AM",
            "10 AM is 600 minutes after midnight, and 2 PM is 840. Write at-least 600 and at-most 840 minutes. Use the same unit for every report.",
        ),
        (
            "between 1 AM and 5 AM",
            "1 AM is 60 minutes after midnight, and 5 AM is 300. If your rule starts the day before, they're 1500 and 1740. Write both numbers in minutes. Use the same unit for every report.",
        ),
        (
            "at-most 12:00 AM",
            "Which midnight do you mean? The day ends 1440 minutes after midnight. It starts at 0. Write the number you mean in minutes. Use the same unit for every report.",
        ),
        (
            "less-than 12:30 AM",
            "12:30 AM is 30 minutes after midnight. If your rule starts the day before, it's 1470. Write the number you mean in minutes. Use the same unit for every report.",
        ),
        (
            "less-than 10:30 AM EST",
            "This leaves out EST. If it changes the time, adjust the rule and every report the same way.",
        ),
        (
            "less-than 1 p.m. ET",
            "Write 780 minutes. Use the same unit for every report.",
        ),
        (
            "less-than noon",
            "Write 720 minutes. Use the same unit for every report.",
        ),
        ("less-than 1 PM hours", "This leaves out hours."),
        (
            "less-than 1 PM minutes",
            "Write 780 minutes. Use the same unit for every report. To make that,",
        ),
        (
            "at-most 12 noon",
            "Write 720 minutes. Use the same unit for every report.",
        ),
        ("at-most midnight", "Which midnight do you mean?"),
        (
            "less-than noon-ET",
            "Write 720 minutes. Use the same unit for every report.",
        ),
        ("less-than 12:01 AM", "12:01 AM is 1 minute after midnight."),
        ("at-most 12 midnight", "Which midnight do you mean?"),
        (
            "between 10 PM and midnight",
            "Write between 1320 and 1440 minutes. Use the same unit for every report.",
        ),
        ("between 10 AM ET and 2 PM PT", "This leaves out ET PT."),
        ("at-most 1:15-PM-ET", "This leaves out ET."),
    ] {
        let (all, code) = sam.types(&format!("new time-bot City Parade start-time {typed}"));
        assert_eq!(code, 3, "{typed} {all}");
        let all = one_line(&all);
        assert!(
            all.starts_with("Nothing was recorded. Your rule needs a number for the time of day. "),
            "{all}"
        );
        assert!(all.contains(said), "{typed} {all}");
    }
    // One line for each way to read it, and each makes the bot it says.
    for (typed, ways) in [
        ("less-than 10:30 AM", vec!["less-than 630 minutes"]),
        ("before 10:30 AM", vec![]),
        ("at most 1 PM", vec!["at-most 780 minutes"]),
        (
            "at-most 12 AM",
            vec!["at-most 1440 minutes", "at-most 0 minutes"],
        ),
        (
            "at-least 12:30 AM",
            vec!["at-least 30 minutes", "at-least 1470 minutes"],
        ),
        (
            "between 10 PM and 2 AM",
            vec!["between 1320 and 1560 minutes"],
        ),
        ("between 10PM-2AM", vec!["between 1320 and 1560 minutes"]),
        (
            "between 1 AM and 5 AM",
            vec![
                "between 60 and 300 minutes",
                "between 1500 and 1740 minutes",
            ],
        ),
        (
            "more-than 10 AM and at-most 2 PM",
            vec!["more-than 600 and at-most 840 minutes"],
        ),
    ] {
        let (said, _) = sam.types(&format!("new way-bot City Parade start-time {typed}"));
        let lines = said
            .lines()
            .filter_map(|l| l.strip_prefix("./botcore --bot "));
        let lines = lines.map(str::to_owned).collect::<Vec<_>>();
        let ways = ways
            .iter()
            .map(|way| format!("new way-bot City Parade start-time {way}"));
        assert_eq!(lines, ways.collect::<Vec<_>>(), "{typed}\n{said}");
        for (i, line) in lines.iter().enumerate() {
            let name = format!(
                "way{}-{i}-bot",
                typed.replace([' ', ':'], "-").to_lowercase()
            );
            let line = line.replacen("way-bot", &name, 1);
            sam.sees(&line, "is running");
            sam.sees(&format!("stop {name}"), "has stopped");
        }
    }
    // One AM or PM for two times is a guess about the other one.
    for typed in [
        "between 9 and 11 PM",
        "between 9-11 PM",
        "between 9:00 and 11:30 PM",
        "between 10 and 2 AM",
        "between 9 PM and 11",
        "between 9 PM",
        "between 9 and 10 at night",
        "more-than 9 and less-than 11 PM",
        "more-than 9 PM and less-than 11",
        "at-least 9 PM and less-than bedtime",
    ] {
        let line = format!("new odd-bot City Parade start-time {typed}");
        let (said, code) = sam.types(&line);
        assert_eq!(code, 3, "{typed} {said}");
        assert_eq!(
            one_line(&said),
            "Nothing was recorded. Include AM or PM with both times, as in between 10 PM and 2 AM. For how long something took, write just the numbers.",
            "{typed}"
        );
    }
    // The same time twice is a slip, and never a whole day.
    for typed in ["between 11 PM and 11 PM", "between midnight and 12 AM"] {
        let line = format!("new odd-bot City Parade start-time {typed}");
        let (said, code) = sam.types(&line);
        assert_eq!(code, 3, "{typed} {said}");
        assert!(
            one_line(&said).ends_with(
                "Nothing was saved. Use two different times, such as between 10 PM and 2 AM."
            ),
            "{said}"
        );
    }
    // Not a time, in a rule as in a report.
    for typed in [
        "1:15 p",
        "1:15 o'clock",
        "1:60 PM",
        "0 PM",
        "13:15 PM",
        "9 o'clock",
        "9 at night",
        "9 in the evening",
    ] {
        let line = format!("new odd-bot City Parade start-time less-than {typed}");
        let (said, code) = sam.types(&line);
        assert_eq!(code, 3, "{said}");
        let start = format!(
            "Nothing was recorded. Bot Core can't read {typed} as a time. For a time of day,"
        );
        assert!(one_line(&said).starts_with(&start), "{said}");
        assert!(!said.contains("./botcore"), "{said}");
    }
    // A deadline after the number isn't the number.
    for (n, typed) in [
        "at-least 40 trips by 5 PM",
        "at-least 40 trips 5PM",
        "between 40 and 50 trips by 5 PM",
        "at-least 1 1PM-ferry",
        "at-most 50 PM-10",
        "between 40 and 50 PM-10",
        "at-most 50 PM2.5",
        "between 1 and 5 trips",
        "at-least 5 night-owls",
        "at-least 5 midnight-snacks",
        "at-least 30 at night",
    ]
    .iter()
    .enumerate()
    {
        sam.sees(
            &format!("new trips{n}-bot Ferry Friday trips {typed}"),
            "is running",
        );
    }
    // A bot made before this has a unit called PM. It opens, and takes no more.
    for (name, rule, unit, ways) in [
        (
            "old-bot",
            r#""less-than","target":1"#,
            "PM",
            vec!["less-than 780 minutes"],
        ),
        (
            "dotted-bot",
            r#""less-than","target":1"#,
            "p.m",
            vec!["less-than 780 minutes"],
        ),
        (
            "zone-bot",
            r#""at-least","target":1"#,
            "PM-ET",
            vec!["at-least 780 minutes"],
        ),
        (
            "night-bot",
            r#""at-most","target":12"#,
            "AM",
            vec!["at-most 1440 minutes", "at-most 0 minutes"],
        ),
        ("dust-bot", r#""at-most","target":50"#, "PM-10", vec![]),
        ("air-bot", r#""at-most","target":50"#, "PM2.5", vec![]),
    ] {
        sam.had(&format!(
            r#"{{"project":"{name}","rule":{{"source":"City","event":"Parade","measure":"start-time","comparison":{rule}}},"unit":"{unit}"}}"#
        ));
        for look in ["check", "record", "stop", "start"] {
            let (said, code) = sam.types(&format!("{look} {name}"));
            assert_eq!(code, 0, "{said}");
            let lines = said
                .lines()
                .filter_map(|l| l.strip_prefix(&format!("./botcore --bot new {name}-2 ")));
            let lines = lines.map(str::to_owned).collect::<Vec<_>>();
            if look == "stop" {
                continue;
            }
            let half = if unit.to_lowercase().starts_with('a') {
                "AM"
            } else {
                "PM"
            };
            let note = format!(
                "{name} treats {unit} as a unit, so it reads 12 {half} as later than 1 {half}. Its answers may be wrong."
            );
            assert_eq!(one_line(&said).contains(&note), !ways.is_empty(), "{said}");
            let ways = ways
                .iter()
                .map(|way| format!("City Parade start-time {way}"));
            assert_eq!(lines, ways.collect::<Vec<_>>(), "{said}");
        }
    }
    for typed in ["12", "12 PM", "11 AM", "12:45 PM", "12 AM"] {
        sam.asks_first(
            &format!("tell old-bot City {typed}"),
            "can't put times in order",
            &[],
        );
    }
}

#[test]
fn a_time_a_score_and_a_vote_say_which_number_to_write() {
    let sam = Person::new();
    for (typed, said) in [
        (
            "4:00",
            "For hours and minutes, write 240 minutes. For minutes and seconds, write 240 seconds.",
        ),
        ("4:00:00", "Write 4:00:00 as 14400 seconds, or 240 minutes."),
        (
            "3:58:21",
            "Write 3:58:21 as 14301 seconds. Include the unit and use it for every report.",
        ),
        (
            "3-1",
            "3-1 is two numbers. Write only the one your rule needs.",
        ),
        ("4-of-7", "4 of 7 is two numbers."),
    ] {
        sam.refused(
            &format!("new race-bot Race Marathon finish less-than {typed}"),
            said,
        );
    }
    for (bot, target) in [
        ("hour-bot", "4 hours"),
        ("minute-bot", "240 minutes"),
        ("second-bot", "14400 seconds"),
    ] {
        sam.sees(
            &format!("new {bot} Race Marathon finish less-than {target}"),
            "is running",
        );
    }
    sam.sees(
        "new goal-bot League Game goals more-than 5.5 goals",
        "is running",
    );
    for (bot, typed, said) in [
        ("hour-bot", "3:58:21", "Write 3.9725 instead of 3:58:21."),
        (
            "hour-bot",
            "3:58",
            "Make a bot that counts minutes. Then 3:58 is 238 and each hour is 60.",
        ),
        ("minute-bot", "3:58:21", "Write 238.35 instead of 3:58:21."),
        // A third of a minute has no last digit.
        (
            "minute-bot",
            "3:58:20",
            "3:58:20 is 14300 seconds. This bot counts minutes. Make a new bot that counts seconds.",
        ),
        ("minute-bot", "3:58", "For 3 hours 58 minutes, write 238."),
        ("second-bot", "3:58:21", "Write 14301 instead of 3:58:21."),
        ("second-bot", "3:58", "For 3 hours 58 minutes, write 14280."),
        (
            "goal-bot",
            "4-2",
            "For a game's total, write 6. For the difference, write 2. For one team's score, write just that score.",
        ),
        ("goal-bot", "112-108", "For a game's total, write 220."),
        (
            "goal-bot",
            "27:20",
            "For a game's total, write 47. For the difference, write 7. For one team's score, write just that score.",
        ),
        (
            "goal-bot",
            "5-of-7",
            "5 of 7 is two numbers. Write only the one your rule counts.",
        ),
    ] {
        sam.refused(&format!("tell {bot} League {typed}"), said);
        sam.sees(&format!("check {bot}"), "No answer yet");
    }
    sam.sees("tell minute-bot Race 238.35", "YES · Race");
    sam.sees("tell second-bot Race 14301", "YES · Race");
}

#[test]
fn a_time_the_bot_can_take_says_the_number_for_this_bot() {
    let sam = Person::new();
    for (bot, target) in [("hour-bot", "5 hours"), ("minute-bot", "300 minutes")] {
        sam.sees(
            &format!("new {bot} Race Marathon finish less-than {target}"),
            "is running",
        );
    }
    for (bot, typed, said) in [
        (
            "hour-bot",
            "4:00",
            "Your bot counts hours. 4:00 is 4 hours. Write 4.",
        ),
        (
            "hour-bot",
            "4:30",
            "Your bot counts hours. 4:30 is 4 hours 30 minutes. Write 4.5.",
        ),
        ("hour-bot", "4:30:00", "Write 4.5 instead of 4:30:00."),
        ("hour-bot", "4:10", "Make a bot that counts minutes."),
        (
            "minute-bot",
            "4:00",
            "For 4 hours, write 240. For 4 minutes, write 4 minutes.",
        ),
        (
            "minute-bot",
            "4:30",
            "For 4 hours 30 minutes, write 270. For 4 minutes 30 seconds, write 4.5 minutes.",
        ),
        (
            "minute-bot",
            "1:01",
            "For 1 hour 1 minute, write 61. For 1 minute 1 second, make a new bot that counts seconds, where it's 61.",
        ),
    ] {
        sam.refused(&format!("tell {bot} Race {typed}"), said);
    }
    sam.sees("tell hour-bot Race 4.5", "YES · Race");
    sam.sees("tell minute-bot Race 4.5 minutes", "YES · Race");
}

/// "Send it again as 1.91" had people type 1.91 alone. A certain number comes
/// with its line, and typing that line counts it. A question has no line.
#[test]
fn a_certain_number_comes_with_the_line_that_sends_it() {
    let sam = Person::new();
    let last = |said: &str| said.trim_end().lines().last().unwrap().to_owned();
    for (bot, report, line, says) in [
        (
            "kg-bot",
            "'Post Office' 4.2 lb",
            "Post-Office 1.91",
            "YES ·",
        ),
        ("lb-bot", "Post-Office 4.2lb", "Post-Office 1.91", "YES ·"),
        (
            "early-bot",
            "Post-Office 4.2lb --draft",
            "Post-Office 1.91 --draft",
            "WAIT ·",
        ),
    ] {
        sam.sees(
            &format!("new {bot} Post-Office My-Parcel weight less-than 2 kg"),
            "is running",
        );
        let (said, _) = sam.types(&format!("tell {bot} {report}"));
        let typed = last(&said);
        assert_eq!(typed, format!("./botcore --bot tell {bot} {line}"));
        let typed = typed.strip_prefix("./botcore --bot ").unwrap();
        sam.sees(typed, says);
    }
    // A correction that was refused is still a correction.
    let (said, _) = sam.types("tell kg-bot Post-Office 4.3lb --replaces Post-Office-2");
    let typed = "tell kg-bot Post-Office 1.95 --replaces Post-Office-2";
    assert_eq!(last(&said), format!("./botcore --bot {typed}"));
    sam.sees(typed, "YES ·");
    let (said, _) = sam.types("tell kg-bot Post-Office 4 bags");
    assert!(!said.contains("--bot tell"), "{said}");
}

#[test]
fn a_number_in_groups_is_never_two_scores_or_two_ends() {
    let sam = Person::new();
    sam.sees(
        "new crowd-bot Office Fair visitors at-least 12000 visitors",
        "is running",
    );
    // In quotes, without them, and with a dash from a link.
    for (typed, said) in [
        ("'12 345'", "Write 12345 instead of 12 345."),
        ("12 345", "Write 12345 instead of 12 345."),
        ("123 456", "Write 123456 instead of 123 456."),
        (
            "'1 234 567 visitors'",
            "Write 1234567 instead of 1 234 567 visitors.",
        ),
        ("'12 345,5'", "Write 12345.5 instead of 12 345,5."),
        (
            "12-345",
            "If 12-345 is one number, write 12345. If you meant two numbers, write only the one your rule counts.",
        ),
        (
            "123-456",
            "If 123-456 is one number, write 123456. If you meant two numbers",
        ),
        ("1-234-567", "Write 1234567 instead of 1-234-567."),
        (
            "12 34",
            "12 34 isn't one number. Write only the one your rule counts.",
        ),
    ] {
        let (answer, code) = sam.types(&format!("tell crowd-bot Office {typed}"));
        let line = one_line(&answer);
        assert_eq!(code, 3, "{typed} {line}");
        assert!(line.contains(said), "{typed}: {line}");
        assert!(!line.contains("For a game's total"), "{typed}: {line}");
    }
    // A score is one that's written as a score. Basketball's may be either.
    for (typed, said) in [
        ("3-1", "For a game's total, write 4."),
        ("3 - 1", "For a game's total, write 4."),
        ("'3 to 1'", "For a game's total, write 4."),
        (
            "'110 to 105'",
            "For a game's total, write 215. For the difference, write 5.",
        ),
        (
            "110-105",
            "If 110-105 is one number, write 110105. For a game's total, write 215. For the difference, write 5.",
        ),
    ] {
        sam.refused(&format!("tell crowd-bot Office {typed}"), said);
    }
    sam.sees("check crowd-bot", "No answer yet");
    // These made a bot that checked 12 to 345, or at least 12.
    for rule in [
        "between '12 345' and '15 000' visitors",
        "between 12 345 and 15 000 visitors",
        "between 12-345 and 15-000 visitors",
        "at-least '12 345' visitors",
        "at-least 12 345 visitors",
        "at-least 12-345 visitors",
        "more-than 12 345 and at-most 45 000 visitors",
    ] {
        sam.refused(
            &format!("new other-bot Office Fair visitors {rule}"),
            "12345",
        );
    }
    sam.refused(
        "new other-bot Office Fair visitors between 12 345 15 000 visitors",
        "This range has more than two numbers.",
    );
    // Two numbers side by side after "between" are still its two ends.
    for range in ["40 100", "40-100", "'40 100'", "40 and 100", "'40 and 100'"] {
        sam.sees(
            &format!("new ends-bot Office Fair visitors between {range} visitors"),
            "between 40 and 100 visitors",
        );
    }
}

#[test]
fn a_fraction_on_a_ruler_is_a_decimal() {
    let sam = Person::new();
    for typed in [
        "5 1/2 inches",
        "'5 1/2' inches",
        "'5 1/2 inches'",
        "5-1/2 inches",
    ] {
        sam.refused(
            &format!("new snow-bot Office Friday snow at-least {typed}"),
            "Write 5.5 instead of 5",
        );
    }
    sam.sees(
        "new snow-bot Office Friday snow at-least 5.5 inches",
        "is running",
    );
    sam.refused("tell snow-bot Office 6 1/4", "Write 6.25 instead of 6 1/4.");
    sam.refused(
        "tell snow-bot Office '6 1/4 feet'",
        "Write 75 instead of 6 1/4 feet.",
    );
    sam.refused(
        "tell snow-bot Office 3/4",
        "If 3/4 is a fraction, write 0.75.",
    );
    sam.refused(
        "tell snow-bot Office 5/7",
        "Write only the one your rule counts.",
    );
    sam.refused("tell snow-bot Office 6 1/3", "6 1/3 isn't one number.");
}

#[test]
fn a_number_people_may_not_have_meant_says_what_it_was_read_as() {
    let sam = Person::new();
    sam.reads(
        "new hour-bot Race Marathon finish less-than 4 hours",
        "is running",
    );
    // Both 3.58 hours and 3:58 are under 4, so there's nothing to ask.
    let (said, _) = sam.types("tell hour-bot Race 3.58");
    assert!(said.contains("YES") && !said.contains("If "), "{said}");
    sam.sees(
        "new over-bot Race Marathon finish less-than 3.6 hours",
        "is running",
    );
    sam.asks_first(
        "tell over-bot Race 3.58",
        "3.58 hours is about 3 hours 35 minutes. If you meant 3 hours 58 minutes, make a new bot that counts minutes, where that's 238. If 3.58 hours is right, send 3.580 hours.",
        &["tell over-bot Race 3.580 hours"],
    );
    sam.sees("tell over-bot Race 3.580 hours", "YES");
    sam.reads(
        "new slow-bot Race Marathon finish less-than 4.30 hours",
        "4.30 hours is 4 hours 18 minutes. If you meant 4 hours 30 minutes, make a new bot with 4.5.",
    );
    // Part of an hour that's a whole number of hundredths needs no other bot.
    sam.sees(
        "new short-bot Race Sprint finish less-than 1.5 hours",
        "is running",
    );
    sam.sees("tell short-bot Race 2", "NO");
    sam.asks_first(
        "tell short-bot Race 1.45 --replaces Race-1",
        "1.45 hours is 1 hour 27 minutes. If the report said 1 hour 45 minutes, send 1.75. If 1.45 hours is right, send 1.450 hours.",
        &[
            "tell short-bot Race 1.75 --replaces Race-1",
            "tell short-bot Race 1.450 hours --replaces Race-1",
        ],
    );
    // Someone else's report is set aside, whatever its number.
    let (said, _) = sam.types("tell short-bot Blog 1.45");
    assert!(said.contains("NO ·") && !said.contains("If "), "{said}");
    sam.sees("tell short-bot Race 1.75 --replaces Race-1", "NO");
    sam.sees("tell short-bot Race 1.450 hours --replaces Race-2", "YES");
    // Half an hour is how people say it.
    let (said, _) = sam.types("new half-bot Race Marathon finish less-than 4.5 hours");
    assert!(!said.contains("If you meant"), "{said}");
    // 1.200 is 1200 in many places.
    sam.reads(
        "new fair-bot Clerk Fair people at-least 1.200 people",
        "Your bot reads 1.200 as 1.2. If you meant 1200, make a new bot with 1200.",
    );
    sam.reads(
        "new big-bot Clerk Fair people at-least 1200 people",
        "is running",
    );
    sam.asks_first(
        "tell big-bot Clerk 1.350",
        "This bot would read 1.350 as 1.35. If the report said 1350, send 1350. If 1.350 people is right, send 1.350 people.",
        &["tell big-bot Clerk 1350", "tell big-bot Clerk 1.350 people"],
    );
    sam.reads("tell big-bot Clerk 1350", "YES · Clerk");
    sam.reads(
        "tell big-bot Clerk 1.350 people --replaces Clerk-1",
        "NO · Clerk",
    );
    // A price near its rule is what it says.
    sam.sees(
        "new gas-bot Station Friday price less-than 3.5 dollars",
        "is running",
    );
    let (said, _) = sam.types("tell gas-bot Station 3.459");
    assert!(said.contains("YES") && !said.contains("If the"), "{said}");
}

#[test]
fn a_report_in_another_unit_of_time_says_so() {
    let sam = Person::new();
    let rules = [
        ("hour-bot", "less-than 4.5 hours"),
        ("minute-bot", "less-than 270 minutes"),
        ("second-bot", "less-than 14400 seconds"),
        ("range-bot", "between 3.5 and 4.5 hours"),
    ];
    for (name, rule) in rules {
        sam.sees(&format!("new {name} Race Ride finish {rule}"), "is running");
    }
    for (name, number, asked, ways) in [
        (
            "hour-bot",
            "270",
            "This bot would read 270 as 270 hours. If the report said 270 minutes, send 4.5. If 270 hours is right, send 270 hours.",
            ["4.5", "270 hours"],
        ),
        (
            "hour-bot",
            "14301",
            "If the report said 14301 seconds, send 3.9725.",
            ["3.9725", "14301 hours"],
        ),
        // 4:45, typed with a point.
        (
            "minute-bot",
            "4.45",
            "If the report said 4 hours 45 minutes, send 285.",
            ["285", "4.45 minutes"],
        ),
        (
            "minute-bot",
            "4.75",
            "If the report said 4.75 hours, send 285.",
            ["285", "4.75 minutes"],
        ),
        (
            "second-bot",
            "238",
            "If the report said 238 minutes, send 14280.",
            ["14280", "238 seconds"],
        ),
        (
            "range-bot",
            "240",
            "If the report said 240 minutes, send 4.",
            ["4", "240 hours"],
        ),
    ] {
        let ways = ways.map(|way| format!("tell {name} Race {way}"));
        let line = format!("tell {name} Race {number}");
        sam.asks_first(&line, asked, &ways.each_ref().map(|way| &**way));
    }
    // One that's only late, or nothing at all, is what it says.
    for (name, number) in [
        ("hour-bot", "9"),
        ("minute-bot", "600"),
        ("second-bot", "0"),
    ] {
        let (said, _) = sam.types(&format!("tell {name} Race {number}"));
        assert!(!said.contains("If the report"), "{said}");
    }
}

/// A clerk says 6 for, 3 against, and people type all of it.
#[test]
fn a_vote_given_in_words_says_what_to_send() {
    let sam = Person::new();
    for (i, said) in [
        "6 votes for",
        "6 in favor",
        "6 for",
        "6 yes",
        "6 votes in favour",
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(
            &format!("new a{i} Clerk Vote yes-votes at-least 6 votes"),
            "is running",
        );
        sam.reads(
            &format!("tell a{i} Clerk {said}"),
            &format!("This bot counts votes, so it set “{said}” aside. Send it again as 6."),
        );
    }
    for said in [
        "6 yes 3 no",
        "6 yes, 3 no",
        "6 for 3 against",
        "6 votes for 3 against",
        "6 no 3 yes",
        "3 against 6 for",
    ] {
        let read = said.replace(',', "");
        sam.refused(
            &format!("tell a0 Clerk {said}"),
            &format!("{read} is two numbers. Write only the one your rule counts."),
        );
    }
    // The page's box holds all of it, as one word does here.
    for said in ["6-votes-for", "6-yes"] {
        let read = said.replace('-', " ");
        sam.refused(
            &format!("tell a0 Clerk {said}"),
            &format!("This bot counts votes. Write 6 instead of {read}."),
        );
    }
    // The other side of the vote, and a bot that counts it.
    sam.sees("new b0 Clerk Vote yes-votes at-least 6 votes", "is running");
    sam.sees("new b1 Clerk Vote no-votes at-least 3 votes", "is running");
    sam.sees(
        "new b2 Office Friday snowfall at-least 5 inches",
        "is running",
    );
    // No unit: the measure's name says what it counts, if it's votes at all.
    sam.sees("new b3 Clerk Vote yes-votes at-least 5", "is running");
    sam.sees("new b4 Clerk Game points at-least 5", "is running");
    sam.reads(
        "tell b3 Clerk 6 for",
        "This bot counts yes votes, so it set “6 for” aside. Send it again as 6.",
    );
    for line in [
        "b0 Clerk 6 against",
        "b1 Clerk 6 for",
        "b2 Office 6 for",
        "b4 Clerk 6 for",
    ] {
        let (out, _) = sam.types(&format!("tell {line}"));
        assert!(
            out.contains("Set aside") && !out.contains("send it"),
            "{line}\n{out}"
        );
    }
}

/// A page says -5.2%, and the person asked about a fall of 5 or more. The bot
/// can only compare numbers, so it asks when the answer turns on the sign.
#[test]
fn a_minus_is_asked_about_when_it_changes_the_answer() {
    let sam = Person::new();
    for (name, rule) in [
        ("fall-bot", "drop at-least 5 percent"),
        ("cold-bot", "low at-most -10 degrees"),
        ("band-bot", "low between -20 and -10 C"),
    ] {
        sam.sees(&format!("new {name} Office Friday {rule}"), "is running");
    }
    for (said, says, ways) in [
        // What rose didn't fall, and 0 gives the answer that any rise would.
        (
            "fall-bot Office -5.2",
            "This bot would read -5.2 as below zero. If your rule counts how far it fell, send 5.2. If it rose, send 0.",
            ["fall-bot Office 5.2", "fall-bot Office 0"],
        ),
        (
            "cold-bot Office 12",
            "This bot would read 12 as above zero. If the report said 12 below zero, send -12. If 12 degrees is right, send +12 degrees.",
            ["cold-bot Office -12", "cold-bot Office +12 degrees"],
        ),
        // Its unit doesn't say whether the minus got lost.
        (
            "band-bot Office 12 C",
            "If 12 C is right, send +12 C.",
            ["band-bot Office -12", "band-bot Office +12 C"],
        ),
    ] {
        let ways = ways.map(|way| format!("tell {way}"));
        let ways = ways.each_ref().map(|way| &**way);
        sam.asks_first(&format!("tell {said}"), says, &ways);
        sam.sees(ways[0], "YES");
        sam.sees(&format!("{} --replaces Office-1", ways[1]), "NO");
    }
    // The sign changes nothing here, or a minus is what a thermometer says.
    for (i, (rule, said)) in [
        ("drop at-least 5 percent", "-4"),
        ("drop at-least 5 percent", "0"),
        ("change between -5 and 5", "-7"),
        ("low at-least 5 degrees", "-6"),
        ("low at-least 5 F", "-6"),
        ("low at-most -10 C", "4"),
        // A loss isn't a fall that was written the other way up.
        ("profit at-least 5 dollars", "-5.2"),
        ("temp at-least 5", "-5.2"),
        ("change at-least 5 percent", "-5.2"),
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new b{i} Office Friday {rule}"), "is running");
        let (out, _) = sam.types(&format!("tell b{i} Office {said}"));
        assert!(
            out.contains("Counted") && !out.contains("If "),
            "{rule} {said}\n{out}"
        );
    }
}

/// "At least -5" is -5 and up, and people mean a fall of 5 or more by it.
#[test]
fn a_rule_below_zero_says_which_way_it_counts() {
    let sam = Person::new();
    for (i, (rule, says)) in [
        (
            "at-least -5 percent",
            "At least -5 means -5 and anything above it. That includes -4. If you meant -5 and anything below it, such as -6, make a bot with at-most -5.",
        ),
        ("at-most -5.5 percent", "such as -4.5, make a bot with at-least -5.5."),
        (
            "more-than -0.5",
            "More than -0.5 means above -0.5. That includes 0.5. For numbers below it, such as -1.5, make a bot with less-than -0.5.",
        ),
        ("less-than -3", "such as -2, make a bot with more-than -3."),
    ]
    .into_iter()
    .enumerate()
    {
        sam.reads(&format!("new b{i} Office Friday change {rule}"), says);
    }
    for (i, rule) in ["between -5 and 5", "exactly -5", "at-least 0", "at-least 5"]
        .into_iter()
        .enumerate()
    {
        let (out, _) = sam.types(&format!("new c{i} Office Friday change {rule}"));
        assert!(
            out.contains("is running") && !out.contains("If you meant"),
            "{rule}\n{out}"
        );
    }
}

/// An airport gives 88 F and the question is 30 C.
#[test]
fn fahrenheit_and_celsius_are_worked_out() {
    let sam = Person::new();
    for (name, rule) in [
        ("warm-bot", "high at-least 30 C"),
        ("hot-bot", "high at-least 30 degrees-C"),
        ("home-bot", "high at-least 86 F"),
        ("fine-bot", "high more-than 31.11 C"),
        ("bare-bot", "high at-least 30 degrees"),
    ] {
        sam.sees(&format!("new {name} Airport Saturday {rule}"), "is running");
    }
    for (said, says) in [
        (
            "warm-bot Airport 88F",
            "88 F is about 31.11 C. Send it again as 31.11.",
        ),
        ("hot-bot Airport 88°F", "88 F is about 31.11 degrees C."),
        ("warm-bot Airport 14F", "14 F is -10 C."),
        ("home-bot Airport 30.5-C", "30.5 C is 86.9 F."),
        // Two decimals would make it the rule's own number, so it takes more.
        (
            "fine-bot Airport 88F",
            "88 F is about 31.111 C. Send it again as 31.111.",
        ),
        // Which degrees isn't said.
        (
            "bare-bot Airport 88F",
            "88F doesn't match your bot's unit, degrees.",
        ),
    ] {
        sam.refused(&format!("tell {said}"), says);
    }
    for (said, says) in [(
        "warm-bot Airport 86 F",
        "This bot counts C, so it set “86 F” aside. That's 30 C. Send it again as 30.",
    )] {
        sam.reads(&format!("tell {said}"), says);
    }
    for (said, says, ways) in [
        (
            "tell hot-bot Airport 84",
            "This bot would read 84 as 84 degrees C. 84 F is about 28.89 degrees C. If the report said 84 F, send 28.89. If 84 degrees C is right, send 84 degrees C.",
            [
                "tell hot-bot Airport 28.89",
                "tell hot-bot Airport 84 degrees-C",
            ],
        ),
        (
            "tell home-bot Airport 31",
            "31 C is 87.8 F. If the report said 31 C, send 87.8. If 31 F is right, send 31 F.",
            ["tell home-bot Airport 87.8", "tell home-bot Airport 31 F"],
        ),
    ] {
        sam.asks_first(said, says, &ways);
    }
    sam.sees("tell hot-bot Airport 28.89", "NO");
    // How far a temperature moved has no freezing point in it.
    for (i, (rule, said, says)) in [
        ("temperature-change at-least 3 C", "9 F", "That's 5 C. Send it again as 5."),
        ("warming at-least 3 C", "9 F", "That's 5 C. Send it again as 5."),
        ("high-minus-low at-least 3 C", "9 F", "That's 5 C. Send it again as 5."),
        ("temperature-drop at-least 5 F", "3 C", "That's 5.4 F. Send it again as 5.4."),
        ("temperature-change at-least 3 C", "3 K", "That's 3 C. Send it again as 3."),
        ("high at-least 30 C", "300 K", "That's 26.85 C. Send it again as 26.85."),
        // These could be either, so it asks, and there's no line it's sure of.
        (
            "degrees-above-normal at-least 3 C",
            "9 F",
            "For a temperature, that's about -12.78 C. Send -12.78. For a change in temperature, that's 5 C. Send 5.",
        ),
        ("reading at-least 3 C", "9 F", "For a change in temperature, that's 5 C. Send 5."),
        // The last word says what it is. One with a change in it that's still a
        // temperature could be either.
        ("high-after-the-drop at-least 3 C", "9 F", "For a change in temperature, that's 5 C. Send 5."),
        ("low-on-change-day at-least 3 C", "9 F", "For a change in temperature, that's 5 C. Send 5."),
        ("spread-high at-least 3 C", "9 F", "For a change in temperature, that's 5 C. Send 5."),
        ("peak-warming-temperature at-least 3 C", "9 F", "For a change in temperature, that's 5 C. Send 5."),
        ("temperature-rise-since-noon at-least 3 C", "9 F", "That's 5 C. Send it again as 5."),
        ("change-in-the-high at-least 3 C", "9 F", "That's 5 C. Send it again as 5."),
        ("high-to-low-spread at-least 3 C", "9 F", "That's 5 C. Send it again as 5."),
        ("drop-in-temperature at-least 5 F", "3 C", "That's 5.4 F. Send it again as 5.4."),
        ("sunrise-temperature at-least 30 C", "86 F", "That's 30 C. Send it again as 30."),
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new move-{i} Office Friday {rule}"), "is running");
        sam.reads(&format!("tell move-{i} Office {said}"), says);
    }
    // An ordinary cold day, or an answer that stays the same.
    for (i, (rule, said)) in [
        ("high at-least 32 F", "10"),
        ("high at-least 86 F", "45"),
        ("high at-least 30 C", "88"),
        ("high at-least 30 C", "25"),
        ("high at-least 30 degrees", "84"),
        // Cents and cups.
        ("yes-price at-least 30 c", "84"),
        ("yes-price at-least 30 C", "84"),
        ("flour at-least 5 c", "37"),
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new d{i} Airport Saturday {rule}"), "is running");
        let (out, _) = sam.types(&format!("tell d{i} Airport {said}"));
        assert!(
            out.contains("Counted") && !out.contains("If "),
            "{rule} {said}\n{out}"
        );
    }
}

/// A person was asked, and said the number is right as it is. The bot remembers
/// that, so `check` shows the answer and never asks them to replace it.
#[test]
fn a_number_a_person_confirmed_is_never_asked_about_again() {
    let sam = Person::new();
    for (i, (rule, asked, sure, says)) in [
        ("low at-most -10 F", "12", "+12 F", "NO"),
        ("share at-least 0.4", "38", "38 share", "YES"),
        ("viewers at-least 9000000", "8.4", "8.4 viewers", "NO"),
        (
            "ratings at-least 9 million",
            "8400000",
            "8400000 million",
            "YES",
        ),
        ("wait less-than 4.4 hours", "4.3", "4.300 hours", "YES"),
        ("viewers at-least 9", "8400000", "8400000.0 viewers", "YES"),
        ("wait at-most 3 days", "72", "72 days", "NO"),
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new sure-{i} Office Friday {rule}"), "is running");
        let (said, code) = sam.types(&format!("tell sure-{i} Office {asked}"));
        assert_eq!(code, 3, "{rule} {asked}\n{said}");
        assert!(
            one_line(&said).starts_with("Nothing was recorded."),
            "{said}"
        );
        sam.sees(&format!("tell sure-{i} Office {sure}"), says);
        for again in ["check", "stop", "start", "check"] {
            let (said, code) = sam.types(&format!("{again} sure-{i}"));
            assert_eq!(code, 0, "{rule} {sure}\n{said}");
            assert!(
                !said.contains("If the report said") && !said.contains("--replaces"),
                "{rule} {sure}: {again}\n{said}"
            );
        }
        // Handed in once more, it's the report the bot has.
        let (said, code) = sam.types(&format!("tell sure-{i} Office {sure}"));
        assert_eq!(code, 0, "{said}");
        assert!(!said.contains("If the report said"), "{rule}\n{said}");
    }
}

#[test]
fn pounds_and_ounces_are_asked_about_when_they_change_the_answer() {
    let sam = Person::new();
    for (name, rule) in [
        ("baby-bot", "weight more-than 7.5 pounds"),
        ("tall-bot", "height at-least 5.5 feet"),
        ("short-bot", "height between 5.2 and 5.6 feet"),
    ] {
        sam.sees(&format!("new {name} Office Friday {rule}"), "is running");
    }
    // 7 pounds 8 ounces is 7.5, and over 7.5 leaves it out.
    sam.asks_first(
        "tell baby-bot Office 7.8",
        "7.8 pounds is about 7 pounds 13 ounces. If the report said 7 pounds 8 ounces, send 7.5. If 7.8 pounds is right, send 7.800 pounds.",
        &[
            "tell baby-bot Office 7.5",
            "tell baby-bot Office 7.800 pounds",
        ],
    );
    sam.sees("tell baby-bot Office 7.5", "NO");
    sam.sees(
        "tell baby-bot Office 7.800 pounds --replaces Office-1",
        "YES",
    );
    for (said, says) in [
        // 5 feet 11 inches has no last digit in feet.
        (
            "tall-bot Office 5.11",
            "5.11 feet is about 5 feet 1 inch. If you meant 5 feet 11 inches, make a new bot that counts inches, where that's 71.",
        ),
        ("short-bot Office 5.7", "If you meant 5 feet 7 inches"),
    ] {
        sam.refused(&format!("tell {said}"), says);
    }
    // Ten ounces is 0.625 of a pound.
    sam.reads(
        "new small-bot Office Friday weight more-than 7.10 pounds",
        "If you meant 7 pounds 10 ounces, make a new bot with 7.625.",
    );
    // A river gauge gives tenths of a foot.
    for (name, rule) in [
        ("river-bot", "Gauge River-Friday stage at-least 12.7 feet"),
        ("tide-bot", "Harbor Friday high-tide at-least 12.7 feet"),
    ] {
        let (out, _) = sam.types(&format!("new {name} {rule}"));
        assert!(
            out.contains("is running") && !out.contains("inches"),
            "{out}"
        );
        let source = rule.split(' ').next().unwrap();
        let (out, _) = sam.types(&format!("tell {name} {source} 12.8"));
        assert!(out.contains("YES") && !out.contains("inches"), "{out}");
    }
    // Both ways of reading these give one answer, or people say them as is.
    for (bot, said) in [
        ("baby-bot", "8.2"),
        ("baby-bot", "7.5"),
        ("baby-bot", "6.12"),
        ("baby-bot", "7.55"),
        ("baby-bot", "212.4"),
        ("tall-bot", "5.8"),
        ("tall-bot", "6"),
    ] {
        let name = format!("{bot}-{}", said.replace('.', "-"));
        let rule = match bot {
            "baby-bot" => "weight more-than 7.5 pounds",
            _ => "height at-least 5.5 feet",
        };
        sam.sees(&format!("new {name} Office Friday {rule}"), "is running");
        let (out, _) = sam.types(&format!("tell {name} Office {said}"));
        assert!(
            out.contains("Counted") && !out.contains("If "),
            "{bot} {said}\n{out}"
        );
    }
    // A rule is typed once, so it's asked about each time.
    sam.reads(
        "new other-bot Office Friday weight more-than 7.8 pounds",
        "7.8 pounds is about 7 pounds 13 ounces. If you meant 7 pounds 8 ounces, make a new bot with 7.5.",
    );
}

#[test]
fn a_number_said_in_two_units_says_the_one_to_write() {
    let sam = Person::new();
    for (name, rule) in [
        ("hour-bot", "finish less-than 4.5 hours"),
        ("minute-bot", "finish less-than 270 minutes"),
        ("snow-bot", "snow at-least 5 inches"),
        ("baby-bot", "weight at-least 7.5 pounds"),
        ("vote-bot", "yes-votes at-least 4 votes"),
    ] {
        sam.sees(&format!("new {name} Office Friday {rule}"), "is running");
    }
    for (said, write) in [
        (
            "hour-bot Office 4 hours 45 minutes",
            "Write 4.75 instead of 4 hours 45 minutes.",
        ),
        (
            "hour-bot Office '4 hours and 45 minutes'",
            "Write 4.75 instead of 4 hours and 45 minutes.",
        ),
        ("minute-bot Office 4h45m", "Write 285 instead of 4h45m."),
        ("minute-bot Office 4h 45m", "Write 285 instead of 4h 45m."),
        ("minute-bot Office 4h45", "Write 285 instead of 4h45."),
        ("minute-bot Office 4.75h", "Write 285 instead of 4.75h."),
        (
            "hour-bot Office 4 hours 20 minutes",
            "4 hours 20 minutes is 260 minutes. Your bot counts hours. Make a new bot that counts minutes.",
        ),
        (
            "snow-bot Office 1 foot 2 inches",
            "Write 14 instead of 1 foot 2 inches.",
        ),
        ("snow-bot Office 6in", "This bot counts inches."),
        (
            "baby-bot Office 7 lb 8 oz",
            "Write 7.5 instead of 7 lb 8 oz.",
        ),
        (
            "vote-bot Office 5 of 7",
            "5 of 7 is two numbers. Write only the one your rule counts.",
        ),
        ("vote-bot Office 5 out of 7 votes", "5 of 7 is two numbers."),
        (
            "vote-bot Office 5 votes to 2",
            "5 to 2 gives two numbers. A report needs one.",
        ),
        (
            "vote-bot Office 6 for 3 against",
            "6 for 3 against is two numbers. Write only the one your rule counts.",
        ),
        (
            "vote-bot Office 6 for, 3 against",
            "6 for 3 against is two numbers.",
        ),
    ] {
        sam.refused(&format!("tell {said}"), write);
    }
    // One number in another unit is kept and set aside, as it always was.
    for (said, again) in [
        (
            "snow-bot Office 6 inch",
            "This bot counts inches, so it set “6 inch” aside. Send it again as 6.",
        ),
        (
            "snow-bot Office 0.5 feet",
            "it set “0.5 feet” aside. Send it again as 6.",
        ),
        (
            "hour-bot Office 285 minutes",
            "it set “285 minutes” aside. Send it again as 4.75.",
        ),
        (
            "vote-bot Office 5 yes votes",
            "This bot counts votes, so it set “5 yes votes” aside. Send it again as 5.",
        ),
    ] {
        sam.reads(&format!("tell {said}"), again);
        sam.reads(
            &format!("check {}", said.split(' ').next().unwrap()),
            "WAIT",
        );
    }
    for (rule, write) in [
        (
            "finish less-than 4 hours 30 minutes",
            "Write 270 instead of 4 hours 30 minutes, with minutes as the unit. Give every report in minutes too.",
        ),
        (
            "finish less-than 4h30m",
            "Write 270 instead of 4h30m, with minutes as the unit.",
        ),
        (
            "height at-least 5 feet 6 inches",
            "Write 66 instead of 5 feet 6 inches, with inches as the unit.",
        ),
        (
            "yes-votes at-least 5 of 7 votes",
            "5 of 7 is two numbers. Write only the one your rule needs.",
        ),
    ] {
        sam.refused(&format!("new asked-bot Office Friday {rule}"), write);
    }
    // A rule with no unit counts what it measures.
    sam.sees(
        "new game-bot League Sunday points less-than 220.5",
        "is running",
    );
    let (said, _) = sam.types("tell game-bot League 220 points");
    assert!(
        said.contains("YES") && !said.contains("aside. If"),
        "{said}"
    );
    // A unit can have a number of its own.
    sam.sees(
        "new race-bot Office Friday races at-least 3 100-meter-wins",
        "is running",
    );
    sam.sees("tell race-bot Office 4 100-meter-wins", "YES");
}

#[test]
fn a_time_with_no_unit_asks_for_one() {
    let sam = Person::new();
    // Under 4.5, told 4.45 for 4:45, is YES as plain numbers.
    sam.reads(
        "new ride-bot Results Ride finish-time less-than 4.5",
        "This rule has no unit. Make a new bot. Put days, hours, minutes or seconds after the number and use that unit for every report.",
    );
    sam.asks_first(
        "tell ride-bot Results 4.45",
        "If the report said 4:45, make a bot that counts in the smaller unit (minutes or seconds). In that unit, 4:45 is 285. If 4.45 finish time is right, send 4.45 finish time.",
        &["tell ride-bot Results 4.45 finish-time"],
    );
    sam.sees("tell ride-bot Results 4.45 finish-time", "YES");
    sam.sees(
        "new wait-bot Clinic Friday time-to-see-a-nurse at-most 30",
        "no unit",
    );
    // These count goals and people.
    for (name, measure) in [
        ("half-bot", "goals-at-half-time"),
        ("staff-bot", "part-time-staff"),
        ("hall-bot", "people-this-time-of-year"),
    ] {
        let (said, _) = sam.types(&format!("new {name} Office Friday {measure} at-least 5"));
        assert!(said.contains("is running"), "{said}");
        assert!(!said.contains("no unit"), "{said}");
    }
}

#[test]
fn a_rule_typed_in_thousands_is_asked_about_again_with_a_report() {
    let sam = Person::new();
    // 1.200 is 1200 in many places, and 900 isn't enough there.
    sam.sees(
        "new fair-bot Clerk Fair people at-least 1.200",
        "is running",
    );
    sam.asks_first(
        "tell fair-bot Clerk 900",
        "This rule says 1.2. If you meant 1200, make a new bot with 1200. If the rule is right, send 900.0 people.",
        &["tell fair-bot Clerk 900.0 people"],
    );
    sam.sees("tell fair-bot Clerk 900.0 people", "YES");
    // A rule that lost its million says yes to anything. The unit doesn't help.
    sam.sees(
        "new view-bot Office Friday viewers at-least 9",
        "is running",
    );
    for typed in ["8400000", "8400000 viewers"] {
        sam.asks_first(
            &format!("tell view-bot Office {typed}"),
            "That's far from 8400000. If you meant 9000000, make a new bot with 9000000. If the rule is right, send 8400000.0 viewers.",
            &["tell view-bot Office 8400000.0 viewers"],
        );
    }
    sam.sees("tell view-bot Office 8400000.0 viewers", "YES");
    // Snow is often far more than an inch and a half.
    sam.sees(
        "new snow-bot Office Friday snow at-least 1.5 inches",
        "is running",
    );
    let (said, _) = sam.types("tell snow-bot Office 40");
    assert!(
        said.contains("YES") && !said.contains("This rule says"),
        "{said}"
    );
}

#[test]
fn a_dash_between_two_numbers_is_a_range() {
    let sam = Person::new();
    let made = [
        ("between 40 - 45 degrees", "between 40 and 45 degrees"),
        ("between 40 – 45 degrees", "between 40 and 45 degrees"),
        ("between 40- 45 degrees", "between 40 and 45 degrees"),
        ("between 5 - 10 percent", "between 5 and 10 percent"),
        ("between -5 - 5 degrees", "between -5 and 5 degrees"),
        ("between -10 - -5 degrees", "between -10 and -5 degrees"),
        ("between -10 -5 degrees", "between -10 and -5 degrees"),
    ];
    for (i, (typed, rule)) in made.iter().enumerate() {
        sam.sees(&format!("new range-{i} Office Friday heat {typed}"), rule);
        sam.sees(&format!("stop range-{i}"), "has stopped");
    }
    // Before 45, a dash could be a minus or the word "to".
    for typed in [
        "between 40 -45",
        "between 40 and -45",
        "between 40 and - 45",
    ] {
        sam.refused(
            &format!("new asked-bot Office Friday heat {typed} degrees"),
            "Is that 45 or -45? Write between 40 and 45, or between -45 and 40.",
        );
    }
    sam.refused(
        "new asked-bot Office Friday heat between 45 -40",
        "Is that 40 or -40? Write between 40 and 45, or between -40 and 45.",
    );
    sam.refused(
        "new asked-bot Office Friday heat between 40 -40",
        "Write between -40 and 40.",
    );
    sam.refused(
        "new asked-bot Office Friday people between 12 000 - 15 000",
        "Write 12000 instead of 12 000.",
    );
}

#[test]
fn a_person_can_carry_on_without_starting_the_bot_first() {
    let sam = Person::new();
    sam.sees(SNOW, "snow-bot is running");
    sam.sees("tell snow-bot TownOffice 6", "YES · TownOffice");
    sam.sees("stop snow-bot", "has stopped");
    // A mistake leaves the stopped bot alone.
    sam.refused(
        "tell snow-bot TownOffice six",
        "as a number. Try a number like 6 or 5.5.",
    );
    sam.refused("tell snow-bot 東京 6", "東京 won't work");
    sam.sees("list", "snow-bot  Stopped");
    // So does every report the bot can't take, and one it already has.
    sam.refused(
        "tell snow-bot TownOffice 7 --replaces TownOffice-9",
        "no report named TownOffice-9",
    );
    sam.refused(
        "tell snow-bot NeighborBlog 7 --replaces TownOffice-1",
        "A correction must be a final report from TownOffice that matches the rule.",
    );
    sam.refused(
        "tell snow-bot TownOffice 7 --draft --replaces TownOffice-1",
        "A correction must be a final report from TownOffice that matches the rule.",
    );
    sam.refused(
        "tell snow-bot TownOffice 7 --replaces",
        "Add the earlier report's ID after --replaces.",
    );
    sam.sees("tell snow-bot TownOffice 6", "already has this copy");
    sam.sees("list", "snow-bot  Stopped");
    let (said, code) = sam.types("tell snow-bot NeighborBlog 8");
    assert_eq!(code, 0, "{said}");
    assert!(said.starts_with("snow-bot wasn't running."), "{said}");
    assert!(said.contains("YES · TownOffice"), "{said}");
    // Pasting the first line again, running or stopped, keeps the record.
    for stop in [false, true] {
        if stop {
            sam.sees("stop snow-bot", "has stopped");
        }
        let (said, code) = sam.types(SNOW);
        assert_eq!(code, 0, "{said}");
        assert_eq!(said.contains("It's running again."), stop, "{said}");
        assert!(said.contains("snow-bot already has this rule."), "{said}");
        assert!(said.contains("2 reports answered\nYES"), "{said}");
    }
    sam.sees("list", "snow-bot  Running");
}

/// Some refusals only a running bot can give, such as no room left on the
/// disk. A bot that was stopped is stopped again, with nothing recorded. The
/// small disk is a mount only this test's own commands can see.
#[test]
fn a_report_refused_for_a_full_disk_leaves_a_stopped_bot_stopped() {
    let sam = Person::new();
    let private = |script: &str| {
        Command::new("unshare")
            .args(["--map-root-user", "--mount", "sh", "-euc", script])
            .env("BOT", env!("CARGO_BIN_EXE_botcore"))
            .env("HOME", &sam.home)
            .env_remove("BOTCORE_GRANT")
            .output()
    };
    let small = "mount -t tmpfs -o size=400m tmpfs \"$HOME\"";
    if !private(small).is_ok_and(|o| o.status.success()) {
        println!("Skipped: this computer doesn't allow private mounts");
        return;
    }
    // Bot Core keeps 128 MB free. The filler leaves 100.
    let said = private(&format!(
        r#"{small}
        $BOT --bot {SNOW} >/dev/null
        $BOT --bot tell snow-bot TownOffice 4 >/dev/null
        $BOT --bot stop snow-bot >/dev/null
        free=$(df --output=avail -B1M "$HOME" | tail -1)
        fallocate -l $((free - 100))M "$HOME/filler"
        $BOT --bot new other-bot TownOffice Friday snowfall at-least 5 2>&1 || true
        code=0; $BOT --bot tell snow-bot TownOffice 6 2>&1 || code=$?
        echo "code $code"
        $BOT --bot list
        rm "$HOME/filler"
        $BOT --bot check snow-bot
        $BOT --bot tell snow-bot TownOffice 6
        $BOT --bot stop snow-bot"#
    ))
    .unwrap();
    let said = String::from_utf8([said.stdout, said.stderr].concat()).unwrap();
    let (full, after) = said.split_once("code 3\n").expect(&said);
    // Both say so in plain words, and neither leaves anything behind: the
    // list after them has only the bot that was there.
    for (so, then) in [
        ("no bot was made", "type the same line again"),
        ("nothing was recorded", "send the report again"),
    ] {
        let words = format!(
            "The disk is almost full. Bot Core keeps 128 MB free, so {so}. Free up some space, then {then}."
        );
        let full = full.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(full.contains(&words), "{said}");
    }
    assert!(after.starts_with("snow-bot  Stopped\n"), "{said}");
    assert!(after.contains("1 report answered\nNO ·"), "{said}");
    // With room again, the same line works.
    assert!(after.contains("Report TownOffice-2 received"), "{said}");
}

/// A free AI pastes everything it kept after a reset. If the bot is still
/// there, nothing doubles and the answer stays.
#[test]
fn pasting_the_same_lines_again_changes_nothing() {
    let sam = Person::new();
    let lines = [
        SNOW,
        "tell snow-bot NeighborBlog 8",
        "tell snow-bot TownOffice 3 --draft",
        "tell snow-bot TownOffice 4",
        "tell snow-bot TownOffice 6 --replaces TownOffice-2",
    ];
    for line in lines {
        let (said, code) = sam.types(line);
        assert_eq!(code, 0, "{line}\n{said}");
    }
    let (before, _) = sam.types("check snow-bot");
    assert!(before.contains("4 reports answered\nYES"), "{before}");
    for stop in [false, true] {
        if stop {
            sam.sees("stop snow-bot", "has stopped");
        }
        sam.sees(lines[0], "already has this rule");
        for line in &lines[1..] {
            sam.sees(line, "already has this copy");
        }
        // The rule's own unit and other capitals say the same thing too.
        sam.sees("tell snow-bot townoffice 4 Inches", "copy of TownOffice-2");
        assert_eq!(sam.types("check snow-bot").0, before);
    }
    // The office going back to 4 is news, and the reply says how to give it,
    // after telling someone who is only pasting to carry on.
    sam.sees(
        "tell snow-bot TownOffice 4",
        "If the number went back to 4, send a new final that replaces TownOffice-3.",
    );
    sam.sees("tell snow-bot TownOffice 4 --replaces TownOffice-3", "NO ·");
    // Anything that differs is a new report.
    sam.sees("tell snow-bot TownOffice 3", "Report TownOffice-5 received");
    sam.sees("tell snow-bot NeighborBlog 8 cm", "NeighborBlog-2 received");
}

#[test]
fn a_repeated_rule_matches_whatever_the_capitals_of_its_source_and_unit() {
    let sam = Person::new();
    sam.sees(SNOW, "snow-bot is running");
    sam.sees(
        "new snow-bot townoffice MapleHollow-Friday snowfall at-least 5 Inches",
        "already has this rule",
    );
    for other in [
        "new snow-bot TownHall MapleHollow-Friday snowfall at-least 5 inches",
        "new snow-bot TownOffice MapleHollow-Friday snowfall at-least 5 cm",
        "new snow-bot TownOffice MapleHollow-Friday snowfall more-than 5 inches",
    ] {
        sam.refused(other, "already has a different rule");
    }
}

/// Someone who runs every line they were given goes on after a `new` that was
/// refused. Those reports are for a bot that was never made, so the one that
/// has its name must not count them.
#[test]
fn a_report_never_counts_in_a_bot_its_new_line_did_not_make() {
    let sam = Person::new();
    let theirs = "new my-bot Town-Office Maple-Hollow-Friday snowfall at-least 5 inches";
    let refusals = [
        // Another rule, a number it can't take, half a rule, and two rules in one.
        "new my-bot Town-Office Maple-Hollow-Friday rainfall at-least 1 inches",
        "new my-bot Town-Office Maple-Hollow-Friday rainfall at-least 1.5in",
        "new my-bot Town-Office",
        "new my-bot Town-Office Friday rain at-least 5 or at-most 1 inches",
    ];
    // With no bot of that name, a report has nowhere to go.
    for refused in &refusals[1..] {
        sam.types(refused);
        sam.refused("tell my-bot Town-Office 3", "There's no bot named my-bot");
    }
    assert!(!sam.home.join("botcore-bots").exists());
    sam.sees(theirs, "my-bot is running");
    sam.sees("tell my-bot Town-Office 6", "YES ·");
    let (before, _) = sam.types("check my-bot");
    for refused in refusals {
        let (said, code) = sam.types(refused);
        assert_eq!(code, 3, "{refused}\n{said}");
        for report in [
            "tell my-bot Town-Office 3",
            "tell my-bot Town-Office 3 --replaces Town-Office-1",
            "tell my-bot Neighbor 2 --draft",
        ] {
            sam.refused(
                report,
                "Nothing was recorded. Bot Core refused the last “new” command for my-bot. This report might be for another bot, so my-bot is on hold.",
            );
        }
        // Looking, stopping and starting change nothing about that. A look
        // says it's on hold, and gives the line that ends it.
        for look in ["check my-bot", "list"] {
            let (said, code) = sam.types(look);
            assert_eq!(code, 0, "{said}");
            assert!(said.trim_end().ends_with(theirs), "{said}");
            assert!(one_line(&said).contains("my-bot is on hold. Bot Core refused the last “new” command for my-bot. To resume, type the original rule below, then give it your reports."));
        }
        assert!(sam.types("check my-bot").0.starts_with(before.trim_end()));
        sam.sees("list", "my-bot  Running, on hold");
        sam.sees("stop my-bot", "has stopped");
        sam.sees("start my-bot", "running");
        let (said, _) = sam.types("tell my-bot Town-Office 3");
        // The bot's own line comes with the refusal, and ends it.
        assert_eq!(suggested(&said), Some(theirs), "{said}");
        sam.sees(theirs, "already has this rule");
        sam.sees("tell my-bot Town-Office 6", "already has this copy");
        assert_eq!(sam.types("check my-bot").0, before, "{refused}");
    }
    sam.sees("list", "my-bot  Running");
    assert_eq!(sam.types("list").0.lines().count(), 1);
    // The new rule gets its own reports under its own name.
    sam.sees(
        "new rain-bot Town-Office Maple-Hollow-Friday rainfall at-least 1 inches",
        "rain-bot is running",
    );
    sam.sees("tell rain-bot Town-Office 3", "YES ·");
    sam.sees("tell my-bot Town-Office 3", "REVIEW ·");
}

/// A Mac and Windows open one folder for My-Bot and my-bot, so they're one bot
/// everywhere, and a report for either counts in it.
#[test]
fn capitals_do_not_make_another_bot() {
    let sam = Person::new();
    let rule = "Town-Office Friday snowfall at-least 5 inches";
    sam.sees(&format!("new My-Bot {rule}"), "My-Bot is running");
    sam.sees(
        &format!("new my-bot {rule}"),
        "My-Bot already has this rule.",
    );
    sam.sees("tell MY-BOT Town-Office 6", "YES ·");
    sam.sees("check my-bot", "YES ·");
    let (said, code) = sam.types("new my-bot Town-Office Friday rain at-least 1 inches");
    let said = one_line(&said);
    assert_eq!(code, 3, "{said}");
    assert!(
        said.contains("My-Bot already has a different rule. my-bot is the same name with different capital letters. Nothing changed."),
        "{said}"
    );
    sam.refused(
        "tell my-bot Town-Office 2",
        "This report might be for another bot, so My-Bot is on hold.",
    );
    sam.sees(&format!("new my-bot {rule}"), "already has this rule");
    sam.sees("tell my-bot Town-Office 6", "already has this copy");
    assert_eq!(sam.types("list").0.trim(), "My-Bot  Running");
    let bots = fs::read_dir(sam.home.join("botcore-bots")).unwrap();
    assert_eq!(bots.count(), 1);
    // Sent at the same moment, one of the two is made and the other is refused.
    for i in 0..6 {
        let twins = [
            format!("new Pair-{i} {rule}"),
            format!("new pair-{i} {rule} "),
        ];
        let made = thread::scope(|s| {
            let sent = twins.each_ref().map(|line| s.spawn(|| sam.types(line)));
            sent.map(|one| one.join().unwrap())
        });
        let list = sam.types("list").0.to_lowercase();
        assert_eq!(list.matches(&format!("pair-{i}")).count(), 1, "{made:?}");
    }
    // Its own name never gets the sentence about capitals.
    let (said, _) = sam.types("new My-Bot Town-Office Friday rain at-least 1 inches");
    assert!(!said.contains("capitals"), "{said}");
}

/// Two `new` lines that both found the name free, spelled in different
/// capitals. The second is a line for the first one's bot, so with another
/// rule it holds that bot, and its next report counts nowhere.
#[test]
fn two_spellings_sent_at_once_never_share_a_report() {
    let sam = Person::new();
    let bots = sam.home.join("botcore-bots");
    fs::create_dir(&bots).unwrap();
    let snow = "Town-Office Friday snowfall at-least 5 inches";
    let rain = "Town-Office Friday rain at-least 1 inches";
    for (i, second) in [rain, snow, rain, snow].into_iter().enumerate() {
        let names = [format!("two-{i}"), format!("Two-{i}")];
        let lines = [
            format!("new {} {snow}", names[0]),
            format!("new {} {second}", names[1]),
        ];
        // Both wait here, so both have looked for the name and found it free.
        let turn = fs::File::open(&bots).unwrap();
        turn.lock().unwrap();
        let said = thread::scope(|s| {
            let sent = lines.each_ref().map(|line| s.spawn(|| sam.types(line)));
            thread::sleep(std::time::Duration::from_millis(700));
            drop(turn);
            sent.map(|one| one.join().unwrap())
        });
        if second == snow {
            assert!(said.iter().all(|(_, code)| *code == 0), "{said:?}");
            sam.sees(&format!("tell {} Town-Office 6", names[1]), "YES ·");
            continue;
        }
        let lost = said.iter().position(|(_, code)| *code == 3).unwrap();
        let made = &names[1 - lost];
        assert!(
            one_line(&said[lost].0).contains(&format!(
                "{made} already has a different rule. {} is the same name",
                names[lost]
            )),
            "{said:?}"
        );
        sam.refused(
            &format!("tell {} Town-Office 3", names[lost]),
            &format!("This report might be for another bot, so {made} is on hold."),
        );
        assert!(sam.types(&format!("check {made}")).0.contains("No answer"));
    }
}

/// An older program on Linux could make two bots whose names differ only in
/// capitals. Each still answers to its own name, and a third spelling asks.
#[test]
fn a_third_spelling_of_two_old_bots_asks_which() {
    let sam = Person::new();
    let bots = sam.home.join("botcore-bots");
    sam.sees("new Twin-Bot Office Friday rain at-least 1", "is running");
    sam.sees("stop Twin-Bot", "has stopped");
    fs::rename(bots.join("Twin-Bot"), bots.join("kept")).unwrap();
    sam.sees("new twin-bot Office Friday snow at-least 5", "is running");
    fs::rename(bots.join("kept"), bots.join("Twin-Bot")).unwrap();
    for line in [
        "tell TWIN-BOT Office 3",
        "check TWIN-BOT",
        "stop TWIN-BOT",
        "start TWIN-BOT",
        "record TWIN-BOT",
        "new TWIN-BOT Office Friday snow at-least 5",
        "new TWIN-BOT Office Friday wind at-least 5",
    ] {
        sam.refused(
            line,
            "You have 2 bots whose names differ only in capital letters. Nothing was changed. Use the exact capitals shown below in every line. ./botcore --bot check Twin-Bot ./botcore --bot check twin-bot",
        );
    }
    sam.sees("tell twin-bot Office 3", "NO ·");
    sam.sees("tell Twin-Bot Office 3", "YES ·");
}

/// The line that ends the wait makes the same rule again, whatever it says.
#[test]
fn a_refused_report_comes_with_the_line_that_made_its_bot() {
    let sam = Person::new();
    for (name, rule) in [
        ("range", "Station Friday high between 40 and 45 degrees"),
        ("cold", "Station Night low less-than -3 degrees"),
        ("price", "BoxOffice Saturday price at-most 40"),
        ("goals", "League Pine-Harbor goals more-than 2 goals"),
        ("acts", "Festival Minute-6 acts exactly 10 acts"),
        (
            "stage",
            "RiverOffice Monday stage more-than 7.5 and at-most 9 feet",
        ),
    ] {
        let line = format!("new {name} {rule}");
        sam.sees(&line, "is running");
        sam.refused(
            &format!("new {name} A B c at-least 1"),
            "already has a different rule",
        );
        let (said, code) = sam.types(&format!("tell {name} Station 41"));
        assert_eq!(code, 3, "{said}");
        let own = suggested(&said).unwrap().to_owned();
        sam.sees(&own, "already has this rule");
        sam.sees(&format!("tell {name} Station +41"), "received");
        sam.sees(&line, "already has this rule");
    }
}

/// What nobody should ever read: how a bot keeps 5.5.
fn plainly(said: &str) {
    for word in ["tenths", "hundredths", "1e-"] {
        assert!(!said.contains(word), "{word} in\n{said}");
    }
}

/// A rule and a report are typed and shown as people say them, with a decimal
/// or without one. 6 against a rule of 5.5 is 6.
#[test]
fn a_number_is_typed_and_shown_as_it_was_said() {
    let sam = Person::new();
    for (name, rule, shown, reports) in [
        (
            "goals-bot",
            "League Pine-Harbor-Saturday goals more-than 5.5 goals",
            "more than 5.5 goals",
            &[
                ("6", "6", "YES"),
                ("5.5", "5.5", "NO"),
                ("5", "5", "NO"),
                ("5.50001", "5.50001", "YES"),
            ][..],
        ),
        (
            "over-bot",
            "League Sunday goals more-than 2.5",
            "more than 2.5",
            &[("2", "2", "NO"), ("3.0", "3", "YES"), ("3", "", "")],
        ),
        (
            "under-bot",
            "League Sunday points less-than 220.5 points",
            "less than 220.5 points",
            &[
                ("221", "221", "NO"),
                ("220", "220", "YES"),
                ("220.5 points", "220.5", "NO"),
            ],
        ),
        (
            "snow-bot",
            "Town-Office Friday snowfall at-least 5 inches",
            "at least 5 inches",
            &[
                ("4.5", "4.5", "NO"),
                ("5.0", "5", "YES"),
                ("4.99999", "4.99999", "NO"),
            ],
        ),
        (
            "cold-bot",
            "Station Night low at-most −10.5 degrees",
            "at most -10.5 degrees",
            &[
                ("-11", "-11", "YES"),
                ("-10.4", "-10.4", "NO"),
                ("-10.50", "-10.5", "YES"),
                ("-.5", "-0.5", "NO"),
            ],
        ),
        (
            "rate-bot",
            "Bank Noon rate at-least 1.0845 dollars",
            "at least 1.0845 dollars",
            &[("1.08449", "1.08449", "NO"), ("1.08451", "1.08451", "YES")],
        ),
        (
            "coin-bot",
            "Exchange Noon price exactly 0.00001234 coins",
            "exactly 0.00001234 coins",
            &[
                ("0.00001234", "0.00001234", "YES"),
                ("0.0000123", "0.0000123", "NO"),
                ("0", "0", "NO"),
            ],
        ),
        (
            "cpi-bot",
            "Bureau November cpi between 0.25 and 0.3 percent",
            "between 0.25 and 0.3 percent",
            &[
                ("0.3", "0.3", "YES"),
                ("0.2", "0.2", "NO"),
                ("0.25", "0.25", "YES"),
                ("0.31", "0.31", "NO"),
            ],
        ),
        (
            "money-bot",
            "Bureau Year output at-least 25000000000000 dollars",
            "at least 25000000000000 dollars",
            &[
                ("24999999999999", "24999999999999", "NO"),
                ("30000000000000", "30000000000000", "YES"),
            ],
        ),
    ] {
        sam.sees(&format!("new {name} {rule}"), &format!("· {shown}\n"));
        let source = rule.split(' ').next().unwrap();
        for (n, (typed, number, verdict)) in reports.iter().enumerate() {
            let fix = match n {
                0 => String::new(),
                n => format!(" --replaces {source}-{n}"),
            };
            let line = format!("tell {name} {source} {typed}{fix}");
            let (said, code) = sam.types(&line);
            if verdict.is_empty() {
                // 3 after 3.0, which it replaces with the same number.
                continue;
            }
            assert_eq!(code, 0, "{line}\n{said}");
            let unit = shown
                .rsplit(' ')
                .next()
                .filter(|u| u.starts_with(|c: char| c.is_ascii_alphabetic()));
            let amount = unit.map_or(number.to_string(), |u| format!("{number} {u}"));
            assert!(
                said.contains(&format!("received. Final · {amount}")),
                "{line}\n{said}"
            );
            assert!(
                said.contains(&format!("\n{verdict} · {source}")),
                "{line}\n{said}"
            );
            let why = format!("{source} reported {amount}. The rule requires {shown}.");
            assert!(one_line(&said).contains(&why), "{line}\n{said}");
            plainly(&said);
        }
        for look in ["check", "record", "stop", "start"] {
            let (said, code) = sam.types(&format!("{look} {name}"));
            assert_eq!(code, 0, "{said}");
            plainly(&said);
        }
        let (said, _) = sam.types(&format!("record {name}"));
        assert!(
            one_line(&said).contains(&format!(
                " is {shown}. If just one final report matches and it says "
            )),
            "{said}"
        );
        sam.sees(&format!("new {name} {rule}"), "already has this rule");
    }
    // Two that disagree, and the same one twice.
    sam.sees(
        "new two-bot Office Friday rain at-least 0.5 inches",
        "is running",
    );
    sam.sees("tell two-bot Office 0.4", "NO ·");
    let (said, _) = sam.types("tell two-bot Office 6");
    assert!(
        said.contains("Final reports disagree (0.4 and 6)."),
        "{said}"
    );
    assert_eq!(
        suggested(&said),
        Some("tell two-bot Office 6 --replaces Office-1")
    );
    sam.sees("check two-bot", "\nOffice-1 says 0.4\nOffice-2 says 6\n");
    sam.sees(
        "tell two-bot Office 0.40",
        "already has this copy of Office-1",
    );
    // Another unit is set aside with its own number.
    sam.sees("tell two-bot Office 1.25 cm", "Final · 1.25 cm");
    sam.refused(
        "tell two-bot Office 0.12345678",
        "Nothing was recorded. This bot keeps 5 decimal places. It can't accept 0.12345678.",
    );
    sam.refused(
        "tell two-bot Office 999999999999999",
        "Nothing was recorded. 999999999999999 is too long for this bot. Check the number.",
    );
}

/// A range can leave an end out, and it's shown the way it was typed.
#[test]
fn a_range_can_leave_an_end_out() {
    let sam = Person::new();
    for (i, (typed, shown, counts, yes, no)) in [
        (
            "more-than 40 and at-most 45",
            "more than 40 and at most 45",
            "45 counts. 40 doesn't.",
            ["40.1", "45"],
            ["40", "45.1"],
        ),
        (
            "at-least 40 but less-than 45",
            "at least 40 and less than 45",
            "40 counts. 45 doesn't.",
            ["40", "44.99"],
            ["39.9", "45"],
        ),
        (
            "less-than 45.5 and more-than 40.5",
            "more than 40.5 and less than 45.5",
            "40.5 and 45.5 don't count.",
            ["41", "45"],
            ["40.5", "45.5"],
        ),
        (
            "more-than -1 and less-than 0",
            "more than -1 and less than 0",
            "-1 and 0 don't count.",
            ["-0.5", "-0.01"],
            ["-1", "0"],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let line = format!("new part-{i} Station Friday high {typed} degrees");
        sam.sees(&line, &format!("· {shown} degrees\n"));
        let mut n = 0;
        for (values, verdict) in [(yes, "YES"), (no, "NO")] {
            for value in values {
                let fix = if n == 0 {
                    String::new()
                } else {
                    format!(" --replaces Station-{n}")
                };
                let (said, code) = sam.types(&format!("tell part-{i} Station {value}{fix}"));
                n += 1;
                assert_eq!(code, 0, "{said}");
                assert!(
                    said.contains(&format!("\n{verdict} · Station")),
                    "{typed}, {value}\n{said}"
                );
                let why = format!(
                    "reported {value} degrees. The rule requires {shown} degrees. {counts}"
                );
                assert!(one_line(&said).contains(&why), "{typed}, {value}\n{said}");
                plainly(&said);
            }
        }
        let (said, _) = sam.types(&format!("record part-{i}"));
        assert!(
            one_line(&said).contains(&format!(
                " is {shown} degrees. If just one final report matches"
            )),
            "{said}"
        );
        plainly(&said);
        sam.sees(&line, "already has this rule");
        let both = format!("new part-{i} Station Friday high between 40 and 45 degrees");
        sam.refused(&both, "already has a different rule");
        // The line that ends the wait makes the same range.
        let (said, _) = sam.types(&format!("tell part-{i} Station 41"));
        let own = suggested(&said).unwrap().to_owned();
        sam.sees(&own, "already has this rule");
    }
}

/// Before 4.5 worked, people wrote it as 45 tenths of an inch. Those bots and
/// lines answer as they did, and show the plain number.
#[test]
fn a_bot_made_in_tenths_answers_as_it_did_in_plain_numbers() {
    let sam = Person::new();
    let line = "new old-bot River-Office Monday stage at-least 75 tenths of a foot";
    sam.had(
        r#"{"project":"old-bot","unit":"tenths-of-a-foot","rule":{"source":"River-Office",
        "event":"Monday","measure":"stage","comparison":"at-least","target":75}}"#,
    );
    sam.sees(line, "already has this rule");
    sam.sees(&line.replace("old-bot", "new-bot"), "· at least 7.5 feet\n");
    for name in ["old-bot", "new-bot"] {
        // 74 may be 74 or 7.4. Nobody finds out which from a wrong answer.
        sam.asks_first(
            &format!("tell {name} River-Office 74"),
            "Your bot uses 75 for 7.5, so it would read 74 as 7.4. If the report said 74, send 74.0. If it said 7.4, send 7.4.",
            &[
                &format!("tell {name} River-Office 74.0"),
                &format!("tell {name} River-Office 7.4"),
            ],
        );
        let (said, _) = sam.types(&format!("tell {name} River-Office 7.4"));
        assert!(said.contains("Final · 7.4 feet\n\nNO ·"), "{said}");
        // It has that one now, so 74 is a repeat of it.
        sam.sees(
            &format!("tell {name} River-Office 74"),
            "already has this copy",
        );
        sam.sees(
            &format!("tell {name} River-Office 8.0 --replaces River-Office-1"),
            "YES ·",
        );
        let (said, _) = sam.types(&format!(
            "tell {name} River-Office 0.8 --replaces River-Office-2"
        ));
        assert!(said.contains("Final · 0.8 feet"), "{said}");
        // What it shows can be typed again as it is.
        let (said, _) = sam.types(&format!(
            "tell {name} River-Office 8.0 --replaces River-Office-3"
        ));
        assert!(
            said.contains("Final · 8.0 feet") && said.contains("YES ·"),
            "{said}"
        );
        assert!(!said.contains("own line"), "{said}");
        // 7 feet could be 7 or 0.7 here. It was set aside before, and still is.
        let (said, _) = sam.types(&format!("tell {name} River-Office 7 feet"));
        assert!(
            said.contains("YES ·") && said.contains("(other unit)"),
            "{said}"
        );
        assert!(
            one_line(&said).contains(
                "so 7 feet could mean 7 or 0.7. This report didn't count. Send it again as 7.0 or 0.7."
            ),
            "{said}"
        );
        let (said, _) = sam.types(&format!("tell {name} River-Office 7.0 feet"));
        assert!(
            said.contains("Final reports disagree (8.0 and 7.0)"),
            "{said}"
        );
        for look in ["check", "record"] {
            let (said, _) = sam.types(&format!("{look} {name}"));
            assert!(said.contains("at least 7.5 feet"), "{said}");
            assert!(!said.contains("tenths"), "{said}");
        }
        sam.refused(&format!("tell {name} River-Office 7.55"), "Nothing was recorded. This bot keeps 1 decimal place. It can't accept 7.55. Check the number against the original report. To use decimals, make a bot with another name,");
        // The bot shows 7.5 feet, so that's this bot too. It says how it reads.
        let reads = "Your bot uses 75 for 7.5. It reads 6 as 0.6 and 6.0 as 6. To type plain numbers, make a new bot with a different name.";
        for own in [
            line,
            "new old-bot river-office Monday stage at-least 7.5 Feet",
        ] {
            let (said, code) = sam.types(&own.replace("old-bot", name));
            assert_eq!(code, 0, "{said}");
            assert!(one_line(&said).contains("already has this rule"), "{said}");
            assert!(one_line(&said).contains(reads), "{said}");
            assert!(
                said.contains("new ANOTHER-NAME River-Office Monday stage at-least 7.5 feet"),
                "{said}"
            );
        }
        sam.refused(
            &format!("new {name} River-Office Monday stage at-least 7.6 feet"),
            "already has a different rule",
        );
        sam.sees(&line.replace("old-bot", name), "already has this rule");
    }
    // Made again as it says, 74 is 74.
    let plain = "new plain-bot River-Office Monday stage at-least 7.5 feet";
    let (said, _) = sam.types(plain);
    assert!(
        said.contains("· at least 7.5 feet") && !said.contains("own line"),
        "{said}"
    );
    sam.sees("tell plain-bot River-Office 74", "Final · 74 feet\n\nYES ·");
    // And a line in tenths isn't that bot's. Its 74 is meant as 7.4.
    let (said, code) = sam.types(&line.replace("old-bot", "plain-bot"));
    assert_eq!((code, suggested(&said)), (3, Some(plain)), "{said}");
    assert!(
        one_line(&said).starts_with("The saved rule for plain-bot uses 7.5. This line uses 75. Nothing changed. To avoid reading a report the wrong way, plain-bot is on hold."),
        "{said}"
    );
    sam.refused("tell plain-bot River-Office 74", "Nothing was recorded.");
    sam.sees(plain, "already has this rule");
    sam.refused(
        "new tens-bot A B c at-least 7.5 tenths-of-a-foot",
        "Write the number and its unit as people say them, such as at-least 4.5 feet.",
    );
}

/// Older versions cut some numbers in two and kept the rest as the unit. Those
/// bots say so and how to make them again. A line that's refused puts one on
/// hold, and the line it gives always ends that.
#[test]
fn no_bot_waits_for_a_line_that_is_refused() {
    let sam = Person::new();
    for (name, comparison, target, unit, cut, again) in [
        (
            "tall-bot",
            "at-least",
            5,
            "feet-6-inches",
            "tall-bot checks only “at least 5”. It reads “feet-6-inches” as a unit. To check all of it in inches, make a new bot, then give it your reports.",
            "at-least 66 inches",
        ),
        (
            "ride-bot",
            "less-than",
            4,
            "hours-45-minutes",
            "ride-bot checks only “less than 4”.",
            "less-than 285 minutes",
        ),
        (
            "baby-bot",
            "more-than",
            7,
            "lb-8-oz",
            "baby-bot checks only “more than 7”.",
            "more-than 120 ounces",
        ),
        (
            "cake-bot",
            "exactly",
            3,
            "1-2-cups",
            "cake-bot checks only “exactly 3”. It reads “1-2-cups” as a unit.",
            "exactly 3.5 cups",
        ),
        (
            "shop-bot",
            "at-most",
            12,
            "345.6-dollars",
            "shop-bot checks only “at most 12”.",
            "at-most 12345.6 dollars",
        ),
        // Taken for both ends of a range that it doesn't check.
        (
            "warm-bot",
            "at-least",
            40,
            "and-at-most-45-degrees",
            "warm-bot checks only “at least 40”. It reads “at most 45” as a unit.",
            "between 40 and 45 degrees",
        ),
        // Nothing to say about these two. They still come off hold.
        ("vote-bot", "at-least", 6, "for-3-against", "", ""),
        ("snow-bot", "at-least", 5, "inches", "", ""),
    ] {
        sam.had(&format!(
            r#"{{"project":"{name}","unit":"{unit}","rule":{{"source":"Office","event":"Friday","measure":"amount","comparison":"{comparison}","target":{target}}}}}"#
        ));
        let own = format!("new {name} Office Friday amount {comparison} {target} {unit}");
        let made = format!("./botcore --bot new {name}-2 Office Friday amount {again}");
        let says = |said: &str| {
            assert!(one_line(said).contains(cut), "{name}\n{said}");
            assert!(cut.is_empty() || said.contains(&made), "{name}\n{said}");
        };
        for command in [format!("check {name}"), format!("tell {name} Office 90")] {
            says(&sam.types(&command).0);
        }
        // Whatever put it on hold, every screen gives the line that ends it.
        sam.refused(&format!("new {name} Office Friday amount at-least"), "");
        for (command, code) in [
            (format!("tell {name} Office 91"), 3),
            (format!("check {name}"), 0),
            ("list".into(), 0),
        ] {
            let (said, got) = sam.types(&command);
            assert_eq!(got, code, "{command}\n{said}");
            says(&said);
            let line = said.lines().find(|l| l.contains(&format!("new {name} ")));
            assert_eq!(
                line,
                Some(format!("./botcore --bot {own}").as_str()),
                "{said}"
            );
        }
        let (said, code) = sam.types(&own);
        assert_eq!(code, 0, "{own}\n{said}");
        assert!(said.contains("already has this rule"), "{said}");
        says(&said);
        sam.sees(&format!("tell {name} Office 91"), "received");
        if !cut.is_empty() {
            sam.sees(&made.replace("./botcore --bot ", ""), "is running");
        }
    }
    // The spaced line people kept is still refused. It means the whole number.
    sam.refused(
        "new tall-bot Office Friday amount at-least 5 feet 6 inches",
        "Write 66 instead of 5 feet 6 inches",
    );
    // A new bot is never made from a cut number.
    for (cut, write) in [
        ("exactly 3 1-2-cups", "exactly 3.5 cups."),
        ("at-most 12 345.6-dollars", "at-most 12345.6 dollars."),
        ("at-most 12 345-dollars", "at-most 12345 dollars."),
    ] {
        sam.refused(
            &format!("new other-bot Office Friday amount {cut}"),
            &format!("To check the full amount, write {write}"),
        );
    }
    for (name, unit) in [
        ("laps-bot", "100-meter-laps"),
        ("shot-bot", "3-point-shots"),
    ] {
        let (said, _) = sam.types(&format!(
            "new {name} Office Friday amount at-least 5 {unit}"
        ));
        assert!(said.contains(&format!("at least 5 {unit}\n")), "{said}");
        assert!(!said.contains("as a unit"), "{said}");
    }
}

/// Two finals that disagree leave two corrections, and check has both lines.
#[test]
fn review_gives_each_correction_as_a_whole_line() {
    let sam = Person::new();
    sam.sees(
        "new donor-bot Charity Sunday donors at-least 99.5 donors",
        "is running",
    );
    sam.sees("tell donor-bot Charity 97", "NO ·");
    sam.sees("tell donor-bot Charity 103.5", "REVIEW ·");
    let (said, _) = sam.types("check donor-bot");
    let lines = "\
If 103.5 corrects 97, send it again and say so.
./botcore --bot tell donor-bot Charity 103.5 --replaces Charity-1
If 97 corrects 103.5, send it again and say so.
./botcore --bot tell donor-bot Charity 97 --replaces Charity-2
";
    assert!(said.contains(lines), "{said}");
    sam.sees(suggested(&said).unwrap(), "YES ·");
    // With three, only the person can say which ones are wrong.
    sam.sees("tell donor-bot Charity 90", "REVIEW ·");
    let (said, _) = sam.types("check donor-bot");
    assert!(said.contains("NUMBER --replaces ID"), "{said}");
}

/// Days are a unit of time, and one of anything is one.
#[test]
fn days_count_as_time_and_one_hour_is_not_one_hours() {
    let sam = Person::new();
    for (name, rule) in [
        ("day-bot", "wait at-most 3 days"),
        ("two-day-bot", "wait less-than 48 hours"),
        ("work-bot", "worked at-least 40 hours"),
        ("minute-bot", "ride less-than 60 minutes"),
        ("snow-bot", "snow at-least 5 inches"),
    ] {
        sam.sees(&format!("new {name} Office Friday {rule}"), "is running");
    }
    for (said, says, ways) in [
        (
            "tell day-bot Office 72",
            "This bot would read 72 as 72 days. If the report said 72 hours, send 3. If 72 days is right, send 72 days.",
            ["tell day-bot Office 3", "tell day-bot Office 72 days"],
        ),
        (
            "tell two-day-bot Office 2",
            "This bot would read 2 as 2 hours. If the report said 2 days, send 48. If 2 hours is right, send 2 hours.",
            [
                "tell two-day-bot Office 48",
                "tell two-day-bot Office 2 hours",
            ],
        ),
        (
            "tell minute-bot Office 1",
            "This bot would read 1 as 1 minute. If the report said 1 hour, send 60. If 1 minutes is right,",
            [
                "tell minute-bot Office 60",
                "tell minute-bot Office 1 minutes",
            ],
        ),
    ] {
        sam.asks_first(said, says, &ways);
    }
    sam.reads(
        "tell snow-bot Office 6 inches of snow",
        "This bot counts inches, so it set “6 inches of snow” aside. Send it again as 6.",
    );
    // Two hours of a 40-hour week are two hours.
    let (said, _) = sam.types("tell work-bot Office 2");
    assert!(!said.contains("If the report"), "{said}");
    sam.refused(
        "tell day-bot Office 1 day 12 hours",
        "Write 1.5 instead of 1 day 12 hours.",
    );
    sam.refused(
        "tell day-bot Office 3:58",
        "3:58 gives two numbers. A report needs one.",
    );
    let (said, _) = sam.types("new bare-bot Office Friday duration-in-days at-least 4");
    assert!(
        one_line(&said).contains("Make a new bot. Put days, hours, minutes or seconds"),
        "{said}"
    );
    assert!(
        said.lines().all(|l| l.starts_with("./") || l.len() <= 80),
        "{said}"
    );
}

/// A bot an older Bot Core made with whole numbers keeps its line, its answers
/// and its reports. A decimal is one thing it can't take, and it says what to do.
#[test]
fn a_bot_made_before_decimals_carries_on() {
    let sam = Person::new();
    sam.had(
        r#"{"project":"snow-bot","unit":"inches","rule":{"source":"TownOffice",
        "event":"MapleHollow-Friday","measure":"snowfall","comparison":"at-least","target":5}}"#,
    );
    sam.had(
        r#"{"project":"range-bot","rule":{"source":"Station","event":"Friday",
        "measure":"high","comparison":"between","target":41,"to":45}}"#,
    );
    sam.sees(SNOW, "already has this rule");
    sam.sees(
        "new range-bot Station Friday high more-than 40 and at-most 45",
        "already has this rule",
    );
    sam.sees(
        "new range-bot Station Friday high between 41 and 45",
        "already has this rule",
    );
    sam.refused(
        "new range-bot Station Friday high between 40 and 45",
        "already has a different rule",
    );
    sam.sees("tell snow-bot TownOffice 6", "Final · 6 inches\n\nYES ·");
    sam.sees("tell snow-bot TownOffice 6.0", "already has this copy");
    let (said, code) = sam.types("tell snow-bot TownOffice 4.5");
    assert_eq!(code, 3, "{said}");
    let again =
        "./botcore --bot new ANOTHER-NAME TownOffice MapleHollow-Friday snowfall at-least 5 inches";
    assert!(one_line(&said).starts_with("Nothing was recorded. This bot takes whole numbers only. It can't accept 4.5. Check the number against the original report. To use decimals, make a bot with another name,"), "{said}");
    assert!(said.contains(again), "{said}");
    sam.sees(&again.replace("./botcore --bot ", ""), "is running");
    sam.sees("tell ANOTHER-NAME TownOffice 4.5", "NO ·");
}

/// A line the bot offers never records something the person didn't type.
#[test]
fn a_suggested_line_repeats_only_what_was_typed() {
    let sam = Person::new();
    sam.sees(SNOW, "snow-bot is running");
    sam.sees("tell snow-bot TownOffice 4", "NO ·");
    let (said, _) = sam.types("tell snow-bot TownOffice 5 inches");
    let kept = "tell snow-bot TownOffice 5 inches --replaces TownOffice-1";
    assert_eq!(suggested(&said), Some(kept), "{said}");
    // These three are set aside, so none of them can settle the conflict. The
    // first comes with its line in inches, and that one can't either.
    for (line, offers) in [
        (
            "tell snow-bot TownOffice 6 cm",
            Some("tell snow-bot TownOffice 2.36"),
        ),
        ("tell snow-bot TownOffice 6 --draft", None),
        ("tell snow-bot NeighborBlog 6", None),
    ] {
        let (said, code) = sam.types(line);
        assert_eq!(code, 0, "{line}\n{said}");
        assert!(said.contains("REVIEW · TownOffice"), "{line}\n{said}");
        assert_eq!(suggested(&said), offers, "{line}\n{said}");
    }
    // The offered line names a final that says something else.
    let (said, _) = sam.types("tell snow-bot TownOffice 5 --replaces TownOffice-1");
    assert!(said.contains("YES · TownOffice"), "{said}");
    assert_eq!(suggested(&said), None, "{said}");
    let (said, _) = sam.types("tell snow-bot TownOffice 9");
    let fix = suggested(&said).unwrap();
    assert_eq!(fix, "tell snow-bot TownOffice 9 --replaces TownOffice-2");
    // Running a line from a refusal, exactly as printed, records nothing.
    let answers = |sam: &Person| sam.types("check snow-bot --json").0;
    let before = answers(&sam);
    for line in [
        "tell snow-bot",
        "tell snow-bot 6",
        "tell snow-bot TownOffice 6 ???",
        "tell snow-bot TownOffice 6 cm --replaces",
        "tell snow-bot TownOffice 6 --draft --replaces",
    ] {
        let (said, code) = sam.types(line);
        assert_eq!(code, 3, "{line}\n{said}");
        if let Some(offered) = suggested(&said) {
            sam.types(offered);
        }
        assert_eq!(answers(&sam), before, "{line}\n{said}");
    }
    // Except the person's own number, written the way the bot takes it.
    for (typed, line) in [("4.5in", "4.5"), ("1,2", "1.2")] {
        let (said, code) = sam.types(&format!("tell snow-bot TownOffice {typed}"));
        assert_eq!(code, 3, "{typed}\n{said}");
        let line = format!("tell snow-bot TownOffice {line}");
        assert_eq!(suggested(&said), Some(&*line), "{typed}\n{said}");
        assert_eq!(answers(&sam), before, "{typed}\n{said}");
    }
    // The line repeats a decimal too.
    let (said, _) = sam.types("tell snow-bot TownOffice 4.5");
    let fix = suggested(&said).unwrap();
    assert!(
        fix.starts_with("tell snow-bot TownOffice 4.5 --replaces "),
        "{said}"
    );
    let (said, _) = sam.types("tell snow-bot TownOffice 1,2");
    assert!(!said.contains("12"), "{said}");
}

#[test]
fn a_correction_that_cannot_count_says_why() {
    let sam = Person::new();
    sam.sees(SNOW, "snow-bot is running");
    sam.sees("tell snow-bot TownOffice 3 --draft", "WAIT ·");
    sam.sees("tell snow-bot TownOffice 4", "NO ·");
    sam.sees(
        "tell snow-bot TownOffice 6 --replaces TownOffice-2",
        "YES ·",
    );
    sam.refused(
        "tell snow-bot TownOffice 7 --replaces TownOffice-2",
        "already replaced by TownOffice-3. To correct it again, replace\nTownOffice-3.",
    );
    sam.sees(
        "tell snow-bot TownOffice 7 --replaces TownOffice-3",
        "YES ·",
    );
    // A chain of corrections leads to the one in force.
    sam.refused(
        "tell snow-bot TownOffice 8 --replaces TownOffice-2",
        "already replaced by TownOffice-4",
    );
    sam.refused(
        "tell snow-bot TownOffice 8 --replaces TownOffice-1",
        "TownOffice-1 never counted",
    );
    for line in [
        "tell snow-bot NeighborBlog 8 --replaces TownOffice-4",
        "tell snow-bot TownOffice 8 cm --replaces TownOffice-4",
        "tell snow-bot TownOffice 8 --draft --replaces TownOffice-4",
    ] {
        sam.refused(
            line,
            "A correction must be a final report from TownOffice that matches the rule.",
        );
    }
    sam.sees("check snow-bot", "4 reports answered\nYES");
}

#[test]
fn a_named_bot_leaves_the_file_form_and_assigned_projects_alone() {
    let sam = Person::new();
    sam.sees(SNOW, "snow-bot is running");
    // The file form still needs its own home, and a rule file is never a name.
    let (said, code) = sam.types("start rule.json --text");
    assert_eq!(code, 3);
    assert!(said.contains("Choose a private project folder"), "{said}");
    // The same bot answers the file form when its folder is the home.
    let bot = sam.home.join("botcore-bots/snow-bot");
    let (said, code) = sam.runs(
        sam.command()
            .env("BOTCORE_HOME", &bot)
            .args(["--bot", "check"]),
    );
    assert_eq!(code, 0, "{said}");
    let v: V = serde_json::from_str(&said).unwrap();
    assert_eq!(v["bot"], "snow-bot");
    // Someone working under a grant can't reach the owner's bots by name, or
    // learn their names. A grant that's set but empty is still not the owner.
    for grant in ["g-1", ""] {
        for line in [
            "check snow-bot",
            "tell snow-bot TownOffice 9",
            "record snow-bot",
            "stop snow-bot",
            "start snow-bot",
            "new other-bot TownOffice Friday snowfall at-least 5",
            "list",
        ] {
            let mut run = sam.command();
            run.env("BOTCORE_GRANT", grant).arg("--bot");
            let (said, code) = sam.runs(run.args(line.split(' ')));
            assert_eq!(code, 3, "{grant:?} {line}: {said}");
            assert!(said.contains("belong to the owner"), "{line}: {said}");
        }
        for line in ["check", "stop", "start"] {
            let mut run = sam.command();
            let (said, code) = sam.runs(run.env("BOTCORE_GRANT", grant).args(["--bot", line]));
            assert_eq!(code, 3, "{grant:?} {line}: {said}");
            assert!(!said.contains("snow-bot"), "{line}: {said}");
        }
    }
    assert!(!sam.home.join("botcore-bots/other-bot").exists());
    sam.sees("check snow-bot", "running in the background");
    sam.sees("check snow-bot", "No answer yet");
}

/// Windows can't make a folder with a device's name, so no bot takes one.
#[test]
fn a_bot_never_takes_a_windows_device_name() {
    let sam = Person::new();
    let rule = "TownOffice Friday snowfall at-least 5 inches";
    let numbered = (1..=9).flat_map(|n| [format!("COM{n}"), format!("lpt{n}")]);
    let named = [
        "CON", "NUL", "AUX", "PRN", "con", "Nul", "con.txt", "LPT1.bot",
    ];
    for name in named.map(str::to_owned).into_iter().chain(numbered) {
        for line in [
            format!("new {name} {rule}"),
            format!("tell {name} TownOffice 6"),
            format!("check {name}"),
        ] {
            let (said, code) = sam.types(&line);
            assert_eq!(code, 3, "{line}: {said}");
            assert!(said.contains(&format!("my-{name}")), "{line}: {said}");
        }
    }
    assert!(!sam.home.join("botcore-bots").exists());
    // Names that only look like them are fine.
    for name in ["con-bot", "com10", "lpt", "console"] {
        sam.sees(&format!("new {name} {rule}"), &format!("{name} is running"));
    }
}

#[test]
fn millions_and_thousands_are_worked_out() {
    let sam = Person::new();
    for (name, rule) in [
        ("film-bot", "gross at-least 100 million-dollars"),
        ("cash-bot", "gross at-least 100000000 dollars"),
        ("jobs-bot", "jobs at-least 250 thousand-jobs"),
        ("step-bot", "steps at-least 10000 steps"),
        ("run-bot", "distance at-least 5 km"),
    ] {
        sam.sees(&format!("new {name} Studio Friday {rule}"), "is running");
    }
    for (said, says) in [
        ("film-bot Studio $98.4M", "This bot counts million dollars."),
        ("film-bot Studio $0.1B", "Write 100 instead of $0.1B."),
        ("film-bot Studio 98.4m-dollars", "98.4m"),
        (
            "cash-bot Studio $98.4M",
            "Write 98400000 instead of $98.4M.",
        ),
        (
            "film-bot Studio 98.4M",
            "This bot counts million dollars. If 98.4M is the same as 98.4 million dollars, send only 98.4.",
        ),
        (
            "film-bot Studio 98.4M-usd",
            "If 98.4M usd is the same as 98.4 million dollars, send only 98.4.",
        ),
        // Euros are never dollars.
        ("film-bot Studio €98.4M", "€98.4M doesn't match"),
        ("jobs-bot Studio 227K", "Write 227 instead of 227K."),
        ("step-bot Studio 9.8k", "Write 9800 instead of 9.8k."),
        // 5 kilometers, not 5000 of them.
        ("run-bot Studio 5k", "5k doesn't match your bot's unit, km."),
    ] {
        sam.refused(&format!("tell {said}"), says);
    }
    for (rule, says) in [
        (
            "gross at-least $100M",
            "Write 100000000 instead of $100M, or 100 with million-dollars as the unit. Give every report the same way.",
        ),
        (
            "distance at-least 5k",
            "Write 5000 instead of 5k. If you mean 5 kilometers, write 5 with km as the unit.",
        ),
    ] {
        sam.refused(&format!("new big-bot Studio Friday {rule}"), says);
    }
    for (said, says) in [
        (
            "cash-bot Studio 98.4 million",
            "This bot counts dollars, so it set “98.4 million” aside. If 98.4 million is the same as 98400000 dollars, send only 98400000.",
        ),
        (
            "film-bot Studio 98400000 dollars",
            "This bot counts million dollars, so it set “98400000 dollars” aside. Send it again as 98.4.",
        ),
    ] {
        sam.reads(&format!("tell {said}"), says);
    }
    sam.sees(
        "new big-film-bot Studio Friday gross at-least 100 million-dollars",
        "is running",
    );
    for (said, says, ways) in [
        (
            "tell film-bot Studio 98400000",
            "This bot would read 98400000 as 98400000 million dollars. If the report said 98400000 dollars, that's 98.4 million dollars, so send 98.4. If 98400000 million dollars is right, send 98400000 million dollars.",
            [
                "tell film-bot Studio 98.4",
                "tell film-bot Studio 98400000 million-dollars",
            ],
        ),
        // It asks even when the answer is the same, so no wrong size is kept.
        (
            "tell big-film-bot Studio 120000000",
            "that's 120 million dollars, so send 120.",
            [
                "tell big-film-bot Studio 120",
                "tell big-film-bot Studio 120000000 million-dollars",
            ],
        ),
        (
            "tell jobs-bot Studio 227000",
            "If the report said 227000 jobs, that's 227 thousand jobs, so send 227.",
            [
                "tell jobs-bot Studio 227",
                "tell jobs-bot Studio 227000 thousand-jobs",
            ],
        ),
        (
            "tell step-bot Studio 11.2",
            "This bot would read 11.2 as 11.2. It won't treat that as 11.2 thousand. If the report said 11.2 thousand, send 11200. If 11.2 steps is right, send 11.2 steps.",
            [
                "tell step-bot Studio 11200",
                "tell step-bot Studio 11.2 steps",
            ],
        ),
    ] {
        sam.asks_first(said, says, &ways);
    }
    // 8,400,000 is asked about in the same words as 8400000.
    let [bare, commas] =
        ["98400000", "98,400,000"].map(|n| sam.types(&format!("tell film-bot Studio {n}")));
    assert_eq!(bare, commas);
    // Once it's settled, the bot takes it.
    sam.sees("tell film-bot Studio 98400000 million-dollars", "Counted");
    // The number may be what was meant.
    for (i, (rule, said)) in [
        ("steps at-least 10000 steps", "11"),
        ("jobs at-least 250 thousand-jobs", "5000"),
        ("views at-least 1000000 views", "999999"),
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new m{i} Studio Friday {rule}"), "is running");
        let (out, _) = sam.types(&format!("tell m{i} Studio {said}"));
        assert!(
            out.contains("Counted") && !out.contains("If "),
            "{rule} {said}\n{out}"
        );
    }
}

/// "4.4M" to a bot about earthquakes was offered as 4400000, one press from a
/// wrong YES. A letter after a number is only thousands or millions when the bot
/// counts money or things and the result is near its rule's number.
#[test]
fn a_letter_is_never_guessed_into_millions() {
    let sam = Person::new();
    let only = "Send just the number in the report, with no letters after it.";
    for (i, (rule, said, says)) in [
        ("Friday magnitude at-least 4.5", "4.4M", only),
        ("Friday magnitude at-least 4.5", "4.4-M", only),
        ("Friday magnitude at-least 4.5", "4.4-million", only),
        ("Friday magnitude at-least 4.5", "4.4K", only),
        ("Friday richter-size more-than 4", "4.4M", only),
        ("Alaska-quake size at-least 4.5", "4.4M", only),
        // Near nothing the rule asks about.
        (
            "Friday runs at-least 5 runs",
            "5k",
            "5k usually means 5000, far from the number in your rule. This bot counts runs.",
        ),
        (
            "Friday views at-least 1000000 views",
            "12K",
            "12K usually means 12000, far from the number in your rule.",
        ),
        (
            "Friday donations at-least 5000000 dollars",
            "$1K",
            "$1K usually means 1000, far from the number in your rule.",
        ),
        // 5 kilometers, 5 thousand feet or a mistake.
        (
            "Friday distance at-least 5 km",
            "5k",
            "5k doesn't match your bot's unit, km.",
        ),
        (
            "Friday distance at-least 5000",
            "5k",
            "5k doesn't match your bot's unit, distance.",
        ),
        (
            "Friday height at-least 6000 feet",
            "6k",
            "6k doesn't match your bot's unit, feet.",
        ),
        (
            "Friday share at-least 50 percent",
            "52k",
            "52k doesn't match your bot's unit, percent.",
        ),
        (
            "Friday length at-least 4 m",
            "4.4M",
            "4.4M doesn't match your bot's unit, m.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new far{i} Office {rule}"), "is running");
        let (out, code) = sam.types(&format!("tell far{i} Office {said}"));
        let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_ne!(code, 0, "{rule} {said}\n{out}");
        assert!(
            out.contains(says) && out.contains("Nothing was recorded"),
            "{rule} {said}\n{out}"
        );
        // The page turns these two into a button that sends the number.
        assert!(
            !out.contains("instead of") && !out.contains("again as"),
            "{rule} {said}\n{out}"
        );
        sam.sees(&format!("check far{i}"), "No answer yet");
    }
    for (i, (rule, said, says)) in [
        (
            "Friday runners at-least 5000 runners",
            "5k",
            "Write 5000 instead of 5k.",
        ),
        (
            "Friday comments at-least 900",
            "1.2K",
            "Write 1200 instead of 1.2K.",
        ),
        (
            "Quake-relief donations at-least 5000000 dollars",
            "$4.4M",
            "Write 4400000 instead of $4.4M.",
        ),
        (
            "Friday gross at-least 5000 pounds",
            "£5k",
            "Write 5000 instead of £5k.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new near{i} Office {rule}"), "is running");
        sam.refused(&format!("tell near{i} Office {said}"), says);
    }
    // As two words, the report is kept and set aside, as it always was.
    for (bot, said, says) in [
        (
            "far0",
            "4.4 M",
            "This bot counts magnitude, so it set “4.4 M” aside. Check the report, then send only the number.",
        ),
        (
            "far0",
            "4.4 million",
            "so it set “4.4 million” aside. Check the report, then send only the number.",
        ),
        (
            "far7",
            "12 thousand",
            "so it set “12 thousand” aside. That usually means 12000 views, far from the number in your rule. Check the report, then send the number in views.",
        ),
    ] {
        let (out, _) = sam.types(&format!("tell {bot} Office {said}"));
        let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            out.contains("WAIT") && out.contains(says) && !out.contains("again as"),
            "{out}"
        );
    }
    for (rule, says) in [
        (
            "magnitude at-least 4.5M",
            "Write just the number, such as 4.5. Leave out any letters after it.",
        ),
        (
            "magnitude between 4M and 5M",
            "Write just the number, such as 4.5. Leave out any letters after it.",
        ),
        (
            "gross at-least 98.4M dollars",
            "Write 98400000 instead of 98.4M, or 98.4 with million-dollars as the unit.",
        ),
        ("steps at-least 5k steps", "Write 5000 instead of 5k."),
    ] {
        sam.refused(&format!("new z Office Friday {rule}"), says);
    }
}

/// Rounded to six decimals, 25.3999999 mm is the rule's own 1 inch.
#[test]
fn a_report_too_close_to_round_says_so() {
    let sam = Person::new();
    sam.sees(
        "new rain-bot Office Friday rain at-least 1 inches",
        "is running",
    );
    sam.refused(
        "tell rain-bot Office 25.3999999mm",
        "Nothing was recorded. 25.3999999mm is so close to 1 inch that rounding could change the answer. Send it in inches with every decimal place.",
    );
    sam.reads(
        "tell rain-bot Office 25.3999999 mm",
        "This bot counts inches, so it set “25.3999999 mm” aside. That's so close to 1 inch that rounding could change the answer.",
    );
}

#[test]
fn a_trace_says_what_to_send() {
    let sam = Person::new();
    let trace = "T means a trace. Too little fell to measure.";
    let days = "Your bot counts days. If a trace counts, send 1 for the day. If you need a measurable amount, send 0.";
    let unclear = "This rule has no unit. For a measured amount, such as inches, send 0. If you count whether any fell, send 1 if a trace counts and 0 otherwise.";
    for (i, (rule, says)) in [
        (
            "rainfall more-than 0 inches",
            "If you need a measurable amount, send 0. If a trace counts, the answer is yes. To show that, make a bot that counts days with rain.",
        ),
        (
            "rainfall exactly 0 inches",
            "If a trace counts, the answer is no. To show that, make a bot that counts days with rain. Use exactly 0 and send 1.",
        ),
        (
            "snowfall more-than 0 inches",
            "To show that, make a bot that counts days with snow. Use at least 1 and send 1.",
        ),
        (
            "days-with-rain at-least 1",
            days,
        ),
        // The unit can say days too, and those bots never hear "send 0".
        ("rain at-least 1 days", days),
        ("rain exactly 0 days", days),
        ("rain at-least 1", unclear),
        ("rained exactly 1", unclear),
        ("rain at-most 2", unclear),
        (
            "rain at-least 3 hours",
            "Your bot counts hours. T gives no number. Check the report for one.",
        ),
        ("snowfall at-least 1 inches", "Send 0 for it."),
        ("rain at-most 2 inches", "Send 0 for it."),
        ("rainfall at-least 0.5", "Send 0 for it."),
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new r{i} Airport Tuesday {rule}"), "is running");
        for said in ["T", "trace"] {
            sam.refused(&format!("tell r{i} Airport {said}"), &format!("{trace} "));
            sam.refused(&format!("tell r{i} Airport {said}"), says);
        }
    }
    // The two bots the message, the page and the README name.
    for (name, rule, number, answer) in [
        ("counts", "days-with-rain at-least 1", "1", "YES"),
        ("measured", "rainfall more-than 0 inches", "0", "NO"),
        ("dry", "days-with-rain exactly 0", "1", "NO"),
    ] {
        sam.sees(&format!("new {name} Airport Tuesday {rule}"), "is running");
        sam.sees(
            &format!("tell {name} Airport {number}"),
            &format!("{answer} · "),
        );
    }
    // An inch of height, a train and a rainbow aren't weather.
    for (i, rule) in [
        "Tuesday high at-least 90 F",
        "Tuesday height at-least 60 inches",
        "Tuesday train-delay at-least 5 mm",
        "Rainbow-Fair visitors at-least 60",
    ]
    .into_iter()
    .enumerate()
    {
        sam.sees(&format!("new dry{i} Airport {rule}"), "is running");
        sam.refused(
            &format!("tell dry{i} Airport T"),
            "Bot Core can't read T as a number.",
        );
    }
}

/// The bet is in inches and the weather office reports centimeters.
#[test]
fn centimeters_kilometers_kilos_and_knots_are_worked_out() {
    let sam = Person::new();
    for (name, rule) in [
        ("snow-bot", "snowfall at-least 5 inches"),
        ("cm-bot", "snowfall at-least 13 cm"),
        ("run-bot", "distance at-least 5 km"),
        ("drive-bot", "distance at-least 100 miles"),
        ("fish-bot", "weight at-least 10 kg"),
        ("wind-bot", "gust at-least 40 mph"),
        ("gale-bot", "gust at-least 64 km/h"),
        ("fine-bot", "length more-than 2.541 cm"),
        ("bare-bot", "length more-than 2"),
    ] {
        sam.sees(&format!("new {name} Office Friday {rule}"), "is running");
    }
    for (said, says) in [
        (
            "snow-bot Office 13 cm",
            "This bot counts inches, so it set “13 cm” aside. That's about 5.12 inches. Send it again as 5.12.",
        ),
        (
            "snow-bot Office 127 mm",
            "That's 5 inches. Send it again as 5.",
        ),
        ("cm-bot Office 5 inches", "That's 12.7 cm."),
        ("run-bot Office 3.1 miles", "about 4.99 km."),
        // Two decimals would call it 0.
        (
            "run-bot Office 4 m",
            "That's 0.004 km, far from the number in your rule. Check the report, then send the number in km.",
        ),
        ("drive-bot Office 160 km", "about 99.42 miles."),
        ("fish-bot Office 22 lb", "about 9.98 kg."),
        ("wind-bot Office 35 knots", "about 40.28 mph."),
        ("wind-bot Office 65 km/h", "about 40.39 mph."),
        ("gale-bot Office 40 mph", "about 64.37 km/h."),
        ("gale-bot Office 18 m/s", "That's 64.8 km/h."),
        // As many decimals as the rule, and one more off its own number.
        ("fine-bot Office 1.0004 inches", "about 2.54102 cm."),
    ] {
        sam.reads(&format!("tell {said}"), says);
    }
    for (said, says) in [
        (
            "snow-bot Office 13cm",
            "13 cm is about 5.12 inches. Send it again as 5.12.",
        ),
        ("cm-bot Office -5in", "-5 in is -12.7 cm."),
        ("drive-bot Office 161km", "Send it again as 100.04."),
        // Miles, more likely than meters.
        (
            "drive-bot Office 5m",
            "5m doesn't match your bot's unit, miles.",
        ),
        // Feet and inches have their own answer.
        ("snow-bot Office 0.5ft", "Write 6 instead of 0.5ft."),
    ] {
        sam.refused(&format!("tell {said}"), says);
    }
    // Nothing to work out from: no unit, or one that measures something else.
    for line in ["bare-bot Office 13 cm", "snow-bot Office 13 kg"] {
        let (out, _) = sam.types(&format!("tell {line}"));
        assert!(
            out.contains("Set aside") && !out.contains("send it"),
            "{line}\n{out}"
        );
    }
    sam.sees("tell snow-bot Office 5.12", "YES");
}

/// What a shell hands over when someone types a $. bash and dash drop one digit
/// with it, a Mac's zsh drops them all up to the point, and PowerShell the whole
/// word. The number that's left can turn a yes into a no.
#[test]
fn a_number_a_terminal_cut_short_is_asked_about() {
    let sam = Person::new();
    let asks = "If you typed a $, the terminal removed it along with the start of the number.";
    let first = "Nothing was saved. If you typed a $, the terminal removed it";
    let made = "Check the number in this rule. If you typed a $,";
    for (name, rule) in [
        ("film-bot", "gross at-least 50 million-dollars"),
        ("ticket-bot", "ticket-price at-most 40 dollars"),
        ("price-bot", "price at-least 1200"),
        // The unit decides first, then the name, and a name can be two words.
        ("office-bot", "box-office at-least 50 million"),
        ("cap-bot", "market-cap at-least 1 trillion"),
        ("worth-bot", "valuation at-least 2 billion"),
        ("lotto-bot", "Jackpot at-least 500 million"),
        ("shop-bot", "retail-sales at-least 700 billion-dollars"),
    ] {
        sam.sees(&format!("new {name} Studio Friday {rule}"), made);
    }
    for (name, rule) in [
        ("snow-bot", "snowfall at-least 5 inches"),
        ("sold-bot", "ticket-sales at-least 200 tickets"),
        ("quake-bot", "magnitude at-least 4.5"),
        ("home-bot", "home-sales at-least 4.1 million"),
        ("retail-bot", "retail-sales at-least 0.5"),
        ("q-bot", "sales at-least 1000"),
        ("life-bot", "cost-of-living at-least 2.5"),
        ("index-bot", "price-index at-least 3"),
        ("cans-bot", "donations at-least 300 cans"),
        ("up-bot", "price at-least 5 percent"),
        ("cap2-bot", "bottle-cap at-least 5"),
        // This $ got here, so nothing was dropped.
        ("sign-bot", "raised at-least 1500 $"),
    ] {
        let (said, code) = sam.types(&format!("new {name} Studio Friday {rule}"));
        assert!(code == 0 && !said.contains('$'), "{said}");
    }
    // The start is plainly missing, so nothing is saved.
    for (line, says) in [
        (
            "film-bot Studio .4",
            ".4 looks incomplete. Nothing was saved.",
        ),
        (
            "film-bot Studio .4",
            "For a number below 1, include the zero. Write 0.4.",
        ),
        (
            "price-bot Studio 050",
            "050 looks incomplete. Nothing was saved.",
        ),
        ("film-bot Studio 8.4M", "If 8.4M is the same as 8.4 million"),
        ("film-bot Studio .4M", "far from the number in your rule"),
        (
            "office-bot Studio .4",
            ".4 looks incomplete. Nothing was saved.",
        ),
        (
            "price-bot Studio ,500",
            "Bot Core can't read ,500 as a number.",
        ),
        (
            "ticket-bot Studio bash.50",
            "Bot Core can't read bash.50 as a number.",
        ),
        (
            "ticket-bot Studio",
            "Give the source and the number, in that order.",
        ),
        (
            "ticket-bot Studio dollars",
            "Bot Core can't read dollars as a number.",
        ),
    ] {
        let (said, code) = sam.types(&format!("tell {line}"));
        let said = one_line(&said);
        assert_ne!(code, 0, "{line}\n{said}");
        assert!(said.contains(says), "{line}\n{said}");
        assert!(
            said.contains(asks) || said.starts_with(first),
            "{line}\n{said}"
        );
    }
    let (said, _) = sam.types("check film-bot");
    assert!(said.contains("No answer yet."), "{said}");
    // 8.4 can be what the report said. It counts, and the bot asks when a digit
    // in front would change the answer.
    let (said, code) = sam.types("tell film-bot Studio 8.4");
    let said = one_line(&said);
    assert!(code == 0 && said.contains("NO ·"), "{said}");
    assert!(
        said.contains(&format!("Your bot read 8.4. {asks}")),
        "{said}"
    );
    let line = "tell film-bot Studio NUMBER --replaces Studio-1";
    assert!(said.contains(line), "{said}");
    let (said, _) = sam.types(&line.replace("NUMBER", "98.4"));
    assert!(said.contains("YES ·") && !said.contains('$'), "{said}");
    // The same with the unit after the number. The number that replaces one it
    // asked about is the person's answer, so it's taken, and so is one after it.
    // A number that replaces one it didn't ask about can still be cut short.
    for (line, answer, again) in [
        ("ticket-bot Studio 38 dollars", "YES ·", true),
        (
            "ticket-bot Studio 39 Dollars --replaces Studio-1",
            "YES ·",
            false,
        ),
        ("ticket-bot Studio 37 --replaces Studio-2", "YES ·", false),
        ("office-bot Studio 8.4 million", "NO ·", true),
        ("office-bot Studio 9.4 --replaces Studio-1", "NO ·", false),
        ("price-bot Studio 1300", "YES ·", false),
        ("price-bot Studio 300 --replaces Studio-1", "NO ·", true),
    ] {
        let (said, code) = sam.types(&format!("tell {line}"));
        let said = one_line(&said);
        assert!(code == 0 && said.contains(answer), "{line}\n{said}");
        assert_eq!(said.contains(asks), again, "{line}\n{said}");
    }
    for quiet in [
        "ticket-bot Blog 38",
        "ticket-bot Studio 38 --draft",
        "snow-bot Studio .4",
        "sold-bot Studio 14",
        "quake-bot Studio 4.4",
        "home-bot Studio 3.9",
        "home-bot Studio .9 --replaces Studio-1",
        "retail-bot Studio 0.3",
        "retail-bot Studio .3 --replaces Studio-1",
        "q-bot Studio 500",
        "life-bot Studio 2",
        "sign-bot Studio 1400 $",
        "sign-bot Studio 1450 $ --replaces Studio-1",
    ] {
        let (said, code) = sam.types(&format!("tell {quiet}"));
        assert!(code == 0 && !said.contains('$'), "{quiet}\n{said}");
    }
    // A $ that arrives whole, as from Windows' older window, is only a sign.
    let (said, _) = sam.types("tell film-bot Studio $98.4M");
    assert!(
        said.starts_with(
            "Nothing was recorded.\nThis bot counts million dollars. Write 98.4 instead of $98.4M."
        ),
        "{said}"
    );
    // A rule has nothing to compare with, so each cut-short one is refused.
    for rule in [
        "gross at-least 0 million-dollars",
        "gross at-least 0M dollars",
        "gross at-least dollars",
        "gross at-least ,500 dollars",
        "gross at-least 00 dollars",
        "price at-most 050",
        "price between 0 and 0 dollars",
        "price less-than .99 dollars",
    ] {
        let (said, code) = sam.types(&format!("new cut-bot Studio Friday {rule}"));
        let said = one_line(&said);
        assert_ne!(code, 0, "{rule}\n{said}");
        assert!(
            said.contains(asks) || said.starts_with(first),
            "{rule}\n{said}"
        );
        assert!(!sam.home.join("botcore-bots/cut-bot").exists(), "{rule}");
    }
    // "Was there any fee?" is a real question, and oil has sold for less than
    // nothing. $50 arrives as 0 too, so these ask at the first answer.
    let zero = "This rule's number is 0. If you typed a $,";
    let says = "The number in this rule is 0. If you typed a $ in the rule,";
    for (name, rule, report, answer) in [
        ("fee-bot", "fee more-than 0 dollars", "35", "YES ·"),
        ("oil-bot", "price less-than 0 dollars", "-37.63", "YES ·"),
        ("oil2-bot", "price less-than 0 dollars", "45", "NO ·"),
        ("free-bot", "price at-most 0", "45", "NO ·"),
    ] {
        sam.sees(&format!("new {name} Studio Friday {rule}"), zero);
        let (said, code) = sam.types(&format!("tell {name} Studio {report}"));
        let said = one_line(&said);
        assert!(code == 0 && said.contains(answer), "{rule}\n{said}");
        assert!(said.contains(says), "{rule}\n{said}");
        let (said, _) = sam.types(&format!("tell {name} Studio 46 --replaces Studio-1"));
        assert!(!one_line(&said).contains('$'), "{rule}\n{said}");
    }
    let (said, code) = sam.types("new low-bot Studio Friday price at-most -5 dollars");
    assert!(code == 0 && one_line(&said).contains(made), "{said}");
}

/// "38 USD" to a bot that counts dollars was set aside with no word on why.
#[test]
fn a_unit_the_bot_does_not_know_comes_with_what_to_send() {
    let sam = Person::new();
    for (name, rule, report, says) in [
        (
            "ticket-bot",
            "price at-most 40 dollars",
            "38 USD",
            "This bot counts dollars, so it set “38 USD” aside. If 38 USD is the same as 38 dollars, send only 38.",
        ),
        (
            "plain-bot",
            "price at-most 40",
            "38 dollars",
            "Your rule has no unit, so your bot set “38 dollars” aside. If you meant “dollars” in the rule too, send just 38.",
        ),
    ] {
        sam.sees(&format!("new {name} Office Friday {rule}"), "is running");
        let (said, code) = sam.types(&format!("tell {name} Office {report}"));
        let said = one_line(&said);
        assert!(code == 0 && said.contains("WAIT ·"), "{said}");
        assert!(said.contains(says), "{said}");
        sam.sees(&format!("tell {name} Office 38"), "YES ·");
    }
    // This one reads 7 as 0.7, so "send only 7" would be wrong, and 7.0 is right.
    sam.sees(
        "new old-bot League Friday goals more-than 55 tenths-of-goals",
        "is running",
    );
    let (said, _) = sam.types("tell old-bot League 7 votes");
    assert!(
        said.contains("WAIT ·")
            && one_line(&said).contains("If 7 votes is the same as 7.0 goals, send only 7.0."),
        "{said}"
    );
}

/// The same from the shell itself, with the line as a person types it.
#[test]
fn a_dollar_sign_typed_in_a_shell_never_changes_an_answer_silently() {
    let sam = Person::new();
    let bot = env!("CARGO_BIN_EXE_botcore");
    sam.sees(
        "new film-bot Studio Friday gross at-least 50 million-dollars",
        "is running",
    );
    let shell = |line: &str| {
        let line = format!("{bot} --bot {line}");
        one_line(
            &sam.runs(
                Command::new("sh")
                    .arg("-c")
                    .arg(line)
                    .env("HOME", &sam.home),
            )
            .0,
        )
    };
    for line in [
        "tell film-bot Studio $98.4M",
        "tell film-bot Studio $98.4",
        "tell film-bot Studio $120",
        "new two-bot Studio Friday gross at-least $50 million-dollars",
        "new three-bot Studio Friday gross at-least $98.4 million-dollars",
    ] {
        let said = shell(line);
        assert!(
            said.contains("type a $") || said.contains("typed a $"),
            "{line}
{said}"
        );
    }
}
