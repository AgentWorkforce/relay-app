//! Spawned agents in words: Agent Relay starting agents here, headless,
//! through the core's spawn node. On unless turned off, and each harness
//! runs with full access unless turned off. Nothing here is tied to
//! particular harnesses: the core describes each one it knows
//! (`SpawnStatus::harness_descriptors`: its label, what full access means
//! for it and its default) and reports which ones it offers. The Mac's
//! `SpawnCopy` matches these word for word.

use agent_relay_node::relay::contract::agents::{
    SettingsChange, SettingsValues, SpawnHarnessSettings,
};
use agent_relay_node::relay::state::{
    HarnessDescriptor, SpawnClaim, SpawnClaimState, SpawnSlots, SpawnState, SpawnStatus,
};

pub const SPAWN_TITLE: &str = "Spawned agents";
pub const SPAWN_DESCRIPTION: &str = "Agent Relay can start agents on this computer, headless, with the agent command lines installed here. You message them like any other agent here.";
pub const SPAWN_ACCEPT_TITLE: &str = "Accept spawns from Agent Relay";
pub const SPAWN_ACCEPT_DETAIL: &str = "Let your workspace start agents here. They run in the background as you, in the folder the spawn names, and stop when they are released.";

pub const SPAWN_NATIVE_INPUT_TITLE: &str = "Native input from the spawning agent";
pub const SPAWN_NATIVE_INPUT_DETAIL: &str = "Off: messages arrive as peer messages. On: the agent that spawned a headless session can send native user input to it. Other agents remain peers.";

/// Shown while native input from the spawning agent is on. The core
/// defaults it on in Agent Relay Dev and off in the release build.
pub const SPAWN_REQUESTER_APPROVALS_TITLE: &str = "Approvals from the spawning agent";
pub const SPAWN_REQUESTER_APPROVALS_DETAIL: &str = "Off: only you can answer a spawned session's permission prompts. On: the agent that spawned it can answer them too, by direct message, and the first answer counts. Teammates and other agents never can.";

pub const SPAWN_TEAMMATES_TITLE: &str = "Allow teammates to spawn here";
pub const SPAWN_TEAMMATES_DETAIL: &str =
    "Off: only you can start agents on this computer. On: workspace owners and admins can too.";

pub const SPAWN_NODE_NAME_TITLE: &str = "Name on Agent Relay";
pub const SPAWN_NODE_NAME_DETAIL: &str = "What Agent Relay calls this computer when agents spawn here; spawned agents are addressed name@this name. Leave empty to use the computer's own name. Agents can change it too.";
pub const SPAWN_NODE_NAME_SAVE: &str = "Save";
pub const SPAWN_NODE_NAME_INVALID: &str = "Use lowercase letters, digits and single dashes, starting and ending with a letter or digit, at most 63 characters.";
/// The longest name the core accepts (a DNS label).
pub const SPAWN_NODE_NAME_MAX_LENGTH: usize = 63;

/// The name typed, trimmed, when the core would accept it: lowercase
/// letters, digits and single dashes, starting and ending with a letter or
/// digit. An empty field (`""`) goes back to the computer's own name. `None`
/// for anything else (the core's `valid_node_name`; macOS's
/// `SpawnCopy.nodeNameInput`).
pub fn spawn_node_name_input(text: &str) -> Option<String> {
    let name = text.trim();
    if name.is_empty() {
        return Some(String::new());
    }
    let valid = name.len() <= SPAWN_NODE_NAME_MAX_LENGTH
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--");
    valid.then(|| name.to_string())
}

/// The field's placeholder: the name the node goes by now, which is the
/// computer's own while no name is chosen.
pub fn spawn_node_name_placeholder(spawn: Option<&SpawnStatus>) -> String {
    spawn
        .and_then(|spawn| spawn.node_name.clone())
        .unwrap_or_else(|| "This computer's name".into())
}

pub const SPAWN_NODE_NAME_UNAVAILABLE: &str = "Not available on this computer: it reaches its workspace only through relaygate, whose node credential is bound to the name it was given, so it cannot be renamed.";

/// Why the name cannot be chosen here, when it cannot: the core leaves
/// `spawn_node_name` out of its settings on a gate-only install (macOS's
/// `SpawnCopy.nodeNameUnavailable`).
pub fn spawn_node_name_unavailable(settings: Option<&SettingsValues>) -> Option<&'static str> {
    settings
        .filter(|settings| settings.spawn_node_name.is_none())
        .map(|_| SPAWN_NODE_NAME_UNAVAILABLE)
}

/// Why the node is not under the chosen name, when the core says.
pub fn spawn_node_name_note(spawn: Option<&SpawnStatus>) -> Option<String> {
    spawn.and_then(|spawn| spawn.name_note.clone())
}

