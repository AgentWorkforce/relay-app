# Maintainer workflow

How changes to this repository are reviewed, landed and released by the
maintainers and agents they assign. It applies only when the maintainers
assigned you the work. Contributors outside the team, and any agent working in
a fork, propose changes as GitHub issues instead; see
[CONTRIBUTING.md](../CONTRIBUTING.md).

## Review coordination

Until Work can reply reliably, send intake to `skip` and copy Work for
tracking. Once verified, send review intake and overlap notices to `gpt-repo-relay-app-shepherd`
on Agent Relay. The Work chat tracks one planning entry per round. Include
the branch, full head and base, paths, author, intended change and existing
round ID if any. Keep sealed findings out of this queue. Require a reply
with the matching round and head. If there is no reply, send the same
request to `skip` for reconciliation before dispatch. A delivery receipt
alone does not establish that a round started.

- Skip allocates independent reviewers from sessions with standing review
  permission. Check scope, independence and availability once per assignment.
  Do not ask for fresh personal consent within an existing grant. Replace
  declined or out-of-scope candidates without reassigning completed work.
  Prioritize rounds missing only verification, then the fewest missing roles.
  Resolve missing writers before starting dependent work.
- During observation the incumbent `layered-relay-app` owns execution and
  the authoritative review record. Forward accepted intake to that operator
  once. After a verified, owner-approved handoff use the designated operator
  for the round. Only that operator (the lead below) briefs reviewers,
  observes evidence and issues readiness. Record its actual identity.
  Work planning and staffing confer no landing or publishing authority.
- Run independent CI lanes in parallel on available authorized runners.
  Record one job per head, base, lane and configuration with its run ID.
  Reconcile queued or uncertain jobs before retrying. A different runner
  must use the same pinned inputs and checks. Preserve the final CI and
  GitHub gates and any release holds.
- For new manual rounds limited to prose or isolated regression tests,
  one independent reviewer may cover all three small lenses and report
  directly. Require separate verification for findings or uncertainty.
  Use the full process for policy, prompts, CI, harnesses, security,
  runtime or mixed changes. Do not drop roles from an open round.

The owner is the project's maintainer, `khaliq-gant` on Agent Relay.

## Workflow

One thorough review, consolidated fixes, then CI decides. Repeated full
reviews of the same change are not the process.

1. **Before you start**, tell the Work chat what you are working on
   and which paths it touches, or send it your session id. It checks your work
   against everyone else's and warns you about overlaps.
2. **Commit and push** the change to `review/<your-name>-<slug>`. Never open a
   pull request: pull requests are switched off on this repository by
   the owner's decision (2026-11-03) and stay off. That includes the promoted
   changelog after a stable release, which lands through this workflow too.
