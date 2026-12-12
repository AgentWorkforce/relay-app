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
