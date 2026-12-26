# Packages, capabilities, protocol 2 and project bindings · contract v1

**Version 1.2.** The package interface adds dependency-owned types and explicit capability discovery. Existing operations and component formats keep their meanings.

Canonical JSON in this document means `serde_json` serialization with object keys sorted (Core's default `Value` ordering), no insignificant whitespace. `sha256(x)` is lowercase hex. A **digest** of a JSON value is `sha256(canonical(value))`.

**Reading JSON from bytes.** Every JSON document the host or the kit reads from bytes inside or beside a package (each JSON part, the test pack, a rules pack, an entitlement, a publisher key, a lesson file) is read with Core's document reader `compat::wire::parse_exact`: duplicate keys are `MALFORMED`; numbers are read from their decimal tokens, so `41`, `4.1e1` and `41.0` are 41 and `-0` is 0; a number that is not whole or is beyond ±2^53−1 reads as `null`, so only the field holding it fails its own check; one document is at most 1 MiB. The package file itself (section 2) must equal its canonical form byte for byte, which is stricter. A request envelope sent to the host keeps API 1's rule (unique keys, plain safe integers only).

## 1. Four separate answers

Every inspection and every install preview answers four questions independently. None implies another.

| Answer | Values | Decided by |
|---|---|---|
| `compatibility` | `compatible`, `incompatible` (with findings), `unknown` (never tested on this exact host build, target and suite) | host and API ranges, target, type digests, the qualification matrix row for these exact bytes |
| `authenticity` | `publisher-verified:<key_id>`, `own-code` (owner explicitly trusts their own local build), `unverified`, `invalid`, `expired` | Ed25519 signature (`<file>.sig`, section 2) over the package digest, checked against an owner-pinned publisher key, the file `HOME/publishers/<key_id>` (`bc.publisher-key/1`: `publisher`, `public_key` hex, `expires`, `revoked`) |
| `entitlement` | `free`, `entitled`, `missing`, `expired`, `invalid` | for `rights.access = licensed` only: a local `bc.entitlement/1` file in `HOME/entitlements/` naming the package identity, publisher and edition, optionally `expires`, signed by a pinned key of the same publisher. An unpinned, revoked or wrong key gives `invalid`, never `entitled` |
| `permission` | `granted`, `withheld`, `insufficient` | the owner's approval carried in the change request, compared with the manifest's declared permissions and isolation |

A well-formed digest string is never proof. Every check recomputes the digest from the actual bytes.

## 2. Package file `bc.package-file/1`

One file per release, extension `.bcpkg`. Paid and free packages are the same kind of file. The bytes are exactly `canonical(doc) + "\n"`, otherwise `INTEGRITY`.

```json
{"schema":"bc.package-file/1","manifest":{"schema":"bc.package/1","...":"..."},
 "files":{"cases.json":"<standard base64>","node":"<standard base64>","rules.json":"<standard base64>"}}
```

- **Package digest** = digest of `manifest`. It names the release in locks, matrix rows and signatures.
- **Download digest** = `sha256` of the whole file bytes.
- Every entry in `files` must be listed once in `manifest.files` with matching `size` and `sha256`. No unlisted file, no missing file. Limit 32 MiB per package file.
- A signature travels **beside** the package as `<file>.sig` (`bc.package-signature/1`: `package` digest, `publisher`, `key_id`, `signature` over the canonical document without `signature`), so the package bytes never change when a publisher signs.
- `bc-kit build` also writes `<id>-<version>.manifest.json`, the canonical manifest bytes. Its `sha256` is the package digest, which a release record pins as `manifest_digest`.

## 3. Manifest `bc.package/1`

Use [the starter manifest](../../kit/starter/package.json) for the complete authoring format. The kit writes files, module identity, case counts and imported type pins from the actual bytes. `bc-kit inspect` reports the built release. The generated `.manifest.json` beside the package is the exact canonical manifest. `bc-kit init --data` gives you a data-only alternative.

Rules:
- `publisher`, `id`: lowercase tokens (letters, digits, `-`, `.`), alphanumeric ends, at most 64 bytes. `host` and `bc` are reserved.
- `version`: semantic version `major.minor.patch` with an optional pre-release (`1.1.0-beta.1`), no leading zeros, ordered by semantic version precedence (a pre-release sorts before its release). `edition`: integer 1 to 1000. A breaking successor raises the major version **and** the edition. A buyer's entitlement names an edition.
- `host.api` must equal 1. `host.core` is a half-open range `{min,max}` checked against the host's version.
- `targets`: `["any"]` when no part is executable. Otherwise the exact Rust target triples of the module parts.
- `parts[].role` is one of `data` (inert JSON), `module` (the code a host runs: one WebAssembly file, or a native Linux executable), `wasm` (a separate browser module, ABI `bc.capability.wasm/1`), `tutor`, `recipe`, `test-pack`, `sample`, `adapter` (inert mapping JSON), `presentation` (inert UI hints, never executed), `terms`, `docs`. Separate roles never share a part.
- The manifest is the one source for capabilities, ports, types, dependencies, limits, isolation and `rights.access`. A release record generates its capability and dependency blocks from it and never restates them.
- `isolation` states how the code runs, and must match it: `inert` for data-only packages, `sandboxed` when the module's target is `wasm32-unknown-unknown`, `trusted-same-user` for native modules. Anything else is **refused** with `ISOLATION_UNAVAILABLE`, and so is a package that mixes the two kinds of module. The host never labels a native module as isolated.
- Unknown top-level fields are refused with `UNKNOWN_FIELD`. Optional fields: `dependencies`, `conflicts`, `types`, `imports`, `requirements`, `migration`, `update`.

## 4. Capability descriptor `bc.capability/2`

The [starter](../../kit/starter/package.json) and [licensed example](../../examples/packages/quorum-keeper/package.json) show the required descriptor fields for stateless and stateful modules.

- `execution.kind`: `data` (a `bc.rules/1` part evaluated by Core's Rust evaluator, the easy default), `module` (WebAssembly run inside the host, section 7.1, or a native child process, protocol 2), `builtin` (reserved for host capabilities, never in a third-party package).
- `execution.data`: optional list of `data` parts passed to a native module read-only in the frame (not in the call). A sandboxed module gets the call alone, so it keeps such data in its own code; listing `data` for one is `WRONG_ADAPTER`.
- Ports follow team-node v1 §1, including `currency` (ISO 4217 or `none`, default `none`). The descriptor may add `clock` (`none` default, or `logical`). `type` names a type id declared in the package's `types`, a dependency's `imports` entry or a host type `bc.type/…`. Its schema digest is pinned in the lock.
- An author never writes `type_digest`. The package-binding catalogue returns the **resolved** descriptor, in which every port carries `type_digest`.
- `config` is `null` or `{"type":"<object type id>"}`. Each field of the config type should carry a `default` and a one-sentence `description` (section 5). `package.preview` lists, per capability, every config field with its kind, default and description, so an owner or assistant can choose values without the source. Before a call is checked, the host fills each config field the caller left out with its default, and never replaces a value the caller gave. Test packs are checked the same way.
- Limit ceilings: `input_bytes` ≤ 32768, `output_bytes` ≤ 8192, `wall_ms` ≤ 2000, `memory_mib` ≤ 64 (enforced for a sandboxed module; for native code a declared target, not enforced, and every inspection says so), `state_bytes` ≤ 4096.
- `effects` must be `[]` and a package capability returns no intents. Effects come only from host `builtin` sink capabilities; a product that needs an alert or a saved file wires its output into a host sink node.

## 5. Type schema `bc.type-schema/1`

```json
{"schema":"bc.type-schema/1","id":"demo-author.type/reading-1","shape":{"kind":"object","fields":{"value":{"kind":"integer","min":-1000000,"max":1000000},"at":{"kind":"time"}}}}
```

Kinds: `string` (`max` bytes, default 1024; optional `min` bytes, at most `max`), `id` (Core identifier rule), `time` (`YYYY-MM-DDTHH:MM:SS.ffffffZ`), `integer` (`min`, `max`, within ±2^53−1), `boolean`, `enum` (`values`), `array` (`items`, `max` ≤ 1000), `object` (`fields`, closed: unknown keys refused). Any field may set `nullable` or `optional`. An object field may also set `default` (a value that passes the field's own shape) and `description` (plain text, 1 to 200 characters). A field with a default may be left out of a config; the host fills it (section 4). Type id prefix must be the package's publisher (`<publisher>.type/`) or `bc.type/` for host types. Host types a package may use: `bc.type/text-1`, `time-1`, `flag-1`, `count-1`, `interval-1`, `ids-1` and `summary-1`, the input of the host sink nodes: a closed object, `text` a string of 1 to 4096 bytes (required) and `key` an id (optional, Core identifier rule, so at most 96 characters); the sink uses `key` as its idempotency key when present. Nesting depth ≤ 8. The type digest is the digest of the whole `bc.type-schema/1` object.

### Direct imports

A type belongs to the release that declares it under `types`. The kit generates an `imports` array from direct, required dependencies. Each entry carries `package`, `edition`, `digest` and `definition`. The digest names the canonical definition, including the id, complete shape, defaults and descriptions. Only ports and config can reference imports. The host validates each import against the provider's verified package, its edition and the declared version range. It refuses missing dependencies, changed digests and changed editions. A type never substitutes for a grant. A consumer cannot pass the definition on as its own.

The project lock pins each referenced type, including config, and each installed dependency manifest. Upgrade previews identify changed type ids on every affected binding. When only the provider bytes change, the new combination requires its own conformance run. Before installing the consumer, test and install the provider and run `package.test` for the consumer in the same project.

## 6. Declarative pack `bc.rules/1` (execution kind `data`)

```json
{"schema":"bc.rules/1",
 "rules":[
  {"id":"moved","when":[{"left":"$.inputs.deadlines.a_closes","op":"ne","right":"$.inputs.deadlines.b_closes"}],
   "status":"ok","outputs":{"changed_interval":{"from":"$.inputs.deadlines.a_closes","to":"$.inputs.deadlines.b_closes"}},
   "reasons":[{"code":"deadline-moved","message":"One contract now closes at a different time."}]}],
 "otherwise":{"status":"ok","outputs":{"changed_interval":null},
   "reasons":[{"code":"no-change-known","message":"No deadline difference is known at this cutoff."}]}}
```

- First matching rule wins. A rule matches when every condition in `when` holds. `otherwise` is required.
- A string starting with `$.` is a reference into the call (`$.inputs…`, `$.config…`, `$.absent…`, `$.cutoff`, `$.logical_at`, `$.effective_at`, `$.sequence`, `$.node`). `$.effective_at` is the cutoff when the call has one, otherwise `logical_at`: a pack that compares evidence times should compare with it, because team runs in `once`, `observe`, `watch` and `shadow` mode have no cutoff. `$$` at the start escapes a literal `$`. Everything else is a literal.
- Operators: `eq`, `ne`, `lt`, `le`, `gt`, `ge` (numbers numerically, strings bytewise, both sides the same JSON type, otherwise the condition is false), `present`, `absent` (no `right`), `in` (`right` is an array).
- A rule may set `"status":"incomplete"` or `"status":"review"`, and then must list at least one unknown, `{"fact","why","resolve"?}` (section 7). Missing evidence never becomes a negative answer by default.
- Bounds: 256 rules, 16 conditions per rule, 16 path segments, 8 KiB output. Evaluation is pure and deterministic. The same Rust source runs natively and in the browser Wasm crate.

## 7. Protocol 2 module frame `bc.module/2`

Transport: the existing length-prefixed child-process transport. Each frame is a 4-byte unsigned big-endian length followed by canonical UTF-8 JSON. One frame in, one frame out, nothing else on stdout. Protocol 1 (`bc.module/1`) modules keep working through the old path. The runtime, the package host and the author kit use this one frame.

Host to module:

```json
{"schema":"bc.module/2","type":"node-call","invocation_id":"inv-7f3a",
 "manifest_hash":"<package digest>","executable_hash":"<sha256 of the module part bytes>",
 "input_hash":"<sha256 of the canonical call>",
 "limits":{"input_bytes":32768,"output_bytes":8192,"state_bytes":0,"wall_ms":2000,"memory_mib":64},
 "data":{"severity":{"schema":"...","...":"read-only inert data part"}},
 "call":{"schema":"bc.node-call/1","node":"check","capability":"reading-check","capability_version":"1.0.0",
         "cutoff":null,"logical_at":"2026-10-01T14:00:00.000000Z","sequence":7,
         "config":{"limit":30},"inputs":{"reading":{"value":31,"at":"2026-10-01T13:00:00.000000Z"}},"absent":{},"prior_state":null}}
```

`data` is `{}` when the capability names no data part. The capability name and version are read from `call`. `cutoff` may be null; the one effective time is the cutoff when present, otherwise `logical_at`. `config` already holds every default (section 4).

Module to host, one of two frames, each echoing `invocation_id`, `manifest_hash` and `input_hash`:

```json
{"schema":"bc.module/2","type":"node-result","invocation_id":"inv-7f3a","manifest_hash":"<same>","input_hash":"<same>",
 "result":{"schema":"bc.node-result/1","status":"ok","outputs":{"verdict":"above"},
   "reasons":[{"code":"above-limit","message":"The reading is above the limit.","evidence":["rev-2"]}],
   "unknowns":[],"state":null,"intents":[]}}
{"schema":"bc.module/2","type":"error","invocation_id":"inv-7f3a","manifest_hash":"<same>","input_hash":"<same>",
 "code":"BAD_FRAME","path":"/input_hash","detail":"The call does not match its hash."}
```

An unknown is `{"fact":"<id or short name>","why":"<plain sentence>","resolve":"<what would settle it>"}`: `fact` and `why` required, `resolve` optional, no other keys; with a subject and a field, `fact` is `<subject>.<field>`. Status `incomplete` or `review` needs at least one unknown.

The host refuses the answer with the precise code: `BAD_FRAME` (echo fields differ, extra bytes on stdout, an unreadable or wrong-schema frame), `OUTPUT_TYPE`, `UNDECLARED_REASON`, `UNDECLARED_PORT`, `OUTPUT_LIMIT`, `TIMEOUT`, `MODULE_FAILED` (non-zero exit, an `error` frame, a panic); `INPUT_TYPE` and `CONFIG_TYPE` come before the call. It refuses when the exit status is not 0, the wall budget passes (the child is killed and discarded), a status is outside `ok|incomplete|review|refused|error`, an output port is undeclared, a required output is missing on `ok`, an output value fails its type, a reason code is undeclared, `state` is non-null for a stateless capability, or `intents` is non-empty. `package.invoke` and `package.test` show the precise code; the team runtime records the node outcome and gives host code `BAD_RESULT` with `detail.cause` set to it. The child gets an empty environment, an empty private working directory and no arguments. It is still **trusted same-user code**: it can read the user's files and open the network. That is stated on every inspection.

The kit implements the module side: `bc_kit::serve(&[("capability-name", function)])`, where the author writes one typed function `fn(&Call) -> Result<Outcome>` (see `docs/author-kit.md`).

### 7.1 WebAssembly modules

A package whose module targets `wasm32-unknown-unknown` runs inside the host process, on every system the host runs on, through the ABI `bc.capability.wasm/1` (section 12). The bytes are the module part, checked against the manifest like any other part. There is no frame, so none of its hashes: the host holds the call and the answer itself.

One call: a fresh instance, `bc_cap_input` with the size of the canonical `bc.node-call/1`, the call written to the module's memory, `bc_cap_run`, `bc_cap_len`, and the canonical `bc.node-result/1` read back. The result is checked exactly like a native one.

- A module that imports anything is refused with `MODULE_FAILED`. With no imports it has no way to reach files, the network, the clock, the environment or another program.
- `memory_mib`, `wall_ms` and `output_bytes` are enforced: `MODULE_FAILED` for memory, `TIMEOUT` and `OUTPUT_LIMIT`. An answer that is not canonical JSON is `BAD_FRAME`.
- The interpreter gives the same answer for the same bytes and the same call on every system.

## 8. Test pack `bc.cases/1`

See [all starter cases](../../kit/starter/cases.json).

Golden cases compare status, every output value exactly and the ordered reason codes, and the unknowns exactly when the case lists them. Negative cases assert a host refusal code (input validation happens before the module runs) or an exact non-`ok` status. A case call may have a null `cutoff` and may leave defaulted config fields out (they are filled before the case is checked). 1 to 64 cases, at most 256 KiB. Each case runs in a fresh child process or a fresh WebAssembly instance. Every capability should have at least one golden case with a null cutoff.

## 9. Qualification matrix `bc.qualification/1`

`package.test` runs the package's own test pack against the actual bytes on the actual host and appends one row per run:

```json
{"schema":"bc.qualification/1","claim":"<digest of key>","key":{"package":"demo-author/reading-check","version":"1.0.0",
  "manifest":"<package digest>","download":"<file sha256>","executable":"<module sha256 or null>","host_build":"<sha256 of the running host executable>",
  "core":"0.1.0-rc.5","target":"x86_64-unknown-linux-gnu","suite":"<cases sha256>","dependencies":{"sloppy-stakes/rule-reader":"<package digest>"}},
 "run":"<digest of the full run report>","status":"passed","cases":6,"failures":[],"at":"2026-12-19T03:00:00.000000Z"}
```

A claim is valid only while every key field equals the live value. Any change of package bytes, host build, target, suite or a dependency's digest makes **only the rows keyed on it** unknown. Untested combinations are reported as `unknown`, never `compatible`.

## 10. Project-local bindings and the lock

Project state holds `packages.bindings` (many named packages at once, side by side with other projects' versions) and `packages.lock` (the digest of the lock document). The lock document records exact resolution and **local references only**:

```json
{"schema":"bc.package-lock/1","project":"P","entries":[
 {"name":"reading","kind":"package","package":"demo-author/reading-check","version":"1.0.0","edition":1,
  "manifest":"<package digest>","download":"<file sha256>","source":"files/reading-check-1.0.0.bcpkg",
  "entitlement_ref":null,"authenticity":"own-code","permissions":[{"action":"read","resource":"node-inputs"}],
  "types":{"demo-author.type/reading-1":"<type digest>"},"capabilities":[{"name":"reading-check","version":"1.0.0"}],
  "dependencies":{},"withdrawn":null}]}
```

`entitlement_ref` is `{"ref":"<file name in entitlements/>","digest":"<sha256 of its bytes>"}` or null. `withdrawn` is null or `{"reason":"..."}`. No grant, signature, entitlement body, price, order or customer identity is ever written to the lock. The original `BOTCORE_LESSON_FILE` import path keeps working, and lesson files written by any Core from `0.1.0-rc.1` to the running host are read by the version-aware reader. Binding several `bc.lesson/1` files by name in one project (`kind: lesson`) is specified here but **not yet implemented** in the host; until it is, a lesson enters a project only through the original import path.

### Changes, preview and apply

```json
{"changes":[
 {"action":"install","name":"reading","source":"reading-check-1.0.0.bcpkg",
  "approve":{"permissions":[{"action":"read","resource":"node-inputs"},{"action":"propose","resource":"node-outputs"}],
             "isolation":"trusted-same-user","authenticity":"own-code"}},
 {"action":"upgrade","name":"reading","source":"reading-check-1.1.0.bcpkg","approve":{"...":"..."}},
 {"action":"remove","name":"reading"},
 {"action":"rollback","name":"reading","to":"R4"},
 {"action":"withdraw","name":"reading","reason":"Withdrawn by its publisher."},
 {"action":"restore","name":"reading"}]}
```

Install and upgrade may add `"entitlement":"<file in entitlements/>"`. Withdrawal is a change like the others: the binding, its lock entry and its history stay readable, a withdrawn binding is never called (`package.invoke` and the catalogue answer `COMPONENT_WITHDRAWN`, so the team compiler refuses new plans), and `restore` clears it. Offering a withdrawn edition to new projects is the catalogue's decision, not the host's.

`package.preview` writes nothing and returns the new lock digest, a per-binding diff (version, files, permissions added or removed, types changed and, for install and upgrade, `config`: per capability the config type and each field's `field`, `kind`, `default`, `description` and `optional`), every finding and an undo route. `package.apply` requires the project Stopped or Paused, the preview's `lock` and a plan, and commits all changes or none. Findings, each with `code`, `name`, `explanation`, `remedy` and, where feasible, `free_path`:

`INCOMPATIBLE_MAJOR`, `OWNERSHIP_CONFLICT` (a name, capability or type id already owned by a different package), `MISSING_DEPENDENCY`, `DECLARED_CONFLICT`, `PERMISSION_INSUFFICIENT`, `ISOLATION_UNAVAILABLE`, `STALE_STATE` (a bound file changed on disk, or the stored lock no longer matches the bindings), `HOST_INCOMPATIBLE`, `TARGET_UNSUPPORTED`, `NOT_QUALIFIED`, `ENTITLEMENT_REQUIRED`, `ENTITLEMENT_EXPIRED`, `ENTITLEMENT_INVALID`, `AUTHENTICITY_UNVERIFIED`, `DIGEST_MISMATCH`, `PIN_CONFLICT` (downgrade through upgrade). At call time: `BINDING_REQUIRED`, `COMPONENT_WITHDRAWN`, `STALE_STATE`, `NOT_QUALIFIED`, `ENTITLEMENT_REQUIRED` (the bound proof changed or is gone), `ENTITLEMENT_EXPIRED`; through the catalogue the two entitlement codes become `RIGHT_MISSING`.

## 11. Operations (appended to the registry under product tooling)

| Operation | Scope / retry | Args | Result |
|---|---|---|---|
| `package.inspect` | R / Q | `source:file`, `expect?:hash` | `manifest, digest, download, answers, findings, isolation` |
| `package.test` | C+T / J | `source:file, target:id` | `report, claim, status, passed, failures, row, state, job, job_state` |
| `package.preview` | C / Q | `changes:[object]` | `lock, base, diff, findings, ok, undo` |
| `package.apply` | C / P | `changes:[object], lock:hash` | `revision, lock, bindings` |
| `package.list` | R / Q | `view?:id` (reserved, ignored in v1.1) | `bindings, lock, lock_document, matrix, stale` |
| `package.invoke` | C / Q | `binding:id, capability:id, call:object` | `result, receipt` |

`package.invoke` is how an author proves an installed capability in an unchanged stock host. The team runtime reaches the same code through the package-binding catalogue (`PackageCatalogue`, an implementation of team-node-v1 §4.4 `Catalogue`): `candidates` returns each bound release with its resolved descriptor and its access facts (`free` is `rights.access == "free"`, `entitled` when the entitlement answer is `free` or `entitled`, `withdrawn` from the binding), and `invoke` runs the pinned binding exactly as `package.invoke` does.

**Why new operations and not `component.*`.** The ten baseline `component.*` operations bind `bc.component/1` components into a project's one resolved graph: a signed component that fills a slot the project template defines (a `two-events/1` review decision run through protocol 1, or an inert lesson), with permissions the template sets. `package.*` binds `bc.package/1` releases that declare their own typed capabilities and ports for a team to wire, carry a test pack that must pass on the exact host before binding, and have a separate entitlement answer. A component fills a slot the host defines; a package declares capabilities. Carrying packages through `component.add` would change what an existing request means, which API 1 forbids. The two are designed to live side by side in one project, each with its own state and lock.

## 12. The author kit

The kit is a frozen interface pack (`kit-freeze-NN`): a tiny starter, the `bc_kit` Rust library (`serve`, typed `Call` and `Outcome`, `Time`), the `bc-kit` CLI (`init`, `sample`, `build`, `check`, `conform`, `call`, `docs`, `inspect`, `keygen`, `sign`, `grant`, `publish`, `version`), the author guide `docs/author-kit.md`, this contract and a worked licensed example with state. It compiles Core's own package verifier (`src/components/pkgcore.rs`), strict parser (`src/strict.rs`) and document reader (`src/compat/decimal.rs`) by path, so the kit checks a package exactly as the host does. No author ever edits Core, the registry, discovery or checkout. Install, upgrade, remove, withdraw, restore and rollback go through the stock host's `package.*` operations.

There are no separate JSON Schema files: the Rust verifier is the one normative check, and a second validator in another language would drift from it. `bc-kit build` and `bc-kit check` run that verifier and name the first failing field.

The capability WebAssembly ABI `bc.capability.wasm/1` is exported by `bc_kit::wasm_abi!`: no imports; exports `memory`, `bc_cap_input(len) -> ptr` (null for 0 or over 1 MiB), `bc_cap_run() -> ptr`, `bc_cap_len() -> u32`, `bc_cap_info() -> ptr`; input a UTF-8 `bc.node-call/1`, output a `bc.node-result/1`.
