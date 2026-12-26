//! Reconstruct a dated, bounded note from authorised public reads. No dynamic
//! values enter the two static instruction files. Never parse notes as requests.
use super::*;
const LOCAL: [(&str, &str); 2] = [
    ("START-HERE.md", include_str!("../../guides/START-HERE.md")),
    ("AGENTS.md", include_str!("../../guides/AGENTS.md")),
];
const NOTE: &str = "BOT-HANDOFF.md";

fn id(v: &Value) -> &str {
    v.as_str().filter(|s| valid(s)).unwrap_or("unknown")
}
fn count(v: &Value) -> String {
    v.as_u64()
        .map_or_else(|| "unknown".into(), |n| n.to_string())
}
fn references(values: &Value) -> String {
    let Some(rows) = values.as_array() else {
        return "unknown".into();
    };
    let head = rows.iter().take(4).map(id).collect::<Vec<_>>().join(", ");
    match rows.len() {
        0 => "none".into(),
        1..=4 => head,
        n => format!("{head} and {} more", n - 4),
    }
}
fn reversal(decision: &Value) -> &'static str {
    match st(&decision["verdict"]) {
        "WAIT" => "A matching final could supply the missing evidence.",
        "REVIEW" => "Resolve the disagreement with an eligible, explicit replacement.",
        "YES" | "NO" => {
            "Conflicting final reports call for a person to review them. A verified correction can change the answer."
        }
        _ => "Check for an acknowledged result first.",
    }
}

