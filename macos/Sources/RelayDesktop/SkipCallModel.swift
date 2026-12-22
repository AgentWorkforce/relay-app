import AVFoundation
import Foundation
import Observation
import RelayDesktopCore

/// What a call with Skip needs from the rest of the app, so it is tested
/// without a core, a microphone or a network.
@MainActor
struct SkipCallServices {
    var state: () async throws -> SkipVoiceState
    var start: (SkipVoiceStartParams) async throws -> SkipVoiceCall
    var report: (SkipVoiceUsageParams) async throws -> SkipVoiceUsage
    var transport: () -> SkipVoiceTransport
    var microphone: () async -> Bool

    static func live(_ client: CoreClient) -> SkipCallServices {
        SkipCallServices(
            state: { try await client.skipPanelVoiceState() },
            start: { try await client.skipPanelVoiceStart($0) },
            report: { try await client.skipPanelVoiceUsage($0) },
            transport: { SkipVoiceConnection() },
            microphone: {
                switch AVCaptureDevice.authorizationStatus(for: .audio) {
                case .authorized: return true
                case .notDetermined: return await AVCaptureDevice.requestAccess(for: .audio)
                default: return false
                }
            }
        )
    }
}

/// A call with Skip from the panel, over GPT-Live. GPT-Live listens and
/// speaks; each request it hands to the app ("delegation") is asked of Skip
/// the way a typed question is (about the page shown and its conversation),
/// the answer appears in the panel, and its words are handed back for
/// GPT-Live to say, a sentence at a time as Skip writes them.
@MainActor
@Observable
final class SkipCallModel {
    enum Phase: Equatable {
        case idle, microphone, connecting, live, ending
    }

    /// A spoken request that asks Skip to change something, waiting for the
    /// person to confirm it.
    struct Confirmation: Equatable {
        let delegation: String
        let text: String
    }

    private(set) var phase: Phase = .idle
    private(set) var status: String?
    private(set) var error: String?
    private(set) var confirmation: Confirmation?
    /// Why calling is unavailable here, from the core; nil when it is.
    private(set) var unavailable: String?
    private(set) var startedAt: Date?

    @ObservationIgnored private let services: SkipCallServices
    /// Asks Skip `text` by voice about the page shown, telling `partial` the
    /// answer so far as Skip writes it; the whole answer's words.
    @ObservationIgnored var ask: (String, _ partial: @escaping @MainActor (String) -> Void) async throws -> String = { _, _ in "" }
    /// What the call starts knowing: the page's summary and conversation.
    @ObservationIgnored var history: () -> [SkipTurn] = { [] }
    @ObservationIgnored private var transport: SkipVoiceTransport?
    @ObservationIgnored private var sessionID: String?
    @ObservationIgnored private var generation = 0
    @ObservationIgnored private var transcript = SkipVoiceTranscript()
    @ObservationIgnored private var lastSpeech: Date?
    @ObservationIgnored private var billedSeconds: Double = 0
    /// Ended calls whose length has not reached the core yet, sent again
    /// before the next call and with each availability read, so an ended
    /// call is never billed as one left open.
    @ObservationIgnored private(set) var unreported: [SkipVoiceUsageParams] = []
    @ObservationIgnored private var handled: Set<String> = []
    @ObservationIgnored private(set) var timings: [String: SkipVoiceTiming] = [:]
    /// Requests answered and handed to GPT-Live, waiting for its first words.
    @ObservationIgnored private var awaitingAudio: Set<String> = []
    /// What each request being answered has said so far.
    @ObservationIgnored private var answers: [String: SkipVoiceAnswerStream] = [:]
    /// Each request being answered. Hanging up stops them: no answer is
    /// read, said, added to the panel or acted on after the call.
    @ObservationIgnored private var asking: [String: Task<Void, Never>] = [:]

    init(services: SkipCallServices) {
        self.services = services
    }

    var isOnCall: Bool { phase != .idle }

    /// Reads whether this app can call Skip.
    func refreshAvailability() async {
        await reportUnreported()
        guard let state = try? await services.state() else { return }
        unavailable = state.available ? nil : (state.reason ?? SkipVoiceCopy.call)
    }

