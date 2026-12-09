import Foundation
import Observation
import RelayDesktopCore

enum LocalSpeechEvent {
    case partial(String), utterance(String), failed(String)
}

@MainActor
protocol LocalSpeechDriver: AnyObject {
    func authorize() async -> Bool
    func listen(_ receive: @escaping @MainActor (LocalSpeechEvent) -> Void) throws
    func stopListening()
    func speak(_ text: String, finished: @escaping @MainActor () -> Void) throws
    func stopSpeaking()
}

@MainActor
struct LocalConversationServices {
    var capability: () async throws -> SkipVoiceState
    var nativeUnavailable: () -> String?
    var driver: () -> LocalSpeechDriver

    static func live(_ client: CoreClient) -> Self {
        Self(capability: { try await client.skipPanelVoiceState() },
             nativeUnavailable: NativeLocalSpeech.unavailableReason,
             driver: { NativeLocalSpeech() })
    }
}

/// Local spoken turns. Owns no hosted voice connection or billing session.
@MainActor
@Observable
final class LocalConversationModel {
    enum Phase: String { case idle, authorizing, listening, thinking, speaking }
    private(set) var phase: Phase = .idle
    private(set) var unavailable: String? = "This background service has not enabled local conversations."
    private(set) var error: String?
    private(set) var heard = ""
    private(set) var partial = ""
    var isOnCall: Bool { phase != .idle }
    var canStart: Bool { phase == .idle && unavailable == nil }

    @ObservationIgnored private let services: LocalConversationServices
    @ObservationIgnored private var speech: LocalSpeechDriver?
    @ObservationIgnored private var epoch = 0
    @ObservationIgnored private var availabilityRevision = 0
    @ObservationIgnored private var confirmedUnavailable: String? = "This background service has not enabled local conversations."
    @ObservationIgnored private var turn = 0
    @ObservationIgnored private var listener = 0
    @ObservationIgnored private var asking: Task<Void, Never>?
    @ObservationIgnored var isCurrent: () -> Bool = { false }
    @ObservationIgnored var ask: (String, @escaping @MainActor (String) -> Void) async throws -> String = { _, _ in throw CancellationError() }

    init(services: LocalConversationServices) { self.services = services }

    /// The legacy `available` flag describes WebRTC and is never sufficient.
    static func unavailable(_ state: SkipVoiceState, native: String?) -> String? {
        guard state.mode == "local_turns" else {
            return state.reason ?? "This background service has not enabled local conversations."
        }
        return native
    }

    func refreshAvailability(localReady: Bool) async {
        availabilityRevision += 1
        let revision = availabilityRevision
        if !localReady {
            qualify("A verified local Claude or Codex provider is required.")
            if isOnCall { end() }
        } else if confirmedUnavailable != nil && !isOnCall {
            unavailable = "Checking local conversation support…"
        }
        let current = epoch
        do {
            let state = try await services.capability()
            guard current == epoch, revision == availabilityRevision else { return }
            guard localReady else { return }
            qualify(Self.unavailable(state, native: state.mode == "local_turns" ? services.nativeUnavailable() : nil))
        } catch {
            guard current == epoch, revision == availabilityRevision else { return }
            guard localReady else { return }
            qualify("Could not verify local conversation support.")
        }
        if unavailable != nil && isOnCall { end() }
    }

    /// Called only from a user action; availability reads request no permissions.
    func start() async {
        guard phase == .idle, isCurrent() else { return }
        epoch += 1
        let current = epoch
        phase = .authorizing
        error = nil
        heard = ""
        partial = ""
        do {
            let state = try await services.capability()
            guard current == epoch, isCurrent() else { endIfCurrent(current); return }
            qualify(Self.unavailable(state, native: state.mode == "local_turns" ? services.nativeUnavailable() : nil))
            guard unavailable == nil else { endIfCurrent(current); return }
            let driver = services.driver()
            speech = driver
            let allowed = await driver.authorize()
            guard current == epoch, isCurrent() else { endIfCurrent(current); return }
            guard allowed else {
                fail("Allow microphone and on-device speech recognition in System Settings to start a conversation.")
                return
            }
            try listen(current)
        } catch {
            guard current == epoch else { return }
            fail(error.localizedDescription)
        }
    }

