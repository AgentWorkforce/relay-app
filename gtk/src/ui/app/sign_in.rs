//! Signing in: the browser account chooser, the approval link, the workspace
//! picker and the sign-in progress screen, until the account is connected or
//! the attempt is cancelled.

use super::*;

impl App {
    pub fn sign_in_with_provider(&self, provider: SignInProvider) {
        self.inner.sign_in_provider.set(provider);
        self.start_sign_in(false, None, Some(provider));
    }

    /// Opens the browser account chooser, sharing only the sessions chosen in
    /// My sessions, as the Mac does.
    pub fn sign_in(&self, acknowledge_uninspected_schedules: bool, workspace: Option<String>) {
        self.start_sign_in(acknowledge_uninspected_schedules, workspace, None);
    }

    /// A `sign_in` event (or `account.sign_in`'s answer): the link waiting
    /// for approval, opened once.
    pub(in crate::ui) fn sign_in_link(&self, link: SignInLink) {
        let url = link
            .verification_url_complete
            .clone()
            .or(link.verification_url.clone())
            .filter(|url| web_link(url));
        let open = self.update_state(|state| {
            if link.verification_url.is_some() {
                state.sign_in_link = Some(link);
            }
            url.filter(|url| state.opened_links.insert(url.clone()))
        });
        if let Some(url) = open {
            self.open_approval_url(&url);
        }
        self.update_signing_in();
    }

    pub fn open_approval_again(&self) {
        let url = self.with_state(|state| {
            state.sign_in_link.as_ref().and_then(|link| {
                link.verification_url_complete
                    .clone()
                    .or(link.verification_url.clone())
            })
        });
        if let Some(url) = url.filter(|url| web_link(url)) {
            self.open_approval_url(&url);
        }
    }

    pub(super) fn show_workspace_picker(&self) {
        let account = self.with_state(|state| state.account());
        let panel = vbox(28, &[]);
        panel.append(&text("Choose your workspace", &["signin-title"]).wrapped());
        if let Some(email) = account.person.and_then(|person| person.email) {
            panel.append(&text(&format!("Signed in as {email}"), &["secondary"]).wrapped());
        }
        for workspace in account.workspace_choices.unwrap_or_default() {
            let label = match workspace.organization_name {
                Some(org) => format!("{} — {org}", workspace.name),
                None => workspace.name,
            };
            panel.append(&widgets::button(
                &label,
                &["workspace-choice"],
                self.on(move |app| {
                    app.call::<agent_relay_desktop_core::contract::method::AccountSelectWorkspace>(
                        agent_relay_desktop_core::contract::account::ConnectWorkspaceParams {
                            workspace_id: workspace.id.clone(),
                        },
                        |app, result| {
                            if let Err(error) = result {
                                app.show_error(&error.message);
                            }
                        },
                    );
                }),
            ));
        }
        panel.append(&widgets::button(
            "Cancel",
            &["flat"],
            self.on(App::cancel_sign_in),
        ));
        self.replace(&self.welcome(&panel));
    }

    pub(super) fn show_signing_in(&self) {
        self.show_progress(
            "Continue in your browser",
            "Your browser will open to Agent Relay.",
            true,
        );
    }

    /// The sign-in progress screen's heading, detail and code.
    pub fn signing_labels(&self) -> Option<(String, String, String)> {
        self.inner
            .signing
            .borrow()
            .as_ref()
            .map(|(heading, detail, code, _)| {
                (
                    heading.text().into(),
                    detail.text().into(),
                    code.text().into(),
                )
            })
    }

    pub(super) fn update_signing_in(&self) {
        if self.view() != Some(View::SigningIn) {
            return;
        }
        let Some((heading, detail, code, open_browser)) = self.inner.signing.borrow().clone()
        else {
            return;
        };
        let (account, link) = self.with_state(|state| {
            (
                state.account(),
                state.sign_in_link.clone().unwrap_or_default(),
            )
        });
        let waiting = account.state == SignInState::PendingApproval;
        heading.set_text(if waiting {
            "Continue in your browser"
        } else {
            sign_in_heading(&account)
        });
        detail.set_text(&sign_in_detail(&account, &link));
        code.set_text(
            &link
                .user_code
                .as_deref()
                .map(|code| format!("Code: {code}"))
                .unwrap_or_default(),
        );
        open_browser.set_visible(waiting);
        open_browser.set_sensitive(link.verification_url.is_some());
    }

    pub fn cancel_sign_in(&self) {
        self.update_state(|state| {
            // An `account.sign_in` answer still on its way belongs to the
            // cancelled attempt.
            state.sign_in_requests += 1;
            state.starting_sign_in = false;
            state.pending_connect = None;
            state.sign_in_error = None;
            state.sign_in_link = None;
        });
        self.call::<agent_relay_desktop_core::contract::method::AccountSignInCancel>(NoParams {}, |_, _| {});
    }
}
