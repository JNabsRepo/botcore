//! Public page assembly against immutable files and a changing active suffix.
//! All cursor authentication, archive publication and reads use production code.
use super::*;

struct Fixture {
    root: PathBuf,
    w: Value,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(uid());
        fs::create_dir(&root).unwrap();
        let mut s = project("P", json!({"template":"two-events/1"}));
        s["decision_tally"] = json!({});
        s["observation_root"] = json!("");
        Self {
            root,
            w: json!({"policy":1,"grants":{},"projects":{"P":s}}),
        }
    }
    fn s(&self) -> &Value {
        &self.w["projects"]["P"]
    }
    fn project(&mut self) -> &mut Value {
        &mut self.w["projects"]["P"]
    }
    fn append(&mut self, m: u64, op: &str) {
        let s = self.project();
        let seq = num(&s["seq"]) + 1;
        s["seq"] = json!(seq);
        append(
            s,
            op,
            &json!({"op":op,"seq":seq,"trace_id":format!("t-{seq}"),"correlation":format!("c-{m}"),"writes":{"received":m}}),
        );
    }
    fn pending(&mut self, m: u64, run: &str) {
        // Pad with control operations to the publication threshold. The
        // interesting records straddle a real file boundary on every minute.
        for _ in 0..1020 {
            self.append(m, "quiet");
        }
        self.append(m, "capture");
        let s = self.project();
        s["run"] = json!(run);
        s["minute"] = json!(m);
        s["captured"][format!("v{m}.json")] = json!({"seq":s["seq"],"hash":digest(&json!(m))});
        self.append(m, "decision");
        let s = self.project();
        for (prefix, key) in [("d", "z"), ("field", "a")] {
            let id = format!("{prefix}-{m}");
            let k = format!("{key}-{m}");
            s["decisions"][&id] = json!({"run":run,"minute":m,"seq":s["seq"],"id":id});
            s["effects"][&k] =
                json!({"decision":id,"key":k,"seq":s["seq"],"state":"pending","sink":"journal"});
        }
    }
    fn close(&mut self, m: u64) {
        for prefix in ["a", "z"] {
            self.append(m, "journal.ack");
            let s = self.project();
            let seq = s["seq"].clone();
            let e = &mut s["effects"][format!("{prefix}-{m}")];
            e["state"] = json!("acknowledged");
            e["ack_seq"] = seq;
            e["acknowledged_at"] = json!(now());
            e["proof"] = json!("proof");
        }
        assert!(history::rotate(&self.root, &mut self.w["projects"]["P"]).unwrap());
        history::validate(&self.root, self.s()).unwrap();
    }
    fn page(&self, op: &str, a: Value, n: u64, prev: &Value) -> R {
        let mut q = json!({"op":op,"args":a,"project":"P","page":{"limit":n}});
        if let Some(c) = prev.get("cursor") {
            q["page"]["cursor"] = c.clone();
        }
        let mut reply = response(&q, num(&self.w["policy"]));
        reply["result"] = read_page(&self.root, &self.w, "owner", &q, &mut reply)?;
        Ok(reply)
    }
}

