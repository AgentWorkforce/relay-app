#!/usr/bin/env bash
# ensure-macos-runtime.sh -- make sure this Mac can run binaries built for an
# architecture, and say how.
#
#   scripts/ensure-macos-runtime.sh arm64|x64
#
# The x64 lanes build on Apple silicon and run their tests under Rosetta 2.
# Native hardware needs nothing. On Apple silicon an x64 target needs Rosetta:
# when it is missing and CI is set, it is installed if sudo needs no
# password (a disposable CI guest); otherwise the script fails and says how.
# An Intel Mac cannot run arm64 binaries at all.
set -euo pipefail

die() { printf 'ensure-macos-runtime: %s\n' "$*" >&2; exit 1; }

[ $# -eq 1 ] || die "usage: ensure-macos-runtime.sh arm64|x64"
case "$1" in
  arm64|x64) ;;
  *) die "unsupported architecture: $1 (arm64 or x64)" ;;
esac
[ "$(uname -s)" = Darwin ] || die "this script only runs on macOS"

# uname -m reports x86_64 inside a translated shell; the hardware is what
# decides which binaries can run.
if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then
  hardware=arm64
else
  hardware=x64
fi

if [ "$1" = "$hardware" ]; then
  printf 'ensure-macos-runtime: %s binaries run natively on this %s Mac\n' "$1" "$hardware"
  exit 0
fi
[ "$1" = x64 ] || die "an Intel Mac cannot run arm64 binaries"

rosetta() { arch -x86_64 /usr/bin/true >/dev/null 2>&1; }

if rosetta; then
  printf 'ensure-macos-runtime: Rosetta 2 is installed; x64 binaries run translated on Apple silicon\n'
  exit 0
fi
if [ "${CI:-}" != true ] || ! sudo -n true >/dev/null 2>&1; then
  die "x64 binaries need Rosetta 2 on Apple silicon; install it with: sudo softwareupdate --install-rosetta --agree-to-license"
fi
printf 'ensure-macos-runtime: Rosetta 2 is not installed; installing it\n'
sudo -n /usr/sbin/softwareupdate --install-rosetta --agree-to-license
rosetta || die "Rosetta 2 was installed but x64 binaries still do not run"
printf 'ensure-macos-runtime: Rosetta 2 installed; x64 binaries run translated on Apple silicon\n'
