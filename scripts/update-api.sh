#!/usr/bin/env bash
# Rebuilds api/phron.binpb (the descriptors the CLI reads its commands from) from a release of the public API.
# Usage: scripts/update-api.sh v0.106.0
# Needs git and buf. Then add any new operation to src/ops.rs: the tests name every one that has no command. A release that
# says each operation's tier (operation_tier) makes src/unmarked.rs dead: delete it, as its test asks.
set -euo pipefail

tag="${1:?usage: scripts/update-api.sh <phron-net/api tag>}"
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

git clone --quiet --depth 1 --branch "$tag" https://github.com/phron-net/api "$work/api"
(cd "$work/api" && buf build -o "$root/api/phron.binpb")
printf '%s\n' "$tag" > "$root/api/VERSION"
