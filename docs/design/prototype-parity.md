# Desktop prototype parity

A page-by-page comparison of the desktop app with the design prototype at
`agentrelay-desktop-prototype.vercel.app/desktop/` (`?page=…&data=demo|many|empty`).
macOS is the reference; Linux (GTK) matches it.

How the comparison is made:

- Prototype: headless Chrome at 1280×800, dark, 2× (`page=orchestrator`, `inbox`,
  `sessions`, `session`, `settings&tab=…`), plus the session's Orchestrator
  question and answer, the Orchestrator's answer and its + menu.
- macOS: `PrototypeParityCaptureTests` renders the real `MainWindowView` against
  a fake core with six sessions, a transcript and three Inbox requests, at the
  same size. Run it with `PARITY_CAPTURE_DIR=<dir> swift test --package-path
  macos --filter PrototypeParityCaptureTests`; it skips otherwise.
- Linux: the GTK test suite's page cases.

Status: **done**, **open** (still to do), **excluded** (left out on purpose,
with the reason), **unsupported** (the data or capability does not exist yet,
so it is not faked).

## Whole window

| Item | Status | Notes |
| --- | --- | --- |
| Sidebar: Orchestrator, Inbox, Sessions, Saved views | done | Agents stays after Sessions: it shipped on alpha after the prototype was drawn. |
| Recent Orchestrator questions listed under Orchestrator in the sidebar | not done | The app keeps one Orchestrator thread per page and no list of past questions to show. |
| "+ New session" / "+ Message" at the title bar's right | excluded | Owner's instruction. New session opens from the ⌘K menu's Actions group (owner's decision); there is no ⌘N. |
| "Ask workspace" button | excluded | Removed; the owner never asked for it. |
| Skip is called the Orchestrator everywhere in the apps | done | macOS and GTK strings and their tests. |
| Skip in desktop-core's own messages and the assistant's prompt | done | Error messages, the reply line and the assistant's own prompt say the Orchestrator. |
| Prototype's demo switcher (Current / Demo, Sample data…) | excluded | A prototype-only control. |

## Orchestrator

| Item | Status | Notes |
| --- | --- | --- |
| Heading "Ask about your agents" with the mark | done | |
| Rotating last word (agents, sessions, tasks, overlaps, team, spend; 2.6 s; slide up and fade; width eases; off with Reduce Motion) | done | macOS `HomeRotatingHeading`, GTK `rotating_heading`. |
| Composer directly under the heading; Suggestions list under it (4 rows, icon, hover arrow) | done | Suggestions sit under the composer. Waiting for you stays above Suggestions; there is no cost row, since the Orchestrator has no cost data. |
| + menu titled "Ask about": Task, Person, Agent, Session, Time with their one-line descriptions | done | The prototype's menu card on both platforms. Clicking outside does not close it yet (Escape, × or a choice does). |
| Answer: "Worked for Ns" line, task cards with status, Open tasks / See the timeline | partial | "Thinking 3s" counts up while the Orchestrator answers, then "Worked for 4s" heads the answer, timed by the app. The prototype's line opens a list of steps; the local assistant reports none, so ours does not open. Task cards come from work groups, which we cannot read yet, and the app has no timeline page (not supported). |
| Running now panel: "N wait on you", Tasks with avatars and counts | done | Ours lists running tasks only; the empty state says so. |
| Answers that know what got finished | done | The core's `skip_panel.evidence` reads the session index (first prompt and last outcome per session) and cites sessions as links. |

## Session

| Item | Status | Notes |
| --- | --- | --- |
| Orchestrator button beside Open in Terminal opens "Ask the Orchestrator about this session…" | done | macOS and GTK; / also opens it. |
| Suggestions under the empty, focused field: Summarise this session, What else is related to this? | done | |
| "Ask @agent for a status update" suggestion | unsupported | The Orchestrator answers locally and cannot message an agent and wait for its reply; offering it would fake an answer. |
| Answer card in place: question, session name, answer, its actions, ×, Continue in Orchestrator → | done | The page stays put; only Continue goes to the Orchestrator and carries the question and answer. |
| "Looking at the session…" while it thinks | done | |
| Waiting for your answer card with Answer in Inbox | done | Shipped earlier as requests in their session. |
| Details: Session (Status, Agent, Machine, Folder), Sharing (Messages, Upload) | done | |

