# Bot Core author kit

Write one typed Rust function and the kit turns it into a Bot Core package (`.bcpkg`) that an owner can install into a stock Bot Core host beside free tools. Each package has its own free or licensed right. Read the [package contract](contracts/package-v1.md) for the complete format.

Kit `0.1.0-rc.5`, protocol `bc.module/2`, host API 1, Core `0.1.0-rc.5` up to (not including) `0.2.0`, target `x86_64-unknown-linux-gnu`.

## What you build

| Thing | What it is |
|---|---|
| Capability | One named function with typed input ports, typed output ports, optional typed config, declared reason codes and limits. |
| Module | Your Rust program. The host starts a fresh copy for every call, sends one request frame on standard input and reads one answer frame from standard output. `bc_kit::serve` does both. |
| Package | One `.bcpkg` file: the manifest (`package.json` plus what the kit adds) and every file, each pinned by SHA-256. Its identity is the digest of the canonical manifest. |
| Cases | `cases.json`: golden cases (the answer must be exactly this) and negative cases (the host must refuse this). The host runs them on the exact bytes before it lets anyone bind the package. |

The host, not your code, checks every input against your declared types before your function runs, answers `incomplete` itself when a required input is missing, checks your answer against your declared outputs and reasons, and enforces the wall-time and size limits. Your module gets an empty environment and an empty private directory. It is trusted same-user code: the host claims no memory or network isolation for it, and tells the owner so.

## Requirements

