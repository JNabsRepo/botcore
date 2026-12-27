//! The front page is what a newcomer, or their AI chat, follows first. These
//! tests run its worked example exactly as printed and check that every page
//! it links to is in the repository.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn section<'a>(page: &'a str, heading: &str) -> &'a str {
    let from = page
        .split_once(&format!("\n## {heading}\n"))
        .unwrap_or_else(|| panic!("no section {heading}"))
        .1;
    from.split_once("\n## ").map_or(from, |(body, _)| body)
}
/// Every fenced block with this label, in order. A block inside a numbered
/// step is indented; the indent isn't part of what a person copies.
fn blocks(text: &str, label: &str) -> Vec<String> {
    let mut found = vec![];
    let mut open: Option<(usize, String)> = None;
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        match &mut open {
            None if line.trim() == format!("```{label}") => open = Some((indent, String::new())),
            None => {}
            Some(_) if line.trim() == "```" => found.push(open.take().unwrap().1),
            Some((skip, body)) => {
                body.push_str(line.get(*skip..).unwrap_or(""));
                body.push('\n');
            }
        }
    }
    assert!(open.is_none(), "unclosed block");
    found
}

/// Runs every command in this text as one person would, in one folder, and
/// checks that everything the page shows is printed, in that order.
fn follow(part: &str) {
    let session = Session::new();
    fs::create_dir(&session.root).unwrap();
    symlink(env!("CARGO_BIN_EXE_botcore"), session.root.join("botcore")).unwrap();
    let steps = blocks(part, "console");
    assert!(steps.len() > 5, "every step has its commands");
    // The page's folder is the one `git clone` makes in the home folder.
    let script = steps.join("\n").replace("~/bot-core", "~/");
    let out = Command::new("sh")
        .arg("-euc")
        .arg(script)
        .current_dir(&session.root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &session.root)
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success(),
        "{said}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut rest = said.as_str();
    let shown = blocks(part, "text");
    assert!(shown.len() >= 5);
    for block in shown {
        let at = rest
            .find(&block)
            .unwrap_or_else(|| panic!("not printed, or out of order:\n{block}\n---\n{said}"));
        rest = &rest[at + block.len()..];
    }
}

#[test]
fn the_first_bot_works_as_printed() {
    let page = fs::read_to_string(repo().join("README.md")).unwrap();
    follow(section(&page, "Make your first bot"));
}

#[test]
fn the_same_bot_from_files_works_as_printed() {
    follow(&fs::read_to_string(repo().join("docs/FILES.md")).unwrap());
}

/// The front page says the same ID comes back and the saved records still have
/// one entry for it. The example leaves them where it says, on every run.
#[test]
fn the_restart_example_leaves_one_record_for_the_repeated_id() {
    let session = Session::new();
    fs::create_dir(&session.root).unwrap();
    for file in fs::read_dir(repo().join("examples/offline-alert-starter-v1")).unwrap() {
        let file = file.unwrap();
        if file.file_type().unwrap().is_file() {
            fs::copy(file.path(), session.root.join(file.file_name())).unwrap();
        }
    }
    let python = |args: &[&str]| {
        let out = Command::new("python3")
            .args(args)
            .current_dir(&session.root)
            .output()
            .expect("this test needs python3");
        let said = String::from_utf8(out.stdout).unwrap();
        let told = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "{said}\n{told}");
        (said, told)
    };
    python(&["verify.py"]);
    for _ in 0..2 {
        let (shown, told) = python(&["starter.py", "--show"]);
        let steps: Vec<(Option<String>, String)> = serde_json::from_str(&shown).unwrap();
        let sent = |n: usize| (steps[n - 1].0.as_deref(), steps[n - 1].1.as_str());
        assert_eq!(sent(7), (Some("event-2"), "applied"));
        assert_eq!(sent(8), (Some("event-2"), "repeat_ignored"));
        let at = told.trim().strip_prefix("wrote ").unwrap();
        let saved = fs::read_to_string(at).unwrap();
        let saved: Vec<String> = serde_json::from_str(&saved).unwrap();
        assert_eq!(saved, ["event-1", "event-2"]);
    }
}

