//! Linux owner-refusal notices: await OS delivery and keep their support link clickable.

use super::{CoreNotification, NoticeSubmitted};
use gtk::glib::variant::ToVariant;
use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const DEFAULT_ACTION: &str = "default";
const BUS_SERVICE: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

#[derive(Default)]
struct NoticeState {
    owner: Option<String>,
    generation: u64,
    receipt_ids: HashMap<String, u32>,
    links: HashMap<u32, String>,
}

impl NoticeState {
    fn owner_changed(&mut self, owner: Option<&str>) {
        if self.owner.as_deref() == owner {
            return;
        }
        self.owner = owner.map(str::to_owned);
        self.generation = self.generation.wrapping_add(1);
        self.receipt_ids.clear();
        self.links.clear();
    }

    fn accept_reply(&mut self, sender: &str, generation: u64) -> bool {
        if !sender.starts_with(':')
            || (self.generation != generation && self.owner.as_deref() != Some(sender))
        {
            return false;
        }
        match self.owner.as_deref() {
            Some(owner) => owner == sender,
            None => {
                self.owner_changed(Some(sender));
                true
            }
        }
    }

    fn notification_closed(&mut self, sender: &str, server_id: u32) {
        if self.owner.as_deref() != Some(sender) {
            return;
        }
        self.links.remove(&server_id);
        self.receipt_ids.retain(|_, id| *id != server_id);
    }
}

#[derive(Clone)]
pub(super) struct OwnerNotice {
    application: gtk::Application,
    state: Rc<RefCell<NoticeState>>,
    subscriptions: Rc<RefCell<Vec<gio::SignalSubscription>>>,
}

impl OwnerNotice {
    pub(super) fn new(application: &gtk::Application) -> Self {
        Self {
            application: application.clone(),
            state: Rc::default(),
            subscriptions: Rc::default(),
        }
    }

    pub(super) fn notify(
        &self,
        notification: CoreNotification,
        receipt: String,
    ) -> NoticeSubmitted {
        let owner = self.clone();
        Box::pin(async move { owner.submit(notification, receipt).await })
    }

    async fn submit(&self, notification: CoreNotification, receipt: String) -> bool {
        let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else {
            return false;
        };
        self.subscribe(&bus);
        let generation_before_lookup = self.state.borrow().generation;
        let observed_owner = name_owner(&bus).await;
        let (generation, replaces) = {
            let mut state = self.state.borrow_mut();
            if state.generation != generation_before_lookup
                && state.owner.as_deref() != observed_owner.as_deref()
            {
                return false;
            }
            state.owner_changed(observed_owner.as_deref());
            (
                state.generation,
                state.receipt_ids.get(&receipt).copied().unwrap_or(0),
            )
        };
        let destination = observed_owner.as_deref().unwrap_or(SERVICE);
        let Some((server_id, sender)) = send(&bus, destination, &notification, replaces).await
        else {
            return false;
        };
        let mut state = self.state.borrow_mut();
        if !state.accept_reply(&sender, generation) {
            return false;
        }
        state.receipt_ids.insert(receipt, server_id);
        match notification.link.filter(|link| !link.is_empty()) {
            Some(link) => {
                state.links.insert(server_id, link);
            }
            None => {
                state.links.remove(&server_id);
            }
        }
        true
    }

    fn subscribe(&self, bus: &gio::DBusConnection) {
        if !self.subscriptions.borrow().is_empty() {
            return;
        }
        let state = Rc::downgrade(&self.state);
        let owner_changed = bus.subscribe_to_signal(
            Some(BUS_SERVICE),
            Some(BUS_SERVICE),
            Some("NameOwnerChanged"),
            Some(BUS_PATH),
            Some(SERVICE),
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some(state) = state.upgrade() else { return };
                dispatch_owner_change(signal.parameters, &state);
            },
        );
        let state = Rc::downgrade(&self.state);
        let application = self.application.downgrade();
        let action = bus.subscribe_to_signal(
            Some(SERVICE),
            Some(SERVICE),
            Some("ActionInvoked"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some(state) = state.upgrade() else { return };
                dispatch_action(signal.sender_name, signal.parameters, &state, |link| {
                    if let Some(application) = application.upgrade() {
                        application.activate_action("open-link", Some(&link.to_variant()));
                    }
                });
            },
        );
        let state = Rc::downgrade(&self.state);
        let closed = bus.subscribe_to_signal(
            Some(SERVICE),
            Some(SERVICE),
            Some("NotificationClosed"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some(state) = state.upgrade() else { return };
                dispatch_closed(signal.sender_name, signal.parameters, &state);
            },
        );
        *self.subscriptions.borrow_mut() = vec![owner_changed, action, closed];
    }
}

fn dispatch_owner_change(parameters: &glib::Variant, state: &RefCell<NoticeState>) {
    let Some((name, _, owner)) = parameters.get::<(String, String, String)>() else {
        return;
    };
    if name == SERVICE {
        state
            .borrow_mut()
            .owner_changed((!owner.is_empty()).then_some(&owner));
    }
}

