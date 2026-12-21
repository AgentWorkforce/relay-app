import Foundation

/// The words of the ⌘K command menu (desktop design Part A §2.7).
public enum CommandMenuCopy {
    public static let placeholder = "Jump to a session…"
    public static let goTo = "Go to"
    public static let sessions = "Sessions"
    public static let orchestrator = "Orchestrator"
    public static let inbox = "Inbox"
    public static let footer = "↑↓ to choose, ↵ to open"
    public static let open = "⌘ K to open"
    public static let noMatch = "No matches"
    public static func ask(_ query: String) -> String { "Ask the Orchestrator about “\(query)”" }
}

/// A session the menu can jump to.
public struct CommandMenuSession: Equatable, Sendable {
    public let id: String
    public let title: String
    /// `@agent`, or the empty string.
    public let hint: String
    public let source: String

    public init(id: String, title: String, hint: String, source: String) {
        self.id = id
        self.title = title
        self.hint = hint
        self.source = source
    }
}

public enum CommandMenuItem: Equatable, Sendable, Identifiable {
    case orchestrator, inbox, sessions
    case session(CommandMenuSession)
    case ask(String)

    public var id: String {
        switch self {
        case .orchestrator: "go:orchestrator"
        case .inbox: "go:inbox"
        case .sessions: "go:sessions"
        case .session(let session): "session:\(session.id)"
        case .ask(let query): "ask:\(query)"
        }
    }

    public var label: String {
        switch self {
        case .orchestrator: CommandMenuCopy.orchestrator
        case .inbox: CommandMenuCopy.inbox
        case .sessions: CommandMenuCopy.sessions
        case .session(let session): session.title
        case .ask(let query): CommandMenuCopy.ask(query)
        }
    }

    public var hint: String {
        if case .session(let session) = self { return session.hint }
        return ""
    }
}

public struct CommandMenuGroup: Equatable, Sendable {
    public let title: String
    public let items: [CommandMenuItem]
}

public enum CommandMenu {
    /// The menu for `query`: Go to, then the sessions whose title or agent
    /// contains it, at most `limit`. With nothing matched, asking the
    /// Orchestrator, when it is on.
    public static func groups(query: String, sessions: [CommandMenuSession], orchestrator: Bool,
                              limit: Int = 8) -> [CommandMenuGroup] {
        let words = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let matches = { (text: String) in words.isEmpty || text.localizedCaseInsensitiveContains(words) }
        var goTo: [CommandMenuItem] = orchestrator ? [.orchestrator] : []
        goTo += [.inbox, .sessions]
        goTo = goTo.filter { matches($0.label) }
        let found = sessions.filter { matches($0.title) || (!$0.hint.isEmpty && matches($0.hint)) }
            .prefix(limit).map(CommandMenuItem.session)
        var groups: [CommandMenuGroup] = []
        if !goTo.isEmpty { groups.append(CommandMenuGroup(title: CommandMenuCopy.goTo, items: goTo)) }
        if !found.isEmpty { groups.append(CommandMenuGroup(title: CommandMenuCopy.sessions, items: Array(found))) }
        if groups.isEmpty, !words.isEmpty, orchestrator {
            groups.append(CommandMenuGroup(title: CommandMenuCopy.orchestrator, items: [.ask(words)]))
        }
        return groups
    }
}
