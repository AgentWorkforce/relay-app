use super::*;
use std::collections::VecDeque;
use std::thread::{Scope, ScopedJoinHandle};

/// Receiver work shared by the scoped sender threads.
pub(super) struct Sender<'a> {
    pub(super) receiver: &'a (dyn Receiver + Sync),
    pub(super) stopping: &'a (dyn Fn() -> bool + Sync),
    pub(super) timeout_ms: i64,
    pub(super) deadline: Option<Instant>,
    pub(super) max_prepared_bytes: usize,
    pub(super) scrub: &'a ScrubEngine,
}

impl Sender<'_> {
    pub(super) fn run(&self, tasks: &Mutex<mpsc::Receiver<Task>>, finished: &mpsc::Sender<Done>) {
        loop {
            let task = tasks
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .recv();
            let Ok(task) = task else {
                return;
            };
            let done = match task {
                Task::Map(claim) => {
                    let mapped = self.map(&claim);
                    Done::Mapped { claim, mapped }
                }
                Task::Send { claim, payload } => Done::Sent(self.send(claim, payload)),
            };
            if finished.send(done).is_err() {
                return;
            }
        }
    }

    fn context<'c>(&'c self, claim: &'c ClaimedBatch) -> ReceiverContext<'c> {
        receiver_context(claim, self.stopping, self.timeout_ms, self.deadline)
    }

    fn map(&self, claim: &ClaimedBatch) -> Mapped {
        let context = self.context(claim);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            map(
                self.receiver,
                claim,
                self.max_prepared_bytes,
                self.scrub,
                &context,
            )
        }))
        .unwrap_or_else(|_| Err(DeliveryFailure::Transient.into()))
    }

    fn send(&self, claim: ClaimedBatch, payload: PreparedPayload) -> Sent {
        if (self.stopping)() {
            return Sent {
                claim,
                outcome: Err(DeliveryFailure::Transient.into()),
                sent: None,
            };
        }
        let context = self.context(&claim);
        let started = Instant::now();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let ack = self.receiver.send(&payload, &claim.batch, &context)?;
            check_acknowledgment(&ack, &claim.batch)?;
            Ok(ack)
        }))
        .unwrap_or_else(|_| Err(DeliveryFailure::Transient.into()));
        Sent {
            claim,
            outcome,
            sent: Some((payload.body.len() as u64, started.elapsed())),
        }
    }
}

type Mapping = Option<(ClaimedBatch, Mapped)>;

/// Work claimed by this turn and the outcome to report when it drains.
pub(super) struct Window<'scope> {
    tasks: mpsc::Sender<Task>,
    /// Claims still mapping, waiting their turn to dispatch, or sending.
    in_flight: usize,
    /// Claims awaiting dispatch, in claim order, with their mapping once ready.
    unsent: VecDeque<(String, Mapping)>,
    held: Option<DeliveryLease>,
    keeper: Option<Keeper<'scope>>,
    halted: bool,
    defer: bool,
    progressed: bool,
    error: Option<anyhow::Error>,
    turn: usize,
    prepared_since_claim: bool,
}