fn render(open: &Value, h: &Value, d: &Value) -> R<String> {
    let draft = &open["effective"];
    if draft["template"] != authoring::TEMPLATE {
        return Err("UNSUPPORTED_DRAFT".into());
    }
    let work = &h["work"];
    let rule = watch::rule_text(draft)?;
    let safe = if h["state"] == "Interrupted" {
        "Inspect the existing run before any authorised repair."
    } else if open["drift"] != json!([]) {
        "Review the working file separately. It differs from the active definition."
    } else if h["state"] == "Stopped" || h["state"] == "Paused" {
        "Keep the recorded intent. Check outstanding work before changing it."
    } else {
        "Verify the active rule version and current generation, inspect the journal and check for unresolved deliveries."
    };
    let exclusions = d["excluded"].as_object().map_or_else(
        || "unknown".into(),
        |m| {
            if m.is_empty() {
                return "none".into();
            }
            let list = m
                .iter()
                .take(4)
                .map(|(k, v)| {
                    format!(
                        "{} ({})",
                        if valid(k) { k.as_str() } else { "unknown" },
                        id(v)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            match m.len() {
                0..=4 => list,
                n => format!("{list} and {} more", n - 4),
            }
        },
    );
    let compact = d.get("_prefix").is_some() || d.get("_basis").is_some();
    let answer = if d.is_null() {
        "No acknowledged decision at the recorded check.".to_string()
    } else if compact {
        let prior = watch::rule_text(&d["criterion"])?;
        format!(
            "**{}** under rule version {}.\n\n{prior}\n\nReason — \x60{}\x60\n\n{}",
            id(&d["verdict"]),
            id(&d["revision"]),
            id(&d["reason"]),
            reversal(d)
        )
    } else {
        let prior = watch::rule_text(&d["criterion"])?;
        let first = d["values"]
            .as_array()
            .and_then(|a| a.first())
            .filter(|n| authoring::integer(n).is_some())
            .map_or_else(
                || "unknown".into(),
                |n| {
                    decimal::text(&decimal::said(
                        n,
                        &decimal::unit_of(&d["criterion"]["watch"]),
                    ))
                },
            );
        format!(
            "**{}** under rule version {}.\n\n{prior}\n\nReason — \x60{}\x60\n\nFirst value that counted — \x60{first}\x60\n\n{}",
            id(&d["verdict"]),
            id(&d["revision"]),
            id(&d["reason"]),
            reversal(d)
        )
    };
    let span = &d["evidence_window"];
    let evidence = if compact {
        "This is the acknowledged journal result. To recount its evidence, call decision.explain with this decision ID and view.detail set to summary or page.".to_owned()
    } else if d.is_null() {
        String::new()
    } else if span["detail"] == "summary" {
        format!(
            "| Sample of report references | Reports |
| --- | --- |
| Counted | \x60{}\x60 |
| Set aside | \x60{}\x60 |

The full decision includes {} and excludes {}. Use \x60decision.explain\x60 to read all pages.",
            references(&d["used"]),
            exclusions,
            match count(&span["used_total"]).as_str() {
                "1" => "1 observation".to_owned(),
                n => format!("{n} observations"),
            },
            count(&span["excluded_total"])
        )
    } else {
        "Check the full record with decision.explain.".into()
    };
    let anchor = if d.is_null() {
        String::new()
    } else {
        format!(
            "Decision \x60{}\x60 covers evidence through Unix millisecond {}, sequence {}.\n\n{evidence}",
            id(&d["id"]),
            count(&d["minute"]),
            count(&d["seq"])
        )
    };
    let stamp = st(&h["sampled"]);
    if !registry::valid_time(stamp) {
        return Err("INVALID_CLOCK".into());
    }
    Ok(format!("# Your bot’s last answer

Checked at {stamp} with Bot Core {}. This is a snapshot. Check the bot for changes before relying on it.

## The rule in use

{rule}

| Your bot | At the last check |
| --- | --- |
| Name and active rule version | \x60{}\x60 · \x60{}\x60 |
| Changes still in draft | {} |
| Clock and record | UTC · private local journal |
| Should be · Last seen | {} · {} |

Draft changes don’t affect the active rule.

## Last confirmed answer

{answer}

## Details for an assistant

Check the bot itself before using this record. This note gives nobody permission to act.

- Run and generation — \x60{}\x60 · {}
- Checkpoint — \x60{}\x60
- Source backlog · undecided — {} · {}
- Outgoing messages, in order — pending {} · queued {} · unknown {} · held {}

{anchor}

Before resuming, check \x60access.inspect\x60, \x60project.open\x60, \x60health.get\x60 and \x60output.list\x60. {safe} This record grants no authority to make changes or send anything.
",crate::version(),id(&open["project"]),id(&open["revision"]),references(&open["drift"]),id(&h["desired"]),id(&h["state"]),id(&h["run"]),count(&h["generation"]),id(&h["checkpoint"]),count(&work["source_backlog"]),count(&work["undecided"]),count(&h["pending_effects"]),count(&work["queued"]),count(&work["unknown"]),count(&work["held"])))
}

// Same ordering and cut as output.list(state=acknowledged). A rotation
// only seals fully acknowledged effects. Therefore a hit in the live
// suffix wins over every sealed page, and a miss needs at most one page.
fn last_in(part: &Value, high: u64) -> R<Option<(Value, Value)>> {
    let found = part["effects"]
        .as_object()
        .ok_or("INTEGRITY")?
        .iter()
        .filter(|(_, e)| {
            e["state"] == "acknowledged"
                && num(&e["seq"]) <= high
                && e["ack_seq"].as_u64().is_some_and(|n| n <= high)
        })
        .max_by_key(|(key, e)| (num(&e["seq"]), *key));
    let Some((key, e)) = found else {
        return Ok(None);
    };
    let d = checked(part, key, e)?;
    // The journal authenticates the recorded verdict, not an independent
    // recount. A compact decision may reference an entire month. Do not
    // expand that evidence until the caller requests decision.explain.
    let compact = d.get("_prefix").is_some() || d.get("_basis").is_some();
    let summary = json!({
        "decision":d["id"], "revision":d["revision"], "run":d["run"],
        "minute":d["minute"], "verdict":d["verdict"], "reason":d["reason"],
        "effect":key, "seq":e["seq"], "ack_seq":e["ack_seq"],
        "payload_digest":e["payload_digest"],
        "detail":if compact {"recorded"} else {"inline"}
    });
    Ok(Some((summary, d.clone())))
}

/// The decision an acknowledged effect delivered, after the same checks the
/// journal makes: matching key, id, sequence and payload digest.
fn checked<'a>(part: &'a Value, key: &str, e: &Value) -> R<&'a Value> {
    let d = &part["decisions"][st(&e["decision"])];
    if !valid(key)
        || e["key"] != *key
        || !valid(st(&e["decision"]))
        || d["id"] != e["decision"]
        || d["seq"] != e["seq"]
        || num(&e["ack_seq"]) < num(&e["seq"])
        || digest(d) != e["payload_digest"]
    {
        return Err("INTEGRITY".into());
    }
    Ok(d)
}

/// Every acknowledged decision still in the live record, oldest first, with
/// the checks above. Sealed history pages are not read here; the count of
/// sealed effects says how many older answers exist.
pub(crate) fn acknowledged(part: &Value) -> R<(Vec<Value>, u64)> {
    let high = num(&part["seq"]);
    let mut rows = part["effects"]
        .as_object()
        .map(|m| m.iter().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, e)| {
            e["state"] == "acknowledged"
                && num(&e["seq"]) <= high
                && e["ack_seq"].as_u64().is_some_and(|n| n <= high)
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|(key, e)| (num(&e["seq"]), key.to_string()));
    let mut out = vec![];
    for (key, e) in rows {
        out.push(checked(part, key, e)?.clone());
    }
    let sealed = history::pages(part)
        .iter()
        .filter_map(|p| p["counts"]["effects"].as_u64())
        .sum();
    Ok((out, sealed))
}

fn latest(root: &Path, s: &Value) -> R<(Value, Value, u8)> {
    let high = num(&s["seq"]);
    if let Some((summary, d)) = last_in(s, high)? {
        return Ok((summary, d, 0));
    }
    for desc in history::pages(s).iter().rev() {
        if desc["counts"]["effects"].as_u64().ok_or("INTEGRITY")? == 0 {
            continue;
        }
        let through = desc["through"]
            .as_u64()
            .filter(|n| *n <= high)
            .ok_or("INTEGRITY")?;
        let part = history::read_page(root, desc)?;
        let (summary, d) = last_in(&part, through)?.ok_or("INTEGRITY")?;
        return Ok((summary, d, 1));
    }
    Ok((Value::Null, Value::Null, 0))
}

/// Keep the exact effective definition, but make run details explicit reads.
/// Neither the note nor its companion JSON contains raw reports, package
/// permissions, credentials, local paths or an inferred answer.
fn team_view(s: &Value, open: &Value, checked: &str) -> R<(Value, String)> {
    let project = id(&open["project"]);
    let revision = id(&open["revision"]);
    let draft = &open["effective"];
    let nodes = draft["team"]["nodes"].as_array().ok_or("INTEGRITY")?;
    let t = &s["team"];
    let runs = t["runs"]
        .as_object()
        .into_iter()
        .flat_map(|runs| runs.values());
    let number = |row: &&Value| {
        st(&row["run"])
            .strip_prefix("tr-")
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let latest = runs.clone().max_by_key(number);
    let complete = runs
        .filter(|r| {
            r["status"] == "complete"
                && r["hypothetical"] != true
                && r["mode"] != "shadow"
                && r["of"].is_null()
        })
        .max_by_key(number);
    let summary = |run: &Value| {
        json!({
            "run":run["run"],"revision":run["revision"],"mode":run["mode"],
            "status":run["status"],"hypothetical":run["hypothetical"],"of":run["of"],
            "cutoff":run["cutoff"],"logical_at":run["logical_at"],
            "outputs_digest":run["outputs_digest"],"plan_digest":run["plan_digest"],
            "inputs_digest":run["inputs_digest"],"team_digest":run["team_digest"]
        })
    };
    let mut last = latest.map_or(Value::Null, summary);
    let confirmed = complete.map_or(Value::Null, summary);
    let mut next = json!([{"op":"team.inspect","project":project,"args":{}}]);
    let recent = if let Some(run) = latest {
        let mut receipts = vec![];
        for d in run["receipts"].as_array().ok_or("INTEGRITY")? {
            let receipt = &t["receipts"][st(d)];
            if receipt["digest"] != *d || !receipt["content_digest"].is_string() {
                return Err("INTEGRITY".into());
            }
            receipts.push(json!({"node":receipt["node"],"digest":d,"content_digest":receipt["content_digest"]}));
        }
        let receipt_count = receipts.len();
        last["receipts"] = json!(receipts);
        last["missing_count"] = json!(run["missing"].as_array().map_or(0, Vec::len));
        last["later_count"] = json!(run["later"].as_array().map_or(0, Vec::len));
        next = json!([{"op":"team.inspect","project":project,"args":{"run":run["run"]}},
                      {"op":"team.inspect","project":project,"args":{"run":run["run"],"part":"receipts"}}]);
        format!(
            "Latest run `{}` on `{}` ({}, {}). {receipt_count} receipts. {} missing outputs. {} later inputs.{}",
            id(&run["run"]),
            id(&run["revision"]),
            id(&run["mode"]),
            id(&run["status"]),
            count(&last["missing_count"]),
            count(&last["later_count"]),
            if run["hypothetical"] == true || run["mode"] == "shadow" || !run["of"].is_null() {
                " This is a test or reproduction."
            } else {
                ""
            }
        )
    } else {
        "No run has been recorded.".into()
    };
    let stable = if let Some(run) = complete {
        format!(
            "Last complete result `{}` on `{}`. {}",
            id(&run["run"]),
            id(&run["revision"]),
            if run["revision"] == revision {
                "Inspect its evidence before relying on it."
            } else {
                "The active revision has changed since this result."
            }
        )
    } else {
        "No complete result outside tests or reproductions.".into()
    };
    let budget = if draft["free_only"] == true {
        "Free only."
    } else {
        "Verify user permissions locally."
    };
    let note = format!(
        "# Your private bot team\n\nChecked {checked} with Bot Core {}. This record grants no access.\n\nProject `{project}`, active revision `{revision}`, {} nodes. {budget} Working draft differences: {}.\n\n{recent}\n\n{stable}\n\nRead TEAM.json for the exact active draft and the next read-only requests. Check team.inspect for evidence, unavailable inputs and effects. Review a shadow run before applying changes. Transferring a project requires a separate verified export.\n",
        crate::version(),
        nodes.len(),
        references(&open["drift"])
    );
    Ok((
        json!({"schema":"bc.team-handoff/1","project":project,"revision":revision,"draft":draft,
        "latest":last,"last_complete":confirmed,"next":next}),
        note,
    ))
}

pub(crate) fn read_view(root: &Path, w: &Value, actor: &str, q: &Value, open: &Value) -> R {
    let project = st(&q["project"]);
    let s = &w["projects"][project];
    let team = open["effective"]["template"] == crate::team::TEMPLATE;
    let practice = open["effective"]["template"] == "two-events/1";
    let reads: &[&str] = match st(&open["effective"]["template"]) {
        crate::team::TEMPLATE => &[
            "access.inspect",
            "project.open",
            "health.get",
            "team.inspect",
        ],
        authoring::TEMPLATE | "two-events/1" => READ,
        _ => return Err("UNSUPPORTED_DRAFT".into()),
    };
    let authorize = || -> R<()> {
        for op in reads
            .iter()
            .copied()
            .chain(practice.then_some("record.get"))
        {
            allowed(w, actor, op, project)?;
            data::allowed(root, s, op)?;
        }
        if q["deadline"].as_str().is_some_and(|t| t < now().as_str()) {
            return Err("DEADLINE".into());
        }
        Ok(())
    };
    authorize()?;
    let work = control::work::report(root, w, s, actor);
    let h = json!({
        "state":s["state"], "desired":s["desired"], "run":s["run"],
        "generation":s["generation"], "checkpoint":s["checkpoint"], "head":s["head"],
        "sampled":now(), "pending_effects":work["pending_effects"], "work":work
    });
    let (last, decision, pages) = latest(root, s)?;
    let mut files = json!({});
    for (name, body) in LOCAL {
        files[name] = json!(body)
    }
    let mut team_note = None;
    let replay = if team {
        let (view, note) = team_view(s, open, st(&h["sampled"]))?;
        files[NOTE] = json!(note);
        team_note = Some(view);
        None
    } else if practice {
        let view = super::replay::handoff(s, open, &h, actor)?;
        files[NOTE] = json!(view["note"].as_str().ok_or("INTEGRITY")?);
        Some(view)
    } else {
        let d = if last["detail"] == "inline" {
            history::narrow(decision, &json!({"detail":"summary"}))?
        } else {
            decision
        };
        files[NOTE] = json!(render(open, &h, &d)?);
        None
    };
    let can_save = actor == "owner"
        || w["grants"][actor]["operations"]
            .as_array()
            .is_some_and(|ops| {
                ops.iter()
                    .any(|v| v == "project.create" || v == "project.apply")
            });
    let mut out = json!({
        "schema":VERSION, "files":files, "client_save_allowed":can_save,
        "sampled":h["sampled"], "project":project, "drift":open["drift"],
        "state":h["state"], "checkpoint":h["checkpoint"],
        "snapshot":{"head":s["head"],"high_water":s["seq"],"generation":s["generation"],
            "revision":open["revision"],"latest":last,"archive_pages_read":pages}
    });
    if let Some(v) = replay {
        out["replay"] = v;
    }
    if let Some(v) = team_note {
        out["team"] = v;
    }
    if let Some(context) = open.get("task_context") {
        out["task_context"] = context.clone();
    }
    // Workspace state is immutable throughout the call. The working draft,
    // rights files and the grant's remaining lifetime may change externally.
    let path = root.join("projects").join(project).join("working.json");
    if hash(&read(&path, 262144)?) != open["working"][0]["digest"] {
        return Err("STALE_REV".into());
    }
    authorize()?;
    Ok(out)
}

pub fn preview_notes(core: &Core, id: &str) -> R {
    let op = "project.open";
    let r=core.call(op,json!({"api":1,"op":op,"request_id":uid(),"project":id,"args":{"revision":{"view":CURRENT}}}));
    if r["status"] != "ok" {
        return Err(format!(
            "{} while reading scoped project notes. Verify access and current state before continuing.",
            st(&r["error"]["code"])
        ));
    }
    Ok(r["result"]["guides"].clone())
}

// Save the same checked data shown to the user. The only dynamic filename
// is a constant, and a modified copy is never read as an instruction.
fn note_files(view: &Value) -> R<Vec<(&'static str, String)>> {
    let mut files = vec![];
    for name in [LOCAL[0].0, LOCAL[1].0, NOTE] {
        files.push((
            name,
            view["files"][name].as_str().ok_or("INTEGRITY")?.to_owned(),
        ));
    }
    if let Some(team) = view.get("team") {
        files.push(("TEAM.json", team.to_string()));
    }
    Ok(files)
}

/// Caller-selected private client output only. Always read the server again,
/// never accept a supplied note or arbitrary filenames from another client.
pub fn save_notes(core: &Core, id: &str, dest: &Path) -> R {
    let preview = preview_notes(core, id)?;
    if preview["client_save_allowed"] != true {
        return Err("FORBIDDEN. A read-only grant can preview but cannot save notes.".into());
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dest).map_err(|_|"Choose a new notes folder under an existing private parent. No files were overwritten.")?;
    let files = note_files(&preview)?;
    for (name, contents) in &files {
        let bytes = contents.as_bytes();
        let mut file = File::create_new(dest.join(name)).map_err(ioerr)?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(ioerr)?;
    }
    platform::sync_dir(dest).map_err(ioerr)?;
    Ok(
        json!({"saved":true,"project":id,"sampled":preview["sampled"],"files":files.iter().map(|(name,_)|name).collect::<Vec<_>>()}),
    )
}

pub fn check_notes(core: &Core, id: &str, dir: &Path) -> R {
    let view = preview_notes(core, id)?;
    let mut changed = Vec::new();
    for (name, expected) in note_files(&view)? {
        let p = dir.join(name);
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir())
            || !p.symlink_metadata().is_ok_and(|m| {
                m.is_file()
                    && m.len()
                        <= if name == "TEAM.json" {
                            registry::LIMIT as u64
                        } else {
                            65536
                        }
            })
        {
            changed.push(name);
            continue;
        }
        let mut bytes = fs::read_to_string(p).unwrap_or_default();
        if name == NOTE
            && let Some(date) = bytes
                .lines()
                .nth(2)
                // Replay notes open "Read-only copy checked T" (a practice
                // note "Read-only snapshot at T"); watch and team notes
                // open "Checked T with …" or "Checked at T with …".
                .and_then(|l| {
                    l.strip_prefix("Read-only copy checked ")
                        .or_else(|| l.strip_prefix("Read-only snapshot at "))
                        .map(|l| l.split_once(" · ").unwrap_or((l, "")))
                        .or_else(|| {
                            let l = l.strip_prefix("Checked ")?;
                            l.strip_prefix("at ").unwrap_or(l).split_once(" with ")
                        })
                })
                .map(|(stamp, _)| stamp.to_string())
            && registry::valid_time(&date)
        {
            bytes = bytes.replacen(&date, st(&view["sampled"]), 1)
        }
        if expected != bytes {
            changed.push(name)
        }
    }
    Ok(
        json!({"project":id,"content_matches_except_time":changed.is_empty(),"missing_changed_or_stale":changed,"current":view}),
    )
}

#[test]
fn current_cut_follows_acknowledgements_across_rotation_and_detects_damage() {
    let (root, mut s) = history::checks::fixture();
    let (first, d, count) = latest(&root, &s).unwrap();
    assert_eq!(count, 0);
    assert_eq!(first["decision"], "d-342");
    assert_eq!(first["detail"], "recorded");
    assert_eq!(first["payload_digest"], digest(&d));
    assert!(history::rotate(&root, &mut s).unwrap());
    let (sealed, _, count) = latest(&root, &s).unwrap();
    assert_eq!(count, 1);
    assert_eq!(first, sealed);
    // There is a newer decision, but it has not been delivered.
    s["seq"] = json!(num(&s["seq"]) + 1);
    domain::decide(&mut s, 343).unwrap();
    assert_eq!(latest(&root, &s).unwrap().0, first);
    let key = s["effects"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    let next = num(&s["seq"]) + 1;
    s["effects"][&key]["state"] = json!("acknowledged");
    s["effects"][&key]["ack_seq"] = json!(next);
    // An acknowledgement beyond this cut still counts as pending.
    assert_eq!(latest(&root, &s).unwrap().0, first);
    s["seq"] = json!(next);
    let (tail, _, count) = latest(&root, &s).unwrap();
    assert_eq!(tail["decision"], "d-343");
    assert_eq!(count, 0);
    s["decisions"]["d-343"]["verdict"] = json!("unknown");
    assert_eq!(latest(&root, &s).unwrap_err(), "INTEGRITY");
    s["effects"] = json!({});
    let path = root.join("history").join(st(&s["_history"][0]["digest"]));
    fs::write(path, b"damaged").unwrap();
    assert_eq!(latest(&root, &s).unwrap_err(), "INTEGRITY");
    fs::remove_dir_all(root).unwrap();
}
