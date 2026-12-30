# Preparing a reviewed change for landing

The optional queue prepares one squash at a time on the lead host. It leaves
the decision and push to the maintainer under the [existing workflow](maintainer-workflow.md).
It never pushes main, edits the author's branch, grants a review, changes
the release policy or publishes an artifact. It requires no new service or key.

## Start a batch

Use a trusted, dedicated full clone of relay-app on the lead host, with the
reviewed script from main, Git 2.40+ and Python 3.10+. Use the same clone and
account throughout. Do not run the script from a submitted change. Use the
existing host credentials and build admission. Run one foreground consumer
instead of a chain of waiting systemd units.

After the independent review and blocker checks, copy the original review
base, reviewed head, round reference and final squash message from the
maintainer's records. Include all release and co-author
trailers from the source commits. Never infer a declaration from the title.
Check author holds before enqueueing. The round reference is
a label supplied by the lead and carries no authority.

```sh
python3 scripts/landing-queue.py enqueue --branch review/example-fix \
  --head "$REVIEWED_HEAD" --base "$REVIEW_BASE" --review "$ROUND" \
  --message "$SQUASH_MESSAGE_FILE"
python3 scripts/landing-queue.py run --follow
```

Repeat enqueue for each reviewed change. Use `status` for the saved queue,
or `run` for one pass. During a long check you can enqueue another change
or withdraw one. The consumer checks only the first entry. CI blocks that consumer.
It rechecks remote pins when CI returns, then waits 60 seconds between
passes while watching for the checked commit to reach main.
A moved main invalidates the build and triggers fresh composition and CI.
An author push, ambiguous base, merge commit in the topic, or changed flows
requires maintainer attention. Flow changes retain their separate admission.
The consumer exits on an empty queue or a blocked decision.

## What the lead verifies

The script composes the reviewed delta onto current main using Git's merge
engine and makes a single commit with that parent and the supplied message.
Its identity persists in the queue before pushing
`review/queue-<candidate>-rebased`. Repeated checks of that entry reuse the
same SHA. A new entry may have a different committer timestamp. The final
driver receives the full candidate SHA with `--ci-only --final`. The driver
continues to select the lanes and enforce the host's two-slot capacity.

For a checked result, examine the original review, holds, blocker dispositions,
CI report and GitHub snapshot evidence. The report must cover the candidate
tree. Verify the current branch, candidate, parent and tree immediately before
the normal fast-forward push of that exact commit.

```sh
python3 scripts/landing-queue.py verify "$CANDIDATE"
```

A cached status alone never authorizes landing. If verify fails, stop.
Never recreate the squash after CI or force main forward. Once landed, close
the ledger entry normally. Desktop CI and existing candidate builds follow
their usual triggers. Promotion remains a separate maintainer action.

## Recovery

- **Resolution** means a proposed placement of added one-line Unreleased
  bullets on top of main's current changelog. The queue preserves the released
  sections and stops before CI. Obtain the required changelog review, withdraw
  the original entry, then enqueue the reviewed resolution branch with its
  own head and base. Other conflicts require manual resolution and review.
- **Deferred** means the driver reported no capacity (exit 4 or 75). The
  next pass can try the same SHA again. A failed or interrupted check stays
  held. Reconcile any active GitHub runs and local reports before using
  `retry "$REVIEWED_HEAD"`. That command only resets the entry for a new run.
- **Withdraw** with `withdraw "$REVIEWED_HEAD"` on an author hold or superseded
  revision. Withdrawal discards the result of a running check without
  canceling shared builds. Stop the consumer before withdrawing a whole batch.
- State and per-candidate driver output stay under
  `~/state/relay-app-landing/`. A running check leaves a durable marker.
  Preserve this directory across restarts. Stopping the consumer leaves
  review branches and existing release automation untouched.

Run `python3 scripts/test_landing_queue.py` for isolated repository tests
with a simulated host driver.
