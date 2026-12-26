//! A person's own bot by name, with no files to write and no folder to set:
//! `--bot new example-bot …`, `--bot tell example-bot Maple-Hollow-Office 6`, then check,
//! stop and start by the same name. Each command becomes the same rule or
//! report as the file form (bot.rs) and keeps the same record.
use super::*;
use crate::{data::space, platform};
use line::{EXAMPLE, plain, rule, screen};
use std::{
    fs::{File, TryLockError},
    thread,
    time::{Duration, Instant},
};

/// The folder in the person's home folder that holds every named bot.
const BOTS: &str = "botcore-bots";

pub const HELP: &str =
    "Name your bot and write its rule on one line. Replace the words in capitals.

./botcore --bot new NAME SOURCE EVENT MEASURE COMPARISON NUMBER UNIT
./botcore --bot tell NAME SOURCE NUMBER    Give it a report, see the answer
./botcore --bot check NAME                 See its latest answer and evidence
./botcore --bot stop NAME                  Stop the bot and keep the record
./botcore --bot start NAME                 Restart your saved bot
./botcore --bot record NAME                Full record for you or an assistant
./botcore --bot list                       See every bot you named

Example
./botcore --bot new example-bot Maple-Hollow-Office Maple-Hollow-Friday snowfall at-least 5 inches
./botcore --bot tell example-bot Maple-Hollow-Office 6

For COMPARISON, use at-least, exactly, more-than, at-most or less-than.
For a range, replace COMPARISON NUMBER with between 40 and 45, using your
own numbers. Both ends count. You can leave out UNIT.

Add --draft for an early report. To correct a report, add --replaces ID
and use the ID of the report you're correcting. Add --json for JSON.

Your bot runs in the background and saves each answer with its evidence.
It's free and local. It never fetches reports, trades or posts anything.

To write the rule and reports as files instead
./botcore --bot help files";

/// A `--bot` command that names its bot.
pub struct Named {
    pub root: PathBuf,
    pub json: bool,
    words: Vec<String>,
}

fn bots() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    (!home.is_empty()).then(|| Path::new(&home).join(BOTS))
}

/// The bot's name when this home is a named bot's folder.
pub fn name_of(root: &Path) -> Option<String> {
    let root = std::path::absolute(root).ok()?;
    (root.parent()? == bots()?).then(|| root.file_name()?.to_str().map(str::to_owned))?
}

