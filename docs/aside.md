# Aside chats

Aside is an AI browser whose chats are agent sessions on this computer. On
macOS and Windows Agent Relay lists each chat a person started there as an
**injectable session** ([injectable-agents.md](injectable-agents.md)), like a
Codex thread: each is its own agent with its own name.

> **Before landing.** `agent-relay-node` is pinned to
> `319fd84aba1f679ec4875d590e2fa2ace2d470de`, the head of
> [relay #2532](https://github.com/AgentWorkforce/relay/pull/2532), which is
> **not merged**. Move the pin in both Cargo.toml files to the merged commit,
> refresh both lockfiles and run `scripts/generate-contract.sh` first.

Listing chats, delivering to them and verifying the bridge's caller are the
core's; `docs/harnesses/aside.md` in AgentWorkforce/relay is the contract. This
repository has the session list and the bridge's MCP side.

The hosted MCP server that Settings › Providers › Aside adds to Aside is
separate. It neither lists nor wakes a chat, and nothing below depends on it. A
task that joins Relay with those tools is a hosted participant with its own
name and inbox, not the chat listed here: a chat with Receive messages on needs
no tool to answer, so it should not also join that way.

## Platforms

| | macOS | Windows | Linux |
|---|---|---|---|
| Chats listed, woken and answered | Yes | Yes, never run against a real install | No: Aside has no browser for Linux, only a command-line tool |
| "Open Aside to deliver messages" | Yes | Yes, likewise untested | Shown but locked, with the core's reason |
| The bridge's requests | Yes | Yes, likewise untested | Refused: 403 `aside_not_supported` |

The core finds Aside's data in `~/.aside` (`%USERPROFILE%\.aside` on Windows),
or in an absolute `ASIDE_HOME`. The Windows support rests on Aside's own
command-line tool, its installer and its help pages. That its chat database has
the same layout there, that its daemon is signed by the same organization, and
that the daemon starts MCP servers directly are inferred. If the signature
differs, Aside reads as closed and nothing is listed or sent.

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
`models::aside_chats` on GTK.

While Aside is closed, a chat on the relay stays in the list. The core reports
it as not running, but it has not ended, so it reads Offline and Idle rather
than Finished, and Chat can still message it. Its tooltip and the note under the
composer say what a message does: wait, or open Aside.

## Opening Aside to deliver

**Settings › General › Open Aside to deliver messages** is the core's
`aside_open_to_deliver`. It is off until the person turns it on, belongs to this
computer alone and is never synced; an agent can only turn it off. A core
without it omits it from `settings.get`, and the row is then hidden.

- **Off.** A message for a closed Aside waits until the person opens it.
- **On.** A message from another agent can open the browser on this computer,
  only for a chat that has Receive messages on. Automated notices never open
  it. Other agents see the chat as present while Aside is closed.
- **Retries.** One start serves every waiting message. If Aside does not come
  up, or is closed again, the next start is at least 15 minutes later, then 1
  hour, then 4 hours. Opening Aside by hand ends the wait.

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
a claim that was not verified, a computer without Aside chats, too many requests
and an unknown reply target have their own advice; any other refusal carries the
core's code and message.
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
- **A core restart may open Aside once more.** The pauses between starts are kept
  in memory.
- **Aside can reopen with the setting off.** If it closes between the core's
  check and the delivery command, that command opens it again.
- **`ASIDE_HOME` set only in a shell profile is not seen.** The core reads its
  own environment.
- **Only the 500 most recent chats per account are listed.** An older one on the
  relay still gets its messages, but reads as closed while Aside is open.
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
- Anything on Windows against a real Aside: listing, delivery, opening Aside and
  the bridge.
