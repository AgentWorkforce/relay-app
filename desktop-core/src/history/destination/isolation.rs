//! Isolating a rejected batch: a durable depth-first search over its
//! records, one child request at a time.
use super::*;

/// Posts one isolation child: its wire body with the grants of its own
/// sessions, through the call budget.
pub(super) type Transport<'t> = dyn Fn(&HistoryExportBatch) -> Result<DeliveryAcknowledgment> + 't;

pub(super) struct Isolation {
    pub(super) requests: usize,
    pub(super) accepted: Vec<String>,
    pub(super) rejected: Vec<String>,
    pub(super) frontier: Vec<IsolationTask>,
    pub(super) erased: Vec<SessionIdentity>,
}
/// The transport for isolation children: each one's wire body presents the
/// parent's grants for its own sessions only.
pub(super) fn transport<'t>(
    stage: Stage<'t>,
    url: &'t str,
    content_type: &'t str,
    acquisition: &'t [AcquisitionEntry],
    budget: &'t CallBudget<'t>,
) -> impl Fn(&HistoryExportBatch) -> Result<DeliveryAcknowledgment> + 't {
    move |batch| {
        let body = wire_body(batch.clone(), acquisition, MAX_PUBLISHED_BATCH_RECORDS)?;
        send_request(stage, url, content_type, &body, batch, budget)
    }
}

impl Isolation {
    fn send(
        &mut self,
        batch: &HistoryExportBatch,
        transport: &Transport<'_>,
    ) -> Result<DeliveryAcknowledgment> {
        if self.requests >= MAX_ISOLATION_REQUESTS {
            return Err(fail(DeliveryFailure::Transient));
        }
        self.requests += 1;
        transport(batch)
    }

    fn accept(&mut self, ack: DeliveryAcknowledgment, batch: &HistoryExportBatch) -> Result<()> {
        require(complete_receipt(&ack, batch), DeliveryFailure::Transient)?;
        require(
            ack.unsupported_revision_ids.is_empty()
                && ack.suppressed_revision_ids.is_empty()
                && ack.rejected_revision_ids.is_empty()
                && ack.isolation_frontier.is_empty(),
            DeliveryFailure::UnsupportedEvidence,
        )?;
        self.accepted.extend(ack.accepted_revision_ids);
        self.erased.extend(ack.erased_sessions);
        Ok(())
    }

    fn batch_for_task(
        parent: &HistoryExportBatch,
        task: &IsolationTask,
    ) -> Result<HistoryExportBatch> {
        let records = task
            .revision_ids
            .iter()
            .map(|revision| {
                parent
                    .records
                    .iter()
                    .find(|record| &record.revision_id == revision)
                    .cloned()
                    .ok_or_else(|| fail(DeliveryFailure::InvalidPayload))
            })
            .collect::<Result<Vec<_>>>()?;
        require(!records.is_empty(), DeliveryFailure::InvalidPayload)?;
        Ok(child_batch(parent, &records))
    }

    /// Drain a durable depth-first search. A rejected node splits locally into
    /// two unknown children; every unfinished node stays in `frontier`, so a
    /// request cap or deadline resumes at a different subtree next time.
    pub(super) fn drain(&mut self, parent: &HistoryExportBatch, transport: &Transport<'_>) -> Result<()> {
        while let Some(task) = self.frontier.pop() {
            let batch = Self::batch_for_task(parent, &task)?;
            if task.rejected {
                if batch.records.len() == 1 {
                    self.rejected.push(batch.records[0].revision_id.clone());
                    continue;
                }
                let middle = batch.records.len() / 2;
                for records in [&batch.records[middle..], &batch.records[..middle]] {
                    self.frontier.push(IsolationTask {
                        revision_ids: records
                            .iter()
                            .map(|record| record.revision_id.clone())
                            .collect(),
                        rejected: false,
                    });
                }
                continue;
            }
            match self.send(&batch, transport) {
                Ok(ack) => {
                    if let Err(error) = self.accept(ack, &batch) {
                        self.frontier.insert(0, task);
                        return Err(error);
                    }
                    // Agent Relay erased a session this batch carries: send no
                    // further child, and settle what is known with the erasure,
                    // so neither a later 429 nor a retry can lose it. The retry
                    // is narrowed by the session's new exclusion.
                    if !self.erased.is_empty() {
                        return Ok(());
                    }
                }
                Err(error) if isolatable(&error) => self.frontier.push(IsolationTask {
                    revision_ids: task.revision_ids,
                    rejected: true,
                }),
                Err(error) => {
                    // Put the interrupted node at the bottom. If siblings are
                    // available, the durable retry tries one of them first.
                    self.frontier.insert(0, task);
                    return Err(lift_conflict(error, parent, &batch));
                }
            }
        }
        Ok(())
    }
}
