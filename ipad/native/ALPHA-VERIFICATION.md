# Staging Alpha verification — 1.1 (69)

Build 69 makes the staging agent detail a native session log using the aesthetics
of `relay-mobile-prototype` at `bc01b257192124573ca298cecd2612d7d6d70a7f`,
`src/app/c/[id].tsx`. No prototype implementation, sample data or runtime is ported.
It builds on Sessions search build 68 (`b2cbb28a03001540bc9a391fdbb02b58df7d6cfc`).
Only staging configurations advance to 69; production remains 64.

The visible Alpha header has a back action, centered session title, harness/name
and real state, with Summary and the existing Call/Fork/Release actions in a menu.
The overview card is inside Summary. The log uses plain agent replies, rounded
input bubbles, 17-point message text, 16-point card corners and expandable tool
activity with actual outputs. File and message actions keep their existing behavior.

## Data and sync coverage

| Source | Scope and coverage |
| --- | --- |
| Cloud `/workspaces/:workspace/reflex/sessions/:session/events` | Existing authorized, paged provider transcript, prompts, replies, tool calls/results and activity; existing cache and polling retained |
| Relaycast `/v1/dm/conversations/all` | Current-workspace conversation index; bodies are requested only for conversations containing the selected agent |
| Relaycast `/v1/dm/conversations/:conversation/messages?limit=100&before=...` | Agent's peer DMs, including conversations with other agents and people; not restricted to the mobile person's DM |
| Relaycast `/v1/console/messages?agent_id=:id&delivery_kind=channel&limit=100&before=...` | Sent channel messages, filtered by immutable registration ID; wrong-agent rows refused |
| Roster `metadata.activity` | Actual published doing text/timestamp, deduplicated as observed activity; not a fabricated tool trace |

Relay reads use the selected workspace key. They do not impersonate the target,
mark its conversations read, alter permissions, or fetch unrelated conversation
bodies. Earlier messages are reachable with paging; live refresh walks multiple
pages when more than 100 messages arrived while the phone was away. It preserves
older pages and refuses repeated cursors or malformed pages. Source failures keep
available rows; denied access purges cached Relay message text. Workspace changes
clear it and late responses are discarded. Relay data stays in memory only.

Foreground polling normally runs every five seconds, with bounded failure backoff;
unsupported channel logs are retried after a minute. Backgrounding and leaving the
chat cancel its polling. New rows follow a reader already at the bottom. Actual
message IDs and trusted Relay participants deduplicate the person's DM and native
transcript copies, while distinct peer messages remain distinct. Unknown group
recipients are not turned into invented handles. Fallback text never becomes an
approval action.

Unshared sessions display available Relay messages and activity, with a coverage
note, rather than “No messages yet”. This is not proof of a complete native
transcript: incoming channel traffic, expired server history, unpublished provider
events and outputs already shortened upstream cannot be reconstructed. The
existing session store's per-event shortening remains visibly marked. Long
available content expands with Show more.

## Backend gap and validation limits

The provider event facade already exists in relay-control:
`GET /api/v1/workspaces/:workspace/reflex/sessions/:session/events`, behind the
staging `/cloud` prefix, returning `{sessionId, events, nextCursor}` from the
workspace-authorized History Reader. A session absent there needs its actual
provider session ID registered and its events ingested by the session producer.
Desktop sharing belongs to relay-app's desktop history uploader; hosted/delegated
agent production belongs to its hosted harness/History integration. No remote
Desktop transcript capability usable by this mobile client was found; the local
`sessions.transcript` socket method is not an iOS HTTP endpoint.

For an unshared hosted session, the server owner must provide ingestion under the
same workspace/native session identity, or an owner-authorized live event facade
with the same paged event shape (IDs, source/machine, timestamp, role, content,
tool name/status, truncation and cursor). A mobile view cannot supply missing raw
prompts or tool output. No backend patch or deployment is made in this change.
Endpoint contracts were checked in source. The specific phone agent's complete
name/native session ID and authenticated events response were requested from the
lead; real staging transcript synchronization is not established by these fixtures.

## Build 69 checks

Xcode 27.0 (27A266a), arm64 iPhone 17 Pro simulator, iOS 27.0 (24A434),
overnight December 14–15, 2026:

