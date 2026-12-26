//! What `system.describe` adds for the ten learning operations, so that an
//! assistant that has never seen this build can run both loops from
//! discovery alone. Everything here is placed inside the existing `binding`
//! object and the existing `examples` list; no new top-level field.
use super::{V, json};

const T0: &str = "2026-09-01T00:00:00.000000Z";

fn study_example() -> V {
    json!({"hypothesis":"Method B forecasts the fictional events better than method A",
        "registered_at":T0,"cutoff":"2026-09-30T00:00:00.000000Z",
        "target":"binary outcome of each event","outcome_source":"an adjudicator independent of both methods",
        "label_policy":"latest-adjudicated-at-cutoff","scoring":"brier-bps/1",
        "cohort":"one event per family","eligibility":"every event resolving in the evaluation window",
        "arms":{"baseline":{"producer":"method-a","version":"a-1"},"challenger":{"producer":"method-b","version":"b-1"},
            "prior":{"kind":"base-rate"},"market":{"producer":"market-feed","max_staleness_s":3600}},
        "comparator":"baseline","minimum_effect_bps2":10000000,"tolerable_harm_bps2":0,"min_independent_families":20,
        "cost":{"currency":"USD","per_forecast_minor":1,"value_bps2_per_minor":1000000},
        "stopping":"score once at the cutoff after every label is known",
        "windows":{"train":{"start":"2026-08-01T00:00:00.000000Z","end":"2026-08-31T00:00:00.000000Z"},
            "evaluation":{"start":"2026-10-01T00:00:00.000000Z","end":"2026-10-31T00:00:00.000000Z"}},
        "events":[{"id":"e01","family":"f01","resolves":"2026-10-03T12:00:00.000000Z","subject":"rates"},
            {"id":"e02","family":"f02","resolves":"2026-10-04T12:00:00.000000Z","subject":"rates","related":["contract-x"]},
            {"id":"t01","family":"g01","resolves":"2026-08-10T12:00:00.000000Z","subject":"rates"}],
        "data_class":"synthetic"})
}

fn req(op: &str, args: V) -> V {
    let mut q = json!({"api":1,"op":op,"project":"P","request_id":"req-1","key":"unique-per-intent","expected_rev":1,"args":args});
    // Planned operations carry the plan from plan.create; a promotion also
    // carries the owner's approval revision from review.record.
    if matches!(op, "forecast.promote" | "forecast.revert" | "lesson.revert") {
        q["plan"] = json!("from-plan-create");
    }
    if op == "forecast.promote" {
        q["approval"] = json!("review-revision-from-review-record");
    }
    q
}

