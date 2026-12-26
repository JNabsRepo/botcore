//! A person's own bot in four commands: start, report, check and stop.
//! It is the watch/1 template driven through the same public operations as
//! every other client, with a detached worker, so it keeps running after the
//! command returns. Reports are the ones the person hands in; nothing is
//! fetched. The rule uses the same fields and words as a Replay case's rule.
use super::*;
use crate::data::space;
use answer::*;
use line::{fields, goal, id_field, screen};
use watch::Exercise;

pub const HELP: &str = "Your bot checks one rule against reports you give it.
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
./botcore --bot template correction > correction.json";

/// The template explained for a person, with each file under its label.
/// The files themselves are the same bytes `--bot template PART` prints.
const TEMPLATE_TEXT: &[(&str, &str)] = &[
    (
        "rule",
        "Rule · Save as rule.json
Name your bot in project. In rule, give the same fields as a Replay rule.
Use source, event, measure, comparison and target. Add unit and station
outside rule if needed. Your bot accepts at-least, exactly, more-than,
at-most and less-than. Replay accepts only at-least and exactly.",
    ),
    (
        "report",
        "Report · Save as report.json
Give each report its own id. Include source, event, measure, status and a
whole-number value. Use final or draft for status. Your bot records when
you hand in the report.",
    ),
    (
        "correction",
        "Correction · Save as correction.json
Give the new final its own id. Put the earlier report's id in \"replaces\".",
    ),
];

/// How to come back to this bot from a new terminal, after a blank line. A
/// named bot says it once, when it's made: its name is the way back.
fn footer(root: &Path) -> String {
    match quick::name_of(root) {
        Some(_) => String::new(),
        None => format!(
            "\n\n{}",
            super::replay::come_back_to(root, &command(root, "check"))
        ),
    }
}
/// The command that does this to this bot: by its name when it has one, or
/// with the home the person has set.
fn command(root: &Path, verb: &str) -> String {
    match quick::name_of(root) {
        Some(name) => format!("./botcore --bot {verb} {name}"),
        None => format!("./botcore --bot {verb} --text"),
    }
}
/// The command that gives this bot a report.
fn hand_in(root: &Path, source: &str, file: &str) -> String {
    match quick::name_of(root) {
        Some(name) => format!("./botcore --bot tell {name} {source} NUMBER"),
        None => format!("./botcore --bot report {file} --text"),
    }
}

const NO_BOT: &str = "There's no bot in this home. To start one, choose a new home and save a sample rule to a new file.
./botcore --bot template rule > rule.json
Edit and save the rule, then start your bot with that file.
./botcore --bot start RULE.json --text";

/// One part of the template as a file to save, or None for an unknown part.
pub fn template_file(part: &str) -> Option<String> {
    let v = template();
    let file = v.get(part).filter(|_| part != "message")?;
    serde_json::to_string_pretty(file).ok()
}

fn template() -> Value {
    json!({
        "rule": {"project":"CedarBay","rule":{"source":"SwimOffice","event":"CedarBaySwim","measure":"finishers","comparison":"more-than","target":85},"unit":"swimmers","station":"Beach"},
        "report": {"id":"office-1","source":"SwimOffice","event":"CedarBaySwim","measure":"finishers","status":"final","value":86},
        "correction": {"id":"office-2","source":"SwimOffice","event":"CedarBaySwim","measure":"finishers","status":"final","value":85,"replaces":"office-1"},
        "message": "In the rule file, put the bot's name in \"project\". Add \"rule\" and, if\nyou need them, \"unit\" and \"station\".\n\nInside \"rule\", use the same fields as a Replay case's rule.\n  source       Who reports the number\n  event        What happened, where and when\n  measure      What you're measuring\n  comparison   at-least, exactly, more-than, at-most, less-than or between\n  target       The number to compare with\n\nFor between, put the lower number in \"target\" and the higher one in \"to\".\nBoth ends count. Replay reads at-least and exactly.\n\nGive each report an \"id\". Match \"source\", \"event\" and \"measure\" to the rule.\nPut the number in \"value\". Set \"status\" to \"final\" or \"draft\". To correct a\nreport, give the new final report its own ID and put the earlier ID in\n\"replaces\". Your bot records when you give it each report.\n\nPut decimals in quotes for \"target\", \"to\" and \"value\", as in \"85.5\".\nIf reports may include decimals, put the rule's numbers in quotes too."
    })
}

