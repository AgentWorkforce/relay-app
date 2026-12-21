#!/usr/bin/env bash
# The installer harnesses create separate disposable homes. Overlap their
# service timeouts with the release tooling tests without adding CI jobs.
set -euo pipefail
cd "$(dirname "$0")/.."

logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT

(
  python3 scripts/test_release_notes.py
  python3 scripts/test_release_version.py
  python3 scripts/test_release_workflow.py
  python3 scripts/test_release_ci_evidence.py
  python3 scripts/test_check_telemetry_key.py
  python3 scripts/test_release_candidate.py
  python3 scripts/test_release_workflow_cloud.py
  python3 scripts/test_desktop_feed_publish.py
  python3 scripts/test_desktop_feed_checks.py
  python3 scripts/test_package_windows.py
  python3 scripts/test_build_windows.py
) >"$logs/tooling" 2>&1 &
tooling=$!
bash scripts/test-linux-install.sh >"$logs/linux" 2>&1 &
linux=$!
bash scripts/test-macos-install.sh >"$logs/macos" 2>&1 &
macos=$!

# Wait for all three even on failure and keep their diagnostics together.
result=0
report() {
  local name=$1 pid=$2
  if ! wait "$pid"; then
    echo "::error::$name packaging tests failed"
    result=1
  fi
  echo "::group::$name packaging tests"
  cat "$logs/$name"
  echo "::endgroup::"
}
report tooling "$tooling"
report linux "$linux"
report macos "$macos"
exit "$result"
