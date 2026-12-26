//! Builtin capabilities. `bc-host/*` are the host's effect sinks (the only
//! nodes that may request effects, ruling R4). `bc-demo/*` are synthetic
//! demonstrations (and `author-one-synthetic` the simulated paid add-on). They
//! stand in until the product workstream's packages land, and they use only
//! fictional data. The deadline four mirror the contract's shared fixture.
use super::catalogue::{Builtin, BuiltinCatalogue};
use super::txt;
use serde_json::{Value, json};

fn port(name: &str, ty: &str) -> Value {
    json!({"port":name,"type":ty})
}
fn with(mut p: Value, extra: Value) -> Value {
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}
fn cap(
    name: &str,
    inputs: Vec<Value>,
    outputs: Vec<Value>,
    reasons: &[&str],
    effects: &[&str],
) -> Value {
    json!({"schema":"bc.capability/2","name":name,"version":"1.0.0","execution":{"kind":"builtin"},
        "inputs":inputs,"outputs":outputs,"reasons":reasons,
        "config":{"schema":format!("bc.config/{name}-1"),"fields":[]},
        "state":{"bytes":0,"migrates_from":[]},
        "permissions":[{"action":"read","resource":"node-inputs"},{"action":"propose","resource":"node-outputs"}],
        "limits":{"input_bytes":32768,"output_bytes":8192,"state_bytes":0,"wall_ms":2000,"memory_mib":64},
        "effects":effects})
}
fn temp(unit: &str) -> Value {
    with(
        port("reading", "bc.type/temperature-1"),
        json!({"unit":unit}),
    )
}

