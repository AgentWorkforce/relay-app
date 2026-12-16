use super::*;
use agent_relay_desktop_core::{contract::method::SessionTags, session_tags::SessionTagsParams};

pub(super) struct Tags {
    root: gtk::Box,
    selected: RefCell<Option<(String, String)>>,
    ticket: Cell<u64>,
}

impl Tags {
    pub(super) fn build(parent: &gtk::Box) -> Self {
        let root = vbox(4, &[]);
        parent.append(&root);
        Self {
            root,
            selected: RefCell::default(),
            ticket: Cell::new(0),
        }
    }
}

impl App {
    pub(super) fn sync_tags(&self) {
        let Some(shell) = self.shell() else { return };
        let page = &shell.pages.sessions.transcript;
        let tags = &page.tags;
        let key = page
            .selected
            .borrow()
            .as_ref()
            .map(|r| (r.source().to_owned(), r.session_id()));
        if *tags.selected.borrow() == key {
            return;
        }
        *tags.selected.borrow_mut() = key.clone();
        clear(&tags.root);
        tags.ticket.set(tags.ticket.get() + 1);
        if key.is_some() {
            self.update_tags(None);
        }
    }

    fn update_tags(&self, values: Option<Vec<String>>) {
        let Some(shell) = self.shell() else { return };
        let tags = &shell.pages.sessions.transcript.tags;
        let Some((source, session_id)) = tags.selected.borrow().clone() else {
            return;
        };
        let ticket = tags.ticket.get() + 1;
        tags.ticket.set(ticket);
        tags.root.set_sensitive(false);
        let previous = values.clone();
        self.call::<SessionTags>(
            SessionTagsParams {
                source,
                session_id,
                tags: values,
            },
            move |app, result| {
                let Some(shell) = app.shell() else { return };
                let tags = &shell.pages.sessions.transcript.tags;
                if ticket != tags.ticket.get() {
                    return;
                }
                let root = &tags.root;
                root.set_sensitive(true);
                clear(root);
                root.append(&text("Local tags", &[]));
                let values = match result {
                    Ok(answer) => answer.tags,
                    Err(_) => {
                        let Some(previous) = previous else {
                            root.append(&sidebar_note("Couldn’t load tags."));
                            let weak = app.downgrade();
                            root.append(&widgets::button("Retry", &[], move || {
                                if let Some(app) = weak.upgrade() {
                                    app.update_tags(None)
                                }
                            }));
                            return;
                        };
                        root.append(&sidebar_note(
                            "Couldn’t save tags. Use up to 32 tags of 64 characters each.",
                        ));
                        previous
                    }
                };
                let entry = gtk::Entry::new();
                entry.set_placeholder_text(Some("Comma-separated tags"));
                widgets::name(&entry, "Local tags");
                entry.set_text(&values.join(", "));
                root.append(&entry);
                let actions = hbox(6, &[]);
                let weak = app.downgrade();
                let save = move |entry: &gtk::Entry| {
                    if let Some(app) = weak.upgrade() {
                        app.update_tags(Some(entry.text().split(',').map(str::to_owned).collect()))
                    }
                };
                entry.connect_activate(save.clone());
                actions.append(&widgets::button("Save tags", &[], move || save(&entry)));
                let weak = app.downgrade();
                actions.append(&widgets::button("Clear tags", &[], move || {
                    if let Some(app) = weak.upgrade() {
                        app.update_tags(Some(vec![]))
                    }
                }));
                root.append(&actions);
            },
        );
    }
}
