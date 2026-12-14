# Native session log — Alpha 69

The visual reference is the [prototype session screen](https://github.com/AgentWorkforce/relay-mobile-prototype/blob/bc01b257192124573ca298cecd2612d7d6d70a7f/src/app/c/%5Bid%5D.tsx). SwiftUI reimplements its centered title/state, plain agent replies, rounded input bubbles, expandable activity cards, colors and composer. No prototype implementation or sample account is imported.

These unmodified simulator screenshots use synthetic Debug fixtures. They verify native rendering and polling behavior, not the availability or completeness of a real staging agent's transcript. Source receipts are `ios-alpha-69-final-ui.xcresult`, `AgentSessionLogUITests`, December 14, 2026 23:22–23:27 UTC (December 15 in Oslo), iPhone 17 Pro, iOS 27.0.

| Unshared session: available Relay messages and published activity | Live incoming message after a poll |
| --- | --- |
| ![Relay fallback](unshared-relay-log.png) | ![Live Relay update](live-relay-update.png) |

| Shared transcript and expandable real tool output | Backed session actions |
| --- | --- |
| ![Tool activity](shared-tool-output.png) | ![Session menu](session-actions.png) |

The unshared case has no mobile-person DM and the provider events fixture returns 404. Peer DMs, sent channel text and published activity still appear; the next poll adds a peer reply once. The shared case uses the existing paged provider-event contract and opens a tool row. Summary, Call and Fork keep their existing native actions; unsupported prototype-only actions are omitted.