pub fn d_rule_reader() -> Value {
    cap(
        "rule-reader",
        vec![
            port("v1", "bc.type/clause-set-1"),
            port("v2", "bc.type/clause-set-1"),
        ],
        vec![
            port("reviewed_deadlines_utc", "bc.type/reviewed-deadlines-1"),
            port("reviewed_evidence", "bc.type/evidence-set-1"),
        ],
        &["clause-read", "unsupported-clause"],
        &[],
    )
}
pub fn d_change_watcher() -> Value {
    cap(
        "rule-change-watcher",
        vec![port("deadlines", "bc.type/reviewed-deadlines-1")],
        vec![with(
            port("changed_interval", "bc.type/interval-1"),
            json!({"cardinality":"optional","nullable":true}),
        )],
        &["deadline-moved", "no-change-known", "missing-revision"],
        &[],
    )
}
pub fn d_same_bet() -> Value {
    cap(
        "same-bet-check",
        vec![
            port("evidence", "bc.type/evidence-set-1"),
            with(
                port("interval", "bc.type/interval-1"),
                json!({"cardinality":"optional","nullable":true}),
            ),
        ],
        vec![
            port("decision", "bc.type/equivalence-decision-1"),
            port("limits", "bc.type/comparison-limits-1"),
        ],
        &[
            "deadlines-same",
            "deadlines-differ",
            "equivalence-unsupported",
        ],
        &[],
    )
}
pub fn d_market_replay() -> Value {
    cap(
        "market-replay",
        vec![
            port("decision", "bc.type/equivalence-decision-1"),
            port("limits", "bc.type/comparison-limits-1"),
            port("timeline", "bc.type/timeline-1"),
        ],
        vec![port("report", "bc.type/replay-report-1")],
        &["replayed"],
        &[],
    )
}
pub fn d_station_reader() -> Value {
    cap(
        "station-reader",
        vec![port("report", "bc.type/station-report-1")],
        vec![temp("degC")],
        &["reading-ok", "reading-missing"],
        &[],
    )
}
pub fn d_station_reader_f() -> Value {
    cap(
        "station-reader-f",
        vec![port("report", "bc.type/station-report-1")],
        vec![temp("degF")],
        &["reading-ok"],
        &[],
    )
}
pub fn d_threshold_judge() -> Value {
    cap(
        "threshold-judge",
        vec![with(
            port("temperature", "bc.type/temperature-1"),
            json!({"unit":"degC"}),
        )],
        vec![port("verdict", "bc.type/verdict-1")],
        &["at-or-above", "below"],
        &[],
    )
}
pub fn d_verdict_writer() -> Value {
    // The summary is the host's closed type (rulings R25 and R26): text only.
    // The verdict itself travels on its own typed port.
    cap(
        "verdict-writer",
        vec![port("verdict", "bc.type/verdict-1")],
        vec![
            port("summary", "bc.type/summary-1"),
            port("verdict", "bc.type/verdict-1"),
        ],
        &["written"],
        &[],
    )
}
/// Host sink capabilities (ruling R4): the only nodes that request effects.
/// Each takes a `bc.type/summary-1` and requests one effect of its kind. A
/// null summary means there is nothing to send (ruling R18): the sink
/// answers `ok` with host reason `nothing-to-send`, a null intent output and
/// no effect intent. All four write on the owner's own computer, so they
/// take private summaries as well as public and fictional ones.
fn sink(name: &str, kind: &str) -> Value {
    let mut d = cap(
        name,
        vec![with(
            port("summary", "bc.type/summary-1"),
            json!({"nullable":true,"classification":"private"}),
        )],
        vec![with(
            port("intent", "bc.type/effect-ref-1"),
            json!({"nullable":true,"cardinality":"optional","classification":"private"}),
        )],
        &["intent-recorded"],
        &[kind],
    );
    d["config"] = json!({"schema":format!("bc.config/{name}-1"),"fields":[{"name":"key","type":"id","required":false}]});
    d
}
pub fn d_project_preview() -> Value {
    sink("project-preview", "project_preview")
}
pub fn d_review_queue() -> Value {
    sink("review-queue", "review_queue")
}
pub fn d_local_digest() -> Value {
    sink("local-digest", "local_digest")
}
pub fn d_local_file() -> Value {
    sink("local-file", "local_file")
}
pub fn d_rule_scan() -> Value {
    cap(
        "rule-scan",
        vec![port("rules", "bc.type/clause-set-1")],
        vec![port("limits", "bc.type/comparison-limits-1")],
        &["scanned"],
        &[],
    )
}
pub fn d_free_calibration() -> Value {
    cap(
        "free-calibration",
        vec![with(
            port("reading", "bc.type/temperature-1"),
            json!({"unit":"degC"}),
        )],
        vec![port("confidence", "bc.type/confidence-1")],
        &["calibrated"],
        &[],
    )
}
pub fn d_depth_addon() -> Value {
    cap(
        "depth-addon",
        vec![with(
            port("reading", "bc.type/temperature-1"),
            json!({"unit":"degC"}),
        )],
        vec![port("depth", "bc.type/depth-note-1")],
        &["depth-added"],
        &[],
    )
}
pub fn d_combine() -> Value {
    cap(
        "combine",
        vec![
            port("verdict", "bc.type/verdict-1"),
            port("limits", "bc.type/comparison-limits-1"),
            port("confidence", "bc.type/confidence-1"),
            with(
                port("depth", "bc.type/depth-note-1"),
                json!({"required":false,"cardinality":"optional","nullable":true}),
            ),
        ],
        vec![port("summary", "bc.type/combined-1")],
        &["combined"],
        &[],
    )
}
pub fn d_relay() -> Value {
    cap(
        "relay",
        vec![port("x", "bc.type/number-1")],
        vec![port("y", "bc.type/number-1")],
        &["relayed"],
        &[],
    )
}

pub fn result(
    status: &str,
    outputs: Value,
    reasons: Value,
    unknowns: Value,
    intents: Value,
) -> Value {
    json!({"schema":"bc.node-result/1","status":status,"outputs":outputs,"reasons":reasons,"unknowns":unknowns,"state":null,"intents":intents})
}
fn reason(code: &str, message: &str, evidence: Value) -> Value {
    json!([{"code":code,"message":message,"evidence":evidence}])
}

