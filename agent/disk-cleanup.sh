#!/bin/bash
# Hourly (agent-host-disk-cleanup.timer), as the agent user: free the root
# volume of finished review checkouts (~/reviews/<slug>) and work trees
# (~/work/<slug>). The volume filled twice on 2026-11-04 from cargo targets.
#
#   disk-cleanup.sh [--dry-run]      --dry-run decides and logs, deletes nothing
#   disk-cleanup.sh --targets-only [--min-free <bytes>] [--dry-run]
#
# --targets-only is the disk-pressure path, run every five minutes
# (agent-host-relay-app-target-pressure.timer; agent-host-disk-pressure.* is
# the shared kit's, not this lane's) and by review.sh before a local build: it
# does nothing at all (no log line) while usage is at or below
# DISK_CLEANUP_CAP; above it, it only prunes cargo targets (step 3 below),
# oldest checkout first, measuring again after each, until usage is at or
# below the cap. It deletes no checkout, stub or orphan daemon, signals no
# process, and does not read the ledger: an open ledger entry (a parked
# round) does not keep a target, since a regenerable target (step 3) is
# rebuildable. What keeps one is live work: the checkout's held
# .relayflow/.lock, or a process (other than a detached flows daemon) with its
# cwd inside the checkout or a file open inside it; any process at all,
# daemon included, inside a target or its trash keeps that trash.
# --min-free <bytes> (review.sh's admission guard) also prunes while fewer
# than <bytes> are free, and waits up to DISK_CLEANUP_LOCK_WAIT seconds (300)
# for a running cleanup instead of giving up. Its log line's mode is
# `targets-only` (`targets-only-dry-run`). Both modes take the same lock
# (~/state/.disk-cleanup.lock), so the hourly run and the pressure run never
# overlap: whichever comes second skips (exit 0, "disk cleanup already
# running").
#
# Policy:
#  1. A whole checkout idle for DISK_CLEANUP_MAX_AGE_HOURS (24) is deleted
#     only when it is safe to lose: `git status --porcelain` is empty (ignoring
#     .relayflow/, .relayflowd/ and its cargo targets, which the repo's
#     .gitignore does not cover below the root) and every local branch and HEAD is
#     contained in an origin/* ref (nothing unpushed). An unsafe one is kept,
#     logged as `uncommitted changes` and/or `unpushed commits`, until it has
#     been idle DISK_CLEANUP_ABANDON_HOURS (168, a week): then it is deleted
#     anyway, logged as `abandoned (idle Nh, <what was unsafe>)`. A younger
#     one is `fresh (idle Nh < 24h)`. Idle is the newest mtime of the
#     directory, its .git, the FETCH_HEAD, HEAD, logs/HEAD and index of its
#     git dir (resolved, so a linked worktree's are read from the main repo),
#     and .relayflow/ or .relayflowd/ (with their entries).
#  2. Never one that is still owned:
#     - an open ledger entry's branch (~/state/ledger.json, or LEDGER.md)
#       matches its HEAD branch or its slug (review.sh's slug of the branch);
#     - a live round: its .relayflow/.lock is held (review.sh holds it for the
#       whole round), or a process (a `flows run`, cargo, a session) has its
#       cwd inside it. A detached flows daemon (comm relayflowd, parent pid
#       1: a round's daemon that outlived the round) is not work: the round
#       lock and the ledger are the liveness signals. When a checkout, stub or
#       trash goes, the detached daemons working in it are stopped after the
#       rename and before the rm (SIGTERM, up to 5 s, then SIGKILL), noted
#       `stopped N orphaned relayflowd`; no other process is ever signalled;
#     - another clone borrows its objects (alternates) or git dir (worktree).
#     The round lock is held by this script while it deletes, and the
#     checkout is renamed away first. The lock alone does not keep out a
#     review.sh that cds in between the cwd scan and the rename (it then
#     recreates the lock file by path and takes that), so after the rename
#     the cwd scan is repeated against the trash path: a process found there
#     entered before the rename, the checkout is moved back and logged
#     `now in use`. Nothing can enter by the old path after the rename.
#  3. If ~/reviews' volume is still above DISK_CLEANUP_CAP percent (70), the
#     cargo targets (target/ dirs up to three levels deep, outside .git,
#     node_modules, .relayflow and .relayflowd, holding a CACHEDIR.TAG that
#     begins with cargo's `Signature: 8a477f597d28d172789f06886806bc55`) of
#     the remaining checkouts are pruned oldest first until usage is under the
#     cap. The tag alone is not enough: a target that holds the keep marker
#     `.disk-cleanup-keep`, a git repository of its own, or any file that its
#     innermost repository (a nested clone or submodule included) tracks is
#     never pruned, nor is one where git fails. Such a target goes at any age,
#     since it is rebuildable. An open
#     ledger entry or a borrowing clone keeps the checkout but not its targets;
#     the round lock, a process with its cwd in the checkout, or a file open
#     inside it (not a detached flows daemon's) keeps both. Oldest is by git
#     activity only (.git, FETCH_HEAD, HEAD, logs/HEAD, index): a daemon's
#     writes in .relayflow/ or .relayflowd/ do not make a checkout younger.
#     Each target's parent keeps its mtime. A target is renamed to
#     <target>.disk-cleanup-trash-<pid> under the round lock and removed after
#     it; a process found in the trash then (one that got in before the
#     rename) keeps it until it exits, logged `(kept as trash)`. Trash is swept
#     at the start of later runs, only when it is a real directory inside its
#     checkout's real path, with cargo's tag and regenerable as a live target
#     is (no keep marker, no repository, nothing its innermost repository
#     tracks), and no process works or has a file open in it. Hourly, a
#     detached daemon in trash is stopped; the pressure path (--targets-only)
#     signals no process: a daemon in trash keeps it too. The cap never makes a whole
#     checkout deletable: if it cannot be reached the line says `still over
#     cap: N kept (reasons)`.
#  4. One line per run in ~/state/disk-cleanup.log.
# First of all, detached relayflowd daemons whose cwd under ~/reviews or
# ~/work was deleted (they hold the deleted tree's space) are stopped, noted
# `orphan daemons: N stopped`.
# Only direct children of ~/reviews and ~/work that are git checkouts and not
# symlinks are ever candidates: ~/build, ~/src, ~/state and ~/hotfix (release
# work) are never touched. One that holds only .relayflow/ and/or .relayflowd/
# and no .git is the stub an interrupted round leaves, which would make
# review.sh's clone fail for that ref forever: it is removed as
# `leftover stub` unless its round lock is held or a process works in it.
# An unreadable ledger deletes nothing; no ledger file at all (a fresh host:
# ledger.py writes one only on the first entry) counts as an empty ledger,
# noted on the line.
#
# The host-wide sweep lock: when /run/agent-host-disk-sweep.lock exists (the
# shared kit's other sweepers take it), every run that deletes (hourly, the
# pressure path and review.sh's call; not a --dry-run, and not a pressure run
# with nothing to do) takes it, exclusive, before its first deletion and
# holds it to the end. It is opened read-only, never created or written,
# and waited for up to DISK_CLEANUP_SHARED_LOCK_WAIT seconds (60): a run that
# does not get it deletes nothing and logs `skipped: disk-sweep lock ...
# busy`. No file, no lock: the run goes on as without it.
# DISK_CLEANUP_SHARED_LOCK replaces the path (tests).
#
# Test-only: DISK_CLEANUP_FAKE_FS=<dir>:<capacity_bytes> replaces the root
# volume with a simulated one: used = the bytes under <dir> (du), total =
# <capacity_bytes>, measured again after every deletion like df would be, so
# tests never depend on the host's real root usage and see the cap's effect.
# Never set it in production.
#
# Test-only: DISK_CLEANUP_BEFORE_REMOVE=<command> runs (bash -c, with
# DISK_CLEANUP_CHECKOUT set to the checkout) inside remove_checkout, after the
# round lock is taken and right before the ownership re-check, so tests can
# make a checkout owned or in use in that window. Empty by default; never set
# it in production.
#
# Test-only: DISK_CLEANUP_AFTER_RENAME=<command> runs (bash -c, with
# DISK_CLEANUP_CHECKOUT set) in phase 3 right after a checkout's round lock is
# released and before its renamed targets are measured and removed.
#
# Test-only: DISK_CLEANUP_AFTER_RENAME_SCAN=<command> runs (bash -c, with
# DISK_CLEANUP_CHECKOUT and DISK_CLEANUP_TRASH set) in remove_checkout right
# after the checkout is renamed to its trash path and before the cwd scan of
# that path, so tests can put a process inside it in that window.
#
# Test-only: DISK_CLEANUP_DAEMON_COMM=<comm> (default relayflowd) is the comm
# of the detached flows daemon, so tests can stand one in with a renamed
# sleep. Never set it in production.
set -euo pipefail

