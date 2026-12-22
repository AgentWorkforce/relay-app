import Foundation
import OSLog

/// The words a call with Skip shows; `gtk/src/models/skip_panel.rs` has the
/// same.
enum SkipVoiceCopy {
    static let call = "Call the Orchestrator"
    static let hangUp = "Hang up"
    static let connecting = "Connecting to the Orchestrator…"
    static let microphone = "Waiting for microphone access…"
    static let listening = "On a call with the Orchestrator. Ask about this page."
    static let answering = "The Orchestrator is answering…"
    static let microphoneDenied = "Allow Agent Relay to use the microphone in System Settings › Privacy & Security › Microphone."
    static let couldNotHear = "I couldn't hear that. Please ask again."
    static let busy = "The Orchestrator is still answering your last question."
    static let lost = "The call ended: the connection was lost."
    static let identityChanged = "The call ended: the account or workspace changed."
    static let pageGone = "The call ended: no page is open for the Orchestrator to talk about."
    static let confirmTitle = "Ask the Orchestrator this?"
    static let confirm = "Ask"
    static let cancel = "Don't ask"
    static let confirmCancelled = "I won't ask the Orchestrator that."
    static let asking = "Asking the Orchestrator now."
    static let okay = "Okay."
    /// What Skip says when the answer is longer than a call should speak.
    static let restInPanel = "The rest is in the Orchestrator panel."
    /// Shown under a spoken question in the conversation.
    static let spokenMark = "🎙"
}

/// The person's words as GPT-Live transcribes them, so each request handed
/// to the app is what they said since the last one.
struct SkipVoiceTranscript {
    private struct Fragment {
        let text: String
        let startMs: Int
    }

    private var fragments: [Fragment] = []
    private var delegatedUntilMs = -1

    mutating func add(_ text: String, startMs: Int) {
        guard !text.isEmpty else { return }
        fragments.append(Fragment(text: text, startMs: startMs))
        if fragments.count > 2_000 { fragments.removeFirst(fragments.count - 2_000) }
    }

