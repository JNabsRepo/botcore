//! Public example data and guidance, never a host capability or an evaluator.
//! All actions are previews. Applications still use the ordinary package,
//! project and team operations with the calling actor and an exact plan.
use super::*;

const RECIPE: &str = include_str!("../../guides/rules/recipe.json");
const ORIGIN: &str = "deadline-1";
const AT: &str = "2026-10-01T14:00:00.000000Z";

fn words(goal: &str) -> Vec<String> {
    goal.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

// Negation applies only to the cost instruction it modifies. Reuse the
// same interpretation to infer free-only and to detect contrary instructions.
#[derive(Default)]
struct Cost {
    denied: bool,
    requested: bool,
}

fn cost(goal: &str) -> Cost {
    let mut result = Cost::default();
    // Never split a decimal amount into a zero and a second clause.
    let goal = goal.to_ascii_lowercase();
    let boundaries = goal
        .match_indices(['.', ',', ';', ':', '!', '?', '\n'])
        .filter(|(i, separator)| {
            !matches!(*separator, "." | ",")
                || !goal.as_bytes().get(i + 1).is_some_and(u8::is_ascii_digit)
        })
        .map(|(i, _)| i)
        .chain(std::iter::once(goal.len()));
    let mut start = 0;
    for end in boundaries {
        let w: Vec<_> = goal[start..end]
            .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '.' | ','))
            .filter(|s| !s.is_empty())
            .collect();
        start = end + 1;
        let mut previous = None;
        for (i, &word) in w.iter().enumerate() {
            if !matches!(
                word,
                "buy"
                    | "purchase"
                    | "subscribe"
                    | "spend"
                    | "pay"
                    | "paid"
                    | "order"
                    | "upgrade"
                    | "buying"
                    | "paying"
                    | "spending"
                    | "purchasing"
                    | "subscribing"
            ) {
                continue;
            }
            let mut prefix = &w[..i];
            // A modifier within the same noun phrase is not a second request.
            let modifier = word == "paid" || word == "upgrade";
            if modifier && matches!(prefix.last(), Some(&("a" | "the" | "any" | "another"))) {
                prefix = &prefix[..prefix.len() - 1];
            }
            let related = previous.is_some_and(|j| {
                (modifier
                    && j + 1 == prefix.len()
                    && matches!(
                        w[j],
                        "buy" | "purchase" | "order" | "paid" | "buying" | "purchasing"
                    ))
                    || (j + 2 == i && matches!(w[i - 1], "or" | "nor"))
            });
            for suffix in [
                &["afford", "to"][..],
                &["want", "to"],
                &["have", "to"],
                &["allowed", "to"],
                &["able", "to"],
                &["be"],
                &["ever"],
                &["use"],
                &["need"],
                &["allow"],
                &["using"],
            ] {
                if let Some(before) = prefix.strip_suffix(suffix) {
                    prefix = before;
                    break;
                }
            }
            let zero = matches!(
                &w[i + 1..],
                ["nothing" | "zero" | "0" | "0.00" | "0,00"]
                    | ["zero" | "0" | "0.00" | "0,00", "dollars" | "cents" | "usd"]
            );
            let denied = related
                || (word == "paid" && matches!(prefix, [.., "nothing"]))
                || matches!(
                    prefix,
                    [
                        ..,
                        "no" | "not" | "cannot" | "never" | "without" | "avoid" | "zero"
                    ]
                )
                || matches!(
                    prefix,
                    [
                        ..,
                        "don"
                            | "can"
                            | "won"
                            | "mustn"
                            | "shouldn"
                            | "wouldn"
                            | "couldn"
                            | "doesn"
                            | "didn"
                            | "aren"
                            | "isn"
                            | "wasn"
                            | "needn",
                        "t"
                    ]
                )
                || (matches!(word, "spend" | "pay") && zero);
            result.denied |= denied;
            result.requested |= !denied;
            previous = denied.then_some(i);
        }
    }
    result
}

pub(crate) fn strictly_free(goal: &str) -> bool {
    let g = words(goal).join(" ");
    g.split(' ').any(|w| w == "free")
        || [
            "no purchase",
            "no cost",
            "zero cost",
            "zero dollars",
            "no spend",
        ]
        .iter()
        .any(|s| g.contains(s))
        || cost(goal).denied
}

