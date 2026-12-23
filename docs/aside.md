# Aside chats

Aside is an AI browser whose chats are agent sessions on this computer. On
macOS Agent Relay lists each chat a person started there as an **injectable
session** ([injectable-agents.md](injectable-agents.md)), like a Codex thread:
each is its own agent with its own name.

> **Before landing.** `agent-relay-node` is pinned to
> `91c3af33a4cc1cc94edd8471fbbc84ee6aa5a5ee`, the head of
> [relay #2532](https://github.com/AgentWorkforce/relay/pull/2532), which is
> **not merged**. Move the pin in both Cargo.toml files to the merged commit,
> refresh both lockfiles and run `scripts/generate-contract.sh` first.

Listing chats, delivering to them and verifying the bridge's caller are the
core's; `docs/harnesses/aside.md` in AgentWorkforce/relay is the contract. This
repository has the session list and the bridge's MCP side.

The hosted MCP server that Settings › Providers › Aside adds to Aside is
separate. It neither lists nor wakes a chat, and nothing below depends on it.

## How messages travel

- **Per chat, by choice.** The person turns on Receive messages for each chat.
  Aside chats are never activated automatically.
- **In.** The core queues a message with `aside session queue`, framed like
  every other relayed message. It starts a turn in the chat.
- **Replies.** The core sends the chat's final answer to a delivered direct
  message back to its sender. The chat needs no tool for that. A channel post
  gets no automatic answer.
- **Out.** An Aside chat's shell is sandboxed: it cannot run the helper or reach
  the session socket. A message the chat starts itself, as this session, needs
  the bridge below.

## In the session list

An Aside chat is a session of kind `aside`, labelled "Aside", with the generic
icon (the apps bundle no Aside artwork). It has no folder and is not uploaded.
The core names an untitled chat "Aside chat". In the list of sessions that
question escalation reaches, Aside is under *Asked in the session as usual*.

An Aside chat works in the person's own signed-in browser, so turning on Receive
messages asks first, on every surface: once for a chat, or once for all the
Aside chats of a bulk selection. Turning it off never asks. Sending from the
Chat page puts other sessions on the relay; for an Aside chat it says to turn on
Receive messages instead. The words are `AsideChatCopy` on macOS and
`models::aside_chats` on GTK. Linux and Windows have the same code, but the core
lists no Aside chat there.

## The bridge

> **Not installed.** Nothing adds this bridge to Aside yet, so today an Aside
> chat has none of the tools below. `aside_bridge::server_entry` is the seam: it
> builds the entry an installer would write. That entry needs a name other than
> the hosted server's.

`agent-relay-probe aside-mcp` (`desktop-core/src/aside_bridge.rs`) is an MCP
server on stdin and stdout. Aside starts an MCP server outside the chat's
sandbox, as a child of its daemon and anew for every use, so the bridge keeps no
state.

| Tool | Arguments besides `session_id` | Request to the core |
|---|---|---|
| `send_relay_message` | `to`, `text`, optional `reply_to` | `POST /send` with `to`, or `address` for `agent@machine` |
| `post_relay_channel` | `channel`, `text`, optional `thread_id` | `POST /send` |
| `list_relay_agents` | | `GET /agents` |
| `whoami` | | `GET /whoami` |

The names are those the core prints on a delivered message. A `reply_to` reply
sent during the turn replaces the automatic answer.

Nothing Aside passes to the server says which chat is calling, so every tool
requires `session_id`, the chat's own Aside session ID, and sends it as
`X-Relay-Aside-Session`. The bridge checks only the arguments' shape and refuses
any it does not know, such as a sender. **The core decides whether to believe
the ID**: the caller must be a direct child of the signed Aside daemon, and the
chat must be registered and mid-turn.

Every failure is an MCP tool error (`isError`) that says what happened. A chat
that is not on the relay is told to ask the person to turn on Receive messages;
a claim that was not verified, too many requests and an unknown reply target
have their own advice; any other refusal carries the core's code and message.
When a send may have reached the core but no clear answer came back, a 5xx
included, the error says so and tells the chat not to send it again.

## Known risks

- **A send cannot be tied to one chat.** The core can verify that a process is
  the Aside daemon's direct child and that the claimed chat is mid-turn, not
  that this chat's turn made the call. Another program the daemon starts
  directly could send as a different chat, if that chat is on the relay and
  mid-turn at that moment.
- **Going back to an older core loses its state.** A core without the `aside`
  kind cannot read a store that holds an Aside registration. It backs the store
  up and starts empty, so agents must be put on the relay again.
- **Message text is briefly visible to the same user's programs.**
  `aside session queue` takes the text only as an argument, so it is in the
  process list while the command runs.

## Not verified

- The whole path against a running Aside with this core: listing, delivery, and
  a bridge call the core verifies. The bridge is tested against a synthetic core
  only.
- That a model reliably passes its own session ID. A wrong one is refused unless
  it names another chat that is on the relay and mid-turn (see above).
- How a chat behaves with both the hosted server and the bridge.
- Aside on Windows.
