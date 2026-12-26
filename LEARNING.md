# Evaluate a source-change rule

The exercise asks whether a review was warranted at each cutoff. An unnecessary review and a missed change are separate errors. A wait on a labelled negative also counts as an error. No order, prediction about a market, or external alert results.

## Run the worked examples

Use a disposable project. Send an `evaluation.run` request with these arguments, a fresh request ID and a fresh durable key.

```json
{"phase":"register","study":{"trial":"A"}}
```

Copy the returned study ID. Use it in two subsequent requests with the same operation and new keys.

```json
{"phase":"predict","study":"STUDY"}
```

```json
{"phase":"score","study":"STUDY"}
```

Use phase `inspect` to recover the report. The embedded public key authenticates the local freeze against its journal entry only. It cannot establish independent origin. Replaying the same key returns the same receipt.

## Recount from the frozen evidence

Use the local project owner as the reviewer. After `score`, call `record.get` for each ID in `summary.evidence`. Resolve these pages in order. Each `value.body` contains up to 50 entries in original inventory order. No page exists before the score commits. A boundary before `summary.frozen_seq` returns `NOT_FOUND`. A delegated read-only caller receives `FORBIDDEN` for these pages, the paired ledger and raw outcomes.

1. Reconstruct the groups from each `opportunity`. Check the excluded rows against the sampling rule below. Excluded entries retain their original inputs and reason in `exclusion`. Their predictions and labels are null. A `group_ref` of kind `synthetic-group` names a practice unit. It is distinct from a live event or a record ID.
2. For each selected entry, join the two decisions in `prediction` to the entry's own `label`. Only `status=final` has a Boolean target. A timely `REVIEW` requests review. A timely `STABLE` declines review. A wait or timeout counts as a miss on a positive and an unresolved error on a negative. Keep disputed and missing rows in the coverage denominator. The evidence pages contain no computed error flags.
3. Compute SHA-256 over compact UTF-8 JSON with sorted object keys. Compare the concatenated row array against `summary.evidence_digest`. For selected rows only, construct separate objects keyed by group for the opportunity, prediction and label. Compare their hashes to `summary.groups_digest`, `summary.prediction_seal.digest` and `summary.labels_digest`.
4. Compare the recomputed counts with the report. Each paired ledger row in `summary.chunks` has a `label_ref` that resolves through `record.get` to its evidence page. Match its group where `exclusion` is null. The revision ID inside a synthetic label identifies a fixture. For a custom outcome the ID resolves to the original outcome record. Corrections create a linked report when scored again and leave the original page intact.

The Rust regression in `tests/learning_recount.rs` opens all 500 worked groups and verifies the counts before reading the paired ledger. A local fixture cannot demonstrate independent adjudication or blind custody. Older reports without evidence pages remain historical records. Use a fresh disposable project to run the revised exercises.

| Synthetic trial | Baseline errors | Candidate errors | Decision |
|---|---:|---:|---|
| A | 30/240 | 10/240 | Eligible for simulated shadow. Twenty fixes, no losses, one-sided sign probability 1/1,048,576. |
| B | 30/240 | 20/240 | Reject. Higher precision concealed twelve new misses. |
| C | 3/18 | 2/18 | Hold. Two unresolved units can eliminate the observed gain. |

In each case the inputs include deliberately faulty synthetic classifier outputs. Latency, CPU, cost and bytes in the worked exercises are scenario assumptions. Dates advance in fictional time.

## Test a different pair

Replace the trial object with a registration shaped like the following. The cutoff interval includes its start and excludes its end. Shared group, family, upstream cause or decision snapshot IDs link rows transitively. The first opportunity wins by cutoff, sequence and group ID. A tuning flag on any linked row excludes the entire group. Later studies and shadow windows cannot reuse identities from selected or excluded rows. Later releases of a source or changed mapping cannot enter the original frame.

```json
{
  "hypothesis":"Canonical source identity avoids alerts on title changes",
  "endpoint":"requires-review","baseline":"title","candidate":"canonical",
  "mapping":"m1","reviewer":"owner","strata":["local"],
  "budget_ms":100,"cpu_limit":1000,"bytes_limit":300000,
  "window":{"start":"2026-01-01T00:00:00.000000Z","end":"2026-01-08T00:00:00.000000Z"},
  "opportunities":[{
    "group":"g1","family":"f1","upstream":"change1","source":"local",
    "snapshot":"d-6","risk":"ordinary","seq":6,"cutoff":"2026-01-01T00:06:00.000000Z",
    "features":{"prior":"Festival","current":"Festival","old_title":"old","title":"new",
                "mapping":"m1","received":"2026-01-01T00:05:00.000000Z","seq":5}
  }]
}
```

