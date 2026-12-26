//! Loop B, the product loop (AC-28), Core side, end to end through the agent
//! API (one CLI process per call) and the exported records the site renders.
//!
//! The concrete mistake is the flagship correction corr-a-1 from
//! contracts/flagship-deadline-fixture.json: published 2026-10-02 08:40Z,
//! known 09:00Z. A synthetic learner that uses the publication clock says it
//! was known at 08:50Z. The transfer test uses a different subject (weather
//! station reports). Every item and learner here is synthetic and fictional;
//! nothing is evidence about real readers.
mod common;
use common::Session;
use serde_json::{Value, json};

fn tm(day: &str, hm: &str) -> String {
    format!("{day}T{hm}:00.000000Z")
}
fn evidence(name: &str, v: &Value) {
    println!("EVIDENCE {name} {v}");
    if let Some(dir) = std::env::var_os("W04_EVIDENCE") {
        let p = std::path::Path::new(&dir).join(format!("{name}.json"));
        std::fs::write(p, serde_json::to_vec_pretty(v).unwrap()).unwrap();
    }
}
fn item(
    id: &str,
    subject: &str,
    published: Option<&str>,
    received: Option<&str>,
    cutoff: &str,
) -> Value {
    json!({"id":id,"subject":subject,"published":published,"received":received,"cutoff":cutoff,"rights":"cleared"})
}
const DEAD: &str = "contract-deadlines";
const STATION: &str = "station-reports";
const COURT: &str = "court-filings";
const P: &str = "2026-10-02T08:40:00.000000Z";
const K: &str = "2026-10-02T09:00:00.000000Z";

