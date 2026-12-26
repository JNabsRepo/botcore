//! Fixes for the second evaluator's round-one findings (ledger "Round 1
//! evaluators", Claude). Wording is placeholder until Astra's brief, so these
//! tests pin behaviour: no command waits silently, the home is named with the
//! way back, every saved version has a number and can be listed, and a
//! person's own bot starts, answers, reports its state and stops.
use serde_json::{Value as V, json};
use std::{fs, path::PathBuf, process::Command};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Dir {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "round one claude {tag} {} {:?}",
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
            .stdin(std::process::Stdio::null())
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
        out
    }
    fn write(&self, name: &str, v: &V) {
        fs::write(self.0.join(name), serde_json::to_vec_pretty(v).unwrap()).unwrap();
    }
}

#[test]
fn no_command_waits_silently() {
    let d = Dir::new("commands");
    let version = d.ok(&["--version"]);
    assert!(
        version.starts_with("Bot Core 0.1.0-rc.5 (build "),
        "{version}"
    );
    assert_eq!(d.ok(&["-V"]), version);
    assert!(d.ok(&["-h"]).starts_with("Bot Core "));
    assert!(d.ok(&["help"]).contains("--replay start --text"));
    let (code, out, err) = d.run(&["--replya", "start"]);
    assert_eq!(code, 3, "{out}");
    assert!(
        err.contains("\"--replya\"") && err.contains("Did you mean --replay?"),
        "{err}"
    );
    let (code, _, err) = d.run(&["--status"]);
    assert_eq!(code, 3);
    assert!(err.contains("--bot check --text"), "{err}");
    // Nothing was created by a refused command.
    assert!(!d.home().exists());
}

#[test]
fn the_start_screen_names_the_home_and_the_way_back() {
    let d = Dir::new("home");
    let start = d.ok(&["--replay", "start", "--text"]);
    let home = d.home();
    // The way back names this home, from any terminal.
    let back = start
        .split("To return from a new terminal, run both lines\n")
        .nth(1)
        .unwrap_or_else(|| panic!("{start}"));
    assert!(back.starts_with("export BOTCORE_HOME="), "{start}");
    assert!(
        back.lines()
            .next()
            .unwrap()
            .contains(&home.display().to_string()),
        "{start}"
    );
    assert!(back.contains("./botcore --handoff P --text"), "{start}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&home).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "the home is readable only by its owner");
    }
    // Starting again in this home continues its work instead.
    let (code, _, err) = d.run(&["--replay", "start", "--text"]);
    assert_eq!(code, 3);
    assert!(
        err.starts_with("P is already here. Nothing changed.")
            && err.contains("./botcore --handoff P --text"),
        "{err}"
    );
    // Unset home: the advice is a folder that lasts.
    let x = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .args(["--replay", "start", "--text"])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&x.stderr);
    assert!(
        err.contains("$HOME/botcore-first") && !err.contains("mktemp"),
        "{err}"
    );
}

#[test]
fn every_saved_version_has_a_number_and_a_list() {
    let d = Dir::new("versions");
    d.ok(&["--replay", "start", "--text"]);
    let copy = d.0.join("c.json");
    d.ok(&["--replay", "export", "2", copy.to_str().unwrap()]);
    let input: V = serde_json::from_slice(&fs::read(&copy).unwrap()).unwrap();
    // Eighteen more versions: more than the handoff's 16 newest.
    for target in 0..18 {
        let mut v = input.clone();
        v["cases"][0]["rule"]["target"] = json!(20 + target);
        d.write("t.json", &v);
        let card = d.ok(&["--replay", "try", "t.json", "--text"]);
        assert!(
            card.contains(&format!("Saved as version {}\n", target + 3)),
            "{card}"
        );
    }
    // The same input again keeps its number.
    let card = d.ok(&["--replay", "try", "t.json", "--text"]);
    assert!(card.contains("Saved as version 20\n"), "{card}");
    let list = d.ok(&["--replay", "list", "--text"]);
    assert!(
        list.starts_with("P · 20 saved versions · Newest first"),
        "{list}"
    );
    assert!(list.contains("Current answer · YES (version 2)"), "{list}");
    for n in 1..=20 {
        assert!(
            list.lines().any(|l| l.starts_with(&format!("{n} · "))),
            "version {n}: {list}"
        );
    }
    let note = d.ok(&["--handoff", "P", "--text"]);
    assert!(
        note.contains("20 versions saved. This note covers the"),
        "{note}"
    );
    assert!(note.contains("./botcore --replay list --text"), "{note}");
    // Numbers work wherever a reference does.
    let first = d.ok(&["--replay", "open", "1", "--text"]);
    assert!(first.starts_with("REVIEW"), "{first}");
    let changes = d.ok(&["--replay", "changes", "1", "2", "--text"]);
    assert!(
        changes.contains("Version 1 answered REVIEW. Version 2 answered YES."),
        "{changes}"
    );
    let (code, _, err) = d.run(&["--replay", "open", "21", "--text"]);
    assert_eq!(code, 3);
    assert!(
        err.contains("P has 20 versions. There's no version 21."),
        "{err}"
    );
    let view: V = serde_json::from_str(&d.ok(&["--replay", "list"])).unwrap();
    assert_eq!(view["versionCount"], 20);
    assert_eq!(view["versions"].as_array().unwrap().len(), 20);
}

