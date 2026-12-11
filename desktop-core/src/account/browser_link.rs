use super::{cloud_session, SignInLink, BROWSER_WAIT};

/// The link a browser sign-in waits on: Cloud's login page.
pub(super) fn browser_link(url: String) -> SignInLink {
    SignInLink {
        verification_url: Some(url.clone()),
        verification_url_complete: Some(url),
        user_code: None,
        expires_at: Some(cloud_session::iso(
            agent_relay_node::relay::state::now_ms() + BROWSER_WAIT.as_millis() as i64,
        )),
        ..SignInLink::default()
    }
}
