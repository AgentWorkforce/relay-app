# iOS Alpha Orchestrator inference verification

Base: `fba35844d055d0aa1523fb5c02eda6e746b46118` (Alpha 1.1 / 85).
Review branch: `review/ios-orchestrator-inference-fix`.

## Root cause and credential contract

At the base commit, the quick prompts and composer in
`AlphaOrchestratorView` both called `ask`. `RelayWorkspaceView.alphaRoot`
supplied `alphaAsk`, which only created `AlphaComposeRequest`; its sheet
presented `compose(request:)`, the manual recipient picker. No inference
request was made. The README explicitly described that behavior.

Desktop Cloud chat (`desktop-core/src/cloud_chat.rs` and
`cloud_chat/chat_request.rs`) posts the personal Cloud conversation to
`/workspaces/:workspace/skip/chat`. It supplies agents, project context,
timezone and recent turns. The separate desktop local-provider Skip panel
is not the mobile transport.

The inspected Control checkout (`21611489`) exposes that POST in
`src/app.ts`. It requires a personal `cli:auth` principal with workspace
access, and its History tools additionally need `rth:read` and the configured
History backend. `src/store.ts` gives consented native iOS grants the ordinary
device scopes, including both scopes, plus `owner-inbox:access`; there is no
`client_kind=ios_native` exclusion at the Skip gate. Old restricted grants
must sign in again. Control's `src/skip/provider.ts` uses the server-side
`SELFHOST_SKIP_CHAT_KEY` for Anthropic and `SELFHOST_SKIP_CHAT_MODEL` (default
`claude-sonnet-4-6`). The hosted Cloud route likewise accepts a personal
session or a token with `cli:auth`.

Mobile reuses `authorizedCloudCall`, including its token refresh and one
refresh-after-401 attempt. It sends the signed-in person's Cloud access token,
not the Relaycast workspace key, to Skip. The provider key stays on Control.
A no-credential POST to the staging URL returned HTTP 401. This is not an
authenticated provider smoke test: the deployed key/model configuration and
live native-token admission were not verified, and no backend, secret, IAM or
deployment changes were made. Missing provider configuration is an explicit
503 (`skip_unavailable`) in Control, surfaced as an inference error on iOS.

## Workspace context and conversation

Each turn fetches the workspace Relaycast `/agents?status=all` and `/nodes`
feeds, without the Sessions screen's machine filter. The fleet parser reads
all online nodes advertising `relay:live-agents:v1`. Current sources and
session identities are retained; people, forwarding registrations and
duplicate addresses are excluded from agent targets.

The paginated, workspace-validated `session-intel/work-groups` reader supplies
project summaries and member sessions, including historical sessions without
a live route. Canonical `(source, sessionId)` identities link members to known
agents only when available. Failed roster reads stop the request rather than
using an empty cached list. Optional fleet/work-group failures are disclosed;
work-group authorization failures stop inference. Server History tools remain
workspace-scoped and can retrieve further evidence.

The request uses Cloud's camelCase contract, caps agents at 100, projects at
40 and members at 30, sends the latest 40 turns with 12,000 UTF-16 units per
turn, and trims optional context/older turns to stay below 120,000 JSON bytes.
Named agents are prioritized before the roster cap. Skip gets a 120-second
HTTP timeout. POSTs are not automatically retried after uncertain failures.

The Orchestrator displays user/assistant turns, references, proposed messages,
loading, errors and explicit retry. Proposed messages are informational; they
are not automatically dispatched. Conversation turns remain in memory across
navigation and clear on New chat, workspace change or account generation
change; canceled/late replies cannot enter the replacement conversation.
The existing explicit New message compose action remains separate.

## Local validation

Environment: macOS, Xcode 27.0 (27A266a), iOS 27.0 simulator
`0831B526-8A09-4F2D-BF93-27B90F5E127D` (AR Review iPhone 17 Pro).
All task build products and logs are under
`/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-orchestrator-inference-fix`.

Generate the Xcode project:

```sh
xcodegen generate --spec ipad/native/project.yml
```

Targeted tests: **passed**, 31 unit tests (9 Orchestrator + 22 request/send regressions)
and 3 UI tests, zero failures/skips; `tests-final.log`, exit 0.


