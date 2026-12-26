//! Same-root cutover, under the existing exclusive writer lock. Retirement
//! and the new local grant are separate owner-planned redb commits. The only
//! state between them has neither project authorized to start.
use super::*;
const HELD: &str = "SUCCESSION_HELD";

fn verify_local(root: &Path, s: &Value) -> R<()> {
    need(
        s["state"] == "Stopped"
            && s["desired"] == "Stopped"
            && s["storage"]["active"].as_str().unwrap_or("local") == "local"
            && s["storage"]["profile"].as_str().unwrap_or("local") == "local"
            && s["pending"] == json!({})
            && n(&s["source_backlog"]) == 0
            && s["holds"] == json!([])
            && s["checkpoint"].is_string()
            && !s["components"]["active"].is_object()
            && s["feed"]["gap"].is_null()
            && s["dead"].as_object().is_some_and(|m| m.is_empty())
            && s["effects"].as_object().is_some_and(|effects| {
                effects.values().all(|e| {
                    e["sink"] == "journal"
                        && e["state"] == "acknowledged"
                        && e["ack_seq"].is_u64()
                        && e["acknowledged_at"].is_string()
                })
            }),
        HELD,
    )?;
    may_transfer(root, origin(s)?)?;
    rights_ok(s, true)
}
fn clean_target(dir: &Path) -> R<()> {
    for name in ["inbox", "journal"] {
        let path = dir.join(name);
        regular(&path)?;
        need(fs::read_dir(path).map_err(|_| IO)?.next().is_none(), HELD)?;
    }
    Ok(())
}
fn check_files(root: &Path, old: &Value, next: &Value, b: &Bundle) -> R<()> {
    let dir = |p: &Value| -> R<PathBuf> { Ok(root.join("projects").join(id(&p["id"])?)) };
    let from = dir(old)?;
    let to = dir(next)?;
    clean_target(&to)?;
    for p in [&from, &to] {
        need(read(&p.join("working.json"), MB)? == b.working, "DRIFT")?;
    }
    // An empty queue alone does not establish that every sealed input has
    // been seen, or that an effect still has a matching local receipt.
    let files = |sub: &str| -> R<BTreeSet<String>> {
        let path = from.join(sub);
        regular(&path)?;
        let mut items = BTreeSet::new();
        for item in fs::read_dir(path).map_err(|_| IO)? {
            let name = item
                .map_err(|_| IO)?
                .file_name()
                .into_string()
                .map_err(|_| HELD)?;
            need(
                name.strip_suffix(".json").is_some_and(valid) && items.insert(name),
                HELD,
            )?;
        }
        Ok(items)
    };
    let mut inbox = files("inbox")?;
    let mut journal = files("journal")?;
    let mut inspect = |rows: &Value| -> R<()> {
        for (name, entry) in rows["captured"].as_object().ok_or(HELD)? {
            if inbox.remove(name) {
                need(
                    hash(&read(&from.join("inbox").join(name), MB).map_err(|_| HELD)?)
                        == entry["hash"],
                    HELD,
                )?;
            }
        }
        for (k, e) in rows["effects"].as_object().ok_or(HELD)? {
            sha(&e["key"])?;
            need(
                e["key"] == *k && e["sink"] == "journal" && e["state"] == "acknowledged",
                HELD,
            )?;
            // Inherited acknowledgements remain at their original sink.
            let authority = &old["local_authority"];
            let holder = authority["journals"]
                .get(k)
                .or_else(|| {
                    authority["ranges"]
                        .as_array()?
                        .iter()
                        .find(|range| n(&range["through"]) >= n(&e["seq"]))
                        .map(|range| &range["holder"])
                })
                .unwrap_or(&old["id"]);
            let name = format!("{k}.json");
            if holder == &old["id"] {
                need(journal.remove(&name), HELD)?;
            }
            let file = root
                .join("projects")
                .join(id(holder)?)
                .join("journal")
                .join(&name);
            need(
                hash(&read(&file, MB).map_err(|_| HELD)?) == e["payload_digest"],
                HELD,
            )?;
        }
        Ok(())
    };
    for part in cold::parts(old)? {
        inspect(&crate::history::read_page(root, part)?)?;
    }
    inspect(old)?;
    need(inbox.is_empty() && journal.is_empty(), HELD)
}

fn check_tail(s: &Value, b: &Bundle, retired: bool, target: bool) -> R<()> {
    need(s.get("_history") == b.state.get("_history"), HELD)?;
    if s.get("_history").is_some() {
        need(
            s["observation_root"] == b.state["observation_root"]
                && s["decision_tally"] == b.state["decision_tally"],
            HELD,
        )?;
    }
    let prefix = b.state["commits"].as_array().ok_or(HELD)?;
    let all = s["commits"].as_array().ok_or(HELD)?;
    need(all.starts_with(prefix), HELD)?;
    for (i, c) in all.iter().enumerate().skip(prefix.len()) {
        need(
            match c["op"].as_str() {
                Some("plan.create") => true,
                Some(
                    "snapshot.create" | "snapshot.verify" | "backup.create" | "project.export"
                    | "project.fork",
                ) => !target,
                Some("access.change") => {
                    !target
                        && retired
                        && i + 1 == all.len()
                        && c["actor"] == "owner"
                        && c["seq"] == s["retirement"]["seq"]
                }
                _ => false,
            },
            HELD,
        )?;
    }
    for key in [
        "draft",
        "definitions",
        "revision",
        "rev",
        "lock",
        "checkpoint",
        "run",
        "clock",
        "minute",
        "observations",
        "deliveries",
        "captured",
        "effects",
        "reviews",
        "records",
        "pending",
        "governance",
        "decisions",
        "dead",
        "feed",
        "source_backlog",
        "mode",
        "working_hash",
    ] {
        if key == "decisions" && s[key] != b.state[key] {
            let map = s[key].as_object().ok_or(HELD)?;
            need(
                b.state[key]
                    .as_object()
                    .is_some_and(|v| v.len() == map.len()),
                HELD,
            )?;
            for (k, d) in map {
                need(crate::domain::full_decision(s, d)? == b.state[key][k], HELD)?;
            }
        } else {
            need(s[key] == b.state[key], HELD)?;
        }
    }
    Ok(())
}

