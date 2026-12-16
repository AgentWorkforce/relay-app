# Workspace Tasks on macOS

Tasks sits beside Chat and Sessions in the current window navigation. Its two
sections use the workspace section heading, with due dates ascending and missing
dates last. The API's overdue and due-today flags are authoritative. Completed
tasks remain visible and no longer show urgency. The view refreshes every 30
seconds while open; Refresh is available immediately after an agent reports back.

The editor supports title, notes, optional date/time and ownership from the agent
roster or the signed-in person (Me). It preserves another person owner when editing an existing task. Complete is a
single action. Updates include the revision; a conflict keeps the sheet open with
the server error. Spawn offers only allowed machines and their supported Codex
or Claude harnesses. Success reloads the server's ownership; a refusal leaves the
row unchanged. Local sessions open in Desktop; remote sessions use the existing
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

The task list shape is `{owned: [], unassigned: []}`. Until backend response
shapes are published, the spawn-target decoder provisionally expects
`{targets: [{node_id, name, allowed, harnesses}]}`. Editable owner fields use the
flat names on the task record. These two contracts and the `timezone` query
parameter must be reconciled with the backend before staging acceptance. API
errors remain visible; production never substitutes example tasks.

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
no change. No GTK or Windows UI is implemented in this macOS-first pass.

## Acceptance still requiring a backend

Verify list/create/edit/complete/spawn against staging after the backend publishes
its response shapes. Check a rejected spawn leaves ownership unchanged, a failed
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
