//! The short handles (`S1`) a conversation cites its sessions by.

use crate::contract::skip_panel::SkipEvidenceReference;
use std::collections::{HashMap, HashSet};

/// Handles in one conversation: a session keeps its handle; new ones count
/// on from the highest given.
pub(super) struct Handles {
    by_key: HashMap<String, SkipEvidenceReference>,
    order: Vec<String>,
    next: u32,
}

impl Handles {
    pub(super) fn new(earlier: &[SkipEvidenceReference], hidden: &HashSet<&str>) -> Self {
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

    pub(super) fn of(&mut self, key: &str, title: &str) -> String {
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
    pub(super) fn forget(&mut self, key: &str) {
        self.order.retain(|k| k != key);
    }

    pub(super) fn get(&self, key: &str) -> Option<&str> {
        self.order
            .iter()
            .any(|k| k == key)
            .then(|| self.by_key.get(key).map(|r| r.handle.as_str()))
            .flatten()
    }

    pub(super) fn used(&self) -> Vec<SkipEvidenceReference> {
        self.order
            .iter()
            .filter_map(|key| self.by_key.get(key).cloned())
            .collect()
    }
}
