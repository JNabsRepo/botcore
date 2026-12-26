//! LIMITS.md is what an AI agent reads first, so it has to be true. These tests
//! run its commands, and check that every page an agent starts from leads there.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn page(name: &str) -> String {
    fs::read_to_string(repo().join(name)).unwrap()
}

struct Person(Session);
impl Person {
    fn new() -> Self {
        let session = Session::new();
        fs::create_dir(&session.root).unwrap();
        Self(session)
    }
    fn run(&self, line: &str) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .args(line.split(' '))
            .env_clear()
            .env("HOME", &self.0.root)
            .output()
            .unwrap();
        let said = [out.stdout, out.stderr].concat();
        (out.status.code().unwrap(), String::from_utf8(said).unwrap())
    }
    fn verdict(&self, bot: &str) -> Value {
        let (code, said) = self.run(&format!("--bot check {bot} --json"));
        assert_eq!(code, 0, "{said}");
        serde_json::from_str::<Value>(&said).unwrap()["latest"]["verdict"].clone()
    }
}

/// The table's commands, in its order, give the answers it names.
#[test]
fn what_it_does_is_what_happens() {
    let limits = page("LIMITS.md");
    let table = limits.split("## What it does\n").nth(1).unwrap();
    let table = table.split("\n## ").next().unwrap();
    let lines = table
        .split("`./botcore ")
        .skip(1)
        .map(|c| c.split_once('`').unwrap().0)
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 7, "{lines:#?}");
    let person = Person::new();
    let after = |line: &str| {
        let (code, said) = person.run(line);
        assert_eq!(code, 0, "{line}\n{said}");
        person.verdict("snow-bot")
    };
    assert_eq!(after(lines[0]), Value::Null);
    assert_eq!(after(lines[1]), "WAIT");
    assert_eq!(after(lines[2]), "YES");
    assert_eq!(after(lines[3]), "REVIEW");
    assert_eq!(after(lines[4]), "NO");
    assert_eq!(lines[5], "--bot check snow-bot");
    let (code, record) = person.run(lines[5]);
    assert_eq!(code, 0);
    for report in 1..=4 {
        assert!(
            record.contains(&format!("Town-Office-{report}")),
            "{record}"
        );
    }
    assert_eq!(after(lines[6]), "NO");
    // An exact repeat adds nothing, and says so to a program.
    let (code, again) = person.run(&format!("{} --json", lines[4]));
    assert_eq!(code, 0);
    let again: Value = serde_json::from_str(&again).unwrap();
    assert_eq!(again["disposition"], "duplicate");
    // A refused report has its own exit code and records nothing.
    for bad in ["soon", "4.2.1", "2026-12-24", "80F"] {
        let (code, said) = person.run(&format!("--bot tell snow-bot Town-Office {bad}"));
        assert_eq!(code, 3, "{bad}: {said}");
    }
    let (_, now) = person.run(lines[5]);
    assert_eq!(now, record);
    person.run("--bot stop snow-bot");
}

/// The numbers in the stretch-of-time part are right, at both ends and past them.
#[test]
fn the_stretch_of_time_adds_up() {
    let limits = page("LIMITS.md");
    let part = limits.split("about a stretch of time\n").nth(1).unwrap();
    let part = part.split("\n## ").next().unwrap();
    let rule = part.split('`').nth(1).unwrap();
    let minutes = |day: u32, hour: u32, minute: u32| day * 1440 + hour * 60 + minute;
    let (from, to, back) = (minutes(0, 23, 0), minutes(1, 3, 0), minutes(1, 1, 20));
    assert_eq!(rule, format!("between {from} and {to} minutes"));
    assert!(part.contains(&format!("AM Saturday is {back},")));
    let person = Person::new();
    for (at, answer) in [
        (back, "YES"),
        (from, "YES"),
        (to, "YES"),
        (from - 1, "NO"),
        (to + 1, "NO"),
        (80, "NO"),
    ] {
        let bot = format!("at-{at}");
        let (code, said) = person.run(&format!(
            "--bot new {bot} Power-Company Friday-night lights-back {rule}"
        ));
        assert_eq!(code, 0, "{said}");
        person.run(&format!("--bot tell {bot} Power-Company {at}"));
        assert_eq!(person.verdict(&bot), answer, "{at}");
        person.run(&format!("--bot stop {bot}"));
    }
}

