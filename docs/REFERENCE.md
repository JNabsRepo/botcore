# Bot Core reference

Details for people and assistants who already have Bot Core running. New
here? Start with [the front page](../README.md) or
[Start here](../START-HERE.md). To compile it yourself, see
[Build from source](BUILD.md).

## Read an evidence card

- **YES** — The final reports that count agree and meet the rule.
- **NO** — The final reports that count agree and miss the rule.
- **WAIT** — No final report counts yet.
- **REVIEW** — The reports conflict or a record needs checking. A person decides.

One qualifying final is enough. The card shows what counted, what was set
aside and why, and what could change the answer. Here's the order in Replay.

1. Read reports received by the cutoff, including the cutoff minute itself.
   The publication time doesn't control admission.
2. Match the source, event and measure. Record each mismatch.
3. Read exact copies once.
4. Stop for REVIEW if a matching report claims publication after receipt
   or a source uses one ID for two different reports.
5. Exclude drafts. Use the finals still in force after any valid correction.
6. Without a final, answer WAIT. If finals disagree, answer REVIEW.
   Otherwise compare the value with the target. `exactly` requires equality.
   `at-least` includes equality and larger values. `between` includes both of
   its ends. The result is YES or NO.

An answer describes the evidence at that cutoff. Bot Core makes no forecast.
It works without an account, network, paid data, AI service or database
server. It never connects to a venue, stores venue credentials, trades,
posts or uploads anything. You supply the reports. Optional starter packs and
Weather Bot Lab leave Bot Core free.

## Check your build

Run `./botcore --version` for its build ID and `./botcore --help` for the
commands. Then run
`./botcore --check-guides` to check all five guides against the executable.
First use installs nothing.

On Linux, run as an ordinary user on writable local storage with durable
locks, hard links, atomic rename and directory sync. The base program needs
no package manager or separate service. The whole test suite runs on Linux
x86-64 GNU. The Windows program is tested on
Windows 11.

## Commands for a named bot

`./botcore --bot help` prints this list. On Windows, type `.\botcore.exe`
instead of `./botcore`.

| Type this | What it does |
|---|---|
| `--bot new NAME SOURCE EVENT MEASURE COMPARISON NUMBER UNIT` | Makes a bot and starts it. The unit is optional |
| `--bot tell NAME SOURCE NUMBER` | Gives it a report and shows the answer |
| `--bot tell NAME SOURCE NUMBER --draft` | Gives it an early number. It never counts |
| `--bot tell NAME SOURCE NUMBER --replaces ID` | Gives it a final report that corrects an earlier one |
| `--bot check NAME` | Shows the latest answer. On a REVIEW it lists each number and how to settle it |
| `--bot record NAME` | Shows the full record |
| `--bot stop NAME` and `--bot start NAME` | Stops it and starts it again. Nothing is lost |
| `--bot list` | Lists every bot you named |

`ID` is the name Bot Core gives each report, such as `Maple-Hollow-Office-1`. The reply
to each report prints it, and `check` lists the ones that count. Only a final
report from the source in the rule can replace another. Add `--json` to a
command for JSON.

## Open a pack you bought

Unzip the pack. In the commands below, replace FOLDER with the name of the folder
you extracted, such as `weather-highs`. On Windows, use `.\botcore.exe` in place
of `./botcore`.

| Type this | What it does |
|---|---|
| `./botcore --pack open FOLDER` | Opens the pack and shows a day of made-up reports |
| `./botcore --pack run FOLDER` | Runs the pack on your own records |
| `./botcore --pack test FOLDER` | Checks the trap cases again |

The pack sees just the records this command gives it. It can't read your files
or use the internet. Nothing is sent. You get a proposal to review if the bot
makes one. It never places, changes or cancels an order.

To open the pack, Bot Core must verify that Sloppy Stakes signed it and find its
license file in the pack folder. Each pack has its own private project in
`botcore-packs` in your home folder.

## Work with saved inputs

Compare two saved versions by number. This read-only check needs only
`project.open` and `record.get`.

```console
./botcore --replay changes 1 2 --text
```

It submits no job. The exported file contains the input alone. Keep structured results
private. A second person needs authorized project access to resume.

For a missing reply, use the original caller and grant. Set `OP` and `KEY`
to the original operation and key before running this command.

```console
./botcore --replay receipt "$OP" "$KEY"
```

This takes only `receipt.get`. Another caller cannot recover that receipt.
Check before retrying. Retry only the same request with the same key.

## Check an existing lesson file

A single question needs only the free exercise. For repeated checks,
`./botcore --replay advice repeat` explains the options in project P.
The Replay Test Pack covers 12 of the 19 free cases and 18 extra tests.
Check the seven others separately. It doesn't test arbitrary code.
Verify current terms and access separately. A test ledger establishes neither.

For an approved file already in your care, keep P selected. Set
`BOTCORE_LESSON_FILE` to the original and `BOTCORE_LESSON_PIN` to its
independently trusted SHA-256. Inspect it without installing.

```console
./botcore --replay plan file
```

Possession grants no permission. With approval, the owner supplies
`BOTCORE_LESSON_ALLOW` scoped to `P:` followed by that digest. For a
restricted edition such as the paid Market Replay lessons, the owner must
also verify existing rights and supply `BOTCORE_LESSON_ENTITLED` for the
same scope. Keep the unmodified original selected each time.

- With explicit permission, run `./botcore --replay install` once. Skip it
  for an installed edition.
- Use `./botcore --replay exercise` for the free Festival lesson or
  `./botcore --replay compare` for an authorized comparison.
