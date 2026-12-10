//! Whether this build offers Skip at all: Skip chat (`chat.*`), the Skip
//! panel (`skip_panel.*`) and the Cloud Skip lead in Chat. Skip is Agent
//! Relay's own Cloud assistant, so only a production build offers it; a site
//! build (`site_build`) offers none of it. The site is fixed when the build
//! is made, so this answer never changes while the app runs.
//!
//! The core holds the decision: on a site build it neither lists Skip's
//! methods in `hello` nor answers them, so an app that asks is refused, and
//! the apps hide everything that waits on those answers. The GTK app also
//! asks [`available`] directly for the Skip lead it picks out of the roster.

use crate::contract::method;
use agent_relay_node::relay::contract::MethodSpec;
use agent_relay_node::relay::links::built_in_site_url;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};

/// Whether this build offers Skip.
pub fn available() -> bool {
    available_for(built_in_site_url())
}

/// [`available`] for a build made for `built_in`: only exactly production
/// offers Skip, so any site, or anything unrecognised, does not.
pub fn available_for(built_in: &str) -> bool {
    !crate::site_build::is_site_build_for(built_in)
}

/// Skip's methods: Skip chat and the Skip panel.
const METHODS: [&str; 11] = [
    method::ChatConversation::NAME,
    method::ChatSend::NAME,
    method::ChatClear::NAME,
    method::ChatAct::NAME,
    method::ChatHistory::NAME,
    method::ChatProjects::NAME,
    method::ChatProjectsRefresh::NAME,
    method::ChatPush::NAME,
    method::SkipPanelState::NAME,
    method::SkipPanelSetEnabled::NAME,
    method::SkipPanelAsk::NAME,
];

/// Whether `method` is one of Skip's.
pub fn is_skip_method(method: &str) -> bool {
    METHODS.contains(&method)
}

/// `specs` as this build offers them: [`offered_specs`] for its site.
pub fn offered(specs: Vec<MethodSpec>) -> Vec<MethodSpec> {
    offered_specs(specs, built_in_site_url())
}

/// `specs` as a build made for `built_in` offers them: without Skip's
/// methods where that build does not offer Skip.
pub fn offered_specs(specs: Vec<MethodSpec>, built_in: &str) -> Vec<MethodSpec> {
    if available_for(built_in) {
        return specs;
    }
    specs
        .into_iter()
        .filter(|spec| !is_skip_method(spec.name))
        .collect()
}

/// The answer to a Skip method where this build does not offer Skip.
pub fn refused() -> RpcError {
    RpcError::new(ErrorKind::Refused, "Skip is not available in this build.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_node::relay::links::DEFAULT_SITE_URL;

    const SITE: &str = "https://relay.example.test";

    #[test]
    fn only_production_offers_skip() {
        assert!(available_for(DEFAULT_SITE_URL));
        assert!(!available_for(SITE));
        assert!(!available_for("http://localhost:3100"));
        assert!(!available_for(""));
        assert_eq!(available(), !crate::site_build::is_site_build());
    }

    #[test]
    fn skip_methods_are_skip_chat_and_the_skip_panel_only() {
        for name in METHODS {
            assert!(
                name.starts_with("chat.") || name.starts_with("skip_panel."),
                "{name}"
            );
        }
        let specs = crate::contract::account_specs();
        let skip: Vec<_> = specs
            .iter()
            .map(|spec| spec.name)
            .filter(|name| is_skip_method(name))
            .collect();
        assert_eq!(
            skip.len(),
            METHODS.len(),
            "every Skip method is an account method"
        );
        for spec in &specs {
            let named_skip = spec.name.starts_with("chat.") || spec.name.starts_with("skip_panel.");
            assert_eq!(is_skip_method(spec.name), named_skip, "{}", spec.name);
        }
        assert!(!is_skip_method(method::WorkGroupsRead::NAME));
    }

    #[test]
    fn a_site_build_offers_no_skip_method_and_production_offers_them_all() {
        let all: Vec<_> = crate::contract::account_specs()
            .iter()
            .map(|spec| spec.name)
            .collect();

        let production: Vec<_> = offered_specs(crate::contract::account_specs(), DEFAULT_SITE_URL)
            .iter()
            .map(|spec| spec.name)
            .collect();
        assert_eq!(production, all);

        let site: Vec<_> = offered_specs(crate::contract::account_specs(), SITE)
            .iter()
            .map(|spec| spec.name)
            .collect();
        assert!(site.iter().all(|name| !is_skip_method(name)), "{site:?}");
        assert_eq!(site.len(), all.len() - METHODS.len());
    }

    #[test]
    fn the_refusal_is_final() {
        let error = refused();
        assert_eq!(error.data.kind, ErrorKind::Refused);
        assert!(!error.message.contains("Sign in"), "{}", error.message);
    }
}
