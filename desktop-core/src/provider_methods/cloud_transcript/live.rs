//! One connection to Cloud's live stream of a session
//! (`GET …/reflex/sessions/:id/live`), read on a blocking thread.

use super::frames::{Frame, Parser};
use agent_relay_node::relay::workspace::Secret;
use agent_relay_node::relay::{cf_access, cloud_http, websocket_tls};
use std::io::Read;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Longer than the pause between two keep-alives.
const SILENCE: Duration = Duration::from_secs(20);
/// A stream carries content for about 30 seconds, then asks for a renewal.
const LONGEST: Duration = Duration::from_secs(90);

/// Why no stream opened.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Refused {
    /// The status, or `None` when nothing answered.
    pub(super) status: Option<u16>,
    pub(super) retry_after: Option<Duration>,
}

impl Refused {
    pub(super) const NO_ANSWER: Refused = Refused {
        status: None,
        retry_after: None,
    };
}

/// Opens the stream at `url`. Its frames arrive on the receiver, which
/// closes when the connection does; dropping it ends the connection.
pub(super) async fn open(url: String, bearer: Secret) -> Result<mpsc::Receiver<Frame>, Refused> {
    let (opened, answer) = oneshot::channel();
    let (frames, receiver) = mpsc::channel(32);
    tokio::task::spawn_blocking(move || match connect(&url, &bearer) {
        Ok(reader) => {
            if opened.send(Ok(())).is_ok() {
                forward(reader, &frames);
            }
        }
        Err(refused) => {
            let _ = opened.send(Err(refused));
        }
    });
    answer.await.unwrap_or(Err(Refused::NO_ANSWER))?;
    Ok(receiver)
}

fn connect(url: &str, bearer: &Secret) -> Result<impl Read, Refused> {
    if !cloud_http::sendable(url) || !websocket_tls::platform_root_environment_is_safe() {
        return Err(Refused::NO_ANSWER);
    }
    // No redirect is followed, so the bearer stays with the site.
    let request = ureq::AgentBuilder::new()
        .tls_config(websocket_tls::client_config())
        .redirects(0)
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout_read(SILENCE)
        .timeout_write(CONNECT_TIMEOUT)
        .build()
        .get(url)
        .set("Accept", "text/event-stream")
        .set("Authorization", &format!("Bearer {}", bearer.expose()))
        .set(
            "User-Agent",
            &format!("AgentRelayDesktop/{}", agent_relay_node::VERSION),
        );
    let request = cf_access::hops::with_headers(request, cf_access::config(), url);
    match request.call() {
        Ok(response) if is_stream(&response) => Ok(response.into_reader()),
        Ok(response) | Err(ureq::Error::Status(_, response)) => Err(refusal(&response)),
        Err(ureq::Error::Transport(_)) => Err(Refused::NO_ANSWER),
    }
}

fn is_stream(response: &ureq::Response) -> bool {
    response.status() == 200
        && response
            .content_type()
            .eq_ignore_ascii_case("text/event-stream")
}

/// A refusal's status and the whole seconds its `Retry-After` asks for.
fn refusal(response: &ureq::Response) -> Refused {
    Refused {
        status: Some(response.status()),
        retry_after: response
            .header("Retry-After")
            .and_then(|value| value.trim().parse().ok())
            .map(Duration::from_secs),
    }
}

/// Sends each frame until the stream closes, misbehaves or is not wanted.
fn forward(mut reader: impl Read, frames: &mpsc::Sender<Frame>) {
    let opened = Instant::now();
    let (mut parser, mut bytes, mut read) = (Parser::default(), [0; 16 * 1024], Vec::new());
    while !frames.is_closed() && opened.elapsed() < LONGEST {
        let count = match reader.read(&mut bytes) {
            Ok(count) if count > 0 => count,
            _ => return,
        };
        let parsed = parser.push(&bytes[..count], &mut read);
        for frame in read.drain(..) {
            if frames.blocking_send(frame).is_err() {
                return;
            }
        }
        if parsed.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// A server that answers one request with `answer`, and what it was sent.
    fn serve(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/live?source=claude",
            listener.local_addr().unwrap()
        );
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8(request).unwrap()
        });
        (url, served)
    }

    #[tokio::test]
    async fn a_stream_is_read_until_it_closes() {
        let (url, served) = serve(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\n\
             event: ready\ndata: {}\n\n: ping\n\nevent: end\ndata: {\"reason\":\"renew\"}\n\n",
        );
        let mut frames = open(url, Secret::new("sh_at_test".to_string()))
            .await
            .unwrap();
        assert_eq!(frames.recv().await, Some(Frame::Ready));
        let end = Frame::End {
            renew: true,
            cursor: None,
        };
        assert_eq!(frames.recv().await, Some(end));
        assert_eq!(frames.recv().await, None);
        let request = served.join().unwrap().to_ascii_lowercase();
        assert!(request.contains("authorization: bearer sh_at_test"));
        assert!(request.contains("accept: text/event-stream"));
    }

    #[tokio::test]
    async fn a_refusal_carries_its_status_and_wait() {
        for (answer, status, wait) in [
            (
                "HTTP/1.1 503 Busy\r\nRetry-After: 5\r\nContent-Length: 0\r\n\r\n",
                503,
                Some(5),
            ),
            ("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n", 404, None),
            // A page that is not a stream, or a redirect, is not followed.
            (
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 2\r\n\r\nhi",
                200,
                None,
            ),
            (
                "HTTP/1.1 302 Found\r\nLocation: /in\r\nContent-Length: 0\r\n\r\n",
                302,
                None,
            ),
        ] {
            let (url, served) = serve(answer);
            let refused = open(url, Secret::new("t".to_string())).await.unwrap_err();
            served.join().unwrap();
            assert_eq!(refused.status, Some(status));
            assert_eq!(refused.retry_after, wait.map(Duration::from_secs));
        }
        let plain = open(
            "http://example.com/live".into(),
            Secret::new("t".to_string()),
        )
        .await;
        assert_eq!(plain.unwrap_err(), Refused::NO_ANSWER);
    }
}