The built-ins compare a title, canonical identity, or both (`strict`). They receive only a frozen feature projection. After prediction, a separate owner can record a label with `outcome.record` using a permitted observation as evidence. For the example the decision must be `d-6` and group must be `g1`. Use task `source-watch`, endpoint `requires-review`, UTC observed and received times, a nonempty sources array, and for final labels a Boolean value with unit `boolean`. Missing labels stay in the ledger. Later changes require a superseded outcome ID and reason. The owner can compare a fresh synthetic diagnostic window with `shadow.start` by providing `window.practice=true`, start, end, new opportunities and `limits.spend=0`. Stop by shadow ID. Neither local custom labels nor owner-supplied opportunity lists establish a blind, independently measured trial. These results remain ineligible for activation.

## Practice a rollback

The Rust integration test in `tests/learning_flow.rs` submits the full sequence over the CLI. For A, use planned `shadow.start` with title and canonical, a start sequence, a simulated seven-day window and zero spend. Stop it with reason `complete`. Only the simulated project slot `practice-routing` may change. A human owner records a separate promotion review against the exact report for each stage with basis containing the report, scope containing the exact proposed arguments, expiry in epoch milliseconds within seven days, and rollback true. Bind the returned revision in the approval field of the planned promotion. The second window uses fresh simulated groups. Phase `monitor` with predictions `critical-miss` suspends the slot and reverts its owner to title if outstanding effects reconcile. Uncertain effects leave the slot held for review. Historical outputs remain unchanged.

## Test repeated monitoring evidence

In a separate simulation, after full promotion issue these `evaluation.run` arguments with fresh request keys.

```json
{"phase":"monitor","study":"STUDY","predictions":{"trial":"higher-error","block":1}}
```

Repeat the same arguments. Both replies identify the same report. The streak remains one. Set `block` to 2 to score 50 new groups in a distinct fictional month. A second higher-error block triggers rollback or a hold if effects remain unresolved.

Blocks run in order from 1 through 200. A string such as `"higher-error"` refers to block 1. An attempt to change an existing block's trial returns `TEST_REUSE`. A complete `normal` block resets the streak. The `slow-p95` trial isolates a latency regression. The `excess-latency` trial also misses critical changes, triggering immediate action. The `drift` trial holds the slot with two unresolved labels. None of these fixtures activates a live rule.

## Reproduce the promotion simulation

Use a new local synthetic project. Plan `shadow.start` with the eligible study, `baseline=title`, `candidate=canonical`, `from=1`, `window={"days":7,"simulated":true}` and `limits={"spend":0}`. Invoke it with the plan. Stop the returned shadow with `shadow.stop` and reason `complete`. Replace REPORT below with its report ID.

```json
{"slot":"practice-routing","current":"title","next":"canonical","stage":"pilot","report":"REPORT","scope":"simulated","reason":"reversal-drill"}
```

The local simulation requires an explicit `review.record` of kind `promotion` with target REPORT, basis [REPORT], disposition `accept` and scope containing those exact `args`, `rollback=true` and `expiry` in UTC milliseconds one minute from now. Plan `candidate.promote` with those arguments and send the review revision as top-level `approval`. For full simulation, use a new shadow, set `current=canonical` and `stage=full`, then repeat the review with the new report. No stage can change a live binding.

In trial C, subtracting a penalty for each unresolved label is a conservative policy test. Both candidates made the same call on the two unresolved rows. A shared eventual Boolean label there cannot reverse the observed paired difference. Keep the hold and show both denominators.

## Local diagnostics

Counters start disabled. Prospective owner consent lasts at most thirty days. Preview window `current`, purpose `diagnostics`. Cells below ten attempts are suppressed. A planned export binds the digest of the current rows and a new local destination alias. No transmission occurs. Deletion covers managed counters and selected copies only. The owner remains responsible for independently copied files and for expired copies on an offline device until cleanup runs.

## Run a forecast study (API 1 additions)

Every value below is synthetic unless you hold real, independent outcomes. `system.describe` for each operation carries a guide and worked examples inside `binding.guide` and `examples`.

