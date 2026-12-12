//! Authenticate the server on the very stream carrying the request.
use super::super::{
    api,
    runtime::{LiveEvidence, LiveProcess, Role, SystemEvidence},
};
use agent_relay_node::relay::{
    peer::{self, PeerCredentials},
    transport::CoreStream,
};
use serde_json::Value;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) struct Server {
    executable: PathBuf,
    file: Option<crate::executable_identity::ExecutableIdentity>,
    uid: u32,
    pinned: Mutex<Option<LiveProcess>>,
}
impl Server {
    pub(super) fn alive(&self) -> bool {
        let Ok(pinned) = self.pinned.lock() else {
            return false;
        };
        pinned
            .as_ref()
            .is_some_and(|identity| identity.verify(identity.pid()))
    }
    pub(super) fn current() -> Option<Self> {
        let started = crate::executable_identity::StartedExecutable::current()?;
        if started.replaced() {
            return None;
        }
        Some(Self::new(started.path().into(), peer::current_uid()))
    }
    fn new(executable: PathBuf, uid: u32) -> Self {
        let file = crate::executable_identity::ExecutableIdentity::of(&executable);
        Self {
            executable,
            file,
            uid,
            pinned: Mutex::new(None),
        }
    }
    fn verify(&self, peer: &PeerCredentials, evidence: &dyn LiveEvidence) -> bool {
        if peer.uid != self.uid {
            return false;
        }
        if self.file.is_none() || evidence.file(&self.executable) != self.file {
            return false;
        }
        let Some(pid) = peer.pid else {
            return false;
        };
        let Ok(mut pinned) = self.pinned.lock() else {
            return false;
        };
        if let Some(identity) = pinned.as_ref() {
            return identity.verify_with(evidence, pid);
        }
        let Some(identity) = LiveProcess::capture(
            evidence,
            pid,
            self.uid,
            None,
            &self.executable,
            Role::Server,
        ) else {
            return false;
        };
        *pinned = Some(identity);
        true
    }
}
pub(super) async fn request(
    path: &Path,
    body: &[u8],
    server: &Server,
    budget: Duration,
) -> io::Result<Value> {
    tokio::time::timeout(
        budget,
        exchange(path, body, server, &SystemEvidence::default()),
    )
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Agent Relay server timed out"))?
}
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Agent Relay server identity could not be verified",
    )
}
async fn exchange(
    path: &Path,
    body: &[u8],
    server: &Server,
    evidence: &dyn LiveEvidence,
) -> io::Result<Value> {
    let mut stream = CoreStream::connect(path).await?;
    let peer = stream.peer_credentials()?;
    if !server.verify(&peer, evidence) {
        return Err(invalid());
    }
    let header = format!("POST {} HTTP/1.1\r\nHost: relay\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", api::ROUTE, body.len());
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    let bytes = read_response(&mut stream).await?;
    verified_payload(server, evidence, &peer, &bytes)
}
fn verified_payload(
    server: &Server,
    evidence: &dyn LiveEvidence,
    peer: &PeerCredentials,
    bytes: &[u8],
) -> io::Result<Value> {
    // The peer of this connected stream is immutable. Preserve the kernel
    // credentials captured before sending: macOS can stop reporting the PID
    // after the server closes its response. Recheck that exact process's live
    // seal, installed image and birth after I/O, without opening another stream.
    if !server.verify(peer, evidence) {
        return Err(invalid());
    }
    let value: Value = serde_json::from_slice(bytes).map_err(io::Error::other)?;
    if value["ok"] != true || !value["data"].is_object() {
        return Err(io::Error::other("Agent Relay refused automatic wake-up"));
    }
    Ok(value["data"].clone())
}

async fn read_response(stream: &mut CoreStream) -> io::Result<Vec<u8>> {
    // The private Core socket always uses a bounded Content-Length response.
    // Avoid an unbounded read-to-EOF or a second authentication connection.
    let mut bytes = Vec::new();
    let header_end = loop {
        if let Some(at) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
            break at + 4;
        }
        if bytes.len() >= 16 * 1024 {
            return Err(io::Error::other(
                "Agent Relay response header exceeds limit",
            ));
        }
        let mut part = [0; 1024];
        let count = stream.read(&mut part).await?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        bytes.extend_from_slice(&part[..count]);
    };
    let headers = std::str::from_utf8(&bytes[..header_end]).map_err(io::Error::other)?;
    let length = response_length(headers)?;
    if bytes.len() > header_end + length {
        return Err(io::Error::other("Trailing Agent Relay response data"));
    }
    let received = bytes.len() - header_end;
    bytes.resize(header_end + length, 0);
    stream
        .read_exact(&mut bytes[header_end + received..])
        .await?;
    Ok(bytes.split_off(header_end))
}
fn response_length(headers: &str) -> io::Result<usize> {
    let mut lines = headers.split("\r\n");
    let mut status = lines.next().unwrap_or("").split_whitespace();
    if status.next() != Some("HTTP/1.1") || status.next() != Some("200") {
        return Err(io::Error::other("Agent Relay refused automatic wake-up"));
    }
    let mut length = None;
    for line in lines.filter(|line| !line.is_empty()) {
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| io::Error::other("Invalid Agent Relay response header"))?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(io::Error::other(
                "Unsupported Agent Relay response encoding",
            ));
        }
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(io::Error::other("Duplicate Agent Relay response length"));
            }
            length = Some(value.trim().parse::<usize>().map_err(io::Error::other)?);
        }
    }
    let length = length
        .filter(|n| *n <= 4 * 1024 * 1024)
        .ok_or_else(|| io::Error::other("Invalid Agent Relay response length"))?;
    Ok(length)
}

#[cfg(test)]
#[path = "socket_tests.rs"]
mod tests;
