use super::*;
const TASKS: &[&str] = &[
    "settle",
    "boundary",
    "hourly",
    "delay",
    "monitor",
    "history",
    "replay",
    "practice",
    "cpi",
    "release",
    "payout",
    "streak",
    "marks",
    "audit",
    "rule",
    "correction",
    "weather",
    "price",
    "cost",
    "markets",
    "build",
    "tested",
    "start",
    "glossary",
    "forecast",
    "kits",
    "whales",
    "stories",
    "sources",
    "search",
];
fn mode(m: &str) -> bool {
    matches!(m, "teach" | "together" | "check" | "challenge" | "delegate")
}
// The incumbent ordered path Core can read. A successor is read only when it
// declares this exact version in `compatible`. Discovery never becomes authority.
const PATH: &str = "ss.path/1";
const INCUMBENT: &str = "2026-12-15.3";
const REPLAY_ORDER: [&str; 4] = ["clock", "w-rule", "watch", "practice"];
fn accepted_path() -> String {
    let v = format!("{PATH}@{INCUMBENT}");
    debug_assert_eq!(v, crate::guides::PATH_ACCEPT);
    v
}
/// `YYYY-MM-DD.N`, compared by date then by issue number.
fn path_revision(r: &str) -> Option<(&str, u32)> {
    let (date, n) = r.split_once('.')?;
    let b = date.as_bytes();
    let ok = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        });
    let n = n
        .parse::<u32>()
        .ok()
        .filter(|_| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))?;
    ok.then_some((date, n))
}
enum Version {
    Current,
    Stale,
}
fn negotiate(r: &Value, task: &str, m: &str) -> Result<Version, String> {
    let schema = txt(&r["schema"]);
    // A product record, a lesson or any other document is not a path.
    if !schema.starts_with("ss.path/") || r.get("projection").is_some() {
        return Err("UNSUPPORTED_PATH".into());
    }
    let compatible = arr(&r["compatible"])
        .iter()
        .any(|v| *v == json!(accepted_path()));
    if schema != PATH && !compatible {
        return Err("PATH_VERSION_UNSUPPORTED".into());
    }
    if r["authority"] != "none" || r["task"] != task || r["mode"] != m {
        return Err("UNSUPPORTED_PATH".into());
    }
    let rev = txt(&r["path_revision"]);
    if rev == INCUMBENT || compatible {
        return Ok(Version::Current);
    }
    match (path_revision(rev), path_revision(INCUMBENT)) {
        (Some(a), Some(b)) if a < b => Ok(Version::Stale),
        (Some(_), _) => Err("PATH_VERSION_UNSUPPORTED".into()),
        _ => Err("UNSUPPORTED_PATH".into()),
    }
}
/// What an agent can do with a ready step. Only Core's own local requests are
/// offered. Text, titles and URLs from the path are never copied into a request.
fn executable(task: &str, id: &str, m: &str, revision: &Value) -> (&'static str, Value) {
    if task == "replay" && id == "practice" && m != "check" {
        return (
            "local",
            json!({"op":"tutor.open","args":{"context":"local","case":"festival","mode":m,"edition":"1","revision":revision}}),
        );
    }
    ("read", Value::Null)
}
// "Lost my receipt" can mean the arrival time of evidence or proof of a
// purchase. Ask which when unclear. A determined product gets its own
// recovery, an unknown one a neutral contact. No purchase is ever looked up
// here, and free-only discovery never opens a purchase recovery route.
fn words(what: &str) -> Vec<&str> {
    what.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}
