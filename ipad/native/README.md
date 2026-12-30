# Agent Relay Mobile

The native SwiftUI app runs on iPhone and iPad. It signs in through Agent Relay Cloud and connects directly to Relaycast over HTTPS and WebSocket. Its two sections show the Relay roster and direct messages; workspace channels are not shown on iOS, where they were too noisy. The compact header keeps the Agent Relay logo on the left; iPad keeps it in the left rail. On iPad, **Toggle sidebar** at the left of the detail header hides the rail and the list so the conversation fills the window, and the app remembers the choice. It can start an agent on any online machine that advertises the chosen agent type, then wait for its readiness receipt. It also shows the saved Cloud session overview and can request a new one. Agent badges use the CLI's artwork when its type is known, and the interface follows the device's light or dark appearance. It does not need a Mac bridge, local network access, or Tailscale. An internet connection is required.

The app gets the signed-in person's messaging identity from Agent Relay Cloud,
the same identity used by the dashboard and desktop app. DMs sent from any of
those surfaces therefore share one Relaycast conversation history on iPhone,
iPad, macOS, and the web. Earlier messages sent from an installation-specific
mobile agent remain in that agent's old conversations. APNs refreshes an active
message screen immediately; a slower reconciliation read remains for missed
notifications.

From **Agents**, **Search all summaries** opens workspace-wide semantic search.
Queries wait briefly while a person is typing, then show the matching summary
passage, agent, and update time. Selecting a result opens that agent's existing
conversation when one is available. Search reports empty, offline, and server
error states in place so the roster remains usable.

People in the roster and Messages list show their Cloud display name and profile
photo, including the header of an open conversation. The app loads public profile
fields from `GET /api/v1/workspaces/{workspaceId}/messaging/people` with its existing
Cloud credential and joins them to human peers by exact handle. Profile data stays
in memory and is cleared on workspace changes and sign-out. Photos use anonymous
HTTPS requests without Cloud credentials or cookies; unsafe URLs, unavailable
photos and older Cloud servers fall back to the person's initials. Agent artwork
is unchanged. This is an iPhone/iPad client integration; the macOS and Linux clients
already have their own Cloud people/avatar flow and are unaffected.

## Session history

An open agent chat reads its session's newest page from
`GET /workspaces/:ws/reflex/sessions/:id/events`, then follows
`GET /workspaces/:ws/reflex/sessions/:id/live?source=<harness>`, a server-sent
event stream, so new activity shows as it is stored. The two merge by event key.
While the stream is open the chat does not poll. When it is refused or drops,
the chat polls as before (5 s, 15 s, 60 s, then 5 minutes by age) and the stream
reopens from its last cursor with a backoff of 1 to 30 seconds. A server without
the route leaves polling alone; the app asks again when the chat is opened 10
minutes later. Both honor `Retry-After` on a 429 or 503. The start of history is
reached only when a page with events, or an older page, has a null `nextCursor`;
an empty new session does not count.

## Install

The App Store Connect listing is **Agent Relay Code** (`com.agentworkforce.relayipad`). Its Home Screen label is **Agent Relay**. The same TestFlight invitation works on iPhone and iPad.