```sh
xcodebuild -project ipad/native/AgentRelayiPad.xcodeproj \
  -scheme AgentRelayiPadStagingAlpha -configuration 'Staging Debug' \
  -destination 'platform=iOS Simulator,id=0831B526-8A09-4F2D-BF93-27B90F5E127D' \
  -derivedDataPath '/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-orchestrator-inference-fix/DerivedData' \
  -clonedSourcePackagesDirPath '/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-orchestrator-inference-fix/SourcePackages' \
  -skipPackagePluginValidation test \
  -only-testing:AgentRelayUnitTests/OrchestratorChatTests \
  -only-testing:AgentRelayUnitTests/OrchestratorConversationTests \
  -only-testing:AgentRelayUnitTests/OutgoingMessagesTests \
  -only-testing:AgentRelayUITests/AlphaShellUITests/testOrchestratorPromptAndComposerRunWorkspaceInference \
  -only-testing:AgentRelayUITests/AlphaShellUITests/testOrchestratorAuthorizationFailureStaysInConversation \
  -only-testing:AgentRelayUITests/AlphaShellUITests/testNativeSignInKeepsAllFourTabsLive \
  CODE_SIGNING_ALLOWED=NO
```

The native fixture validates the actual client passes the personal Cloud bearer,
POST method, nonempty workspace agents and nonempty recorded project context.
The UI tests check quick prompt routing, a typed follow-up carrying three turns,
context references, navigation retention, and a visible 403/retry without the
recipient sheet. Unit tests cover the endpoint/body, byte and field caps,
Unicode limits, remote fleet and historical members, parsing, error messages,
loading, explicit retries, concurrent-send suppression and late-reply cancellation.

Initial build attempts exposed the SwiftTerm package-plugin trust requirement
and a file-private helper use; both were resolved. The first unit run found
prefix matching of `worker-1` inside `worker-149`; identifier boundaries now
prevent that and the regression remains covered. The per-command
`-skipPackagePluginValidation` is required for SwiftTerm's build plugin in this
fresh package checkout; no global trust settings were changed.

Build and repository checks: the final Staging Debug build and
`scripts/check-open-source.sh` both **passed** (exit 0); `git diff --check`
also passed. The built plist reports bundle `com.agentworkforce.relayipad.alpha`
and `CFBundleVersion=85`. Screenshots exported from the final xcresult were
visually inspected for the conversation and 403 state.


```sh
xcodebuild -project ipad/native/AgentRelayiPad.xcodeproj \
  -scheme AgentRelayiPadStagingAlpha -configuration 'Staging Debug' \
  -destination 'platform=iOS Simulator,id=0831B526-8A09-4F2D-BF93-27B90F5E127D' \
  -derivedDataPath '/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-orchestrator-inference-fix/DerivedData' \
  -clonedSourcePackagesDirPath '/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-orchestrator-inference-fix/SourcePackages' \
  -skipPackagePluginValidation build CODE_SIGNING_ALLOWED=NO
scripts/check-open-source.sh
swift test --package-path macos \
  --scratch-path '/Volumes/Paris Drive/RelayWork/khaliqgant/jobs/ios-orchestrator-inference-fix/MacBuild'
xvfb-run -a cargo test --manifest-path gtk/Cargo.toml --features gtk --test linux_app_gtk
```

The broad macOS command compiled and ran tests, then stopped advancing in
`SettingsParityRenderingTests.testCompactRequestKeepsItsClockAndColumnsOnOneLine`.
After several minutes idle, a two-second sample showed the main thread inside
Vision OCR's `VNCRImageReaderDetector` with the dispatch thread soft limit of 64
reached and threads blocked in synchronous operations. The test process was
terminated; **the broad macOS suite did not complete**, and is not reported as
passing. Logs: `macos-tests.log` and `macos-test-hang.sample.txt`. No desktop test
or source was changed to work around it. The earlier iOS run (one failing
name-priority assertion, subsequently fixed) also left its xcodebuild runner
idle after reporting its results; that obsolete runner was terminated after
the final targeted run and final build both completed successfully.

The GTK command cannot run on this Mac (`xvfb-run: command not found`, exit 127).
No desktop source files were changed.

## Scope

The initial inference fix (`60be5b20bdd13f38be5db182c03aa33c6c0df55f`) retained
staging build 85. Khaliq subsequently authorized build 86 through iosgrok.
The follow-up changes only `CURRENT_PROJECT_VERSION` under Staging Debug and
Staging Release to 86; production's base build number stays 76 and
`CFBundleVersion` continues to reference `$(CURRENT_PROJECT_VERSION)`.

The same Staging Debug build command above was rerun after regenerating the
project; it **passed** (exit 0), and the built Alpha plist reports build 86.
The result is recorded in `build-86.log`. No source changes required
rerunning the previously passing targeted tests. The earlier test counts and
build-85 plist observation above describe the initial inference fix.

No push to alpha/main, PR, TestFlight upload, App Store Connect action,
deployment, secret/IAM change or production change is part of this work.
The branch requires independent review before landing or distribution.
