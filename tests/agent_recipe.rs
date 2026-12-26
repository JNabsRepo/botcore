//! Ruling R6 · the Examples.json recipe, taken verbatim, becomes a team/1
//! draft that the team compiler accepts in the order read, change,
//! equivalence, historical. An unsettled semantic name is incomplete.
use botcore::guides::recipe;
use botcore::team::{self, BuiltinCatalogue, api, demo};
use serde_json::{Value as V, json};

/// contracts/Examples.json key `recipe`, copied without change.
fn examples_recipe() -> V {
    serde_json::from_str(include_str!("agent/recipe-examples.json")).unwrap()
}
const CUTOFF: &str = "2026-10-01T14:00:00Z"; // flagship-deadline-fixture.json, "yesterday"

#[test]
fn examples_recipe_compiles_in_order() {
    let available = recipe::builtins();
    let plan = recipe::draft(&examples_recipe(), &available, Some(CUTOFF));
    assert_eq!(plan["status"], "ready", "{plan:#}");
    assert_eq!(plan["unknowns"], json!([]));
    assert_eq!(plan["assist_mode"], "build_with_me");
    let draft = &plan["draft"];
    assert_eq!(draft["free_only"], true);
    assert_eq!(draft["team"]["cutoff"], "2026-10-01T14:00:00.000000Z");
    let compiled = team::compile(
        draft,
        &BuiltinCatalogue::new(team::demo::BUILTINS),
        None,
        None,
    )
    .unwrap_or_else(|f| panic!("{:?}\n{draft:#}", f));
    assert_eq!(
        compiled["order"],
        json!(["read", "change", "equivalence", "historical"])
    );
    assert_eq!(
        compiled["layers"],
        json!([["read"], ["change"], ["equivalence"], ["historical"]])
    );
    // Each recipe input became one wired port, outside inputs in recipe order.
    let t = &draft["team"];
    let names: Vec<_> = t["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].clone())
        .collect();
    assert_eq!(
        names,
        [
            json!("fictional_clauses_v1"),
            json!("fictional_clauses_v2"),
            json!("fictional_timeline")
        ]
    );
    assert_eq!(
        t["outputs"],
        json!([{"from":"historical.report","name":"report"}])
    );
    assert_eq!(t["effects"], json!(["project_preview"]));
    assert_eq!(t["policy"]["on_missing_required"], "incomplete");
    // Nothing chosen is paid and nothing is granted by the draft itself.
    assert!(
        plan["resolved"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["free"] == true)
    );
    if let Ok(dir) = std::env::var("AGENT_EVIDENCE_OUT") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            format!("{dir}/recipe-plan.json"),
            serde_json::to_string_pretty(&plan).unwrap(),
        )
        .unwrap();
        std::fs::write(
            format!("{dir}/recipe-compiled.json"),
            serde_json::to_string_pretty(&compiled).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn unsettled_names_are_incomplete_and_withhold_the_draft() {
    let available = recipe::builtins();
    // An unknown semantic name.
    let mut r = examples_recipe();
    r["nodes"][0]["capability"] = json!("rule_reeder");
    let plan = recipe::draft(&r, &available, Some(CUTOFF));
    assert_eq!(plan["status"], "incomplete");
    assert_eq!(plan["draft"], V::Null);
    let facts: Vec<_> = plan["unknowns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["fact"].as_str().unwrap().to_owned())
        .collect();
    assert!(facts.contains(&"read.capability".to_owned()), "{facts:?}");
    for u in plan["unknowns"].as_array().unwrap() {
        // R19 shape: fact and why required, resolve optional, nothing else.
        assert!(
            u.as_object()
                .unwrap()
                .keys()
                .all(|k| ["fact", "why", "resolve"].contains(&k.as_str()))
        );
    }
    // A replay with no cutoff.
    let plan = recipe::draft(&examples_recipe(), &available, None);
    assert_eq!(plan["status"], "incomplete");
    assert_eq!(plan["unknowns"][0]["fact"], "team.cutoff");
    // Two packages for one name: the step never chooses for the person.
    let mut two = available.clone();
    let mut other = available
        .iter()
        .find(|c| c["descriptor"]["name"] == "rule-reader")
        .unwrap()
        .clone();
    other["package"] = json!("author-two/rule-reader");
    two.push(other);
    let plan = recipe::draft(&examples_recipe(), &two, Some(CUTOFF));
    assert_eq!(plan["status"], "incomplete");
    assert_eq!(plan["unknowns"][0]["fact"], "read.capability");
    // Naming the package in the recipe settles it.
    let mut pinned = examples_recipe();
    pinned["nodes"][0]["package"] = json!("author-two/rule-reader");
    let plan = recipe::draft(&pinned, &two, Some(CUTOFF));
    assert_eq!(plan["status"], "ready", "{plan:#}");
    assert_eq!(plan["resolved"][0]["package"], "author-two/rule-reader");
    // Free only: a paid provider is never offered.
    let mut paid = available.clone();
    for c in paid
        .iter_mut()
        .filter(|c| c["descriptor"]["name"] == "market-replay")
    {
        c["free"] = json!(false);
    }
    let plan = recipe::draft(&examples_recipe(), &paid, Some(CUTOFF));
    assert_eq!(plan["status"], "incomplete");
    assert_eq!(plan["unknowns"][0]["fact"], "historical.capability");
}

/// The four deadline capabilities under the reserved first-party names W06
/// publishes (ruling R6), listed the way a catalogue reports them. The stock
/// host leaves them out; they arrive as installed packages.
fn first_party() -> Vec<V> {
    recipe::builtins()
        .into_iter()
        .filter(|c| {
            [
                "rule-reader",
                "rule-change-watcher",
                "same-bet-check",
                "market-replay",
            ]
            .contains(&c["descriptor"]["name"].as_str().unwrap())
        })
        .map(|mut c| {
            c["package"] = json!(
                c["package"]
                    .as_str()
                    .unwrap()
                    .replace("bc-demo/", "sloppy-stakes/")
            );
            c
        })
        .collect()
}

#[test]
fn the_recipe_draft_passes_team_plan_with_the_first_party_packages() {
    // Ruling R6 in full: the Examples.json recipe, verbatim, becomes a draft
    // that the team.plan operation compiles in the order read, change,
    // equivalence, historical. Before any project exists, as an assistant would.
    let plan = recipe::draft(&examples_recipe(), &first_party(), Some(CUTOFF));
    assert_eq!(plan["status"], "ready", "{plan:#}");
    let draft = &plan["draft"];
    let packages: Vec<_> = draft["team"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["use"]["package"].clone())
        .collect();
    assert_eq!(
        packages,
        [
            json!("sloppy-stakes/rule-reader"),
            json!("sloppy-stakes/rule-change-watcher"),
            json!("sloppy-stakes/same-bet-check"),
            json!("sloppy-stakes/market-replay")
        ]
    );
    let root = std::env::temp_dir();
    let mut workspace = json!({});
    let products = demo::reserved_deadline_catalogue();
    let p = api::handle_with(
        &root,
        "team.plan",
        &json!({"draft":draft}),
        &mut workspace,
        Some(&products),
    )
    .unwrap_or_else(|e| panic!("{e}\n{draft:#}"));
    assert_eq!(
        p["plan"]["order"],
        json!(["read", "change", "equivalence", "historical"])
    );
    assert_eq!(p["issues"], json!([]));
    assert_eq!(p["revision"], V::Null, "nothing was created");
    // The stock host alone has no deadline capabilities: team.plan says what
    // is missing and how to install it, and the draft is unchanged.
    let e = api::handle(&root, "team.plan", &json!({"draft":draft}), &mut workspace).unwrap_err();
    assert!(e.starts_with("MISSING_DEPENDENCY"), "{e}");
    if let Ok(dir) = std::env::var("AGENT_EVIDENCE_OUT") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            format!("{dir}/recipe-first-party-plan.json"),
            serde_json::to_string_pretty(&plan).unwrap(),
        )
        .unwrap();
        std::fs::write(
            format!("{dir}/recipe-team-plan.json"),
            serde_json::to_string_pretty(&p).unwrap(),
        )
        .unwrap();
    }
}
