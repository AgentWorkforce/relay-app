# T3 Code and Agent Relay Desktop

In Desktop's provider settings, open **T3 Code** and use **Connect** with the
address of a local T3 Code server running version 0.1.14 or later. Approve the
connection in your browser. If T3 Code asks for a pairing code, enter it on
T3 Code's approval page. Desktop keeps the MCP credential and its expiry in
the system credential store for the current Desktop profile and pairing.

Use the ordinary **Receive messages** action to add a local T3 Code chat to
Relay. Desktop also follows your existing automatic session-sharing rules.
In builds with **Chat**, select a teammate's live T3 Code thread and send a
message as your signed-in Relay account. Each thread runs on its owner's
computer and T3 Code account. Relay reports delivery through its ordinary
message status. macOS and Linux can open a live local thread in T3 Code from
its session details.

Desktop rechecks a thread's owner, session ID and presence at its exact
Relay address immediately before sending. The Relay send contract resolves
that address when it accepts the message, so reassignment between the two
operations remains possible.

**Reconnect** starts a new browser authorization. **Disconnect** clears the
local credential and attempts to revoke it in T3 Code. A disconnected thread
stops receiving on the T3 route. Core presence expires as normal, and hand-added
addresses can remain visible offline. A confirmed archive releases its Relay
address. **Full access** is a separate choice for new threads started by Relay.
Threads created in T3 Code use the modes configured in T3 Code.

## Two-Desktop acceptance

1. Sign in to two test Desktops with separate accounts in the same Relay
   workspace. Run and pair a different local T3 Code environment on each.
2. On the receiving Desktop, create a chat in T3 Code and add it to Relay
   with **Receive messages**. Repeat with the workspace's automatic sharing
   configuration using a second newly created chat.
3. Use the sending Desktop's Chat tab to find the teammate's thread and send
   a uniquely identifiable message. Check the exact Relay address, the signed-in
   sending person's identity, delivery status, and a single queued turn in T3 Code.
4. Archive the thread in T3 Code. Check that it leaves the active directory
   and cannot be selected for another send. Repeat with **Disconnect** and
   check that there is no live T3 destination and that the old bearer was
   revoked when the local server was reachable.

Live verification needs two paired Desktops. This integration does not enable
sending from inside a T3 Code chat as its Relay address. That requires a
verified binding between the T3 caller and the registered thread, including
when multiple Codex threads use the same app-server.