1. `forecast.run` phase `register` freezes the plan before any answer: hypothesis, `registered_at`, cutoff, target, outcome source, `label_policy=latest-adjudicated-at-cutoff`, `scoring=brier-bps/1`, cohort, eligibility, arms (baseline, challenger, optional simple prior and market reference), `comparator=baseline`, minimum effect and tolerable harm in bps², minimum independent families, cost, stopping rule, chronological windows and events. Events sharing a family or a `related` name count once. An event already scored in another study is a reused holdout: excluded from evaluation and listed as development data.
2. `forecast.run` phase `seal` once per arm, at or before the cutoff. Look-ahead, outcome-shaped forecasts, inputs that are outcomes or reports, and effects are refused.
3. `forecast.label` records each outcome from a source independent of every arm. A price is never a label. A correction names the label it supersedes, a reason and a class. Earlier reports stay readable; later scores restate them and quantify the impact.
4. `forecast.run` phase `score` returns exact Brier fractions per arm, calibration bands with support and a Wilson interval, abstained, overridden and invalid counts, unresolved labels, the paired comparison by family with a sign test and a distribution-free median interval, the worst slice, the strongest counterexample and the verdict. No-winner, hold and reject are complete answers.
5. `miss.classify` gives a miss one of twelve causes and routes it. `forecast.run` phase `stress` rescored under delay, quality, censoring, dropped cases and cost says which conclusion survives.
6. A child study (`kind` shadow, then pilot, monitor, requalify or transfer, with `parent`) runs on fresh, later families with the same arm versions.
7. `forecast.promote` needs an accepted `review.record` of kind `promotion` for the exact arguments and a plan. It returns a `bc.team-successor/1` record in the runtime's record form (`replace` of a node's whole `/config`, the current value as `from`). Nothing changes until the owner applies it with `project.diff` and `project.apply`. A failing pilot or monitor block holds the successor, withdraws its recommendation everywhere and opens a critical regression review. `forecast.revert` proposes the team before the lineage's first successor; a new pilot then needs a requalify study.
8. `forecast.run` phase `export` returns every seal, label vintage and report plus the usefulness decision.

### Apply and undo a forecast proposal

The scoring cutoff records what the study could know. The two live permission checks use the host clock. In the proposed arguments, set `scope.expires` to a future UTC instant with six fractional digits. The separate owner approval expires at `review.record` scope `expiry` in Unix milliseconds. Use distinct node IDs and include the effective `base_revision` and `base_plan_digest` from the project and team plan to produce an executable proposal.

Read the successor with `record.get`. Inspect its exact `value.body` as the candidate in `project.diff`. A historical preview never grants permission. For an approved change, plan and call `project.apply` with that body as the draft before either permission expires. If review is required, check the latest score, project and expiry and obtain fresh review.

For an applied proposal at the effective revision, `forecast.revert` returns `proposed`. Read its successor and follow the same preview, plan and apply steps. The reverse record is pinned to the applied revision and plan, and restores only the recorded configuration edits. Forward expiry does not block a separately authorized undo. A `withdrawn` reply removes a recommendation without offering an applicable edit. This includes detached studies and cases where a later revision intervened. Inspect the effective team before planning any manual rollback. Earlier runs and receipts remain available.

## Turn a reviewed mistake into a lesson

1. `teaching.run` phase `diagnose` gives a reason code from a learner's answers (`LATE_RECEIPT` when only the publication clock explains them). Phase `reproduce` repeats it on fresh items and returns the minimized failing items; a fixture needs every one of them `rights: cleared`.
2. Write one changed explanation and keep the old one inside it as `previous`. Phase `transfer` tests it unaided on a different subject and reports old and new counts. Phase `contrary` searches every learner profile for a case the change makes worse.
3. `lesson.propose` with the diagnose and reproduce runs as support, the transfer run as `test`, the contrary search (or opposing cases), what it applies to, what it must never affect (user results, editorial conclusions, rights and grants, prices and offers), excluded uses, risk, expiry, rollback and revisit trigger. An explanation lesson becomes a `bc.regression-fixture/1` record. A new version names the one it supersedes.
4. Accept the review it opened with `review.record` kind `lesson`. `lesson.route` writes one `bc.surface-update/1` record per surface: tutor, For Agents card, Edge reference, editorial follow-up queue. The site renders them; Core never edits site content. `lesson.apply` injects only a reviewed, current lesson whose scope matches the context exactly, and says why any other was refused.
5. `teaching.run` phase `regression` with `lesson` set reruns the rights-cleared suite. A failure withdraws that lesson from every surface, holds it and opens a critical case. `lesson.revert` restores the previous reviewed version on each surface, or withdraws it where there is none, and lists every surface it touched. Phase `export` returns the whole loop with the understanding decision.