/// The named form of a `--bot` command, or None for the file form, which
/// keeps its meaning: `start RULE.json`, `check` and `stop` with a home set.
pub fn named(args: &[String]) -> R<Option<Named>> {
    let (json, words) = match args.split_last() {
        Some((last, rest)) if last == "--json" => (true, rest),
        Some((last, rest)) if last == "--text" => (false, rest),
        _ => (false, args),
    };
    let word = |i: usize| words.get(i).map(String::as_str);
    let mine = match (word(0), word(1)) {
        (Some("new" | "tell" | "record" | "list"), _) => true,
        (Some("check" | "stop"), Some(_)) => true,
        (Some("start"), Some(name)) => !name.ends_with(".json") && !Path::new(name).is_file(),
        _ => false,
    };
    // As in main: any grant, even an empty one, means this isn't the owner.
    let granted = std::env::var_os("BOTCORE_GRANT").is_some();
    if !mine {
        // `check` alone, by an owner who has named bots and set no home.
        if granted {
            return Ok(None);
        }
        if let ([verb @ ("check" | "stop" | "start")], None) = (
            words
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice(),
            std::env::var_os("BOTCORE_HOME"),
        ) && let Some(bots) = bots()
            && let Some(one) = names(&bots).first()
        {
            return Err(format!(
                "The bot's name is missing. Add it like this.\n./botcore --bot {verb} {one}\nSee all your bots\n./botcore --bot list"
            ));
        }
        // A guessed word, such as `status example-bot` or a bot's name alone.
        // The file form would send its owner to choose a folder instead.
        let known = ["help", "start", "report", "check", "stop", "template"];
        if let Some(first) = word(0).filter(|w| !known.contains(w))
            && std::env::var_os("BOTCORE_HOME").is_none()
            && let Some(bots) = bots()
        {
            let saved = names(&bots);
            let theirs = [word(1), word(0)]
                .into_iter()
                .flatten()
                .map(plain)
                .find(|name| saved.contains(name));
            let see = match theirs.as_deref() {
                Some(one) if one == plain(first) => {
                    format!(
                        "Put a command before the bot name. To see the latest answer for {one}, run\n./botcore --bot check {one}\n"
                    )
                }
                Some(one) => format!(
                    "There's no {first} command. To see the latest answer for {one}, run\n./botcore --bot check {one}\n"
                ),
                None => format!("There's no {first} command.\n"),
            };
            return Err(screen(&format!(
                "{see}See all bot commands\n./botcore --bot help"
            )));
        }
        return Ok(None);
    }
    if granted {
        return Err("Named bots belong to the owner of this computer account.\nUse the project folder and grant assigned to you.".into());
    }
    let bots = bots().ok_or("Bot Core can't find your home folder. Set BOTCORE_HOME and use a rule file.\n./botcore --bot help")?;
    if word(0) == Some("list") {
        return Ok(Some(Named {
            root: bots,
            json,
            words: words.to_vec(),
        }));
    }
    let name = plain(word(1).unwrap_or_default());
    if !valid(&name) {
        return Err(screen(&format!(
            "Bot Core needs a valid name after {}.\nUse letters, digits, dots, dashes or underscores.\n{}",
            word(0).unwrap_or_default(),
            EXAMPLE
        )));
    }
    if reserved(&name) {
        return Err(format!(
            "Windows reserves the name {name}. Try my-{name} instead."
        ));
    }
    // Capitals don't make another name, on any computer. A Mac and Windows
    // would open the same folder for both.
    let theirs = twin(&bots, &name)?.unwrap_or(name);
    Ok(Some(Named {
        root: bots.join(theirs),
        json,
        words: words.to_vec(),
    }))
}

/// The bot here that has this name, whatever its capitals. The exact name wins.
/// On Linux an older program could make two that differ only in capitals. A
/// third way to write that name is neither of them.
fn twin(bots: &Path, name: &str) -> R<Option<String>> {
    let mut alike = names(bots);
    alike.retain(|one| one.eq_ignore_ascii_case(name));
    if alike.len() > 1 && !alike.iter().any(|one| one == name) {
        return Err(screen(&format!(
            "You have {} bots whose names differ only in capital letters.\nNothing was changed. Use the exact capitals shown below in every line.\n./botcore --bot check {}",
            alike.len(),
            alike.join("\n./botcore --bot check ")
        )));
    }
    let exact = alike.iter().position(|one| one == name).unwrap_or(0);
    Ok((!alike.is_empty()).then(|| alike.swap_remove(exact)))
}

/// Names Windows gives to devices, with or without an ending such as `.txt`.
/// Refused on every computer, so a saved line works on all of them.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    match stem.as_str() {
        "con" | "nul" | "aux" | "prn" => true,
        s => s
            .strip_prefix("com")
            .or(s.strip_prefix("lpt"))
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9'])),
    }
}

