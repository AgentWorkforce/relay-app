# Offline storage qualification

`agent-relay-probe storage inspect-copy` and `storage migrate-copy` operate on
explicit, sealed **offline copies**. They do not discover an install, read an
account, start a collector, capture providers, or send uploads. Both commands
copy the inputs to a new private working directory. `inspect-copy` checks the
current SDK reader and the production sidecar ready/done manifest relationship
there; `migrate-copy` first runs the collector's actual `delivery::open_db`
schema-owner path there, under its own collector lock. It does not reproduce
migration SQL. Ordinary collector and control behavior is unchanged.

These copy-reader commands are qualification tools, **not a live snapshot or
rollback procedure**. Neither reader command fences live writers, creates a
snapshot, seals an input pair, replaces an installed store, or certifies an older build's reader.
A seal verifies bytes; it cannot prove a common database cut, privacy state,
in-flight transfer consistency, snapshot provenance, or recovery compatibility.
Those require a separately reviewed native snapshot protocol and an actual
previous-build reader. Never manufacture a live snapshot by copying database
files, removing WAL files, changing live permissions or writing a seal.

## Input contract

The explicitly supplied absolute directory must contain exactly three regular
files: `history.db`, `delivery-queue.db` and `offline-pair.json`. WAL, SHM,
journals, install configuration and other files are refused. The directory must
be owned by the invoking user with mode `0500`; each file must be owned by that
user, have one link and mode `0400`. Symlinks in any path component, relative
paths, `..`, existing/overlapping work paths and unsealed working directories
are refused. The work directory's existing parent must be private to that user.
The command creates the new work directory with mode `0700` and its files with
mode `0600`. It never opens the sealed inputs through SQLite.

The UTF-8 seal is at most 16 KiB, denies unknown fields and has this shape:

```json
{
  "protocol": 1,
  "purpose": "offline_storage_qa",
  "state": "sealed",
  "provenance": "unqualified_offline_copy",
  "history": { "bytes": 123, "sha256": "<64 lowercase hex characters>" },
  "delivery_queue": { "bytes": 456, "sha256": "<64 lowercase hex characters>" }
}
```

Sizes must be positive. Both file hashes and the caller's expected SHA-256 of
the exact seal bytes must match. `--max-total-bytes` is a mandatory positive
ceiling for the two database files. Streams use bounded memory; validation
rehashes the originals after copying and after owner/reader work. The only
accepted provenance remains `unqualified_offline_copy`, including synthetic
fixtures. A string asserting a qualified common cut is refused.

For an already supplied, reviewed offline input (these are interface examples,
not instructions to acquire live data):

```text
agent-relay-probe storage inspect-copy --snapshot-dir /private/qa/before \
  --work-dir /private/qa/inspect --expected-seal-sha256 <seal-sha256> \
  --max-total-bytes <approved-byte-ceiling>
agent-relay-probe storage migrate-copy --snapshot-dir /private/qa/before \
  --work-dir /private/qa/candidate --expected-seal-sha256 <seal-sha256> \
  --max-total-bytes <approved-byte-ceiling>
```

## Isolation and results

Dispatch precedes normal executable/profile/account/plugin startup. The command
reexecutes the same storage interface with its environment cleared. Only
`HOME`, `USERPROFILE`, `TMPDIR` and the XDG data/config/cache paths are set, all
inside the new work directory. The isolated process validates that exact
environment and repeats every input/path/hash check. No internal flag bypasses
validation. On macOS the environment also contains a deterministic EUID/default
`__CF_USER_TEXT_ENCODING` value required by CoreFoundation initialization; its
inherited value is discarded. This also contains default provider-root resolution by both the
SDK owner-open and the nested delivery feed reader; it does not change the
collector's provider configuration. The working directory is the private work
parent. No helper, provider, account or transport command is invoked.

Output is JSON with codes, hashes and aggregate counts only. Raw SQLite errors,
arguments, paths, session identifiers and contents are not forwarded. A complete
receipt still says `common_cut: unqualified` and `previous_reader: not_checked`.
It means only that the selected owner/reader operation completed on that copy.
There is no native latency, runtime rollout or rollback qualification.
A nonzero-exit or crashed reexecuted child without a parseable closed refusal
reports `child_failed`, without forwarding stderr. A successful exit with
malformed stdout reports `receipt_failed`. Initial seal mismatches report
`seal_mismatch`; a source that changes or cannot be revalidated after admission
reports `source_changed`.