    func start() async {
        // Claimed before anything waits, so a second press while this one
        // reads availability or asks for the microphone starts nothing.
        guard phase == .idle else { return }
        generation += 1
        let current = generation
        error = nil
        phase = .microphone
        status = SkipVoiceCopy.microphone
        await refreshAvailability()
        guard current == generation else { return }
        if let unavailable {
            phase = .idle
            status = nil
            error = unavailable
            return
        }
        guard await services.microphone() else {
            guard current == generation else { return }
            phase = .idle
            status = nil
            error = SkipVoiceCopy.microphoneDenied
            return
        }
        guard current == generation else { return }
        phase = .connecting
        status = SkipVoiceCopy.connecting
        transcript = SkipVoiceTranscript()
        handled = []
        timings = [:]
        awaitingAudio = []
        stopAsking()
        billedSeconds = 0
        lastSpeech = nil
        // Never two microphones: anything left from before is closed first.
        self.transport?.tearDown()
        let transport = services.transport()
        self.transport = transport
        transport.onEvent = { [weak self] event in
            guard self?.generation == current else { return }
            self?.handle(event)
        }
        transport.onDisconnect = { [weak self] in
            guard self?.generation == current else { return }
            Task { await self?.end(because: SkipVoiceCopy.lost) }
        }
        do {
            let offer = try await transport.makeOffer()
            guard current == generation else { return }
            let call = try await services.start(SkipVoiceStartParams(history: history(), sdp: offer))
            guard current == generation else {
                // Hung up while Cloud answered: the call it started ends too.
                transport.tearDown()
                await report(SkipVoiceUsageParams(seconds: 0, sessionId: call.sessionId))
                return
            }
            sessionID = call.sessionId
            try await transport.accept(answer: call.sdp)
            guard current == generation else { return }
            phase = .live
            startedAt = Date()
            status = SkipVoiceCopy.listening
        } catch {
            guard current == generation else { return }
            await end(because: error.localizedDescription)
        }
    }

    /// Ends the call: the connection closes first, then its length is
    /// reported, which ends it at Cloud. `reason` is shown when given.
    func end(because reason: String? = nil) async {
        guard phase != .idle, phase != .ending else { return }
        generation += 1
        phase = .ending
        confirmation = nil
        stopAsking()
        transport?.tearDown()
        transport = nil
        let session = sessionID
        sessionID = nil
        let elapsed = startedAt.map { Date().timeIntervalSince($0) } ?? 0
        let seconds = max(billedSeconds, elapsed.rounded(.up))
        startedAt = nil
        if let session {
            await report(SkipVoiceUsageParams(seconds: seconds, sessionId: session))
        }
        phase = .idle
        status = nil
        if let reason { error = reason }
    }

    /// Reports an ended call's length; one that does not reach the core is
    /// kept to send again. One the core answered, even with an error, is
    /// not: the core keeps what it took and sends it on to Cloud itself.
    private func report(_ usage: SkipVoiceUsageParams) async {
        do {
            _ = try await services.report(usage)
        } catch {
            guard (error as? CoreError)?.kind == "core_unreachable" else { return }
            unreported.removeAll { $0.sessionId == usage.sessionId }
            unreported.append(usage)
            if unreported.count > Self.unreportedLimit { unreported.removeFirst() }
        }
    }

    /// Sends the lengths kept from calls that ended while the core was out
    /// of reach, oldest first, keeping those that still do not reach it.
    private func reportUnreported() async {
        let waiting = unreported
        unreported = []
        for usage in waiting { await report(usage) }
    }

    /// Ended calls kept for their length at most.
    static let unreportedLimit = 8

    /// The person agreed to ask Skip the request that needed a look.
    func confirm() {
        guard let confirmation else { return }
        self.confirmation = nil
        answer(confirmation.text, delegation: confirmation.delegation)
    }

    func decline() {
        guard let confirmation else { return }
        self.confirmation = nil
        speak([SkipVoiceCopy.confirmCancelled], delegation: confirmation.delegation)
    }

    // MARK: Events

