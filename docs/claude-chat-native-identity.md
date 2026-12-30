# Native Claude Chat identity

Status: candidate native transport and verified text-send adapter. Component
verification is in progress. No live native return-path acceptance or customer
release is claimed. The transport is separately selected as **Claude Desktop
Chat**; it creates no agent registration or hosted OAuth link. A Chat must
already be registered locally before a queued call can send as it.

The installed helper arguments bind the selected Relay site, workspace and
account. Site profiles also pass their explicit `--socket` path, so a helper
never borrows another profile's default socket. Tool descriptions and MCP
initialization name the selected Relay origin for the Chat's instructions.

## Observed runtime boundary

On Claude Desktop 20.10192.1, two ordinary Chat threads reached the same local
stdio MCP process. Calls contained a numeric JSON-RPC ID, tool name and
arguments; neither request-level nor parameter-level `_meta` carried a thread
ID. Reopening the app did not add one. A connection, process, server name,
model-supplied address or copied session header therefore cannot identify a
thread.

A separate uploaded diagnostic `PreToolUse` hook ran in Claude's Linux cloud
runtime, not on the Mac. It had a session ID and tool-use ID, but it could not
reach the Mac's native identity store. Adding a session-specific MCP server via
the CLI's `--cloud --mcp-config` did not make that server available to the
ordinary Chat. The CLI's accepted enqueue was not proof of tool availability.

The remote OAuth connector correctly refused `join_relay` with a Desktop
address. Its approved hosted actor remains separate. None of this work relaxes
that refusal or reuses an OAuth grant as a native credential.

## Causal tool-result witness

The read-only experiment returned a fresh random receipt in each local MCP
tool's structured result. The receipt itself granted nothing. Reading the
already-authorized native CSE API found each receipt in exactly its originating
Chat's native execution record, even though both calls used the same local MCP
process. The native envelope linked the result to its original request:

1. `control_response.response.request_id` names one `control_request`.
2. The request has the exact native tool name and original arguments, a
   `tool_use_id`, and `device_call.session_id` equal to the CSE read.
3. `result.structuredContent["anthropic/remoteToolExecution"]` reports version
   1, `completed`, `ran`, no error, and the same envelope `call_id`.
4. Its `output.mcp_structured_content` contains the transport's receipt.

`desktop-core/src/claude_chat_identity/evidence.rs` parses that narrow envelope.
It ignores ordinary transcript text, assistant assertions, copied arguments and
unrelated tools. Missing results wait; conflicting identities, repeated native
requests or repeated matching receipts refuse. Unknown or failed execution
formats refuse. Inputs and result sizes are bounded and no bodies are logged.

The parser does not fetch an API, select an account, issue a key, sign a proof
or send. Its caller must supply the authenticated native read and the immutable
locally queued call. Passing JSON from an MCP argument is not such a read.

## Required dispatch contract

An action cannot happen before the provider stores the receipt. A native MCP
adapter must first return an explicit pending result while doing nothing. A
core-owned verifier can then establish which native Chat received that exact
result and execute only the original queued operation.

The receipt is neither endpoint identity nor a bearer permission. Native
provenance additionally requires the app-owned transport, its verified Claude
runtime peer, the current provider-authenticated CSE read, a locally discovered
and validated native Chat/container mapping, and a current native registration.
An arbitrary same-UID MCP peer or possession of a receipt alone is insufficient.

Before dispatch, the implementation must enforce all of these:

- Generate at least 32 random bytes in the core, bind them to the exact queued
  call and transport connection before awaiting the provider profile, and keep
  send admission valid for at most 30 seconds. Cancellation and close traffic
  bypass request capacity. Consume a candidate before its final verification
  attempt, retaining its cancellation fence through completion.
- Fence the selected Relay origin, user, workspace and account generation, the
  Claude provider account/organization, the original native registration and
  active alias/token identity, and transport peer.
  Recheck every fence immediately before the side effect.
- Inspect only the authorized registered native Chat sources. An incomplete
  read cannot produce a negative or unique-source conclusion. A receipt found
  in more than one source is ambiguous and cannot choose the first source.
- Preserve native tool permission decisions, cancellation and all normal
  Relay sender, parent-message, delegation, rate and idempotency rules. A
  completed MCP receipt is call provenance, not owner approval.
- Dispatch each operation at most once. A network outcome that is unknown is
  never automatically repeated. Return the final outcome to the same native
  Chat through its established push path, including the actual sender and
  message ID when available.
- A transport close, sign-out, provider/account change, identity retirement or
  core restart invalidates queued work. A prior receipt cannot bind a new
  generation or another native thread.
- Keep receipt bookkeeping and provider control/auth traffic out of ordinary
  transcript export. Preserve existing selected-session sharing consent.
- Implement and prove the same boundary on macOS and Windows; explicitly
  report an unavailable native transport instead of substituting a hosted
  actor or claiming a local identity.

This must be reviewed against [the hosted runtime](hosted-mcp-runtime.md),
[service caller authentication](service-callers-auth.md), and
[the existing native dispatch contracts](cursor-copilot-existing-session-injection.md).
The live read-only receipt mapping does not establish those dispatch gates.

## Candidate setup and acceptance