A future operator qualification receipt must bind the input seal SHA-256 to
the immutable helper artifact SHA-256, build provenance, source commit/tree,
exact SDK source (Git revision or registry checksum), and both Cargo lockfile
hashes. It must also establish the identity of the reexecuted child: if the
executable path can be replaced between processes, hashing that path before
invocation alone does not identify the child image. Use a verified immutable
artifact path or a separately qualified child-image witness. This command does
not verify that provenance itself. A matching History version label (including
`0.63.1`) or successful CLI JSON alone is insufficient.

`offline-qa.json` records copying, owner-open, reader-check and complete phases.
A failed or interrupted workspace must be retained as incomplete; it cannot be
reused. Retry with a different new directory and the unchanged sealed input.
There is no repair/reset or automatic cleanup. Migration can be lengthy and is
not preemptible inside the SDK; interruption affects only disposable work.
Keep inputs, failed work, SQLite temporary files and receipts private: transcript
and tool payloads can contain secrets even without dedicated credential columns.
Do not publish these files as CI artifacts.

The first implementation supports macOS and Linux. Windows and other platforms
return `unsupported_platform` before accessing paths: equivalent ACL/reparse
point/hard-link admission has not been qualified. Synthetic tests use separate
clean-environment workers and production owner-open to create their fixtures;
they do not access an installation. Native platform CI and maintainer review
remain required before use with any real offline pair.

## Conservative producer prototype

`storage snapshot-copy` is a separate, explicitly scoped maintenance producer.
Its implementation and synthetic fixtures do not approve operating on an
installed profile. It never discovers an install, opens a schema owner, migrates
source data, starts/stops a collector, changes sharing, restores files, or sends
network requests. Windows is explicitly unsupported. The early clean-environment
dispatch described above applies to this operation too; no hidden flag bypasses
admission. A matching source/SDK label or successful JSON is not qualification.

Every invocation requires all of the following, with no default source or budget:

| Argument | Required meaning |
| --- | --- |
| `--source-dir` | Existing private absolute probe-install directory containing the two databases and existing control/collector/migration locks. |
| `--reset-root` | Existing private absolute source state root; the source must be its direct `probe/<install>` child, or for a Dev build's reset root (`~/.agentworkforce/dev`) an install in the `probe.dev` beside it. |
| `--output-dir` | Missing absolute destination with an existing private parent, outside both source/reset trees. Its `<name>.incomplete` sibling must also be missing. |
| `--expected-scope-sha256` | SHA-256 of the JSON object containing production-validated config fields `version`, `site_url`, `account_id`, `workspace_id`, `org_id`, `history_url`, `delivery_account`, `job_id`, serialized by the same helper. This is an externally supplied expected scope, not account discovery. |
| `--max-source-bytes` | Positive ceiling for aggregate primary-file bytes at admission and aggregate logical bytes on the pinned database views. |
| `--max-wal-bytes` | Positive ceiling for aggregate source WAL bytes, checked between steps. |
| `--min-free-bytes` | Positive destination free-space floor, plus room for both logical databases before copying starts. |
| `--max-steps` | Positive maximum total backup steps across both databases; each step copies at most 64 SQLite pages. |
| `--max-duration-ms` | Positive original cooperative deadline, including admission, copying and sealing. |

Admission does not create/chmod source roots, primary databases or lockfiles.
It checks ownership, one-link regular files, no aliases/symlinks, private paths,
existing WAL **and** SHM files, and bounded existing config/runtime metadata.
Pending reset/sharing/sign-out/stop markers refuse admission. Scope and metadata
are rechecked throughout. Only hashes of config/runtime/reset-baseline bytes are
retained; no config, auth, token, provider or wildcard metadata copy is made.
Database payloads themselves can contain secrets and must stay private.

