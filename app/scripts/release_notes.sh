#!/usr/bin/env bash
# Markdown release notes for a tag: every commit since the previous v* tag (or since the
# first commit), oldest first, with its full message, followed by install instructions.
# Usage: app/scripts/release_notes.sh <tag>
set -euo pipefail
TAG=${1:?usage: release_notes.sh <tag>}
PREV=$(git describe --tags --abbrev=0 --match 'v*' "$TAG^" 2>/dev/null || true)
RANGE=${PREV:+$PREV..}$TAG

echo "## What's changed${PREV:+ since $PREV}"
echo
# Trailers are for git hosts, not for readers.
git log --reverse --no-merges --format='### %s%n%n%b' "$RANGE" \
  | grep -v -E '^(Co-Authored-By|Signed-off-by):' | cat -s

cat <<'NOTES'

## Install

1. Download `AmIChanged-*-universal.dmg` below. One file runs natively on both Apple silicon and Intel Macs (macOS 11 or later).
2. Open it and drag **Am I Changed** to Applications.
3. The app is ad-hoc signed, not notarized by Apple, so macOS blocks the first launch. Try to open it once, then go to **System Settings → Privacy & Security** and click **Open Anyway**.

The app is fully offline: it contains no network code, its window may load only the app's own files, and it runs in the App Sandbox. It installs nothing else and needs no Xcode tools, Homebrew or Python.

To check the download: `shasum -a 256 -c AmIChanged-*-universal.dmg.sha256` in the folder holding both files.
NOTES
