# Devin automatic wake-up validation

This repair branch is held. It is not a released Desktop build, and a signed
Desktop end-to-end result has not been recorded. Both manifests and lockfiles
now pin merged Core #2419 at `463083cb95a31f795bd442e1b852775bd21e271c`, which
also contains managed Devin routing (#2414), Copilot SDK proof (#2417), and
Antigravity owner DMs (#2418). Independent blocker-fix review, platform CI and
signed end-to-end validation remain required.

Connecting Devin prepares automatic wake-up by default. Repair, reconnect and
workspace changes retain an explicit Off preference. Status reads do not write
setup. Changing the preference uses the existing person-control guard.

The new local registry entry is named **Relay-enabled Devin**. Devin's Agents
settings must enable that entry before a new conversation uses it. Existing
built-in conversations keep their hooks; they are not adopted by the helper.
The first implementation supports one conversation per ACP connection. Stop
pauses automatic admission until the person submits a new accepted prompt. Native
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
  Activation refused bootstrap. A real Unix-socket regression also found that
  the helper read Core's `{ "ok": true, "data": ... }` response as the route
  payload itself; that response parser is now fixed.
- Signed candidate `60fbb1d0` (`2026.12.10-beta.1`, build 602) includes the
  parser and help fixes. Its checksum, signature and notarization validated
  before installation on the approved Mac. Wake-up prepared On by default,
  and the native app launched the signed helper with its managed arguments.
  Bootstrap still failed: the public Core router did not route
  `POST /devin/acp` to Desktop's private handler. Relay #2414 adds that exact
  route and regressions for forwarding and unavailable handlers. Its merged
  revision is included in the merged #2419 pin. Core platform CI is
  green; the Linux library lane's pre-existing Codex steering test passed on
  one same-head rerun (3,708 library tests passed). A new signed candidate
  must repeat the live checks. Neither installed candidate proves automatic
  wake.
- The candidate's CLI help gate found `devin-acp --help` exiting before
  answering. Help now exits successfully before runtime or account setup;
  the existing binary command-surface regression passes locally.
- An earlier repair iteration passed 71 Desktop Rust tests, including the session-socket response envelope,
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

### Launch eligibility policy

This branch refuses managed Devin activation unless the fixed, verified Apple
`/usr/bin/csrutil status` utility reports System Integrity Protection as fully
enabled. Disabled, custom, unrecognized, failed or timed-out reports refuse
before the Devin executable can start. This is a configuration eligibility
check, not an independent attestation that AMFI enforces the constraint. It
assumes a trusted operating system; hostile administrators, root and modified
kernels are outside the threat model. It changes no security settings. Explicit
Off remains available without this check, and status reads do not change setup.

The owner decision of 2026-12-12 is to fail closed and ship only the exact
proven OS build and architecture. Stable does not wait for macOS 15
qualification. The separate runtime qualification profile enforces that scope. Only
native `aarch64` on macOS 26.5.2, build `25F84`, is admitted. Numeric version
comes from the public Foundation API; the fixed, verified Apple
`/usr/bin/sw_vers -buildVersion` supplies the exact build through the same
bounded private-pipe mechanism. Unknown versions, builds, process architectures,
errors, macOS 15 and Intel/Rosetta processes refuse before managed launch, even
when their SIP report is fully enabled. The profile and SIP checks must both
succeed before a process can cache eligibility.

The strict enforcing qualification evidence for this exact profile is recorded
below. The older `0420cb95` diagnostic on macOS 27.2, build `26B8119`, does not add that platform
to this successor's qualified profiles. Adding a profile requires its own strict
enforcing qualification on the candidate source. This policy does not waive
independent review, CI, signed acceptance or release-authority gates.

Gate `48943822267` on `0420cb95` showed SIP disabled on both macOS 15.8.3
architectures. Its public Swift serialization matched the pinned constraint,
but its signed foreign fixture ran. Those runners can validate refusal on an
ineligible host; they cannot qualify successful kernel enforcement. Preserve the
enforcing-host substitution regression, including SIGKILL and absent-marker
assertions. A plain probe SIGKILL cannot establish enforcement because another
same-UID process could send that signal.

Unproven profiles, including both macOS 15 architectures, refuse managed
launch. They need their own strict recorded qualification before admission.
Passing on the owner's macOS 26.5.2 Apple Silicon Mac qualifies only the
recorded build and architecture under the trusted-OS assumptions above.

On each enforcing qualification host, run the strict test explicitly:

```sh
cargo test --locked --manifest-path desktop-core/Cargo.toml --lib devin_dispatch::helper::launch::tests::enforcing_host_requires_guard_and_rejects_both_substitutions -- --ignored --exact --nocapture
```

That test requires real product eligibility and both kernel rejection cases.
It fails on an Unsupported result. A passing ordinary CI refusal test does not
replace it.

### Recorded enforcing qualification

Author-run on 2026-12-12, starting at `2026-12-12T17:00:13.317054+00:00` UTC and
recorded at `2026-12-12T17:02:06.090670+00:00` UTC, from a clean committed checkout:

- Source: `9b59e6eca2ab0ead7e91cd2accc2f227fcb437f9`.
- Tree: `a42ea3d3c8c5936dff0f888c175033bb8a393592`.
- The subsequent evidence commit changes only this document; the qualified
  implementation and tests are unchanged.

The strict command above passed on the exact profile below. Build settings were
`CARGO_TARGET_DIR=/private/tmp/devin-core-route-target`, `CARGO_BUILD_JOBS=2`,
`CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0` and
`CARGO_INCREMENTAL=0`. These select build storage and resources, not launch
eligibility. No OS security setting was changed.

Read-only host output (`sw_vers`, `uname -m`, `csrutil status`, then the
three named `sysctl` values):

```text
ProductName:		macOS
ProductVersion:		26.5.2
BuildVersion:		25F84
arm64
System Integrity Protection status: enabled.
security.mac.amfi.launch_constraints_enforced: 1
security.mac.amfi.launch_constraints_3rd_party_allowed: 1
security.mac.amfi.launch_constraints_cc_types_enforced: 15
```

Exact strict substitution results and test result:

```text
B4 substitution result: unsigned=false; original_requirement="(identifier \"devin-relay-launch-test\") and cdhash H\"53d7ea3653e5a7cc2ac41b73b409d3ba8ad791fa\""; original_cdhash=53d7ea3653e5a7cc2ac41b73b409d3ba8ad791fa; foreign_requirement="(identifier \"devin-relay-launch-test\") and cdhash H\"1b55ade0558389f71ccb706e585c9069e0713bc9\""; foreign_cdhash=1b55ade0558389f71ccb706e585c9069e0713bc9; control_marker=[88]; constrained_marker=Err(Os { code: 2, kind: NotFound, message: "No such file or directory" }); constrained_status=ExitStatus(unix_wait_status(9))
B4 substitution result: unsigned=true; original_requirement="(identifier \"devin-relay-launch-test\") and cdhash H\"53d7ea3653e5a7cc2ac41b73b409d3ba8ad791fa\""; original_cdhash=53d7ea3653e5a7cc2ac41b73b409d3ba8ad791fa; unsigned script; foreign_cdhash=none; interpreter=/bin/sh; static_interpreter_requirement=Ok("(anchor apple) and cdhash H\"0c05b498be282997b3da28c91068b82717dc479a\""); control_marker=[]; constrained_marker=Err(Os { code: 2, kind: NotFound, message: "No such file or directory" }); constrained_status=ExitStatus(unix_wait_status(9))
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 2899 filtered out; finished in 2.35s
```

The matching AMFI kernel entry available from a bounded, read-only log query
for this test's fixture paths (local timestamp is Pacific time):

```text
2026-12-12 09:01:50.636 Df kernel[0:56b823d] (AppleMobileFileIntegrity) AMFI: Launch Constraint Violation (enforcing), error info: c[5]p[1]m[1]e[0], (Constraint not matched) launching proc[vc: 10 pid: 49808]: /private/var/folders/6d/0x5fkt8d01gfmmjdzkxqzwnh0000gn/T/.tmpCTIQbc/verified-image, launch type 0, failure proc [vc: 10 pid: 49808]: /private/var/folders/6d/0x5fkt8d01gfmmjdzkxqzwnh0000gn/T/.tmpCTIQbc/verified-image
```

The initial fresh run on `0d2b878e` failed because a kernel-rejected child
lost its task identity before Foundation reported termination. The qualified
source observes completion of that exact owned task for at most 100 ms after
capture failure. A still-running tokenless task remains refused. The strict
SIGKILL and absent-marker assertions are unchanged. The launch suite, including
all four normally ignored manual qualification/installed-runtime tests, passed
19 tests with zero failures. The EOF regression polls for real EOF with a
one-second bound, matching the production collector rather than assuming an
immediate close while other tests spawn children.

This is launch qualification evidence, not independent review or the signed
Desktop idle-wake/MCP acceptance below. That acceptance remains pending.

### Signed acceptance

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

## Admission and proof boundaries

The helper verifies the connected Core server's live process birth, signing
identity and installation on each exchange. It verifies its owned Devin child
before any native input is forwarded. Static installation seals are checked at
activation, while polling retains live-process checks without repeatedly
validating the whole bundle. Read-only settings report preparation, not proof
of a live message roundtrip.

A reserved offer is not permission to write. Final current policy is checked
after journal contention, then Core records Submitted before a provider write.
Off closes new admission immediately and confirms only after prior unwritten
work has positively deferred, acknowledged its actual write, or settled.
A lost/unreconciled grant keeps Off unconfirmed; already-written turns may
finish. A foreground prompt, configuration change or Stop that wins before
writing returns proven zero-write work to Core for a later offer. Uncertain
writes never become automatic retries. Receipts are scoped to their original
processes and binding, including completion after a workspace change.

An ACP completion with end_turn, refusal, max_tokens or max_turn_requests
confirms insertion into the provider turn. Cancelled/error/EOF remains in
doubt. None of these receipts confirms an MCP reply: the signed test still
requires an actual message nonce to return through Relay.

Active/queued work and retained history are bounded. Unkeyed native prompts
and automatic Relay turns have no cumulative 256-turn lifetime limit. Explicit
native idempotency keys retain exact source/content for the live session, up
to 256 keys and 8 MiB, after which a new key receives an explicit refusal.
Completed Relay receipts may leave a bounded cache because durable Core claims
remain the replay authority. Helper ticket sequence high-water marks reject
old tickets even after their terminal cache entries are removed.