pub(crate) fn successor(root: &Path, w: &mut Value, s: &mut Value, a: &Value) -> R {
    need(s["actor"] == "owner", "FORBIDDEN")?;
    let c = &a["change"];
    let retirement = c.get("retire_to").is_some();
    need(
        c.as_object().is_some_and(|o| o.len() == 3)
            && retirement != c.get("successor_of").is_some(),
        "INVALID_GRANT",
    )?;
    let current = id(&s["id"])?;
    let snapshot = id(&c["snapshot"])?;
    let generation = c["generation"].as_u64().ok_or("INVALID_GRANT")?;
    let (from, to) = if retirement {
        (current, id(&c["retire_to"])?)
    } else {
        (id(&c["successor_of"])?, current)
    };
    need(
        from != to && a["subject"] == format!("w-{current}"),
        "FORBIDDEN",
    )?;
    let old = &w["projects"][from];
    let next = &w["projects"][to];
    // The caller stages a write on a project copy. Recheck its identity
    // against the current authority before touching the retirement or grant.
    // Request metadata and the newly reserved sequence differ legitimately.
    let live = &w["projects"][current];
    for field in [
        "id",
        "generation",
        "head",
        "parent",
        "origin_project",
        "worker_grant",
        "revoked",
        "retirement",
        "local_authority",
        "offline",
        "desired",
        "state",
        "_history",
    ] {
        need(s.get(field) == live.get(field), HELD)?;
    }
    need(
        old["id"] == from
            && next["id"] == to
            && old["offline"] == false
            && next["offline"] == true
            && next["worker_grant"].is_null()
            && next["revoked"] != true
            && old["generation"] == generation
            && next["generation"] == generation.checked_add(1).ok_or(HELD)?
            && next["parent"]["project"] == from
            && next["parent"]["snapshot"] == snapshot
            && next["retirement"].is_null()
            && old["snapshots"][snapshot]["manifest"] == old["lake_head"]
            && origin(next)? == origin(old)?,
        HELD,
    )?;
    if retirement {
        need(
            old["worker_grant"] == a["subject"]
                && old["revoked"] != true
                && old["retirement"].is_null(),
            HELD,
        )?;
    } else {
        need(
            old["worker_grant"].is_null()
                && old["revoked"] == true
                && old["retirement"]["to"] == to
                && old["retirement"]["generation"] == generation
                && old["retirement"]["snapshot"] == snapshot
                && old["retirement"]["manifest"] == old["lake_head"]
                && old["commits"]
                    .as_array()
                    .and_then(|v| v.last())
                    .is_some_and(|row| {
                        row["seq"] == old["retirement"]["seq"] && row["op"] == "access.change"
                    })
                && old["retirement"]["state_root"] == next["parent"]["state_root"],
            "RETIREMENT_REQUIRED",
        )?;
    }
    verify_local(root, old)?;
    verify_local(root, next)?;
    let b = pinned(root, old, c)?;
    need(
        b.manifest["excluded"] == json!([])
            && b.manifest["receipt_complete"] == true
            && b.manifest["state_root"] == next["parent"]["state_root"]
            && b.state["generation"] == generation
            && b.manifest["signer"] == hex(&read(&root.join(".data/public"), 32)?)
            && b.pack.head == head(&b.pack.dir)?,
        HELD,
    )?;
    verify_local(root, &b.state)?;
    verify_bundle_history(&b)?;
    check_tail(old, &b, !retirement, false)?;
    check_tail(next, &b, false, true)?;
    check_tail(s, &b, false, !retirement)?;
    check_files(root, old, next, &b)?;
    let rev = n(&w["policy"]).checked_add(1).ok_or(BAD)?;
    if retirement {
        s["retirement"] = json!({"to":to,"generation":generation,"snapshot":snapshot,
            "manifest":b.pack.head,"state_root":b.manifest["state_root"],"seq":s["seq"],"policy":rev,
            "reason":a["reason"],"migration":hex(&random()?[..16]),"at":now()});
        s["worker_grant"] = Value::Null;
        s["revoked"] = json!(true);
    } else {
        // One inherited range per transfer. Retain per-key exceptions
        // when upgrading a prior release, without growing the map again.
        let journals = &old["local_authority"]["journals"];
        let mut ranges = old["local_authority"]["ranges"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        ranges.push(json!({"holder":old["id"],"through":b.state["seq"]}));
        let destination = to.to_owned();
        s["local_authority"] = json!({"from":from,"retirement":old["retirement"],"policy":rev,
            "journals":journals,"ranges":ranges,"network":false,"cost":0,"scope":"local-journal"});
        s["worker_grant"] = a["subject"].clone();
        s["offline"] = json!(false);
        for grant in w["grants"].as_object_mut().ok_or(BAD)?.values_mut() {
            if grant["project"] == destination {
                grant["revoked"] = json!(true);
            }
            if let Some(copies) = grant.get_mut("copies").and_then(Value::as_object_mut) {
                copies.remove(&destination);
            }
        }
    }
    w["policy"] = json!(rev);
    Ok(json!({"grant":a["subject"],"policy_rev":rev}))
}
