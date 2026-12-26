//! The guided local demonstration uses the same API as every other client.
// Propagate a lost reader through the guided run's existing cleanup path.
macro_rules! show {
    ($($arg:tt)*) => { crate::send_line(format_args!($($arg)*))? };
}

use botcore::Core;
use serde_json::{Value, json};
use std::{
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};
type R<T> = Result<T, String>;
struct Guide {
    client: Core,
    seq: u64,
    project: String,
    ticks: Ticks,
}

/// What the compact tick lines remember between minutes: each event's last
/// answer, every counted report's value and which report replaced which.
#[derive(Default)]
struct Ticks {
    last: [String; 2],
    values: Vec<(String, String, &'static str, &'static str)>,
    reasons: std::collections::BTreeMap<String, &'static str>,
    replaces: Vec<(String, String)>,
    finals: [Value; 2],
    used: [Vec<String>; 2],
}

/// Each practice event: its label, its decision prefix, the unit in the key
/// and the unit spoken in a fact ("C says 10", "H says 79 F").
const EVENTS: [(&str, &str, &str, &str); 2] =
    [("Pier", "d", " acts", ""), ("Field", "field", " F", " F")];
/// Field's high must be at least this many degrees (the harbor-v1 rule).
const FIELD_TARGET: i64 = 80;

fn ids(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}
fn keys(v: &Value) -> Vec<String> {
    v.as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}
fn dash(list: &[String]) -> String {
    if list.is_empty() {
        "-".into()
    } else {
        list.join(" ")
    }
}

/// Column widths for each event: answer, reports used, reports set aside.
fn widths(event: usize) -> (usize, usize, usize) {
    if event == 0 { (6, 4, 6) } else { (4, 2, 3) }
}
/// The row shown at startup, before any minute has run: a dash in every
/// column, lined up with the minute rows that follow.
fn opening_row() -> String {
    let cells: Vec<String> = EVENTS
        .iter()
        .enumerate()
        .map(|(i, (event, ..))| {
            let (w_verdict, w_used, w_excl) = widths(i);
            format!(
                "{event}  {:<w_verdict$}  {:<w_used$} {:<w_excl$}",
                "-", "-", "-"
            )
        })
        .collect();
    format!(
        "{} · Waiting for minute 1.",
        format!("-  {}  {}", cells[0], cells[1]).trim_end()
    )
}

