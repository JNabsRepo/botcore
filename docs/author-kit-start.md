# Bot Core author kit 02

This private kit runs offline. Use Linux x86-64 with glibc, Rust 1.91.1 and a system linker. Start in the extracted directory. The included vendor directory supplies the locked Rust dependencies. The stock Bot Core executable is a separate input for the three installation walkthroughs.

```bash
sha256sum --quiet -c SHA256SUMS
export BC_VENDOR_DIR="$PWD/vendor"
export CARGO_HOME="$PWD/.author-cargo"
export CARGO_TARGET_DIR="$PWD/.build"
export CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=1
mkdir -p "$CARGO_HOME"
printf '[source.crates-io]\nreplace-with="offline"\n[source.offline]\ndirectory="%s"\n' "$BC_VENDOR_DIR" > "$CARGO_HOME/config.toml"
cargo build --manifest-path kit/Cargo.toml --frozen
export PATH="$CARGO_TARGET_DIR/debug:$PATH"
bc-kit version
cargo test --manifest-path kit/Cargo.toml --frozen --lib --bins
```

If the stock program is on your PATH, set `BC_HOST` to its absolute path. You can also export the absolute path supplied with the host.

```bash
export BC_HOST="$(command -v botcore)"
test -x "$BC_HOST" && cargo test --manifest-path kit/Cargo.toml --frozen --test walkthrough -- --test-threads=1
```

The [guide](docs/author-kit.md) covers the typed Rust starter, an inert alternative (`init --data`), dependency imports, local signatures, simulated entitlements, conformance and installation. With the environment above, continue from the walkthrough section. The [contract](docs/contracts/package-v1.md) and [worked example](examples/packages/quorum-keeper/package.json) show the fields.

Keep the kit in place while using it. To relocate a source package, update the path to the kit in its Cargo.toml. For a private release, keep the built package, its canonical manifest, the conformance result and the row returned by `bc-kit publish`. The manifest digest identifies the release. The local publishing row is a delivery record and carries no entitlement. The Catalogue has its own intake and review step. Keys stay outside all deliverables. Native modules run as the current user. Review the code before you run it.