// Deadline team (contract section 8). Times are Core UTC strings, so string
// order is time order.
fn closes(set: &Value) -> Vec<(String, String, String)> {
    set["contracts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            (
                txt(&c["contract"]).to_owned(),
                txt(&c["closes"]).to_owned(),
                txt(&c["evidence"]).to_owned(),
            )
        })
        .collect()
}
fn run_rule_reader(call: &Value) -> Value {
    let (a, b) = (&call["inputs"]["v1"], &call["inputs"]["v2"]);
    let mut contracts = serde_json::Map::new();
    for (c, close, ev) in closes(a) {
        contracts.insert(
            c,
            json!({"before":close,"before_evidence":ev,"before_revision":a["revision"]}),
        );
    }
    for (c, close, ev) in closes(b) {
        let e = contracts.entry(c).or_insert(json!({}));
        e["after"] = json!(close);
        e["after_evidence"] = json!(ev);
        e["after_revision"] = b["revision"].clone();
    }
    let unsupported: Vec<Value> = b["clauses"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["kind"] != "closing")
        .cloned()
        .collect();
    let mut evidence: Vec<Value> = contracts
        .values()
        .flat_map(|c| [c["before_evidence"].clone(), c["after_evidence"].clone()])
        .filter(|e| !e.is_null())
        .collect();
    evidence.dedup();
    let now: serde_json::Map<String, Value> = contracts
        .iter()
        .map(|(k, c)| {
            (
                k.clone(),
                if c["after"].is_null() {
                    c["before"].clone()
                } else {
                    c["after"].clone()
                },
            )
        })
        .collect();
    result(
        "ok",
        json!({"reviewed_deadlines_utc":{"rule":"event at or before closing instant","zone":"UTC","contracts":contracts},
               "reviewed_evidence":{"items":evidence,"unsupported":unsupported,"closes":now,"revision":b["revision"]}}),
        reason(
            "clause-read",
            "Closing clauses read from both revisions.",
            json!(evidence),
        ),
        json!([]),
        json!([]),
    )
}
fn run_change_watcher(call: &Value) -> Value {
    let d = &call["inputs"]["deadlines"]["contracts"];
    let Some(m) = d.as_object() else {
        return result(
            "incomplete",
            json!({}),
            json!([]),
            json!([{"fact":"deadlines","why":"no reviewed deadlines"}]),
            json!([]),
        );
    };
    let mut moved = vec![];
    let mut now = vec![];
    for (c, x) in m {
        if x["after"].is_null() || x["before"].is_null() {
            return result(
                "incomplete",
                json!({}),
                reason(
                    "missing-revision",
                    "A contract lacks one revision.",
                    json!([c]),
                ),
                json!([{"fact":format!("{c} closing time"),"why":"one revision is missing"}]),
                json!([]),
            );
        }
        if x["after"] != x["before"] {
            moved.push(json!({"contract":c,"before":x["before"],"after":x["after"],"evidence":[x["before_evidence"],x["after_evidence"]],"revisions":[x["before_revision"],x["after_revision"]]}));
        }
        now.push(txt(&x["after"]).to_owned());
    }
    now.sort();
    if moved.is_empty() || now.first() == now.last() {
        return result(
            "ok",
            json!({"changed_interval":null}),
            reason(
                "no-change-known",
                "No closing time differs in what was known at the cutoff.",
                json!([]),
            ),
            json!([]),
            json!([]),
        );
    }
    let ev: Vec<Value> = moved
        .iter()
        .flat_map(|m| m["evidence"].as_array().unwrap().clone())
        .collect();
    result(
        "ok",
        json!({"changed_interval":{"from":now.first(),"to":now.last(),"moved":moved,"bounds":"(from, to]"}}),
        reason(
            "deadline-moved",
            "The rules used to close together. One now closes earlier, so an event in between can give different answers.",
            json!(ev),
        ),
        json!([]),
        json!([]),
    )
}
fn run_same_bet(call: &Value) -> Value {
    let ev = &call["inputs"]["evidence"];
    let interval = &call["inputs"]["interval"];
    let unsupported = ev["unsupported"].as_array().map_or(0, Vec::len);
    let differ = !interval.is_null();
    let decision = json!({"deadlines":if differ {"differ"} else {"same"},
        "summary":if differ {"deadlines differ"} else {"no deadline difference known"},
        "equivalence_claim_allowed":false,"changed_interval":interval,"closes":ev["closes"],"cites":ev["items"]});
    let limits = json!({"rule":"event at or before closing instant","window":interval,"unsupported":ev["unsupported"]});
    if unsupported > 0 {
        return result(
            "review",
            json!({"decision":decision,"limits":limits}),
            reason(
                "equivalence-unsupported",
                "A clause this check cannot read blocks any equivalence claim.",
                ev["items"].clone(),
            ),
            json!([{"fact":"unsupported clause","why":"not readable by this check; a person must decide"}]),
            json!([]),
        );
    }
    result(
        "ok",
        json!({"decision":decision,"limits":limits}),
        reason(
            if differ {
                "deadlines-differ"
            } else {
                "deadlines-same"
            },
            if differ {
                "The closing times differ."
            } else {
                "No closing difference is known at the cutoff."
            },
            ev["items"].clone(),
        ),
        json!([]),
        json!([]),
    )
}
fn run_market_replay(call: &Value) -> Value {
    let d = &call["inputs"]["decision"];
    let w = &d["changed_interval"];
    let events: Vec<Value> = call["inputs"]["timeline"]["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| {
            let at = txt(&e["at"]);
            let inside = !w.is_null() && at > txt(&w["from"]) && at <= txt(&w["to"]);
            json!({"id":e["id"],"at":at,"inside_changed_hour":inside})
        })
        .collect();
    // Closing rule: an event counts when it is at or before the closing instant.
    let events: Vec<Value> = events
        .into_iter()
        .map(|mut e| {
            let at = txt(&e["at"]).to_owned();
            let counts: serde_json::Map<String, Value> = d["closes"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(c, close)| (c.clone(), json!(at.as_str() <= txt(close))))
                .collect();
            e["counts"] = json!(counts);
            e
        })
        .collect();
    result(
        "ok",
        json!({"report":{"answer":d["summary"],"changed_hour":if w.is_null(){Value::Null}else{json!({"from":w["from"],"to":w["to"]})},
            "events":events,"closes":d["closes"],"cites":d["cites"],"equivalence_claim_allowed":false,"cutoff":call["cutoff"]}}),
        reason(
            "replayed",
            "Replayed the decision against point-in-time evidence.",
            d["cites"].clone(),
        ),
        json!([]),
        json!([]),
    )
}

