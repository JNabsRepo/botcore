# {{id}}

Started from the Bot Core author kit. Your capability is the function in `src/main.rs`.

1. Change the function, then the types, ports and reasons in `package.json` to match.
2. Add cases to `cases.json`: golden cases say what the answer must be, negative cases say what the host must refuse.
3. `cargo test` runs your own Rust tests.
4. `bc-kit build .` compiles and writes `dist/{{id}}-<version>.bcpkg`.
5. `bc-kit conform dist/{{id}}-<version>.bcpkg` runs every case through the built module, as the host will.
6. `bc-kit docs dist/{{id}}-<version>.bcpkg` writes the reference page.

The full guide is `docs/author-kit.md` in the kit.
