//! Settings › Account: who is signed in, the workspace with its sign-in
//! health, and logging out; the plan's details under More.

mod caller_requests;

use crate::models::{
    plan_manage_url, plan_summary, plan_title, ACCOUNT_LOG_OUT_NOTE, ACCOUNT_WORKSPACE_NOTE,
    ACCOUNT_WORKSPACE_SECTION, PLAN_MANAGE_ACTION,
};
use crate::ui::app::App;
use crate::ui::state::Pane;
use crate::ui::widgets::{
    self, avatar, button, hbox, settings_divider, settings_row, settings_section, text, vbox,
    LabelStyle,
};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    pub(super) fn account_pane(&self, column: &gtk::Box) {
        let (person, workspace, signed_in, signing_out) = self.with_state(|state| {
            (
                state.account().person.unwrap_or_default(),
                state.workspace_name(),
                state.connected(),
                state.signing_out,
            )
        });
        let email = person.email.clone().filter(|email| !email.is_empty());
        let given = person.name.clone().filter(|name| !name.is_empty());
        let name = given
            .clone()
            .or(email.clone())
            .unwrap_or_else(|| "Not signed in".into());
        let (section, group) = settings_section("", None);
        let profile = vbox(12, &[]);
        widgets::pad(&profile, 12, Some(16), None);
        let who = hbox(14, &[]);
        who.append(&avatar(&name, person.avatar_url.as_deref(), 36));
        let words = vbox(2, &[]);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        words.append(&text(&name, &["settings-row-title"]).wrapped());
        if let (Some(_), Some(email)) = (&given, &email) {
            words.append(&text(email, &["settings-row-detail"]).wrapped().copyable());
        }
        who.append(&words);
        let log_out = button("Log out…", &["destructive"], self.on(App::confirm_logout));
        log_out.set_sensitive(signed_in && !signing_out);
        log_out.set_valign(gtk::Align::Center);
        who.append(&log_out);
        profile.append(&who);
        profile.append(&text(ACCOUNT_LOG_OUT_NOTE, &["settings-row-detail"]).wrapped());
        group.append(&profile);
        column.append(&section);
        let (plan, usage) = self.with_state(|state| {
            let workspace = state.workspace();
            (workspace.plan, workspace.usage)
        });
        let (section, group) = settings_section(ACCOUNT_WORKSPACE_SECTION, None);
        let plan_name = plan.as_ref().map(|plan| {
            let name = text(&plan_title(plan), &["secondary"]);
            name.set_valign(gtk::Align::Center);
            widgets::name(&name, "workspace-plan-title");
            name
        });
        group.append(
            &settings_row(
                &workspace,
                ACCOUNT_WORKSPACE_NOTE,
                "network-workgroup-symbolic",
                plan_name.as_ref().map(|name| name.upcast_ref()),
                &[],
            )
            .0,
        );
        settings_divider(&group, 0);
        group.append(&self.account_health_row());
        column.append(&section);
        if let Some(plan) = plan {
            self.settings_more(column, Pane::Account, |more| {
                let (section, group) = settings_section("Plan", None);
                let manage = button(PLAN_MANAGE_ACTION, &["primary"], self.on(App::open_plan));
                manage.set_tooltip_text(Some("Open your plan in Agent Relay"));
                manage.set_valign(gtk::Align::Center);
                let (row, _) = settings_row(
                    &plan_title(&plan),
                    &plan_summary(&plan, usage.as_ref()),
                    "emblem-ok-symbolic",
                    Some(manage.upcast_ref()),
                    &[],
                );
                widgets::name(&row, "workspace-plan");
                group.append(&row);
                more.append(&section);
            });
        }
    }

    /// Manage plan / Upgrade plan: the plan's own link, else Cloud Billing.
    pub fn open_plan(&self) {
        let url = self.with_state(|state| {
            let site = state.account().site_url;
            plan_manage_url(state.workspace().plan.as_ref(), site.as_deref())
        });
        if let Some(url) = url {
            self.open_url(&url);
        }
    }
}
