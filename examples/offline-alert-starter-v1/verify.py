"""Offline file checks and strict expected/actual comparison. MIT."""
import hashlib
import json
from pathlib import Path
import argparse

HERE = Path(__file__).resolve().parent


def verify_files():
    manifest = json.loads((HERE / "manifest.json").read_text(encoding="utf-8"))
    if manifest["basis"] != "synthetic":
        raise SystemExit("Unknown source. Use the original download.")
    for name, expected in manifest["sha256"].items():
        if Path(name).name != name:
            raise SystemExit("Invalid filename")
        if hashlib.sha256((HERE / name).read_bytes()).hexdigest() != expected:
            raise SystemExit("Changed file: " + name)
    return manifest


def check(run):
    parser = argparse.ArgumentParser()
    parser.add_argument("--actual", type=Path, help="JSON array from your implementation")
    parser.add_argument("--show", action="store_true", help="Print the reference output as JSON")
    args = parser.parse_args()
    manifest = verify_files()
    inputs = json.loads((HERE / "input.json").read_text(encoding="utf-8"))
    expected = json.loads((HERE / "expected.json").read_text(encoding="utf-8"))
    actual = json.loads(args.actual.read_text(encoding="utf-8")) if args.actual else run(inputs)
    if not isinstance(actual, list) or len(actual) != len(expected):
        raise SystemExit("Expected an array with " + str(len(expected)) + " results.")
    if args.show:
        print(json.dumps(actual, indent=2))
    failures = 0
    for i, (want, got) in enumerate(zip(expected, actual), 1):
        ok = json.dumps(want, sort_keys=True) == json.dumps(got, sort_keys=True)
        failures += int(not ok)
        if not args.show:
            print(i, "PASS" if ok else "FAIL", "expected", json.dumps(want), "got", json.dumps(got))
    if failures:
        raise SystemExit(str(failures) + " mismatches")
    if not args.show:
        print(manifest["name"], len(expected), "checks passed. Synthetic, offline only.")


if __name__ == "__main__":
    print(verify_files()["name"], "file digests match")
