# Swipe to answer: yes/no questions and approvals

Simulator captures from the Debug-only fixture: Xcode 16.4 (iOS 18.5 SDK),
iPhone 16 Pro, iOS 18.6, Dec 15 2026. They show native presentation. They do not
show live owner sign-in, a real decision or push delivery.

Behavior and rules are in [OWNER-INBOX.md](../../OWNER-INBOX.md).

| State | Capture |
| --- | --- |
| At rest | ![At rest](01-rest.png) |
| Swiping right, yes | ![Yes](02-swiping-right-yes.png) |
| Swiping left, no | ![No](03-swiping-left-no.png) |
| Swiping right, approve | ![Approve](04-swiping-right-approve.png) |
| Swiping left, deny | ![Deny](05-swiping-left-deny.png) |
| Held, with Undo | ![Undo](06-undo-toast.png) |
| Two options, with their own words | ![Options](07-yes-no-options.png) |
| Gated: waits for review | ![Gated](08-gated-queued.png) |
| Gated: confirm step | ![Confirm](09-gated-confirm.png) |
| Unclear question: buttons and text | ![Fallback](10-fallback-unclear-question.png) |
| Yes/no details: buttons, no field | ![Details](11-yes-no-details.png) |

## Design source

[relay-mobile-prototype](https://github.com/AgentWorkforce/relay-mobile-prototype/tree/5513fb8a)
at `5513fb8a`. The spec it cites, `design-notes/swipe-approvals-spec.md`, was not
found in that repository, relay-app, relay-web, relay-control or on the build Macs.

| Behavior | Prototype |
| --- | --- |
| 40% commit, spring, 96-point label | `src/app/inbox.tsx`, `COMMIT`, `BUTTON`, `SPRING` |
| Drag, haptic tick, slide-off, fading color and text | `src/app/inbox.tsx`, `WaitingRow` |
| Peek on the first swipeable card | `src/app/inbox.tsx`, `WaitingRow` effect |
| Deny and Approve buttons with arrows | `src/app/inbox.tsx`, `cardActions` |
| Undo toast | `src/app/inbox.tsx`, `toast` |
| Five-second window | `src/ui/inbox-store.ts`, `UNDO_MS`, `send`, `undoSend` |
| Answer buttons and text field | `src/app/r/[id].tsx`, `AnswerCard` |
| Colors | `src/ui/theme.ts`, `decision` |

Yes/no swipes, the confirm step for gated requests and dropping an unsent decision
when the app is left are not in the prototype.

## Tests

The whole `AgentRelayiPadStagingAlpha` scheme ran on the code in this commit:

- Unit: 768 run, 767 passed, 1 skipped (production-only).
- UI: 32 run, 31 passed, 1 skipped (opt-in live sign-in).

Xcode 16.4 lacks two newer SDK names used elsewhere in the app. In the build copy
only, `allowBluetoothHFP` was renamed to `allowBluetooth` and
`.sharedBackgroundVisibility(.hidden)` was removed. The commit keeps the
originals, so it still needs a build with Xcode 27.
