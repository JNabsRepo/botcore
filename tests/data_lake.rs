//! The evidence chain through the public wire: `lake.append`, `lake.query`
//! and `lake.withdraw`. Every reply is validated against the declared
//! contract by `common::Session::cli`. Values come from the shared flagship
//! fixture (contracts/flagship-deadline-fixture.json, copied unchanged).
mod common;
#[allow(dead_code)]
#[path = "../tools/lake_reader.rs"]
mod reader;
use common::Session;
use serde_json::{Value as V, json};
use std::process::Command;

const FIXTURE: &str = include_str!("data_fixtures/flagship-deadline-fixture.json");

/// "2026-10-01T17:00:00Z" -> the wire's canonical "2026-10-01T17:00:00.000000Z".
fn canon(t: &str) -> String {
    assert!(t.len() == 20 && t.ends_with('Z'), "{t}");
    format!("{}.000000Z", &t[..19])
}

/// One revision of the fictional reviewed terms for contract `c`.
fn terms(project: &str, c: &str, rev: u64, closes: &str, published: &str, known: &str) -> V {
    let mut r = json!({
        "id": format!("terms-{c}"), "rev": rev, "family": "sense", "body_schema": "ss.terms/1",
        "project": project,
        "producer": {"kind": "person", "name": "fictional reviewed terms", "version": "1"},
        "subject": format!("contract-{c}/close"),
        "times": {"published": {"at": published}, "received": {"at": known}, "known": {"at": known}},
        "deadline": {"at": {"at": closes, "zone": "UTC"}, "inclusive": true},
        "classification": {"/": "fictional"}, "policy": "flagship-fixture/1",
        "rights": {"ref": "fixture", "purposes": ["practice", "verification"], "transfer": true, "train": false, "sell": false},
        "body": {"contract": c, "closes": closes, "rule": "event at or before closing instant"}
    });
    if rev > 1 {
        r["supersedes"] = json!(format!("terms-{c}@{}", rev - 1));
    }
    r
}

fn append(x: &mut Session, record: &V) -> V {
    x.call("lake.append", json!({ "record": record }))
}

fn deadline(x: &mut Session, id: &str, event: &str, cutoff: &str) -> V {
    x.call(
        "lake.query",
        json!({"kind":"deadline","id":id,"at":event,"cutoff":cutoff}),
    )
}

