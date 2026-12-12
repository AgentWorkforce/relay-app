//! Bounded I/O for exactly the subprocess the managed helper owns. Neither a
//! frontend JSON frame nor an ACP provider can manufacture a Relay control.
//! Production authority is supplied by the private Core route, never a token
//! carried in the child's arguments or environment.
use super::{
    bridge::Bridge,
    helper::launch::Child,
    session::{Delivery, Effect, Invalid},
};
use serde_json::Value;
use std::{future::Future, io, pin::Pin, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::mpsc,
};
const MAX_FRAME: usize = 4 * 1024 * 1024;
const WRITE_BUDGET: Duration = Duration::from_secs(2);
const CANCEL_BUDGET: Duration = Duration::from_secs(2);
const AUTHORITY_BUDGET: Duration = Duration::from_secs(25);
pub struct Relay {
    pub session: String,
    pub ticket: String,
    pub message: String,
    pub text: String,
    pub foreground_generation: u64,
}
/// This interface has no permissive implementation in the product. `submit`
/// reserves exact work; `begin_write` rechecks policy and records Submitted.
/// `written` acknowledges the actual write boundary; `defer` positively revokes
/// a provably unwritten grant. A cancelled/failed call cannot authorize a write.
pub trait Authority: Send + Sync {
    fn observe(&self, _state: Option<(String, bool, u64)>) {}
    fn native_input(&self, _method: &str) {}
    fn native_prompt_accepted(&self) {}
    /// Fail closed unless the caller verifies the exact owned live child.
    fn verify_child(&self, _pid: i32) -> bool {
        false
    }
    fn submit<'a>(&'a self, relay: &'a Relay) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
    fn begin_write<'a>(
        &'a self,
        relay: &'a Relay,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
    fn written<'a>(&'a self, ticket: &'a str) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
    fn defer<'a>(&'a self, ticket: &'a str) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
    fn settle<'a>(
        &'a self,
        ticket: &'a str,
        outcome: Delivery,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
}
// One driver owns this checked clock. Readiness may return to the same
// value; accepted human input and Stop still permanently fence older offers.
struct ForegroundEpoch {
    generation: Option<u64>,
    state: Option<(String, bool)>,
}
impl Default for ForegroundEpoch {
    fn default() -> Self {
        Self {
            generation: Some(0),
            state: None,
        }
    }
}
impl ForegroundEpoch {
    fn observe<A: Authority>(&mut self, bridge: &Bridge, authority: &A, forced: bool) {
        let state = bridge.relay_state();
        if forced || state != self.state {
            self.generation = self.generation.and_then(|value| value.checked_add(1));
            self.state = state;
        }
        authority.observe(self.generation.and_then(|generation| {
            self.state
                .as_ref()
                .map(|(sid, idle)| (sid.clone(), *idle, generation))
        }));
    }
    fn can_relay(&self, bridge: &Bridge, relay: &Relay) -> bool {
        self.generation == Some(relay.foreground_generation) && bridge.can_relay(&relay.session)
    }
}
async fn frame<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    line: &mut Vec<u8>,
) -> io::Result<Option<Value>> {
    loop {
        let bytes = reader.fill_buf().await?;
        if bytes.is_empty() {
            return if line.is_empty() {
                Ok(None)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Incomplete ACP frame",
                ))
            };
        }
        let count = bytes
            .iter()
            .position(|b| *b == b'\n')
            .map(|n| n + 1)
            .unwrap_or(bytes.len());
        if line.len().saturating_add(count) > MAX_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ACP frame exceeds limit",
            ));
        }
        let end = bytes[count - 1] == b'\n';
        line.extend_from_slice(&bytes[..count]);
        reader.consume(count);
        if end {
            let result = serde_json::from_slice(line)
                .map(Some)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "Invalid ACP frame"));
            line.clear();
            return result;
        }
    }
}
async fn write<W: AsyncWrite + Unpin>(writer: &mut W, value: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.len() >= MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ACP frame exceeds limit",
        ));
    }
    bytes.push(b'\n');
    tokio::time::timeout(WRITE_BUDGET, async {
        writer.write_all(&bytes).await?;
        writer.flush().await
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "ACP writer stopped reading"))?
}
fn protocol(_: Invalid) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "ACP protocol refused an uncorrelated frame",
    )
}
async fn stop_owned(child: &mut Child) -> io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    match tokio::time::timeout(Duration::from_millis(500), child.wait()).await {
        Ok(result) => return result.map(|_| ()),
        Err(_) => child.start_kill()?,
    }
    tokio::time::timeout(WRITE_BUDGET, child.wait())
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Owned ACP child did not exit"))??;
    Ok(())
}
async fn effects<W: AsyncWrite + Unpin, A: Authority>(
    out: Vec<Effect>,
    child: &mut Child,
    stdin: &mut Option<tokio::process::ChildStdin>,
    client: &mut W,
    authority: &A,
) -> io::Result<bool> {
    let mut terminate = false;
    let mut failure = None;
    // Receipts are independent of display/permission I/O. A broken writer must
    // never prevent an already-correlated outcome from reaching durable Core.
    for effect in &out {
        if let Effect::Receipt { ticket, outcome } = effect {
            let _ =
                tokio::time::timeout(AUTHORITY_BUDGET, authority.settle(ticket, *outcome)).await;
        }
    }
    for effect in out {
        if failure.is_some() && matches!(effect, Effect::Child(_) | Effect::Client(_)) {
            continue;
        }
        let result = match effect {
            Effect::Child(v) => {
                if !child
                    .id()
                    .is_some_and(|pid| authority.verify_child(pid as i32))
                {
                    Err(io::Error::other("Owned ACP child identity changed"))
                } else if let Some(stdin) = stdin.as_mut() {
                    write(stdin, &v).await
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "Owned ACP stdin is closed",
                    ))
                }
            }
            Effect::Client(v) => write(client, &v).await,
            Effect::Receipt { .. } => Ok(()),
            Effect::TerminateChild => {
                drop(stdin.take());
                terminate = true;
                stop_owned(child).await
            }
        };
        if let Err(error) = result {
            if failure.is_none() {
                failure = Some(error);
            }
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(terminate),
    }
}
fn native_frame<A: Authority>(
    bridge: &mut Bridge,
    incoming: &Value,
    authority: &A,
    epoch: &mut ForegroundEpoch,
) -> io::Result<Vec<Effect>> {
    let accepted = bridge.accepted_prompts();
    let out = bridge.frontend(incoming).map_err(protocol)?;
    authority.native_input(incoming["method"].as_str().unwrap_or(""));
    let prompt_accepted = bridge.accepted_prompts() != accepted;
    if prompt_accepted {
        authority.native_prompt_accepted();
    }
    epoch.observe(
        bridge,
        authority,
        prompt_accepted
            || matches!(
                incoming["method"].as_str(),
                Some("session/cancel" | "session/close")
            ),
    );
    Ok(out)
}
fn child_frame<A: Authority>(
    bridge: &mut Bridge,
    incoming: &Value,
    authority: &A,
    epoch: &mut ForegroundEpoch,
) -> io::Result<Vec<Effect>> {
    let out = bridge.child(incoming).map_err(protocol)?;
    epoch.observe(bridge, authority, false);
    Ok(out)
}
fn cancellation_deadline(bridge: &Bridge, deadline: &mut Option<tokio::time::Instant>) {
    if bridge.cancelling() {
        deadline.get_or_insert_with(|| tokio::time::Instant::now() + CANCEL_BUDGET);
    } else {
        *deadline = None;
    }
}
async fn defer<A: Authority>(authority: &A, ticket: &str) -> io::Result<()> {
    if tokio::time::timeout(AUTHORITY_BUDGET, authority.defer(ticket)).await == Ok(true) {
        Ok(())
    } else {
        Err(io::Error::other(
            "Core did not acknowledge unwritten ACP deferral",
        ))
    }
}
/// The caller launches a validated child with piped stdin/stdout and stderr
/// inherited or discarded (never a pipe left undrained). Only that Child may
/// be stopped; neither a PID lookup nor a process-wide kill is used here.
pub async fn run<R, W, A>(
    mut child: Child,
    frontend: R,
    mut client: W,
    mut relay: mpsc::Receiver<Relay>,
    authority: &A,
) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    A: Authority,
{
    if child.stdin.is_none() || child.stdout.is_none() || child.stderr.is_some() {
        let _ = stop_owned(&mut child).await;
        return Err(io::Error::other(
            "ACP requires piped stdin/stdout and non-piped stderr",
        ));
    }
    if !child
        .id()
        .is_some_and(|pid| authority.verify_child(pid as i32))
    {
        let _ = stop_owned(&mut child).await;
        return Err(io::Error::other("Owned ACP child identity is unavailable"));
    }
    let mut stdin = child.stdin.take();
    let Some(stdout) = child.stdout.take() else {
        let _ = stop_owned(&mut child).await;
        return Err(io::Error::other("ACP child stdout is unavailable"));
    };
    let mut input = BufReader::new(frontend);
    let mut output = BufReader::new(stdout);
    let mut bridge = Bridge::default();
    let mut epoch = ForegroundEpoch::default();
    let mut controls_open = true;
    // Kept outside select futures: cancellation must never lose a partial line.
    let mut input_line = Vec::new();
    let mut output_line = Vec::new();
    let mut deadline = None;
    let mut in_flight: Option<String> = None;
    let mut write_attempted = false;
    let result = async {
        'connection: loop {
            epoch.observe(&bridge, authority, false);
            cancellation_deadline(&bridge, &mut deadline);
            tokio::select! { biased;
                _ = tokio::time::sleep_until(deadline.unwrap_or_else(|| tokio::time::Instant::now() + CANCEL_BUDGET)), if deadline.is_some() => break,
                incoming = frame(&mut input, &mut input_line) => {
                    let Some(incoming) = incoming? else { break; };
                    let out = native_frame(&mut bridge, &incoming, authority, &mut epoch)?;
                    if effects(out, &mut child, &mut stdin, &mut client, authority).await? { break; }
                },
                incoming = frame(&mut output, &mut output_line) => {
                    let Some(incoming) = incoming? else { break; };
                    let out = child_frame(&mut bridge, &incoming, authority, &mut epoch)?;
                    if effects(out, &mut child, &mut stdin, &mut client, authority).await? { break; }
                },
                work = relay.recv(), if controls_open => {
                    let Some(work) = work else { controls_open = false; continue; };
                    in_flight = Some(work.ticket.clone());
                    write_attempted = false;
                    // Full provider-frame preflight precedes even Core's claim.
                    // Every benign foreground transition returns the ticket to
                    // Core rather than terminally consuming an uninserted mail.
                    if !epoch.can_relay(&bridge, &work) || !bridge.relay_fits(&work.session, &work.text) {
                        defer(authority, &work.ticket).await?;
                        in_flight = None;
                        continue;
                    }
                    for phase in 0..2 {
                        if !epoch.can_relay(&bridge, &work) {
                            defer(authority, &work.ticket).await?;
                            in_flight = None;
                            continue 'connection;
                        }
                        let admission = if phase == 0 { authority.submit(&work) } else { authority.begin_write(&work) };
                        let mut admission = Box::pin(tokio::time::timeout(AUTHORITY_BUDGET, admission));
                        let granted = loop {
                            cancellation_deadline(&bridge, &mut deadline);
                            epoch.observe(&bridge, authority, false);
                            tokio::select! { biased;
                                _ = tokio::time::sleep_until(deadline.unwrap_or_else(|| tokio::time::Instant::now() + CANCEL_BUDGET)), if deadline.is_some() => break 'connection,
                                incoming = frame(&mut input, &mut input_line) => {
                                    let Some(incoming) = incoming? else { break 'connection; };
                                    let out = native_frame(&mut bridge, &incoming, authority, &mut epoch)?;
                                    if effects(out, &mut child, &mut stdin, &mut client, authority).await? { break 'connection; }
                                },
                                incoming = frame(&mut output, &mut output_line) => {
                                    let Some(incoming) = incoming? else { break 'connection; };
                                    let out = child_frame(&mut bridge, &incoming, authority, &mut epoch)?;
                                    if effects(out, &mut child, &mut stdin, &mut client, authority).await? { break 'connection; }
                                },
                                granted = &mut admission => break granted.unwrap_or(false),
                            }
                        };
                        // Stop, accepted human work and still-pending config
                        // all win while either Core authorization is in flight.
                        if !granted || !epoch.can_relay(&bridge, &work) {
                            defer(authority, &work.ticket).await?;
                            in_flight = None;
                            continue 'connection;
                        }
                    }
                    if !child.id().is_some_and(|pid| authority.verify_child(pid as i32)) {
                        defer(authority, &work.ticket).await?;
                        in_flight = None;
                        return Err(io::Error::other("Owned ACP child identity changed"));
                    }
                    if !epoch.can_relay(&bridge, &work) {
                        defer(authority, &work.ticket).await?;
                        in_flight = None;
                        continue 'connection;
                    }
                    let out = bridge.relay(&work.session, &work.ticket, &work.message, &work.text).map_err(protocol)?;
                    let mut display = Vec::new();
                    // Write the preflighted prompt and acknowledge that exact
                    // boundary before any fallible display effects. Off waits
                    // for this acknowledgement or an explicit zero-write defer.
                    for effect in out {
                        match effect {
                            Effect::Child(value) => {
                                if !child.id().is_some_and(|pid| authority.verify_child(pid as i32)) {
                                    return Err(io::Error::other("Owned ACP child identity changed"));
                                }
                                write_attempted = true;
                                write(stdin.as_mut().ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "Owned ACP stdin is closed"))?, &value).await?;
                                // Publish the insertion/running snapshot before processing
                                // child replies while Core acknowledges the write boundary.
                                if effects(std::mem::take(&mut display), &mut child, &mut stdin, &mut client, authority).await? { break 'connection; }
                                let mut acknowledgement = Box::pin(tokio::time::timeout(AUTHORITY_BUDGET, authority.written(&work.ticket)));
                                loop {
                                    cancellation_deadline(&bridge, &mut deadline);
                                    epoch.observe(&bridge, authority, false);
                                    tokio::select! { biased;
                                        _ = tokio::time::sleep_until(deadline.unwrap_or_else(|| tokio::time::Instant::now() + CANCEL_BUDGET)), if deadline.is_some() => break 'connection,
                                        incoming = frame(&mut input, &mut input_line) => {
                                            let Some(incoming) = incoming? else { break 'connection; };
                                            let out = native_frame(&mut bridge, &incoming, authority, &mut epoch)?;
                                            if effects(out, &mut child, &mut stdin, &mut client, authority).await? { break 'connection; }
                                        },
                                        incoming = frame(&mut output, &mut output_line) => {
                                            let Some(incoming) = incoming? else { break 'connection; };
                                            let out = child_frame(&mut bridge, &incoming, authority, &mut epoch)?;
                                            if effects(out, &mut child, &mut stdin, &mut client, authority).await? { break 'connection; }
                                        },
                                        acknowledged = &mut acknowledgement => {
                                            acknowledged.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Core did not acknowledge ACP write"))?;
                                            break;
                                        },
                                    }
                                }
                            }
                            other => display.push(other),
                        }
                    }
                    if !write_attempted { return Err(io::Error::other("Authorized ACP work produced no provider frame")); }
                    in_flight = None;
                    if effects(display, &mut child, &mut stdin, &mut client, authority).await? { break; }
                },
            }
        }
        Ok(())
    }.await;
    drop(stdin.take());
    let stopped = stop_owned(&mut child).await;
    // A cancelled HTTP future may already have reserved/granted work. Core
    // records an exact-ticket cancellation tombstone, rejecting delayed grants.
    let deferred = if let Some(ticket) = in_flight.filter(|_| !write_attempted) {
        defer(authority, &ticket).await
    } else {
        Ok(())
    };
    // Every ambiguous active ticket is retired after the actual owned child
    // stops. If Core cannot be reached its durable claim stays in doubt.
    let out = bridge.disconnected();
    let notified = effects(out, &mut child, &mut stdin, &mut client, authority)
        .await
        .map(|_| ());
    result.and(deferred).and(stopped).and(notified)
}
#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
