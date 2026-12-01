//! Persistent ordinary-turn fairness over the already bounded watcher obligation.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Selection {
    order: VecDeque<PathBuf>,
    class: usize,
}

impl Selection {
    pub(super) fn next(&mut self, pending: &Owed, recent: &[PathBuf], attempted: &HashSet<PathBuf>) -> Option<PathBuf> {
        // Never recreate an unordered first batch after a refused attempt.
        // New notices append once; completed paths leave on the next grant.
        // Admission bounds this set to 4096; no directory walk is done here.
        self.order.retain(|path| pending.paths.contains(path));
        let queued: HashSet<_> = self.order.iter().cloned().collect();
        let mut added: Vec<_> = pending.paths.difference(&queued).cloned().collect();
        added.sort();
        self.order.extend(added);

        let recent: HashSet<_> = recent.iter().cloned().collect();
        let native: HashSet<_> = pending.priority.iter().cloned().collect();
        // Preserve 4 recent/2 native/2 backlog grants per eight ordinary
        // grants, interleaved so a busy fresh class never removes backlog's
        // opportunity. Empty classes spill to the next available class.
        const CLASSES: [u8; 8] = [0, 1, 0, 2, 0, 1, 0, 2];
        for _ in 0..CLASSES.len() {
            let wanted = CLASSES[self.class];
            self.class = (self.class + 1) % CLASSES.len();
            let index = self.order.iter().position(|path| {
                let class = if recent.contains(path) {
                    0
                } else if native.contains(path) {
                    1
                } else {
                    2
                };
                class == wanted && !attempted.contains(path)
            });
            if let Some(index) = index {
                let path = self.order.remove(index)?;
                self.order.push_back(path.clone());
                return Some(path);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_failed_classes_rotate_and_keep_their_weighted_backlog_grants() {
        let recent: Vec<_> = (0..4)
            .map(|n| PathBuf::from(format!("recent-{n}")))
            .collect();
        let native: Vec<_> = (0..2)
            .map(|n| PathBuf::from(format!("native-{n}")))
            .collect();
        let backlog: Vec<_> = (0..2)
            .map(|n| PathBuf::from(format!("backlog-{n}")))
            .collect();
        let pending = Owed {
            first: Instant::now(),
            sources: Default::default(),
            full: false,
            fs_event: true,
            priority: native.clone(),
            paths: recent
                .iter()
                .chain(&native)
                .chain(&backlog)
                .cloned()
                .collect(),
        };
        let mut selection = Selection::default();
        for _ in 0..3 {
            // Every outcome is retained: no successful completion or new notice.
            let grants: Vec<_> = (0..8)
                .map(|_| selection.next(&pending, &recent, &HashSet::new()).unwrap())
                .collect();
            assert_eq!(grants.iter().collect::<HashSet<_>>().len(), 8);
            assert_eq!(
                grants.iter().filter(|path| recent.contains(path)).count(),
                4
            );
            assert_eq!(
                grants.iter().filter(|path| native.contains(path)).count(),
                2
            );
            assert_eq!(
                grants.iter().filter(|path| backlog.contains(path)).count(),
                2
            );
        }
    }

    #[test]
    fn repeated_notices_and_new_arrivals_do_not_restart_an_owed_retry_order() {
        let paths: Vec<_> = (0..4).map(|n| PathBuf::from(format!("old-{n}"))).collect();
        let mut pending = Owed {
            first: Instant::now(),
            sources: Default::default(),
            full: false,
            fs_event: true,
            priority: vec![],
            paths: paths.iter().cloned().collect(),
        };
        let mut selection = Selection::default();
        assert_eq!(selection.next(&pending, &[], &HashSet::new()), Some(paths[0].clone()));
        pending.paths.insert(PathBuf::from("new-arrival"));
        let rest: Vec<_> = (0..4)
            .map(|_| selection.next(&pending, &[], &HashSet::new()).unwrap())
            .collect();
        assert_eq!(
            rest,
            vec![
                paths[1].clone(),
                paths[2].clone(),
                paths[3].clone(),
                paths[0].clone()
            ]
        );
        assert_eq!(
            selection.next(&pending, &[], &HashSet::new()),
            Some(PathBuf::from("new-arrival"))
        );
        pending.completed(&paths);
        assert_eq!(
            selection.next(&pending, &[], &HashSet::new()),
            Some(PathBuf::from("new-arrival"))
        );
        assert_eq!(selection.order.len(), 1);
    }
    #[test]
    fn repeated_native_hints_preserve_production_within_class_rotation() {
        let paths: Vec<_> = (0..8).map(|n| PathBuf::from(format!("native-{n}"))).collect();
        let mut pending = Owed {
            first: Instant::now(), sources: Default::default(), full: false, fs_event: true,
            priority: paths.clone(), paths: paths.iter().cloned().collect(),
        };
        let mut selection = Selection::default();
        for expected in &paths {
            // These are real Owed hint updates, not the retired batch helper.
            // Repeated notices keep membership but must not reset the cursor.
            for _ in 0..32 { pending.prioritize(&paths[0]); }
            assert_eq!(selection.next(&pending, &[], &HashSet::new()).as_ref(), Some(expected));
        }
    }

    #[test]
    fn an_ordinary_window_never_retries_the_same_retained_path() {
        let paths: Vec<_> = (0..3).map(|n| PathBuf::from(format!("path-{n}"))).collect();
        let pending = Owed {
            first: Instant::now(), sources: Default::default(), full: false, fs_event: true,
            priority: paths.clone(), paths: paths.iter().cloned().collect(),
        };
        let mut selection = Selection::default();
        let mut attempted = HashSet::new();
        for _ in 0..paths.len() {
            let path = selection.next(&pending, &[], &attempted).unwrap();
            assert!(attempted.insert(path));
        }
        assert!(selection.next(&pending, &[], &attempted).is_none());
        // Still owed, so a later pacing window resumes rather than drops it.
        assert!(selection.next(&pending, &[], &HashSet::new()).is_some());
    }

}