| Check | Result |
| --- | --- |
| Staging Debug and complete unit target | 737 passed, 1 production-only skip, 0 failures |
| New shared/unshared log UI cases | Both passed, including live update, tool expansion and visible Summary menu |
| Whitespace and public-source check | Passed |
| Full Alpha shell and Inbox UI smoke paths | 12 passed, 1 opt-in live-sign-in skip, 0 failures |
| Staging Release device build | Passed, unsigned arm64 Alpha 1.1 (69), bundle/version verified |

Eleven new unit cases cover targeted conversation reads, sender/registration
binding, older paging, multi-page live catch-up, repeated-cursor refusal,
unsupported-source recovery, identity encoding, activity deduplication, native/DM
copy deduplication, group attribution, workspace invalidation and refusal purge.
The first log UI run exposed a covered toolbar; moving the controls into the
visible Alpha header fixed it. Superseded receipts are retained outside the repo.

Evidence root `/Volumes/Paris Drive/agent-builds/`:

- `ios-alpha-69-final-unit.xcresult`, `.log`, `-summary.json`:
  23:21:42–23:22:43 UTC, December 14.
- `ios-alpha-69-final-ui.xcresult`, `.log`, `-summary.json`: final Alpha smoke run,
  23:22:47–23:27:40 UTC, December 14; previously known nonfatal frame-dimension warning retained.
- `ios-alpha-69-header-ui.xcresult`: focused log UI verification after the header fix.
- `ios-alpha-69-release.log`: unsigned Release check.
- `ios-alpha-69-open-source.log`: public-source check.

[Simulator screenshots](verification/session-log-69/README.md) are synthetic fixture captures, not live production or
staging transcript evidence. DerivedData/packages remain on Paris Drive; normal
temp, two jobs and serial simulator tests keep internal free above 2 GiB.
Historical macOS/GTK host limitations are recorded below. No main landing,
signing, archive, release dispatch, TestFlight upload or server deploy is performed.

## Historical verification — 1.1 (68)

Build 68 fixes agent-name search in Sessions and makes Date grouping the fallback
when initiative grouping is unavailable. It builds on Settings build 67 at
`65f8cbd81655ecb4b71e98bbaf3cc752d99f3d58`. Only the staging configurations
advance to 68; production remains 64.

A leading `@` now searches agent names with case-insensitive prefix or substring
matching. Ordinary text retains title, summary, machine, CLI and initiative search.
Explicit machine and state filters still apply. Current roster sessions and
historical work-group members both support agent-name search; historical matches
never acquire a guessed messaging route.

Sessions loads all machines in the selected workspace through Relaycast's
`/agents?status=all`. It does not aggregate other workspaces. The Alpha build uses
`https://api.public-staging.agentrelay.com/cloud/api/v1`; the selected workspace
comes from the redeemed grant, or the account's current workspace on the legacy
staging path. No workspace is hardcoded or broadened by this change.

Unavailable initiative grouping now forces Date even if Initiative was previously
selected. The notice reads “Showing sessions by date.” The Initiative choice is
disabled until a valid snapshot is available. Endpoint 401/403 refusals and
transport failures keep their separate notices. Unit coverage distinguishes those
from unsupported 404/405/501 responses.

The work-groups endpoint belongs to relay-control at
`GET /api/v1/workspaces/:workspaceId/session-intel/work-groups` (behind the staging
`/cloud` prefix). Its known staging `work_groups_not_configured` response reflects
backend session-access/Reader configuration or unsupported Reader routing. No
server code or configuration is changed. A fresh unauthenticated probe returned
401 as expected; it does not verify the phone's authenticated response or saved
workspace. Those device-specific receipts remain unavailable from this machine.

Xcode 27.0 (27A266a), arm64 iPhone 17 Pro simulator, iOS 27.0 (24A434),
December 14, 2026:

| Check | Result |
| --- | --- |
| Staging Debug and complete unit target | 726 passed, 1 production-only skip, 0 failures |
| Full Alpha shell and Inbox UI smoke paths | 10 passed, 1 opt-in live-sign-in skip, 0 failures |
| New Sessions UI path | Passed: uppercase mention, substring mention, remote-machine session, automatic Date and disabled Initiative |
| Staging Release device build | Passed, unsigned arm64 Alpha 1.1 (68), bundle/version verified |
| Whitespace and public-source check | Passed |

