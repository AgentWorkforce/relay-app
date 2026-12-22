//! Joins the session query's pages. The core answers one bounded page at a
//! time; the app keeps the first page fresh and adds older ones below it as
//! the person scrolls to the end of the agent chats. The Mac's
//! `SessionQueryPages` is the reference.
use super::session_key;
use agent_relay_desktop_core::contract::account::UploadSession;
use agent_relay_node::relay::contract::agents::LocalSession;
use std::collections::BTreeSet;

/// The rows of every query page kept.
#[derive(Clone, Debug, Default)]
pub struct SessionQueryPages {
    pub sessions: Vec<UploadSession>,
    pub local_sessions: Vec<LocalSession>,
    pub archived_keys: Option<BTreeSet<String>>,
}

/// `first` followed by what `rest` has that `first` does not, by `key`.
fn joined<Row>(first: Vec<Row>, rest: Vec<Row>, key: impl Fn(&Row) -> String) -> Vec<Row> {
    let mut seen = BTreeSet::new();
    first
        .into_iter()
        .chain(rest)
        .filter(|row| seen.insert(key(row)))
        .collect()
}

fn local_key(session: &LocalSession) -> String {
    session.target.key()
}

impl SessionQueryPages {
    /// Every key kept, as the selection knows the rows.
    pub fn keys(&self) -> BTreeSet<String> {
        self.sessions
            .iter()
            .map(session_key)
            .chain(
                self.local_sessions
                    .iter()
                    .map(|s| s.upload_key().unwrap_or_else(|| s.target.key())),
            )
            .collect()
    }

    /// The first page read again above the older pages already kept: its
    /// rows replace their earlier copies, and every other kept row stays.
    pub fn refreshed(self, first: SessionQueryPages) -> SessionQueryPages {
        let read = first.keys();
        let archived_keys = match first.archived_keys {
            Some(archived) => Some(
                self.archived_keys
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|key| !read.contains(key))
                    .chain(archived)
                    .collect(),
            ),
            None => self.archived_keys,
        };
        SessionQueryPages {
            sessions: joined(first.sessions, self.sessions, session_key),
            local_sessions: joined(first.local_sessions, self.local_sessions, local_key),
            archived_keys,
        }
    }

    /// An older page added below what is kept. A row already kept wins: the
    /// first page is read again after every change, an older page once.
    pub fn extended(self, older: SessionQueryPages) -> SessionQueryPages {
        let archived_keys = match older.archived_keys {
            Some(archived) => Some(
                self.archived_keys
                    .unwrap_or_default()
                    .into_iter()
                    .chain(archived)
                    .collect(),
            ),
            None => self.archived_keys,
        };
        SessionQueryPages {
            sessions: joined(self.sessions, older.sessions, session_key),
            local_sessions: joined(self.local_sessions, older.local_sessions, local_key),
            archived_keys,
        }
    }
}

#[cfg(test)]
mod tests {
    //! The Mac's `SessionQueryPagesTests` pin the same joins.
    use super::*;
    use serde_json::json;

    fn upload(id: &str, title: &str) -> UploadSession {
        serde_json::from_value(json!({"source": "codex", "session_id": id,
            "title": title, "included": false, "is_agent": false, "status": "not_shared"}))
        .unwrap()
    }

    fn local(id: &str, title: &str) -> LocalSession {
        serde_json::from_value(json!({"target": {"kind": "codex", "id": id},
            "title": title, "live": true, "registration": null, "suggested_name": "session"}))
        .unwrap()
    }

    fn pages(
        uploads: &[(&str, &str)],
        locals: &[(&str, &str)],
        archived: &[&str],
    ) -> SessionQueryPages {
        SessionQueryPages {
            sessions: uploads
                .iter()
                .map(|(id, title)| upload(id, title))
                .collect(),
            local_sessions: locals.iter().map(|(id, title)| local(id, title)).collect(),
            archived_keys: Some(archived.iter().map(|key| key.to_string()).collect()),
        }
    }

    fn titles(pages: &SessionQueryPages) -> Vec<&str> {
        pages.sessions.iter().map(|s| s.title.as_str()).collect()
    }

    #[test]
    fn an_older_page_goes_below_the_pages_kept() {
        let kept = pages(
            &[("a", "Newest"), ("b", "Recent")],
            &[("a", "Newest")],
            &["codex:a"],
        );
        let all = kept.extended(pages(
            &[("b", "Recent, earlier"), ("c", "Old")],
            &[("c", "Old")],
            &["codex:c"],
        ));
        assert_eq!(titles(&all), ["Newest", "Recent", "Old"]);
        assert_eq!(all.local_sessions.len(), 2);
        assert_eq!(
            all.archived_keys.unwrap().into_iter().collect::<Vec<_>>(),
            ["codex:a", "codex:c"]
        );
    }

    #[test]
    fn the_first_page_read_again_keeps_the_older_pages() {
        let kept = pages(
            &[("a", "Newest"), ("b", "Recent"), ("c", "Old")],
            &[("c", "Old")],
            &["codex:a", "codex:c"],
        );
        // A new chat pushed "Recent" off the first page; "Newest" is no
        // longer archived and "Old" still is.
        let all = kept.refreshed(pages(
            &[("n", "Brand new"), ("a", "Newest, renamed")],
            &[],
            &[],
        ));
        assert_eq!(
            titles(&all),
            ["Brand new", "Newest, renamed", "Recent", "Old"]
        );
        assert_eq!(all.local_sessions.len(), 1);
        assert_eq!(
            all.archived_keys.unwrap().into_iter().collect::<Vec<_>>(),
            ["codex:c"]
        );
    }

    #[test]
    fn a_page_without_archive_keys_keeps_those_known() {
        let kept = pages(&[("a", "Newest")], &[], &["codex:a"]);
        let mut older = pages(&[("c", "Old")], &[], &[]);
        older.archived_keys = None;
        assert_eq!(kept.extended(older).archived_keys.unwrap().len(), 1);
    }
}
