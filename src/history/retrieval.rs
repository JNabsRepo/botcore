//! Cooperative, checkpointed explanation retrieval. The project retains only
//! the current window. An optional hash-checked local expansion is disposable.
use super::*;
const FORMAT: &str = "bc.explanation/1";
pub(crate) fn requested(a: &Value) -> bool {
    a["source"]["schema"] == FORMAT
}
pub(crate) fn is_job(j: &Value) -> bool {
    j["kind"] == "replay.run" && requested(&j["arguments"])
}
pub(crate) fn check(w: &Value, actor: &str, id: &str, j: &Value) -> R<()> {
    if is_job(j) {
        if j["owner"] != actor || j["policy"] != w["policy"] {
            return Err("FORBIDDEN".into());
        }
        allowed(w, actor, "decision.explain", id)?;
        allowed(w, actor, "replay.run", id)?;
    }
    Ok(())
}
fn source(root: &Path, s: &Value, a: &Value) -> R {
    let src = &a["source"];
    let id = st(&src["decision"]);
    let b = &a["boundary"];
    if !valid(id)
        || !matches!(src["limit"].as_u64(), Some(1..=2000))
        || b["view"] != "known"
        || b.get("cutoff").is_some()
        || src.as_object().is_none_or(|o| o.len() != 3)
    {
        return Err("INVALID_RANGE".into());
    }
    let row = lookup(root, s, "decisions", id)?.ok_or("NOT_FOUND")?;
    if row["lock"] != a["lock"]
        || row["seq"].as_u64().is_none_or(|n| n > num(&s["seq"]))
        || num(&row["seq"]) > boundary(root, s, b)?
        || b["minute"]
            .as_u64()
            .is_some_and(|m| num(&row["minute"]) > m)
    {
        return Err("BOUNDARY_MISMATCH".into());
    }
    Ok(row)
}
pub(crate) fn start(root: &Path, s: &Value, a: &Value) -> R {
    let d = source(root, s, a)?;
    let head = json!({"schema":FORMAT,"decision":a["source"]["decision"],"minute":d["minute"],"seq":d["seq"],"revision":d["revision"],"rule":d["rule"],"verdict":d["verdict"],"reason":d["reason"],"message":d["message"],"reversal":d["reversal"],"anchor":digest(&d)});
    Ok(
        json!({"run":format!("explain-{}",digest(&head)),"decisions":[head],"gaps":[],"profile":FORMAT,"state":"queued"}),
    )
}
pub(crate) struct Prepared {
    old: String,
    anchor: String,
    page: Value,
    cache: Option<String>,
}
// Pure read. Cache publication and page commitment both wait for the writer's
// second authorization, including the current checkpoint and cancellation.
pub(crate) fn prepare(root: &Path, s: &Value, old: &Value, views: Option<&Views>) -> R<Prepared> {
    let a = &old["arguments"];
    let id = st(&a["source"]["decision"]);
    let anchor = digest(&lookup(root, s, "decisions", id)?.ok_or("NOT_FOUND")?);
    let result = &old["result"];
    let offset = num(&old["completed"]);
    let key = if offset == 0 {
        &result["decisions"][0]["anchor"]
    } else {
        &result["anchor"]
    };
    if key != &anchor {
        return Err(BAD.into());
    }
    let expected = st(&result["page"]["evidence_window"]["decision_digest"]);
    let path = |name: &str| root.join(format!("explanation-{name}.json"));
    let reusable = expected.len() == 64 && expected.bytes().all(|x| x.is_ascii_hexdigit());
    let cached = if reusable {
        read(&path(expected), 32 << 20)
            .ok()
            .filter(|b| hash(b) == expected)
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    } else {
        None
    };
    let mut cache = None;
    let d = if let Some(c) = cached {
        c
    } else {
        let d = expand(root, s, id, views)?;
        let b = d.to_string();
        let h = hash(b.as_bytes());
        if offset != 0 && expected != h {
            return Err(BAD.into());
        }
        if b.len() <= 32 << 20 {
            cache = Some(b);
        }
        d
    };
    let page = narrow(
        d,
        &json!({"detail":"page","limit":a["source"]["limit"],"offset":offset}),
    )?;
    let window = &page["evidence_window"];
    if offset != 0 && window["decision_digest"] != expected {
        return Err(BAD.into());
    }
    Ok(Prepared {
        old: digest(old),
        anchor,
        page,
        cache,
    })
}
pub(crate) fn resume(root: &Path, s: &mut Value, j: &str, ready: Option<Prepared>) -> R {
    let old = &s["jobs"][j];
    let anchor = digest(&source(root, s, &old["arguments"])?);
    let prepared = match ready {
        Some(p) => p,
        None => prepare(root, s, old, None)?,
    };
    if prepared.old != digest(old) || prepared.anchor != anchor {
        return Err("STALE_REV".into());
    }
    let offset = num(&old["completed"]);
    let page = prepared.page;
    let window = &page["evidence_window"];
    let done = offset + num(&window["returned"]);
    let state = if window["next_offset"].is_null() {
        "succeeded"
    } else {
        "running"
    };
    let total = num(&window["visible_total"]);
    let next = json!({"schema":FORMAT,"anchor":anchor,"page":page});
    if next.to_string().len() > registry::LIMIT / 2 {
        return Err("RESPONSE_TOO_LARGE".into());
    }
    let checkpoint = digest(&json!([j, anchor, done, window["decision_digest"]]));
    if let Some(bytes) = prepared.cache {
        let h = hash(bytes.as_bytes());
        if h != window["decision_digest"] {
            return Err(BAD.into());
        }
        let _ = publish(
            &root.join(format!("explanation-{h}.json")),
            bytes.as_bytes(),
            true,
        );
    }
    let job = &mut s["jobs"][j];
    job["checkpoint"] = json!(checkpoint);
    job["state"] = json!(state);
    job["completed"] = json!(done);
    job["total"] = json!(total);
    job["attempts"] = json!(num(&job["attempts"]) + 1);
    job["result"] = next;
    Ok(json!({"job":j,"next":s["seq"],"status":state}))
}