/// Every "Step below" is a step, and every step says what to build and when it's
/// done.
#[test]
fn every_gap_names_a_step_that_says_what_to_build() {
    let limits = page("LIMITS.md");
    let next = limits.split("## What to build next\n").nth(1).unwrap();
    let next = next.split("\n## ").next().unwrap();
    let steps = 8;
    for n in 1..=steps {
        let step = next.split(&format!("\n{n}. **")).nth(1);
        let step = step.unwrap_or_else(|| panic!("no step {n}"));
        let step = step.split(&format!("\n{}. **", n + 1)).next().unwrap();
        let last = step.rsplit("\n   - ").next().unwrap();
        assert!(last.starts_with("Check that "), "step {n} ends with {last}");
    }
    assert!(!next.contains(&format!("\n{}. **", steps + 1)));
    let gaps = limits.split("## What it doesn't do\n").nth(1).unwrap();
    let gaps = gaps.split("\n## ").next().unwrap();
    let mut named = gaps
        .lines()
        .filter_map(|l| l.rsplit('|').nth(1)?.trim().parse::<usize>().ok())
        .collect::<Vec<_>>();
    named.sort_unstable();
    named.dedup();
    assert_eq!(named, (1..=steps).collect::<Vec<_>>());
    // Facts, not a pitch, and nothing that sounds like winning.
    let words = limits.to_lowercase();
    for word in [
        "profit",
        "winnings",
        "easy",
        "powerful",
        "best ",
        "edge over",
    ] {
        assert!(!words.contains(word), "LIMITS.md says {word}");
    }
}

#[test]
fn every_page_an_agent_starts_from_leads_here() {
    for (name, early) in [
        ("README.md", 20),
        ("AGENTS.md", 5),
        ("START-HERE.md", usize::MAX),
        ("docs/RAILWAY.md", 40),
    ] {
        let page = page(name);
        let at = page.lines().position(|l| l.contains("LIMITS.md"));
        assert!(at.is_some_and(|l| l < early), "{name}: {at:?}");
    }
    let overview = page("front-page/railway-overview.md");
    assert!(overview.contains("{{address}}/blob/main/LIMITS.md") && overview.contains("`/limits`"));
    // The container carries the page and serves it.
    assert!(page("Dockerfile").contains(" LIMITS.md "));
    assert!(page("host/src/main.rs").contains("\"/limits\" => (200, TEXT, &host.limits)"));
}

/// read-page is a separate file beside Bot Core, and the pages say what it won't
/// do.
#[test]
fn the_page_reader_stays_out_of_bot_core_and_owns_its_limits() {
    let railway = page("docs/RAILWAY.md");
    let part = railway
        .split("## Let it read a web page every hour\n")
        .nth(1)
        .unwrap();
    let part = part.split("\n## ").next().unwrap();
    for says in [
        "never signs in",
        "`robots.txt`",
        "You're responsible for following the terms",
    ] {
        assert!(part.contains(says), "docs/RAILWAY.md lacks {says}");
    }
    assert!(railway.contains("Neither program can text, email, buy or bet."));
    let limits = page("LIMITS.md").replace("\n     ", " ");
    assert!(limits.contains("Whoever runs the program is responsible for following them."));
    assert!(limits.contains("(docs/RAILWAY.md#let-it-read-a-web-page-every-hour)"));
    assert!(
        limits
            .replace('\n', " ")
            .contains("hour](docs/READ-PAGE.md)")
    );
    // The two commands on the page have the parts the program takes.
    let lines = part
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("read-page "))
        .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "read-page try snow-bot https://www.example.com/snow \"Friday snowfall:\" final",
            "read-page start snow-bot https://www.example.com/snow \"Friday snowfall:\" final",
            "read-page stop snow-bot",
        ]
    );
    // Bot Core's own code has no trace of it.
    for file in fs::read_dir(repo().join("src")).unwrap().flatten() {
        if file.path().is_file() {
            let code = fs::read_to_string(file.path()).unwrap();
            assert!(!code.contains("read-page"), "{:?}", file.path());
        }
    }
    assert!(!page("Cargo.toml").contains("host"));
}

