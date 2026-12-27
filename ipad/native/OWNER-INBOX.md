# Owner Inbox integration

The Inbox uses the configured backend and the workspace explicitly approved in
an `ios_native` device grant. Its bearer is separate from the messaging identity;
agent tokens and workspace keys never authorize owner decisions.

## Native authorization

Start `POST /auth/device/start` with `client_kind: "ios_native"`, a fresh RFC 7636
S256 `code_challenge`, and `code_challenge_method: "S256"`. The API base already
contains `/cloud/api/v1`. Open `verification_uri_complete` in the account browser
session. The person must tap **Approve Owner Inbox access** on that page.
Poll `/auth/device/token` at the returned interval with `device_code`, the
original `code_verifier`, and the device-code `grant_type`. Pending and slow-down
responses keep polling; expired, denied and consumed grants require a new start.
The pending verifier and interval survive suspension in the same private store
as the device code and are removed when the grant finishes or is cleared.

Native Owner Inbox authority requires a redemption carrying
`client_kind: "ios_native"` and a valid `workspace_id`. Persist that workspace with the credentials; a different
`whoami.currentWorkspace` must not replace it. Refresh keeps the original grant
workspace. Every successful credential rotation immediately discards prepared
cards, including late preparation responses. The app reloads and, for a decision
not confirmed yet, prepares a fresh card if the request's digest is unchanged. A
confirmation already sent is only read back, never sent again.
Older saved messaging sessions may reconnect, but carry no owner authority.
During staging rollout, a newly redeemed generic device grant can also finish
messaging sign-in. It clears all native grant markers and cannot call the owner
Inbox routes. An explicit malformed or unsupported client kind still fails;
an `ios_native` grant still requires its own valid workspace. Production grant
handling is unchanged. Moving a native grant to another workspace requires a
new authorization.

The configured browser origin is accepted for sign-in. Control's configured API
origin is accepted only for `/cloud/api/v1/auth/device/approve`, with one nonempty
`user_code` and an optional `client_kind=ios_native`. Other API paths, query
parameters, fragments, ports and origins are refused. The API entry point can
redirect to the staging dashboard or serve the native consent page. The app
continues to request PKCE; an older staging response never implies Inbox proof.

