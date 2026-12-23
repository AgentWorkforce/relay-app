use agent_relay_node::relay::store::SessionKind;

/// A session kind as rows and details name it.
pub fn kind_label(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Codex => "Codex",
        SessionKind::ClaudeTerminal => "Claude Code",
        SessionKind::ClaudeCloud => "Claude app",
        SessionKind::Grok | SessionKind::GrokOpen => "Grok",
        SessionKind::OpenCode | SessionKind::OpenCodeOpen => "OpenCode",
        SessionKind::MuseOpen => "Muse Code",
        SessionKind::Devin => "Devin",
        SessionKind::CursorCli => "Cursor CLI",
        SessionKind::Copilot => "Copilot",
        SessionKind::OpenClaw => "OpenClaw",
        SessionKind::Hermes => "Hermes",
        SessionKind::Droid => "Factory Droid",
        SessionKind::Pi => "Pi",
        SessionKind::Omp => "Oh My Pi",
        SessionKind::Antigravity => "Antigravity",
        SessionKind::Aside => "Aside",
    }
}

/// A history source or harness (`codex`, `claude-code`, `xai`, …) as the
/// app names it; one it does not know is capitalized.
pub fn source_name(source: &str) -> String {
    match source.to_lowercase().as_str() {
        "codex" => "Codex",
        "claude" => "Claude",
        "claude-code" | "claude_code" | "claudecode" => "Claude Code",
        "grok" | "xai" => "Grok",
        "grok-bot" => "Grok Bot",
        "cursor" => "Cursor",
        "cursor-cloud" | "cursor_cloud" => "Cursor Cloud",
        "opencode" | "open-code" | "open_code" => "OpenCode",
        "openai" | "open-ai" | "open_ai" => "OpenAI",
        "muse" | "muse-open" => "Muse Code",
        "muse-assistant" => "Muse",
        "devin" => "Devin",
        "openclaw" => "OpenClaw",
        "hermes" => "Hermes",
        "droid" | "factory" => "Factory Droid",
        "pi" => "Pi",
        "omp" => "Oh My Pi",
        "aside" => "Aside",
        _ => return super::capitalized(source),
    }
    .to_string()
}

/// A Claude Code on the web session's host, as the core names it.
pub const CLAUDE_WEB_HOST: &str = "claude-web";

/// Where a Claude cloud session runs: on the web, else in the Claude app.
pub fn claude_cloud_place(host: Option<&str>) -> &'static str {
    if host == Some(CLAUDE_WEB_HOST) {
        "Claude Code on the web"
    } else {
        "Claude app"
    }
}

/// A Cursor editor chat's host, as the core names it. The core lists the
/// Cursor editor's agent chats under `cursor-cli`; a Cursor CLI session has
/// no host.
pub const CURSOR_EDITOR_HOST: &str = "Cursor";

/// A session kind with the app hosting it, as the Kind detail names it.
pub fn hosted_kind_label(kind: SessionKind, host: Option<&str>) -> String {
    let provider = kind_label(kind);
    match host {
        Some(CLAUDE_WEB_HOST) => claude_cloud_place(host).to_string(),
        Some(CURSOR_EDITOR_HOST) if matches!(kind, SessionKind::CursorCli) => "Cursor".to_string(),
        Some("paseo") => format!("{provider} in Paseo"),
        Some("conductor") => format!("{provider} in Conductor"),
        _ => provider.to_string(),
    }
}

/// The source the session icon is drawn for: a Claude Code terminal
/// session shows the Claude Code crab, a Claude app session the Claude mark.
pub fn kind_icon_source(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::ClaudeTerminal => "claude-code",
        SessionKind::ClaudeCloud => "claude",
        _ => kind.source(),
    }
}

#[cfg(test)]
mod kind_label_tests {
    use super::*;

    #[test]
    fn kind_label_names_copilot() {
        assert_eq!(kind_label(SessionKind::Copilot), "Copilot");
    }

    #[test]
    fn hosted_kind_label_names_a_cursor_editor_chat_cursor() {
        assert_eq!(hosted_kind_label(SessionKind::CursorCli, Some("Cursor")), "Cursor");
        assert_eq!(hosted_kind_label(SessionKind::CursorCli, None), "Cursor CLI");
        assert_eq!(hosted_kind_label(SessionKind::Codex, Some("Cursor")), "Codex");
        assert_eq!(hosted_kind_label(SessionKind::Codex, Some("conductor")), "Codex in Conductor");
    }

    #[test]
    fn kind_label_names_factory_droid() {
        assert_eq!(kind_label(SessionKind::Droid), "Factory Droid");
        assert_eq!(kind_icon_source(SessionKind::Droid), "droid");
        assert_eq!(source_name(kind_icon_source(SessionKind::Droid)), "Factory Droid");
    }

    #[test]
    fn aside_is_named_from_its_kind_and_its_source() {
        assert_eq!(kind_label(SessionKind::Aside), "Aside");
        assert_eq!(source_name(kind_icon_source(SessionKind::Aside)), "Aside");
    }
}
