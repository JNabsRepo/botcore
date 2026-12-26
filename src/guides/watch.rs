//! A finite teaching exercise. The controller and the foreground worker use
//! separate Core clients, independently authorised at each public operation.
use super::*;

pub(super) fn rule_text(d: &Value) -> R<String> {
    // What people read is 5.5 goals, however the bot keeps it.
    let kept = d;
    let d = &decimal::plain(d);
    let w = &d["watch"];
    let op = st(&d["rule"]["op"]);
    let comparison = match op {
        "eq" => "exactly",
        "gte" => "at least",
        "gt" => "more than",
        "lte" => "at most",
        "lt" => "less than",
        "between" => "between",
        _ => return Err("Unsupported comparison".into()),
    };
    let rule = &d["rule"];
    authoring::integer(&kept["rule"]["target"]).ok_or("Invalid threshold")?;
    let n = decimal::text(&rule["target"]);
    let (needs, n, counts) = match rule.get("to").filter(|to| !to.is_null()) {
        None => (
            format!("{comparison} {n}"),
            n,
            matches!(op, "eq" | "gte" | "lte"),
        ),
        Some(to) => {
            let to = decimal::text(to);
            let (n, counts) = match (rule["above"] == true, rule["below"] == true) {
                (false, true) => (n, true),
                (true, false) => (to, true),
                (above, _) => (format!("{n} or {to}"), !above),
            };
            (answer::compared(rule), n, counts)
        }
    };
    // A rule file without a unit counts in what it measures.
    let same = kept["watch"]["unit"] == w["measure"];
    let needs = format!("{needs} {}", st(&w[if same { "measure" } else { "unit" }]));
    Ok(format!(
        "For {}, check the final report from {} at {}.\nThe rule for {} is {}.\nIf just one final report matches and it says {n}, the answer is {}.",
        st(&w["event"]),
        st(&w["source"]),
        st(&w["station"]),
        st(&w["measure"]),
        needs.trim_end(),
        if counts { "YES" } else { "NO" }
    ))
}

pub(super) fn proposal(spec: &Value, exercise: bool) -> R {
    if spec.as_object().is_none_or(|o| o.len() != 4)
        || !valid(st(&spec["project"]))
        || matches!(st(&spec["project"]), "PROJECT" | "PLAN" | "PROJECT_ID")
    {
        return Err("Supply project, watch, rule and value with the actual project identifier. See AUTHORING.md.".into());
    }
    let n =
        authoring::integer(&spec["value"]).ok_or("value requires an exact supported integer")?;
    let d = draft(
        &json!({"template":authoring::TEMPLATE,"free_only":true,"project":spec["project"],"watch":spec["watch"],"rule":spec["rule"],"source":{"poll_ms":1000}}),
    )?;
    let mut inputs = Vec::new();
    let create = |id: &str, status: &str, value: i64| {
        let mut doc = d["watch"].clone();
        doc.as_object_mut().unwrap().extend(json!({"schema":"bc.observation/1","provenance":"fictional","status":status,"source_record":id,"source_rev":"1","published":1,"value":value}).as_object().unwrap().clone());
        json!({"source":"inbox","delivery":format!("deliver-{id}"),"record":doc})
    };
    if exercise {
        inputs.push(create("draft-count", "draft", n))
    }
    inputs.push(create("first-final", "final", n));
    if exercise {
        inputs.push(create(
            "other-final",
            "final",
            if n > 0 { n - 1 } else { n + 1 },
        ));
        let mut replacement = create("confirmed-final", "final", n);
        replacement["record"]["supersedes"] = json!("other-final");
        replacement["record"]["correction_reason"] = json!("transcription");
        inputs.push(replacement.clone());
        replacement["delivery"] = json!("repeat-confirmed");
        inputs.push(replacement)
    }
    let id = st(&d["project"]);
    Ok(
        json!({"schema":"bc.local-preview/1","description":rule_text(&d)?,"project":id,"draft":d,
        "inputs":inputs,"worker":"One supervised continuous UTC worker in this process. Cooperative stop at lesson end.",
        "paths":["owner.redb","writer.lock","files","requests","replies","ready","last-activity",format!("projects/{id}/working.json"),format!("projects/{id}/inbox"),format!("projects/{id}/journal"),format!("projects/{id}/journal/{{effect.key}}.json")],
        "clock":"UTC Unix milliseconds supplied by the host. Synthetic reports have publication time 1.",
        "cost_usd_micros":0,"network":false,"writes":[]}),
    )
}