#[test]
fn flagship_deadline_answers_follow_knowledge_time_not_publication_time() {
    let f: V = serde_json::from_str(FIXTURE).unwrap();
    let ex = &f["examples"];
    let corr = &f["extension"]["correction_a"];
    let mut x = Session::new();
    x.setup();
    let p = x.project.clone();
    // The fixture does not say when the original terms became known; it only
    // says they were known at the earliest cutoff (12:00Z). 00:00Z is used.
    let original = "2026-10-01T00:00:00Z";
    let a1 = terms(
        &p,
        "a",
        1,
        ex["old_a"].as_str().unwrap(),
        original,
        original,
    );
    let b1 = terms(&p, "b", 1, ex["b"].as_str().unwrap(), original, original);
    let rk = ex["revision_known"].as_str().unwrap();
    let mut a2 = terms(&p, "a", 2, ex["new_a"].as_str().unwrap(), rk, rk);
    a2["reason"] = json!("restatement");
    let mut a3 = terms(
        &p,
        "a",
        3,
        corr["restores_close"].as_str().unwrap(),
        corr["published"].as_str().unwrap(),
        corr["known"].as_str().unwrap(),
    );
    a3["reason"] = json!("correction");
    a3["body"]["correction"] = corr["id"].clone();
    a3["body"]["says"] = corr["says"].clone();
    a3["dedupe"] =
        json!({"scope": p, "operation": "fixture.correction/1", "source_revision": corr["id"]});
    for r in [&a1, &b1, &a2] {
        assert_eq!(append(&mut x, r)["disposition"], "appended");
    }
    let event = canon(ex["illustrative_event"].as_str().unwrap());
    // The chosen cutoff, answered before the correction exists.
    let chosen = canon("2026-10-01T14:00:00Z");
    let before = deadline(&mut x, "terms-a", &event, &chosen);
    assert_eq!(before["ref"], "terms-a@2");
    assert_eq!(before["counts"], false);
    assert_eq!(before["later_revisions"], json!([]));
    let added = append(&mut x, &a3);
    assert_eq!(added["disposition"], "appended");
    assert_eq!(added["ref"], "terms-a@3");
    // Map the chain's refs onto the fixture's names for later evidence.
    let name = |r: &V| match r.as_str().unwrap() {
        "terms-a@2" => format!("revision known {rk}"),
        "terms-a@3" => corr["id"].as_str().unwrap().to_owned(),
        other => panic!("unexpected later revision {other}"),
    };
    for row in f["extension"]["cutoffs"].as_array().unwrap() {
        let cutoff = canon(row["cutoff"].as_str().unwrap());
        let a = deadline(&mut x, "terms-a", &event, &cutoff);
        let b = deadline(&mut x, "terms-b", &event, &cutoff);
        assert_eq!(
            a["deadline"]["at"]["utc"],
            canon(row["a_closes"].as_str().unwrap()),
            "{cutoff}"
        );
        assert_eq!(
            b["deadline"]["at"]["utc"],
            canon(row["b_closes"].as_str().unwrap()),
            "{cutoff}"
        );
        assert_eq!(a["counts"], row["event_1630_counts"]["a"], "{cutoff}");
        assert_eq!(b["counts"], row["event_1630_counts"]["b"], "{cutoff}");
        let differ = a["deadline"]["at"]["utc"] != b["deadline"]["at"]["utc"];
        let answer = if differ {
            "deadlines differ"
        } else {
            "no deadline difference known"
        };
        assert_eq!(answer, row["answer"], "{cutoff}");
        let later: Vec<String> = a["later_revisions"]
            .as_array()
            .unwrap()
            .iter()
            .map(name)
            .collect();
        assert_eq!(json!(later), row["later_evidence"], "{cutoff}");
        assert_eq!(b["later_revisions"], json!([]));
        // The same cutoff through the knowledge-time question W04 asked for.
        let k = x.call(
            "lake.query",
            json!({"kind":"known_at","id":"terms-a","at":cutoff}),
        );
        assert_eq!(k["record"]["deadline"], a["deadline"], "{cutoff}");
        assert_eq!(k["later_revisions"], a["later_revisions"]);
        // And through the whole-view question: both ids known, one row each.
        let v = x.call(
            "lake.query",
            json!({"kind":"as_of","actor":"owner","purpose":"practice","cutoff":cutoff}),
        );
        assert_eq!(v["excluded"]["not_yet_known"], 0);
        let rows = v["records"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let ra = rows.iter().find(|r| r["id"] == "terms-a").unwrap();
        assert_eq!(format!("terms-a@{}", ra["rev"]), a["ref"].as_str().unwrap());
    }
    // Invariant: the chosen cutoff's answer did not change when later evidence arrived.
    let after = deadline(&mut x, "terms-a", &event, &chosen);
    for k in ["ref", "deadline", "event", "cutoff", "counts"] {
        assert_eq!(after[k], before[k], "{k}");
    }
    assert_eq!(after["later_revisions"], json!(["terms-a@3"]));
    // Published 08:40Z, known 09:00Z: at 08:50Z the correction exists but is not known.
    let pub_not_known = canon("2026-10-02T08:50:00Z");
    let at = x.call(
        "lake.query",
        json!({"kind":"known_at","id":"terms-a","at":pub_not_known}),
    );
    assert_eq!(at["record"]["rev"], 2);
    assert_eq!(at["record"]["times"]["published"]["utc"], canon(rk));
    let v = x.call(
        "lake.query",
        json!({"kind":"as_of","actor":"owner","purpose":"practice","cutoff":pub_not_known}),
    );
    let ra = v["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "terms-a")
        .unwrap()
        .clone();
    assert_eq!(ra["rev"], 2);
    assert!(ra.get("_view").is_none(), "{ra}");
    // "What did the previous version say?" and "why did this change?"
    let prev = x.call(
        "lake.query",
        json!({"kind":"previous","id":"terms-a","rev":3}),
    );
    assert_eq!(prev["relation"], "revision");
    assert_eq!(
        prev["record"]["deadline"]["at"]["utc"],
        canon(ex["new_a"].as_str().unwrap())
    );
    let why = x.call("lake.query", json!({"kind":"why","id":"terms-a"}));
    let changes = why["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[1]["reason"], "correction");
    assert_eq!(changes[1]["known"], canon(corr["known"].as_str().unwrap()));
    assert!(
        changes[1]["changed"]
            .as_array()
            .unwrap()
            .contains(&json!("/deadline/at/utc"))
    );
    let vint = x.call("lake.query", json!({"kind":"vintages","id":"terms-a"}));
    assert_eq!(vint["vintages"].as_array().unwrap().len(), 3);
    // An authorized retry under a new key is a duplicate, not a new vintage.
    assert_eq!(append(&mut x, &a3)["disposition"], "duplicate");
    // The same revision with different content is quarantined, never placed.
    let mut fork = a3.clone();
    fork["body"]["closes"] = json!("2026-10-01T18:00:00Z");
    fork.as_object_mut().unwrap().remove("dedupe");
    let c = append(&mut x, &fork);
    assert_eq!(c["disposition"], "conflict");
    assert!(c["quarantine"].is_string());
    // A record naming another project is refused.
    let mut foreign = terms("other", "c", 1, "2026-10-01T17:00:00Z", original, original);
    foreign["subject"] = json!("contract-c/close");
    let refused = x.raw("lake.append", json!({ "record": foreign }));
    assert_eq!(refused["error"]["code"], "FOREIGN_PROJECT", "{refused}");
    let ix = x.call("lake.query", json!({"kind":"index"}));
    assert_eq!(ix["record_count"], 4);
    assert_eq!(ix["id_count"], 2);
    assert_eq!(ix["quarantined"], 1);
    eprintln!(
        "flagship cutoffs=4 later_evidence=fixture invariant=held index={}",
        ix["index_digest"]
    );
}

fn snapshot(x: &mut Session) -> V {
    let reply = x.raw("snapshot.create", json!({"purpose":"practice"}));
    assert_eq!(reply["status"], "ok", "{reply}");
    reply["result"].clone()
}

/// R9: the same independent reader verifies old lake rows (observations,
/// decisions, effects) and the new chain records from one snapshot. A
/// later transfer withdrawal makes the next copy partial by law: the reader
/// refuses it as incomplete, and a restore comes back inactive with the
/// withdrawal and the lawful omission still in force.
#[test]
fn old_lake_rows_and_chain_records_share_one_reader_and_restore_inactive() {
    let mut x = Session::new();
    x.setup();
    x.start("practice");
    x.until6();
    x.stop();
    let p = x.project.clone();
    let back = x.call("lake.append", json!({"adapter":"core/1"}));
    assert!(back["appended"].as_u64().unwrap() > 0, "{back}");
    assert_eq!(back["conflicts"], 0);
    // Running the adapter again adds nothing: retries dedupe by source revision.
    let again = x.call("lake.append", json!({"adapter":"core/1"}));
    assert_eq!(again["appended"], 0);
    assert_eq!(again["duplicates"], back["appended"]);
    let unknown = x.raw("lake.append", json!({"adapter":"core/2"}));
    assert_eq!(unknown["error"]["code"], "UNSUPPORTED_VERSION", "{unknown}");
    let sel = x.call(
        "lake.query",
        json!({"kind":"select","family":"sense","limit":500}),
    );
    let first = sel["records"][0]["id"].as_str().unwrap().to_owned();
    let first_ref = format!("{first}@1");
    let note = json!({"id":"note-1","family":"interpret","body_schema":"ss.note/1","project":p,
        "producer":{"kind":"agent","name":"fictional analyst","version":"1"},"parents":[first_ref],
        "times":{"known":{"at":"2026-10-01T15:00:00Z"}},"classification":{"/":"fictional"},"policy":"practice-v1",
        "rights":{"ref":"owner","purposes":["practice","learning","transfer"],"transfer":true,"train":false,"sell":false},
        "body":{"says":"fictional reading of one observation"}});
    assert_eq!(
        x.call("lake.append", json!({"record":note}))["disposition"],
        "appended"
    );
    let used = x.call("lake.query", json!({"kind":"used_by","ref":first_ref}));
    assert!(
        used["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "note-1"),
        "{used}"
    );
    // Withdraw learning use: the copy stays whole, the withdrawal and its
    // invalidation are records in the chain.
    let w = x.apply(
        "lake.withdraw",
        json!({"target":first,"purposes":["learning"],"reason":"owner withdrew learning use"}),
    );
    assert_eq!(w["next_snapshot_omits"], false);
    assert!(
        w["invalidated"]
            .as_array()
            .unwrap()
            .contains(&json!("note-1@1")),
        "{w}"
    );
    let index = x.call("lake.query", json!({"kind":"index"}));
    let snap = snapshot(&mut x);
    let v = x.call(
        "snapshot.verify",
        json!({"snapshot":snap["snapshot"],"depth":"semantic"}),
    );
    assert_eq!(v["integrity"], "verified");
    let b = x.apply(
        "backup.create",
        json!({"snapshot":snap["snapshot"],"dest":"copy"}),
    );
    assert_eq!(b["verified"], true);
    let decoded = reader::decode_for_test(&x.root.join("files/copy"), &snap);
    assert_eq!(decoded["state_root"], v["state_root"]);
    assert!(
        decoded["inputs"]["accepted"].as_u64().unwrap() > 0,
        "{decoded}"
    );
    assert!(
        decoded["decisions_replayed"].as_u64().unwrap() > 0,
        "{decoded}"
    );
    let chain = &decoded["chain"];
    assert_eq!(chain["records"], index["record_count"], "{chain}");
    assert_eq!(chain["digests_verified"], index["record_count"]);
    assert_eq!(chain["omitted"], 0);
    assert_eq!(chain["withdrawals"], 1);
    assert!(chain["invalidations"].as_u64().unwrap() >= 1);
    if let Some(bin) = std::env::var_os("BC_TEST_READER") {
        let out = Command::new(bin)
            .arg(x.root.join("files/copy"))
            .args([
                snap["signer"].as_str().unwrap(),
                snap["manifest"].as_str().unwrap(),
                "P",
                "P",
                &snap["through"].to_string(),
                "0",
                "practice",
                "clear",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let separate: V = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(separate, decoded);
        eprintln!("separate reader binary agrees");
    }
    eprintln!(
        "reader inputs={} decisions={} chain={}",
        decoded["inputs"], decoded["decisions_replayed"], chain
    );
    // Withdraw transfer: the next copy leaves the body behind and says so.
    let w = x.apply(
        "lake.withdraw",
        json!({"target":first,"purposes":["transfer"],"reason":"owner withdrew transfer"}),
    );
    assert_eq!(w["next_snapshot_omits"], true);
    assert_eq!(w["remaining_copies"].as_array().unwrap().len(), 1, "{w}");
    let index = x.call("lake.query", json!({"kind":"index"}));
    let snap = snapshot(&mut x);
    let q = x.plan(
        "backup.create",
        json!({"snapshot":snap["snapshot"],"dest":"lawful"}),
    );
    let r = x.cli(&q);
    assert_eq!(r["status"], "partial", "{r}");
    let loss = format!("no-transfer-{first}");
    assert_eq!(r["result"]["verified"], true);
    assert_eq!(r["result"]["losses"], json!([loss]));
    let refused =
        reader::try_decode_for_project(&x.root.join("files/lawful"), &snap, "P").unwrap_err();
    assert_eq!(refused.to_string(), "incomplete or excluded evidence");
    x.project.clear();
    let q = x.plan(
        "backup.restore",
        json!({"backup":"lawful","binding":"local","dest":"new"}),
    );
    let r = x.cli(&q);
    assert!(
        matches!(r["status"].as_str(), Some("ok" | "partial")),
        "{r}"
    );
    eprintln!(
        "restore status={} report={}",
        r["status"], r["result"]["report"]
    );
    x.project = "new".into();
    let open = x.call("project.open", json!({}));
    assert_eq!(open["state"], "Stopped");
    assert!(open["worker_grant"].is_null());
    // The restored ledger answers for its origin lineage, both withdrawals
    // survive, the withdrawn record is a lawful omission, and indexes are
    // rebuilt from what arrived.
    let ix = x.call("lake.query", json!({"kind":"index"}));
    assert_eq!(ix["record_count"], index["record_count"]);
    assert_eq!(ix["withdrawal_records"], 2);
    let view = x.call("lake.query", json!({"kind":"as_of","actor":"owner","purpose":"practice","cutoff":"2099-01-01T00:00:00.000000Z"}));
    assert_eq!(view["excluded"]["omitted"], 1, "{view}");
    assert_eq!(view["omitted"][0]["reason"], "no-transfer");
    let held = x.raw("lake.query", json!({"kind":"known_at","id":"note-1","at":"2099-01-01T00:00:00.000000Z","purpose":"learning"}));
    assert_eq!(held["error"]["code"], "RIGHTS_HELD", "{held}");
    let foreign = x.raw(
        "lake.query",
        json!({"kind":"index","lineage":"someone-else"}),
    );
    assert_eq!(foreign["error"]["code"], "FOREIGN_PROJECT", "{foreign}");
    // A copy of the restored project declares the inherited omission again.
    let snap = snapshot(&mut x);
    let q = x.plan(
        "backup.create",
        json!({"snapshot":snap["snapshot"],"dest":"again"}),
    );
    let r = x.cli(&q);
    assert_eq!(r["status"], "partial", "{r}");
    assert_eq!(r["result"]["losses"], json!([loss]));
}

/// R7 over the wire: a team runtime record goes in through `adapter:"team/1"`.
#[test]
fn team_runtime_records_append_through_the_wire_adapter() {
    let mut x = Session::new();
    x.setup();
    let ctx = json!({"rights":{"ref":"fixture","purposes":["practice"],"transfer":true,"train":false,"sell":false},
        "classification":{"/":"fictional"},"known":"2026-10-01T13:00:00.000000Z"});
    let input = json!({"schema":"bc.team-input/1","name":"clauses_v1","revision":"in-1",
        "known_at":"2026-10-01T13:00:00.000000Z","value":{"contract":"a"},"corrects":null});
    let r = x.call(
        "lake.append",
        json!({"record":input,"adapter":"team/1","context":ctx}),
    );
    assert_eq!(r["ref"], "ti-clauses_v1-in-1@1");
    let bare = x.raw("lake.append", json!({"record":input,"adapter":"team/1"}));
    assert_eq!(bare["error"]["code"], "RIGHTS_UNCLEAR", "{bare}");
    let other = x.raw(
        "lake.append",
        json!({"record":input,"adapter":"team/2","context":ctx}),
    );
    assert_eq!(other["error"]["code"], "UNSUPPORTED_VERSION", "{other}");
    let stray = x.raw("lake.append", json!({"record":input,"context":ctx}));
    assert_eq!(stray["error"]["code"], "INVALID_FIELD", "{stray}");
}
