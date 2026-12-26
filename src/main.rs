// A client that disconnects did not receive a reliable result. Never
// panic, echo the request or convert a lost acknowledgement to success.
const OUTPUT_LOST: &str = "Reply output unavailable. For a write, check receipt.get with the original operation and key before retrying.";
fn send_line(args: std::fmt::Arguments<'_>) -> Result<(), String> {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    if cfg!(windows) {
        // JSON and the sample files start with a brace and stay as they are.
        let words = args.to_string();
        if words.starts_with('{') {
            writeln!(out, "{words}")
        } else {
            writeln!(out, "{}", platform::commands(&words))
        }
    } else {
        writeln!(out, "{args}")
    }
    .and_then(|_| out.flush())
    .map_err(|_| OUTPUT_LOST.to_owned())
}
fn finish_line(args: std::fmt::Arguments<'_>) {
    if let Err(e) = send_line(args) {
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), "{e}");
        std::process::exit(7);
    }
}
/// Messages for a person, with commands as their own terminal takes them.
macro_rules! eprintln {
    ($($arg:tt)*) => { std::eprintln!("{}", botcore::platform::commands(&format!($($arg)*))) };
}
mod practice;
use botcore::*;
use std::{
    env,
    io::{self, Read, Write},
    path::PathBuf,
};
/// A home path that can never work, explained before any store is touched.
/// Without this a missing parent folder surfaces as STORE_UNAVAILABLE.
fn home_problem(root: &std::path::Path) -> Option<String> {
    if root.exists() {
        return (!root.is_dir()).then(|| {
            format!(
                "BOTCORE_HOME points at a file ({}), not a folder. Nothing was changed. Choose a folder path that doesn't exist yet; Bot Core creates it.",
                root.display()
            )
        });
    }
    let parent = root.parent().filter(|p| !p.as_os_str().is_empty())?;
    if !parent.is_dir() {
        return Some(format!(
            "The folder that should hold BOTCORE_HOME ({}) doesn't exist. Nothing was changed. Create it first (mkdir -p {}) or choose a path inside an existing folder; Bot Core creates the last part itself.",
            parent.display(),
            parent.display()
        ));
    }
    // A folder with no write permission at all can't hold a new home.
    parent
        .metadata()
        .is_ok_and(|m| m.permissions().readonly())
        .then(|| {
            format!(
                "Bot Core can't create BOTCORE_HOME inside {}: that folder isn't writable. Nothing was changed. Choose a folder you can write to, for example: {HOME_EXAMPLE}",
                parent.display()
            )
        })
}

