# Build Bot Core from source

The repository includes ready-made programs. To build your own, install Rust 1.91.1 from https://rustup.rs. You’ll need an internet connection to build it initially.

```console
rustup toolchain install 1.91.1
cargo +1.91.1 build --locked --release --bin botcore
./target/release/botcore --version
```

Check which source you used. The build ID from `./botcore --version` names the source commit. Your copy works the same way, but the checksum also depends on the compiler and system, so it can differ.

**Build the separate reader.** The source is `host/src/bin/read-page.rs`. These commands build `read-page` and put it beside `botcore`.

```console
cargo +1.91.1 build --manifest-path host/Cargo.toml --locked --release --bin read-page
cp host/target/release/read-page .
```

Run the tests offline with made-up data.

```console
cargo +1.91.1 test --locked
```
