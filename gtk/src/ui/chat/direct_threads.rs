use super::*;
use agent_relay_node::relay::messaging::DirectMessage;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Default)]
pub(in crate::ui) struct DirectThreads {
    replies: HashMap<String, Vec<DirectMessage>>,
    panes: HashMap<String, gtk::Expander>,
    seen: Rc<RefCell<HashSet<String>>>,
}

fn split(
    messages: Vec<DirectMessage>,
) -> (Vec<DirectMessage>, HashMap<String, Vec<DirectMessage>>) {
    let known: HashSet<_> = messages
        .iter()
        .filter(|m| m.thread_id.as_ref().is_none_or(|id| id == &m.id))
        .map(|m| m.id.clone())
        .collect();
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    let mut replies: HashMap<String, Vec<DirectMessage>> = HashMap::new();
    for message in messages {
        if !seen.insert(message.id.clone()) {
            continue;
        }
        if let Some(parent) = message
            .thread_id
            .as_ref()
            .filter(|id| *id != &message.id && known.contains(*id))
        {
            replies.entry(parent.clone()).or_default().push(message);
        } else {
            roots.push(message);
        }
    }
    (roots, replies)
}

impl DirectThreads {
    pub(in crate::ui) fn update(&mut self, messages: Vec<DirectMessage>) -> Vec<DirectMessage> {
        let (roots, replies) = split(messages);
        for root in &roots {
            let Some(pane) = self.panes.get(&root.id) else {
                continue;
            };
            if self.replies.get(&root.id) != replies.get(&root.id) {
                populate(
                    pane,
                    replies.get(&root.id).map(Vec::as_slice).unwrap_or_default(),
                    self.seen.clone(),
                );
            }
        }
        self.replies = replies;
        roots
    }
    pub(in crate::ui) fn append(&mut self, id: &str, parent: &gtk::Box) {
        let pane = gtk::Expander::new(None);
        pane.set_visible(false);
        if let Some(replies) = self.replies.get(id) {
            populate(&pane, replies, self.seen.clone());
        }
        parent.append(&pane);
        self.panes.insert(id.to_owned(), pane);
    }
    pub(in crate::ui) fn clear_panes(&mut self) {
        self.panes.clear();
    }
}

fn populate(pane: &gtk::Expander, replies: &[DirectMessage], seen: Rc<RefCell<HashSet<String>>>) {
    pane.set_visible(!replies.is_empty());
    let content = vbox(6, &[]);
    for reply in replies {
        content.append(&crate::ui::messages::message_entry(reply));
    }
    let incoming: Vec<_> = replies
        .iter()
        .filter(|m| !m.mine)
        .map(|m| m.id.clone())
        .collect();
    let label = if replies.len() == 1 {
        "1 reply".to_owned()
    } else {
        format!("{} replies", replies.len())
    };
    if pane.is_expanded() {
        seen.borrow_mut().extend(incoming.iter().cloned());
    }
    let unread = incoming
        .iter()
        .filter(|id| !seen.borrow().contains(*id))
        .count();
    let title = if unread == 0 {
        label.clone()
    } else {
        format!("{label} · {unread} unread")
    };
    pane.set_label(Some(&title));
    let weak = pane.downgrade();
    content.connect_map(move |_| {
        seen.borrow_mut().extend(incoming.iter().cloned());
        if let Some(pane) = weak.upgrade() {
            pane.set_label(Some(&label));
        }
    });
    pane.set_child(Some(&content));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_replies_with_a_present_root_are_collapsed() {
        let message = |id: &str, parent: Option<&str>| DirectMessage {
            id: id.into(),
            sender: "agent".into(),
            sender_id: None,
            sender_address: None,
            text: "same".into(),
            created_at: None,
            thread_id: parent.map(str::to_owned),
            mine: false,
        };
        let (roots, replies) = split(vec![
            message("a", None),
            message("b", Some("a")),
            message("c", Some("missing")),
            message("b", Some("a")),
            message("d", Some("a")),
        ]);
        assert_eq!(
            roots.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert_eq!(replies["a"].len(), 2);
    }
}
