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

#[derive(Clone)]
pub(super) struct OwnerNotice {
    application: gtk::Application,
    receipt_ids: Rc<RefCell<HashMap<String, u32>>>,
    links: Rc<RefCell<HashMap<u32, String>>>,
    subscription: Rc<RefCell<Option<gio::SignalSubscription>>>,
}

impl OwnerNotice {
    pub(super) fn new(application: &gtk::Application) -> Self {
        Self {
            application: application.clone(),
            receipt_ids: Rc::default(),
            links: Rc::default(),
            subscription: Rc::default(),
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
        let replaces = self
            .receipt_ids
            .borrow()
            .get(&receipt)
            .copied()
            .unwrap_or(0);
        let Some(server_id) = send(&bus, &notification, replaces).await else {
            return false;
        };
        self.receipt_ids.borrow_mut().insert(receipt, server_id);
        let mut links = self.links.borrow_mut();
        match notification.link.filter(|link| !link.is_empty()) {
            Some(link) => {
                links.insert(server_id, link);
            }
            None => {
                links.remove(&server_id);
            }
        }
        true
    }

    fn subscribe(&self, bus: &gio::DBusConnection) {
        if self.subscription.borrow().is_some() {
            return;
        }
        let links = Rc::downgrade(&self.links);
        let application = self.application.downgrade();
        let subscription = bus.subscribe_to_signal(
            Some(SERVICE),
            Some(SERVICE),
            Some("ActionInvoked"),
            Some(PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |signal| {
                let Some(links) = links.upgrade() else { return };
                dispatch_action(signal.parameters, &links, |link| {
                    if let Some(application) = application.upgrade() {
                        application.activate_action("open-link", Some(&link.to_variant()));
                    }
                });
            },
        );
        *self.subscription.borrow_mut() = Some(subscription);
    }
}

fn dispatch_action(
    parameters: &glib::Variant,
    links: &RefCell<HashMap<u32, String>>,
    open: impl FnOnce(&str),
) {
    let Some((server_id, action)) = parameters.get::<(u32, String)>() else {
        return;
    };
    if action == DEFAULT_ACTION {
        let link = links.borrow().get(&server_id).cloned();
        if let Some(link) = link {
            open(&link);
        }
    }
}

async fn send(
    bus: &gio::DBusConnection,
    notification: &CoreNotification,
    replaces: u32,
) -> Option<u32> {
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
    let reply = bus
        .call_future(
            Some(SERVICE),
            PATH,
            SERVICE,
            "Notify",
            Some(&parameters),
            None,
            gio::DBusCallFlags::NONE,
            5_000,
        )
        .await
        .ok()?;
    reply.get::<(u32,)>().map(|(id,)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_action_opens_only_its_own_support_link() {
        let links = RefCell::new(HashMap::from([(
            7u32,
            "https://agentrelay.com/support".to_string(),
        )]));
        let mut opened = Vec::new();
        for (id, action) in [(7u32, "default"), (7, "other"), (8, "default")] {
            dispatch_action(&(id, action.to_string()).to_variant(), &links, |link| {
                opened.push(link.to_string());
            });
        }
        assert_eq!(opened, ["https://agentrelay.com/support"]);
    }
}
