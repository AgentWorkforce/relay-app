import Foundation

/// How a question can be answered from the Inbox card, decided on the client.
///
/// Only `.yesNo` can be swiped. Detection errs towards `.possible`: an answer
/// sent by a swipe must mean the same thing to the person and to the agent.
enum OwnerQuestionStyle: Equatable {
    /// One way to answer: an option's ID, or literal text when there are no options.
    struct Answer: Equatable {
        /// What the person sees; an option's own label, or Yes/No.
        let label: String
        let text: String?
        let choiceIDs: [String]?
        static let yes = Answer(label: "Yes", text: "yes", choiceIDs: nil)
        static let no = Answer(label: "No", text: "no", choiceIDs: nil)
    }
    /// Right is yes, left is no.
    case yesNo(yes: Answer, no: Answer)
    /// Might be yes or no: both buttons, plus a field for anything else.
    case possible
    /// The agent's ready answers, as buttons.
    case choices
    /// The agent's ready answers, as tick boxes and Submit.
    case several
    /// Needs the person's own words.
    case open
    /// Options this version can't read; nothing can be sent.
    case unavailable
}

enum OwnerYesNo {
    // MARK: Structured options

    /// The choice-id pairs that are yes and no whatever their labels say.
    static let pairIDs: [(yes: String, no: String)] = [("yes", "no"), ("approve", "deny"), ("allow", "deny")]

    /// Exactly two options, one clearly a yes and the other clearly a no, in either order:
    /// an exact id pair first, then the labels' own first words.
    static func pair(_ choices: [OwnerApprovalRequest.Choice]) -> (yes: OwnerApprovalRequest.Choice, no: OwnerApprovalRequest.Choice)? {
        guard choices.count == 2 else { return nil }
        let ids = (choices[0].id.lowercased(), choices[1].id.lowercased())
        for pair in pairIDs {
            if ids == (pair.yes, pair.no) { return (choices[0], choices[1]) }
            if ids == (pair.no, pair.yes) { return (choices[1], choices[0]) }
        }
        switch (polarity(choices[0].label), polarity(choices[1].label)) {
        case (true?, false?): return (choices[0], choices[1])
        case (false?, true?): return (choices[1], choices[0])
        default: return nil
        }
    }
    /// Read from the label's first words only. nil when it isn't clearly either.
    static func polarity(_ label: String) -> Bool? {
        let text = normalized(label)
        if matches(text, "^(no(?!\\. ?\\d)|nope|deny|reject|decline|don't|do not|cancel|not now|not yet)\\b") { return false }
        if matches(text, "^(yes|yep|yeah|approve|allow|accept|go ahead|proceed)\\b") { return true }
        return nil
    }

    // MARK: Questions without options

    /// `.yesNo` only when every check passes; `.possible` when it might be yes or no.
    static func style(of question: String) -> OwnerQuestionStyle {
        let text = normalized(question)
        let sentences = split(text)
        let asked = sentences.filter { $0.hasSuffix("?") }
        let marked = matches(text, marker + "\\s*\\??$")
        if let last = sentences.last, asked.count <= 1, marked || (asked.count == 1 && last.hasSuffix("?")),
           !listsOptions(question) {
            // "(yes/no)" is the agent's own statement, so it doesn't need a recognised opening.
            let body = replace(asked.first ?? last, marker, "")
            let hedged = matches(body, alternatives) || matches(body, negated)
            if !hedged, marked || (opensYesNo(body) && !matches(body, wantsContent)) {
                return .yesNo(yes: .yes, no: .no)
            }
        }
        // A question that isn't plainly asking which, what, who... might still be yes or no.
        if asked.contains(where: { !matches($0, whOpening) }) || matches(text, "\\b(yes|approve|approval|confirm|go-ahead|permission|okay|ok)\\b") {
            return .possible
        }
        return .open
    }

