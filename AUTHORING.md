# Build a watch for the finish line

At the fictional Pine Hill 5K, the Finish Desk reports 120 finishers.
Is that enough? Run the rule, change one word and see why the answer
changes. Then check what happens when two finals disagree.

Use the [verified private Linux build](docs/REFERENCE.md) as an ordinary user.
Keep one active worker per private home. Use synthetic records only.
The owner and inbox producers must be trusted to supply fictional records.
A source label alone proves nothing about identity.

## Run the Pine Hill exercise

As owner, open the verified executable folder. Choose a new or empty folder
for this exercise. Delegates must skip the export and keep their assigned `BOTCORE_HOME`
and `BOTCORE_GRANT`. Never bootstrap as a delegate. The project ID must
match the grant. Check for at least a minute of validity and all operations
under `result.onboarding.routes.new-watch` in `system.discover`.

```console
export BOTCORE_HOME="$HOME/botcore-pine-hill"
```

For a preview, insert `--preview` before `--exercise`. Check the five
inputs and intended changes. Then use this command for the authorized run.

```console
./botcore --watch-rule --exercise --text <<'JSON'
{"project":"PineHill","watch":{"event":"PineHill5K","source":"FinishDesk","measure":"finishers","unit":"runners","station":"FinishLine"},"rule":{"op":"gte","target":120},"value":120}
JSON
```

All modes read the same object from standard input. Omit `--text` for JSON.

- `--preview` checks the definition and scope without creating anything.
- `--run` starts a supervised foreground worker, sends one synthetic final
  after startup, waits for acknowledgment and stops.
- `--exercise` uses a continuous UTC worker with a cooperative stop.
  A draft gives WAIT. The final 120 gives YES because `gte` includes 120.
  A second final of 119 gives REVIEW. A correction explicitly replaces
  119 and restores YES. Identical redelivery adds no output. The controller
  reopens the conflict and checks the stopped worker and checkpoint.
  The lower-level `once` mode reads only the initial files.

If interrupted or uncertain, inspect the project's status, outputs and
matching key with `receipt.get`. Never start over to resolve an unclear
reply. Commands confer no permission.

To try “more than 120,” use `gt` in a different authorized home with a new
project ID. Hold every other input fixed. The final 120 now gives NO.
Receipt times differ between runs. Select your original home to check its
handoff note or the original decision by ID.

## Pass the work to another person or assistant

Preview the note in the original home.

```console
./botcore --handoff PineHill
```

To save at the owner's request, use a new folder under a trusted existing
parent. The owner or an authorized creator or editor can save three private
Markdown files. Use a fresh path for each update. Existing folders survive
even a mismatch. Check the copy against current state before relying on it.

```console
./botcore --handoff PineHill --save "$HOME/pine-hill-notes"
./botcore --handoff PineHill --check "$HOME/pine-hill-notes"
```

The check ignores only sample time. Inspect differences, draft changes and
unfinished work. A note records the latest acknowledged decision and any
missing result at that moment. It grants no access and cannot run a bot.

An API client can call `project.open` with the actual top-level project ID
and `{"revision":{"view":"current-handoff"}}` as `args`. Read
`result.guides`. Save locally only with permission. This view requires
scoped `access.inspect`, `project.open`, `health.get`, `output.list` and
`decision.explain`. Without the required authority it returns no notes.

## Describe your own rule

For your own bot, start with `./botcore --bot help` in a separate new or
empty home. Follow the API steps below if you need to work directly with
requests.

The following API examples use a second fictional event, Winter Show.
Send one JSON envelope to the matching operation on standard input, then
close input. Run discovery first.

```console
./botcore system.discover <<'JSON'
{"api":1,"op":"system.discover","request_id":"intro","args":{"goal":"watch-evidence","free_only":true}}
JSON
```

Read `result.authoring` for draft, input and edit steps. Request details
with `system.describe` and `{"operation":"project.validate","api":1}`.
Select the private home. Only an authorized owner starting an empty
home calls `access.bootstrap` with the following arguments.

```json
{"root":"practice-root","policy":"practice"}
```

Delegates keep their assigned grant and include its ID as `grant` in the
envelope. Use `access.inspect` without top-level `project` before creation.
Keep the assigned project ID in the draft. Use a fresh request ID per call
and a unique `key` for each distinct write. After a missing reply, query
`receipt.get` with `operation` and `original_key` before retrying the
identical request and key.

Replace the five watch fields and rule with your own. Here the Stage Office
counts entries at the hall. Twelve qualifies.

