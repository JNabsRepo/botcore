//! team-node-v1 contract fixtures. The fixtures in `src/team/fixtures/` are
//! what other workstreams build against. This test regenerates them from the
//! drafts below, checks the committed copies are identical, and compiles each
//! one against only the descriptors it carries.
//!
//! Regenerate after an intended change:
//! `TEAM_FIXTURES_OUT=src/team/fixtures cargo test --test team_contract`
use botcore::team::{self, BuiltinCatalogue, demo};
use serde_json::{Value, json};
use std::path::PathBuf;

fn cap(package: &str, free: bool, d: Value) -> Value {
    json!({"package":package,"version":"1.0.0","free":free,"descriptor":d})
}
fn team(purpose: &str, inputs: Value, nodes: Value, outputs: Value, effects: Value) -> Value {
    let label: String = purpose
        .split(':')
        .next()
        .unwrap()
        .chars()
        .take(60)
        .collect();
    json!({"template":"team/1","project":label,"team":{"schema":"bc.team/1","purpose":purpose,"mode":"once",
        "inputs":inputs,"nodes":nodes,"outputs":outputs,"effects":effects,"forbidden":["external_write","payment","telemetry"]}})
}
fn node(id: &str, package: &str, capability: &str, wiring: Value) -> Value {
    json!({"id":id,"use":{"package":package,"capability":capability,"range":{"min":"1.0.0","max":"2.0.0"}},"in":wiring})
}

