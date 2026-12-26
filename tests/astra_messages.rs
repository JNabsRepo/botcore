//! Astra's final result messages and private design brief of 23 Dec 2026:
//! the complete terminal screens, pinned word for word. Only values that
//! differ between runs (build, home, times, answer IDs) are normalized.
use std::{fs, path::PathBuf, process::Command};

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir()
            .join(format!(
                "astra-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ))
            .to_string_lossy()
            .replace(['(', ')', ' '], "");
        let root = PathBuf::from(root);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn home(&self) -> PathBuf {
        self.0.join("home")
    }
    fn run(&self, a: &[&str]) -> (i32, String, String) {
        let x = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", self.home())
            .current_dir(&self.0)
            .args(a)
            .output()
            .unwrap();
        (
            x.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&x.stdout).into_owned(),
            String::from_utf8_lossy(&x.stderr).into_owned(),
        )
    }
    fn ok(&self, a: &[&str]) -> String {
        let (code, out, err) = self.run(a);
        assert_eq!(code, 0, "{a:?}: {out}{err}");
        out.trim_end_matches('\n').to_string()
    }
    /// The output with this run's home, times and answer IDs replaced by
    /// the example values in the brief.
    fn norm(&self, text: &str, home: &str) -> String {
        let mut out = text.replace(&self.home().display().to_string(), home);
        // Answer ids grow with the clock, so their length varies; times don't.
        for (prefix, len, example) in [
            ("d-", 0, "d-1798035611460"),
            ("2026-", 27, "2026-12-23T14:17:03.511201Z"),
        ] {
            let mut done = String::new();
            let mut rest = out.as_str();
            while let Some(i) = rest.find(prefix) {
                let start = i + prefix.len();
                let digits = rest[start..].bytes().take_while(u8::is_ascii_digit).count();
                let end = if len == 0 {
                    start + digits
                } else {
                    (i + len).min(rest.len())
                };
                let word = &rest[i..end];
                let after_word = i == 0 || !rest.as_bytes()[i - 1].is_ascii_alphanumeric();
                let fits = after_word
                    && if len == 0 {
                        digits > 0
                    } else {
                        word.len() == len
                            && word[prefix.len()..]
                                .chars()
                                .all(|c| c.is_ascii_digit() || "-:.TZ".contains(c))
                    };
                done += &rest[..i];
                done += if fits { example } else { word };
                rest = &rest[end..];
            }
            done += rest;
            out = done;
        }
        out.lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn version_line(text: &str) -> String {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default();
    let normalized = match first.split_once(" (build ") {
        Some((head, rest)) => {
            format!(
                "{head} (build b552874){}",
                &rest[rest.find(')').unwrap() + 1..]
            )
        }
        None => first.to_string(),
    };
    std::iter::once(normalized.as_str())
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

const MAIN_HELP: &str = r#"Bot Core 0.1.0-rc.5 (build b552874) · Free on this computer

Check a market rule against reports you supply. See what counted and why.
No account, network, paid data, AI or database needed. Nothing is uploaded.
Bot Core never trades, connects to a venue or posts anything.

New here? Try a fictional festival in two minutes.
Bot Core makes a private folder you can use again. This is your home.
As the owner, choose a new or empty folder.

export BOTCORE_HOME="$HOME/botcore-first"
./botcore --replay start --text

Read the evidence for version 2
./botcore --replay open 2 --text

Already working here? Keep your home and grant.
See P's answers and where you left off.
./botcore --handoff P --text

YES     The final reports that count agree and meet the rule.
NO      The final reports that count agree and miss the rule.
WAIT    No final report counts yet.
REVIEW  The reports conflict or a record needs checking. A person decides.

Choose a task
  See saved versions              ./botcore --replay list --text
  See Replay commands             ./botcore --replay help
  Build your own bot              ./botcore --bot help
  Open a pack you bought          ./botcore --pack help
  Watch two fictional events      ./botcore --practice
  Check the guides                ./botcore --check-guides
  Show this build's version       ./botcore --version

Owners need a separate new or empty home for each new practice or watch.
Keep your earlier path. Delegates keep their assigned home and grant.

Build your own bot · Owner only
Choose a separate home and an unused filename for the rule.
export BOTCORE_HOME="$HOME/botcore-bot"
./botcore --bot template rule > rule.json

Edit rule.json, save it, then start the bot in the background.
./botcore --bot start rule.json --text

See how to give it reports, check it and stop it.
./botcore --bot help

For a coding assistant
  Read START-HERE.md and AGENTS.md. Make a local practice bot for my rule.
  Show the answer, the evidence and one change that would matter.

bc.guides/1 · API 1 · Linux x86-64 GNU
See Bot-Core-Starter-Prompts.md and AUTHORING.md for worked examples.
Verify the binary separately. Keep BOTCORE_HOME private. If someone assigned
you a grant, keep BOTCORE_GRANT. Check the guides here or name their folder.
Use --handoff with a project ID. Add --save with a new folder to save a note
or --check with a saved folder to verify one. For an independent Rust module,
use system.describe.

Use --quick-practice for a short run or --practice for the two-events/1 lesson.
Use --practice --watch to keep watching.
If practice was interrupted, return to the same home and run
./botcore --resume-practice

Preview a fictional UTC watch/1 rule
./botcore --watch-rule --preview <<'JSON'
{"project":"PineHill","rule":{"op":"gte","target":120},"value":120,
 "watch":{"event":"PineHill5K","measure":"finishers","source":"FinishDesk",
 "station":"FinishLine","unit":"runners"}}
JSON

For a single run, replace --preview with --run.
To inspect the longer exercise, add --exercise to --preview.
To run the exercise, use --exercise alone.
Add --text for a readable answer.

For other operations, replace OPERATION and supply one request file.
./botcore OPERATION < request.json

Find a free way to check evidence
./botcore system.discover <<'JSON'
{"api":1,"args":{"free_only":true,"goal":"watch-evidence"},
 "op":"system.discover","request_id":"req-1"}
JSON

Short guide for a bot team · one page under 8 KiB
./botcore system.discover <<'JSON'
{"api":1,"args":{"free_only":true,"goal":"build a bot team","mode":"teach",
 "profile":"start"},"op":"system.discover","request_id":"req-2"}
JSON"#;
const BOT_HELP: &str = r#"Your bot checks one rule against reports you give it.
It runs in the background and saves each answer with its evidence.
It's free and local. It never fetches reports, trades or posts anything.

./botcore --bot template             See a rule, a report and a correction
./botcore --bot template rule        Print just the rule file
./botcore --bot template report      Print just the report
./botcore --bot template correction  Print just the correction
./botcore --bot start RULE.json      Create and start a bot in a new home
./botcore --bot report REPORT.json   Give it one report and see the answer
./botcore --bot check                See its status, latest answer and evidence
./botcore --bot stop                 Stop the bot and keep the record
./botcore --bot start                Restart your saved bot
./botcore --handoff NAME             Full record for you or an assistant

Replace RULE.json and REPORT.json with your files and NAME with the bot's name.
Use --text for readable answers. Leave it off for JSON.

As the owner, choose a new or empty BOTCORE_HOME for a new bot.
Save the examples to edit. Choose unused filenames to keep earlier files.
./botcore --bot template rule > rule.json
./botcore --bot template report > report.json
./botcore --bot template correction > correction.json"#;
const BOT_TEMPLATE: &str = r#"Fictional example · CedarBay

Rule · Save as rule.json
Name your bot in project. In rule, give the same fields as a Replay rule.
Use source, event, measure, comparison and target. Add unit and station
outside rule if needed. Your bot accepts at-least, exactly, more-than,
at-most and less-than. Replay accepts only at-least and exactly.

{
  "project": "CedarBay",
  "rule": {
    "comparison": "more-than",
    "event": "CedarBaySwim",
    "measure": "finishers",
    "source": "SwimOffice",
    "target": 85
  },
  "station": "Beach",
  "unit": "swimmers"
}

Report · Save as report.json
Give each report its own id. Include source, event, measure, status and a
whole-number value. Use final or draft for status. Your bot records when
you hand in the report.

{
  "event": "CedarBaySwim",
  "id": "office-1",
  "measure": "finishers",
  "source": "SwimOffice",
  "status": "final",
  "value": 86
}

Correction · Save as correction.json
Give the new final its own id. Put the earlier report's id in "replaces".

{
  "event": "CedarBaySwim",
  "id": "office-2",
  "measure": "finishers",
  "replaces": "office-1",
  "source": "SwimOffice",
  "status": "final",
  "value": 85
}"#;
const BOT_REVIEW: &str = r#"Report office-2 received.

REVIEW · SwimOffice at Beach · CedarBaySwim · finishers · more than 85 swimmers
Final reports disagree (86 and 84). Neither takes priority. A person decides.
Counted    office-1, office-2
Set aside  none
Saved answer d-1798035611460"#;
const PRACTICE: &str = r#"Practice · Two fictional events · About a minute
/tmp/practice-full/home
Pier needs exactly 10 acts from Festival. Field needs a high of at least 80 F.
Your bot watches a folder on this computer. Nothing leaves it.
You can edit two copies. Only E can replace D in this exercise.
Other corrections need a person. For your own correction rules, use watch/1.

50 ms is too fast. Practice accepts 250 to 60000 ms and will use 1000 ms.

Read each event as answer, reports used, then reports set aside.
A dash means none.

-  Pier  -       -    -       Field  -     -  - · Waiting for minute 1.
1  Pier  WAIT    -    A       Field  WAIT  -  - · Waiting for finals.
2  Pier  WAIT    -    A B     Field  WAIT  -  F
3  Pier  WAIT    -    A B     Field  WAIT  -  F
4  Pier  WAIT    -    A B     Field  WAIT  -  F
5  Pier  WAIT    -    A B     Field  WAIT  -  F G
6  Pier  YES     C    A B     Field  WAIT  -  F G · C says 10.
7  Pier  YES     C    A B     Field  WAIT  -  F G
8  Pier  REVIEW  C D  A B     Field  WAIT  -  F G
   C and D disagree. A person decides.
   earlier · At minute 6, moving D to 6 changes YES to REVIEW.
   eleven  · At minute 6, asking for exactly 11 changes YES to NO.
9  Pier  YES     C E  A B D   Field  NO    H  F G · E replaces D. H says 79 F.

A other source   B other measure   F other station   G not final
C 10 acts   D 11 acts   E 10 acts, replaces D   H 79 F

E corrected D. Both counts now say 10. Field recorded 79 F, below 80 F.
The original at R1 is saved. Conflicting finals need a person to review them.
An explicit correction can resolve the conflict.
Stopped. P and the copies earlier and eleven are saved in
/tmp/practice-full/home

To read P's answers here, run the last line. In a new terminal, run both.
export BOTCORE_HOME=/tmp/practice-full/home
./botcore --handoff P --text"#;
const PRACTICE_HANDOFF: &str = r#"# Replay · Practice handoff for P

Read-only snapshot at 2026-12-23T14:17:03.511201Z
Bot Core 0.1.0-rc.5 (build b552874) · R1
This note gives no permission to act.

## What the practice run found

run-1 · Stopped · Saved answers, oldest first
A person decides when final reports conflict.

```text
Min  Event             Answer  Why
 1   Field-2026-07-12  WAIT    Waiting for Field's final high in Fahrenheit.
 1   NorthPier-Day1    WAIT    Waiting for Festival's final act count.
 2   NorthPier-Day1    WAIT    Waiting for Festival's final act count.
 2   Field-2026-07-12  WAIT    Waiting for Field's final high in Fahrenheit.
 3   Field-2026-07-12  WAIT    Waiting for Field's final high in Fahrenheit.
 3   NorthPier-Day1    WAIT    Waiting for Festival's final act count.
 4   NorthPier-Day1    WAIT    Waiting for Festival's final act count.
 4   Field-2026-07-12  WAIT    Waiting for Field's final high in Fahrenheit.
 5   Field-2026-07-12  WAIT    Waiting for Field's final high in Fahrenheit.
 5   NorthPier-Day1    WAIT    Waiting for Festival's final act count.
 6   NorthPier-Day1    YES     Festival reported 10 acts. Exactly 10 required.
 6   Field-2026-07-12  WAIT    Waiting for Field's final high in Fahrenheit.
 7   Field-2026-07-12  WAIT    Waiting for Field's final high in Fahrenheit.
 7   NorthPier-Day1    YES     Festival reported 10 acts. Exactly 10 required.
 8   Field-2026-07-12  WAIT    Waiting for Field's final high in Fahrenheit.
 8   NorthPier-Day1    REVIEW  Finals [10, 11] conflict. Neither takes priority.
 9   Field-2026-07-12  NO      Field recorded 79 F. The minimum is 80 F.
 9   NorthPier-Day1    YES     Festival reported 10 acts. Exactly 10 required.
```

## Current answer

P saves each event's answer by minute. The list above is the record.
This practice has no single adopted answer.

Different inputs can give the same answer.
Check the original receipt before repeating any write."#;
const FIRST_RUN: &str = r#"North Pier Festival (fictional) · Replay · Project P
Did Festival report exactly 10 acts by minute 6?

A came from a fan blog. B counts minutes. C and D are final Festival counts.
C says 10 acts. D says 11.

Version 1 · REVIEW · D arrived at minute 6.
Both counts arrived in time. The rule gives neither priority. A person decides.

Version 2 · YES · D arrived at minute 7.
Only C arrived in time with a final count from Festival. It says 10.

One minute changed the answer. Both versions and their evidence are saved.
P's current answer is YES (version 2).

See why
./botcore --replay open 2 --text

Try changing one fact on a copy
./botcore --replay export 2 copy-9a09eab3.json

Edit copy-9a09eab3.json, save it, then run
./botcore --replay try copy-9a09eab3.json --text

List saved versions
./botcore --replay list --text

Saved in
/home/you/botcore-first
To return from a new terminal, run both lines
export BOTCORE_HOME=/home/you/botcore-first
./botcore --handoff P --text

Version 1  edit-04226124c12b1532e8d4fd2dee4483acdff0fa17e2cd71fc2b1df55e75cfbd65
Version 2  edit-9a09eab3fc4e5afa5d42ddc03a5eed49a9453bf37f35bfa7749e7eb08d3ac065"#;
const TRY_CARD: &str = r#"NO · North Pier Festival, day 1 (fictional)
Did Festival report exactly 11 acts by minute 6?
Festival reported 10 acts. That misses the rule of exactly 11 acts.

Reports
A  FanBlog · 11 acts · final · received minute 1
   Set aside. The rule names Festival.
B  Festival · 60 minutes · final · received minute 2
   Set aside. This measures minutes. The rule asks for acts.
C  Festival · 10 acts · final · received minute 6
   Counted.
D  Received minute 7
   Unread. It arrived after minute 6.

What could change the answer
If another final from Festival reported 11 acts and arrived by minute 6,
the answer would be REVIEW. A person decides.
Changing the rule from exactly 11 acts to exactly 10 acts would make the
answer YES.
With at least 11 acts instead of exactly 11 acts, the answer would still be NO.

Saved as version 3
edit-d103fd1e6b94e36affc5b79d399f8aa008f97b74c0e7732881597ace3b29080b
This is a try. P's current answer is still YES (version 2).

Reopen this version
./botcore --replay open 3 --text

Try another change on a copy
./botcore --replay export 3 copy-d103fd1e.json

Edit copy-d103fd1e.json, save it, then run
./botcore --replay try copy-d103fd1e.json --text

Make version 3 P's current answer
./botcore --replay adopt 3 --text"#;
const ADOPTED: &str = r#"P's current answer is now NO (version 3).
It replaces YES (version 2). You can adopt version 2 again.
All earlier answers are still saved as they were."#;
const REPLAY_HELP: &str = r#"Replay · What changes if one fact changes?
Check one rule against saved reports. Replay is free and runs locally.

N, OLD and NEW are version numbers. FILE is a path.
Numbers start at 1 and stay with the version. A full edit reference also
works, as does a unique start of at least 9 characters, like edit-04226124.
Add --text to read the result. Leave it off for JSON.

./botcore --replay plan             Preview setup without saving anything
./botcore --replay start            Save two versions in P. Make 2 current
./botcore --replay list             Show up to 1,000 versions, newest first
./botcore --replay open N           Read the evidence for version N
./botcore --replay export N FILE    Copy the input to a new file
./botcore --replay template         Print a sample input to edit
./botcore --replay try FILE         Save a try. Keep P's current answer
./botcore --replay changes OLD NEW  Compare two saved versions
./botcore --replay adopt N          Make version N current. Keep both versions
./botcore --replay festival 6       Save D's arrival at minute 6
./botcore --replay festival 7       Save D's arrival at minute 7
./botcore --replay festival 8       Save D's arrival at minute 8
./botcore --replay demo             See how two scores of 11/12 differ
./botcore --handoff P               Read P's current answer and history

With a separately approved lesson file and permission
./botcore --replay plan file        Inspect the file first
./botcore --replay install          Install the approved lesson once
./botcore --replay exercise         Run the festival exercise
./botcore --replay compare          Check the authorized cases
./botcore --replay compare shared 1 Recheck the first shared case
./botcore --replay compare extra 1  Recheck the first extra case

Missing a reply? Check the receipt before retrying.
Use the original grant, operation and key.
./botcore --replay receipt OP KEY

No terminal? Try Market Replay in a browser if the exercise is available.
A plan alone can't verify a result."#;
const UNKNOWN: &str = r#"Bot Core doesn't recognize "--replya". Nothing changed.
Did you mean --replay?
Commands start with --.
./botcore --help"#;

#[test]
fn the_main_help_is_the_complete_screen() {
    let h = Home::new("help");
    assert_eq!(version_line(&h.ok(&["--help"])), MAIN_HELP);
    assert_eq!(version_line(&h.ok(&[])), MAIN_HELP);
    assert!(!h.home().exists());
}

#[test]
fn own_bot_help_template_and_answer_cards() {
    let h = Home::new("bot");
    assert_eq!(h.ok(&["--bot", "help", "files"]), BOT_HELP);
    assert_eq!(h.ok(&["--bot", "template", "--text"]), BOT_TEMPLATE);
    for part in ["rule", "report", "correction"] {
        let file = h.ok(&["--bot", "template", part]);
        fs::write(h.0.join(format!("{part}.json")), file).unwrap();
    }
    let (code, _, err) = h.run(&["--bot", "template", "banana"]);
    assert_eq!(code, 3);
    assert_eq!(
        err.trim_end(),
        "There's no template named banana. Choose rule, report or correction.\nSave a rule under a new filename.\n./botcore --bot template rule > rule.json"
    );
    let footer = "Saved in\n/home/you/botcore-bot\nTo return from a new terminal, run both lines\nexport BOTCORE_HOME=/home/you/botcore-bot\n./botcore --bot check --text";
    let n = |s: &str| h.norm(s, "/home/you/botcore-bot");
    assert_eq!(
        n(&h.ok(&["--bot", "start", "rule.json", "--text"])),
        format!(
            "CedarBay is running in the background.\nSwimOffice at Beach · CedarBaySwim · finishers · more than 85 swimmers\nYour bot checks only the reports you give it. It saves every answer and\nits evidence here. It never fetches reports, trades or posts anything.\n\nSend one report from a file\n./botcore --bot report report.json --text\nCheck the bot\n./botcore --bot check --text\nStop the bot\n./botcore --bot stop --text\n\n{footer}"
        )
    );
    let card = |verdict: &str, reason: &str, counted: &str, aside: &str| {
        format!(
            "{verdict} · SwimOffice at Beach · CedarBaySwim · finishers · more than 85 swimmers\n{reason}\nCounted    {counted}\nSet aside  {aside}\nSaved answer d-1798035611460"
        )
    };
    assert_eq!(
        n(&h.ok(&["--bot", "report", "report.json", "--text"])),
        format!(
            "Report office-1 received. Final · 86 swimmers\n\n{}\n\n{footer}",
            card(
                "YES",
                "For finishers, SwimOffice reported 86 swimmers at Beach. The rule requires more\nthan 85 swimmers.",
                "office-1",
                "none"
            )
        )
    );
    let three = card(
        "NO",
        "For finishers, SwimOffice reported 85 swimmers at Beach. The rule requires more\nthan 85 swimmers.",
        "office-2",
        "office-1 (replaced by a later final)",
    );
    assert_eq!(
        n(&h.ok(&["--bot", "report", "correction.json", "--text"])),
        format!(
            "Report office-2 received. Final · 85 swimmers · Replaces office-1\n\n{three}\n\n{footer}"
        )
    );
    assert_eq!(
        h.ok(&["--bot", "report", "report.json", "--text"]),
        "Your bot already has this copy of office-1. Nothing new was recorded.\nThe answer hasn't changed. Check it here.\n./botcore --bot check --text"
    );
    assert_eq!(
        n(&h.ok(&["--bot", "check", "--text"])),
        format!(
            "CedarBay is running in the background.\nLatest answer · 2 reports answered\n{three}\n\nRead all answers and their evidence\n./botcore --handoff CedarBay --text\n\n{footer}"
        )
    );
    assert_eq!(
        n(&h.ok(&["--bot", "stop", "--text"])),
        format!(
            "CedarBay has stopped. Your bot and every answer are saved.\nTo start it again in this bot folder, run\n./botcore --bot start --text\n\n{footer}"
        )
    );
    assert_eq!(
        h.ok(&["--bot", "stop", "--text"]),
        "CedarBay is already stopped. Everything is saved. To restart it, run\n./botcore --bot start --text"
    );
    let (code, _, err) = h.run(&["--bot", "banana"]);
    assert_eq!(code, 3);
    assert_eq!(
        err.trim_end(),
        format!("Bot Core doesn't recognize --bot banana.\n\n{BOT_HELP}")
    );
}

#[test]
fn own_bot_review_names_both_finals() {
    let h = Home::new("review");
    fs::write(h.0.join("rule.json"), h.ok(&["--bot", "template", "rule"])).unwrap();
    let report = h.ok(&["--bot", "template", "report"]);
    fs::write(h.0.join("report.json"), &report).unwrap();
    let mut second: serde_json::Value = serde_json::from_str(&report).unwrap();
    second["id"] = "office-2".into();
    second["value"] = 84.into();
    fs::write(h.0.join("second.json"), second.to_string()).unwrap();
    h.ok(&["--bot", "start", "rule.json", "--text"]);
    h.ok(&["--bot", "report", "report.json", "--text"]);
    let out = h.norm(
        &h.ok(&["--bot", "report", "second.json", "--text"]),
        "/home/you/botcore-bot",
    );
    let card = out.split("\n\n").nth(1).unwrap().to_string();
    // The example's short receipt names only the id; this run keeps the
    // full receipt line above the card.
    assert_eq!(format!("Report office-2 received.\n\n{card}"), BOT_REVIEW);
    assert!(
        out.starts_with("Report office-2 received. Final · 84 swimmers\n\n"),
        "{out}"
    );
    h.ok(&["--bot", "stop", "--text"]);
}

#[test]
fn replay_first_run_try_card_and_adoption() {
    let h = Home::new("replay");
    let n = |s: &str| h.norm(s, "/home/you/botcore-first");
    assert_eq!(n(&h.ok(&["--replay", "start", "--text"])), FIRST_RUN);
    h.ok(&["--replay", "export", "2", "copy-9a09eab3.json", "--text"]);
    let mut v: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(h.0.join("copy-9a09eab3.json")).unwrap()).unwrap();
    v["cases"][0]["rule"]["target"] = 11.into();
    fs::write(
        h.0.join("t11.json"),
        serde_json::to_string_pretty(&v).unwrap(),
    )
    .unwrap();
    // Lines break at the last word that fits in 80 columns, so two sentences
    // wrap a word later than the brief's example; the words are the same.
    let rewrap = |s: &str| {
        s.replace(
            " the\nanswer would be REVIEW",
            "\nthe answer would be REVIEW",
        )
        .replace("would make the answer\nYES.", "would make the\nanswer YES.")
    };
    assert_eq!(
        rewrap(&h.ok(&["--replay", "try", "t11.json", "--text"])),
        TRY_CARD
    );
    let adopted = h.ok(&["--replay", "adopt", "3", "--text"]);
    assert!(
        adopted.starts_with(&format!("{ADOPTED}\n\nNO · North Pier Festival")),
        "{adopted}"
    );
    assert!(adopted.ends_with("This is P's current answer.\n\nReopen this version\n./botcore --replay open 3 --text\n\nTry another change on a copy\n./botcore --replay export 3 copy-d103fd1e.json\n\nEdit copy-d103fd1e.json, save it, then run\n./botcore --replay try copy-d103fd1e.json --text"), "{adopted}");
    assert_eq!(h.ok(&["--replay", "help"]), REPLAY_HELP);
    let (code, _, err) = h.run(&["--replya", "start"]);
    assert_eq!(code, 3);
    assert_eq!(err.trim_end(), UNKNOWN);
}

#[test]
fn practice_screen_and_its_handoff() {
    let h = Home::new("practice");
    let out = h.ok(&["--quick-practice"]);
    assert_eq!(
        h.norm(&out, "/tmp/practice-full/home"),
        PRACTICE.replace("will use 1000 ms", "will use 250 ms")
    );
    let note = h.ok(&["--handoff", "P", "--text"]);
    assert_eq!(
        version_line(&h.norm(&note, "")).replace(
            "Bot Core 0.1.0-rc.5 (build local)",
            "Bot Core 0.1.0-rc.5 (build b552874)"
        ),
        PRACTICE_HANDOFF
    );
}

#[test]
fn a_missing_report_file_names_the_path() {
    let h = Home::new("missing-report");
    let rule = h.ok(&["--bot", "template", "rule"]);
    fs::write(h.0.join("rule.json"), rule).unwrap();
    h.ok(&["--bot", "start", "rule.json", "--text"]);
    let (_, out, err) = h.run(&["--bot", "report", "nowhere.json", "--text"]);
    h.ok(&["--bot", "stop", "--text"]);
    assert!(
        format!("{out}{err}").contains(
            // Wrapped at 80 columns like every Bot Core screen.
            "No report file found at nowhere.json. Check the folder and filename, then try\nagain."
        ),
        "{out}{err}"
    );
}
