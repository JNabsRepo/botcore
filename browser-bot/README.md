# Build and check the browser page

`bot-core.html` is Bot Core for a web browser, in one file. It needs Rust
1.91.1 with the `wasm32-unknown-unknown` target, and the check needs Node. Run
these in the folder above this one.

```console
rustup target add wasm32-unknown-unknown --toolchain 1.91.1
RUSTUP_TOOLCHAIN=1.91.1 ./browser-bot/check.sh bot-core.html
```

It builds the page and checks that the code inside it answers 7,003 requests
with the same bytes as a native build. Run it before every release, together
with the whole test suite, which checks those files against the program. The
website's copy must have the SHA-256 it prints.
