# Preparing a reviewed change for landing

The optional queue prepares one squash at a time on the build host. It leaves
the decision and push to the maintainer under the [existing workflow](maintainer-workflow.md).
It never pushes main, edits the author's branch, grants a review, changes
the release policy or publishes an artifact. It requires no new service or key.

## Submit a new Cloud review

The build host runs the queue as the existing build user. Use the trusted
checkout and host prerequisites below. Only a maintainer with review authority
should submit a change. Check for a hold, an existing round or a pending run
first. Never convert an unfinished manual round into a new Cloud request.

```sh
python3 scripts/landing-queue.py submit --branch review/example-fix \
  --head "$REVIEW_HEAD" --base "$MERGE_BASE" --intent "What was requested" \
  --message "$SQUASH_MESSAGE_FILE"
```

This runs the installed review driver once against the full commit ID. The
driver selects depth, submits `flows/cloud-review.flow.ts` to Agent Relay Cloud
using the repository's pinned Relayflows CLI, and runs local CI. Claude
handles correctness, context and verification. Codex reviews security. Grok
reviews failure modes when installed, otherwise Claude takes that slot and
the summary records the missing CLI. These assignments reuse existing slots.
A failed required review holds the queue. There is no automatic retry. The driver uploads the
review source to Cloud. Only submit changes approved for that route. Changes
to `flows/` need separate admission. No credentials belong in the intent or
message.

The queue checks the completed run ID, source, merge base, planned reviews,
verifier findings and local CI receipt. It queues a clean result and starts
the final check immediately if first in line and the consumer is free.
Otherwise use `run --follow` to drain the queue in order. A checked result still
needs the landing checks below. The source review receipt does not certify
a different release tree.

Each attempt lives under `~/state/relay-app-landing/cloud-attempts/<head>/`.
Read `driver.log` there and the reports in `~/reviews/<head>/.relayflow/`.
The request is recorded before submission, including when the response is
lost. A refusal, missing evidence, failed review, deferred local CI or moving
branch stops admission. Reconcile the Cloud run, review findings and any
deferred CI before using the reviewed-change path below. Never delete an
attempt to resubmit, substitute a manual round or treat a timeout as approval.
Use `withdraw <head>` to hold an in-flight submission. This keeps its report
and does not cancel shared work.

## Enqueue an already reviewed change

Use a trusted, dedicated full clone of relay-app on the build host, with the
reviewed script from main, Git 2.40+ and Python 3.10+. Use the same clone and
account throughout. Do not run the script from a submitted change. Use the
existing host credentials and build admission. Run one foreground consumer
instead of a chain of waiting systemd units.

After the independent review and blocker checks, copy the original review
base, reviewed head, round reference and final squash message from the
maintainer's records. Include all release and co-author
trailers from the source commits. Never infer a declaration from the title.
Check author holds before enqueueing. The round reference is
a label supplied by the maintainer and carries no authority.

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

## What the maintainer verifies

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