fn client(source: &Core) -> Core {
    Core {
        root: source.root.clone(),
        subject: source.subject.clone(),
    }
}
pub(super) struct Exercise<'a> {
    pub(super) core: &'a Core,
    pub(super) project: String,
    pub(super) writes: Vec<Value>,
}
impl Exercise<'_> {
    pub(super) fn request(&self, op: &str, args: Value) -> Value {
        let mut q = json!({"api":1,"request_id":uid(),"op":op,"args":args});
        if !self.project.is_empty() {
            q["project"] = json!(self.project)
        }
        if self.core.subject != "owner" {
            q["grant"] = json!(self.core.subject)
        }
        if registry::lookup(op).unwrap().durable() {
            q["key"] = json!(uid())
        }
        q
    }
    fn record(&mut self, q: &Value, r: &Value) {
        self.writes.push(json!({"op":q["op"],"request_id":q["request_id"],"key":q["key"],"project":q["project"],"seq":r["seq"],"digest":r["result_digest"],"trace_id":r["trace_id"]}));
    }
    pub(super) fn call(&mut self, op: &str, args: Value) -> R {
        let q = self.request(op, args);
        self.send(q)
    }
    pub(super) fn send(&mut self, q: Value) -> R {
        let op = st(&q["op"]);
        let mut r = self.core.call(op, q.clone());
        let durable = registry::lookup(op).is_some_and(registry::Entry::durable);
        // Another program held the mailbox for a moment, as a virus scan can.
        // The request was never queued, so the same one is safe to send again.
        let until = Instant::now() + Duration::from_secs(5);
        while r["error"]["code"] == "BUSY"
            && (!durable || r["error"]["retry"] == "same")
            && Instant::now() < until
        {
            thread::sleep(Duration::from_millis(20));
            r = self.core.call(op, q.clone());
        }
        // A worker that dies mid-request leaves a read unanswered. Reading
        // changes nothing, so ask once more: by then the dead worker has let
        // go of the home and the read is served directly.
        if !durable && matches!(st(&r["error"]["code"]), "ACK_UNKNOWN" | "DEADLINE") {
            r = self.core.call(op, q.clone());
        }
        if durable
            && matches!(
                st(&r["error"]["code"]),
                "ACK_UNKNOWN" | "DEADLINE" | "STORE_UNAVAILABLE"
            )
        {
            let lookup = self.request(
                "receipt.get",
                json!({"operation":op,"original_key":q["key"]}),
            );
            let old = self.core.call("receipt.get", lookup);
            if old["result"]["state"] == "committed" {
                r = old["result"]["receipt"].clone()
            }
        }
        if r["status"] != "ok"
            && !(op == "collection.compare"
                && r["status"] == "partial"
                && r["result"]["summary"]["status"] == 2)
        {
            if !durable {
                return Err(format!(
                    "{op} {}. Check the current project and grant. No retry or authority change.",
                    st(&r["error"]["code"])
                ));
            }
            return Err(format!(
                "{op} {}. Inspect health, existing work and receipt.get before retrying. Original key {}",
                st(&r["error"]["code"]),
                q["key"]
            ));
        }
        if durable {
            self.record(&q, &r)
        }
        Ok(r["result"].take())
    }
    pub(super) fn planned(&mut self, op: &str, args: Value, open: &Value) -> R {
        let mut p = json!({"operation":op,"proposed":args,"target":"practice-root"});
        let mut q = self.request(op, args.clone());
        if !self.project.is_empty() {
            p["target"] = open["revision"].clone();
            p["base"] = open["rev"].clone();
            q["expected_rev"] = open["rev"].clone()
        }
        let plan = self.call("plan.create", p)?;
        if plan["diff"] != args || plan["cost_usd_micros"] != 0 || plan["blockers"] != json!([]) {
            return Err("Inspect the changed plan before applying".into());
        }
        q["plan"] = plan["plan"].clone();
        Ok(q)
    }
    fn readiness(&mut self, q: &Value, worker: &thread::JoinHandle<Value>) -> R {
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until && !worker.is_finished() {
            thread::sleep(Duration::from_millis(25));
            let r = self
                .core
                .call("health.get", self.request("health.get", json!({})));
            let h = &r["result"];
            if h["state"] != "Running" || h["freshness"] != "current" || !h["run"].is_string() {
                continue;
            }
            let proof = self.call(
                "receipt.get",
                json!({"operation":"run.start","original_key":q["key"]}),
            )?;
            let receipt = &proof["receipt"];
            if proof["state"] == "committed"
                && receipt["result"]["run"] == h["run"]
                && receipt["result"]["generation"] == h["generation"]
            {
                self.record(q, receipt);
                return Ok(h.clone());
            }
        }
        Err(format!(
            "No verified foreground start. Check health.get and receipt.get for run.start with original key {}. Preserve any interrupted state.",
            q["key"]
        ))
    }
    fn observe(&mut self, preview: &Value, run: &Value) -> R {
        let inputs = preview["inputs"].as_array().unwrap();
        let mut decisions = Vec::new();
        let mut receipts = Vec::new();
        let mut last_id = Value::Null;
        let mut conflict = Value::Null;
        for (i, input) in inputs.iter().enumerate() {
            if i == 3 && input["record"]["supersedes"] != last_id {
                return Err("Correction target changed. Inspect the conflict first.".into());
            }
            let receipt = self.call("input.submit", input.clone())?;
            let duplicate = i == 4;
            if receipt["disposition"] != if duplicate { "duplicate" } else { "accepted" } {
                return Err("Unexpected input receipt. Check input identity.".into());
            }
            receipts.push(receipt);
            let deadline = Instant::now() + Duration::from_secs(12);
            let effect = loop {
                let rows = self.call("output.list", json!({"state":"acknowledged","run":run}))?;
                let list = rows["effects"].as_array().ok_or("Missing effects")?;
                if list.len() == i + usize::from(!duplicate) {
                    break list.last().ok_or("No receipt")?.clone();
                }
                if list.len() > i + 1 || Instant::now() >= deadline {
                    return Err(
                        "Unexpected journal count. Inspect pending effects before continuing."
                            .into(),
                    );
                }
                thread::sleep(Duration::from_millis(20));
            };
            if duplicate {
                continue;
            }
            let answer = self.call("decision.explain", json!({"decision":effect["decision"]}))?;
            let m = &answer["minimal"];
            if m["criterion"]["watch"] != preview["draft"]["watch"]
                || m["criterion"]["rule"] != preview["draft"]["rule"]
                || m["id"] != effect["decision"]
                || m["minute"] != receipts[i]["received"]
            {
                return Err(
                    "The observed decision differs from the request. Inspect decision.explain."
                        .into(),
                );
            }
            if i == 2 {
                if m["verdict"] != "REVIEW" {
                    return Err("Conflicting finals require review".into());
                }
                last_id = m["used"]
                    .as_array()
                    .and_then(|a| a.iter().find(|x| *x == &input["record"]["source_record"]))
                    .ok_or("No verified correction target")?
                    .clone();
                conflict = m.clone()
            }
            decisions.push(json!({"journal_key":effect["key"],"acknowledged":effect["state"]=="acknowledged","answer":m}));
        }
        if !conflict.is_null()
            && self.call("decision.explain", json!({"decision":conflict["id"]}))?["minimal"]
                != conflict
        {
            return Err("Frozen conflict changed".into());
        }
        Ok(
            json!({"receipts":receipts,"decisions":decisions,"frozen_conflict":conflict,
            "limitations":"Fictional reports only. WAIT means missing evidence. Disagreeing finals require review. A later run has a different receipt time."}),
        )
    }
}

