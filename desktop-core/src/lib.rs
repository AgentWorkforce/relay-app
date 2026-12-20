//! Agent Relay Desktop's private core layer: sign-in, hosted MCP, provider
//! setup and session history, added to the public core through its plugin
//! hooks.

pub mod account;
pub mod account_methods;
pub mod account_usage;
pub mod browser_login;
mod attestation_route;
pub mod claude_accounts;
pub mod claude_attestation;
pub mod claude_desktop;
pub mod claude_sign_in;
pub mod codex_accounts;
pub mod codex_sign_in;
pub mod claude_keychain;
pub mod client_telemetry;
pub mod cloud_api;
pub mod cloud_chat;
pub mod command_line;
pub mod contract;
pub mod contractor_access;
pub mod coordination_advisories;
mod copilot_attestation;
pub mod copilot_dispatch;
pub mod cursor_dispatch;
pub mod antigravity_dispatch;
mod codex_join;
pub mod cursor_guide;
pub mod desktop_identity;
pub mod executable_identity;
pub mod feed;
pub mod feed_headers;
pub mod feed_verify;
pub mod history;
pub mod install;
pub mod login_config;
pub mod login_item;
pub mod mcp_headers;
pub mod mcp_settings;
pub mod onboarding;
pub mod probe_copy;
pub mod provider_accounts;
pub mod storage_format;
pub mod subscription_usage;
mod provider_methods;
mod relay_build;
pub mod relay_node_token;
pub mod teammate_context;
pub mod workspace_policy;
pub mod telemetry;
pub mod session_locations;
pub mod site_build;
pub mod skip_panel;
pub mod service_callers;
pub mod work_groups;
pub mod sharing_disclosure;
#[cfg(test)]
mod workspace_recovery_tests;
