//! Logical load, not elapsed uptime. Generate with the real worker,
//! scheduler, evidence chain and local sink. Batch fixture checkpoints to
//! measure history reads independently of one fsync per external request.
use super::*;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

struct Home(PathBuf);
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn append_revision(root: &Path, s: &mut Value, n: usize) {
    let key = format!("row-{n}");
    // Distinct receipt instants, including multiple revisions in one second.
    let at = format!("2026-10-01T12:00:00.{n:06}Z");
    let input = json!({"schema":"bc.team-input/1","name":"summary","revision":key,"known_at":at,
        "corrects":null,"value":{"key":key,"text":format!("Report {n}. {}","scope ".repeat(260))}});
    s["seq"] = json!(num(&s["seq"]) + 1);
    let receipt = team::worker::admit(s, &key, input.clone(), &digest(&input)).unwrap();
    assert_eq!(receipt["disposition"], "accepted");
    let reply = team::worker::advance(root, s, &AtomicBool::new(false))
        .unwrap()
        .unwrap();
    assert_eq!(reply["status"], "complete", "{reply}");
    let id = format!("tr-{n}");
    assert_eq!(reply["run"], id);
    let chain = &s["team"]["runs"][&id]["chain"];
    assert_eq!(chain["status"], "placed", "{chain}");
    let dir = root.join("projects/P");
    let path = dir.join(format!("team/preview/{key}.json"));
    // Intentional local collisions remain unknown until human review.
    if n.is_multiple_of(7) {
        fs::write(&path, b"other").unwrap();
    }
    s["seq"] = json!(num(&s["seq"]) + 1);
    let ack = team::worker::acknowledge(&dir, s).unwrap().unwrap();
    let e = &s["team"]["effects"][st(&reply["effects"][0])];
    assert_eq!(e["attempts"].as_array().unwrap().len(), 1);
    if n.is_multiple_of(7) {
        assert_eq!(ack[0]["state"], "unknown");
        assert_eq!(fs::read(&path).unwrap(), b"other");
    } else {
        assert_eq!(ack[0]["state"], "delivered");
        assert_eq!(hash(&fs::read(&path).unwrap()), e["receipt"]["digest"]);
    }
}

fn query(args: Value) -> Value {
    json!({"api":1,"request_id":uid(),"project":"P","op":"team.inspect","args":args,"page":{"limit":500}})
}

fn read(root: &Path, db: &Database, w: &mut Value, q: &Value) -> Value {
    registry::envelope("team.inspect", q).unwrap();
    let r = execute(root, db, w, "owner", q).unwrap();
    assert_eq!(r["status"], "ok");
    assert!(r.to_string().len() <= registry::LIMIT - 4096);
    r
}

#[test]
fn worker_history_smoke() {
    exercise(15);
}

#[test]
#[ignore = "release-profile load, 5002 generated watch runs and local files"]
fn worker_history_past_the_wire_limit() {
    exercise(5001);
}

