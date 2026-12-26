//! Bounded immutable read work. Threads only compute response bytes. The
//! original writer rechecks the grant, generation, rights and history before
//! releasing them. It can stop immediately without joining a slow reader.
use super::*;
enum Answer {
    Direct(Value),
    Page(history::retrieval::Prepared),
}

pub(super) fn needs_reader(w: &Value, msg: &Value) -> bool {
    let q = &msg["request"];
    let id = st(&q["project"]);
    let s = &w["projects"][id];
    if history::pages(s).is_empty() {
        return false;
    }
    if q["op"] == "decision.explain" {
        return true;
    }
    if q["op"] != "job.resume" {
        return false;
    }
    let old = &s["jobs"][st(&q["args"]["job"])];
    let key = digest(&json!([msg["actor"], id, "job.resume", st(&q["key"])]));
    history::retrieval::is_job(old) && w["receipts"][key].is_null()
}

struct Pending {
    name: String,
    request: Value,
    generation: Value,
    policy: Value,
    task: thread::JoinHandle<R<Answer>>,
    indexed: bool,
}

#[derive(Default)]
pub(super) struct Slot(Option<Pending>);

fn permitted<'a>(root: &Path, w: &'a Value, msg: &Value) -> R<&'a Value> {
    let q = &msg["request"];
    let id = st(&q["project"]);
    let actor = st(&msg["actor"]);
    allowed(w, actor, "decision.explain", id)?;
    if id.is_empty() {
        return Err("PROJECT_REQUIRED".into());
    }
    let s = w["projects"].get(id).ok_or("NOT_FOUND")?;
    data::allowed(root, s, "decision.explain")?;
    if q["op"] == "job.resume" {
        allowed(w, actor, "job.resume", id)?;
        let job = &s["jobs"][st(&q["args"]["job"])];
        history::retrieval::check(w, actor, id, job)?;
        if job["checkpoint"] != q["args"]["checkpoint"] {
            return Err("STALE_REV".into());
        }
    }
    if w["projects"]
        .as_object()
        .ok_or("INTEGRITY")?
        .values()
        .any(|p| p["compat"]["blind"][actor] == true)
    {
        return Err("FORBIDDEN".into());
    }
    if q.get("expected_rev").is_some_and(|r| r != &s["rev"]) {
        return Err("STALE_REV".into());
    }
    if q["deadline"].as_str().is_some_and(|t| t < now().as_str()) {
        return Err("DEADLINE".into());
    }
    Ok(s)
}

impl Slot {
    pub(super) fn active(&self) -> bool {
        self.0.is_some()
    }

    pub(super) fn begin(
        &mut self,
        root: &Path,
        w: &Value,
        msg: &Value,
        name: &str,
        index: &history::Index,
    ) -> R<()> {
        let s = permitted(root, w, msg)?;
        if self.active() {
            return Err("BUSY".into());
        }
        let indexed = index.belongs_to(s);
        let views = if indexed {
            index.ensure(root, s)?;
            Some(index.views.clone())
        } else {
            None
        };
        let q = &msg["request"];
        let mut reply = response(q, num(&w["policy"]));
        let job = (q["op"] == "job.resume").then(|| s["jobs"][st(&q["args"]["job"])].clone());
        let args = if let Some(j) = &job {
            j["arguments"]["source"].clone()
        } else {
            q["args"].clone()
        };
        // Exclude mutable policy, credentials, other projects and grants.
        // A sealed page survives rotation, so an admitted request cannot
        // acquire evidence from a later commit.
        let mut snapshot = json!({"seq":s["seq"],"_history":s["_history"],
            "definitions":s["definitions"],"observations":s["observations"],
            "id":s["id"],"clock":s["clock"],"draft":s["draft"],"decisions":{}});
        if let Some(origin) = s.get("origin_project") {
            snapshot["origin_project"] = origin.clone();
        }
        let copy = |dst: &mut Value, k: &str| {
            if let Some(d) = s["decisions"].get(k) {
                dst["decisions"][k] = d.clone();
            }
        };
        copy(&mut snapshot, st(&args["decision"]));
        if let Some(m) = args["view"]["minute"].as_u64() {
            copy(&mut snapshot, &format!("d-{m}"));
        }
        let dir = root.to_path_buf();
        let task = thread::Builder::new()
            .name("read-history".into())
            .spawn(move || {
                if let Some(old) = job {
                    return history::retrieval::prepare(&dir, &snapshot, &old, views.as_ref())
                        .map(Answer::Page);
                }
                reply["result"] = explain_at(&dir, &snapshot, &args, views.as_ref())?;
                bounded(reply).map(Answer::Direct)
            })
            .map_err(|_| "BUSY")?;
        self.0 = Some(Pending {
            name: name.into(),
            request: msg.clone(),
            generation: s["generation"].clone(),
            policy: w["policy"].clone(),
            task,
            indexed,
        });
        Ok(())
    }

