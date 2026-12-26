# Write a review decision in Rust

An author supplies a pure interpretation over two fictional rule revisions and a reviewed set of comparison links. Core verifies, runs and records one signed stateless decision at a time. Only Core writes effects. An optional local digest refers to the same decision as the review. No destination, secret, clock, persistent store or tools are provided.

Use Linux x86-64 GNU, stable Rust 1.91.1 edition 2024, and the reviewed serde_json 1.0.145. Work in a fresh private directory. This is local synthetic testing only. **Trusted same-user** code can access that user's files. Neither a hard memory limit nor network isolation is enforced. Review source, dependencies, target, built bytes, rights and expected results before granting permission, including for tests. Refuse unknown code or a policy needing stronger isolation. No network, filesystem, child processes, trading, recommendations or publishing belong in a module.

## Choose the right project

Use edition `1.1` of `author.kit` with the free kit feature, a fresh local file alias and the normal plan. Example arguments are `{"edition":"1.1","dest":"review-clock"}`. The result binds every exported file by SHA-256 in the directory digest. Check that digest against the ordered JSON object of filename to lowercase hash. The five-file edition 1 remains available to legacy callers. Request 1.1 for the full workspace described below.

| Project | Slot and permissions | Output |
|---|---|---|
| two-events/1 | The owner submits fictional paired rules to monitor. The reviewed child can read the eligible dossier and propose one review. | Core records the decision, opens a local review on REVIEW and may bind a second local digest. |
| watch/1 | Only a private observation inbox and a built-in integer comparison are supported. | The host rejects a paired-rule monitor before activation. Use a separate two-events project for this kit. |

The protocol is bc.module/1. Each invocation receives its fixed UTC cutoff. The host filters revisions for that cutoff and owns the output slots. The module cannot select a delivery address. See catalog.json for the schema hashes' exact input objects and hard protocol ceilings. The 64 MiB child budget is a measurement target. A signed package must also pass independent owner approval and the host's component.test. Approval binds a particular host, package and project.

## Try the public notice example offline

Under the supplied rule, a replacement posted before the previous notice reached the desk merits REVIEW. Matching times count as in order. If the publication time is absent the example waits. This detects crossed notices. It cannot detect a change in a resolution deadline because this profile has no deadline field. The terms hash cannot reconstruct one.

Start in the extracted 1.1 kit on Linux GNU x86-64. Supply Rust 1.91.1, Cargo, the normal platform linker and the reviewed vendor directory from this private offline distribution. Copy that directory into the fresh kit as `vendor` if the export came from the API. Verify its enclosing manifest first. The full Cargo.lock digest for the author workspace is `b7fc16b39367e35c106875c7973595661569bbd8d6fd626084578780b9c3a8d5`. Cargo verifies the locked dependencies offline. A bare folder without the dependency pack cannot build offline. Use an empty target, no inherited Cargo overrides and a fresh private test folder. The build commands below assume a working directory without a single quote. Set the absolute reviewed paths through Cargo configuration if needed.

```console
rustc --version --verbose
sha256sum Cargo.lock
cargo --config offline.toml --config "source.reviewed.directory='$PWD/vendor'" --config "build.rustflags=['--remap-path-prefix=$PWD=/kit']" build --frozen --bins --target-dir target
cargo --config offline.toml --config "source.reviewed.directory='$PWD/vendor'" --config "build.rustflags=['--remap-path-prefix=$PWD=/kit']" test --frozen --bin node --target-dir target
sha256sum target/debug/node target/debug/conform target/debug/pack
```

Review the exact source and dependency closure, selected platform, child executable and outputs. The Rust module is main.rs and author.rs. It uses serde_json. The conformance tool also uses sha2 with force-soft. The test signer uses those libraries and ed25519-dalek. No build step invokes a service. Confirm imports and local test rights for your own changes. Compare the executable with a rebuild under a second directory. All external programs in the example are the declared developer tools, the Rust host utilities and the approved module. Never grant execution based solely on a self-reported hash.

After reviewing the bytes, supply the lowercase node hash as REVIEWED_SHA256. Run these commands in the kit directory with the actual value. The conformance runner invokes a fresh child twice per public case, prints bound frames and compares them with cases.json. Its digest for the rehearsal binds the profile, catalog and executable. Core separately tests the final signed manifest.

