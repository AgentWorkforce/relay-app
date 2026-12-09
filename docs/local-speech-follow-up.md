# Local speech for the desktop assistant

On supported Macs, the gray microphone enters recognized words into the
owner-bound draft. It requests microphone and Speech permission only after a
click. No provider is asked until Send is pressed. Cancel and owner/context
changes discard retained recognition text and errors; late callbacks cannot add
words to another draft.

The red waveform starts a spoken conversation only with a verified local
Claude or Codex provider, explicit `SkipVoiceState.mode == "local_turns"`,
on-device recognition and an installed Apple speech voice for the person's
locale. A missing or unknown mode is insufficient, including a legacy
`available: true` WebRTC response. The frontend never calls the legacy
`voice_start` or `voice_usage` methods and owns no hosted voice/billing session.
A typed question already in progress disables Start conversation and explains
why. Dictation and conversation do not run at the same time.

Each final spoken phrase uses the existing dedicated local assistant connection
with `spoken: true`. Context has the same bounded selection, ownership and task
qualification checks as a typed question. Interrupt cancels the current local
answer or stops synthesis, then resumes listening. The core terminates its
provider process when its owning connection closes. A failed or interrupted
question is never automatically retried.

Recognition is on-device only: both `supportsOnDeviceRecognition` and
`requiresOnDeviceRecognition` are required. The app never falls back to online
recognition. Installed Apple synthesis voices are filtered to exclude novelty, personal
and third-party voices. The system's default is preferred when it matches the
locale; a different regional accent is not silently substituted when the
required voice is absent. No recording is written to a file.

Recognition continues while the provider is thinking, so a new utterance can
interrupt that answer. A no-speech, timeout or other recognition failure ends
that listening attempt with a friendly message; an already-submitted provider
answer is allowed to finish. Recognition pauses during synthesis to avoid
self-echo. The visible Interrupt action resumes listening; acoustic full-duplex
barge-in during synthesis is not claimed.

End, leaving the page, provider loss, an account/workspace or core-generation
change stops capture/synthesis, cancels the pending question, clears retained
heard/partial words and errors, and rejects late callbacks. A same-owner failure
may be displayed until dismissed, but it is erased when that context retires.
Already committed question/answer turns remain in that owner's in-memory
conversation; text chosen for the draft is distinct from transient recognition.
Same-owner provider switches retain the chosen visible evidence, chips and typed
draft, while ending the old voice operation. Loss/disable retains the existing
evidence-clearing rules. No retired dictation is appended or question restarted.

Changed panel state requalifies voice support. Request revisions reject stale
capability replies, and End immediately retires an outstanding check. Periodic
reads keep the confirmed tooltip while a call is active instead of flashing a
checking label. These reads request no microphone or Speech permission.

Linux and Windows currently have no native on-device speech driver. Their gray
Dictate and red Start local conversation controls are disabled and explain that
platform limit. A core capability cannot provide a missing native driver; local
text assistance remains available. The GTK test exercises the actual disabled
controls/tooltips and verifies they start no voice or Relay-message RPC.

## Qualification limits

Controller/model qualification uses injected fake speech drivers and FakeCore
sockets, without the app entry point or system services. Voice selection tests
use descriptors rather than enumerating hardware or speaking. No permission,
audio capture, model subscription, hosted service or production account is
invoked by those tests. Source builds and assertion harnesses do not establish
installed-app behavior, OS permission dialogs, microphone/ASR/TTS quality,
voice assets, accessibility presentation or production readiness. Those remain
explicit native acceptance checks; repository review and exact-head CI apply
separately. Canonical core capability changes and this frontend patch retain
separate provenance and landing order.
