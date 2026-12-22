import Foundation

/// The words of the ⌘K command menu (desktop design Part A §2.7).
public enum CommandMenuCopy {
    public static let placeholder = "Jump to a session…"
    /// In Settings (spec Part A §5.2).
    public static let settingsPlaceholder = "Find a setting…"
    public static let settings = "Settings"
    public static let goTo = "Go to"
    public static let sessions = "Sessions"
    public static let orchestrator = "Orchestrator"
    public static let inbox = "Inbox"
    public static let actions = "Actions"
    public static let newSession = "New session"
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
    /// Opens New session: the agent, folder and prompt to start.
    case newSession
    case session(CommandMenuSession)
    case ask(String)
    /// A setting's row title, and the key of the Settings page it is on.
    case setting(String, page: String)

    public var id: String {
        switch self {
        case .orchestrator: "go:orchestrator"
        case .inbox: "go:inbox"
        case .sessions: "go:sessions"
        case .newSession: "action:new-session"
        case .session(let session): "session:\(session.id)"
        case .ask(let query): "ask:\(query)"
        case .setting(let label, let page): "setting:\(page):\(label)"
        }
    }

    public var label: String {
        switch self {
        case .orchestrator: CommandMenuCopy.orchestrator
        case .inbox: CommandMenuCopy.inbox
        case .sessions: CommandMenuCopy.sessions
        case .newSession: CommandMenuCopy.newSession
        case .session(let session): session.title
        case .ask(let query): CommandMenuCopy.ask(query)
        case .setting(let label, _): label
        }
    }

    public var hint: String {
        if case .session(let session) = self { return session.hint }
        if case .setting(_, let page) = self { return CommandMenu.settingsPages[page] ?? "" }
        return ""
    }
}

public struct CommandMenuGroup: Equatable, Sendable {
    public let title: String
    public let items: [CommandMenuItem]
}

public enum CommandMenu {
    /// Settings pages by key, as their sidebar names them.
    public static let settingsPages = [
        "general": "General", "tools": "Agents", "relay": "Messages", "starting": "Starting agents",
        "sharing": "Sharing & privacy", "account": "Account", "diagnostics": "Diagnostics",
    ]

    /// What Find a setting searches: each page, then its rows, by the titles
    /// they show. GTK's `SETTINGS_INDEX` lists the same.
    public static let settingsIndex: [(label: String, page: String)] = [
        ("General", "general"), ("Appearance", "general"), ("Text size", "general"),
        ("Open at login", "general"), ("Keep agents connected after you quit", "general"),
        ("Updates", "general"), ("Check for updates automatically", "general"), ("Include beta releases", "general"),
        ("Agents", "tools"),
        ("Messages", "relay"), ("Let sessions put themselves on the relay", "relay"),
        ("Starting agents", "starting"), ("Waiting for your approval", "starting"),
        ("Sharing & privacy", "sharing"), ("Upload sessions", "sharing"), ("Keep session history for", "sharing"),
        ("Share usage and error reports", "sharing"), ("Automatically connect sessions to Relay", "sharing"),
        ("Account", "account"), ("Log out…", "account"), ("Workspace", "account"), ("Check now", "account"),
        ("Diagnostics", "diagnostics"), ("Copy a report for support", "diagnostics"), ("Recent requests", "diagnostics"),
    ]

    /// Find a setting: the rows whose title or page contains `query`.
    public static func settingGroups(query: String) -> [CommandMenuGroup] {
        let words = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let items = settingsIndex
            .filter { words.isEmpty || $0.label.localizedCaseInsensitiveContains(words)
                || (settingsPages[$0.page] ?? "").localizedCaseInsensitiveContains(words) }
            .map { CommandMenuItem.setting($0.label, page: $0.page) }
        return items.isEmpty ? [] : [CommandMenuGroup(title: CommandMenuCopy.settings, items: items)]
    }

    /// The menu for `query`: Go to, New session, then the sessions whose title or agent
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
        if matches(CommandMenuCopy.newSession) {
            groups.append(CommandMenuGroup(title: CommandMenuCopy.actions, items: [.newSession]))
        }
        if !found.isEmpty { groups.append(CommandMenuGroup(title: CommandMenuCopy.sessions, items: Array(found))) }
        if groups.isEmpty, !words.isEmpty, orchestrator {
            groups.append(CommandMenuGroup(title: CommandMenuCopy.orchestrator, items: [.ask(words)]))
        }
        return groups
    }
}
