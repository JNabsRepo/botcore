# Local browser planning

This module compiles a free team draft with the same Rust sources as the stock host. Both builds import the same strict parser, identity validators, document canonicalizer, descriptor checks, graph compiler, fault text and preview builtin. The host continues to expose its previous Rust paths through reexports in `src/registry.rs` and `src/team/mod.rs`. The package projection comes from `src/components/pkgcore.rs`. No source files are copied or generated at build time.

This module has no imports. It has no package installer, live runner, workspace database or entitlement authority. The site embeds a read-only projection of reviewed, free package metadata. The draft cannot provide a package, download a module or grant itself a permission. Recheck against the installed stock host before relying on a plan in another home.

## Build and test

Run these commands in this repository, with Rust 1.91.1 and its `wasm32-unknown-unknown` target.

```sh
cargo test --manifest-path browser-team/Cargo.toml --locked
cargo build --manifest-path browser-team/Cargo.toml --release --target wasm32-unknown-unknown --locked
```

## Transport and limits

The ABI is `bc.team.wasm/1`. Call `bc_team_input(len)`, copy UTF-8 bytes into the returned memory location, call `bc_team_run()`, then copy the response at its returned location using `bc_team_len()`. Read memory again after calls which may grow it. No pointer survives another request. Empty or oversized input returns a null address. Input is limited to 1 MiB, output to 8 MiB and linear memory to 64 MiB in this build. Discard a trapped instance.

Requests use `schema` equal to `bc.team.web/1`. Operation `team.plan` takes a `draft`, `catalogue` array of resolved descriptors, and optional `mode` and `cutoff` as in Core. Operation `project-preview` accepts the review summary through a `bc.node-call/1`. It computes the builtin result without delivering the intent. Responses contain `ok` and either `result` or a structured `error`. The native `plan` example reads one identical request from stdin for byte comparisons. Neither example is part of the user's stock-program workflow.