fn drafts() -> Vec<(&'static str, &'static str, Value, Vec<Value>)> {
    let deadline = json!({"template":"team/1","project":"Deadlines","free_only":true,
     "team":{"schema":"bc.team/1","purpose":"Explain changed deadlines using only permitted local files",
      "mode":"replay","cutoff":"2026-10-01T14:00:00.000000Z",
      "inputs":[{"name":"clauses_v1","type":"bc.type/clause-set-1"},{"name":"clauses_v2","type":"bc.type/clause-set-1"},
                {"name":"timeline","type":"bc.type/timeline-1"}],
      "nodes":[
       {"id":"read","use":{"package":"sloppy-stakes/rule-reader","capability":"rule-reader","range":{"min":"1.0.0","max":"2.0.0"}},
        "in":{"v1":"input:clauses_v1","v2":"input:clauses_v2"},"config":{}},
       {"id":"change","use":{"package":"sloppy-stakes/rule-change-watcher","capability":"rule-change-watcher","range":{"min":"1.0.0","max":"2.0.0"}},
        "in":{"deadlines":"read.reviewed_deadlines_utc"}},
       {"id":"equivalence","use":{"package":"sloppy-stakes/same-bet-check","capability":"same-bet-check","range":{"min":"1.0.0","max":"2.0.0"}},
        "in":{"evidence":"read.reviewed_evidence","interval":"change.changed_interval"}},
       {"id":"historical","use":{"package":"sloppy-stakes/market-replay","capability":"market-replay","range":{"min":"1.0.0","max":"2.0.0"}},
        "in":{"decision":"equivalence.decision","limits":"equivalence.limits","timeline":"input:timeline"},
        "optional":false}],
      "outputs":[{"name":"report","from":"historical.report"}],
      "policy":{"on_missing_required":"incomplete","on_unsupported_clause":"review","on_unlicensed":"refuse_affected_use"},
      "effects":["project_preview"],"forbidden":["external_write","payment","telemetry"]}});
    let deadline_caps = vec![
        cap("sloppy-stakes/rule-reader", true, demo::d_rule_reader()),
        cap(
            "sloppy-stakes/rule-change-watcher",
            true,
            demo::d_change_watcher(),
        ),
        cap("sloppy-stakes/same-bet-check", true, demo::d_same_bet()),
        cap("sloppy-stakes/market-replay", true, demo::d_market_replay()),
    ];
    let three_caps = vec![
        cap("bc-demo/station-reader", true, demo::d_station_reader()),
        cap("bc-demo/threshold-judge", true, demo::d_threshold_judge()),
        cap("bc-demo/verdict-writer", true, demo::d_verdict_writer()),
        cap("bc-host/project-preview", true, demo::d_project_preview()),
    ];
    let three = team(
        "Three bots: read a station, judge a threshold, preview the verdict",
        json!([{"name":"report","type":"bc.type/station-report-1"}]),
        json!([node("reader","bc-demo/station-reader","station-reader",json!({"report":"input:report"})),
               {"id":"judge","use":{"package":"bc-demo/threshold-judge","capability":"threshold-judge","range":"1.0.0"},
                "in":{"temperature":"reader.reading"},"config":{"threshold_tenths":300}},
               node("writer","bc-demo/verdict-writer","verdict-writer",json!({"verdict":"judge.verdict"})),
               node("preview","bc-host/project-preview","project-preview",json!({"summary":"writer.summary"}))]),
        json!([{"name":"summary","from":"writer.summary"},{"name":"preview","from":"preview.intent","required":false}]),
        json!(["project_preview"]),
    );
    let mut five_caps = three_caps.clone();
    five_caps.extend([
        cap("bc-demo/rule-scan", true, demo::d_rule_scan()),
        cap("bc-demo/free-calibration", true, demo::d_free_calibration()),
        cap(
            "author-one-synthetic/depth-addon",
            false,
            demo::d_depth_addon(),
        ),
        cap("bc-demo/combine", true, demo::d_combine()),
    ]);
    let five = team(
        "Two branches joined: a station verdict with a free calibration and an optional paid depth note, beside a rule scan",
        json!([{"name":"report","type":"bc.type/station-report-1"},{"name":"rules","type":"bc.type/clause-set-1"}]),
        json!([node("reader","bc-demo/station-reader","station-reader",json!({"report":"input:report"})),
               node("judge","bc-demo/threshold-judge","threshold-judge",json!({"temperature":"reader.reading"})),
               node("calibrate","bc-demo/free-calibration","free-calibration",json!({"reading":"reader.reading"})),
               {"id":"depth","use":{"package":"author-one-synthetic/depth-addon","capability":"depth-addon","range":{"min":"1.0.0","max":"2.0.0"}},
                "in":{"reading":"reader.reading"},"optional":true,"recipe":"paid-depth"},
               node("scan","bc-demo/rule-scan","rule-scan",json!({"rules":"input:rules"})),
               {"id":"combine","use":{"package":"bc-demo/combine","capability":"combine","range":{"min":"1.0.0","max":"2.0.0"}},
                "in":{"verdict":"judge.verdict","limits":"scan.limits","confidence":"calibrate.confidence","depth":"depth.depth"}}]),
        json!([{"name":"summary","from":"combine.summary"}]),
        json!([]),
    );
    let mut unit = three.clone();
    unit["team"]["nodes"][0]["use"] = json!({"package":"bc-demo/station-reader-f","capability":"station-reader-f","range":"1.0.0"});
    let mut unit_caps = three_caps.clone();
    unit_caps.push(cap(
        "bc-demo/station-reader-f",
        true,
        demo::d_station_reader_f(),
    ));
    let cycle = team(
        "A loop",
        json!([]),
        json!([
            node("a", "bc-demo/relay", "relay", json!({"x":"c.y"})),
            node("b", "bc-demo/relay", "relay", json!({"x":"a.y"})),
            node("c", "bc-demo/relay", "relay", json!({"x":"b.y"}))
        ]),
        json!([{"name":"y","from":"c.y"}]),
        json!([]),
    );
    let mut second = three.clone();
    second["team"]["nodes"].as_array_mut().unwrap().push(node(
        "judge",
        "bc-demo/threshold-judge",
        "threshold-judge",
        json!({"temperature":"reader.reading"}),
    ));
    let mut hidden = three.clone();
    hidden["team"]["nodes"][3] = node(
        "preview",
        "bc-host/review-queue",
        "review-queue",
        json!({"summary":"writer.summary"}),
    );
    let mut hidden_caps = three_caps.clone();
    hidden_caps.push(cap("bc-host/review-queue", true, demo::d_review_queue()));
    let mut ambiguous = three.clone();
    ambiguous["team"]["nodes"][0]["optional"] = json!(true);
    vec![
        (
            "deadline-team",
            "Contract section 8: the four-node deadline team in the v0 shape",
            deadline,
            deadline_caps,
        ),
        (
            "three-bot-team",
            "Three bots in a line (reader, judge, writer) and the host preview sink, the one allowed effect",
            three,
            three_caps.clone(),
        ),
        (
            "composition-five",
            "Six nodes: two independent branches, a join with one optional input, a free tool and an optional simulated paid add-on",
            five,
            five_caps,
        ),
        (
            "reject-unit-mismatch",
            "A degF reading wired into a degC judge",
            unit,
            unit_caps,
        ),
        (
            "reject-cycle",
            "a feeds b feeds c feeds a",
            cycle,
            vec![cap("bc-demo/relay", true, demo::d_relay())],
        ),
        (
            "reject-second-producer",
            "Two nodes named judge",
            second,
            three_caps.clone(),
        ),
        (
            "reject-hidden-effect",
            "A review_queue sink node in a team that allows only project_preview",
            hidden,
            hidden_caps,
        ),
        (
            "reject-ambiguous-join",
            "An optional reader feeds the required input of a required judge",
            ambiguous,
            three_caps,
        ),
    ]
}