dry_run=false targets_only=false min_free=""
usage_line="usage: disk-cleanup.sh [--dry-run] | disk-cleanup.sh --targets-only [--min-free <bytes>] [--dry-run]"
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) dry_run=true ;;
    --targets-only) targets_only=true ;;
    --min-free) [ $# -ge 2 ] || { echo "$usage_line" >&2; exit 2; }; min_free=$2; shift ;;
    *) echo "$usage_line" >&2; exit 2 ;;
  esac
  shift
done
if [ -n "$min_free" ]; then
  case "$min_free" in *[!0-9]*) echo "--min-free takes a byte count" >&2; exit 2 ;; esac
  [ "$targets_only" = true ] || { echo "--min-free needs --targets-only" >&2; exit 2; }
fi
lock_wait=${DISK_CLEANUP_LOCK_WAIT:-300}
shared_lock=${DISK_CLEANUP_SHARED_LOCK:-/run/agent-host-disk-sweep.lock}
shared_wait=${DISK_CLEANUP_SHARED_LOCK_WAIT:-60}
[ "$(id -u)" != 0 ] || { echo "disk-cleanup.sh runs as the agent user, not root" >&2; exit 2; }
cap=${DISK_CLEANUP_CAP:-70}
max_age_h=${DISK_CLEANUP_MAX_AGE_HOURS:-24}
abandon_h=${DISK_CLEANUP_ABANDON_HOURS:-168}
case "$cap$max_age_h$abandon_h$lock_wait$shared_wait" in *[!0-9]*) echo "DISK_CLEANUP_CAP, DISK_CLEANUP_MAX_AGE_HOURS, DISK_CLEANUP_ABANDON_HOURS, DISK_CLEANUP_LOCK_WAIT and DISK_CLEANUP_SHARED_LOCK_WAIT must be integers" >&2; exit 2 ;; esac
daemon_comm=${DISK_CLEANUP_DAEMON_COMM:-relayflowd}
fake_fs=${DISK_CLEANUP_FAKE_FS:-}
if [ -n "$fake_fs" ]; then
  fake_dir=${fake_fs%:*} fake_cap=${fake_fs##*:}
  case "$fake_cap" in "" | *[!0-9]* | 0) echo "DISK_CLEANUP_FAKE_FS is <dir>:<capacity_bytes>" >&2; exit 2 ;; esac
  [ -d "$fake_dir" ] || { echo "DISK_CLEANUP_FAKE_FS: $fake_dir is not a directory" >&2; exit 2; }
