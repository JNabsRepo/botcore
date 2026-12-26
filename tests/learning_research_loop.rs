//! Loop A, the person's research loop (AC-27), end to end through the agent
//! API (one CLI process per call) and the exported evidence.
//!
//! Every event, forecast and label here is synthetic and fictional. The loop
//! exercises registration, sealing, independent outcomes, scoring, a miss,
//! a source correction, recomputation, a challenger on the same eligible
//! population, stress, shadow, review, a limited promotion that only proposes
//! a successor team revision, a regression, reversion, requalification and an
//! unseen transfer. Nothing here is evidence of real forecasting skill.
mod common;
use common::Session;
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

fn t(day: &str, hour: u32) -> String {
    format!("{day}T{hour:02}:00:00.000000Z")
}
fn evidence(name: &str, v: &Value) {
    println!("EVIDENCE {name} {v}");
    if let Some(dir) = std::env::var_os("W04_EVIDENCE") {
        let p = std::path::Path::new(&dir).join(format!("{name}.json"));
        std::fs::write(p, serde_json::to_vec_pretty(v).unwrap()).unwrap();
    }
}

struct Ev {
    id: String,
    family: String,
    related: Vec<String>,
    resolves: String,
    subject: &'static str,
    quality_low: bool,
    critical: bool,
    truth: Option<u64>,
    base: u64,
    chal: u64,
}
fn ev(id: String, resolves: String, subject: &'static str, truth: u64) -> Ev {
    Ev {
        family: format!("fam-{id}"),
        id,
        related: vec![],
        resolves,
        subject,
        quality_low: false,
        critical: false,
        truth: Some(truth),
        base: 5000,
        chal: if truth == 1 { 8000 } else { 2000 },
    }
}
fn events_json(list: &[Ev]) -> Value {
    json!(
        list.iter()
            .map(|e| {
                let mut v =
                    json!({"id":e.id,"family":e.family,"resolves":e.resolves,"subject":e.subject});
                if !e.related.is_empty() {
                    v["related"] = json!(e.related)
                }
                if e.quality_low {
                    v["quality"] = json!("low")
                }
                if e.critical {
                    v["critical"] = json!(true)
                }
                v
            })
            .collect::<Vec<_>>()
    )
}
fn plan(list: &[Ev], windows: Value, registered: &str, cutoff: &str, extra: Value) -> Value {
    let mut p = json!({
        "hypothesis":"Weighting the receipt clock improves fictional event forecasts",
        "registered_at":registered,"target":"binary outcome of each fictional event",
        "outcome_source":"fictional adjudicator, independent of both methods",
        "label_policy":"latest-adjudicated-at-cutoff","scoring":"brier-bps/1",
        "cohort":"synthetic events, one per family, forecasts sealed before the window opens",
        "eligibility":"every event resolving inside the evaluation window",
        "arms":{"baseline":{"version":"baseline-1","producer":"method-baseline"},
                "challenger":{"version":"receipt-2","producer":"method-receipt"}},
        "comparator":"baseline","minimum_effect_bps2":1000000,"tolerable_harm_bps2":0,
        "min_independent_families":25,
        "cost":{"currency":"USD","per_forecast_minor":0,"value_bps2_per_minor":1000000},
        "stopping":"fixed sample: score once at the registered cutoff",
        "cutoff":cutoff,"windows":windows,"events":events_json(list),"data_class":"synthetic"});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}
fn seal_arm(
    x: &mut Session,
    study: &Value,
    arm: &str,
    list: &[Ev],
    at: &str,
    pick: fn(&Ev) -> Value,
) -> Value {
    let mut f = json!({});
    for e in list {
        f[&e.id] = pick(e);
    }
    x.call(
        "forecast.run",
        json!({"phase":"seal","study":study,"arm":arm,"forecasts":f,"at":at}),
    )
}
fn label(
    x: &mut Session,
    study: &Value,
    id: &str,
    value: Option<u64>,
    status: &str,
    known: &str,
) -> Value {
    let mut l = json!({"study":study,"event":id,"status":status,"known_at":known,
        "source":{"issuer":"fictional-adjudicator","kind":"adjudication","record":format!("adj-{id}")}});
    if let Some(v) = value {
        l["value"] = json!(v)
    }
    x.call("forecast.label", json!({"label":l}))
}
fn score(x: &mut Session, study: &Value, cutoff: &str) -> Value {
    x.call(
        "forecast.run",
        json!({"phase":"score","study":study,"cutoff":cutoff}),
    )
}
fn millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}
// Scoring windows belong to the fixture. A new owner approval must be
// current on the host running the test and still expires in 60 seconds.
fn pilot_deadline() -> String {
    let year: u16 = botcore::now()[..4].parse().unwrap();
    t(&format!("{}-12-31", year + 1), 0)
}
fn approve(x: &mut Session, report: &Value, args: &Value) -> Value {
    x.call(
        "review.record",
        json!({"kind":"promotion","target":report,"basis":[report],"disposition":"accept",
        "scope":{"args":args,"rollback":true,"expiry":millis()+60000}}),
    )["revision"]
        .clone()
}
fn team() -> Value {
    json!({"template":"team/1","project":"Forecasts","free_only":true,"team":{"schema":"bc.team/1",
        "purpose":"Forecast fictional events from permitted local files","mode":"replay",
        "cutoff":"2026-09-01T00:00:00.000000Z","inputs":[{"name":"reports","type":"bc.type/timeline-1"}],
        "nodes":[{"id":"forecast","use":{"package":"sloppy-stakes/calibration-scorer","capability":"calibration-scorer","range":{"min":"1.0.0","max":"2.0.0"}},
                  "in":{"timeline":"input:reports"},"config":{"method":{"producer":"method-baseline","version":"baseline-1"}}}],
        "outputs":[{"name":"forecast","from":"forecast.report"}],
        "policy":{"on_missing_required":"incomplete","on_unsupported_clause":"review","on_unlicensed":"refuse_affected_use"},
        "effects":["project_preview"],"forbidden":["external_write","payment","telemetry"]}})
}