fn catalogue(caps: &[Value]) -> BuiltinCatalogue {
    let mut c = BuiltinCatalogue::default();
    for x in caps {
        c.describe(
            x["package"].as_str().unwrap(),
            x["version"].as_str().unwrap(),
            x["free"] == true,
            x["descriptor"].clone(),
        );
    }
    c
}
fn expect(draft: &Value, caps: &[Value]) -> Value {
    match team::compile(draft, &catalogue(caps), None, None) {
        Ok(p) => {
            let fan_in: serde_json::Map<String, Value> = p["nodes"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v["fan_in"].clone()))
                .collect();
            json!({"ok":{"order":p["order"],"layers":p["layers"],"fan_in":fan_in,"effects":p["effects"],
                "team_digest":p["team_digest"],"graph_digest":p["graph_digest"],"plan_digest":p["plan_digest"],"plan":p}})
        }
        Err(f) => json!({"error":f.to_json()}),
    }
}
fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/team/fixtures")
}

#[test]
fn fixtures_are_current_and_compile_as_stated() {
    let mut out = vec![];
    for (name, about, draft, caps) in drafts() {
        let fixture = json!({"schema":"bc.team-fixture/1","name":name,"about":about,"contract":"team-node-v1",
            "draft":draft,"capabilities":caps,"expect":expect(&draft,&caps)});
        out.push((name, fixture));
    }
    if let Some(path) = std::env::var_os("TEAM_FIXTURES_OUT") {
        std::fs::create_dir_all(&path).unwrap();
        for (name, f) in &out {
            std::fs::write(
                PathBuf::from(&path).join(format!("{name}.json")),
                serde_json::to_string_pretty(f).unwrap() + "\n",
            )
            .unwrap();
        }
    }
    for (name, generated) in &out {
        let raw = std::fs::read(dir().join(format!("{name}.json")))
            .unwrap_or_else(|_| panic!("missing fixture {name}"));
        let committed = botcore::registry::parse(&raw).unwrap();
        assert_eq!(
            &committed, generated,
            "fixture {name} drifted from the implementation"
        );
        // An independent compile of only what the file carries gives the stated result.
        let caps = committed["capabilities"].as_array().unwrap();
        assert_eq!(
            expect(&committed["draft"], caps),
            committed["expect"],
            "{name}"
        );
    }
}

