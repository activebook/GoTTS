#!/usr/bin/env bash
# Bump the single version source (src-tauri/Cargo.toml) and its mirror (package.json).
# tauri.conf.json deliberately has no "version" field (ADR-020).
#
#   scripts/bump-version.sh 2.0.1
set -euo pipefail

NEW="${1:?usage: bump-version.sh X.Y.Z}"
[[ "$NEW" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || {
  echo "bad semver: $NEW (pre-release suffixes are not supported)" >&2
  exit 1
}

cd "$(dirname "$0")/.."

# Only the [package] version of src-tauri/Cargo.toml — never a dependency version.
python3 - "$NEW" <<'PY'
import re
import sys
from pathlib import Path

new = sys.argv[1]
cargo = Path("src-tauri/Cargo.toml")
text = cargo.read_text()
pattern = re.compile(r'(^\[package\][\s\S]*?^version\s*=\s*")([^"]+)(")', re.M)
if not pattern.search(text):
    raise SystemExit("could not find [package] version in src-tauri/Cargo.toml")
cargo.write_text(pattern.sub(lambda m: m.group(1) + new + m.group(3), text, count=1))

pkg = Path("package.json")
text = pkg.read_text()
pattern = re.compile(r'("version"\s*:\s*")([^"]+)(")')
if not pattern.search(text):
    raise SystemExit('could not find "version" in package.json')
pkg.write_text(pattern.sub(lambda m: m.group(1) + new + m.group(3), text, count=1))
PY

echo "bumped to $NEW — commit as: chore(release): $NEW"
echo "Cargo.lock updates on the next build; commit it with the bump."
