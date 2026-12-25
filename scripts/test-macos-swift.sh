#!/usr/bin/env bash
# SwiftPM can build an Intel bundle and still launch an ARM test process.
# Run the XCTest executable itself as x86_64 on translated lanes.
set -euo pipefail
package=${1:?package path}
target=${2:?Swift architecture}
filter=${3:-}
if [ "$target" != x86_64 ] || [ "$(uname -m)" = x86_64 ]; then
  if [ -n "$filter" ]; then
    exec swift test --package-path "$package" --arch "$target" --filter "$filter"
  fi
  exec swift test --package-path "$package" --arch "$target"
fi

# The two packages currently use XCTest exclusively. A Swift Testing suite
# needs a compatible Swift Testing host as well, so never silently omit it.
if grep -RE --include='*.swift' 'import[[:space:]]+Testing|@(Test|Suite)([^[:alnum:]_]|$)' "$package/Tests"; then
  echo "::error::Translated CI needs a Swift Testing host for this package" >&2
  exit 1
fi
flags=(--package-path "$package" --arch "$target")
swift build "${flags[@]}" --build-tests
bin="$(swift build "${flags[@]}" --show-bin-path | tail -n 1)"
bundles=("$bin"/*.xctest)
if [ "${#bundles[@]}" -ne 1 ] || [ ! -d "${bundles[0]}" ]; then
  echo "::error::Expected one XCTest bundle in $bin" >&2
  exit 1
fi
bash scripts/check-macos-arch.sh x64 "${bundles[0]}"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
if [ -n "$filter" ]; then
  set -- -XCTest "RelayDesktopTests.$filter"
else
  set --
fi
arch -x86_64 "$(xcrun -f xctest)" "$@" "${bundles[0]}" 2>&1 | tee "$log"
grep -Eq 'Executed [1-9][0-9]* tests?' "$log" || {
  echo "::error::No Intel XCTest executions recorded" >&2
  exit 1
}
