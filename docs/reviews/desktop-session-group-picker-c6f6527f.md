# Review: Desktop session group picker

- Reviewed: `review/desktop-session-group-picker` at `c6f6527f7b119fb1182168240cee4794c9b78ff0` (merge base `809d04e2c4894b17a7eba5d8b920a5ea23c663ee`)
- Against: relay-control `11d8c92f380795b8d3bfc60393bf7a98de7d8451` (#478, includes the #471 share route), relaygate `b67e552f7faccbf2cff7a82400ee224f9f07f020` (#56)
- Landing target: relay-app `main` at `4c19a44180f65eb298e56a6aef01c2158f2b28cd`
- Reviewer: `desktop-picker-reviewer`, 2026-12-16 (CET)

## Verdict: FAIL

The request and response handling matches Control's API, and no data-loss or access-widening bug was found. Findings 1 to 3 should be fixed before landing. Findings 4 to 9 can follow.

## Findings

### 1. Blocker: cannot land on current `main`

`main` now pins relay-node `52681c43`, where `cloud_http::Unreachable` is a struct with a private field. The branch was written and tested against pin `540954bf`, where it is a unit struct.

- `CHANGELOG.md` conflicts.
- With that conflict resolved, `cargo check --lib --tests` for `desktop-core` fails with three E0423 errors at `desktop-core/src/session_access_groups/tests.rs:182`, `:292` and `:687` (`Err(Unreachable)` used as a value).
- The library still compiles, but `Err(Unreachable) =>` at `desktop-core/src/session_access_groups.rs:111` becomes a variable binding. Behaviour is the same; it adds two compiler warnings.

Fix: rebase, use `Unreachable::default()` in the tests and `Err(_)` at line 111, then run CI on the rebased SHA. With the test change applied in a scratch merge, all 33 of the module's tests pass.

### 2. Major: session owners cannot use the picker, but the docs say they can

`docs/workspace-layout.md:1438` says Cloud enforces "session-owner/access-administrator authorization", and line 1451 says "session owners can use Add group". Neither matches the servers:

- relaygate `src/sessions.ts:715-723` allows only principals in a `sessionAccessAdmins` group. It has no owner exception, and the policy default is an empty list.
- Control checks that first on GET, POST and DELETE (`src/sessions/group-share.ts:168-171`). Its docs say the route "does not widen who can administer access".

An ordinary member who opens their own uploaded session gets 403 `not_access_admin`, which Desktop shows as nothing at all: no chips, no picker, no explanation. The directory list is open to any member (#478), but Desktop reads it only after the access list succeeds (`session_access_groups.rs:448-457`), so that permission does not help them.

Fix: correct both sentences, and say in the changelog that sharing needs a session access administrator. If owners are meant to share their own sessions, that is a relaygate and Control change, not a Desktop one.

### 3. Major: a retired group looks like a live share

Control returns retired groups on the session with `state: "tombstoned"` and their saved name. The #478 contract says such entries "grant no effective read". Both apps ignore `state` when drawing chips (`gtk/src/ui/transcript/access_groups.rs:295-324`, `macos/Sources/RelayDesktop/SessionAccessGroupChips.swift:18-32`), so the chip says "shared with Design" when Design can no longer read the session. The contract comment shows this is deliberate, but the text is untrue.

Names are unique only among active groups. If "Design" is retired and recreated, a session shared with both shows two identical chips with identical remove labels. Removing the wrong one ends the live share. Only the picker adds ids to duplicate names.

Fix: mark retired chips on both platforms, for example "Design (retired)", in the chip text and the remove label. Keep the remove button: Control accepts DELETE for a retired group. Add a test with a retired and an active group of the same name.

### 4. Medium: a failed list looks the same as no access

`list()` maps 401, 403, 404, 5xx and network failure to `unavailable` with no message (`session_access_groups.rs:62-66`). Hiding 403 and 404 is reasonable. For an administrator, though, a 503 `directory_unavailable` or a network failure hides existing shares with no note. Neither app reads again until the session, account or view changes. A failed directory read hides **Add group** in the same way.

Fix: for 5xx and no answer, return `failed` with a line such as "Couldn't load sharing. Try again later." Keep 403 and 404 silent.

### 5. Low: `directory_expired` is reported as someone else's change

A grant can answer 409 `directory_expired`, which wrote nothing; Control says to publish the directory and retry. Only `directory_stale` is recognised (`session_access_groups.rs:181-183`), so this falls into the general 409 branch. A probe sent POST then GET and showed "Sharing changed elsewhere. Showing it as it is now." Nothing had changed and the grant was not applied.

Fix: treat it like `directory_stale`. Repeating the POST republishes the directory.

### 6. Low: wrong message for some 404s

For a change, every 404 except `unknown_group` reads "This session isn't on Agent Relay Cloud." (`session_access_groups.rs:195`). Probes confirmed this for `group_directory_unavailable`, `session_access_not_configured` and `workspace_not_found`, where it is wrong. This is rare, because the list must succeed before any control appears.

### 7. Low: a group retired while the session is open stays in the picker

Adding it correctly shows "That group no longer exists.", but the directory is not read again, so the menu keeps offering it until the session is reopened. Re-read the directory, or drop that row, after `unknown_group`.

### 8. Low: each open reads the access list twice

The apps call `list`, then `directory`, which repeats the access-list read (`session_access_groups.rs:450-454`). Each read makes Control check access twice and publish the directory, and relaygate writes an audit row per check. For an administrator that is four checks and two publishes per open. The `directory` call can also make several requests of up to 30 s each, while both apps stop waiting at 30 s, so a slow server hides the picker.

GTK reads when the session is drawn, even with Details closed, so each uploaded session a non-administrator opens adds a denied audit row.

### 9. Low: test gaps

- `call()` and `as_person()` have no tests: the access-list gate before the directory read, the site check that protects the bearer, and the 401 renewal.
- No UI test covers a retired group's chip.
- No test covers `directory_expired`.

## Checked and correct

| Area | Result |
|---|---|
| List groups | `GET /workspaces/{ws}/directory/groups`; reads `id` and `display_name`; skips malformed and inactive rows |
| Share and unshare | POST and DELETE send exactly `{"groupId": "<uuid>"}`, never the name or `gid` |
| Chip names | `display_name`, then the directory name, then the id |
| `directory_stale` | Same request sent once more after 1.5 s, then chips kept with a note |
| Unknown outcome (504, no answer) and version conflict | List read again; the write is never repeated |
| Refused change | Chips kept, short message shown |
| Workspace and credential | Uses the upload's workspace; the bearer is not sent to another site |
| Late answers | Dropped after the session or account changes |

## Tests

| Check | Result |
|---|---|
| `desktop-core` `session_access_groups` tests, local | 33 passed |
| GTK library tests for access groups, local | 3 passed |
| GTK app suite, local macOS | 271 passed, 1 failed; the picker test passed |
| `scripts/check-open-source.sh` | Passed |
| Swift tests, local | Not run: this machine has no Xcode, so XCTest is missing |
| Scratch merge with `main` at `0c0501fd` | Library compiles; tests do not (finding 1) |

The one GTK failure is `chat_draws_an_image_posted_over_relay`. It fails every time on this Mac, also when run alone. The branch changes no chat code and Linux CI passed the test on identical GTK source, so it looks specific to this machine. It was not run on the merge base.

`main` moved from `0c0501fd` to `4c19a441` during the review. The relay-node pin and the changelog conflict are the same there; the compile check was not repeated.

**CI:** Desktop CI [49520282167](https://github.com/AgentWorkforce/relay-app/actions/runs/49520282167) is green at the reviewed SHA but ran no tests. It compared only with the parent commit, which differs in docs alone, so every test job was skipped. The code was tested in earlier runs on this branch, and the files each covers have not changed since:

| Run | Commit | Tests that passed |
|---|---|---|
| [49518752678](https://github.com/AgentWorkforce/relay-app/actions/runs/49518752678) | `e556865f` | macOS Swift, including all 7 `SessionAccessGroupsTests` |
| [49515814669](https://github.com/AgentWorkforce/relay-app/actions/runs/49515814669) | `734d59cb` | Linux and Windows, including the picker test |
| [49512490108](https://github.com/AgentWorkforce/relay-app/actions/runs/49512490108) | `b4f9eff8` | macOS core |

All of these ran on the old relay-node pin. Nothing was tested against a live Control or relaygate.