/// An explicit subject and an action together outrank generic verbs. Ambiguous
/// comparisons need one choice, never a silent jump to price or equivalence.
pub(crate) fn intent(goal: &str, free: bool) -> Option<&'static str> {
    let w = words(goal);
    let any = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    if any(&["receipt", "receipts", "invoice"])
        || (any(&["purchase", "purchased", "order", "kit", "download"])
            && any(&["lost", "missing", "find", "recover", "where", "restore"]))
    {
        return Some("receipt");
    }
    let rules = any(&[
        "rule",
        "rules",
        "term",
        "terms",
        "deadline",
        "deadlines",
        "closing",
        "clauses",
        "clause",
        "cutoff",
        "close",
        "closes",
    ]);
    let pair = any(&["contract", "contracts", "markets", "venues"]);
    let compare = any(&[
        "compare",
        "compared",
        "comparison",
        "comparable",
        "comparing",
        "differ",
        "same",
        "equivalent",
        "match",
    ]);
    let change = any(&[
        "change",
        "changed",
        "changes",
        "changing",
        "moves",
        "moved",
        "shifted",
        "shift",
        "shifts",
        "revision",
        "revisions",
        "revised",
        "revise",
        "amendments",
        "amended",
        "amend",
        "edits",
        "edited",
        "updated",
        "updates",
        "watch",
        "watches",
        "monitor",
        "alert",
        "track",
        "notify",
        "flag",
        "earlier",
        "later",
        "altered",
    ]);
    if free && cost(goal).requested {
        return Some("clarify");
    }
    if (rules && change && !any(&["weather", "station", "temperature", "rain", "snow"]))
        || (pair && change && compare)
        || (compare && any(&["deadline", "deadlines", "closing"]))
    {
        return Some("deadlines");
    }
    if pair && compare {
        return Some("clarify");
    }
    None
}

fn example() -> Value {
    serde_json::from_str(RECIPE).expect("tested free example")
}

fn log() -> Value {
    let early = "2026-09-30T12:00:00.000000Z";
    let parse = |text: &str| serde_json::from_str::<Value>(text).expect("public example");
    let terms = parse(include_str!("../../guides/rules/clauses_v1.json"));
    let revised = parse(include_str!("../../guides/rules/clauses_v2.json"));
    let correction = parse(include_str!("../../guides/rules/correction_corr-a-1.json"));
    let timeline = parse(include_str!("../../guides/rules/timeline.json"));
    let input = |name: &str, revision: &str, at: &str, corrects: Option<&str>, value: &Value| json!({"schema":"bc.team-input/1","name":name,"revision":revision,"known_at":at,"corrects":corrects,"value":value});
    json!([
        input("terms_before", "tb-1", early, None, &terms),
        input("terms_now", "tn-1", early, None, &terms),
        input("timeline", "tl-1", early, None, &timeline),
        input(
            "terms_now",
            "tn-2",
            st(&revised["known_at"]),
            Some("tn-1"),
            &revised
        ),
        input(
            "correction",
            "co-1",
            st(&correction["known_at"]),
            None,
            &correction
        )
    ])
}

fn draft(brief: &Value) -> Value {
    let mut d = example()["draft"].clone();
    d["team"]["cutoff"] = brief["cutoff"].clone();
    d
}

fn brief(a: &Value) -> R {
    let goal = st(&a["goal"]);
    let mode = st(&a["mode"]);
    let cutoff = a["cutoff"].as_str().unwrap_or(AT);
    let expires = a["expires"].as_str();
    if goal.len() > 256
        || intent(goal, true) != Some("deadlines")
        || !matches!(
            mode,
            "teach" | "together" | "delegate" | "challenge" | "check"
        )
        || !registry::valid_time(cutoff)
        || expires.is_some_and(|t| !registry::valid_time(t))
    {
        return Err("INVALID_FIELD".into());
    }
    if expires.is_some_and(|t| t <= now().as_str()) {
        return Err("DEADLINE".into());
    }
    Ok(
        json!({"origin":ORIGIN,"goal":goal,"mode":mode,"task":"rule","cutoff":cutoff,
        "expires":expires,"free_only":true,"input_digest":digest(&log()),"release":digest(&example())}),
    )
}