// Three-bot team and the composition. Core's wire carries exact safe
// integers only, so temperatures are whole tenths of a degree.
fn tenths(v: &Value) -> Option<i64> {
    v.as_i64()
}
fn show(t: i64) -> String {
    format!(
        "{}{}.{}",
        if t < 0 { "-" } else { "" },
        t.abs() / 10,
        t.abs() % 10
    )
}
fn run_station_reader(call: &Value) -> Value {
    let r = &call["inputs"]["report"];
    match tenths(&r["temp_tenths"]) {
        Some(t) if r["malformed"] != true => result(
            "ok",
            json!({"reading":{"tenths":t,"station":r["station"],"observed":r["observed"]}}),
            reason("reading-ok", "Station reading accepted.", json!([])),
            json!([]),
            json!([]),
        ),
        _ => result(
            "incomplete",
            json!({}),
            reason(
                "reading-missing",
                "The report has no usable temperature.",
                json!([]),
            ),
            json!([{"fact":"temperature","why":"missing or malformed in the report"}]),
            json!([]),
        ),
    }
}
fn run_station_reader_f(call: &Value) -> Value {
    let r = &call["inputs"]["report"];
    let f = tenths(&r["temp_tenths"]).map(|c| (c * 9).div_euclid(5) + 320);
    result(
        "ok",
        json!({"reading":{"tenths":f}}),
        reason("reading-ok", "Station reading accepted.", json!([])),
        json!([]),
        json!([]),
    )
}
fn run_threshold_judge(call: &Value) -> Value {
    let Some(t) = tenths(&call["inputs"]["temperature"]["tenths"]) else {
        return result(
            "incomplete",
            json!({}),
            json!([]),
            json!([{"fact":"temperature","why":"the reading has no whole tenths of a degree"}]),
            json!([]),
        );
    };
    let limit = tenths(&call["config"]["threshold_tenths"]).unwrap_or(300);
    let hit = t >= limit;
    result(
        "ok",
        json!({"verdict":{"verdict":if hit {"YES"} else {"NO"},"tenths":t,"threshold_tenths":limit}}),
        reason(
            if hit { "at-or-above" } else { "below" },
            &format!(
                "{} C against a threshold of {} C (at or above counts).",
                show(t),
                show(limit)
            ),
            json!([]),
        ),
        json!([]),
        json!([]),
    )
}
fn run_verdict_writer(call: &Value) -> Value {
    let v = &call["inputs"]["verdict"];
    let text = format!(
        "Verdict {} at {} C.",
        txt(&v["verdict"]),
        show(v["tenths"].as_i64().unwrap_or(0))
    );
    result(
        "ok",
        json!({"summary":{"text":text},"verdict":v}),
        reason("written", "Verdict written as a summary.", json!([])),
        json!([]),
        json!([]),
    )
}
/// The sink's idempotency key (rulings R25 and R26): the summary's `key`,
/// else the node's config `key`, else `at-<logical_at>`. Each is a Core id;
/// a config key that is not one is refused by the engine (`INTENT_KEY`).
fn sink_key(call: &Value) -> String {
    match (
        call["inputs"]["summary"]["key"].as_str(),
        call["config"]["key"].as_str(),
    ) {
        (Some(k), _) | (None, Some(k)) => k.to_owned(),
        (None, None) => format!(
            "at-{}",
            txt(&call["logical_at"])
                .to_ascii_lowercase()
                .replace(':', "-")
        ),
    }
}
fn run_sink(call: &Value, kind: &str) -> Value {
    if call["inputs"]["summary"].is_null() {
        return result(
            "ok",
            json!({"intent":null}),
            reason(
                "nothing-to-send",
                "No summary was given, so no effect was requested.",
                json!([]),
            ),
            json!([]),
            json!([]),
        );
    }
    let key = sink_key(call);
    result(
        "ok",
        json!({"intent":{"kind":kind,"key":key}}),
        reason(
            "intent-recorded",
            "Effect requested from the host.",
            json!([]),
        ),
        json!([]),
        json!([{"kind":kind,"key":key,"payload":call["inputs"]["summary"]}]),
    )
}
fn run_project_preview(call: &Value) -> Value {
    run_sink(call, "project_preview")
}
fn run_review_queue(call: &Value) -> Value {
    run_sink(call, "review_queue")
}
fn run_local_digest(call: &Value) -> Value {
    run_sink(call, "local_digest")
}
fn run_local_file(call: &Value) -> Value {
    run_sink(call, "local_file")
}
fn run_rule_scan(call: &Value) -> Value {
    let n = call["inputs"]["rules"]["clauses"]
        .as_array()
        .map_or(0, Vec::len);
    result(
        "ok",
        json!({"limits":{"clauses":n,"rule":"event at or before closing instant"}}),
        reason("scanned", "Rules scanned.", json!([])),
        json!([]),
        json!([]),
    )
}
fn run_free_calibration(call: &Value) -> Value {
    let t = tenths(&call["inputs"]["reading"]["tenths"]).unwrap_or(0);
    result(
        "ok",
        json!({"confidence":{"band_tenths":5,"tenths":t}}),
        reason(
            "calibrated",
            "Free calibration applied: plus or minus 0.5 C.",
            json!([]),
        ),
        json!([]),
        json!([]),
    )
}
fn run_depth_addon(call: &Value) -> Value {
    let t = tenths(&call["inputs"]["reading"]["tenths"]).unwrap_or(0);
    result(
        "ok",
        json!({"depth":{"note":format!("Synthetic paid depth note for {} C.", show(t)),"publisher":"author-one-synthetic"}}),
        reason("depth-added", "Simulated paid add-on output.", json!([])),
        json!([]),
        json!([]),
    )
}
fn run_combine(call: &Value) -> Value {
    let i = &call["inputs"];
    let depth = if i["depth"].is_null() {
        json!({"absent":call["absent"]["depth"]})
    } else {
        i["depth"].clone()
    };
    result(
        "ok",
        json!({"summary":{"verdict":i["verdict"]["verdict"],"confidence":i["confidence"],"limits":i["limits"],"depth":depth}}),
        reason("combined", "Joined both branches.", json!([])),
        json!([]),
        json!([]),
    )
}
fn run_relay(call: &Value) -> Value {
    result(
        "ok",
        json!({"y":call["inputs"]["x"]}),
        reason("relayed", "Relayed.", json!([])),
        json!([]),
        json!([]),
    )
}

