//! AC-06 · the small start. `system.discover` with `profile: "start"` returns
//! one page that a small-context client can use at once: a short ranked set
//! of operations for the goal and mode, why each is there, the five modes
//! with the exact request that switches to each, every operation this caller
//! can use (names only, grouped by area), stable pagination, links to expand
//! and a copyable starter under 2 KiB. The whole reply stays under 8 KiB.
//!
//! The legacy request (no profile) is unchanged. The same page bound to a
//! grant comes from `access.inspect` with `discover`, which is the read that
//! knows the grant. Nothing here writes or looks anything up.
use super::*;
use serde_json::Map;

/// (id, label, what the mode does). Ids match `task.resolve` and the site.
pub const MODES: [(&str, &str, &str); 5] = [
    (
        "teach",
        "Teach me",
        "One reason at a time, a prediction before each answer. Nothing is written unless you ask.",
    ),
    (
        "together",
        "Build with me",
        "A proposed change you review as a plan before anything is applied.",
    ),
    (
        "check",
        "Check my work",
        "A read-only review of something that already exists. Nothing is written.",
    ),
    (
        "challenge",
        "Challenge me",
        "The answer stays hidden until you submit an attempt or ask to reveal it.",
    ),
    (
        "delegate",
        "Build it for me",
        "An approved build that returns working files, evidence and a way back.",
    ),
];
const PAGE: usize = 6;
const STARTER_MAX: usize = 2048;

fn alias(mode: &str) -> &str {
    match mode {
        "build_with_me" => "together",
        "build_for_me" => "delegate",
        m => m,
    }
}

/// Ordered operations per kind of goal. Only registered, compiled and
/// permitted operations are ever shown, so names reserved for later work
/// appear the moment their owner registers them.
const FAMILIES: &[(&str, &[&str], &[&str])] = &[
    (
        "team",
        &[
            "team", "bot", "bots", "compose", "package", "packages", "build", "assemble",
        ],
        &[
            "package.list",
            "package.preview",
            "package.apply",
            "team.plan",
            "team.run",
            "team.inspect",
            "team.compare",
            "team.fork",
            "team.rollback",
            "plan.create",
            "project.create",
            "project.open",
        ],
    ),
    (
        "replay",
        &[
            "replay",
            "compare",
            "regression",
            "history",
            "yesterday",
            "cutoff",
            "known",
            "changed",
            "change",
        ],
        &[
            "replay.run",
            "replay.compare",
            "collection.compare",
            "record.get",
            "case.edit",
            "receipt.get",
            "project.open",
        ],
    ),
    (
        "resume",
        &[
            "resume", "handoff", "recover", "receipt", "lost", "continue", "return",
        ],
        &[
            "access.inspect",
            "task.resolve",
            "project.open",
            "receipt.get",
            "record.get",
            "health.get",
        ],
    ),
    (
        "learn",
        &["learn", "teach", "lesson", "practice", "tutor", "exercise"],
        &[
            "task.resolve",
            "tutor.open",
            "tutor.step",
            "practice.deliver",
            "practice.advance",
            "decision.explain",
        ],
    ),
    (
        "improve",
        &[
            "improve",
            "forecast",
            "score",
            "miss",
            "better",
            "calibrate",
        ],
        &[
            "forecast.run",
            "forecast.label",
            "miss.classify",
            "lesson.propose",
            "team.compare",
            "forecast.promote",
            "forecast.revert",
        ],
    ),
    (
        "watch",
        &[
            "watch", "evidence", "monitor", "alert", "rule", "rules", "deadline",
        ],
        &[
            "system.describe",
            "access.bootstrap",
            "project.validate",
            "plan.create",
            "project.create",
            "run.start",
            "input.submit",
            "decision.explain",
            "health.get",
        ],
    ),
];

fn family(goal: &str, free: bool) -> (&'static str, Vec<&'static str>) {
    if let Some(kind) = deadlines::intent(goal, free) {
        return (
            kind,
            if kind == "deadlines" {
                vec![
                    "task.resolve",
                    "project.list",
                    "project.open",
                    "team.inspect",
                    "team.plan",
                    "package.inspect",
                    "package.test",
                    "package.preview",
                    "package.apply",
                    "team.run",
                    "team.compare",
                ]
            } else {
                vec![
                    "task.resolve",
                    "access.inspect",
                    "project.list",
                    "project.open",
                    "receipt.get",
                    "record.get",
                ]
            },
        );
    }
    let words: Vec<String> = goal
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let mut best: Option<(usize, usize)> = None;
    for (i, (_, keys, _)) in FAMILIES.iter().enumerate() {
        let hits = words.iter().filter(|w| keys.contains(&w.as_str())).count();
        if hits > 0 && best.is_none_or(|(_, h)| hits > h) {
            best = Some((i, hits));
        }
    }
    let i = best.map(|b| b.0).unwrap_or(FAMILIES.len() - 1);
    (FAMILIES[i].0, FAMILIES[i].2.to_vec())
}

