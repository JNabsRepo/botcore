#!/bin/sh
# Builds the one-file page: ./browser-bot/build.sh OUT.html
# Needs Rust 1.91.1 with the wasm32-unknown-unknown target.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=${1:?name the page to write}
target=${CARGO_TARGET_DIR:-$here/target}
# The same commit gives the same page in any folder on any account.
cargo_home=${CARGO_HOME:-$HOME/.cargo}
RUSTFLAGS="-C link-arg=--max-memory=67108864 --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$here=/browser-bot" CARGO_TARGET_DIR=$target cargo build --quiet --locked --release \
  --manifest-path "$here/Cargo.toml" --target wasm32-unknown-unknown
wasm=$target/wasm32-unknown-unknown/release/bc_bot.wasm
# The address of the download is the one in front-page/address.txt.
page=$target/page.html
sed "s|{{address}}|$(cat "$here/../front-page/address.txt")|g" "$here/page.html" > "$page"
{
  sed -n '1,/{{WASM}}/{/{{WASM}}/!p;}' "$page"
  sed -n 's/{{WASM}}.*//p' "$page" | tr -d '\n'
  base64 -w0 "$wasm"
  sed -n 's/.*{{WASM}}//p' "$page"
  sed '1,/{{WASM}}/d' "$page"
} > "$out"
