//! Deterministic failure cuts on isolated, local, public CLI projects.
//! BC_EDGE_TRIALS=20 for the full engineering matrix, one smoke pass by default.
#![cfg(target_os = "linux")]
mod common;
use common::Session;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    os::unix::fs::MetadataExt,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

fn trials() -> usize {
    let n = std::env::var("BC_EDGE_TRIALS").map_or(1, |v| v.parse().unwrap());
    assert!((1..=20).contains(&n));
    n
}
fn report(label: &str) -> Value {
    json!({"schema":"bc.observation/1","source":"Festival","source_rev":"1",
        "source_record":label,"published":1,"measure":"acts","unit":"acts",
        "event":"NorthPier-Day1","status":"final","value":10,"provenance":"fictional"})
}

fn durable(file: &Path, body: &[u8]) {
    let mut f = File::create_new(file).unwrap();
    f.write_all(body).unwrap();
    f.sync_all().unwrap();
    File::open(file.parent().unwrap())
        .unwrap()
        .sync_all()
        .unwrap();
}

fn wait(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < Duration::from_secs(5), "cut not observed");
        sleep(Duration::from_millis(25));
    }
}
fn open() -> Session {
    let mut x = Session::new();
    x.setup();
    x.start("utc");
    wait(|| x.call("health.get", json!({}))["freshness"] == "current");
    x
}
fn sample(x: &mut Session) -> Value {
    x.call("health.get", json!({}))
}
fn publication(x: &mut Session, dir: &Path) -> Value {
    wait(|| fs::read_dir(dir).unwrap().count() >= 2 && sample(x)["pending_effects"] == 0);
    let o = x.call("output.list", json!({}));
    let effects = o["effects"].as_array().unwrap();
    assert_eq!(effects.len(), 2);
    assert_ne!(effects[0]["key"], effects[1]["key"]);
    for e in effects {
        assert_eq!(e["state"], "acknowledged");
        let f = dir.join(format!("{}.json", e["key"].as_str().unwrap()));
        assert_eq!(botcore::hash(&fs::read(f).unwrap()), e["payload_digest"]);
    }
    o
}

#[test]
fn unavailable_store_halts_publication_without_an_alternate_database() {
    for i in 1..=trials() {
        let mut x = open();
        let old = sample(&mut x);
        let dir = x.root.join("projects/P");
        let db = x.root.join("owner.redb");
        let held = x.root.join("unavailable.redb");
        let original = fs::metadata(&db).unwrap().ino();
        // Only our disposable store is temporarily unavailable. The OS lock
        // remains intact. A successful read of a cached handle isn't authority.
        fs::rename(&db, &held).unwrap();
        let unavailable = x.raw("health.get", json!({}));
        assert_ne!(unavailable["status"], "ok");
        assert!(!db.exists());
        durable(
            &dir.join("inbox/new.json"),
            report("new").to_string().as_bytes(),
        );
        let start = Instant::now();
        while x.root.join("ready").exists() && start.elapsed() < Duration::from_millis(1500) {
            sleep(Duration::from_millis(20));
        }
        let effects_during_loss = fs::read_dir(dir.join("journal")).unwrap().count();
        assert!(!db.exists());
        fs::rename(&held, &db).unwrap();
        assert_eq!(fs::metadata(&db).unwrap().ino(), original);
        let after = sample(&mut x);
        println!(
            "{}",
            json!({"cut":"lost-store","attempt":i,"before":old,
            "lookup":unavailable["error"]["code"],"effects_while_missing":effects_during_loss,"after":after})
        );
        assert_eq!(effects_during_loss, 0);
        assert_eq!(after["state"], "Interrupted");
        assert_eq!(old["head"], after["head"]);
        assert_eq!(x.inbox_receipts(), json!({}));
        x.call("run.recover", json!({"run":"run-1","mode":"repair"}));
        let out = publication(&mut x, &dir.join("journal"));
        x.stop();
        let final_state = sample(&mut x);
        println!(
            "{}",
            json!({"verified":"lost-store","attempt":i,"journal":out,"reopened":final_state})
        );
        assert_eq!(final_state["generation"], 2);
        assert_eq!(final_state["state"], "Stopped");
    }
}