## Sessions

| Item | Status | Notes |
| --- | --- | --- |
| Search, Filter, Display | done | Filter, the Orchestrator and Display are flat, with a fill on hover or while open. |
| Orchestrator icon between Filter and Display instead of an always-open "Ask … about these N sessions" bar | done | Opens the question; its answer opens in place, as in a session. |
| "Task grouping is not available yet" note above the table | not supported | The prototype groups sessions by task with data we cannot read yet; when task grouping is chosen and there are no work groups, we say so instead of faking groups. Centred on both platforms. |
| Row: avatar, title, @agent and folder; Machine, Status, Updated, Messages, Upload | done | |

## Inbox

| Item | Status | Notes |
| --- | --- | --- |
| List with search and Waiting filter beside the selected request | done | |
| Session title and agent above the request's title | done | The title of the agent's session on this computer, over its name; the name alone for an agent elsewhere. |
| Approve and Deny directly under the request rather than pinned to the bottom | done | The answer field for a question moved with them. |
| The list's search in the title bar row (no empty strip above) | not matched (owner decision) | Kept below an empty title bar: that keeps the bar a window drag area and the Inbox's keys (J/K, A/D, Return) unchanged. Recommended to and left with the owner. |

## Settings

| Item | Status | Notes |
| --- | --- | --- |
| General | done | Same sections and rows; the update check reads "Check for updates automatically: Once a day. You choose when to install." Our beta line keeps what turning it off does. |
| Agents, Starting agents | done | Same layout. The capture fixture has no agents installed and no starting support, so ours shows the empty and unavailable states. |
| Messages | not supported | The prototype has Reply from your phone, Teammates' messages start a turn, New agents join #general and Show relay messages in full; the app has none of these settings (unsupported, not faked). Ours keeps the Orchestrator preview switch here. |
| Sharing & privacy | done | Owner decision (option A): Upload sessions (three choices in the design's words), On this Mac (Keep session history for), Reports (Share usage and error reports, with the longer note as the row's help). Under More: Automatically connect sessions to Relay, the upload explainer and Upload details. The Upload sessions note says "Sessions on the relay always upload." only on cores where joining the relay can upload; newer cores get "Putting a session on the relay doesn't upload it." Linux says "this computer". |
| Account | done | Owner decision (option A): profile with Log out…, then Workspace (name, the design's note, the plan on the right, and the sign-in health row with Check now and Sign in again when needed). The plan's limits and Manage plan are under More. Caller requests moved to the end of Starting agents as Waiting for your approval. |
| Diagnostics | done | Owner decision (option A): Copy a report for support (Copy report), then Recent requests with a Failures only switch. Under More: the log file, the build identity and the report's Build, Connections and Workspace sections. The report note says "App version, connection and workspace details": the prototype says "recent errors and settings", which our report does not hold. |
| Updates page in the sidebar | done | Owner decision (option A): the Updates page is gone; General keeps the Updates section. Check for Updates…, Update available, the core's "about" pane name and Find a setting open General; the build identity is under Diagnostics › More. |
| Find a setting (⌘K in Settings) | done | From the find-a-setting branch. |

## Pages only in the prototype

| Page | Status | Notes |
| --- | --- | --- |
| Tasks, Task | unsupported | The app has the Agents page; a task page needs the workspace's task tree. |
| Timeline, Report | unsupported | No data source in the app yet. |
| Overlaps, Overlap | unsupported | Overlap detection is not in the app yet. |

## Screenshots

Both apps save comparable screenshots on request:

- macOS: `PARITY_CAPTURE_DIR=<dir> swift test --package-path macos --filter PrototypeParityCaptureTests` (every page and Settings tab).
- Linux: `PARITY_CAPTURE_DIR=<dir> xvfb-run -a dbus-run-session -- cargo test --features gtk --test linux_app_gtk -- capture_` (the Orchestrator, a Sessions question answered in place, the Orchestrator after Continue, the Inbox, Settings, Starting agents, Sharing & privacy, Account and Diagnostics).
