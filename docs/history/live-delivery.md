# Hot capture delivery during historical backlog

An additional delivery lane sends hot captures at once, so other people and
other computers see new activity as it happens. It is on by default in the
shared Desktop core on macOS, Linux and Windows.
`AGENT_RELAY_PROBE_LIVE_DELIVERY=0` turns it off; any other value leaves it on.

The historical job continues to scan and send every change under its existing
selection. A hot capture also records an exact feed span for a separate durable
attempt. Its internal job row has an independent lease and retry state, while
its wire destination, account, mapping, generation and origin remain those of
the parent. Revisions retain their existing origin and `revision_base`, so an
older historical upsert cannot supersede a newer live revision or tombstone
at a receiver enforcing the existing revision contract. Extra delivery is
deliberate at-least-once behavior; receivers must remain idempotent.

Hot spans follow watcher/recent-poll acquisition in automatic modes and
authorized member hydration in selected mode. Hot capture is scheduling
evidence, not proof that a native session was just created: an old transcript
being edited can also be hot. Native creation-to-read and creation-to-summary
acceptance must use a separately observed native creation timestamp.
The span uses feed boundaries around capture; concurrent capture can contribute
other authorized feed changes to that redundant attempt. It is not per-record
native creation provenance.

## Durability and privacy

An open span is recorded before capture. Every returned capture attempt seals
its end, including a no-op or an error after a committed prefix; empty spans
are removed.
After a crash, a new process seals an earlier process's open obligation against
the current feed head. A failed completion write remains recoverable; capture
and the historical parent retain full coverage if the urgency queue is
unavailable. Feed replacement clears span positions through the existing
restart operation and preserves the normal monotonic revision-base behavior.
The existing migration restart that retains prepared bodies still retains
their exact bytes and batch identities. Adjacent or overlapping sealed spans
coalesce without bridging unobserved historical gaps or changing prepared
requests.

Each span cursor advances in the same transaction that stores its batch,
scrub quarantine, or policy hold. Prepared requests, exact-byte dispatch
checks, lease keepalive, receipt validation, failures, conflict isolation and
ownership holds use the existing delivery worker. No receiver result becomes
an acknowledgement without the existing acceptance proof. Parent exclusions,
folder privacy, selected membership and the operator's oops window remain
effective at preparation and immediately before dispatch. Exhausting the last
hot span skips only feed scanning: held copies and eligible scrub quarantine
retries still pass through those same preparation gates. Revocation cannot
retract an already dispatched request, as with ordinary delivery.

The parent alone proves contiguous historical coverage. Its acknowledged
cursor never incorporates a child's receipt. Retention ignores redundant
children and uses the parent's existing conservative floor, including selected
backfill gaps. Each child receipt describes its own immutable request; its
sparse scheduling position is not a full-feed coverage claim.
The child's stored `acknowledged_cursor` remains zero, including when an older
helper records its receipt. Exact batch receipts and per-span cursors persist
independently of that full-feed coverage field.
An unprepared hot span can retire once the existing conservative full-coverage
floor proves its contents already uploaded. Immutable pending requests remain
intact, even when another lane already delivered their revisions.

Parent pause, block and cancellation fence the child atomically. Resuming
restores its earlier state, including an independent block. Explicit parent
retry also retries the child. Cancellation clears child pending bodies,
policy holds, quarantine, conflict attempts and urgency spans. The parent
status exposes separate `live_lane` counts, retry deadline and failure; it
does not add duplicate attempts to the parent's historical counters.

## Schema and older helpers

The change adds two tables to `delivery-queue.db`:

* `delivery_live_lanes`: parent/internal job relation and suspended state.
* `delivery_live_ranges`: feed epoch, start/end, cursor and capture-process
  nonce. An unsealed end records a durable capture obligation.

It adds an index on range job/order and nine triggers: refusal of a sparse
receipt as contiguous coverage, parent-state propagation,
child activation refusal, selected-mode propagation, and member insert,
update and delete propagation, plus refusal of child membership changes that
the parent has not authorized. Existing table columns, wire formats, sidecar
format version and prepared bodies are unchanged. Internal row index identity
is distinct; its stored wire configuration retains the parent's instance.

Selected membership is mirrored into the existing normalized session-job
tables so an older helper also sees a selected child. New dispatch additionally
reads the parent's current membership through the shared consent gate. An older
helper can read this additive schema without a one-way build gate. It may show
the internal job separately or drain redundant work without hot priority, but
the parent's full historical coverage remains authoritative. Its conservative
minimum upload floor cannot exceed the parent's floor. The SQL propagation
triggers apply to its parent pause/cancel and membership writes as well.
An older helper may conservatively hold pruning at zero because the redundant
child cannot prove full coverage. The new helper ignores that redundant child
when computing the parent's retention floor.

## Scheduling and qualification limits

The live worker has one request in flight, one prepare/send attempt per turn
and a 20-second request budget. A capture that stored something starts the next
turn at once; otherwise a turn runs every half second, for retries and ranges an
earlier process left. While the lane works, a caught-up historical pass runs at
most every five seconds (or the workspace policy's longer gap), so the redundant
copy goes out in fewer, larger batches. If a turn fails, or the lane is paused,
blocked or withheld, historical passes return to their usual pace at once.
Normal stored retry deadlines still apply. Newer hot spans get the next
preparation turn; an immutable unresolved request retains its normal retry
ownership. The historical worker keeps its own budget and makes independent
progress. Batches retain the existing bootstrap record/byte pacing; a single
large record retains the existing per-record content bound. Selection and
pending work remain durable, with bounded per-turn reads and payload memory.

Compaction requires exclusive maintenance access across both delivery lanes.
Once requested between historical passes, compaction closes admission to new
passes in both lanes until existing sends drain. Lock acquisition remains a
nonblocking attempt; no waiting writer queues behind a historical network
request. Existing sends and compaction itself can still delay delivery;
capture/maintenance boundaries are cooperative, not hard realtime.

The direct-upload transport can PUT and poll one batch while another admission
request is pending. The client transport test exercises the real receiver,
encoding, credentials protocol, PUT and queued acknowledgement against a local
concurrent fixture. That fixture deliberately admits fresh work and therefore
does **not** prove production admission fairness. A backend that serializes a
workspace or always chooses the oldest batch within an origin can still block
the new lane. Its per-origin selection, in-flight limits, receipt waits and
commit-to-index path require separate qualification before activation.
The existing receiver can also fall back to legacy POST when Control declines
direct upload, and acquisition-bearing requests are not direct-upload eligible.
Those transport and acquisition guards remain unchanged. Qualification must
cover the actual native providers' eligibility and the selected backend route;
the concurrent direct-upload fixture does not qualify a fallback route.

The ignored `captured_hot_work_progresses_during_a_blocked_1_2_gb_historical_send`
experiment writes 1.2 GB of synthetic historical payload on the caller's build
storage. It measures captured-feed-to-local-receipt latency while a synthetic
historical receiver is blocked, then verifies historical progress. This is a
component measurement; it does not prove native capture, real S3 admission,
or how soon a viewer sees the activity.