    pub(super) fn finish(
        &mut self,
        root: &Path,
        w: &mut Value,
        index: &history::Index,
        cancel: bool,
        db: Option<&Database>,
    ) -> R<()> {
        if !cancel && !self.0.as_ref().is_some_and(|p| p.task.is_finished()) {
            return Ok(());
        }
        let Some(p) = self.0.take() else {
            return Ok(());
        };
        let ready = (|| {
            if cancel {
                return Err("BUSY".into());
            }
            let s = permitted(root, w, &p.request)?;
            if s["generation"] != p.generation || w["policy"] != p.policy {
                return Err("FORBIDDEN".into());
            }
            if p.indexed {
                index.ensure(root, s)?;
            }
            match p.task.join().map_err(|_| "INTEGRITY")?? {
                Answer::Direct(v) => Ok(v),
                Answer::Page(page) => {
                    if num(&p.request["expires"]) < millis() {
                        return Err("DEADLINE".into());
                    }
                    let mut work = w.clone();
                    let res = execute_prepared(
                        root,
                        db.ok_or("INTEGRITY")?,
                        &mut work,
                        st(&p.request["actor"]),
                        &p.request["request"],
                        Some(index),
                        Some(page),
                        Some(&mut Value::Null),
                    )?;
                    *w = work;
                    Ok(res)
                }
            }
        })();
        let reply = ready.unwrap_or_else(|e: String| reject(&p.request["request"], &e));
        publish_reply(
            root,
            &p.name,
            json!({"digest":p.request["digest"],"response":reply})
                .to_string()
                .as_bytes(),
        )
    }
}

#[cfg(test)]
#[test]
fn job_pages_leave_the_writer_and_never_commit_after_cancellation() {
    let (root, mut s) = history::checks::fixture();
    assert!(history::rotate(&root, &mut s).unwrap());
    fs::create_dir(root.join("replies")).unwrap();
    let mut index = history::Index::default();
    index.sync(&root, &s).unwrap();
    let a = json!({"lock":"watch-v1","source":{"schema":"bc.explanation/1","decision":"d-342","limit":2},"boundary":{"view":"known"}});
    let h = history::retrieval::start(&root, &s, &a).unwrap();
    s["jobs"]["j"] = json!({"owner":"read","state":"queued","checkpoint":"start","kind":"replay.run","arguments":a,"result":h,"policy":1,"completed":0});
    let mut w = json!({"projects":{"Winter":s},"policy":1,"grants":{"read":{"operations":["decision.explain","job.resume","replay.run"],"expires":millis()+30000,"project":"Winter"}}});
    let q = json!({"api":1,"project":"Winter","op":"job.resume","request_id":"advance","key":"once","args":{"job":"j","checkpoint":"start"}});
    let msg = json!({"actor":"read","digest":digest(&q),"request":q,"expires":millis()+30000});
    assert!(needs_reader(&w, &msg));
    let mut slot = Slot::default();
    slot.begin(&root, &w, &msg, "interrupted", &index).unwrap();
    slot.finish(&root, &mut w, &index, true, None).unwrap();
    let reply = registry::parse(&read(&root.join("replies/interrupted"), registry::LIMIT).unwrap())
        .unwrap();
    assert_eq!(reply["response"]["error"]["code"], "BUSY");
    assert_eq!(w["projects"]["Winter"]["jobs"]["j"]["checkpoint"], "start");
    let old = &s["jobs"]["j"];
    let part = history::retrieval::prepare(&root, &s, old, Some(&index.views)).unwrap();
    s["jobs"]["j"]["state"] = json!("cancelled");
    assert_eq!(
        history::retrieval::resume(&root, &mut s, "j", Some(part)).unwrap_err(),
        "STALE_REV"
    );
    assert_eq!(s["jobs"]["j"]["completed"], 0);
    assert!(!fs::read_dir(&root).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("explanation-")
    }));
    fs::remove_dir_all(root).unwrap();
}

#[cfg(test)]
#[test]
fn reader_rechecks_authority_and_sees_only_the_admitted_view() {
    let (root, mut s) = history::checks::fixture();
    assert!(history::rotate(&root, &mut s).unwrap());
    fs::create_dir(root.join("replies")).unwrap();
    let mut w = json!({"projects":{"Winter":s},"policy":1,
        "grants":{"read":{"operations":["decision.explain"],"expires":millis()+30000,"project":"Winter"}}});
    let mut index = history::Index::default();
    index.sync(&root, &s).unwrap();
    let q = json!({"api":1,"project":"Winter","op":"decision.explain","request_id":"then",
        "args":{"decision":"d-342","view":{"detail":"page","offset":1,"limit":2}}});
    let msg = json!({"digest":digest(&q),"request":q,"actor":"read"});
    let mut slot = Slot::default();
    for (n, expected) in [
        ("ok", "ok"),
        ("revoked", "FORBIDDEN"),
        ("fenced", "FORBIDDEN"),
        ("cancel", "BUSY"),
    ] {
        slot.begin(&root, &w, &msg, n, &index).unwrap();
        assert_eq!(slot.begin(&root, &w, &msg, n, &index).unwrap_err(), "BUSY");
        if n == "revoked" {
            w["grants"]["read"]["revoked"] = json!(true);
        }
        if n == "fenced" {
            w["projects"]["Winter"]["generation"] = json!(2);
        }
        let start = Instant::now();
        while slot.active() {
            slot.finish(&root, &mut w, &index, n == "cancel", None)
                .unwrap();
            assert!(start.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(1));
        }
        let reply = registry::parse(&read(&root.join("replies").join(n), registry::LIMIT).unwrap())
            .unwrap();
        if n == "ok" {
            let row = &reply["response"]["result"]["minimal"];
            assert_eq!(row["visible"], json!(["count-2", "count-3"]));
            assert_eq!(row["evidence_window"]["visible_total"], 342);
            assert_eq!(row["evidence_window"]["next_offset"], 3);
        } else {
            assert_eq!(reply["response"]["error"]["code"], expected);
            assert!(reply["response"].get("result").is_none());
        }
        w["grants"]["read"]["revoked"] = json!(false);
        w["projects"]["Winter"]["generation"] = json!(1);
    }
    fs::remove_dir_all(root).unwrap();
}