fn dispatch_closed(sender: &str, parameters: &glib::Variant, state: &RefCell<NoticeState>) {
    if let Some((server_id, _)) = parameters.get::<(u32, u32)>() {
        state.borrow_mut().notification_closed(sender, server_id);
    }
}

fn dispatch_action(
    sender: &str,
    parameters: &glib::Variant,
    state: &RefCell<NoticeState>,
    open: impl FnOnce(&str),
) {
    let Some((server_id, action)) = parameters.get::<(u32, String)>() else {
        return;
    };
    if action == DEFAULT_ACTION {
        let link = {
            let state = state.borrow();
            (state.owner.as_deref() == Some(sender))
                .then(|| state.links.get(&server_id).cloned())
                .flatten()
        };
        if let Some(link) = link {
            open(&link);
        }
    }
}

async fn send(
    bus: &gio::DBusConnection,
    destination: &str,
    notification: &CoreNotification,
    replaces: u32,
) -> Option<(u32, String)> {
    let title = if notification.title.is_empty() {
        crate::build_profile::PRODUCT_NAME
    } else {
        &notification.title
    };
    let actions = notification
        .link
        .as_deref()
        .filter(|link| !link.is_empty())
        .map_or_else(Vec::new, |_| {
            vec![DEFAULT_ACTION.to_string(), "Open support".to_string()]
        });
    let parameters = (
        crate::build_profile::PRODUCT_NAME,
        replaces,
        "",
        title,
        notification.body.as_str(),
        actions,
        HashMap::<String, glib::Variant>::new(),
        -1i32,
    )
        .to_variant();
    let request =
        gio::DBusMessage::new_method_call(Some(destination), PATH, Some(SERVICE), "Notify");
    request.set_body(&parameters);
    let reply = bus
        .send_message_with_reply_future(&request, gio::DBusSendMessageFlags::NONE, 5_000)
        .await
        .ok()?;
    let sender = reply.sender()?.to_string();
    if destination.starts_with(':') && sender != destination {
        return None;
    }
    let (id,) = reply.body()?.get::<(u32,)>()?;
    Some((id, sender))
}

async fn name_owner(bus: &gio::DBusConnection) -> Option<String> {
    bus.call_future(
        Some(BUS_SERVICE),
        BUS_PATH,
        BUS_SERVICE,
        "GetNameOwner",
        Some(&(SERVICE,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        5_000,
    )
    .await
    .ok()?
    .get::<(String,)>()
    .map(|(owner,)| owner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_action_opens_only_its_own_support_link() {
        let mut initial = NoticeState::default();
        initial.owner_changed(Some(":1.42"));
        initial
            .links
            .insert(7, "https://agentrelay.com/support".to_string());
        let state = RefCell::new(initial);
        let mut opened = Vec::new();
        for (id, action) in [(7u32, "default"), (7, "other"), (8, "default")] {
            dispatch_action(
                ":1.42",
                &(id, action.to_string()).to_variant(),
                &state,
                |link| opened.push(link.to_string()),
            );
        }
        assert_eq!(opened, ["https://agentrelay.com/support"]);
    }

    #[test]
    fn service_restart_invalidates_ids_and_stale_close_cannot_remove_new_notice() {
        let state = RefCell::new(NoticeState::default());
        dispatch_owner_change(&(SERVICE, "", ":1.42").to_variant(), &state);
        state.borrow_mut().receipt_ids.insert("old".into(), 7);
        state
            .borrow_mut()
            .links
            .insert(7, "https://old.example".into());
        let old_generation = state.borrow().generation;

        dispatch_owner_change(&(SERVICE, ":1.42", ":1.43").to_variant(), &state);
        assert!(state.borrow().receipt_ids.is_empty());
        assert!(state.borrow().links.is_empty());
        assert!(!state.borrow_mut().accept_reply(":1.42", old_generation));

        let mut opened = Vec::new();
        dispatch_action(":1.43", &(7u32, "default").to_variant(), &state, |link| {
            opened.push(link.to_string());
        });
        assert!(
            opened.is_empty(),
            "an unrelated ID from the new service stays closed"
        );

        state.borrow_mut().receipt_ids.insert("new".into(), 7);
        state
            .borrow_mut()
            .links
            .insert(7, "https://new.example".into());
        dispatch_closed(":1.42", &(7u32, 1u32).to_variant(), &state);
        dispatch_action(":1.42", &(7u32, "default").to_variant(), &state, |link| {
            opened.push(link.to_string());
        });
        assert!(
            opened.is_empty(),
            "the old service cannot act on the new ID"
        );
        dispatch_action(":1.43", &(7u32, "default").to_variant(), &state, |link| {
            opened.push(link.to_string());
        });
        assert_eq!(opened, ["https://new.example"]);
        dispatch_closed(":1.43", &(7u32, 1u32).to_variant(), &state);
        assert!(state.borrow().receipt_ids.is_empty());
        assert!(state.borrow().links.is_empty());
    }
}