const HOME_EXAMPLE: &str = "export BOTCORE_HOME=\"$HOME/botcore-first\"";
/// A path as one shell word, safe to paste into sh, bash or zsh.
fn shell_word(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+,:@%".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}
/// For an unset or empty BOTCORE_HOME: how to choose one, and how to return.
fn home_first() -> String {
    if env::var_os("BOTCORE_GRANT").is_some_and(|g| !g.is_empty()) {
        return "The assigned project isn't open. Nothing changed. Select the original private\nfolder and keep the existing grant.".into();
    }
    format!(
        "Choose a private project folder first. Bot Core can create one that lasts and\nonly you can read. An empty folder works too.\n{HOME_EXAMPLE}\nReturning to earlier work? Use the folder Bot Core printed when you started."
    )
}

/// For a program opened with a double-click on Windows.
const CLICKED: &str = "A double-click opened Bot Core. To use it, open a command window.

1. Open the folder that holds botcore.exe.
2. Click the address bar at the top. Type powershell and press Enter.
3. In the new window, type this line and press Enter.
./botcore --bot help

Press Enter to close this window.";

/// Every top-level option, for naming a mistyped one.
const COMMANDS: &[&str] = &[
    "--help",
    "--version",
    "--replay",
    "--bot",
    "--pack",
    "--practice",
    "--quick-practice",
    "--resume-practice",
    "--watch-rule",
    "--handoff",
    "--check-guides",
    "--lesson",
];
/// Edit distance, for suggestions only.
fn distance(a: &str, b: &str) -> usize {
    let b = b.chars().collect::<Vec<_>>();
    let mut row = (0..=b.len()).collect::<Vec<_>>();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (prev + usize::from(ca != *cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}
/// The closest option or operation name, if one is close enough to be a typo.
fn suggestion(word: &str) -> Option<String> {
    let dashed = format!("--{}", word.trim_start_matches('-'));
    let ops = registry::ENTRIES.iter().map(|e| e.op);
    COMMANDS
        .iter()
        .copied()
        .chain(
            if word.starts_with('-') {
                None
            } else {
                Some(ops)
            }
            .into_iter()
            .flatten(),
        )
        .map(|c| (distance(&dashed, c).min(distance(word, c)), c))
        .filter(|(d, c)| *d <= 2 || (word.len() >= 4 && c.contains(word.trim_start_matches('-'))))
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c.to_owned())
}
/// A word Bot Core doesn't know never waits silently for input.
fn unknown_command(op: &str) -> ! {
    // Plain words people type first, answered with the command they meant.
    let plain: &[(&str, &str)] = match op.trim_start_matches('-') {
        "status" | "check" | "state" => &[
            ("Check your bot", "./botcore --bot check --text"),
            ("Return to Replay", "./botcore --handoff P --text"),
        ],
        "start" | "run" => &[
            ("Try Replay", "./botcore --replay start --text"),
            (
                "Start your own bot",
                "./botcore --bot start RULE.json --text",
            ),
        ],
        "stop" => &[("Stop your bot", "./botcore --bot stop --text")],
        "new" | "tell" | "make" | "bot" => &[("Make or use your own bot", "./botcore --bot help")],
        "list" | "versions" => &[("See saved versions", "./botcore --replay list --text")],
        _ => &[],
    };
    let near = if plain.is_empty() {
        suggestion(op)
            .map(|s| format!("Did you mean {s}?\n"))
            .unwrap_or_default()
    } else {
        plain
            .iter()
            .map(|(what, command)| format!("{what}\n{command}\n"))
            .collect()
    };
    eprintln!(
        "Bot Core doesn't recognize {}. Nothing changed.\n{near}Commands start with --.\n./botcore --help",
        serde_json::Value::from(op)
    );
    std::process::exit(3)
}

/// What the person types after a question, or None when nobody is there.
fn answer(question: &str) -> Option<String> {
    use std::io::IsTerminal;
    if !io::stdin().is_terminal() {
        return None;
    }
    print!("{} ", question.trim_end());
    io::stdout().flush().ok()?;
    let mut typed = String::new();
    io::stdin().read_line(&mut typed).ok()?;
    Some(typed)
}

/// Prints what a `--bot` command did, and ends.
fn finish_bot(done: Result<serde_json::Value, String>, human: bool) -> ! {
    match done {
        Ok(v) => {
            let printed = if human {
                guides::bot::text(&v)
            } else {
                v.to_string()
            };
            if send_line(format_args!("{printed}")).is_err() {
                let _ = writeln!(io::stderr(), "{OUTPUT_LOST} {}", v["receipts"]);
                std::process::exit(7)
            }
            std::process::exit(0)
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(3)
        }
    }
}

fn main() {
    // Everything Bot Core creates (the home, its store, exported copies) is
    // readable only by the person who runs it, wherever the home is.
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn umask(mask: u32) -> u32;
        }
        // SAFETY: umask only changes this process's file-creation mask.
        unsafe { umask(0o077) };
    }
    let mut args = env::args().skip(1).collect::<Vec<_>>().into_iter();
    let op = args.next().unwrap_or_default();
    if matches!(op.as_str(), "--version" | "-V" | "version") {
        finish_line(format_args!("Bot Core {}", version()));
        return;
    }
    if matches!(op.as_str(), "-h" | "help") {
        finish_line(format_args!("{}", guides::help()));
        return;
    }
    let root = PathBuf::from(env::var_os("BOTCORE_HOME").unwrap_or_else(|| ".botcore".into()));
    if op == "--lesson" {
        let args = args.collect::<Vec<_>>();
        let result = match args.as_slice() {
            [verb] if verb == "describe" => Ok(lesson::describe()),
            [verb] if verb == "write" => {
                let mut data = vec![];
                io::stdin()
                    .take((registry::LIMIT + 1) as u64)
                    .read_to_end(&mut data)
                    .map_err(|_| "INPUT".to_owned())
                    .and_then(|_| registry::parse(&data))
                    .and_then(|v| lesson::write(&v))
            }
            [verb, path] if verb == "inspect" => {
                lesson::inspect(&std::path::absolute(path).unwrap_or_default())
            }
            _ => Err("usage: --lesson describe | write < recipe.json | inspect FILE".into()),
        };
        match result {
            Ok(v) => finish_line(format_args!("{v}")),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(3)
            }
        }
        return;
    }
    #[cfg(any(feature = "http", feature = "mcp"))]
    if op == "--http" || op == "--mcp" {
        if let Err(e) = transports::run(&root, &op) {
            eprintln!("{e}");
            std::process::exit(4)
        }
        return;
    }
    if matches!(
        op.as_str(),
        "--practice" | "--quick-practice" | "--resume-practice"
    ) {
        if let Some(problem) = home_problem(&root) {
            eprintln!("{problem}");
            std::process::exit(3)
        }
        if let Err(e) = practice::run(
            &root,
            op == "--quick-practice",
            args.next().as_deref() == Some("--watch"),
            op == "--resume-practice",
        ) {
            // An empty error means the practice already said what to do.
            if !e.is_empty() {
                eprintln!("{e}");
            }
            std::process::exit(if e == OUTPUT_LOST { 7 } else { 3 })
        }
        return;
    }
    if op == "--worker" {
        if let Err(e) = launch_worker(&root, &args.next().unwrap_or_default()) {
            eprintln!("{e}");
            std::process::exit(6)
        }
        return;
    }
    if op.is_empty() && platform::own_window() {
        // Double-clicked: the window would close before anyone could read it.
        finish_line(format_args!("{CLICKED}"));
        let _ = io::stdin().read_line(&mut String::new());
        return;
    }
    if op.is_empty() || op == "--help" {
        finish_line(format_args!("{}", guides::help()));
        return;
    }
    // A pack keeps a home of its own too.
    if op == "--pack" {
        let words = args.collect::<Vec<_>>();
        let done = guides::pack::Place::here().and_then(|place| {
            guides::pack::run(
                &words,
                &place,
                &mut |line| send_line(format_args!("{line}")),
                &mut answer,
            )
        });
        if let Err(e) = done {
            eprintln!("{e}");
            std::process::exit(if e == OUTPUT_LOST { 7 } else { 3 })
        }
        return;
    }
    // A bot with a name keeps its own folder, so there's no home to set first.
    if op == "--bot" {
        let words = args.clone().collect::<Vec<_>>();
        match guides::quick::named(&words) {
            Ok(None) => {}
            Ok(Some(bot)) => {
                let done = guides::quick::run(&Core::owner(&bot.root), &bot);
                finish_bot(done, !bot.json)
            }
            Err(e) => finish_bot(Err(e), true),
        }
    }
    let core = match env::var_os("BOTCORE_GRANT") {
        Some(g) => Core::restricted(&root, g.to_str().unwrap_or("")),
        None => Core::owner(&root),
    };
    if op == "--replay" {
        let raw = args.collect::<Vec<_>>();
        let mut a = raw.iter().map(String::as_str).collect::<Vec<_>>();
        let mut human = a.last() == Some(&"--text");
        if human {
            a.pop();
        }
        // Help is for people. `--replay help --json` keeps the machine form.
        if a.as_slice() == ["help", "--json"] {
            a.pop();
        } else if matches!(a.as_slice(), [] | ["help"]) {
            human = true;
        }
        if !matches!(a.as_slice(), [] | ["help"] | ["template"])
            && env::var_os("BOTCORE_HOME").is_none_or(|x| x.is_empty())
        {
            eprintln!("{}", home_first());
            std::process::exit(3)
        }
        if !matches!(a.as_slice(), [] | ["help"] | ["template"])
            && let Some(problem) = home_problem(&root)
        {
            eprintln!("{problem}");
            std::process::exit(3)
        }
        match guides::replay::run(&core, &a) {
            Ok(v) => {
                let printed = if human {
                    guides::replay::text(&v)
                } else {
                    v.to_string()
                };
                if send_line(format_args!("{printed}")).is_err() {
                    let _ = writeln!(io::stderr(), "{OUTPUT_LOST} {}", v["receipts"]);
                    std::process::exit(7)
                }
                std::process::exit(if v["status"] == 2 { 2 } else { 0 })
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(3)
            }
        }
    }
    if op == "--bot" {
        let raw = args.collect::<Vec<_>>();
        let mut a = raw.iter().map(String::as_str).collect::<Vec<_>>();
        let human = a.last() == Some(&"--text") || matches!(a.as_slice(), [] | ["help", ..]);
        if a.last() == Some(&"--text") {
            a.pop();
        }
        if let ["template", part] = a.as_slice() {
            match guides::bot::template_file(part) {
                Some(file) => {
                    finish_line(format_args!("{file}"));
                    std::process::exit(0)
                }
                None => {
                    eprintln!(
                        "There's no template named {part}. Choose rule, report or correction.\nSave a rule under a new filename.\n./botcore --bot template rule > rule.json"
                    );
                    std::process::exit(3)
                }
            }
        }
        if !matches!(a.as_slice(), [] | ["help", ..] | ["template"]) {
            if env::var_os("BOTCORE_HOME").is_none_or(|x| x.is_empty()) {
                eprintln!("{}", home_first());
                std::process::exit(3)
            }
            if let Some(problem) = home_problem(&root) {
                eprintln!("{problem}");
                std::process::exit(3)
            }
        }
        finish_bot(guides::bot::run(&core, &a), human)
    }
    if matches!(op.as_str(), "--watch-rule" | "--handoff" | "--check-guides") {
        let args = args.collect::<Vec<_>>();
        let mut args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let text = op == "--watch-rule" && args.last() == Some(&"--text");
        if text {
            args.pop();
        }
        // The guide check is already one sentence. Accept --text, as every
        // other command does, and print just that sentence.
        let guide_text = op == "--check-guides" && args.last() == Some(&"--text");
        if guide_text {
            args.pop();
        }
        if op == "--watch-rule"
            && let Some(problem) = home_problem(&root)
        {
            eprintln!("{problem}");
            std::process::exit(3)
        }
        let outcome = (|| -> Result<serde_json::Value, String> {
            if op == "--check-guides" {
                let path = match args.as_slice() {
                    [dir] => PathBuf::from(dir),
                    [] => env::current_exe()
                        .map_err(|_| "Supply the verified guide folder")?
                        .parent()
                        .ok_or("No install folder")?
                        .to_owned(),
                    _ => return Err("Use --check-guides [DIR]".into()),
                };
                let checked = guides::check_guides(&path)?;
                if guide_text {
                    finish_line(format_args!(
                        "{}",
                        checked["message"].as_str().unwrap_or_default()
                    ));
                    std::process::exit(0)
                }
                return Ok(checked);
            }
            if env::var_os("BOTCORE_HOME").is_none() {
                return Err(home_first());
            }
            if op == "--handoff" {
                // Say plainly when the home or the project isn't there.
                if guides::is_new_home(&root)? {
                    return Err(format!(
                        "No Bot Core work was found in {}. Nothing changed.\nSet BOTCORE_HOME to the folder Bot Core printed when you started.",
                        std::path::absolute(&root).unwrap_or(root.clone()).display()
                    ));
                }
                // A flag where the project ID belongs: name it, with the order.
                if let Some(flag) = args.first().filter(|a| a.starts_with("--")) {
                    let rest = args.join(" ");
                    return Err(format!(
                        "{flag} needs a project ID before it. For example: ./botcore --handoff P {rest}"
                    ));
                }
                if let Some(id) = args.first()
                    && let Err(e) = guides::preview_notes(&core, id)
                {
                    if !e.starts_with("NOT_FOUND") {
                        return Err(e);
                    }
                    let q = serde_json::json!({"api":1,"op":"project.list","request_id":"handoff-list","args":{}});
                    let list = core.call("project.list", q);
                    let names = list["result"]["projects"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    return Err(format!(
                        "There's no project named {id} in this home.\nProjects here · {}",
                        if names.is_empty() { "none" } else { &names }
                    ));
                }
                return match args.as_slice() {
                    [id] => guides::preview_notes(&core, id),
                    [id, "--text"] => {
                        let preview = guides::preview_notes(&core, id)?;
                        finish_line(format_args!(
                            "{}",
                            preview["files"]["BOT-HANDOFF.md"]
                                .as_str()
                                .ok_or("Missing handoff")?
                        ));
                        std::process::exit(0)
                    }
                    [id, "--save", dest] => guides::save_notes(&core, id, dest.as_ref()),
                    [id, "--check", dest] => guides::check_notes(&core, id, dest.as_ref()),
                    [id, "--save", dest, "--text"] => {
                        guides::save_notes(&core, id, dest.as_ref())?;
                        finish_line(format_args!(
                            "Saved {id}'s handoff note in {dest}. Check it against the project later.\n./botcore --handoff {id} --check {dest} --text"
                        ));
                        std::process::exit(0)
                    }
                    [id, "--check", dest, "--text"] => {
                        let v = guides::check_notes(&core, id, dest.as_ref())?;
                        if v["content_matches_except_time"] == true {
                            finish_line(format_args!(
                                "The note in {dest} matches {id} now. Only the time the note was taken is ignored."
                            ));
                        } else {
                            finish_line(format_args!(
                                "The note in {dest} no longer matches {id}. Changed or missing · {}\nRead the current note\n./botcore --handoff {id} --text",
                                v["missing_changed_or_stale"]
                                    .as_array()
                                    .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", "))
                                    .unwrap_or_default()
                            ));
                        }
                        std::process::exit(0)
                    }
                    _ => Err("Use --handoff PROJECT [--text], --handoff PROJECT --save NEW_FOLDER [--text] or --handoff PROJECT --check FOLDER [--text]".into()),
                };
            }
            use guides::Lesson;
            let mode =
                match args.as_slice() {
                    ["--preview"] | ["--preview", "--run"] => Lesson::Preview,
                    ["--preview", "--exercise"] => Lesson::PreviewExercise,
                    ["--run"] => Lesson::Run,
                    ["--exercise"] => Lesson::Exercise,
                    _ => return Err(
                        "Select --preview, --run or --exercise. Send the goal on standard input."
                            .into(),
                    ),
                };
            let mut bytes = vec![];
            io::stdin()
                .take(1048577)
                .read_to_end(&mut bytes)
                .map_err(|_| "Invalid input")?;
            guides::guided(&core, &registry::parse(&bytes)?, mode)
        })();
        match outcome {
            Ok(v) if text && v["lesson"].is_object() => {
                finish_line(format_args!("{}", guides::explanation(&v, &root)))
            }
            Ok(v) if text && v["schema"] == "bc.local-preview/1" => {
                finish_line(format_args!("{}", guides::preview_text(&v)))
            }
            Ok(v) if text => finish_line(format_args!("{v:#}")),
            Ok(v) => finish_line(format_args!("{v}")),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(3)
            }
        }
        return;
    }
    // Operations read one JSON request from standard input. A word that is
    // neither a command nor an operation, or an operation typed at a
    // terminal, gets words instead of a silent wait.
    if op.starts_with('-') {
        unknown_command(&op)
    }
    {
        use std::io::IsTerminal;
        if io::stdin().is_terminal() {
            if registry::lookup(&op).is_none() {
                unknown_command(&op)
            }
            eprintln!(
                "{op} reads one JSON request from standard input.\nPaste the request, then press Ctrl-D. Press Ctrl-C to stop.\nTo use a file, press Ctrl-C first, then run\n./botcore {op} < request.json"
            );
        }
    }
    let mut buf = vec![];
    let _ = io::stdin().take(1048577).read_to_end(&mut buf);
    let r = match registry::parse(&buf) {
        Ok(q) => core.call(&op, q),
        Err(e) => {
            let mut r = reject(&serde_json::json!({"op":op}), &e);
            if let Some(cause) = guides::malformed_error(&buf).filter(|_| e == "MALFORMED") {
                r["error"] = cause;
            }
            r
        }
    };
    finish_line(format_args!("{r}"));
    std::process::exit(exit_code(&r))
}