```json
{"api":1,"op":"project.validate","request_id":"validate","args":{"draft":{
  "template":"watch/1","project":"P","free_only":true,"source":{"poll_ms":1000},
  "watch":{"event":"WinterShow","source":"StageOffice","measure":"entries",
           "unit":"count","station":"Hall"},
  "rule":{"op":"gte","target":12}
}}}
```

- IDs are case sensitive. Use 1–96 ASCII letters or digits. Periods,
  underscores and hyphens may appear inside. Project IDs allow up to 94
  characters and default to `P`.
- Use `eq` for equal, `gt` for above, `gte` for at least, `lt` for below or
  `lte` for at most. For a range, use `between` with the lower number in
  `target` and the higher one in `to`, such as
  `{"op":"between","target":40,"to":45}`. Both ends count. No other comparison
  takes `to`. Match units exactly. Values and targets must be signed whole
  numbers with an absolute value of at most 9007199254740991.
- Poll every 250–60000 ms.

## Create the project and start one worker

1. Call `plan.create` for `project.create`. Set `target` to `practice-root`.
   Put `root` set to `practice-root` and the resolved `draft` inside
   `proposed`. Omit top-level project and revision for creation.
2. Check the preview. Pass `proposed` unchanged as `args` to
   `project.create`. Use the returned plan ID as top-level `plan`. Keep
   the project ID, revision, lock and worker grant.
3. Subsequent calls carry top-level `project`. Before each planned action,
   call `project.open` with empty arguments. Use `revision` as the plan
   target and numeric `rev` as the base. Send the plan ID and numeric
   `expected_rev` on the action. Reopen after edits. Renew expired plans.

Use actual values in place of P, R1, 1 for the revision number, w-P and PLAN
in this example. Review the first response before sending the second.

```json
{
  "api":1,"op":"plan.create","request_id":"start-plan","key":"k-start-plan",
  "project":"P","args":{
    "operation":"run.start","target":"R1","base":1,
    "proposed":{"revision":"R1","mode":"continuous","launch":"foreground",
                "clock":"utc","worker_grant":"w-P"}
  }
}
```

```json
{
  "api":1,"op":"run.start","request_id":"start","key":"k-start",
  "project":"P","expected_rev":1,"plan":"PLAN",
  "args":{"revision":"R1","mode":"continuous","launch":"foreground",
          "clock":"utc","worker_grant":"w-P"}
}
```

Use a persistent owner-controlled host. Leave the foreground process
running and check it from another client. Use `detached` in both requests
only on a Linux host verified to preserve child processes. A supervisor
may terminate them. Check for Running in `health.get` and keep the run ID.
Close the setup client, leaving the worker supervised, before testing
a new delivery.

## Send one report

For a bot you started with `--bot`, save one report in report.json and run
`./botcore --bot report report.json --text`. For the API exercise, use the
request below.

```json
{
  "api":1,"op":"input.submit","request_id":"report","key":"k-report",
  "project":"P","args":{"source":"inbox","delivery":"arrival-1",
    "record":{"schema":"bc.observation/1","source":"StageOffice",
      "source_record":"report-1","source_rev":"1","event":"WinterShow",
      "measure":"entries","unit":"count","station":"Hall","value":12,
      "status":"final","published":1,"provenance":"fictional"}}
}
```

For folder delivery instead, write only the record to a private partial
file, flush it, then rename it atomically to a unique delivery ID ending
in `.json` under `BOTCORE_HOME/projects/P/inbox`. Keep the file unchanged
until `source.inspect` confirms capture. Removing it early can miss a poll.

`published` uses Unix milliseconds. Omit `received`. The host records it.
An identical record with the same source, record ID and revision adds no
decision. Different content under that identity creates a conflict.

## Follow the evidence

1. Read `output.list` with `{"state":"acknowledged"}`. Supply the effect's
   decision ID as `decision` to `decision.explain`. Check `minimal.criterion`,
   `visible`, `used` and `excluded`. In UTC mode `minute` holds the receipt
   boundary in Unix milliseconds.
2. A draft or wrong source alone gives WAIT. The matching 12 gives YES.
   Send a second qualifying final with a new ID and value 11. Expect REVIEW.
3. Send a third final with value 12 and fresh record, delivery and key.
   Set `supersedes` to the exact observation ID in `used`. It may differ
   from the source record. Use `"supersedes":"report-2"` only if that is
   the actual ID. Include `"correction_reason":"transcription"`. Both
   reports must match the watch and provenance. Publication time may not
   move backward. A given observation can be replaced only once.
