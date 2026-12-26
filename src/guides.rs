//! Free API 1 guidance. A route describes a composition, never grants rights.
//! The CLI and the MCP/HTTP clients can use exactly the same documents.
use super::*;
pub(crate) mod answer;
pub mod bot;
pub(crate) mod counts;
pub(crate) mod deadlines;
mod handoff;
pub(crate) mod line;
pub mod pack;
pub mod quick;
pub mod recipe;
pub mod replay;
mod shell;
pub mod start;
mod watch;
pub(crate) mod words;
pub(crate) use handoff::read_view;
pub use handoff::{check_notes, preview_notes, save_notes};
pub use watch::{Lesson, guided};
pub use words::wrap;

const VERSION: &str = "bc.guides/1";
const DOCS: [(&str, &str); 5] = [
    ("README.md", include_str!("../README.md")),
    ("START-HERE.md", include_str!("../START-HERE.md")),
    ("AGENTS.md", include_str!("../AGENTS.md")),
    ("AUTHORING.md", include_str!("../AUTHORING.md")),
    (
        "Bot-Core-Starter-Prompts.md",
        include_str!("../Bot-Core-Starter-Prompts.md"),
    ),
];
/// Pages in the repository that a guide may link to but the program doesn't
/// carry. A test checks that each one is there.
const PAGES: [&str; 9] = [
    "LIMITS.md",
    "docs/REFERENCE.md",
    "LICENSE",
    "TRADEMARKS.md",
    "docs/BUILD.md",
    "docs/FILES.md",
    "docs/WINDOWS-LINUX.md",
    "docs/READ-PAGE.md",
    "docs/RAILWAY.md",
];

