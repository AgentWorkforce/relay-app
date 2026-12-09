import AVFoundation
import Foundation
import Speech

/// Audio never leaves this Mac through Speech. No online recognizer fallback.
@MainActor
final class NativeLocalSpeech: NSObject, LocalSpeechDriver, AVSpeechSynthesizerDelegate {
    private let engine = AVAudioEngine()
    private let synthesizer = AVSpeechSynthesizer()
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var recognition: SFSpeechRecognitionTask?
    private var recognizer: SFSpeechRecognizer?
    private var silence: Task<Void, Never>?
    private var listening = 0
    private var hasTap = false
    private var spoken: AVSpeechUtterance?
    private var didSpeak: (@MainActor () -> Void)?

    override init() {
        super.init()
        synthesizer.delegate = self
    }

    /// Conservative allow-list: never select a third-party synthesis provider.
    static func isInstalledAppleVoice(_ identifier: String) -> Bool {
        ["com.apple.voice.", "com.apple.speech.synthesis.voice.", "com.apple.ttsbundle."].contains { identifier.hasPrefix($0) }
    }

    private static func voice() -> AVSpeechSynthesisVoice? {
        let language = Locale.current.language.languageCode?.identifier ?? "en"
        return AVSpeechSynthesisVoice.speechVoices().first {
            isInstalledAppleVoice($0.identifier) && $0.language.split(separator: "-").first == Substring(language)
        }
    }

    static func unavailableReason() -> String? {
        if let reason = recognitionUnavailableReason() { return reason }
        guard voice() != nil else { return "An installed Apple speech voice for this language is required." }
        return nil
    }

    static func recognitionUnavailableReason() -> String? {
        guard let recognizer = SFSpeechRecognizer(locale: .current), recognizer.supportsOnDeviceRecognition else {
            return "On-device speech recognition is unavailable for this Mac's language. Online recognition is never used."
        }
        return nil
    }

    func authorize() async -> Bool {
        guard Self.recognitionUnavailableReason() == nil else { return false }
        let microphone: Bool
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: microphone = true
        case .notDetermined: microphone = await AVCaptureDevice.requestAccess(for: .audio)
        default: microphone = false
        }
        guard microphone else { return false }
        let speech = await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { continuation.resume(returning: $0 == .authorized) }
        }
        return speech && Self.recognitionUnavailableReason() == nil
    }

    func listen(_ receive: @escaping @MainActor (LocalSpeechEvent) -> Void) throws {
        stopListening()
        guard let recognizer = SFSpeechRecognizer(locale: .current), recognizer.supportsOnDeviceRecognition, recognizer.isAvailable else {
            throw LocalSpeechError("On-device speech recognition is unavailable. No online fallback was started.")
        }
        let current = listening
        self.recognizer = recognizer
        let request = Self.recognitionRequest()
        self.request = request
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else {
            throw LocalSpeechError("No microphone input is available.")
        }
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in request.append(buffer) }
        hasTap = true
        recognition = recognizer.recognitionTask(with: request) { [weak self] result, error in
            let words = result?.bestTranscription.formattedString
            let final = result?.isFinal ?? false
            let failure = error?.localizedDescription
            Task { @MainActor [weak self] in
                guard let self, self.listening == current else { return }
                if let words, !words.isEmpty {
                    self.silence?.cancel()
                    receive(.partial(words))
                    if final { self.finish(words, current: current, receive: receive); return }
                    self.silence = Task { [weak self] in
                        try? await Task.sleep(for: .milliseconds(900))
                        guard !Task.isCancelled, let self, self.listening == current else { return }
                        self.finish(words, current: current, receive: receive)
                    }
                }
                if let failure { self.stopListening(); receive(.failed(failure)) }
            }
        }
        do { engine.prepare(); try engine.start() }
        catch { stopListening(); throw error }
    }

    private func finish(_ words: String, current: Int, receive: @escaping @MainActor (LocalSpeechEvent) -> Void) {
        guard current == listening else { return }
        stopListening()
        receive(.utterance(words))
    }

    func stopListening() {
        listening += 1
        silence?.cancel()
        silence = nil
        engine.stop()
        if hasTap { engine.inputNode.removeTap(onBus: 0); hasTap = false }
        request?.endAudio()
        recognition?.cancel()
        recognition = nil
        request = nil
        recognizer = nil
    }

    static func recognitionRequest() -> SFSpeechAudioBufferRecognitionRequest {
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.requiresOnDeviceRecognition = true
        request.shouldReportPartialResults = true
        request.taskHint = .dictation
        return request
    }

    func speak(_ text: String, finished: @escaping @MainActor () -> Void) throws {
        stopSpeaking()
        guard let voice = Self.voice() else { throw LocalSpeechError("The installed Apple speech voice is no longer available.") }
        let utterance = AVSpeechUtterance(string: text)
        utterance.voice = voice
        spoken = utterance
        didSpeak = finished
        synthesizer.speak(utterance)
    }

    func stopSpeaking() {
        spoken = nil
        didSpeak = nil
        synthesizer.stopSpeaking(at: .immediate)
    }

    nonisolated func speechSynthesizer(_ synthesizer: AVSpeechSynthesizer, didFinish utterance: AVSpeechUtterance) {
        Task { @MainActor [weak self] in
            guard let self, self.spoken === utterance else { return }
            self.spoken = nil
            let done = self.didSpeak
            self.didSpeak = nil
            done?()
        }
    }
}

private struct LocalSpeechError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}
