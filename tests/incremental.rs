#![cfg(target_os = "linux")]
mod common;
use common::Session;
use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde_json::json;
use std::{fs, thread::sleep, time::Duration};
const WINDOWS: TableDefinition<u64, &[u8]> = TableDefinition::new("worker_windows");
#[test]
fn worker_commits_bounded_windows_and_detects_loss() {
    let mut s = Session::new();
    s.setup();
    s.start("utc");
    let dir = s.root.join("projects/P");
    for i in 0..3 {
        let r = json!({"schema":"bc.observation/1","source":"Festival","source_record":format!("rec-{i}"),"source_rev":"1","event":"NorthPier-Day1","status":"final","measure":"acts","unit":"acts","value":10,"published":1,"provenance":"fictional"});
        fs::write(dir.join(format!("inbox/{i}.json")), r.to_string()).unwrap();
        for _ in 0..150 {
            if fs::read_dir(dir.join("journal")).unwrap().count() == (i + 1) * 2 {
                break;
            }
            sleep(Duration::from_millis(20))
        }
        assert_eq!(
            fs::read_dir(dir.join("journal")).unwrap().count(),
            (i + 1) * 2
        );
    }
    let h = s.call("health.get", json!({}));
    s.kill();
    {
        let db = Database::open(s.root.join("owner.redb")).unwrap();
        let tx = db.begin_read().unwrap();
        let w = tx.open_table(WINDOWS).expect("incremental windows absent");
        let frames = w
            .iter()
            .unwrap()
            .map(|f| {
                let (k, b) = f.unwrap();
                (k.value(), b.value().len())
            })
            .collect::<Vec<_>>();
        println!("windows={frames:?} capture_us={}", h["capture_commit_us"]);
        assert_eq!(frames.len(), 9);
        assert!(frames.iter().all(|k| k.1 < 16384));
        assert!(h["capture_commit_us"].as_u64().unwrap() > 0);
        let wt = db.begin_write().unwrap();
        wt.open_table(WINDOWS).unwrap().remove(frames[3].0).unwrap();
        wt.commit().unwrap();
    }
    let q = s.req("health.get", json!({}));
    assert_eq!(
        botcore::Core::owner(&s.root).call("health.get", q)["error"]["code"],
        "INTEGRITY"
    );
}