/// Every other command the front page prints for a bot is one that works:
/// the lines for other questions make their bots, and the "come back" table
/// answers for the bot from the steps.
#[test]
fn every_line_in_the_tables_works() {
    let session = Session::new();
    fs::create_dir(&session.root).unwrap();
    let page = fs::read_to_string(repo().join("README.md")).unwrap();
    let lines = section(&page, "Make your first bot")
        .lines()
        .filter(|l| l.starts_with('|'))
        .flat_map(|l| l.split('`').skip(1).step_by(2))
        .filter_map(|c| c.strip_prefix("./botcore "))
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 11);
    let run = |line: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_botcore"))
            .args(line.split(' '))
            .env_clear()
            .env("HOME", &session.root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{line}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let (makes, uses): (Vec<&str>, Vec<&str>) =
        lines.into_iter().partition(|l| l.starts_with("--bot new "));
    assert_eq!(makes.len(), 7);
    run("--bot new example-bot Maple-Hollow-Office Maple-Hollow-Friday snowfall at-least 5 inches");
    for line in uses.iter().chain(&makes) {
        run(line);
    }
    for line in &makes {
        run(&format!("--bot stop {}", line.split(' ').nth(2).unwrap()));
    }
    run("--bot stop example-bot");
}

/// A terminal reads these marks as something else, so no line a person copies
/// from the front page has one.
#[test]
fn no_line_to_type_has_a_mark_a_terminal_eats() {
    let page = fs::read_to_string(repo().join("README.md")).unwrap();
    let shown = page
        .split('`')
        .filter(|c| c.starts_with("./botcore ") || c.starts_with(".\\botcore"));
    let typed = blocks(&page, "console").join("\n");
    let lines = shown.chain(typed.lines().filter(|l| l.contains("botcore --bot")));
    let lines = lines.collect::<Vec<_>>();
    assert!(lines.len() > 20, "{lines:#?}");
    for line in lines {
        let eaten = |c| "$!*'\"&()<>#;|~{}[]?".contains(c);
        assert!(!line.contains(eaten), "{line}");
    }
}

/// README.md is what front-page/write.sh prints, and every link inside it leads
/// somewhere on the page.
#[test]
fn the_front_page_is_written_from_its_source() {
    let out = Command::new(repo().join("front-page/write.sh"))
        .arg("show")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let page = fs::read_to_string(repo().join("README.md")).unwrap();
    assert!(
        page == String::from_utf8(out.stdout).unwrap(),
        "run ./front-page/write.sh to write README.md again"
    );
    assert!(!page.contains("<!--"), "a mark was left on the page");
    assert!(!page.contains("\n\n\n"), "a gap was left on the page");
    let anchors: Vec<_> = page
        .lines()
        .filter_map(|l| l.trim_start_matches('#').strip_prefix(' '))
        .map(|h| {
            h.to_lowercase()
                .replace(' ', "-")
                .replace(['’', '\'', '?'], "")
        })
        .collect();
    for link in page.split("](#").skip(1) {
        let to = link.split_once(')').unwrap().0;
        assert!(anchors.iter().any(|a| a == to), "no heading for #{to}");
    }
    assert!(page.contains("\n## Use it in your browser\n"));
}

/// The public address is one setting, in front-page/address.txt. The front page
/// prints it as it's written there, and browser-bot/build.sh puts it in the
/// browser page, so changing it there and running write.sh changes it everywhere.
#[test]
fn the_public_address_is_one_setting() {
    let address = fs::read_to_string(repo().join("front-page/address.txt")).unwrap();
    let source = fs::read_to_string(repo().join("front-page/source.txt")).unwrap();
    assert!(
        !source.contains("github.com"),
        "write {{{{address}}}} instead"
    );
    let browser = fs::read_to_string(repo().join("browser-bot/page.html")).unwrap();
    assert!(!browser.contains("github.com") && browser.contains("\"{{address}}/archive/"));
    let page = fs::read_to_string(repo().join("README.md")).unwrap();
    assert!(page.contains(&format!(
        "]({}/archive/refs/heads/main.zip)",
        address.trim()
    )));
    assert_eq!(
        page.matches("github.com").count(),
        page.matches(address.trim()).count()
    );
    let mut folders = vec![repo()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                if !["target", "dist", ".git"].iter().any(|n| name == *n) {
                    folders.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "md")
                && path != repo().join("README.md")
            {
                let text = fs::read_to_string(&path).unwrap();
                assert!(!text.contains("github.com/JNabsRepo/"), "{path:?}");
            }
        }
    }
}