    private func listen(_ current: Int) throws {
        guard current == epoch, isCurrent(), let speech else { throw CancellationError() }
        listener += 1
        let activeListener = listener
        phase = .listening
        error = nil
        heard = ""
        try speech.listen { [weak self] event in
            guard let self, current == self.epoch, activeListener == self.listener, self.isOnCall else { return }
            guard self.isCurrent() else { self.end(); return }
            self.receive(event, epoch: current)
        }
    }

    private func receive(_ event: LocalSpeechEvent, epoch current: Int) {
        switch event {
        case .partial(let text):
            heard = text
            if phase == .thinking || phase == .speaking {
                turn += 1
                asking?.cancel()
                speech?.stopSpeaking()
                partial = ""
                phase = .listening
            }
        case .utterance(let words):
            let text = words.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { return }
            submit(text, epoch: current)
        case .failed(let message):
            // A fresh recognition task may time out while a provider answer
            // is pending. End this utterance without cancelling that answer.
            listener += 1
            speech?.stopListening()
            heard = ""
            if phase == .thinking || phase == .speaking {
                error = message
            } else {
                fail(message)
            }
        }
    }

    private func submit(_ text: String, epoch current: Int) {
        let previous = asking
        previous?.cancel()
        turn += 1
        let request = turn
        do { try listen(current) }
        catch { fail(error.localizedDescription); return }
        heard = text
        phase = .thinking
        asking = Task { [weak self] in
            await previous?.value
            guard let self, self.matches(current, request) else { return }
            defer { if self.turn == request { self.asking = nil } }
            do {
                let state = try await self.services.capability()
                guard self.matches(current, request) else { return }
                guard state.mode == "local_turns" else {
                    self.qualify(state.reason ?? "Local conversations are no longer available.")
                    self.end()
                    return
                }
                let answer = try await self.ask(text) { [weak self] text in
                    guard let self, self.matches(current, request) else { return }
                    self.partial = text
                }
                guard self.matches(current, request) else { return }
                self.partial = ""
                self.error = nil
                self.listener += 1
                self.speech?.stopListening()
                self.phase = .speaking
                try self.speech?.speak(answer) { [weak self] in
                    guard let self, self.matches(current, request) else { return }
                    do { try self.listen(current) }
                    catch { self.fail(error.localizedDescription) }
                }
            } catch {
                guard self.matches(current, request) else { return }
                if error is CancellationError { self.end() }
                else { self.fail(error.localizedDescription) }
            }
        }
    }

    private func matches(_ current: Int, _ request: Int) -> Bool {
        current == epoch && request == turn && isOnCall && isCurrent() && !Task.isCancelled
    }

    /// Explicit interruption also works while recognition is paused for TTS.
    func interrupt() {
        guard isOnCall, isCurrent() else { end(); return }
        turn += 1
        asking?.cancel()
        speech?.stopSpeaking()
        partial = ""
        do { try listen(epoch) }
        catch { fail(error.localizedDescription) }
    }

    func end() {
        epoch += 1
        availabilityRevision += 1
        unavailable = confirmedUnavailable
        turn += 1
        listener += 1
        asking?.cancel()
        asking = nil
        speech?.stopListening()
        speech?.stopSpeaking()
        speech = nil
        partial = ""
        heard = ""
        error = nil
        phase = .idle
    }

    private func qualify(_ reason: String?) {
        confirmedUnavailable = reason
        unavailable = reason
    }

    /// A same-owner failure may be shown until dismissed; explicit End and
    /// every owner/context retirement erase that feedback as well as audio.
    private func fail(_ message: String) {
        let owned = isCurrent()
        end()
        if owned { error = message }
    }

    private func endIfCurrent(_ current: Int) {
        if current == epoch { end() }
    }
}
