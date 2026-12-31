#!/usr/bin/env bash
# A build cache for the macOS release lanes that the Actions cache quota
# cannot evict: each part is packed into a workflow artifact, and restored
# from the newest Desktop Release run on main that has one.
#
#   release-build-cache.sh restore <lane>   # prints name= and exact= for GITHUB_OUTPUT
#   release-build-cache.sh pack <dir>       # packs the parts into <dir>
#
# Parts are restored only where the Actions cache left nothing, and a
# failed restore leaves a cold build, never a failed one.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORKFLOW=desktop-release.yml

# name|root|paths (relative to root); a part is present when its first
# path is a directory with something in it.
parts() {
  printf '%s\n' \
    "rust|$REPO_ROOT|target" \
    "swift|$REPO_ROOT|macos/.build" \
    "cargo-home|${CARGO_HOME:-$HOME/.cargo}|registry/index registry/cache git/db"
}

# What a Swift build tree is only good for: the checkout path its module
# cache embeds, the compiler, Xcode and the SDK (as the swift-cache action).
swift_identity() {
  {
    printf '%s\n' "$REPO_ROOT/macos/.build"
    swift --version 2>&1
    xcodebuild -version 2>&1
    xcrun --show-sdk-version
  } | shasum -a 256 | cut -c 1-12
}

identity() {
  {
    rustc -vV
    for file in .cargo/config.toml desktop-core/Cargo.lock desktop-core/Cargo.toml macos/Package.swift macos/Package.resolved; do
      [ ! -f "$REPO_ROOT/$file" ] || shasum -a 256 "$REPO_ROOT/$file" | cut -d ' ' -f 1
    done
  } | shasum -a 256 | cut -c 1-16
}

present() {
  local root="$1" first="${2%% *}"
  [ -d "$root/$first" ] && [ -n "$(find "$root/$first" -mindepth 1 -maxdepth 1 -print -quit 2>/dev/null)" ]
}

# Prints exact=true when the artifact for this exact toolchain and
# dependency set exists (so nothing needs saving), exact=false otherwise.
restore() {
  local prefix="$1" name="$2" exact=false chosen='' run runs listed id
  # Only Desktop Release runs on main of this repository are a source.
  runs="$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/$WORKFLOW/runs?branch=main&per_page=100" --jq \
    ".workflow_runs[] | select(.head_branch == \"main\" and .head_repository.full_name == \"$GITHUB_REPOSITORY\"
       and (.event == \"workflow_run\" or .event == \"workflow_dispatch\") and (.id | tostring) != \"${GITHUB_RUN_ID:-}\") | .id")"
  # The exact artifact is one lookup by name; otherwise the newest of this
  # lane among the repository's latest artifacts. Either way only an
  # artifact one of those runs uploaded counts.
  local query artifact listed
  for query in "name=$name&per_page=20&page=1" 'per_page=100&page=1' 'per_page=100&page=2' 'per_page=100&page=3'; do
    listed="$(gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?$query" --jq \
      ".artifacts[] | select(.expired == false and .workflow_run.head_branch == \"main\" and (.name | startswith(\"$prefix\")))
         | \"\(.id) \(.workflow_run.id) \(.name)\"")"
    while read -r id run artifact; do
      [ -n "$id" ] || continue
      # No pipe here: grep leaving early must not read as a miss.
      grep -qx -- "$run" <<<"$runs" || continue
      chosen="$id"
      [ "$artifact" != "$name" ] || exact=true
      break 2
    done <<<"$listed"
  done
  # An artifact for another dependency set shares only the Swift build
  # tree (its name carries the same Swift identity): building on its Rust
  # tree and packing the result would grow the cache with every change.
  local allowed='rust swift cargo-home'
  [ "$exact" = true ] || allowed='swift'

  if [ -z "$chosen" ]; then
    echo 'No build cache artifact yet.' >&2
    echo 'exact=false'
    return 0
  fi
  local wanted=()
  while IFS='|' read -r part root paths; do
    case " $allowed " in *" $part "*) present "$root" "$paths" || wanted+=("$part") ;; esac
  done < <(parts)
  if [ "${#wanted[@]}" -eq 0 ]; then
    echo 'The Actions cache restored every part.' >&2
    echo "exact=$exact"
    return 0
  fi
  work="${RUNNER_TEMP:-/tmp}/release-build-cache"
  rm -rf "$work"
  mkdir -p "$work"
  trap 'rm -rf "$work"' EXIT
  gh api "repos/$GITHUB_REPOSITORY/actions/artifacts/$chosen/zip" > "$work/cache.zip"
  unzip -q -o "$work/cache.zip" -d "$work"
  while IFS='|' read -r part root paths; do
    case " $allowed " in *" $part "*) ;; *) continue ;; esac
    if present "$root" "$paths" || [ ! -f "$work/$part.tar.zst" ]; then continue; fi
    mkdir -p "$root"
    if ! zstd -dc "$work/$part.tar.zst" | tar -xf - -C "$root"; then
      # shellcheck disable=SC2086
      (cd "$root" && rm -rf $paths)
      echo "::warning::the $part build cache did not unpack; building it cold" >&2
      # A part that does not unpack is replaced by this run's save.
      exact=false
      continue
    fi
    echo "Restored $part from artifact $chosen." >&2
  done < <(parts)
  echo "exact=$exact"
}

pack() {
  local out="$1" existing
  mkdir -p "$out"
  while IFS='|' read -r part root paths; do
    existing=()
    for path in $paths; do [ ! -e "$root/$path" ] || existing+=("$path"); done
    [ "${#existing[@]}" -gt 0 ] || continue
    tar -cf - -C "$root" --exclude 'incremental' "${existing[@]}" | zstd -T0 -3 -q -o "$out/$part.tar.zst"
  done < <(parts)
  ls -l "$out" >&2
}

case "${1:-}" in
  restore)
    [ $# -eq 2 ] || { echo 'usage: release-build-cache.sh restore <lane>' >&2; exit 2; }
    prefix="build-cache-$2-$(swift_identity)-"
    name="$prefix$(identity)"
    echo "name=$name"
    # Run apart so that any failing command stops it: a failed restore is
    # a cold build, never a failed one.
    if result="$(bash "${BASH_SOURCE[0]}" restore-parts "$prefix" "$name")"; then
      printf '%s\n' "$result" | tail -n 1
    else
      echo '::warning::the build cache could not be restored; building cold' >&2
      echo 'exact=false'
    fi
    ;;
  restore-parts)
    restore "$2" "$3"
    ;;
  pack)
    [ $# -eq 2 ] || { echo 'usage: release-build-cache.sh pack <dir>' >&2; exit 2; }
    pack "$2"
    ;;
  *) echo 'usage: release-build-cache.sh restore <lane> | pack <dir>' >&2; exit 2 ;;
esac