```console
target/debug/conform --trusted-same-user ./target/debug/node REVIEWED_SHA256
mkdir stage
cp main.rs author.rs profile.json cases.json target/debug/node stage/
cp Cargo.lock stage/dependencies
rustc --version --verbose >stage/toolchain
printf '%s\n' 'Rust 1.91.1 cargo build --frozen --bins, default features, reviewed vendored lock, remap current directory to /kit, Linux GNU x86-64' >stage/build
printf '%s\n' 'Private fictional local review only. No redistribution.' >stage/terms
target/debug/pack stage signed-notices notice-v1
```

For a separate 1.1.0 rehearsal, change profile.json version, add `pending-approval` to reasons and repeat the build and tests with `--features eligibility`. Record that flag in the build record. Use new staging and output directories and a new alias. A replacement posted after receipt but before eligibility now needs review. Use independent held-out examples in addition to the published fixture cases.

## Independent author deliverables

Write your own main.rs beside the supplied author.rs. Call `author::serve_named("your-capability", decide)` from main. The pure function `fn decide(d: &serde_json::Value) -> serde_json::Value` takes the dossier below. Include unit tests for your interpretation. Supply your own profile.json and cases.json for each release. No host changes, new permissions or credentials are needed. Keep the same publisher, id and capability when upgrading. Use distinct version strings and aliases. Releases can share a main.rs and use a documented Rust cfg. Deliver build instructions and local rights limits. The example source-change predicate in the last section applies only to that legacy capability.

A profile.json looks like this. Choose your own values. The optional limits object may lower input_bytes, output_bytes or wall_ms within the catalog ceilings. Other limits stay fixed.

```json
{
  "publisher":"local-lab","id":"notices","version":"3.2.1",
  "name":"Fictional notices","purpose":"Review fictional notice changes.",
  "capability":"notice-review","capability_version":"1.0.0",
  "reasons":["needs-check","unchanged","missing"],
  "limits":{"wall_ms":1500}
}
```

Use lower-case ASCII letters, digits, hyphens and periods in tokens with alphanumeric ends, no double periods, at most 96 bytes. Use stable major.minor.patch versions without leading zeros. The capability source-change and publisher host are reserved. Declare 1–32 unique reasons. Keep name and purpose short, plain and free of contact details.

Each cases.json is an array of 1–12 independently reviewable objects. Each object has exactly id, cutoff, input and expected. Use a distinct token id. The input is a complete dossier. The expected value is the full eight-field proposal, written independently of a run. Include both a review and a control when applicable. Keep the suite below 64 KiB. Use real lowercase 64-hex synthetic terms hashes and UTC timestamps with six fractional digits. Never embed answers in executable code. The fixture clock is cutoff. Core runs each case on two fresh processes and compares complete semantic results. Cases and answers remain outside the request. A minimal shape example follows.

```json
[{"id":"missing-pair","cutoff":"2026-01-01T00:06:00.000000Z",
  "input":{"contract_id":"C1","baseline":null,"current":null,"comparisons":[]},
  "expected":{"status":"WAIT","reason":"missing","comparison_ids":[],"evidence_ids":[],
    "previous_source":null,"observed_source":null,"baseline_revision":null,"current_revision":null}}]
```

## Decision contract

Input has contract_id, baseline, current, comparisons. Missing revisions are null. Available revisions have revision_id, contract_id, source_id (canonical or null), status (complete, ambiguous, stale, withdrawn), received_at, eligible_at, terms_hash, evidence_id and mapping_revision. They may have published_at. Baseline may have approval_id. Ambiguous revisions may have boolean alias_conflict or competing_evidence. Comparisons carry contract_id, comparison_id and mapping_revision. The owner supplies synthetic scope. Core checks that links match this contract, IDs are unique, and publication precedes or equals receipt, then eligibility, then cutoff. Use ASCII identifiers, 1–96 bytes, alphanumeric ends with internal underscores, hyphens and periods permitted.

Return exactly eight fields including nulls. Use all input revision evidence_id values, sorted and unique, as evidence_ids. For ambiguous tips the synthetic revision's evidence_id binds the competing evidence retained in the dossier. Copy previous_source, observed_source, baseline_revision and current_revision from the corresponding source_id and revision_id, null if missing. For REVIEW include all scoped comparison_id values in comparison_ids, sorted and unique. For STABLE or WAIT include an empty comparison_ids. Include status and a reason token declared by the profile. REVIEW requests local human attention. WAIT abstains. STABLE means this module found no change under its own rule. No result declares equivalence or lifts a suspension. Only the original source-change monitor can request source adoption.

