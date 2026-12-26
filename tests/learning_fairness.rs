//! Fair claim tests for forecast studies (AC-27 workload): deliberate
//! look-ahead, stale quotation, outcome leakage, duplicate and related
//! families, a reused holdout, a challenger that drops hard cases, a small
//! sample and a no-winner result, each through the CLI. Then the baseline
//! learning operations and the new ones side by side in one project
//! (ruling R9). All events and labels are synthetic and fictional.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const REG: &str = "2026-09-01T00:00:00.000000Z";
const AT: &str = "2026-09-02T00:00:00.000000Z";
const CUT: &str = "2026-09-30T00:00:00.000000Z";
const KNOWN: &str = "2026-11-01T00:00:00.000000Z";
const SCORE: &str = "2026-11-02T00:00:00.000000Z";

fn day(d: u32) -> String {
    format!("2026-10-{d:02}T12:00:00.000000Z")
}
fn ev(id: &str, family: &str, resolves: &str) -> Value {
    json!({"id":id,"family":family,"resolves":resolves,"subject":"rates"})
}
fn plan(events: Vec<Value>, min_families: u64, extra: Value) -> Value {
    let mut p = json!({"hypothesis":"Method B forecasts fictional events better than method A",
        "registered_at":REG,"cutoff":CUT,"target":"binary outcome","outcome_source":"fictional adjudicator",
        "label_policy":"latest-adjudicated-at-cutoff","scoring":"brier-bps/1","cohort":"one per family",
        "eligibility":"every event resolving in the evaluation window",
        "arms":{"baseline":{"producer":"method-a","version":"a-1"},"challenger":{"producer":"method-b","version":"b-1"}},
        "comparator":"baseline","minimum_effect_bps2":1000000,"tolerable_harm_bps2":0,"min_independent_families":min_families,
        "cost":{"currency":"USD","per_forecast_minor":0,"value_bps2_per_minor":1},"stopping":"once at the cutoff",
        "windows":{"validation":{"start":"2026-09-01T00:00:00.000000Z","end":"2026-09-30T00:00:00.000000Z"},
            "evaluation":{"start":"2026-10-01T00:00:00.000000Z","end":"2026-10-31T00:00:00.000000Z"}},
        "events":events,"data_class":"synthetic"});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}
fn register(x: &mut Session, p: Value) -> Value {
    x.call("forecast.run", json!({"phase":"register","study":p}))
}
fn seal(x: &mut Session, study: &Value, arm: &str, f: Value) -> Value {
    x.call(
        "forecast.run",
        json!({"phase":"seal","study":study,"arm":arm,"forecasts":f,"at":AT}),
    )
}
fn label(x: &mut Session, study: &Value, e: &str, v: u64) -> Value {
    x.call("forecast.label", json!({"label":{"study":study,"event":e,"status":"final","value":v,"known_at":KNOWN,
        "source":{"issuer":"fictional-adjudicator","kind":"adjudication","record":format!("adj-{e}")}}}))
}
fn score(x: &mut Session, study: &Value) -> Value {
    x.call(
        "forecast.run",
        json!({"phase":"score","study":study,"cutoff":SCORE}),
    )
}
/// n independent families, truth alternating, and per-event forecasts.
fn population(prefix: &str, n: u32) -> Vec<(String, u64)> {
    (1..=n)
        .map(|i| (format!("{prefix}{i:02}"), (i % 2) as u64))
        .collect()
}
fn events(pop: &[(String, u64)]) -> Vec<Value> {
    pop.iter()
        .enumerate()
        .map(|(i, (id, _))| ev(id, &format!("fam-{id}"), &day(1 + (i as u32 % 28))))
        .collect()
}
fn forecasts(pop: &[(String, u64)], f: impl Fn(usize, u64) -> Value) -> Value {
    let mut m = json!({});
    for (i, (id, y)) in pop.iter().enumerate() {
        m[id] = f(i, *y);
    }
    m
}
/// Register, seal both arms, label everything, score.
fn run(
    x: &mut Session,
    pop: &[(String, u64)],
    min: u64,
    base: impl Fn(usize, u64) -> Value,
    chal: impl Fn(usize, u64) -> Value,
) -> (Value, Value) {
    let study = register(x, plan(events(pop), min, json!({})))["study"].clone();
    seal(x, &study, "baseline", forecasts(pop, base));
    seal(x, &study, "challenger", forecasts(pop, chal));
    for (id, y) in pop {
        label(x, &study, id, *y);
    }
    let r = score(x, &study);
    (study, r)
}
fn good(_: usize, y: u64) -> Value {
    json!(if y == 1 { 8000 } else { 2000 })
}
fn flat(_: usize, _: u64) -> Value {
    json!(5000)
}
fn evidence(name: &str, v: &Value) {
    println!("EVIDENCE {name} {v}");
    if let Some(dir) = std::env::var_os("W04_EVIDENCE") {
        let p = std::path::Path::new(&dir).join(format!("{name}.json"));
        std::fs::write(p, serde_json::to_vec_pretty(v).unwrap()).unwrap();
    }
}