/// The flagship correction at one cutoff.
fn corr(id: &str, cutoff: &str) -> Value {
    item(id, DEAD, Some(P), Some(K), cutoff)
}
fn station() -> Vec<Value> {
    let d = "2026-10-05";
    vec![
        item(
            "w1",
            STATION,
            Some(&tm(d, "06:00")),
            Some(&tm(d, "06:20")),
            &tm(d, "06:10"),
        ),
        item(
            "w2",
            STATION,
            Some(&tm(d, "07:00")),
            Some(&tm(d, "07:05")),
            &tm(d, "07:30"),
        ),
        // The closing instant itself counts (Examples.json closing rule).
        item(
            "w3",
            STATION,
            Some(&tm(d, "08:00")),
            Some(&tm(d, "08:30")),
            &tm(d, "08:30"),
        ),
        // No receipt time recorded: the honest answer is unknown.
        item("w4", STATION, Some(&tm(d, "09:00")), None, &tm(d, "09:30")),
        item(
            "w5",
            STATION,
            Some(&tm(d, "10:00")),
            Some(&tm(d, "10:45")),
            &tm(d, "10:30"),
        ),
    ]
}
fn court() -> Vec<Value> {
    let d = "2026-10-07";
    vec![
        item(
            "c1",
            COURT,
            Some(&tm(d, "15:55")),
            Some(&tm(d, "16:10")),
            &tm(d, "16:00"),
        ),
        item(
            "c2",
            COURT,
            Some(&tm(d, "11:00")),
            Some(&tm(d, "11:00")),
            &tm(d, "11:00"),
        ),
        item(
            "c3",
            COURT,
            Some(&tm(d, "09:00")),
            Some(&tm(d, "09:20")),
            &tm(d, "12:00"),
        ),
        item("c4", COURT, None, None, &tm(d, "12:00")),
    ]
}
fn ex(id: &str, cutoff: &str, answer: &str) -> Value {
    json!({"id":id,"subject":DEAD,"published":P,"received":K,"cutoff":cutoff,"answer":answer})
}
/// The explanation the tutor had: true, but with no example that tells the
/// two clocks apart, so it changes nothing for the confused learner.
fn old_explanation() -> Value {
    json!({"id":"ex-knowledge-time","version":1,"subject":DEAD,
        "text":"What you knew is what had reached you. Check when the correction arrived.",
        "claims":{"time_basis":"received"},
        "examples":[{"id":"x-old","subject":DEAD,"published":"2026-10-01T09:00:00.000000Z","received":"2026-10-01T09:05:00.000000Z",
            "cutoff":"2026-10-01T12:00:00.000000Z","answer":"known"}]})
}
/// The one changed explanation. It keeps the old one inside it.
fn new_explanation() -> Value {
    json!({"id":"ex-knowledge-time","version":2,"subject":DEAD,
        "text":"corr-a-1 was published at 08:40 but reached the desk at 09:00. At 08:50 it was not yet known. At 09:00 exactly it was known: the closing instant counts.",
        "claims":{"time_basis":"received","boundary":"inclusive"},
        "examples":[ex("x-0850", &tm("2026-10-02", "08:50"), "not-known"), ex("x-0900", K, "known")],
        "previous":old_explanation()})
}
/// A harmful rewrite that reads like a simplification but contradicts the
/// closing rule (an event at the closing instant counts).
fn bad_explanation() -> Value {
    json!({"id":"ex-knowledge-time","version":3,"subject":DEAD,
        "text":"Count a correction only if it arrived strictly before the cutoff.",
        "claims":{"time_basis":"received","boundary":"exclusive"},
        "examples":[ex("x-0850", &tm("2026-10-02", "08:50"), "not-known"), ex("x-0900", K, "not-known")],
        "previous":new_explanation()})
}
fn confused() -> Value {
    json!({"state":{"time_basis":"published","boundary":"inclusive","missing":"unknown"}})
}
fn lesson(
    supporting: &[&Value],
    contrary: &Value,
    test: &Value,
    explanation: Value,
    supersedes: Option<&Value>,
) -> Value {
    let mut l = json!({"name":"knowledge-time-not-publication-time",
        "action":"Teach that the receipt clock decides what was known, with the corr-a-1 08:50 and 09:00 examples",
        "owner":"tutor-owner","scope":{"topic":"knowledge-time","clock":"receipt-recorded"},
        "applies_to":["tutor","agents-card","edge-reference","editorial-queue"],
        "never_affect":["user-results","editorial-conclusions","rights-and-grants","prices-and-offers"],
        "supporting":supporting,"opposing":[],"contrary_search":contrary,
        "excluded_uses":["sales-prompts","model-training"],"risk":"low","expires":"2027-04-01T00:00:00.000000Z",
        "test":test,"rollback":{"restore":"previous reviewed version","note":"withdraw everywhere if none"},
        "revisit":"any regression failure, a contrary case, or a subject where receipt time is not recorded",
        "content":{"explanation":explanation}});
    if let Some(s) = supersedes {
        l["supersedes"] = s.clone();
    }
    l
}
fn accept(x: &mut Session, review: &Value, basis: &Value) -> Value {
    x.call(
        "review.record",
        json!({"kind":"lesson","target":review,"basis":[basis],"scope":{"rev":1},"disposition":"accept"}),
    )
}
fn surfaces() -> Value {
    json!([{"surface":"tutor","target":"deadline-lesson-3"},{"surface":"agents-card","target":"for-agents-knowledge-time"},
        {"surface":"edge-reference","target":"edge-knowledge-time"},{"surface":"editorial-queue","target":"follow-up-corr-a-1"}])
}

// Ask the running host about each exact audience independently. This captures
// delivery authorization, not just four proposed actions in the route ledger.
fn project_surfaces(x: &mut Session, name: &str, at: &str, clock: &str, expected: Option<&Value>) {
    let mut values = json!({});
    for route in surfaces().as_array().unwrap() {
        let mut context = ctx(at, clock);
        context["surface"] = route["surface"].clone();
        let res = x.call("lesson.apply", json!({"context":context}));
        let applied = res["applied"].as_array().unwrap();
        match expected {
            Some(id) => {
                assert_eq!(applied.len(), 1);
                assert_eq!(&applied[0]["lesson"], id);
            }
            None => assert!(applied.is_empty()),
        }
        values[route["surface"].as_str().unwrap()] =
            json!({"route":route,"context":context,"result":res});
    }
    evidence(name, &values);
}

