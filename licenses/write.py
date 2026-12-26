#!/usr/bin/env python3
"""Write the notices for the code inside the programs: python3 licenses/write.py <zig folder>

Run it from the repository after a change to Cargo.lock, the Rust version or the
Zig that links the programs. It reads each crate's own licence file from Cargo's
download folder, Rust's notices from the toolchain and the two runtime notices
from Zig. A crate whose licence it hasn't met stops it.
"""
import json
import pathlib
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).parent
RUST = "1.91.1"
TARGETS = {
    "Cargo.toml": ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu", "aarch64-apple-darwin", "x86_64-apple-darwin"],
    "host/Cargo.toml": ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-gnu", "aarch64-apple-darwin", "x86_64-apple-darwin"],
    "browser-bot/Cargo.toml": ["wasm32-unknown-unknown"],
}
# The licence we take each crate under, by what its own Cargo.toml offers.
TAKES = {
    "MIT OR Apache-2.0": "MIT",
    "Apache-2.0 OR MIT": "MIT",
    "MIT/Apache-2.0": "MIT",
    "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT": "MIT",
    "Unlicense OR MIT": "MIT",
    "MIT": "MIT",
    "BSD-3-Clause": "BSD-3-Clause",
    "Apache-2.0 OR BSL-1.0": "BSL-1.0",
}
FILES = {
    "MIT": ["LICENSE-MIT", "LICENSE-MIT.txt", "LICENSE", "LICENSE.txt"],
    "BSD-3-Clause": ["LICENSE"],
    "BSL-1.0": ["LICENSE-BOOST"],
}


def cargo(*args):
    return subprocess.run(["cargo", f"+{RUST}", *args], check=True, capture_output=True, text=True).stdout


def crates():
    """Each crate a shipped program is built from, with its folder and licence."""
    found = {}
    for manifest, targets in TARGETS.items():
        used = set()
        for target in targets:
            tree = cargo("tree", "--manifest-path", manifest, "--locked", "-e", "normal", "--target", target, "--prefix", "none", "-f", "{p}")
            used |= {tuple(x.split()[:2]) for x in tree.splitlines() if x and "(/" not in x}
        about = json.loads(cargo("metadata", "--manifest-path", manifest, "--locked", "--format-version", "1"))
        for p in about["packages"]:
            if (p["name"], "v" + p["version"]) in used:
                found[p["name"], p["version"]] = (pathlib.Path(p["manifest_path"]).parent, p["license"], p["repository"])
    return found


def main(zig):
    zig, texts = pathlib.Path(zig), {}
    for (name, version), (folder, offered, home) in sorted(crates().items()):
        takes = TAKES[offered]
        # Two projects leave the text out of their crates. Ours came from their own repositories.
        ours = HERE / "upstream" / f"{name.split('_')[0]}.txt"
        text = next(f for f in [*(folder / f for f in FILES[takes]), ours] if f.exists()).read_text().strip()
        texts.setdefault((takes, text), []).append(f"{name} {version} · {home}")
    rust = subprocess.run(["rustc", f"+{RUST}", "--print", "sysroot"], check=True, capture_output=True, text=True).stdout.strip()
    shutil.copyfile(f"{rust}/share/doc/rust/COPYRIGHT-library.html", HERE / "RUST-LIBRARY.html")
    for label, file in (
        ("In the Windows programs: the mingw-w64 runtime", "lib/libc/mingw/COPYING"),
        ("In the programs: LLVM's libunwind and compiler-rt", "lib/libunwind/LICENSE.TXT"),
        ("In the programs: parts of Zig's compiler-rt", "LICENSE"),
    ):
        texts["", (zig / file).read_text().strip()] = [label]
    bar = "-" * 72
    parts = [
        "Notices for the code inside botcore, read-page and bot-core.html",
        "Bot Core itself is under the Apache License 2.0. See LICENSE in the folder above.\n"
        f"Rust {RUST}'s standard library is in every program. Its notices are in RUST-LIBRARY.html.",
    ]
    for (_, text), names in texts.items():
        parts.append(f"{bar}\n" + "\n".join(names) + f"\n{bar}\n\n{text}")
    (HERE / "NOTICES.txt").write_text("\n\n".join(parts) + "\n")
    print(sum(len(n) for n in texts.values()), "parts,", len(texts), "texts")


if __name__ == "__main__":
    main(*sys.argv[1:])