fn why(op: &str, e: &registry::Entry) -> String {
    let writes = if e.durable() {
        "Writes, with a receipt."
    } else {
        "Reads only."
    };
    let owner = if e.scope.contains('O') {
        " Owner only."
    } else {
        ""
    };
    let plan = if op == "plan.create" {
        " Approval binds to this exact plan."
    } else {
        ""
    };
    format!("{writes}{owner}{plan}")
}

fn fingerprint() -> String {
    let names: Vec<&str> = registry::ENTRIES.iter().map(|e| e.op).collect();
    digest(&json!(names))[..10].to_owned()
}

/// Validate the start arguments. Unknown keys and values are refused.
fn args(a: &Value) -> R<(String, &'static str, bool, usize)> {
    let goal = a["goal"].as_str().unwrap_or("watch-evidence");
    if goal.len() > 256 {
        return Err("INVALID_FIELD".into());
    }
    let mode = match alias(a["mode"].as_str().unwrap_or("teach")) {
        m @ ("teach" | "together" | "check" | "challenge" | "delegate") => {
            MODES.iter().find(|x| x.0 == m).unwrap().0
        }
        _ => return Err("INVALID_FIELD".into()),
    };
    let free = a["free_only"] == true || deadlines::strictly_free(goal);
    for field in ["cutoff", "expires"] {
        if a.get(field).is_some_and(|v| !registry::valid_time(st(v))) {
            return Err("INVALID_FIELD".into());
        }
    }
    if a["expires"].as_str().is_some_and(|t| t <= now().as_str()) {
        return Err("DEADLINE".into());
    }
    let offset = match a["cursor"].as_str() {
        None => 0,
        Some(c) => {
            let mut p = c.split('.');
            let (Some("s1"), Some(n), Some(f), None) = (p.next(), p.next(), p.next(), p.next())
            else {
                return Err("INVALID_CURSOR".into());
            };
            let n: usize = n.parse().map_err(|_| "INVALID_CURSOR")?;
            if f != cursor_key(goal, mode, free, a) {
                return Err("INVALID_CURSOR".into());
            }
            n
        }
    };
    Ok((goal.to_owned(), mode, free, offset))
}
fn cursor_key(goal: &str, mode: &str, free: bool, a: &Value) -> String {
    digest(&json!([
        goal,
        mode,
        free,
        fingerprint(),
        a["cutoff"],
        a["expires"]
    ]))[..12]
        .to_owned()
}

/// The start page. `permitted` says whether this caller may call an
/// operation; `bound` names how that was decided.
/// The `task.resolve` task each kind of goal starts from. The ids are the
/// site's task cards (`/for-agents/task-<id>.md`).
fn task_for(kind: &str) -> &'static str {
    match kind {
        "deadlines" | "clarify" => "rule",
        "team" => "build",
        "replay" => "replay",
        "learn" => "practice",
        "improve" => "forecast",
        "watch" => "monitor",
        _ => "start",
    }
}

/// The starter's first request: a read that is valid as written, sent with
/// the caller's grant when there is one. Not bound yet: ask for the bound
/// page. Resuming: see what the grant allows. Otherwise: the guided task.
fn first_request(
    kind: &str,
    a: &Value,
    mode: &str,
    free: bool,
    bound: &str,
    grant: Option<&str>,
    has: &dyn Fn(&str) -> bool,
) -> Value {
    let (op, args) = if bound == "unbound" {
        ("access.inspect", json!({"discover":a}))
    } else if kind == "resume" && has("access.inspect") {
        ("access.inspect", json!({}))
    } else if has("task.resolve") {
        (
            "task.resolve",
            json!({"task":task_for(kind),"mode":mode,"depth":"quick","budget":if free { "free" } else { "any" }}),
        )
    } else {
        (
            "system.describe",
            json!({"operation":"system.discover","api":1}),
        )
    };
    let mut q = json!({"api":1,"op":op,"request_id":"start-1","args":args});
    if mode == "check" || mode == "challenge" {
        q["review"] = json!(true)
    }
    if let Some(t) = a.get("expires") {
        q["deadline"] = t.clone()
    }
    if op == "task.resolve" {
        if kind == "receipt" {
            q["args"]["task"] = a["goal"].clone();
        }
        if matches!(kind, "deadlines" | "clarify") {
            q["args"]["goal"] = a["goal"].clone();
            for field in ["expires", "cutoff"] {
                if let Some(value) = a.get(field) {
                    q["args"][field] = value.clone()
                }
            }
        }
    }
    if let Some(g) = grant {
        q["grant"] = json!(g);
    }
    q
}

