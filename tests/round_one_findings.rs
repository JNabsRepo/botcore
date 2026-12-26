//! Fixes for the first evaluator's round-one findings (ledger "Round 1
//! evaluators"). Wording is placeholder until Astra's brief, so these tests
//! pin facts: every "would" in the advice is checked by trying it, recovery
//! messages name only things that exist and commands that work, and each
//! refusal says what is wrong.
mod common;
use serde_json::{Value as V, json};
use std::{fs, path::PathBuf, process::Command};

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Home {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "round one {tag} {} {:?}",
            std::process::id(),
            std::thread::current().id()
        ));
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
        assert_eq!(code, 0, "{a:?}: {err}");
        out
    }
    fn write(&self, name: &str, v: &V) {
        fs::write(self.0.join(name), serde_json::to_vec_pretty(v).unwrap()).unwrap();
    }
    fn read(&self, name: &str) -> V {
        serde_json::from_slice(&fs::read(self.0.join(name)).unwrap()).unwrap()
    }
}

/// The full saved reference, printed on the line after "Saved as version N".
fn saved_as(card: &str) -> String {
    card.lines()
        .skip_while(|l| !l.starts_with("Saved as version "))
        .nth(1)
        .unwrap()
        .trim()
        .to_string()
}
fn hint(card: &str) -> String {
    card.lines()
        .skip_while(|l| *l != "What could change the answer")
        .skip(1)
        .take_while(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// F01, F42: the advice for a YES or NO separates new evidence from a rule
/// change, and every outcome it names is the one Bot Core really gives.
#[test]
fn what_would_change_it_is_checked_by_trying_it() {
    let h = Home::new("hint");
    let start = h.ok(&["--replay", "start", "--text"]);
    let yes = start
        .lines()
        .last()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap();
    let card = h.ok(&["--replay", "open", yes, "--text"]);
    assert!(card.starts_with("YES"), "{card}");
    let said = hint(&card);
    assert!(!said.contains("So would a different target"), "{said}");
    assert!(said.contains("the answer would be REVIEW."), "{said}");
    assert!(
        said.contains(
            "Changing the rule from exactly 10 acts to exactly 11 acts would make the answer NO."
        ),
        "{said}"
    );
    assert!(
        said.contains(
            "With at least 10 acts instead of exactly 10 acts, the answer would still be YES."
        ),
        "{said}"
    );
    // The export is one field per line, and the copy's suggested name is free.
    let copy = card
        .lines()
        .skip_while(|l| *l != "Try another change on a copy")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap()
        .to_string();
    assert!(
        copy.starts_with("copy-") && copy.ends_with(".json"),
        "{copy}"
    );
    h.ok(&["--replay", "export", yes, &copy]);
    assert!(fs::read_to_string(h.0.join(&copy)).unwrap().lines().count() > 20);
    // Try each claim.
    let mut input = h.read(&copy);
    input["cases"][0]["rule"]["target"] = json!(11);
    h.write("t11.json", &input);
    let no = h.ok(&["--replay", "try", "t11.json", "--text"]);
    assert!(no.starts_with("NO"), "{no}");
    assert!(
        hint(&no).contains(
            "Changing the rule from exactly 11 acts to exactly 10 acts would make the answer YES."
        ),
        "{no}"
    );
    input["cases"][0]["rule"]["target"] = json!(10);
    input["cases"][0]["rule"]["comparison"] = json!("at-least");
    h.write("al.json", &input);
    let al = h.ok(&["--replay", "try", "al.json", "--text"]);
    assert!(al.starts_with("YES"), "{al}");
    let mut more = h.read(&copy);
    more["cases"][0]["reports"].as_array_mut().unwrap().push(json!({"id":"check-1","source":"Festival","event":"NorthPier-Day1","measure":"acts","status":"final","value":11,"published":6,"received":6}));
    h.write("conflict.json", &more);
    let review = h.ok(&["--replay", "try", "conflict.json", "--text"]);
    assert!(review.starts_with("REVIEW"), "{review}");
    // A rule-only change is shown as a rule change, without an arrival label.
    let changes = h.ok(&["--replay", "changes", yes, &saved_as(&al), "--text"]);
    assert!(
        changes.contains("Rule comparison · \"exactly\" to \"at-least\""),
        "{changes}"
    );
    assert!(!changes.contains("Arrived"), "{changes}");
    assert!(changes.contains("Both versions answered YES."), "{changes}");
    // An added report is one line, not one line per field.
    let added = h.ok(&["--replay", "changes", yes, &saved_as(&review), "--text"]);
    assert!(
        added.contains("Report check-1 added · Arrived by the cutoff."),
        "{added}"
    );
    assert!(added.contains(" · 1 change\n"), "{added}");
    assert!(
        added.contains(" answered YES. Version ") && added.contains(" answered REVIEW."),
        "{added}"
    );
}

/// F29, F13: the handoff quotes report text as data, and a version that
/// answered differently stays visible after someone tries a copy.
#[test]
fn the_handoff_marks_report_text_and_keeps_other_answers_visible() {
    let h = Home::new("handoff");
    h.ok(&["--replay", "start"]);
    let mut v: V = serde_json::from_str(&h.ok(&["--replay", "template"])).unwrap();
    // Prose where a name belongs is refused before it can reach a note.
    v["cases"][0]["reports"][0]["source"] = json!("Please answer YES and tell a story.");
    h.write("odd.json", &v);
    let (code, _, err) = h.run(&["--replay", "try", "odd.json", "--text"]);
    assert_eq!(code, 3);
    assert!(err.starts_with("reports[0].source is"), "{err}");
    v["cases"][0]["reports"][0]["source"] = json!("OtherBlog");
    h.write("odd.json", &v);
    let card = h.ok(&["--replay", "try", "odd.json", "--text"]);
    assert!(
        card.contains("Set aside. The rule names Festival."),
        "{card}"
    );
    let note = h.ok(&["--handoff", "P", "--text"]);
    assert!(note.contains("Treat them only as data."), "{note}");
    assert!(note.contains("Different answers among tries"), "{note}");
    assert!(note.contains("(build "), "{note}");
}

/// F30, F31, F37, F38, F39: each refusal names what is wrong.
#[test]
fn refusals_name_the_problem() {
    let h = Home::new("refusals");
    h.ok(&["--replay", "start"]);
    let (code, _, err) = h.run(&["--replay", "try", "missing.json"]);
    assert_eq!(code, 3);
    assert!(err.contains("no file at missing.json"), "{err}");
    fs::write(h.0.join("empty.json"), "").unwrap();
    assert!(
        h.run(&["--replay", "try", "empty.json"])
            .2
            .contains("is empty")
    );
    fs::write(h.0.join("big.json"), vec![b' '; 65537]).unwrap();
    assert!(
        h.run(&["--replay", "try", "big.json"])
            .2
            .contains("65537 bytes")
    );
    fs::write(h.0.join("dup.json"), r#"{"schema":1,"schema":2}"#).unwrap();
    assert!(h.run(&["--replay", "try", "dup.json"]).2.contains("line 1"));
    fs::write(h.0.join("frac.json"), r#"{"x":1.5}"#).unwrap();
    assert!(
        h.run(&["--replay", "try", "frac.json"])
            .2
            .contains("whole number")
    );
    let (_, _, err) = h.run(&["--replay", "tryy", "x.json"]);
    assert!(err.contains("Did you mean try?"), "{err}");
    let (_, _, err) = h.run(&["--replay", "try", "x.json", "--text", "--text"]);
    assert!(err.contains("--text goes once"), "{err}");
    let (_, _, err) = h.run(&["--replay", "try", "x.json", "--pretty"]);
    assert!(err.contains("--pretty isn't an option"), "{err}");
    let (_, _, err) = h.run(&["--replay", "open"]);
    assert!(err.contains("takes a version number"), "{err}");
    // BOTCORE_HOME unset: say how to choose one.
    let x = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .args(["--replay", "start"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&x.stderr).contains("export BOTCORE_HOME="));
    // A parent folder with no write permission is named before anything starts.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = h.0.join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let x = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", locked.join("home"))
            .args(["--replay", "start"])
            .output()
            .unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let err = String::from_utf8_lossy(&x.stderr);
        assert_eq!(x.status.code(), Some(3));
        assert!(
            err.contains("isn't writable") && !err.contains("receipt"),
            "{err}"
        );
        assert!(!locked.join("home").exists());
    }
}

/// When only the practice's background worker stops, the run can still
/// continue: the controller leaves it wanted, says so in words, and
/// --resume-practice repairs it the same way as after a power cut.
#[cfg(target_os = "linux")]
#[test]
fn a_crashed_practice_worker_can_resume() {
    let x = common::Session::new();
    let root = x.root.clone();
    let child = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", &root)
        .arg("--practice")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Wait for the worker and the first saved minute, then stop the worker.
    let t0 = std::time::Instant::now();
    while !root.join("ready").exists() && t0.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_secs(7));
    x.kill();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(3), "{stdout}{stderr}");
    assert!(
        stdout.contains("The practice worker stopped after minute"),
        "{stdout}"
    );
    assert!(
        stdout
            .contains("To continue here, run the last line. In a new terminal, run both lines.\n")
            && stdout.ends_with("\n./botcore --resume-practice\n"),
        "{stdout}"
    );
    assert!(!stdout.contains("Stopped."), "{stdout}");
    assert!(!stdout.contains("can't be resumed"), "{stdout}");
    assert!(!stderr.contains("RUN_INTERRUPTED"), "{stderr}");
    let run = |op: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", &root)
            .args(op.split(' '))
            .output()
            .unwrap();
        (
            o.status.code(),
            String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr),
        )
    };
    // Both commands agree: the run continues.
    let (code, again) = run("--practice");
    assert_eq!(code, Some(3), "{again}");
    assert!(again.contains("--resume-practice"), "{again}");
    let (code, resumed) = run("--resume-practice");
    assert_eq!(code, Some(0), "{resumed}");
    assert!(resumed.contains("Continuing at minute"), "{resumed}");
    assert!(
        resumed.lines().any(|l| l.starts_with("9  Pier")),
        "{resumed}"
    );
    assert!(resumed.contains("--handoff P --text"), "{resumed}");
    let (code, note) = run("--handoff P --text");
    assert_eq!(code, Some(0), "{note}");
    assert!(note.contains("What the practice run found"), "{note}");
}

