# Alpha 71 session position and diagnostics

Unmodified synthetic iPhone 17 Pro simulator captures, iOS 27.0 (24A434),
Xcode 27.0 (27A266a), Dec 15 2026. These demonstrate client behavior; they
are not live transcripts or evidence about Khaliq's current phone workspace.
The two UUIDs in the diagnostic image are fixture identifiers.

| Long native log opened at the newest entry | Long Relay fallback opened at the newest entry |
| --- | --- |
| ![Native end](native-open-at-end.png) | ![Relay end](relay-open-at-end.png) |

| Four-field copyable diagnostic | Reading position after older Relay paging |
| --- | --- |
| ![Diagnostic](session-diagnostics.png) | ![Relay prepend](relay-prepend.png) |

[Native older-page position capture](native-prepend.png). The UI tests also
verify that append follows only an end reader, and that the same older row
remains at the same pixel after appending and prepending.
