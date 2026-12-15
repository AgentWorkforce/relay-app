# Held member Cloud copy removal

Desktop has a separate `uploader.sessions.own_removal` request for one
`{source, session_id}`. The probe's `sessions own-removal` command reads the
attached install's workspace and its Cloud-named self-hosted History origin,
verifies the current Cloud member, obtains a fresh `rth:sync` History session,
then sends `POST /v1/delivery/sessions/own-removal` with exactly
`{account_id, source, session_id}` using that History session. It acknowledges
only a 200 JSON `updated: true` with a matching
`X-Relayhistory-Workspace-Id` header. Errors use one generic message. The
request does not change local history, upload selection, or Relay registration.
Both identity fields are limited to 512 UTF-8 bytes. The preview client does
not interpret `Retry-After` or retry automatically; a caller must retry the
request after a failure. No Desktop UI is exposed while the capability is off.

The `own-upload-removal-preview` Cargo feature is **off by default**. There is
no user-facing control or capability advertisement in this change. Keep it off
until the History writer is assigned, implements member-bound `rth:sync`
authorization and a durable per-member fence against reupload, and the Control
and browser bridges are qualified together. The provisional Control and browser
work is in `relay-control#488` and `relay-web#216`. This code does not establish
live end-to-end removal on its own.
