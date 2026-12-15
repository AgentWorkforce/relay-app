# Native Skip on Home (staging Alpha)

Home now asks Skip, the workspace's cloud orchestrator, in place, as the
prototype's home chat does (relay-mobile-prototype `src/app/index.tsx` and
`src/ui/orchestrator-store.tsx`). Build 71 opened an empty "New message" sheet
instead.

Unmodified XCUITest screenshots from `AlphaSkipUITests`. Xcode 27.0 (27A266a),
iPhone 17 Pro simulator, iOS 27.0 (24A434), UDID
`53ABB757-3E0F-4819-836A-987E029DF4D8`, 15 December 2026. The data is
synthetic: Skip is the `-RelayUITestSkip` fixture, which answers a scripted
reply 5 s after a question, and the Inbox is `-RelayUITestOwnerApprovals`.
These are not captures of a TestFlight build or of a live Skip.

| Capture | State |
| --- | --- |
| [01](01-skip-home.png) | Empty Home: waiting agents, suggestions, Ask Relay |
| [02](02-skip-checking.png) | "Summarize today" asked in place, with a "Checking 3 sessions…" line |
| [03](03-skip-reply-today.png) | Skip's reply (the `SKIP_APP_TASK` line is hidden) and the "Who's waiting for me?" follow-up |
| [04](04-skip-reply-waiting-linked.png) | "Who's waiting for me?": reply, two linked requests, Open Inbox, "Summarize today" follow-up |
| [05](05-skip-open-inbox.png) | Open Inbox: the Inbox, with Back to Skip in the header (swipes and Undo unchanged) |
| [06](06-skip-back-in-thread.png) | After Back: the same thread, byte-identical to 04 |
| [07](07-skip-unavailable.png) | No cloud Skip lead: nothing sent, Try again, no compose sheet |