pub(crate) fn resolve(s: &Value, a: &Value) -> R {
    let b = brief(a)?;
    let project = s["draft"]["template"].is_string();
    let mode = st(&b["mode"]);
    let mut context = b.clone();
    context["schema"] = json!("bc.task-context/1");
    context["revision"] = s["revision"].clone();
    context["depth"] = json!("quick");
    context["case_digest"] = json!(digest(&s["compat"]["selected"]));
    context["steps"] = json!([]);
    let mut result = json!({"choices":["rule"],"status":"matched","context":context,"execution":false,"lookup":false,"free_only":true});
    if mode == "challenge" {
        result["question"] = json!(
            "From the fictional terms, which versions had arrived by your cutoff? Predict whether a first crossing at 16:30 UTC counts under each contract. Write your reasoning before switching to review."
        );
        result["reason"] = json!(
            "Use the offline inputs folder. No saved answers or solution files are included in this task."
        );
        return Ok(result);
    }
    if mode == "check" {
        result["reason"] = json!(
            "Select the saved project and inspect its runs and receipts. Repeat this question with project set to that ID. To build or rerun, explicitly change mode and confirm the local writes first."
        );
        return Ok(result);
    }
    let recipe = example();
    let missing: Vec<_> = recipe["downloads"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| s["packages"]["bindings"][st(&p["name"])]["download"] != p["expect"])
        .collect();
    result["context"]["missing"] = json!(missing);
    result["context"]["preview"] = json!({"purpose":recipe["draft"]["team"]["purpose"],"authority":"none",
        "metric":"Compare which contracts count the same illustrative event, then check the later correction separately.",
        "needs":"Two reviewed terms, their revisions and receipt times, and one fictional timeline.",
        "manual":"Open the supplied input JSON files. Keep only versions received by the cutoff. Compare closing instants, including equality, before testing 16:30 UTC against each.",
        "limits":"This checks deadlines only. Other clauses, executable prices and actual outcomes remain unknown.",
        "cost_usd_micros":0,"network":false,"undo":"Keep earlier receipts. Use package.preview to disable a binding, and team.rollback to reverse an edit."});
    result["status"] = json!(if missing.is_empty() {
        "matched"
    } else {
        "incomplete"
    });
    result["reason"] = json!(if project {
        "Resume this project only. Inspect existing work first. An absent or changed module requires fresh review."
    } else {
        "Create a private project only after review. Copy the four named files from packages into BOTCORE_HOME/files. Inspect each digest and the manifest before approving local tests and installation. Native modules run as your OS user. Stop unless you independently trust these exact files."
    });
    result["question"] = json!(match mode {
        "teach" => "Which versions have arrived at your cutoff? Check receipt times first.",
        "together" => "Use the fictional cutoff or change it before reviewing this plan together?",
        _ =>
            "May I create this local replay and run the reviewed modules? Return the receipts, later evidence and a handoff.",
    });
    Ok(result)
}

/// A saved prompt is private context, not authorization. Rebuild the exact
/// proposed job rather than trusting steps, links or grants from the caller.
pub(crate) fn remember(s: &mut Value, a: &Value) -> R<()> {
    let Some(b) = a.get("brief") else {
        return Ok(());
    };
    if b != &brief(b)?
        || matches!(st(&b["mode"]), "check" | "challenge")
        || s["draft"] != team::api::resolve_draft(&draft(b))?
    {
        return Err("PLAN_MISMATCH".into());
    }
    let mut saved = b.clone();
    saved["schema"] = json!("bc.task-context/1");
    saved["revision"] = s["revision"].clone();
    saved["case_digest"] = json!(digest(&s["compat"]["selected"]));
    saved["steps"] = json!([]);
    s["compat"]["brief"] = saved;
    Ok(())
}

pub(crate) fn saved(s: &Value) -> Option<&Value> {
    let b = &s["compat"]["brief"];
    (b["origin"] == ORIGIN && b["schema"] == "bc.task-context/1").then_some(b)
}

fn qualify(p: &Value) -> Value {
    json!({"op":"package.inspect","args":{"source":p["source"],"expect":p["expect"]}})
}

