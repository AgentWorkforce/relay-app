import Foundation
import Observation

@MainActor
struct LocalDictationServices {
    var unavailable: () -> String?
    var driver: () -> LocalSpeechDriver
    static var live: Self {
        Self(unavailable: NativeLocalSpeech.recognitionUnavailableReason, driver: { NativeLocalSpeech() })
    }
}

/// A phrase enters the current draft only. There is no model or core service.
@MainActor
@Observable
final class LocalDictationModel {
    enum Phase { case idle, authorizing, listening }
    private(set) var phase: Phase = .idle
    private(set) var unavailable: String? = "On-device speech support has not been checked."
    private(set) var error: String?
    private(set) var heard = ""
    var isOn: Bool { phase != .idle }
    var canStart: Bool { !isOn && unavailable == nil }
    @ObservationIgnored private let services: LocalDictationServices
    @ObservationIgnored private var speech: LocalSpeechDriver?
    @ObservationIgnored private var epoch = 0
    @ObservationIgnored private var current: () -> Bool = { false }
    @ObservationIgnored private var append: (String) -> Void = { _ in }

    init(services: LocalDictationServices) { self.services = services }

    func refreshAvailability() { unavailable = services.unavailable() }

    func start(current: @escaping () -> Bool, append: @escaping (String) -> Void) async {
        guard !isOn, current() else { return }
        refreshAvailability()
        guard unavailable == nil else { return }
        epoch += 1
        let requested = epoch
        self.current = current
        self.append = append
        phase = .authorizing
        error = nil
        heard = ""
        let driver = services.driver()
        speech = driver
        let allowed = await driver.authorize()
        guard requested == epoch, current() else { if requested == epoch { cancel() }; return }
        guard allowed else {
            fail("Allow microphone and on-device speech recognition in System Settings to dictate.")
            return
        }
        do {
            phase = .listening
            try driver.listen { [weak self] event in
                guard let self, requested == self.epoch, self.isOn else { return }
                guard self.current() else { self.cancel(); return }
                switch event {
                case .partial(let text): self.heard = text
                case .utterance(let text): self.heard = text; self.stop()
                case .failed(let message): self.fail(message)
                }
            }
        } catch { fail(error.localizedDescription) }
    }

    func stop() {
        let text = heard.trimmingCharacters(in: .whitespacesAndNewlines)
        let deliver = current()
        let append = append
        cancel()
        if deliver, !text.isEmpty { append(text) }
    }

    private func fail(_ message: String) {
        let owned = current()
        cancel()
        if owned { error = message }
    }

    func cancel() {
        epoch += 1
        speech?.stopListening()
        speech = nil
        heard = ""
        error = nil
        phase = .idle
        current = { false }
        append = { _ in }
    }
}
