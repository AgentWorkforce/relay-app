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

The retained Account, Privacy, About, Connection and Log out sections use the
prototype's SF Symbols, navy palette, 88-point profile, rounded 16-point cards,
52-point minimum rows, inset dividers and muted section labels.

Teammates displays the existing workspace-scoped profile directory. Reconnect,
Cloud summary authorization/continuation, privacy, support, bundled licenses,
account deletion and sign-out use the app's existing behavior. Log out requires
an explicit Cancel/Log out alert and explains that agents continue running.

Only rows with real data or actions are shown. Notification categories,
teammate agent permissions, session-sharing preferences and usage reports are
omitted, along with the unsupported profile-editor and default-machine
placeholders. There are no disabled sample controls or availability notes.
The prototype screenshots contain those sample-only rows as design reference.

## Receipts

External evidence root: `/Volumes/Paris Drive/agent-builds/`.

- `ios-alpha-67-settings-before.xcresult`: original Settings capture.
- `ios-alpha-67-prototype-reference-final.xcresult`: prototype capture after opening the Settings route and dismissing Expo Go's runtime menu.
- `ios-alpha-67-supported-unit.xcresult`: full staging unit target.
- `ios-alpha-67-supported-ui.xcresult`: Alpha shell and Owner Inbox UI suite, including Settings account actions and logout.

The temporary Expo Go capture helper was removed before the full native test runs.
Earlier reference-capture attempts show the Expo Go opening dialog or development
menu; those images are excluded from this comparison.