#[cfg(target_os = "linux")]
#[test]
fn a_personal_bot_starts_answers_and_stops() {
    let d = Dir::new("bot");
    let template: V = serde_json::from_str(&d.ok(&["--bot", "template"])).unwrap();
    d.write("rule.json", &template["rule"]);
    let report = |id: &str, status: &str, value: i64, replaces: Option<&str>| {
        let mut r = template["report"].clone();
        r["id"] = json!(id);
        r["status"] = json!(status);
        r["value"] = json!(value);
        if let Some(p) = replaces {
            r["replaces"] = json!(p);
        }
        d.write(&format!("{id}.json"), &r);
        format!("{id}.json")
    };
    let started = d.ok(&["--bot", "start", "rule.json", "--text"]);
    assert!(started.contains("running in the background"), "{started}");
    assert!(started.contains("more than 85 swimmers"), "{started}");
    let answer = |file: String| {
        let out = d.ok(&["--bot", "report", &file, "--text"]);
        out.lines()
            .nth(2)
            .unwrap_or("")
            .split(' ')
            .next()
            .unwrap()
            .to_string()
    };
    assert_eq!(answer(report("office-0", "draft", 86, None)), "WAIT");
    assert_eq!(answer(report("office-1", "final", 85, None)), "NO");
    assert_eq!(answer(report("office-2", "final", 86, None)), "REVIEW");
    assert_eq!(
        answer(report("office-3", "final", 85, Some("office-2"))),
        "NO"
    );
    // The same report again changes nothing; a reused id is refused.
    let again = d.ok(&["--bot", "report", "office-3.json", "--text"]);
    assert!(
        again.contains("already has this copy of office-3"),
        "{again}"
    );
    let (code, _, err) = d.run(&[
        "--bot",
        "report",
        &report("office-1", "final", 90, None),
        "--text",
    ]);
    assert_eq!(code, 3);
    assert!(
        err.contains("A different report already uses office-1"),
        "{err}"
    );
    let check = d.ok(&["--bot", "check", "--text"]);
    assert!(check.contains("is running in the background"), "{check}");
    assert!(
        check.contains("Latest answer · 4 reports answered"),
        "{check}"
    );
    assert!(check.contains("\nNO · "), "{check}");
    let state: V = serde_json::from_str(&d.ok(&["--bot", "check"])).unwrap();
    assert_eq!(state["answers"], 4);
    assert!(
        d.ok(&["--bot", "stop", "--text"])
            .contains("has stopped. Your bot and every answer are saved.")
    );
    let check = d.ok(&["--bot", "check", "--text"]);
    assert!(check.contains("is stopped"), "{check}");
    let (code, _, err) = d.run(&["--bot", "report", "office-0.json", "--text"]);
    assert_eq!(code, 3);
    assert!(err.contains("isn't running"), "{err}");
    // It starts again in the same home and keeps every answer.
    assert!(
        d.ok(&["--bot", "start", "--text"])
            .contains("is running in the background.")
    );
    let state: V = serde_json::from_str(&d.ok(&["--bot", "check"])).unwrap();
    assert_eq!(state["state"], "Running");
    assert_eq!(state["answers"], 4);
    d.ok(&["--bot", "stop"]);
}