fi

state=$HOME/state
log=$state/disk-cleanup.log
mkdir -p "$state"
exec 8>> "$state/.disk-cleanup.lock"
# One run at a time, hourly or pressure. Only review.sh's --min-free call
# waits for the other: it needs the space before its build.
if [ -n "$min_free" ]; then
  flock -w "$lock_wait" 8 || { echo "disk cleanup already running (waited ${lock_wait}s)"; exit 0; }
else
  flock -n 8 || { echo "disk cleanup already running"; exit 0; }
fi

now=$(date +%s)
freed=0
deleted=() pruned=() skipped=() failed=()
declare -A pruned_bytes=() kept_why=()

human() { numfmt --to=iec-i --suffix=B "$1" 2>/dev/null || echo "${1}B"; }
size_of() { local s; s=$(du -sxB1 -- "$1" 2>/dev/null | cut -f1) || true; echo "${s:-0}"; }
# The used and total bytes of the volume holding ~/reviews (the root volume
# on the host; review.sh's admission measures the same one), or the
# test-only simulated volume's; a dry run subtracts what it would free
# instead of measuring again.
volume=$HOME/reviews
[ -d "$volume" ] || volume=$HOME
usage() {
  if [ -n "$fake_fs" ]; then used=$(size_of "$fake_dir") total=$fake_cap; return; fi
  read -r used total < <(df -P -B1 -- "$volume" | awk 'NR == 2 { print $3, $3 + $4 }')
}
usage
pct() { echo $(( (used * 100 + total - 1) / total )); }
measure() {
  if [ "$dry_run" = true ]; then used=$(( used - $1 )); else usage; fi
}
before=$(pct)

finish() {
  local mode=run
  [ "$targets_only" = false ] || mode=targets-only
  [ "$dry_run" = false ] || mode=$mode-dry-run
  [ "$mode" != run-dry-run ] || mode=dry-run
  local IFS=,
  printf '%s %s freed=%s(%s) usage=%s%%->%s%% cap=%s%% deleted=[%s] targets=[%s] skipped=[%s] failed=[%s]%s\n' \
    "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$mode" "$freed" "$(human "$freed")" "$before" "$(pct)" "$cap" \
    "${deleted[*]}" "${pruned[*]}" "${skipped[*]}" "${failed[*]}" "${1:+ $1}" | tee -a "$log"
}

slug() { printf '%s' "$1" | tr -c 'A-Za-z0-9._-' '-' | cut -c1-60; }

# Open ledger branches, one per line. ledger.json is the ledger's state;
# LEDGER.md (its rendered copy) is read from the right, since a task may
# contain a "|": the branch is the third field from the end.
ledger_branches() {
  if [ -f "$state/ledger.json" ]; then
    jq -r 'if type == "array" then .[] | select(.status != "done") | .branch // empty else error("not a list") end' "$state/ledger.json"
  elif [ -f "$state/LEDGER.md" ]; then
    awk -F'|' '/^\|/ && NR > 4 { s = $3; b = $(NF - 3); gsub(/^ +| +$/, "", s); gsub(/^ +| +$/, "", b); if (s != "done" && b != "") print b }' "$state/LEDGER.md"
  else
    return 1
  fi
}
declare -A open_branch=() open_slug=()
ledger_note=""
# (Re)read the ledger into open_branch/open_slug; fails when unreadable. No
# ledger file at all is an empty ledger, as ledger.py's load() reads it.
load_ledger() {
  local branches="" b
  if [ ! -e "$state/ledger.json" ] && [ ! -e "$state/LEDGER.md" ]; then
    ledger_note="warning: no ledger in $state yet, read as empty"
  else
    branches=$(ledger_branches) || return 1
    ledger_note=""
  fi
  open_branch=() open_slug=()
  while IFS= read -r b; do
    [ -n "$b" ] || continue
    open_branch[$b]=1
    open_slug[$(slug "$b")]=1
  done <<<"$branches"
}
# The pressure path never reads the ledger (it keeps no target).
if [ "$targets_only" = false ] && ! load_ledger; then
  finish "aborted: no readable ledger in $state; nothing deleted"
  exit 1
fi