The learner in these runs is a deterministic synthetic model. It shows that the loop works and what it records. It is not evidence about people.

## Decision records for operator views

`bc.learning-decision/1` has two kinds from Core. `usefulness` (from a forecast export): the newest verdict, scores, paired counts, denominators per arm, the counterexample and worst slice, corrections and restatements, the active successor and the one reversible action. `understanding` (from a lesson export): the version in use, its measured unaided transfer, the counterexample (a regression failure, else a contrary case), corrections, surface states and the reversible action. Both list evidence ids for drill-down with `record.get` and name the inputs they never read: conversion, clicks, revenue and acquisition. The acquisition view belongs to the site's revenue loop.

## Agent cards

`guides/agents/` holds one `bc.agent-card/1` per agent: strategy assistant, local runner, scorer and tutor, product and editorial analyst, commercial analyst. `botcore::agents::compile(card, delegator, project)` returns the exact `access.change` arguments. It refuses owner-only operations, undeclared writes, operations the card also forbids, any telemetry and expired cards. A delegate gets the intersection of both cards, the shorter grant and the delegator's project. The owner grants it through the ordinary planned `access.change`; Core's access check enforces it, and `access.revoke` stops it.

## Synthetic labels and the site gates

Every label in the learning tests is synthetic or fictional and says so (`data_class`, `labels: synthetic`). The site's real-label gates (40 human labels, precision at least 0.8, four recent passes) are unchanged and are never satisfied by synthetic labels.

## Readiness and DRIVE, observed in the learning workstream

The scores in Intelligence-and-Learning §1 are planning judgments and are not re-scored from synthetic runs. Observed measures from this workstream's own runs, on 19 Dec 2026, Rust 1.91.1, one Linux container:

| Readiness dimension | Observed here | Unknown |
|---|---|---|
| Drag | One restore script, no manual file transfers or repeated explanations inside the learning loops | Organization-wide counts |
| AI elevation | Both loops completed end to end through the CLI by one model family (Opus 5.5), owner approvals included | Other model families, unassisted recovery |
| Work architecture | One reviewed lesson routes to four surfaces from one record set; single lesson binding replaced by a versioned registry | Reuse by other products |
| Firm boundary design | — | Needs Proof B (new author) |
| Decision autonomy | Scoped reversible actions exercised: pilot successor and reversion, lesson rollback on four surfaces, agent grant expiry and revocation, critical escalation | Real owner decisions |
| Network structure | — | Reuse of a tested capability by another product |
| Reinvention cadence | Scripted synthetic loop: verified miss to passing unseen transfer in 0.1 s of machine time, to a passing held-out transfer on a third subject after a caught harmful change in 1.3 s | Human cadence on a real miss |
| Tacit knowledge accessibility | Every learning operation explains itself from `system.describe` (guide and worked examples, tested) | Fresh-session diagnosis (Proof A) |

| DRIVE control | Observed here | Unknown |
|---|---|---|
| Independently evaluated results | Report Brier fractions and transfer counts recomputed from exports by separate test code | Evaluation by the independent reviewer |
| Searchable correlated traces | Learning records written through the shared save path carry project, sequence, correlation and trace ids; content-addressed reports, exports and decisions carry project and sequence only | Search across projects |
| Granular rollback | Per-node successor reversion; per-surface lesson restore and withdrawal | Rollback of a live, applied team |
| Working human review queue | Lesson, promotion, miss and regression items with risk, owner, due time; accept, reject, dispute, defer | Appeal and resolution timing with real reviewers |

A delayed first result can change an earlier decision just as a correction can.
Historical scores retain their original information cutoff. Review uses the
newest available outcome time, including the first observation for a formerly
unresolved event. Check the report ID and its changed events before issuing
a fresh approval. The host repeats the evidence check when applying a proposal.

A scored family includes its excluded siblings and indirect contract links.
Reusing an opened family cannot supply a fresh evaluation. The last forecast
seal must precede resolution and any known final outcome. Historical study
data remains reviewable. A violated time or independence check prevents
promotion, including when an older workspace is reopened.
