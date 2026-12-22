//! The audience label under an uploaded session's name ("Private",
//! "Shared with Design +2"): read for the rows on the page shown, a few
//! sessions a call, and kept for the account view. The Mac's
//! `SessionAudienceLabelStore.swift` matches it.
use super::*;
use crate::models::shows_access_groups;
use agent_relay_desktop_core::contract::method as desktop_method;
use agent_relay_desktop_core::contract::session_access_groups::SessionAudienceLabelsParams;

/// Asks for the labels `rows` still lack, and returns what the table's
/// drawing depends on: the labels known now.
pub(super) fn sync(app: &App, rows: &[LocalSessionRow]) -> String {
    let shown: Vec<&str> = rows
        .iter()
        .filter_map(|row| row.upload.as_ref())
        .filter(|upload| shows_access_groups(Some(upload)))
        .map(|upload| upload.session_id.as_str())
        .collect();
    let offered = app
        .bridge()
        .offers(desktop_method::SessionsAudienceLabels::NAME);
    let (view, wanted) = app.update_state(|state| {
        let view = state.generation;
        let wanted = if offered {
            state.audience_labels.wanted(view, shown.iter().copied())
        } else {
            Vec::new()
        };
        (view, wanted)
    });
    if !wanted.is_empty() {
        let params = SessionAudienceLabelsParams {
            session_ids: wanted.clone(),
        };
        app.view_call::<desktop_method::SessionsAudienceLabels>(params, move |app, result| {
            let answer = result.unwrap_or_default();
            app.update_state(|state| state.audience_labels.answered(view, &wanted, &answer));
            app.render_agent_chats();
        });
    }
    app.with_state(|state| format!("|{:?}", state.audience_labels))
}

/// `row`'s label, when one is known.
pub(super) fn label(app: &App, row: &LocalSessionRow) -> Option<String> {
    let upload = row.upload.as_ref()?;
    app.with_state(|state| {
        state
            .audience_labels
            .label(&upload.session_id)
            .map(str::to_owned)
    })
}