/// A fresh child study of `n` families, the challenger better on all of them
/// unless `twist` changes one.
fn child(prefix: &str, n: usize, start_day: u32, month: &str, subject: &'static str) -> Vec<Ev> {
    (1..=n)
        .map(|i| {
            let day = start_day + (i as u32 % 5);
            ev(
                format!("{prefix}{i:02}"),
                t(&format!("{month}-{day:02}"), 12),
                subject,
                (i % 2) as u64,
            )
        })
        .collect()
}
fn run_child(
    x: &mut Session,
    parent: &Value,
    kind: &str,
    list: &[Ev],
    win: (&str, &str),
    reg: &str,
    known: &str,
    cutoff: &str,
) -> (Value, Value) {
    let p = plan(
        list,
        json!({"evaluation":{"start":win.0,"end":win.1}}),
        reg,
        win.0,
        json!({"parent":parent,"kind":kind}),
    );
    let study = x.call("forecast.run", json!({"phase":"register","study":p}))["study"].clone();
    let at = reg.replace("T00:", "T01:");
    // A shadow arm may never request an effect.
    let effects = x.raw("forecast.run", json!({"phase":"seal","study":study,"arm":"challenger","forecasts":{},"at":at,"effects":[{"kind":"alert"}]}));
    assert_eq!(effects["error"]["code"], "EFFECTS_FORBIDDEN", "{effects}");
    seal_arm(x, &study, "baseline", list, &at, |e| json!(e.base));
    seal_arm(x, &study, "challenger", list, &at, |e| json!(e.chal));
    for e in list {
        label(x, &study, &e.id, e.truth, "final", known);
    }
    let r = score(x, &study, cutoff);
    (study, r)
}

/// An independent recomputation from the exported evidence alone, written
/// without the scorer's code: integer sums, its own gcd, its own label view.
fn recompute(export: &Value) {
    fn gcd(a: u128, b: u128) -> u128 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let seals = &export["seals"];
    let mut checked = 0;
    for report in export["reports"].as_array().unwrap() {
        let s = &report["summary"];
        let mut sums = [0u128; 2];
        let mut n = 0u128;
        let (mut wins, mut losses) = (0, 0);
        for (event, label_id) in s["vintage"].as_object().unwrap() {
            let Some(lid) = label_id.as_str() else {
                continue;
            };
            let lab = export["labels"][event]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["id"] == lid)
                .unwrap();
            if lab["body"]["status"] != "final" {
                continue;
            }
            let y = lab["body"]["value"].as_u64().unwrap() as i128 * 10_000;
            let b = seals["baseline"]["body"]["forecasts"][event]
                .as_u64()
                .unwrap() as i128;
            let c = seals["challenger"]["body"]["forecasts"][event]
                .as_u64()
                .unwrap() as i128;
            let (eb, ec) = ((b - y).pow(2) as u128, (c - y).pow(2) as u128);
            sums[0] += eb;
            sums[1] += ec;
            n += 1;
            if ec < eb {
                wins += 1
            } else if ec > eb {
                losses += 1
            }
        }
        for (i, arm) in ["baseline", "challenger"].iter().enumerate() {
            let den = n * 100_000_000;
            let g = gcd(sums[i], den);
            assert_eq!(
                s["arms"][arm]["brier"]["fraction"],
                format!("{}/{}", sums[i] / g, den / g),
                "independent recomputation of {arm} in {}",
                report["id"]
            );
        }
        assert_eq!(s["paired"]["wins"], wins);
        assert_eq!(s["paired"]["losses"], losses);
        checked += 1;
    }
    assert!(checked >= 2);
    println!("RECOMPUTED {checked} reports independently from the export");
}

