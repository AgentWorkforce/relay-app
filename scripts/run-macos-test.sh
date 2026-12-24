#!/usr/bin/env bash
# Cargo supplies the test executable followed by its arguments. Check that
# exact binary before it runs, regardless of Cargo's target directory layout.
set -euo pipefail
target=${1:?expected architecture}
shift
bash "$(dirname "$0")/check-macos-arch.sh" "$target" "${1:?test executable}"
# The macOS login default (256) is too low for parallel SQLite fixtures.
# Raise only this process's soft limit and respect a lower hard limit.
soft=$(ulimit -Sn)
hard=$(ulimit -Hn)
if [[ "$soft" =~ ^[0-9]+$ ]] && (( soft < 4096 )); then
  limit=4096
  if [[ "$hard" =~ ^[0-9]+$ ]] && (( hard < limit )); then limit=$hard; fi
  ulimit -Sn "$limit"
fi
exec "$@"