On macOS and Windows, choose **Claude Desktop Chat** in tool setup after signing
in to Agent Relay. Keep Claude cloud sessions on and the default Claude Code
folder shared, with a sign-in in the Chat's organization. Restart Claude Desktop
to load the credential-free local MCP helper. Put each Chat on Relay in Agent
Relay. The helper adds one `send_relay_message` tool under this installation's
`*-native-chat` server name; it has no sender, session or credential arguments.
Other MCP servers and Claude preferences are preserved. Uninstall removes only
this installation's recognized helper entry. Linux has no native Chat helper.

### The Agent Relay plugin in Claude

Choosing **Claude Desktop Chat** (in onboarding or Settings › Providers)
installs the local helper automatically. The hosted Agent Relay tools in Chat
come from the canonical plugin in the `AgentWorkforce/skills` marketplace, and
Agent Relay cannot add that one for the person:

- Claude saves Chat plugins to the person's claude.ai account, not to this
  computer. Claude documents no API, local file, CLI or deep link that adds
  one to an individual account, so Agent Relay does not write Claude's stores
  and does not substitute a Claude Code-only install.
- On a Team or Enterprise plan, an organization Owner can sync
  `AgentWorkforce/skills` and set the plugin to **Installed by default**. That
  is the only documented fully automatic route.
- Everyone else adds it once. As soon as Claude Desktop Chat is ticked or
  chosen, macOS and GTK show the same short handoff: open Claude's Plugins
  page (`https://claude.ai/customize/plugins`, opened only when the person
  clicks **Continue in Claude**), choose **Add marketplace**, enter
  `AgentWorkforce/skills` and turn on **Sync automatically**, add the plugin,
  then select **Connect** and sign in to the named Agent Relay site. Updates
  then come from the marketplace.

The plugin is chosen only from the signed-in (or built-in) Agent Relay site,
never from input:

| Agent Relay site | Plugin | Shown as |
|---|---|---|
| `https://agentrelay.com` | `agent-relay-sessions` | Agent Relay |
| `https://app.agentrelay.com` or `https://api.public.agentrelay.com` | `agent-relay-sessions-aws` | Agent Relay — AWS production |
| any other site, including staging and custom ones | none | "There's no Claude plugin for this Agent Relay site" |

Agent Relay cannot read whether the plugin was added, so it never reports it
as added; the step stays visible while Claude Desktop Chat is chosen. A
background refresh or repair never opens a browser. To remove the plugin,
remove it on Claude's Plugins page; removing the whole marketplace also
removes every other plugin it provided. Removing Claude Desktop Chat in Agent
Relay removes only the local helper entry.

A native send returns **pending** before any effect. Core consumes the queued
call, reads only eligible registered native CSEs with the current provider login,
and requires one complete, unambiguous native tool-result witness. It then uses
the public Core's normal outbound pipeline and pushes a completion to the same
Chat. Evidence checks have a 30-second lifetime and a 16-candidate ceiling.
Registration identity is captured before profile acquisition and compared again
before each sender admission; a replacement cannot inherit a pending call.
Provider discovery, credential reads, journal writes and CLI injection run on
bounded blocking workers, outside the registration store mutex. Native events
follow provider pagination within eight pages, 4096 events and 16 MiB per Chat.
Reads check account, cancellation, peer lifetime and deadline before each page.
A complete read must contain the native provider sequence from one without gaps
or repeated sequence numbers. A terminal cursor alone cannot prove a missing
prefix or event was read. An over-limit candidate prevents a unique-source
conclusion. Incomplete evidence or missing authority never chooses another sender.

The pending result includes a correlation ID. `get_relay_call_status` accepts
that ID as a read-only lookup, after checking the verified helper and current
Relay/provider scope. It reports a terminal no-dispatch result when verification
fails or expires, without guessing which Chat should receive a push. It neither
creates sender authority nor retries a send. The lookup is scoped to the full
provider credential fingerprint; after credential rotation it may be unavailable
until the original scope is restored.

A private completion journal records the dispatch barrier and known outcome
before attempting its notice. Known results remain recoverable independently of
the 30-second admission window. Notices include the correlation ID and native
`tool_use_id`, `request_id` and `call_id`, so concurrent calls can complete out of
order. Completion has a separate ten-minute fence and still requires the same
account, provider, original registration and live helper. The pinned Claude CLI
adapter cannot certify non-submission: even its `Retry` outcome can mean a turn
was accepted but its CLI receipt was lost. Native completion notices therefore
never retry automatically. Ambiguous outcomes remain in doubt and available
through status recovery, without repeating the notice or original Relay send.
Restart recovery preserves known outcomes and marks an
interrupted dispatch unconfirmed; it never automatically replays an action.
After Core/helper reset, reopen Claude Desktop to initialize a fresh connection;
look up a retained result rather than repeating an ambiguous pending action.

Acceptance coverage is still required for this entire orchestration, beyond its
component regressions and the earlier QA round trip.

Required live acceptance remains: A and B share a helper, each receives a distinct
peer message and replies with its own exact Relay address and parent; neither can
claim the other's native identity; cancellation, sign-out and helper teardown
prevent queued effects; the final selected transcript matches replay; then repeat
on Hellerud Windows with the packaged candidate. The earlier QA inbound/history
proof does not satisfy these new reply and final-package checks.