/// Whether the saved bot's rule is the one in this goal. The source and unit
/// match without regard to capitals, as they do in a report. An older Bot Core
/// kept the same line another way when it had only whole numbers in it.
fn same_rule(saved: &Value, goal: &Value) -> bool {
    let same = |goal: &Value| {
        let (old, new) = (&saved["watch"], &goal["watch"]);
        // A rule without a unit counts in what it measures.
        let unit = |w: &Value| {
            let unit = decimal::unit_of(w);
            let name = match unit.name.as_str() {
                "" => st(&w["measure"]).to_lowercase(),
                name => name.to_lowercase(),
            };
            (unit.places, unit.parts, name)
        };
        ["event", "measure", "station"]
            .iter()
            .all(|k| old[*k] == new[*k])
            && st(&old["source"]).eq_ignore_ascii_case(st(&new["source"]))
            && unit(old) == unit(new)
            && ["op", "target", "to"]
                .iter()
                .all(|k| saved["rule"][*k] == goal["rule"][*k])
    };
    // A bot that says 45 tenths shows 4.5, so its owner may type it back.
    let shown = decimal::unit_of(&saved["watch"]).parts
        && !decimal::unit_of(&goal["watch"]).parts
        && line::same_in_plain(saved, goal);
    shown || same(goal) || decimal::before(goal).is_some_and(|goal| same(&goal))
}

/// Starts the bot if it's stopped or was interrupted, such as by a restart of
/// the computer. The person asked it to work, so they needn't start it first.
fn wake(core: &Core, x: &mut watch::Exercise, name: &str) -> R<String> {
    if bot::state(core)? == "Running" {
        return Ok(String::new());
    }
    bot::start(core, x, None)?;
    Ok(format!("{name} wasn't running. It's running again.\n"))
}

/// What a bot from an older two-ended line really checks, and how to make it
/// again. Its owner sees this every time, until they stop using it.
fn warning(core: &Core, x: &mut watch::Exercise, name: &str) -> R<Option<String>> {
    x.project = bot::find(x)?;
    let saved = x.call("project.open", json!({}))?["effective"].take();
    let taken = names(
        core.root
            .parent()
            .ok_or("The bot's name is missing. Add it after the command.")?,
    );
    let spare = (2..)
        .map(|n| format!("{name}-{n}"))
        .find(|spare| !taken.contains(spare));
    Ok(line::kept_half(name, &spare.unwrap_or_default(), &saved))
}
/// The same, after what the command says. Also that the bot is on hold.
fn warned(core: &Core, name: &str, mut v: Value) -> R {
    let held = refused(&core.root).exists();
    let note = bot::with(core, |x| {
        Ok(json!(match warning(core, x, name)? {
            None if held => Some(waits(x, name)?),
            Some(note) if held => Some(format!("{note}\n\n{}", waits(x, name)?)),
            note => note,
        }))
    })?;
    if let Some(note) = note.as_str() {
        v["message"] = json!(format!("{}\n\n{note}", st(&v["message"]).trim_end()));
    }
    Ok(v)
}

/// That this bot is on hold after a refused `new` line, and the line that
/// ends it.
fn waits(x: &mut watch::Exercise, name: &str) -> R<String> {
    Ok(format!(
        "{}\n{}",
        screen(&format!(
            "{name} is on hold. Bot Core refused the last “new” command for {name}.\nTo resume, type the original rule below, then give it your reports."
        )),
        own(x, name)?
    ))
}

/// The line that makes this bot, as its owner would type it.
fn own(x: &mut watch::Exercise, name: &str) -> R<String> {
    x.project = bot::find(x)?;
    let saved = x.call("project.open", json!({}))?["effective"].take();
    Ok(format!(
        "./botcore --bot new {name} {}",
        line::typed(&saved)
    ))
}

/// Puts a line in front of what the command says.
fn led(note: &str, mut v: Value) -> Value {
    if !note.is_empty() {
        v["message"] = json!(format!("{note}\n{}", st(&v["message"])));
    }
    v
}

/// Puts a note after what the command says.
fn ended(mut v: Value, note: Option<String>) -> Value {
    if let Some(note) = note {
        v["message"] = json!(format!("{}\n\n{note}", st(&v["message"]).trim_end()));
    }
    v
}