fn recovery(what: &str, free: bool) -> Option<Value> {
    let w = words(what);
    if !w.contains(&"receipt")
        && !w.contains(&"receipts")
        && crate::guides::deadlines::intent(what, free) != Some("receipt")
    {
        return None;
    }
    let has = |list: &[&str]| list.iter().any(|k| w.contains(k));
    let product =
        if what.contains("weather bot lab") || what.contains("weather-bot-lab") || has(&["wbl"]) {
            Some("weather-bot-lab")
        } else if what.contains("test pack") || what.contains("replay-test-pack") {
            Some("replay-test-pack")
        } else {
            None
        };
    let purchase = has(&[
        "kit",
        "download",
        "purchase",
        "purchased",
        "bought",
        "buy",
        "order",
        "ordered",
        "paid",
        "payment",
        "invoice",
        "licence",
        "license",
        "refund",
    ]);
    let evidence = has(&[
        "cutoff", "timing", "report", "reports", "arrival", "arrived", "evidence", "received",
        "time", "times", "minute",
    ]);
    // A product can contain fictional reports. Its name alone does not
    // turn their receipt times into a purchase question.
    if evidence && !purchase {
        return None;
    }
    if !purchase || evidence {
        return Some(
            json!({"action":"clarify","choices":["evidence-receipt","purchase-receipt"],
            "question":"Do you mean evidence (the time a report reached your bot) or proof of a purchase?",
            "lookup":false,"execution":false,"free_only":free}),
        );
    }
    if free {
        return Some(
            json!({"action":"human-recovery","product":null,"choices":["/contact"],"lookup":false,"execution":false,"free_only":true,
            "reason":"Free-only discovery does not look up purchases. The owner can recover a purchase separately."}),
        );
    }
    let (choices, reason) = match product {
        Some("weather-bot-lab") => (
            json!(["/contact", "/kits/weather-bot-lab/recover#replace"]),
            "Use the product's own recovery or contact a person.",
        ),
        Some(_) => (
            json!(["/contact", "/kits/replay-test-pack/recover"]),
            "Use the product's own recovery or contact a person.",
        ),
        None => (
            json!(["/contact"]),
            "Which product was it? Each product has its own recovery. A person can help either way.",
        ),
    };
    Some(
        json!({"action":"human-recovery","product":product,"choices":choices,"lookup":false,"execution":false,"free_only":false,"reason":reason}),
    )
}
pub(super) fn resolve(s: &Value, a: &Value) -> R {
    let what = txt(&a["task"]).trim().to_ascii_lowercase();
    let free = s["draft"]["free_only"] == true
        || s["compat"]["context"]["free_only"] == true
        || a["budget"] == "free"
        || crate::guides::deadlines::strictly_free(a["goal"].as_str().unwrap_or(&what));
    if let Some(answer) = recovery(&what, free) {
        return Ok(answer);
    }
    if what == "weather" {
        return Ok(json!({"choices":["settle","monitor","replay","practice"]}));
    }
    let task = if matches!(
        crate::guides::deadlines::intent(&what, free),
        Some("deadlines" | "clarify")
    ) {
        "rule"
    } else if what.contains("cutoff") || what.contains("receipt") {
        "replay"
    } else if what.contains("contract") {
        "rule"
    } else if what.contains("exercise") {
        "practice"
    } else {
        what.as_str()
    };
    let m = a["mode"].as_str().unwrap_or("check");
    let depth = a["depth"].as_str().unwrap_or("quick");
    if !TASKS.contains(&task)
        || !mode(m)
        || !matches!(depth, "quick" | "detail")
        || !matches!(
            txt(&a["budget"]),
            "free" | "any" | "standard" | "normal" | "all"
        )
    {
        return Ok(
            json!({"choices":TASKS,"execution":false,"reason":"Choose a registered task, mode, depth and budget."}),
        );
    }
    if a["resources"].is_null() {
        let goal = a["goal"].as_str().unwrap_or(&what);
        match crate::guides::deadlines::intent(goal, free) {
            Some("deadlines") if task == "rule" => {
                let mut args = a.clone();
                args["goal"] = json!(a["goal"].as_str().unwrap_or(txt(&a["task"])));
                args["mode"] = json!(m);
                return crate::guides::deadlines::resolve(s, &args);
            }
            Some("clarify") => {
                return Ok(
                    json!({"choices":["rule","markets","cost"],"action":"clarify","question":if free {"Should I keep this free and compare rule changes only? I will not make purchases."} else {"Do you mean changes to the rules or differences in prices?"},"execution":false,"lookup":false,"free_only":free}),
                );
            }
            _ => {}
        }
    }
    if m == "challenge" {
        return Ok(
            json!({"choices":[task],"context":"local","mode":m,"question":"Which reports qualify at the chosen cutoff? Explain why."}),
        );
    }
    let return_url = if free {
        format!("/for-agents/task-{task}.md?depth=detail&budget=free")
    } else {
        format!("/for-agents#task-{task}")
    };
    let local = matches!(task, "rule" | "replay" | "practice");
    let resources = &a["resources"];
    let mut ready: Vec<(String, Value)> = vec![];
    let mut held: Vec<(String, &str)> = vec![];
    let mut missing = vec![];
    let mut withdrawn = 0u64;
    let mut lost = false;
    let mut stale = false;
    let mut negotiated = Value::Null;
    if !resources.is_null() {
        match negotiate(resources, task, m)? {
            Version::Stale => stale = true,
            Version::Current => {
                negotiated = json!(accepted_path());
                let mut ids = BTreeSet::new();
                for r in arr(&resources["steps"]) {
                    let id = txt(&r["id"]);
                    if !crate::valid(id) || !ids.insert(id) {
                        return Err("INVALID_PATH".into());
                    }
                    if r["withdrawn"] == true {
                        withdrawn += 1;
                        continue;
                    }
                    let state = match r.get("state").map(|v| txt(v)) {
                        None | Some("ready") => "ready",
                        Some("stale") => "stale",
                        Some("refused") => "refused",
                        Some(_) => return Err("INVALID_PATH".into()),
                    };
                    if state != "ready" {
                        held.push((id.to_owned(), state));
                        continue;
                    }
                    if !r["revision"].as_str().is_some_and(|s| !s.trim().is_empty())
                        && !r["revision"]
                            .as_u64()
                            .is_some_and(|v| (1..=9_007_199_254_740_991).contains(&v))
                    {
                        // Without a revision the resource cannot be pinned.
                        held.push((id.to_owned(), "missing"));
                        missing.push(json!(id));
                        continue;
                    }
                    ready.push((id.to_owned(), r["revision"].clone()));
                }
                for r in arr(&resources["missing"]) {
                    let id = txt(r);
                    if !crate::valid(id) || !ids.insert(id) {
                        return Err("INVALID_PATH".into());
                    }
                    held.push((id.to_owned(), "missing"));
                    missing.push(json!(id));
                }
                withdrawn += resources["withdrawn"].as_u64().unwrap_or(0);
                if task == "replay" {
                    let at = |id: &str| REPLAY_ORDER.iter().position(|k| *k == id);
                    if ready.iter().any(|(id, _)| at(id).is_none()) {
                        return Err("UNSUPPORTED_PATH".into());
                    }
                    ready.sort_by_key(|(id, _)| at(id));
                    held.sort_by_key(|(id, _)| at(id).unwrap_or(usize::MAX));
                    if ready.len() < REPLAY_ORDER.len() {
                        lost = true
                    }
                }
                if resources["depth"] != "detail" || resources["status"] != "matched" {
                    lost = true
                }
            }
        }
    }
    let status = if stale {
        "stale"
    } else if ready.is_empty() {
        "unavailable"
    } else if lost || !held.is_empty() || withdrawn > 0 {
        "partial"
    } else {
        "matched"
    };
    let shown = if depth == "quick" { 1 } else { 4 };
    let more = ready.len().saturating_sub(shown);
    let steps: Vec<Value> = ready
        .iter()
        .take(shown)
        .enumerate()
        .map(|(i, (id, revision))| {
            let (kind, request) = executable(task, id, m, &s["revision"]);
            let mut step =
                json!({"id":id,"revision":revision,"order":i+1,"state":"ready","kind":kind});
            if !request.is_null() {
                step["request"] = request;
            }
            step
        })
        .collect();
    let held: Vec<Value> = held
        .iter()
        .map(|(id, st)| json!({"id":id,"state":st}))
        .collect();
    let mut context = json!({"schema":"bc.task-context/1","path_revision":INCUMBENT,"task":task,"mode":m,"depth":depth,"free_only":free,"source":digest(resources),"steps":steps,"missing":missing,"revision":s["revision"],"case_digest":digest(&s["compat"]["selected"]),"return_url":return_url});
    if !resources.is_null() {
        context["negotiated"] = negotiated;
        context["held"] = json!(held);
        context["withdrawn"] = json!(withdrawn);
        if more > 0 {
            context["more"] = json!(more);
        }
        if stale {
            context["refetch"] = json!(true);
            context["received_revision"] = resources["path_revision"].clone();
        }
    }
    if task == "build" && resources.is_null() {
        // This path is supplied by the host, independent of a site path.
        // Reconstruct it here on task.export as well as on task.resolve.
        context["origin"] = json!("local");
        context["steps"] = json!([{"id":"team-plan","revision":"team/1","order":1,
            "state":"ready","kind":"local","request":{"op":"team.plan","args":{}}}]);
        return Ok(
            json!({"choices":[task],"context":context,"status":"matched",
            "fallback":"Free local team","execution":false,"freshness":"unverified",
            "reason":"Preview a fictional station team without a site path. Inspect the nodes, then review the creation plan before saving anything."}),
        );
    }
    Ok(
        json!({"choices":[task],"context":context,"status":status,"fallback":if local{"Independent offline exercise"}else{"Reading only"},"execution":false,"freshness":"unverified"}),
    )
}
pub(super) fn export(s: &mut Value, a: &Value, root: &Path) -> R {
    let c = &a["context"];
    if c["revision"] != s["revision"] || c["case_digest"] != digest(&s["compat"]["selected"]) {
        return Err("STALE_REV".into());
    }
    // The same path body must be supplied again to keep its steps. The
    // sidecar never trusts steps from the caller's copy of the context.
    let mut again = json!({"task":c["task"],"mode":c["mode"],"depth":c["depth"],"budget":if c["free_only"]==true{"free"}else{"any"}});
    let with_path = a.get("resources").is_some_and(|r| !r.is_null());
    if with_path {
        if digest(&a["resources"]) != txt(&c["source"]) {
            return Err("STALE_PATH".into());
        }
        again["resources"] = a["resources"].clone();
    }
    let reviewed = resolve(s, &again)?;
    let context = &reviewed["context"];
    if context["schema"] != "bc.task-context/1"
        || c["return_url"] != context["return_url"]
        || c["free_only"] != context["free_only"]
        || with_path && c["steps"] != context["steps"]
    {
        return Err("FORBIDDEN".into());
    }
    let projection = json!({"task":context["task"],"url":context["return_url"]});
    let d = txt(&a["dest"]);
    let index = wire::publish(
        root,
        d,
        &[
            ("task.json", projection.to_string().into_bytes()),
            ("local.json", context.to_string().into_bytes()),
        ],
    )?;
    s["compat"]["context"] = context.clone();
    Ok(
        json!({"projection":projection,"sidecar":context,"manifest":index,"losses":if with_path || context["origin"]=="local"{json!(["mode and depth remain local","revalidate resource references offline"])}else{json!(["mode and depth remain local","revalidate resource references offline","ordered steps need the original path body"])}}),
    )
}
fn view(session: &str, record: &Value) -> Value {
    let mut problem = record["case"].clone();
    let cutoff = problem["cutoff"].as_u64();
    if let Some(reports) = problem["reports"].as_array_mut() {
        reports.retain(|r| r["received"].as_u64() <= cutoff)
    }
    json!({"session":session,"step":record["step"],"mode":record["mode"],"allowed":record["allowed"],"question":"Which reports qualify, what follows, and what would change the answer?","problem":problem})
}
pub(super) fn open(s: &mut Value, a: &Value) -> R {
    let m = txt(&a["mode"]);
    if !mode(m)
        || !matches!(
            txt(&a["edition"]),
            "1" | "1.0.0-rc.4" | "edition 1 revision 4"
        )
    {
        return Err("UNSUPPORTED_EDITION".into());
    }
    if s["revision"] != a["revision"] {
        return Err("STALE_REV".into());
    }
    let mut c = choose(s, &a["case"])?;
    let trusted = a["case"].is_string() && native_case(s, &c);
    prefix(&mut c);
    if replay::corrected(&c) {
        if !trusted {
            return Err("NATIVE_CORRECTION".into());
        }
        replay::scenario(&c)?;
    } else {
        replay::checked(&c)?;
    }
    let actor = txt(&s["actor"]).to_owned();
    let id = format!("lesson-{}", &digest(&json!([actor, a, s["seq"]]))[..24]);
    let key = digest(&json!([actor, a, c]));
    if let Some(previous) = s["compat"]["rejoin"][&key].as_str() {
        let record = &s["compat"]["sessions"][previous];
        if record["closed"] != true {
            return Ok(view(previous, record));
        }
    }
    let actions = match m {
        "delegate" => json!(["run", "end"]),
        "check" => json!(["check", "end"]),
        "together" => json!(["propose", "end"]),
        _ => json!(["attempt", "end"]),
    };
    let record = json!({"actor":actor,"mode":m,"revision":s["revision"],"case":c,"initial":c,"step":"step-1","allowed":actions,"attempts":[],"assisted":false,"context":a["context"],"closed":false});
    s["compat"]["sessions"][&id] = record.clone();
    s["compat"]["rejoin"][&key] = json!(id);
    if m == "challenge" {
        s["compat"]["blind"][&actor] = json!(true);
        s["compat"]["active"][&actor] = json!(id);
    }
    Ok(view(&id, &record))
}
pub(super) fn step(s: &mut Value, a: &Value) -> R {
    let actor = txt(&s["actor"]).to_owned();
    let session = txt(&a["session"]);
    if s["compat"]["blind"][&actor] == true && s["compat"]["active"][&actor] != session {
        return Err("FORBIDDEN".into());
    }
    let revision = s["revision"].clone();
    let r = &mut s["compat"]["sessions"][session];
    if r["actor"] != actor || r["closed"] != false {
        return Err("FORBIDDEN".into());
    }
    let act = txt(&a["action"]);
    if r["step"] != a["step"] || r["revision"] != revision && act != "end" {
        return Err("STALE_REV".into());
    }
    if !arr(&r["allowed"]).contains(&a["action"]) {
        return Err("FORBIDDEN".into());
    }
    let answer = txt(&a["answer"]).trim();
    let challenge = r["mode"] == "challenge";
    let mut feedback = json!("Attempt recorded.");
    let mut actions = json!(["end"]);
    match act {
        "attempt" | "check" => {
            let verdict = answer.split_whitespace().next().unwrap_or("");
            if !matches!(verdict, "WAIT" | "YES" | "NO" | "REVIEW")
                || challenge && answer.split_whitespace().count() < 2
            {
                return Err("PREDICTION_AND_REASON_REQUIRED".into());
            }
            if act == "check" {
                let observed = replay::scenario(&r["case"])?;
                feedback = json!({"provisional":true,"agrees":observed["result"]["verdict"]==verdict,"observation":observed})
            } else {
                actions = if challenge {
                    json!(["reveal", "end"])
                } else {
                    json!(["attempt", "hint", "reveal", "end"])
                }
            }
        }
        "hint" => {
            feedback = json!(if r["assisted"] == true {
                "Match source, event, measure and final status."
            } else {
                "Use receipt time at the cutoff."
            });
            r["assisted"] = json!(true);
            actions = json!(["attempt", "reveal", "end"]);
        }
        "reveal" | "run" => {
            feedback = replay::scenario(&r["case"])?;
            actions = json!(["transfer", "end"])
        }
        "propose" | "transfer" => {
            let mut copy = r["case"].clone();
            let reports = copy["reports"].as_array_mut().ok_or("MISSING")?;
            let report = reports.last_mut().ok_or("MISSING")?;
            let val = if act == "propose" {
                answer.parse::<u32>().map_err(|_| "INVALID_RECEIPT")?
            } else {
                u32::try_from(report["received"].as_u64().unwrap())
                    .unwrap()
                    .checked_add(1)
                    .ok_or("INVALID_RANGE")?
            };
            report["received"] = json!(val);
            if act == "propose" {
                feedback = replay::comparison(&r["case"], &copy, false)?;
                actions = json!(["undo", "check", "end"])
            } else {
                feedback = json!("Predict again on the edited copy.");
                actions = json!(["attempt", "end"])
            }
            r["case"] = copy;
        }
        "undo" => {
            r["case"] = r["initial"].clone();
            feedback = json!("Initial copy restored.");
            actions = json!(["propose", "end"])
        }
        "end" => {
            r["closed"] = json!(true);
            feedback = json!("Session closed.");
            actions = json!([])
        }
        _ => return Err("UNKNOWN_ACTION".into()),
    }
    let attempt = json!({"step":a["step"],"action":act,"answer":answer,"assisted":r["assisted"]});
    r["attempts"]
        .as_array_mut()
        .ok_or("INTEGRITY")?
        .push(attempt);
    r["step"] = json!(format!("step-{}", arr(&r["attempts"]).len() + 1));
    r["allowed"] = actions;
    let mut v = view(session, r);
    v["feedback"] = feedback;
    if act == "end" && challenge {
        s["compat"]["blind"][&actor] = json!(false)
    }
    Ok(v)
}
