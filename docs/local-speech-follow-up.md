# Local speech follow-up — held source candidate

This held source preparation composes parity `e4fb2685`, the canonical
core capability from `85ea2e8c`, and frontend prototype `18eda0b7` (originally
based on design `f4e0a0d0`). The original branches remain unchanged. It needs
its final rebase, separate maintainer review and CI round after the combined
desktop work lands. It does not publish or enable a production feature.

The canonical Rust `SkipVoiceState.mode` is imported from
`review/local-assistant-voice-turns` at `85ea2e8c`. Swift's contract was
exported with `scripts/generate-contract.sh`; only the canonical
`SkipVoiceState` addition changed, all parity fields were preserved, and a
second export was identical. No temporary generated field was imported.
`mode` is optional, with `local_turns` only for an enabled, verified local
provider. The legacy `available` flag stays false. Old or missing modes
always disable conversation, including an old `available: true` WebRTC
response. The old `voice_start` and `voice_usage` methods remain refused;
this frontend never calls them. Canonical core and frontend provenance must
remain separate when this preparation is committed.

The gray microphone is independent of that conversation capability. A user
click requests microphone and Speech permission. Recognized words enter only
the owner-bound draft; no provider is asked until the person presses Send.

The red waveform requires `mode == "local_turns"`, a verified local provider,
and native speech support. Each final recognized phrase goes through the
existing dedicated local assistant connection with `spoken: true`. Canceling
the turn closes that connection; the core owns terminating its provider
process. The selected bounded context and text transcript use the same panel
path as typed questions, with current task access and expiry checked again.

Recognition is on-device only: both
[`supportsOnDeviceRecognition`](https://developer.apple.com/documentation/speech/sfspeechrecognizer)
and [`requiresOnDeviceRecognition`](https://developer.apple.com/documentation/speech/sfspeechrecognitionrequest/requiresondevicerecognition)
are required. An unavailable recognizer ends the attempt; there is no online
ASR fallback. The driver selects an available Apple system voice rather than
a third-party synthesis provider. No recordings are written to files.

This is a turn-based loop. Recognition continues while the local provider is
thinking, so a new utterance cancels that pending answer. Recognition pauses
while synthesis is speaking to avoid self-echo. The visible Interrupt button
stops synthesis immediately and resumes listening. It does not claim acoustic
full-duplex interruption while synthesis is playing.

End, leaving the page, provider loss, an account/workspace change or a core
generation change stops capture and synthesis, cancels the pending turn, and
rejects late speech/progress callbacks. An observed backend/provider change
also closes the old owned question even if both Claude and Codex are usable.
The same owner's chosen visible evidence, chips and typed draft remain;
loss/disable keeps the existing evidence clearing. A provider switch never
restarts a question or appends retired dictation words.

Every changed panel state immediately re-reads the voice capability without
waiting for Home's separate periodic refresh. State and capability read
revisions reject out-of-order results, including idle and disabled reads.
Availability reads request no microphone or Speech permission. A failed or
interrupted request is never retried automatically. Final spoken questions
remain in the text transcript; interrupted turns show a notice instead of a
fabricated answer.

Validation uses fake speech drivers and in-process fake core sockets only.
No microphone, model subscription, hosted service or production account is
used for testing. A source build cannot establish hardware quality or OS
permission behavior; those remain explicit acceptance checks for the owner.

This composition remains held after focused qualification: the Swift app
build passed, 41 core `skip_panel` tests passed, and GTK's explicit-unavailable
case passed for both capability fixtures. A standalone assertion harness ran
35 real-source controller/model and fake-Core-socket checks, including four
provider/state transition cases and the saved Swift CI regression case. It
links the generated CoreClient objects without the app entry point or system
services. Native `swift test` could not compile because XCTest is unavailable
in this local toolchain; hardware and installed-app acceptance remain unverified.

Parent source and evidence review is complete. The candidate may be kept on
a held review branch; this grants no maintainer acceptance, landing, release,
production enablement or real microphone/provider test. The final rebase,
separate maintainer review and exact-head CI remain required.