- Linux x86-64 with glibc, Rust 1.91 or later (`rustup toolchain install 1.91.1`).
- Use the installed `bc-kit` tool, or build it from source using `kit/`, with `src/components/pkgcore.rs`, `src/strict.rs` and `src/compat/decimal.rs` beside it (the host's own package verifier and JSON reader, which the kit compiles in so it checks a package exactly as the host will). Build the kit once:

```
cd kit && cargo build --release
export PATH="$PWD/target/release:$PATH"   # puts bc-kit on PATH
bc-kit version
```

- To install and try your package: a stock `botcore` host program of a version inside the host range above.

## Walkthrough: from nothing to an installed package

```
bc-kit init reading-check --publisher demo-author --id reading-check
cd reading-check
cargo test                      # your own Rust tests
bc-kit sample . --case above    # the exact frame your function will receive
bc-kit build .                  # writes dist/reading-check-0.1.0.bcpkg
bc-kit conform dist/reading-check-0.1.0.bcpkg
bc-kit docs dist/reading-check-0.1.0.bcpkg
```

`init` copies the starter: `Cargo.toml`, `Cargo.lock` (the kit's reviewed dependency versions), `src/main.rs`, `package.json`, `cases.json`, `tutor.md`, `TERMS.md` and `README.md`. The starter builds and passes conformance unchanged. Change it one step at a time and run `build` and `conform` after each step.

`build` compiles with `cargo build --release`, maps local paths out of the binary (`--remap-path-prefix`), adds the module part, the target and the case counts to your manifest, writes the package and checks it with the host's own verifier. It also writes `dist/<id>-<version>.manifest.json`, the exact canonical bytes of the manifest inside the package: its SHA-256 is the package `digest` that `build` prints, and the value a release record pins as `manifest_digest` when the product is listed. The release record's other blocks (capability, dependencies) are generated from this manifest, so you never type them again. Pass `--offline` to build without the network once the dependencies are cached.

`conform` runs every case through the built module the way the host will (same call check, same frame, same result check), and checks that a tampered frame gets an `error` frame back. Exit code 0 means every case passed. The host still runs `package.test` itself before binding: conformance on your machine is not qualification on the owner's.

## Use a type supplied by another package

Read the provider's manifest. Pick a type it defines under `types` and use its exact id on your input, output or config. Only reuse a definition you have permission to include. Declare the owning package in your own `package.json` and omit the borrowed type from your own `types`. For a reading from a second package, the source fields could be

```json
{
  "dependencies": [
    {"package":"demo-author/reading-check","range":{"min":"0.1.0","max":"0.2.0"},"optional":false}
  ]
}
```

Pass the producer's file to the kit. Replace `provider.bcpkg` with the provider's actual path and `consumer.bcpkg` with the path printed by build. Repeat the dependency flag for each provider. The same flags work on sample, test and call. An owner can also point to a local publish folder containing one in-range release per dependency.

```console
bc-kit build . --offline --dependency provider.bcpkg
bc-kit check consumer.bcpkg --dependency provider.bcpkg
bc-kit conform consumer.bcpkg --dependency provider.bcpkg
bc-kit publish provider.bcpkg --to local-releases
bc-kit test consumer.bcpkg --registry local-releases
```

The kit writes `imports` itself. Never add that field manually. Check the provider id, edition, schema and digest in the emitted manifest. The product keeps its own terms and entitlement requirements. On the stock host, test and install providers first. Test the consumer on that same project before previewing its installation. Requalify the consumer after changing provider bytes. A changed type or edition requires rebuilding the consumer and reviewing a new version. A configuration default is part of the type. If an upgrade cannot keep the old consumers compatible, remove their bindings before updating the provider, then test and install their successors. Keep the original files and revision numbers for rollback.

## Your function

```rust
use bc_kit::{Call, Outcome, Record, Result, Time};

fn check_reading(call: &Call) -> Result<Outcome> {
    let reading: Record = call.input("reading")?;     // an object port
    let value: i64 = reading.get("value")?;            // typed field
    let at: Time = reading.get("at")?;
    let limit: i64 = call.config("limit")?;            // typed config field
    if at > call.effective_time() {                    // the cutoff, or logical_at without one
        return Ok(Outcome::incomplete()
            .because("after-cutoff", "The reading was taken after the cutoff.")
            .unknown_until("reading", "taken after the cutoff", "a reading taken at or before the cutoff"));
    }
    Ok(if value > limit {
        Outcome::ok().output("verdict", "above").because("above-limit", "The reading is above the limit.")
    } else {
        Outcome::ok().output("verdict", "at-or-below").because("within-limit", "The reading is at or below the limit.")
    })
}

fn main() {
    bc_kit::serve(&[("reading-check", check_reading)]);   // capability name, function
}
```

Reading the call (`Call`):

| Method | Gives |
|---|---|
| `input::<T>("port")` | The value of an input port as `T`. |
| `has_input("port")`, `absent_reason("port")` | Whether an optional input is present, and why not (`muted`, `expired`, `failed`, `incomplete`, `refused`, `not_known_at_cutoff`). |
| `config::<T>("field")` | A field of the config object. A field the owner left out already holds its `default` from your type. |
| `prior_state::<T>()` | What this node returned as `state` last time (`None` the first time). |
| `effective_time()` | The one time to answer for: the cutoff when the call has one, otherwise `logical_at`. Use this, not `cutoff()`, unless you need to know which it was. |
| `cutoff()`, `logical_at()` | The evidence cutoff and the logical time. The cutoff is null in team runs in `once`, `observe`, `watch` and `shadow` mode, so your function must answer without it; refusing a null cutoff fails conformance. Modules never read a clock. |
| `node()`, `sequence()` | The node id and call number. |
| `data("part")` | A JSON data part of your package listed in `execution.data`. |
| `raw()` | The whole `bc.node-call/1`. |

Types you can read: `bool`, `i64`, `u64`, `String`, `Time`, `Record` (an object, read fields with `get::<T>`), `Option<T>` (null or absent), `Vec<T>`, and `serde_json::Value`. `Time` is UTC with microseconds (`2026-10-01T16:00:00.000000Z`): compare with `<`, and use `micros()`, `from_micros()`, `plus_minutes()` and `minutes_until()` for arithmetic. A mismatch between your Rust type and your `package.json` type is a `TYPE_MISMATCH` fault naming the JSON path.

Answering (`Outcome`):

| Start | Use when |
|---|---|
| `Outcome::ok()` | You have the answer. Set every output whose cardinality is `one`. |
| `Outcome::review()` | A person must look. Add at least one `unknown`. |
| `Outcome::incomplete()` | Evidence is missing. Add at least one `unknown`. Never answer "no" for "not known". |
| `Outcome::refused()` | You decline the request as asked. |

Then chain `.output("port", value)`, `.because("reason-code", "plain message")` (codes must be in your `reasons`, or one of the host's `missing-required-input`, `unsupported-clause`, `not-licensed`, `input-expired`), `.unknown("fact", "why")` or `.unknown_until("fact", "why", "what would settle it")`, and `.state(value)` (only when `state.bytes` is above 0). Return `Err(Fault::new(code, path, detail))` only for a real defect: the host reports it as `MODULE_FAILED`. A panic is caught and reported the same way.

An unknown is `{"fact","why","resolve"}`: `fact` names what is not known (a port or a short name; write `<subject>.<field>`, such as `reading.at`, when there is a subject and a field), `why` is a plain sentence, and `resolve` (optional) says what would settle it. No other keys.

To test your function without the host, build a `Call` in a Rust test: `Call::new(json!({"config":{...},"inputs":{...}}), json!({}))`, then check `function(&call)?.to_result()`.

Use `.because_with_evidence("above-limit", "The reading exceeded the limit.", bc_kit::json!(["reading-7"]))` to attach a list of local evidence ids. Each id must refer to input the handler actually used.

## package.json

Every field below is required unless marked optional. Unknown fields are refused, never ignored. The kit adds `files`, the `module` part, `targets` and the two case counts in `evaluation`; do not write those.

The host and the kit read every JSON document in a package (`package.json`, `cases.json`, data parts) with Core's exact document reader: a duplicate key makes the document `MALFORMED`, numbers are read from their decimal digits (`41`, `4.1e1` and `41.0` all read as 41, `-0` reads as 0), a number that is not whole or is beyond 2^53 reads as null so the field holding it fails its own type check, and each JSON document is at most 1 MiB. The `.bcpkg` file itself must be byte for byte the canonical form `bc-kit build` writes, so never edit one. Requests sent to the host are stricter still: plain whole numbers only, no exponent or fraction.

| Field | Rule |
|---|---|
| `schema` | `"bc.package/1"` |
| `publisher` | Your name: lowercase letters, digits, `-` and `.`, up to 64. Not `host`. |
| `id` | The package name, same rule. With `publisher` it forms the identity `publisher/id`. |
| `version` | Semantic version, for example `1.0.0` or `1.1.0-beta.1`. Each new build of different bytes needs a new version. |
| `edition` | 1 to 1000. A licensed right is for one edition; raise it when a change needs a new right. |
| `name`, `summary` | Plain text, up to 80 and 240 characters. |
| `host` | `{"api":1,"core":{"min":"0.1.0-rc.5","max":"0.2.0"}}`: the hosts you support, `min` included, `max` excluded. |
| `parts` | `[{"name","role","file"}]`. Roles: `test-pack` (cases), `terms`, `tutor`, `data` (JSON your module can read), `docs`, `sample`, `presentation`, `recipe`, `adapter`. One file per part. |
| `types` (optional) | Your types, `{"schema":"bc.type-schema/1","id":"<publisher>.type/<name>","shape":...}`. |
| `capabilities` | 1 to 8, see below. |
| `rights` | `{"access":"free" or "licensed","use":"personal-local","redistribution":false,"terms":"<terms part name>"}` |
| `explanation` | `{"does":"...","cannot":["..."]}`, plain text the owner reads before installing. |
| `evaluation` | `{"suite":"<test-pack part name>"}` |
| `rollback` | `{"to":"prior-binding","state":"retained" or "discarded"}` |
| `support` | `{"route":"...","boundary":"..."}`: where owners get help and what you do not support. |
| `isolation` | `"trusted-same-user"` for a native Rust module, `"sandboxed"` for one built to WebAssembly (see [Run on every computer](#run-on-every-computer)). (`"inert"` is for data-only packages with no code.) |
| `dependencies`, `conflicts` (optional) | `[{"package","range":{"min","max"},"optional"}]` and `[{"package","range","reason"}]`. |
| `migration`, `update`, `requirements` (optional) | See the contract. |

Type shapes: `{"kind":"string","max":N}` (bytes, default 1024; add `"min":N` for a shortest length), `{"kind":"id"}`, `{"kind":"time"}`, `{"kind":"boolean"}`, `{"kind":"integer","min":N,"max":N}`, `{"kind":"enum","values":["a","b"]}`, `{"kind":"array","items":SHAPE,"max":N}`, `{"kind":"object","fields":{"name":SHAPE}}`. Any shape can add `"nullable":true`; an object field can add `"optional":true`, `"default":VALUE` (which must pass the field's own shape) and `"description":"..."` (one plain sentence, up to 200 characters). Give every field of a config type a default and a description: `package.preview`, `bc-kit docs` and an assistant reading your descriptor show the type, default and description of each config field, and the host fills a missing field with its default before your function runs. Host types you can use without declaring: `bc.type/text-1`, `bc.type/time-1`, `bc.type/flag-1`, `bc.type/count-1`, `bc.type/interval-1`, `bc.type/ids-1`, and `bc.type/summary-1`, the type a host sink node takes.

A summary is what a person reads and what a host sink delivers (a project preview, a review item, a local digest or file): `{"text": "...", "key": "..."}`, where `text` is 1 to 4096 bytes and `key` (optional) is a Core id (letters, digits, `.`, `-`, `_`, at most 96 characters) that makes a repeat alert the same effect intent, so an alert about one thing (a meeting, a station, a day) is sent once. No other fields: structured facts go in their own typed outputs. Make one with `bc_kit::summary(text, Some(key))`. A capability that should raise an alert outputs a `summary`-typed port, declared `"nullable": true` when there may be nothing to send (it then answers `null`); the owner's team wires it into a sink. Your capability never sends anything itself. The worked example's `alert` output does exactly this.

A capability (`bc.capability/2`):

| Field | Rule |
|---|---|
| `schema`, `name`, `version` | `"bc.capability/2"`, a name, a semantic version. |
| `execution` | `{"kind":"module","part":"module"}`. Add `"data":["<part>"]` to hand data parts to a native function; a sandboxed one keeps its data in its own code. |
| `inputs`, `outputs` | 1 to 16 ports each. A port is `{"port":"name","type":"type id"}` plus optional `cardinality` (`one`, `optional`, `many`), `required` (inputs, default true), `unit`, `currency` (ISO 4217 or `none`), `time_domain` (`utc`, `logical`, `none` or an IANA zone), `nullable`, `classification` (`public`, `fictional`, `private`, `licensed`; default `fictional`), `purpose`. Never write `type_digest`: the host adds it. Port names use `a-z`, `0-9`, `_`, `-`. |
| `config` | `null`, or `{"type":"<object type id>"}`. |
| `reasons` | 1 to 32 distinct reason codes your answers use. |
| `state` | `{"bytes":0,"migrates_from":[]}`. Up to 4096 bytes. Must equal `limits.state_bytes`. |
| `permissions` | `read` `node-inputs`, `node-state` or `package-data`; `propose` `node-outputs` or `node-state`. Ask only for what you use; with state, ask for `read node-state` and `propose node-state`. |
| `limits` | `input_bytes` up to 32768, `output_bytes` up to 8192, `state_bytes` up to 4096, `wall_ms` up to 2000, `memory_mib` up to 64 (enforced for a sandboxed module, declared only for a native one). |
| `effects` | `[]`. A capability proposes outputs; the host decides what leaves the project. |
| `clock` (optional) | `none` (default) or `logical`. |

## cases.json

```json
{"schema":"bc.cases/1","capability":"reading-check","cases":[
  {"id":"above","kind":"golden",
   "call":{"cutoff":"2026-10-01T14:00:00.000000Z","logical_at":"2026-10-01T14:00:00.000000Z","config":{"limit":30},
           "inputs":{"reading":{"value":31,"at":"2026-10-01T13:00:00.000000Z"}}},
   "expect":{"status":"ok","outputs":{"verdict":"above"},"reasons":["above-limit"]}},
  {"id":"value-is-text","kind":"negative",
   "call":{"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","config":{"limit":30},
           "inputs":{"reading":{"value":"31","at":"2026-10-01T13:00:00.000000Z"}}},
   "expect":{"refused_by_host":"INPUT_TYPE"}}]}
```

1 to 64 cases. A call has `cutoff` (time or null), `logical_at`, `config` and `inputs`, and may add `node`, `sequence`, `prior_state` and `absent`. A golden case expects `status`, `outputs` (exactly) and the reason codes in order, and may expect `unknowns`. A golden case may expect `incomplete` with reason `missing-required-input` for a missing required input: the host answers that without running your code. A negative case expects either a host refusal (`refused_by_host`: `INPUT_TYPE`, `CONFIG_TYPE`, `INPUT_LIMIT`, `UNDECLARED_PORT`, `STATE_UNSUPPORTED`, ...) or a non-`ok` status. Keep at least one negative case.

## Licensed packages, signatures and local publishing

Set `"access":"licensed"` in `rights`. An owner can then bind the package only with an entitlement file for its identity and edition, signed with your publisher key. Checkout (the Catalogue) issues real entitlements; the kit only makes synthetic ones so you can test.

```
bc-kit keygen --publisher example-club-tools --out keys
bc-kit sign dist/quorum-keeper-1.0.0.bcpkg --key keys/<key_id>.secret.json
bc-kit grant dist/quorum-keeper-1.0.0.bcpkg --key keys/<key_id>.secret.json --out trial.entitlement --expires 2027-06-30T00:00:00.000000Z
bc-kit publish dist/quorum-keeper-1.0.0.bcpkg --to registry
```

`keygen` writes a private secret file (mode 0600, never overwritten, never put it in a package) and a public pin named by the key id. The owner copies the pin to `$BOTCORE_HOME/publishers/<key_id>` to trust your signatures. `sign` writes `<file>.bcpkg.sig` beside the package; the owner keeps it beside the package in `files/`. `grant` writes a `bc.entitlement/1` that the owner puts in `$BOTCORE_HOME/entitlements/` and names when installing. `publish` copies the package (and its signature) into a local folder and updates `index.json` (`bc.local-registry/1`): identity, version, edition, access, digest and download hash of every published file. Nothing is uploaded.

## Install into a host

The owner does this, with the stock `botcore` program. Every request below is one line of JSON on standard input to `botcore <op>`, with `BOTCORE_HOME` set to the owner's home. Three values come from earlier replies: `LOCK` is `result.lock` of the preview, `REV` is `result.rev` of `project.open` and `PLAN` is `result.plan` of `plan.create`. Everything else runs exactly as written. The walkthrough test (`kit/tests/walkthrough.rs`) runs these lines from this file.

Start with an unused `BOTCORE_HOME` path. The bootstrap creates the practice home. Copy `result.plan` from the second response into `PLAN` in the third request. Do this once to create project `P`. Each JSON line goes to the operation named in its `op` field.

```
{"api":1,"op":"access.bootstrap","request_id":"h1","key":"h1","args":{"root":"practice-root","policy":"practice"}}
{"api":1,"op":"plan.create","request_id":"h2","key":"h2","args":{"operation":"project.create","target":"practice-root","proposed":{"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}}}
{"api":1,"op":"project.create","request_id":"h3","key":"h3","plan":"PLAN","args":{"root":"practice-root","draft":{"template":"two-events/1","source":{"poll_ms":250}}}}
```

Copy `reading-check-0.1.0.bcpkg` into `$BOTCORE_HOME/files/`. Qualify the exact bytes on this host (runs every case):

<!-- walkthrough:start -->
```
{"api":1,"op":"package.test","project":"P","request_id":"w1","key":"w1","args":{"source":"reading-check-0.1.0.bcpkg","target":"x86_64-unknown-linux-gnu"}}
```

Look at the four answers (compatibility, authenticity, entitlement, permission) and what the package asks for:

```
{"api":1,"op":"package.inspect","project":"P","request_id":"w2","key":"w2","args":{"source":"reading-check-0.1.0.bcpkg"}}
```

Preview the binding. The approval must list every permission the package asks for and the isolation it runs with:

```
{"api":1,"op":"package.preview","project":"P","request_id":"w3","key":"w3","args":{"changes":[{"action":"install","name":"reading","source":"reading-check-0.1.0.bcpkg","approve":{"permissions":[{"action":"propose","resource":"node-outputs"},{"action":"read","resource":"node-inputs"}],"isolation":"trusted-same-user","authenticity":"own-code"}}]}}
```

Apply it through a plan. The plan pins the exact change and the project revision:

```
{"api":1,"op":"project.open","project":"P","request_id":"w4","key":"w4","args":{}}
{"api":1,"op":"plan.create","project":"P","request_id":"w5","key":"w5","args":{"operation":"package.apply","target":"R1","base":REV,"proposed":{"changes":[{"action":"install","name":"reading","source":"reading-check-0.1.0.bcpkg","approve":{"permissions":[{"action":"propose","resource":"node-outputs"},{"action":"read","resource":"node-inputs"}],"isolation":"trusted-same-user","authenticity":"own-code"}}],"lock":"LOCK"}}}
{"api":1,"op":"package.apply","project":"P","request_id":"w6","key":"w6","plan":"PLAN","expected_rev":REV,"args":{"changes":[{"action":"install","name":"reading","source":"reading-check-0.1.0.bcpkg","approve":{"permissions":[{"action":"propose","resource":"node-outputs"},{"action":"read","resource":"node-inputs"}],"isolation":"trusted-same-user","authenticity":"own-code"}}],"lock":"LOCK"}}
```

See the binding, the lock and the qualification matrix, then call the capability:

```
{"api":1,"op":"package.list","project":"P","request_id":"w7","key":"w7","args":{}}
{"api":1,"op":"package.invoke","project":"P","request_id":"w8","key":"w8","args":{"binding":"reading","capability":"reading-check","call":{"cutoff":"2026-10-01T14:00:00.000000Z","logical_at":"2026-10-01T14:00:00.000000Z","config":{"limit":30},"inputs":{"reading":{"value":45,"at":"2026-10-01T12:00:00.000000Z"}}}}}
```

A team run in `once`, `observe`, `watch` or `shadow` mode has no cutoff, and a field you leave out of `config` takes its default. The same call with a null cutoff and an empty config uses the default limit, 30, and `logical_at` as the time:

```
{"api":1,"op":"package.invoke","project":"P","request_id":"w9","key":"w9","args":{"binding":"reading","capability":"reading-check","call":{"cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","config":{},"inputs":{"reading":{"value":45,"at":"2026-10-01T12:00:00.000000Z"}}}}}
```
<!-- walkthrough:end -->

Other changes go through the same preview, plan and apply steps, one change object each:

| Change | Object |
|---|---|
| Upgrade | `{"action":"upgrade","name":"reading","source":"reading-check-0.2.0.bcpkg","approve":{...}}` (test the new file first; versions only move forward) |
| Roll back | `{"action":"rollback","name":"reading","to":"R2"}` (any earlier project revision; the file of that revision must still be in `files/`) |
| Remove | `{"action":"remove","name":"reading"}` |
| Withdraw | `{"action":"withdraw","name":"reading","reason":"..."}` (the binding and its history stay; no new call runs) |
| Restore | `{"action":"restore","name":"reading"}` |
| Licensed | add `"entitlement":"<file in entitlements/>"` to install or upgrade; use `"authenticity":"publisher"` to require a verified signature |

The preview refuses, with an explanation and a remedy, before anything changes: `DIGEST_MISMATCH`, `NOT_QUALIFIED`, `HOST_INCOMPATIBLE`, `TARGET_UNSUPPORTED`, `ENTITLEMENT_REQUIRED` (with a free path), `ENTITLEMENT_EXPIRED`, `ENTITLEMENT_INVALID`, `AUTHENTICITY_UNVERIFIED`, `PERMISSION_INSUFFICIENT`, `ISOLATION_UNAVAILABLE`, `OWNERSHIP_CONFLICT`, `PIN_CONFLICT`, `MISSING_DEPENDENCY`, `INCOMPATIBLE_MAJOR`, `DECLARED_CONFLICT`, `STALE_STATE`.

## How an owner uses your capability in a team

Once a project has a binding for your package, an owner's team (`bc.team/1`, contract `team-node-v1.md`) names your capability in a node, wires its input ports and gives its config:

```
{"id":"check","use":{"package":"demo-author/reading-check","capability":"reading-check","range":{"min":"0.1.0","max":"1.0.0"}},"in":{"reading":"input:reading"},"config":{"limit":30}}
```

The team compiler resolves `use` through project bindings. Create a `team/1` project, bind the packages to that project and call `team.plan` there. Inspect its catalogue, config fields and exact port types. A withdrawn binding fails with `COMPONENT_WITHDRAWN`, a licensed package without a valid entitlement with `RIGHT_MISSING`, and a licensed package in a team marked `free_only` with `FREE_ONLY`. Config fields the team leaves out take your defaults. In `once`, `observe`, `watch` and `shadow` runs the cutoff is null, so use `effective_time()`.

## Versions, editions and state

- New bytes, new version. The host qualifies exact bytes, so a rebuilt file of the same version is a different release and cannot replace the bound one.
- A new major version (`2.0.0` after `1.x`) is a breaking change: dependents bound to `1.x` get `INCOMPATIBLE_MAJOR`.
- Raise `edition` when existing rights should not cover the new release.
- With state, list earlier capability versions your code can read in `state.migrates_from`. Keep reading old state shapes, or set `rollback.state` to `discarded`.

## Errors from the kit

`bc-kit build` and `check` name the place: for example `capabilities[0] 'reading-check' inputs[0] 'reading': INVALID_CAPABILITY: type 'demo.type/reading-1' is not declared in 'types'`. The codes:

| Code | Meaning |
|---|---|
| `MISSING_FIELD`, `UNKNOWN_FIELD` | A required field is missing, or a field is not part of the format. |
| `INVALID_MANIFEST` | A manifest value breaks its rule (names, versions, parts, rights, explanation, support, rollback). |
| `INVALID_TYPE` | A type id is not `<publisher>.type/<name>`, or a shape is wrong. |
| `INVALID_CAPABILITY` | A capability or port field is wrong. |
| `WRONG_ADAPTER` | The execution part does not have the role the execution kind needs, or a sandboxed module lists data parts. |
| `ISOLATION_UNAVAILABLE` | Isolation is not `sandboxed` for a WebAssembly module, `trusted-same-user` for a native one or `inert` for data only. |
| `PERMISSION_UNSUPPORTED`, `QUOTA`, `EFFECTS_UNSUPPORTED` | A permission, limit or effect the host does not give. |
| `CHECKS_REQUIRED` | `cases.json` is missing or a case does not fit the capability. |
| `DIGEST_MISMATCH`, `INTEGRITY` | The package was changed after it was built. Rebuild; never edit a `.bcpkg`. |

At run time a module's defect is `MODULE_FAILED`, an answer that breaks your declaration is `OUTPUT_TYPE`, `OUTPUT_MISSING`, `UNDECLARED_PORT`, `UNDECLARED_REASON`, `OUTPUT_LIMIT` or `BAD_RESULT`, a broken frame is `BAD_FRAME`, and running past `wall_ms` is `TIMEOUT`.

## Run on every computer

A native module runs on Linux only. To make one package that runs wherever Bot Core does, build the code to WebAssembly:

1. Move the function from `src/main.rs` to `src/lib.rs`. Export it with `bc_kit::wasm_abi!(crate::run, crate::info);`, where `run(&bc_kit::Value) -> bc_kit::Value` takes a full node call and returns a node result, and `info() -> bc_kit::Value` names the package and its capabilities. For a typed function, `run` is `your_function(&Call::new(call.clone(), Value::Null))`, then `to_result()`.
2. In `Cargo.toml`, replace the `[[bin]]` section with `[lib]` and `crate-type = ["cdylib"]`. Add `"rlib"` to test the function natively too.
3. In `package.json`, set `"isolation": "sandboxed"`.
4. Run `rustup target add wasm32-unknown-unknown` once, then `bc-kit build` and `bc-kit conform` as before.

Bot Core runs the module inside itself and enforces its time, memory and output limits. The module imports nothing, so it has no files, network, clock or programs to reach. An owner approves it with isolation `sandboxed`.

## Browser capabilities

Use `bc_kit::wasm_abi!(crate::run, crate::info)` in a Rust `cdylib`. Supply a pure `run(&bc_kit::Value) -> bc_kit::Value` that accepts a full node call and returns a node result, and an `info() -> bc_kit::Value` descriptor naming the capability and version. Build that library for `wasm32-unknown-unknown`. Match native outputs on every case before claiming browser compatibility. The ABI exports memory and four buffer operations. The application must verify the paired module bytes before use. See the [contract](contracts/package-v1.md) for the exact entry points.

## Scope

- Native modules run on Linux x86-64. A sandboxed module runs wherever Bot Core does, and in a browser.
- Add `--data` to `bc-kit init` for an inert `bc.rules/1` starter. Change `rules.json`, then use the same build and conform commands. Give the owner an approval with isolation `inert`.
- No upload, store listing, payment or account. Publishing is a local folder.

## Worked example

`examples/packages/quorum-keeper` is a complete licensed package with state: attendance in, quorum and meetings-missed-in-a-row out, a review answer for a repeated meeting with an unknown that says what would settle it, a config field with a default and a description, six cases (all with a null cutoff, one using the default), a signature and a synthetic entitlement. Build it with `bc-kit build examples/packages/quorum-keeper`.

## Move a project

By default `bc-kit init` puts the matching Rust validation library under
`sdk/kit`. Keep the whole project, including `sdk/` and the lockfile,
when moving to another computer. No Bot Core checkout is needed to run
the installed tool. Building a native module still needs the Rust
toolchain and a cache of the locked dependencies for offline use.
Data-only projects do not need a library.

For a pre-existing project with a separately maintained kit, pass
`--kit <path>` to init and build. That choice writes a machine-specific
dependency path. Update it in Cargo.toml if you move that kit.
