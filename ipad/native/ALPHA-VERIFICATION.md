# IOS-11 Staging Alpha verification

Code snapshot: `d397a2e9`, on `review/ios-staging-alpha-shell`.
Run **AgentRelayiPadStagingAlpha** after generating the project with XcodeGen.
The app uses its separate Alpha bundle identity and staging app/API origins.

The integration includes the staging site switch through `9b53c326`, owner Inbox
commits `4bde1895` and `1ebe8769`, and Sessions grouping commit `a307ef31`.
The dark palette, drawer and Orchestrator were checked against prototype source
`bc01b257`. The walkthrough video was not available during this verification.

## Checks

Xcode 27.0 (27A266a), iOS 27.0 simulator:

| Check | Result |
| --- | --- |
| Integrated Staging Debug compilation | Passed |
| Final unsigned Staging Release simulator build | Passed |
| Focused staging unit cases: identity, site, owner Inbox, work groups | 34 passed, 1 production-only skip |
| Production identity/site unit cases | 5 passed, 2 staging-only skips |
| Production original two-tab/logo UI smoke | Passed |
| Drawer/request draft and Sessions filter/chat UI | 2 passed |
| Approval, denial, question, conflict and response-loss UI paths | 5 verified across focused runs |
| Public-source and whitespace checks | Passed |
| macOS suite | Blocked: local CLT installation lacks XCTest |
| GTK suite | Unavailable: this Mac lacks the GTK/Xvfb environment |

The full selected UI run passed six of seven cases. The remaining swipe/Undo
case exposed an incidental request-details tap at swipe release. After fixing
that interaction, its focused regression passed, including Undo, staying in
Inbox, a new queued decision, explicit confirmation and exactly one settlement.
Earlier checks also caught a stale request sheet value and incomplete drawer hit
areas beside badges; both were fixed and their UI paths passed.

The iPhone Home, drawer, Sessions and Inbox, plus the wide iPad layout with live
fixture badges and a waiting card, were inspected. The temporary iPad simulator
was shut down after verification. Fixtures use synthetic cards and make no real
owner decision. A real `npm ci` completed in the worktree's flows package.

## Live staging canary still required

- Prove mobile device-grant eligibility for the human approval gate and deployment
  of `owner_confirmation_v1`, then perform a real owner-approved settlement.
- Verify authenticated work_groups readback for the intended staging workspace.
- Verify physical-device APNs delivery and the approval producer/routing schema.
  Generic push arrivals/taps currently refresh canonical Inbox data; no approval
  authority or destination is inferred from an unknown payload.
- Verify signing/provisioning for the separate Alpha bundle before distribution.

Ask Relay currently preserves a request in a recipient picker and the existing
chat composer. A cross-agent orchestration service was not provided for this
candidate. Legacy Inbox responses stay readable with decisions disabled when
confirmation capability is absent; see [the owner Inbox contract](OWNER-INBOX.md).

No main push, pull request, TestFlight upload, Apple account change, secret change
or production configuration change was performed.
