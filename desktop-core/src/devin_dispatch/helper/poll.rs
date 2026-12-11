//! Lifecycle and retry scheduling for the single outstanding Relay offer.
use super::{digest, Client, Ticket, MAX_IN_FLIGHT};
use crate::devin_dispatch::{session::Delivery, transport::Relay};
use serde_json::{json, Value};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::sync::{mpsc, watch};
#[derive(Default)]
pub(super) struct Backoff(Duration);
impl Backoff {
    pub(super) fn reset(&mut self) {
        self.0 = Duration::ZERO;
    }
    pub(super) fn next(&mut self) -> Duration {
        self.0 = self
            .0
            .saturating_mul(2)
            .max(Duration::from_secs(1))
            .min(Duration::from_secs(30));
        self.0
    }
    async fn wait(&mut self, state: &mut watch::Receiver<Option<(String, bool)>>) -> bool {
        let delay = self.next();
        tokio::select! {
            _ = tokio::time::sleep(delay) => true,
            result = state.changed() => result.is_ok(),
        }
    }
    async fn after_receipt(
        &mut self,
        outcome: Option<(Delivery, bool)>,
        foreground: &mut watch::Receiver<Option<(String, bool)>>,
    ) -> bool {
        match outcome {
            Some((Delivery::NotSubmitted, _)) => {
                // A rejected/lost claim must not retire a healthy worker.
                self.wait(foreground).await
            }
            Some((_, true)) => {
                self.reset();
                true
            }
            _ => {
                // Core's durable replay protection prevents uncertain replay.
                eprintln!(
                    "Devin delivery could not be confirmed; do not repeat an uncertain message."
                );
                self.wait(foreground).await
            }
        }
    }
}

enum Prepared {
    Ready(Relay),
    Retry,
    Stop,
}

impl Client {
    fn prepare_offer(&self, sid: &str, offer: &Value) -> Prepared {
        let (Some(delivery), Some(message), Some(text)) = (
            offer["delivery_id"].as_str(),
            offer["message_id"].as_str(),
            offer["text"].as_str(),
        ) else {
            eprintln!(
                "Agent Relay returned a malformed Devin offer; automatic wake-up will retry."
            );
            return Prepared::Retry;
        };
        let Some(ticket) = self.next_ticket() else {
            self.stopped.store(true, Ordering::Release);
            self.foreground.send_replace(None);
            eprintln!("Devin automatic wake-up exhausted its ticket sequence. Reconnect this conversation.");
            return Prepared::Stop;
        };
        let Ok(mut tickets) = self.tickets.lock() else {
            return Prepared::Stop;
        };
        if tickets.len() >= MAX_IN_FLIGHT {
            eprintln!("Devin automatic wake-up reached its in-flight limit.");
            return Prepared::Retry;
        }
        tickets.insert(
            ticket.clone(),
            Ticket {
                session: sid.into(),
                delivery: delivery.into(),
                digest: digest(text),
                message: message.into(),
                finished: None,
            },
        );
        Prepared::Ready(Relay {
            session: sid.into(),
            ticket,
            message: message.into(),
            text: text.into(),
        })
    }
    pub(super) async fn poll(self, tx: mpsc::Sender<Relay>) {
        let mut foreground = self.foreground.subscribe();
        let mut retry = Backoff::default();
        loop {
            let state = foreground.borrow_and_update().clone();
            let Some((sid, true)) = state else {
                if foreground.changed().await.is_err() {
                    return;
                }
                continue;
            };
            let started = std::time::Instant::now();
            let response = self.request("poll", Some(&sid), json!({})).await;
            if *foreground.borrow() != Some((sid.clone(), true)) {
                continue;
            }
            let offer = response
                .as_ref()
                .and_then(|v| v["offers"].as_array())
                .and_then(|v| v.first());
            let Some(offer) = offer else {
                if response.is_some() && started.elapsed() >= Duration::from_secs(1) {
                    // A healthy long poll already supplied the idle delay.
                    retry.reset();
                    continue;
                }
                if !retry.wait(&mut foreground).await {
                    return;
                }
                continue;
            };
            let work = match self.prepare_offer(&sid, offer) {
                Prepared::Ready(work) => work,
                Prepared::Retry => {
                    if !retry.wait(&mut foreground).await {
                        return;
                    }
                    continue;
                }
                Prepared::Stop => return,
            };
            let ticket = work.ticket.clone();
            // One outstanding offer. The driver alone decides whether a prompt
            // can enter the native foreground, and calls settle on every path.
            if tx.send(work).await.is_err() {
                return;
            }
            let outcome = self.outcome(&ticket).await;
            if !retry.after_receipt(outcome, &mut foreground).await {
                return;
            }
        }
    }
}
