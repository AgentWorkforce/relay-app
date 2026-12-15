//! What the app says about the Agent Relay site and links, given what the
//! core told it. The site is fixed when the core is built; the app and the
//! core are normally one build, but the core the app talks to can be
//! another's (`RELAY_DESKTOP_PROBE`), so the core's word wins where it has
//! spoken.

use agent_relay_node::relay::links::{built_in_site_url, DEFAULT_SITE_URL};

/// The tooltip of the sign-in screen's "Development" badge: the account's
/// site when the core has reported one (`reported`), else this build's
/// own; `None` for production.
pub fn development_badge(reported: Option<&str>) -> Option<&str> {
    development_badge_for(reported, built_in_site_url())
}

/// [`development_badge`] for an app built for `built_in`.
pub fn development_badge_for<'a>(reported: Option<&'a str>, built_in: &'a str) -> Option<&'a str> {
    let site = reported.unwrap_or(built_in);
    (site != DEFAULT_SITE_URL).then_some(site)
}

/// Which Agent Relay site the signed-in account is on, as the sidebar header
/// and Needs your input name it: "Production", "Staging", or a custom host.
/// Read from the site the core reports for the account, so the window says
/// which environment it is showing. The Mac's `SiteBadge` decides and words
/// it the same way. Only a site's host is ever shown: never its path, query
/// or user info.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SiteBadge {
    Production,
    Staging,
    /// Any other site, by its host (and port, when it has one); `None` when
    /// the site is no URL with a host.
    Custom(Option<String>),
}

/// The hosts production serves the app and its API from.
const PRODUCTION_HOSTS: [&str; 4] = [
    "agentrelay.com",
    "www.agentrelay.com",
    "app.agentrelay.com",
    "api.agentrelay.com",
];
/// The hosts the public staging site serves the app and its API from.
const STAGING_HOSTS: [&str; 3] = [
    "public-staging.agentrelay.com",
    "app.public-staging.agentrelay.com",
    "api.public-staging.agentrelay.com",
];

impl SiteBadge {
    /// The badge for the account's site (`site_url`).
    pub fn for_site(site_url: Option<&str>) -> Self {
        let Some(url) = site_url.and_then(|site| url::Url::parse(site.trim()).ok()) else {
            return Self::Custom(None);
        };
        let Some(host) = url.host_str().filter(|host| !host.is_empty()) else {
            return Self::Custom(None);
        };
        let host = host.to_ascii_lowercase();
        // `port()` is `None` for the scheme's default port.
        let port = url.port();
        if url.scheme() == "https" && port.is_none() {
            if PRODUCTION_HOSTS.contains(&host.as_str()) {
                return Self::Production;
            }
            if STAGING_HOSTS.contains(&host.as_str()) {
                return Self::Staging;
            }
        }
        let shown = match port {
            Some(port) => format!("{host}:{port}"),
            None => host,
        };
        Self::Custom(Some(bounded(&shown)))
    }

    /// What the badge says.
    pub fn label(&self) -> String {
        match self {
            Self::Production => "Production".into(),
            Self::Staging => "Staging".into(),
            Self::Custom(Some(host)) => format!("Custom host ({host})"),
            Self::Custom(None) => "Custom host".into(),
        }
    }

    /// Whether this is production; any other site stands out.
    pub fn is_production(&self) -> bool {
        *self == Self::Production
    }

    /// The badge with the workspace beside it: "Production · Acme".
    pub fn heading(&self, workspace: &str) -> String {
        format!("{} · {workspace}", self.label())
    }

    /// Needs your input's hint when its list is empty: which site and
    /// workspace it is showing, since items filed on another site's account
    /// never appear here.
    pub fn owner_inbox_empty_hint(&self, workspace: &str) -> String {
        format!(
            "Showing {}. Items filed on another environment won't appear here.",
            self.heading(workspace)
        )
    }
}

/// The badge for the site the core reported for the account, else this
/// build's own (as [`development_badge`] decides).
pub fn site_badge(reported: Option<&str>) -> SiteBadge {
    SiteBadge::for_site(Some(reported.unwrap_or(built_in_site_url())))
}

