//! Post-pass recovery accounting; never preempts an SDK acquisition.
use super::*;

#[derive(Default)]
pub(super) struct Pacing {
    // `context.last` remains the actual last tick for diagnostics. Borrowing a
    // current-path turn must not replace the pass whose recovery is still owed.
    background: Option<Swept>,
    borrowed: Duration,
    current: Option<Swept>,
}

impl Pacing {
    pub(super) fn background_due(&self, last: Swept, options: &LiveOptions) -> Instant {
        let background = self.background.unwrap_or(last);
        (background.ended + gap(background.took, options) + self.borrowed)
            .max(last.ended + options.min_gap)
    }

    pub(super) fn current_due(&self, last: Swept, options: &LiveOptions) -> Instant {
        self.current
            .map(|current| current.ended + gap(current.took, options))
            .unwrap_or(last.ended)
            .max(last.ended + options.min_gap)
    }

    pub(super) fn completed(
        &mut self,
        previous: Swept,
        completed: Swept,
        borrowed: bool,
        options: &LiveOptions,
    ) {
        if borrowed {
            self.background.get_or_insert(previous);
            // Repay actual borrowed work at the configured duty factor. The
            // retry floor is not work debt: charging it again would let cheap
            // continuous notices postpone the old deadline forever. The current
            // lane independently waits its full cost gap including that floor.
            self.borrowed = self
                .borrowed
                .saturating_add(completed.took.saturating_mul(options.duty_factor));
            self.current = Some(completed);
        } else {
            self.background = Some(completed);
            self.borrowed = Duration::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn borrowed_cost_retains_old_debt_and_paces_its_own_lane() {
        let options = LiveOptions::default();
        let now = Instant::now();
        let old = Swept {
            ended: now,
            took: Duration::from_millis(76_892),
        };
        let mut pacing = Pacing::default();
        let owed = pacing.background_due(old, &options);
        assert_eq!(owed, now + Duration::from_millis(768_920));
        assert!(pacing.current_due(old, &options) <= now + Duration::from_secs(30));
        let current = Swept {
            ended: now + Duration::from_secs(1),
            took: Duration::from_millis(100),
        };
        pacing.completed(old, current, true, &options);
        assert_eq!(
            pacing.background_due(current, &options),
            owed + Duration::from_secs(1)
        );
        assert_eq!(
            pacing.current_due(current, &options),
            current.ended + gap(current.took, &options)
        );
        // Another background turn, after full repayment, establishes new debt.
        let next = Swept {
            ended: owed + Duration::from_secs(2),
            took: Duration::from_millis(200),
        };
        pacing.completed(current, next, false, &options);
        assert_eq!(
            pacing.background_due(next, &options),
            next.ended + gap(next.took, &options)
        );
    }

    #[test]
    fn sustained_current_work_eventually_repays_archive_debt() {
        let options = LiveOptions::default();
        let now = Instant::now();
        let mut last = Swept {
            ended: now,
            took: Duration::from_secs(1),
        };
        let mut pacing = Pacing::default();
        let old_due = pacing.background_due(last, &options);
        let mut borrowed = 0;
        loop {
            let start = pacing.current_due(last, &options);
            if start >= pacing.background_due(last, &options) {
                break;
            }
            let completed = Swept {
                ended: start + Duration::from_millis(100),
                took: Duration::from_millis(100),
            };
            pacing.completed(last, completed, true, &options);
            last = completed;
            borrowed += 1;
            assert!(
                borrowed < 200,
                "current churn cannot forgive or indefinitely extend archive debt"
            );
            assert_eq!(
                pacing.background_due(last, &options),
                (old_due + Duration::from_secs(borrowed)).max(last.ended + options.min_gap)
            );
        }
        assert!(borrowed > 1);
    }

    #[test]
    fn retry_floor_is_not_fictitious_borrowed_work() {
        let options = LiveOptions::default();
        let now = Instant::now();
        let mut last = Swept {
            ended: now,
            took: Duration::from_secs(1),
        };
        let mut pacing = Pacing::default();
        let owed = pacing.background_due(last, &options);
        for _ in 0..3 {
            let completed = Swept {
                ended: pacing.current_due(last, &options),
                took: Duration::ZERO,
            };
            pacing.completed(last, completed, true, &options);
            last = completed;
            assert_eq!(pacing.background_due(last, &options), owed);
        }
    }
}