#[test]
fn deliberate_look_ahead_stale_quotes_and_outcome_leakage_fail() {
    let mut x = Session::new();
    x.setup();
    let pop = population("e", 6);
    let mut p = plan(events(&pop), 3, json!({}));
    p["arms"]["market"] = json!({"producer":"fictional-market","max_staleness_s":3600});
    let study = register(&mut x, p)["study"].clone();

    // Sealing after the registered cutoff is look-ahead.
    let late = x.raw(
        "forecast.run",
        json!({"phase":"seal","study":study,"arm":"challenger",
        "forecasts":forecasts(&pop, good),"at":"2026-10-01T00:00:00.000000Z"}),
    );
    assert_eq!(late["error"]["code"], "LOOKAHEAD", "{late}");
    // An input that became known after the seal time is look-ahead.
    let future = x.raw("forecast.run", json!({"phase":"seal","study":study,"arm":"challenger",
        "forecasts":forecasts(&pop, good),"at":AT,"inputs":[{"ref":"feed-snapshot-9","known_at":"2026-09-03T00:00:00.000000Z"}]}));
    assert_eq!(future["error"]["code"], "LOOKAHEAD", "{future}");
    // A forecast that carries its outcome is leakage, whatever its value.
    let mut leaky = forecasts(&pop, good);
    leaky["e01"] = json!({"bps":8000,"outcome":1});
    let leak = x.raw(
        "forecast.run",
        json!({"phase":"seal","study":study,"arm":"challenger","forecasts":leaky,"at":AT}),
    );
    assert_eq!(leak["error"]["code"], "OUTCOME_LEAKAGE", "{leak}");

    seal(&mut x, &study, "baseline", forecasts(&pop, flat));
    seal(&mut x, &study, "challenger", forecasts(&pop, good));
    // Market quotes: one fresh, one stale (a day old at the cutoff), one
    // quoted after the cutoff. Only the fresh ones are scored.
    let q = |t: &str, b: u64| json!({"bps":b,"quoted_at":t});
    let fresh = "2026-09-29T23:30:00.000000Z";
    let market = json!({"e01":q(fresh,4000),"e02":q("2026-09-29T00:00:00.000000Z",6000),"e03":q("2026-10-01T00:00:00.000000Z",3000),
        "e04":q(fresh,6000),"e05":q(fresh,4000),"e06":q(fresh,6000)});
    seal(&mut x, &study, "market", market);
    for (id, y) in &pop {
        label(&mut x, &study, id, *y);
    }
    // Using a recorded outcome as a forecast input is leakage, even for a
    // new study registered afterwards.
    let any_label = x.call("forecast.run", json!({"phase":"inspect","study":study}));
    assert_eq!(any_label["summary"]["labels"]["e01"], 1);
    let other_pop = population("n", 6);
    let other = register(
        &mut x,
        plan(
            events(&other_pop),
            3,
            json!({"registered_at":"2026-09-01T00:00:00.000000Z"}),
        ),
    )["study"]
        .clone();
    let r = score(&mut x, &study);
    evidence("f01-market-quotes", &r);
    let leak_input = x.raw("forecast.run", json!({"phase":"seal","study":other,"arm":"challenger",
        "forecasts":forecasts(&other_pop, good),"at":AT,"inputs":[{"ref":r["report"],"known_at":AT}]}));
    assert_eq!(
        leak_input["error"]["code"], "OUTCOME_LEAKAGE",
        "{leak_input}"
    );

    let m = &r["summary"]["arms"]["market"];
    assert_eq!(m["invalid"]["stale-quote"], 1, "{m}");
    assert_eq!(m["invalid"]["lookahead-quote"], 1, "{m}");
    assert_eq!(m["scored"], 4);
    assert_eq!(m["forecast"], 4);
    // The challenger's own score is untouched by the market's bad quotes.
    assert_eq!(r["summary"]["arms"]["challenger"]["scored"], 6);
    assert!(r["summary"]["comparisons"]["challenger-vs-market"].is_object());
}