/// The extra guide and worked examples for one learning operation.
pub fn describe(op: &str) -> Option<(V, Vec<V>)> {
    let loop_a = json!([
        "forecast.run phase=register (freeze the study before any answer)",
        "forecast.run phase=seal once per arm (baseline, challenger, and market if declared), at or before the plan cutoff",
        "forecast.label for each event from an independent source (a price is never a label)",
        "forecast.run phase=score at a cutoff; read summary.verdict, summary.denominator, summary.paired.counterexample",
        "miss.classify for a miss; forecast.label with supersedes for a correction, then score again (the report restates the earlier one)",
        "forecast.run phase=stress to see which conclusion survives delay, quality, censoring, dropped cases and cost",
        "register a child study (kind shadow, parent = this study) on fresh later events, seal, label, score",
        "review.record kind=promotion on the shadow report, plan.create, then forecast.promote with top-level approval",
        "project.diff / project.apply take the bc.team-successor/1 record (team-node-v1); nothing changes the running team before that",
        "forecast.revert if a pilot or monitor block rejects; forecast.run phase=export for the evidence and the usefulness decision"
    ]);
    let loop_b = json!([
        "teaching.run phase=diagnose (reason code from a learner's answers)",
        "teaching.run phase=reproduce (same learner, fresh items; returns the minimized failing items)",
        "teaching.run phase=transfer (new explanation, previous kept inside it, on a different subject, unaided)",
        "teaching.run phase=contrary (search every learner profile for a case the new explanation makes worse)",
        "lesson.propose (supporting = diagnose and reproduce runs, test = the transfer run, contrary_search or opposing)",
        "review.record kind=lesson with disposition accept on the review the proposal opened",
        "lesson.route to tutor, agents-card, edge-reference and editorial-queue; lesson.apply injects it only in an exact, current context",
        "teaching.run phase=regression with lesson set: a failure withdraws the lesson from every surface and opens a case",
        "lesson.revert restores the previous reviewed version on each surface; teaching.run phase=export gives the understanding decision"
    ]);
    let common = json!({"labels":"Use synthetic or fictional labels unless you hold real independent outcomes. Results say which.",
        "arithmetic":"Forecasts are integers in basis points 0..10000. Scores are exact reduced fractions of bps², never floats.",
        "no_winner":"A verdict of no-winner, hold or reject is a correct, complete answer. Do not change the plan to get a winner.",
        "times":"Every time is YYYY-MM-DDTHH:MM:SS.ffffffZ."});
    let (guide, examples) = match op {
        "forecast.run" => (
            json!({"purpose":"Compare a challenger method with the incumbent on a population frozen before the answers exist, and say with denominators which is better, or that neither is.",
                "loop":loop_a,
                "phases":{
                    "register":{"args":"study = the plan object (see example)","rules":["registered_at not in the future; cutoff >= registered_at","baseline and challenger differ","windows: evaluation required, train and validation optional, chronological","events: id, family, resolves, subject, optional related[], quality ok|low, critical","events sharing a family or related name count once; events already scored in another study become development data"],"returns":"study id, planned, excluded with reasons, development"},
                    "seal":{"args":"study, arm (baseline|challenger|market), forecasts {event: bps | null to abstain | {bps, override:{by,reason}} | for market {bps, quoted_at}}, at, optional inputs[{id, known_at}]","refused":["LOOKAHEAD when an evaluation outcome is already labelled or at > plan cutoff","OUTCOME_LEAKAGE when a forecast or input carries an outcome","EFFECTS_FORBIDDEN when effects are requested","VERSION_MISMATCH when version differs from the plan"]},
                    "score":{"args":"study, cutoff","returns":"report id and summary: arms (brier, calibration bands with support and interval, abstained, overridden, invalid), paired comparison by family, comparisons with prior and market, denominator, verdict"},
                    "stress":{"args":"study, cutoff, scenarios[{name, outcome_delay_s?, seal_delay_s?, quality?:exclude-low, censor?:worst|best, drop_best?, cost?:{arm: minor}}]","returns":"per scenario verdict and ordering, and survives {ordering, promote}"},
                    "export":{"args":"study","returns":"every seal, every label vintage, every report and the usefulness decision record (bc.learning-decision/1)"},
                    "inspect":{"args":"study"}},
                "verdicts":["eligible-for-shadow (study)","eligible-for-promotion-review (shadow or requalify)","eligible-for-full-review (pilot)","monitoring-pass","transfer-confirmed","reject","no-winner","hold"],
                "common":common}),
            vec![
                req(
                    "forecast.run",
                    json!({"phase":"register","study":study_example()}),
                ),
                req(
                    "forecast.run",
                    json!({"phase":"seal","study":"fstudy-from-register","arm":"challenger","forecasts":{"e01":8000,"e02":null},"at":"2026-09-02T00:00:00.000000Z"}),
                ),
                req(
                    "forecast.run",
                    json!({"phase":"score","study":"fstudy-from-register","cutoff":"2026-11-01T00:00:00.000000Z"}),
                ),
                req(
                    "forecast.run",
                    json!({"phase":"stress","study":"fstudy-from-register","cutoff":"2026-11-01T00:00:00.000000Z","scenarios":[{"name":"late-outcomes","outcome_delay_s":259200},{"name":"drop-best-5","drop_best":5}]}),
                ),
            ],
        ),
        "forecast.label" => (
            json!({"purpose":"Record one outcome vintage from a source independent of every arm.",
                "rules":["status final (value 0 or 1), pending, missing, disputed or void","source.issuer must not be an arm's producer (INDEPENDENT_LABEL_REQUIRED)","source.kind market-price, price, quote or odds is refused: a price is never a label","an evaluation outcome needs every arm sealed first (SEAL_REQUIRED)","a correction names supersedes (the latest label id), a reason and a class from the miss classes; earlier reports stay readable and later scores restate them"],
                "common":common}),
            vec![req(
                "forecast.label",
                json!({"label":{"study":"fstudy-from-register","event":"e01","status":"final","value":1,"known_at":"2026-10-05T00:00:00.000000Z","source":{"issuer":"adjudicator","kind":"adjudication","record":"adj-e01"}}}),
            )],
        ),
        "forecast.promote" => (
            json!({"purpose":"Turn an approved report into a successor team revision proposal. It never changes a running team.",
                "steps":["score a shadow (or requalify) study: verdict eligible-for-promotion-review","review.record {kind:promotion, target:<report>, basis:[<report>], disposition:accept, scope:{args:<the exact promote args>, rollback:true, expiry:<ms, at most 7 days ahead>}} returns revision","plan.create {operation:forecast.promote, proposed:<the same args>, base, target} returns plan","call forecast.promote with the plan, expected_rev and top-level approval:<revision>"],
                "args":{"stage":"pilot (from a shadow, or a requalify after a revert) or full (from a pilot study while the pilot successor stands)","scope":"{nodes:[distinct node ids], expires, base_revision?, base_plan_digest?}. Replace the historical example date with a future UTC expiry with six fractional digits. Both revision and plan digest are required for an executable edit.","team":"the team/1 draft the successor applies to; required for pilot"},
                "returns":"Read record.get on successor. Use the exact value.body in project.diff, then plan and project.apply before both approval and scope expire. Only apply current evidence.",
                "refused":["REVIEW_REQUIRED without a matching, unused, unexpired approval for these exact args","REQUALIFY_REQUIRED after a revert until a requalify study passes","TEAM_REQUIRED for a pilot without the team"],
                "common":common}),
            vec![req(
                "forecast.promote",
                json!({"study":"fstudy-from-shadow-register","report":"freport-from-score","stage":"pilot","reason":"pilot on one node","scope":{"nodes":["forecast"],"expires":"2026-11-30T00:00:00.000000Z"},"team":{"template":"team/1","team":{"schema":"bc.team/1","nodes":[]}}}),
            )],
        ),
        "forecast.revert" => (
            json!({"purpose":"Propose the successor that restores the team before this lineage's first successor and withdraws its recommendation from every surface.",
                "after":"For proposed, use record.get then inspect value.body with project.diff. Plan and apply the exact reversal. For withdrawn, no matching application is current. Inspect before any manual edit. Register a requalify study on fresh families before any new pilot.","common":common}),
            vec![req(
                "forecast.revert",
                json!({"successor":"team-successor-from-promote","reason":"critical miss in the pilot block"}),
            )],
        ),
        "miss.classify" => (
            json!({"purpose":"Give a scored miss one cause and route it.",
                "classes":super::forecast::MISS_CLASSES,
                "rules":["the event must be a miss in that report (|forecast - outcome| > 5000 bps)","unknown and preference need a note","data-error, mapping and stale-input route to correction review; rule, policy, rights and runtime to urgent owner review"],
                "common":common}),
            vec![req(
                "miss.classify",
                json!({"miss":{"study":"fstudy-from-register","report":"freport-from-score","event":"e07","arm":"challenger","class":"data-error","evidence":["freport-from-score"]}}),
            )],
        ),
        "lesson.propose" | "lesson.apply" | "lesson.route" | "lesson.revert" | "teaching.run" => {
            let lesson = json!({"name":"knowledge-time","action":"Explain that the receipt clock decides what was known",
                "owner":"tutor-owner","scope":{"topic":"knowledge-time","clock":"receipt-recorded"},
                "applies_to":["tutor","agents-card","edge-reference","editorial-queue"],
                "never_affect":["user-results","editorial-conclusions","rights-and-grants","prices-and-offers"],
                "supporting":["teaching-run-from-diagnose","teaching-run-from-reproduce"],"opposing":[],"contrary_search":"teaching-run-from-contrary",
                "excluded_uses":["sales-prompts","model-training"],"risk":"low","expires":"2027-04-01T00:00:00.000000Z",
                "test":"teaching-run-from-transfer","rollback":{"restore":"previous reviewed version"},
                "revisit":"any regression failure, or a new subject where receipt time is not recorded",
                "content":{"explanation":{"id":"ex","version":2,"subject":"contract-deadlines","text":"...","claims":{"time_basis":"received"},"examples":[]}}});
            let g = json!({"purpose":"Turn a reviewed mistake into a lesson that transfers, is injected only where it fits, and can be rolled back everywhere at once.",
                "loop":loop_b,
                "teaching.run":{"phases":{
                    "diagnose":"items[] and learner.answers {item: known|not-known|unknown}; returns reason_code and miss_class",
                    "reproduce":"items[] and learner.state {time_basis: received|published, boundary: inclusive|exclusive, missing: unknown|use-published}; returns reproduced, minimized items, fixture_ready (every minimized item rights=cleared)",
                    "transfer":"explanation {id, version, subject, text, claims, examples[], previous?} and items on a different subject (SAME_SUBJECT otherwise); returns new and old correct counts and gain",
                    "contrary":"explanation with previous; returns contrary cases or none_found",
                    "regression":"explanation and rights-cleared items (RIGHTS_UNCLEAR otherwise); with lesson set, a failure withdraws that lesson everywhere and opens a critical case",
                    "export":"lesson; returns the whole loop and the understanding decision (bc.learning-decision/1)"},
                    "items":"{id, subject, published?, received?, cutoff, answer?, rights?}",
                    "learner":"a deterministic synthetic learner: it adopts a claim only from a worked example that discriminates it. Its results are not evidence about people."},
                "lesson.propose":{"required":["name","action","owner","scope","applies_to","never_affect (all four)","supporting","opposing or contrary_search","excluded_uses (sales-prompts and model-training)","risk","expires","test","rollback","revisit","content"],
                    "explanation_lessons":"content.explanation needs a diagnose run with a reason code, a reproduce run with fixture_ready, a transfer run of this exact explanation that gets every item right and loses nothing to the previous one; the result names the regression fixture record",
                    "versions":"a new version names supersedes = the latest version id"},
                "lesson.apply":{"context":"{at, surface, and every scope key}","refusals":["unreviewed","expired","context-mismatch","surface-not-covered","held","reverted"]},
                "lesson.route":{"surfaces":"[{surface: tutor|agents-card|edge-reference|editorial-queue, target}]; each becomes a bc.surface-update/1 record the site renders"},
                "lesson.revert":{"effect":"restores the previous reviewed version on every surface that shows this one, or withdraws it there; lists every affected surface"},
                "common":common});
            let ex = match op {
                "lesson.propose" => vec![req("lesson.propose", json!({"lesson":lesson}))],
                "lesson.apply" => vec![req(
                    "lesson.apply",
                    json!({"context":{"at":"2026-10-03T00:00:00.000000Z","surface":"tutor","topic":"knowledge-time","clock":"receipt-recorded"}}),
                )],
                "lesson.route" => vec![req(
                    "lesson.route",
                    json!({"lesson":"lesson-from-propose","surfaces":[{"surface":"tutor","target":"deadline-lesson"},{"surface":"agents-card","target":"for-agents"},{"surface":"edge-reference","target":"knowledge-time"},{"surface":"editorial-queue","target":"follow-up"}]}),
                )],
                "lesson.revert" => vec![req(
                    "lesson.revert",
                    json!({"lesson":"lesson-from-propose","reason":"regression on the closing-instant rule"}),
                )],
                _ => vec![
                    req(
                        "teaching.run",
                        json!({"phase":"reproduce","subject":"contract-deadlines","learner":{"state":{"time_basis":"published","boundary":"inclusive","missing":"unknown"}},
                        "items":[{"id":"i1","subject":"contract-deadlines","published":"2026-10-02T08:40:00.000000Z","received":"2026-10-02T09:00:00.000000Z","cutoff":"2026-10-02T08:50:00.000000Z","rights":"cleared"}]}),
                    ),
                    req(
                        "teaching.run",
                        json!({"phase":"export","lesson":"lesson-from-propose"}),
                    ),
                ],
            };
            (g, ex)
        }
        _ => return None,
    };
    Some((guide, examples))
}