Six new unit cases cover mention search, remote-machine filters, historical
identity, Date fallback, status classification and workspace routing. Existing
Settings and Inbox UI paths remain in the full Alpha smoke run. The UI receipt
retains the previously observed nonfatal frame-dimension warning.

Evidence in `/Volumes/Paris Drive/agent-builds/`:

- `ios-alpha-68-final-unit.xcresult`, `.log`, and `-summary.json`:
  22:15:05–22:16:07 UTC.
- `ios-alpha-68-final-ui.xcresult`, `.log`, and `-summary.json`:
  22:16:13–22:20:46 UTC; includes a Sessions search screenshot attachment.
- `ios-alpha-68-release.log`: unsigned Staging Release build.
- `ios-alpha-68-open-source.log`: public-source check.

DerivedData and packages remain on Paris Drive; normal system temp, two jobs and
serial simulator tests keep internal free space above 2 GiB (9.5–11 GiB observed).
The earlier macOS/GTK host limitations are retained in the historical evidence.
No server patch, main landing, signing, archive or TestFlight upload is performed.

## Historical verification — 1.1 (67)

Build 67 replaces the staging Settings form with a native SwiftUI screen using
only the aesthetics of the Settings design in `relay-mobile-prototype` at
`bc01b257192124573ca298cecd2612d7d6d70a7f`. It builds on Alpha build 66 at
`c19fd8c0a122c2dae0ea2bf46ab370c4adb4ec6b`. The production build remains 64;
only Staging Debug and Staging Release advance to 67. No prototype code,
React Native runtime, sample account data or new package dependency is included.

## Build 67 Settings and verification

The centered profile, retained row order, SF Symbols, dark palette, rounded cards,
row heights, label-inset dividers and destructive account actions are implemented
in SwiftUI. The current account profile and workspace-scoped teammate directory
supply real identity data. Existing connection, summary-authorization, support,
privacy, license, account-deletion and sign-out actions remain wired. Log out
uses an explicit alert with Cancel and Log out. Settings has its own scroll root
so the chat navigation stack cannot scroll the profile underneath the header.

The final design includes only real account data and working actions. Notification
categories, teammate agent permissions, session sharing and usage reports are
omitted. Unsupported profile-editor and default-machine placeholders are also
removed. There are no disabled sample controls or coming-soon notes. The original
67 source `63e93f109d87885b71bb009ecf5d7f91fdcb5c4b` is superseded by this refinement.

[Before / prototype / after screenshots](verification/settings-67/README.md)
include unmodified, same-device simulator captures with their provenance.

Xcode 27.0 (27A266a), macOS 26.6.2, arm64 iPhone 17 Pro simulator,
iOS 27.0 (24A434), December 14, 2026:

| Check | Result |
| --- | --- |
| Staging Debug and complete unit target | 720 passed, 1 production-only skip, 0 failures |
| Settings UI path | Passed: profile bounds, visible values, teammates, no sample controls, Cancel and confirmed Log out |
| Full Alpha UI target | 9 passed, 1 opt-in live-canary skip, 0 failures |
| Staging Release device build | Passed, unsigned arm64 Alpha 1.1 (67), bundle/version verified |
| Whitespace and public-source check | Passed |

Evidence root: `/Volumes/Paris Drive/agent-builds/`:

- `ios-alpha-67-supported-unit.xcresult` and `.log`: full unit run.
- `ios-alpha-67-supported-ui.xcresult` and `.log`: complete shell and Owner Inbox UI paths.
- `ios-alpha-67-supported-release.log`: unsigned Staging Release device build.
- `ios-alpha-67-settings-before.xcresult`: build 66 Settings captures.
- `ios-alpha-67-prototype-reference-final.xcresult`: actual prototype Settings.

Final unit receipts: 17:41:28–17:42:36 UTC; UI receipts: 17:42:41–17:46:36 UTC.
The UI receipt retains the previously observed nonfatal frame-dimension warning.