# Paths other clones depend on: their alternates and their gitfile targets.
borrowed=()
load_borrowed() {
  local g a
  borrowed=()
  for g in "$HOME"/{reviews,work,hotfix,build,src}/*/.git; do
    if [ -f "$g/objects/info/alternates" ]; then
      while IFS= read -r a; do borrowed+=("$a"$'\t'"${g%/.git}"); done < "$g/objects/info/alternates"
    elif [ -f "$g" ]; then
      borrowed+=("$(sed -n 's/^gitdir: //p' "$g")"$'\t'"${g%/.git}")
    fi
  done
}
[ "$targets_only" = true ] || load_borrowed

activity() {  # newest mtime (epoch seconds) of the checkout's activity markers
  local d=$1 newest=0 t p g
  # A linked worktree's .git is a file naming its git dir elsewhere.
  g=$(git -C "$d" rev-parse --absolute-git-dir 2>/dev/null) || g=$d/.git
  for p in "$d" "$d/.git" "$g/FETCH_HEAD" "$g/HEAD" "$g/logs/HEAD" "$g/index"; do
    if [ -e "$p" ]; then t=$(stat -c %Y -- "$p"); if [ "$t" -gt "$newest" ]; then newest=$t; fi; fi
  done
  # .relayflowd/ (daemon-written state) is left out: a finished round's
  # detached daemons touch it every ~30 s, which would keep it fresh forever.
  p=$d/.relayflow
  if [ -d "$p" ]; then
    t=$(find "$p" -maxdepth 3 -printf '%T@\n' 2>/dev/null | sort -n | tail -1)
    t=${t%.*}
    if [ -n "$t" ] && [ "$t" -gt "$newest" ]; then newest=$t; fi
  fi
  echo "$newest"
}

# Phase 3's order: the newest mtime of the checkout's git markers only. Not
# the directory itself, .relayflow/ or .relayflowd/, which a round's daemon
# writes (and recreates by path) long after the round.
source_activity() {
  local d=$1 newest=0 t p g
  g=$(git -C "$d" rev-parse --absolute-git-dir 2>/dev/null) || g=$d/.git
  for p in "$d/.git" "$g/FETCH_HEAD" "$g/HEAD" "$g/logs/HEAD" "$g/index"; do
    if [ -e "$p" ]; then t=$(stat -c %Y -- "$p"); if [ "$t" -gt "$newest" ]; then newest=$t; fi; fi
  done
  echo "$newest"
}

# Why a checkout is owned, or nothing when it is not.
owner() {
  local d=$1 name=${1##*/} head entry p cwd
  head=$(git --git-dir="$d/.git" rev-parse --abbrev-ref HEAD 2>/dev/null || true)
  if [ -n "$head" ] && [ "$head" != HEAD ] && [ -n "${open_branch[$head]:-}" ]; then echo "open ledger entry $head"; return; fi
  if [ -n "${open_slug[$name]:-}" ]; then echo "open ledger entry for slug $name"; return; fi
  for entry in "${borrowed[@]}"; do
    case "${entry%%$'\t'*}/" in "$d"/*) [ "${entry#*$'\t'}" = "$d" ] || { echo "used by ${entry#*$'\t'}"; return; } ;; esac
  done
  cwd_in "$d"
}
# A process whose cwd is inside the directory, or nothing. A detached flows
# daemon does not count (see the policy), unless daemons_count is true.
daemons_count=false
cwd_in() {
  local d=$1 p cwd
  for p in /proc/[0-9]*; do
    cwd=$(readlink "$p/cwd" 2>/dev/null) || continue
    case "$cwd/" in
      "$d"/*)
        if [ "$daemons_count" = false ] && detached_daemon "${p#/proc/}"; then continue; fi
        echo "pid ${p#/proc/} ($(cat "$p/comm" 2>/dev/null)) works in it"; return ;;
    esac
  done
}

# A process with a file open inside the directory, or nothing. A detached
# flows daemon does not count, nor does the round lock file itself (claim()
# holds it here; a round holding it is caught by the lock).
open_in() {
  local d=$1 fd pid
  while IFS= read -r fd; do
    pid=${fd#/proc/}; pid=${pid%%/*}
    if [ "$pid" = "$$" ] || [ "$pid" = "$BASHPID" ]; then continue; fi
    if [ "$daemons_count" = false ] && detached_daemon "$pid"; then continue; fi
    echo "pid $pid ($(cat "/proc/$pid/comm" 2>/dev/null)) has files open in it"; return
  done < <(find /proc/[0-9]*/fd -mindepth 1 -maxdepth 1 -lname "$d/*" ! -lname "$d/.relayflow/.lock" -printf '%h\n' 2>/dev/null | sort -u)
}

# Any process at all with its cwd or a file open inside $1 (a detached daemon
# included: the pressure path never signals one), or nothing.
in_use() {
  local daemons_count=true why
  why=$(cwd_in "$1")
  [ -n "$why" ] || why=$(open_in "$1")
  echo "$why"
}
# A process other than a detached daemon in $1, or nothing.
worked_in() {
  local why
  why=$(cwd_in "$1")
  [ -n "$why" ] || why=$(open_in "$1")
  echo "$why"
}