pub fn page(
    a: &Value,
    bound: &str,
    grant: Option<&str>,
    permitted: &dyn Fn(&registry::Entry) -> bool,
) -> R {
    let (goal, mode, free, offset) = args(a)?;
    let usable: Vec<&registry::Entry> = registry::ENTRIES
        .iter()
        .filter(|e| e.available() && permitted(e))
        .collect();
    let find = |op: &str| usable.iter().copied().find(|e| e.op == op);
    let (kind, wanted) = family(&goal, free);
    let mut ranked: Vec<&registry::Entry> = wanted.iter().filter_map(|op| find(op)).collect();
    match mode {
        // Review without writing: only reads.
        "check" | "challenge" => ranked.retain(|e| !e.durable() && e.op != "package.invoke"),
        _ if matches!(kind, "receipt" | "clarify" | "deadlines") => {}
        // A teacher or challenger opens with the guided task.
        "teach" => {
            for op in ["tutor.open", "task.resolve"] {
                if let Some(e) = find(op) {
                    ranked.retain(|x| x.op != op);
                    ranked.insert(0, e);
                }
            }
        }
        // A collaborator or a delegate works from an approved plan.
        _ => {
            if let Some(e) = find("plan.create") {
                ranked.retain(|x| x.op != "plan.create");
                let at = ranked
                    .iter()
                    .position(|x| x.durable())
                    .unwrap_or(ranked.len());
                ranked.insert(at, e);
            }
        }
    }
    if offset > ranked.len() {
        return Err("INVALID_CURSOR".into());
    }
    let shown: Vec<&registry::Entry> = ranked.iter().skip(offset).take(PAGE).copied().collect();
    let next = (offset + PAGE < ranked.len())
        .then(|| format!("s1.{}.{}", offset + PAGE, cursor_key(&goal, mode, free, a)));
    let all = registry::discover();
    // Enough to call each one; the rest of its contract is one describe away.
    let capabilities: Vec<Value> = shown
        .iter()
        .filter_map(|e| all.as_array().unwrap().iter().find(|c| c["op"] == e.op))
        .map(|c| {
            let mut x = json!({});
            for k in [
                "op",
                "scope",
                "retry",
                "summary",
                "args",
                "available",
                "next",
            ] {
                x[k] = c[k].clone();
            }
            x
        })
        .collect();
    let mut areas = Map::new();
    for e in &usable {
        let (area, name) = e.op.split_once('.').unwrap_or((e.op, ""));
        let list = areas.entry(area.to_owned()).or_insert_with(|| json!([]));
        list.as_array_mut().unwrap().push(json!(name));
    }
    let base = |m: &str| {
        let mut x = json!({"profile":"start","goal":goal,"mode":m});
        for f in ["cutoff", "expires"] {
            if let Some(t) = a.get(f) {
                x[f] = t.clone();
            }
        }
        if free {
            x["free_only"] = json!(true);
        }
        x
    };
    let modes: Vec<Value> = MODES
        .iter()
        .map(|(id, label, job)| json!({"id":id,"label":label,"job":job}))
        .collect();
    // Other kinds of goal this caller can pursue: same request, other goal.
    let alternatives: Vec<&str> = FAMILIES
        .iter()
        .filter(|(k, _, ops)| *k != kind && ops.iter().any(|op| find(op).is_some()))
        .map(|(_, keys, _)| keys[0])
        .collect();
    let label = MODES.iter().find(|m| m.0 == mode).unwrap();
    let first = shown.first().map(|e| e.op).unwrap_or("system.describe");
    let first_request = first_request(kind, &base(mode), mode, free, bound, grant, &|op| {
        find(op).is_some()
    });
    let free_line = if free {
        "Free only: a hard rule. Never suggest, link or export anything paid, including in later steps and resumed work."
    } else {
        "Free first: start with free tools and say when something would cost money before suggesting it."
    };
    let write_scope = if matches!(mode, "check" | "challenge") {
        "Use an existing authorized home. Keep review=true. To write, ask to change mode and rediscover first."
    } else {
        "For BINDING_REQUIRED in a new empty home, ask before the owner-only access.bootstrap, then repeat the first request."
    };
    let starter = format!(
        "Goal: {goal}\nMode: {} — {}\n{free_line}\nRead the top-level next[] one step at a time. Use op as the CLI argument. Copy the action, omit scope, add api 1, a fresh request_id and a fresh key. Keep your grant. Resolve any substitute fields first. Ask before writes. Review the exact plan before applying it.\nFirst request: {first_request}\n{write_scope}\nWithout tools, give a plan. Never invent a result.",
        label.1,
        label.2,
        goal = goal.replace(['\r', '\n'], " ")
    );
    if starter.len() > STARTER_MAX {
        return Err("RESPONSE_TOO_LARGE".into());
    }
    let explanation = format!(
        "{} operations fit a '{kind}' goal in {} mode; {} shown here, ranked. Expand any one with system.describe. {}",
        ranked.len(),
        label.1,
        shown.len(),
        match bound {
            "grant" => "Listed operations are the ones your grant allows now.",
            "owner" => "You are the owner: every installed operation is listed.",
            _ =>
                "Not yet bound to a grant: call access.inspect with discover for the operations your grant allows.",
        }
    );
    let mut full = base(mode);
    full["profile"] = json!("full");
    let start = json!({
        "schema":"bc.start/1","goal":goal,"mode":mode,"free_only":free,"bound":bound,
        "explanation":explanation,
        "ranked":shown.iter().map(|e| json!({"op":e.op,"why":why(e.op, e)})).collect::<Vec<_>>(),
        "cursor":next,
        "page":{"op":"system.discover","args":base(mode),"vary":"cursor"},
        "modes":modes,
        "switch":{"op":"system.discover","args":base(mode),"vary":"mode","keeps":"goal, free_only"},
        "alternatives":{"goals":alternatives,"vary":"goal"},
        "operations":{"total":usable.len(),"areas":areas},
        "expand":{"describe":{"op":"system.describe","args":{"operation":first,"api":1}},"full":{"op":"system.discover","args":full}},
        "starter":{"bytes":starter.len(),"text":starter},
    });
    Ok(json!({
        "capabilities":capabilities,
        "templates":["two-events/1",crate::authoring::TEMPLATE,crate::team::TEMPLATE],
        "roots":["practice-root"],
        "defaults":{"clock":"practice","network":false},
        "scenario":{"id":"practice"},
        "sequence":shown.iter().map(|e| e.op).collect::<Vec<_>>(),
        "warning":"Discovery grants no authority. Check permission before writing. Apply only the plan reviewed by the owner.",
        "start":start
    }))
}

