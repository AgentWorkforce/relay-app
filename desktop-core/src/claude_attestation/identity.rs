/// Hosted tools that never act as the chat: Cloud answers them the same
/// with or without a proof (its `RELAY_IDENTITY_FREE_TOOLS`, shared-session
/// reads, team activity and screens in `tool-catalog.ts`). They are not
/// signed, so they cost no round trip. Any tool not named here is signed,
/// so a tool Cloud adds later keeps its chat identity.
const IDENTITY_FREE_TOOLS: &[&str] = &[
    "list_relay_agents",
    "get_relay_agent_card",
    "open_shared_sessions",
    "search_shared_sessions",
    "get_shared_session",
    "get_shared_session_context",
    "list_session_timings",
    "list_session_summaries",
    "get_session_summary",
    "list_team_activity",
    "show_ui",
    "show_ui_guide",
];

/// Whether a hosted tool acts as the chat, and so is signed.
pub fn needs_proof(tool: &str) -> bool {
    !IDENTITY_FREE_TOOLS.contains(&tool)
}
