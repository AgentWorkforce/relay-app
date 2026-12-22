#!/usr/bin/env bash
# check-macos-arch.sh -- assert that every Mach-O file under the given paths is
# built for exactly one architecture.
#
#   scripts/check-macos-arch.sh arm64|x64 PATH...
#
# A PATH may be a file or a directory (an app bundle, a build directory). The
# x64 app is cross-compiled on Apple silicon, so a binary built for the host
# instead of the target would otherwise pass unnoticed there: this fails on
# any Mach-O whose `lipo -archs` is not exactly the target's, and when the
# paths hold no Mach-O at all. Each binary's architectures are printed.
set -euo pipefail

die() { printf 'check-macos-arch: %s\n' "$*" >&2; exit 1; }

[ $# -ge 2 ] || die "usage: check-macos-arch.sh arm64|x64 PATH..."
case "$1" in
  arm64) want=arm64 ;;
  x64) want=x86_64 ;;
  *) die "unsupported architecture: $1 (arm64 or x64)" ;;
esac
shift
command -v lipo >/dev/null 2>&1 || die "lipo not found; install the Xcode command line tools"

checked=0
failed=0
while IFS= read -r -d '' file; do
  case "$(file -b "$file")" in
    Mach-O*) ;;
    *) continue ;;
  esac
  archs="$(lipo -archs "$file")"
  printf '%s: %s\n' "$file" "$archs"
  checked=$((checked + 1))
  if [ "$archs" != "$want" ]; then
    printf '::error::%s is built for %s, expected %s only\n' "$file" "$archs" "$want" >&2
    failed=1
  fi
done < <(find "$@" -type f -print0)

[ "$checked" -gt 0 ] || die "no Mach-O files under: $*"
[ "$failed" -eq 0 ] || exit 1
printf 'check-macos-arch: %d Mach-O file(s), all %s\n' "$checked" "$want"