fn ctx(at: &str, clock: &str) -> Value {
    json!({"at":at,"surface":"tutor","topic":"knowledge-time","clock":clock})
}

/// The learner rule, written again from its documented contract without the
/// Core code, to recompute every measured count from the exported records.
mod independent {
    use serde_json::Value;
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct L {
        pub received: bool,
        pub inclusive: bool,
        pub unknown: bool,
    }
    pub fn parse(v: &Value) -> L {
        L {
            received: v["time_basis"] == "received",
            inclusive: v["boundary"] == "inclusive",
            unknown: v["missing"] == "unknown",
        }
    }
    pub fn answer(l: L, it: &Value) -> &'static str {
        let clock = if l.received {
            match it["received"].as_str() {
                Some(r) => Some(r),
                None if l.unknown => None,
                None => it["published"].as_str(),
            }
        } else {
            it["published"].as_str()
        };
        let cut = it["cutoff"].as_str().unwrap();
        match clock {
            None => "unknown",
            Some(t) if t < cut || (l.inclusive && t == cut) => "known",
            Some(_) => "not-known",
        }
    }
    const RIGHT: L = L {
        received: true,
        inclusive: true,
        unknown: true,
    };
    pub fn expected(it: &Value) -> String {
        it["answer"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| answer(RIGHT, it).to_owned())
    }
    /// Adopt a claimed belief only from a consistent example that
    /// discriminates it.
    pub fn adopt(start: L, e: &Value) -> L {
        let c = &e["claims"];
        let mut claimed = RIGHT;
        if let Some(b) = c.get("time_basis") {
            claimed.received = b == "received"
        }
        if let Some(b) = c.get("boundary") {
            claimed.inclusive = b == "inclusive"
        }
        if let Some(b) = c.get("missing") {
            claimed.unknown = b == "unknown"
        }
        let ok: Vec<&Value> = e["examples"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|x| x["answer"] == answer(claimed, x))
            .collect();
        let moves = |f: fn(&mut L)| {
            let mut o = claimed;
            f(&mut o);
            ok.iter().any(|x| answer(o, x) != answer(claimed, x))
        };
        let mut t = start;
        if c.get("time_basis").is_some() && moves(|l| l.received = !l.received) {
            t.received = claimed.received
        }
        if c.get("boundary").is_some() && moves(|l| l.inclusive = !l.inclusive) {
            t.inclusive = claimed.inclusive
        }
        if c.get("missing").is_some() && moves(|l| l.unknown = !l.unknown) {
            t.unknown = claimed.unknown
        }
        t
    }
    pub fn correct(l: L, items: &[Value]) -> u64 {
        items
            .iter()
            .filter(|it| answer(l, it) == expected(it))
            .count() as u64
    }
}

