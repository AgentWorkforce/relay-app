//! The lines under an "Add … Account…" button (Claude Code, Codex and the
//! other providers): what it last opened, or why it did not. Both are
//! selectable, as on the Mac, so the command a line gives can be copied.
//! Linux's "Agent Relay made the folder: run this" is instructions, not an
//! error, and shows without the error glyph or colour.

use super::widgets::{self, hbox, icon, settings_divider, text, LabelStyle};
use crate::models::account_refusal_is_instructions;
use gtk::prelude::*;
use gtk4 as gtk;

/// What one "Add … Account…" press left to show: `(note, error)`. A
/// refusal that is instructions becomes the note.
pub(super) fn account_outcome(result: Result<String, String>) -> (Option<String>, Option<String>) {
    match result {
        Ok(note) => (Some(note), None),
        Err(refused) if account_refusal_is_instructions(&refused) => (Some(refused), None),
        Err(refused) => (None, Some(refused)),
    }
}

/// Appends `note` and `error`, each after a divider, to `group`.
pub(super) fn append_account_lines(group: &gtk::Box, note: Option<&str>, error: Option<&str>) {
    for (line, is_error) in [(note, false), (error, true)] {
        if let Some(line) = line {
            settings_divider(group, 62);
            group.append(&account_line(line, is_error));
        }
    }
}

/// One line: a person glyph for a note, the warning glyph for an error.
pub(super) fn account_line(line: &str, is_error: bool) -> gtk::Box {
    let footer = hbox(6, &[]);
    footer.set_widget_name(if is_error {
        "account-error"
    } else {
        "account-note"
    });
    widgets::pad(&footer, 12, Some(16), None);
    let class = if is_error { "error" } else { "secondary" };
    let glyph = icon(
        if is_error {
            "dialog-warning-symbolic"
        } else {
            "system-users-symbolic"
        },
        12,
    );
    glyph.add_css_class(class);
    glyph.set_valign(gtk::Align::Start);
    footer.append(&glyph);
    let words = text(line, &[class, "caption"]).wrapped().copyable();
    words.set_hexpand(true);
    footer.append(&words);
    footer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_instructions_are_a_note_and_failures_an_error() {
        use agent_relay_desktop_core::{claude_account_sign_in, codex_sign_in, provider_accounts};
        let folder = std::path::Path::new("/home/m/.claude-2");
        for instructions in [
            claude_account_sign_in::account_unavailable(folder),
            codex_sign_in::account_unavailable(folder),
            provider_accounts::provider("grok")
                .unwrap()
                .unavailable(folder),
        ] {
            assert_eq!(
                account_outcome(Err(instructions.clone())),
                (Some(instructions), None)
            );
        }
        for failure in [
            claude_account_sign_in::NOT_FOUND.to_string(),
            claude_account_sign_in::NOT_STARTED.to_string(),
            claude_account_sign_in::not_started(folder),
            codex_sign_in::not_started(folder),
        ] {
            assert_eq!(account_outcome(Err(failure.clone())), (None, Some(failure)));
        }
        assert_eq!(
            account_outcome(Ok("opened".into())),
            (Some("opened".into()), None)
        );
    }
}
