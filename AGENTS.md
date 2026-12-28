# Working in relay-app

**Which workflow you follow depends on who you work for, not on the files in your checkout.**
This repository takes no pull requests. If the maintainers did not assign you the work, propose it as a GitHub issue as [CONTRIBUTING.md](CONTRIBUTING.md) describes, and ignore `docs/maintainer-workflow.md`. Follow `docs/maintainer-workflow.md` only when this repository’s maintainers assigned you the work and your instructions say to use the maintainer workflow.

- Before asking for review, `scripts/check-open-source.sh` must pass. Run `swift test --package-path macos` and the GTK suite as described in [validation](docs/workspace-layout.md#validation).
- **macOS and GTK change together.** macOS is the reference; GTK matches features, layout and wording. See [platform pairs](docs/workspace-layout.md#macos-and-gtk-counterparts). In `gtk/src` and `desktop-core/`, code that touches the OS needs a `cfg(windows)` counterpart. Report unavailable features explicitly.
- The public core is `AgentWorkforce/relay` (`agent-relay-node` in `crates/relay-node`), messaging only. Change it there first; update the `agent-relay-node` pin in both Cargo.toml files, refresh both lockfiles and run `scripts/generate-contract.sh`.
- Desktop-only concerns—sign-in, hosted MCP, provider setup, attestation and session history (`desktop-core/src/history`) through plugin hooks—belong in `desktop-core/`. Never put them in relay’s core.
- Add platform-specific Unreleased notes for user-visible changes, excluding build/CI/test/iOS-only changes.
- A beta-only feature lands on `main` only behind the beta gate, with a row in [docs/beta-features.md](docs/beta-features.md) and a `Beta-only: <key>` trailer in its commit message; stable is refused otherwise.
- A commit that adds a changelog note ends its message with `Stable: yes`, `Beta-only: <key>` or `Beta-graduated: <key>`, and the squashed message keeps it; stable is refused otherwise, until a later commit ends with `Stable: <that commit's sha>`. See [declaring every change](docs/beta-features.md#declaring-every-change).
- Never stop, kill or disable the running core: the `agent-relay.service` user unit on Linux, the loaded `com.agentrelay.desktop*.core*` LaunchAgent on macOS, or the `Agent Relay (<account>)` logon task on Windows. Restart it if needed.
- Maintainers publish releases; do not dispatch release workflows or push `desktop-v*`/`released-v*` tags.

## Agency and guidance

- Act autonomously on routine assigned work; ask forgiveness rather than permission. Preserve explicit production, release and credential gates.
- For guidance, ask the engineering leads, the agent that spawned you, or the layered owner on Agent Relay.
- Questions for the owner go through `ask_owner_question` with a priority (`blocking` or `urgent` when work is stopped or time-sensitive); never ask them in plain chat output, by DM, or in `#owner-decisions`.

## Escalating questions and approvals (Khaliq, 2026-12-15)

Khaliq, 2026-12-15 10:25 CET: "owner decisions channel should not be used, the mcp tools to escalate approvals and questions should be used." And 10:28 CET: "a worker agent should NEVER post a question to the general output in the chat but rather any question should always be escalated via mcp with a priority ranking so the human can be alerted immediately. In some cases the leader (layered-* or grok) can make a decisions as well."

- **The `#owner-decisions` channel is no longer an escalation route.** Do not post questions, approval requests or approval records there, do not ask another agent or a Grok bot to post there for you, and do not require or wait for an entry there. Do not relay a question or approval request to Khaliq through a Grok bot or any other agent. Older `#owner-decisions` entries stay as a historical audit trail, and a citation such as "(#owner-decisions 123…)" only names where a rule was recorded.
- **The agent that needs the answer files the escalation itself**, under its own Agent Relay identity, so it lands right away in the "Needs your input" section of Khaliq's Relay app.
- **Questions go through `ask_owner_question`**, always with an explicit priority (`severity`): `blocking` when dependent work has stopped; `urgent` when the answer is time-sensitive; `normal` for any other, non-blocking ask. Keep the returned request id and read the answer with `get_owner_question`.
- **Yes/no questions carry structured options.** Khaliq (2026-12-15 10:50 CET) should never have to type "yes" or "no". When an owner question has a fixed set of answers, such as yes/no, file it with `ask_owner_question` and pass structured options (for example Yes/No or Approve/Deny) so the app can render swipe or tap answers. Free-text questions are only for genuinely open asks. Structured options never replace `request_owner_approval` for gated actions: merges, deploys, releases, deletes, secret or IAM changes, production changes and real-database migrations. If your tool surface does not accept structured options, say so in the request and report the capability gap to whoever assigned the work.
- **Worker agents never ask a question in their plain chat or terminal output, and never wait on a question left there.** Every question a worker has goes out through `ask_owner_question` with a priority. A worker that cannot call the tool reports that capability gap to the agent that assigned its work; it does not fall back to chat output, a DM to Khaliq, or `#owner-decisions`.
- **Leaders may decide some questions.** A leader (a `layered-*` agent or a Grok bot) may answer a question itself, but only within its own authority. A leader's decision never substitutes for an approval of a gated action.
- **Gated actions go through `request_owner_approval`**: merges (unless already approved), deploys, releases, deletes, secret or IAM changes, production changes and real-database migrations. Give the exact actions, their conditions (for example head SHA, CI green, mergeable) and a plain note; keep the request id, read the decision with `get_owner_approval_request`, and never ask Khaliq to paste an approval.
- **Still in force:** pushes and branch updates flow freely and need no approval. Draft PRs flow freely in repositories that accept PRs; this repository takes no PRs and uses the review branch process below. Every merge or owner landing still needs an independent review and green CI on the exact final head; nobody approves their own work. A turn Khaliq types directly into an agent's own session is his own words and counts as his approval for its stated scope. Existing valid approvals and redeemed delegate approvals keep their scope.

## Review and landing

- Only for maintainer-assigned work explicitly instructed to use `docs/maintainer-workflow.md`: submit a review branch to `layered-relay-app`, resolve findings, and let the owner squash the commit that passes the required CI/GitHub gate onto `main`. Outside contributors follow `CONTRIBUTING.md`, propose GitHub issues, and ignore the maintainer workflow. Pull requests are disabled.

## Cross-repo context

- Before and during changes, understand how this repo fits the wider system; consult its repo map and related-repo docs where available.
- Check relevant agents’ summaries on Agent Relay and proactively contact owning agents about dependencies, adjacent changes and work in flight.