impl Ticks {
    /// One line for a minute: each event's answer, reports used and reports
    /// set aside, and a short fact when an answer is new or changed.
    fn line(&mut self, m: u64, rows: [&Value; 2]) -> String {
        let mut cells = vec![];
        let mut facts = vec![];
        let mut waiting = vec![];
        for (i, ((event, _, unit, spoken), row)) in EVENTS.iter().zip(rows).enumerate() {
            let verdict = row["verdict"].as_str().unwrap_or("?").to_string();
            let used = ids(&row["used"]);
            let excluded = keys(&row["excluded"]);
            for (id, v) in used
                .iter()
                .zip(row["values"].as_array().into_iter().flatten())
            {
                if !self.values.iter().any(|(x, ..)| x == id) {
                    self.values
                        .push((id.clone(), v.to_string(), *unit, *spoken));
                }
            }
            let mut replaced_now = vec![];
            for (id, why) in row["excluded"].as_object().into_iter().flatten() {
                let why = match why.as_str().unwrap_or("") {
                    "source" => "other source",
                    "measure" => "other measure",
                    "station" => "other station",
                    "status" => "not final",
                    "unit" => "other unit",
                    "replaced" => "replaced",
                    "clock" => "record problem",
                    _ => "set aside",
                };
                if why == "replaced" && !self.replaces.iter().any(|(_, old)| old == id) {
                    replaced_now.push(id.clone());
                }
                self.reasons.insert(id.clone(), why);
            }
            let (w_verdict, w_used, w_excl) = widths(i);
            cells.push(format!(
                "{event}  {verdict:<w_verdict$}  {:<w_used$} {:<w_excl$}",
                dash(&used),
                dash(&excluded)
            ));
            if verdict != self.last[i] {
                let fact = match verdict.as_str() {
                    "WAIT" => {
                        waiting.push(*event);
                        String::new()
                    }
                    "REVIEW" => format!("{} disagree. A person decides", used.join(" and ")),
                    _ => {
                        let mut said = used
                            .iter()
                            .filter_map(|id| self.values.iter().find(|(x, ..)| x == id))
                            .map(|(_, v, _, spoken)| format!("{v}{spoken}"))
                            .collect::<Vec<_>>();
                        said.dedup();
                        let verb = if used.len() > 1 { "say" } else { "says" };
                        format!("{} {verb} {}", used.join(" and "), said.join(" and "))
                    }
                };
                // A correction explains a changed answer better than a recount.
                if replaced_now.is_empty() && !fact.is_empty() {
                    facts.push(fact);
                }
            }
            for old in replaced_now {
                if let Some(new) = used.iter().find(|u| !self.used[i].contains(u)) {
                    self.replaces.push((new.clone(), old.clone()));
                    facts.push(format!("{new} replaces {old}"));
                }
            }
            self.last[i] = verdict;
            self.finals[i] = row.clone();
            self.used[i] = used;
        }
        match waiting.as_slice() {
            [] => {}
            [one] => facts.insert(0, format!("{one} waits for a final")),
            _ => facts.insert(0, "Waiting for finals".to_string()),
        }
        let line = format!("{m}  {}  {}", cells[0], cells[1])
            .trim_end()
            .to_string();
        if facts.is_empty() {
            return line;
        }
        let fact = format!("{}.", facts.join(". "));
        if line.chars().count() + 3 + fact.chars().count() <= 80 {
            format!("{line} · {fact}")
        } else {
            format!("{line}\n   {fact}")
        }
    }
    /// The closing sentence: the correction, then where each event ended.
    fn summary(&self) -> String {
        let mut out = vec![];
        let pier = &self.finals[0];
        let values = pier["values"].as_array().cloned().unwrap_or_default();
        if let Some((new, old)) = self.replaces.first() {
            out.push(format!("{new} corrected {old}."));
        }
        if values.len() == 2 && values[0] == values[1] && pier["verdict"] == "YES" {
            out.push(format!("Both counts now say {}.", values[0]));
        } else {
            out.push(pier["message"].as_str().unwrap_or("").to_string());
        }
        let field = &self.finals[1];
        match (field["verdict"].as_str(), field["values"][0].as_i64()) {
            (Some("NO"), Some(v)) => {
                out.push(format!("Field recorded {v} F, below {FIELD_TARGET} F."))
            }
            (Some("YES"), Some(v)) => {
                out.push(format!("Field recorded {v} F, at least {FIELD_TARGET} F."))
            }
            _ => out.push(field["message"].as_str().unwrap_or("").to_string()),
        }
        out.join(" ")
    }
    /// The key printed after the last minute: why each report was set aside,
    /// and what each counted report said.
    fn key(&self) -> String {
        let aside = self
            .reasons
            .iter()
            .filter(|(_, why)| **why != "replaced")
            .map(|(id, why)| format!("{id} {why}"))
            .collect::<Vec<_>>()
            .join("   ");
        let said = self
            .values
            .iter()
            .map(
                |(id, v, unit, _)| match self.replaces.iter().find(|(n, _)| n == id) {
                    Some((_, old)) => format!("{id} {v}{unit}, replaces {old}"),
                    None => format!("{id} {v}{unit}"),
                },
            )
            .collect::<Vec<_>>()
            .join("   ");
        format!("{aside}\n{said}")
    }
}

