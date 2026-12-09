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

    struct VoiceCandidate {
        let identifier: String
        let language: String
        let novelty: Bool
        let personal: Bool
        init(identifier: String, language: String, novelty: Bool, personal: Bool = false) {
            self.identifier = identifier
            self.language = language
            self.novelty = novelty
            self.personal = personal
        }
    }

    /// Honor the system's default voice within this exact locale. An absent
    /// regional voice disables synthesis instead of silently changing accents.
    static func voiceIdentifier(in voices: [VoiceCandidate], defaultIdentifier: String?, locale: String) -> String? {
        let requested = Locale(identifier: locale)
        let language = requested.language.languageCode?.identifier
        let region = requested.region?.identifier
        let script = requested.language.script?.identifier
        let eligible = voices.filter { voice in
            guard isInstalledAppleVoice(voice.identifier), !voice.novelty, !voice.personal else { return false }
            let offered = Locale(identifier: voice.language)
            guard language != nil, offered.language.languageCode?.identifier == language else { return false }
            if let region, offered.region?.identifier != region { return false }
            if let script, offered.language.script?.identifier != script { return false }
            return true
        }
        return eligible.first(where: { $0.identifier == defaultIdentifier })?.identifier ?? eligible.first?.identifier
    }

    private static func voice() -> AVSpeechSynthesisVoice? {
        let installed = AVSpeechSynthesisVoice.speechVoices()
        let choices = installed.map { VoiceCandidate(identifier: $0.identifier, language: $0.language,
                                                     novelty: $0.voiceTraits.contains(.isNoveltyVoice),
                                                     personal: $0.voiceTraits.contains(.isPersonalVoice)) }
        let language = AVSpeechSynthesisVoice.currentLanguageCode()
        let selected = voiceIdentifier(in: choices,
                                      defaultIdentifier: AVSpeechSynthesisVoice(language: language)?.identifier,
                                      locale: language)
        return installed.first { $0.identifier == selected }
    }

    static let recognitionStopped = "On-device speech recognition stopped. Try again when you're ready."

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
            let failed = error != nil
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
                if failed { self.stopListening(); receive(.failed(Self.recognitionStopped)) }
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
