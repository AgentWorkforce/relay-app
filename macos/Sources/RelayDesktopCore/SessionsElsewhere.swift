import Foundation

/// Words and rules of the list of sessions from other computers; GTK's
/// `models/sessions_elsewhere.rs` says the same.
public enum SessionsElsewhere {
    public static let title = "Continue from another computer"
    public static let explanation = "Your uploaded Claude Code and Codex sessions that are not on this computer. Continuing one makes a copy here and leaves the original as it is."
    public static let filesNote = "Only the conversation is copied. Get your code onto this computer first, for example by pushing it there and pulling it here."
    public static let empty = "No uploaded sessions from other computers."
    public static let action = "Continue here…"
    public static let folderPrompt = "Choose the project's folder on this computer"

    public static func name(_ session: SessionElsewhere) -> String {
        session.title ?? "Untitled session"
    }

    /// The project's own name and when the session was last active.
    public static func detail(_ session: SessionElsewhere, now: Date = Date()) -> String {
        let project = session.project?.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init)
        let active = session.lastActiveMs.map { RelativeTime.string(milliseconds: $0, relativeTo: now) }
        return [project, active].compactMap { $0 }.joined(separator: " · ")
    }

    /// The copy is this computer's own and nothing else runs it, so it opens
    /// in the default terminal.
    public static func plan(_ copy: SessionContinued) -> SessionOpenPlan {
        SessionOpenPlan(action: .resume, choices: [], command: copy.command)
    }

    /// What was copied, why it did not open if it did not, and how to open it
    /// by hand: no terminal reports that the tool really started.
    public static func outcome(_ copy: SessionContinued, failure: String? = nil) -> String {
        var parts = [copy.omitted == 0 ? "Copied to this computer."
            : "Copied to this computer. It starts at a later point: \(copy.omitted) earlier \(copy.omitted == 1 ? "item was" : "items were") left out."]
        if let failure { parts.append(failure) }
        let command = ([copy.command.executable] + copy.command.args).joined(separator: " ")
        parts.append("\(failure == nil ? "If it did not open" : "To open it"), run \(command) in \(copy.command.cwd).")
        return parts.joined(separator: " ")
    }
}