/// The same program on the owner's own computer, with the same lines, the same
/// limits and a way to open the second window those lines need.
#[test]
fn the_download_has_the_page_reader_with_the_same_rules() {
    let (home, railway) = (page("docs/READ-PAGE.md"), page("docs/RAILWAY.md"));
    let rules = |text: &str| {
        let part = text.split("\n- **Does the page only ever show").nth(1);
        let part = part.unwrap().split("Check them first. It doesn't.");
        part.take(1).collect::<String>()
    };
    assert_eq!(rules(&home), rules(&railway));
    assert!(rules(&home).contains("You're responsible for following the terms"));
    let lines = home
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("./read-page "))
        .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "./read-page try snow-bot https://www.example.com/snow \"Friday snowfall:\" final",
            "./read-page start snow-bot https://www.example.com/snow \"Friday snowfall:\" final",
            "./read-page stop snow-bot",
            "./read-page watch",
        ]
    );
    for says in [
        "type `.\\read-page.exe` for `./read-page`",
        "type `powershell`",
        "`cd ~/bot-core/mac`",
        "**Leave this window open.**",
        "A phone or chat can’t keep the reader running.",
        "If its title starts with `Select`, press Esc.",
        "It tries five more times, then waits an hour.",
    ] {
        let home = home.replace("\n  ", " ").replace('\n', " ");
        assert!(home.contains(says), "{says}");
    }
    let program = page("host/src/bin/read-page.rs");
    assert!(program.contains("const TRIES: usize = 5;"));
    // README leads there from its first table, and says when it reads.
    let readme = page("README.md");
    let first = readme.split("\n## Set it up").next().unwrap();
    assert!(first.contains("(docs/READ-PAGE.md)"));
    let readme = readme.replace("\n  ", " ").replace('\n', " ");
    assert!(readme.contains("(docs/READ-PAGE.md) while your computer is awake"));
    assert!(home.contains("**Keep the reader’s window open and your computer awake.**"));
}