    private static let marker = "[(\\[]?\\b(yes ?/ ?no|y/n|yes or no)\\b[)\\]]?"
    private static let openings = [
        "(should|shall|may|must|do|does|did|is|are|was|were|will|would|can|could|has|have|had|am)\\b",
        "(ok|okay|good|safe|ready|fine|alright) (to|if|with)\\b", "(proceed|continue|go ahead|approve|approved|ship it|merge it|deploy it)\\b"
    ]
    /// After a lead-in such as "CI is green, ", only openings that can't be part of a list.
    private static let afterComma = ", (should (i|we)|shall (i|we)|can (i|we)|may (i|we)|do you want (me|us) to|would you like (me|us) to|is it (ok|okay)|ok to|okay to)\\b"
    /// "A or B?" isn't answered by yes. "or not" is.
    private static let alternatives = "\\b(or(?! not\\b)|either|versus|vs|rather than|instead of|between)\\b"
    /// "Shouldn't we wait?" is ambiguous either way.
    private static let negated = "\\b(not(?<!or not)|never|\\w+n't)\\b"
    /// Opens like yes/no, but asks for words: "Can you tell me which day?"
    private static let wantsContent = "\\b(which|what|who|whom|whose|where|when|why|how|any|anything|anyone|something|else|prefer|preferred|preference)\\b"
        + "|^(?:(?:so|and|also|then|ok|okay|now),? )?(can|could|will|would|do) you\\b(?! (want|approve|agree)\\b)(?! like (me|us) to\\b)"
    private static let whOpening = "^(?:(?:so|and|also|then|ok|okay|now),? )?(?:(?:in|on|at|for|to|by|from|with) )?(which|what|what's|who|who's|whom|whose|where|when|why|how)\\b"

    private static func opensYesNo(_ sentence: String) -> Bool {
        let lead = "^(?:(?:so|and|also|then|ok|okay|now),? )?(?:" + openings.joined(separator: "|") + ")"
        return matches(sentence, lead) || matches(sentence, afterComma)
    }
    /// "A) ... B) ..." or a bulleted list means the answer names one of them.
    private static func listsOptions(_ question: String) -> Bool {
        matches(question, "(?m)^\\s*([-*•]|\\(?[A-Za-z0-9]{1,2}[).:])\\s") || matches(question, "(^|\\s)\\(?[A-Da-d1-9]\\)\\s")
    }
    private static func split(_ text: String) -> [String] {
        // Only punctuation followed by a space ends a sentence, so "v1.2" and "api.example.com" stay whole.
        let marked = replace(text, "([.!?;:])[\"')\\]]*\\s+|\\s+[—–-]+\\s+", "$1\n")
        return marked.split(separator: "\n")
            .map { replace($0.trimmingCharacters(in: .whitespaces), "\\?[\"')\\]]+$", "?") }.filter { !$0.isEmpty }
    }
    private static func normalized(_ value: String) -> String {
        replace(replace(value.replacingOccurrences(of: "\u{2019}", with: "'").lowercased(), "[^\\S\\n]+", " "), "\\s*\\n\\s*", "\n")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
    private static func matches(_ value: String, _ pattern: String) -> Bool { OwnerApprovalRequest.matches(value, pattern) }
    private static func replace(_ value: String, _ pattern: String, _ with: String) -> String {
        value.replacingOccurrences(of: pattern, with: with, options: .regularExpression)
    }
}

extension OwnerApprovalRequest {
    var questionStyle: OwnerQuestionStyle {
        guard kind == "question", let question else { return .unavailable }
        guard let choices, choices != .null else { return OwnerYesNo.style(of: question) }
        guard let options = structuredChoices else { return .unavailable }
        if multi_select { return .several }
        guard let pair = OwnerYesNo.pair(options) else { return .choices }
        return .yesNo(yes: .init(label: pair.yes.label, text: nil, choiceIDs: [pair.yes.id]),
                      no: .init(label: pair.no.label, text: nil, choiceIDs: [pair.no.id]))
    }

    /// Actions that can't be taken back ask once more after the swipe. Only the
    /// routine classes skip that step, so a class added later is confirmed too.
    var needsConfirmation: Bool {
        if kind == "approval" {
            guard let actions, !actions.isEmpty else { return true }
            return actions.contains {
                !["pr_ops", "external_comms", "prompt_approval"].contains($0.class) || Self.namesGatedAction($0.target)
            }
        }
        // An agent may act on "yes", so the same actions named in a question or the
        // options are confirmed as well.
        let options = (structuredChoices ?? []).flatMap { [$0.label, $0.description ?? ""] }
        return Self.namesGatedAction(([question ?? ""] + options).joined(separator: " "))
    }
    /// Letters on either side rule a word out, so "product" isn't "prod" but "prod-eu" and "rm_prod" are.
    static func namesGatedAction(_ text: String) -> Bool {
        matches(text.lowercased(), "(?<![a-z])(merg(e|es|ed|ing)|(re)?deploy(s|ed|ing|ment|ments)?|delet(e|es|ed|ing|ion)|destroy(s|ed|ing)?|drop(s|ped|ping)?|wipe[sd]?|purge[sd]?|force[- ]push(es|ed|ing)?|releas(e|es|ed|ing)|publish(es|ed|ing)?|rollback|roll back|secrets?|credentials?|passwords?|api keys?|tokens?|rotat(e|es|ed|ing)|iam|prod|production)(?![a-z])")
    }
}
