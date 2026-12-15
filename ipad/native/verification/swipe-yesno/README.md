# Swipe to answer, and Why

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
| First-card peek, right | ![Peek right](12-peek-right.png) |
| First-card peek, left | ![Peek left](13-peek-left.png) |
| Why, with no reason given | ![Why](14-why-question.png) |
| Why, with the agent's note | ![Why with a note](15-why-approval.png) |
| Why, reply sent | ![Reply sent](16-why-reply-sent.png) |
| Why, reply failed: the text stays | ![Reply failed](17-why-reply-failed.png) |
| Why, when the request names no session | ![No session named](18-why-no-session-recorded.png) |
| Why, in the confirm step | ![Why in review](19-why-in-review.png) |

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
when the app is left are not in the prototype. Neither is Why.

## Tests

The whole `AgentRelayiPadStagingAlpha` scheme ran on the code in this commit:

- Unit: 776 run, 775 passed, 1 skipped (production-only).
- UI: 40 run, 39 passed, 1 skipped (opt-in live sign-in).

Two problems in `e6abca94` are fixed and have tests here:

- A swipe that started on a button also pressed it, so a swipe right from **No**
  answered No. `testSwipeStartingOnTheOppositeButtonFollowsTheSwipe` failed on that
  code and passes now.
- On iOS 27 (Xcode 27), dragging up on a card did not scroll the list. iOS 18.6
  never showed this, so `testDraggingUpOnACardScrollsTheList` passing here does not
  prove the fix. It needs a run on iOS 27.

`testWhySaysSoWhenTheAgentCannotBeReached` passed but took 106 seconds in both full
runs, with the simulator slow to report the screen. Alone it takes about 20. The
cause is not known.

Xcode 16.4 lacks two newer SDK names used elsewhere in the app. In the build copy
only, `allowBluetoothHFP` was renamed to `allowBluetooth` and
`.sharedBackgroundVisibility(.hidden)` was removed. The commit keeps the
originals, so it still needs a build with Xcode 27.