fn read_json(file: &str, rule: bool) -> R {
    let path = Path::new(file);
    let meta = path.symlink_metadata().map_err(|_| {
        screen(&if rule {
            format!("No file found at {file}. Check the folder and filename. Save a sample rule under a new filename.\n./botcore --bot template rule > rule.json")
        } else {
            format!("No report file found at {file}. Check the folder and filename, then try again.")
        })
    })?;
    if !meta.is_file() || meta.len() > 65536 {
        return Err(screen(&format!(
            "Check {file}. Choose a regular file of 65,536 bytes or less."
        )));
    }
    let bytes = platform::plain_text(fs::read(path).map_err(ioerr)?);
    registry::parse(&bytes).map_err(|_| screen(&match crate::strict::cause(&bytes) {
        Some((_, line, column)) => {
            format!("Bot Core couldn't read the JSON in {file} at line {line}, column {column}. Check the quotes, commas, brackets and whole numbers there.")
        }
        None => format!("Bot Core couldn't read the JSON in {file}. Check the quotes, commas, brackets and whole numbers."),
    }))
}

/// Names the first field that is missing, unknown or the wrong kind.
/// The one bot in this home.
pub(super) fn find(x: &mut Exercise) -> R<String> {
    let list = x.call("project.list", json!({}))?;
    let mut bots = vec![];
    for p in items(&list["projects"]) {
        let id = st(p).to_string();
        x.project = id.clone();
        let open = x.call("project.open", json!({}))?;
        if open["effective"]["template"] == authoring::TEMPLATE {
            bots.push(id);
        }
    }
    x.project.clear();
    match bots.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(screen(
            "There's no bot in this home. To create one, choose a new home. If you need a rule, save a sample to a new file.\n./botcore --bot template rule > rule.json\nEdit and save the rule, then start your bot with that file.\n./botcore --bot start RULE.json --text",
        )),
        _ => Err(screen(&format!(
            "This home has {} watch projects ({}). --bot needs a home with one watch project. Read each project's record with its name.\n./botcore --handoff NAME",
            bots.len(),
            bots.join(", ")
        ))),
    }
}
fn wait_running(x: &mut Exercise) -> R {
    let check = command(&x.core.root, "check");
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let h = x.call("health.get", json!({}))?;
        if h["state"] == "Running" && h["run"].is_string() {
            return Ok(h);
        }
        if Instant::now() >= until {
            return Err(screen(&format!(
                "After 20 seconds, your bot still hasn't confirmed it started.\nIts last state was {}. Check again.\n{check}",
                st(&h["state"])
            )));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// The latest answer with its evidence, or None before the first report.
fn latest(x: &mut Exercise) -> R<Option<Value>> {
    let rows = x.call("output.list", json!({"state":"acknowledged"}))?;
    let Some(last) = items(&rows["effects"]).last() else {
        return Ok(None);
    };
    let d = x.call("decision.explain", json!({"decision":last["decision"]}))?;
    Ok(Some(d["minimal"].clone()))
}
fn acknowledged(x: &mut Exercise) -> R<usize> {
    let rows = x.call("output.list", json!({"state":"acknowledged"}))?;
    Ok(items(&rows["effects"]).len())
}

pub(super) fn start(core: &Core, x: &mut Exercise, goal: Option<Value>) -> R {
    let fresh = is_new_home(&core.root)?;
    if fresh {
        let goal = goal.ok_or("To start a new bot, name the rule file.\n./botcore --bot start RULE.json --text\nNeed a rule to edit? Save this example to a new file.\n./botcore --bot template rule > rule.json")?;
        if core.subject != "owner" {
            return Err("Only the owner can create a new home with --bot start. Keep your assigned project and grant.".into());
        }
        let d = draft(
            &json!({"template":authoring::TEMPLATE,"free_only":true,"project":goal["project"],"watch":goal["watch"],"rule":goal["rule"],"source":{"poll_ms":1000}}),
        )?;
        x.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        )?;
        let validated = x.call("project.validate", json!({"draft":d}))?;
        if validated["resolved"] != d {
            return Err("Review the resolved definition".into());
        }
        let q = x.planned(
            "project.create",
            json!({"root":"practice-root","draft":d}),
            &Value::Null,
        )?;
        x.send(q)?;
        x.project = st(&d["project"]).to_string();
    } else {
        if goal.is_some() {
            return Err(format!(
                "This home is already in use. --bot start won't create a new bot here.\nTo restart its saved bot, run\n./botcore --bot start --text\nFor a new bot, choose a separate home.\nexport BOTCORE_HOME={}",
                super::replay::shell_quote(&fresh_sibling(&core.root).display().to_string())
            ));
        }
        x.project = find(x)?;
    }
    let open = x.call("project.open", json!({}))?;
    let h = x.call("health.get", json!({}))?;
    let already = h["state"] == "Running";
    if h["state"] == "Interrupted" && h["desired"] == "Running" {
        x.call(
            "run.recover",
            json!({"run":h["run"],"mode":"repair","launch":"detached"}),
        )?;
    } else if h["state"] == "Stopped" {
        let q = x.planned(
            "run.start",
            json!({"revision":open["revision"],"worker_grant":open["worker_grant"],"clock":"utc","launch":"detached","mode":"continuous"}),
            &open,
        )?;
        x.send(q)?;
    } else if !already {
        return Err(format!(
            "Your bot is {}. Check its status before starting it.\n{}",
            st(&h["state"]),
            command(&core.root, "check")
        ));
    }
    let h = wait_running(x)?;
    let d = &open["effective"];
    let name = &x.project;
    Ok(json!({
        "bot":name, "run":h["run"], "state":h["state"], "question":question(d),
        "message": format!(
            "{name} is running in the background.\n{}\nYour bot checks only the reports you give it. It saves every answer and\nits evidence here. It never fetches reports, trades or posts anything.\n\n{}\n{}\nCheck the bot\n{}\nStop the bot\n{}{}",
            question(d),
            if quick::name_of(&core.root).is_some() {
                "Give it a report. Say who reported it, then the number"
            } else {
                "Send one report from a file"
            },
            hand_in(&core.root, st(&d["watch"]["source"]), "report.json"),
            command(&core.root, "check"),
            command(&core.root, "stop"),
            if quick::name_of(&core.root).is_some() {
                format!("\n\nSaved in\n{}", core.root.display())
            } else {
                footer(&core.root)
            }
        )
    }))
}

/// The observation already recorded under this ID, if there is one.
pub(super) fn known(x: &mut Exercise, id: &str) -> R<Option<Value>> {
    let r = x
        .core
        .call("record.get", x.request("record.get", json!({"record":id})));
    Ok(
        (r["status"] == "ok" && r["result"]["schema"] == "bc.observation/1")
            .then(|| r["result"]["value"].clone()),
    )
}

/// The report now in force in place of `id`, when a later final replaced it.
fn replaced_by(x: &mut Exercise, id: &str) -> R<Option<String>> {
    let Some(answer) = latest(x)? else {
        return Ok(None);
    };
    let ids = items(&answer["used"])
        .iter()
        .map(|v| st(v).to_owned())
        .chain(
            answer["excluded"]
                .as_object()
                .into_iter()
                .flat_map(|o| o.keys().cloned()),
        )
        .collect::<Vec<_>>();
    let mut by = std::collections::BTreeMap::new();
    for one in ids {
        if let Some(prior) =
            known(x, &one)?.and_then(|o| Some(o["supersedes"].as_str()?.to_owned()))
        {
            by.insert(prior, one);
        }
    }
    Ok(line::in_force(by, id))
}

/// An answer for a program to read, with 5.5 where the record has 550000.
fn plain_answer(mut a: Value) -> Value {
    let unit = decimal::unit_of(&a["criterion"]["watch"]);
    if unit.places == 0 || unit.parts {
        return a;
    }
    a["criterion"] = decimal::plain(&a["criterion"]);
    if let Some(values) = a.get_mut("values").and_then(Value::as_array_mut) {
        for n in values {
            *n = decimal::said(n, &unit);
        }
    }
    a
}
/// The number in a report, as a person reads it.
fn said(o: &Value) -> String {
    decimal::text(&decimal::said(&o["value"], &decimal::unit_of(o)))
}
/// The number and unit in a report file, as this bot keeps them.
fn filed(w: &Value, r: &mut Value, number: decimal::Number) -> R<()> {
    let point = st(&r["value"]).contains('.');
    let given = r["unit"].as_str().filter(|u| valid(u)).map(str::to_owned);
    let (value, unit) = line::in_unit(w, number, point, given.as_deref()).ok_or_else(|| {
        screen(&format!(
            "This bot can't read decimals like {number}. Nothing was recorded.\nStart a new bot in a different folder. In its rule file, put quotes around\nthe number even if it's whole, as in \"target\": \"5\"."
        ))
    })?;
    r["value"] = json!(value);
    let typed = |u: &String| !given.as_ref().is_some_and(|g| g.eq_ignore_ascii_case(u));
    if let Some(unit) = unit.filter(typed) {
        r["unit"] = json!(unit);
    }
    Ok(())
}

/// Records one report and gives the bot's answer. With `wake`, a bot that's
/// stopped or was interrupted starts again, but only for a report that has
/// passed every check here. Without it, the bot must already be running.
///
/// `sure` says the person was asked about this number and said it's right, so
/// `check` never asks them again.
pub(super) fn report(core: &Core, x: &mut Exercise, mut r: Value, wake: bool, sure: bool) -> R {
    fields(
        &r,
        "report",
        &["id", "source", "event", "measure", "status", "value"],
        &["replaces", "unit", "station"],
    )
    .map_err(|e| {
        if r.get("received").is_some() || r.get("published").is_some() {
            screen(&format!("{e} Leave out received and published. Your bot records when you hand in the report."))
        } else {
            e
        }
    })?;
    let id = id_field(&r, "id", "report")?;
    for k in ["source", "event", "measure"] {
        id_field(&r, k, "report")?;
    }
    if !matches!(st(&r["status"]), "final" | "draft") {
        return Err("Set \"status\" to final or draft.".into());
    }
    let number = line::in_file(&r["value"]).ok_or(
        "Nothing was recorded. Use a number for \"value\", such as 86.\nPut decimals in quotes, as in \"86.5\".",
    )?;
    x.project = find(x)?;
    let open = x.call("project.open", json!({}))?;
    let h = x.call("health.get", json!({}))?;
    let running = h["state"] == "Running";
    if !running && !wake {
        return Err(format!(
            "Your bot isn't running ({}). Nothing was recorded.\nRestart your bot with this line, then send the report again.\n{}",
            st(&h["state"]),
            command(&core.root, "start")
        ));
    }
    let w = &open["effective"]["watch"];
    if r.get("replaces").is_some() {
        id_field(&r, "replaces", "report")?;
    }
    // The words of a named bot's report have been read already.
    if !wake {
        filed(w, &mut r, number)?;
    }
    let mut doc = line::observed(w, &r);
    doc["source_record"] = json!(id);
    doc["source_rev"] = json!(if sure { line::SURE } else { "1" });
    doc["published"] = json!(millis());
    if doc.get("supersedes").is_some() {
        doc["correction_reason"] = json!("correction");
    }
    // A report ID names one report. Say so before the worker would set a
    // reused ID aside without an answer.
    if let Some(old) = known(x, &id)? {
        return if line::same_report(&old, &doc) {
            let back = if wake { replaced_by(x, &id)? } else { None };
            Ok(
                json!({"bot":x.project,"report":id,"disposition":"duplicate",
                "message":line::repeated(&id, &said(&doc), back.as_deref(), &command(&core.root, "check"))}),
            )
        } else {
            Err(screen(&format!(
                "A different report already uses {id} ({}, {}). Give this report a new id. To correct {id}, send a new final with \"replaces\": \"{id}\".",
                st(&old["status"]),
                said(&old)
            )))
        };
    }
    if let Some(prior) = doc
        .get("supersedes")
        .and_then(Value::as_str)
        .map(str::to_owned)
    {
        let Some(old) = known(x, &prior)? else {
            let place = if quick::name_of(&core.root).is_some() {
                "bot's latest answer"
            } else {
                "project record"
            };
            return Err(line::no_report(&prior, place, &record(core, &x.project)));
        };
        line::cannot_replace(w, &doc, &prior, &old, || replaced_by(x, &prior))?;
    }
    let mut woke = String::new();
    if !running {
        start(core, x, None)?;
        woke = format!("{} wasn't running. It's running again.\n\n", x.project);
    }
    let before = acknowledged(x)?;
    let delivery = format!("report-{}", &digest(&doc)[..16]);
    let sent = x.call(
        "input.submit",
        json!({"source":"inbox","delivery":delivery,"record":doc}),
    );
    // Some refusals only the running bot can make, such as a full disk. A bot
    // that was stopped goes back to being stopped.
    if sent.is_err() && h["state"] == "Stopped" {
        stop(core, x)?;
    }
    let receipt = sent.map_err(|e| {
        if e.starts_with("input.submit LOW_DISK") {
            full(core, "nothing was recorded", "send the report again")
        } else {
            e
        }
    })?;
    if receipt["disposition"] == "duplicate" {
        return Ok(
            json!({"bot":x.project,"report":id,"disposition":"duplicate",
            "message":line::repeated(&id, &said(&doc), None, &command(&core.root, "check"))}),
        );
    }
    let until = Instant::now() + Duration::from_secs(15);
    while acknowledged(x)? <= before {
        if Instant::now() >= until {
            return Err(screen(&format!(
                "Report {id} is saved. Your bot hasn't answered after 15 seconds.\nCheck for the answer here.\n{}",
                command(&core.root, "check")
            )));
        }
        thread::sleep(Duration::from_millis(50));
    }
    let answer = latest(x)?.ok_or("Missing answer")?;
    let d = &open["effective"];
    let said = received(
        quick::name_of(&core.root).as_deref(),
        &id,
        &doc,
        r["unit"].as_str(),
        &answer,
        d,
        |one| Some(known(x, one).ok()??["value"].take()),
    );
    Ok(
        json!({"bot":x.project,"report":id,"disposition":receipt["disposition"],"answer":plain_answer(answer),
        "message":format!("{woke}{said}{}", footer(&core.root))}),
    )
}

/// What to say when the disk has less room than Bot Core keeps free.
pub(super) fn full(core: &Core, so: &str, then: &str) -> String {
    let keep = space::reserve(&core.root).map_or(128, |b| b.div_ceil(1 << 20));
    screen(&format!(
        "The disk is almost full. Bot Core keeps {keep} MB free, so {so}.\nFree up some space, then {then}."
    ))
}

/// The command that prints this bot's full record.
fn record(core: &Core, project: &str) -> String {
    match quick::name_of(&core.root) {
        Some(name) => format!("./botcore --bot record {name}"),
        None => format!("./botcore --handoff {project} --text"),
    }
}

/// Whether the bot in this home is running, in the health check's own word.
pub(super) fn state(core: &Core) -> R<String> {
    let mut x = exercise(core);
    x.project = find(&mut x)?;
    Ok(st(&x.call("health.get", json!({}))?["state"]).to_string())
}

/// For a named bot whose finals disagree: what each one says, and how to mark
/// one as the correction. Two reports leave only two corrections, so those are
/// whole lines. For more, NUMBER and ID are left for the person to fill in.
fn settle(x: &mut Exercise, root: &Path, answer: &Value, source: &str) -> R<String> {
    let (Some(name), "conflicting-finals") = (quick::name_of(root), st(&answer["reason"])) else {
        return Ok(String::new());
    };
    let mut lines = String::new();
    let finals = items(&answer["used"]);
    let mut both = Vec::new();
    for id in finals.iter().rev().take(10).rev().map(st) {
        if let Some(o) = known(x, id)? {
            lines += &format!("\n{id} says {}", said(&o));
            both.push((id, o));
        }
    }
    // A bot that says 45 for 4.5 reads 6 as 0.6, so its owner types the number.
    let parts = |o: &Value| decimal::unit_of(o).parts;
    if let [first, second] = both.as_slice()
        && finals.len() == 2
        && !both.iter().any(|(_, o)| parts(o))
    {
        let line = |new: &(&str, Value), old: &(&str, Value)| {
            let (new, old, id) = (said(&new.1), said(&old.1), old.0);
            format!(
                "\nIf {new} corrects {old}, send it again and say so.\n./botcore --bot tell {name} {source} {new} --replaces {id}"
            )
        };
        return Ok(format!(
            "\n{lines}{}{}",
            line(second, first),
            line(first, second)
        ));
    }
    Ok(format!(
        "\n{lines}\nIf one corrects another, send its number again and name the one it replaces.\n./botcore --bot tell {name} {source} NUMBER --replaces ID"
    ))
}

fn check(core: &Core, x: &mut Exercise) -> R {
    x.project = find(x)?;
    let open = x.call("project.open", json!({}))?;
    let h = x.call("health.get", json!({}))?;
    let answer = latest(x)?;
    let reports = acknowledged(x)?;
    let name = &x.project.clone();
    let state = match (st(&h["state"]), st(&h["desired"])) {
        ("Running", _) => format!("{name} is running in the background."),
        ("Stopped", _) => {
            format!(
                "{name} is stopped. To restart it, run\n{}",
                command(&core.root, "start")
            )
        }
        ("Interrupted", "Running") => screen(&format!(
            "{name} stopped running in the background. This can happen when your\ncomputer restarts. Your work is saved. Resume in the same bot folder.\n{}",
            command(&core.root, "start")
        )),
        (other, _) => format!("{name} is {other}. Check health.get before changing anything."),
    };
    let d = &open["effective"];
    let mut message = format!("{state}\n");
    message += &match &answer {
        Some(a) => format!(
            "Latest answer · {reports} report{} answered\n{}{}{}\n\nRead all answers and their evidence\n{}",
            if reports == 1 { "" } else { "s" },
            answer_text(a, d),
            asked(x, &core.root, d, a)?,
            settle(x, &core.root, a, st(&d["watch"]["source"]))?,
            record(core, name)
        ),
        None => format!(
            "{}\nNo answer yet. Give your bot a report.\n{}",
            question(d),
            hand_in(&core.root, st(&d["watch"]["source"]), "REPORT.json")
        ),
    };
    message += &footer(&core.root);
    Ok(
        json!({"bot":x.project,"state":h["state"],"desired":h["desired"],"run":h["run"],"answers":reports,"latest":answer.map(plain_answer),"message":message}),
    )
}

/// The question beside a report that was recorded before Bot Core asked first.
fn asked(x: &mut Exercise, root: &Path, d: &Value, answer: &Value) -> R<String> {
    let Some(name) = quick::name_of(root) else {
        return Ok(String::new());
    };
    for id in items(&answer["used"]) {
        let o = known(x, st(id))?;
        if let Some(asked) = o.and_then(|o| line::on_record(d, &o, &name)) {
            return Ok(format!("\n\n{asked}"));
        }
    }
    Ok(String::new())
}

fn stop(core: &Core, x: &mut Exercise) -> R {
    x.project = find(x)?;
    let h = x.call("health.get", json!({}))?;
    if h["state"] == "Stopped" {
        return Ok(
            json!({"bot":x.project,"state":"Stopped","message":format!("{} is already stopped. Everything is saved. To restart it, run\n{}", x.project, command(&core.root, "start"))}),
        );
    }
    let stop = x.call(
        "run.stop",
        json!({"run":h["run"],"reason":"The owner stopped the bot with --bot stop."}),
    )?;
    let until = Instant::now() + Duration::from_secs(15);
    let h = loop {
        let h = x.call("health.get", json!({}))?;
        if h["state"] == "Stopped" || Instant::now() >= until {
            break h;
        }
        thread::sleep(Duration::from_millis(100));
    };
    if h["state"] != "Stopped" || h["pending_effects"] != 0 {
        return Err(format!(
            "Your bot hasn't confirmed it stopped. Its current state is {}.\nReports waiting · {}\nCheck again.\n{}",
            st(&h["state"]),
            h["pending_effects"],
            command(&core.root, "check")
        ));
    }
    Ok(
        json!({"bot":x.project,"state":"Stopped","checkpoint":stop["checkpoint"],
        "message":format!("{} has stopped. Your bot and every answer are saved.\nTo start it again{}, run\n{}{}", x.project, if quick::name_of(&core.root).is_some() { "" } else { " in this bot folder" }, command(&core.root, "start"), footer(&core.root))}),
    )
}

pub fn run(core: &Core, args: &[&str]) -> R {
    with(core, |x| match args {
        [] | ["help"] => Ok(json!({"message":quick::HELP})),
        ["help", "files"] => Ok(json!({"message":HELP})),
        ["template"] => Ok(template()),
        ["start"] => start(core, x, None),
        ["start", file] if is_new_home(&core.root)? => {
            start(core, x, Some(goal(&read_json(file, true)?)?))
        }
        ["start", _] => start(core, x, Some(Value::Null)),
        ["report", _] | ["check"] | ["stop"] if is_new_home(&core.root)? => Err(screen(NO_BOT)),
        ["report", file] => report(core, x, read_json(file, false)?, false, false),
        ["check"] => check(core, x),
        ["stop"] => stop(core, x),
        _ => Err(format!(
            "Bot Core doesn't recognize --bot {}.\n\n{HELP}",
            args.join(" ")
        )),
    })
}

fn exercise(core: &Core) -> Exercise<'_> {
    Exercise {
        core,
        project: String::new(),
        writes: vec![],
    }
}

/// Runs one command on this home and adds the receipts of its writes.
pub(super) fn with(core: &Core, work: impl FnOnce(&mut Exercise) -> R) -> R {
    let mut x = exercise(core);
    let mut v = work(&mut x)?;
    if !x.writes.is_empty() {
        v["receipts"] = json!(x.writes);
    }
    Ok(v)
}

pub fn text(v: &Value) -> String {
    match v["message"].as_str() {
        Some(_) if v["rule"].is_object() => {
            let mut out = "Fictional example · CedarBay".to_string();
            for (part, words) in TEMPLATE_TEXT {
                out += &format!("\n\n{words}\n\n{:#}", v[*part]);
            }
            out
        }
        Some(m) => m.to_string(),
        None => format!("{v:#}"),
    }
}
