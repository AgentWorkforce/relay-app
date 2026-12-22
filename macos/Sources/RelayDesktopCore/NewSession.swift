import Foundation

/// The words of the New session dialog (desktop design Part A §6.2).
public enum NewSessionCopy {
    public static let button = "New session"
    public static let title = "New session"
    public static let placeholder = "What should the agent work on?"
    public static let close = "Close"
    public static let start = "Start"
    public static let hint = "⌘↩"
    public static let chooseFolder = "Choose a folder…"
    public static let noProject = "Choose a project"
    /// The agent runs in a new terminal window on this computer; starting one
    /// on another machine needs a caller the relay knows.
    public static let thisMachine = "This computer"
    public static func started(_ tool: NewSessionTool, machine: String) -> String {
        "Started \(tool.label) on \(machine)"
    }
}

/// The agents the dialog can start.
public enum NewSessionTool: String, CaseIterable, Identifiable, Sendable {
    case claude, codex

    public var id: String { rawValue }
    public var label: String {
        switch self {
        case .claude: "Claude Code"
        case .codex: "Codex"
        }
    }
    public var executable: String { rawValue }
}

/// What Start runs: the agent, in the project's folder, with the prompt as
/// its first message.
public struct NewSessionStart: Equatable, Sendable {
    public let tool: NewSessionTool
    public let directory: String
    public let prompt: String

    /// Nil until there is a prompt and an absolute folder.
    public init?(tool: NewSessionTool, directory: String, prompt: String) {
        let text = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, directory.hasPrefix("/"), !directory.contains("\0"), !text.contains("\0")
        else { return nil }
        self.tool = tool
        self.directory = directory
        // A prompt that starts with "-" would be read as an option.
        self.prompt = text.hasPrefix("-") ? " " + text : text
    }

    /// The shell line for a terminal: it changes to the folder and starts
    /// the agent with the prompt.
    public var shellLine: String {
        "cd -- \(SessionOpening.quote(directory)) && \(tool.executable) \(SessionOpening.quote(prompt))"
    }

    /// The folders sessions ran in, most recent first, for the Project
    /// menu: absolute paths only, each once.
    public static func projects(_ folders: [(directory: String, updated: Date?)], limit: Int = 12) -> [String] {
        var seen = Set<String>()
        return folders
            .filter { $0.directory.hasPrefix("/") && $0.directory != "/" }
            .sorted { ($0.updated ?? .distantPast) > ($1.updated ?? .distantPast) }
            .compactMap { seen.insert($0.directory).inserted ? $0.directory : nil }
            .prefix(limit).map { $0 }
    }

    /// The folder's name as the Project menu shows it.
    public static func projectName(_ directory: String) -> String {
        let name = (directory as NSString).lastPathComponent
        return name.isEmpty ? directory : name
    }
}
