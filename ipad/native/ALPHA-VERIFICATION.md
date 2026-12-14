# Staging Alpha verification — 1.1 (66)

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