/// Host builtins: synthetic demo capabilities under publisher `bc-demo`,
/// plus one simulated paid add-on under `author-one-synthetic`.
pub const BUILTINS: &[Builtin] = &[
    Builtin {
        package: "bc-demo/rule-reader",
        version: "1.0.0",
        free: true,
        descriptor: d_rule_reader,
        run: run_rule_reader,
    },
    Builtin {
        package: "bc-demo/rule-change-watcher",
        version: "1.0.0",
        free: true,
        descriptor: d_change_watcher,
        run: run_change_watcher,
    },
    Builtin {
        package: "bc-demo/same-bet-check",
        version: "1.0.0",
        free: true,
        descriptor: d_same_bet,
        run: run_same_bet,
    },
    Builtin {
        package: "bc-demo/market-replay",
        version: "1.0.0",
        free: true,
        descriptor: d_market_replay,
        run: run_market_replay,
    },
    Builtin {
        package: "bc-demo/station-reader",
        version: "1.0.0",
        free: true,
        descriptor: d_station_reader,
        run: run_station_reader,
    },
    Builtin {
        package: "bc-demo/station-reader-f",
        version: "1.0.0",
        free: true,
        descriptor: d_station_reader_f,
        run: run_station_reader_f,
    },
    Builtin {
        package: "bc-demo/threshold-judge",
        version: "1.0.0",
        free: true,
        descriptor: d_threshold_judge,
        run: run_threshold_judge,
    },
    Builtin {
        package: "bc-demo/verdict-writer",
        version: "1.0.0",
        free: true,
        descriptor: d_verdict_writer,
        run: run_verdict_writer,
    },
    Builtin {
        package: "bc-host/project-preview",
        version: "1.0.0",
        free: true,
        descriptor: d_project_preview,
        run: run_project_preview,
    },
    Builtin {
        package: "bc-host/review-queue",
        version: "1.0.0",
        free: true,
        descriptor: d_review_queue,
        run: run_review_queue,
    },
    Builtin {
        package: "bc-host/local-digest",
        version: "1.0.0",
        free: true,
        descriptor: d_local_digest,
        run: run_local_digest,
    },
    Builtin {
        package: "bc-host/local-file",
        version: "1.0.0",
        free: true,
        descriptor: d_local_file,
        run: run_local_file,
    },
    Builtin {
        package: "bc-demo/rule-scan",
        version: "1.0.0",
        free: true,
        descriptor: d_rule_scan,
        run: run_rule_scan,
    },
    Builtin {
        package: "bc-demo/free-calibration",
        version: "1.0.0",
        free: true,
        descriptor: d_free_calibration,
        run: run_free_calibration,
    },
    Builtin {
        package: "author-one-synthetic/depth-addon",
        version: "1.0.0",
        free: false,
        descriptor: d_depth_addon,
        run: run_depth_addon,
    },
    Builtin {
        package: "bc-demo/combine",
        version: "1.0.0",
        free: true,
        descriptor: d_combine,
        run: run_combine,
    },
    Builtin {
        package: "bc-demo/relay",
        version: "1.0.0",
        free: true,
        descriptor: d_relay,
        run: run_relay,
    },
];

