#!/usr/bin/env bash
# Linux CI dependency acquisition only; never wrap compilation in this timeout.
# Cargo remains responsible for locked revisions and registry checksums. Reuse
# its checked cache without contacting remotes when the whole target is present.
# GNU timeout bounds git, HTTP, and cache-lock waits, including child processes.
# Budget: 30s cache probe + three 300s attempts, up to 10s TERM grace each,
# and 5s/10s backoffs. No cache deletion, source overrides, or TLS changes.
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "Usage: bash scripts/fetch-cargo-deps.sh MANIFEST TARGET" >&2
  exit 2
fi
manifest=$1
target=$2
[ -f "$(dirname "$manifest")/Cargo.lock" ] || {
  echo "Cargo fetch requires an existing Cargo.lock." >&2
  exit 2
}
for tool in cargo timeout tee; do
  command -v "$tool" >/dev/null || { echo "Cargo fetch requires $tool." >&2; exit 2; }
done

log=$(mktemp)
trap 'rm -f "$log"' EXIT
started=$SECONDS
fetch=(cargo fetch --manifest-path "$manifest" --target "$target" --locked --color never)

run_fetch() {
  local budget=$1
  shift
  local statuses
  # Keep Cargo diagnostics live in Actions, and retain this attempt for the
  # conservative retry classifier. Do not let tee hide a failed Cargo command.
  set +e
  timeout --kill-after=10s "${budget}s" "$@" 2>&1 | tee "$log"
  statuses=("${PIPESTATUS[@]}")
  set -e
  status=${statuses[0]}
  if [ "${statuses[1]}" -ne 0 ]; then
    echo "Could not record Cargo fetch diagnostics; refusing to continue." >&2
    exit "${statuses[1]}"
  fi
}

echo "Cargo fetch: checking locked cache offline (30s limit)."
run_fetch 30 "${fetch[@]}" --offline
if [ "$status" -eq 0 ]; then
  echo "Cargo fetch: locked cache ready in $((SECONDS - started))s."
  exit 0
fi
# Only a normal Cargo error can mean a cache miss. A stuck cache lock or killed
# process is not evidence that contacting the network will help.
if [ "$status" -ne 101 ]; then
  echo "Cargo fetch: offline cache check failed (exit $status); stopping." >&2
  exit "$status"
fi

for attempt in 1 2 3; do
  attempt_started=$SECONDS
  echo "Cargo fetch: online attempt $attempt/3 (300s limit)."
  run_fetch 300 env CARGO_NET_OFFLINE=false CARGO_NET_RETRY=2 CARGO_HTTP_TIMEOUT=30 "${fetch[@]}"
  echo "Cargo fetch: attempt $attempt finished in $((SECONDS - attempt_started))s (exit $status)."
  if [ "$status" -eq 0 ]; then
    echo "Cargo fetch: locked dependencies ready in $((SECONDS - started))s."
    exit 0
  fi
  # Cargo's generic 'network failure' advice also accompanies permanent errors.
  # Retry only explicit transient diagnostics or an expired outer deadline.
  # A permanent error takes precedence over any earlier transient warning.
  # 'revision not found' may wrap a transport failure for a valid pin; on its
  # own it is an unknown/permanent error, not a reason to retry.
  if grep -Eiq 'checksum|certificate|SSL peer|authentication|unauthorized|forbidden|failed to parse|failed to select|cannot update.*lock file|lock file.*needs to be updated|lockfile.*needs to be updated' "$log"; then
    retry=false
  elif [ "$status" -eq 124 ] || [ "$status" -eq 137 ]; then
    retry=true
  elif [ "$status" -eq 101 ] && grep -Eiq 'timed out|timeout was reached|connection reset|connection refused|connection closed|could not resolve|failed to resolve host|temporary failure in name resolution|\[(5|6|7|18|28|35|52|55|56)\]|(HTTP|response|status|returned error).*([^0-9]|^)(408|429|500|502|503|504)([^0-9]|$)' "$log"; then
    retry=true
  else
    retry=false
  fi
  if [ "$retry" = false ] || [ "$attempt" -eq 3 ]; then
    echo "Cargo fetch: failed after $((SECONDS - started))s; build must not start." >&2
    exit "$status"
  fi
  delay=$((attempt * 5))
  echo "Cargo fetch: transient failure; retrying in ${delay}s."
  sleep "$delay"
done