#[test]
fn stated_outcomes_match_the_contract_table() {
    let by: std::collections::BTreeMap<&str, Value> = drafts()
        .into_iter()
        .map(|(n, _, d, c)| (n, expect(&d, &c)))
        .collect();
    assert_eq!(
        by["deadline-team"]["ok"]["order"],
        json!(["read", "change", "equivalence", "historical"])
    );
    assert_eq!(
        by["deadline-team"]["ok"]["layers"],
        json!([["read"], ["change"], ["equivalence"], ["historical"]])
    );
    assert_eq!(
        by["three-bot-team"]["ok"]["layers"],
        json!([["reader"], ["judge"], ["writer"], ["preview"]])
    );
    assert_eq!(
        by["three-bot-team"]["ok"]["effects"]["allowed"],
        json!(["project_preview"])
    );
    let five = &by["composition-five"]["ok"];
    assert_eq!(
        five["layers"][0],
        json!(["reader", "scan"]),
        "two independent branches start together"
    );
    assert_eq!(
        five["fan_in"]["combine"]["required"],
        json!(["confidence", "limits", "verdict"])
    );
    assert_eq!(five["fan_in"]["combine"]["optional"], json!(["depth"]));
    assert_eq!(five["plan"]["nodes"]["depth"]["pin"]["free"], json!(false));
    assert_eq!(
        five["plan"]["nodes"]["calibrate"]["pin"]["free"],
        json!(true)
    );
    let e = |n: &str| by[n]["error"].clone();
    assert_eq!(e("reject-unit-mismatch")["code"], "UNIT_MISMATCH");
    assert_eq!(
        e("reject-unit-mismatch")["path"],
        "/team/nodes/judge/in/temperature"
    );
    assert_eq!(e("reject-unit-mismatch")["detail"]["actual"], "degF");
    assert_eq!(e("reject-cycle")["code"], "GRAPH_CYCLE");
    assert_eq!(e("reject-cycle")["detail"]["cycle"], json!(["a", "b", "c"]));
    assert_eq!(e("reject-second-producer")["code"], "SECOND_PRODUCER");
    assert_eq!(e("reject-second-producer")["path"], "/team/nodes/4/id");
    assert_eq!(e("reject-hidden-effect")["code"], "HIDDEN_EFFECT");
    assert_eq!(e("reject-ambiguous-join")["code"], "AMBIGUOUS_JOIN");
    for n in [
        "reject-unit-mismatch",
        "reject-cycle",
        "reject-hidden-effect",
        "reject-ambiguous-join",
    ] {
        assert!(
            e(n)["message"].as_str().unwrap().ends_with('.'),
            "{n} has a plain message"
        );
        assert!(
            !e(n)["remedy"].as_str().unwrap().is_empty(),
            "{n} has a remedy"
        );
    }
}

#[test]
fn reordered_or_defaulted_drafts_are_one_definition() {
    let (_, _, d, caps) = drafts()
        .into_iter()
        .find(|x| x.0 == "three-bot-team")
        .unwrap();
    let mut shuffled = d.clone();
    shuffled["team"]["nodes"].as_array_mut().unwrap().reverse();
    // Write every default out explicitly, as a generated edit might.
    for n in shuffled["team"]["nodes"].as_array_mut().unwrap() {
        n["optional"] = json!(false);
        n["muted"] = json!(false);
        n["shadow"] = json!(false);
        n["wait"] = json!({"optional_ms":0});
        if n.get("config").is_none() {
            n["config"] = json!({});
        }
    }
    shuffled["team"]["policy"] = team::doc::default_policy();
    let (a, b) = (
        team::canonical(&d).unwrap(),
        team::canonical(&shuffled).unwrap(),
    );
    assert_eq!(a, b);
    assert!(team::semantic_diff(&a, &b).is_empty());
    let pa = team::compile(&d, &catalogue(&caps), None, None).unwrap();
    let pb = team::compile(&shuffled, &catalogue(&caps), None, None).unwrap();
    assert_eq!(pa["plan_digest"], pb["plan_digest"]);
    // One real change gives exactly one semantic entry.
    let mut edited = shuffled.clone();
    edited["team"]["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|n| n["id"] == "judge")
        .unwrap()["config"] = json!({"threshold_tenths":310});
    let c = team::canonical(&edited).unwrap();
    let diff = team::semantic_diff(&a, &c);
    assert_eq!(diff.len(), 1, "{diff:?}");
    assert_eq!(diff[0]["kind"], "node-config-changed");
    assert_eq!(diff[0]["path"], "/team/nodes/judge/config");
}

#[test]
fn the_canonical_form_is_a_fixed_point() {
    // Stored definitions are canonical, and compiling one canonicalises it
    // again: both must give the same document and digest.
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/team/fixtures")).unwrap() {
        let f = f.unwrap().path();
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        if let Ok(once) = botcore::team::canonical(&v["draft"]) {
            let twice = botcore::team::canonical(&once)
                .unwrap_or_else(|e| panic!("{}: {e:?}", f.display()));
            assert_eq!(once, twice, "{}", f.display());
        }
    }
}
