//! Native ACP entry point. The signed Desktop parent starts this process;
//! Core authenticates its socket peer before the bundled child is launched.
use super::{
    api, runtime,
    session::Delivery,
    transport::{self, Authority, Relay},
};
use crate::mcp_settings::Binding;
use agent_relay_node::relay::cli::socket_response;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tokio::sync::{mpsc, watch, Notify};
const BUDGET: Duration = Duration::from_secs(25);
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
}
#[derive(Clone)]
struct Client {
    args: Arguments,
    child: i32,
    foreground: watch::Sender<Option<(String, bool)>>,
    tickets: Arc<Mutex<BTreeMap<String, Ticket>>>,
    settled: Arc<Notify>,
    receipts: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
    stopped: Arc<AtomicBool>,
}
fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
impl Client {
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
        let socket = self.args.socket.clone();
        tokio::task::spawn_blocking(move || {
            let (status, body) =
                socket_response(&socket, "POST", api::ROUTE, &body, BUDGET).ok()?;
            if status != 200 {
                return None;
            }
            let value: Value = serde_json::from_slice(&body).ok()?;
            // Session-socket handlers wrap successful route payloads in data.
            // Never treat a refusal or an unwrapped lookalike as admission.
            if value["ok"] != true || !value["data"].is_object() {
                return None;
            }
            Some(value["data"].clone())
        })
        .await
        .ok()?
    }
    async fn poll(self, tx: mpsc::Sender<Relay>) {
        let mut foreground = self.foreground.subscribe();
        let mut finished = BTreeSet::new();
        loop {
            let state = foreground.borrow_and_update().clone();
            let Some((sid, true)) = state else {
                if foreground.changed().await.is_err() {
                    return;
                }
                continue;
            };
            let response = self.request("poll", Some(&sid), json!({})).await;
            if *foreground.borrow() != Some((sid.clone(), true)) {
                continue;
            }
            let offer = response
                .as_ref()
                .and_then(|v| v["offers"].as_array())
                .and_then(|v| v.first());
            let Some(offer) = offer else {
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            };
            let (Some(delivery), Some(message), Some(text)) = (
                offer["delivery_id"].as_str(),
                offer["message_id"].as_str(),
                offer["text"].as_str(),
            ) else {
                return;
            };
            if finished.contains(delivery) {
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
            let ticket = agent_relay_node::relay::store::random_uuid();
            {
                let Ok(mut tickets) = self.tickets.lock() else {
                    return;
                };
                if tickets.len() >= 256 {
                    return;
                }
                tickets.insert(
                    ticket.clone(),
                    Ticket {
                        session: sid.clone(),
                        delivery: delivery.into(),
                        digest: digest(text),
                        message: message.into(),
                        finished: None,
                    },
                );
            }
            // One outstanding offer. The driver alone decides whether a prompt
            // can enter the native foreground, and calls settle on every path.
            let done = self.settled.notified();
            if tx
                .send(Relay {
                    session: sid,
                    ticket: ticket.clone(),
                    message: message.into(),
                    text: text.into(),
                })
                .await
                .is_err()
            {
                return;
            }
            done.await;
            let outcome = self
                .tickets
                .lock()
                .ok()
                .and_then(|tickets| tickets.get(&ticket).and_then(|t| t.finished));
            match outcome {
                Some((Delivery::NotSubmitted, true)) => {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    continue;
                }
                Some((_, true)) => {}
                _ => return, // No receipt: preserve the durable ambiguity and stop automatic admission.
            }
            // A duplicate offer still has to pass Core's durable claim. Do not
            // manufacture another ticket for a settled/ambiguous submission.
            finished.insert(delivery.to_string());
            if finished.len() >= 256 {
                return;
            }
        }
    }
}
impl Authority for Client {
    fn observe(&self, state: Option<(String, bool)>) {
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
            "session/prompt" => {
                self.stopped.store(false, Ordering::Release);
            }
            _ => {}
        }
    }
    fn submit<'a>(&'a self, relay: &'a Relay) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            let started = std::time::Instant::now();
            let ticket = self
                .tickets
                .lock()
                .ok()
                .and_then(|v| v.get(&relay.ticket).cloned());
            let Some(ticket) = ticket.filter(|t| {
                t.session == relay.session
                    && t.message == relay.message
                    && t.digest == digest(&relay.text)
            }) else {
                return false;
            };
            self.request(
                "submit",
                Some(&ticket.session),
                json!({"ticket":relay.ticket,"delivery_id":ticket.delivery,"digest":ticket.digest}),
            )
            .await
            .is_some_and(|v| v["submitted"] == true)
                && started.elapsed() <= BUDGET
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
                    if let Ok(mut tickets) = client.tickets.lock() {
                        if let Some(t) = tickets.get_mut(&ticket) {
                            t.finished = Some((outcome, ack));
                        }
                    }
                }
                client.settled.notify_one();
            });
            if let Ok(mut receipts) = self.receipts.lock() {
                receipts.push(task);
            }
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
    let Some(runtime) = runtime::locate(std::path::Path::new(&home))
        .filter(|r| r.executable == args.runtime && r.signed())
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
            foreground,
            tickets: Default::default(),
            settled: Default::default(),
            receipts: Default::default(),
            stopped: Default::default(),
        };
        if !client
            .request("bootstrap", None, json!({}))
            .await
            .is_some_and(|v| v["ready"] == true)
        {
            eprintln!("Agent Relay could not verify this Devin connection. Repair it in Settings.");
            return 1;
        }
        let child = tokio::process::Command::new(runtime.executable)
            .args(["acp", "--process-model", "in-process"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .kill_on_drop(true)
            .spawn();
        let Ok(child) = child else {
            eprintln!("Devin could not start the managed ACP connection.");
            return 1;
        };
        client.child = child.id().unwrap_or(0) as i32;
        let (tx, rx) = mpsc::channel(1);
        let poll = tokio::spawn(client.clone().poll(tx));
        let result =
            transport::run(child, tokio::io::stdin(), tokio::io::stdout(), rx, &client).await;
        poll.abort();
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
mod tests {
    use super::*;
    #[cfg(unix)]
    #[tokio::test]
    async fn socket_success_unwraps_the_core_envelope_and_refusals_stay_refused() {
        use std::io::{BufRead, Read, Write};
        use std::os::unix::net::UnixListener;
        for (status, body, expected) in [
            (
                200,
                json!({"ok":true,"data":{"ready":true}}),
                Some(json!({"ready":true})),
            ),
            (
                409,
                json!({"ok":false,"error":{"code":"devin_wake_unavailable"}}),
                None,
            ),
            (200, json!({"ok":false,"data":{"ready":true}}), None),
            (200, json!({"ready":true}), None),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("core.sock");
            let listener = UnixListener::bind(&path).unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = std::io::BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line.trim_end(), "POST /devin/acp HTTP/1.1");
                let mut length = 0;
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
                let mut request = vec![0; length];
                reader.read_exact(&mut request).unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&request).unwrap()["op"],
                    "bootstrap"
                );
                let bytes = serde_json::to_vec(&body).unwrap();
                write!(stream, "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
                stream.write_all(&bytes).unwrap();
            });
            let mut client = client();
            client.args.socket = path;
            assert_eq!(client.request("bootstrap", None, json!({})).await, expected);
            server.join().unwrap();
        }
    }
    fn client() -> Client {
        let (foreground, _) = watch::channel(None);
        Client {
            args: Arguments {
                binding: Binding {
                    site_url: "https://agentrelay.com".into(),
                    workspace_id: "workspace".into(),
                    account_id: "person".into(),
                },
                generation: "generation".into(),
                runtime: "/runtime".into(),
                socket: "/no-such-relay-fixture.sock".into(),
            },
            child: 42,
            foreground,
            tickets: Default::default(),
            settled: Default::default(),
            receipts: Default::default(),
            stopped: Default::default(),
        }
    }
    #[test]
    fn native_stop_suspends_wake_until_the_person_starts_another_turn() {
        let client = client();
        client.observe(Some(("exact-chat".into(), true)));
        assert_eq!(
            *client.foreground.borrow(),
            Some(("exact-chat".into(), true))
        );
        client.native_input("session/cancel");
        client.observe(Some(("exact-chat".into(), true)));
        assert!(client.foreground.borrow().is_none());
        client.native_input("session/request_permission");
        client.observe(Some(("exact-chat".into(), true)));
        assert!(client.foreground.borrow().is_none());
        client.native_input("session/prompt");
        client.observe(Some(("exact-chat".into(), false)));
        assert_eq!(
            *client.foreground.borrow(),
            Some(("exact-chat".into(), false))
        );
        client.observe(Some(("exact-chat".into(), true)));
        assert_eq!(
            *client.foreground.borrow(),
            Some(("exact-chat".into(), true))
        );
    }
    #[tokio::test]
    async fn a_saved_ticket_cannot_authorize_another_chat_message_or_body() {
        let client = client();
        client.tickets.lock().unwrap().insert(
            "ticket".into(),
            Ticket {
                session: "exact-chat".into(),
                delivery: "delivery".into(),
                digest: digest("original"),
                message: "original-message".into(),
                finished: None,
            },
        );
        for (sid, message, text) in [
            ("other-chat", "original-message", "original"),
            ("exact-chat", "other-message", "original"),
            ("exact-chat", "original-message", "changed"),
        ] {
            assert!(
                !client
                    .submit(&Relay {
                        session: sid.into(),
                        ticket: "ticket".into(),
                        message: message.into(),
                        text: text.into()
                    })
                    .await
            );
        }
        assert!(client.receipts.lock().unwrap().is_empty());
    }
    #[test]
    fn managed_arguments_refuse_duplicates_missing_and_nonabsolute_paths() {
        let args: Vec<String> = [
            "--site",
            "https://agentrelay.com",
            "--workspace",
            "workspace",
            "--account",
            "person",
            "--generation",
            "generation",
            "--runtime",
            "/Applications/Devin.app/bin/devin",
            "--socket",
            "/private/session.sock",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert!(arguments(&args).is_some());
        assert!(arguments(&args[..10]).is_none());
        let mut bad = args.clone();
        bad[10] = "--runtime".into();
        assert!(arguments(&bad).is_none());
        let mut bad = args;
        bad[11] = "relative.sock".into();
        assert!(arguments(&bad).is_none());
    }
}