// This recipient only accepts local writes to the isolated test journal.
// Its durable attempt record survives a lost reply. Digest disagreement
// or an unreachable destination never authorises a retry.
struct Attempt<'a> {
    root: &'a Path,
    key: &'a str,
    digest: &'a str,
}
impl Attempt<'_> {
    fn send_and_lose_reply(&self, bytes: &[u8]) -> u64 {
        assert_eq!(botcore::hash(bytes), self.digest);
        let intent = json!({"key":self.key,"digest":self.digest});
        durable(&self.root.join("attempt"), intent.to_string().as_bytes());
        let p = self.root.join("journal").join(format!("{}.json", self.key));
        durable(&p, bytes);
        fs::metadata(p).unwrap().ino()
    }
    fn inspect(&self) -> Option<Value> {
        let intent: Value =
            serde_json::from_slice(&fs::read(self.root.join("attempt")).ok()?).ok()?;
        let bytes = fs::read(self.root.join("journal").join(format!("{}.json", self.key))).ok()?;
        (intent["key"] == self.key
            && intent["digest"] == self.digest
            && botcore::hash(&bytes) == self.digest)
            .then_some(intent)
    }
}

#[test]
fn partial_intent_unknown_generation_and_rights() {
    for i in 1..=trials() {
        let mut x = open();
        let dir = x.root.join("projects/P");
        let journal = dir.join("journal");
        let offline = dir.join("offline");
        let part = dir.join("inbox/notice.part");
        let bytes = report("notice").to_string();
        let mut draft = File::create_new(&part).unwrap();
        draft.write_all(&bytes.as_bytes()[..20]).unwrap();
        draft.sync_all().unwrap();
        let last = sample(&mut x);
        wait(|| sample(&mut x)["live_scan_ms"] != last["live_scan_ms"]);
        let baseline = sample(&mut x);
        assert_eq!(x.inbox_receipts(), json!({}));
        assert_eq!(fs::read_dir(&journal).unwrap().count(), 0);
        println!(
            "{}",
            json!({"cut":"partial","attempt":i,"bytes":20,"state":baseline})
        );
        fs::rename(&journal, &offline).unwrap();
        draft.write_all(&bytes.as_bytes()[20..]).unwrap();
        draft.sync_all().unwrap();
        drop(draft);
        fs::rename(part, dir.join("inbox/notice.json")).unwrap();
        wait(|| sample(&mut x)["state"] == "Held");
        let outstanding = sample(&mut x);
        let before = x.call("output.list", json!({}));
        assert_eq!(before["effects"].as_array().unwrap().len(), 2);
        assert_eq!(outstanding["pending_effects"], 2);
        assert_eq!(fs::read_dir(&offline).unwrap().count(), 0);
        let admitted = x.inbox_receipts();
        assert_eq!(
            admitted["notice.json"]["receipt"]["disposition"],
            "accepted"
        );
        let one = &before["effects"][0];
        let second = &before["effects"][1];
        let saved = x.call("decision.explain", json!({"decision":one["decision"]}));
        println!(
            "{}",
            json!({"cut":"intent","attempt":i,"held":outstanding,
            "receipts":admitted,"pending":before,"decision_hash":botcore::digest(&saved)})
        );
        fs::rename(&offline, &journal).unwrap();
        let first_key = one["key"].as_str().unwrap();
        let recipient = Attempt {
            root: &dir,
            key: first_key,
            digest: one["payload_digest"].as_str().unwrap(),
        };
        let ino = recipient.send_and_lose_reply(saved["minimal"].to_string().as_bytes());
        fs::rename(&journal, &offline).unwrap();
        assert!(recipient.inspect().is_none());
        x.kill();
        let unseen = sample(&mut x);
        assert_eq!(unseen["state"], "Interrupted");
        assert_eq!(unseen["head"], outstanding["head"]);
        assert_eq!(unseen["work"]["unknown"], 2);
        let no_proof = x.plan(
            "output.reconcile",
            json!({"effect":first_key,"choice":"retry","basis":"unknown"}),
        );
        let refusal = x.cli(&no_proof);
        assert_eq!(refusal["error"]["code"], "INTEGRITY");
        assert_eq!(sample(&mut x)["pending_effects"], 2);
        fs::rename(&offline, &journal).unwrap();
        let proof = recipient.inspect().unwrap();
        let confirm = x.plan(
            "output.reconcile",
            json!({"effect":first_key,"choice":"confirm","basis":proof}),
        );
        let ack = x.cli(&confirm);
        assert_eq!(ack["result"]["status"], "acknowledged");
        let receipt = x.call(
            "receipt.get",
            json!({"operation":"output.reconcile","original_key":confirm["key"]}),
        );
        assert_eq!(receipt["receipt"], ack);
        assert_eq!(x.cli(&confirm), ack);
        let retry = x.plan(
            "output.reconcile",
            json!({"effect":second["key"],"choice":"retry","basis":"absent"}),
        );
        let remaining = x.cli(&retry);
        assert_eq!(remaining["result"]["status"], "pending");
        println!(
            "{}",
            json!({"cut":"unknown","attempt":i,"interrupted":unseen,
            "refused":refusal["error"]["code"],"proof":proof,"confirmation":ack,"absent":remaining})
        );

        // A control envelope from the lost generation must not stop its
        // successor. Only the worker's public validation path consumes it.
        let stale = x.req("run.stop", json!({"run":"run-1","reason":"stale"}));
        let msg = json!({"actor":"owner","request":stale,"digest":botcore::digest(&stale),
            "generation":1,"worker_project":"P","worker_run":"run-1","expires":u64::MAX});
        durable(
            &x.root.join("requests/outdated"),
            msg.to_string().as_bytes(),
        );
        x.call("run.recover", json!({"run":"run-1","mode":"repair"}));
        let path = x.root.join("replies/outdated");
        wait(|| path.is_file());
        let rejected: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(rejected["response"]["error"]["code"], "DEADLINE");
        let out = publication(&mut x, &journal);
        let recovered = sample(&mut x);
        assert_eq!(recovered["state"], "Running");
        assert_eq!(recovered["generation"], 2);
        assert_eq!(
            saved,
            x.call("decision.explain", json!({"decision":one["decision"]}))
        );
        assert_eq!(
            fs::metadata(journal.join(format!("{first_key}.json")))
                .unwrap()
                .ino(),
            ino
        );
        let stale_receipt = x.call(
            "receipt.get",
            json!({"operation":"run.stop","original_key":stale["key"]}),
        );
        assert_eq!(stale_receipt["state"], "unknown");
        println!(
            "{}",
            json!({"cut":"lost-fence","attempt":i,"rejection":rejected["response"]["error"]["code"],
            "receipt":stale_receipt,"now":recovered,"acked":out,"preserved_first_file":true})
        );
        let held = x.apply(
            "rights.record",
            json!({"target":"Festival","grant":{"local":false,"transfer":false},
            "reason":"withdraw synthetic permission"}),
        );
        assert_eq!(held["held"], true);
        durable(
            &dir.join("inbox/late.json"),
            report("late").to_string().as_bytes(),
        );
        let blocked = x.raw(
            "input.submit",
            json!({"source":"inbox","delivery":"late","record":report("late")}),
        );
        assert_eq!(blocked["error"]["code"], "RIGHTS_HELD");
        assert_eq!(sample(&mut x)["state"], "Held");
        let stop = x.call("run.stop", json!({"run":"run-1","reason":"withdrawn"}));
        let after = sample(&mut x);
        assert_eq!(after["state"], "Stopped");
        assert_eq!(after["generation"], 2);
        assert_eq!(after["checkpoint"], stop["checkpoint"]);
        assert_eq!(fs::read_dir(&journal).unwrap().count(), 2);
        assert_eq!(after["pending_effects"], 0);
        println!(
            "{}",
            json!({"cut":"lost-rights","attempt":i,"held":held,"rejected":blocked["error"]["code"],
            "stopped":stop,"reopened":after,"final_journal_count":2})
        );
    }
}

#[test]
fn stale_mail_for_another_worker_cannot_pause_the_same_generation() {
    let mut x = open();
    let old = x.req(
        "run.pause",
        json!({"run":"run-1","reason":"foreign-reservation"}),
    );
    let msg = json!({"actor":"owner","request":old,"digest":botcore::digest(&old),
        "generation":1,"worker_project":"Retired","worker_run":"run-1","expires":u64::MAX});
    let inbox = x.root.join("requests");
    durable(&inbox.join(".request"), msg.to_string().as_bytes());
    fs::rename(inbox.join(".request"), inbox.join("previous")).unwrap();
    let p = x.root.join("replies/previous");
    wait(|| p.is_file());
    let reply: Value = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
    let h = sample(&mut x);
    x.stop();
    println!(
        "{}",
        json!({"cut":"same-generation-different-worker","response":reply["response"],"after":h})
    );
    assert_eq!(h["state"], "Running");
    assert_eq!(reply["response"]["error"]["code"], "DEADLINE");
}
