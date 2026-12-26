//! Scheduler behaviour (team-node-v1 section 5.2). Virtual clocks and
//! deterministic event streams only: no test here sleeps or waits on time.
mod team_support;
use botcore::team::engine::{self, Timing, select_inputs};
use botcore::team::{BuiltinCatalogue, demo};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use team_support::*;

fn answer(o: &engine::Outcome) -> (String, Value) {
    let r = &o.run["outputs"]["report"]["value"];
    (
        r["answer"].as_str().unwrap_or("").to_owned(),
        r["events"][0]["counts"].clone(),
    )
}

#[test]
fn flagship_cutoffs_answer_as_the_shared_fixture_says_and_never_change() {
    let cat = host();
    let log = flagship_log();
    // (cutoff, answer, counts for the 16:30 event) from contracts/flagship-deadline-fixture.json
    let rows = [
        (
            "2026-10-01T12:00:00.000000Z",
            "no deadline difference known",
            json!({"a":true,"b":true}),
        ),
        (
            "2026-10-01T14:00:00.000000Z",
            "deadlines differ",
            json!({"a":false,"b":true}),
        ),
        (
            "2026-10-02T08:50:00.000000Z",
            "deadlines differ",
            json!({"a":false,"b":true}),
        ),
        (
            "2026-10-02T10:00:00.000000Z",
            "no deadline difference known",
            json!({"a":true,"b":true}),
        ),
    ];
    let mut at_1400 = None;
    for (cutoff, want, counts) in &rows {
        let p = plan(&deadline_draft(), &cat, Some("replay"), Some(cutoff));
        let o = virt(
            run("deadlines", "tr-1", &p, select_inputs(&log, Some(cutoff))),
            &cat,
        );
        assert_eq!(o.run["status"], "complete", "{cutoff}: {}", o.run);
        let (a, c) = answer(&o);
        assert_eq!(&a, want, "{cutoff}");
        assert_eq!(&c, counts, "{cutoff}");
        assert_eq!(
            o.run["outputs"]["report"]["value"]["equivalence_claim_allowed"],
            false
        );
        if cutoff.contains("10-01T14") {
            let changed = &o.run["outputs"]["report"]["value"]["changed_hour"];
            assert_eq!(
                changed,
                &json!({"from":"2026-10-01T16:00:00Z","to":"2026-10-01T17:00:00Z"})
            );
            let cites = o.run["outputs"]["report"]["value"]["cites"]
                .as_array()
                .unwrap();
            assert!(
                cites.contains(&json!("ev-a-1")) && cites.contains(&json!("ev-a-2")),
                "both revisions cited"
            );
            at_1400 = Some(o.run["outputs_digest"].clone());
        }
    }
    // The correction known later is in the log, and the 14:00Z answer is byte-identical
    // to a run whose log ends before the correction existed.
    let early: Vec<Value> = log
        .iter()
        .filter(|x| x["revision"] != "in-4")
        .cloned()
        .collect();
    let p = plan(
        &deadline_draft(),
        &cat,
        Some("replay"),
        Some("2026-10-01T14:00:00.000000Z"),
    );
    let o = virt(
        run(
            "deadlines",
            "tr-1",
            &p,
            select_inputs(&early, p["cutoff"].as_str()),
        ),
        &cat,
    );
    assert_eq!(Some(o.run["outputs_digest"].clone()), at_1400);
}

#[test]
fn arrival_order_of_the_same_eligible_inputs_never_changes_outputs() {
    let cat = host();
    let p = plan(
        &deadline_draft(),
        &cat,
        Some("replay"),
        Some("2026-10-01T14:00:00.000000Z"),
    );
    let mut log = flagship_log();
    let mut digests = vec![];
    for k in 0..log.len() {
        log.rotate_left(1);
        let mut rev = log.clone();
        if k % 2 == 1 {
            rev.reverse();
        }
        let o = virt(
            run(
                "deadlines",
                "tr-1",
                &p,
                select_inputs(&rev, p["cutoff"].as_str()),
            ),
            &cat,
        );
        digests.push((
            o.run["outputs_digest"].clone(),
            o.run["inputs_digest"].clone(),
            o.receipts
                .iter()
                .map(|r| r["digest"].clone())
                .collect::<Vec<_>>(),
        ));
    }
    assert!(digests.windows(2).all(|w| w[0] == w[1]), "{digests:?}");
}