pub fn catalogue() -> BuiltinCatalogue {
    BuiltinCatalogue::new(BUILTINS)
}

/// What the stock host offers without any installed package: the four sinks
/// and the synthetic station and composition demonstrations. The deadline
/// stand-ins and the simulated paid add-on are left out, so the first-party
/// products and every paid product reach a host only as installed packages.
pub fn host() -> BuiltinCatalogue {
    let keep = |b: &&Builtin| {
        b.free
            && (b.package.starts_with("bc-host/")
                || !matches!(
                    b.package,
                    "bc-demo/rule-reader"
                        | "bc-demo/rule-change-watcher"
                        | "bc-demo/same-bet-check"
                        | "bc-demo/market-replay"
                ))
    };
    BuiltinCatalogue::new(&BUILTINS.iter().filter(keep).copied().collect::<Vec<_>>())
}

/// The same deadline capabilities under the contract's reserved first-party
/// names, for the shared fixture only. The products workstream replaces these.
pub fn reserved_deadline_catalogue() -> BuiltinCatalogue {
    BuiltinCatalogue::new(&[
        Builtin {
            package: "sloppy-stakes/rule-reader",
            version: "1.0.0",
            free: true,
            descriptor: d_rule_reader,
            run: run_rule_reader,
        },
        Builtin {
            package: "sloppy-stakes/rule-change-watcher",
            version: "1.0.0",
            free: true,
            descriptor: d_change_watcher,
            run: run_change_watcher,
        },
        Builtin {
            package: "sloppy-stakes/same-bet-check",
            version: "1.0.0",
            free: true,
            descriptor: d_same_bet,
            run: run_same_bet,
        },
        Builtin {
            package: "sloppy-stakes/market-replay",
            version: "1.0.0",
            free: true,
            descriptor: d_market_replay,
            run: run_market_replay,
        },
    ])
}