# Is pid $1 a live detached flows daemon (comm $daemon_comm, parent pid 1)? If so
# its start time is left in $daemon_start: with the pid it names the process,
# so a reused pid is never signalled. Builtins only (it runs per process).
daemon_start=""
detached_daemon() {
  local s f
  daemon_start=""
  { read -r s < "/proc/$1/stat"; } 2>/dev/null || return 1
  [ "${s#*(}" != "$s" ] || return 1
  f=${s#*(}; [ "${f%)*}" = "$daemon_comm" ] || return 1
  read -r -a f <<<"${s##*) }"
  # A zombie (stopped, not yet reaped) is gone already.
  [ "${f[1]:-}" = 1 ] && [ "${f[0]}" != Z ] || return 1
  daemon_start=${f[19]:-}
}
# Is $1 (pid:starttime) still that detached daemon?
same_daemon() { detached_daemon "${1%:*}" && [ "$daemon_start" = "${1#*:}" ]; }
# The detached flows daemons (pid:starttime) whose cwd is inside $1.
daemons_in() {
  local p id cwd
  for p in /proc/[0-9]*; do
    detached_daemon "${p#/proc/}" || continue
    id=$daemon_start
    cwd=$(readlink "$p/cwd" 2>/dev/null) || continue
    case "$cwd/" in "$1"/*) echo "${p#/proc/}:$id" ;; esac
  done
}
# SIGTERM the given daemons (pid:starttime) that are still those processes,
# wait up to 5 s, SIGKILL stragglers; prints how many were signalled.
stop_daemons() {
  local e n=0 i alive
  for e in "$@"; do
    if same_daemon "$e" && kill -TERM "${e%:*}" 2>/dev/null; then n=$(( n + 1 )); fi
  done
  for (( i = 0; i < 50; i++ )); do
    alive=false
    for e in "$@"; do if same_daemon "$e"; then alive=true; fi; done
    [ "$alive" = true ] || break
    sleep 0.1
  done
  for e in "$@"; do
    if same_daemon "$e"; then kill -KILL "${e%:*}" 2>/dev/null || true; fi
  done
  echo "$n"
}
# Stop the detached daemons working in a renamed-away path; prints the note
# for its log entry ("; stopped N orphaned relayflowd") or nothing.
stop_daemons_in() {
  local ids n
  mapfile -t ids < <(daemons_in "$1")
  [ "${#ids[@]}" -gt 0 ] || return 0
  n=$(stop_daemons "${ids[@]}")
  [ "$n" -eq 0 ] || echo "; stopped $n orphaned $daemon_comm"
}

# Take the round lock (fd 7) for the length of an action; fails when a
# round holds it. A checkout without one has no round to wait for.
claim() {
  exec 7<&-
  [ -f "$1/.relayflow/.lock" ] || return 0
  exec 7< "$1/.relayflow/.lock"
  flock -n -x 7
}

# The cargo targets of a checkout: a CACHEDIR.TAG that begins with cargo's
# signature, at most three levels down, never in the evidence dirs, and only
# ones that are regenerable (below).
cachedir_sig="Signature: 8a477f597d28d172789f06886806bc55"
keep_marker=.disk-cleanup-keep
cargo_tagged() {
  local sig=""
  { [ -f "$1/CACHEDIR.TAG" ] && [ ! -L "$1/CACHEDIR.TAG" ] && IFS= read -r -n ${#cachedir_sig} sig < "$1/CACHEDIR.TAG"; } 2>/dev/null || true
  [ "$sig" = "$cachedir_sig" ]
}
# A tag alone does not make a directory rebuildable. Not when it holds the
# keep marker, or a git repository of its own, or anything its innermost
# repository (a nested clone or submodule included) tracks. A git failure
# counts as not regenerable.
regenerable() {
  local t=$1 top rel files
  [ ! -e "$t/$keep_marker" ] && [ ! -L "$t/$keep_marker" ] || return 1
  [ -z "$(find "$t" -mindepth 1 -name .git -print -quit 2>/dev/null)" ] || return 1
  top=$(git -C "$t" rev-parse --show-toplevel 2>/dev/null) || return 1
  rel=$(realpath --relative-to="$top" -- "$t") || return 1
  files=$(git --literal-pathspecs -C "$top" ls-files -- "$rel" 2>/dev/null) || return 1
  [ -z "$files" ]
}
targets_of() {
  local t
  find "$1" -mindepth 1 -maxdepth 3 \( -name .git -o -name node_modules -o -name .relayflow -o -name .relayflowd \) -prune -o -type d -name target -print -prune 2>/dev/null |
    while IFS= read -r t; do
      if cargo_tagged "$t" && regenerable "$t"; then echo "$t"; fi
    done || true
}

# Prune the cargo targets of checkout $1 (phase 3 and --targets-only). Under
# the round lock only the cheap part: check for live work, rename each target
# to a trash name beside it. The du and rm -rf (minutes for a big target) run
# after the lock is released, so a review for this checkout is not turned
# away. Ownership by the ledger or a borrowing clone does not matter here;
# why a checkout was passed over goes to $busy.
busy=""
prune_targets() {
  local d=$1 t p trash size stopped why moved=()
  declare -A mtime=()
  busy=""
  if ! claim "$d"; then busy="round lock held"; return 1; fi
  busy=$(cwd_in "$d")
  [ -n "$busy" ] || busy=$(open_in "$d")
  if [ -n "$busy" ]; then exec 7<&-; return 1; fi
  while IFS= read -r t; do
    [ -n "$t" ] || continue
    if [ "$dry_run" = true ]; then moved+=("$t"); continue; fi
    p=${t%/*}
    [ -n "${mtime[$p]:-}" ] || mtime[$p]=$(stat -c %Y -- "$p")
    trash=$t.disk-cleanup-trash-$$
    if ! mv -T -- "$t" "$trash"; then failed+=("${t#"$HOME"/}"); continue; fi
    moved+=("$t")
  done < <(targets_of "$d")
  # Renaming target/ touched its parent: keep its mtime (the checkout's is
  # phase 1's idle evidence).
  for p in "${!mtime[@]}"; do touch -m -d "@${mtime[$p]}" -- "$p" || true; done
  exec 7<&-
  # Test-only: runs right after the lock is released, before the removal.
  if [ -n "${DISK_CLEANUP_AFTER_RENAME:-}" ]; then
    DISK_CLEANUP_CHECKOUT=$d bash -c "$DISK_CLEANUP_AFTER_RENAME" >/dev/null 2>&1 || true
  fi
  for t in "${moved[@]+"${moved[@]}"}"; do
    trash=$t.disk-cleanup-trash-$$ stopped=""
    if [ "$dry_run" = true ]; then size=$(size_of "$t"); else
      # Something that got in before the rename keeps the trash until it
      # exits (a later sweep reclaims it). The pressure path signals no one.
      if [ "$targets_only" = true ]; then why=$(in_use "$trash")
      else stopped=$(stop_daemons_in "$trash"); why=$(worked_in "$trash"); fi
      if [ -n "$why" ]; then skipped+=("${t#"$HOME"/}:$why (kept as trash)"); continue; fi
      size=$(size_of "$trash")
      if ! rm -rf -- "$trash"; then failed+=("${t#"$HOME"/}"); continue; fi
    fi
    freed=$(( freed + size )); measure "$size"
    pruned_bytes[$d]=$(( ${pruned_bytes[$d]:-0} + size ))
    pruned+=("${t#"$HOME"/}($(human "$size")$stopped)")
  done
}

# What would be lost by deleting a checkout: "uncommitted changes", "stashed
# work" and/or "unpushed commits" (joined by "/"), or nothing. A git failure counts as
# unsafe. --no-optional-locks: do not touch .git/index (it is idle evidence).
# The cargo targets are left out of the status: the repo ignores only the
# top-level /target/, so a built gtk/target or desktop-core/target is
# untracked, and a target is always rebuildable.
unsafe_of() {
  local d=$1 out r="" t
  local spec=(. ':(exclude).relayflow' ':(exclude).relayflowd')
  while IFS= read -r t; do
    [ -n "$t" ] && spec+=(":(exclude,literal)${t#"$d"/}")
  done < <(targets_of "$d")
  if ! out=$(git -C "$d" --no-optional-locks status --porcelain -- "${spec[@]}" 2>/dev/null) || [ -n "$out" ]; then
    r="uncommitted changes"
  fi
  if ! out=$(git -C "$d" --no-optional-locks stash list 2>/dev/null) || [ -n "$out" ]; then
    r="${r:+$r/}stashed work"
  fi
  # A sha ref is fetched into FETCH_HEAD only (review.sh): what it holds is
  # pushed too.
  local not=(--remotes=origin)
  if git -C "$d" rev-parse -q --verify FETCH_HEAD >/dev/null 2>&1; then not+=(FETCH_HEAD); fi
  if ! out=$(git -C "$d" rev-list --count --branches HEAD --not "${not[@]}" 2>/dev/null) || [ "$out" != 0 ]; then
    r="${r:+$r/}unpushed commits"
  fi
  echo "$r"
}

# May a whole checkout go? Returns 0 with the log note in $suffix, or 1 with
# the reason it stays in $reason.
judge() {
  local d=$1 idle=$2 unsafe
  if [ "$idle" -lt "$max_age_h" ]; then reason="fresh (idle ${idle}h < ${max_age_h}h)"; return 1; fi
  unsafe=$(unsafe_of "$d")
  if [ -z "$unsafe" ]; then suffix="idle ${idle}h"; return 0; fi
  if [ "$idle" -ge "$abandon_h" ]; then suffix="abandoned (idle ${idle}h, $unsafe)"; return 0; fi
  reason=$unsafe
  return 1
}

# Delete a whole checkout: claimed, re-checked, renamed out of the way, removed.
remove_checkout() {
  local d=$1 label=$2 why size trash stopped=""
  if ! claim "$d"; then skipped+=("$label:round lock held"); return 1; fi
  # The scan's checks are stale by now: redo them against fresh state, with
  # the round lock held, right before the rename.
  if [ -n "${DISK_CLEANUP_BEFORE_REMOVE:-}" ]; then
    DISK_CLEANUP_CHECKOUT=$d bash -c "$DISK_CLEANUP_BEFORE_REMOVE" >/dev/null 2>&1 || true
  fi
  if ! load_ledger; then skipped+=("$label:ledger unreadable"); exec 7<&-; return 1; fi
  load_borrowed
  why=$(owner "$d")
  if [ -n "$why" ]; then
    case "$why" in
      "open ledger"*) why="became owned ($why)" ;;
      "used by"*) why="borrowed ($why)" ;;
      *) why="now in use ($why)" ;;
    esac
    skipped+=("$label:$why"); exec 7<&-; return 1
  fi
  if [ "$dry_run" = true ]; then
    # A dry run's targets were only counted, not removed: count them once.
    size=$(( $(size_of "$d") - ${pruned_bytes[$d]:-0} ))
  else
    trash=${d%/*}/.disk-cleanup-trash.${d##*/}
    # Measured on the trash path, outside the check-to-rename window.
    if ! mv -T -- "$d" "$trash"; then failed+=("$label"); exec 7<&-; return 1; fi
    if [ -n "${DISK_CLEANUP_AFTER_RENAME_SCAN:-}" ]; then
      DISK_CLEANUP_CHECKOUT=$d DISK_CLEANUP_TRASH=$trash bash -c "$DISK_CLEANUP_AFTER_RENAME_SCAN" >/dev/null 2>&1 || true
    fi
    # A process that entered between the scan and the rename is in the trash
    # now: put the checkout back. If the old path was recreated meanwhile
    # (review.sh's mkdir of .relayflow/logs), the trash stays where it is and
    # the leftover sweep takes it once nothing works in it.
    why=$(cwd_in "$trash")
    if [ -n "$why" ]; then
      if mv -T -- "$trash" "$d"; then skipped+=("$label:now in use ($why)")
      else failed+=("$label(now in use ($why), left at ${trash#"$HOME"/})"); fi
      exec 7<&-; return 1
    fi
    stopped=$(stop_daemons_in "$trash")
    size=$(size_of "$trash")
    if ! rm -rf -- "$trash"; then failed+=("$label(rm failed$stopped)"); exec 7<&-; return 1; fi
  fi
  exec 7<&-
  freed=$(( freed + size )); measure "$size"
  deleted+=("$label($(human "$size") $3$stopped)")
}