fn exercise(n: usize) {
    let start = Instant::now();
    let home = Home(std::env::temp_dir().join(uid()));
    let root = &home.0;
    let owner = Core::owner(root);
    let setup=owner.call("access.bootstrap",json!({"api":1,"op":"access.bootstrap","key":"setup","request_id":"new","args":{"policy":"practice","root":"practice-root"}}));
    assert_eq!(setup["status"], "ok", "{setup}");
    let guard = lock(root).unwrap();
    guard.try_lock().unwrap();
    let mut db = owner_database().open(root.join("owner.redb")).unwrap();
    let mut w = load(root, &db).unwrap();
    let mut draft = team::demo::starter();
    draft["project"] = json!("P");
    let mut sink = draft["team"]["nodes"][3].take();
    sink["in"]["summary"] = json!("input:summary");
    draft["team"]["inputs"] = json!([{"name":"summary","type":"bc.type/summary-1"}]);
    draft["team"]["nodes"] = json!([sink]);
    draft["team"]["outputs"] = json!([{"name":"preview","from":"preview.intent"}]);
    let mut s = project("P", team::api::resolve_draft(&draft).unwrap());
    install(root, &mut s, None).unwrap();
    s["lock"] = json!("team-v1");
    s["state"] = json!("Running");
    s["desired"] = json!("Running");
    s["mode"] = json!("continuous");
    s["generation"] = json!(1);
    s["run"] = json!("run-1");
    team::worker::bind(root, &mut s).unwrap();
    for idx in 1..=n {
        append_revision(root, &mut s, idx);
        if idx.is_multiple_of(1000) {
            eprintln!("runs={idx} elapsed_ms={}", start.elapsed().as_millis());
        }
    }
    w["projects"]["P"] = s;
    let requests = [
        query(json!({})),
        query(json!({"part":"effects"})),
        query(json!({"part":"pending"})),
    ];
    let first = requests.each_ref().map(|q| read(root, &db, &mut w, q));
    assert_eq!(first[0]["next"][0]["args"]["run"], format!("tr-{n}"));
    let exact = query(first[0]["next"][0]["args"].clone());
    let newest = read(root, &db, &mut w, &exact)["result"]["receipts"].take();
    let rc = &newest[0];
    assert_eq!(rc["digest"], team::engine::receipt_digest(rc));
    assert_eq!(rc["run"], format!("tr-{n}"));
    if n > 5000 {
        assert_eq!(first[0]["result"]["runs"].as_array().unwrap().len(), 500);
        assert!(first[1]["result"]["effects"].as_array().unwrap().len() < 500);
        assert!(first[1].to_string().len() > 1_025_000);
    }
    save(root, &db, &w).unwrap();
    append_revision(root, &mut w["projects"]["P"], n + 1);
    w["projects"]["P"]["state"] = json!("Stopped");
    w["projects"]["P"]["desired"] = json!("Stopped");
    save(root, &db, &w).unwrap();
    drop(w);
    // The fixture, unlike the installed CLI, compacts in the same process
    // after dropping a complete history. Release only unused allocator pages.
    reclaim_pages();
    let compacted = db.compact().unwrap();
    drop(db);
    let db = owner_database().open(root.join("owner.redb")).unwrap();
    let mut w = load(root, &db).unwrap();
    eprintln!(
        "reopened_after_compaction moved_pages={compacted} file_bytes={}",
        fs::metadata(root.join("owner.redb")).unwrap().len()
    );
    for (i, mut q) in requests.into_iter().enumerate() {
        let field = if i == 0 { "runs" } else { "effects" };
        let mut count = 0;
        let mut seen = BTreeSet::new();
        let mut r = first[i].clone();
        let mut total = 0;
        let mut max = 0;
        loop {
            count += 1;
            assert_eq!(r["high_water"], n);
            let rows = r["result"][field].as_array().unwrap();
            assert!(rows.len() <= 500);
            max = max.max(r.to_string().len());
            for row in rows {
                let id = st(&row["run"])
                    .strip_prefix("tr-")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                assert!(id <= n && seen.insert(id));
                if i == 0 {
                    assert_eq!(id, seen.len());
                }
                if i == 2 {
                    assert_eq!(row["state"], "unknown");
                }
                total += row.to_string().len();
            }
            let Some(cursor) = r.get("cursor") else {
                break;
            };
            q["page"]["cursor"] = cursor.clone();
            q["request_id"] = json!(uid());
            r = read(root, &db, &mut w, &q);
        }
        let expected = (1..=n)
            .filter(|k| i != 2 || k % 7 == 0)
            .collect::<BTreeSet<_>>();
        assert_eq!(seen, expected);
        if n > 5000 {
            assert!(total > registry::LIMIT);
        }
        eprintln!(
            "args={} items={} pages={count} peak_response_bytes={max} unpaged_row_bytes={total}",
            q["args"],
            seen.len()
        );
    }
    for id in [1, n / 2, n, n + 1] {
        let run = format!("tr-{id}");
        let q = query(json!({"run":run,"part":"receipts"}));
        let row = &read(root, &db, &mut w, &q)["result"]["receipts"][0];
        assert_eq!(row["run"], run);
        assert_eq!(row["digest"], team::engine::receipt_digest(row));
        let e = &read(
            root,
            &db,
            &mut w,
            &query(json!({"run":run,"part":"effects"})),
        )["result"]["effects"][0];
        assert_eq!(e["key"], format!("row-{id}"));
        assert_eq!(e["attempts"].as_array().unwrap().len(), 1);
    }
    let health = json!({"api":1,"op":"health.get","request_id":"check","project":"P","args":{}});
    assert_eq!(
        execute(root, &db, &mut w, "owner", &health).unwrap()["result"]["pending_effects"],
        (n + 1) / 7
    );
    drop(w);
    drop(db);
    drop(guard);
    let reopened = owner.call("team.inspect", exact);
    assert_eq!(reopened["result"]["receipts"], newest);
    eprintln!(
        "verified_runs={} elapsed_ms={}",
        n + 1,
        start.elapsed().as_millis()
    );
}
