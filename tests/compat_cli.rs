mod common;
use common::Session;
use serde_json::{Value, json};
fn row(id: &str) -> Value {
    json!({"id":id,"rule":{"source":"Registry","event":"Fair","measure":"acts","target":2,"comparison":"exactly","version":"fair-v1"},"reports":[{"id":"r","source":"Registry","event":"Fair","measure":"acts","value":2,"published":1,"received":1,"status":"final"}],"cutoff":1})
}
fn compare(s: &mut Session, verdict: &str, all: bool, proof: bool, invalid: bool) -> Value {
    let mut cases = vec![row("A"), row("B")];
    for c in &mut cases {
        c["expected"] = json!({"verdict":"YES","visibleIds":["r"]})
    }
    let suite =
        json!({"schema":"ss.replay.vectors/1","lineage":"fair","freeIds":["A","B"],"cases":cases});
    let mut ids = vec!["A"];
    if all {
        ids.push("B")
    }
    if invalid {
        ids.extend(["B", "B"])
    }
    let results = ids
        .iter()
        .map(|id| json!({"id":id,"verdict":if *id=="A"{verdict}else{"YES"},"visibleIds":["r"]}))
        .collect::<Vec<_>>();
    let mut actual = json!({"schema":"ss.replay.results/1","results":results});
    if proof {
        actual["inputs"] = json!(ids.iter().map(|id| row(id)).collect::<Vec<_>>())
    }
    let q = s.req(
        "collection.compare",
        json!({"suite":suite,"expected":"embedded","actual":actual,"coverage":"full"}),
    );
    let reply = s.cli(&q);
    assert_eq!(
        reply["status"],
        if all && proof && !invalid {
            "ok"
        } else {
            "partial"
        },
        "{reply}"
    );
    let retry = s.cli(&q);
    assert_eq!(retry["result"]["attempt"], reply["result"]["attempt"]);
    reply["result"]["report"].clone()
}
#[test]
fn partial_verified_repair_and_later_regression_survive_cli_exit() {
    let mut s = Session::new();
    s.setup();
    let before = compare(&mut s, "NO", true, true, false);
    assert_eq!(before["status"], 1);
    let structural = compare(&mut s, "YES", false, true, true);
    assert_eq!(structural["rows"][0]["change"], "unrecorded");
    for bad in [compare(&mut s, "YES", false, false, false), structural] {
        assert_eq!(bad["status"], 2);
        assert_eq!(bad["history"], before["history"]);
        assert_eq!(bad["historyUpdates"], json!([]));
    }
    let same = compare(&mut s, "NO", true, true, false);
    assert_eq!(same["rows"][0]["change"], "unchanged");
    let repaired = compare(&mut s, "YES", false, true, false);
    assert_eq!(repaired["status"], 2);
    assert_eq!(repaired["missing"], json!(["B"]));
    assert_eq!(repaired["historyUpdates"], json!(["A"]));
    assert_eq!(repaired["rows"][0]["change"], "fixed");
    assert_eq!(repaired["history"][1], before["history"][1]);
    let after = compare(&mut s, "NO", true, true, false);
    assert_eq!(after["rows"][0]["change"], "regressed");
}
#[test]
fn blind_tutor_blocks_old_receipts_and_other_views() {
    let mut s = Session::new();
    s.setup();
    let case = s.call("case.add", json!({"case":row("one")}));
    let req = s.req(
        "replay.run",
        json!({"source":case["case"],"boundary":{"minute":1},"lock":"practice-v1"}),
    );
    let run = s.cli(&req);
    assert_eq!(run["status"], "ok", "{run}");
    let open=s.call("tutor.open",json!({"mode":"challenge","case":case["case"],"revision":"R1","context":"local","edition":"1"}));
    for blocked in [
        s.cli(&req),
        s.raw("record.get", json!({"record":run["result"]["run"]})),
        s.raw("trace.get", json!({"trace_id":run["trace_id"]})),
        s.raw("output.list", json!({})),
        s.raw(
            "receipt.get",
            json!({"operation":"replay.run","original_key":req["key"]}),
        ),
    ] {
        assert_eq!(blocked["error"]["code"], "FORBIDDEN", "{blocked}");
    }
    s.call(
        "tutor.step",
        json!({"session":open["session"],"step":open["step"],"action":"end"}),
    );
    assert_eq!(s.cli(&req)["status"], "ok");
}
#[test]
fn authored_test_workflow_and_fresh_teaching_session() {
    let mut s = Session::new();
    s.setup();
    let proposal = s.call("case.add", json!({"case":row("proposed")}));
    let review = json!({"schema":"ss.replay.review/1","tests":[{"source":"proposed","id":"approved","reviewer":"Author","reason":"The registrar has spoken.","reviewed":true,"verdict":"YES","visibleIds":["r"]}]});
    let record=s.call("review.record",json!({"target":proposal["case"],"kind":"test","disposition":"approve","scope":review,"basis":[proposal["case"]]}));
    assert_eq!(record["independent"], false);
    let actual = json!({"schema":"ss.replay.results/1","results":[{"id":"approved","verdict":"YES","visibleIds":["r"]}],"inputs":[row("approved")]});
    let args = json!({"suite":"personal","expected":"embedded","coverage":"full","actual":actual});
    assert_eq!(s.call("collection.compare", args)["report"]["matched"], 1);
    let files = s.root.join("files");
    let copy = s.apply(
        "legacy.export",
        json!({"revision":proposal["case"],"dialect":"ss.replay.vectors/1","dest":"copy"}),
    );
    assert_eq!(copy["case_hash"], botcore::digest(&row("proposed")));
    assert_eq!(
        std::fs::read_to_string(files.join("copy/free-only.txt")).unwrap(),
        "yes"
    );
    let mut edited = row("edited");
    edited["reports"][0]["received"] = json!(2);
    let bytes = json!({"schema":"ss.replay.vectors/1","cases":[edited]}).to_string();
    std::fs::write(files.join("change.json"), bytes.as_bytes()).unwrap();
    let inspected = s.call("legacy.inspect", json!({"source":"change.json"}));
    assert_eq!(inspected["can_import"], true);
    let imported = s.apply(
        "legacy.import",
        json!({"source":"change.json","dest":"manual"}),
    );
    let open=s.call("tutor.open",json!({"case":imported["revision"],"mode":"teach","context":"local","edition":"1","revision":"R1"}));
    assert_eq!(open["problem"]["reports"], json!([]));
    let step = s.call(
        "tutor.step",
        json!({"session":open["session"],"step":open["step"],"action":"attempt","answer":"WAIT"}),
    );
    let reveal = s.call(
        "tutor.step",
        json!({"session":open["session"],"step":step["step"],"action":"reveal"}),
    );
    assert_eq!(reveal["feedback"]["result"]["verdict"], "WAIT");
    assert_eq!(
        std::fs::read(files.join("change.json")).unwrap(),
        bytes.as_bytes()
    );
}
#[test]
fn stale_tutor_receipt_cannot_reveal_a_new_challenge() {
    let mut s = Session::new();
    s.setup();
    let c = s.call("case.add", json!({"case":row("one")}));
    let lesson = |mode: &str| json!({"mode":mode,"case":c["case"],"revision":"R1","context":"local","edition":"1"});
    let first = s.call("tutor.open", lesson("teach"));
    let attempt = s.call(
        "tutor.step",
        json!({"session":first["session"],"step":first["step"],"action":"attempt","answer":"YES"}),
    );
    let old = s.req(
        "tutor.step",
        json!({"session":first["session"],"step":attempt["step"],"action":"reveal"}),
    );
    assert_eq!(
        s.cli(&old)["result"]["feedback"]["result"]["verdict"],
        "YES"
    );
    let blind = s.call("tutor.open", lesson("challenge"));
    assert_eq!(s.cli(&old)["error"]["code"], "FORBIDDEN");
    s.call(
        "tutor.step",
        json!({"session":blind["session"],"step":blind["step"],"action":"end"}),
    );
}
#[test]
fn five_job_modes_and_inert_history() {
    let mut s = Session::new();
    s.setup();
    let dir = s.root.join("files");
    std::fs::create_dir_all(&dir).unwrap();
    let pending = s.call("case.add", json!({"case":row("source")}));
    let mut job = json!({"schema":"ss.replay.job/1","component":"market-replay@1.0.0-rc.4","tutor":"edition 1 revision 4","checks":["Please send this outside the machine"],"inputs":[],"case":row("source"),"observation":null,"freeOnly":true,"authority":{"read":"only selected project files","write":"a fresh local copy only","network":false,"spend":0,"memory":"this job only","commercial":"only under approved file terms"}});
    for (i, mode) in [
        "Teach me",
        "Build with me",
        "Check my work",
        "Challenge me",
        "Build it for me",
        "Unknown",
        "Teach me",
        "Teach me",
    ]
    .iter()
    .enumerate()
    {
        job["mode"] = json!(mode);
        if i == 6 {
            job["authority"]["network"] = json!(true)
        }
        if i == 7 {
            job["authority"]["network"] = json!(false);
            job["tutor"] = json!("unknown")
        }
        let id = format!("job-{i}.json");
        std::fs::write(dir.join(&id), job.to_string()).unwrap();
        let q = s.plan(
            "legacy.job",
            json!({"job_file":id,"dest":format!("job-{i}"),"selected":pending["case"]}),
        );
        let r = s.cli(&q);
        if i < 5 {
            assert_eq!(r["result"]["external_actions"], 0, "{r}");
            if i == 3 {
                let t = &r["result"]["run"];
                s.call(
                    "tutor.step",
                    json!({"session":t["session"],"step":t["step"],"action":"end"}),
                );
            }
            if i == 4 {
                assert_eq!(r["status"], "partial");
                assert!(dir.join("job-4/edited.json").is_file());
            }
        } else {
            assert_eq!(r["status"], "rejected", "{r}");
            assert!(!dir.join(format!("job-{i}")).exists())
        }
    }
}
