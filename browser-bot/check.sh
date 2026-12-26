#!/bin/sh
# A release check: ./browser-bot/check.sh OUT.html
# Builds the page, then checks that the WebAssembly inside it and a native
# build of the same files answer 7,003 requests with the same bytes. Needs
# Node and what build.sh needs. tests/browser_bot.rs checks the same files
# against the program itself, so run both.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
out=${1:?name the page to write}
"$here/build.sh" "$out"
target=${CARGO_TARGET_DIR:-$here/target}
CARGO_TARGET_DIR=$target cargo build --quiet --locked --release \
  --manifest-path "$here/Cargo.toml" --example answer
node "$here/compare.mjs" "$out" "$target/release/examples/answer"
sha256sum "$out"