impl<'scope> Window<'scope> {
    pub(super) fn new(tasks: mpsc::Sender<Task>) -> Self {
        Self {
            tasks,
            in_flight: 0,
            unsent: VecDeque::new(),
            held: None,
            keeper: None,
            halted: false,
            defer: false,
            progressed: false,
            error: None,
            turn: 0,
            prepared_since_claim: false,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.in_flight == 0
    }

    pub(super) fn halt(&mut self, error: anyhow::Error) {
        self.error.get_or_insert(error);
        self.halted = true;
    }

    pub(super) fn fill<'worker: 'scope>(
        &mut self,
        worker: &mut Worker<'worker>,
        job_id: &str,
        sender: &Sender<'_>,
        scope: &'scope Scope<'scope, '_>,
        lost: &'scope AtomicBool,
    ) -> Result<()> {
        let capacity = worker.options.max_in_flight;
        while !self.halted
            && self.in_flight < capacity
            && worker.budget()
            && !(sender.stopping)()
            && !(worker.shared_turns && self.turn >= SHARED_TURN_BATCHES)
        {
            // Preparing can wait on the busy handler past the budget;
            // what it prepared stays pending for the next drain.
            if !worker.may_attempt() {
                self.halted = true;
                break;
            }
            let next = match &self.held {
                Some(lease) => claim_next(worker.conn, lease, worker.clock),
                None => worker.open_window(job_id),
            };
            match next? {
                NextClaim::Claimed(claim) => self.map_claim(worker, *claim, scope, lost)?,
                NextClaim::Lost => self.halted = true,
                NextClaim::Empty if self.prepared_since_claim => break,
                NextClaim::Empty => self.prepare(worker, job_id, sender)?,
            }
        }
        Ok(())
    }

    fn prepare(
        &mut self,
        worker: &mut Worker<'_>,
        job_id: &str,
        sender: &Sender<'_>,
    ) -> Result<()> {
        let job = super::super::schedule(worker.conn, job_id)?;
        if job.state != "active" || job.next_attempt_ms > (worker.clock)() {
            self.halted = true;
            return Ok(());
        }
        // Each batch is sized by the limits the latest receipt published.
        let published = sender.receiver.published_limits(&LimitsContext {
            cancelled: sender.stopping,
            timeout_ms: request_timeout_ms(sender.timeout_ms, sender.deadline),
        });
        let prepared = worker.prepare(job_id, worker.options.max_in_flight, published)?;
        worker.prepare_steps += 1;
        if prepared.batch_id.is_some() {
            self.prepared_since_claim = true;
        } else if !prepared.bootstrap_complete || prepared.scanned_records > 0 {
            // Scanning only excluded or unselected rows still moves a cursor.
            self.progressed = true;
        } else {
            self.halted = true;
        }
        Ok(())
    }

    fn map_claim<'worker: 'scope>(
        &mut self,
        worker: &mut Worker<'worker>,
        claim: ClaimedBatch,
        scope: &'scope Scope<'scope, '_>,
        lost: &'scope AtomicBool,
    ) -> Result<()> {
        self.prepared_since_claim = false;
        self.progressed = true;
        self.turn += 1;
        worker.attempts += 1;
        worker.claimed(&claim, self.in_flight + 1);
        if self.held.is_none() {
            // Renew the lease while any of the window's batches is in flight.
            self.keeper = Some(Keeper::start(scope, worker, claim.lease.clone(), lost));
            self.held = Some(claim.lease.clone());
        }
        let batch_id = claim.batch.batch_id.clone();
        self.tasks
            .send(Task::Map(claim))
            .map_err(|_| anyhow!("delivery senders stopped"))?;
        self.unsent.push_back((batch_id, None));
        self.in_flight += 1;
        Ok(())
    }

    pub(super) fn mapping_slot(&mut self, id: &str) -> Option<&mut Mapping> {
        self.unsent
            .iter_mut()
            .find(|(batch_id, _)| batch_id == id)
            .map(|(_, mapping)| mapping)
    }

    pub(super) fn finish(&mut self, worker: &mut Worker<'_>, sent: Sent, lost: &AtomicBool) {
        self.in_flight -= 1;
        // A slot is free again: the next fill may prepare.
        self.prepared_since_claim = false;
        match worker.finish(
            &sent.claim,
            sent.outcome,
            sent.sent,
            lost.load(Ordering::SeqCst),
        ) {
            Ok(failed) => self.halted |= failed,
            Err(error) => self.halt(error),
        }
    }

    /// Persist, validate and hand over to send each mapped batch whose earlier
    /// claims have all been handed over.
    pub(super) fn dispatch(
        &mut self,
        worker: &mut Worker<'_>,
        sender: &Sender<'_>,
        config: &DeliveryJobConfig,
        lost: &AtomicBool,
    ) {
        while let Some((claim, mapped)) =
            self.unsent.front_mut().and_then(|(_, ready)| ready.take())
        {
            let _ = self.unsent.pop_front();
            let ready = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                worker.dispatch_window(
                    sender.receiver,
                    &claim,
                    mapped,
                    config,
                    sender.stopping,
                    self.defer,
                )
            }))
            .unwrap_or_else(|_| Err(DeliveryFailure::Transient.into()));
            match ready {
                Ok(Some(payload)) => {
                    if self.tasks.send(Task::Send { claim, payload }).is_err() {
                        self.in_flight -= 1;
                        self.halt(anyhow!("delivery senders stopped"));
                    }
                }
                Ok(None) => {
                    self.in_flight -= 1;
                    self.prepared_since_claim = false;
                    self.defer = true;
                    self.halted = true;
                }
                Err(failure) => self.finish(
                    worker,
                    Sent {
                        claim,
                        outcome: Err(failure),
                        sent: None,
                    },
                    lost,
                ),
            }
        }
    }

    pub(super) fn close(&mut self) {
        // The last outcome released the window's lease.
        Keeper::close(&mut self.keeper);
        self.held = None;
    }

    pub(super) fn result(mut self) -> Result<Step> {
        Keeper::close(&mut self.keeper);
        drop(self.tasks);
        match self.error {
            Some(error) => Err(error),
            None if self.progressed => Ok(Step::Progressed),
            None => Ok(Step::Idle),
        }
    }
}

/// A window's keepalive thread. Dropping it, including while unwinding, tells
/// the thread to stop, so the scope that joins it cannot wait forever.
struct Keeper<'scope> {
    stop: std::sync::Arc<KeepaliveStop>,
    renewals: Option<ScopedJoinHandle<'scope, ()>>,
}
impl<'scope> Keeper<'scope> {
    fn start(
        scope: &'scope Scope<'scope, '_>,
        worker: &Worker<'scope>,
        lease: DeliveryLease,
        lost: &'scope AtomicBool,
    ) -> Self {
        let stop = std::sync::Arc::new(KeepaliveStop::default());
        let signal = stop.clone();
        let (conn, clock, lease_ms) = (worker.keepalive, worker.clock, worker.options.lease_ms);
        let renewals = scope
            .spawn(move || keep_alive(conn, &lease, lease_ms, clock, &signal, lost, renew_window));
        Self {
            stop,
            renewals: Some(renewals),
        }
    }
    /// Stop the keepalive and wait for it.
    fn close(current: &mut Option<Self>) {
        let Some(mut keeper) = current.take() else {
            return;
        };
        keeper.stop.stop();
        if let Some(renewals) = keeper.renewals.take() {
            // A panicking keepalive thread must not take the drain with it.
            let _ = renewals.join();
        }
    }
}
impl Drop for Keeper<'_> {
    fn drop(&mut self) {
        self.stop.stop();
    }
}