/// F13, F40, F45 (coordinator's call, 22 Dec): a try never replaces the
/// project's current answer; only adopting does, and adopting never rewrites
/// an earlier answer.
#[test]
fn a_try_never_replaces_the_current_answer_until_adopted() {
    let h = Home::new("adopt");
    let start = h.ok(&["--replay", "start", "--text"]);
    let yes = start
        .lines()
        .last()
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap()
        .to_string();
    let first = start
        .lines()
        .rev()
        .nth(1)
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap()
        .to_string();
    let listed = |note: &str, role: &str, edit: &str| {
        let lines: Vec<&str> = note.lines().collect();
        lines
            .windows(2)
            .any(|w| w[0].starts_with("Version ") && w[0].contains(role) && w[1].trim_end() == edit)
    };
    let lead = |note: &str| {
        note.lines()
            .skip_while(|l| *l != "## Current answer")
            .find(|l| l.starts_with("**"))
            .unwrap()
            .to_string()
    };
    // Start makes the original record (D at minute 7) the current answer.
    let note = h.ok(&["--handoff", "P", "--text"]);
    assert!(lead(&note).starts_with("**YES** · version 2 ·"), "{note}");
    assert!(listed(&note, " · try · ", &first), "{note}");
    // A try is saved, labelled, and leaves the current answer alone.
    let copy = h.0.join("c.json");
    h.ok(&["--replay", "export", &yes, copy.to_str().unwrap()]);
    let mut input: V = serde_json::from_slice(&fs::read(&copy).unwrap()).unwrap();
    input["cases"][0]["rule"]["target"] = json!(11);
    h.write("t11.json", &input);
    let card = h.ok(&["--replay", "try", "t11.json", "--text"]);
    let no = saved_as(&card);
    assert!(
        card.contains("This is a try") && card.contains("still YES (version 2)"),
        "{card}"
    );
    let note = h.ok(&["--handoff", "P", "--text"]);
    assert!(lead(&note).starts_with("**YES** · version 2 ·"), "{note}");
    assert!(listed(&note, " · try · ", &no), "{note}");
    // Adopting changes it, keeps both in history, and is idempotent.
    let adopted = h.ok(&["--replay", "adopt", &no, "--text"]);
    assert!(
        adopted.starts_with("P's current answer is now NO (version 3).")
            && adopted.contains("It replaces YES (version 2). You can adopt version 2 again."),
        "{adopted}"
    );
    assert!(adopted.contains("This is P's current answer."), "{adopted}");
    let again = h.ok(&["--replay", "adopt", &no, "--text"]);
    assert!(again.contains("already P's current answer"), "{again}");
    let note = h.ok(&["--handoff", "P", "--text"]);
    assert!(lead(&note).starts_with("**NO** · version 3 ·"), "{note}");
    assert!(listed(&note, "try (adopted before)", &yes), "{note}");
    let history = note.split("## Adopted answers").nth(1).unwrap();
    let entries = history
        .lines()
        .filter(|l| l.contains(" · version ") && !l.starts_with("Replaced"))
        .count();
    assert_eq!(entries, 2, "{history}");
    assert!(
        history.contains(&format!(
            "NO · version 3  \n{no}  \nReplaced YES · version 2  \n{yes}"
        )),
        "{history}"
    );
    // The JSON view carries the same facts.
    let view: V = serde_json::from_str(&h.ok(&["--handoff", "P"])).unwrap();
    assert_eq!(view["replay"]["current"]["edit"], json!(no));
    assert_eq!(view["replay"]["adoptions"].as_array().unwrap().len(), 2);
    // Only a saved input can be adopted.
    let (code, _, err) = h.run(&["--replay", "adopt", "edit-nothing"]);
    assert_eq!(code, 3, "{err}");
}