impl Guide {
    fn send(&mut self, op: &str, args: Value, plan: Option<(Value, Value)>) -> R<Value> {
        self.seq += 1;
        let mut q = json!({"api":1,"op":op,"request_id":format!("demo-{}", self.seq),"key":format!("practice-{}",self.seq),"args":args});
        if op == "project.create" {
            q["key"] = json!("guided-practice-create");
        }
        if !self.project.is_empty() {
            q["project"] = json!(self.project)
        }
        if let Some((p, base)) = plan {
            q["plan"] = p;
            if !base.is_null() {
                q["expected_rev"] = base
            }
        }
        let mut v = self.client.call(op, q.clone());
        // Repeat an unanswered request only with the original plan and key.
        // A committed mutation returns the stored receipt.
        if matches!(
            v["error"]["code"].as_str(),
            Some("ACK_UNKNOWN" | "DEADLINE")
        ) {
            eprintln!("Checking the same {op} request again after a delayed response.");
            v = self.client.call(op, q);
        }
        if v["status"] == "ok" {
            Ok(v["result"].clone())
        } else {
            Err(format!(
                "{op} {}",
                v["error"]["code"].as_str().unwrap_or("INVALID_RESULT")
            ))
        }
    }
    fn call(&mut self, op: &str, a: Value) -> R<Value> {
        self.send(op, a, None)
    }
    fn apply(&mut self, op: &str, a: Value) -> R<Value> {
        let mut p = json!({"operation":op,"proposed":a,"target":"practice-root"});
        if !self.project.is_empty() {
            let v = self.call("project.open", json!({}))?;
            p["base"] = v["rev"].clone();
            p["target"] = v["revision"].clone();
        }
        let v = self.call("plan.create", p.clone())?;
        self.send(op, a, Some((v["plan"].clone(), p["base"].clone())))
    }
    fn fork_replay(&mut self) -> R<()> {
        let snap = self.call("snapshot.create", json!({"purpose":"practice"}))?;
        for (dest, path, value) in [
            ("earlier", "/reports/3/received", 6),
            ("eleven", "/rule/target", 11),
        ] {
            self.project = "P".into();
            let projects = self.call("project.list", json!({}))?;
            if !projects["projects"]
                .as_array()
                .is_some_and(|list| list.contains(&json!(dest)))
            {
                self.apply(
                    "project.fork",
                    json!({"snapshot":snap["snapshot"],"dest":dest}),
                )?;
            }
            self.project = dest.into();
            let p = self.call("project.open", json!({}))?;
            let c = &p["cases"]["festival"];
            if c["input"]["reports"][3]["id"] != "D" {
                return Err("Expected report D on the copy".into());
            }
            if p["revision"] == "R1" {
                self.apply("case.edit",json!({"case":"festival","change":[{"base_hash":c["base_hash"],"kind":"replace","path":path,"value":value}]}))?;
            } else if p["revision"] != "R2" || c["input"].pointer(path) != Some(&json!(value)) {
                return Err(
                    "An existing copy has other changes. Inspect it before continuing.".into(),
                );
            }
            let replay = self.call(
                "replay.run",
                json!({"lock":p["lock"],"source":"selected","boundary":{"minute":6}}),
            )?;
            let diff = self.call(
                "replay.compare",
                json!({"before":"original","after":"selected"}),
            )?;
            let verdict = &replay["decisions"][0]["verdict"];
            if diff["after"]["result"]["verdict"] != *verdict {
                return Err("Replay comparison disagrees".into());
            }
            show!(
                "   {dest:<7} · At minute 6, {} changes {} to {}.",
                if dest == "earlier" {
                    "moving D to 6"
                } else {
                    "asking for exactly 11"
                },
                diff["before"]["result"]["verdict"].as_str().unwrap_or("?"),
                verdict.as_str().unwrap_or("?")
            );
        }
        self.project = "P".into();
        Ok(())
    }
    fn watch(&mut self, scenario: &Value, quick: bool) -> R<()> {
        let health = self.call("health.get", json!({}))?;
        let through = health["minute"].as_u64().ok_or("Missing durable minute")?;
        if through == 0 {
            show!("{}", opening_row());
        }
        if through == 8 {
            self.fork_replay()?
        }
        for m in through + 1..=9 {
            if !quick {
                sleep(Duration::from_secs(5))
            }
            for cue in scenario["cues"]
                .as_array()
                .ok_or("Missing cues")?
                .iter()
                .filter(|c| c[0] == m)
            {
                let id = cue[1].as_str().ok_or("Missing cue")?;
                self.call(
                    "practice.deliver",
                    json!({"cue":id,"scenario":"practice","delivery":format!("arrival-{id}")}),
                )?;
            }
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                match self.call(
                    "practice.advance",
                    json!({"minute":m,"scenario":"practice"}),
                ) {
                    Err(e)
                        if e == "practice.advance MISSING_INPUT" && Instant::now() < deadline =>
                    {
                        sleep(Duration::from_millis(120))
                    }
                    v => {
                        v?;
                        break;
                    }
                }
            }
            let mut rows = vec![];
            for (_, prefix, ..) in EVENTS {
                let d = self.call(
                    "decision.explain",
                    json!({"decision":format!("{prefix}-{m}")}),
                )?;
                rows.push(d["minimal"].clone());
            }
            let line = self.ticks.line(m, [&rows[0], &rows[1]]);
            show!("{line}");
            if m == 8 {
                self.fork_replay()?
            }
        }
        let state = self.call("project.open", json!({}))?;
        show!("\n{}\n", self.ticks.key());
        show!(
            "{}\nThe original at {} is saved. Conflicting finals need a person to review them.\nAn explicit correction can resolve the conflict.",
            botcore::guides::wrap(&self.ticks.summary(), 80),
            state["revision"].as_str().unwrap_or("?")
        );
        Ok(())
    }
}
/// The one test `--resume-practice` uses to decide that a run can continue.
/// project.open is read only when the run itself is still wanted.
fn continues(g: &mut Guide, health: &Value) -> R<bool> {
    Ok(health["run"] == "run-1"
        && health["desired"] == "Running"
        && g.call("project.open", json!({}))?["revision"] == "R1")
}

