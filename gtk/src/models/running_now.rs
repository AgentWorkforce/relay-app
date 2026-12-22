//! The Orchestrator's "Running now" panel (spec Part B §3.3): one row per
//! work stream with a running session or one waiting on you, from Skip's
//! projects. RunningNow.swift on the Mac.
use super::{topic_date, WorkTopic};
use agent_relay_desktop_core::cloud_chat::SkipWorkState;
use agent_relay_desktop_core::contract::chat::ProjectSession;

pub const RUNNING_NOW_TITLE: &str = "Running now";

/// The panel's width (spec Part A §6.1): 288 to start, dragged between
/// 240 and 440.
pub const RUNNING_NOW_WIDTH: f64 = 288.0;
pub fn running_now_width(width: f64) -> f64 {
    if width.is_finite() {
        width.clamp(240.0, 440.0)
    } else {
        RUNNING_NOW_WIDTH
    }
}
pub const RUNNING_NOW_TASKS: &str = "Tasks";
pub const RUNNING_NOW_EMPTY: &str = "Nothing is running. When an agent starts, it shows up here.";
pub const RUNNING_NOW_HIDE: &str = "Hide running now";

/// `{n} wait on you`.
pub fn running_now_waiting(count: usize) -> String {
    format!("{count} wait on you")
}

/// `Open running now, {n} tasks running`.
pub fn running_now_open(streams: usize) -> String {
    format!(
        "Open running now, {streams} {} running",
        if streams == 1 { "task" } else { "tasks" }
    )
}

/// A folded panel's badge: the count, `99+` above 99.
pub fn running_now_badge(count: usize) -> String {
    if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunningStream {
    pub id: String,
    pub name: String,
    /// What is being done right now: the title of the session that moved last.
    pub now: String,
    /// The session `now` names; a click opens it.
    pub latest: Option<ProjectSession>,
    pub agents: usize,
    pub waiting: usize,
    /// The share of its sessions that are done, at least 12 % so the pie shows.
    pub done: f64,
    raw_done: f64,
}

impl RunningStream {
    fn new(topic: &WorkTopic) -> RunningStream {
        let latest = topic
            .sessions
            .iter()
            .enumerate()
            .max_by(|(left_index, left), (right_index, right)| {
                let at = |session: &ProjectSession| {
                    session.last_active_at.as_deref().and_then(topic_date)
                };
                at(left)
                    .cmp(&at(right))
                    .then_with(|| right_index.cmp(left_index))
            })
            .map(|(_, session)| session.clone());
        let agents = topic.sessions.len();
        let finished = topic
            .sessions
            .iter()
            .filter(|session| session.state == SkipWorkState::Done)
            .count();
        let raw_done = if agents == 0 {
            0.0
        } else {
            finished as f64 / agents as f64
        };
        RunningStream {
            id: topic.id.clone(),
            name: topic.name.clone(),
            now: latest
                .as_ref()
                .map(|session| session.title.clone())
                .unwrap_or_else(|| topic.summary.clone()),
            latest,
            agents,
            waiting: topic
                .sessions
                .iter()
                .filter(|session| session.state == SkipWorkState::NeedsYou)
                .count(),
            done: raw_done.max(0.12),
            raw_done,
        }
    }

    /// `Fix login: 3 agents, 40% done, 1 waiting on you`.
    pub fn help(&self) -> String {
        let mut parts = vec![
            format!(
                "{} {}",
                self.agents,
                if self.agents == 1 { "agent" } else { "agents" }
            ),
            format!("{}% done", (self.raw_done * 100.0).round() as i64),
        ];
        if self.waiting > 0 {
            parts.push(format!("{} waiting on you", self.waiting));
        }
        format!("{}: {}", self.name, parts.join(", "))
    }

    /// The streams with a running session or one waiting on you: waiting
    /// first, then the most agents.
    pub fn list(topics: &[WorkTopic]) -> Vec<RunningStream> {
        let mut streams: Vec<RunningStream> = topics
            .iter()
            .filter(|topic| {
                topic.sessions.iter().any(|session| {
                    matches!(session.state, SkipWorkState::Working | SkipWorkState::NeedsYou)
                })
            })
            .map(RunningStream::new)
            .collect();
        // A stable sort keeps the topics' order among equals.
        streams.sort_by(|left, right| {
            (right.waiting > 0)
                .cmp(&(left.waiting > 0))
                .then_with(|| right.agents.cmp(&left.agents))
        });
        streams
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_width_stays_between_240_and_440() {
        assert_eq!(running_now_width(100.0), 240.0);
        assert_eq!(running_now_width(320.0), 320.0);
        assert_eq!(running_now_width(900.0), 440.0);
        assert_eq!(running_now_width(f64::NAN), 288.0);
    }
    use agent_relay_desktop_core::cloud_chat::SkipBriefing;
    use agent_relay_desktop_core::contract::chat::{Project, ProjectsReport};

    fn session(id: &str, state: SkipWorkState, at: Option<&str>) -> ProjectSession {
        ProjectSession {
            key: format!("codex:{id}"),
            session_id: id.into(),
            source: "codex".into(),
            title: format!("Title {id}"),
            state,
            reason: String::new(),
            nudge: None,
            last_active_at: at.map(str::to_string),
            push_key: None,
            receipt: None,
        }
    }

    fn project(id: &str, sessions: Vec<ProjectSession>) -> Project {
        Project {
            id: id.into(),
            name: format!("Task {id}"),
            summary: format!("Summary {id}"),
            state: SkipWorkState::Working,
            sessions,
            repositories: Vec::new(),
            last_active_at: Some("2026-12-04T08:00:00Z".into()),
            next: None,
        }
    }

    #[test]
    fn streams_with_work_or_a_waiting_session_waiting_first_then_most_agents() {
        use SkipWorkState::*;
        let report = ProjectsReport {
            briefing: SkipBriefing {
                headline: String::new(),
                moving: Vec::new(),
                ready: Vec::new(),
                stuck: Vec::new(),
            },
            generated_at: "2026-12-04T10:00:00Z".into(),
            projects: vec![
                project("quiet", vec![session("1", Idle, None), session("2", Done, None)]),
                project("small", vec![session("3", Working, None)]),
                project(
                    "big",
                    vec![
                        session("4", Working, Some("2026-12-04T09:00:00Z")),
                        session("5", Done, Some("2026-12-04T09:30:00Z")),
                        session("6", Idle, Some("2026-12-04T08:00:00Z")),
                    ],
                ),
                project("asks", vec![session("7", NeedsYou, None)]),
            ],
        };
        let streams = RunningStream::list(&WorkTopic::list(Some(&report)));
        let ids: Vec<_> = streams.iter().map(|stream| stream.id.as_str()).collect();
        assert_eq!(ids, ["asks", "big", "small"]);
        assert_eq!(streams[0].waiting, 1);
        let big = &streams[1];
        assert_eq!(big.agents, 3);
        assert_eq!(big.now, "Title 5", "what moved last");
        assert_eq!(big.latest.as_ref().unwrap().session_id, "5");
        assert!((big.done - 1.0 / 3.0).abs() < 0.001);
        assert_eq!(big.help(), "Task big: 3 agents, 33% done");
        assert_eq!(streams[2].done, 0.12, "the pie always shows");
        assert_eq!(streams[0].help(), "Task asks: 1 agent, 0% done, 1 waiting on you");
        assert_eq!(running_now_badge(120), "99+");
        assert_eq!(running_now_open(1), "Open running now, 1 task running");
        assert_eq!(running_now_waiting(2), "2 wait on you");
    }
}