/// The part after # that a web page gives a heading: lower case, spaces as
/// dashes, punctuation dropped.
fn anchor(heading: &str) -> String {
    heading
        .trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

/// A guide link may name another guide, a page in the repository, a heading
/// on the same page or a secure web address.
fn link_ok(page: &str, dest: &str) -> bool {
    if let Some(part) = dest.strip_prefix('#') {
        return page
            .lines()
            .filter_map(|l| l.strip_prefix("## ").or(l.strip_prefix("### ")))
            .any(|h| anchor(h) == part);
    }
    // A part of another page is checked by the tests, which can read that page.
    let file = dest.split_once('#').map_or(dest, |(f, _)| f);
    DOCS.iter().any(|(n, _)| file == *n) || PAGES.contains(&file) || dest.starts_with("https://")
}
const NEW: &[&str] = &[
    "access.inspect",
    "project.list",
    "project.validate",
    "plan.create",
    "project.create",
    "project.open",
    "plan.create",
    "run.start",
    "receipt.get",
    "health.get",
    "input.submit",
    "output.list",
    "decision.explain",
    "run.stop",
    "health.get",
];
const READ: &[&str] = &[
    "access.inspect",
    "project.open",
    "health.get",
    "output.list",
    "decision.explain",
];
const RUN: &str = "--watch-rule [--preview] [--run | --exercise] [--text]";
const NOTES: &str = "--handoff PROJECT [--save NEW_FOLDER | --check FOLDER]";
pub const CURRENT: &str = "current-handoff";

fn starter() -> Value {
    let example = DOCS[3]
        .1
        .lines()
        .find(|line| line.starts_with("{\"project\":\"PineHill\""))
        .expect("authoring example");
    registry::parse(example.as_bytes()).expect("checked tutorial JSON")
}

pub(crate) fn sample_watch() -> Value {
    watch::proposal(&starter(), false).expect("verified personal exercise")
}

fn prompts() -> Vec<Value> {
    DOCS[4]
        .1
        .split("\n## ")
        .skip(1)
        .map(|entry| {
            let (n, rest) = entry.split_once(" · ").expect("numbered prompt");
            let (title, body) = rest.split_once('\n').expect("prompt body");
            // A prompt is the quoted block: its "> " lines joined into one text.
            let text = body
                .lines()
                .filter_map(|l| l.strip_prefix("> "))
                .collect::<Vec<_>>()
                .join(" ");
            assert!(!text.is_empty(), "quoted prompt");
            json!({"id":format!("starter-{n}"),"title":title,"text":text})
        })
        .collect()
}
pub(crate) fn binding(op: &str) -> Value {
    let mut labels = json!({"kind":"shape-only","substitute":["request_id","project when scoped","key for each distinct write","grant if delegated"],"authority":"Inspect access and state first. Example IDs and plans carry no permission."});
    labels["fields"] = match op {
        "plan.create" => {
            json!({"args.proposed":"exact action args","args.target":"practice-root for creation, otherwise project.open.revision","args.base":"omit for creation, otherwise project.open.rev"})
        }
        "project.create" => {
            json!({"args.draft":"project.validate.resolved","plan":"plan.create.plan","project":"omit top-level project and expected_rev"})
        }
        "run.start" => {
            json!({"args.revision":"project.open.revision","args.worker_grant":"project.open.worker_grant","args.clock":"utc for watch/1","expected_rev":"project.open.rev","plan":"plan.create.plan","run":"query the matching receipt from the controller while the foreground worker runs"})
        }
        "project.apply" => {
            json!({"args.base":"project.open.revision","args.lock":"project.open.lock","expected_rev":"project.open.rev","plan":"plan.create.plan"})
        }
        "run.resume" => {
            json!({"args.run":"health.get.run","args.checkpoint":"run.pause.checkpoint","expected_rev":"project.open.rev","plan":"plan.create.plan"})
        }
        "run.stop" | "run.pause" | "run.status" | "run.recover" => {
            json!({"args.run":"health.get.run matched to run.start receipt"})
        }
        "input.submit" => {
            json!({"record":"match watch identity, omit received, supply published in Unix milliseconds","delivery":"unique sealed delivery ID"})
        }
        "decision.explain" => {
            json!({"args.decision":"output.list.effects[].decision after acknowledgement"})
        }
        "replay.run" => {
            json!({"args.lock":"project.open.lock","args.boundary":"decision.explain.minimal minute and seq with view known","args.source":"watch for a custom watch"})
        }
        "project.open" => {
            json!({"args.revision":"omit for the effective definition or request the scoped current view","handoff":{"revision":{"view":CURRENT}}})
        }
        _ => json!({}),
    };
    labels
}

fn route(ops: &[&str], mut r: Value) -> Value {
    let steps:Vec<_>=ops.iter().map(|op|{
        let e=registry::lookup(op).expect("registered step");
        json!({"op":op,"scope":e.scope,"writes":e.durable(),"plan":e.planned(),"available":e.available(),"input":e.args,"output":e.result,"binding":binding(op)["fields"]})
    }).collect();
    r["steps"] = json!(steps);
    r["version"] = json!(VERSION);
    r["api"] = json!(1);
    r["free_only"] = json!(true);
    r["cost_usd_micros"] = json!(0);
    r["installed"] = json!({"local":true,"http":cfg!(feature="http"),"mcp":cfg!(feature="mcp"),"kit":cfg!(feature="kit"),"postgres":cfg!(feature="postgres"),"education":cfg!(feature="education")});
    r
}

pub fn discover() -> Value {
    let practice = route(
        &[
            "access.bootstrap",
            "project.validate",
            "plan.create",
            "project.create",
            "project.open",
            "plan.create",
            "run.start",
            "practice.deliver",
            "practice.advance",
            "decision.explain",
            "run.stop",
        ],
        json!({
           "scope":"Supplied two-events/1 lesson","grant":"owner of new private workspace","prerequisites":"Linux GNU on x86-64, new BOTCORE_HOME","defaults":{"clock":"practice","network":false},
           "side_effects":"Local projects and journal. Stops after the lesson unless --watch is selected.","example":{"template":"two-events/1","free_only":true},"prompt_ids":["starter-2"],"cli":"--practice","next":["system.describe","access.bootstrap"]
        }),
    );
    let personal = route(
        NEW,
        json!({
           "before_creation":"Omit the top-level project on access.inspect. Use the assigned project ID in your draft.","scope":"watch/1 personal synthetic UTC exercise","grant":"new owner home or existing explicit grant for this project and the steps below",
           "prerequisites":"Linux GNU on x86-64, BOTCORE_HOME. Only a new owner home calls access.bootstrap first. Delegated clients use the assigned home and grant.",
           "defaults":{"clock":"utc","mode":"continuous","launch":"foreground","poll_ms":1000,"network":false},
           "side_effects":"A new private project, plans, worker, example inputs, journal and checkpointed stop. Check stop and delivery independently.",
           "example":starter(),"prompt_ids":["starter-1","starter-2","starter-3","starter-5","starter-6","starter-7"],"cli":RUN,"next":["access.inspect","project.validate"]
        }),
    );
    let manage = route(
        READ,
        json!({
           "scope":"Existing personal project","grant":"scoped read operations","prerequisites":"Assigned home and existing project ID",
           "defaults":{"mode":"read-only"},"side_effects":"Reads only. Explicit client save creates a new private notes folder.",
           "example":{"revision":{"view":CURRENT}},"prompt_ids":["starter-4","starter-8","starter-9"],"cli":NOTES,"next":["health.get","receipt.get","project.open"]
        }),
    );
    let module = route(
        &["access.inspect", "plan.create", "author.kit"],
        json!({
           "scope":"Independent Rust module","grant":"owner in local kit build","prerequisites":"Reviewed offline toolchain, kit and compatible template. Check authoring.extensions.",
           "defaults":{"activation":false,"network":false},"side_effects":"Only after plan approval, write a new kit under files.",
           "example":{"edition":"1.1","dest":"review-clock"},"prompt_ids":["starter-10"],"cli":"system.describe","next":["system.describe","access.inspect"]
        }),
    );
    let replay = route(
        &["project.open", "replay.run", "record.get", "receipt.get"],
        json!({"cli":"--replay plan","scope":"Free private Festival exercise. Use --replay start in a new owner home, --handoff P for an existing project.","guide":replay::discovery()}),
    );
    json!({"schema":VERSION,"core":env!("CARGO_PKG_VERSION"),"routes":{"supplied":practice,"new-watch":personal,"manage":manage,"module":module,"replay":replay},
          "prompts":prompts(),"manual":DOCS[3].1,"prompts_sha256":hash(DOCS[4].1.as_bytes()),
          "bindings":"Use actual result fields. Scope each call to the selected project after creation. Never submit sample plan IDs. The top-level sequence in discovery remains the supplied practice route."})
}

/// Compare installed guides byte-for-byte against the reviewed executable.
/// This checks internal consistency. Independently verify the executable first.
pub fn check_guides(dir: &Path) -> R {
    let shown = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut files = json!({});
    for (name, expected) in DOCS {
        let path = dir.join(name);
        if !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == expected.len() as u64)
            || fs::read(path).map_err(ioerr)? != expected.as_bytes()
        {
            return Err(format!(
                "Missing or changed {name} in {}. Check your installation against its original manifest, or name the guide folder: ./botcore --check-guides FOLDER",
                shown.display()
            ));
        }
        for t in expected.split("](").skip(1) {
            let dest = t.split_once(')').ok_or("Incomplete guide link")?.0;
            if !link_ok(expected, dest) {
                return Err(format!("Broken guide link {dest}"));
            }
        }
        files[name] = json!(hash(expected.as_bytes()));
    }
    let d = discover();
    let ps = d["prompts"].as_array().ok_or("Missing prompts")?;
    if ps.len() != 10
        || ps
            .iter()
            .enumerate()
            .any(|(i, p)| p["id"] != format!("starter-{}", i + 1))
    {
        return Err("Prompt order changed".into());
    }
    for route in d["routes"].as_object().ok_or("No routes")?.values() {
        for step in route["steps"].as_array().ok_or("Missing steps")? {
            let op = st(&step["op"]);
            let e = registry::lookup(op).ok_or("Missing operation")?;
            registry::envelope(op, &registry::example(e))?;
        }
    }
    watch::proposal(&starter(), false)?;
    Ok(
        json!({"schema":VERSION,"core":env!("CARGO_PKG_VERSION"),"build":crate::BUILD,"folder":shown.display().to_string(),"message":format!("The five guides in {} match this build.", shown.display()),"guides":files,"prompts":ps.len(),"local_links":"checked","route_shapes":"checked","executed_projects":0}),
    )
}

