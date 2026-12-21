//! The New message dialog (desktop design Part B §4), as the Mac's
//! MessagePick: pick who first, then write.
use agent_relay_node::relay::people::{Liveness, RosterAgent, RosterWhere};

pub const MESSAGE_PICK_TITLE: &str = "New message";
pub const MESSAGE_PICK_CLOSE: &str = "Close";
pub const MESSAGE_PICK_TO: &str = "To";
pub const MESSAGE_PICK_SEARCH: &str = "Search agents on the relay…";
pub const MESSAGE_PICK_ON_RELAY: &str = "On the relay";
pub const MESSAGE_PICK_SEND: &str = "Send";
pub const MESSAGE_PICK_QUEUE: &str = "Queue";
pub const MESSAGE_PICK_HINT: &str = "Ctrl+Enter";
const THIS_COMPUTER: &str = "this computer";
const CLOUD: &str = "Cloud";

pub fn message_pick_found(count: usize) -> String {
    format!("{count} on the relay")
}
pub fn message_pick_no_match(query: &str) -> String {
    format!("No agent on the relay matches “{query}”.")
}
pub fn message_pick_placeholder(agent: &str) -> String {
    format!("What should @{agent} do or know?")
}
pub fn message_pick_arrives(title: &str, place: &str) -> String {
    format!("Arrives in “{title}” on {place}")
}
pub fn message_pick_offline(agent: &str) -> String {
    format!("{agent} is offline. The message waits until it's back.")
}
pub fn message_pick_sent(agent: &str) -> String {
    format!("Sent to @{agent}")
}
pub fn message_pick_remove(agent: &str) -> String {
    format!("Remove @{agent}")
}

/// An agent the dialog can pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessagePickOption {
    /// What the message is sent to: the exact address, else `@name`.
    pub endpoint: String,
    pub name: String,
    /// The session it runs in, when the roster says.
    pub title: String,
    /// Where it runs: its machine, or Cloud.
    pub place: String,
    pub provider: Option<String>,
    pub offline: bool,
    /// Another listed agent has the same name, so the chip names the place.
    pub shared: bool,
}

impl MessagePickOption {
    /// Where the message lands, or that it waits for an offline agent.
    pub fn hint(&self) -> String {
        if self.offline {
            message_pick_offline(&self.name)
        } else if !self.title.is_empty() {
            message_pick_arrives(&self.title, &self.place)
        } else {
            self.place.clone()
        }
    }
}

fn place(agent: &RosterAgent) -> String {
    if agent.where_runs == RosterWhere::Cloud {
        return CLOUD.into();
    }
    match agent.host.as_deref() {
        Some(host) if !host.is_empty() => host.into(),
        _ if agent.where_runs == RosterWhere::ThisComputer => THIS_COMPUTER.into(),
        _ => CLOUD.into(),
    }
}

/// The roster's agents that match `query` (name, session or place; a
/// leading "@" is ignored): running ones first, then by name.
pub fn message_pick_options(roster: &[RosterAgent], query: &str) -> Vec<MessagePickOption> {
    let agents: Vec<_> = roster.iter().filter(|agent| agent.kind == "agent").collect();
    let count = |name: &str| {
        agents
            .iter()
            .filter(|agent| agent.name.eq_ignore_ascii_case(name))
            .count()
    };
    let words = query.trim();
    let needle = words.strip_prefix('@').unwrap_or(words).to_lowercase();
    let mut options: Vec<_> = agents
        .iter()
        .map(|agent| MessagePickOption {
            endpoint: agent
                .address
                .clone()
                .unwrap_or_else(|| format!("@{}", agent.name)),
            name: agent.name.clone(),
            title: agent.description.clone(),
            place: place(agent),
            provider: agent.provider.clone(),
            offline: agent.liveness == Liveness::Offline,
            shared: count(&agent.name) > 1,
        })
        .filter(|option| {
            needle.is_empty()
                || [&option.name, &option.title, &option.place]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&needle))
        })
        .collect();
    options.sort_by_key(|option| (option.offline, option.name.to_lowercase()));
    options
}

/// The agent's name in an endpoint: `@bot` and `bot@box` are `bot`.
pub fn message_pick_name(endpoint: &str) -> String {
    let name = endpoint.trim();
    let name = name.strip_prefix('@').unwrap_or(name);
    name.split('@').next().unwrap_or(name).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn agent(name: &str, address: Option<&str>, title: &str, host: Option<&str>, place: &str, liveness: &str, kind: &str) -> RosterAgent {
        serde_json::from_value(json!({"name": name, "address": address, "kind": kind, "where": place,
            "status": "active", "liveness": liveness, "last_seen_ms": null, "description": title,
            "host": host, "is_self": place == "this_computer"}))
        .unwrap()
    }

    fn roster() -> Vec<RosterAgent> {
        vec![
            agent("web", Some("web@desk"), "Fix the login", Some("desk"), "this_computer", "live", "agent"),
            agent("api", None, "Docs", None, "cloud", "offline", "agent"),
            agent("web", Some("web@laptop"), "Landing page", Some("laptop"), "other_desktop", "live", "agent"),
            agent("ada", Some("ada@x"), "", None, "other_desktop", "live", "human"),
        ]
    }

    #[test]
    fn options_list_running_agents_first_and_name_their_place() {
        let options = message_pick_options(&roster(), "");
        let endpoints: Vec<_> = options.iter().map(|o| o.endpoint.as_str()).collect();
        assert_eq!(endpoints, ["web@desk", "web@laptop", "@api"]);
        assert_eq!(options.iter().map(|o| o.place.as_str()).collect::<Vec<_>>(), ["desk", "laptop", "Cloud"]);
        assert_eq!(options.iter().map(|o| o.shared).collect::<Vec<_>>(), [true, true, false]);
        assert_eq!(options[0].hint(), "Arrives in “Fix the login” on desk");
        assert_eq!(options[2].hint(), "api is offline. The message waits until it's back.");
    }

    #[test]
    fn a_query_matches_name_session_or_place_without_the_at() {
        assert_eq!(message_pick_options(&roster(), "@WEB").len(), 2);
        assert_eq!(message_pick_options(&roster(), "login")[0].endpoint, "web@desk");
        assert!(message_pick_options(&roster(), "ada").is_empty(), "people are not listed");
        assert_eq!(message_pick_name("@bot"), "bot");
        assert_eq!(message_pick_name("bot@box"), "bot");
        assert_eq!(message_pick_no_match("zed"), "No agent on the relay matches “zed”.");
    }
}