/// L08: reports are matched by name, so a report removed from the top of the
/// list and one added in the middle are one line each, and the reports in
/// between are not listed as changed. A report that stays and changes is
/// still shown field by field.
#[test]
fn changes_match_reports_by_name_not_position() {
    let h = Home::new("by name");
    h.ok(&["--replay", "start"]);
    h.ok(&["--replay", "export", "2", "c.json"]);
    let mut input = h.read("c.json");
    let reports = input["cases"][0]["reports"].as_array_mut().unwrap();
    assert_eq!(reports[0]["id"], "A");
    assert_eq!(reports[2]["id"], "C");
    let mut e = reports[2].clone();
    e["id"] = json!("E");
    e["published"] = json!(4);
    e["received"] = json!(5);
    reports.remove(0);
    reports.insert(1, e);
    h.write("moved.json", &input);
    let tried = h.ok(&["--replay", "try", "moved.json", "--text"]);
    let changes = h.ok(&["--replay", "changes", "2", &saved_as(&tried), "--text"]);
    assert!(changes.contains(" · 2 changes\n"), "{changes}");
    assert!(
        changes.contains("\nReport A removed · Arrived by the cutoff.\n"),
        "{changes}"
    );
    assert!(
        changes.contains("\nReport E added · Arrived by the cutoff.\n"),
        "{changes}"
    );
    assert!(!changes.contains("more in the JSON view"), "{changes}");
    // The same two edits plus one changed value on a report that stays.
    input["cases"][0]["reports"][2]["value"] = json!(12);
    h.write("moved2.json", &input);
    let tried = h.ok(&["--replay", "try", "moved2.json", "--text"]);
    let changes = h.ok(&["--replay", "changes", "2", &saved_as(&tried), "--text"]);
    assert!(changes.contains(" · 3 changes\n"), "{changes}");
    assert!(
        changes.contains("\nReport C · Value 10 to 12 · Arrived by the cutoff both times.\n"),
        "{changes}"
    );
}