Initial visual checks exposed compressed values and a navigation inset clipping
the profile. The final Settings UI guard checks the full 88-point profile below
the header and visible workspace/version/environment values. The first broad UI
run also exposed an action-sheet Cancel presentation difference; the final
implementation uses the prototype's alert style. Earlier failed/superseded runs
are retained outside the repository, not presented as passing verification.

Builds keep DerivedData and package checkouts on Paris Drive, use normal system
temp, two build jobs and serial simulator tests. Internal disk free space remains
above the 2 GiB stop threshold. No Simulator.app launch was required. The
repository's unchanged macOS/GTK validation limitations remain recorded below.

This Settings update does not deploy the native sign-in backend. Staging device
start at 16:51 UTC still omitted the native URL marker. Control PR #467 has a
separate staging rollout with migration/backup/operator and token-retirement
holds. The live Inbox and complete human-approved staging sign-in are not proven
by the fixture UI results. No main merge, signing, archive upload or TestFlight
upload is performed here; the upload agent will archive build 67 from the pushed
source after its own release gate.

## Build 66 sign-in history

This sign-in fix builds on `7f385a33b31dde6a60e47fd7eea4bf21efb61b97` on
`review/ios-staging-alpha-shell`. Only the Staging Debug/Release build numbers
advance to 66. The production bundle and build settings are unchanged. All
source changes remain under `ipad/native/`; there is no backend deployment.

## Sign-in failure and fix

On 2026-12-14 the configured staging API returned HTTP 201 with
`verification_uri_complete` on `api.public-staging.agentrelay.com` at
`/cloud/api/v1/auth/device/approve?user_code=…`. GET returns HTTP 303 to the
configured browser dashboard. Build 65 rejected that first API-host URL before
opening the browser because its allowlist accepted only the browser hostname.

Build 66 accepts the configured API host only for that exact approval path,
with one nonempty `user_code` and optional `client_kind=ios_native`. HTTPS,
default/443 port and absence of URL credentials remain required. Unrelated API
paths, redirect parameters, fragments, duplicate parameters, other hosts and
other environments remain rejected. Browser-origin links retain their existing
behavior.

Staging currently returns the legacy device flow without the native URL marker.
Build 66 continues to request `ios_native` with PKCE, but a generic staging token
can complete messaging setup using the workspace returned by `whoami`. It clears
native grant markers and cannot access owner Inbox routes or authorize decisions.
Native tokens still require their explicit grant workspace and retain it even
when `whoami` differs. Explicit unsupported/malformed client kinds fail closed.
Production credential handling is unchanged. The sign-in prompt now describes
device approval without promising a button that the older server does not show.

## Build 66 checks

Xcode 27.0 (27A266a), arm64 iPhone 17 Pro simulator, iOS 27.0:

| Check | Result |
| --- | --- |
| Staging Debug and full unit target | 720 passed, 1 production-only skip, 0 failures |
| Normal UI smoke run | 8 passed, 1 opt-in live-canary skip, 0 failures |
| Build for simulator testing | Passed |
| Staging Release device archive | Passed, unsigned arm64 Alpha 1.1 (66), app dSYM present |
| Real staging sign-in canary | Blocked: real start/browser redirect passed; test timed out awaiting browser approval, 1 failed live case |
| Whitespace and public-source checks | Passed |
| Repository macOS retry | Incomplete: two unrelated assertions, then stalled in `StartupSettingsTests`; test process terminated |
| GTK suite | Unavailable: `xvfb-run: command not found` |

New unit coverage drives the real `RelayClient.beginSignIn` through start,
PKCE exchange, identity, workspace resolution and messaging setup against a
synthetic transport for both generic staging and native grants. It checks that
generic credentials cannot send Inbox HTTP requests and that an untrusted link
stops before token polling or credential storage. URL tests use the observed
Control response shape and reject unsupported API routes/parameters/origins.

`OwnerApprovalUITests.testLiveStagingSignIn` is an opt-in real-network canary:
set `RELAY_LIVE_SIGN_IN=1` in the UI test runner environment. It starts the app
without fixture flags, obtains a real staging device code, opens the browser,
and waits for a person to approve before asserting the real Alpha shell loads.
It never injects an account token or substitutes an approval request. The
short-lived code is kept in a private simulator document for the person
coordinating approval; it is removed when the test finishes. Routine UI runs
skip this case. Fixture results do not establish live sign-in completion.

