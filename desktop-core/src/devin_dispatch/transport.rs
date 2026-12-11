//! Bounded I/O for exactly the subprocess the managed helper owns. Neither a
//! frontend JSON frame nor an ACP provider can manufacture a Relay control.
//! Production authority is supplied by the private Core route, never a token
//! carried in the child's arguments or environment.
use super::{
    bridge::Bridge,
    session::{Delivery, Effect, Invalid},
};
use serde_json::Value;
use std::{future::Future, io, pin::Pin, time::Duration};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    process::Child,
    sync::mpsc,
};
const MAX_FRAME: usize = 4 * 1024 * 1024;
const WRITE_BUDGET: Duration = Duration::from_secs(2);
pub struct Relay {
    pub session: String,
    pub ticket: String,
    pub message: String,
    pub text: String,
}
/// This interface has no permissive implementation in the product. `submit`
/// checks the exact live binding/policy/owned child and durably records Core's
/// Submitted transition. A cancelled/failed call cannot authorize a write.
pub trait Authority: Send + Sync {
    fn observe(&self, _state: Option<(String, bool)>) {}
    fn native_input(&self, _method: &str) {}
    fn submit<'a>(&'a self, relay: &'a Relay) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>>;
    fn settle<'a>(
        &'a self,
        ticket: &'a str,
        outcome: Delivery,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;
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
    for effect in out {
        match effect {
            Effect::Child(v) => {
                write(
                    stdin.as_mut().ok_or_else(|| {
                        io::Error::new(io::ErrorKind::BrokenPipe, "Owned ACP stdin is closed")
                    })?,
                    &v,
                )
                .await?
            }
            Effect::Client(v) => write(client, &v).await?,
            Effect::Receipt { ticket, outcome } => {
                let _ =
                    tokio::time::timeout(WRITE_BUDGET, authority.settle(&ticket, outcome)).await;
            }
            Effect::TerminateChild => {
                drop(stdin.take());
                stop_owned(child).await?;
                terminate = true;
            }
        }
    }
    Ok(terminate)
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
    let mut stdin = child.stdin.take();
    let Some(stdout) = child.stdout.take() else {
        let _ = stop_owned(&mut child).await;
        return Err(io::Error::other("ACP child stdout is unavailable"));
    };
    let mut input = BufReader::new(frontend);
    let mut output = BufReader::new(stdout);
    let mut bridge = Bridge::default();
    // One authorization is polled alongside native messages. A person can
    // Stop or close while Core is checking a request; that abandons the
    // authorization future before any provider write.
    let mut pending: Option<Relay> = None;
    let mut controls_open = true;
    // Kept outside select futures: cancellation must never lose a partial line.
    let mut input_line = Vec::new();
    let mut output_line = Vec::new();
    let result=async {
        loop {
            authority.observe(bridge.relay_state());
            if let Some(work)=pending.take() {
                let mut submit=authority.submit(&work);
                let authorized=loop {
                    tokio::select!{biased;
                        incoming=frame(&mut input,&mut input_line)=>{
                            let Some(incoming)=incoming? else{break None;};
                            authority.native_input(incoming["method"].as_str().unwrap_or(""));
                            let cancel=matches!(incoming["method"].as_str(),Some("session/cancel"|"session/close"));
                            let out=bridge.frontend(&incoming).map_err(protocol)?;
                            if effects(out,&mut child,&mut stdin,&mut client,authority).await?{break None;}
                            if cancel{break None;}
                        },
                        incoming=frame(&mut output,&mut output_line)=>{
                            let Some(incoming)=incoming? else{break None;};
                            let out=bridge.child(&incoming).map_err(protocol)?;
                            if effects(out,&mut child,&mut stdin,&mut client,authority).await?{break None;}
                        },
                        granted=&mut submit=>break Some(granted),
                    }
                };
                drop(submit);
                match authorized {
                    Some(true)=>{let out=bridge.relay(&work.session,&work.ticket,&work.message,&work.text).map_err(protocol)?;if effects(out,&mut child,&mut stdin,&mut client,authority).await?{break;}},
                    Some(false)=>{let _=tokio::time::timeout(WRITE_BUDGET,authority.settle(&work.ticket,Delivery::NotSubmitted)).await;},
                    None=>{let _=tokio::time::timeout(WRITE_BUDGET,authority.settle(&work.ticket,Delivery::NotSubmitted)).await;if child.try_wait()?.is_some(){break;}},
                }
                continue;
            }
            tokio::select!{biased;
                incoming=frame(&mut input,&mut input_line)=>{let Some(incoming)=incoming? else{break;};authority.native_input(incoming["method"].as_str().unwrap_or(""));let out=bridge.frontend(&incoming).map_err(protocol)?;if effects(out,&mut child,&mut stdin,&mut client,authority).await?{break;}},
                incoming=frame(&mut output,&mut output_line)=>{let Some(incoming)=incoming? else{break;};let out=bridge.child(&incoming).map_err(protocol)?;if effects(out,&mut child,&mut stdin,&mut client,authority).await?{break;}},
                work=relay.recv(),if controls_open=>{match work{Some(work)=>{if bridge.can_relay(&work.session){pending=Some(work);}else{let _=tokio::time::timeout(WRITE_BUDGET,authority.settle(&work.ticket,Delivery::NotSubmitted)).await;}},None=>controls_open=false}},
            }
        }
        Ok(())
    }.await;
    drop(stdin.take());
    let stopped = stop_owned(&mut child).await;
    // Every ambiguous active ticket is retired after the actual owned child
    // stops. If Core cannot be reached its durable claim stays in doubt.
    let out = bridge.disconnected();
    let notified = effects(out, &mut child, &mut stdin, &mut client, authority)
        .await
        .map(|_| ());
    result.and(stopped).and(notified)
}
#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