The public [device grant contract](https://github.com/AgentWorkforce/relay-control/blob/bcb03e421e8a24c937f5474e9b440d3e83b08795/docs/ios-owner-inbox-device-auth.md)
defines the server consent and session checks. The implementation does not grant
itself authority based on a client name or an Apple bundle identifier.

## Requests, review and confirmation

1. `GET /workspaces/{workspace}/delegates/inbox?inbox_version=1&limit=100` returns
   `items`, `truncated`, and `capabilities.owner_confirmation_v1`: version 1,
   `human_client_only: true`, and maximum age from 1 to 300 seconds.
2. `GET /workspaces/{workspace}/delegates/inbox/requests/{request_id}` reads
   current state through the same workspace-scoped bearer.
3. `POST .../requests/{request_id}/confirmations` prepares the exact `decision`
   and item `action_digest`. Free-text questions add `answer`. Structured
   questions add `choice_id` for one picked choice or `choice_ids` for several;
   a question with `allow_other` may send `answer` alone instead. Choices and
   words go together only on a `multi_select` question with `allow_other`
   (`choice_ids` and `answer`), as Control's `resolveSelection` accepts. A swipe
   or a tap prepares a card.
4. Undo shows for five seconds (20 with VoiceOver), then the app confirms that
   card. `POST .../confirmations/{confirmation_id}` sends only
   `confirmation_token` and the card's `action_digest`. Confirmation never refreshes credentials or retries
   its POST. Conflicts and lost responses trigger a canonical current-state read.

Structured questions contain two to ten ordered `{id, label, description?}`
choices with unique IDs. Other keys a newer server adds are ignored; a wrong
type, a duplicate or a malformed ID makes the choices read-only. The UI shows
labels, with their descriptions, in wire order. `multi_select`, `allow_other`,
`source` and an answered question's `choice_ids` are optional: absent or
malformed values read as false or absent and never hide a request.

The returned card for a structured answer must echo the selected choices
(`choice_ids` in the question's order, empty for words alone, and `choice_id`
as the first of them; a #7029 server sends only `choice_id`) and the words as
`other`, preserve the original request, item digest and flags, and supply as
its card digest Control's `selectionDigest`: the SHA-256 of compact UTF-8 JSON
`["owner-inbox-v1-choice", item_digest, choice_id]` for one choice alone,
`["owner-inbox-v1-other", item_digest, text]` for words alone, and
`["owner-inbox-v1-choices", item_digest, [ids in the question's order], text_or_null]`
otherwise. A free-text question confirms the item digest itself. Both are
validated before review and again before confirmation. The final response must
carry the selected IDs.

**How a structured question is answered:**

- An exact two-choice pair with IDs `yes`/`no`, `approve`/`deny` or
  `allow`/`deny`, or labels that read as yes and no, gets the Yes and No
  buttons and the swipe (right is yes).
- Other single-choice questions show one button per choice on the card, in
  order with descriptions; a tap answers, with the same Undo window.
- `multi_select` questions open **Answer**: a tick box per choice and Submit.
- `allow_other` adds **Other answer** and a text field; on a `multi_select`
  question, words typed there go with the ticked choices, on Submit or **Send answer**.
- Yes and No show the agent's description under the label.
- `source` shows under the question, led by "Agent reports:" because the site does not check it, for example "Agent reports: Codex · session 019b2f4e…".

## Swipes and buttons

The card follows the prototype's
[inbox.tsx](https://github.com/AgentWorkforce/relay-mobile-prototype/blob/5513fb8a/src/app/inbox.tsx).
Right approves or says yes; left denies or says no. A swipe past 40% of the card
decides and a shorter one springs back. The two buttons and the VoiceOver
actions do the same. All of them, and the request sheet, call
`OwnerApprovalInbox.decide`, which uses the prepare and confirm calls above.

The row leaves at once. Undo discards the prepared card, so nothing is sent. The
next decision ends the earlier one's window and sends it. Moving to another page
does not stop a held decision. Leaving the app ends Undo and sends it at once, in a
short background task. A notification or Control Center over the app changes
nothing. Renewing the access token keeps the decision. Switching account or
workspace drops it, and a notice says it was not sent.

**There is no second confirmation step.** The swipe, button tap, choice or
Submit is the person's decision, for every request, merges, deploys and
releases included. Control needs two calls (prepare, then confirm with the
card's token and digest) from the owner's native client session, and the app
makes both for that one action; the server asks for no separate human step
between them. Until Build 81 the app sorted requests by class and keywords
into "gated" ones and showed a "Queued decision" sheet asking to confirm again;
that client-only gate was removed. Undo is the way to take a decision back.

**Yes/no questions** are recognised in `OwnerYesNo.swift`:

- Two options are yes/no when one label starts with a yes word and the other
  with a no word. The swipe sends that option's `choice_id`.
- Without options, the text must end with its only question, which opens like a
  yes/no question ("Should I", "Do you want me to", "Is it OK to", "Proceed?")
  or is marked "(yes/no)". Alternatives ("A or B"), negatives, listed options and
  requests for information rule it out. The swipe sends `yes` or `no` as `answer`.
- When it is unclear, there is no swipe. **Answer** offers Yes, No and a text
  field. Only a plainly open question shows the field alone.

A swipe that starts on a button follows the swipe. Buttons move with their card, so
every button on it ignores the touch that dragged it.

## Why

Every card has a **Why?** button. Its sheet (`OwnerWhy.swift`) shows the agent's
note, or "No reason given", and who asked. The details sheet shows the
same section. Questions carry no separate reason on the server, so for them the
question is the only explanation.

- **Open session** appears when a listed agent's session ID equals the request's
  `origin_session_id`. Without that match, **Open …'s current session** appears when
  the requester's `agent_id` matches a listed agent, with a line saying why. Names
  are never used to match.
- **Reply** sends that same agent a chat message, the way the session's own
  composer does. It names the request and says it is a comment, not a decision. It
  never calls prepare or confirm, and the request stays in the Inbox. Trying again
  after an unclear failure reuses the same idempotency key.
- If neither ID matches a listed agent, the sheet says so and offers neither.

The agent's name at the top of a card opens the same place directly, without a
sheet: it is a button with a small chevron when either ID matches, and VoiceOver
reads the name followed by "Open session" or "Open …'s current session". When neither matches,
the name is plain text and a tap on it shows Request details like the rest of the
card. The name's button lies over the card's own button rather than inside it,
because a button inside another button's label doesn't take taps. Tapping anywhere else on the card still shows Request details.

`origin_session_id`, `origin_session_kind`, `origin_thread_id` and `origin_run_id`
come from relay-control #481, which was not merged when this was written. All four
are optional: absent, null or malformed values never hide a request. Only the
session ID is used so far.

## Missing capabilities and stored data

Missing capabilities or digests disable decisions. There is no legacy detail or
settlement fallback. Displayed review preserves targets and every condition,
including full head SHAs. Agent content is literal text with control and
bidirectional characters exposed. Questions and notes preserve paragraph breaks,
including defensive decoding of literal `\u{000A}` / `\n` separators. Cards use
a short headline and regular body text; canonical targets and decision fields
retain their exact representation. Agent-provided card URLs are not opened.
Reusable legacy approvals cannot be approved. Backgrounding (once a decision on
its way is sent), dismissal, Undo, account/workspace changes and credential refresh
discard capabilities. Tokens remain in memory and never enter notifications, logs, storage or agent messages.

## Push

Both `PUT` and `DELETE /v1/mobile/push-device` send the same tuple:
`device_token`, `environment`, and `apns_topic`. Alpha's topic is
`com.agentworkforce.relayipad.alpha`; Debug uses `sandbox`, Release uses
`production`. Account-switch cleanup includes the topic when deleting the old
identity's registration. Registration uses the messaging identity and does not
establish owner authority.

Generic approval alerts use fixed copy: title “Needs your input”; body “An agent
is waiting for you in Agent Relay.” Push arrival/tap only refreshes canonical
Inbox data. No payload grants approval authority or selects a guessed route.
Physical-device delivery and producer routing still require a live canary.

## Validation

`CloudDeviceGrantTests` covers the native start/exchange bodies, RFC PKCE vector,
fresh entropy, and redeemed workspace. `MessagingIdentityRepairTests` proves the
real saved-native sign-in keeps the approved workspace when `whoami` differs.
`MobilePushDeviceTests` checks registration and deletion topics in both APNs
environments and the build's real bundle identity.

`OwnerApprovalTests` covers prepare/confirm, choice ID/digest verification,
the Undo window, one-step sending for every class, malformed choices, single use, scope changes, refresh during
preparation, expiry, Undo, conflicts, response loss and literal content.
`OwnerYesNoTests` covers yes/no detection.
`OwnerWhyTests` covers the origin fields, matching by ID and the reply text.
`OwnerApprovalUITests` uses Debug-only synthetic cards for approval, denial,
swipes, yes/no, free-text and structured answers, Undo, conflicts and response loss. These
fixtures establish no live staging consent, real decision or APNs delivery.

A complete `ios_native` session registers with its minted messaging credential
following workspace bootstrap. Failed uploads remain eligible for the next
registration attempt; a successful upload suppresses duplicates for that token.
Simulator tests verify registration shape, authorization and retry behavior.
Physical delivery additionally requires notification permission, the production
APNs topic/credentials, and the backend owner-inbox producer/receiver routing.
A successful registration alone does not prove that routing or device display.

## Completed request details

Tap a row under **Done** to open **Request details**. The app re-reads that exact
request through the authenticated owner route and shows the full actions, targets,
conditions and agent note, or the question, available options and recorded answer.
It also shows status, requester identity, requested/decision/answer/expiry times,
environment when supplied, single-use status, approval/request IDs, action digest
and available source/session context. Older servers may omit optional fields.
Completed details have no decision or answer controls. A failed detail read shows
**Try again**; it does not submit a decision or present a stale cached request.
The sheet closes when the app goes into the background or its completed row is
cleared on an account/workspace change.

`OwnerApprovalTests` covers completed-field decoding, legacy responses, answer
mapping and re-fetching without a write. `OwnerApprovalUITests` covers opening an
approval and an answered question from Done, then closing their read-only details.