/// For an existing home: is there a guided practice run, and would
/// `--resume-practice` continue it? Reads only (receipt.get, health.get,
/// project.open). None when the home holds no guided practice.
fn practice_state(root: &Path) -> Option<(bool, u64)> {
    let mut g = Guide {
        client: Core::owner(root),
        seq: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_micros() as u64,
        project: String::new(),
        ticks: Ticks::default(),
    };
    let proof = g
        .call(
            "receipt.get",
            json!({"operation":"project.create","original_key":"guided-practice-create"}),
        )
        .ok()?;
    if proof["receipt"]["result"]["project"] != "P" {
        return None;
    }
    g.project = "P".into();
    let health = g.call("health.get", json!({})).ok()?;
    let ok = continues(&mut g, &health).ok()?;
    Some((ok, health["minute"].as_u64().unwrap_or(0)))
}

/// The home as it is shown and as one shell word for the export line.
fn shown(root: &Path) -> (String, String) {
    let shown = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    let path = shown.display().to_string();
    let word = crate::shell_word(&path);
    (path, word)
}

/// After a stop: what is saved, where, and the two lines that read P's
/// answers from a new terminal. Names only projects this home really holds.
fn stopped(g: &mut Guide, root: &Path) -> String {
    let listed = g.call("project.list", json!({})).unwrap_or_default();
    let copies = ["earlier", "eleven"]
        .into_iter()
        .filter(|c| {
            listed["projects"]
                .as_array()
                .is_some_and(|list| list.contains(&json!(c)))
        })
        .collect::<Vec<_>>();
    let (path, word) = shown(root);
    format!(
        "Stopped. P{} saved in\n{path}\n\nTo read P's answers here, run the last line. In a new terminal, run both.\nexport BOTCORE_HOME={word}\n./botcore --handoff P --text",
        match copies.as_slice() {
            [] => " is".to_string(),
            [one] => format!(" and the copy {one} are"),
            _ => format!(" and the copies {} are", copies.join(" and ")),
        }
    )
}

