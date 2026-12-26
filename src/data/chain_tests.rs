//! Evidence chain: vintages, lineage, counterexamples and durable governance.
use super::chain::*;
use super::tests::{Scratch, fictional};
use super::*;

fn t(minute: u64) -> Value {
    json!({"at": format!("2026-01-01T00:{minute:02}:00Z"), "zone": "UTC"})
}
fn obs(id: &str, value: i64, known: u64) -> Value {
    json!({"id":id,"family":"sense","body_schema":"bc.observation/1","project":"P",
        "producer":{"kind":"host","name":"test","version":"1"},
        "parents":[],"run":"demo","correlation":null,"tags":{"component":"pier-watch","release":"practice-v1"},
        "subject":"NorthPier-Day1/acts/final",
        "times":{"event":t(known.saturating_sub(1)),"received":t(known),"known":t(known)},
        "classification":{"/":"fictional"},"policy":"practice-v1",
        "rights":{"ref":"rights-0","purposes":["practice","learning"],"transfer":true,"train":false,"sell":false},
        "body":{"source":"Festival","measure":"acts","value":value,"status":"final"}})
}
fn ledger() -> Value {
    json!({"id":"P","seq":1,"ledger":{},"ledger_quarantine":{}})
}
fn step(s: &mut Value) {
    s["seq"] = json!(n(&s["seq"]) + 1);
}
fn add(s: &mut Value, r: Value) -> Value {
    let out = append(s, r).unwrap();
    step(s);
    out
}
fn decision(parents: &[&str], known: u64, verdict: &str) -> Value {
    let mut d = obs("dec-8", 0, known);
    d["family"] = json!("decide");
    d["body_schema"] = json!("bc.decision/1");
    d["parents"] = json!(parents);
    d["tags"]["outcome"] = json!("pending");
    d["body"] = json!({"event":"NorthPier-Day1","verdict":verdict,"reason":"agreed-final"});
    d.as_object_mut().unwrap().remove("subject");
    d
}

/// A two-vintage world: D (11 acts) known at minute 8, a decision that used
/// it, then a late correction to 10 acts known at minute 9.
fn two_vintages() -> Value {
    let mut s = ledger();
    add(&mut s, obs("obs-D", 11, 8));
    add(&mut s, decision(&["obs-D@1"], 8, "NO"));
    let mut fix = obs("obs-D", 10, 9);
    fix["rev"] = json!(2);
    fix["supersedes"] = json!("obs-D@1");
    fix["reason"] = json!("correction");
    fix["times"]["corrected"] = t(9);
    add(&mut s, fix);
    s
}

