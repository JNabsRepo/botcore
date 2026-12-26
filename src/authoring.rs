//! Closed, declarative policy for a synthetic local source. No expressions,
//! arbitrary handles or external effects. A revision may change comparison
//! or cadence, never the authority or subject of the existing evidence.
use super::*;

pub const TEMPLATE: &str = "watch/1";
const FIELDS: [&str; 5] = ["event", "source", "measure", "unit", "station"];
const OPS: [&str; 6] = ["eq", "gt", "gte", "lt", "lte", "between"];

pub fn discovery() -> Value {
    json!({
        "extensions":components::compatibility(),
        "draft":{"template":TEMPLATE,"project":"P","free_only":true,"source":{"poll_ms":1000},
            "watch":{"event":"WinterShow","source":"StageOffice","measure":"entries","unit":"count","station":"Hall"},
            "rule":{"op":"gte","target":12}},
        "scope":"One synthetic event, private owner-controlled inbox, UTC, local journal. Set project to the granted ID. Keep a single active worker per workspace.",
        "required":["template","watch","rule"],"watch_ids":FIELDS,"operators":OPS,
        "between":"Set target to the lower number and to to the higher one. Both count. No other operator takes to.",
        "integer":"Signed exact integer, absolute value no more than 9007199254740991.",
        "defaults":{"project":"P","poll_ms":1000,"free_only":true},
        "clock":"utc","publish_time":"published is Unix milliseconds. Omit received. Use the decision minute field as the UTC millisecond boundary.",
        "input_submit":{"source":"inbox","delivery":"arrival-1","record":{"schema":"bc.observation/1",
            "source":"StageOffice","source_record":"report-1","source_rev":"1","event":"WinterShow",
            "measure":"entries","unit":"count","station":"Hall","value":12,"status":"final","published":1,"provenance":"fictional"}},
        "correction":"Send a new final report with supersedes set to the exact unreplaced observation ID and correction_reason set to an ID. Same source, station, event, measure, unit, provenance. Publication cannot move backwards.",
        "sequence":["project.validate","plan.create","project.create","project.open","plan.create","run.start","input.submit","output.list","decision.explain"],
        "edit":["run.pause","project.open","project.validate","project.diff","plan.create","project.apply","plan.create","run.resume"],
        "recovery":"Inspect health.get. If interrupted use run.recover inspect, then repair for the same run. Check output.list before sending a new report.",
        "guide":"AUTHORING.md"
    })
}

pub fn integer(x: &Value) -> Option<i64> {
    x.as_i64().filter(|n| n.unsigned_abs() < 1 << 53)
}

pub fn resolve(a: &Value, poll: u64) -> R {
    let project = a.get("project").map_or("P", st);
    if !valid(project) || project.len() > 94 {
        return Err("INVALID_ID".into());
    }
    let watch = &a["watch"];
    if watch.as_object().is_none_or(|m| m.len() != FIELDS.len())
        || FIELDS.iter().any(|f| !valid(st(&watch[*f])))
    {
        return Err("INVALID_WATCH".into());
    }
    let rule = &a["rule"];
    let between = rule["op"] == "between";
    if rule
        .as_object()
        .is_none_or(|m| m.len() != if between { 3 } else { 2 })
        || !OPS.contains(&st(&rule["op"]))
    {
        return Err("INVALID_RULE".into());
    }
    let target = integer(&rule["target"]).ok_or("INVALID_TARGET")?;
    let mut kept = json!({"op":rule["op"],"target":target});
    if between {
        let to = integer(&rule["to"]).filter(|to| *to > target);
        kept["to"] = json!(to.ok_or("INVALID_TARGET")?);
    }
    Ok(
        json!({"template":TEMPLATE,"project":project,"free_only":true,"source":{"poll_ms":poll},
        "watch":watch,"rule":kept}),
    )
}

pub fn destination(w: &Value, actor: &str, args: &Value) -> R<(String, Value)> {
    let d = draft(&args["draft"])?;
    let team_id;
    let project = if d["template"] == crate::team::TEMPLATE {
        team_id = crate::team::api::project_id(&d);
        team_id.as_str()
    } else {
        d.get("project").map_or("P", st)
    };
    allowed(w, actor, "project.create", project)?;
    if args["root"] != "practice-root" || w["projects"].get(project).is_some() {
        return Err("BUSY".into());
    }
    Ok((project.to_owned(), d))
}

pub fn same_scope(old: &Value, next: &Value) -> bool {
    ["template", "project", "watch"]
        .iter()
        .all(|k| old[*k] == next[*k])
}
