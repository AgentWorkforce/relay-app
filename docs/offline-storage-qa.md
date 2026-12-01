# Offline storage qualification

`agent-relay-probe storage inspect-copy` and `storage migrate-copy` operate on
explicit, sealed **offline copies**. They do not discover an install, read an
account, start a collector, capture providers, or send uploads. Both commands
copy the inputs to a new private working directory. `inspect-copy` checks the
current SDK reader and the production sidecar ready/done manifest relationship
there; `migrate-copy` first runs the collector's actual `delivery::open_db`
schema-owner path there, under its own collector lock. It does not reproduce
migration SQL. Ordinary collector and control behavior is unchanged.

This is a qualification tool, **not a live snapshot or rollback procedure**.
No command in this interface fences live writers, creates a snapshot, seals an
input pair, replaces an installed store, or certifies an older build's reader.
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