#[test]
fn pending_effect_cursor_survives_ack_and_rotation_at_same_sequence() {
    let mut f = Fixture::new();
    f.pending(1, "prior");
    let a = json!({"state":"pending","run":"prior"});
    let one = f.page("output.list", a.clone(), 1, &Value::Null).unwrap();
    assert_eq!(one["high_water"], 1022);
    assert!(one["cursor"].is_string());
    assert_eq!(one["result"]["effects"][0]["key"], "a-1");
    f.close(1);
    f.pending(2, "later");
    f.close(2);
    let two = f.page("output.list", a.clone(), 1, &one).unwrap();
    assert_eq!(two["high_water"], one["high_water"]);
    assert!(two.get("cursor").is_none());
    let e = &two["result"]["effects"][0];
    assert_eq!(e["key"], "z-1");
    assert_eq!(e["state"], "pending");
    for k in ["ack_seq", "acknowledged_at", "proof"] {
        assert!(e.get(k).is_none());
    }
    let old = f
        .page(
            "output.list",
            json!({"boundary":{"minute":1}}),
            50,
            &Value::Null,
        )
        .unwrap();
    assert_eq!(old["result"]["effects"][1], *e);
    assert_eq!(old["high_water"], 1022);
    let partial = f
        .page(
            "output.list",
            json!({"boundary":{"seq":1023}}),
            50,
            &Value::Null,
        )
        .unwrap();
    assert_eq!(partial["result"]["effects"][0]["state"], "acknowledged");
    assert_eq!(partial["result"]["effects"][1]["state"], "pending");
    assert_eq!(
        f.page("output.list", a, 1, &Value::Null).unwrap()["result"]["effects"],
        json!([])
    );
    assert_eq!(
        f.page("output.list", json!({"run":"missing"}), 1, &Value::Null)
            .unwrap_err(),
        "NOT_FOUND"
    );
}

#[test]
fn filtered_reads_seek_into_verified_parts_and_resume_on_active_suffix() {
    let mut f = Fixture::new();
    for m in [1, 2, 3] {
        f.pending(m, if m == 2 { "other" } else { "requested" });
        f.close(m);
    }
    f.pending(4, "requested");
    let a = json!({"run":"requested"});
    let first = f.page("output.list", a.clone(), 3, &Value::Null).unwrap();
    assert_eq!(first["result"]["effects"][2]["key"], "a-3");
    let second = f.page("output.list", a.clone(), 2, &first).unwrap();
    let retry = f.page("output.list", a.clone(), 2, &first).unwrap();
    assert_eq!(second["cursor"], retry["cursor"]);
    assert_eq!(second["result"], retry["result"]);
    assert_eq!(second["result"]["effects"][0]["key"], "z-3");
    assert_eq!(second["result"]["effects"][1]["key"], "a-4");
    let source = json!({"source":"inbox"});
    let mut receipts = f
        .page("source.inspect", source.clone(), 1, &Value::Null)
        .unwrap();
    assert_eq!(receipts["result"]["order"], json!(["v1.json"]));
    f.close(4);
    f.pending(5, "other");
    for m in 2..=4 {
        assert!(receipts["cursor"].is_string());
        receipts = f
            .page("source.inspect", source.clone(), 1, &receipts)
            .unwrap();
        assert_eq!(receipts["result"]["order"], json!([format!("v{m}.json")]));
        assert_eq!(receipts["high_water"], 4094);
    }
    assert!(receipts.get("cursor").is_none());
    let last = f.page("output.list", a, 500, &second).unwrap();
    assert_eq!(last["result"]["effects"].as_array().unwrap().len(), 1);
    assert_eq!(last["result"]["effects"][0]["key"], "z-4");
    assert_eq!(last["result"]["effects"][0]["state"], "pending");
    assert!(last.get("cursor").is_none());
}