/// `spawn_share_usage`, on unless turned off.
pub const SPAWN_SHARE_USAGE_TITLE: &str = "Share subscription usage";
pub const SPAWN_SHARE_USAGE_DETAIL: &str = "On: people and agents who can see this computer’s spawn capabilities in your workspace can see Claude’s usage percentages, reset times and plan. Account identifiers are omitted. Off: collection stops and the next update removes usage.";

pub const SPAWN_MAX_AGENTS_TITLE: &str = "Max spawned agents";
pub const SPAWN_MAX_AGENTS_DETAIL: &str = "Leave empty for no limit. An optional cap limits how many spawned agents may run here at once. An idle agent keeps its place until it is released; a spawn beyond the cap is refused, never queued.";
/// The range the field accepts when filled in; the empty default (0) means no limit.
pub const SPAWN_MAX_AGENTS_RANGE: std::ops::RangeInclusive<u32> = 1..=32;
pub const SPAWN_MAX_AGENTS_DEFAULT: u32 = 0;

pub const SPAWN_NO_LIMIT: &str = "No limit";

pub fn spawn_max_agents_input(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse()
        .ok()
        .filter(|n| SPAWN_MAX_AGENTS_RANGE.contains(n))
}

/// `2 of 8 places in use.`
pub fn spawn_places(slots: &SpawnSlots) -> String {
    if slots.max == 0 {
        format!("{} places in use. No limit.", slots.held)
    } else {
        format!("{} of {} places in use.", slots.held, slots.max)
    }
}

/// The harnesses the core describes, in its order; none from an older
/// core.
fn descriptors(status: Option<&SpawnStatus>) -> &[HarnessDescriptor] {
    status
        .and_then(|status| status.harness_descriptors.as_deref())
        .unwrap_or_default()
}