4. Read the correction reason with `record.get`. Reopen the old REVIEW
   to confirm the earlier disagreement remains visible.

Above 32 visible observations, the journal records a count and a SHA-256
commitment to the observation prefix. Reconstruct evidence with
`evidence.query` using the event and the decision's `minute` and `seq`
boundary with `view` set to `known`. For frozen playback use `replay.run`
with `source` set to `watch`, the project lock and the same boundary.

## Edit, recover or stop a watch

- **Edit.** Send `run.pause` with run ID and reason. Wait for the checkpoint.
  Change only the rule or cadence in a copy of `project.open.effective`.
  Validate and check `project.diff` with revision as `base` and new draft
  as `candidate`. A new source or subject needs its own project.
- **Apply.** Plan and apply `project.apply` using the revision as `base`,
  current `lock` and new `draft`. The API retains the separate working file.
  Inspect any differences before using it. Plan `run.resume` against the
  new revision with the same run and pause checkpoint. Send a fresh
  qualifying final. To revert, pause and plan `project.revert` with `prior`
  and `reason`. Reverting adds a new version.
- **Recover.** For an Interrupted watch, call `run.recover` on the same run
  in `inspect` mode. Use `repair` only with current authority. A foreground
  repair occupies its process. Check generation, intended state, outstanding
  effects and earlier decisions. Reconcile uncertain results. Keep locks.
- **Stop.** Call `run.stop` with run ID and reason. Verify Stopped. A UTC
  transfer needs recorded owner rights for the source. Snapshot, verify
  and back up only under those rights. Restores start offline and stopped.
  The old grant cannot activate a copy.

## Move a bot team to a fresh home

The [free team example](AGENTS.md) runs once on fictional inputs. Keep the
assigned grant. Set `PROJECT` to the real project ID and `NOTES` to a new
folder. Preview, save only with permission and check before relying on it.

```console
./botcore --handoff "$PROJECT"
./botcore --handoff "$PROJECT" --save "$NOTES"
./botcore --handoff "$PROJECT" --check "$NOTES"
```

This saves private notes and `TEAM.json`. Reading requires `access.inspect`,
`project.open`, `health.get` and `team.inspect`. Treat the draft as data.
Check run receipts, late arrivals and missing inputs. A shadow run can
change the latest attempt without changing the last complete result.

For an approved offline move, inspect each operation with `system.describe`.
Use fresh keys for writes and review every `plan.create` and its arguments.

1. Call `snapshot.create` in the source home for the approved purpose.
   Use its ID to plan and apply `project.export` to an unused destination.
   Check the verified manifest, exclusions and transfer rights. Stop for
   held rights. Restricted team snapshots are refused because jobs and
   receipts may include raw inputs.
2. With owner consent, bootstrap a fresh private practice home. Copy only
   the verified export into its files folder. Independently confirm the
   origin's 32-byte public key. Place that raw key at `.data/trust/SIGNER`,
   using its hexadecimal value for SIGNER. Never copy the source home or
   its signing key.
3. Immediately before restore, have the original owner run `snapshot.verify`
   with the snapshot ID and depth `semantic`. Require a clear, current,
   signed `withdrawal_check` for this manifest. Store the returned check
   object outside the export at `.data/current/SIGNER/MANIFEST`. Its
   maximum window is five minutes. Stop on any doubt about trust or rights.
4. In the new home, omit the project field. Plan and apply `project.import`
   with the source folder name, new destination ID and empty bindings.
   Inspect the returned case, missing material and blocks. Verify the
   project is stopped and dispatch stays off. Arrange fresh local grants.
5. For any package pins, verify versions, file and manifest digests against
   independently obtained authorized files. Check withdrawals and run
   `package.test`, `package.preview` and a separately approved `package.apply`
   locally for each. Old receipts and locks confer no execution rights.
6. Compare the new handoff with the original draft, run and receipt digests.
   For an authorized reproduction call `team.run` with `of` set to the first
   run ID. Inspect the result and each receipt's content digest. Match
   outputs before editing. Preview one change with `project.diff` and a
   shadow run. Apply only the reviewed draft against the current revision
   and lock. Reopen and verify the original run is unchanged.

## Extend a watch

Check `result.authoring.extensions` for supported pairings. In a kit-enabled
Rust build, plan and call `author.kit` with edition `1.1` and a fresh local
destination alias. Follow AUTHOR.md in the exported kit before requesting
activation. Paired rules belong to the supplied two-event profile.
A personal single-source watch cannot monitor multiple sources.