/// A missing publication path does not prevent an owner from learning with
/// the host's free example. Preserve the status of a supplied path, including
/// empty, stale and withdrawn references. Only host code supplies actions.
pub(crate) fn actions(w: &Value, s: &Value, actor: &str, q: &Value, v: &mut Value) -> Value {
    let id = st(&q["project"]);
    let review = q["review"] == true
        || q["op"] == "task.resolve" && matches!(st(&q["args"]["mode"]), "check" | "challenge");
    let deadline = [
        q["deadline"].as_str(),
        v["context"]["expires"].as_str(),
        deadlines::saved(s).and_then(|b| b["expires"].as_str()),
    ]
    .into_iter()
    .flatten()
    .min()
    .map(str::to_owned);
    let mut steps = if q["op"] == "task.resolve"
        && review
        && (v["context"]["origin"] == "local" || v["context"]["origin"] == "deadline-1")
    {
        v["context"]["steps"] = json!([]);
        v["reason"] = json!(
            "Select an existing authorized project. To save, install or rerun anything, request a mode change first."
        );
        if q["args"]["mode"] == "challenge" {
            json!([])
        } else if id.is_empty() {
            json!([{"op":"project.list","args":{}}])
        } else {
            json!([{"op":if s["draft"]["template"]==team::TEMPLATE {"team.inspect"} else {"project.open"},"project":id,"args":{}}])
        }
    } else {
        deadlines::actions(s, q, v).unwrap_or_else(|| suggestions(w, actor, q, v))
    };
    if let Some(actions) = steps.as_array_mut() {
        actions.retain(|step| {
            let op = st(&step["op"]);
            let project = step["project"].as_str().unwrap_or(id);
            let read_only =
                review || step["review"] == true || deadline.as_ref().is_some_and(|t| t <= &now());
            let permitted = |name: &str| {
                name.starts_with("system.") || allowed(w, actor, name, project).is_ok()
            };
            (!read_only
                || registry::lookup(op).is_some_and(|e| !e.durable() && e.op != "package.invoke"))
                && permitted(op)
                && (op != "plan.create" || permitted(st(&step["args"]["operation"])))
        });
        for step in actions {
            if review {
                step["review"] = json!(true)
            }
            if let Some(t) = &deadline {
                step["deadline"] = json!(t)
            }
        }
    }
    if q["op"] == "task.resolve"
        && let Some(nested) = v
            .get_mut("context")
            .and_then(|c| c.get_mut("steps"))
            .and_then(Value::as_array_mut)
    {
        for row in nested {
            let op = st(&row["request"]["op"]);
            if op.is_empty() {
                continue;
            }
            if allowed(w, actor, op, id).is_err()
                || review
                    && registry::lookup(op).is_none_or(|e| e.durable() || op == "package.invoke")
            {
                row.as_object_mut().unwrap().remove("request");
                row["kind"] = json!("read");
            } else {
                if review {
                    row["request"]["review"] = json!(true);
                }
                if let Some(t) = &deadline {
                    row["request"]["deadline"] = json!(t);
                }
            }
        }
    }
    if v.get("next").is_some() && q["op"] != "plan.create" {
        v["next"] = steps.clone()
    }
    if steps == json!([])
        && q["op"] == "task.resolve"
        && v["context"]["origin"] == "deadline-1"
        && q["args"]["mode"] != "challenge"
    {
        v["reason"] = json!(
            "This grant cannot take the next step. Ask the owner to review only this project and the required operations. No changes were made."
        );
    }
    steps
}