    /// The words spoken after the last request and up to `offsetMs`, or all
    /// of them since when GPT-Live gives no offset. Only words handed over
    /// move the mark, so a request without an offset leaves later words for
    /// the next.
    mutating func request(at offsetMs: Int?) -> String {
        let start = delegatedUntilMs
        let end = offsetMs ?? Int.max
        let taken = fragments.filter { $0.startMs > start && $0.startMs <= end }
        if let last = taken.map(\.startMs).max() { delegatedUntilMs = last }
        return taken
            .map(\.text)
            .joined()
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

/// Skip's answer as speech: no Markdown, no `ACTIONS:`/`SUGGESTIONS:`
/// lines, at most `limit` characters, in sentence-sized chunks.
enum SkipVoiceSpeech {
    static let limit = 700

    static func chunks(_ answer: String) -> [String] {
        let spoken = answer
            .split(separator: "\n", omittingEmptySubsequences: true)
            .map { clean(String($0)) }
            .filter { !$0.isEmpty && !isCommand($0) }
        var chunks: [String] = []
        var used = 0
        for line in spoken {
            for sentence in sentences(line) {
                guard used + sentence.count <= limit else {
                    chunks.append(SkipVoiceCopy.restInPanel)
                    return chunks
                }
                chunks.append(sentence)
                used += sentence.count
            }
        }
        return chunks
    }

    /// Markdown read aloud: links by their words, no emphasis marks.
    static func clean(_ text: String) -> String {
        text.replacingOccurrences(of: #"\[([^\]]+)\]\([^)]*\)"#, with: "$1", options: .regularExpression)
            .replacingOccurrences(of: #"[`*_#>|]"#, with: "", options: .regularExpression)
            .replacingOccurrences(of: #"^\s*[-•]\s+"#, with: "", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func isCommand(_ line: String) -> Bool {
        let upper = line.uppercased()
        return upper.hasPrefix("ACTIONS:") || upper.hasPrefix("SUGGESTIONS:")
    }

    private static func sentences(_ line: String) -> [String] {
        var result: [String] = []
        var current = ""
        var previous: Character?
        for character in line {
            if character.isWhitespace, let previous, ".!?".contains(previous), !current.isEmpty {
                result.append(current.trimmingCharacters(in: .whitespaces))
                current = ""
            } else {
                current.append(character)
            }
            previous = character
        }
        let last = current.trimmingCharacters(in: .whitespaces)
        if !last.isEmpty { result.append(last) }
        return result
    }
}

/// One answer said as Skip writes it: each read of the answer so far gives
/// the sentences now complete and not yet said, and the whole answer gives
/// the rest, so nothing is said twice. A line that may still become
/// `ACTIONS:` or `SUGGESTIONS:` waits until it is whole, and the spoken cap
/// holds across the whole answer.
struct SkipVoiceAnswerStream {
    /// What was handed over to say, in order.
    private(set) var said: [String] = []
    private var over = false

    /// What to say now of `partial`, the answer so far.
    mutating func receive(_ partial: String) -> [String] {
        next(SkipVoiceSpeech.chunks(Self.complete(partial)), whole: false)
    }

    /// What is left to say of the whole answer.
    mutating func finish(_ answer: String) -> [String] {
        next(SkipVoiceSpeech.chunks(answer), whole: true)
    }

    private mutating func next(_ chunks: [String], whole: Bool) -> [String] {
        guard !over else { return [] }
        guard chunks.starts(with: said) else {
            // The answer no longer begins with what was said: never say it
            // twice; the panel has the whole of it.
            guard whole else { return [] }
            over = true
            return [SkipVoiceCopy.restInPanel]
        }
        let new = Array(chunks.dropFirst(said.count))
        said += new
        if whole || new.last == SkipVoiceCopy.restInPanel { over = true }
        return new
    }

    /// `partial` up to its last complete sentence: its whole lines, then the
    /// line being written up to its last sentence end, unless that line may
    /// still become a command.
    static func complete(_ partial: String) -> String {
        var lines = partial.components(separatedBy: "\n")
        let open = lines.removeLast()
        let whole = lines.joined(separator: "\n")
        let start = SkipVoiceSpeech.clean(open).uppercased()
        if ["ACTIONS:", "SUGGESTIONS:"].contains(where: { $0.hasPrefix(start) || start.hasPrefix($0) }) {
            return whole
        }
        var end: String.Index?
        var index = open.startIndex
        while index < open.endIndex {
            let next = open.index(after: index)
            if ".!?".contains(open[index]), next < open.endIndex, open[next].isWhitespace { end = next }
            index = next
        }
        guard let end else { return whole }
        let sentence = String(open[..<end])
        return lines.isEmpty ? sentence : whole + "\n" + sentence
    }
}

/// Words that ask Skip to change something; such a spoken request is shown
/// to the person to confirm before Skip is asked, as in the Skip app.
enum SkipVoiceRisk {
    static let stems = [
        "delet", "remov", "eras", "destroy", "deploy", "releas", "publish", "merg", "revert", "rollback",
        "terminat", "revok", "rotat", "purchas", "refund", "transfer", "pay", "push", "ship", "wipe", "drop",
    ]

    enum Reply { case yes, no }

    /// A spoken answer to "Ask the Orchestrator this?": yes, no, or neither.
    static func reply(_ text: String) -> Reply? {
        let words = text.lowercased()
            .components(separatedBy: CharacterSet.letters.union(.whitespaces).inverted)
            .joined()
            .split(separator: " ")
            .map(String.init)
        let phrase = words.joined(separator: " ")
        let yes = ["yes", "yeah", "yep", "sure", "ok", "okay", "go ahead", "do it", "confirm", "please do", "ask it"]
        let no = ["no", "nope", "cancel", "don't", "dont", "stop", "never mind", "nevermind", "not now"]
        guard words.count <= 4 else { return nil }
        if no.contains(where: { phrase == $0 || phrase.hasPrefix($0 + " ") }) { return .no }
        if yes.contains(where: { phrase == $0 || phrase.hasPrefix($0 + " ") }) { return .yes }
        return nil
    }

    static func needsConfirmation(_ text: String) -> Bool {
        text.lowercased()
            .components(separatedBy: CharacterSet.letters.inverted)
            .contains { word in !word.isEmpty && stems.contains { word.hasPrefix($0) } }
    }
}

/// When each step of one spoken request happened, logged under the
/// `voice-timing` category so a call's latency is read from the unified log
/// (`log stream --predicate 'category == "voice-timing"'`).
struct SkipVoiceTiming {
    enum Mark: String, CaseIterable {
        /// The person's last transcribed words before the request.
        case speechEnded = "speech_ended"
        case delegated
        case askSent = "ask_sent"
        /// The first words of Skip's answer, read as it writes it.
        case firstText = "first_text"
        case answered
        /// The first words handed to GPT-Live to say.
        case spoken
        /// GPT-Live's first transcribed words after the answer was handed to
        /// it: close to, but not, the first sound from the speaker.
        case firstTranscript = "first_output_transcript"
    }

    private static let log = Logger(subsystem: "com.agentrelay.desktop", category: "voice-timing")
    private(set) var marks: [Mark: Date] = [:]

    mutating func record(_ mark: Mark, at date: Date = Date(), call: String, delegation: String) {
        guard marks[mark] == nil else { return }
        marks[mark] = date
        let since = marks[.speechEnded] ?? marks[.delegated] ?? date
        let ms = Int(date.timeIntervalSince(since) * 1000)
        Self.log.info("call=\(call, privacy: .public) delegation=\(delegation, privacy: .public) \(mark.rawValue, privacy: .public) +\(ms)ms")
    }
}