/// The bots in this folder, by name.
fn names(bots: &Path) -> Vec<String> {
    let mut names = fs::read_dir(bots)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|one| !is_new_home(&one.path()).unwrap_or(true))
        .filter_map(|one| one.file_name().into_string().ok())
        .filter(|name| valid(name))
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn list(bots: &Path) -> R {
    let names = names(bots)
        .into_iter()
        .map(|name| {
            let state =
                bot::state(&Core::owner(&bots.join(&name))).unwrap_or_else(|_| "Unreadable".into());
            (name, state)
        })
        .collect::<Vec<_>>();
    // A bot that a refused line put on hold, with what ends it.
    let held = names
        .iter()
        .filter(|(name, _)| refused(&bots.join(name)).exists())
        .filter_map(|(name, _)| {
            let core = Core::owner(&bots.join(name));
            let note = bot::with(&core, |x| {
                Ok(json!(match warning(&core, x, name)? {
                    None => waits(x, name)?,
                    Some(note) => format!("{note}\n\n{}", waits(x, name)?),
                }))
            });
            Some((name.clone(), st(&note.ok()?).to_owned()))
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let message = if names.is_empty() {
        format!("You haven't named a bot yet. Here's how to make one.\n{EXAMPLE}")
    } else {
        let width = names.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
        let mut rows = names
            .iter()
            .map(|(n, s)| {
                let wait = if held.contains_key(n) {
                    ", on hold"
                } else {
                    ""
                };
                format!("{n:width$}  {s}{wait}")
            })
            .collect::<Vec<_>>();
        rows.extend(held.values().map(|note| format!("\n{note}")));
        rows.join("\n")
    };
    Ok(
        json!({"bots":names.iter().map(|(n, s)| json!({"bot":n,"state":s,"on_hold":held.contains_key(n)})).collect::<Vec<_>>(),"folder":bots,"message":message}),
    )
}

/// The note that a `new` line for this bot was refused. It stands beside the
/// bot's folder, under a name no bot can have.
fn refused(root: &Path) -> PathBuf {
    let name = root.file_name().unwrap_or_default().to_string_lossy();
    root.with_file_name(format!(".{name}.refused"))
}

/// Why this bot takes no report for now. Someone who runs every line they were
/// given goes on to `tell` after a `new` that was refused, and those reports
/// belong to the bot that was never made. The bot's own line ends the wait.
fn unsure(core: &Core, x: &mut watch::Exercise, name: &str) -> R<String> {
    let why = format!(
        "Nothing was recorded. Bot Core refused the last “new” command for {name}.\nThis report might be for another bot, so {name} is on hold."
    );
    if let Some(note) = warning(core, x, name)? {
        return Ok(format!(
            "{}\n\n{note}\n\n{}\n{}",
            screen(&why),
            screen(&format!(
                "To keep the current rule for {name}, type the line below,\nthen send this report again."
            )),
            own(x, name)?
        ));
    }
    Ok(format!(
        "{}\n{}",
        screen(&format!(
            "{why}\nFor a new bot, choose another name and send the report to that bot.\nFor your saved bot {name}, type the original rule below,\nthen send this report again."
        )),
        own(x, name)?
    ))
}

/// How long a command waits for the one before it.
const TURN: Duration = Duration::from_secs(10);

/// One command at a time on this person's named bots. A line pasted twice, or
/// an assistant that sends two lines at once, waits here for a moment instead
/// of finding the bot half made. None when there are no bots yet.
fn turn(bots: &Path) -> R<Option<File>> {
    let Ok(folder) = platform::folder_lock(bots) else {
        return Ok(None);
    };
    let until = Instant::now() + TURN;
    loop {
        match folder.try_lock() {
            Ok(()) => return Ok(Some(folder)),
            Err(TryLockError::WouldBlock) if Instant::now() < until => {
                thread::sleep(Duration::from_millis(10))
            }
            Err(TryLockError::WouldBlock) => {
                return Err(screen(
                    "Another bot command is still running. Nothing was changed.\nWait a few seconds, then try again.",
                ));
            }
            // A disk that has no locks still runs one command at a time.
            Err(TryLockError::Error(_)) => return Ok(None),
        }
    }
}

/// Two things to check, one after the other. Neither hides the other.
fn both(first: Option<String>, second: Option<String>) -> Option<String> {
    match (first, second) {
        (Some(first), Some(second)) => Some(format!("{first}\n\n{second}")),
        (first, second) => first.or(second),
    }
}

/// The note with the line that sends its number, when there's a certain one.
/// "Send it again as 1.91" had people type 1.91 alone. A report that was kept
/// is already the one to replace, so its line leaves --replaces out.
fn to_type(told: line::Told, name: &str, words: &[String], kept: bool) -> String {
    let Some(source) = words.first() else {
        return told.text;
    };
    let source = line::label(&plain(source));
    let mut flags = String::new();
    if words.iter().any(|w| w == "--draft") {
        flags += " --draft";
    }
    match words.iter().skip_while(|w| *w != "--replaces").nth(1) {
        Some(_) if kept => return told.text,
        Some(id) => flags += &format!(" --replaces {}", line::label(id)),
        None => {}
    }
    // HINTS in browser-bot/page.html has these words, so a pasted screen
    // doesn't count a line as typed.
    let leads: &[&str] = match told.either.len() {
        0 => &["To send it, type this line."],
        1 => &["To send that, type this line."],
        _ => &[
            "To send the first, type this line.",
            "To send the second, type this line.",
        ],
    };
    let numbers = told.send.iter().chain(&told.either);
    let lines = leads
        .iter()
        .zip(numbers)
        .map(|(lead, n)| format!("\n{lead}\n./botcore --bot tell {name} {source} {n}{flags}"));
    told.text + &lines.collect::<String>()
}

pub fn run(core: &Core, named: &Named) -> R {
    let words = named.words.iter().map(String::as_str).collect::<Vec<_>>();
    if words == ["list"] {
        return list(&named.root);
    }
    let name = name_of(&core.root).ok_or("The bot's name is missing. Add it after the command.")?;
    let bots = core
        .root
        .parent()
        .ok_or("The bot's name is missing. Add it after the command.")?;
    let goal = (words[0] == "new").then(|| {
        let words = &named.words[2..];
        let said = rule(&name, words).map_err(|said| said + &line::timed_lines(&name, words));
        shell::rule(words, said)
    });
    if let Some(Ok(_)) = goal {
        // A rule that won't do leaves nothing behind, not even the folder.
        fs::create_dir_all(bots).map_err(ioerr)?;
    }
    let turn = turn(bots);
    let new = is_new_home(&core.root)?;
    let held = refused(&core.root);
    if goal.is_some() && !new {
        // Until this line turns out to be the bot's own, whatever stops it.
        fs::write(&held, "").map_err(ioerr)?;
    }
    let turn = turn?;
    // The line this program gives for a bot always ends the wait, even when a
    // new bot couldn't be made from it any more.
    let mine = goal.is_some()
        && !new
        && bot::with(core, |x| {
            x.project = bot::find(x)?;
            let saved = x.call("project.open", json!({}))?["effective"].take();
            Ok(json!(line::is_own(&saved, &named.words[2..])))
        })
        .is_ok_and(|mine| mine == true);
    let goal = if mine { None } else { goal.transpose()? };
    // Two lines sent at once can both find the name free. The second is a line
    // for the first one's bot, which carries on or refuses it like any other.
    if let Some(other) = twin(bots, &name)?.filter(|other| new && *other != name) {
        drop(turn);
        return run(&Core::owner(&bots.join(other)), named);
    }
    let typed = plain(&named.words[1]);
    let capitals = if typed == name {
        String::new()
    } else {
        format!(" {typed} is the same name with different capital letters.")
    };
    if words[0] != "new" && new {
        return Err(screen(&format!(
            "There's no bot named {name}. See the bots you have, or make one.\n./botcore --bot list\n{EXAMPLE}"
        )));
    }
    match words.as_slice() {
        // The same line again carries on with the same bot, and `report` leaves
        // out what it has, so a person can paste every line they kept.
        ["new", _, ..] if !new => {
            bot::with(core, |x| {
                let older = warning(core, x, &name)?;
                if let Some(note) = older.as_ref().filter(|_| !mine) {
                    return Err(format!("{note}\n\n{}", waits(x, &name)?));
                }
                x.project = bot::find(x)?;
                let saved = x.call("project.open", json!({}))?["effective"].take();
                if let Some(goal) = goal.filter(|goal| !same_rule(&saved, goal)) {
                    // Its reports would be ten times too big in this bot.
                    if line::same_in_plain(&saved, &goal) {
                        return Err(screen(&format!(
                            "The saved rule for {name} uses {}. This line uses {}. Nothing changed.\nTo avoid reading a report the wrong way, {name} is on hold.\nType the original rule below, then give it your reports.\n./botcore --bot new {name} {}",
                            line::target(&saved),
                            line::target(&goal),
                            line::typed(&saved)
                        )));
                    }
                    return Err(screen(&format!(
                        "{name} already has a different rule.{capitals} Nothing changed.\nFor the new rule, choose another name and use it in every line.\nYour saved bot {name} is on hold to keep reports separate.\nTo use it again, type the original rule below, then give it your reports.\n./botcore --bot new {name} {}",
                        line::typed(&saved)
                    )));
                }
                match fs::remove_file(&held) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(ioerr(e)),
                    _ => {}
                }
                let woke = wake(core, x, &name)?;
                let note = screen(&format!(
                    "{name} already has this rule. All your reports are still there.\nSending the same report again changes nothing.\n"
                ));
                let said = led(&format!("{woke}{note}"), bot::run(core, &["check"])?);
                Ok(ended(said, older.or_else(|| line::in_parts(&saved))))
            })
        }
        ["new", _, ..] => {
            // It could be made but couldn't take a report, or be left half made.
            if space::short(&core.root)? {
                return Err(bot::full(
                    core,
                    "no bot was made",
                    "type the same line again",
                ));
            }
            // Left from a bot of this name whose folder is gone.
            let _ = fs::remove_file(&held);
            let note = goal.as_ref().and_then(|goal| {
                let words = &named.words[2..];
                let read = line::in_parts(goal).or_else(|| line::misread(goal, words));
                both(read, shell::made(goal, words))
            });
            Ok(ended(bot::with(core, |x| bot::start(core, x, goal))?, note))
        }
        ["tell", _, ..] if held.exists() => bot::with(core, |x| Err(unsure(core, x, &name)?)),
        ["tell", _, ..] => bot::with(core, |x| {
            x.project = bot::find(x)?;
            let open = x.call("project.open", json!({}))?;
            let goal = &open["effective"];
            let words = &named.words[2..];
            let read = line::report(goal, &name, words, true, |id| bot::known(x, id));
            let read = read.map_err(|told| to_type(told, &name, words, false));
            let line::Heard {
                report: r,
                note,
                sure,
                ..
            } = shell::report(goal, words, read)?;
            let note = note.map(|told| to_type(told, &name, words, true));
            let first = match r["replaces"].as_str() {
                Some(id) => bot::known(x, id)?,
                None => None,
            };
            let lost = shell::told(goal, &r, first.as_ref(), words, &name);
            let said = bot::report(core, x, r, true, sure)?;
            let new = said["disposition"] != "duplicate";
            let notes = both(note, lost);
            Ok(ended(said, notes.filter(|_| new)))
        })
        .and_then(|v| warned(core, &name, v)),
        ["stop", _] => bot::run(core, &words[..1]),
        ["check" | "start", _] => warned(core, &name, bot::run(core, &words[..1])?),
        ["record", _] => bot::with(core, |x| {
            let project = bot::find(x)?;
            let mut notes = preview_notes(core, &project)?;
            notes["message"] = notes["files"]["BOT-HANDOFF.md"].clone();
            Ok(notes)
        })
        .and_then(|v| warned(core, &name, v)),
        _ => Err(format!(
            "Bot Core doesn't recognize --bot {}.\n\n{HELP}",
            words.join(" ")
        )),
    }
}