#[test]
fn product_loop_from_a_confused_learner_to_full_reversion() {
    let mut x = Session::new();
    x.setup();

    // 1. Diagnose. The learner's answers on the flagship cutoffs.
    let diag_items = vec![
        corr("d-1400", &tm("2026-10-01", "14:00")),
        corr("d-0850", &tm("2026-10-02", "08:50")),
        corr("d-1000", &tm("2026-10-02", "10:00")),
        corr("d-1200", &tm("2026-10-01", "12:00")),
    ];
    let diagnose = x.call("teaching.run", json!({"phase":"diagnose","subject":DEAD,"items":diag_items,
        "learner":{"answers":{"d-1400":"not-known","d-0850":"known","d-1000":"known","d-1200":"not-known"}}}));
    evidence("b01-diagnose", &diagnose);
    assert_eq!(diagnose["result"]["reason_code"], "LATE_RECEIPT");
    assert_eq!(diagnose["result"]["miss_class"], "misunderstanding");
    assert_eq!(diagnose["result"]["errors"], json!(["d-0850"]));
    assert!(
        diagnose["result"]["consistent_models"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["time_basis"] == "published")
    );
    // A correct learner shows no misconception.
    let none = x.call("teaching.run", json!({"phase":"diagnose","subject":DEAD,"items":diag_items,
        "learner":{"answers":{"d-1400":"not-known","d-0850":"not-known","d-1000":"known","d-1200":"not-known"}}}));
    assert_eq!(none["result"]["reason_code"], "NONE");

    // 2. Reproduce on fresh items with the same learner. The minimized
    // fixture keeps one item per distinct error: the flagship case.
    let rep_items = vec![
        corr("corr-a-1.at0850", &tm("2026-10-02", "08:50")),
        item(
            "rev-a.at1255",
            DEAD,
            Some(&tm("2026-10-01", "12:50")),
            Some(&tm("2026-10-01", "13:00")),
            &tm("2026-10-01", "12:55"),
        ),
        corr("corr-a-1.at1000", &tm("2026-10-02", "10:00")),
        corr("corr-a-1.at0900", K),
    ];
    let reproduce = x.call(
        "teaching.run",
        json!({"phase":"reproduce","subject":DEAD,"items":rep_items,"learner":confused()}),
    );
    evidence("b02-reproduce", &reproduce);
    let r = &reproduce["result"];
    assert_eq!(r["reproduced"], true);
    assert_eq!(r["correct"], 2);
    assert_eq!(
        r["discriminating_items"],
        json!(["corr-a-1.at0850", "rev-a.at1255"])
    );
    assert_eq!(r["minimized"].as_array().unwrap().len(), 1);
    assert_eq!(r["minimized"][0]["id"], "corr-a-1.at0850");
    assert_eq!(r["fixture_ready"], true);
    // The same reproduction from items whose rights are not cleared cannot
    // become a regression fixture.
    let mut unclear = rep_items.clone();
    unclear[0]["rights"] = json!("licensed-lesson");
    let reproduce_unclear = x.call(
        "teaching.run",
        json!({"phase":"reproduce","subject":DEAD,"items":unclear,"learner":confused()}),
    );
    assert_eq!(reproduce_unclear["result"]["fixture_ready"], false);
    assert_eq!(
        reproduce_unclear["result"]["rights_uncleared"],
        json!(["corr-a-1.at0850"])
    );

    // 3. One changed explanation, the old one kept inside it. Transfer is
    // tested unaided on a different subject.
    let same = x.raw("teaching.run", json!({"phase":"transfer","explanation":new_explanation(),"items":[corr("s1", K)],"learner":confused()}));
    assert_eq!(same["error"]["code"], "SAME_SUBJECT");
    let transfer = x.call(
        "teaching.run",
        json!({"phase":"transfer","subject":STATION,"explanation":new_explanation(),
        "items":station(),"learner":confused()}),
    );
    evidence("b03-transfer", &transfer);
    let t = &transfer["result"];
    assert_eq!(t["unaided"], true);
    assert_eq!(t["explained_on"], DEAD);
    assert_eq!(t["subject"], STATION);
    assert_eq!(
        (t["new"]["correct"].clone(), t["new"]["total"].clone()),
        (json!(5), json!(5))
    );
    assert_eq!(t["old"]["correct"], 2, "the old explanation moved nothing");
    assert_eq!(t["gain_items"], 3);

    // 4. Look for contrary evidence across every learner profile.
    let mut wide = station();
    wide.extend(court());
    wide.push(corr("corr-a-1.at0900", K));
    let contrary = x.call(
        "teaching.run",
        json!({"phase":"contrary","subject":STATION,"explanation":new_explanation(),
        "items":wide,"learner":confused()}),
    );
    evidence("b04-contrary", &contrary);
    assert_eq!(contrary["result"]["searched"]["profiles"], 8);
    assert_eq!(contrary["result"]["none_found"], true);

    // 5. Propose the lesson. Every gap in its evidence is refused first.
    let (d, rp, c, tr) = (
        diagnose["record"].clone(),
        reproduce["record"].clone(),
        contrary["record"].clone(),
        transfer["record"].clone(),
    );
    let refuse = |x: &mut Session, l: Value| {
        x.raw("lesson.propose", json!({"lesson":l}))["error"]["code"].clone()
    };
    assert_eq!(
        refuse(&mut x, lesson(&[&rp], &c, &tr, new_explanation(), None)),
        "CAUSE_REQUIRED"
    );
    assert_eq!(
        refuse(&mut x, lesson(&[&d], &c, &tr, new_explanation(), None)),
        "REPRODUCTION_REQUIRED"
    );
    assert_eq!(
        refuse(
            &mut x,
            lesson(
                &[&d, &reproduce_unclear["record"]],
                &c,
                &tr,
                new_explanation(),
                None
            )
        ),
        "RIGHTS_UNCLEAR"
    );
    assert_eq!(
        refuse(&mut x, lesson(&[&d, &rp], &c, &rp, new_explanation(), None)),
        "TEST_REQUIRED"
    );
    assert_eq!(
        refuse(&mut x, lesson(&[&d, &rp], &c, &tr, old_explanation(), None)),
        "TEST_REQUIRED",
        "the retest must be of this exact explanation"
    );
    let mut commercial = lesson(&[&d, &rp], &c, &tr, new_explanation(), None);
    commercial["applies_to"] = json!(["tutor", "offers"]);
    assert_eq!(refuse(&mut x, commercial), "FORBIDDEN_SURFACE");
    let mut loose = lesson(&[&d, &rp], &c, &tr, new_explanation(), None);
    loose["never_affect"] = json!(["user-results"]);
    assert_eq!(refuse(&mut x, loose), "NEVER_AFFECT_REQUIRED");

    let proposed = x.call(
        "lesson.propose",
        json!({"lesson":lesson(&[&d, &rp], &c, &tr, new_explanation(), None)}),
    );
    evidence("b05-propose", &proposed);
    let v1 = proposed["lesson"].clone();
    assert_eq!(proposed["version"], 1);
    let fixture = x.call("record.get", json!({"record":proposed["fixture"]}));
    evidence("b05-fixture", &fixture);
    let fb = &fixture["value"]["body"];
    assert_eq!(
        fixture["value"]["schema"], "bc.regression-fixture/1",
        "{fixture}"
    );
    assert_eq!(fb["cause"]["reason_code"], "LATE_RECEIPT");
    assert_eq!(fb["rights"], "cleared");
    assert_eq!(fb["items"][0]["id"], "corr-a-1.at0850");
    assert_eq!(fb["contrary"]["search"], c);
    assert_eq!(fb["retest"], tr);
    assert_eq!(fb["remedy"]["explanation"]["version"], 2);
    assert_eq!(fb["remedy"]["previous"]["version"], 1);

    // 6. Not reviewed yet: it is neither injected nor routed.
    let at = tm("2026-10-10", "12:00");
    let early = x.call(
        "lesson.apply",
        json!({"context":ctx(&at, "receipt-recorded")}),
    );
    assert_eq!(early["applied"], json!([]));
    assert_eq!(early["refused"][0]["why"]["reason"], "unreviewed");
    let early_route = x.raw("lesson.route", json!({"lesson":v1,"surfaces":surfaces()}));
    assert_eq!(early_route["error"]["code"], "REVIEW_REQUIRED");
    project_surfaces(&mut x, "surface-before", &at, "receipt-recorded", None);
    accept(&mut x, &proposed["review"], &v1);

    // 7. Route to the four surfaces as exported records.
    let routed = x.call("lesson.route", json!({"lesson":v1,"surfaces":surfaces()}));
    evidence("b06-route", &routed);
    assert_eq!(routed["updates"].as_array().unwrap().len(), 4);
    for (u, rec) in routed["updates"]
        .as_array()
        .unwrap()
        .iter()
        .zip(routed["records"].as_array().unwrap())
    {
        let got = x.call("record.get", json!({"record":rec}));
        assert_eq!(got["value"]["schema"], "bc.surface-update/1");
        assert_eq!(got["value"]["body"]["surface"], u["surface"]);
        assert_eq!(got["value"]["body"]["state"], "applied");
        assert_eq!(
            got["value"]["body"]["never_affect"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
    }

    // 8. Injection: exact current context only. Expired and contrary
    // contexts fail.
    let used = x.call(
        "lesson.apply",
        json!({"context":ctx(&at, "receipt-recorded")}),
    );
    evidence("b07-apply", &used);
    assert_eq!(used["applied"][0]["lesson"], v1);
    let other = x.call(
        "lesson.apply",
        json!({"context":ctx(&at, "publication-only")}),
    );
    evidence("b07-apply-contrary-context", &other);
    assert_eq!(other["applied"], json!([]));
    assert_eq!(other["refused"][0]["why"]["reason"], "context-mismatch");
    assert_eq!(other["refused"][0]["why"]["differences"][0]["key"], "clock");
    let late = x.call(
        "lesson.apply",
        json!({"context":ctx("2027-05-01T00:00:00.000000Z", "receipt-recorded")}),
    );
    evidence("b07-apply-expired", &late);
    assert_eq!(late["applied"], json!([]));
    assert_eq!(late["refused"][0]["why"]["reason"], "expired");
    let wrong_surface = x.raw("lesson.apply", json!({"context":{"at":at,"surface":"offers","topic":"knowledge-time","clock":"receipt-recorded"}}));
    assert_eq!(wrong_surface["error"]["code"], "FORBIDDEN_SURFACE");

    project_surfaces(
        &mut x,
        "surface-reviewed",
        &at,
        "receipt-recorded",
        Some(&v1),
    );
    project_surfaces(&mut x, "surface-contrary", &at, "publication-only", None);
    project_surfaces(
        &mut x,
        "surface-expired",
        "2027-05-01T00:00:00.000000Z",
        "receipt-recorded",
        None,
    );
    // 9. A harmful change: it passes a narrow retest and a narrow contrary
    // search, is reviewed and routed, and then fails the rights-cleared
    // regression suite built from the fixture and the closing rule.
    let narrow: Vec<Value> = station().into_iter().filter(|i| i["id"] != "w3").collect();
    let bad_transfer = x.call(
        "teaching.run",
        json!({"phase":"transfer","subject":STATION,"explanation":bad_explanation(),
        "items":narrow,"learner":confused()}),
    );
    assert_eq!(bad_transfer["result"]["new"]["correct"], 4);
    assert_eq!(bad_transfer["result"]["gain_items"], 0);
    let bad_contrary = x.call(
        "teaching.run",
        json!({"phase":"contrary","subject":STATION,"explanation":bad_explanation(),
        "items":narrow,"learner":confused()}),
    );
    assert_eq!(bad_contrary["result"]["none_found"], true);
    let stale = x.raw(
        "lesson.propose",
        json!({"lesson":lesson(&[&d, &rp], &bad_contrary["record"], &bad_transfer["record"], bad_explanation(), None)}),
    );
    assert_eq!(
        stale["error"]["code"], "STALE_REV",
        "a new version must name the one it supersedes"
    );
    let p3 = x.call("lesson.propose", json!({"lesson":lesson(&[&d, &rp], &bad_contrary["record"], &bad_transfer["record"], bad_explanation(), Some(&v1))}));
    let v3 = p3["lesson"].clone();
    assert_eq!(p3["version"], 2);
    assert_eq!(p3["previous"], v1);
    accept(&mut x, &p3["review"], &v3);
    let routed3 = x.call("lesson.route", json!({"lesson":v3,"surfaces":surfaces()}));
    assert!(
        routed3["updates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["before"] == v1)
    );
    assert_eq!(
        x.call(
            "lesson.apply",
            json!({"context":ctx(&at, "receipt-recorded")})
        )["applied"][0]["lesson"],
        v3
    );

    project_surfaces(&mut x, "surface-narrow", &at, "receipt-recorded", Some(&v3));
    let mut suite: Vec<Value> = fb["items"].as_array().unwrap().clone();
    suite.push(corr("corr-a-1.at0900", K));
    suite.push(station()[2].clone());
    let mut uncleared = suite.clone();
    uncleared[1]["rights"] = json!("unknown");
    let refused = x.raw(
        "teaching.run",
        json!({"phase":"regression","explanation":bad_explanation(),"items":uncleared,"lesson":v3}),
    );
    assert_eq!(refused["error"]["code"], "RIGHTS_UNCLEAR");
    let mismatch = x.raw(
        "teaching.run",
        json!({"phase":"regression","explanation":new_explanation(),"items":suite,"lesson":v3}),
    );
    assert_eq!(mismatch["error"]["code"], "LESSON_MISMATCH");
    let regression = x.call(
        "teaching.run",
        json!({"phase":"regression","explanation":bad_explanation(),"items":suite,"lesson":v3}),
    );
    evidence("b08-regression", &regression);
    let rr = &regression["result"];
    assert_eq!(rr["pass"], false);
    assert!(!rr["failures"].as_array().unwrap().is_empty());
    let detected = &rr["detected"];
    assert_eq!(detected["lessons"], json!([v3]));
    assert_eq!(detected["affected"].as_array().unwrap().len(), 4);
    assert!(
        detected["affected"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["state"] == "withdrawn")
    );
    let open = x.call("review.list", json!({"kind":"regression","status":"open"}));
    assert_eq!(open["items"].as_array().unwrap().len(), 1);
    assert_eq!(open["items"][0]["risk"], "critical");
    assert_eq!(open["items"][0]["target"], detected["case"]);
    // While held, nothing from this lesson is injected anywhere.
    let held = x.call(
        "lesson.apply",
        json!({"context":ctx(&at, "receipt-recorded")}),
    );
    assert_eq!(held["applied"], json!([]));
    assert_eq!(held["refused"][0]["why"]["reason"], "held");

    // The wide contrary search now names the harmed learners: the contrary
    // example for the harmful change.
    let mut wide2 = station();
    wide2.push(corr("corr-a-1.at0900", K));
    let harmed = x.call(
        "teaching.run",
        json!({"phase":"contrary","subject":STATION,"explanation":bad_explanation(),
        "items":wide2,"learner":confused()}),
    );
    evidence("b09-contrary-example", &harmed);
    assert_eq!(harmed["result"]["none_found"], false);
    let first = &harmed["result"]["contrary"][0];
    assert_eq!(first["expected"], "known");
    assert_eq!(first["new_answer"], "not-known");

    // 10. Roll back: the previous reviewed version returns on every surface
    // and the affected surfaces are listed.
    let agent = x.raw("lesson.revert", json!({"lesson":v3,"reason":"x"}));
    assert_ne!(agent["status"], "ok", "a revert is planned and owner-only");
    let reverted = x.apply(
        "lesson.revert",
        json!({"lesson":v3,"reason":"fails the closing-instant regression (an event at the cutoff counts)"}),
    );
    evidence("b10-revert", &reverted);
    assert_eq!(reverted["restored"], v1);
    assert_eq!(reverted["case"], detected["case"]);
    let affected = reverted["affected"].as_array().unwrap();
    assert_eq!(affected.len(), 4);
    assert!(
        affected
            .iter()
            .all(|a| a["was"] == v3 && a["now"] == v1 && a["state"] == "restored")
    );
    let back = x.call(
        "lesson.apply",
        json!({"context":ctx(&at, "receipt-recorded")}),
    );
    assert_eq!(back["applied"][0]["lesson"], v1);
    assert_eq!(back["applied"][0]["version"], 1);

    project_surfaces(
        &mut x,
        "surface-restored",
        &at,
        "receipt-recorded",
        Some(&v1),
    );
    // 11. Forward links: the restored version passes the regression suite
    // and a held-out transfer on a third subject, both linked to it.
    let rerun = x.call(
        "teaching.run",
        json!({"phase":"regression","explanation":new_explanation(),"items":suite,"lesson":v1}),
    );
    assert_eq!(rerun["result"]["pass"], true);
    let heldout = x.call(
        "teaching.run",
        json!({"phase":"transfer","subject":COURT,"explanation":new_explanation(),
        "items":court(),"learner":confused(),"lesson":v1}),
    );
    evidence("b11-heldout-transfer", &heldout);
    assert_eq!(
        heldout["result"]["new"]["correct"],
        heldout["result"]["new"]["total"]
    );
    assert!(heldout["result"]["gain_items"].as_i64().unwrap() > 0);

    // 12. Export: the whole loop and the understanding decision.
    let exported = x.call("teaching.run", json!({"phase":"export","lesson":v1}));
    evidence("b12-export", &exported);
    let body = &exported["result"]["export"]["body"];
    assert_eq!(body["schema"], "bc.lesson-export/1");
    let dec = &body["decision"]["body"];
    assert_eq!(dec["schema"], "bc.learning-decision/1");
    assert_eq!(dec["kind"], "understanding");
    assert_eq!(dec["decision"], "keep version 1");
    assert_eq!(dec["current"], v1);
    assert_eq!(dec["counterexample"]["source"], "regression");
    assert_eq!(dec["reversible_action"]["op"], "lesson.revert");
    assert_eq!(dec["labels"], "synthetic");
    assert_eq!(body["versions"].as_array().unwrap().len(), 2);
    assert_eq!(body["versions"][1]["state"], "reverted");
    assert_eq!(body["cases"].as_array().unwrap().len(), 1);
    // Every surface update, in order: applied v1, applied v3, withdrawn,
    // restored v1, per surface.
    for sfc in ["tutor", "agents-card", "edge-reference", "editorial-queue"] {
        let states: Vec<&str> = body["surface_updates"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|u| u["body"]["surface"] == sfc)
            .map(|u| u["body"]["state"].as_str().unwrap())
            .collect();
        assert_eq!(
            states,
            ["applied", "applied", "withdrawn", "restored"],
            "{sfc}"
        );
    }
    let dec_rec = x.call("record.get", json!({"record":body["decision"]["record"]}));
    assert_eq!(dec_rec["value"]["body"], *dec);

    // Independent recomputation of every measured count from the export.
    let mut checked = 0;
    for run in body["runs"].as_array().unwrap() {
        let b = &run["body"];
        if b["phase"] != "transfer" {
            continue;
        }
        let items: Vec<Value> = b["args"]["items"].as_array().unwrap().clone();
        let start = independent::parse(&b["args"]["learner"]["state"]);
        let e = &b["args"]["explanation"];
        let new = independent::correct(independent::adopt(start, e), &items);
        assert_eq!(b["result"]["new"]["correct"], new, "{}", run["id"]);
        if let Some(p) = e.get("previous") {
            let old = independent::correct(independent::adopt(start, p), &items);
            assert_eq!(b["result"]["old"]["correct"], old);
            assert_eq!(b["result"]["gain_items"], new as i64 - old as i64);
        }
        checked += 1;
    }
    assert!(checked >= 2, "the retest and the held-out transfer");
    let reg = &regression["result"]["failures"][0];
    let l = independent::adopt(independent::parse(&reg["learner"]), &bad_explanation());
    assert!(independent::correct(l, &suite) < suite.len() as u64);
    println!("RECOMPUTED {checked} transfer runs and the regression failure independently");

    // 13. Full reversion: revert the remaining version too. Every surface
    // is withdrawn and nothing is injected.
    let full = x.apply(
        "lesson.revert",
        json!({"lesson":v1,"reason":"full reversion rehearsal"}),
    );
    evidence("b13-full-reversion", &full);
    assert_eq!(full["restored"], Value::Null);
    assert_eq!(full["affected"].as_array().unwrap().len(), 4);
    assert!(
        full["affected"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["state"] == "withdrawn")
    );
    let none_left = x.call(
        "lesson.apply",
        json!({"context":ctx(&at, "receipt-recorded")}),
    );
    assert_eq!(none_left["applied"], json!([]));
    assert_eq!(none_left["refused"][0]["why"]["reason"], "reverted");
    project_surfaces(&mut x, "surface-withdrawn", &at, "receipt-recorded", None);
    let final_export = x.call("teaching.run", json!({"phase":"export","lesson":v1}));
    evidence("b14-export-after-full-reversion", &final_export);
    let fd = &final_export["result"]["export"]["body"]["decision"]["body"];
    assert_eq!(fd["decision"], "no lesson in use");
    assert!(
        final_export["result"]["export"]["body"]["surfaces"]
            .as_object()
            .unwrap()
            .values()
            .all(|s| s["state"] == "withdrawn")
    );
}