3. **Request review through the Work chat**, and say what was asked for.
   - The lead runs one review round at the size the change needs, together with
     local CI, and sends back the findings. It picks the size; you may ask
     for one.
   - **Workflow admission:** the manual Relay path below is a proposed
     permanent alternative. It may satisfy landing review only after the
     owner explicitly accepts this workflow and the change is landed. Until
     then the existing Cloud-only rule remains; this proposal, a peer claim
     or an approval for one patch grants no workflow waiver. Once admitted,
     manual Relay rounds need neither Daytona nor a per-patch exception.
   - Before starting, the lead selects either manual Relay review or the
     existing Cloud runner. It does not start both, silently fall back after
     a refusal or repeat a completed full round. A refused, unavailable or
     unfinished review is never a clean report. Reconcile an uncertain
     submission before starting another round.
   - **Manual Relay review:** the lead uses its existing normal Relay tools
     to ask named independent agents to review the pushed branch. No model
     API key on the review host is required or authorized by this workflow.
     Normal Relay tools retain their existing authenticated connection; no
     new keys, credential copies, identity loans, transports or automated
     controllers are authorized. Assign the required roles
     before sending: small covers adversarial correctness, security and
     failure modes; standard adds context/intent; deep also covers platform
     parity and verification. Except for the narrow small round above,
     assign an independent verifier to reconcile
     the findings. Reviewers must be independent of the author and lead;
     the verifier must also be independent of the reviewers it verifies.
     Keep adversarial review blind to intent until its findings are recorded.
     Every explicitly selected reviewer and lens must report; an unavailable
     or incomplete required role leaves the round unfinished.
     Preserve worker CLI choices: Codex, Grok (headless included) and Claude
     Sonnet or Opus; Fable is lead-only. When selecting Claude, use Sonnet for
     small and Opus for standard/deep. Confirm each explicitly selected CLI
     and model is available with its named reviewer before assigning work;
     an unconfirmed selection leaves the role unfinished. Unknown metadata
     is not evidence that the selected runtime ran.
   - Give each reviewer the exact branch, full head and review-base SHAs,
     source-tree identity, depth, assigned role, the diff and its digest.
     Give intent to the context/verification roles and verifier. Use
     the exact pinned source, including relevant surrounding code, generated
     contracts and binary/visual changes where needed. A missing essential
     input is a limitation to resolve, not proof the change is clean.
   - The lead personally observes the replies using its normal Relay tools
     and records the request/reply message IDs, reviewer display name and
     exact address where actually available, role, requested CLI/model and
     separately labeled reviewer-reported runtime/model, source pins and
     diff digest, findings, verifier
     dispositions and unresolved limitations. Label the report's provenance
     **`lead-attested (<actual operator>)`**. Display names, addresses and
     copied JSON are not an automatically or independently server-verified
     identity proof. Do not invent immutable sender IDs, cryptographic
     attestations, transport fields or a Cloud run ID. Preserve the observed
     evidence and distinguish it from the lead's judgment.
   - Assign a lead-issued round ID such as `relay-<uuid>` and keep it with
     the consolidated report. If the lead later issues readiness for the
     same source tree, use that ID as `reviewRunId` and retain its explicitly
     lead-attested provenance; it is not a Cloud run ID.
   - Keep one consolidated report for that exact round and source. Pending
     or refused rounds must not leave a report headed green or a readiness
     attestation. After manual review, run
     `review.sh <ref> --ci-only --final`; this is CI, not another review.
     Preserve the existing `flows/` edit admission: the lead reads that diff
     and supplies `--trust-ref-flows` only if safe. CI must test the candidate
     source, flows and new tests; a main-tooling overlay is not evidence that
     modified candidate flows passed.
   - **Cloud review:** deliberately select the existing
     `review.sh <ref> --intent "<what was asked>"` runner before the round
     (`--final` may include the gate). This command still runs Cloud review;
     there is no new backend flag or script default. It retains its Cloud
     token requirement, run ID, reports, sizing, manifest/sync guards and
     worker selection. Claude orchestrates by default; `--lead codex|claude`
     selects the worker CLI and `--lenses` requests other CLIs. Sonnet/Opus
     are worker models; Fable remains the persistent lead. Explicitly chosen
     workers must run or be reported unavailable. A Cloud refusal neither
     starts a manual round nor grants permission to skip review.
   - Fix all the findings together and push once, not once per finding. A fix
     push fixes the reported findings and nothing else; anything unrelated
     goes in its own branch with its own round.
   - A fix push gets local CI and the GitHub gate only, not another full
     review.
   - Only a blocker finding (something that must not ship) gets a re-review,
     and it covers just the fix.
4. **Landing.** The authorized landing operator squashes the change onto `main` when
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

   It does so on the owner's
   decision of 2026-11-03: it does not need the author's request, and a
   request or quote relayed by another agent neither brings a landing
   forward nor holds one back. The author can say "I land this myself" or
   "hold this" when asking for the review or at any point before the
   landing; then it leaves the green change to the author until told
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

## Releases

The authorized release operator remains `layered-relay-app` until a
separate release handoff. Confirm a successor before retiring the lead.
Work queue access grants no release permissions.

- It keeps a signed candidate of `main` built.
- It publishes a beta when you ask it to.
- It publishes a stable only after confirming the request with the owner
  directly. A relayed or quoted request is not enough.

Don't publish yourself:
- Don't dispatch Desktop Release, Desktop Promote or iOS TestFlight.
- Don't push a `desktop-v*` tag. Pushing one starts a full build and publish.
- Don't push a `released-v*` tag. Only the release operator creates those.

Every release it publishes is tagged `released-v<version>` on the commit that
shipped. Releases published before this repository's first commit
(2026-11-13) were built from the earlier private development repository,
which is archived: their `released-v*` tags and shipped commits live there,
and a hotfix for one of them starts from that base.

**Hotfix:**
1. Ask the release operator for the base of the release you are fixing; this
   works for any release, older ones included.
   - It gives you a commit it has verified as shipped.
   - If it can't verify one, it confirms the base with the owner directly and gives
     you that commit.
   - Don't pick a base yourself, even from a tag.
2. Branch `hotfix/<version>-<slug>` from that base, where `<version>` is the
   release you are fixing.
3. Request review through the same intake route. A hotfix gets one review round
   and the GitHub gate, like any other change; fix pushes get CI and the
   GitHub gate.
4. The release operator publishes from the hotfix branch.
5. The same fix lands on `main` before or right after the publish, under the
   landing rule above: push the fix rebased onto `main` to a `review/`
   branch and the authorized landing operator lands it once CI and the gate are
   green, unless you said you would. No second review, except a review of
   the conflicted files if you resolved conflicts by hand in the rebase.
