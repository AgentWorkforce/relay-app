//! Links to uploaded history in its Cloud workspace.
use super::{SessionUploadState, UploadSession};

/// The Cloud page of an uploaded session; the id is one path segment. The
/// session's history `source` and the Cloud `workspace` it was uploaded to,
/// when known, go in the query: without them Cloud reads the session in the
/// browser's current workspace and has to guess its source.
pub fn cloud_session_url(
    site_url: &str,
    session_id: &str,
    source: Option<&str>,
    workspace: Option<&str>,
) -> Option<String> {
    if session_id.is_empty() {
        return None;
    }
    let origin = super::super::origin(site_url)?;
    let mut url = format!(
        "{origin}/cloud/dashboard/sessions/{}",
        url_component(session_id)
    );
    let query: Vec<String> = [("source", source), ("workspace", workspace)]
        .into_iter()
        .filter_map(|(name, value)| {
            let value = value.map(str::trim).filter(|value| !value.is_empty())?;
            Some(format!("{name}={}", url_component(value)))
        })
        .collect();
    if !query.is_empty() {
        url.push('?');
        url.push_str(&query.join("&"));
    }
    Some(url)
}

/// `value` percent-encoded but for RFC 3986's unreserved characters.
fn url_component(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The Cloud page of a session that has finished uploading to `workspace`;
/// Cloud has no page for one that hasn't.
pub fn uploaded_session_url(
    site_url: &str,
    session: &UploadSession,
    workspace: Option<&str>,
) -> Option<String> {
    (SessionUploadState::of(session, None) == SessionUploadState::Uploaded)
        .then(|| {
            cloud_session_url(
                site_url,
                &session.session_id,
                Some(&session.source),
                workspace,
            )
        })
        .flatten()
}