/// The way back after the worker stopped: same home, then resume.
fn interrupted(root: &Path, minute: u64, closed: bool) -> String {
    let (path, word) = shown(root);
    let opening = match (minute, closed) {
        (0, false) => {
            "The practice worker stopped before minute 1.\nNo minute was saved yet.".to_string()
        }
        (0, true) => {
            "Practice was interrupted before minute 1.\nNo minute was saved yet.".to_string()
        }
        (m, false) => {
            format!("The practice worker stopped after minute {m}. Your work is saved in\n{path}")
        }
        (m, true) => {
            format!("Practice was interrupted after minute {m}. Your work is saved in\n{path}")
        }
    };
    format!(
        "{opening}\n\nTo continue here, run the last line. In a new terminal, run both lines.\nexport BOTCORE_HOME={word}\n./botcore --resume-practice"
    )
}

fn fresh_folder(root: &Path) -> String {
    format!(
        "export BOTCORE_HOME={}\n./botcore --practice",
        crate::shell_word(&botcore::guides::fresh_sibling(root).display().to_string())
    )
}

pub fn run(root: &Path, quick: bool, stay: bool, resume: bool) -> R<()> {
    let exists = !botcore::guides::is_new_home(root)?;
    if std::env::var_os("BOTCORE_GRANT").is_none() && exists != resume {
        if resume {
            return Err(
                "There's no practice run in this home. Nothing changed. Start with:\n./botcore --practice"
                    .into(),
            );
        }
        // Suggest --resume-practice only when it would continue, so the two
        // commands never send a person back and forth.
        let fresh = fresh_folder(root);
        return Err(match practice_state(root) {
            Some((true, minute)) => interrupted(root, minute, true),
            Some((false, minute)) => format!(
                "This practice run stopped at minute {minute} and can't continue. Nothing changed.\nSee what it found\n./botcore --handoff P --text\nTo practise again, choose a new folder\n{fresh}"
            ),
            None => format!(
                "This folder already holds other files. Nothing changed. Choose a new or empty\nfolder beside it. Bot Core can create this one.\n{fresh}"
            ),
        });
    }
    if std::env::var_os("BOTCORE_GRANT").is_some() {
        return Err(
            "Practice needs a new home set up by the owner. Nothing changed.\nKeep your assigned project and grant.\nUse system.discover, project.list and project.open to see what's there."
                .into(),
        );
    }
    let mut g = Guide {
        client: Core::owner(root),
        seq: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_micros() as u64,
        project: String::new(),
        ticks: Ticks::default(),
    };
    // One terminal drives a practice at a time. A second terminal on the
    // same home would race the first for each minute, and the loser would
    // stop the winner's run. The lock is released when this process ends.
    let mut _driver = None;
    let mut take_turn = || -> R<()> {
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(root.join("practice.lock"))
            .map_err(|e| format!("Can't open the practice lock in this home: {e}"))?;
        match f.try_lock() {
            Ok(()) => {
                _driver = Some(f);
                Ok(())
            }
            Err(std::fs::TryLockError::WouldBlock) => Err(
                "Practice is running in another terminal in this home. Nothing changed.\nWait for that terminal to say it stopped.\nOnly if it asks you to continue, run this once after it stops.\n./botcore --resume-practice"
                    .into(),
            ),
            Err(std::fs::TryLockError::Error(e)) => {
                Err(format!("Can't lock the practice in this home: {e}"))
            }
        }
    };
    if resume {
        take_turn()?;
    }
    let discovery = g.call(
        "system.discover",
        json!({"goal":"watch-evidence","free_only":true}),
    )?;
    show!(
        "Practice · Two fictional events · About a minute\n{}\nPier needs exactly 10 acts from Festival. Field needs a high of at least {FIELD_TARGET} F.\nYour bot watches a folder on this computer. Nothing leaves it.\nYou can edit two copies. Only E can replace D in this exercise.\nOther corrections need a person. For your own correction rules, use watch/1.",
        shown(root).0
    );
    let started = if resume {
        let proof = g
            .call(
                "receipt.get",
                json!({"operation":"project.create","original_key":"guided-practice-create"}),
            )
            .unwrap_or_default();
        if proof["receipt"]["result"]["project"] != "P" {
            return Err(format!(
                "This folder already holds other files. Nothing changed. Choose a new or empty\nfolder beside it. Bot Core can create this one.\n{}",
                fresh_folder(root)
            ));
        }
        g.project = "P".into();
        let health = g.call("health.get", json!({}))?;
        if !continues(&mut g, &health)? {
            return Err(format!(
                "This practice run stopped at minute {} and can't continue. Nothing changed.\nSee what it found\n./botcore --handoff P --text\nTo practise again, choose a new folder\n{}",
                health["minute"].as_u64().unwrap_or(0),
                fresh_folder(root)
            ));
        }
        if health["state"] == "Interrupted" {
            g.call("run.recover", json!({"run":"run-1","mode":"repair"}))?;
        } else if health["state"] != "Running" {
            return Err(
                "This run needs inspection. Leave its folder in place and check the saved status.\nIf it says Interrupted, continue in this home with\n./botcore --resume-practice"
                    .into(),
            );
        }
        let through = health["minute"].as_u64().unwrap_or(0);
        if through == 0 {
            show!("No minute was saved yet. Starting at minute 1.");
        } else {
            show!(
                "Saved through minute {through}. Continuing at minute {} in the same home.",
                through + 1
            );
        }
        health
    } else {
        g.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        )?;
        take_turn()?;
        let mut draft = json!({"template":"two-events/1","source":{"poll_ms":50}});
        if g.call("project.validate", json!({"draft":draft}))
            .err()
            .unwrap_or_default()
            != "project.validate INVALID_RANGE"
        {
            return Err("Unexpected cadence check".into());
        }
        draft["source"]["poll_ms"] = json!(if quick { 250 } else { 1000 });
        g.call("project.validate", json!({"draft":draft}))?;
        show!(
            "\n50 ms is too fast. Practice accepts 250 to 60000 ms and will use {} ms.",
            draft["source"]["poll_ms"]
        );
        let p = g.apply(
            "project.create",
            json!({"root":"practice-root","draft":draft}),
        )?;
        g.project = p["project"].as_str().ok_or("Missing project")?.into();
        let p = g.call("project.open", json!({}))?;
        g.apply("run.start",json!({"revision":p["revision"],"worker_grant":p["worker_grant"],"mode":"continuous","launch":"detached","clock":"practice"}))?
    };
    show!(
        "\nRead each event as answer, reports used, then reports set aside.\nA dash means none.\n"
    );
    let v = g.watch(&discovery["scenario"], quick);
    g.project = "P".into();
    // When only the background worker stops, the run stays wanted, so
    // --resume-practice repairs it exactly as after a power cut. Stopping it
    // here would make a recoverable run unrecoverable.
    if let Err(e) = &v
        && e.contains("RUN_INTERRUPTED")
    {
        let minute = g
            .call("health.get", json!({}))
            .ok()
            .and_then(|h| h["minute"].as_u64())
            .unwrap_or(0);
        show!("\n{}", interrupted(root, minute, false));
        return Err(String::new());
    }
    if !stay || v.is_err() {
        g.call(
            "run.stop",
            json!({"run":started["run"],"reason":"end practice"}),
        )?;
        if v.is_err() {
            show!(
                "Practice ended early. This run stopped safely and can't resume.\nKeep its folder. Start a new run in a separate folder.\n{}",
                fresh_folder(root)
            );
        }
        show!("{}", stopped(&mut g, root));
    } else {
        // Say the worker is running only after health.get confirms it.
        let health = g.call("health.get", json!({})).unwrap_or_default();
        if health["state"] == "Running" {
            show!(
                "All practice cues have run. The worker is still running.\nUse practice.advance for each new minute.\nCheck health.get before using run.stop to end {}.\nIf the worker stops when you close this terminal, return to this home and run\n./botcore --resume-practice\nIn a new terminal, set BOTCORE_HOME to the same folder first.\nexport BOTCORE_HOME={}",
                started["run"].as_str().unwrap_or("the run"),
                shown(root).1
            )
        } else {
            show!(
                "This run needs inspection. Leave its folder in place and check the saved status.\nIf it says Interrupted, continue in this home with\n./botcore --resume-practice"
            )
        }
    }
    v
}