## Build, package and test locally

The stage directory contains main.rs, author.rs, profile.json, cases.json, node and four nonempty text files. Save the exact dependency lock as dependencies, rustc --version --verbose as toolchain, the actual build command and review scope as build, and local synthetic use restrictions as terms. Review this Rust-only closure first. Run the pack command once per release with a new output directory and unique local alias. It signs under a one-time in-memory test key and writes signed-notices/notice-v1 plus signed-notices/issuer.json. The printed digests bind the manifest, executable and issuer. This local attestation neither establishes safety nor grants authority.

After independent review, copy signed-notices/notice-v1 to HOME/files/notice-v1 and pin the exact reviewed signed-notices/issuer.json separately at HOME/trust/notice-v1 in a fresh practice home. For the next step use a separately authorised owner decision. Write HOME/approvals/MANIFEST_HASH with precisely the approved project identifier, publisher, manifest_hash, artifact SHA-256, target, permissions copied from the manifest, isolation "trusted-same-user", acknowledges_disk_access true, revoked false, rights "local-review" and expires no later than the issuer expiry. Numeric digest placeholders below are illustrative. Replace them before use.

```json
{"project":"P","publisher":"tideline-lab","manifest_hash":"MANIFEST_HASH","artifact":"ARTIFACT_HASH",
 "target":"x86_64-unknown-linux-gnu","permissions":[{"action":"read","resource":"paired-dossier"},{"action":"propose","resource":"local-review"}],
 "isolation":"trusted-same-user","acknowledges_disk_access":true,"revoked":false,"rights":"local-review","expires":"EXPIRY"}
```

Use component.inspect, component.verify and component.test with suite paired-review-v1 and target x86_64-unknown-linux-gnu. Verify the per-case hashes through record.get. Resolve a draft with component set to the alias and digest_sink true or false. While stopped, plan and commit component.add for slot monitor with component and the resolved lock. While running, use input.submit with source rules, unique delivery and record containing schema bc.paired-rules/1, cutoff and the four dossier fields. An array named history with explicit supersedes links can replace current. Use a new revision ID and evidence ID for a correction. A later cutoff never alters an earlier record. Verify both sinks using review.list (kind component-review) and record.get on the digest and decision. Repeating an identical delivery creates no further effects.

Use component.pin to freeze the version. Test a new package, resolve with replace_pin set to the previous manifest digest, pause or stop, snapshot, plan and commit component.upgrade. For component.rollback select a prior component revision and a fresh snapshot. A rollback rechecks authority and retains earlier receipts. Removing a trust pin or approval withholds further use. No transfer copies authority. No state migration, hard isolation or remote transport is advertised.

## Wire and legacy source monitor

One canonical UTF-8 JSON frame in and one out. Prefix each with a four-byte unsigned big-endian length. Maximum 32768 input, 8192 output. No additional stdout. The startup-inclusive deadline is at most 2000 ms. Use less than 64 MiB. See catalog.json and author.rs. The host binds manifest_hash, capability, capability_version, logical_at, cutoff, sequence, config, inputs and prior_state in input_hash. Attempts vary invocation_id only. Conformance hashes bind [cutoff,input] and the complete expected object separately. Signatures cover canonical JSON with no signature field, using Ed25519. The host's ephemeral test attestation binds the report digest and conveys no publisher endorsement.

The legacy source-change example uses author::serve(decide) and suite source-watch-v1. Its fixtures.json uses a compact example format. Apply the first matching row only for that example.

| Condition | status | reason |
|---|---|---|
| Baseline absent, not complete, or no approval_id | REVIEW | baseline-needed |
| Current absent or stale | WAIT | source-unavailable |
| Current withdrawn | REVIEW | source-withdrawn |
| Either canonical identity missing, or current ambiguous | REVIEW | source-ambiguous |
| Same canonical identities | STABLE | source-same |
| Otherwise | REVIEW | source-changed |

Version 1.1.0 adds one rule immediately before the ambiguous check. For a current ambiguous revision carrying alias_conflict=true, return REVIEW with reason alias-ambiguous. Version 1.0.0 still returns source-ambiguous for that input. No rule declares payoff equivalence. A prior assessment stays unchanged until an owner adopts a replacement with mapping evidence.
