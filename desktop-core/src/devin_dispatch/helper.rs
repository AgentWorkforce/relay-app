//! Native ACP entry point. The signed Desktop parent starts this process;
//! Core authenticates its socket peer before the bundled child is launched.
use super::{
    runtime,
    session::Delivery,
    transport::{self, Authority, Relay},
};
use crate::mcp_settings::Binding;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::{mpsc, watch, Notify};
pub(super) mod launch;
mod poll;
mod socket;
#[cfg(unix)]
mod stdio;
const BUDGET: Duration = Duration::from_secs(25);
const MAX_IN_FLIGHT: usize = 4;
#[derive(Clone)]
struct Arguments {
    binding: Binding,
    generation: String,
    runtime: PathBuf,
    socket: PathBuf,
}
fn arguments(args: &[String]) -> Option<Arguments> {
    let mut fields = BTreeMap::new();
    if args.len() != 12 {
        return None;
    }
    for pair in args.chunks_exact(2) {
        if ![
            "--site",
            "--workspace",
            "--account",
            "--generation",
            "--runtime",
            "--socket",
        ]
        .contains(&pair[0].as_str())
            || pair[1].is_empty()
            || fields.insert(pair[0].as_str(), pair[1].clone()).is_some()
        {
            return None;
        }
    }
    let binding = Binding {
        site_url: fields.remove("--site")?,
        workspace_id: fields.remove("--workspace")?,
        account_id: fields.remove("--account")?,
    };
    binding.endpoint()?;
    let parsed = Arguments {
        binding,
        generation: fields.remove("--generation")?,
        runtime: fields.remove("--runtime")?.into(),
        socket: fields.remove("--socket")?.into(),
    };
    if !parsed.runtime.is_absolute()
        || !parsed.socket.is_absolute()
        || parsed.generation.len() > 128
        || !parsed
            .generation
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return None;
    }
    Some(parsed)
}
#[derive(Clone)]
struct Ticket {
    session: String,
    delivery: String,
    digest: String,
    message: String,
    finished: Option<(Delivery, bool)>,
    foreground_generation: u64,
}
#[derive(Clone)]
struct Client {
    args: Arguments,
    child: i32,
    child_identity: Option<runtime::LiveProcess>,
    server: Arc<socket::Server>,
    foreground: watch::Sender<Option<(String, bool, u64)>>,
    tickets: Arc<Mutex<BTreeMap<String, Ticket>>>,
    settled: Arc<Notify>,
    receipts: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
    stopped: Arc<AtomicBool>,
    sequence: Arc<AtomicU64>,
}
fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
impl Client {
    fn next_ticket(&self) -> Option<String> {
        let previous = self
            .sequence
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                value.checked_add(1)
            })
            .ok()?;
        let sequence = previous.checked_add(1)?;
        Some(format!(
            "{sequence}_{}",
            agent_relay_node::relay::store::random_uuid()
        ))
    }
    fn complete(&self, ticket: &str, outcome: Delivery, ack: bool) {
        if let Ok(mut tickets) = self.tickets.lock() {
            if let Some(pending) = tickets.get_mut(ticket) {
                pending.finished.get_or_insert((outcome, ack));
                self.settled.notify_one();
            }
        }
    }
    async fn outcome(&self, ticket: &str) -> Option<(Delivery, bool)> {
        loop {
            let done = self.settled.notified();
            {
                let mut tickets = self.tickets.lock().ok()?;
                let finished = tickets.get(ticket)?.finished;
                if finished.is_some() {
                    tickets.remove(ticket);
                    return finished;
                }
            }
            // A late notification for an earlier receipt cannot remove an
            // unfinished ticket. Only that ticket's completion releases it.
            done.await;
        }
    }
    fn track_receipt(&self, task: tokio::task::JoinHandle<()>) {
        if let Ok(mut receipts) = self.receipts.lock() {
            receipts.retain(|task| !task.is_finished());
            receipts.push(task);
        }
    }
    fn ticket(&self, relay: &Relay) -> Option<Ticket> {
        self.tickets
            .lock()
            .ok()?
            .get(&relay.ticket)
            .filter(|t| {
                t.foreground_generation == relay.foreground_generation
                    && t.session == relay.session
                    && t.message == relay.message
                    && t.digest == digest(&relay.text)
                    && t.finished.is_none()
            })
            .cloned()
    }
    fn foreground_current(&self, relay: &Relay) -> bool {
        !self.stopped.load(Ordering::Acquire)
            && *self.foreground.borrow()
                == Some((relay.session.clone(), true, relay.foreground_generation))
    }
    async fn admit(&self, relay: &Relay, op: &str, field: &str) -> bool {
        if !self.foreground_current(relay) || !self.verify_child(self.child) {
            return false;
        }
        let Some(ticket) = self.ticket(relay) else {
            return false;
        };
        self.request(
            op,
            Some(&ticket.session),
            json!({"ticket":relay.ticket,"delivery_id":ticket.delivery,"digest":ticket.digest}),
        )
        .await
        .is_some_and(|value| value[field] == true)
            && self.foreground_current(relay)
    }
    async fn ticket_request(&self, ticket: &str, op: &str) -> Option<Value> {
        let session = self.tickets.lock().ok()?.get(ticket)?.session.clone();
        self.request(op, Some(&session), json!({"ticket":ticket}))
            .await
    }
    async fn request(&self, op: &str, session: Option<&str>, extra: Value) -> Option<Value> {
        let mut body =
            json!({"binding":self.args.binding,"generation":self.args.generation,"op":op});
        if let Some(session) = session {
            body["session"] = json!(session);
            body["child"] = json!(self.child);
        }
        for (key, value) in extra.as_object()? {
            body[key] = value.clone();
        }
        let body = serde_json::to_vec(&body).ok()?;
        match socket::request(&self.args.socket, &body, &self.server, BUDGET).await {
            Ok(value) => Some(value),
            Err(error) => {
                eprintln!("Devin automatic wake-up could not reach verified Agent Relay: {error}");
                None
            }
        }
    }
}
impl Authority for Client {
    fn observe(&self, state: Option<(String, bool, u64)>) {
        let state = if self.stopped.load(Ordering::Acquire) {
            None
        } else {
            state
        };
        self.foreground.send_if_modified(|old| {
            if *old == state {
                false
            } else {
                *old = state;
                true
            }
        });
    }
    fn native_input(&self, method: &str) {
        match method {
            "session/cancel" | "session/close" => {
                self.stopped.store(true, Ordering::Release);
                self.foreground.send_replace(None);
            }
            _ => {}
        }
    }
    fn native_prompt_accepted(&self) {
        self.stopped.store(false, Ordering::Release);
    }
    fn verify_child(&self, pid: i32) -> bool {
        self.child_identity
            .as_ref()
            .is_some_and(|identity| identity.verify(pid))
            && self.server.alive()
    }
    fn submit<'a>(&'a self, relay: &'a Relay) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(self.admit(relay, "submit", "reserved"))
    }
    fn begin_write<'a>(
        &'a self,
        relay: &'a Relay,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(self.admit(relay, "begin_write", "submitted"))
    }
    fn written<'a>(&'a self, ticket: &'a str) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            if !self
                .ticket_request(ticket, "written")
                .await
                .is_some_and(|v| v["written"] == true)
            {
                self.stopped.store(true, Ordering::Release);
                self.foreground.send_replace(None);
                eprintln!("Agent Relay could not acknowledge the Devin write boundary; do not repeat an uncertain message.");
            }
        })
    }
    fn defer<'a>(&'a self, ticket: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            let ack = self
                .ticket_request(ticket, "defer")
                .await
                .is_some_and(|v| v["deferred"] == true);
            self.complete(ticket, Delivery::NotSubmitted, ack);
            ack
        })
    }
    fn settle<'a>(
        &'a self,
        ticket: &'a str,
        outcome: Delivery,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            // Receipt I/O must not block native Stop, permission decisions or
            // foreground output. The polling worker waits for the bounded task.
            let client = self.clone();
            let ticket = ticket.to_string();
            let task = tokio::spawn(async move {
                let pending = client
                    .tickets
                    .lock()
                    .ok()
                    .and_then(|v| v.get(&ticket).cloned());
                if let Some(pending) = pending {
                    let label = match outcome {
                        Delivery::Inserted => "inserted",
                        Delivery::NotSubmitted => "not_submitted",
                        Delivery::InDoubt => "in_doubt",
                    };
                    let ack = client
                        .request(
                            "finish",
                            Some(&pending.session),
                            json!({"ticket":ticket,"outcome":label}),
                        )
                        .await
                        .is_some_and(|v| v["settled"] == true);
                    client.complete(&ticket, outcome, ack);
                }
            });
            self.track_receipt(task);
        })
    }
}
pub fn main(args: &[String]) -> i32 {
    if matches!(args, [only] if matches!(only.as_str(), "-h" | "--help")) {
        println!(
            "Agent Relay's managed native Devin ACP connection\n\n\
             Usage: agent-relay-probe devin-acp --site <URL> --workspace <ID> \
             --account <ID> --generation <ID> --runtime <PATH> --socket <PATH>\n\n\
             Started by Devin Desktop using the Relay-enabled Devin entry.\n\
             Automatic wake-up is available on macOS."
        );
        return 0;
    }
    if !cfg!(target_os = "macos") {
        eprintln!("Devin automatic wake-up is unavailable on this platform.");
        return 1;
    }
    let Some(args) = arguments(args) else {
        eprintln!("Invalid managed Devin connection.");
        return 2;
    };
    let Ok(home) = std::env::var("HOME") else {
        return 1;
    };
    let Some(runtime) =
        runtime::locate(std::path::Path::new(&home)).filter(|r| r.executable == args.runtime)
    else {
        eprintln!("A compatible signed Devin Desktop is required.");
        return 1;
    };
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        return 1;
    };
    rt.block_on(async move {
        let (foreground, _) = watch::channel(None);
        let mut client = Client {
            args,
            child: 0,
            child_identity: None,
            server: Arc::new(match socket::Server::current() {
                Some(server) => server,
                None => {
                    eprintln!("Agent Relay helper image was replaced or could not be verified.");
                    return 1;
                }
            }),
            foreground,
            tickets: Default::default(),
            settled: Default::default(),
            receipts: Default::default(),
            stopped: Default::default(),
            sequence: Default::default(),
        };
        if !client
            .request("bootstrap", None, json!({}))
            .await
            .is_some_and(|v| v["ready"] == true)
        {
            eprintln!("Agent Relay could not verify this Devin connection. Repair it in Settings.");
            return 1;
        }
        // The kernel enforces this prelaunch code identity while creating
        // the process. No substituted image can run before live verification.
        let image = match launch::Image::prepare(&runtime) {
            Ok(image) => image,
            Err(error) => {
                eprintln!("Devin automatic wake-up could not start: {error}");
                return 1;
            }
        };
        let Ok(mut child) = image.spawn(&["acp", "--process-model", "in-process"]) else {
            eprintln!("Devin could not start the managed ACP connection.");
            return 1;
        };
        client.child = child.id().unwrap_or(0) as i32;
        client.child_identity = runtime.child(client.child, image.identity(), image.requirement());
        if !client.verify_child(client.child) {
            // Only this owned handle may be stopped, never a looked-up PID.
            let _ = child.kill().await;
            let _ = child.wait().await;
            eprintln!("The launched Devin image could not be verified.");
            return 1;
        }
        #[cfg(unix)]
        let pipes = stdio::Pipe::stdin()
            .and_then(|input| stdio::Pipe::stdout().map(|output| (input, output)));
        #[cfg(not(unix))]
        let pipes: std::io::Result<(tokio::io::Empty, tokio::io::Sink)> = Err(
            std::io::Error::other("Native Devin stdio is unavailable on this platform"),
        );
        let Ok((input, output)) = pipes else {
            let _ = child.kill().await;
            let _ = child.wait().await;
            eprintln!("Devin requires cancellable native input and output pipes.");
            return 1;
        };
        let (tx, rx) = mpsc::channel(1);
        let poll = tokio::spawn(client.clone().poll(tx));
        let result = transport::run(child, input, output, rx, &client).await;
        poll.abort();
        let _ = poll.await;
        let receipts = client
            .receipts
            .lock()
            .map(|mut tasks| std::mem::take(&mut *tasks))
            .unwrap_or_default();
        let _ = tokio::time::timeout(BUDGET + Duration::from_secs(1), async move {
            for task in receipts {
                let _ = task.await;
            }
        })
        .await;
        if result.is_ok() {
            0
        } else {
            eprintln!("The managed Devin connection ended. Do not repeat an uncertain message.");
            1
        }
    })
}
#[cfg(test)]
#[path = "helper/tests.rs"]
mod tests;
