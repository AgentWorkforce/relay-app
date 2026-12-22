//! What Skip knows about the work in a period, from the session index the
//! history collector already keeps (`history.db`'s catalog): every
//! session's title, project, branch, first and last activity, first prompt
//! and last assistant text are indexed in the background as transcripts
//! change, so gathering them for a question is one bounded, newest-first
//! read of that index — no transcript is parsed when the person asks.
//!
//! Hidden sessions, sessions reset away and delegated children are left
//! out. The text is capped per session and in total; every session that
//! matches is at least one line, until the total cap, and the rest are
//! counted.

use crate::contract::skip_panel::{
    SkipEvidence, SkipEvidenceParams, SkipEvidenceReference, SkipEvidenceTask,
};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

/// The most text sent as evidence; `PAGE_CHARS` admits it whole.
pub const TEXT_CHARS: usize = 20_000;
/// Sessions sent with their outcome; the rest get one line each.
pub const DETAILED: usize = 30;
/// Of the total, what detailed sessions may use.
pub const DETAILED_CHARS: usize = 14_000;
/// One session's outcome excerpt.
pub const OUTCOME_CHARS: usize = 480;
/// One session's first prompt.
pub const ASKED_CHARS: usize = 160;
/// A title.
pub const TITLE_CHARS: usize = 100;
/// Catalog rows read at most for one question.
pub const SCAN: usize = 2_000;
/// Tasks listed, and each one's summary.
pub const TASKS: usize = 12;
pub const TASK_CHARS: usize = 300;
/// One session in the fallback answer.
const FALLBACK_OUTCOME_CHARS: usize = 220;
const FALLBACK_SESSIONS: usize = 15;

/// One session as the index has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Digest {
    /// `source:session_id`.
    pub key: String,
    pub source: String,
    pub title: String,
    pub project: Option<String>,
    pub branch: Option<String>,
    pub first_ms: Option<i64>,
    pub last_ms: Option<i64>,
    pub asked: Option<String>,
    pub outcome: Option<String>,
    /// Running on this computer now.
    pub running: bool,
}

fn failed() -> RpcError {
    RpcError::new(
        ErrorKind::Refused,
        "Agent Relay could not read the session index.",
    )
}

/// The sessions active from `since_ms` to `until_ms` in the index at
/// `path`, newest first, at most `SCAN`; reset-away sessions (the reset
/// baseline under `home`) and delegated children are left out.
pub fn read_index(
    path: &Path,
    home: &Path,
    since_ms: i64,
    until_ms: Option<i64>,
) -> Result<Vec<Digest>, RpcError> {
    let mut options = ai_hist::StoreOptions::default();
    options.db_path = Some(path.to_owned());
    options.read_only = true;
    let store = ai_hist::SessionStore::open(options).map_err(|_| failed())?;
    let baseline = home.join(".agentworkforce/session-reset-baseline.json");
    let ignored: HashSet<crate::history::delivery::SessionIdentity> = if baseline.exists() {
        serde_json::from_slice(&std::fs::read(baseline).map_err(|_| failed())?)
            .map_err(|_| failed())?
    } else {
        HashSet::new()
    };
    let mut query = ai_hist::CatalogQuery::default();
    query.scope = ai_hist::SessionScope::All;
    query.exclude_delegated = true;
    query.before_ms = until_ms.map(|until| until.saturating_add(1));
    query.page_size = 200;
    let mut digests = Vec::new();
    // The catalog is ordered by last activity, newest first: the period
    // ends at the first older row.
    for row in store.sessions(query).take(SCAN) {
        let row = row.map_err(|_| failed())?;
        if row.last_activity_ms.is_none_or(|last| last < since_ms) {
            break;
        }
        let identity = crate::history::delivery::SessionIdentity {
            source: row.source.as_str().into(),
            session_id: row.session_id.clone(),
        };
        if ignored.contains(&identity) {
            continue;
        }
        digests.push(digest_of(&row));
    }
    Ok(digests)
}

