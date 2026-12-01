# Offline pair snapshot proposal

This is a source-only feasibility assessment, not an implemented command or a
live operating procedure. It does not qualify SDK-store compatibility,
old-reader recovery, in-place rollback, or native capture/upload/summary latency.
App maintainers must decide protocol and implementation placement, then use the
normal review and CI process. This document does not request an additional paid
review round or approve implementation, installation, activation, or restore.

## Source basis

The lifecycle map was inspected at App
[`307457c58007167718681568133a388b99d49412`](https://github.com/AgentWorkforce/relay-app/tree/307457c58007167718681568133a388b99d49412)
and compared with
[`8ae621181abc671bdda14cf964c5897a7c50f568`](https://github.com/AgentWorkforce/relay-app/tree/8ae621181abc671bdda14cf964c5897a7c50f568).
The `desktop-core/src/history` subtree is identical between these revisions;
line references below are pinned to the former. The separately reviewed
[offline inspect/migrate-copy change](https://github.com/AgentWorkforce/relay-app/commit/23762dfb3c764a6907bb4dc3aab2758c68786333)
remains separate and implements no running-profile snapshot producer.

The inspected SDK source is
[`d37ff6a83bae447004e1c8d61844dc9f0f35829b`](https://github.com/AgentWorkforce/relayhistory/tree/d37ff6a83bae447004e1c8d61844dc9f0f35829b).
Compatibility with the published registry package and installed SDK family
requires separate History maintainer qualification. The same nominal `0.63.1`
version is insufficient.

The six critical fence/reset/recovery files listed below are also blob-identical
between App
[`4fc6d237c36ca69ed0156cd9d7258ed61b2aa0b1`](https://github.com/AgentWorkforce/relay-app/tree/4fc6d237c36ca69ed0156cd9d7258ed61b2aa0b1)
and `307457c58007167718681568133a388b99d49412`:

- `desktop-core/src/history/history_access.rs`
- `desktop-core/src/history/probe/session_reset.rs`
- `desktop-core/src/history/probe/bridge.rs`
- `desktop-core/src/history/probe/reclaim.rs`
- `desktop-core/src/history/delivery/sidecar/migration.rs`
- `desktop-core/src/history/delivery_status/claims.rs`

That narrows a source-contract difference only. It does not qualify installed
binary bytes, a running process, actual stores, or old-SDK compatibility.

## Recommendation

Implement a **point-in-time pair snapshot producer**, separately from restore.
Reuse existing control/reset fences, and retain them through completion or
abort. Do not stop the collector, run setup/recovery, clear leases or start any
account/provider/network path. Take both SQLite write fences only long enough
to pin separate read-only snapshots and read bounded identity/phase witnesses.
Back up through those retained handles; release ordinary SQLite writer fences
before copying. A successful output remains an offline QA/recovery *input*, not
authority to resume uploads or an in-place rollback approval.

The smallest conservative running-profile patch should retain **desktop.lock
and a global reset-reader lease for the whole copy**. Releasing desktop.lock
immediately after pinning is not justified by the SQLite proof: sharing,
disconnect, setup and reclaim also mutate out-of-DB scope/selection metadata.
Holding desktop.lock queues blocking sharing requests and makes other controls
report busy. This must be an explicit bounded maintenance operation, with user
cancellation and finite copy/WAL/space budgets; App maintainers must accept that behavior.
If immediate privacy/control admission during a large copy is required, add a
cooperative control-intent/abort handshake at the existing two control-lock
helpers as a separately reviewed extension. Do not silently drop the lifetime
fence to get a successful benchmark.

The existing shared reset lease protects DB unlink/recreation, not all ordinary
SQL mutations. Its explicit root must be the source installation's shared reset root,
not a disposable worker's HOME: the offline CLI's private HOME intentionally points
to its working copy. Use `history_access::try_reader(source_reset_root)`, never the home-based
`session_reset::reader_lock()` blindly. Validate reset-root/install layout and
explicit nonsecret scope before any DB open. No credential lookup is needed.

**Existing-path admission is a prerequisite, not an implicit repair.**
[`bridge::control_lock`](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/bridge.rs#L114)
calls `private_directory`, and
[`history_access::file`](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/history_access.rs#L18)
can create directories/lock files and change root permissions. Validate the
existing source and reset roots, expected scope, identities, supported layout,
permissions and absence of aliases before any such helper. Validation alone
does not make those helpers side effect free: reuse their exact lock paths and
ordering through a nonmutating existing-path admission helper if necessary.
The producer must refuse missing or aliased input, not create an installation or
fix source permissions. Any permitted lock-file creation must be an explicit,
reviewed protocol choice, never a side effect of invalid input.

**Source SQLite admission is not a zero-write forensic interface.** The producer must not create missing primary databases, source installation directories or lock files, or repair source permissions. After valid existing-WAL admission, standard SQLite VFS operations may create or rebuild WAL/SHM if connection lifetime changes. Record that possibility, recheck lifecycle and file identity, and abort without a completion seal on drift; never unlink source auxiliary files to hide it. Source owner-open, schema/data/lease/policy mutation, journal-mode changes and explicit checkpoint/truncate are outside this protocol. The prototype must configure and test per-connection no-checkpoint-on-close. A literal guarantee of no auxiliary-file creation would require a separately qualified VFS or cooperative owner-handle protocol; it is not established here.

## Exact writer and lock map

App paths in this table are relative to `desktop-core/src/history/`. Source
links pin the inspected revision; abbreviated later line references stay in the
same file unless another path is named.

| Owner/path and line | Writes/lifecycle | Existing protection and snapshot implication |
|---|---|---|
| [probe.rs:456](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe.rs#L456) setup; 653 with_collector; 353 lock | Authenticated setup/reconnect can migrate/create DBs and rewrite config/selection. Older build refuses a newer last-run release even if stopped. | desktop setup lock precedes collector takeover/collector.lock. Snapshot never calls setup; retain desktop lock to exclude this path. Do not weaken newer-build refusal. |
| [probe/bridge.rs:114](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/bridge.rs#L114) control_lock, 144 setup_lock, 159 wait_for_control_lock | Per-install desktop.lock; nonblocking controls, bounded setup wait of 600 seconds, blocking sharing helper. | Retain existing control guard throughout copy in minimal patch. It is not the SQLite/worker lease lock. |
| [bridge.rs:354](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/bridge.rs#L354) start; 384 replacement handoff; 859 disconnect; 883 signed-out rename | Start/replacement and sign-out can change runtime/config/stages/credential state. Disconnect keeps journal/jobs/ACKs but renames config as a sign-out fence. | All normal entry paths serialize on desktop.lock; disconnect also stops collector and owns collector.lock. Snapshot must not restore signed-out config, credentials or runtime PID claims. |
| [bridge.rs:646](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/bridge.rs#L646) change_with_cloud; 775 recover; 800 apply_plan | Sharing/deletion has durable sharing-change.json, Cloud consent side effects, queue job generations/exclusions and config/selected/deleted files. | desktop->stop_for_change->collector; recover contract explicitly requires desktop+collector. Refuse any pending plan before snapshot. Preserve private metadata at the pinned cut; never replay a plan from the snapshot command. |
| [session_reset.rs:82](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/session_reset.rs#L82) reset_mode; 129 reset_stopped; 197 recover; 234 recover_with; 248-256 unlink; 302 remove_database | Real production path removes BOTH DBs and their WAL/SHM, plus reader/preview stores; creates new DB/job and reset baseline. Cloud reset precedes local replacement. | desktop->stop collector->collector.lock->global reset writer. Recovery also takes exclusive reset access. A shared reset lease must outlive every pinned handle/backup; SQLite locks alone cannot protect path unlink/recreation. |
| [history_access.rs:33](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/history_access.rs#L33) reader; 45 try_reader; 56 writer; 67 reset_requested | Global session-reset-intent.lock and session-reset.lock; writer advertises intent before waiting for caches/readers. | Use nonblocking try_reader before opening SQLite; retain access through copy. Poll reset intent between bounded steps and abort/release promptly. Never wait for desktop.lock while holding reset-reader: reset can hold desktop while waiting for that reader. |
| [collector.rs:805](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/collector.rs#L805) run lifetime; 837 ready announcement; 906 capture join | Collector owns collector.lock until capture and delivery stop; runtime ready is written BEFORE schema open can finish/fail. | Collector lock/ready alone proves neither DB pair readiness nor all writers quiescent. Snapshot must inspect actual same-cut phase witnesses; do not acquire collector.lock against the running owner. |
| [collector.rs:720](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/collector.rs#L720) stop; 723 stop_for_change; 742 stop_with_timeout | stop.json is generation-scoped; plain stop has a 45-second wait, sharing change waits for safe completion, replacement has a 10-minute handoff. | A plain stop is not a desktop-lock-based fence. Observe stop/runtime generation at cut and completion; abort on lifecycle change. Never invoke stop from snapshot or claim timeout means process ended. |
| [delivery/database.rs:7](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/delivery/database.rs#L7) open_for_capture; 170 open_db; 187 open_control_db; 213 readonly | Owner first calls writable SDK open, then sidecar migration/init; control open can create a missing DB and initializes queue schema. | Never call owner/control open on snapshot source, including preflight. Source handles must be existing-file RW-no-create for short lock fences and separate RO handles; missing/unrecognized source refuses. |
| [delivery/sidecar/migration.rs:306](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/delivery/sidecar/migration.rs#L306) migration_lock; 332 open_initialized; 363 open_queue; 270 remove_source | Independent delivery-queue.migration-lock spans freeze/copy/source SQL removal/upgrading/ready. Source removal DROPs SQL tables/triggers, not DB files. Queue creation occurs if absent in an allowed phase. | Short pin section must coordinate with this exact lock, not a new parallel lock name. Require source done + queue ready + identical manifest/version, both files already present. Never recover frozen/copied/upgrading phases just to take a snapshot. |
| [delivery/sidecar.rs:66](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/delivery/sidecar.rs#L66) state; 194 open; 157 attach;database.rs:70 DatabaseIdentity | Current readonly API verifies ready/done same manifest and identity; it opens additional handles/attaches evidence. | Add a transaction-bound readonly witness helper inside sidecar accepting the ALREADY PINNED two connections; do not use fresh later reads as the snapshot witness. Metadata stat identities avoid raw file open/close dropping POSIX DB locks. |
| [probe/history.rs:59](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/history.rs#L59) open;capture/incremental/discovery;live.rs:637 membership;remote_sources.rs:611 observations | SDK writable opens, sync/hydrate/discover and remote observation writes. | Collector ownership plus SDK sweep/per-session locks; discover/hydrate do NOT all share SyncRunLock. Dual SQLite write fences serialize actual DB commits for pin; SyncRunLock alone is insufficient. Snapshot never invokes capture/sync/hydrate. |
| [delivery/worker/session.rs:22](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/delivery/worker/session.rs#L22) open; 81 connection | Persistent main and keepalive connections; detects schema/history identity replacement and stops if queue identity changes. | Validations are liveness guards, not a common snapshot fence. Do not trigger replacement/reopen or run DrainSession from snapshot. |
| [delivery.rs:1351](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/delivery.rs#L1351) claim; 1691 renew; 1827 acknowledge; 2241 pause; 2250 cancel; 2417 compaction; 2439 decommission | Queue lease/fence, ACK/cursors, immutable prepared bytes, retries/quarantine and privacy/member state. | Normal short queue transactions; keeper is a separate connection/thread. No desktop.lock in renewal. Keep both DB writer holds short; do not hold them through large backup or alter leases/ACKs. |
| [delivery/worker.rs:308](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/delivery/worker.rs#L308) busy timeout; 1171 keep_alive | Lease renewal waits 5–2000 ms depending lease, uses fence checks, does not infer lost claim solely from elapsed expiry. | Releasing DB writer fences while retaining RO snapshots allows renewals; retaining desktop/reset-reader does not itself hold that SQLite writer lock. Actual product integration still must prove keepalive/ACK progress. |
| [collector/delivery_loop.rs:18](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/collector/delivery_loop.rs#L18), 100, 138;maintenance.rs:17, 28 | History/live drains share process-local RwLock maintenance admission; compaction closes reads and attempts write permit. | This is not a cross-process snapshot/replacement fence. Snapshot must not take it across backup; no delivery/capture fairness changes in this patch. |
| [probe/history.rs:309](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/history.rs#L309) compact;SDK diagnostics.rs:498, 521, 573-577 | SyncRunLock + SQLite IMMEDIATE for FTS merge, VACUUM rewrite in place, WAL truncation. | SDK comments explicitly say hydrate/discover do not share sync lock. Read snapshots retain WAL; compaction may be refused/delayed. Do not assert actual VACUUM/DDL interaction qualified by the current toy UPDATE proof. Add integration cases before live use. |
| [retention.rs:119](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/retention.rs#L119) maintain; 143 run; 179 publish; 265 evict; 379 upload_floor | Collector publishes SDK retention ACK floor and evicts in bounded transactions; external retention-consumer generation metadata is persisted separately. | Runs between local drains under process maintenance; no universal desktop lock. Keep queue/evidence cut coherent; do not invent a higher retention floor or release unresolved history. |
| [history_retention.rs:100](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/history_retention.rs#L100) store; 138 apply | Core settings writes SDK retention policy directly; uses uploader reset-reader lifecycle, not desktop.lock. Own preference JSON may be separate. | Shared reset fence does not freeze this SQL writer. Snapshot reflects DB state at the pinned cut only; an external settings cache is not an atomic third store and cannot be called consistent/restorable without further protocol. |
| [delivery/exclusions.rs:33](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/delivery/exclusions.rs#L33), 51;policy.rs:4, 44;remote_sources/withhold.rs:12 | Explicit/folder policy exclusions and memberships; policy revision is projection invalidation for three queue tables. | NOT a universal privacy/incarnation/restore fence: does not cover every job/config/scrub/retention/external-policy transition. Preserve all snapshot bytes; do not treat one revision as permission to replay old prepared data. |
| [probe/reclaim.rs:169](https://github.com/AgentWorkforce/relay-app/blob/307457c58007167718681568133a388b99d49412/desktop-core/src/history/probe/reclaim.rs#L169) release; 179 reclaim_install; 192-195 locks | Reclaims decommissioned receipt rows through real owner-open, records file/WAL stamps in reclaimed_v2.json; retains origin and exclusions. | desktop->collector; no production DB-file unlink was found here. Snapshot lifetime desktop lock excludes it. Test-only DB renames in live/worker fixtures are NOT production writers. |

SDK anchors (relative to `crates/ai-hist/src/` at the pinned SDK revision):
[`SessionStore::open`, session_store.rs:614](https://github.com/AgentWorkforce/relayhistory/blob/d37ff6a83bae447004e1c8d61844dc9f0f35829b/crates/ai-hist/src/session_store.rs#L614)
chooses writable migration vs
strict readonly schema checks; `store.rs:1070` `init_db_once` performs IMMEDIATE and
rechecks under lock. `session_store/sync.rs:124` and `ingest.rs:2518/2529` use <db>.sync.lock.
`forget.rs:197/216` forget holds SyncRunLock, then SDK open and batched transactions;
`forget.rs:254` compact calls diagnostics compact. `retention/maintenance.rs:24/37`
uses sync lock plus IMMEDIATE. None is an App directory-reset lock.

## Proposed patch seams (NOT implemented)

1. New `storage_maintenance/snapshot.rs` and tests; extend only the explicit early
   storage subcommand. Proposed interface (not an available command): `snapshot-copy` with absolute source,
   explicit validated source reset-root/scope fingerprint, fresh private output,
   and mandatory byte/WAL/space/time budgets. No source owner-open, auth/profile
   startup or process controls. Current inspect/migrate-copy behavior unchanged.
2. Validate the existing source/reset roots, scope and nonaliased layout before
   invoking any helper that creates paths or adjusts permissions. Add minimal
   RAII admission in `probe/bridge` or a new lifecycle helper, reusing the
   existing `desktop.lock` semantics. Acquire desktop try-lock, then reset
   try-reader on source reset root, then existing sidecar migration lock. Do not
   wait while retaining a reverse-order lock. Failure releases everything and
   leaves no completion seal. App maintainers should decide bounded
   control-intent abort UX before accepting a long running-profile operation.
3. Add sidecar readonly snapshot_witness(historyRO,queueRO), reusing private
   Manifest parsing/version/phase/equality; expose existing migration-lock guard
   through one crate-private API. No copied schema/phase/SQL migration logic.
   No new schema migration, SDK pin, global format bump or callback in capture.
4. Open source DBs without CREATE, validate no aliases and stat identities;
   refuse pending sharing/reset/replacement/sign-out and unsupported pair state.
   Open all SQLite handles needed before pin; acquire bounded history then queue
   IMMEDIATE fences. Pin separate RO BEGINs with materialized bounded reads;
   read matching done/ready manifest and both identities/schema witnesses at
   that cut. READY runtime marker is never sufficient. Do not scan payloads,
   count whole history or hash source DB files while writer fences are held.
5. Release the two SQL writer transactions. The migration lock MAY release
   after the same-cut witness only if the source owner accepts this exact
   source-bound rule: subsequent supported schema/sidecar operations are
   in-place and both files remain protected from reset/replacement by retained
   desktop/reset lifetime fences. The pinned App source removes SQL objects,
   not DB inodes, in migration. If that contract is not accepted, retain it and
   explicitly qualify the resulting owner-open/capture deferrals; do not claim
   running-profile freshness. This is an owner decision, not proved here.
6. Keep desktop + reset-reader until all backups/handles finish or abort. Back
   up the pinned RO handles incrementally into new mode-0600 destinations; check
   reset/stop/lifecycle intent, source identities and private disk/WAL budgets
   between steps. Metadata read failure aborts, never zero. Do not raw-open/
   close source SQLite files to hash while their locks are active; hash finished
   destination files after SQLite closes. DONE is mandatory for each backup.
7. Under the retained control guard, recheck source identity, pending markers,
   claim/startup/release metadata and expected scope. If changed/unknown,
   produce only incomplete diagnostics, not a qualified completion seal. Source
   data changes after the pinned cut are normal; compare only the defined lifecycle/header
   evidence, not a full changing DB hash. Close ROs, then release reset/control.
8. Fsync completed files and containing directories, publish a final manifest
   atomically, with per-file bytes/hash, pin/complete timestamps, phase/witness
   digests, exact producer/source/SDK/lock provenance, scope fingerprint and
   explicit qualification dimensions. A partial/aborted output is never reused.
   A separate pair-only directory can retain the offline CLI's strict three-file
   envelope; recovery metadata lives in a private outer bundle. Until the native
   protocol/owner tests qualify it, the envelope remains unqualified_offline_copy.

## Recovery bundle metadata and authority limits

Record the actual immutable producer helper hash/source/tree/SDK source, both
Cargo lock hashes and actual child image identity (the referenced offline CLI
docs already require this). Separately record observed source collector runtime.json:
startup ID/PID/ready/version/revision plus collector-lock ownership evidence.
A PID or JSON claim alone is not verified live-image provenance. Normal setup
refuses a newer last-run release; normal start refuses a LIVE newer claim.
Never rewrite these records or bypass those guards to make an old binary run.

Both database file identities, phase/manifest digests and format versions must
be bound to the same cut; user_version/schema cookie is not an SDK compatibility
version. Record original scope/config and privacy-selection metadata privately
from an explicit whitelist (config.json, selected/deleted-upload metadata,
reset baseline and relevant retention-consumer witness), including explicit
absence/pending-state markers. Do not wildcard-copy config directories. The
config schema contains scope identifiers and PII; it is not a credential file,
but remains private. Exclude *.auth.json, tokens, provider credentials,
Keychain material, client profiles and auth headers entirely. Queue payload,
prepared body and quarantine data can incidentally contain secrets: all backup
bytes stay private mode-0600 and are never CI/public artifacts.

External operator/workspace/scrub/retention preferences are not made atomic by
two SQLite locks. Record only defined provenance and limits; require current
privacy/authority validation before any future upload resumption. This producer
must expose no restore/activate operation. Copy-only old-reader QA is distinct
from an in-place installation rollback, including release/claim files, cursor
ordering and destination authority.

An HTTP send can be in flight at the pinned cut; the server may accept it before local ACK
commits. The captured queue MUST keep exact batch/revision/prepared bytes,
worker/fence/lease/member cursors, exclusions/quarantine and retention floors.
Do not clear leases, synthesize contiguous ACK, cancel records or regenerate
wire bytes. A later retry relies on the existing receiver idempotency/authority
protocol; a snapshot is not canonical server acceptance evidence. No live send,
replay, revoke, model generation or credential operation belongs in this command.

## Required normal owner tests before any live procedure

- Real App sidecar/SDK fixture: same pinned pair phase/manifest/identity cut,
  old source readonly capture WITHOUT candidate migration, and current owner-open
  only in disposable work. The referenced copied-store QA exercises only that latter
  owner-open portion; it does not qualify this proposed producer.
- Concurrent capture, ACK and keeper continue after short SQL fences release;
  preserved unresolved/prepared bytes, source-specific ACK ranges, exclusions,
  retention floor and epochs remain exact. No deadline-only lease clearing.
- Reset/recovery attempts unlink/recreate while snapshot holds lifetime reset
  lease; no path replacement, bounded abort on intent, no deadlock. Explicitly
  test desktop->reset ordering and never blocking desktop reacquisition while
  holding a reset reader. Include another install sharing the global reset root.
- Setup/reconnect/sign-out/sharing/reclaim/newer-build replacement are refused or
  queued under the defined control contract; stop/claim drift invalidates seal.
- In-place schema open, sidecar phase transition and VACUUM during pin/copy:
  either permitted old pinned cut with accepted protocol, or typed abort, never
  a mixed phase, automatic live migration or hidden capture starvation.
- Core retention/settings and folder/operator-policy changes show why one queue
  policy revision cannot certify all privacy/restore state. Missing/changed
  authority remains incomplete and upload resumption absent.
- Partial second fence, missing/extra/WAL/source alias, file replacement, phase
  mismatch, full disk, byte/WAL/time budgets, cancellation/crash at each stage,
  manifest write failure: no complete seal; all guards/ROs release, source bytes
  unchanged and retry uses a new output. VFS calls remain nonpreemptible unless
  a separately qualified cancellation design proves otherwise.
- Exact old registry reader vs the pinned Git SDK candidate on pristine/working copies,
  reopen after process exit, equal-timestamp/cursor anchors and release/claim
  startup refusal are the History/App-owned matrix, not this source audit.

## Evidence and remaining qualification

An author-run, SQLite-only synthetic mechanics check passed four of four cases.
It demonstrated pinned read-only backups after releasing ordinary SQLite writer
transactions in toy fixtures. It did not read, lock, copy, restore, or roll back
an actual App store. It proves none of the lifecycle fences, running-profile
fairness, real schema/sidecar migration, VACUUM behavior, or recovery authority
required above. Its private fixtures and logs are not part of this document.

This assessment and its packaging performed no live-store operation, credential
access, cloud action, permission change, release, or restore. No product tests
were run for this documentation-only change. Normal owner qualification must
cover the proposed producer, exact installed/source/SDK matrix, concurrency and
failure cases before a live procedure exists. The App and History maintainers
own that protocol and implementation decision; the existing offline copied-store
QA remains narrower.

## Related source handoffs

These two published review branches share base
`307457c58007167718681568133a388b99d49412`. The exact changed paths below come
from `git diff --name-only <base> <commit>` for each immutable pin. Their only
common changed path is `CHANGELOG.md`; integration must preserve both entries.

### Offline copied-store QA harness

- Branch: `review/codex-alpha-offline-storage-qa-307`
- Commit: [`23762dfb3c764a6907bb4dc3aab2758c68786333`](https://github.com/AgentWorkforce/relay-app/commit/23762dfb3c764a6907bb4dc3aab2758c68786333)
- Tree: `792f95c063abf4dc103720e3b4eaee1578618ee2`
- Base: `307457c58007167718681568133a388b99d49412`

Changed paths:

```text
CHANGELOG.md
desktop-core/src/bin/agent-relay-desktop-probe.rs
desktop-core/src/history.rs
desktop-core/src/history/storage_maintenance.rs
desktop-core/src/history/storage_maintenance/files.rs
desktop-core/src/history/storage_maintenance/tests.rs
docs/offline-storage-qa.md
```

The author reports 11 focused Rust tests passed, with quality/source guards.
Independent read-only source review reported no material blocker on the
production/test tree `2c864d201d4812f820b92d5bf78e7b9dc85d812f`;
the published tree adds a separately checked documentation-only follow-up.
The reviewer inspected the test source but did not execute those tests.
This supports the narrow copied-store QA interface, not a live common-cut
producer, previous-reader compatibility, restore, or upload resumption.

### Bounded caller fairness

- Branch: `review/codex-desktop-caller-fairness-main307`
- Commit: [`a31b43b0d1676f04437e1a4ed985bf1550bb2f52`](https://github.com/AgentWorkforce/relay-app/commit/a31b43b0d1676f04437e1a4ed985bf1550bb2f52)
- Tree: `aa2978f726cfcde85ad90e2b61894e78a407fef3`
- Base: `307457c58007167718681568133a388b99d49412`

Changed paths:

```text
CHANGELOG.md
desktop-core/src/history/probe/history/incremental.rs
desktop-core/src/history/probe/live/broad.rs
desktop-core/src/history/probe/live/broad/caller_fairness_tests.rs
desktop-core/src/history/probe/live/broad/selection.rs
desktop-core/src/history/probe/live/broad/shallow_capture_tests.rs
desktop-core/src/history/probe/live/watching.rs
```

The author reports 55 focused Rust tests passed, with quality/source guards;
three real-SDK failure/fairness regressions were observed failing before the
repair and passing afterward. Independent read-only source review reported no
material blocker on this exact commit/tree, without rerunning the tests.
Count-bounded grants and durable-head wakeups do not establish a wall-clock
bound, upload acknowledgement, or the 30-second/60-second latency targets.

### Current-main and qualification boundary

At the 2026-12-01 source handoff, primary App main was observed at
`35123f446fb0fd5f7119c8ce4a46c820271b2bc0`, whose parent is
`8ae621181abc671bdda14cf964c5897a7c50f568`. The relevant
`desktop-core/src/history`, `desktop-core/src/history.rs`, and
`desktop-core/src/bin/agent-relay-desktop-probe.rs` paths have no difference
from the shared base to that main pin. This document itself stays based on
`8ae621181abc671bdda14cf964c5897a7c50f568`; neither feature branch is rebased here.

Local Swift test execution was unavailable because the selected Command Line Tools toolchain lacks XCTest; GTK validation was also unavailable. Normal maintainer
review, full local CI and hosted native gates remain pending. The owner must
produce a current-main rebased review ref and qualify its exact final tree;
author tests and supporting source ACKs do not automatically transfer to a new
landing tree, installed artifact, running profile, or staging acceptance.
