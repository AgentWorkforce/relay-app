# Held member Cloud copy removal

Desktop has a separate `uploader.sessions.own_removal` request for one
exact `{source, session_id}`. The caller must also supply the site, account, and
workspace shown when it listed the session; a mismatch with the attached
connection is refused before any History request. Unlike `sessions.delete`,
this does not also remove delegated subagents. The probe's
`sessions own-removal` command reads the attached install's workspace and its Cloud-named self-hosted History origin,
verifies the current Cloud member, obtains a fresh `rth:sync` History session,
then sends `POST /v1/delivery/sessions/own-removal` with exactly
`{account_id, source, session_id}` using that History session. It acknowledges
only a 200 JSON `updated: true` with a matching
`X-Relayhistory-Workspace-Id` header. Errors use one generic message. The
request does not change local history, upload selection, or Relay registration.
Both identity fields are limited to 512 UTF-8 bytes. A 503 with a positive
`Retry-After` of at most 300 seconds persists a per-install deadline; a new
manual request before that deadline is refused without sending. The client
never retries automatically, and timeout or any other failure remains
unconfirmed.

The macOS and GTK session details contain a separate **Remove my uploaded
Cloud copy** control. Both require `uploader.status.workspace_capabilities.
own_upload_removal` to be explicitly `true`; absent, null, false, or unknown
capability answers hide it. The capability field accepts only a JSON boolean;
a different JSON type makes the status reply invalid and cannot enable the
control. This branch leaves the capability unset, so the
control remains hidden. A capability alone cannot authorize removal: the
`own-upload-removal-preview` build feature, operator retroactive-delete policy,
and Control `session_upload_remove_own` permission must also allow the request.
When gated on in tests, it confirms one session
request, reports success only for `updated: true`, and shows one generic
failure for a refusal or error. It does not change the Upload session switch,
local catalog, or the existing Delete from Cloud action.

The `own-upload-removal-preview` Cargo feature is **off by default**.
The client also requires Control to advertise `session_upload_remove_own`
before sending, and respects the operator retroactive deletion policy.
The `/v1/cli/login` exchange currently does not persist a 503 Retry-After;
its failure remains unconfirmed and a later explicit command may exchange
a new session. No own-removal POST is sent if that exchange fails.
There is no visible user-facing control or capability advertisement in this branch. Keep it off
until the History writer is assigned, implements member-bound `rth:sync`
authorization and a durable per-member fence and receipt against reupload,
qualifies that fence across subsequent uploads and retries, and the Control
and browser bridges are qualified together. The provisional Control and browser
work is in `relay-control#488` and `relay-web#216`. This code does not establish
live end-to-end removal on its own.
