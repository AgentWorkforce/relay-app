# Settings: prototype, build 66, build 67

Native SwiftUI implementation of the dark Settings design in
[relay-mobile-prototype](https://github.com/AgentWorkforce/relay-mobile-prototype/tree/bc01b257192124573ca298cecd2612d7d6d70a7f).
The prototype was run unchanged at `bc01b257192124573ca298cecd2612d7d6d70a7f` with Expo Go SDK 58.
No prototype implementation, sample account data or dependencies were ported into the app.

All images are unmodified XCTest screenshots on the same iPhone 17 Pro simulator,
iOS 27.0 (24A434), with Xcode 27.0 (27A266a), captured December 14, 2026.
The before images show build 66 at `c19fd8c0a122c2dae0ea2bf46ab370c4adb4ec6b`.
The after images show the staging Alpha build `1.1 (67)` with local UI fixtures.
These are visual/fixture checks, not evidence of a live staging sign-in or deployment.

| Prototype | Build 66 before | Build 67 after |
| --- | --- | --- |
| <img src="prototype-top.png" width="250" alt="Prototype Settings top"> | <img src="before-top.png" width="250" alt="Build 66 Settings top"> | <img src="after-top.png" width="250" alt="Build 67 Settings top"> |
| <img src="prototype-lower.png" width="250" alt="Prototype Settings lower sections"> | <img src="before-lower.png" width="250" alt="Build 66 Settings lower sections"> | <img src="after-lower.png" width="250" alt="Build 67 Settings lower sections"> |

[Prototype middle sections](prototype-middle.png) · [Native preferences](after-middle.png)

The blue gear at the prototype's top right is Expo Go's development-tools overlay;
it is not part of the Settings implementation. The native screen uses the signed-in
account's actual profile, photo or initials and messaging handle, rather than the
prototype's sample photo and email.

## Behavior

Account, Notifications, Agents, Sharing and privacy, About and Log out retain the
prototype's order, labels and SF Symbols. The layout uses the navy surface palette,
88-point centered avatar, rounded 16-point cards, 52-point minimum rows, dividers
inset to the label and muted section labels and notes.

Teammates displays the existing workspace-scoped profile directory. Reconnect,
Cloud summary authorization/continuation, privacy, support, bundled licenses,
account deletion and sign-out use the app's existing behavior. Connection and
account-deletion rows remain available below the prototype sections. Log out
requires confirmation and explains that agents continue running.

The prototype's profile editor, notification-category preferences, shared-machine
permissions, session-sharing preferences and usage-report switch have no native
settings service. They are visibly marked unavailable, with disabled switches
announced as “Unavailable” to accessibility clients. No mock preference is saved,
no server policy is changed and an off-looking disabled switch does not assert
the server's current policy. Machines continue to be selected in the existing new-agent form.

## Receipts

External evidence root: `/Volumes/Paris Drive/agent-builds/`.

- `ios-alpha-67-settings-before.xcresult`: original Settings capture.
- `ios-alpha-67-prototype-reference-final.xcresult`: prototype capture after opening the Settings route and dismissing Expo Go's runtime menu.
- `ios-alpha-67-settings-verified.xcresult`: focused Settings capture and visual/behavior guards.
- `ios-alpha-67-unit-verified.xcresult`: full staging unit target.
- `ios-alpha-67-ui-verified.xcresult`: Alpha shell and Owner Inbox UI suite, including Settings account actions and logout.

The temporary Expo Go capture helper was removed before the full native test runs.
Earlier reference-capture attempts show the Expo Go opening dialog or development
menu; those images are excluded from this comparison.
