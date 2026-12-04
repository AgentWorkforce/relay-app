# App Review password sign-in

Status: the hosted implementation is on a separate review branch. The password
account, isolated workspace and demo machine have not been provisioned or
verified. Do not submit these notes until both clean-device runs below pass.

Build 1.1 (56) was reported rejected under guideline 2.1.0 because Google's
phone verification stopped the reviewer before device approval. The complete
Resolution Center note has not yet been supplied. A successful Google sign-in
on a staff device does not verify the reviewer's path.

## Account and environment

Use the dedicated hosted App Review password sign-in, with a new Apple
review identity owning only an isolated `App Review` organization and workspace.
Do not reuse the Google account or the OpenAI plugin reviewer identity. The
production identity owner must first confirm that the browser sign-in serving
the mobile device grant supports passwords and preserves its return path.
Do not point mobile production requests at a local or unrelated identity site.

Provision through the identity service's documented administrative API. Do not
write identity or membership tables directly. If provisioning uses a temporary
password, complete its required password change before giving access to Apple;
the reviewer must receive the final password, not an expiring setup credential.
Preserve the ordinary explicit device-approval step and workspace isolation.

Store the final login in a 1Password Login item named
`Agent Relay — Apple App Review demo`. Include the verified sign-in URL and
account label in that item. Never commit its password, device codes, tokens or
cookies, or send them through Relay. Supply only the item name to coordinating
agents; a human transfers the credentials to App Review Information separately.

The workspace needs a dedicated online demo machine and a `review-demo` agent
that can answer a message. It must contain synthetic material only, with no
access to staff workspaces, repositories or credentials. Record its identity,
workspace binding and observed health in private operational evidence.

## Verification

Run twice independently against the actual environment and exact candidate
app. On each run start from a fully erased simulator or a separately clean
device: reinstalling alone does not clear Keychain or the shared browser
cookies used by ASWebAuthenticationSession. Do not use development conversation
fixtures or a pre-existing signed-in browser session.

1. Record app version/build, source SHA, device/OS, environment and UTC time.
2. Tap Sign in and Continue sign-in. Choose App Review sign-in and use only the final review password;
   no Google/Microsoft sign-in, staff phone code, email link or mailbox access.
3. Confirm the approval page names Agent Relay Mobile and only the isolated
   App Review workspace. Explicitly approve and confirm the page closes and
   the app opens that workspace.
4. Confirm the demo machine is online. Open `review-demo`, send
   `Hello from App Review`, and observe its reply in Messages.
5. Sign out and confirm authenticated workspace data is no longer available.
   For the second run, erase all app, Keychain and browser state again.

For each run retain redacted screenshots of approval, the workspace and the
message/reply, plus the result and any error. Never retain credentials or
unredacted browser/device-grant URLs in screenshots or logs. Fixture-based CI
is useful regression coverage, but does not establish this login acceptance.

## Proposed App Review notes

The exact proposed replacement for the sign-in instructions is in
`review-notes-password-proposed.txt`. It is a draft for human review, not
verified instructions for the currently submitted build. Keep the remaining
feature and privacy descriptions in `review-notes.txt` when preparing a final
notes update.

This branch does not authorize a production auth change, a deployment, an
App Store Connect edit, a new App Review upload or resubmission, or changes to
the Google account. Obtain the owner's direct go for the concrete action after
the implementation and evidence are reviewable.