/// The Railway part is one setting too, and says a referral is one. The folder is
/// copied so the setting can be changed without touching this one.
#[test]
fn the_railway_part_shows_only_with_a_template_and_owns_up_to_a_referral() {
    let folder = Session::new();
    let at = folder.root.join("front-page");
    fs::create_dir_all(&at).unwrap();
    for name in ["source.txt", "address.txt", "write.sh"] {
        fs::copy(repo().join("front-page").join(name), at.join(name)).unwrap();
    }
    let page = |template: &str, referral: &str| {
        let set = format!("# referral=no\ntemplate={template}\nreferral={referral}\n");
        fs::write(at.join("railway.txt"), set).unwrap();
        let out = Command::new(at.join("write.sh"))
            .arg("show")
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    };
    // With no template there's nothing to deploy, so nothing is said.
    for referral in ["", "abC123"] {
        let (_, none) = page("", referral);
        assert!(!none.contains("Railway") && !none.contains("railway"));
    }
    let (_, page_on) = page("bot-core", "abC123");
    assert!(page_on.contains("](https://railway.com/deploy/bot-core)"));
    assert!(!page_on.contains("\n\n\n") && !page_on.contains("<!--") && !page_on.contains("{{"));
    let part = section(&page_on, "Put it on Railway");
    // Every part it sends people to is there.
    let guide = fs::read_to_string(repo().join("docs/RAILWAY.md")).unwrap();
    let parts = page_on
        .split("](docs/RAILWAY.md#")
        .skip(1)
        .map(|l| l.split_once(')').unwrap().0.replace('-', " "))
        .collect::<Vec<_>>();
    assert_eq!(parts.len(), 2, "{parts:?}");
    for name in parts {
        let title = format!("\n## {name}\n");
        assert!(guide.to_lowercase().contains(&title), "{name}");
    }
    // It says the links pay before it gives one.
    let own_up = part.find("Railway pays Sloppy Stakes a share.").unwrap();
    assert!(own_up < part.find("](https://railway.com").unwrap());
    assert!(page_on.contains("](https://railway.com?referralCode=abC123)"));
    assert_eq!(page_on.matches("referralCode").count(), 1);
    // The table and the list of ideas send people there too.
    assert_eq!(
        page_on
            .matches("[put it on Railway](#put-it-on-railway)")
            .count(),
        2
    );
    assert!(!page("bot-core", "").0, "a paid link with no code");
    for bad in ["a b", "x)", "a/b", "a&b"] {
        assert!(!page("bot-core", bad).0, "{bad}");
    }
}

#[test]
fn every_page_the_guides_link_to_is_here() {
    let root = repo();
    let mut waiting = vec![PathBuf::from("README.md")];
    let mut seen = vec![];
    while let Some(page) = waiting.pop() {
        if seen.contains(&page) {
            continue;
        }
        let text = fs::read_to_string(root.join(&page))
            .unwrap_or_else(|e| panic!("{}: {e}", page.display()));
        for link in text.split("](").skip(1) {
            let dest = link.split_once(')').unwrap().0;
            if dest.starts_with('#') || dest.starts_with("https://") {
                continue;
            }
            let (dest, part) = dest.split_once('#').unwrap_or((dest, ""));
            let mut to = page.parent().unwrap_or(Path::new("")).to_path_buf();
            for step in Path::new(dest) {
                if step == ".." {
                    assert!(to.pop(), "{dest} leaves the repository");
                } else {
                    to.push(step);
                }
            }
            assert!(
                root.join(&to).is_file(),
                "{} links to {dest}",
                page.display()
            );
            // A link to a part of a page names a heading that's on it.
            if !part.is_empty() {
                let there = fs::read_to_string(root.join(&to)).unwrap();
                assert!(
                    there
                        .lines()
                        .any(|l| l.strip_prefix("## ").is_some_and(|h| h
                            .to_lowercase()
                            .replace(' ', "-")
                            .replace(['’', '\'', '?'], "")
                            == part)),
                    "{} links to {dest}#{part}",
                    page.display()
                );
            }
            if to.extension().is_some_and(|e| e == "md") {
                waiting.push(to);
            }
        }
        seen.push(page);
    }
    for page in [
        "docs/REFERENCE.md",
        "docs/BUILD.md",
        "docs/FILES.md",
        "docs/WINDOWS-LINUX.md",
        "START-HERE.md",
        "LIMITS.md",
        "docs/RAILWAY.md",
    ] {
        assert!(
            seen.contains(&PathBuf::from(page)),
            "nothing links to {page}"
        );
    }
}
