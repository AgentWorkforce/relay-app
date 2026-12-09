//! The source of the Topics projection.
use super::{WorkGroupTopic, TOPICS_FROM_PIPELINE, TOPICS_FROM_SKIP};

/// Where the Topics list reads from: the pipeline's work groups when they
/// can be read for this person, else Skip's projects, labeled as Skip's.
#[derive(Debug, Clone, PartialEq)]
pub enum TopicsSource {
    WorkGroups(Vec<WorkGroupTopic>),
    SkipProjects,
}

impl TopicsSource {
    /// Work groups only when a read succeeded; an unavailable or refused
    /// read never widens to other data, it falls back to Skip's projects.
    pub fn new(work_groups: Option<Vec<WorkGroupTopic>>) -> Self {
        work_groups.map_or(Self::SkipProjects, Self::WorkGroups)
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::WorkGroups(_) => TOPICS_FROM_PIPELINE,
            Self::SkipProjects => TOPICS_FROM_SKIP,
        }
    }
}
