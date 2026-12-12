# Owner Inbox integration

The Inbox reads from the signed-in app’s configured backend and workspace, using its existing Cloud access credential. It never uses an agent token or workspace key for owner decisions. The staging shell owns the backend origin and account environment.

The supported secure contract is:

1. `GET /workspaces/{workspace}/delegates/inbox?inbox_version=1&limit=100` returns `items`, `truncated`, and `capabilities.owner_confirmation_v1` with version 1, `human_client_only: true`, and a maximum age from 1 to 300 seconds.
2. `GET /workspaces/{workspace}/delegates/inbox/requests/{request_id}` reads current state.
3. `POST /workspaces/{workspace}/delegates/inbox/requests/{request_id}/confirmations` prepares the chosen `decision`, exact `action_digest`, and `answer` for a free-text question. A swipe only prepares this card.
4. After Review and a fresh explicit tap, `POST .../confirmations/{confirmation_id}` sends only `confirmation_token` and `action_digest`. The single-use token remains in memory. Confirmation never refreshes credentials or automatically retries the POST. Failed or lost responses trigger a current-state read instead.

The base URL already contains the install’s API prefix. Legacy deployments may return readable Inbox cards without the v1 capability or digest. They remain visible with decisions disabled. Legacy approval detail GET uses `/delegates/approval-requests/{request_id}`. The legacy decision POST with `{decision}` and question POST `/delegates/inbox/questions/{request_id}` cannot provide the required single-use, client-bound server card, so they are deliberately not settlement fallbacks.

The displayed review preserves every action target and condition, including a complete head SHA. Agent content is literal text with control and bidirectional characters exposed. No agent-provided URL is opened from a card. Reusable legacy approvals cannot be approved. Backgrounding, dismissal, account/workspace/session changes and Undo discard local capabilities. No confirmation capability enters notifications, logs, storage, analytics, links or agent messages.

The current structured question submission contract is unresolved: the v1 server projects `choices: null`. If a future server supplies choices, this client displays A/B/C labels as read-only and explains the missing submission support. It does not guess option identifiers or encode a choice as an approval.

## Push and native sign-in prerequisites

Existing `PUT /v1/mobile/push-device` registration sends `device_token` and the build’s APNs `environment` using the signed-in messaging identity. Registration alone does not establish approval push production, delivery or owner routing. This change adds no lock-screen actions or guessed push category.

The generic approval alert must use fixed copy: title “Needs your input”; body “An agent is waiting for you in Agent Relay.” It must carry no action JSON, note, sender, secret or approval authority. A notification is only a hint to refresh the canonical owner Inbox. The alpha shell refreshes that Inbox on generic APNs arrival/tap and when it returns to the foreground; it does not infer approval authority or a destination from an unknown payload. Receiver schema, authenticated producer wiring, workspace/account routing and physical-device delivery must be verified before enabling it.

Cloud’s human-caller gate must accept the native device’s real sign-in evidence. A normal CLI bearer, OAuth credential or messaging-agent token is not a substitute. A missing capability, 401 or 403 leaves decisions unavailable. The existing mobile device grant has not yet been proven eligible against staging’s human-caller gate.

## Validation

`OwnerApprovalTests` exercises canonical decoding and wire bodies, queued-versus-confirmed behavior, Undo during preparation, single use, conflict and lost-response reconciliation, sign-in refusal, expiry, scope changes, unsupported choices, legacy read-only cards, literal content, Done timestamps and reset.

`OwnerApprovalUITests` uses the Debug-only `-RelayUITestOwnerApprovals` fixture with `-RelayUITestConversations -RelayUITestReset`. The staging shell must expose Inbox for this fixture. It verifies swipe directions, Undo, final confirmation, free-text answers, conflicts and response loss. These synthetic cards prove no staging sign-in, real decision, APNs delivery or release readiness.