/// A harness by its product name, as the core describes it; an id it does
/// not describe is capitalized.
pub fn spawn_harness_label(harness: &str, descriptors: &[HarnessDescriptor]) -> String {
    if let Some(descriptor) = descriptors.iter().find(|d| d.id == harness) {
        return descriptor.label.clone();
    }
    let mut letters = harness.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// `Codex`, `Codex and Claude`, `Codex, Claude and Gemini`.
pub fn spawn_harness_list(harnesses: &[String], descriptors: &[HarnessDescriptor]) -> String {
    let labels: Vec<String> = harnesses
        .iter()
        .map(|harness| spawn_harness_label(harness, descriptors))
        .collect();
    match labels.as_slice() {
        [] => "agents".into(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The harnesses with a full-access row: each one the node offers that has
/// the setting, in the core's order.
pub fn spawn_full_access_harnesses(status: Option<&SpawnStatus>) -> Vec<HarnessDescriptor> {
    let offered = status
        .map(|status| status.harnesses.as_slice())
        .unwrap_or_default();
    descriptors(status)
        .iter()
        .filter(|descriptor| descriptor.full_access.is_some())
        .filter(|descriptor| offered.contains(&descriptor.id))
        .cloned()
        .collect()
}

/// The full-access row a provider's page shows: provider `id`'s spawn
/// harness's, when the node offers it with the setting.
pub fn spawn_full_access_harness(
    status: Option<&SpawnStatus>,
    id: &str,
) -> Option<HarnessDescriptor> {
    let harness = spawn_harness_for_provider(id);
    spawn_full_access_harnesses(status)
        .into_iter()
        .find(|descriptor| descriptor.id == harness)
}

/// The spawn harness a provider's page stands for: the provider's own id,
/// except Antigravity, whose command-line tool spawns as `agy`.
pub fn spawn_harness_for_provider(id: &str) -> &str {
    if id == "antigravity" {
        "agy"
    } else {
        id
    }
}

/// The organization policy key that can lock `harness`'s full access.
pub fn spawn_full_access_policy_key(harness: &HarnessDescriptor) -> String {
    format!("spawn_full_access_{}", harness.id)
}

pub fn spawn_full_access_title(harness: &HarnessDescriptor) -> String {
    format!("{}: full access", harness.label)
}

pub fn spawn_full_access_detail(harness: &HarnessDescriptor) -> String {
    harness
        .full_access
        .as_ref()
        .map(|full_access| full_access.detail.clone())
        .unwrap_or_default()
}

/// Whether `harness` runs with full access: the person's choice, else its
/// default.
pub fn spawn_full_access(settings: Option<&SettingsValues>, harness: &HarnessDescriptor) -> bool {
    settings
        .and_then(|settings| settings.spawn_harnesses.as_ref())
        .and_then(|harnesses| harnesses.get(&harness.id))
        .and_then(|chosen| chosen.full_access)
        .or_else(|| harness.full_access.as_ref().map(|f| f.default_on))
        .unwrap_or(false)
}

/// Turns full access for `harness` on or off.
pub fn spawn_full_access_change(harness: &str, enabled: bool) -> SettingsChange {
    let settings = SpawnHarnessSettings {
        full_access: Some(enabled),
        ..SpawnHarnessSettings::default()
    };
    SettingsChange {
        spawn_harnesses: Some([(harness.to_string(), settings)].into_iter().collect()),
        ..SettingsChange::default()
    }
}

/// Settings › Claude and Codex: which account a spawn that names none
/// starts on (`spawn_account_most_usage_<provider>`). The Mac's
/// `SpawnCopy.mostUsage*` match these word for word.
pub const SPAWN_MOST_USAGE_TITLE: &str = "Start agents on the account with the most usage left";

pub const SPAWN_MOST_USAGE_DETAIL: &str = "When a spawn names no account, Agent Relay starts the agent on the shared, signed-in account with the most usage left. Off, it starts on the default account.";

/// The setting's key for `provider`, for Claude and Codex only.
pub fn spawn_most_usage_key(provider: &str) -> Option<String> {
    ["claude", "codex"]
        .contains(&provider)
        .then(|| format!("spawn_account_most_usage_{provider}"))
}

/// Whether `provider`'s spawns start on the account with the most usage
/// left; `None` when this core does not offer the choice.
pub fn spawn_most_usage(settings: Option<&SettingsValues>, provider: &str) -> Option<bool> {
    let settings = settings?;
    match provider {
        "claude" => settings.spawn_account_most_usage_claude,
        "codex" => settings.spawn_account_most_usage_codex,
        _ => None,
    }
}

/// Turns the choice for `provider` on or off.
pub fn spawn_most_usage_change(provider: &str, enabled: bool) -> SettingsChange {
    if provider == "codex" {
        SettingsChange {
            spawn_account_most_usage_codex: Some(enabled),
            ..SettingsChange::default()
        }
    } else {
        SettingsChange {
            spawn_account_most_usage_claude: Some(enabled),
            ..SettingsChange::default()
        }
    }
}

/// What the spawn node is doing, or `None` when there is nothing to say.
/// A live node that takes no spawns (another account owns it) says why,
/// and one not claimed yet says that Cloud spawns nothing here until it is.
pub fn spawn_status_line(status: Option<&SpawnStatus>) -> Option<String> {
    let descriptors = descriptors(status);
    let status = status?;
    match status.state {
        SpawnState::Live if status.error.is_some() => status.error.clone(),
        SpawnState::Live => {
            let node = status.node_name.as_deref().unwrap_or("this computer");
            if status
                .claim
                .as_ref()
                .is_some_and(|c| c.state != SpawnClaimState::Claimed)
            {
                return Some(format!(
                    "Connected to Agent Relay as {node}. {SPAWN_NOT_CLAIMED}"
                ));
            }
            let line = format!(
                "Agent Relay can spawn {} here as {node}. Spawned agents are addressed name@{node}.",
                spawn_harness_list(&status.harnesses, descriptors)
            );
            Some(match &status.slots {
                Some(slots) => format!("{line} {}", spawn_places(slots)),
                None => line,
            })
        }
        SpawnState::Connecting => Some("Connecting to Agent Relay…".into()),
        SpawnState::Waiting => Some(match &status.error {
            Some(error) => format!("Not connected: {error} Trying again."),
            None => "Not connected. Trying again.".into(),
        }),
        SpawnState::Off => status.error.clone(),
    }
}

/// Whether the status line reads as a healthy status, not a warning.
pub fn spawn_status_is_healthy(status: Option<&SpawnStatus>) -> bool {
    status.is_some_and(|status| {
        status.state == SpawnState::Live
            && status.error.is_none()
            && status
                .claim
                .as_ref()
                .is_none_or(|claim| claim.state == SpawnClaimState::Claimed)
    })
}

/// Until the claim succeeds, Cloud refuses every spawn onto this computer.
pub const SPAWN_NOT_CLAIMED: &str = "No agent can be spawned on this computer through Agent Relay Cloud until its spawn node is claimed.";
pub const SPAWN_CLAIM_RETRY: &str = "Retry";

/// Whether the claim failed in a way Retry can help with.
pub fn spawn_claim_can_retry(claim: Option<&SpawnClaim>) -> bool {
    claim.is_some_and(|claim| claim.state == SpawnClaimState::Failed)
}

/// Whether Agent Relay Cloud records this computer's spawn node as the
/// person's, shown under "Allow teammates to spawn here"; `None` while the
/// core reports no claim.
pub fn spawn_claim_line(claim: Option<&SpawnClaim>) -> Option<String> {
    let claim = claim?;
    Some(match claim.state {
        SpawnClaimState::Claimed => "Claimed by you in Agent Relay Cloud.".into(),
        SpawnClaimState::OwnedByOther => "Claimed by another account in Agent Relay Cloud.".into(),
        SpawnClaimState::Pending | SpawnClaimState::SignedOut | SpawnClaimState::Failed => {
            let line = "Not claimed yet: no agent can be spawned on this computer through Agent Relay Cloud until it is.";
            match &claim.note {
                Some(note) => format!("{line} {note}"),
                None => line.into(),
            }
        }
    })
}

#[cfg(test)]
mod tests;