- To recheck the first case in its original group, use
  `./botcore --replay compare extra 1` or `./botcore --replay compare shared 1`.
  Then rerun the full comparison.

`requestedCoverage` describes the request. Check `complete`, `missing`,
`historySaved`, `report.historyUpdates` and each row's change. Exit 2 can
mean incomplete coverage with verified work saved. A complete run can still
show a regression. Correctly rejecting invalid input is a match but adds no
valid replay. A structural batch error leaves verified history intact and
marks comparable verified rows unrecorded. Unverified agreement cannot
clear a prior failure.

## Watch two fictional events

Keep your Replay return lines. As owner, choose a separate new or empty
folder for practice.

```console
export BOTCORE_HOME="$HOME/botcore-practice"
./botcore --practice
```

Allow about a minute. Each practice minute takes five seconds plus time to
capture and verify the reports. The controller writes sealed files on cue.
It tests and rejects a 50 ms poll, then uses one second. For a short check
on another new home, `./botcore --quick-practice` uses the same operations,
a 250 ms poll and no pacing delay.

- **Minutes 1–5.** Both events show WAIT. North Pier has a fan report and a
  duration. Field gets the wrong station and then a draft.
- **Minutes 6–7.** North Pier shows YES. C gives 10 acts at the cutoff.
  Field still shows WAIT.
- **Minute 8.** North Pier shows REVIEW. C and D give 10 and 11 and neither
  has priority. Field still shows WAIT.
- **Minute 9.** E replaces D and agrees with C. North Pier returns to YES.
  Field shows NO. The final high of 79°F falls short of 80°F.

This exercise allows only E to replace D. Other corrections need review.
Use `watch/1` for your own watch. Two copies of the minute-eight snapshot
revisit minute 6. In `earlier`, D arrives at minute 6 and YES becomes REVIEW.
In `eleven` the target rises to 11 and YES becomes NO. Both leave P intact.
The displayed price plays no part in the answer.

The normal run stops the worker and saves both copies and the journal.
For a supervised watch after the last cue, start in a fresh home with

```console
./botcore --practice --watch
```

If the terminal closes or the worker stops, keep the same home. When
practice asks you to continue, use its printed export line, then run

```console
./botcore --resume-practice
```

Check a paused, deliberately stopped or modified run first. If the
message says the run can't resume, keep that folder and use the new
one shown. Don't start a second practice in the same folder.

## Return from another terminal

As owner, return to the verified executable folder. Run the export line
practice printed for your home, then read P's handoff note. For the
example folder, those two lines are

```console
export BOTCORE_HOME=/home/you/botcore-practice
./botcore --handoff P --text
```

Assistants can use the requests below from the same home and executable directory. The first
two commands read P. The third records a comparison on `earlier`. Use fresh
keys for new writes.

```console
./botcore health.get <<'JSON'
{"api":1,"request_id":"return-1","project":"P","op":"health.get","args":{}}
JSON
./botcore decision.explain <<'JSON'
{"api":1,"request_id":"return-2","project":"P","op":"decision.explain","args":{"decision":"d-6"}}
JSON
./botcore replay.compare <<'JSON'
{"api":1,"request_id":"return-3","key":"compare-copy-1","project":"earlier","op":"replay.compare","args":{"before":"original","after":"selected"}}
JSON
```

For the watch option, confirm the active ID in `health.get`. This example
stops the initial `run-1`. Substitute the actual run ID if different.

```console
./botcore run.stop <<'JSON'
{"api":1,"request_id":"finish","key":"stop-demo-1","op":"run.stop","project":"P","args":{"run":"run-1","reason":"finished offline practice"}}
JSON
```

## Run a private watch under supervision

Start with `./botcore --help` and its discovery request. Ask for individual
operation contracts. For example, inspect the edit operation.

```console
./botcore system.describe <<'JSON'
{"api":1,"request_id":"contract","op":"system.describe","args":{"operation":"case.edit","api":1}}
JSON
```

Follow [Authoring](../AUTHORING.md) for owner setup, planning, fresh keys,
input capture and recovery. The worker has its own identity. Keep production
controls off. Before `case.edit` on a copy, read `base_hash` and the report
index from `project.open`. Renew a plan after expiry or any edit.

- Keep `launch=foreground` supervised in its own terminal. A host signal
  can interrupt the writer. Pause leaves it alive but suspends scanning.
  A one-shot start receipt reserves a run. A ready marker alone doesn't
  prove completion. Stop cooperatively from a second client, then read
  Stopped, the checkpoint and pending effects again.
- Check `source.inspect`, `deadletter.list` and `output.list` on a hold.
  Preserve every accepted file unchanged. The draft left on disk may be
  the `previous-revision` retained after an API edit. A `manual-edit`
  indicates a separate file change. Review either before use.
- Snapshot and verify before copying. Keep an independently verified backup
  on another volume. For a resumable local `project.export`, plan with
  `batch_size` of 1–256 files. Keep the worker active. Poll `job.get`.
  Cancel with a reason and continue with `job.resume` and the saved
  checkpoint. Short copies may finish first. A stopped project needs a new
  foreground worker to continue batches. Require verified HEAD before
  transfer. Never share a partial directory or export key material.
- Restore only to a new inactive destination. A different owner root needs
  separate signer trust and a current signed withdrawal check. Follow the
  transfer steps in [Authoring](../AUTHORING.md).

The owner's disk account is trusted. A grant narrows ordinary calls but
cannot isolate code with the same filesystem privileges. Native extensions
have real OS privileges. Never run an unreviewed module. No HTTP port opens
by default.