/// A home that holds nothing yet counts as new: it doesn't exist, or it is
/// an empty folder someone made for it.
pub fn is_new_home(root: &Path) -> R<bool> {
    match fs::read_dir(root) {
        Ok(mut d) => Ok(d.next().is_none()),
        Err(_) => Ok(!root.try_exists().map_err(ioerr)?),
    }
}

/// A folder beside `root` that doesn't exist yet, for starting over without
/// touching earlier work: root-2, root-3, and so on.
pub fn fresh_sibling(root: &Path) -> PathBuf {
    let root = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    let name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "botcore".into());
    let parent = root.parent().map(Path::to_path_buf).unwrap_or_default();
    (2..)
        .map(|i| parent.join(format!("{name}-{i}")))
        .find(|p| !p.exists())
        .unwrap_or(root)
}

/// Compact JSON with line breaks only after commas outside strings, so a
/// request in the help stays within 80 columns and still parses as it is.
/// Each continuation line starts with one space.
fn json_lines(v: &Value) -> String {
    let text = v.to_string();
    let mut chunks = vec![];
    let (mut from, mut quoted, mut escaped) = (0, false, false);
    for (i, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => {
                chunks.push(&text[from..=i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    chunks.push(&text[from..]);
    let mut out = String::new();
    let mut line = String::new();
    for chunk in chunks {
        if !line.is_empty() && line.chars().count() + chunk.chars().count() > 80 {
            out += &line;
            out.push('\n');
            line = format!(" {chunk}");
        } else {
            line += chunk;
        }
    }
    out + &line
}

pub fn help() -> String {
    // People read the top; assistants read the bottom. Keep the first screen
    // to tasks a newcomer can finish, in plain words.
    format!(
        "Bot Core {} · Free on this computer

Check a market rule against reports you supply. See what counted and why.
No account, network, paid data, AI or database needed. Nothing is uploaded.
Bot Core never trades, connects to a venue or posts anything.

New here? Try a fictional festival in two minutes.
Bot Core makes a private folder you can use again. This is your home.
As the owner, choose a new or empty folder.

export BOTCORE_HOME=\"$HOME/botcore-first\"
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
  See how to open a pack          ./botcore --pack help
  Watch two fictional events      ./botcore --practice
  Check the guides                ./botcore --check-guides
  Show this build's version       ./botcore --version

Owners need a separate new or empty home for each new practice or watch.
Keep your earlier path. Delegates keep their assigned home and grant.

Build your own bot · Owner only
Choose a separate home and an unused filename for the rule.
export BOTCORE_HOME=\"$HOME/botcore-bot\"
./botcore --bot template rule > rule.json

Edit rule.json, save it, then start the bot in the background.
./botcore --bot start rule.json --text

See how to give it reports, check it and stop it.
./botcore --bot help

For a coding assistant
  Read START-HERE.md and AGENTS.md. Make a local practice bot for my rule.
  Show the answer, the evidence and one change that would matter.

{} · API 1 · Linux x86-64 GNU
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
{}
JSON

For a single run, replace --preview with --run.
To inspect the longer exercise, add --exercise to --preview.
To run the exercise, use --exercise alone.
Add --text for a readable answer.

For other operations, replace OPERATION and supply one request file.
./botcore OPERATION < request.json

Find a free way to check evidence
./botcore system.discover <<'JSON'
{}
JSON

Short guide for a bot team · one page under 8 KiB
./botcore system.discover <<'JSON'
{}
JSON",
        crate::version(),
        VERSION,
        json_lines(&starter()),
        json_lines(&registry::example(
            registry::lookup("system.discover").unwrap()
        )),
        // AC-06: the small start for a client with little context.
        json_lines(
            &json!({"api":1,"op":"system.discover","request_id":"req-2","args":{"profile":"start","goal":"build a bot team","mode":"teach","free_only":true}})
        )
    )
}

/// `--watch-rule --preview --text`: what a run would do, for a person.
/// Nothing has been written when this is shown.
pub fn preview_text(v: &Value) -> String {
    let inputs = v["inputs"].as_array().map_or(&[][..], Vec::as_slice);
    let value = inputs
        .iter()
        .find(|i| i["record"]["status"] == "final")
        .and_then(|i| i["record"]["value"].as_i64());
    let mut lines = watch_header(
        st(&v["project"]),
        " · Preview",
        &v["draft"]["watch"],
        &v["draft"]["rule"],
        value,
    );
    lines.push("\nReports in delivery order".into());
    let width = inputs
        .iter()
        .map(|i| st(&i["delivery"]).len())
        .max()
        .unwrap_or_default();
    for i in inputs {
        let r = &i["record"];
        lines.push(format!(
            "{:<width$}  {:<5} {} {}",
            st(&i["delivery"]),
            st(&r["status"]),
            r["value"],
            st(&r["unit"])
        ));
    }
    lines.push(format!(
        "\nRunning this would create {} in this home. It runs offline at no cost.\nPreview only. No reports or changes were saved.",
        st(&v["project"])
    ));
    let (what, next) = if inputs.len() > 1 {
        ("the exercise", "--exercise")
    } else {
        ("it", "--run")
    };
    lines.push(format!(
        "To run {what}, give this command the same JSON input.\n./botcore --watch-rule {next} --text"
    ));
    lines.join("\n")
}

/// Whether a value fits a watch rule.
fn meets(rule: &Value, value: i64) -> bool {
    let target = authoring::integer(&rule["target"]).unwrap_or_default();
    match st(&rule["op"]) {
        "between" => (target..=authoring::integer(&rule["to"]).unwrap_or(target)).contains(&value),
        "eq" => value == target,
        "gte" => value >= target,
        "gt" => value > target,
        "lte" => value <= target,
        "lt" => value < target,
        _ => false,
    }
}
/// A unit names counted things (runners, acts, votes) unless it is a unit of
/// measurement. Counts read "The count of 119 runners"; measurements read
/// "The final gives 79 F".
fn is_count(unit: &str) -> bool {
    const MEASURES: [&str; 32] = [
        "degrees",
        "inches",
        "feet",
        "foot",
        "meters",
        "metres",
        "miles",
        "kilometers",
        "kilometres",
        "millimeters",
        "millimetres",
        "centimeters",
        "centimetres",
        "seconds",
        "minutes",
        "hours",
        "days",
        "dollars",
        "cents",
        "percent",
        "knots",
        "pounds",
        "kilograms",
        "grams",
        "litres",
        "liters",
        "gallons",
        "ounces",
        "yards",
        "mph",
        "kph",
        "years",
    ];
    unit.len() > 2
        && unit.ends_with('s')
        && unit.chars().all(|c| c.is_ascii_lowercase())
        && !MEASURES.contains(&unit)
}
/// The four header lines of a watch exercise or preview.
fn watch_header(
    project: &str,
    tail: &str,
    watch: &Value,
    rule: &Value,
    value: Option<i64>,
) -> Vec<String> {
    let (unit, measure) = (st(&watch["unit"]), st(&watch["measure"]));
    let needs = answer::compared(rule);
    let mut lines = vec![
        format!("{project} · Fictional watch · UTC{tail}"),
        format!(
            "{} at {} · {}",
            st(&watch["source"]),
            st(&watch["station"]),
            st(&watch["event"])
        ),
        if is_count(unit) {
            // "in the final count" when the measure is the unit itself.
            let what = if measure == unit {
                String::new()
            } else {
                format!(" of {measure}")
            };
            format!("The rule needs {needs} {unit} in the final count{what}.")
        } else {
            format!("The final {measure} must be {needs} {unit}.")
        },
    ];
    if let Some(v) = value {
        lines.push(format!(
            "With one qualifying final of {v} {unit}, the answer is {}.",
            if meets(rule, v) { "YES" } else { "NO" }
        ));
    }
    lines
}
/// The reason line for one exercise answer. `seen` maps each report to the
/// value it carried in an earlier answer, so a correction can name both.
fn watch_reason(a: &Value, seen: &std::collections::BTreeMap<String, i64>) -> String {
    let watch = &a["criterion"]["watch"];
    let rule = &a["criterion"]["rule"];
    let (unit, source) = (st(&watch["unit"]), st(&watch["source"]));
    let count = is_count(unit);
    let op = st(&rule["op"]);
    let needs = answer::compared(rule);
    let target = authoring::integer(&rule["target"]).unwrap_or_default();
    let values = a["values"].as_array().cloned().unwrap_or_default();
    let n = |v: &Value| v.as_i64().unwrap_or_default();
    match st(&a["verdict"]) {
        "WAIT"
            if a["excluded"]
                .as_object()
                .is_some_and(|m| m.values().any(|r| r == "status")) =>
        {
            format!(
                "The only {} is a draft. Wait for a final.",
                if count { "count" } else { "report" }
            )
        }
        "WAIT" => "No final report qualifies yet. Wait for a matching final.".into(),
        "REVIEW" if count => format!(
            "The final counts are {}. Neither takes priority. A person decides.",
            values
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(" and ")
        ),
        // A measurement keeps its unit with each value.
        "REVIEW" => format!(
            "The final values disagree ({}). Neither takes priority. A person decides.",
            values
                .iter()
                .map(|v| format!("{v} {unit}"))
                .collect::<Vec<_>>()
                .join(" and ")
        ),
        _ => {
            let replaced = a["excluded"]
                .as_object()
                .into_iter()
                .flatten()
                .find(|(_, r)| *r == "replaced")
                .map(|(id, _)| id.clone());
            let used = a["used"].as_array().cloned().unwrap_or_default();
            if let (Some(old), Some(new)) = (replaced, used.last()) {
                let old_value = seen.get(&old).copied();
                let new_value = values.last().map(n);
                if let (Some(o), Some(v)) = (old_value, new_value) {
                    let agree = values.len() == 2 && values[0] == values[1];
                    return if count {
                        format!(
                            "The correction replaces {o} with {v}.{}",
                            if agree {
                                " The two current counts agree."
                            } else {
                                ""
                            }
                        )
                    } else {
                        format!(
                            "The correction replaces {o} {unit} with {v} {unit}.{}",
                            if agree {
                                format!(" Both current reports now say {v} {unit}.")
                            } else {
                                String::new()
                            }
                        )
                    };
                }
                let _ = new;
            }
            let v = values.first().map(n).unwrap_or_default();
            match (st(&a["verdict"]), count, op) {
                ("YES", true, _) if v == target && matches!(op, "gte" | "lte") => {
                    format!("{source} counted {v} {unit}. Exactly {v} meets “{needs}”.")
                }
                ("YES", true, _) => {
                    format!("{source} counted {v} {unit}. That meets the rule of {needs} {unit}.")
                }
                ("NO", true, "gte" | "gt") => {
                    format!("The count of {v} {unit} falls below the required {target}.")
                }
                _ => {
                    format!("The final report gives {v} {unit}. The rule requires {needs} {unit}.")
                }
            }
        }
    }
}
fn id_list(v: &Value) -> String {
    let ids = v
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    if ids.is_empty() {
        "None".into()
    } else {
        ids.join(", ")
    }
}
fn set_aside(v: &Value) -> String {
    let rows = v
        .as_object()
        .into_iter()
        .flatten()
        .map(|(id, why)| {
            let why = match why.as_str().unwrap_or("") {
                "status" => "draft",
                "source" => "other source",
                "measure" => "other measure",
                "unit" => "other unit",
                "station" => "other station",
                "clock" => "record problem",
                "duplicate" => "copy",
                other => other,
            };
            format!("{id} ({why})")
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        "None".into()
    } else {
        rows.join(", ")
    }
}

/// Format the observed lesson without echoing private grant details.
/// `home` replaces the BOTCORE_HOME placeholder in the stored location.
pub fn explanation(v: &Value, home: &Path) -> String {
    let lesson = &v["lesson"];
    let decisions = lesson["decisions"].as_array().cloned().unwrap_or_default();
    let first = decisions
        .first()
        .map(|d| d["answer"].clone())
        .unwrap_or_default();
    // The value of the first qualifying final, as the answer reported it.
    let single = decisions
        .iter()
        .map(|d| &d["answer"])
        .find(|a| a["used"].as_array().is_some_and(|u| u.len() == 1))
        .and_then(|a| a["values"][0].as_i64());
    let mut lines = watch_header(
        st(&v["project"]),
        "",
        &first["criterion"]["watch"],
        &first["criterion"]["rule"],
        single,
    );
    let mut seen = std::collections::BTreeMap::new();
    for (i, d) in decisions.iter().enumerate() {
        let answer = &d["answer"];
        let when = stamp(num(&answer["minute"]).saturating_mul(1000));
        lines.push(format!(
            "\n{} · {} · {}\n{}\nEvidence through {when}\nCounted  {}\nSet aside  {}\nInput receipt\n{}",
            st(&answer["verdict"]),
            st(&answer["id"]),
            st(&answer["revision"]),
            watch_reason(answer, &seen),
            id_list(&answer["used"]),
            set_aside(&answer["excluded"]),
            st(&lesson["receipts"][i]["receipt"]),
        ));
        if d["acknowledged"] != true {
            lines.push(
                "I can't confirm this journal entry. Check the receipt before trying again.".into(),
            );
            return lines.join("\n");
        }
        lines.push(format!(
            "Journal entry acknowledged\n{}",
            st(&d["journal_key"])
        ));
        for (id, value) in answer["used"]
            .as_array()
            .into_iter()
            .flatten()
            .zip(answer["values"].as_array().into_iter().flatten())
        {
            if let (Some(id), Some(value)) = (id.as_str(), value.as_i64()) {
                seen.insert(id.to_string(), value);
            }
        }
    }
    if lesson["receipts"][4]["disposition"] == "duplicate" {
        lines.push(
            "\nThe repeated report added no entry. The earlier REVIEW is still in the journal."
                .into(),
        )
    } else {
        lines.push(String::new());
    }
    let location = st(&v["location"]);
    let folder = match location.strip_prefix("BOTCORE_HOME/") {
        Some(rest) => std::path::absolute(home)
            .unwrap_or(home.to_path_buf())
            .join(rest)
            .display()
            .to_string(),
        None => location.to_string(),
    };
    let home = std::path::absolute(home).unwrap_or(home.to_path_buf());
    lines.push(format!(
        "Stopped and reopened at checkpoint\n{}\nProject folder\n{folder}\n\nTo read the handoff note in a new terminal, run both lines\nexport BOTCORE_HOME={}\n./botcore --handoff {} --text",
        st(&v["reopened"]["checkpoint"]),
        replay::shell_quote(&home.display().to_string()),
        st(&v["project"])
    ));
    lines.join("\n")
}

/// The one ordered path version Core reads: `ss.path/1` at revision `2026-12-15.3`.
pub(crate) const PATH_ACCEPT: &str = "ss.path/1@2026-12-15.3";
/// Remedies for the agent journey's own error codes. A rejected product record
/// may name its typed path relation: the next request replaces the resources
/// with that linked body. Nothing is fetched, inferred or granted here.
pub(crate) fn remedy(q: &Value, code: &str, v: &mut Value) {
    if q["op"] != "task.resolve" {
        return;
    }
    let accept = json!([PATH_ACCEPT]);
    match code {
        "UNSUPPORTED_PATH" => {
            v["error"] = json!({"code":code,"field":"/args/resources","retry":"amend",
                "message":"Send an ss.path/1 document, not a product record or another document. A product record's path link names the document to fetch.",
                "allowed":{"accept":accept}});
            let link = &q["args"]["resources"]["path"];
            // Only the requested task, mode and a free path can be offered
            // from a product record. Never follow arbitrary supplied URLs.
            let a = &q["args"];
            let expected = format!(
                "/for-agents/path-{}.json?mode={}&depth=detail&budget=free",
                st(&a["task"]),
                a["mode"].as_str().unwrap_or("check")
            );
            if valid(st(&a["task"]))
                && valid(a["mode"].as_str().unwrap_or("check"))
                && link["rel"] == "ss.path"
                && link["schema"] == "ss.path/1"
                && link["href"] == expected
            {
                let follow = json!({"rel":"ss.path","schema":"ss.path/1","href":link["href"],"use":"GET href and send its body unmodified"});
                v["next"] =
                    json!([{"op":"task.resolve","scope":"D","replace":{"/args/resources":follow}}]);
                if let Some(t) = q.get("deadline") {
                    v["next"][0]["deadline"] = t.clone();
                }
                if q["review"] == true || matches!(st(&a["mode"]), "check" | "challenge") {
                    v["next"][0]["review"] = json!(true);
                }
            }
        }
        "PATH_VERSION_UNSUPPORTED" => {
            v["error"] = json!({"code":code,"field":"/args/resources/path_revision","retry":"amend",
                "message":"Core reads this path version only. Ask the producer for an accepted version, or continue with the offline fallback.",
                "allowed":{"accept":accept}});
        }
        "STALE_PATH" => {
            v["error"] = json!({"code":code,"field":"/args/resources","retry":"amend",
                "message":"Supply the same path body that produced this context, or resolve again."});
        }
        _ => {}
    }
}

/// AC-06 · a first request in a home with no workspace yet. `reject` knows
/// neither the root nor the caller, so `Core::call` passes them here. A
/// missing or empty BOTCORE_HOME is not lost storage or a refused grant: it names the purpose and
/// the owner action (02-API, BINDING_REQUIRED). Only the owner is offered
/// `access.bootstrap`, and only for a folder that is new or empty, never one
/// that holds anything else. A bound home is never touched here.
pub(crate) fn unbound(root: &Path, subject: &str, q: &Value, v: &mut Value) {
    let code = v["error"]["code"].as_str().unwrap_or("");
    let op = q["op"].as_str().unwrap_or("");
    // FORBIDDEN too: a new folder made with the usual permissions is refused
    // before the binding check, and bootstrap makes it private.
    if !matches!(code, "STORE_UNAVAILABLE" | "BINDING_REQUIRED" | "FORBIDDEN")
        || op == "access.bootstrap"
        || op.starts_with("system.")
    {
        return;
    }
    // An unreadable path stays STORE_UNAVAILABLE: it may hold a workspace.
    let fresh = match root.try_exists() {
        Ok(false) => true,
        Ok(true) if root.is_dir() && !root.join("owner.redb").exists() => {
            match fs::read_dir(root) {
                Ok(mut d) => d.next().is_none(),
                Err(_) => return,
            }
        }
        _ => return,
    };
    v["status"] = json!("rejected");
    v["next"] = json!([]);
    if q["review"] == true
        || q["op"] == "task.resolve" && matches!(st(&q["args"]["mode"]), "check" | "challenge")
    {
        v["error"] = json!({"code":"BINDING_REQUIRED","retry":"none","message":"Select an existing authorized home and project to review. No saved work is available here. To create work, ask to change mode first."});
        return;
    }
    let message = if subject != "owner" {
        "This BOTCORE_HOME has no Bot Core workspace. A delegated assistant cannot create one. Use the home and BOTCORE_GRANT the owner assigned, or ask the owner."
    } else if fresh {
        v["next"] = json!([{"op":"access.bootstrap","args":{"root":"practice-root","policy":"practice"},"scope":"O"}]);
        if let Some(t) = q.get("deadline") {
            v["next"][0]["deadline"] = t.clone();
        }
        "This BOTCORE_HOME has no Bot Core workspace yet. If the person already has one, BOTCORE_HOME names the wrong folder or its drive is not attached: fix that instead. For a new home, ask the person first, then send the access.bootstrap in next with a new key, then send this request again."
    } else {
        "This folder holds other files and no Bot Core workspace. Set BOTCORE_HOME to the person's existing home, or to a new or empty folder."
    };
    v["error"] = json!({"code":"BINDING_REQUIRED","message":message,"retry":"none",
        "allowed":{"purpose":"workspace","owner_action":"access.bootstrap"}});
}

/// Ruling R16. A request the envelope decoder refused keeps the code MALFORMED
/// and the same safe-integer rule. When the decoder can tell why, the error
/// names the cause, the position and the cure. Nothing from the refused text
/// is echoed.
pub fn malformed_error(raw: &[u8]) -> Option<Value> {
    let (cause, line, column) = crate::strict::cause(raw)?;
    let at = format!("at line {line}, column {column}");
    let max = crate::strict::MAX_INTEGER;
    let numbers = json!({"numbers":{"type":"integer","min":-(max as i64),"max":max,"fraction":false,"exponent":false,"minus_zero":false}});
    let (message, allowed) = match cause {
        "number-form" => (
            format!(
                "A number {at} has a fraction, an exponent, a minus zero or more digits than a safe integer. API 1 requests carry exact whole numbers only. Write it as a whole number. To keep a document's own number spelling (10e0, 1.00e1, -0), save the ss.replay.vectors/1 document as a file and read it with legacy.import, which applies the document number rules."
            ),
            Some(numbers),
        ),
        "unsafe-integer" => (
            format!(
                "A whole number {at} is outside the safe integer range ±{max}. Use a value inside that range."
            ),
            Some(numbers),
        ),
        "duplicate-key" => (
            format!(
                "A key repeats in one object {at}. Each key may appear once, including an escaped spelling of the same name. Keep the one you mean."
            ),
            None,
        ),
        "truncated" => (
            format!("The request ends early {at}. Send one complete JSON object."),
            None,
        ),
        _ => (
            format!(
                "The request is not valid JSON {at}. Send one JSON object with UTF-8 text and no trailing data."
            ),
            None,
        ),
    };
    let mut e = json!({"code":"MALFORMED","message":message,"retry":"amend","actual":cause});
    if let Some(a) = allowed {
        e["allowed"] = a;
    }
    Some(e)
}