/// What the person reads when the core refuses a link. For a connect link
/// for another site (`That link connects to <site>, but this app is built
/// for <built in>.`) the link's site is whatever the link carried, so it
/// is not repeated: its host alone, bounded, names which app opens the
/// link, beside the site this app is built for. Any other reason (not a
/// link, the core not up) is shown as it is.
pub fn link_refusal(reason: &str) -> String {
    let other = reason
        .strip_prefix("That link connects to ")
        .and_then(|rest| rest.split_once(", but this app is built for "));
    let Some((site, built_in)) = other else {
        return reason.to_string();
    };
    let built_in = built_in.trim_end_matches('.');
    let app = url::Url::parse(site)
        .ok()
        .and_then(|url| url.host_str().map(bounded))
        .map_or("that site's Agent Relay app".to_string(), |host| {
            format!("the Agent Relay app for {host}")
        });
    format!(
        "That link is for another Agent Relay site. Open it with {app}, or ask for a link for \
         this app's site ({built_in})."
    )
}

/// What the person reads when a link could not be parsed because the core
/// was starting, reconnecting or did not answer, after the link was held
/// and tried again once (`AppModel.linkStillStarting` on macOS).
pub const LINK_STILL_STARTING: &str =
    "Agent Relay is still starting. Open the link again in a moment.";

/// Why a link held while the core was away was dropped after `timeout`,
/// for Diagnostics, word for word as on macOS (`AppModel.linkHoldTimedOut`).
pub fn link_hold_timed_out(timeout: std::time::Duration) -> String {
    format!(
        "Agent Relay's background service was not connected within {} s.",
        timeout.as_secs()
    )
}