/// Generate suggestions only from our reviewed example, never fields from
/// a product record, a user file, a module's explanation or its test output.
pub(super) fn actions(s: &Value, q: &Value, v: &Value) -> Option<Value> {
    let op = st(&q["op"]);
    let a = &q["args"];
    let id = st(&q["project"]);
    if op == "task.resolve" && v["context"]["origin"] == ORIGIN {
        if a["mode"] == "challenge" {
            return Some(json!([]));
        }
        if a["mode"] == "check" {
            return None;
        }
        if id.is_empty() {
            let b = brief(&v["context"]).ok()?;
            return Some(
                json!([{"op":"plan.create","args":{"operation":"project.create","target":"practice-root","proposed":{"root":"practice-root","draft":draft(&b),"brief":b}}}]),
            );
        }
        // A package install advances the project revision but preserves the
        // draft. Check that exact draft and prompt, then resume only an
        // unstarted job. Each new plan still binds to the current revision.
        if saved(s).is_none_or(|b| {
            [
                "goal",
                "cutoff",
                "expires",
                "mode",
                "input_digest",
                "release",
            ]
            .iter()
            .any(|k| b[*k] != v["context"][*k])
                || s["draft"] != team::api::resolve_draft(&draft(b)).unwrap_or_default()
                || s["team"]["inputs"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty())
        }) {
            let next = if s["draft"]["template"] == team::TEMPLATE {
                "team.inspect"
            } else {
                "project.open"
            };
            return Some(json!([{"op":next,"project":id,"args":{},"review":true}]));
        }
    }
    let b = saved(s)?;
    if b["release"] != digest(&example())
        || b["input_digest"] != digest(&log())
        || s["draft"] != team::api::resolve_draft(&draft(b)).ok()?
    {
        return None;
    }
    let recipe = example();
    let missing = recipe["downloads"]
        .as_array()?
        .iter()
        .find(|p| s["packages"]["bindings"][st(&p["name"])]["download"] != p["expect"]);
    let next = match op {
        "task.resolve" | "project.create" | "package.apply" => match missing {
            Some(p) => qualify(p),
            None => json!({"op":"team.plan","args":{}}),
        },
        "package.inspect"
            if missing
                .is_some_and(|p| qualify(p)["args"] == *a && p["expect"] == v["download"])
                && v["manifest"]["rights"]["access"] == "free"
                && v["findings"] == json!([]) =>
        {
            json!({"op":"package.test","args":{"source":a["source"],"expect":a["expect"],"target":"x86_64-unknown-linux-gnu"}})
        }
        "package.test"
            if v["status"] == "passed"
                && missing
                    .is_some_and(|p| p["expect"] == a["expect"] && p["source"] == a["source"]) =>
        {
            json!({"op":"package.preview","args":{"changes":[{"action":"install","source":a["source"],"expect":a["expect"],"name":missing?["name"],
                "approve":{"permissions":[{"action":"propose","resource":"node-outputs"},{"action":"read","resource":"node-inputs"}],"isolation":"sandboxed","authenticity":"own-code"}}]}})
        }
        "package.preview"
            if v["ok"] == true
                && missing.is_some_and(|p| {
                    a["changes"].as_array().is_some_and(|rows| rows.len() == 1)
                        && p["expect"] == a["changes"][0]["expect"]
                        && p["source"] == a["changes"][0]["source"]
                        && p["name"] == a["changes"][0]["name"]
                        && a["changes"][0]["action"] == "install"
                }) =>
        {
            json!({"op":"plan.create","args":{"operation":"package.apply","base":s["rev"],"target":s["revision"],"proposed":{"changes":a["changes"],"lock":v["lock"]}}})
        }
        "plan.create"
            if a["operation"] == "package.apply"
                && missing.is_some_and(|p| p["expect"] == v["diff"]["changes"][0]["expect"]) =>
        {
            json!({"op":"package.apply","args":v["diff"],"plan":v["plan"],"expected_rev":v["base"]})
        }
        "team.plan"
            if a.as_object().is_some_and(|a| a.is_empty())
                && missing.is_none()
                && s["team"]["inputs"].as_array().is_none_or(Vec::is_empty) =>
        {
            json!({"op":"team.run","args":{"inputs":log(),"plan":v["plan"]["plan_digest"],"mode":"replay","cutoff":b["cutoff"]}})
        }
        _ => return None,
    };
    let mut step = next;
    step["project"] = s["id"].clone();
    Some(json!([step]))
}