/// The answer is read the way the page says, before the first report too.
#[test]
fn the_example_that_reads_an_answer_runs_before_and_after_the_first_report() {
    let limits = page("LIMITS.md");
    let code = limits.split("```python\n").nth(1).unwrap();
    let code = code.split("```").next().unwrap();
    let code = code
        .lines()
        .map(|l| l.strip_prefix("     ").unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n");
    let person = Person::new();
    let root = &person.0.root;
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_botcore"), root.join("botcore")).unwrap();
    let says = |answer: &str| {
        let out = Command::new("python3")
            .args(["-c", &code])
            .current_dir(root)
            .env("HOME", root)
            .output()
            .expect("this test needs python3");
        let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert_eq!(said, format!("{answer}\n"));
    };
    person.run("--bot new snow-bot Town-Office Friday snowfall at-least 5 inches");
    let (_, said) = person.run("--bot check snow-bot --json");
    let told = serde_json::from_str::<Value>(&said).unwrap();
    assert!(told["latest"].is_null() && limits.contains("`latest` itself\n     is `null`"));
    says("No answer yet");
    person.run("--bot tell snow-bot Town-Office 6");
    says("YES");
}

/// The program checks README's links against its own list. This looks at every
/// part of the front page, the ones README doesn't show yet too.
#[test]
fn the_program_knows_every_page_the_front_page_links_to() {
    let known = page("src/guides.rs");
    let source = page("front-page/source.txt");
    let links = source
        .split("](")
        .skip(1)
        .map(|l| l.split(')').next().unwrap().split('#').next().unwrap())
        .filter(|l| !l.is_empty() && !l.contains("://") && !l.contains("{{"))
        .collect::<Vec<_>>();
    assert!(links.contains(&"docs/RAILWAY.md") && links.contains(&"docs/READ-PAGE.md"));
    for link in links {
        assert!(known.contains(&format!("\"{link}\"")), "{link}");
        assert!(repo().join(link).is_file(), "{link}");
    }
}

/// The Railway pages send people to a part of README that has the template's
/// button. README has that part once railway.txt names the template, so the
/// template is published and its name is set before anyone is told of it.
#[test]
fn the_railway_pages_name_the_part_with_the_button() {
    for at in ["docs/RAILWAY.md", "LIMITS.md"] {
        assert!(page(at).contains("under “Put it on Railway”"), "{at}");
    }
    let out = page("front-page/railway.txt")
        .lines()
        .any(|l| l.strip_prefix("template=").is_some_and(|t| !t.is_empty()));
    assert_eq!(page("README.md").contains("## Put it on Railway"), out);
}

/// The guide and the limits page use the owner's one Railway link, the one in
/// railway.txt, and say that it pays us before they give it.
#[test]
fn the_railway_link_is_the_owners_and_says_it_pays() {
    let set = page("front-page/railway.txt");
    let code = set.lines().find_map(|l| l.strip_prefix("referral="));
    let code = code.filter(|c| !c.is_empty()).expect("no referral code");
    for name in ["LIMITS.md", "docs/RAILWAY.md"] {
        let text = page(name).split_whitespace().collect::<Vec<_>>().join(" ");
        let (before, after) = text
            .split_once("](https://railway.com")
            .unwrap_or_else(|| panic!("{name} has no link to Railway"));
        assert!(
            after.starts_with(&format!("?referralCode={code})")),
            "{name}"
        );
        assert!(!after.contains("](https://railway.com"), "{name}");
        assert!(before.ends_with("[our referral link"), "{name}");
        // On the guide it's said before the link. The limits page tells an
        // assistant to say it before giving the link.
        let share = "Railway pays Sloppy Stakes a share";
        assert!(text.contains(share), "{name}");
        assert!(
            before.contains(share) || before.ends_with("Before giving someone [our referral link"),
            "{name}"
        );
    }
}

/// Windows, as it comes, won't run npm's or Railway's scripts in PowerShell.
/// Command Prompt runs the `.cmd` files beside them.
#[test]
fn windows_gets_railways_program_in_a_window_that_runs_it() {
    let railway = page("docs/RAILWAY.md");
    let step = railway.split("On Windows,").nth(1).unwrap();
    let (before, line) = step.split_once("npm i -g @railway/cli").unwrap();
    assert!(
        before.contains("type `cmd`") && before.contains("Command Prompt"),
        "{before}"
    );
    assert!(before.ends_with("```bat\n   "), "{before}");
    assert!(!before.contains("open PowerShell") && !line.contains("```powershell"));
}

/// The finished word follows the number's unit, and brackets don't matter. Three
/// of five newcomers read the old words as a clash with the page's own example.
#[test]
fn the_page_reader_part_says_where_the_finished_word_goes() {
    let railway = page("docs/RAILWAY.md")
        .replace("\n   ", " ")
        .replace('\n', " ");
    for says in [
        "right after a finished number and its unit",
        "just after the number and unit on the same line, with or without brackets",
        "it says `No number yet.` If the page has nothing at all after your words, it says `Nothing comes after “Friday snowfall:” yet. No number.`",
        "In the `railway ssh` terminal, type",
    ] {
        assert!(railway.contains(says), "docs/RAILWAY.md lacks {says}");
    }
    // The two messages it quotes are the two the program has.
    let program = page("host/src/bin/read-page.rs");
    assert!(program.contains("the page says “{says}”. No number yet.\""));
    assert!(program.contains("Nothing comes after “{words}” yet. No number.\""));
}