#[derive(Clone, Copy)]
pub enum Lesson {
    Preview,
    PreviewExercise,
    Run,
    Exercise,
}

/// A direct client for the guided command. A preview cannot bootstrap a workspace.
pub fn guided(core: &Core, spec: &Value, mode: Lesson) -> R {
    let preview = matches!(mode, Lesson::Preview | Lesson::PreviewExercise);
    let mut p = proposal(
        spec,
        matches!(mode, Lesson::Exercise | Lesson::PreviewExercise),
    )?;
    let id = st(&p["project"]).to_owned();
    let mut session = Exercise {
        core,
        project: String::new(),
        writes: vec![],
    };
    if core.subject == "owner" {
        if !is_new_home(&core.root)? {
            return Err(
                "Owner lessons require a new BOTCORE_HOME. Use --handoff for existing work.".into(),
            );
        }
        p["authority"] = json!("new owner practice home");
        if preview {
            return Ok(p);
        }
        session.call(
            "access.bootstrap",
            json!({"root":"practice-root","policy":"practice"}),
        )?;
    }
    let inspect = session.call("access.inspect", json!({}))?;
    if core.subject != "owner" {
        let grant = &inspect["grant"];
        if grant["project"] != id
            || num(&grant["expires"]) <= millis() + 60000
            || !grant["operations"]
                .as_array()
                .is_some_and(|ops| NEW.iter().all(|op| ops.iter().any(|v| v == op)))
        {
            return Err("FORBIDDEN. Check current project, permissions and remaining grant lifetime. No owner fallback.".into());
        }
        p["authority"] = json!("granted project only")
    }
    let list = session
        .core
        .call("project.list", session.request("project.list", json!({})));
    if list["status"] != "ok"
        || list.get("cursor").is_some()
        || !list["result"]["projects"]
            .as_array()
            .is_some_and(|a| a.iter().all(|v| v != &id))
    {
        return Err("Existing or unconfirmed project. Inspect access and project.list before creating anything.".into());
    }
    let validated = session.call("project.validate", json!({"draft":p["draft"]}))?;
    if validated["resolved"] != p["draft"] {
        return Err("Review the resolved definition".into());
    }
    if preview {
        return Ok(p);
    }
    let q = session.planned(
        "project.create",
        json!({"root":"practice-root","draft":p["draft"]}),
        &Value::Null,
    )?;
    let created = session.send(q)?;
    session.project = id;
    let open = session.call("project.open", json!({}))?;
    if open["effective"] != p["draft"]
        || open["revision"] != created["revision"]
        || open["lock"] != created["lock"]
        || open["worker_grant"] != created["worker_grant"]
        || open["state"] != "Stopped"
        || open["drift"] != json!([])
    {
        return Err("Review unexpected project state before continuing.".into());
    }
    let start=session.planned("run.start",json!({"revision":open["revision"],"worker_grant":open["worker_grant"],"clock":"utc","launch":"foreground","mode":"continuous"}),&open)?;
    let worker_client = client(core);
    let q = start.clone();
    let worker = thread::spawn(move || worker_client.call("run.start", q));
    let ready = session.readiness(&start, &worker)?;
    let run = &ready["run"];
    let lesson = session.observe(&p, run);
    let stop = session.call(
        "run.stop",
        json!({"run":run,"reason":"Practice complete. Keep the original evidence."}),
    )?;
    let reserved = worker
        .join()
        .map_err(|_| "Worker interrupted. Inspect health.get.")?;
    let cold = client(core).call(
        "health.get",
        session.request("health.get", json!({"run":run})),
    );
    let h = &cold["result"];
    if h["run"] != reserved["result"]["run"]
        || h["generation"] != ready["generation"]
        || h["state"] != "Stopped"
        || h["checkpoint"] != stop["checkpoint"]
        || !h["checkpoint"].is_string()
        || h["pending_effects"] != 0
        || stop["pending"] != json!({})
        || stop["unknown"] != json!([])
    {
        return Err(
            "Verify delivery and reconcile the original run before attempting a restart.".into(),
        );
    }
    let result = lesson?;
    let acknowledged = session.call("output.list", json!({"state":"acknowledged"}))?;
    if acknowledged["effects"].as_array().map(Vec::len)
        != result["decisions"].as_array().map(Vec::len)
    {
        return Err("Unexpected output count after stop.".into());
    }
    Ok(
        json!({"schema":"bc.guided-result/1","project":p["project"],"location":format!("BOTCORE_HOME/projects/{}",session.project),"rule":p["description"],"ready":ready,"lesson":result,"stop":stop,"reopened":h,"writes":session.writes,"cost_usd_micros":0}),
    )
}