/// `host`, cut to a length a dialog can show.
fn bounded(host: &str) -> String {
    const MOST: usize = 64;
    if host.chars().count() <= MOST {
        host.to_string()
    } else {
        format!("{}…", host.chars().take(MOST).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_development_badge_names_any_site_but_production() {
        assert_eq!(development_badge(Some("https://agentrelay.com")), None);
        assert_eq!(
            development_badge(Some("http://localhost:3100")),
            Some("http://localhost:3100")
        );
        assert_eq!(
            development_badge(Some("https://staging.example")),
            Some("https://staging.example")
        );
        // Nothing reported yet: the build's own site decides, whichever
        // it is; once the core has reported, its word wins over the build's.
        assert_eq!(
            development_badge_for(None, "http://localhost:3100"),
            Some("http://localhost:3100")
        );
        assert_eq!(development_badge_for(None, DEFAULT_SITE_URL), None);
        assert_eq!(
            development_badge_for(Some(DEFAULT_SITE_URL), "http://localhost:3100"),
            None
        );
        assert_eq!(
            development_badge_for(Some("https://staging.example"), DEFAULT_SITE_URL),
            Some("https://staging.example")
        );
        let own = built_in_site_url();
        assert_eq!(development_badge(None), development_badge_for(None, own));
    }

    #[test]
    fn production_is_named_production() {
        for site in [
            "https://agentrelay.com",
            "https://agentrelay.com/",
            " https://AgentRelay.com \n",
            "https://app.agentrelay.com",
            "https://api.agentrelay.com:443",
            DEFAULT_SITE_URL,
        ] {
            assert_eq!(
                SiteBadge::for_site(Some(site)),
                SiteBadge::Production,
                "{site}"
            );
        }
        assert_eq!(SiteBadge::Production.label(), "Production");
        assert!(SiteBadge::Production.is_production());
    }

    #[test]
    fn the_public_staging_site_is_named_staging() {
        for site in [
            "https://app.public-staging.agentrelay.com",
            "https://api.public-staging.agentrelay.com/",
        ] {
            assert_eq!(
                SiteBadge::for_site(Some(site)),
                SiteBadge::Staging,
                "{site}"
            );
        }
        assert_eq!(SiteBadge::Staging.label(), "Staging");
        assert!(!SiteBadge::Staging.is_production());
    }

    #[test]
    fn any_other_site_is_a_custom_host_by_its_host_alone() {
        let custom = |site: &str| SiteBadge::for_site(Some(site));
        assert_eq!(
            custom("http://localhost:3100"),
            SiteBadge::Custom(Some("localhost:3100".into()))
        );
        assert_eq!(
            custom("https://relay.example.com/path?q=1"),
            SiteBadge::Custom(Some("relay.example.com".into()))
        );
        assert_eq!(
            custom("https://relay.example.com").label(),
            "Custom host (relay.example.com)"
        );
        // Production's host on another scheme or port is not production.
        assert_eq!(
            custom("http://agentrelay.com"),
            SiteBadge::Custom(Some("agentrelay.com".into()))
        );
        assert_eq!(
            custom("https://agentrelay.com:8443"),
            SiteBadge::Custom(Some("agentrelay.com:8443".into()))
        );
        // A lookalike is not production.
        assert_eq!(
            custom("https://agentrelay.com.evil.example"),
            SiteBadge::Custom(Some("agentrelay.com.evil.example".into()))
        );
        // User info, path and query are never shown.
        assert_eq!(
            custom("https://user:secret@relay.example.com/x?token=abc").label(),
            "Custom host (relay.example.com)"
        );
        // A long host is cut short; no URL at all names no host.
        let long = format!("{}.example", "a".repeat(80));
        assert_eq!(
            custom(&format!("https://{long}")).label(),
            format!("Custom host ({}…)", "a".repeat(64))
        );
        assert_eq!(custom("not a url").label(), "Custom host");
        assert_eq!(custom("").label(), "Custom host");
        assert_eq!(SiteBadge::for_site(None).label(), "Custom host");
        // Nothing reported yet: the build's own site decides.
        assert_eq!(
            site_badge(None),
            SiteBadge::for_site(Some(built_in_site_url()))
        );
        assert_eq!(
            site_badge(Some("https://app.public-staging.agentrelay.com")),
            SiteBadge::Staging
        );
    }

    #[test]
    fn needs_your_input_says_which_site_and_workspace_it_shows_when_empty() {
        assert_eq!(SiteBadge::Production.heading("Acme"), "Production · Acme");
        assert_eq!(
            SiteBadge::Production.owner_inbox_empty_hint("Acme"),
            "Showing Production · Acme. Items filed on another environment won't appear here."
        );
        assert_eq!(
            SiteBadge::Staging.owner_inbox_empty_hint("Acme"),
            "Showing Staging · Acme. Items filed on another environment won't appear here."
        );
        assert_eq!(
            SiteBadge::Custom(Some("localhost:3100".into())).owner_inbox_empty_hint("Workspace"),
            "Showing Custom host (localhost:3100) · Workspace. Items filed on another environment won't appear here."
        );
    }

    #[test]
    fn a_link_for_another_site_gets_the_remedy_and_nothing_else_does() {
        assert_eq!(
            link_refusal("That link connects to https://other.example, but this app is built for https://agentrelay.com."),
            "That link is for another Agent Relay site. Open it with the Agent Relay app for other.example, or ask for a link for this app's site (https://agentrelay.com)."
        );
        // The link's site is whatever the link carried: its host only, cut
        // short, never a path, query or user info; none at all when it is
        // no URL.
        let long = format!("{}.example", "a".repeat(80));
        assert_eq!(
            link_refusal(&format!("That link connects to https://user:pw@{long}/x?y, but this app is built for http://localhost:3100.")),
            format!("That link is for another Agent Relay site. Open it with the Agent Relay app for {}…, or ask for a link for this app's site (http://localhost:3100).", "a".repeat(64))
        );
        assert_eq!(
            link_refusal("That link connects to ???, but this app is built for https://agentrelay.com."),
            "That link is for another Agent Relay site. Open it with that site's Agent Relay app, or ask for a link for this app's site (https://agentrelay.com)."
        );
        assert_eq!(
            link_refusal("That is not an Agent Relay link this app opens."),
            "That is not an Agent Relay link this app opens."
        );
        assert_eq!(
            link_refusal("Agent Relay is starting. Try again in a moment."),
            "Agent Relay is starting. Try again in a moment."
        );
    }
}
