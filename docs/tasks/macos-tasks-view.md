# Workspace Tasks on macOS

Tasks sits beside Chat and Sessions in the current window navigation. Its two
sections use the workspace section heading, with due dates ascending and missing
dates last. The API's overdue and due-today flags are authoritative. Completed
tasks remain visible and no longer show urgency. The view refreshes every 30
seconds while open; Refresh is available immediately after an agent reports back.

The editor supports title, notes, optional calendar date or date/time and ownership from the agent
roster or the signed-in person (Me). It preserves another person owner when editing an existing task. Complete is a
single action. Updates include the revision; a conflict keeps the sheet open with
the server error. Spawn offers only allowed machines and their supported Codex
or Claude harnesses. Success reloads the server's ownership; a refusal leaves the
row unchanged. Existing launch receipts remain bound and do not offer a second launch. Local sessions open in Desktop; remote sessions use the existing
Cloud session URL helper. Result links accept HTTP(S) only.

## API boundary

`RelayDesktopCore/RelayTasks.swift` decodes the workspace REST task JSON and calls
`tasks.request`. The account-scoped bridge in `desktop-core` restricts operations
to list, create, update, targets and spawn, forwarding them through the existing
renewable Cloud account connection. The request carries the displayed workspace
identity; the core rejects it if the account has switched workspaces. It never exports credentials to the UI and
does not launch agents locally. The server owns spawn idempotency, target policy,
revision enforcement and ownership transitions. The UI independently filters
known EC2 node names and disallowed targets.

The client follows the published Tasks REST contract: list returns
`{owned: [], unassigned: []}`, mutations use nested `owner` values, and target
entries use `target_node`, `name`, `machine`, `allowed`, and `harnesses`. Lists and
task reads pass the caller's IANA `timezone`. A task read refreshes each active
linked launch, so a released or failed launch can move back to Unassigned and a
newly discovered native session can become a link. Terminal failed receipts are
shown as errors; a durable launch binding never offers a replacement launch.
Calendar dates remain `YYYY-MM-DD` when unrelated fields are edited. Owner input
is sent only on an explicit reassignment, so completion and ordinary edits preserve
the server's link between a launch and the ownership it assigned.

`FixtureRelayTasksClient` is an explicitly injected, in-memory test/preview
client. `RelayTasksTests` decodes representative JSON and exercises ownership,
completion, stale revisions, target policy and the real socket bridge encoding.
To write native light/dark renders at narrow/wide sizes, set `TASKS_RENDER_DIR`
and run the Swift test suite (through the host's heavy-work queue where required).

## Platform reuse

The authenticated `desktop-core` bridge, contract and route restrictions are
shared by macOS, GTK and Windows. GTK can use `tasks.request` with the same
workspace API and its existing `session_columns.rs` section handling. The Swift
wire model and fixture behavior specify the fields a GTK model should decode.
The existing `shared/RelaySessionOverview` package is session-specific and needs
no change. Linux and Windows have a Tasks button that explicitly reports the
view as unavailable on that platform and directs people to macOS. The shared
GTK path uses a Windows-specific message under `cfg(windows)`; it does not call
the Tasks API or pretend to manage tasks.

## Acceptance still requiring a backend

The response shapes have been reconciled with the published backend contract.
Verify list/create/edit/complete/spawn against staging once that backend is
available; no server deployment is part of this work. Check a rejected spawn leaves ownership unchanged, a failed
linked spawn returns only its own owner to Unassigned, and an agent's reported
result appears on refresh. No deploy or release is part of this change.

## Native fixture renders

These are actual `TasksView` AppKit/SwiftUI renders using the JSON fixture in
`RelayTasksTests`, without a Cloud account or a running core.

![Tasks at narrow width in light mode](renders/tasks-light-760.png)

![Tasks at wide width in dark mode](renders/tasks-dark-1100.png)

The other captures are [wide light](renders/tasks-light-1100.png) and
[narrow dark](renders/tasks-dark-760.png).

Use a full Xcode toolchain with its matching macOS SDK for the Swift test suite;
the standalone Command Line Tools SDK does not ship XCTest.

## Verification for this review branch

- App compilation and generated bridge contract passed. A real worktree-local
  `npm ci` ran for `flows`; no dependency directory was borrowed from another checkout.
- All 11 focused Tasks tests passed with a full Xcode toolchain and matching SDK,
  including real local socket encoding, nested owners, target discovery, launch
  failure refresh, revision conflicts, date-only editing and native renders.
- The focused Rust Tasks route test passed. Public-source, whitespace, targeted
  Rust formatting and the desktop-core code-quality ratchet passed.
- The broad Swift suite is **not green** on this host: Ghostty dictionary script
  checks and session-header Vision OCR assertions failed. It then stalled in
  `SpawnTakeOverTests.testEndProgressAndFailureStayWithTheirSessionWhenSwitchingSidebars`;
  sampling showed Vision OCR with the dispatch thread limit reached. Only that
  task-owned XCTest process was terminated. A focused header rerun still failed
  its OCR assertion. No unrelated tests or production services were changed.
- The GTK availability and header-layout cases passed using the local
  GTK/Quartz build. Native Linux and Windows CI verification is still needed;
  task-management UI remains unavailable on those platforms.
- Live staging CRUD/completion/spawn acceptance remains unverified against the
  published API. This branch does not merge, deploy or release the backend.

## Maintainer preflight

Linux and Windows now expose a Tasks button with an explicit platform-specific
unavailable message and an Unreleased changelog note. The Windows title is
selected with `cfg(windows)`; both platforms use the existing desktop information
dialog path. The GTK test confirms that this action leaves Sessions selected
and makes no Tasks API request.

The branch was rebased onto current `origin/main` (`0c0501f`, already an ancestor).
`scripts/generate-contract.sh` was rerun successfully with no generated contract
drift. The focused GTK availability case, existing GTK header-layout case, all
11 Swift Tasks tests, public-source check, formatting checks and GTK code-quality
ratchet passed. The prior broad-suite and staging limitations above remain open.