# A directory holding only .relayflow/ and/or .relayflowd/ (at least one), no
# .git: a detached daemon recreates .relayflowd/ by path after a delete.
is_stub() {
  local e
  [ -d "$1/.relayflow" ] || [ -d "$1/.relayflowd" ] || return 1
  for e in "$1"/* "$1"/.[!.]* "$1"/..?*; do
    [ -e "$e" ] || [ -L "$e" ] || continue
    case "${e##*/}" in .relayflow | .relayflowd) ;; *) return 1 ;; esac
  done
}
# Remove a stub, under its round lock, unless a process works in it. It has
# no work to lose, so the ledger and the idle time do not keep it.
remove_stub() {
  local d=$1 label=$2 why size trash stopped=""
  if ! claim "$d"; then skipped+=("$label:round lock held"); return 1; fi
  why=$(cwd_in "$d")
  if [ -n "$why" ]; then skipped+=("$label:$why"); exec 7<&-; return 1; fi
  size=$(size_of "$d")
  if [ "$dry_run" = false ]; then
    trash=${d%/*}/.disk-cleanup-trash.${d##*/}
    if ! mv -T -- "$d" "$trash"; then failed+=("$label"); exec 7<&-; return 1; fi
    stopped=$(stop_daemons_in "$trash")
    if ! rm -rf -- "$trash"; then failed+=("$label(rm failed$stopped)"); exec 7<&-; return 1; fi
  fi
  exec 7<&-
  freed=$(( freed + size )); measure "$size"
  deleted+=("$label($(human "$size") leftover stub$stopped)")
}