fn digest_of(row: &ai_hist::CatalogSession) -> Digest {
    let text = |value: &Option<String>| {
        value
            .as_deref()
            .map(agent_relay_node::relay::conductor::without_preamble)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let project = row
        .project_key
        .as_deref()
        .or(row.cwd.as_deref())
        .and_then(|key| key.trim_end_matches('/').rsplit('/').next())
        .filter(|name| !name.is_empty())
        .map(str::to_owned);
    Digest {
        key: format!("{}:{}", row.source.as_str(), row.session_id),
        source: row.source.as_str().into(),
        title: crate::history::session_query::catalog_title(row),
        project,
        branch: row.git_branch.clone().filter(|b| !b.trim().is_empty()),
        first_ms: row.first_activity_ms,
        last_ms: row.last_activity_ms,
        asked: text(&row.first_prompt),
        outcome: text(&row.last_assistant_text),
        running: false,
    }
}

/// Skip's evidence for `params` from `digests` (newest first), with the
/// sessions in `running` marked so. `started` is when gathering began.
pub fn evidence(
    params: &SkipEvidenceParams,
    digests: Vec<Digest>,
    running: &HashSet<String>,
    started: Instant,
) -> SkipEvidence {
    let hidden: HashSet<&str> = params.hidden.iter().map(String::as_str).collect();
    let digests = select(params, digests, running, &hidden);
    let mut handles = Handles::new(&params.handles, &hidden);
    let matched = digests.len();
    let mut out = Text::new(preamble(params));
    let (detailed, listed) = if digests.is_empty() {
        out.lines.push(String::new());
        out.lines.push(format!(
            "No sessions the person can see were active in {}.",
            params.period
        ));
        (0, 0)
    } else {
        let counts = sessions(&mut out, &digests, &mut handles, matched);
        out.section(
            "Possible overlaps (several sessions in the period on the same project and branch):",
            overlaps(&digests, &handles),
            TEXT_CHARS - 600,
        );
        counts
    };
    out.section(
        "Relay tasks the app shows:",
        tasks(&params.tasks, &handles),
        TEXT_CHARS,
    );
    let fallback = fallback(params, &digests, &handles);
    let text = clip_lines(out.lines.join("\n"), TEXT_CHARS);
    SkipEvidence {
        text,
        references: handles.used(),
        matched: matched as u32,
        detailed: detailed as u32,
        listed: listed as u32,
        fallback,
        build_ms: started.elapsed().as_millis() as u64,
    }
}

/// The digests the question may read: none hidden, only the chosen ones
/// when the question is narrowed, marked running and titled as the app
/// shows them.
fn select(
    params: &SkipEvidenceParams,
    mut digests: Vec<Digest>,
    running: &HashSet<String>,
    hidden: &HashSet<&str>,
) -> Vec<Digest> {
    let only: Option<HashSet<&str>> = params
        .keys
        .as_ref()
        .map(|keys| keys.iter().map(String::as_str).collect());
    digests.retain(|d| {
        !hidden.contains(d.key.as_str())
            && only
                .as_ref()
                .is_none_or(|only| only.contains(d.key.as_str()))
    });
    let titles: HashMap<&str, &str> = params
        .titles
        .iter()
        .map(|r| (r.key.as_str(), r.title.as_str()))
        .collect();
    for digest in &mut digests {
        digest.running = running.contains(&digest.key);
        if let Some(title) = titles
            .get(digest.key.as_str())
            .filter(|t| !t.trim().is_empty())
        {
            digest.title = (*title).to_owned();
        }
        digest.title = clip(&digest.title, TITLE_CHARS);
    }
    digests
}

/// What the index is and how to cite and answer from it.
fn preamble(params: &SkipEvidenceParams) -> Vec<String> {
    vec![
        format!(
            "Agent Relay's session index for {} ({}{}). This is every session the person can see in the app that was active in that period, not only what a page shows.",
            params.period,
            format_args!("since {}", local_time(params.since_ms, true)),
            params
                .until_ms
                .map(|until| format!(", until {}", local_time(until, true)))
                .unwrap_or_else(|| ", until now".into())
        ),
        "Each session has a handle such as [S1]. Cite sessions only by their handle in square brackets, exactly as written here, so the app can link them. Never invent a handle.".into(),
        "Answer what got done from the Outcome lines, newest first. Lead with the answer; don't open with a disclaimer about what you can see. When a session has no outcome recorded, say so for that session.".into(),
    ]
}

/// The evidence's lines and the characters they use, counting a newline
/// after each.
struct Text {
    lines: Vec<String>,
    used: usize,
}

impl Text {
    fn new(lines: Vec<String>) -> Self {
        let used = lines.iter().map(|l| l.chars().count() + 1).sum();
        Self { lines, used }
    }

    /// Adds `line` when the text stays within `limit`.
    fn fits(&mut self, line: String, limit: usize) -> bool {
        let size = line.chars().count() + 1;
        if self.used + size > limit {
            return false;
        }
        self.used += size;
        self.lines.push(line);
        true
    }

    /// A headed list, each item only while the text stays within `limit`.
    fn section(&mut self, heading: &str, items: Vec<String>, limit: usize) {
        if items.is_empty() {
            return;
        }
        self.lines.push(String::new());
        self.lines.push(heading.into());
        for item in items {
            if !self.fits(item, limit) {
                break;
            }
        }
    }
}

/// The sessions, newest first: the first ones in detail, then one line
/// each, then a count of the ones left out. Returns how many were detailed
/// and listed.
fn sessions(
    out: &mut Text,
    digests: &[Digest],
    handles: &mut Handles,
    matched: usize,
) -> (usize, usize) {
    out.lines.push(String::new());
    out.lines.push(format!("Sessions, newest first ({matched} active):"));
    let (mut detailed, mut listed, mut rest, mut detail_chars) = (0, 0, 0, 0);
    for digest in digests {
        let handle = handles.of(&digest.key, &digest.title);
        if detailed < DETAILED && detail_chars < DETAILED_CHARS {
            let block = detail(&handle, digest);
            let size = block.chars().count() + 1;
            if out.fits(block, TEXT_CHARS - 2_000) {
                detail_chars += size;
                detailed += 1;
                continue;
            }
        }
        if listed == 0 && detailed > 0 {
            out.lines.push("Also active (one line each):".into());
        }
        if out.fits(line(&handle, digest), TEXT_CHARS - 1_200) {
            listed += 1;
        } else {
            handles.forget(&digest.key);
            rest += 1;
        }
    }
    if rest > 0 {
        out.lines.push(format!("…and {rest} more sessions not shown."));
    }
    (detailed, listed)
}

fn detail(handle: &str, digest: &Digest) -> String {
    let mut lines = vec![format!("[{handle}] {} ({})", digest.title, facts(digest))];
    if let Some(asked) = &digest.asked {
        lines.push(format!("  Asked: {}", clip(asked, ASKED_CHARS)));
    }
    lines.push(match &digest.outcome {
        Some(outcome) => format!("  Outcome: {}", clip(outcome, OUTCOME_CHARS)),
        None => "  Outcome: none recorded yet.".into(),
    });
    lines.join("\n")
}

fn line(handle: &str, digest: &Digest) -> String {
    format!("[{handle}] {} ({})", clip(&digest.title, 80), facts(digest))
}

fn facts(digest: &Digest) -> String {
    let mut facts = vec![digest.source.clone()];
    if let Some(project) = &digest.project {
        facts.push(match &digest.branch {
            Some(branch) => format!("project {project}, branch {branch}"),
            None => format!("project {project}"),
        });
    }
    match (digest.first_ms, digest.last_ms) {
        (Some(first), Some(last)) => facts.push(format!(
            "active {}–{}",
            local_time(first, true),
            local_time(last, false)
        )),
        (_, Some(last)) => facts.push(format!("last active {}", local_time(last, true))),
        _ => {}
    }
    facts.push(
        if digest.running {
            "running now"
        } else {
            "not running"
        }
        .into(),
    );
    facts.join(", ")
}

/// Sessions sharing a project and branch, for "what overlaps".
fn overlaps(digests: &[Digest], handles: &Handles) -> Vec<String> {
    let mut groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for digest in digests {
        let (Some(project), Some(handle)) = (&digest.project, handles.get(&digest.key)) else {
            continue;
        };
        let branch = digest.branch.clone().unwrap_or_default();
        groups
            .entry((project.clone(), branch))
            .or_default()
            .push(format!("[{handle}]"));
    }
    groups
        .into_iter()
        .filter(|(_, members)| members.len() > 1)
        .map(|((project, branch), members)| {
            let at = if branch.is_empty() {
                project
            } else {
                format!("{project} @ {branch}")
            };
            format!("- {at}: {}", members.join(", "))
        })
        .collect()
}

fn tasks(tasks: &[SkipEvidenceTask], handles: &Handles) -> Vec<String> {
    tasks
        .iter()
        .take(TASKS)
        .map(|task| {
            let mut line = format!("- {}", clip(&task.title, TITLE_CHARS));
            if let Some(state) = task.state.as_deref().filter(|s| !s.is_empty()) {
                line.push_str(&format!(" ({state})"));
            }
            if !task.summary.trim().is_empty() {
                line.push_str(&format!(": {}", clip(&task.summary, TASK_CHARS)));
            }
            let members: Vec<String> = task
                .keys
                .iter()
                .filter_map(|key| handles.get(key))
                .map(|handle| format!("[{handle}]"))
                .collect();
            if !members.is_empty() {
                line.push_str(&format!(" Sessions: {}", members.join(", ")));
            }
            line
        })
        .collect()
}

/// The plain answer, straight from the index.
fn fallback(params: &SkipEvidenceParams, digests: &[Digest], handles: &Handles) -> String {
    if digests.is_empty() {
        return format!(
            "No sessions you can see were active in {}.",
            params.period.to_lowercase()
        );
    }
    let mut lines = vec![format!(
        "**{}: {} {} active**",
        params.period,
        digests.len(),
        if digests.len() == 1 {
            "session"
        } else {
            "sessions"
        }
    )];
    for digest in digests.iter().take(FALLBACK_SESSIONS) {
        let Some(handle) = handles.get(&digest.key) else {
            continue;
        };
        let state = if digest.running {
            "running"
        } else {
            "not running"
        };
        let outcome = digest
            .outcome
            .as_deref()
            .map(|o| clip(o, FALLBACK_OUTCOME_CHARS))
            .unwrap_or_else(|| "No outcome recorded yet.".into());
        lines.push(format!("- [{handle}] ({state}): {outcome}"));
    }
    if digests.len() > FALLBACK_SESSIONS {
        lines.push(format!(
            "- …and {} more.",
            digests.len() - FALLBACK_SESSIONS
        ));
    }
    lines.join("\n")
}

/// Handles in one conversation: a session keeps its handle; new ones count
/// on from the highest given.
struct Handles {
    by_key: HashMap<String, SkipEvidenceReference>,
    order: Vec<String>,
    next: u32,
}

impl Handles {
    fn new(earlier: &[SkipEvidenceReference], hidden: &HashSet<&str>) -> Self {
        let mut by_key = HashMap::new();
        let mut next = 1;
        for reference in earlier {
            let Some(number) = reference
                .handle
                .strip_prefix('S')
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            next = next.max(number + 1);
            if !hidden.contains(reference.key.as_str()) {
                by_key.insert(reference.key.clone(), reference.clone());
            }
        }
        Self {
            by_key,
            order: Vec::new(),
            next,
        }
    }

    fn of(&mut self, key: &str, title: &str) -> String {
        if !self.order.iter().any(|k| k == key) {
            self.order.push(key.to_owned());
        }
        if let Some(reference) = self.by_key.get_mut(key) {
            reference.title = title.to_owned();
            return reference.handle.clone();
        }
        let handle = format!("S{}", self.next);
        self.next += 1;
        self.by_key.insert(
            key.to_owned(),
            SkipEvidenceReference {
                handle: handle.clone(),
                key: key.to_owned(),
                title: title.to_owned(),
            },
        );
        handle
    }

    /// `key` was counted, not shown: no handle stands for it.
    fn forget(&mut self, key: &str) {
        self.order.retain(|k| k != key);
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.order
            .iter()
            .any(|k| k == key)
            .then(|| self.by_key.get(key).map(|r| r.handle.as_str()))
            .flatten()
    }

    fn used(&self) -> Vec<SkipEvidenceReference> {
        self.order
            .iter()
            .filter_map(|key| self.by_key.get(key).cloned())
            .collect()
    }
}

fn local_time(ms: i64, with_day: bool) -> String {
    use chrono::{Local, TimeZone};
    match Local.timestamp_millis_opt(ms).single() {
        Some(time) if with_day => time.format("%a %b %-d %H:%M").to_string(),
        Some(time) => time.format("%H:%M").to_string(),
        None => "unknown".into(),
    }
}

fn clip(text: &str, chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= chars {
        flat
    } else {
        let mut cut: String = flat.chars().take(chars.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

fn clip_lines(text: String, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text;
    }
    text.chars().take(chars).collect()
}

#[cfg(test)]
#[path = "evidence/tests.rs"]
mod tests;
