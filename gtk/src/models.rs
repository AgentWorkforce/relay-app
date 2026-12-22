//! The view layer's words: what the GTK app says about the relay core's
//! typed answers (the registry's own types), its relative times and its
//! filters. The Mac's `RelayDesktopCore` presentation logic and
//! `shared/RelaySessionOverview` are the reference; user-visible sentences
//! match them word for word unless the platform differs. Nothing here reads
//! a file, the network or the core.
//!
//! | Module | Owns |
//! |---|---|
//! | `time` | Relative times and local clock times |
//! | `agent_relay_desktop_core::history::session_model` (re-exported) | Session rows, the search language, harness names, sharing modes, upload states, filters and stages |
//! | `agents` | Session presence and initials |
//! | `chat` | The Chat page: every agent on this computer, what it is doing, the list's filters and its conversation's words |
//! | `messages` | The composer: delivery notes, recipient warnings, endpoints |
//! | `openclaw_tools` | The Settings row that gives OpenClaw agents Agent Relay's tools |
//! | `overview` | The Cloud session brief and the session's original request |
//! | `capy_setup` | The Sessions page's Capy setup card |
//! | `devin_setup` | The Sessions page's offer to turn on Devin's hooks |
//! | `settings_pages` | Sharing & privacy, Account and Diagnostics as the design lays them out, and More |
//! | `history_retention` | How long local session history is kept, and the warning a short choice gets |
//! | `agent_settings` | New agents joining #general; the settings agents changed |
//! | `plan` | The workspace's plan line, a cap that was reached, humans at their cap, history retention left out |
//! | `organization_policy` | The notes on settings the organization's workspace policy decides, and its hold on messages |
//! | `settings` | Sign-in wording, Claude Code direct delivery, the SessionStart hook, workspace labels, diagnostics |
//! | `spawn` | Spawned agents: the spawn node's status line and each harness's full-access row, from the core's descriptors |
//! | `task_tree` | The Agents page: orchestrators, the agents they spawned and their Relay tasks, by agent or by task |
//! | `spawn_handover` | Joining a spawned agent (its live transcript and message box) and taking it over |
//! | `session_query_pages` | The session query's pages joined: the first kept fresh above the older ones read on scroll |
//! | `skip_direct` | Home's conversation with Skip: the person's direct messages with `skip`, and sends the relay does not list yet |
//! | `work_groups` | The Topics list's pipeline source: work groups as topics, spawn nesting, open requests, presence |
//! | `personal_work` | Your work: attested work groups, every member kept, a chat only where verifiably the person's |

mod accounts;
mod agent_settings;
mod agents;
mod antigravity_hooks;
mod capy_setup;
mod chat;
mod cloud_provider_setup;
mod core_crates;
mod cursor_hooks;
mod devin_setup;
mod history_retention;
mod settings_pages;
mod menu_summary;
mod messages;
mod mobile_native_continuation;
mod openclaw_tools;
mod optimistic;
mod orchestrator_evidence;
pub use orchestrator_evidence::*;
pub use optimistic::ClaudeDeliveryStatusOptimistic;
mod coordination_advisories;
mod organization_policy;
mod overview;
mod owner_inbox;
mod running_now;
mod pending;
mod pending_session_resumes;
mod personal_work;
mod plan;
mod question_escalation;
mod read_backoff;
mod relaycast_upgrade;
mod saved_session_views;
mod session_activity;
mod session_columns;
mod session_details;
mod session_opening;
mod session_query_pages;
mod session_search_cache;
mod session_titles;
mod settings;
mod sharing_disclosure;
mod sign_in_again;
mod site;
mod skip_direct;
mod skip_panel;
mod spawn;
mod spawn_handover;
mod startup;
pub mod task_tree;
mod teammate_native_input;
mod time;
mod command_menu;
mod message_pick;
mod new_session;
mod transcript_presentation;
mod work_groups;
mod workspace_sidebar;

pub use agent_relay_desktop_core::history::session_model::*;
pub use accounts::*;
pub use agent_settings::*;
pub use agents::*;
pub use antigravity_hooks::*;
pub use capy_setup::*;
pub use chat::*;
pub use cloud_provider_setup::*;
pub use coordination_advisories::*;
pub use core_crates::*;
pub use cursor_hooks::*;
pub use devin_setup::*;
pub use history_retention::*;
pub use settings_pages::*;
pub use menu_summary::*;
pub use messages::*;
pub use owner_inbox::*;
pub use running_now::*;
pub use new_session::*;
pub use command_menu::*;
pub use message_pick::*;
pub use mobile_native_continuation::*;
pub use openclaw_tools::*;
pub use organization_policy::*;
pub use overview::*;
pub use pending::*;
pub use pending_session_resumes::*;
pub use personal_work::*;
pub use plan::*;
pub use question_escalation::*;
pub use read_backoff::*;
pub use relaycast_upgrade::*;
pub use saved_session_views::*;
pub use session_activity::*;
pub use session_columns::*;
pub use session_details::*;
pub use session_opening::*;
pub use session_query_pages::*;
pub use session_search_cache::*;
pub use session_titles::*;
pub use settings::*;
pub use sharing_disclosure::{
    copy as sharing_disclosure_copy, settings_disclosure_policy, sign_in_disclosure_policy,
};
pub use sign_in_again::*;
pub use site::*;
pub use skip_direct::*;
pub use skip_panel::*;
pub use spawn::*;
pub use spawn_handover::*;
pub use startup::*;
pub use teammate_native_input::*;
pub use time::*;
pub use transcript_presentation::*;
pub use work_groups::*;
pub use workspace_sidebar::*;

mod orchestrator;
pub use orchestrator::*;
