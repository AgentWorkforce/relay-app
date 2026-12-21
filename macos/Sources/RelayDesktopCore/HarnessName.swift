import Foundation

/// A history source or harness (`codex`, `claude-code`, `xai`, …) as the app
/// names it; one it does not know is capitalized.
public enum HarnessName {
    public static func of(_ source: String) -> String {
        switch source.lowercased() {
        case "capy": return "Capy"
        case "dot": return "Dot"
        case "conductor": return "Conductor"
        case "paseo": return "Paseo"
        case "replicas": return "Replicas"
        case "claude-cloud": return "Claude cloud"
        case "codex": return "Codex"
        case "copilot": return "GitHub Copilot"
        case "claude": return "Claude"
        case "claude-code", "claude_code", "claudecode": return "Claude Code"
        case "grok", "xai": return "Grok"
        case "grok-bot": return "Grok Bot"
        case "cursor": return "Cursor"
        case "cursor-cloud", "cursor_cloud": return "Cursor Cloud"
        case "opencode", "opencode-open", "open-code", "open_code": return "OpenCode"
        case "openai", "open-ai", "open_ai": return "OpenAI"
        case "muse", "muse-open": return "Muse Code"
        case "muse-assistant": return "Muse"
        case "devin": return "Devin"
        case "openclaw": return "OpenClaw"
        case "hermes": return "Hermes"
        case "droid", "factory": return "Factory Droid"
        case "pi": return "Pi"
        case "omp": return "Oh My Pi"
        case "amp": return "Amp"
        case "antigravity": return "Antigravity"
        default: return source.capitalized
        }
    }
}