    func handle(_ event: [String: Any]) {
        guard let type = event["type"] as? String else { return }
        switch type {
        case "session.input_transcript.delta":
            let delta = event["delta"] as? String ?? ""
            transcript.add(delta, startMs: (event["start_ms"] as? NSNumber)?.intValue ?? 0)
            if !delta.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { lastSpeech = Date() }
        case "session.output_transcript.delta":
            // GPT-Live's own words: the first transcribed after an answer
            // was handed to it, when only one is waiting. A transcript, not
            // the audio itself: speaker playout is measured on the call.
            if awaitingAudio.count == 1, let id = awaitingAudio.first {
                mark(.firstTranscript, delegation: id)
                awaitingAudio.removeAll()
            } else {
                awaitingAudio.removeAll()
            }
        case "session.delegation.created":
            guard let delegation = event["delegation"] as? [String: Any],
                  let id = delegation["id"] as? String, !id.isEmpty,
                  (delegation["target"] as? String ?? "client") == "client",
                  handled.insert(id).inserted else { return }
            if let lastSpeech { mark(.speechEnded, delegation: id, at: lastSpeech) }
            mark(.delegated, delegation: id)
            let request = transcript.request(at: (event["offset_ms"] as? NSNumber)?.intValue)
            guard !request.isEmpty else {
                speak([SkipVoiceCopy.couldNotHear], delegation: id)
                return
            }
            // A request already waiting for a yes is settled first: a spoken
            // yes or no answers it; anything else leaves it unasked.
            if let pending = confirmation {
                switch SkipVoiceRisk.reply(request) {
                case .yes:
                    confirm()
                    speak([SkipVoiceCopy.asking], delegation: id)
                    return
                case .no:
                    decline()
                    speak([SkipVoiceCopy.okay], delegation: id)
                    return
                case nil:
                    confirmation = nil
                    speak([SkipVoiceCopy.confirmCancelled], delegation: pending.delegation)
                }
            }
            if SkipVoiceRisk.needsConfirmation(request) || delegation["confirm"] as? Bool == true {
                confirmation = Confirmation(delegation: id, text: request)
            } else {
                answer(request, delegation: id)
            }
        case "session.usage.updated", "session.closed":
            if let usage = event["usage"] as? [String: Any],
               let seconds = (usage["seconds"] as? NSNumber)?.doubleValue {
                billedSeconds = max(billedSeconds, seconds)
            }
            if type == "session.closed" { Task { await end() } }
        case "error":
            error = ((event["error"] as? [String: Any])?["message"] as? String) ?? "The call reported an error."
        default:
            break
        }
    }

    private func answer(_ request: String, delegation: String) {
        let current = generation
        status = SkipVoiceCopy.answering
        _ = transport?.send([
            "type": "session.thinking.append", "event_id": UUID().uuidString,
            "delegation_id": delegation, "content": "The Orchestrator is checking.",
        ])
        mark(.askSent, delegation: delegation)
        answers[delegation] = SkipVoiceAnswerStream()
        asking[delegation] = Task {
            defer { if current == generation { asking[delegation] = nil } }
            var words: [String]
            do {
                let reply = try await ask(request) { [weak self] partial in
                    self?.heard(partial, delegation: delegation, generation: current)
                }
                guard current == generation else { return }
                words = answers[delegation]?.finish(reply) ?? SkipVoiceSpeech.chunks(reply)
            } catch {
                guard current == generation else { return }
                words = [error.localizedDescription]
            }
            let saidSome = answers.removeValue(forKey: delegation)?.said.isEmpty == false
            mark(.answered, delegation: delegation)
            if words.isEmpty && !saidSome { words = [SkipVoiceCopy.couldNotHear] }
            if !words.isEmpty { speak(words, delegation: delegation) }
            status = SkipVoiceCopy.listening
        }
    }

    private func stopAsking() {
        asking.values.forEach { $0.cancel() }
        asking = [:]
        answers = [:]
    }

    /// More of a request's answer, as Skip writes it: its sentences now
    /// complete are said straight away.
    private func heard(_ partial: String, delegation: String, generation current: Int) {
        guard current == generation, var answer = answers[delegation] else { return }
        if !partial.isEmpty { mark(.firstText, delegation: delegation) }
        let words = answer.receive(partial)
        answers[delegation] = answer
        if !words.isEmpty { speak(words, delegation: delegation) }
    }

    private func speak(_ chunks: [String], delegation: String) {
        var spoke = false
        for chunk in chunks {
            let taken = transport?.send([
                "type": "session.commentary.append", "event_id": UUID().uuidString,
                "delegation_id": delegation, "content": chunk,
            ]) == true
            guard taken else { break }
            spoke = true
        }
        if spoke {
            mark(.spoken, delegation: delegation)
            awaitingAudio.insert(delegation)
        }
    }

    private func mark(_ mark: SkipVoiceTiming.Mark, delegation: String, at date: Date = Date()) {
        var timing = timings[delegation] ?? SkipVoiceTiming()
        timing.record(mark, at: date, call: sessionID ?? "-", delegation: delegation)
        timings[delegation] = timing
    }
}