fn suggestions(w: &Value, actor: &str, q: &Value, v: &mut Value) -> Value {
    let id = st(&q["project"]);
    let permitted = |op: &str, project: &str| allowed(w, actor, op, project).is_ok();
    match st(&q["op"]) {
        "task.resolve" if v["status"] == "unavailable" || v["context"]["origin"] == "local" => {
            let building = v["context"]["task"] == "build";
            if building && permitted("team.plan", "") {
                v["fallback"] = json!("Free local team");
                if v["context"]["origin"] == "local" {
                    return json!([v["context"]["steps"][0]["request"]]);
                }
                v["reason"] =
                    json!("No ready site step. Preview a separate free, fictional team offline.");
                return json!([{"op":"team.plan","args":{}}]);
            }
            v["reason"] = if building {
                v["status"] = json!("unavailable");
                v["context"]["steps"] = json!([]);
                v["fallback"] = json!("Read the operation description");
                json!(
                    "Your grant omits team.plan. Ask the owner to review this scope. The next request only describes the operation."
                )
            } else {
                json!(
                    "No ready path step. Request the ordered ss.path/1 body for this task and mode, or inspect the independent offline example."
                )
            };
            return json!([{"op":"system.describe","args":{"operation":if building {"team.plan"} else {"project.validate"},"api":1}}]);
        }
        "plan.create"
            if q["args"]["operation"] == "project.create"
                && v["diff"]["draft"]["template"] == team::TEMPLATE =>
        {
            // Keep the action byte-for-byte tied to the reviewed proposal.
            return json!([{"op":"project.create","args":v["diff"],"plan":v["plan"]}]);
        }
        "team.plan" | "team.run" | "team.inspect" | "project.create" => {}
        _ => return json!([]),
    }
    let Some(steps) = v.get_mut("next").and_then(Value::as_array_mut) else {
        return json!([]);
    };
    steps.retain(|step| {
        let project = step["project"].as_str().unwrap_or(id);
        permitted(st(&step["op"]), project)
            && (step["op"] != "plan.create" || permitted(st(&step["args"]["operation"]), project))
    });
    let mut next = steps.clone();
    for action in &mut next {
        if !id.is_empty()
            && action.get("project").is_none()
            && action["args"]["operation"] != "project.create"
        {
            action["project"] = json!(id);
        }
    }
    Value::Array(next)
}