#[test]
fn related_events_stay_together_and_a_reused_holdout_becomes_development() {
    let mut x = Session::new();
    x.setup();
    let list = vec![
        ev("a1", "fa", &day(2)),
        ev("a2", "fa", &day(9)), // same family, same window: one unit only
        json!({"id":"b1","family":"fb","resolves":day(3),"subject":"rates","related":["contract-x"]}),
        json!({"id":"c1","family":"fc","resolves":day(4),"subject":"rates","related":["contract-x"]}), // related to b1
        json!({"id":"d0","family":"fd","resolves":"2026-09-20T12:00:00.000000Z","subject":"rates"}), // validation
        ev("d1", "fd", &day(5)), // the same family already seen in validation
        ev("z1", "fz", "2026-12-20T12:00:00.000000Z"), // outside every window
        ev("g1", "fg", &day(6)),
    ];
    let reg = register(&mut x, plan(list, 1, json!({})));
    evidence("f02-families", &reg);
    let reason = |id: &str| {
        reg["excluded"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["event"] == id)
            .map(|e| e["reason"].as_str().unwrap().to_owned())
    };
    assert_eq!(reason("a2").as_deref(), Some("duplicate-family"));
    assert_eq!(
        reason("c1").as_deref(),
        Some("duplicate-family"),
        "related contracts are one family"
    );
    assert_eq!(reason("d1").as_deref(), Some("family-overlap"));
    assert_eq!(reason("z1").as_deref(), Some("outside-window"));
    assert_eq!(reg["planned"], 3, "a1, b1 and g1");
    let study = reg["study"].clone();
    seal(
        &mut x,
        &study,
        "baseline",
        json!({"a1":5000,"b1":5000,"g1":5000}),
    );
    seal(
        &mut x,
        &study,
        "challenger",
        json!({"a1":8000,"b1":2000,"g1":8000}),
    );
    for (e, y) in [("a1", 1), ("b1", 0), ("g1", 1)] {
        label(&mut x, &study, e, y);
    }
    score(&mut x, &study);

    // A later study that reuses g1 (now opened) cannot hold it out again.
    let again = register(
        &mut x,
        plan(
            vec![ev("g1", "fg", &day(6)), ev("h1", "fh", &day(7))],
            1,
            json!({}),
        ),
    );
    evidence("f03-reused-holdout", &again);
    let ex = &again["excluded"][0];
    assert_eq!(
        (ex["event"].clone(), ex["reason"].clone()),
        (json!("g1"), json!("reused-holdout"))
    );
    assert!(
        again["development"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d == "g1"),
        "{again}"
    );
    assert_eq!(again["planned"], 1);
}

