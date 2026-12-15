# Alpha 70 approvals

Unmodified synthetic simulator captures from `ios-alpha-70-ui.xcresult`,
Xcode 27.0 (27A266a), iPhone 17 Pro, iOS 27.0 (24A434), Dec 15 2026.
They prove native presentation and simulated hint routing, not live owner
authorization, actual decisions or physical APNs delivery.

The aesthetic reference is [the prototype request sheet](https://github.com/AgentWorkforce/relay-mobile-prototype/blob/bc01b257192124573ca298cecd2612d7d6d70a7f/src/app/r/%5Bid%5D.tsx)
and its Inbox; the SwiftUI implementation keeps the existing verified confirmation contract.

| Pending owner Inbox | Fresh native request detail |
| --- | --- |
| ![Inbox](pending-owner-inbox.png) | ![Details](approval-detail.png) |

[Inbox after a simulated generic approval-notification tap](approval-push-inbox.png).
The fixture verifies zero preparation/confirmation calls on navigation.
