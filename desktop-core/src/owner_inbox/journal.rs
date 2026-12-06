//! Which items a system notification was requested for, kept in this
//! build's data folder so that a retried request or a restart of the core
//! does not raise it again.
//!
//! A record is the site, workspace, person and request id, and when it was
//! made: no question, action, note or name. A record is written before the
//! notification is requested, so a crash between the two loses that one
//! notification rather than repeating it. A record is forgotten once a
//! complete listing no longer has the item, and after [`RETENTION`].

use super::*;

/// The journal's file, in this build's data folder.
pub const FILE: &str = "owner-inbox-notified.json";
const VERSION: u32 = 1;
/// A record is kept at most this long.
pub const RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The most records kept; the oldest go first.
pub const MAX_RECORDS: usize = 4096;
/// A file larger than this is not read.
const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// Whose inbox a record belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Scope {
    pub site: String,
    pub workspace: String,
    pub person: String,
}

impl Scope {
    pub fn of(principal: &Principal) -> Self {
        Scope {
            site: principal.site.clone(),
            workspace: principal.workspace_id.clone(),
            person: principal.user_id.clone().unwrap_or_default(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    site: String,
    workspace: String,
    person: String,
    request_id: String,
    /// Seconds since the Unix epoch.
    at: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u32,
    records: Vec<Record>,
}

pub(super) struct Journal {
    path: PathBuf,
    records: HashMap<(Scope, String), u64>,
}

pub(super) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

impl Journal {
    /// The journal in `directory`; empty when there is none or it cannot be
    /// read.
    pub fn load(directory: &Path) -> Self {
        let path = directory.join(FILE);
        let records = std::fs::metadata(&path)
            .ok()
            .filter(|meta| meta.len() <= MAX_BYTES)
            .and_then(|_| std::fs::read(&path).ok())
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .filter(|saved| saved.version == VERSION)
            .map(|saved| {
                saved
                    .records
                    .into_iter()
                    .map(|r| {
                        let scope = Scope {
                            site: r.site,
                            workspace: r.workspace,
                            person: r.person,
                        };
                        ((scope, r.request_id), r.at)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut journal = Journal { path, records };
        journal.prune(unix_now());
        journal
    }

    pub fn contains(&self, scope: &Scope, request_id: &str) -> bool {
        self.records
            .contains_key(&(scope.clone(), request_id.to_string()))
    }

    /// Records `request_ids` and saves; on a failed save nothing is recorded.
    pub fn record(&mut self, scope: &Scope, request_ids: &[String], now: u64) -> Result<(), ()> {
        let before = self.records.clone();
        for id in request_ids {
            self.records.insert((scope.clone(), id.clone()), now);
        }
        self.prune(now);
        self.save().inspect_err(|_| self.records = before)
    }

    /// Removes `request_ids` again: their notification was not requested, or
    /// the site says they are settled.
    pub fn unrecord(&mut self, scope: &Scope, request_ids: &[String]) {
        for id in request_ids {
            self.records.remove(&(scope.clone(), id.clone()));
        }
        let _ = self.save();
    }

    /// Forgets `scope`'s records not in `pending`, and answers their ids.
    pub fn forget_except(&mut self, scope: &Scope, pending: &HashSet<&str>) -> Vec<String> {
        let gone: Vec<String> = self
            .records
            .keys()
            .filter(|(s, id)| s == scope && !pending.contains(id.as_str()))
            .map(|(_, id)| id.clone())
            .collect();
        if !gone.is_empty() {
            for id in &gone {
                self.records.remove(&(scope.clone(), id.clone()));
            }
            // A failed save only keeps them until a later one succeeds.
            let _ = self.save();
        }
        gone
    }

    fn prune(&mut self, now: u64) {
        let oldest = now.saturating_sub(RETENTION.as_secs());
        self.records.retain(|_, at| *at >= oldest);
        if self.records.len() > MAX_RECORDS {
            let mut ats: Vec<u64> = self.records.values().copied().collect();
            ats.sort_unstable_by(|a, b| b.cmp(a));
            if let Some(&cutoff) = ats.get(MAX_RECORDS - 1) {
                self.records.retain(|_, at| *at >= cutoff);
            }
        }
    }

    fn save(&self) -> Result<(), ()> {
        let mut records: Vec<Record> = self
            .records
            .iter()
            .map(|((scope, request_id), at)| Record {
                site: scope.site.clone(),
                workspace: scope.workspace.clone(),
                person: scope.person.clone(),
                request_id: request_id.clone(),
                at: *at,
            })
            .collect();
        records.sort_by(|a, b| {
            (&a.site, &a.workspace, &a.person, &a.request_id).cmp(&(
                &b.site,
                &b.workspace,
                &b.person,
                &b.request_id,
            ))
        });
        let bytes = serde_json::to_vec(&Saved {
            version: VERSION,
            records,
        })
        .map_err(|_| ())?;
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| ())?;
        }
        agent_relay_node::platform::fs::write_atomic(&self.path, &bytes).map_err(|_| {
            debug(format_args!("the notified journal could not be saved"));
        })
    }
}