/// The starter draft (ruling R28): a team built only from free host nodes
/// that compiles as written. A station report is read, judged against a
/// threshold, written as a summary and previewed in the project. Fictional.
pub fn starter() -> Value {
    let node = |id: &str, package: &str, wiring: Value| json!({"id":id,"use":{"package":package,"capability":package.split('/').nth(1).unwrap_or(""),"range":{"min":"1.0.0","max":"2.0.0"}},"in":wiring});
    let mut judge = node(
        "judge",
        "bc-demo/threshold-judge",
        json!({"temperature":"reader.reading"}),
    );
    judge["config"] = json!({"threshold_tenths":300});
    json!({"template":"team/1","project":"Starter team","free_only":true,"team":{"schema":"bc.team/1",
        "purpose":"Read a station report, judge it against 30.0 C, write the verdict and preview it in the project",
        "mode":"once","inputs":[{"name":"report","type":"bc.type/station-report-1"}],
        "nodes":[node("reader","bc-demo/station-reader",json!({"report":"input:report"})), judge,
                 node("writer","bc-demo/verdict-writer",json!({"verdict":"judge.verdict"})),
                 node("preview","bc-host/project-preview",json!({"summary":"writer.summary"}))],
        "outputs":[{"name":"summary","from":"writer.summary"},{"name":"verdict","from":"writer.verdict"},
                   {"name":"preview","from":"preview.intent","required":false}],
        "effects":["project_preview"],"forbidden":["external_write","payment","telemetry"]}})
}

/// An example value for a host demonstration type, so the first run of a
/// starter team needs nothing from outside the program. `None` for any
/// other type: the caller supplies its own value.
pub fn example_value(ty: &str, at: &str) -> Option<Value> {
    match ty {
        "bc.type/station-report-1" => {
            Some(json!({"id":"rep-1","station":"KXYZ","temp_tenths":315,"observed":at}))
        }
        _ => None,
    }
}
