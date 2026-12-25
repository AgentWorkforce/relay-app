# Message threads in iOS

Each Relay message offers **Reply in thread**, or a reply count when one is
known. A reply whose parent is outside the loaded page offers **View thread**.
The sheet loads the original parent and every reply in chronological order,
following the Relaycast `after` cursor past the 100-row page limit. Opening a
reply resolves to its canonical root. The composer sends the first or later
reply with `POST /v1/messages/:root/replies`, using the signed-in person's token
and the same idempotency key for a deliberate retry. Failed or uncertain sends
stay visible; no POST is repeated automatically.

Known replies are grouped under their parent in the main timeline, including
Alpha's combined DM/shared-session timeline. Root counts use distinct reply
IDs rather than adding fetched counts to history counts. Metadata learned by
opening a thread survives a legacy DM history refresh, in memory for the
current identity/workspace. A thread refresh updates its parent indicator.
Foreground thread sheets reconcile every five seconds and on existing DM or
channel APNs refresh notifications. This uses the app's existing push/poll
architecture; it does not introduce a messaging WebSocket or SSE connection.
Leaving the foreground stops the sheet's poll. Changing identity or workspace
clears its cache, and changing conversation closes the sheet.

Shared agent session logs preserve thread fields. A thread in somebody else's
DM or in a channel is read only here; the app never sends as the inspected
agent or infers membership from a transcript. The person's existing DM with
the inspected agent permits replies. Inbox **Why > Reply** continues to open
the requester conversation. Owner-request `origin_thread_id` identifies a
provider session context, and is not treated as a Relay message root.

## API audit and remaining gaps

- Relaycast's channel history and message detail projections expose
  `thread_id` and `reply_count`. The iOS decoder also accepts `threadId`,
  `parent_id`, `parentId`, `reply_to`, `replyTo`, `thread_reply_count`,
  `threadReplyCount`, `replyCount`, `thread_participants`,
  `threadParticipants`, `last_reply_at`, and `lastReplyAt`.
- Relaycast `packages/server/src/engine/dm.ts:getDmMessages` selects neither
  `messages.threadId` nor reply counts. It returns replies alongside ordinary
  messages without the information needed to distinguish them. The workspace
  `GET /dm/conversations/:id/messages` projection likewise omits thread fields
  (`packages/server/src/engine/dmAll.ts:getDmMessagesForWorkspace`). These APIs need nullable
  `thread_id` and root `reply_count` in each row. Until that backend update,
  previously unseen DM threads have no automatic count/grouping. Opening any
  affected row still resolves the real thread through the replies endpoint,
  and the client retains that knowledge during this signed-in session. The
  client does not issue one extra request for every DM row to work around the
  missing batch metadata.
- `GET /v1/messages/:id/replies` returns `{parent, replies}`, oldest first,
  with `limit` and `after`. `POST` to the same route accepts text, blocks and
  data, requires an agent token, and supports `Idempotency-Key`. Its fanout
  handles DM participants and channels. The route/engine do not accept reply
  attachments, and the read projection omits attachment metadata. The thread
  composer therefore sends text only. Already-loaded parent attachments are
  retained from history. Full reply attachment support needs a backend update.
- iOS intentionally has no channel browser or channel conversation screen.
  Shared channel messages in Alpha session logs can open a read-only thread.
  The shared model, grouping and reply endpoint support channels and DMs;
  this change does not restore the removed Channels tab.
- Control's MCP messaging layer validates DM `reply_to` against the same
  conversation and maps replies to Relaycast's thread endpoint. iOS continues
  to use its Cloud-issued Relaycast messaging identity directly; no new Control
  route, impersonation, or provider-session thread inference is added.

## Validation

`MessageThreadsTests`, `MessageThreadReaderTests` and `MessageThreadClientTests`
cover field aliases, optional metadata, root/orphan grouping, distinct counts,
shared-session grouping, pagination and malformed/repeated pages, canonical
roots, cache invalidation, channel/DM reply routing, text-only enforcement and
retry matching. `MessageThreadUITests` uses offline fixtures to open/render a
thread, send a reply, and reconcile an incoming reply without flattening it.
The existing outgoing-message, session-timeline and Relay-log suites provide
regression coverage. Alpha's build number remains 84.