The real canary ran on 2026-12-14 from 09:38:33.825 through 09:44:04.337 UTC.
It reached Continue sign-in and opened the configured staging account login page
without the invalid-link alert. Its exact failure was `XCTAssertTrue failed -
A person must approve the code in the staging browser` after the 300-second
approval wait. The pending device grant remained present and no access/refresh
credential had been issued. An authenticated person must approve a fresh code
before a completed staging sign-in can be claimed. This remains an open
verification gate; these results are not an upload-ready handoff.

The macOS retry used an external scratch directory and excluded the already
known stalled `SpawnTakeOverTests` class. It reported assertion failures in
`SessionLocationNavigationTests.testResumeShellPreservesWorkingDirectoryAndLiteralArguments`
and `SessionTitleHeaderTests.testActualHeaderRendersSeamlesslyAndReloadsCapabilityAfterReconnect`,
then stopped making progress in
`StartupSettingsTests.testGUIFailureLeavesTheServiceStartupChoiceAlone`.
Only that test process was terminated. No Desktop source or running Relay
service/core was changed. See `ios-alpha-66-macos.log` for the partial run.

Evidence root: `/Volumes/Paris Drive/agent-builds/`:

- `ios-alpha-66-unit.xcresult` and `.log`: full unit target.
- `ios-alpha-66-ui.xcresult` and `.log`: eight fixture smoke paths and the gated skip.
- `ios-alpha-66-build-for-testing.log`: simulator test build.
- `ios-alpha-66-release-archive.log`: Release device archive.
- `AgentRelayAlpha-1.1-66-unsigned.xcarchive`: verified Alpha bundle/version/device architecture.
- `ios-alpha-66-live-signin.xcresult` and `.log`: opt-in real staging canary.
- `ios-alpha-66-staging-browser.png`: simulator reached the real staging login page.
- `ios-alpha-signin-diagnosis-20261214/DIAGNOSIS.md`: read-only diagnosis and sanitized live receipts.

The raw diagnostic response and any live account credentials remain private;
they are not included in source or Relay messages. No production operation,
main merge/push or TestFlight upload was performed. Distribution signing and
upload remain with the designated upload agent on the signing machine.

---

# Staging Alpha verification — 1.1 (65)

Candidate branch: `review/ios-staging-alpha-shell`, based on
`9ef562341fb93376da2847b10c112f47e750b688`. Changes are confined to `ipad/native/`.
Generate with XcodeGen and use **AgentRelayiPadStagingAlpha**. Alpha retains its
separate bundle, Keychain service, staging app/API origins and Date grouping
fallback when work groups are unavailable.

## Locked contracts

- Native device authorization: Control `bcb03e421e8a24c937f5474e9b440d3e83b08795`
  and backend peer `d97a0cdfcc0f0e5ebd894186c5d9d1dba81b47cf`. Start uses
  `ios_native` and S256 PKCE, browser consent uses **Approve Owner Inbox access**,
  and redemption includes the verifier. The redeemed workspace is retained even
  when `whoami` reports another workspace. Refresh invalidates prepared cards.
- Structured choices: Control `1eda35d4bc58458f24927b64a0f807154849d6f6` and
  backend peer `0345333552f441bb930f6c5de3bd3b42d8261e5c`. Prepare sends
  `decision: "answer"`, item digest and `choice_id`; the card's echoed ID,
  original request and derived choice digest are checked before confirmation.
- APNs topics: transport `9f6eb871f4b491429529ef70d20690fd1d802795`. Registration,
  sign-out deletion and account-switch deletion include environment, device token
  and `apns_topic: "com.agentworkforce.relayipad.alpha"`.

See [OWNER-INBOX.md](OWNER-INBOX.md) for wire bodies and authority rules. There is
no legacy settlement fallback. Older saved messaging sessions gain no Inbox
authority. No backend merge or deployment is established by these client checks.

## Checks on 2026-12-12

Xcode 27.0 (27A266a), iOS 27.0, arm64 iPhone 17 Pro simulator:

