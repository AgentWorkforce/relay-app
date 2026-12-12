//! The browser's return traded for a renewable session, against a local
//! Cloud: the renewable session when Cloud trades it, and otherwise an
//! ended attempt that says why and keeps nothing.
use super::*;
use crate::account::login_start::tests::{test_account_at, TestAccount};
use crate::history::cloud::tests::{read_http_request, write_http_response};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const HANDOFF: &str = "synthetic-handoff-token";

/// A Cloud that answers the one exchange with `status` and `body`, and
/// hands back the request it read: its line, bearer and body.
fn cloud_answering(
    status: &'static str,
    body: Value,
) -> (String, std::thread::JoinHandle<(String, String, String)>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (line, headers, request) = read_http_request(&mut stream);
        write_http_response(&mut stream, status, &body.to_string());
        let bearer = headers.get("authorization").cloned().unwrap_or_default();
        (line, bearer, request)
    });
    (site, server)
}

/// A site nothing listens on.
fn closed_site() -> String {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    site
}

/// Runs a browser sign-in's return on `site` to the end of the exchange.
fn returned(site: String) -> (Result<CloudSession, LoginError>, String, TestAccount) {
    let test = test_account_at(site.clone());
    let (session, verifier) = test.runtime.block_on(async {
        let login = BrowserLogin::bind().await.unwrap();
        let verifier = login.verifier().expose().to_string();
        let callback = format!(
            "{}?access_token={HANDOFF}&api_url={site}/cloud",
            login.redirect_uri()
        );
        let browser = async {
            let url = url::Url::parse(&callback).unwrap();
            let mut stream =
                tokio::net::TcpStream::connect((url.host_str().unwrap(), url.port().unwrap()))
                    .await
                    .unwrap();
            let target = format!("{}?{}", url.path(), url.query().unwrap());
            stream
                .write_all(format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                .await
                .unwrap();
            let mut answer = Vec::new();
            let _ = stream.read_to_end(&mut answer).await;
        };
        let (session, _) = tokio::join!(test.account.browser_session(&login, &site), browser);
        (session, verifier)
    });
    (session, verifier, test)
}

fn ended_without_a_session(
    result: Result<CloudSession, LoginError>,
    verifier: &str,
    test: &TestAccount,
    message: &str,
) {
    let error = result.expect_err("the attempt ends");
    assert_eq!(error.state, "error");
    assert_eq!(error.message, message);
    assert!(!error.message.contains(HANDOFF));
    assert!(!error.message.contains(verifier));
    assert!(test.account.load_session().is_none());
}

#[test]
fn a_traded_return_is_a_renewable_session() {
    let (site, cloud) = cloud_answering(
        "200 OK",
        json!({"accessToken": "synthetic-access", "refreshToken": "synthetic-refresh",
               "accessTokenExpiresAt": "2099-01-01T00:00:00Z"}),
    );
    let (session, verifier, _run) = returned(site.clone());
    let session = session.unwrap();
    assert_eq!(session.access_token.expose(), "synthetic-access");
    assert_eq!(session.refresh_token.unwrap().expose(), "synthetic-refresh");
    assert_eq!(session.site_url, site);
    let (line, bearer, body) = cloud.join().unwrap();
    assert!(line.starts_with("POST /cloud/api/v1/auth/desktop/session "));
    assert_eq!(bearer, format!("Bearer {HANDOFF}"));
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["codeVerifier"], verifier);
}

#[test]
fn a_refused_exchange_ends_the_attempt() {
    let (site, cloud) = cloud_answering("500 Internal Server Error", json!({"error": "down"}));
    let (result, verifier, test) = returned(site);
    ended_without_a_session(
        result,
        &verifier,
        &test,
        "Agent Relay refused to finish this sign-in (HTTP 500). Try again.",
    );
    cloud.join().unwrap();
}

#[test]
fn a_denied_exchange_ends_the_attempt() {
    let (site, cloud) = cloud_answering(
        "401 Unauthorized",
        json!({"error": format!("bad handoff {HANDOFF}")}),
    );
    let (result, verifier, test) = returned(site);
    ended_without_a_session(
        result,
        &verifier,
        &test,
        "Agent Relay refused to finish this sign-in. Try again.",
    );
    cloud.join().unwrap();
}

#[test]
fn an_unreachable_exchange_ends_the_attempt() {
    let (result, verifier, test) = returned(closed_site());
    ended_without_a_session(
        result,
        &verifier,
        &test,
        "Agent Relay could not be reached to finish signing in. Check your connection and try again.",
    );
}

#[test]
fn an_exchange_without_a_refresh_token_ends_the_attempt() {
    let (site, cloud) = cloud_answering("200 OK", json!({"accessToken": "synthetic-access"}));
    let (result, verifier, test) = returned(site);
    ended_without_a_session(
        result,
        &verifier,
        &test,
        "Agent Relay did not return a renewable session, so sign-in did not finish. Try again.",
    );
    cloud.join().unwrap();
}