This is **not forensic zero-write acquisition**. After valid existing-WAL
admission, ordinary SQLite WAL/SHM bookkeeping is possible, including if the
collector closes its last connection between admission and open. Source opens
use READ_WRITE without CREATE for short fences, and separate READ_ONLY handles
for snapshots. All source connections require `NO_CKPT_ON_CLOSE`; the command
does not issue source checkpoint/truncate/journal-mode/schema operations.
Auxiliary identity disappearance/replacement or other lifecycle drift aborts;
it never manually deletes source WAL/SHM or undoes SQLite bookkeeping. A literal
zero-auxiliary-write requirement needs a different qualified owner/VFS protocol.

The lock order is existing desktop control lock, nonwaiting source-root reset
reader, then the existing sidecar migration lock. All remain held until every
source handle is closed and publication or abort finishes. No desktop lock is
reacquired while holding a reset reader. Retaining the migration lock can stall
collector maintenance; this operation promises **no fresh-session latency**.

Short SQLite IMMEDIATE fences are acquired history first, queue second. A
failed second fence releases the first. Separate read transactions materialize
actual reads while both fences are held. On those same pinned handles, the
production sidecar decoder requires source `done`, queue `ready`, matching
current-format manifests and the configured noncancelled job/account. Only
then are SQL write fences released. Existing queue renewals/ACKs may progress
while backup reads keep their original cut; copied prepared payload bytes,
leases, ACK state and privacy rows remain exactly those at that cut. This does
not authorize sending an old lease, resuming uploads, or treating the cut as
current privacy/canonical acceptance authority. A final newly pinned witness
must still agree before sealing.

Cancellation, reset intent, file identities, lifecycle metadata, WAL bytes,
available space and time are checked between backup/hash steps and before
publication. Identity checks are observations at those boundaries, not a
continuous generation witness: a temporary auxiliary-file gap can disappear
before a later check, including through inode reuse. A persistent changed
identity at a guard check is refused; owner close alone does not prove that
condition. This prototype does not establish lifecycle/ABA continuity. There is no
hard preemption of stalled SQLite/VFS/fsync calls, and source WAL growth is
bounded by observation, not a disk reservation. Parent cancellation signals
only its own unreaped child. After a two-second cooperative grace it attempts
SIGKILL if that child remains unreaped, then waits; this cannot guarantee
preemption/reaping of uninterruptible kernel or VFS work. No supplied PID or
service control exists. A flag arriving after the child exit was observed does
not revoke that result; a request forwarded while it was pending remains a
cancellation, even if the child later exits successfully. All lifetime locks remain until source handles close on success/abort.

Copies are normalized to standalone files only at the destination. Source
SQLite files are never opened as raw files or hashed while SQLite handles are
active; the receipt uses stat identities. After destination connections close,
bounded hashing produces the strict `pair/` input accepted by `inspect-copy`
and `migrate-copy`. Files and directories are fsynced; the pair seal is last
inside the pair. A fresh final directory is atomically reserved without
overwriting existing output. The staged pair remains private `0700` until moved
there; macOS cannot rename a sealed `0500` directory. The pair is then changed
to `0500` and synced. Its outer receipt is moved last, followed by directory
fsyncs. The output container remains private `0700`. Publication can fail partway; an
existing output or `.incomplete` directory is never reused or cleaned up.
Once publication and its fsyncs succeed, late budget/cancellation flags do not
retroactively turn that committed outcome into a refusal. Real publication
errors still refuse (including `publication_uncertain`) and require a new
private output path; no failed workspace is repaired or reused.

The on-disk outer receipt remains `prepared` and
`qualification: unqualified_offline_copy`. Only the successful command result
says `complete`; lost/error output or partial publication never becomes success
from a file's presence. A failure after final pair permissions are set can leave
a structurally valid **unqualified** inner pair that `inspect-copy` accepts;
that reader checks bytes, not producer completion or product common-cut proof.
No failed-publication rollback or atomic qualification is promised. Even Exit0 requires the immutable input/helper/source/
SDK/lockfile/child-image provenance binding above. The receipt explicitly leaves
the previous reader unchecked. Product-native common-cut review, real installed
provenance, native CI, the actual old reader and approved operator procedure
remain separate gates. There is no rollback, release, upload or 30/60-second
qualification from this prototype.