#[test]
fn a_late_correction_creates_a_second_queryable_vintage() {
    let s = two_vintages();
    let before = query(&s, &json!({"kind":"as_of","actor":"owner","project":"P","purpose":"practice","cutoff":"2026-01-01T00:08:00.000000Z"})).unwrap();
    let after = query(&s, &json!({"kind":"as_of","actor":"owner","project":"P","purpose":"practice","cutoff":"2026-01-01T00:09:00.000000Z"})).unwrap();
    let pick = |v: &Value, id: &str| {
        v["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .cloned()
            .unwrap()
    };
    assert_eq!(pick(&before, "obs-D")["rev"], 1);
    assert_eq!(pick(&before, "obs-D")["body"]["value"], 11);
    assert_eq!(pick(&after, "obs-D")["rev"], 2);
    assert_eq!(pick(&after, "obs-D")["body"]["value"], 10);
    // The decision is immutable: the later vintage never rewrites it.
    assert_eq!(pick(&before, "dec-8"), pick(&after, "dec-8"));
    assert_eq!(pick(&after, "dec-8")["parents"], json!(["obs-D@1"]));
    let v = query(&s, &json!({"kind":"vintages","id":"obs-D"})).unwrap();
    assert_eq!(v["vintages"].as_array().unwrap().len(), 2);
    assert_eq!(v["vintages"][1]["known"], "2026-01-01T00:09:00.000000Z");
    let prev = query(&s, &json!({"kind":"previous","id":"obs-D","rev":2})).unwrap();
    assert_eq!(prev["record"]["body"]["value"], 11);
    let why = query(&s, &json!({"kind":"why","id":"obs-D"})).unwrap();
    assert_eq!(why["changes"][0]["reason"], "correction");
    assert_eq!(why["changes"][0]["changed"], json!(["/body/value"]));
    let used = query(&s, &json!({"kind":"used_by","ref":"obs-D@1"})).unwrap();
    assert_eq!(used["records"][0]["ref"], "dec-8@1");
    let hit = query(&s, &json!({"kind":"affected","ref":"obs-D@1"})).unwrap();
    assert_eq!(hit["by_family"]["decide"], json!(["dec-8@1"]));
    assert_eq!(hit["releases"], json!(["practice-v1"]));
    assert_eq!(hit["superseded_basis"], json!(["dec-8@1"]));
}

#[test]
fn late_evidence_never_enters_an_earlier_view() {
    let mut s = two_vintages();
    // Event at minute 3, but nobody knew it until minute 12.
    let mut late = obs("obs-L", 9, 12);
    late["times"]["event"] = t(3);
    add(&mut s, late);
    let v = query(&s, &json!({"kind":"as_of","actor":"owner","project":"P","purpose":"practice","cutoff":"2026-01-01T00:10:00.000000Z"})).unwrap();
    assert!(
        v["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != "obs-L")
    );
    assert_eq!(v["excluded"]["not_yet_known"], 1);
    // A sequence boundary is a second, independent gate.
    let v = query(&s, &json!({"kind":"as_of","actor":"owner","project":"P","purpose":"practice","cutoff":"2026-01-01T00:59:00.000000Z","through_seq":1})).unwrap();
    assert_eq!(v["records"].as_array().unwrap().len(), 1);
}

#[test]
fn revoked_use_stops_eligible_use_and_reports_copies() {
    let mut s = two_vintages();
    note_copy(&mut s, "export", "first-export", 3).unwrap();
    let w = withdraw(
        &mut s,
        &json!({"target":"obs-D","purposes":["learning"],"reason":"owner withdrew learning use"}),
    )
    .unwrap();
    step(&mut s);
    assert_eq!(w["invalidated"], json!(["dec-8@1"]));
    assert_eq!(w["remaining_copies"][0]["name"], "first-export");
    assert_eq!(w["remaining_copies"][0]["independent"], true);
    let learning = query(&s, &json!({"kind":"as_of","actor":"scorer","project":"P","purpose":"learning","cutoff":"2026-01-01T00:59:00.000000Z"})).unwrap();
    assert!(
        learning["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != "obs-D" && r["id"] != "dec-8")
    );
    assert_eq!(learning["excluded"]["withdrawn"], 1);
    assert_eq!(learning["excluded"]["dependency_withdrawn"], 1);
    // Practice use was not withdrawn.
    let practice = query(&s, &json!({"kind":"as_of","actor":"owner","project":"P","purpose":"practice","cutoff":"2026-01-01T00:59:00.000000Z"})).unwrap();
    assert!(
        practice["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "obs-D")
    );
    // An unknown purpose is not a permitted purpose.
    let sale = query(&s, &json!({"kind":"as_of","actor":"x","project":"P","purpose":"sale","cutoff":"2026-01-01T00:59:00.000000Z"})).unwrap();
    assert_eq!(sale["records"], json!([]));
}

#[test]
fn foreign_project_and_conflicting_revision_are_refused_or_quarantined() {
    let mut s = two_vintages();
    let mut q = obs("obs-Q", 1, 9);
    q["project"] = json!("Q");
    assert_eq!(append(&mut s, q).unwrap_err(), "FOREIGN_PROJECT");
    assert_eq!(
        query(&s, &json!({"kind":"as_of","actor":"owner","project":"Q","purpose":"practice","cutoff":"2026-01-01T00:59:00.000000Z"})).unwrap_err(),
        "FOREIGN_PROJECT"
    );
    let mut orphan = decision(&["obs-Z@1"], 9, "YES");
    orphan["id"] = json!("dec-9");
    assert_eq!(append(&mut s, orphan).unwrap_err(), "MISSING_PARENT");
    let before = s["ledger"].clone();
    let mut fork = obs("obs-D", 12, 10);
    fork["rev"] = json!(2);
    fork["supersedes"] = json!("obs-D@1");
    fork["reason"] = json!("correction");
    let r = append(&mut s, fork.clone()).unwrap();
    assert_eq!(r["disposition"], "conflict");
    assert_eq!(s["ledger"], before);
    assert_eq!(s["ledger_quarantine"].as_object().unwrap().len(), 1);
    let mut gap = obs("obs-D", 12, 10);
    gap["rev"] = json!(4);
    gap["supersedes"] = json!("obs-D@3");
    gap["reason"] = json!("correction");
    assert_eq!(append(&mut s, gap).unwrap_err(), "REVISION_GAP");
}

#[test]
fn authorized_retries_deduplicate_by_scope_operation_and_source_revision() {
    let mut s = ledger();
    let mut r = obs("obs-C", 10, 6);
    r["dedupe"] =
        json!({"scope":"P","operation":"source.capture","source_revision":"Festival/C/1"});
    assert_eq!(add(&mut s, r.clone())["disposition"], "appended");
    // A retry from another delivery path, same scope, operation and source revision.
    let mut again = r.clone();
    again["times"]["received"] = t(7);
    again["times"]["known"] = t(7);
    assert_eq!(
        append(&mut s, again.clone()).unwrap()["disposition"],
        "duplicate"
    );
    assert_eq!(s["ledger"].as_object().unwrap().len(), 1);
    // Same key, changed content: never last-write-wins.
    let mut changed = r.clone();
    changed["id"] = json!("obs-C2");
    changed["body"]["value"] = json!(12);
    assert_eq!(append(&mut s, changed).unwrap()["disposition"], "conflict");
    assert_eq!(s["ledger"].as_object().unwrap().len(), 1);
}

#[test]
fn clocks_keep_zone_precision_and_deadline_semantics() {
    let x = time(&json!({"at":"2026-10-01T09:00:00-04:00","zone":"America/New_York"})).unwrap();
    assert_eq!(x["utc"], "2026-10-01T13:00:00.000000Z");
    assert_eq!(x["offset_minutes"], -240);
    assert_eq!(x["local"], "2026-10-01T09:00:00");
    assert_eq!(x["precision"], "second");
    assert_eq!(
        time(&json!({"at":"2026-10-01T09:00:00","zone":"America/New_York"})).unwrap_err(),
        "AMBIGUOUS_LOCAL_TIME"
    );
    assert_eq!(
        time(&json!({"at":"2026-02-29T00:00Z"})).unwrap_err(),
        "INVALID_TIME"
    );
    assert_eq!(
        time(&json!({"at":"2028-02-29T23:30+05:30"})).unwrap()["utc"],
        "2028-02-29T18:00:00.000000Z"
    );
    assert_eq!(
        time(&json!({"at":"2026-12-31T23:59:59.25-01:00"})).unwrap()["utc"],
        "2027-01-01T00:59:59.250000Z"
    );
    assert_eq!(
        time(&json!({"missing":"issuer did not publish"})).unwrap(),
        json!({"missing":"issuer did not publish"})
    );
    assert_eq!(time(&json!({"missing":""})).unwrap_err(), "INVALID_TIME");
    let close = json!({"at":time(&json!({"at":"2026-10-01T16:00:00Z"})).unwrap(),"inclusive":true});
    assert!(
        counts(
            &time(&json!({"at":"2026-10-01T16:00:00Z"})).unwrap(),
            &close
        )
        .unwrap()
    );
    assert!(
        !counts(
            &time(&json!({"at":"2026-10-01T16:30:00Z"})).unwrap(),
            &close
        )
        .unwrap()
    );
    let open = json!({"at":close["at"],"inclusive":false});
    assert!(
        !counts(
            &time(&json!({"at":"2026-10-01T12:00:00-04:00"})).unwrap(),
            &open
        )
        .unwrap()
    );
    // A published-after-received clock is kept, labelled and held for review.
    let mut s = ledger();
    let mut odd = obs("obs-O", 1, 5);
    odd["times"]["published"] = t(7);
    assert_eq!(
        append(&mut s, odd).unwrap()["review"],
        json!(["PUBLISHED_AFTER_RECEIVED"])
    );
}

#[test]
fn bounded_selection_by_dimension_and_cursor() {
    let mut s = ledger();
    for i in 0..30u64 {
        let mut r = obs(&format!("obs-{i}"), i as i64, 1 + i % 50);
        r["tags"]["error"] = json!(if i % 3 == 0 { "stale-input" } else { "none" });
        add(&mut s, r);
    }
    let page = query(
        &s,
        &json!({"kind":"select","project":"P","error":"stale-input","limit":4}),
    )
    .unwrap();
    assert_eq!(page["records"].as_array().unwrap().len(), 4);
    assert_eq!(page["truncated"], true);
    let rest = query(&s, &json!({"kind":"select","project":"P","error":"stale-input","limit":500,"next":page["next"]})).unwrap();
    assert_eq!(rest["records"].as_array().unwrap().len(), 6);
    assert_eq!(rest["truncated"], false);
    assert_eq!(
        query(&s, &json!({"kind":"select","project":"P","limit":501})).unwrap_err(),
        "LIMIT"
    );
}

#[test]
fn tombstones_invalidations_and_omissions_survive_export_restore_and_index_rebuild() {
    let a = Scratch::new();
    let b = Scratch::new();
    let mut s = fictional(&a.0);
    // The approved correction E (supersedes D) and the late H arrive at minute 9.
    for alias in ["E", "H"] {
        let row = crate::domain::scenario(alias).unwrap();
        crate::domain::capture(&mut s, alias, row.clone(), &digest(&row)).unwrap();
    }
    crate::domain::decide(&mut s, 9).unwrap();
    let base = n(&s["seq"]);
    let report = backfill(&mut s).unwrap();
    assert!(report["appended"].as_u64().unwrap() >= 10, "{report}");
    assert_eq!(
        backfill(&mut s).unwrap()["appended"],
        0,
        "adapters are idempotent"
    );
    // E is a separate record that supersedes D with the same logical subject.
    let used = query(&s, &json!({"kind":"used_by","ref":"obs-Festival-D-1@1"})).unwrap();
    assert!(
        used["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["ref"] == "dec-d-8@1"),
        "{used}"
    );
    let e = query(&s, &json!({"kind":"why","id":"obs-Festival-E-1"})).unwrap();
    assert_eq!(e["supersedes"], "obs-Festival-D-1@1");
    // Retract A, withdraw transfer of F, then snapshot, export and import.
    let mut tomb = record_ref(&s, "obs-FanBlog-A-1").unwrap();
    tomb["rev"] = json!(2);
    tomb["supersedes"] = json!("obs-FanBlog-A-1@1");
    tomb["reason"] = json!("retraction");
    tomb["tombstone"] = json!(true);
    tomb["body"] = json!({});
    tomb["times"]["known"] = t(30);
    // A retraction is a new operation, so it does not reuse the source's retry key.
    for k in ["digest", "seq", "dedupe"] {
        tomb.as_object_mut().unwrap().remove(k);
    }
    assert_eq!(append(&mut s, tomb).unwrap()["disposition"], "appended");
    withdraw(&mut s, &json!({"target":"obs-HarborDesk-F-1","purposes":["transfer"],"reason":"no export of this source"})).unwrap();
    assert!(n(&s["seq"]) >= base);
    // The restored index must equal the index of exactly what was exported.
    let (exported, losses) = portable(&s).unwrap();
    assert!(losses.contains(&"no-transfer-obs-HarborDesk-F-1".to_string()));
    let before_index = index_digest(&exported).unwrap();
    assert_ne!(
        before_index,
        index_digest(&s).unwrap(),
        "omitted records drop their dimensions"
    );
    let first = handle(
        "snapshot.create",
        &json!({"purpose":"practice"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    assert!(
        first["excluded"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x == "no-transfer-obs-HarborDesk-F-1"),
        "{first}"
    );
    let check = handle(
        "snapshot.verify",
        &json!({"snapshot":first["snapshot"],"depth":"semantic"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    handle(
        "project.export",
        &json!({"snapshot":first["snapshot"],"dest":"transfer","purpose":"practice"}),
        &mut s,
        &a.0,
    )
    .unwrap();
    let signer = read(&a.0.join(".data/public"), 32).unwrap();
    fs::rename(a.0.join("files"), b.0.join("files")).unwrap();
    put(&b.0.join(".data/trust").join(hex(&signer)), &signer, false).unwrap();
    put(
        &b.0.join(".data/current")
            .join(hex(&signer))
            .join(sha(&first["manifest"]).unwrap()),
        check["withdrawal_check"].to_string().as_bytes(),
        false,
    )
    .unwrap();
    let copy = handle(
        "project.import",
        &json!({"source":"transfer","dest":"P2","bindings":[]}),
        &mut json!({}),
        &b.0,
    )
    .unwrap();
    let p = &copy["_project"];
    assert_eq!(copy["status"], "partial");
    // The tombstone and the invalidation it caused travel as records.
    assert_eq!(p["ledger"]["obs-FanBlog-A-1@2"]["tombstone"], true);
    let omitted = &p["ledger"]["obs-HarborDesk-F-1@1"];
    assert_eq!(omitted["omitted"]["reason"], "no-transfer");
    assert!(omitted.get("body").is_none());
    assert_eq!(
        omitted["digest"],
        s["ledger"]["obs-HarborDesk-F-1@1"]["digest"]
    );
    // Indexes are rebuilt from records, never copied.
    assert!(p.get("ledger_index").is_none());
    assert_eq!(index_digest(p).unwrap(), before_index);
    let late = query(p, &json!({"kind":"as_of","actor":"owner","project":"P","purpose":"practice","cutoff":"2026-01-01T00:59:00.000000Z"})).unwrap();
    assert!(
        late["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != "obs-FanBlog-A-1")
    );
    assert_eq!(late["excluded"]["retracted"], 1);
    assert_eq!(late["excluded"]["omitted"], 1);
}

// ---------------------------------------------------------------- R7 team records

fn team_input(revision: &str, known: &str, corrects: Value) -> Value {
    json!({"schema":"bc.team-input/1","name":"clauses_v1","revision":revision,"known_at":known,
        "value":{"contract":"a","closes":"2026-10-01T16:00:00Z"},"corrects":corrects})
}
fn receipt(node: &str, version: &str, digest: &str) -> Value {
    json!({"schema":"bc.node-receipt/1","run":"tr-3","node":node,"seq":14,"status":"ok","outcome":"called",
        "input_hash":"1".repeat(64),"cache_key":"2".repeat(64),
        "pin":{"package":format!("sloppy-stakes/{node}"),"version":version,"kind":"builtin"},
        "output_digest":"3".repeat(64),"outputs":{},"reasons":[],"unknowns":[],"absent":{},"missing":[],"late":[],
        "cached_from":null,"attempts":[{"attempt":1,"outcome":"ok","duration_us":120}],
        "virtual_start_ms":0,"virtual_end_ms":5,"digest":digest})
}
fn intent(state: &str, fingerprint: &str) -> Value {
    json!({"schema":"bc.effect-intent/1","intent":"a".repeat(64),"kind":"project_preview",
        "scope":"P/report-node/project_preview","key":"report-2026-10-01","fingerprint":fingerprint,
        "payload":{"text":"fictional preview"},"run":"tr-3","node":"report-node","state":state,
        "receipt":null,"attempts":[]})
}
fn team_run(receipts: &[&str], status: &str) -> Value {
    json!({"schema":"bc.team-run/1","run":"tr-3","project":"P","revision":"R2","plan_digest":"4".repeat(64),
        "graph_digest":"5".repeat(64),"mode":"replay","cutoff":"2026-10-01T14:00:00.000000Z",
        "logical_at":"2026-10-01T14:00:00.000000Z","inputs_digest":"6".repeat(64),"status":status,
        "inputs":[{"name":"clauses_v1","revision":"in-2","digest":"c".repeat(64)}],
        "outputs":{},"missing":[],"retry_scope":[],"commit":{"from":12,"to":16},"receipts":receipts,
        "effects":["a".repeat(64)],"rejected":[],"checkpoint":null,"accounting":{},"of":null,"overrides":null,
        "hypothetical":false})
}
fn ctx(known: &str) -> Value {
    json!({"known":known,"inputs":[{"name":"clauses_v1","revision":"in-2"}],
        "rights":{"ref":"team-policy","purposes":["practice","learning"],"transfer":true,"train":false,"sell":false},
        "classification":{"/":"fictional"}})
}
fn team(s: &mut Value, rec: Value, c: &Value) -> Value {
    let out = append_team(s, &rec, c).unwrap();
    step(s);
    out
}

#[test]
fn team_runtime_records_travel_through_the_one_record_shape() {
    let mut s = ledger();
    let src = json!({"rights":{"ref":"fixture","purposes":["practice","learning"],"transfer":true,"train":false,"sell":false},
        "classification":{"/":"fictional"}});
    // Unknown rights refuse use: an input needs its rights from the caller.
    assert_eq!(
        append_team(
            &mut s,
            &team_input("in-1", "2026-10-01T00:00:00.000000Z", Value::Null),
            &json!({})
        )
        .unwrap_err(),
        "RIGHTS_UNCLEAR"
    );
    let a = team(
        &mut s,
        team_input("in-1", "2026-10-01T00:00:00.000000Z", Value::Null),
        &src,
    );
    assert_eq!(a["ref"], "ti-clauses_v1-in-1@1");
    let b = team(
        &mut s,
        team_input("in-2", "2026-10-01T13:00:00.000000Z", json!("in-1")),
        &src,
    );
    assert_eq!(b["ref"], "ti-clauses_v1-in-2@1");
    // Arrival again is a duplicate (dedupe by name and revision).
    assert_eq!(
        team(
            &mut s,
            team_input("in-2", "2026-10-01T13:00:00.000000Z", json!("in-1")),
            &src
        )["disposition"],
        "duplicate"
    );
    let corr = query(&s, &json!({"kind":"why","id":"ti-clauses_v1-in-2"})).unwrap();
    assert_eq!(corr["supersedes"], "ti-clauses_v1-in-1@1");
    // Runs at a cutoff use the latest revision known by then, per input name.
    let at = |c: &str| {
        query(
            &s,
            &json!({"kind":"select","project":"P","subject":"input/clauses_v1","cutoff":c}),
        )
        .unwrap()["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(at("2026-10-01T12:00:00.000000Z"), ["ti-clauses_v1-in-1"]);
    assert_eq!(
        at("2026-10-01T14:00:00.000000Z"),
        ["ti-clauses_v1-in-1", "ti-clauses_v1-in-2"]
    );
    let c = ctx("2026-10-01T14:00:05.000000Z");
    let r1 = team(&mut s, receipt("read", "1.0.0", &"7".repeat(64)), &c);
    let r2 = team(&mut s, receipt("change", "1.2.0", &"8".repeat(64)), &c);
    assert_eq!(r1["ref"], "nr-tr-3-read@1");
    assert_eq!(r2["ref"], "nr-tr-3-change@1");
    let i1 = team(&mut s, intent("intended", &"9".repeat(64)), &c);
    let iid = format!("ei-{}", &"a".repeat(40));
    assert_eq!(i1["ref"], format!("{iid}@1"));
    // A run that lists a receipt the chain has not seen is refused.
    assert_eq!(
        append_team(
            &mut s,
            &team_run(&[&"7".repeat(64), &"f".repeat(64)], "complete"),
            &c
        )
        .unwrap_err(),
        "MISSING_PARENT"
    );
    let mut bare = c.clone();
    bare.as_object_mut().unwrap().remove("inputs");
    let mut unknown_input = team_run(&[&"7".repeat(64), &"8".repeat(64)], "complete");
    unknown_input["inputs"][0]["revision"] = json!("in-9");
    assert_eq!(
        append_team(&mut s, &unknown_input, &bare).unwrap_err(),
        "MISSING_PARENT"
    );
    let run = team(
        &mut s,
        team_run(&[&"7".repeat(64), &"8".repeat(64)], "complete"),
        &bare,
    );
    assert_eq!(run["ref"], "run-tr-3@1");
    let rec = record_ref(&s, "run-tr-3").unwrap();
    assert_eq!(rec["family"], "decide");
    assert_eq!(
        rec["tags"],
        json!({"component":"team","release":"R2","outcome":"complete"})
    );
    assert_eq!(
        rec["parents"],
        json!([
            "ti-clauses_v1-in-2@1",
            "nr-tr-3-read@1",
            "nr-tr-3-change@1",
            format!("{iid}@1")
        ])
    );
    assert_eq!(
        rec["times"]["effective"]["utc"],
        "2026-10-01T14:00:00.000000Z"
    );
    let rr = record_ref(&s, "nr-tr-3-change").unwrap();
    assert_eq!(rr["family"], "decide");
    assert_eq!(
        rr["tags"],
        json!({"component":"change","release":"1.2.0","outcome":"called"})
    );
    let ir = record_ref(&s, &iid).unwrap();
    assert_eq!(ir["family"], "act");
    assert_eq!(ir["tags"]["component"], "report-node");
    assert_eq!(ir["tags"]["outcome"], "intended");
    // Delivery is a new vintage of the same intent; the old state stays queryable.
    let d = team(
        &mut s,
        intent("delivered", &"9".repeat(64)),
        &ctx("2026-10-01T14:00:09.000000Z"),
    );
    assert_eq!(d["ref"], format!("{iid}@2"));
    assert_eq!(
        team(&mut s, intent("delivered", &"9".repeat(64)), &c)["disposition"],
        "duplicate"
    );
    let why = query(&s, &json!({"kind":"why","id":iid})).unwrap();
    assert_eq!(why["changes"][0]["reason"], "transition");
    assert!(
        why["changes"][0]["changed"]
            .as_array()
            .unwrap()
            .contains(&json!("/body/state"))
    );
    let was = query(
        &s,
        &json!({"kind":"known_at","id":iid,"at":"2026-10-01T14:00:06.000000Z"}),
    )
    .unwrap();
    assert_eq!(was["record"]["body"]["state"], "intended");
    // A different payload under a reused key is quarantined, never a new vintage.
    let reused = append_team(&mut s, &intent("intended", &"b".repeat(64)), &c).unwrap();
    assert_eq!(reused["disposition"], "conflict");
    assert_eq!(reused["reason"], "KEY_REUSED");
    // Bounded selection by the R7 tags.
    let by = |k: &str, v: &str| {
        query(&s, &json!({"kind":"select","project":"P",k:v})).unwrap()["total"].clone()
    };
    assert_eq!(by("component", "change"), 1);
    assert_eq!(by("release", "1.0.0"), 1);
    assert_eq!(by("outcome", "delivered"), 1);
    // Withdrawing the input for learning reaches every team record built on it.
    let w = withdraw(&mut s, &json!({"target":"ti-clauses_v1-in-2","purposes":["learning"],"reason":"source withdrew learning use"})).unwrap();
    let hit: Vec<&str> = w["invalidated"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for r in ["nr-tr-3-read@1", "nr-tr-3-change@1", "run-tr-3@1"] {
        assert!(hit.contains(&r), "{r} not invalidated: {hit:?}");
    }
    let v = query(&s, &json!({"kind":"as_of","project":"P","actor":"owner","purpose":"learning","cutoff":"2026-10-02T00:00:00.000000Z"})).unwrap();
    assert!(
        v["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] == "ti-clauses_v1-in-1"),
        "{v}"
    );
    // The same records under the project the record names, never another.
    let mut foreign = team_run(&[&"7".repeat(64)], "complete");
    foreign["project"] = json!("other");
    assert_eq!(
        append_team(&mut s, &foreign, &c).unwrap_err(),
        "FOREIGN_PROJECT"
    );
}

/// R7 against the runtime's own compiled plan (W02 fixture deadline-team.json):
/// real node order, pins and input classes, the flagship cutoff, R17 inputs.
#[test]
fn team_records_from_the_compiled_deadline_plan_keep_pins_and_lineage() {
    let fixture: Value =
        serde_json::from_str(include_str!("../team/fixtures/deadline-team.json")).unwrap();
    let plan = &fixture["expect"]["ok"]["plan"];
    let mut s = ledger();
    let mut used = vec![];
    for (i, input) in plan["inputs"].as_array().unwrap().iter().enumerate() {
        let name = input["name"].as_str().unwrap();
        let rec = json!({"schema":"bc.team-input/1","name":name,"revision":i + 1,
            "known_at":"2026-10-01T13:00:00.000000Z","value":{},"corrects":null});
        let ctx = json!({"rights":{"ref":"fixture","purposes":[input["purpose"]],"transfer":true,"train":false,"sell":false},
            "classification":{"/":input["classification"]}});
        assert_eq!(team(&mut s, rec, &ctx)["disposition"], "appended");
        used.push(json!({"name":name,"revision":i + 1,"digest":"d".repeat(64)}));
    }
    let ctx = json!({"known":"2026-10-01T14:00:01.000000Z","inputs":used});
    let mut digests = vec![];
    for (i, node) in plan["order"].as_array().unwrap().iter().enumerate() {
        let node = node.as_str().unwrap();
        let mut rec = receipt(node, "0.0.0", &format!("{:064x}", i + 1));
        rec["pin"] = plan["nodes"][node]["pin"].clone();
        digests.push(rec["digest"].clone());
        team(&mut s, rec, &ctx);
    }
    let mut run = team_run(&[], "complete");
    run["receipts"] = json!(digests);
    run["effects"] = json!([]);
    run["inputs"] = json!(used);
    run["plan_digest"] = plan["plan_digest"].clone();
    run["graph_digest"] = plan["graph_digest"].clone();
    run["cutoff"] = plan["cutoff"].clone();
    assert_eq!(
        team(&mut s, run, &json!({"known":"2026-10-01T14:00:02.000000Z"}))["ref"],
        "run-tr-3@1"
    );
    let r = record_ref(&s, "run-tr-3").unwrap();
    assert_eq!(r["times"]["effective"]["utc"], plan["cutoff"]);
    let parents: Vec<&str> = r["parents"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        parents,
        [
            "ti-clauses_v1-1@1",
            "ti-clauses_v2-2@1",
            "ti-timeline-3@1",
            "nr-tr-3-read@1",
            "nr-tr-3-change@1",
            "nr-tr-3-equivalence@1",
            "nr-tr-3-historical@1"
        ]
    );
    for node in plan["order"].as_array().unwrap() {
        let node = node.as_str().unwrap();
        let x = record_ref(&s, &format!("nr-tr-3-{node}")).unwrap();
        assert_eq!(x["tags"]["component"], node);
        assert_eq!(x["tags"]["release"], plan["nodes"][node]["pin"]["version"]);
        assert_eq!(x["body"]["pin"], plan["nodes"][node]["pin"]);
    }
    let input = record_ref(&s, "ti-clauses_v1-1").unwrap();
    assert_eq!(input["classification"], json!({"/":"fictional"}));
    assert_eq!(input["rights"]["purposes"], json!(["review"]));
    // "What used clauses_v2?" reaches its receipts and the run.
    let used_by = query(&s, &json!({"kind":"used_by","ref":"ti-clauses_v2-2@1"})).unwrap();
    assert_eq!(used_by["total"], 5);
}