# Over the cap, or (review.sh's --min-free) short of the free space asked for.
over() { [ "$(pct)" -gt "$cap" ] || { [ -n "$min_free" ] && [ $(( total - used )) -lt "$min_free" ]; }; }

# Target trash of an interrupted run (or one kept while in use), inside the
# checkouts. Only a real directory inside its checkout's real path, with
# cargo's tag, and regenerable as a live target must be (no keep marker, no
# repository of its own, nothing its innermost repository tracks); and only
# when no process works or has a file open in it. Hourly, a detached daemon
# in it is stopped first; the pressure path leaves it, and the trash, alone.
sweep_target_trash() {
  local t c creal rel real why stopped size
  while IFS= read -r t; do
    [ -n "$t" ] || continue
    rel=${t#"$HOME"/}; c=${rel#*/}; c=$HOME/${rel%%/*}/${c%%/*}
    real=$(realpath -e -- "$t" 2>/dev/null) || continue
    creal=$(realpath -e -- "$c" 2>/dev/null) || continue
    [ -n "$creal" ] || continue
    case "$real/" in "$creal"/?*) ;; *) skipped+=("$rel:trash outside its checkout"); continue ;; esac
    if [ -L "$c" ] || [ -L "$t" ] || ! cargo_tagged "$t"; then
      skipped+=("$rel:not a cargo target trash"); continue
    fi
    if ! regenerable "$t"; then skipped+=("$rel:trash holds tracked or kept content"); continue; fi
    stopped=""
    if [ "$targets_only" = true ]; then why=$(in_use "$t")
    else why=$(worked_in "$t"); fi
    if [ -n "$why" ]; then skipped+=("$rel:$why"); continue; fi
    if [ "$dry_run" = false ] && [ "$targets_only" = false ]; then stopped=$(stop_daemons_in "$t"); fi
    size=$(size_of "$t")
    if [ "$dry_run" = true ] || rm -rf -- "$t"; then freed=$(( freed + size )); measure "$size"; deleted+=("${t#"$HOME"/}($(human "$size") leftover$stopped)"); fi
  done < <(find "$HOME"/reviews/* "$HOME"/work/* -maxdepth 3 \( -name .git -o -name node_modules -o -name .relayflow -o -name .relayflowd \) -prune -o -type d -name 'target.disk-cleanup-trash-*' -print -prune 2>/dev/null || true)
}

# The host-wide sweep lock (see the header), on fd 4 to the end of the run.
# Read-only: the file is the kit's, never created here. Without it, nothing
# is deleted: the run logs why and ends.
take_shared_lock() {
  [ "$dry_run" = false ] || return 0
  [ -e "$shared_lock" ] || return 0
  if ! exec 4< "$shared_lock"; then
    finish "skipped: disk-sweep lock $shared_lock unreadable; nothing deleted"
    exit 0
  fi
  if ! flock -w "$shared_wait" 4; then
    finish "skipped: disk-sweep lock $shared_lock busy after ${shared_wait}s; nothing deleted"
    exit 0
  fi
}

# The pressure path: targets only, of any checkout with no live work.
if [ "$targets_only" = true ]; then
  if ! over; then
    echo "targets-only: usage $(pct)% <= cap ${cap}%${min_free:+, $(human $(( total - used ))) free >= $(human "$min_free")}: nothing to do"
    exit 0
  fi
  take_shared_lock
  sweep_target_trash
  candidates=()
  for root in "$HOME/reviews" "$HOME/work"; do
    if [ ! -d "$root" ] || [ -L "$root" ]; then continue; fi
    for d in "$root"/*; do
      if [ ! -d "$d" ] || [ -L "$d" ] || [ ! -e "$d/.git" ]; then continue; fi
      candidates+=("$(source_activity "$d") $d")
    done
  done
  mapfile -t candidates < <(printf '%s\n' "${candidates[@]+"${candidates[@]}"}" | sed '/^$/d' | sort -n)
  for entry in "${candidates[@]+"${candidates[@]}"}"; do
    over || break
    d=${entry#* }
    [ -n "$(targets_of "$d")" ] || continue
    prune_targets "$d" || skipped+=("${d#"$HOME"/}:$busy")
  done
  note=""
  if over; then note="still over: $(pct)% > cap ${cap}%"; fi
  if [ -n "$min_free" ]; then
    note="${note:+$note; }min-free $(human "$min_free"), $(human $(( total - used ))) free"
  fi
  finish "$note"
  exit 0
fi

take_shared_lock

# Detached daemons of finished rounds whose checkout is already gone: their
# deleted cwd keeps the tree's space allocated. Only ones that worked under
# ~/reviews or ~/work.
orphan_note=""
orphans=()
for p in /proc/[0-9]*; do
  detached_daemon "${p#/proc/}" || continue
  id=$daemon_start
  cwd=$(readlink "$p/cwd" 2>/dev/null) || continue
  case "$cwd" in "$HOME"/reviews/*" (deleted)" | "$HOME"/work/*" (deleted)") orphans+=("${p#/proc/}:$id") ;; esac
done
if [ "${#orphans[@]}" -gt 0 ]; then
  if [ "$dry_run" = true ]; then orphan_note="orphan daemons: ${#orphans[@]} to stop"
  else orphan_note="orphan daemons: $(stop_daemons "${orphans[@]}") stopped"; fi
fi

# Leftovers of an interrupted run.
for t in "$HOME"/reviews/.disk-cleanup-trash.* "$HOME"/work/.disk-cleanup-trash.*; do
  [ -e "$t" ] || continue
  why=$(cwd_in "$t")
  if [ -n "$why" ]; then skipped+=("${t#"$HOME"/}:$why"); continue; fi
  stopped=""
  if [ "$dry_run" = false ]; then stopped=$(stop_daemons_in "$t"); fi
  size=$(size_of "$t")
  if [ "$dry_run" = true ] || rm -rf -- "$t"; then freed=$(( freed + size )); measure "$size"; deleted+=("${t#"$HOME"/}($(human "$size") leftover$stopped)"); fi
done

sweep_target_trash

# Candidates, with their activity, for phase 3 (oldest first).
remaining=()
for root in "$HOME/reviews" "$HOME/work"; do
  if [ ! -d "$root" ] || [ -L "$root" ]; then continue; fi
  for d in "$root"/*; do
    label=${d#"$HOME"/}
    [ -d "$d" ] || continue
    if [ -L "$d" ]; then skipped+=("$label:symlink"); continue; fi
    if [ ! -e "$d/.git" ]; then
      if is_stub "$d"; then remove_stub "$d" "$label" || true
      else skipped+=("$label:not a checkout"); fi
      continue
    fi
    why=$(owner "$d")
    if [ -n "$why" ]; then
      skipped+=("$label:$why")
      # The ledger or a borrowing clone keeps the checkout, not its targets.
      case "$why" in "open ledger"* | "used by"*) remaining+=("$(source_activity "$d") $d") ;; esac
      continue
    fi
    last=$(activity "$d")
    idle_h=$(( (now - last) / 3600 ))
    if judge "$d" "$idle_h"; then
      remove_checkout "$d" "$label" "$suffix" || true
    else
      kept_why[$d]=$reason
      remaining+=("$(source_activity "$d") $d")
    fi
  done
done

mapfile -t remaining < <(printf '%s\n' "${remaining[@]+"${remaining[@]}"}" | sed '/^$/d' | sort -n)
if over; then
  # Targets first, oldest checkout first.
  for entry in "${remaining[@]+"${remaining[@]}"}"; do
    over || break
    prune_targets "${entry#* }" || true
  done
fi
kept=0 kinds=()
for entry in "${remaining[@]+"${remaining[@]}"}"; do
  d=${entry#* }
  [ -n "${kept_why[$d]:-}" ] || continue
  skipped+=("${d#"$HOME"/}:${kept_why[$d]}")
  kept=$(( kept + 1 ))
  case "${kept_why[$d]}" in fresh*) k=fresh ;; *) k=${kept_why[$d]} ;; esac
  case " ${kinds[*]:-} " in *" $k "*) ;; *) kinds+=("$k") ;; esac
done

note=""
if over; then
  if [ "$kept" -eq 0 ]; then note="still over cap: nothing left that is safe to delete"
  else note="still over cap: $kept kept ($(IFS=';'; echo "${kinds[*]}"))"; fi
fi
notes=""
for n in "$orphan_note" "$ledger_note" "$note"; do [ -z "$n" ] || notes="${notes:+$notes; }$n"; done
finish "$notes"
