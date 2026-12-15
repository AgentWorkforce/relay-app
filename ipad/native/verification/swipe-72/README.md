# Alpha 72 feature validation on Xcode 27

Feature captures 01–19 are unmodified XCUITest PNGs from exact `679c061144e6e3644a33cc5a743b61dd64683e89` on 15 December 2026, before the version bump. The app still reports **1.1 (71)** in this run. “Build 70” inside a request is synthetic fixture text. These are not captures of a TestFlight build or live owner approvals. Capture 20 is from the version-dependent recheck after the staging-only build 72 bump.

Environment: Xcode 27.0 (27A266a), iPhone 17 Pro simulator, iOS 27.0 (24A434), arm64, UDID `53ABB757-3E0F-4819-836A-987E029DF4D8`. Full run: 14:11:39–14:30:37 Europe/Oslo, 15 December 2026. `xcodegen` ran first. One Xcode job on Finn; DerivedData on Paris Drive, normal system temporary directory. No archive or upload.

Full suite: **775 unit passes + 1 production-only skip; 39 UI passes + 1 opt-in live-sign-in skip; zero failures**. The three regressions passed: card-origin vertical scroll (19.943 s), swipe starting on the opposite button (35.053 s), ambiguous-question answer (27.001 s). The unreachable-agent Why test passed in 26.621 s in the full suite; the reported 106 s delay was not reproduced. Source check passed.

`captures.json` records source attachment, test, timestamp and SHA-256. Burst frames were selected by inspecting actual pixels: peek-50 shows the right hint, peek-53 shows the left hint, and swiping-left-deny-5 visibly shows Deny. Early peek frames can show the previous test screen and must not be used as peek evidence. No compositing or image editing was performed.

| Capture | State |
| --- | --- |
| [01](01-rest-pills.png) | Resting Yes/No and Deny/Approve pills with Why |
| [02](02-held-yes.png), [03](03-held-no.png) | Held answer swipes |
| [04](04-held-approve.png), [05](05-held-deny.png) | Held approval swipes |
| [06](06-undo-toast.png) | Undo window |
| [07](07-peek-right.png), [08](08-peek-left.png) | Both peek directions |
| [09](09-gated-queued.png), [10](10-gated-confirm.png) | Gated decision remains at confirmation |
| [11](11-why-question.png), [12](12-why-approval.png) | Why sheets |
| [13](13-why-reply-sent.png), [14](14-why-reply-failed.png) | Reply accepted and reply failure retaining text |
| [15](15-why-no-origin.png) | Current-session fallback when origin is missing |
| [16](16-why-in-review.png) | Why in the confirmation review |
| [17](17-ambiguous-question.png), [18](18-structured-choice.png), [19](19-yes-no-details.png) | Free-text, structured choice and details |
| [20](20-build-72-settings.png) | Actual build 72 Settings version and Alpha environment |

Version-dependent recheck after the bump: **3 MobilePushDevice unit passes + 1 Settings/account-actions UI pass; zero skips or failures**. The simulator app plist reports `com.agentworkforce.relayipad.alpha`, `1.1`, build `72`; the production configuration remains build `64`. [20](20-build-72-settings.png) shows the asserted Settings value. `metadata-72-capture.json` records its provenance separately from the feature captures. These repeated checks are not added to the full-suite count. Local receipts: `metadata-72.log`, `metadata-72.xcresult`, `metadata-72-summary.json`, `metadata-72-bundle.json` under the same receipt root.

The current-session fallback follows the later implementation brief (258563391448039424), which asks Why to work without the new backend fields and still offer Open and Reply. When an origin is absent or unavailable, the requester is matched by stable agent ID and the link explicitly names the agent's **current** session, with an explanation. It does not claim this is the originating session. If no agent ID matches, neither action is offered. Names are never used to infer an origin. Full recorded-origin behavior needs nullable `origin_session_id`, `origin_session_kind`, `origin_thread_id`, `origin_run_id` from relay-control #481; no backend deployment was performed or assumed.

Local receipts on Finn: `/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-alpha-72-swipe-validation-20261215/input-679.{log,xcresult}`, `input-679-summary.json`, `input-679-attachments/manifest.json`, `input-679-open-source.log`. The result bundle reports the same “Invalid frame dimension (negative or non-finite)” runtime warning also present in the earlier e6 input; it reports no test failures.

Command, from repository root:
```sh
TMPDIR=/tmp xcodebuild -project ipad/native/AgentRelayiPad.xcodeproj -scheme AgentRelayiPadStagingAlpha -configuration 'Staging Debug' -destination 'platform=iOS Simulator,id=53ABB757-3E0F-4819-836A-987E029DF4D8' -derivedDataPath '/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-alpha-71-session-scroll-20261215/DerivedData' -clonedSourcePackagesDirPath '/Volumes/Paris Drive/agent-builds/ios-staging-alpha-shell/DerivedData/SourcePackages' -skipPackagePluginValidation -jobs 2 -parallel-testing-enabled NO -collect-test-diagnostics never -resultBundlePath '/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-alpha-72-swipe-validation-20261215/input-679.xcresult' test CODE_SIGNING_ALLOWED=NO
```