#[test]
fn research_loop_from_method_to_reversion() {
    let mut x = Session::new();
    x.setup();

    // 1. Author a method and register it with its baseline before any answer.
    let mut list: Vec<Ev> = (1..=10)
        .map(|i| {
            ev(
                format!("t{i:02}"),
                t(&format!("2026-07-{:02}", i + 1), 12),
                "rates",
                u64::from(i <= 4),
            )
        })
        .collect();
    let mut validation = ev("v01".into(), t("2026-08-10", 12), "rates", 1);
    validation.related = vec!["contract-shared".into()];
    list.push(validation);
    for i in 1..=32 {
        let subject = if i % 2 == 0 { "rates" } else { "weather" };
        let mut e = ev(
            format!("e{i:02}"),
            t(&format!("2026-09-{:02}", 2 + i % 25), 12),
            subject,
            (i % 3 == 0) as u64,
        );
        if i == 7 || i == 20 {
            // Two confident misses. The first turns out to be a label error.
            e.chal = if e.truth == Some(1) { 2000 } else { 8000 };
        }
        e.quality_low = matches!(i, 3 | 4 | 5);
        list.push(e);
    }
    // A repeated report of e01, a contract linked to a validation event, and
    // one event outside every window.
    let mut dup = ev("e01-repeat".into(), t("2026-09-20", 12), "weather", 0);
    dup.family = "fam-e01".into();
    list.push(dup);
    let mut linked = ev("e40".into(), t("2026-09-21", 12), "rates", 1);
    linked.related = vec!["contract-shared".into()];
    list.push(linked);
    list.push(ev("e41".into(), t("2026-10-20", 12), "rates", 1));
    let windows = json!({"train":{"start":t("2026-07-01",0),"end":t("2026-08-01",0)},
        "validation":{"start":t("2026-08-01",0),"end":t("2026-09-01",0)},
        "evaluation":{"start":t("2026-09-01",0),"end":t("2026-10-01",0)}});
    let mut p = plan(
        &list,
        windows,
        &t("2026-06-30", 0),
        &t("2026-09-01", 0),
        json!({}),
    );
    p["arms"]["prior"] = json!({"kind":"base-rate"});
    p["arms"]["market"] = json!({"producer":"fictional-venue","max_staleness_s":3600});
    let reg = x.call("forecast.run", json!({"phase":"register","study":p}));
    evidence("a01-register", &reg);
    let study = reg["study"].clone();
    assert_eq!(reg["planned"], 32, "{reg}");
    let reasons: Vec<(String, String)> = reg["excluded"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["event"].as_str().unwrap().into(),
                e["reason"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert!(
        reasons.contains(&("e01-repeat".into(), "duplicate-family".into())),
        "{reasons:?}"
    );
    assert!(
        reasons.contains(&("e40".into(), "family-overlap".into())),
        "{reasons:?}"
    );
    assert!(
        reasons.contains(&("e41".into(), "outside-window".into())),
        "{reasons:?}"
    );
    assert_eq!(reg["development"].as_array().unwrap().len(), 11);

    // Development labels are known before the forecast and feed the prior.
    for e in list
        .iter()
        .filter(|e| e.id.starts_with('t') || e.id.starts_with('v'))
    {
        label(&mut x, &study, &e.id, e.truth, "final", &t("2026-08-20", 0));
    }

    // 2. Predict against sealed evidence, before any evaluation outcome.
    let eval: Vec<&Ev> = list
        .iter()
        .filter(|e| e.id.starts_with('e') && e.id.len() == 3 && e.id != "e40" && e.id != "e41")
        .collect();
    assert_eq!(eval.len(), 32);
    let mut fb = json!({});
    let mut fc = json!({});
    let mut fm = json!({});
    for e in &eval {
        fb[&e.id] = json!(e.base);
        fc[&e.id] = json!(e.chal);
        let quoted = match e.id.as_str() {
            "e11" => t("2026-08-29", 0),                   // stale by two days
            "e12" => "2026-09-01T01:00:00.000000Z".into(), // after the cutoff
            _ => "2026-08-31T23:50:00.000000Z".into(),
        };
        fm[&e.id] = json!({"bps": if e.truth == Some(1) {7000} else {3000}, "quoted_at": quoted});
    }
    let lookahead = x.raw("forecast.run", json!({"phase":"seal","study":study,"arm":"challenger","forecasts":fc,
        "at":"2026-08-31T23:00:00.000000Z","inputs":[{"ref":"proof","known_at":"2026-09-03T00:00:00.000000Z"}]}));
    assert_eq!(lookahead["error"]["code"], "LOOKAHEAD", "{lookahead}");
    x.call("forecast.run", json!({"phase":"seal","study":study,"arm":"baseline","forecasts":fb,"at":"2026-08-31T20:00:00.000000Z"}));
    x.call("forecast.run", json!({"phase":"seal","study":study,"arm":"challenger","forecasts":fc,"at":"2026-08-31T23:00:00.000000Z",
        "version":"receipt-2","inputs":[{"ref":"proof","known_at":"2026-08-30T00:00:00.000000Z"}]}));
    x.call("forecast.run", json!({"phase":"seal","study":study,"arm":"market","forecasts":fm,"at":"2026-08-31T23:55:00.000000Z"}));

    // 3. Receive independently sourced outcomes. Two stay unresolved.
    for (i, e) in eval.iter().enumerate() {
        let known = if i % 2 == 0 {
            t("2026-10-02", 0)
        } else {
            t("2026-10-04", 0)
        };
        match e.id.as_str() {
            "e31" => {
                label(&mut x, &study, &e.id, None, "disputed", &known);
            }
            "e32" => {}
            _ => {
                label(&mut x, &study, &e.id, e.truth, "final", &known);
            }
        }
    }
    // 4. Score.
    let first = score(&mut x, &study, &t("2026-10-05", 0));
    evidence("a02-score", &first);
    let s1 = &first["summary"];
    assert_eq!(s1["denominator"]["planned"], 32);
    assert_eq!(s1["denominator"]["scored"], 30);
    assert_eq!(s1["denominator"]["unresolved"]["disputed"], 1);
    assert_eq!(s1["denominator"]["unresolved"]["unlabelled"], 1);
    assert_eq!(
        s1["arms"]["market"]["invalid"]["stale-quote"], 1,
        "{}",
        s1["arms"]["market"]
    );
    assert_eq!(s1["arms"]["market"]["invalid"]["lookahead-quote"], 1);
    assert_eq!(
        s1["arms"]["prior"]["forecast"], 32,
        "base rate from development labels"
    );
    assert!(
        s1["comparisons"]["challenger-vs-prior"].is_object()
            && s1["comparisons"]["challenger-vs-market"].is_object()
    );
    assert_eq!(s1["paired"]["losses"], 2);
    assert_eq!(
        s1["verdict"]["verdict"], "eligible-for-shadow",
        "{}",
        s1["verdict"]
    );

    // 5. Inspect a failure: the strongest counterexample is a challenger miss.
    let miss_event = s1["paired"]["counterexample"]["event"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(miss_event == "e07" || miss_event == "e20");
    let misses = s1["arms"]["challenger"]["misses"].as_array().unwrap();
    assert!(misses.iter().any(|m| m["event"] == "e07"));
    let old_label =
        x.call("forecast.run", json!({"phase":"export","study":study}))["export"]["body"]["labels"]
            ["e07"][0]["id"]
            .clone();
    let classified = x.call("miss.classify", json!({"miss":{"study":study,"report":first["report"],"event":"e07","arm":"challenger",
        "class":"data-error","settle":"The adjudicator's second source for e07 settles it","evidence":[old_label]}}));
    evidence("a03-miss", &classified);
    assert_eq!(classified["route"], "correction-review");
    let open = x.call("review.list", json!({"kind":"miss","status":"open"}));
    assert_eq!(open["items"][0]["target"], classified["miss"]);

    // 6. Correct a source: a new vintage for e07, the old one kept.
    let corrected = x.call("forecast.label", json!({"label":{"study":study,"event":"e07","status":"final","value":1,
        "known_at":t("2026-10-06",0),"source":{"issuer":"fictional-adjudicator","kind":"adjudication","record":"adj-e07-second"},
        "supersedes":old_label,"reason":"The first adjudication read the wrong source","class":"data-error"}}));
    evidence("a04-correction", &corrected);
    assert_eq!(corrected["vintage"], 2);
    assert_eq!(corrected["affected"][0]["report"], first["report"]);

    // 7. Recompute and compare the challenger on the same eligible population.
    let second = score(&mut x, &study, &t("2026-10-06", 0));
    evidence("a05-rescored", &second);
    let s2 = &second["summary"];
    assert_eq!(s2["restates"], first["report"]);
    assert_eq!(s2["impact"]["events_changed"], json!(["e07"]));
    assert_eq!(s2["paired"]["losses"], 1);
    assert_eq!(s2["denominator"]["planned"], s1["denominator"]["planned"]);
    assert_eq!(s2["verdict"]["verdict"], "eligible-for-shadow");
    let again = score(&mut x, &study, &t("2026-10-05", 0));
    assert_eq!(
        again["report"], first["report"],
        "the older score stays explainable"
    );

    // Which conclusions survive cost, delay, quality, censoring and coverage.
    let stress = x.call(
        "forecast.run",
        json!({"phase":"stress","study":study,"cutoff":t("2026-10-06",0),"scenarios":[
        {"name":"outcome-delay-3d","outcome_delay_s":259200},
        {"name":"challenger-ready-2h-earlier","seal_delay_s":7200},
        {"name":"drop-low-quality","quality":"exclude-low"},
        {"name":"censor-worst","censor":"worst"},
        {"name":"drop-10-best","drop_best":10},
        {"name":"cost-5-cents","cost":{"challenger":5}},
        {"name":"cost-50-cents","cost":{"challenger":50}}]}),
    );
    evidence("a06-stress", &stress);
    let rows = stress["scenarios"].as_array().unwrap();
    let by = |n: &str| rows.iter().find(|r| r["name"] == n).unwrap().clone();
    assert_eq!(by("outcome-delay-3d")["ordering"], "challenger");
    assert_eq!(by("outcome-delay-3d")["promote"], false);
    assert_eq!(
        by("outcome-delay-3d")["reason"],
        "insufficient independent events"
    );
    assert_eq!(by("challenger-ready-2h-earlier")["reason"], "coverage loss");
    assert_eq!(by("challenger-ready-2h-earlier")["ordering"], "unknown");
    assert_eq!(by("drop-low-quality")["promote"], true);
    assert_eq!(by("censor-worst")["promote"], true);
    assert_eq!(by("drop-10-best")["promote"], false);
    assert_eq!(by("cost-5-cents")["worth_cost"], true);
    assert_eq!(by("cost-50-cents")["worth_cost"], false);
    // The direction survives wherever there is any paired evidence. The
    // promotion conclusion does not survive delay, readiness or coverage loss.
    for r in rows {
        if r["families"].as_u64().unwrap() > 0 {
            assert_eq!(r["ordering"], "challenger", "{r}");
        }
    }
    assert_eq!(stress["survives"]["ordering"], false);
    assert_eq!(stress["survives"]["promote"], false);

    // 8. Shadow on fresh, unseen families with no effects.
    let shadow_list = child("s", 26, 2, "2026-10", "rates");
    let (shadow, sr) = run_child(
        &mut x,
        &study,
        "shadow",
        &shadow_list,
        (&t("2026-10-01", 0), &t("2026-11-01", 0)),
        &t("2026-09-30", 0),
        &t("2026-11-02", 0),
        &t("2026-11-03", 0),
    );
    evidence("a07-shadow", &sr);
    assert_eq!(
        sr["summary"]["verdict"]["verdict"], "eligible-for-promotion-review",
        "{}",
        sr["summary"]["verdict"]
    );
    assert_eq!(sr["summary"]["paired"]["incomplete_pairs"], 0);

    // 9-10. Review, then a limited promotion that only proposes a successor.
    let args = json!({"study":shadow,"report":sr["report"],"stage":"pilot","reason":"pilot on the forecast node only",
        "scope":{"nodes":["forecast"],"expires":pilot_deadline()},"team":team()});
    let denied = x.plan("forecast.promote", args.clone());
    assert_eq!(
        x.cli(&denied)["error"]["code"],
        "REVIEW_REQUIRED",
        "an agent's unapproved pilot request fails"
    );
    // Without the team it applies to, no successor can be proposed.
    let mut bare = args.clone();
    bare.as_object_mut().unwrap().remove("team");
    let ap_bare = approve(&mut x, &sr["report"], &bare);
    let mut qb = x.plan("forecast.promote", bare);
    qb["approval"] = ap_bare;
    assert_eq!(x.cli(&qb)["error"]["code"], "TEAM_REQUIRED");
    let mut expired = args.clone();
    expired["scope"]["expires"] = json!(botcore::now());
    let stale_approval = approve(&mut x, &sr["report"], &expired);
    let mut stale = x.plan("forecast.promote", expired);
    stale["approval"] = stale_approval;
    let rejection = x.cli(&stale);
    assert_eq!(rejection["error"]["code"], "REVIEW_REQUIRED", "{rejection}");
    let approval = approve(&mut x, &sr["report"], &args);
    let mut q = x.plan("forecast.promote", args.clone());
    q["approval"] = approval;
    let promoted = x.cli(&q);
    evidence("a08-promote", &promoted);
    assert_eq!(promoted["status"], "ok", "{promoted}");
    let pilot_succ = promoted["result"]["successor"].clone();
    assert_eq!(promoted["result"]["state"], "proposed");
    assert_eq!(
        promoted["result"]["team"]["team"]["nodes"][0]["config"]["method"]["version"],
        "receipt-2"
    );
    // team-node-v1 §10.1 record form: replace the node's whole /config,
    // with `from` equal to the current value.
    assert_eq!(promoted["result"]["change"][0]["path"], "/config");
    assert_eq!(
        promoted["result"]["change"][0]["from"]["method"]["version"],
        "baseline-1"
    );
    assert_eq!(
        promoted["result"]["change"][0]["to"]["method"]["version"],
        "receipt-2"
    );

    // 11. The pilot block catches a critical miss: a linked regression case
    // opens and the successor is held.
    let mut pilot_list = child("p", 26, 2, "2026-11", "rates");
    pilot_list[0].critical = true;
    pilot_list[0].chal = if pilot_list[0].truth == Some(1) {
        1000
    } else {
        9000
    };
    let (pilot, pr) = run_child(
        &mut x,
        &shadow,
        "pilot",
        &pilot_list,
        (&t("2026-11-01", 0), &t("2026-12-01", 0)),
        &t("2026-10-31", 0),
        &t("2026-12-02", 0),
        &t("2026-12-03", 0),
    );
    evidence("a09-pilot", &pr);
    assert_eq!(pr["summary"]["verdict"]["verdict"], "reject");
    assert!(
        pr["summary"]["verdict"]["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("critical miss"))
    );
    let regression = x.call("review.list", json!({"kind":"regression","status":"open"}));
    assert_eq!(
        regression["items"].as_array().unwrap().len(),
        1,
        "{regression}"
    );
    assert_eq!(regression["items"][0]["risk"], "critical");

    // 12. Prove reversion: the restoring successor brings back the base team.
    let rv = x.apply(
        "forecast.revert",
        json!({"successor":pilot_succ,"reason":"critical miss in the pilot block"}),
    );
    evidence("a10-revert", &rv);
    assert_eq!(rv["reverts"], pilot_succ);
    assert_eq!(rv["state"], "withdrawn");
    assert_eq!(rv["team"], team());
    assert_eq!(rv["change"][0]["path"], "/config");
    assert_eq!(rv["change"][0]["to"]["method"]["version"], "baseline-1");

    // 13. The old shadow cannot be promoted again: requalify on fresh data.
    let args2 = json!({"study":shadow,"report":sr["report"],"stage":"pilot","reason":"try again","scope":{"nodes":["forecast"],"expires":pilot_deadline()},"team":team()});
    let ap2 = approve(&mut x, &sr["report"], &args2);
    let mut q2 = x.plan("forecast.promote", args2);
    q2["approval"] = ap2;
    assert_eq!(x.cli(&q2)["error"]["code"], "REQUALIFY_REQUIRED");
    let rq_list = child("r", 26, 2, "2026-12", "rates");
    let (rq, rr) = run_child(
        &mut x,
        &pilot,
        "requalify",
        &rq_list,
        (&t("2026-12-01", 0), &t("2026-12-10", 0)),
        &t("2026-11-30", 0),
        &t("2026-12-11", 0),
        &t("2026-12-12", 0),
    );
    evidence("a11-requalify", &rr);
    assert_eq!(
        rr["summary"]["verdict"]["verdict"],
        "eligible-for-promotion-review"
    );
    let args3 = json!({"study":rq,"report":rr["report"],"stage":"pilot","reason":"requalified on fresh families","scope":{"nodes":["forecast"],"expires":pilot_deadline()},"team":team()});
    let ap3 = approve(&mut x, &rr["report"], &args3);
    let mut q3 = x.plan("forecast.promote", args3);
    q3["approval"] = ap3;
    assert_eq!(x.cli(&q3)["status"], "ok");

    // 14. A later unseen transfer on a different subject.
    let tr_list = child("w", 26, 10, "2026-12", "elections");
    let (_, trr) = run_child(
        &mut x,
        &study,
        "transfer",
        &tr_list,
        (&t("2026-12-10", 0), &t("2026-12-16", 0)),
        &t("2026-12-09", 0),
        &t("2026-12-17", 0),
        &t("2026-12-18", 0),
    );
    evidence("a12-transfer", &trr);
    assert_eq!(
        trr["summary"]["verdict"]["verdict"], "transfer-confirmed",
        "{}",
        trr["summary"]["verdict"]
    );

    // Export the evidence and recompute every report from it independently.
    let export = x.call("forecast.run", json!({"phase":"export","study":study}));
    evidence("a13-export", &export);
    recompute(&export["export"]["body"]);
    let rec = x.call("record.get", json!({"record":export["export"]["record"]}));
    assert_eq!(rec["value"]["digest"], export["export"]["digest"]);

    // The usefulness decision for operator views (AC-32, Core half).
    let d = &export["export"]["body"]["decision"];
    let dec = &d["body"];
    assert_eq!(dec["schema"], "bc.learning-decision/1");
    assert_eq!(dec["kind"], "usefulness");
    let newest = export["export"]["body"]["reports"]
        .as_array()
        .unwrap()
        .iter()
        .max_by_key(|r| r["cutoff"].as_str().unwrap().to_owned())
        .unwrap();
    assert_eq!(dec["report"], newest["id"]);
    assert_eq!(dec["decision"], newest["summary"]["verdict"]["verdict"]);
    assert_eq!(
        dec["counterexample"],
        newest["summary"]["paired"]["counterexample"]
    );
    assert!(!dec["counterexample"].is_null());
    assert_eq!(dec["corrections"][0]["event"], "e07");
    assert_eq!(dec["restatements"].as_array().unwrap().len(), 1);
    assert_eq!(dec["reversible_action"]["op"], "forecast.revert");
    assert_eq!(dec["labels"], "synthetic");
    assert!(
        dec["excluded_inputs"]
            .as_array()
            .unwrap()
            .contains(&json!("conversion"))
    );
    for id in dec["evidence"].as_array().unwrap() {
        let got = x.raw("record.get", json!({"record":id}));
        assert_eq!(got["status"], "ok", "drill-down to {id}");
    }
    let stored = x.call("record.get", json!({"record":d["record"]}));
    assert_eq!(stored["value"]["body"], *dec);
}

mod team_support;

/// The scored method is the config that the real, stock DAG used. No label is
/// part of team.input. A record with a different graph cannot license the edit.
#[test]
fn scored_station_rule_survives_owner_application_and_undo() {
    let mut x = Session::new();
    let draft = team_support::three_draft();
    x.call(
        "access.bootstrap",
        json!({"root":"practice-root","policy":"practice"}),
    );
    let created = x.apply(
        "project.create",
        json!({"root":"practice-root","draft":draft}),
    );
    x.project = created["project"].as_str().unwrap().into();
    let plan_digest = x.call("team.plan", json!({}))["plan"]["plan_digest"].clone();
    let mut challenger = draft.clone();
    challenger["team"]["nodes"][1]["config"]["threshold_tenths"] = json!(320);
    let arms = json!({"baseline":{"version":"v1","producer":"station-300","binding":{
        "node":"judge","use":draft["team"]["nodes"][1]["use"],"config":{"threshold_tenths":300}}},
        "challenger":{"version":"v2","producer":"station-320","binding":{
        "node":"judge","use":draft["team"]["nodes"][1]["use"],"config":{"threshold_tenths":320}}}});
    let mut parent = Value::Null;
    let mut last = Value::Null;
    let mut rows = Vec::new();
    let mut summaries = Vec::new();
    let mut first = Value::Null;
    for (month, reg, end, values) in [
        (
            "09",
            "2026-08-30",
            "2026-10-01",
            [
                314, 311, 313, 328, 309, 315, 310, 314, 308, 307, 311, 325, 313, 314, 312, 299,
                318, 311, 315, 319, 312, 317, 309, 310, 316, 314,
            ],
        ),
        (
            "10",
            "2026-09-30",
            "2026-11-01",
            [
                316, 309, 301, 317, 305, 313, 336, 310, 316, 311, 303, 311, 318, 310, 315, 315,
                303, 292, 318, 302, 312, 309, 311, 318, 316, 315,
            ],
        ),
    ] {
        let start = t(&format!("2026-{month}-01"), 0);
        let mut cases = child(
            &format!("station{month}"),
            26,
            2,
            &format!("2026-{month}"),
            "station",
        );
        let mut p = plan(
            &cases,
            json!({"evaluation":{"start":start,"end":t(end,0)}}),
            &t(reg, 0),
            &start,
            json!({"hypothesis":"The higher alert threshold improves held-out station forecasts",
                 "arms":arms,"target":"independent synthetic station alert"}),
        );
        if !parent.is_null() {
            p["parent"] = parent.clone();
            p["kind"] = json!("shadow");
        }
        if parent.is_null() {
            let mut malformed = p.clone();
            malformed["arms"]["challenger"]["binding"]["node"] = json!("reader");
            assert_ne!(
                x.raw(
                    "forecast.run",
                    json!({"phase":"register","study":malformed})
                )["status"],
                "ok"
            );
        }
        let study = x.call("forecast.run", json!({"phase":"register","study":p}))["study"].clone();
        for (i, case) in cases.iter_mut().enumerate() {
            let seen = format!("{reg}T00:{i:02}:00.000000Z");
            let report = json!({"schema":"bc.team-input/1","name":"report","revision":case.id,
              "known_at":seen,"corrects":null,"value":{"id":case.id,"station":case.id,"temp_tenths":values[i],"observed":seen}});
            // An append is committed once. Both comparisons read its exact revision.
            let accepted = x.call("team.run", json!({"inputs":[report],"mode":"shadow"}));
            let alt = x.call("team.run", json!({"mode":"shadow","draft":challenger}));
            let joined = x.call(
                "team.compare",
                json!({"control":accepted["run"],"candidate":alt["run"]}),
            );
            assert_eq!(joined["run_causes"], json!([]), "{joined}");
            let forecast = |r: &Value| match team_support::said(r).as_str() {
                Some("YES") => 8000,
                Some("NO") => 2000,
                _ => panic!("{r}"),
            };
            case.base = forecast(&accepted);
            case.chal = forecast(&alt);
            if first.is_null() {
                first = accepted.clone();
            }
            rows.push(json!({"study":study,"input":report,"baseline":case.base,"challenger":case.chal,"runs":[accepted["run"],alt["run"]],"outputs":[accepted["outputs_digest"],alt["outputs_digest"]],"compared":joined["denominators"]}));
        }
        seal_arm(&mut x, &study, "baseline", &cases, &t(reg, 1), |e| {
            json!(e.base)
        });
        seal_arm(&mut x, &study, "challenger", &cases, &t(reg, 1), |e| {
            json!(e.chal)
        });
        // Synthetic adjudicator reports are a separate source. A shared miss and
        // one contrary observation remain in the denominator.
        for (i, c) in cases.iter().enumerate() {
            let y = if month == "09" {
                [3, 11, 18].contains(&i)
            } else {
                [6, 16].contains(&i)
            };
            label(&mut x, &study, &c.id, Some(y as u64), "final", &t(end, 1));
        }
        let s = score(&mut x, &study, &t(end, 2));
        assert_eq!(s["summary"]["paired"]["families"], 26, "{s}");
        assert_eq!(s["summary"]["verdict"]["promote"], true, "{s}");
        summaries.push(s.clone());
        parent = study;
        last = s["report"].clone();
    }
    let args = json!({"study":parent,"report":last,"stage":"pilot","reason":"synthetic local station rehearsal",
        "scope":{"nodes":["judge"],"base_plan_digest":plan_digest,"base_revision":"R1","expires":pilot_deadline()},"team":draft});
    let mut wrong = args.clone();
    wrong["team"] = challenger.clone();
    let auth = approve(&mut x, &last, &wrong);
    let mut q = x.plan("forecast.promote", wrong);
    q["approval"] = auth;
    assert_eq!(x.cli(&q)["error"]["code"], "STALE_REV");
    let auth = approve(&mut x, &last, &args);
    let mut q = x.plan("forecast.promote", args);
    q["approval"] = auth;
    let reply = x.cli(&q);
    assert_eq!(reply["status"], "ok", "{reply}");
    let proposed = &reply["result"];
    assert_eq!(proposed["team"], challenger);
    let record = x.call("record.get", json!({"record":proposed["successor"]}));
    let delta = &record["value"]["body"];
    assert_eq!(delta["evidence"]["report"], last, "{record}");
    let mut expired = delta.clone();
    expired["scope"]["expires"] = json!(botcore::now());
    let mut edited = delta.clone();
    edited["change"][0]["to"]["threshold_tenths"] = json!(330);
    for invalid in [expired, edited] {
        // Hypothetical comparisons remain possible, writing a stale or
        // altered recommendation under its former approval does not.
        x.call("project.diff", json!({"base":"R1","candidate":invalid}));
        let q = x.plan(
            "project.apply",
            json!({"base":"R1","draft":invalid,"lock":"team-v1"}),
        );
        assert_eq!(x.cli(&q)["error"]["code"], "REVIEW_REQUIRED");
    }
    let applied = x.apply(
        "project.apply",
        json!({"base":"R1","draft":delta,"lock":"team-v1"}),
    );
    assert_eq!(applied["revision"], "R2");
    assert_eq!(
        team_support::said(&x.call("team.run", json!({"mode":"shadow"}))),
        "NO"
    );
    let rv = x.apply(
        "forecast.revert",
        json!({"successor":proposed["successor"],"reason":"synthetic pilot complete"}),
    );
    assert_eq!(rv["team"], draft);
    let back = x.call("record.get", json!({"record":rv["successor"]}));
    let reverse = &back["value"]["body"];
    assert_eq!(rv["state"], "proposed");
    assert_eq!(reverse["base_revision"], "R2");
    assert_eq!(
        reverse["base_plan_digest"],
        x.call("team.plan", json!({}))["plan"]["plan_digest"]
    );
    let mut changed = reverse.clone();
    changed["change"][0]["to"]["threshold_tenths"] = json!(290);
    let q = x.plan(
        "project.apply",
        json!({"base":"R2","draft":changed,"lock":"team-v1"}),
    );
    assert_eq!(x.cli(&q)["error"]["code"], "REVIEW_REQUIRED");
    let diff = x.call("project.diff", json!({"base":"R2","candidate":reverse}));
    assert_eq!(diff["changes"].as_array().unwrap().len(), 1);
    let undo = x.apply(
        "project.apply",
        json!({"base":"R2","draft":reverse,"lock":"team-v1"}),
    );
    assert_eq!(undo["revision"], "R3");
    assert_eq!(undo["changes"], diff["changes"]);
    assert_eq!(
        x.raw("project.diff", json!({"base":"R3","candidate":reverse}))["error"]["code"],
        "STALE_REV"
    );
    let replay = x.call("team.run", json!({"mode":"shadow"}));
    assert_eq!(team_support::said(&replay), "YES");
    let check = x.call("team.inspect", json!({"run":first["run"]}));
    assert_eq!(check["run"]["outputs_digest"], first["outputs_digest"]);
    evidence(
        "graph-pilot",
        &json!({"arms":arms,"rows":rows,"reports":summaries,"applied":applied["revision"],"reverted":undo["revision"],"earliest":first["outputs_digest"],"proposal":proposed["successor"],"report":last}),
    );
}

#[test]
fn a_critical_miss_elsewhere_cannot_mask_a_new_one_after_a_correction() {
    check_restatement("2026-09-12");
}

#[test]
fn a_correction_at_an_existing_cutoff_retains_its_original_and_impact() {
    check_restatement("2026-09-11");
}

fn check_restatement(last: &str) {
    let mut x = Session::new();
    x.setup();
    // Baseline misses line01. Line02 is initially on time. Later evidence
    // makes it a distinct critical failure for the otherwise better method.
    let mut list = child("line", 32, 1, "2026-09", "timetables");
    list[0].critical = true;
    list[0].base = 2000;
    list[1].critical = true;
    let cutoff = t("2026-09-01", 0);
    let p = plan(
        &list,
        json!({"evaluation":{"start":cutoff,"end":t("2026-09-20",0)}}),
        &t("2026-08-30", 0),
        &cutoff,
        json!({}),
    );
    let study = x.call("forecast.run", json!({"phase":"register","study":p}))["study"].clone();
    let at = t("2026-08-31", 0);
    seal_arm(&mut x, &study, "baseline", &list, &at, |e| json!(e.base));
    seal_arm(&mut x, &study, "challenger", &list, &at, |e| json!(e.chal));
    let first = t("2026-09-10", 0);
    let labels: Vec<_> = list
        .iter()
        .map(|e| label(&mut x, &study, &e.id, e.truth, "final", &first))
        .collect();
    let before = score(&mut x, &study, &first);
    assert_eq!(
        before["summary"]["verdict"]["verdict"],
        "eligible-for-shadow"
    );
    let latest = t(last, 0);
    let original = score(&mut x, &study, &latest);
    assert_eq!(original["summary"]["verdict"]["promote"], true);
    let late = t("2026-09-11", 0);
    let correction = x.call("forecast.label", json!({"label":{"study":study,"event":"line02","status":"final","value":1,
        "known_at":late,"source":{"issuer":"fictional-adjudicator","kind":"adjudication","record":"line02-corrected"},
        "supersedes":labels[1]["label"],"reason":"A delayed report confirms an early arrival","class":"data-error"}}));
    assert_eq!(correction["affected"][0]["report"], before["report"]);
    // Export before any explicit re-score. The newest decision must account
    // for a correction ingested after its cutoff had already been scored.
    let export = x.call("forecast.run", json!({"phase":"export","study":study}));
    let body = &export["export"]["body"];
    let decision = &body["decision"]["body"];
    assert_eq!(decision["cutoff"], latest);
    assert_eq!(decision["decision"], "reject");
    assert_eq!(decision["promote"], false);
    let reports = body["reports"].as_array().unwrap();
    assert!(
        reports
            .iter()
            .any(|r| r["id"] == original["report"] && r["summary"] == original["summary"])
    );
    let current = reports
        .iter()
        .find(|r| r["id"] == decision["report"])
        .unwrap();
    assert_eq!(current["summary"]["restates"], original["report"]);
    assert_eq!(
        current["summary"]["impact"]["events_changed"],
        json!(["line02"])
    );
    assert_eq!(current["summary"]["impact"]["promote_changed"], true);
    assert_eq!(current["summary"]["vintage"]["line02"], correction["label"]);
    assert_eq!(correction["affected"][1]["report"], original["report"]);
    assert_eq!(correction["affected"][1]["restated"], current["id"]);
    recompute(body);
    let after = score(&mut x, &study, &latest);
    assert_eq!(after["report"], current["id"]);
    assert_eq!(
        x.call("forecast.run", json!({"phase":"export","study":study})),
        export
    );

    let summary = &after["summary"];
    assert_eq!(summary["restates"], original["report"]);
    assert_eq!(summary["arms"]["baseline"]["misses"][0]["event"], "line01");
    assert_eq!(
        summary["arms"]["challenger"]["misses"][0]["event"],
        "line02"
    );
    assert_eq!(score(&mut x, &study, &first), before);
    assert_eq!(summary["verdict"]["verdict"], "reject");
    assert_eq!(summary["verdict"]["reason"], "critical miss");
    assert_eq!(summary["verdict"]["promote"], false);
}

#[test]
fn delayed_first_critical_label_refreshes_a_previously_passing_later_cutoff() {
    delayed_critical("2026-08-09", "2026-08-11");
}
#[test]
fn first_outcome_after_every_scored_cutoff_reopens_the_decision() {
    delayed_critical("2026-08-12", "2026-08-12");
}
fn delayed_critical(known: &str, expected: &str) {
    let mut x = Session::new();
    x.setup();
    let mut list = child("rail", 11, 1, "2026-08", "timetables");
    list[1].critical = true;
    let cutoff = t("2026-08-01", 0);
    let plan = plan(
        &list,
        json!({"evaluation":{"start":cutoff,"end":t("2026-08-07",0)}}),
        &t("2026-07-30", 0),
        &cutoff,
        json!({"min_independent_families":10}),
    );
    let study = x.call("forecast.run", json!({"phase":"register","study":plan}))["study"].clone();
    let at = t("2026-07-31", 0);
    seal_arm(&mut x, &study, "baseline", &list, &at, |e| json!(e.base));
    seal_arm(&mut x, &study, "challenger", &list, &at, |e| json!(e.chal));
    let early = t("2026-08-08", 0);
    let late = t("2026-08-11", 0);
    for e in list.iter().filter(|e| !e.critical) {
        label(&mut x, &study, &e.id, e.truth, "final", &early);
    }
    let earlier = score(&mut x, &study, &early);
    let later = score(&mut x, &study, &late);
    assert_eq!(later["summary"]["verdict"]["promote"], true);
    assert!(later["summary"]["vintage"]["rail02"].is_null());
    let first = label(&mut x, &study, "rail02", Some(1), "final", &t(known, 0));
    let exported = x.call("forecast.run", json!({"phase":"export","study":study}));
    let body = &exported["export"]["body"];
    let decision = &body["decision"]["body"];
    assert_eq!(decision["cutoff"], t(expected, 0));
    assert_eq!(decision["decision"], "reject");
    assert_eq!(decision["promote"], false);
    assert_ne!(first["affected"].as_array().unwrap().len(), 0);
    let reports = body["reports"].as_array().unwrap();
    assert!(
        reports
            .iter()
            .any(|r| r["id"] == later["report"] && r["summary"] == later["summary"])
    );
    let latest = reports
        .iter()
        .find(|r| r["id"] == decision["report"])
        .unwrap();
    assert_eq!(latest["summary"]["vintage"]["rail02"], first["label"]);
    assert_eq!(latest["summary"]["restates"], later["report"]);
    assert_eq!(latest["summary"]["impact"]["promote_changed"], true);
    assert_eq!(score(&mut x, &study, &early), earlier);
    recompute(body);
}