#[test]
fn filtered_live_follow_and_finite_trace_use_the_same_old_boundaries() {
    let mut f = Fixture::new();
    for m in 1..=2 {
        f.pending(m, "one");
        f.close(m);
    }
    let a = json!({"filter":"decision"});
    let first = f.page("event.follow", a.clone(), 1, &Value::Null).unwrap();
    assert!(first["cursor"].is_string());
    assert_eq!(first["result"]["records"][0]["seq"], 1022);
    f.pending(3, "one");
    f.close(3);
    let second = f.page("event.follow", a, 1, &first).unwrap();
    assert_eq!(second["high_water"], 2048);
    assert_eq!(second["result"]["records"][0]["seq"], 2046);
    assert!(second.get("cursor").is_none());
    let next = second["result"]["next"].clone();
    let live = f
        .page(
            "event.follow",
            json!({"after":next,"filter":"decision"}),
            1,
            &Value::Null,
        )
        .unwrap();
    assert_eq!(live["result"]["records"][0]["seq"], 3070);
    assert_eq!(
        f.page(
            "event.follow",
            json!({"after":next,"filter":"capture"}),
            1,
            &Value::Null
        )
        .unwrap_err(),
        LOST
    );
    let finite = f
        .page(
            "trace.get",
            json!({"trace_id":"t-1023","boundary":{"minute":1}}),
            500,
            &Value::Null,
        )
        .unwrap();
    assert_eq!(finite["result"]["records"], json!([]));
    let trace = f
        .page(
            "trace.get",
            json!({"trace_id":"t-1023","correlation":"c-1"}),
            1,
            &Value::Null,
        )
        .unwrap();
    assert_eq!(trace["result"]["records"][0]["op"], "journal.ack");
    let initial = f
        .page("event.follow", json!({}), 500, &Value::Null)
        .unwrap();
    assert_eq!(initial["result"]["records"].as_array().unwrap().len(), 100);
}

#[test]
fn continuation_binds_policy_tail_and_archive_and_checks_consumed_bytes() {
    let mut f = Fixture::new();
    for m in 1..=2 {
        f.pending(m, "one");
        f.close(m);
    }
    f.pending(3, "one");
    let a = json!({"source":"inbox"});
    let first = f
        .page("source.inspect", a.clone(), 1, &Value::Null)
        .unwrap();
    assert!(first["cursor"].is_string());
    f.w["policy"] = json!(2);
    assert_eq!(
        f.page("source.inspect", a.clone(), 1, &first).unwrap_err(),
        LOST
    );
    f.w["policy"] = json!(1);
    let mut prior = json!("changed");
    std::mem::swap(&mut f.project()["captured"]["v3.json"]["hash"], &mut prior);
    assert_eq!(
        f.page("source.inspect", a.clone(), 1, &first).unwrap_err(),
        LOST
    );
    std::mem::swap(&mut f.project()["captured"]["v3.json"]["hash"], &mut prior);
    f.project()["_history"][1]["run"] = json!("moved");
    assert_eq!(
        f.page("source.inspect", a.clone(), 1, &first).unwrap_err(),
        LOST
    );
    f.project()["_history"][1]["run"] = json!("one");
    let path = f
        .root
        .join("history")
        .join(st(&f.s()["_history"][1]["digest"]));
    fs::write(path, b"invalid").unwrap();
    assert_eq!(
        f.page("source.inspect", a, 1, &first).unwrap_err(),
        "INTEGRITY"
    );
}

#[test]
fn rc2_identity_cursor_continues_after_first_rotation() {
    let mut f = Fixture::new();
    f.pending(1, "one");
    let q = json!({"op":"output.list","project":"P","args":{},"page":{"limit":1}});
    let view = View::open(&f.root, &f.w, f.s(), "owner", &q, 1022).unwrap();
    let rows = f.s()["effects"]
        .as_object()
        .unwrap()
        .values()
        .collect::<Vec<_>>();
    let mut rc2 = json!({});
    // Original v1 token construction. Changing the final anchor must fail
    // closed even when the MAC is valid for that different identity set.
    let range = view
        .slice(
            &rows,
            |e| json!([e["seq"], e["key"], e["state"]]),
            |e| bytes(e),
            SPACE,
            &mut rc2,
        )
        .unwrap();
    assert_eq!(range, 0..1);
    assert!(rc2["cursor"].is_string());
    let wrong = json!({"cursor":view.token(1,&hash(b"wrong identity"))});
    f.close(1);
    let second = f.page("output.list", json!({}), 1, &rc2).unwrap();
    assert_eq!(second["result"]["effects"][0]["key"], "z-1");
    assert_eq!(second["result"]["effects"][0]["state"], "pending");
    assert!(second.get("cursor").is_none());
    assert_eq!(
        f.page("output.list", json!({}), 1, &wrong).unwrap_err(),
        LOST
    );
}
