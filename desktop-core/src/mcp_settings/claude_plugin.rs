//! The Agent Relay plugin a person adds to their own Claude account for
//! Claude Chat. Claude saves Chat plugins to the claude.ai account, not this
//! computer, and documents no API, file or link that adds one for an
//! individual: the person adds it on Claude's Plugins page and selects
//! Connect. Team and Enterprise owners can instead set it to Installed by
//! default for their organization. Agent Relay never writes Claude's plugin
//! stores and cannot read whether the plugin was added.
//!
//! The package is chosen only from the exact trusted Agent Relay site. Any
//! other site, including staging, development or a custom origin, has no
//! package: guessing Cloud or AWS would point Connect at the wrong account.
//! The macOS app mirrors this table in `ClaudeChatPlugin.swift`.

/// Claude's documented Plugins page. Nothing is appended: Claude documents no
/// install link or query.
pub const CLAUDE_PLUGINS_URL: &str = "https://claude.ai/customize/plugins";
/// The canonical marketplace that publishes both packages.
pub const CLAUDE_PLUGIN_MARKETPLACE: &str = "AgentWorkforce/skills";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClaudeChatPlugin {
    /// The package name in the marketplace.
    pub name: &'static str,
    /// The name Claude's Plugins page shows.
    pub display_name: &'static str,
    /// The Agent Relay site its Connect signs in to, in the person's words.
    pub destination: &'static str,
    /// The canonical remote connector for this Relay instance.
    pub endpoint: &'static str,
}

pub const CLOUD_PLUGIN: ClaudeChatPlugin = ClaudeChatPlugin {
    name: "agent-relay-sessions",
    display_name: "Agent Relay",
    destination: "Agent Relay Cloud (agentrelay.com)",
    endpoint: "https://agentrelay.com/cloud/api/v1/mcp/shared-sessions",
};

pub const AWS_PLUGIN: ClaudeChatPlugin = ClaudeChatPlugin {
    name: "agent-relay-sessions-aws",
    display_name: "Agent Relay — AWS production",
    destination: "Agent Relay AWS production (app.agentrelay.com)",
    endpoint: "https://api.public.agentrelay.com/cloud/api/v1/mcp/shared-sessions",
};

/// The handoff's wording, shared by GTK and mirrored word for word on macOS.
pub const HEADING: &str = "Connect Claude";
pub const INTRO: &str =
    "Connect your Agent Relay account to use shared conversations and Relay messages in Claude.";
pub const ACTION: &str = "Continue in Claude";
pub const FALLBACK: &str = "Agent Relay not listed?";
pub const COPY: &str = "Copy setup address";
pub const ORGANIZATION_NOTE: &str =
    "Your organization can add Agent Relay automatically for everyone.";
pub const UNAVAILABLE: &str = "This Agent Relay site does not have a Claude plugin yet.";

impl ClaudeChatPlugin {
    /// The steps on Claude's Plugins page, in Claude's own button names.
    pub fn steps(&self) -> [String; 4] {
        [
            format!("In Claude, choose “{}”, then Connect.", self.display_name),
            "Choose Add marketplace and paste the setup address.".into(),
            format!(
                "Turn on Sync automatically and add “{}”.",
                self.display_name
            ),
            format!(
                "Select Connect and sign in to {} with the account you use here.",
                self.destination
            ),
        ]
    }
}

/// The package for an exact production site origin, optionally followed by
/// `/cloud`, or `None` for every other site.
pub fn claude_chat_plugin(site_url: &str) -> Option<ClaudeChatPlugin> {
    let site = site_url.trim().trim_end_matches('/');
    let site = site.strip_suffix("/cloud").unwrap_or(site);
    match site.to_ascii_lowercase().as_str() {
        "https://agentrelay.com" => Some(CLOUD_PLUGIN),
        "https://app.agentrelay.com" | "https://api.public.agentrelay.com" => Some(AWS_PLUGIN),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_only_the_exact_production_site() {
        for site in [
            "https://agentrelay.com",
            "https://agentrelay.com/",
            " https://agentrelay.com/cloud/ ",
        ] {
            assert_eq!(claude_chat_plugin(site), Some(CLOUD_PLUGIN), "{site}");
        }
        for site in [
            "https://app.agentrelay.com",
            "https://api.public.agentrelay.com/cloud",
        ] {
            assert_eq!(claude_chat_plugin(site), Some(AWS_PLUGIN), "{site}");
        }
        for site in [
            "",
            "http://agentrelay.com",
            "https://staging.agentrelay.com",
            "https://www.agentrelay.com",
            "https://agentrelay.com.example.com",
            "https://agentrelay.com:8443",
            "https://agentrelay.com/other",
            "https://user@agentrelay.com",
            "https://agentrelay.com?x=1",
            "http://localhost:8787",
            "https://relay.example.com",
        ] {
            assert_eq!(claude_chat_plugin(site), None, "{site}");
        }
        assert_eq!(CLAUDE_PLUGINS_URL, "https://claude.ai/customize/plugins");
        assert_eq!(CLAUDE_PLUGIN_MARKETPLACE, "AgentWorkforce/skills");
    }

    #[test]
    fn steps_name_the_marketplace_package_and_account() {
        assert_eq!(
            AWS_PLUGIN.steps(),
            [
                "In Claude, choose “Agent Relay — AWS production”, then Connect.".to_string(),
                "Choose Add marketplace and paste the setup address.".into(),
                "Turn on Sync automatically and add “Agent Relay — AWS production”.".into(),
                "Select Connect and sign in to Agent Relay AWS production (app.agentrelay.com) with the account you use here.".into(),
            ]
        );
        assert_eq!(
            CLOUD_PLUGIN.steps()[2],
            "Turn on Sync automatically and add “Agent Relay”."
        );
    }
}