After installing, tap **Sign in**, then **Continue sign-in**: the Agent Relay page opens inside the app (`ASWebAuthenticationSession`, sharing Safari's cookies, never switching to Safari). Sign in there and approve this device; the app closes the page itself once Cloud reports the approval. **Cancel** leaves sign-in waiting, and **Continue sign-in** reopens the page. The app stores the Relaycast workspace key, the person's Cloud-issued messaging token, and a Cloud refresh token in the iOS Keychain. Sign out in Settings to remove them. Users who signed in before build 8 need to tap **Enable summaries** once in Settings to grant the Cloud credential. When a generated summary is unavailable, the app shows the agent's published objective, its native session title, and the original user request from uploaded session events, when available. Native titles arrive with the roster and do not request generation. OpenClaw and Hermes gateway agents have a title but no linked single conversation; their agent IDs are not used to request History summaries.

In **Agents**, the roster shows reachable peers by default; choose **All** when you intentionally need inactive history. Both filters exclude your signed-in identity and old forwarding names from renamed agents. Other people remain available to message. Temporary Relaycast database overloads are retried automatically for safe reads using the server's requested delay. Tap **Start an agent** to choose an online machine and one of the agent types it advertises. The first time you use a project on that machine, save its name and full folder path there, starting with `/` (`~` is not expanded); the app keeps a project list per machine for future starts. Folders on an external drive may not be readable by the machine's background agents. A project is optional for a general task. Enter a unique agent name and task, then start it. The app waits for the machine's readiness receipt, or for the machine to list the agent as running, before claiming the agent is running; if neither arrives within about two minutes it says the start is unconfirmed so you can check **Agents** before trying again. A failed start explains the cause and keeps the machine's message under **Details**. A live fleet agent has a **Release** button in its detail view; the app confirms the stop and checks the node's receipt. To branch off a Claude or Codex agent's conversation, tap the fork button beside **Call** in its detail view, optionally say what the fork should do next, and tap **Fork session**: the agent's computer starts a new agent in the same folder with a copy of the whole conversation (Claude's `--fork-session`, Codex's `thread/fork`), and the original keeps running. Only the computer's signed-in owner can fork its sessions, and the computer must run an Agent Relay that advertises forking; otherwise the sheet says to update it. Pin an agent from its row to keep it at the top of that section; pins are saved per workspace and section on this device. Agent rows show the machine as `@machine`. In a conversation, tap the paperclip to upload files and include them with a message; tap a received or sent attachment to open its download link. Chat messages clear from the composer immediately, show a pending bubble, and can be edited again if delivery cannot be confirmed. Each direct message you send, and each direct message in an agent's session log that you or an agent sent, shows **Delivered** with the time the recipient's software accepted it (`accepted_at`), then **Read** with the time an agent's explicit read was recorded (`explicit_consume.recorded_at`). A message waiting to be accepted shows **Sent**; without evidence it shows **Sent · delivery unknown**, never **Read**. Group and channel messages have several recipients and show no receipt. New incoming messages show a blue dot on iPhone and iPad; opening the chat clears it, and the device remembers that state after restart. The app reconciles relay presence every 30 seconds while open, when returning to the foreground, and when switching tabs. **Messages** shows agent conversations only while their peer is reachable on the current relay roster; cached metadata and the **All** roster filter cannot restore a departed agent. People’s conversations remain available while they are offline. Existing messages are retained on Relaycast and return if the agent rejoins. Machine menus combine hostname variants (case, punctuation, and `.local`) and filter all matching agents together. In **Messages**, swipe left on a conversation and tap **Hide** to remove it from the list on this device without deleting anything; it comes back when a new message arrives. **Show hidden** at the end of the list shows hidden conversations, and swiping left there offers **Unhide**. Conversation groups have local date and time dividers; swipe left to reveal each message's exact local time. VoiceOver also announces the time with each message. Web links in chat are tappable. Scrolling any list or the conversation dismisses the keyboard, as does tapping empty space in the conversation or the **Hide keyboard** button beside the message composer, the terminal composer and the search field; on iPhone an open conversation also shows **Hide keyboard** in the navigation bar while you type, and the composer stays above the keyboard. The new agent and new message fields have a **Hide keyboard** button in the keyboard toolbar. Tap **Agent overview** to collapse it; when the agent's session isn't in Cloud History it says so instead of offering **Generate**.

Workspace **channels** have no screen in the iOS app: the Channels section was removed because it was too noisy. Channel notifications still arrive as banners; tapping one opens the app and nothing more. Channels remain in the desktop apps and on the web.

Every build can start a **voice call** with an agent: tap **Call** in the conversation header, which stays next to **Detach** while you view or drive the agent's terminal. Calls use **GPT-Live** voice from OpenAI. The first call asks for consent to send call audio to OpenAI; choosing **Not now** doesn't start the call, because voice calls need GPT-Live. For each call, the app asks the Agent Relay Cloud voice broker to start a session (the broker holds the OpenAI key), then talks to GPT-Live over WebRTC. GPT-Live handles the conversation and hands each request to the app, which sends it to the agent as a DM and passes the agent's reply back for GPT-Live to say. GPT-Live bills silence, so the session closes after a minute of inactivity or when the app leaves the foreground; tap **Resume** to continue. On-device voice is not a choice; it is only the automatic fallback when GPT-Live is unavailable, out of monthly minutes or can't reconnect, so the call keeps going, and the call screen shows **On-device voice (fallback)**. The next call tries GPT-Live again. In the fallback, each spoken turn is transcribed on the device and sent to the agent as a DM, and the agent's replies are read aloud with the best installed voice for the device's language (premium, then enhanced, then the default voice; download better voices in iOS Settings > Accessibility > Spoken Content > Voices). Earlier Debug builds let people choose on-device voice; that choice is cleared, so those people get GPT-Live after agreeing to it. Choose **Open mic** or **Push to talk**; speak over the agent to interrupt it, or say "stop" or "end call". A request that sounds like it could delete, deploy, merge or spend something waits for **Send to agent** on screen. The `RelayVoiceCallEnabled` Info.plist value, which `project.yml` sets to `YES` for Debug and Release, keeps a switch for turning voice calls off in a future build. See [`docs/specs/ios-voice-call.md`](../../docs/specs/ios-voice-call.md).

Summary search is controlled by the `RelaySummarySearchEnabled` Info.plist value. `project.yml` sets it to `YES` for Debug and `NO` for Release, so **Search all summaries** is available during development but hidden from production builds.

For development, open `AgentRelayiPad.xcodeproj` in Xcode and run the `AgentRelayiPad` scheme. Its `AgentRelayUnitTests` target covers app logic such as hidden conversations. The project is generated from `project.yml` with XcodeGen. SwiftTerm supplies the terminal emulator.

### Internal staging build

Desktop Alpha's `s7g4alpha` profile is built for `https://app.public-staging.agentrelay.com`. The mobile `AgentRelayiPadStaging` scheme uses the same site. Staging Cloud supplies the Relaycast origin with the person's messaging credential; the app does not compile a staging Relaycast fallback. The ordinary `AgentRelayiPad` scheme still builds for production. The staging app is named **Agent Relay Alpha** and has bundle ID `com.agentworkforce.relayipad.alpha`, so it installs beside the production app. Its app data, Keychain service and APNs topic are separate.

To use a local development build on an iPad or iPhone:

1. Run `xcodegen generate --spec ipad/native/project.yml` from the repository root, then open `ipad/native/AgentRelayiPad.xcodeproj` in Xcode.
2. Select **AgentRelayiPadStaging** and your device, then choose **Run**. Apple development signing for the new bundle ID and its Push Notifications capability must be available to the selected team.
3. In the staging dashboard at `https://app.public-staging.agentrelay.com/cloud/dashboard`, make the shared workspace `c6f63f49-89fa-4364-8345-5abb6811f006` your current workspace. Then open **Agent Relay Alpha** and sign in. The iOS app uses Cloud's current workspace when it completes sign-in; it has no workspace picker. The production **Agent Relay** app stays installed and signed in separately.

For a separate TestFlight install, first register the Alpha bundle ID and app in Apple Developer and App Store Connect with Push Notifications. After Khaliq authorizes distribution, archive **AgentRelayiPadStaging** (its Archive action uses **Staging Release**), upload that archive to the separate TestFlight app, and invite Khaliq. No upload or release occurs from this repository change.

## TestFlight releases

Use the **iOS TestFlight** workflow's `inventory_only` option to read Apple's
current versions, processing states and **Internal Devices** build membership
without an upload or any tester changes. The read-only mode reports explicit
membership separately from the group's access to all builds. Its short-lived
API token permits only GET requests, and the report excludes credentials and
tester identities.

Increment `CFBundleVersion` and `CURRENT_PROJECT_VERSION` in `project.yml`, then run the **iOS TestFlight** workflow from GitHub Actions. The workflow uses a macOS 26 runner with a current iOS SDK, signs and uploads the app to App Store Connect, and requires the dedicated `APPLE_MOBILE_API_KEY_BASE64`, `APPLE_MOBILE_API_KEY_ID`, and `APPLE_MOBILE_API_ISSUER` repository secrets. The team API key needs Admin access for Apple's cloud-managed distribution signing. Check App Store Connect processing and the **Internal Devices** group before telling testers to update.


Voice calls are on in every TestFlight and App Store build, which also declare background audio; the workflow fails if an archive doesn't. An `app-store` upload also needs `voice_privacy_ready: true`, confirming the privacy policy and App Store privacy answers cover call audio sent to OpenAI. Choose `internal` (the default) for internal TestFlight-only builds, or `app-store` for a build eligible for App Store review and TestFlight. Internal-only uploads cannot be converted into review-eligible builds. The `app-store` path uses `ExportOptions-AppStore.plist`; uploading does not submit or publish the app. Build 33 is a draft release candidate: do not upload it until the direct account-deletion URL in Settings is implemented and tested, the live build-number inventory is checked, and a maintainer approves the upload.

Settings and the sign-in screen link to the privacy policy and support page. Settings > **Delete account** opens `https://agentrelay.com/cloud/account/delete` in an in-app Safari view (`SFSafariViewController`), so account deletion, like account creation, happens without leaving the app. That page must be deployed and verified before release; sign-out only removes this device's credentials. The draft remains blocked until that production page completes the deletion flow. `PrivacyInfo.xcprivacy` declares app-scoped UserDefaults access; it does not replace the App Store privacy questionnaire or assert that no data is collected.

## Experimental Claude continuation

On the Mac or Linux computer running Claude, enable **Continue agents from mobile
(Experimental)** in Agent Relay Settings → Relay once. This candidate requires
Claude Code 2.1.310 or later in the 2.1 release series. Restart Claude or run
`/reload-plugins` once in an already-open session after enabling the setting.
Keep that session and Agent Relay running. Send your message in the existing
mobile conversation; reading it sends nothing. The session stays in place with
its existing conversation and permissions. Native tool prompts can be approved
or denied by the verified machine owner for that single request only.

Connecting or a queued message is not a delivery confirmation. A failed or
uncertain connection asks you to check message status before trying again.
Resend only if the message is not marked Delivered; the app never resends on
its own. The failed notice can be dismissed; it comes back when the computer
reports a different state or the notice clears and returns.
The offline `MobileHandoffUITests` exercise these states without a production
account; the Mobile CI workflow saves their screenshots with the test results.

For this first experimental candidate, first enable **Accept spawns from Agent
Relay** in Settings and wait for the computer to be claimed by your signed-in
account. Mobile Claude continuation uses that existing ownership proof. Enabling
continuation before the claim is ready is refused before any plugin or setting
change; a peer message cannot establish the claim.

After your first mobile message, replies stay synced to your phone, including
replies to later messages you type in that same desktop conversation. They stay
bound to the verified owner and current control generation. Before mobile
engagement, desktop replies are not forwarded. Permission prompts for turns you
start on the desktop continue to use Claude's native desktop prompt.

The native bridge currently supports macOS and Linux only. Windows shows the
setting as unavailable until Claude's native connection is verified with named
pipes. The plugin connects directly from Claude; tool subprocesses are refused.

## Staging Alpha

Generate the project with `xcodegen generate --spec ipad/native/project.yml` and
run **AgentRelayiPadStagingAlpha**. It uses Staging Debug for development and
Staging Release for archives, with the separate `com.agentworkforce.relayipad.alpha`
identity and **Agent Relay Alpha** label. Production's AgentRelayiPad scheme keeps
its original identity and appearance. Staging Debug defines both `DEBUG` and
`RELAY_STAGING`, including the offline simulator fixtures. The Alpha scheme's
test action selects its drawer/Sessions and owner Inbox UI cases; production
keeps its existing UI cases, and Alpha-only cases skip there.
Mobile CI runs the production scheme. To run Alpha-only classes under the Alpha
scheme, dispatch Mobile CI with `staging-alpha-ui-tests` set, for example
`AlphaShellUITests`; that step fails if a selected test skips or none runs.

The alpha signs in at `https://app.public-staging.agentrelay.com` and calls
`https://api.public-staging.agentrelay.com/cloud/api/v1`. Relaycast's origin comes
from the staging workspace credential; staging never falls back to production
Relaycast. Sign-in links must belong to the app origin. Installations keep their
credentials and app data separate through their bundle identifiers.

Native device sign-in retains S256 PKCE and the workspace bound to the grant.
With the backend's device scopes plus `owner-inbox:access`, bootstrap reads the
profile, resolves that approved workspace, and obtains the messaging credential
before marking sign-in complete. Orchestrator, Sessions, Inbox, Settings, Search
and push registration use their normal paths; the client's tabs do not infer a
restricted mode from `client_kind`. Missing backend permissions still fail the
bootstrap instead of silently claiming a full session.

The alpha opens on Orchestrator, with a shared dark palette and a left navigation
drawer for Inbox, Sessions, Settings and recent conversations. The drawer stays
visible on wide iPads and slides over compact layouts. Waiting cards use live
agent status and unread state. Quick prompts and Ask Relay run Cloud Skip inference and show a multi-turn
conversation with loading, retry and authorization errors. Requests use the
signed-in person's refreshed Cloud bearer credential at
`POST /workspaces/:workspace/skip/chat`; Control holds the configured provider
API key (`SELFHOST_SKIP_CHAT_KEY`). The phone sends the workspace-wide Relaycast
roster and fleet, plus recorded `session-intel/work-groups` sessions as project
context when available. It never uses phone-local discovery or the Sessions
screen's machine filter. Missing work groups are disclosed; failed workspace
reads do not silently become an empty local briefing. References and proposed
messages are shown without automatically dispatching agent messages. Conversation
turns stay in memory across navigation and clear on New chat or account change.
The explicit New message action still opens the manual recipient picker. The plus button opens agent creation;
the microphone chooses an online agent for the existing voice-call flow.

## Alpha session summaries

Alpha 84 reads the recorded short summary with
`GET /cloud/api/v1/workspaces/:workspace/sessions/:session/summary?source=:source&kind=short`.
The source comes from the summary catalog or the published harness (Claude Code
uses `claude`), never an agent name. Control returns `{summary, title}`;
a ready nested summary has `status`, `kind`, `summary`, `model`, `builtAt` and
`state`. The title is nullable. When it is absent, rows keep their published
title and the overview shows the recorded text. Empty and unsupported summaries
are normal empty states.

Control has no generation POST. Alpha's **Refresh** action re-reads the saved
projection; generation happens upstream. Production still uses its hosted
`reflex/sessions/:session/analysis` GET and generation POST, since its configured
origin does not expose the Control summary route. Only an explicit
`session_not_found` 404 suppresses the action; a route or generic 404 stays a
retryable error.

## Staging owner Inbox

The staging shell scopes `AlphaInboxHost` with `client.approvalScope`, then shares its Inbox model with `OwnerApprovalInboxView(inbox:)` and the drawer badge. Other hosts can embed `OwnerApprovalInboxView(service: client.ownerApprovalService)` directly. An optional `agentArtwork` closure maps the exact requester agent ID to an existing CLI asset name; unknown agents use a terminal icon. The view supplies its own Inbox title and refresh control and uses the shell’s navigation stack.

Swipe right to approve or say yes, left to deny or say no; the buttons on each card do the same. Undo shows for five seconds, then a routine decision is sent automatically. Merges, deploys, deletes, releases, secrets, spending, production changes and any action type the app does not recognise are never sent automatically: Review shows the server-issued action targets, conditions, deadline and chosen decision, followed by a separate confirmation button. Yes/no questions never need typing; a text field appears only when a question may need your own words. **Why?** on each card shows the agent's reason, opens its session, and lets you reply; a reply is a chat message and never decides the request. Done shows settled server responses observed during this visit, with server timestamps when available; it is not a complete account history. Updated shows the last successful server read or settlement. See [the owner Inbox contract](OWNER-INBOX.md) for backend requirements and validation limits.


Sessions uses the versioned workspace `session-intel/work-groups` feed, with
Initiative and Date grouping, search, machine selection and Needs you, Working
and Unread filters. Unavailable or denied group feeds keep the Date roster
usable and display the reason. Historical group members open a read-only record;
current members open their existing authenticated conversation.

See [Staging Alpha verification](ALPHA-VERIFICATION.md) for the checked code
snapshot, simulator results and remaining live staging canary gates.

### Staging Alpha agent session log

Alpha 69 shows the agent's shared transcript and tool activity alongside Relay messages to and from its peers, including conversations outside the phone person's DM. The native layout follows the prototype session screen: title and state above the thread, plain agent replies, input bubbles, expandable activity, and a Summary/actions menu. Available earlier rows load with paging and foreground polling adds new rows.

When History has no transcript, the screen shows authorized Relay messages and published activity with a coverage note. That fallback cannot recreate unshared prompts or tool output, incoming channel deliveries, expired history or source-shortened text. It does not impersonate the agent, mark other conversations read or cross workspace credentials. See [verification and data contracts](ALPHA-VERIFICATION.md) and [fixture screenshots](verification/session-log-69/README.md).

The staging Alpha Inbox uses the same owner-request records as the dashboard.
Request details offer native Approve and Deny controls followed by explicit
confirmation. Generic owner-inbox notification taps open and refresh that Inbox;
push payloads never decide a request. Server-native auth, the dedicated alert
receiver/owner binding, per-device Alpha topic support and APNs credentials are
separate rollout requirements. See `ALPHA-VERIFICATION.md` for the precise gaps.

Alpha agent session logs open at the newest entry. Live updates follow while you
are at the end, and preserve your position while you read older activity. Native
history pages automatically at the measured top; earlier Relay messages remain
available from their load control. The Session actions menu offers **Session
diagnostics** and **Copy diagnostics**: only the requested workspace/session
UUIDs, last events GET status and per-response decoded count. No log content,
error body or credential is included.
