# Automatic wake-up for Relay-enabled Devin Desktop sessions

Status: proposed design; no implementation or wake-up capability is shipped by
this document. Implementation follows design landing and implementation priority.

## Outcome and current boundary

A person enables a local Devin session once. Later, while that conversation is
idle in Devin Desktop, an authorized Relay message starts a turn in that exact
session, appears with its real sender, and can receive a reply without the person
typing or clicking. The person keeps the ability to cancel and answer permission
requests.

Today's managed lifecycle hooks deliver pending mail at the next prompt, tool,
or stop boundary. They cannot trigger a boundary after an idle local Mac session
has stopped. Cloud API delivery and Relay-spawned headless Devin hosts are
different routes; neither proves this Desktop journey. See
[existing-session injection](existing-session-injection.md) and
[native spawn](native-spawn.md).

Devin documents [custom ACP agents](https://docs.devin.ai/desktop/acp) whose
registry entry launches a local command, and explicitly permits a wrapper in its
[custom-agent testing instructions](https://docs.devin.ai/desktop/acp-custom).
This supplies a supported launch point for a Relay-owned transport. It does not
document attaching to an already-running built-in agent's private connection.

## Proposed transport

The managed registry entry starts an installed, verified Agent Relay helper. That
helper owns a child `devin acp` connection and forwards the normal client
conversation. A private delivery channel lets the current signed-in Relay core
admit a turn while that child session is idle. Only sessions created or explicitly
loaded through this transport are eligible.

```mermaid
flowchart LR
    UI[Devin Desktop ACP client] <--> Bridge[Relay-owned ACP transport]
    Bridge <--> Runtime[Child Devin ACP runtime]
    Core[Agent Relay delivery queue] -->|bound message ID| Bridge
    Bridge -->|correlated receipt| Core
```

The implementation belongs in desktop-core, with shared capability reporting for
the native apps. Provider registry installation and account bindings remain
Desktop concerns. Reuse existing native-host delivery, journaling and process
proof where their contracts fit; do not reuse headless permission defaults for
an interactive Desktop session. If the public messaging core needs a new plugin
boundary, propose that narrow contract there before updating Desktop's pin.

### ACP behavior that must be proved first

The [ACP prompt contract](https://agentclientprotocol.com/protocol/v1/prompt-turn)
allows session updates outside active prompt turns. A wrapper can own a child
prompt request and correlate its response. Whether the installed Devin Desktop
correctly presents that externally admitted turn remains unproved.

Before product implementation, a controlled prototype must establish that the
client renders the incoming peer message and streamed answer, represents busy
and idle honestly, and offers working cancellation and permission decisions.
Passing protocol frames through a fake server is only a transport test. If the
client cannot handle this lifecycle, stop the route and request first-party
support; do not ship hidden work or a permanently pending fake user prompt.

Required forwarding rules:

- Negotiate only capabilities the child and client actually support. Keep the
  current protocol version unless both negotiate another version.
- Preserve initialization, authentication, filesystem, elicitation, tool updates,
  permission requests and cancellation. Relay does not approve permissions for
  the person or silently select broader permission modes.
- Map client and Relay request IDs into separate namespaces, restoring client
  IDs on replies. Validate the session ID on every frame. A response or update
  for a different session cannot settle a delivery.
- Admit one prompt per child session at a time. A human prompt arriving during a
  Relay turn must have defined queue/cancel behavior and visible feedback;
  cancellation takes priority. Never overwrite an unsent human draft.
- Show Relay sender attribution. A peer's text never gains the person's owner
  or approval authority by entering through ACP.

## Connected by default and existing sessions

Connecting Devin to Relay enables automatic wake-up by default, following the
owner's direct product decision on 2026-12-09. Do not add a second opt-in step.
The connection setup prepares a uniquely named local ACP agent entry. Incoming
Relay messages may then start work in a new **Relay-enabled Devin** conversation
using the person's existing Devin account.

In **Settings > Providers > Devin**, show **Automatic wake-up** as on for a
connected, prepared integration. Preserve an explicit off choice through repair,
updates, reconnection and workspace changes. Turning wake off stops new Relay
admission, while the existing chat, human prompts and permission controls remain
usable. Provider disconnect first stops admission and then removes only that
installation's managed registry entry. Keep full-access, upload, capture and
pause choices and their values unchanged. Never approve a permission request on
the person's behalf.

Merge the managed entry into the documented local registry, preserving all
unrelated entries and a restorable backup. Never replace `devin-cli` or a team
registry. If team policy prevents custom agents, report unavailable. The person
still enables the custom agent in Devin's Agents settings and opens a new
Relay-enabled conversation; this is a Devin client requirement, not an extra
Relay consent step. Offer **Reload ACP Connections** when needed without
restarting unrelated conversations.

An installed MCP or registry entry is not proof that a running chat uses this
transport. Show wake availability only after that exact chat has a live verified
binding. The label must state that the chat, Devin Desktop and Agent Relay need
to remain open. Closing the computer or its apps does not promise remote wake.

### Built-in and previously open sessions

The initial scope is new Relay-enabled sessions. Existing built-in sessions keep
their hook delivery and its next-boundary timing. Do not adopt their PID, obtain
their socketpair, rewrite their agent identity or imply that reloading hooks
converts them into a wake-capable session.

Resume is a separate acceptance item. Offer it only if the vendor supports
loading the exact native session through the selected ACP transport and a live
test proves continuity, permissions, history identity and transcript mapping.
The old host must be safely detached and no second runtime may own the session.
If that proof is unavailable, offer a new Relay-enabled conversation and clearly
state that the old conversation has not been migrated. Never copy a transcript
into a new session and call it the same session.

## Binding and admission

Bind delivery to the exact installation/build profile, Relay site and workspace,
signed-in person, provider kind, ACP session ID, helper process generation and
owned child process identity. Record the native ID from a successful create/load
response, not from a title, working directory or requested alias.

The delivery channel lives in a private per-install directory and accepts only
the verified local core. Use OS peer credentials and ownership/process-start
proof; any additional capability secret stays out of argv, logs, provider
configuration and persisted binding records. A registry path or a PID alone is
not authority. Refuse untrusted executable replacements and non-private or
symlinked state. Do not expose an unauthenticated loopback endpoint.

Recheck the binding and admission policy before dequeuing and immediately before
starting a prompt. Signing out, changing workspace, pausing delivery, revocation,
or a changed process generation stops admission. An old workspace cannot inherit
the new binding's queue or receipts. An active turn is cancelled through the
owned provider connection where supported; uncertain cancellation stays visible.
No global provider process is stopped to clean up this route.

Listing and capture controls remain separate from messaging. Enabling wake does
not resume uploads, hydrate unrelated transcripts or expand metadata discovery.
MCP OAuth scopes and the Devin Cloud PAT connection are unchanged.

## Delivery ledger and duplicate prevention

Use the existing durable queue as the message source. The bridge's journal needs
the binding generation, Relay message ID, content hash, request correlation and
delivery state; it should not introduce another retained transcript store.

1. Claim a delivery atomically for its bound session and persist admission before
   prompting. A duplicate ID with the same hash returns the existing state; a
   different hash under that ID is refused.
2. Separate waiting, admitted, active, delivered, cancelled and in-doubt states.
   Writing bytes, displaying an outgoing receipt or observing unrelated model
   output does not establish recipient delivery.
3. Settle only from a correlated outcome on the owned child connection. A
   timeout, disconnect or restart after submission remains in doubt unless the
   provider can prove the original outcome. Never blindly replay it.
4. Share a per-session claim boundary with hook delivery. A message claimed by the
   bridge cannot also drain through a lifecycle hook. If the two paths cannot
   establish exclusive ownership, leave the message pending with an explanation.
5. After a turn finishes, return to a listening idle state and accept another
   message. This must work repeatedly, beyond the lifecycle-hook timeout, without
   a user prompt, a waiting Stop hook or model polling.

Bound message size, queued work, outstanding RPCs and journal growth. Backpressure
must leave a delivery honestly pending or refused rather than silently dropping
it. Reclaim settled ledger records only when upstream acknowledgement and the
retained replay boundary still prevent an old message from running again.

Keep receipt state durable across a core restart and retire a binding when its
transport exits. A new process must re-prove itself; it cannot inherit active
authority from a saved PID. Recover pending work only within the original binding
and preserve in-doubt outcomes.

## Platforms and rollback

| Surface | Proposed scope |
| --- | --- |
| macOS | Primary live proof, on supported arm64 and x64 vendor builds. Native settings show the connected-provider default (on), preserve an explicit off, and share capability status. |
| GTK/Linux | Matching capability, default-on connection behavior, labels and failure states. Enable only where a compatible Devin Desktop ACP client and runtime are present and the same live acceptance passes. Otherwise report unavailable and retain the existing supported delivery route. |
| Windows | Unavailable in this design's first implementation: the current local Devin adapter is Unix-only. GTK's Windows view explains this and does not install a registry entry or advertise automatic wake. Supporting a generic ACP registry on Windows is not evidence that Relay's Devin binding/delivery route works there. |

Disconnecting the provider first stops admission, then removes only the managed
registry entry and retires its verified bindings. Offer the person a safe close
or cancellation for active Relay-owned turns. Preserve unrelated registry entries,
ordinary hook setup, session files and any transcript already written by Devin.
Queued mail is not silently retargeted to a different conversation. In-doubt
deliveries retain their outcome and are not replayed by rollback.

## Acceptance and implementation sequence

First prove client behavior with a controlled ACP fixture: interleaved client and
Relay IDs, multiple sessions, malformed frames, permission/cancel forwarding,
disconnects and out-of-turn updates. Then test an isolated real Devin conversation
through the documented registry on a supported Desktop build.

The real wake acceptance is mandatory:

- Observe the exact session fully stopped in the client, with no outstanding
  prompt or waiting Stop hook. Send a unique Relay nonce from another authorized
  session. Use no keyboard/mouse input to resume it. Verify the nonce appears in
  the intended conversation and its real reply reaches the original sender.
- Let it stop again and repeat with a second nonce. Keep idle longer than the
  lifecycle-hook timeout in at least one run. No model-powered inbox poll is
  running in the session.
- With two conversations and two workspace bindings, prove no cross-delivery.
  Retry the same message ID, restart the core during a pending/active turn and
  replace a process generation: each case preserves one delivery or an honest
  pending/in-doubt result.
- Exercise human input during a Relay turn, permission allow/deny, user cancel,
  closing the window, sign-out, pause, feature-off and provider failure. Verify
  cancellation reaches the correct child and other sessions remain untouched.
- Record provider/build versions, native IDs, binding generations, message IDs,
  receipt states and client evidence without credentials. State separately which
  platforms passed. A successful fake test does not count as real idle wake.

After this design lands and priority is assigned, implementation gets its own
review round. Keep the route unavailable until its platform's acceptance passes.
Update the public setup guide only with the behavior actually verified in the
candidate build. Existing-session support and release publication are separate
decisions, not implied by landing this design.