| Check | Result |
| --- | --- |
| Staging Debug build and full unit target | 714 passed, 1 production-only skip, 0 failures |
| New unit contract cases | 13 passed within the full target |
| Original seven UI smoke paths plus structured-choice path | 8 passed, 0 skips or failures, one complete run |
| Staging Release device archive | Passed, unsigned arm64 archive, bundle/version verified |
| Signed archive | Blocked by provisioning; see below |
| Public-source, whitespace and export-plist checks | Passed |
| Repository-required macOS suite | Blocked: existing `SpawnTakeOverTests` stalled; test process terminated after over 3 minutes without progress |
| Repository-required GTK suite | Unavailable: `xvfb-run: command not found` |

The macOS check was invoked with an external scratch directory. It stopped
making progress in the existing
`SpawnTakeOverTests.testEndProgressAndFailureStayWithTheirSessionWhenSwitchingSidebars`;
the test process's CPU time and output remained unchanged for over three minutes.
Only that test process was terminated. No running Relay core or service was
stopped, and no Desktop source was changed. This is an incomplete macOS check.

The UI paths cover drawer/request draft, Sessions filters/chat, swipe/Undo and
explicit approval, denial, free-text answer, conflict reconciliation,
response-loss reconciliation, and structured choice selection/review/confirm.
The UI result contains one nonfatal `Invalid frame dimension (negative or
non-finite)` runtime warning; all eight paths passed.

The first broad staging unit run exposed a receipt fixture that matched Cloud
traffic against the app hostname. Staging has a separate API hostname. The
fixture now matches that API origin, isolates the new grant keys, and the full
715-case target passes. Native-auth fixtures also prove a saved grant keeps the
approved workspace when `whoami.currentWorkspace` differs.

Builds use `/Volumes/Paris Drive/agent-builds/DerivedData-ios-alpha`, normal
system temp (`TMPDIR=/tmp`), two build jobs, and serial simulator execution.
No Simulator.app launch was needed. Internal disk space was monitored and
remained above the 2 GiB stop threshold.

## Archive and signing gate

The signed archive attempt failed with:

> Provisioning profile "iOS Team Provisioning Profile: *" doesn't include the Push Notifications capability.

> Provisioning profile "iOS Team Provisioning Profile: *" doesn't include the aps-environment entitlement.

The local signing inventory contains an Apple Development identity and no Apple
Distribution identity. The installed store profile covers the production bundle;
there is no dedicated Alpha profile. Signing readiness requires an Alpha profile
with Push Notifications and the appropriate signing identity/private key.
No account, certificate or provisioning changes were made.

Release archive: `/Volumes/Paris Drive/agent-builds/AgentRelayAlpha-1.1-65-unsigned.xcarchive`.
The archive and app plists both report bundle `com.agentworkforce.relayipad.alpha`,
version `1.1`, build `65`, display name `Agent Relay Alpha`, and arm64 device
architecture. The app dSYM is present; minimum iOS is 17.0. Release compilation
uses `RELAY_STAGING`. `codesign` confirms the app is unsigned.

The unsigned archive is for binary verification and cannot be uploaded as a
TestFlight-ready artifact. `ExportOptions-Alpha-AppStore.plist` prepares a local
App Store Connect export with `testFlightInternalTestingOnly: true`; it does not
upload. Signing must be resolved before export or any upload approval request.
Khaliq's separate approval is still required for TestFlight upload.

## Evidence and live gates

Evidence root: `/Volumes/Paris Drive/agent-builds/`:

- `ios-alpha-contract-unit-final.xcresult` and matching `.log`: 714 passed / 1 skipped.
- `ios-alpha-contract-ui.xcresult` and matching `.log`: all 8 UI paths passed.
- `ios-alpha-contract-signed-archive.log`: exact provisioning errors.
- `ios-alpha-contract-unsigned-archive.log`: Release device compilation/archive.
- `ios-alpha-contract-macos.log`: repository-required macOS validation.

Backend contracts are not yet deployed to staging, so this verification uses
contract fixtures. Live native consent/settlement and physical-device APNs
producer routing/delivery remain required. The known staging work-groups read
returns HTTP 501 `work_groups_not_configured`; Date grouping remains available.

No pull request, main merge/push or TestFlight upload was performed.
