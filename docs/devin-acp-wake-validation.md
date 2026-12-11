# Devin automatic wake-up validation

This review branch is held. It is not a released Desktop build, and a signed
Desktop end-to-end result has not been recorded. The public Core dependency
names merged relay #2400 at `46890f694c1b4ff659a3d8049659a586279930a6`.
Application review and signed end-to-end validation remain required.

Connecting Devin prepares automatic wake-up by default. Repair, reconnect and
workspace changes retain an explicit Off preference. Status reads do not write
setup. Changing the preference uses the existing person-control guard.

The new local registry entry is named **Relay-enabled Devin**. Devin's Agents
settings must enable that entry before a new conversation uses it. Existing
built-in conversations keep their hooks; they are not adopted by the helper.
The first implementation supports one conversation per ACP connection. Stop
pauses automatic admission until the person starts another prompt. Native
permission and elicitation decisions are passed through without approval.

The private session-socket handoff verifies the exact account, workspace,
installation, helper executable and arguments, signed native parent, owned
child process birth and held session. Offers come only from that Core's full
current registration. Core's fresh per-message approval decision still applies.
No provider bearer is returned by the handoff or put in its arguments.

Before a provider write, Core records the exact exclusive claim as Submitted.
Only the correlated successful provider completion records Delivered. An
uncertain write, lost response or abandoned process stays in doubt and is not
automatically repeated. Receipt requests run independently of native controls.

## Evidence so far

- Signed candidate `5018563b` (`2026.12.10-beta.1`, build 601) was installed
  on the owner's approved Mac. Its checksum, Developer ID signature and
  notarization validated. Connecting Devin prepared wake-up On by default,
  and the native app loaded and enabled **Relay-enabled Devin** after reload.
  Activation then refused bootstrap: the helper read Core's successful
  `{ "ok": true, "data": ... }` response as the route payload itself. A real
  Unix-socket regression reproduced that error. The response parser fix still
  needs a successor signed candidate and the live checks below; this run is
  not a successful automatic-wake proof.
- The candidate's CLI help gate found `devin-acp --help` exiting before
  answering. Help now exits successfully before runtime or account setup;
  the existing binary command-surface regression passes locally.
- 71 Desktop Rust tests passed, including the session-socket response envelope,
  actor/protocol framing, native Stop
  during authorization, explicit-Off retention, private registry updates,
  process/registration fences and person-control refusal before setup I/O.
- The actual installed native Devin runtime completed two idle turns through
  the Rust bridge and transport, then closed its owned child. That development
  proof used synthetic admission authority and no MCP servers. It does not
  prove the authenticated Core handoff or bidirectional MCP messaging.
- Headless Desktop Rust library and helper binaries type-check with the public
  Core implementation. The open-source source check passes.

## Required before a release claim

Run the repository's review and CI gates, including macOS and GTK coverage, on
the final pinned head. In the signed Desktop candidate, connect Devin without
an extra wake opt-in, enable the managed entry in Devin, and register a new
conversation. After it becomes idle, send two real Relay messages separately
and observe automatic native turns and replies through MCP. Exercise native
Stop and a permission prompt, explicit Off and repair/reconnect, then verify
that disconnect, account/workspace replacement and process exit cannot admit
another turn or replay an uncertain message. Capture screenshots from that
candidate for the setup guide only after these checks pass.

Linux and Windows report automatic wake-up as unavailable and install no
managed ACP entry. This feature does not change full-access, messaging,
capture, upload or pause preferences.