#[test]
fn three_bots_run_deterministically_with_receipts_in_plan_order() {
    let cat = host();
    let p = plan(&three_draft(), &cat, None, None);
    let a = virt(run("three", "tr-1", &p, station_inputs(json!(315))), &cat);
    let b = virt(run("three", "tr-1", &p, station_inputs(json!(315))), &cat);
    assert_eq!(a.run["status"], "complete");
    assert_eq!(said(&a.run), "YES");
    let order: Vec<&str> = a
        .receipts
        .iter()
        .map(|r| r["node"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["reader", "judge", "writer", "preview"]);
    let seqs: Vec<u64> = a
        .receipts
        .iter()
        .map(|r| r["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, [1, 2, 3, 4], "one commit sequence");
    assert_eq!(a.intents.len(), 1);
    assert_eq!(a.intents[0]["state"], "intended");
    assert_eq!(a.intents[0]["kind"], "project_preview");
    assert_eq!(a.run["receipts"], b.run["receipts"], "deterministic rerun");
    assert_eq!(a.run["plan_digest"], p["plan_digest"]);
}

#[test]
fn a_slow_optional_paid_branch_does_not_block_the_streaming_join() {
    let cat = host();
    let p = plan(&composition_draft(), &cat, Some("observe"), None);
    let slow = |node: &str, _: u32| if node == "depth" { 500 } else { 5 };
    let o = engine::execute(
        run("comp", "tr-1", &p, station_inputs(json!(280))),
        &cat,
        &Timing::Virtual(&slow),
    );
    assert_eq!(o.run["status"], "complete", "{}", o.run);
    let combine = receipt(&o, "combine");
    let depth = receipt(&o, "depth");
    assert_eq!(combine["absent"]["depth"], "expired");
    assert!(
        combine["clock_end_ms"].as_u64() < depth["clock_end_ms"].as_u64(),
        "join finished before the slow branch"
    );
    assert_eq!(depth["late"][0]["consumer"], "combine");
    assert_eq!(
        o.run["outputs"]["summary"]["value"]["depth"]["absent"],
        "expired"
    );
    // Fast enough: the optional input is used.
    let fast = |_: &str, _: u32| 5;
    let o = engine::execute(
        run("comp", "tr-1", &p, station_inputs(json!(280))),
        &cat,
        &Timing::Virtual(&fast),
    );
    assert!(o.run["outputs"]["summary"]["value"]["depth"]["note"].is_string());
    assert_eq!(receipt(&o, "combine")["absent"], json!({}));
    // Two independent branches share the first layer and both ran at clock 0.
    assert_eq!(receipt(&o, "reader")["clock_start_ms"], 0);
    assert_eq!(receipt(&o, "scan")["clock_start_ms"], 0);
}

#[test]
fn muting_or_withdrawing_the_paid_add_on_leaves_a_valid_free_result() {
    let mut draft = composition_draft();
    draft["team"]["nodes"][3]["muted"] = json!(true);
    let mut cat = host();
    cat.entitle("author-one-synthetic/depth-addon", false);
    let p = plan(&draft, &cat, None, None);
    let o = virt(run("comp", "tr-1", &p, station_inputs(json!(280))), &cat);
    assert_eq!(o.run["status"], "complete");
    assert_eq!(receipt(&o, "depth")["outcome"], "muted");
    assert_eq!(receipt(&o, "combine")["absent"]["depth"], "muted");
    // Not muted and not entitled: refused before anything runs.
    let err = botcore::team::compile(&composition_draft(), &cat, None, None).unwrap_err();
    assert_eq!(err.code, "RIGHT_MISSING");
    // Withdrawn after planning: the optional branch fails, the free result stands.
    let cat2 = host();
    let p = plan(&composition_draft(), &cat2, None, None);
    let mut cat3 = host();
    cat3.withdraw("author-one-synthetic/depth-addon", "1.0.0");
    let o = virt(run("comp", "tr-1", &p, station_inputs(json!(280))), &cat3);
    assert_eq!(o.run["status"], "complete");
    assert_eq!(receipt(&o, "depth")["outcome"], "host_error");
    assert_eq!(
        receipt(&o, "depth")["detail"]["cause"],
        "COMPONENT_WITHDRAWN"
    );
    assert_eq!(receipt(&o, "combine")["absent"]["depth"], "failed");
}

#[test]
fn malformed_data_gives_an_explicit_incomplete_result_with_retry_scope() {
    let cat = host();
    let p = plan(&three_draft(), &cat, None, None);
    let o = virt(
        run("three", "tr-1", &p, station_inputs(json!("not a number"))),
        &cat,
    );
    assert_eq!(o.run["status"], "incomplete");
    assert_eq!(receipt(&o, "reader")["status"], "incomplete");
    assert_eq!(receipt(&o, "judge")["outcome"], "skipped");
    assert_eq!(receipt(&o, "judge")["missing"][0]["reason"], "incomplete");
    assert_eq!(o.run["missing"][0]["output"], "summary");
    assert_eq!(
        o.run["retry_scope"],
        json!(["reader", "judge", "writer", "preview"])
    );
    assert!(o.intents.is_empty(), "no effect from an incomplete branch");
}

static CRASHES: AtomicU32 = AtomicU32::new(0);
fn crash_once(call: &Value) -> Value {
    if CRASHES.fetch_add(1, Ordering::SeqCst) == 0 {
        panic!("synthetic node crash");
    }
    demo::BUILTINS
        .iter()
        .find(|b| b.package == "bc-demo/threshold-judge")
        .map(|b| (b.run)(call))
        .unwrap()
}
fn crash_always(_: &Value) -> Value {
    panic!("synthetic node crash")
}
fn undeclared_port(_: &Value) -> Value {
    demo::result(
        "ok",
        json!({"verdict":{"verdict":"YES"},"extra":1}),
        json!([]),
        json!([]),
        json!([]),
    )
}
fn with_judge(run: fn(&Value) -> Value) -> BuiltinCatalogue {
    let mut c = host();
    c.replace_run("bc-demo/threshold-judge", run);
    c
}

#[test]
fn a_crash_is_retried_once_with_the_same_input_hash() {
    let cat = with_judge(crash_once);
    let p = plan(&three_draft(), &cat, None, None);
    let o = virt(run("three", "tr-1", &p, station_inputs(json!(310))), &cat);
    assert_eq!(o.run["status"], "complete");
    let j = receipt(&o, "judge");
    assert_eq!(j["attempts"].as_array().unwrap().len(), 2);
    assert_eq!(j["attempts"][0]["outcome"], "crash");
    assert_eq!(o.run["accounting"]["retries"], 1);
    let cat = with_judge(crash_always);
    let o = virt(run("three", "tr-1", &p, station_inputs(json!(310))), &cat);
    assert_eq!(o.run["status"], "incomplete");
    assert_eq!(receipt(&o, "judge")["outcome"], "crash");
    assert_eq!(o.run["retry_scope"], json!(["judge", "writer", "preview"]));
}

#[test]
fn a_timeout_on_the_logical_clock_is_retried_then_recorded() {
    let cat = host();
    let p = plan(&three_draft(), &cat, None, None);
    let slow_judge = |n: &str, attempt: u32| {
        if n == "judge" && attempt == 1 {
            2500
        } else {
            1
        }
    };
    let o = engine::execute(
        run("three", "tr-1", &p, station_inputs(json!(310))),
        &cat,
        &Timing::Virtual(&slow_judge),
    );
    assert_eq!(o.run["status"], "complete");
    assert_eq!(receipt(&o, "judge")["attempts"][0]["outcome"], "timeout");
    let always = |n: &str, _: u32| if n == "judge" { 2500 } else { 1 };
    let o = engine::execute(
        run("three", "tr-1", &p, station_inputs(json!(310))),
        &cat,
        &Timing::Virtual(&always),
    );
    assert_eq!(receipt(&o, "judge")["outcome"], "timeout");
    assert_eq!(o.run["status"], "incomplete");
}

#[test]
fn an_undeclared_output_is_a_bad_result_with_its_cause() {
    let cat = with_judge(undeclared_port);
    let p = plan(&three_draft(), &cat, None, None);
    let o = virt(run("three", "tr-1", &p, station_inputs(json!(310))), &cat);
    let j = receipt(&o, "judge");
    assert_eq!(j["outcome"], "bad_result");
    assert_eq!(
        j["detail"],
        json!({"code":"BAD_RESULT","cause":"UNDECLARED_PORT"})
    );
    assert_eq!(o.run["status"], "incomplete");
}

#[test]
fn cancellation_keeps_committed_receipts_and_resume_does_not_recall_them() {
    let cat = host();
    let p = plan(&three_draft(), &cat, None, None);
    let mut r = run("three", "tr-1", &p, station_inputs(json!(310)));
    r.cancel_after = Some(2);
    let o = virt(r, &cat);
    assert_eq!(o.run["status"], "cancelled");
    assert_eq!(o.run["checkpoint"]["committed"], json!(["reader", "judge"]));
    let committed: BTreeMap<String, Value> = o
        .receipts
        .iter()
        .map(|r| (r["node"].as_str().unwrap().to_owned(), r.clone()))
        .collect();
    let mut r = run("three", "tr-1", &p, station_inputs(json!(310)));
    r.committed = committed;
    let resumed = virt(r, &cat);
    assert_eq!(resumed.run["status"], "complete");
    assert_eq!(
        resumed.run["accounting"]["calls"], 2,
        "only writer and preview were called"
    );
    let fresh = virt(run("three", "tr-1", &p, station_inputs(json!(310))), &cat);
    assert_eq!(resumed.run["outputs_digest"], fresh.run["outputs_digest"]);
    let live = AtomicBool::new(true);
    let mut r = run("three", "tr-1", &p, station_inputs(json!(310)));
    r.cancel = Some(&live);
    let o = virt(r, &cat);
    assert_eq!(o.run["status"], "cancelled");
    assert!(o.receipts.is_empty());
}

#[test]
fn pure_nodes_are_reused_only_on_an_equal_cache_key() {
    let cat = host();
    let p = plan(&three_draft(), &cat, None, None);
    let first = virt(run("three", "tr-1", &p, station_inputs(json!(310))), &cat);
    let cache: BTreeMap<String, Value> = first
        .receipts
        .iter()
        .filter(|r| r["cache_key"].is_string())
        .map(|r| (r["cache_key"].as_str().unwrap().to_owned(), json!({"run":"tr-1","node":r["node"],"digest":r["digest"],"values":r["values"],"status":r["status"],"reasons":r["reasons"],"unknowns":r["unknowns"]})))
        .collect();
    let mut r = run("three", "tr-2", &p, station_inputs(json!(310)));
    r.cache = cache.clone();
    let second = virt(r, &cat);
    assert_eq!(second.run["accounting"]["cached"], 3);
    assert_eq!(
        second.run["accounting"]["calls"], 1,
        "the effect sink is never cached"
    );
    assert_eq!(second.run["outputs_digest"], first.run["outputs_digest"]);
    // A changed input recomputes the reader and everything whose key changed.
    let mut r = run("three", "tr-3", &p, station_inputs(json!(290)));
    r.cache = cache;
    let third = virt(r, &cat);
    assert_eq!(third.run["accounting"]["cached"], 0);
    assert_eq!(said(&third.run), "NO");
}

static ARRIVED: AtomicU32 = AtomicU32::new(0);
fn rendezvous(call: &Value) -> Value {
    // Each of two independent branch nodes waits for the other to start. If the
    // scheduler ran them one after the other, this would give up after 10 s and
    // fail the test. Bounded spin, no sleep.
    ARRIVED.fetch_add(1, Ordering::SeqCst);
    let start = std::time::Instant::now();
    while ARRIVED.load(Ordering::SeqCst) < 2 {
        if start.elapsed().as_secs() > 10 {
            return demo::result("error", json!({}), json!([]), json!([]), json!([]));
        }
        std::thread::yield_now();
    }
    let name = call["node"].as_str().unwrap();
    if name == "scan" {
        return (demo::BUILTINS
            .iter()
            .find(|b| b.package == "bc-demo/rule-scan")
            .unwrap()
            .run)(call);
    }
    (demo::BUILTINS
        .iter()
        .find(|b| b.package == "bc-demo/station-reader")
        .unwrap()
        .run)(call)
}

#[test]
fn independent_branches_really_run_at_the_same_time() {
    let mut cat = host();
    cat.replace_run("bc-demo/rule-scan", rendezvous);
    cat.replace_run("bc-demo/station-reader", rendezvous);
    let p = plan(&composition_draft(), &cat, None, None);
    for timing in [Timing::Wall, Timing::Virtual(&one_ms)] {
        ARRIVED.store(0, Ordering::SeqCst);
        let o = engine::execute(
            run("comp", "tr-1", &p, station_inputs(json!(280))),
            &cat,
            &timing,
        );
        assert_eq!(o.run["status"], "complete", "{}", o.run);
    }
}

fn wide(n: usize, id: &str) -> Value {
    let mut nodes = vec![];
    for i in 0..n {
        nodes.push(json!({"id":format!("n{i:02}"),"use":{"package":"bc-demo/relay","capability":"relay","range":"1.0.0"},"in":{"x":format!("input:x{}",i/8)}}));
    }
    let inputs: Vec<Value> = (0..n.div_ceil(8))
        .map(|k| json!({"name":format!("x{k}"),"type":"bc.type/number-1"}))
        .collect();
    json!({"template":"team/1","project":id,"team":{"schema":"bc.team/1","purpose":"wide","mode":"once","profile":"large",
        "inputs":inputs,"nodes":nodes,"outputs":[{"name":"y","from":"n00.y"}],"effects":[],"forbidden":[]}})
}

#[test]
fn round_robin_keeps_a_small_project_from_waiting_behind_a_large_one() {
    let cat = host();
    let big = plan(&wide(25, "big"), &cat, None, None);
    let small = plan(&wide(3, "small"), &cat, None, None);
    let mut x = BTreeMap::new();
    for k in 0..4 {
        x.insert(
            format!("x{k}"),
            json!({"revision":"in-1","known_at":"2026-10-01T09:00:00.000000Z","value":7}),
        );
    }
    let out = engine::execute_pool(
        vec![
            run("big", "tr-1", &big, x.clone()),
            run("small", "tr-1", &small, x.clone()),
        ],
        &cat,
        1,
        8,
        &Timing::Virtual(&one_ms),
    );
    let end = |o: &engine::Outcome| {
        o.receipts
            .iter()
            .map(|r| r["clock_end_ms"].as_u64().unwrap())
            .max()
            .unwrap()
    };
    assert_eq!(out[1].run["status"], "complete");
    assert!(
        end(&out[1]) <= 6,
        "small finished at {} with one shared worker",
        end(&out[1])
    );
    assert_eq!(end(&out[0]), 28);
    assert!(
        out[0].run["accounting"]["deferred"].as_u64().unwrap() > 0,
        "the pool bound pushed back"
    );
    for o in &out {
        assert!(
            o.run["accounting"]["queue_peak"].as_u64().unwrap() <= 8,
            "ready work never exceeds the pool bound"
        );
    }
}

fn d_quiet_writer() -> Value {
    let mut d = demo::d_verdict_writer();
    d["name"] = json!("quiet-writer");
    d["outputs"] = json!([d["outputs"][0]]);
    d["outputs"][0]["nullable"] = json!(true);
    d
}
fn quiet_writer(_: &Value) -> Value {
    demo::result(
        "ok",
        json!({"summary":null}),
        json!([{"code":"written","message":"Nothing worth sending.","evidence":[]}]),
        json!([]),
        json!([]),
    )
}

#[test]
fn a_sink_given_nothing_to_send_answers_ok_with_no_effect() {
    // Ruling R18: a product emits a null summary when there is nothing to send.
    let mut cat = host();
    cat.add(botcore::team::Builtin {
        package: "bc-test/quiet-writer",
        version: "1.0.0",
        free: true,
        descriptor: d_quiet_writer,
        run: quiet_writer,
    });
    let mut d = three_draft();
    d["team"]["nodes"][2]["use"] =
        json!({"package":"bc-test/quiet-writer","capability":"quiet-writer","range":"1.0.0"});
    d["team"]["outputs"] = json!([{"name":"preview","from":"preview.intent","required":false}]);
    let p = plan(&d, &cat, None, None);
    let o = virt(run("three", "tr-1", &p, station_inputs(json!(315))), &cat);
    assert_eq!(o.run["status"], "complete", "{}", o.run);
    let sink = receipt(&o, "preview");
    assert_eq!(sink["status"], "ok");
    assert_eq!(sink["reasons"][0]["code"], "nothing-to-send");
    assert_eq!(sink["values"]["intent"], Value::Null);
    assert!(
        o.intents.is_empty() && o.run["effects"] == json!([]),
        "no effect intent at all"
    );
}

fn fractional_judge(_: &Value) -> Value {
    demo::result(
        "ok",
        json!({"verdict":{"verdict":"YES","tenths":31.5}}),
        json!([]),
        json!([]),
        json!([]),
    )
}

#[test]
fn a_fraction_in_a_node_result_is_refused_not_rounded() {
    // Core's wire carries exact safe integers only.
    let mut cat: BuiltinCatalogue = host();
    cat.replace_run("bc-demo/threshold-judge", fractional_judge);
    let p = plan(&three_draft(), &cat, None, None);
    let o = virt(run("three", "tr-1", &p, station_inputs(json!(315))), &cat);
    let judge = receipt(&o, "judge");
    assert_eq!(judge["outcome"], "bad_result");
    assert_eq!(
        judge["detail"],
        json!({"code":"BAD_RESULT","cause":"UNSAFE_NUMBER"})
    );
    assert_eq!(o.run["status"], "incomplete");
}

// Ruling R23: the three shapes of an input on the wire. A wired input whose
// producer is not there is null in `inputs` and named in `absent`; a real
// null on a nullable port is null and not in `absent`; an unwired optional
// port is in neither.
fn d_echo() -> Value {
    let mut d = demo::d_relay();
    d["name"] = json!("echo");
    let port = |name: &str| json!({"port":name,"type":"bc.type/summary-1","required":false,"nullable":true});
    d["inputs"] = json!([port("gone"), port("empty"), port("loose")]);
    d["outputs"] = json!([{"port":"seen","type":"bc.type/test-echo-1"}]);
    d["reasons"] = json!(["echoed"]);
    d
}
fn echo(call: &Value) -> Value {
    demo::result(
        "ok",
        json!({"seen":{"inputs":call["inputs"],"absent":call["absent"]}}),
        json!([{"code":"echoed","message":"Echoed the call.","evidence":[]}]),
        json!([]),
        json!([]),
    )
}

#[test]
fn absent_null_and_unwired_inputs_have_three_distinct_shapes_on_the_wire() {
    let mut cat = host();
    cat.add(botcore::team::Builtin {
        package: "bc-test/quiet-writer",
        version: "1.0.0",
        free: true,
        descriptor: d_quiet_writer,
        run: quiet_writer,
    });
    cat.add(botcore::team::Builtin {
        package: "bc-test/echo",
        version: "1.0.0",
        free: true,
        descriptor: d_echo,
        run: echo,
    });
    let quiet = |id: &str| json!({"id":id,"use":{"package":"bc-test/quiet-writer","capability":"quiet-writer","range":"1.0.0"},"in":{"verdict":"judge.verdict"}});
    let mut d = three_draft();
    let mut muted = quiet("muted");
    muted["muted"] = json!(true);
    muted["optional"] = json!(true);
    d["team"]["nodes"] = json!([d["team"]["nodes"][0], d["team"]["nodes"][1], quiet("quiet"), muted,
        {"id":"echo","use":{"package":"bc-test/echo","capability":"echo","range":"1.0.0"},"in":{"gone":"muted.summary","empty":"quiet.summary"}}]);
    d["team"]["outputs"] = json!([{"name":"seen","from":"echo.seen"}]);
    d["team"]["effects"] = json!([]);
    let p = plan(&d, &cat, None, None);
    let o = virt(run("three", "tr-1", &p, station_inputs(json!(315))), &cat);
    assert_eq!(o.run["status"], "complete", "{}", o.run);
    let seen = &receipt(&o, "echo")["values"]["seen"];
    assert_eq!(
        seen["inputs"],
        json!({"gone":null,"empty":null}),
        "loose is unwired: not in inputs"
    );
    assert_eq!(
        seen["absent"],
        json!({"gone":"muted"}),
        "only the wired input whose producer is not there"
    );
    assert_eq!(receipt(&o, "echo")["absent"], json!({"gone":"muted"}));
}

// Ruling R25: the summary is the host's closed type, and its key keys the sink.
fn keyed_writer(_: &Value) -> Value {
    demo::result(
        "ok",
        json!({"summary":{"text":"Station KXYZ crossed 30 C.","key":"kxyz-2026-10-01"}}),
        json!([{"code":"written","message":"Once per station and day.","evidence":[]}]),
        json!([]),
        json!([]),
    )
}
/// The stock writer's descriptor with only its summary output, for writers
/// that test the summary type alone.
fn summary_only_writer() -> Value {
    let mut d = demo::d_verdict_writer();
    d["outputs"]
        .as_array_mut()
        .unwrap()
        .retain(|p| p["port"] == "summary");
    d
}
fn summary_writer(summary: Value) -> Value {
    demo::result(
        "ok",
        json!({"summary":summary}),
        json!([{"code":"written","message":"A summary.","evidence":[]}]),
        json!([]),
        json!([]),
    )
}
fn key_96_writer(_: &Value) -> Value {
    summary_writer(
        json!({"text":"Station KXYZ crossed 30 C.","key":format!("k{}", "d".repeat(95))}),
    )
}
fn key_97_writer(_: &Value) -> Value {
    summary_writer(
        json!({"text":"Station KXYZ crossed 30 C.","key":format!("k{}", "d".repeat(96))}),
    )
}
fn text_4096_bytes_writer(_: &Value) -> Value {
    summary_writer(json!({"text":format!("{}x", "\u{20ac}".repeat(1365))}))
}
fn text_4098_bytes_writer(_: &Value) -> Value {
    summary_writer(json!({"text":"\u{20ac}".repeat(1366)}))
}
fn key_not_an_id_writer(_: &Value) -> Value {
    summary_writer(json!({"text":"Station KXYZ crossed 30 C.","key":"kxyz:2026-10-01"}))
}
fn open_writer(_: &Value) -> Value {
    demo::result(
        "ok",
        json!({"summary":{"text":"Verdict YES.","verdict":"YES"}}),
        json!([{"code":"written","message":"An extra field.","evidence":[]}]),
        json!([]),
        json!([]),
    )
}

#[test]
fn a_summary_is_the_closed_host_type_and_its_key_keys_the_sink() {
    let writer = |run: botcore::team::NodeFn| {
        let mut cat = host();
        cat.add(botcore::team::Builtin {
            package: "bc-test/writer",
            version: "1.0.0",
            free: true,
            descriptor: summary_only_writer,
            run,
        });
        let mut d = three_draft();
        d["team"]["nodes"][2]["use"] =
            json!({"package":"bc-test/writer","capability":"verdict-writer","range":"1.0.0"});
        let p = plan(&d, &cat, None, None);
        virt(run_of(&p), &cat)
    };
    fn run_of(p: &Value) -> engine::Run<'_> {
        run("three", "tr-1", p, station_inputs(json!(315)))
    }
    let o = writer(keyed_writer);
    assert_eq!(
        o.intents[0]["key"], "kxyz-2026-10-01",
        "the summary's key wins over the default"
    );
    assert_eq!(
        botcore::team::effects::sink_path(&o.intents[0]).unwrap(),
        "team/preview/kxyz-2026-10-01.json"
    );

    // Ruling R26: the key is a Core id, 1 to 96.
    let o = writer(key_96_writer);
    assert_eq!(o.intents[0]["key"].as_str().unwrap().len(), 96);
    assert_eq!(
        botcore::team::effects::sink_path(&o.intents[0])
            .unwrap()
            .len(),
        "team/preview/".len() + 96 + ".json".len()
    );
    for bad in [key_97_writer as botcore::team::NodeFn, key_not_an_id_writer] {
        let o = writer(bad);
        assert_eq!(
            receipt(&o, "writer")["detail"],
            json!({"code":"BAD_RESULT","cause":"SUMMARY_SHAPE"})
        );
        assert!(o.intents.is_empty());
    }
    // Text is counted in bytes: 4,096 bytes pass, 1,366 three-byte characters (4,098 bytes) do not.
    let o = writer(text_4096_bytes_writer);
    assert_eq!(receipt(&o, "writer")["status"], "ok");
    assert_eq!(o.intents.len(), 1);
    let o = writer(text_4098_bytes_writer);
    assert_eq!(
        receipt(&o, "writer")["detail"],
        json!({"code":"BAD_RESULT","cause":"SUMMARY_SHAPE"})
    );

    // Any field beyond text and key is refused at the summary port, so it
    // never reaches a sink (ruling R26).
    let o = writer(open_writer);
    let w = receipt(&o, "writer");
    assert_eq!(
        w["detail"],
        json!({"code":"BAD_RESULT","cause":"SUMMARY_SHAPE"}),
        "no field beyond text and key"
    );
    assert_ne!(receipt(&o, "preview")["status"], "ok");
    assert!(o.intents.is_empty());

    // The stock writer gives the verdict on its own typed port, beside a text-only summary.
    let cat = host();
    let p = plan(&three_draft(), &cat, None, None);
    let o = virt(run_of(&p), &cat);
    let w = receipt(&o, "writer");
    assert_eq!(w["status"], "ok");
    let values = &w["values"];
    assert_eq!(values["verdict"]["verdict"], "YES", "{w}");
    assert!(
        w["outputs"]["verdict"].is_string(),
        "the verdict port has its own output digest"
    );
    assert_eq!(
        values["summary"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["text"]
    );

    // A sink's config key that is not a Core id is refused by the engine.
    let mut d = three_draft();
    d["team"]["nodes"][3]["config"] = json!({"key":"preview:one"});
    let p = plan(&d, &cat, None, None);
    let o = virt(run_of(&p), &cat);
    assert_eq!(
        receipt(&o, "preview")["detail"],
        json!({"code":"BAD_RESULT","cause":"INTENT_KEY"})
    );
    assert!(o.intents.is_empty());
}

// Ruling R27: a refusal at call time explains itself as the preview does.
/// The stock host, except that one package is refused at call time with the
/// catalogue's own wording, as a package catalogue does.
struct RefusesReader(BuiltinCatalogue);
impl botcore::team::Catalogue for RefusesReader {
    fn candidates(&self, package: &str, capability: &str) -> Vec<botcore::team::Candidate> {
        self.0.candidates(package, capability)
    }
    fn invoke(&self, pin: &Value, call: &Value) -> Result<Value, String> {
        if pin["package"] == "bc-demo/station-reader" {
            let words = json!({"explanation":"station-reader 1.0.0 needs an entitlement this project no longer holds.",
                "remedy":"Renew the entitlement, or leave this node out.","free_path":"bc-demo/station-reader-f reads the same station for free."});
            return Err(format!("RIGHT_MISSING{}{}", botcore::team::SEP, words));
        }
        self.0.invoke(pin, call)
    }
}

#[test]
fn a_call_time_refusal_carries_the_preview_words_and_the_catalogues_own_unchanged() {
    // Withdrawn after planning: the receipt explains it with the words team.plan gives for the same code.
    let p = plan(&composition_draft(), &host(), None, None);
    let mut withdrawn = host();
    withdrawn.withdraw("author-one-synthetic/depth-addon", "1.0.0");
    let preview = botcore::team::compile(&composition_draft(), &withdrawn, None, None).unwrap_err();
    assert_eq!(preview.code, "COMPONENT_WITHDRAWN");
    let o = virt(
        run("comp", "tr-1", &p, station_inputs(json!(280))),
        &withdrawn,
    );
    let depth = receipt(&o, "depth");
    assert_eq!(
        (depth["status"].clone(), depth["outcome"].clone()),
        (json!("error"), json!("host_error")),
        "status and outcome unchanged"
    );
    assert_eq!(depth["detail"]["cause"], "COMPONENT_WITHDRAWN");
    assert_eq!(depth["detail"]["explanation"], preview.message());
    assert_eq!(depth["detail"]["remedy"], preview.remedy());
    assert_eq!(
        depth["attempts"][0]["error"], "COMPONENT_WITHDRAWN",
        "attempts record the code alone"
    );

    // A catalogue's own words pass through unchanged, on the receipt and on the run's missing output.
    let cat = RefusesReader(host());
    let p = plan(&three_draft(), &host(), None, None);
    let o = virt(run("three", "tr-1", &p, station_inputs(json!(315))), &cat);
    let reader = receipt(&o, "reader");
    assert_eq!(
        reader["detail"],
        json!({"code":"BAD_RESULT","cause":"RIGHT_MISSING",
        "explanation":"station-reader 1.0.0 needs an entitlement this project no longer holds.",
        "remedy":"Renew the entitlement, or leave this node out.","free_path":"bc-demo/station-reader-f reads the same station for free."})
    );
    assert_eq!(reader["attempts"][0]["error"], "RIGHT_MISSING");
    let summary = o.run["missing"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["output"] == "summary")
        .unwrap()
        .clone();
    assert_eq!(
        summary["node"], "writer",
        "the output's own node did not run"
    );
    let mut words = reader["detail"].clone();
    words["node"] = json!("reader");
    assert_eq!(
        summary["refusals"],
        json!([words]),
        "the missing output names the refusal upstream of it"
    );
    assert!(
        o.run["retry_scope"]
            .as_array()
            .unwrap()
            .contains(&json!("reader")),
        "{}",
        o.run["retry_scope"]
    );
}

#[test]
fn input_is_a_valid_node_id_and_only_the_colon_prefix_reads_the_team_log() {
    let mut d = three_draft();
    d["team"]["nodes"][0]["id"] = json!("input");
    d["team"]["nodes"][1]["in"]["temperature"] = json!("input.reading");
    let cat = host();
    let p = plan(&d, &cat, None, None);
    let o = virt(run("three", "tr-1", &p, station_inputs(json!(315))), &cat);
    assert_eq!(said(&o.run), "YES");
}
