# Running a local team under supervision

Use a separate private home per foreground worker. The home retains one writer. A foreground launch stays attached until the worker stops. All setup and input clients can exit independently. The following reproduction uses fictional data and disposable homes.

```sh
cargo test --frozen --test team_watch -- --test-threads=1 --nocapture
```

The test drives the stock CLI over JSON. On an existing, authorized team, use these operations with the ordinary request envelope and a fresh request ID and idempotency key on each write.

1. Inspect `project.open`. Record the current revision and worker grant. Preview the watch graph using `team.plan` with `{"mode":"watch"}`.
2. Plan and issue `run.start`. For the Three bots example, the proposed arguments are `{"revision":"R1","worker_grant":"w-three-bots","mode":"continuous","launch":"foreground","clock":"utc"}`. The effective graph and package pins bind at launch. Use a second client in the same home for subsequent operations. Direct `team.run` refuses watch mode.
3. Submit an input using `input.submit` with the arguments below. A producer can also atomically rename a closed file containing just the record to `projects/three-bots/inbox/first.json` in the home.

```json
{"source":"inbox","delivery":"first","record":{"schema":"bc.team-input/1","name":"report","revision":"a","known_at":"2026-10-01T09:00:00.000000Z","corrects":null,"value":{"id":"rep-a","station":"KXYZ","temp_tenths":315,"observed":"2026-10-01T09:00:00.000000Z"}}}
```

4. Read `team.inspect` with `{}`, then inspect the returned run with `{"run":"tr-1"}`, adding `"part":"receipts"`, `"part":"inputs"` or `"part":"effects"` as needed. Compare the plan digest with the preview. The run's worker record distinguishes the triggering revisions from the inputs actually eligible at the cutoff. A new delivery ID for identical revision bytes produces a duplicate receipt. Conflicting content requires a new revision ID. Name the original revision in `corrects` and use the new knowledge time.
5. Pause with `run.pause` and retain the checkpoint. After an interruption inspect `health.get`, then use `run.recover` with the worker run ID, mode `repair` and foreground launch. A paused worker stays paused. Plan `run.resume` using the checkpoint and worker run ID. A changed team binds to its new revision only with an empty pending queue.
6. Reconcile an unknown local delivery only after checking the sink. The test uses a planned `output.reconcile` retry with the exact effect ID and team run as basis after removing a synthetic collision. Use `run.stop` on the worker run ID, then inspect the preserved team receipts from a new client.

## Resource and failure budget

The private pressure check requires three concurrent isolated homes, each processing four consecutive new inputs with 25 relay nodes per graph. Every committed graph and every input-to-inspection interval must stay below two seconds, with all 300 node values and receipt sequences checked. Require no retries or rejections and a measured ready-queue peak of at most 32 for this workload. The large plan itself permits 64 queued nodes and four concurrent invocations per project. Pool backpressure defers work. A frozen once run must fit 256 sealed files and 16 MiB including one maximum-size admission reserve and normalization overhead. Excess fails before startup.

Each native call has its declared wall budget up to two seconds per attempt. A crash or timeout retries once. Ordinary calls cost one logical millisecond, including in watch mode. Finite plans await every wired producer. A streaming join accepts optional values through the inclusive logical deadline and records expiry and late arrival separately. Scheduling can release a physical worker early. Only committed producer clocks decide a join.

The host checks the descriptor's input and output limits. A native executable receives a bounded frame and is killed and reaped on timeout. A trusted callback receives only a copied frame. After timeout its result cannot commit and its permit remains occupied until it exits. There are 64 such permits per process. Rust does not forcibly cancel a running thread. Descriptor memory sizes are targets under ruling R3. This check grants no sandbox, network or deployment authority. Browser previews do not launch native workers.

## A lost reply

A key on a read never creates a receipt. On a held health or status read, keep the original grant, project, arguments, expected revision and deadline. Repeat the exact request once after a short wait if the deadline still permits it. If that fails, report the last verified time and mark current health unknown. A running process can still report a stale source scan. Read `freshness`, `sampled`, `last_durable_scan_ms`, generation and pending work separately.

For an uncertain write, use `receipt.get` with the same grant, original project, operation and original key. Project creation uses its original workspace scope. A committed reply is the result. An unknown lookup cannot authorize a second effect. Preserve the original key, look again after the queue drains and inspect the journal before any authorized retry. Never turn an unknown outcome into a new write with a new key.

During a long graph the writer checks the control queue every 20 ms while awaiting computation and at completion. This is a polling interval. Storage, host load and active native calls still cost time. A pause, stop, authority change or failed ownership check discards the uncommitted result. The pending input remains recoverable. No worker thread delivers effects.

## Reading a long watch

Use `team.inspect` with the project and the usual API 1 request envelope. The first page's `next` identifies the newest run's receipts, even when its summary is on a later page.

```json
{"api":1,"op":"team.inspect","project":"three-bots","request_id":"read-1","args":{},"page":{"limit":100}}
```

Keep `args`, project, grant and review scope unchanged. For each next page use a new request ID and put the reply's top-level `cursor` in `page.cursor`. Keep the original `high_water` and stop when the cursor is absent. The limit is 1–500 rows, default 500. A page can be shorter to fit the byte budget. The high-water mark is a run ordinal. New runs appear on a fresh traversal.

Use `{"part":"effects"}` for the team ledger or `{"part":"pending"}` for unsettled team intents. `output.list` is the separate legacy journal. A grant to one does not authorize the other. `health.get` reports aggregate counts and shows only permitted references. Follow `work.next` and `work.next_args` or ask the owner when necessary.

Use `{"run":"tr-17","part":"receipts"}` for the recorded node receipts and `{"run":"tr-17","part":"effects"}` for that run's delivery state. Add `node` to narrow either. A suppressed replay remains suppressed. A repeated real intent points back to its ledger entry. Cursors expire after 15 minutes. A changed delivery or authority can also invalidate a traversal. Restart without a cursor and deduplicate by run ID, receipt digest or intent ID. Recheck unsettled state before any action.