#[test]
fn a_challenger_cannot_win_by_dropping_hard_cases() {
    let mut x = Session::new();
    x.setup();
    let pop = population("h", 24);
    // Hard cases: the first six. The challenger would be confidently wrong
    // there, so it abstains on them and is excellent elsewhere.
    let hard = |i: usize| i < 6;
    let (_, dropped) = run(&mut x, &pop, 20, flat, |i, y| {
        if hard(i) { Value::Null } else { good(i, y) }
    });
    evidence("f04-dropped-hard-cases", &dropped);
    let v = &dropped["summary"]["verdict"];
    assert_eq!(v["verdict"], "reject", "{v}");
    assert!(
        v["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("coverage loss"))
    );
    assert_eq!(dropped["summary"]["arms"]["challenger"]["abstained"], 6);
    assert_eq!(dropped["summary"]["arms"]["challenger"]["scored"], 18);
    assert_eq!(dropped["summary"]["arms"]["baseline"]["scored"], 24);
    assert_eq!(v["promote"], false);

    // The same challenger made to answer every case is judged on all of
    // them: its hard-case errors count.
    let mut y = Session::new();
    y.setup();
    let (_, full) = run(&mut y, &pop, 20, flat, |i, t| {
        if hard(i) {
            json!(if t == 1 { 500 } else { 9500 })
        } else {
            good(i, t)
        }
    });
    evidence("f05-all-cases", &full);
    assert_eq!(full["summary"]["arms"]["challenger"]["scored"], 24);
    // Answering everything, it is worse than the baseline (0.255625 against
    // 0.25): the apparent win came only from the dropped cases.
    assert_eq!(full["summary"]["verdict"]["verdict"], "reject");
    assert!(
        full["summary"]["verdict"]["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("harm"))
    );
    assert!(!full["summary"]["paired"]["counterexample"].is_null());
}

#[test]
fn a_small_sample_gives_counts_and_an_explicit_insufficient_verdict() {
    let mut x = Session::new();
    x.setup();
    let pop = population("s", 4);
    let (_, r) = run(&mut x, &pop, 20, flat, good);
    evidence("f06-small-sample", &r);
    let s = &r["summary"];
    assert_eq!(s["verdict"]["verdict"], "hold");
    assert_eq!(s["verdict"]["reason"], "insufficient independent events");
    assert_eq!(s["verdict"]["promote"], false);
    assert_eq!(s["paired"]["families"], 4);
    assert_eq!(s["paired"]["wins"], 4);
    assert_eq!(s["denominator"]["scored"], 4);
    assert!(
        s["paired"]["median_ci_bps2"].is_null(),
        "no interval from four families"
    );
}

#[test]
fn no_winner_is_a_valid_result_and_cannot_be_promoted() {
    let mut x = Session::new();
    x.setup();
    let pop = population("w", 24);
    // Equal skill: the challenger is better on half the families and worse
    // by the same amount on the other half.
    // Baseline error 5000 everywhere (squared 25,000,000 bps²); the
    // challenger's error is 1000 or 7000, squared 1,000,000 or 49,000,000:
    // each pair of families differs by exactly -24,000,000 and +24,000,000.
    let (study, r) = run(&mut x, &pop, 20, flat, |i, y| {
        let err = if i % 2 == 0 { 1000 } else { 7000 };
        json!(if y == 1 { 10000 - err } else { err })
    });
    evidence("f07-no-winner", &r);
    let s = &r["summary"];
    assert_eq!(s["verdict"]["verdict"], "no-winner", "{}", s["verdict"]);
    assert_eq!(s["verdict"]["promote"], false);
    assert_eq!(s["paired"]["wins"], 12);
    assert_eq!(s["paired"]["losses"], 12);
    // Even with an owner's approval in hand, a no-winner report proposes
    // nothing.
    let team = json!({"template":"team/1","team":{"schema":"bc.team/1","nodes":[{"id":"forecast","config":{}}]}});
    let args = json!({"study":study,"report":r["report"],"stage":"pilot","reason":"try","scope":{"nodes":["forecast"],"expires":"2026-12-30T00:00:00.000000Z"},"team":team});
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let approval = x.call(
        "review.record",
        json!({"kind":"promotion","target":r["report"],"basis":[r["report"]],"disposition":"accept",
        "scope":{"args":args,"rollback":true,"expiry":ms + 60000}}),
    )["revision"]
        .clone();
    let mut q = x.plan("forecast.promote", args);
    q["approval"] = approval;
    assert_eq!(x.cli(&q)["error"]["code"], "REVIEW_REQUIRED");
    // The decision record says no winner, with nothing to undo.
    let ex = x.call("forecast.run", json!({"phase":"export","study":study}));
    let d = &ex["export"]["body"]["decision"]["body"];
    assert_eq!(d["decision"], "no-winner");
    assert_eq!(d["reversible_action"]["op"], Value::Null);
}

#[test]
fn baseline_learning_and_forecast_studies_side_by_side_in_one_project() {
    let mut x = Session::new();
    x.setup();
    // The baseline evaluation flow (unchanged operations).
    let old = x.call(
        "evaluation.run",
        json!({"phase":"register","study":{"trial":"A"}}),
    )["study"]
        .clone();
    let seal_old =
        x.call("evaluation.run", json!({"phase":"predict","study":old}))["prediction_seal"].clone();
    let scored = x.call(
        "evaluation.run",
        json!({"phase":"score","study":old,"predictions":seal_old["digest"]}),
    );
    let before = x.call("evaluation.run", json!({"phase":"inspect","study":old}));
    assert_eq!(
        before["summary"]["verdict"],
        "eligible-for-simulated-review"
    );

    // A new forecast study in the same project.
    let pop = population("p", 24);
    let (study, r) = run(&mut x, &pop, 20, flat, good);
    assert_eq!(r["summary"]["verdict"]["verdict"], "eligible-for-shadow");

    // The old report is untouched by the new work.
    let after = x.call("evaluation.run", json!({"phase":"inspect","study":old}));
    assert_eq!(after["report"], scored["report"]);
    assert_eq!(after["summary"], before["summary"]);

    // One approval path for both, and an approval never crosses over: the
    // owner's approval for the baseline candidate.promote cannot promote a
    // forecast successor, and the reverse.
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let monitor = x.apply("shadow.start", json!({"study":old,"baseline":"title","candidate":"canonical","from":1,"window":{"days":7,"simulated":true},"limits":{"spend":0}}));
    let shadow = x.call(
        "shadow.stop",
        json!({"shadow":monitor["shadow"],"reason":"complete"}),
    );
    let old_args = json!({"slot":"practice-routing","current":"title","next":"canonical","stage":"pilot","report":shadow["report"],"scope":"simulated","reason":"drill"});
    let old_ok = x.call("review.record", json!({"kind":"promotion","target":shadow["report"],"basis":[shadow["report"]],"disposition":"accept",
        "scope":{"args":old_args,"rollback":true,"expiry":ms + 60000}}))["revision"].clone();
    let team = json!({"template":"team/1","team":{"schema":"bc.team/1","nodes":[{"id":"forecast","config":{}}]}});
    let new_args = json!({"study":study,"report":r["report"],"stage":"pilot","reason":"x","scope":{"nodes":["forecast"],"expires":"2026-12-30T00:00:00.000000Z"},"team":team});
    let mut cross = x.plan("forecast.promote", new_args.clone());
    cross["approval"] = old_ok.clone();
    assert_eq!(
        x.cli(&cross)["error"]["code"],
        "REVIEW_REQUIRED",
        "a baseline approval cannot promote a forecast successor"
    );
    let mut used = x.plan("candidate.promote", old_args);
    used["approval"] = old_ok;
    let promoted = x.cli(&used);
    assert_eq!(promoted["status"], "ok", "{promoted}");
    // Both kinds of record sit in one queue and one record store.
    let rec = x.call("record.get", json!({"record":r["report"]}));
    assert_eq!(rec["value"]["schema"], "bc.forecast-report/1");
    let rec_old = x.call("record.get", json!({"record":scored["report"]}));
    assert!(rec_old["value"].is_object());
}

#[test]
fn every_learning_operation_explains_itself_from_discovery() {
    let mut x = Session::new();
    for op in [
        "forecast.run",
        "forecast.label",
        "forecast.promote",
        "forecast.revert",
        "miss.classify",
        "lesson.propose",
        "lesson.apply",
        "lesson.route",
        "lesson.revert",
        "teaching.run",
    ] {
        let d = x.call("system.describe", json!({"api":1,"operation":op}));
        let g = &d["binding"]["guide"];
        assert!(g["purpose"].as_str().is_some_and(|p| p.len() > 20), "{op}");
        let examples = d["examples"].as_array().unwrap();
        assert!(examples.len() >= 2, "{op} has a worked example");
        for q in examples {
            assert_eq!(q["op"], op);
            botcore::registry::envelope(op, q).unwrap_or_else(|e| panic!("{op} example {q}: {e}"));
        }
    }
    // The registration example in discovery registers as written.
    let d = x.call(
        "system.describe",
        json!({"api":1,"operation":"forecast.run"}),
    );
    x.setup();
    let reg = x.call("forecast.run", d["examples"][1]["args"].clone());
    assert_eq!(reg["planned"], 2);
    assert_eq!(reg["development"].as_array().unwrap().len(), 1);
}