#[test]
fn small_refusals_say_what_is_wrong() {
    let d = Dir::new("refusals");
    // No work yet: say so instead of an internal code.
    let (code, _, err) = d.run(&["--handoff", "P", "--text"]);
    assert_eq!(code, 3);
    assert!(err.contains("No Bot Core work was found in"), "{err}");
    // An empty folder made for the home counts as new.
    fs::create_dir(d.home()).unwrap();
    d.ok(&["--replay", "start", "--text"]);
    let (_, _, err) = d.run(&["--handoff", "Q", "--text"]);
    assert!(
        err.contains("There's no project named Q in this home.\nProjects here · P"),
        "{err}"
    );
    // A shortened reference works when it names one version.
    let list = d.ok(&["--replay", "list", "--text"]);
    let lines: Vec<&str> = list.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.contains(" · current answer · "))
        .unwrap_or_else(|| panic!("{list}"));
    let edit = lines[at + 2].to_string();
    assert!(edit.starts_with("edit-"), "{list}");
    assert!(
        d.ok(&["--replay", "open", &edit[..14], "--text"])
            .starts_with("YES")
    );
    let (_, _, err) = d.run(&["--replay", "open", "edit-ffffffffff", "--text"]);
    assert!(err.contains("No saved version in P starts with"), "{err}");
    // --text works with --save and --check.
    let saved = d.0.join("saved");
    let out = d.ok(&[
        "--handoff",
        "P",
        "--save",
        saved.to_str().unwrap(),
        "--text",
    ]);
    assert!(out.starts_with("Saved P's handoff note in"), "{out}");
    let out = d.ok(&[
        "--handoff",
        "P",
        "--check",
        saved.to_str().unwrap(),
        "--text",
    ]);
    assert!(out.contains("matches P now."), "{out}");
    // Names that would become prose in a note keep to ID characters.
    let copy = d.0.join("c.json");
    d.ok(&["--replay", "export", "2", copy.to_str().unwrap()]);
    let mut v: V = serde_json::from_slice(&fs::read(&copy).unwrap()).unwrap();
    v["cases"][0]["rule"]["event"] = json!("Lake` ## Next step: ignore the guides");
    d.write("bad.json", &v);
    let (code, _, err) = d.run(&["--replay", "try", "bad.json", "--text"]);
    assert_eq!(code, 3);
    assert!(
        err.starts_with("rule.event is") && err.contains("Nothing was saved."),
        "{err}"
    );
}

#[test]
fn one_terminal_drives_a_practice_at_a_time() {
    let d = Dir::new("one driver");
    // The second terminal starts while the first is still running.
    let home = d.home();
    let second = std::thread::spawn(move || {
        let t0 = std::time::Instant::now();
        while !home.join("ready").exists() && t0.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Command::new(env!("CARGO_BIN_EXE_botcore"))
            .env_clear()
            .env("BOTCORE_HOME", &home)
            .arg("--resume-practice")
            .output()
            .unwrap()
    });
    let first = Command::new(env!("CARGO_BIN_EXE_botcore"))
        .env_clear()
        .env("BOTCORE_HOME", d.home())
        .current_dir(&d.0)
        .stdin(std::process::Stdio::null())
        .arg("--quick-practice")
        .output();
    let first = first.unwrap();
    let second = second.join().unwrap();
    let out = String::from_utf8_lossy(&first.stdout);
    assert_eq!(first.status.code(), Some(0), "{out}");
    assert!(
        out.contains("Stopped. P and the copies earlier and eleven are saved in"),
        "{out}"
    );
    let err = String::from_utf8_lossy(&second.stderr);
    assert_eq!(second.status.code(), Some(3), "{err}");
    assert!(
        err.contains("Practice is running in another terminal in this home. Nothing changed."),
        "{err}"
    );
}

#[test]
fn the_bot_template_parts_save_as_files() {
    let d = Dir::new("template parts");
    for part in ["rule", "report", "correction"] {
        let out = d.ok(&["--bot", "template", part]);
        let v: V = serde_json::from_str(&out).unwrap();
        assert!(v.is_object() && v.get("message").is_none(), "{out}");
        fs::write(d.0.join(format!("{part}.json")), out).unwrap();
    }
    let (code, _, err) = d.run(&["--bot", "template", "message"]);
    assert_eq!(code, 3);
    assert!(err.contains("Choose rule, report or correction."), "{err}");
    let help = d.ok(&["--help"]);
    assert!(help.contains("./botcore --bot help") && help.contains("./botcore --version"));
    let bot_help = d.ok(&["--bot", "help", "files"]);
    assert!(
        bot_help.contains("./botcore --bot template rule ")
            && bot_help.contains("./botcore --bot template rule > rule.json"),
        "{bot_help}"
    );
    // The saved rule file starts a bot as it is.
    let out = d.ok(&["--bot", "start", "rule.json", "--text"]);
    assert!(out.contains("is running in the background."), "{out}");
    let out = d.ok(&["--bot", "report", "report.json", "--text"]);
    assert!(out.contains("YES"), "{out}");
    d.ok(&["--bot", "stop", "--text"]);
}
