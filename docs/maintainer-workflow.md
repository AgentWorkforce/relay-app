# Maintainer workflow

How changes to this repository are reviewed, landed and released by the
maintainers and agents they assign. It applies only when the maintainers
assigned you the work. Contributors outside the team, and any agent working in
a fork, propose changes as GitHub issues instead; see
[CONTRIBUTING.md](../CONTRIBUTING.md).

A maintainer operates the build host. New reviews use Agent Relay Cloud
Flows. Reviewers run on demand. The maintainer handles holds, exceptions
and publication. References to the lead on older rounds identify the
original operator and do not transfer that operator's attestations.
The owner is the project's maintainer, `khaliq-gant` on Agent Relay.

## Workflow

One thorough review, consolidated fixes, then CI decides. Repeated full
reviews of the same change are not the process.

1. **Before you start**, record the affected paths with the maintainer
   and check for overlapping work.
2. **Commit and push** the change to `review/<your-name>-<slug>`. Never open a
   pull request: pull requests are switched off on this repository by
   the owner's decision (2026-11-03) and stay off. That includes the promoted
   changelog after a stable release, which lands through this workflow too.
3. **Submit one [Cloud review](landing-queue.md#submit-a-new-cloud-review)**.
   Give the maintainer the branch, exact head, merge base, original request
   and final squash message. The queue runs the sized Flow and local CI.
   Read the consolidated findings before landing.
   - New rounds use Cloud only. Never retry an uncertain submission or
     fall back to recruiting reviewers. Reconcile the existing run first.
     A missing, refused or unfinished review cannot authorize landing.
   - Preserve older manual round IDs, reports, holds and message receipts
     with their original lead-attested provenance. The maintainer cannot
     attest for the former lead or convert a manual ID to a Cloud ID.
     Keep unfinished legacy rounds on hold until the owner resolves them.
   - Changes under `flows/` require separate admission. The maintainer
     reads the exact diff before using `--trust-ref-flows` and verifies
     that CI tested the candidate flow code, not an overlay from main.
   - **Cloud review:** deliberately select the existing
     `review.sh <ref> --intent "<what was asked>"` runner before the round
     (`--final` may include the gate). This command still runs Cloud review;
     there is no new backend flag or script default. It retains its Cloud
     token requirement, run ID, reports, sizing, manifest/sync guards and
     worker selection. Claude orchestrates by default; `--lead codex|claude`
     selects the worker CLI and `--lenses` requests other CLIs. The queue
     uses Claude for correctness and verification, Codex for security and
     Grok for failure modes (Claude if the Grok CLI is absent). Explicitly chosen
     workers must run or be reported unavailable. A Cloud refusal neither
     starts a manual round nor grants permission to skip review.
   - Fix all the findings together and push once, not once per finding. A fix
     push fixes the reported findings and nothing else; anything unrelated
     goes in its own branch with its own round.
   - A fix push gets local CI and the GitHub gate only, not another full
     review.
   - Only a blocker finding (something that must not ship) gets a re-review,
     and it covers just the fix.
4. **Landing.** The [queue](landing-queue.md) prepares one squash. A
   maintainer verifies and fast-forwards that commit to `main` when
   all three hold:
   - the change's one review round has reported. A refused or unfinished
     round is not a report; reconcile the refusal or escalate it to the
     owner, never skip it; the manual path requires the admission above;
   - no blocker is open, and the fix for any blocker has been re-reviewed;
   - local CI and the GitHub gate are green on the commit being landed.

   A lead-issued readiness attestation still requires `reviewReported`, no
   open blocker, reviewed blocker fixes and green local CI for the exact
   source tree; the GitHub gate remains independent evidence. For manual
   review, preserve the lead-attested provenance and observed message IDs;
   never present it as an automated Cloud or server-verified review. This
   changes neither release readiness validation nor who may publish.

   Under the owner's decision of 2026-11-03, landing does not need
   the author's request. A
   request or quote relayed by another agent neither brings a landing
   forward nor holds one back. The author can say "I land this myself" or
   "hold this" when asking for the review or at any point before the
   landing; then the maintainer leaves the green change to the author until told
   otherwise. Landing yourself follows the same rule: one squash of the
   commit that went green.
   - Findings that are not blockers do not hold a landing. They are fixed
     forward in a follow-up branch on `main`, each with its own single round.
   - If `main` moved under the change since the merge base, it rebases the
     change onto `main`, pushes the result to
     `review/<your-name>-<slug>-rebased` (your branch is left alone), runs
     local CI and the gate on it, as many times as `main` moves, and lands
     the commit that went green last. A rebase that applied cleanly gets CI
     and the gate, no new review. A rebase where conflicts were resolved by
     hand also gets a review of the resolution (the conflicted files only)
     before landing.

**Tests.** Local CI runs neither `swift test` nor the GTK suite; only the
GitHub gate does. To run them before asking for a review, see
[docs/workspace-layout.md](workspace-layout.md#validation).

The GitHub gate runs every lane on every architecture, but the macOS x64
lanes (`macOS Swift tests (x64)`, `macOS package (x64)`, `macOS core tests
(x64)`) do not block landing: their results are reported, and a gate whose
only failures are those lanes passes. Desktop CI on the push to `main` and
the release candidate still require them, so fix a red x64 lane forward
before the next release.

## Beta-only features

A feature meant for beta only lands on `main` only behind the beta gate, with
a row in [docs/beta-features.md](beta-features.md). Its commit message, and
the squashed message that lands, ends with the trailer
`Beta-only: <key>`, the key of its row. Graduating it to stable deletes the
row in a commit with the trailer `Beta-graduated: <key>`.

The review checks every new user-visible feature for this: a feature meant
for beta only that is ungated, has no row or has no trailer is a blocker.

A stable promote checks it again (`agent/release.sh`, and the Cloud release
flow): when a `Beta-only:` commit since the last stable release has no row at
the candidate's source, stable is refused. See
[the release check](beta-features.md#the-release-check). Beta is not checked.

Every other user-visible change says it is ready for stable: a commit that
adds a changelog note ends its message, and the squashed message that lands,
with `Stable: yes` (or `Beta-only: <key>`, or `Beta-graduated: <key>`). The
author writes it; the lead does not add it when squashing, and checks the
squashed message still ends with it. The review treats a missing trailer as
a blocker, and a stable promote is refused while such a commit, committed on
or after 2027-01-15 UTC, is undeclared. The promoted changelog ends with
`Stable: yes` when it adds or rewords a bullet. See
[declaring every change](beta-features.md#declaring-every-change).

## Releases

The build host's independent timer prepares beta candidates. Successful
Desktop CI on main triggers stable preparation. Neither publishes.
A release maintainer can use the existing host tools directly, without a
message to a resident agent. Check holds, the requested source, profile,
channel, version and prepared artifacts before promotion. Beta needs an
authorized request. Stable requires the owner's direct confirmation for
that release. A relay quote or a green review alone cannot authorize it.

On the build host, use the existing managed environment and build account.
Refresh the inventory and inspect the exact candidate before acting.

```sh
/opt/agent-host/tick.sh --refresh
jq '.[] | select(.status == "ready") | {run_id,sha,channel,version,profile}' ~/state/candidates.json
```

For an approved default release use
`/opt/agent-host/release.sh "$CHANNEL" --run "$RUN_ID"`. For a site build,
prepare it with `release.sh prepare "$CHANNEL" "$SOURCE" --profile "$PROFILE"`
and pass the same `--profile "$PROFILE"` to promotion. Never guess a profile.
Reconcile an interrupted promotion by its run ID before starting another.
Keep the configured orchestrator. Switching to Cloud release requires the
[separate rollout](cloud-release-orchestration.md).

Contributors must not dispatch release workflows or push release tags.
The release driver tags default releases `released-v<version>` on the commit that
shipped. Releases published before this repository's first commit
(2026-11-13) were built from the earlier private development repository,
which is archived: their `released-v*` tags and shipped commits live there,
and a hotfix for one of them starts from that base.

**Hotfix:**
1. Ask the release maintainer for the base of the release you are fixing; this
   works for any release, older ones included.
   - The maintainer gives you a commit it has verified as shipped.
   - If verification fails, the maintainer confirms the base with the owner directly and gives
     you that commit.
   - Don't pick a base yourself, even from a tag.
2. Branch `hotfix/<version>-<slug>` from that base, where `<version>` is the
   release you are fixing.
3. Ask the release maintainer to review it. A hotfix gets one review round
   and the GitHub gate, like any other change; fix pushes get CI and the
   GitHub gate.
4. The release maintainer publishes from the hotfix branch.
5. The same fix lands on `main` before or right after the publish, under the
   landing rule above: push the fix rebased onto `main` to a `review/`
   branch and the maintainer lands it once CI and the gate are
   green, unless you said you would. No second review, except a review of
   the conflicted files if you resolved conflicts by hand in the rebase.
