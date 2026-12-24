#!/usr/bin/env bash
# Packs a built patcher with what it needs at run time into the zip that players download:
#
#   release/package.sh target/release/nagisa nagisa-1.0.0-linux-x64.zip
set -euo pipefail

executable=$(realpath "$1")
archive=$(realpath "$2")
repo=$(realpath "$(dirname "$0")/..")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/Nagisa/translation"
install -m 755 "$executable" "$work/Nagisa/"
install -m 644 "$repo/release/README.txt" "$work/Nagisa/README.txt"
install -m 644 "$repo/docs/translating.md" "$work/Nagisa/TRANSLATING.md"
install -m 644 "$repo/translation/translation.json" "$work/Nagisa/translation/"
rm -f "$archive"
(cd "$work" && zip -qrX "$archive" Nagisa)
