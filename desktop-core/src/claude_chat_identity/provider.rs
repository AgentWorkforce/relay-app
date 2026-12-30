//! Bounded, authenticated reads of the provider's native Chat record.
//!
//! Only two fixed endpoints on `api.anthropic.com` are read: the OAuth
//! profile, to bind the selected Claude login to its organization, and one
//! native session's event page, which `evidence::inspect` searches for a
//! receipt. Redirects are disabled, bodies are size-capped and never logged,
//! and requests time out. The Claude login is applied through [`Login`],
//! implemented beside Claude Code's existing quiet credential loader, so no
//! token or credential parsing exists here. No app cookie or desktop login
//! is read. Nothing runs unless Claude cloud sessions are on and the
//! default `~/.claude` folder is shared.
//!
//! An incomplete page is never a negative or unique-source conclusion: it
//! answers [`Witnessed::Incomplete`], not "absent" and not a witness.
use super::evidence::{inspect, Expected, Refusal as EvidenceRefusal, Witness};
use serde_json::Value;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

const API: &str = "https://api.anthropic.com";
const PROFILE: &str = "/api/oauth/profile";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const OAUTH_BETA: &str = "oauth-2025-04-20";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_PROFILE: u64 = 64 << 10;
/// Matches `evidence::MAX_BYTES`.
const MAX_EVENTS_PAGE: u64 = 16 << 20;
const PAGE_LIMIT: u32 = 1000;
const MAX_CURSOR: usize = 1024;

/// The selected Claude Code login, as Core's existing loader holds it.
/// Implemented next to that loader so the token never leaves it.
pub(crate) trait Login: Send + Sync {
    /// Add this login's `Authorization` header to `request`.
    fn authorize(&self, request: ureq::Request) -> ureq::Request;
    /// A digest that changes when the login changes; used as a fence.
    fn fingerprint(&self) -> [u8; 32];
}

/// The provider account the login belongs to, from the profile endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProviderAccount {
    pub account: String,
    pub organization: String,
    pub login: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Claude cloud sessions are off, or the default folder is not shared.
    NotOptedIn,
    /// The provider refused the login (401/403).
    Unauthorized,
    RateLimited,
    /// Network failure, timeout, redirect or another status.
    Unavailable,
    /// The response exceeded its byte bound.
    Limit,
    /// The response was not the expected shape, or an input was invalid.
    Invalid,
    /// The login changed between reads.
    LoginChanged,
    /// The native evidence refused (conflict, ambiguity or mismatch).
    Evidence(EvidenceRefusal),
}

/// One events page and whether it is the whole record.
pub(crate) struct Page {
    pub bytes: Vec<u8>,
    pub complete: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Witnessed {
    /// The receipt was found in exactly this native Chat's complete record.
    Found(Witness),
    /// The complete record does not (yet) hold the receipt: keep waiting
    /// within the queued call's deadline. Never a conclusion about another
    /// source.
    Waiting,
    /// The record has more pages than one bounded read; no conclusion.
    Incomplete,
}

pub(crate) struct Reader {
    agent: ureq::Agent,
    base: String,
    opted_in: Arc<dyn Fn() -> bool + Send + Sync>,
}

fn id(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .map(str::to_owned)
}

/// A native session ID as the provider issues it.
pub(crate) fn session_valid(session: &str) -> bool {
    session.starts_with("cse_")
        && session.len() <= 128
        && session[4..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && session.len() > 4
}

/// A cursor as the native events endpoint issues it: a nonempty, bounded,
/// printable token. Anything else is an unsupported shape.
fn cursor(value: &Value) -> Option<&str> {
    value.as_str().filter(|c| {
        !c.is_empty() && c.len() <= MAX_CURSOR && c.bytes().all(|b| b.is_ascii_graphic())
    })
}

/// The native range contract (provider-sources
/// `remote/claude_web/native/range.rs`): a page is `{data, resume_cursor}`
/// with a nonempty bounded `resume_cursor`. It is the whole record only when
/// it holds fewer than [`PAGE_LIMIT`] events, `has_more` is not true and no
/// `next_cursor` is present. A full page without a next cursor is incomplete,
/// not complete. A missing or malformed cursor, a non-boolean `has_more` or
/// an over-long page refuses; paging parameters are never guessed.
fn range(value: &Value) -> Result<bool, Refusal> {
    let data = value["data"].as_array().ok_or(Refusal::Invalid)?;
    if data.len() > PAGE_LIMIT as usize {
        return Err(Refusal::Invalid);
    }
    cursor(&value["resume_cursor"]).ok_or(Refusal::Invalid)?;
    let more = match value.get("has_more") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(more)) => *more,
        Some(_) => return Err(Refusal::Invalid),
    };
    let next = match value.get("next_cursor") {
        None | Some(Value::Null) => false,
        Some(next) => {
            cursor(next).ok_or(Refusal::Invalid)?;
            true
        }
    };
    Ok(data.len() < PAGE_LIMIT as usize && !more && !next)
}

impl Reader {
    /// The production reader: fixed host, redirects off. Consent is Claude
    /// cloud sessions turned on AND the default `~/.claude` folder shared,
    /// in this process's environment.
    pub fn new() -> Self {
        Self::consented(Arc::new(
            agent_relay_node::relay::claude_dirs::cloud_sessions_shared_here,
        ))
    }

    /// The production reader with Core's own consent check, for example
    /// `claude_dirs::cloud_sessions_shared` over Core's configured env and
    /// home. The host stays fixed.
    pub fn consented(shared: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self::with(API.to_owned(), shared)
    }

    fn with(base: String, opted_in: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self {
            agent: ureq::AgentBuilder::new()
                .redirects(0)
                .timeout(TIMEOUT)
                .try_proxy_from_env(true)
                .build(),
            base,
            opted_in,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(base: String, opted_in: bool) -> Self {
        Self::with(base, Arc::new(move || opted_in))
    }

    fn get(
        &self,
        login: &dyn Login,
        path: &str,
        organization: Option<&str>,
        max: u64,
    ) -> Result<Vec<u8>, Refusal> {
        if !(self.opted_in)() {
            return Err(Refusal::NotOptedIn);
        }
        let mut request = self
            .agent
            .get(&format!("{}{path}", self.base))
            .set("anthropic-version", ANTHROPIC_VERSION)
            .set("anthropic-beta", OAUTH_BETA)
            .set("Accept", "application/json");
        if let Some(organization) = organization {
            request = request.set("x-organization-uuid", organization);
        }
        let response = login
            .authorize(request)
            .call()
            .map_err(|error| match error {
                ureq::Error::Status(401 | 403, _) => Refusal::Unauthorized,
                ureq::Error::Status(429, _) => Refusal::RateLimited,
                _ => Refusal::Unavailable,
            })?;
        if response.status() != 200 {
            return Err(Refusal::Unavailable);
        }
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(max + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Refusal::Unavailable)?;
        if bytes.len() as u64 > max {
            return Err(Refusal::Limit);
        }
        Ok(bytes)
    }

    /// Bind the login to its provider account and organization.
    pub fn profile(&self, login: &dyn Login) -> Result<ProviderAccount, Refusal> {
        let fingerprint = login.fingerprint();
        let bytes = self.get(login, PROFILE, None, MAX_PROFILE)?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| Refusal::Invalid)?;
        let account = id(&value["account"]["uuid"]).ok_or(Refusal::Invalid)?;
        let organization = id(&value["organization"]["uuid"]).ok_or(Refusal::Invalid)?;
        if login.fingerprint() != fingerprint {
            return Err(Refusal::LoginChanged);
        }
        Ok(ProviderAccount {
            account,
            organization,
            login: fingerprint,
        })
    }

    /// One bounded page of a native session's events, read in the bound
    /// organization. `complete` follows [`range`]; an unsupported page shape
    /// refuses.
    pub fn events(
        &self,
        login: &dyn Login,
        account: &ProviderAccount,
        session: &str,
    ) -> Result<Page, Refusal> {
        if !session_valid(session) {
            return Err(Refusal::Invalid);
        }
        if login.fingerprint() != account.login {
            return Err(Refusal::LoginChanged);
        }
        let path = format!("/v1/code/sessions/{session}/events?limit={PAGE_LIMIT}");
        let bytes = self.get(login, &path, Some(&account.organization), MAX_EVENTS_PAGE)?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| Refusal::Invalid)?;
        let complete = range(&value)?;
        if login.fingerprint() != account.login {
            return Err(Refusal::LoginChanged);
        }
        Ok(Page { bytes, complete })
    }

    /// Read `expected.session` and look for the queued call's receipt.
    /// `expected` must come from the locally queued call and a locally
    /// discovered, registered native Chat; never from MCP arguments.
    pub fn witness(
        &self,
        login: &dyn Login,
        account: &ProviderAccount,
        expected: &Expected<'_>,
    ) -> Result<Witnessed, Refusal> {
        let page = self.events(login, account, expected.session)?;
        if !page.complete {
            return Ok(Witnessed::Incomplete);
        }
        match inspect(&page.bytes, expected) {
            Ok(Some(witness)) => Ok(Witnessed::Found(witness)),
            Ok(None) => Ok(Witnessed::Waiting),
            Err(refusal) => Err(Refusal::Evidence(refusal)),
        }
    }
}

/// The receipt must be located in exactly one of the registered native
/// Chats. Reads every candidate; any incomplete or failed read means no
/// conclusion, and a receipt in two sources is ambiguous.
pub(crate) fn locate<'a>(
    reader: &Reader,
    login: &dyn Login,
    account: &ProviderAccount,
    candidates: impl IntoIterator<Item = Expected<'a>>,
) -> Result<Witnessed, Refusal> {
    let mut found = None;
    let mut incomplete = false;
    for expected in candidates {
        match reader.witness(login, account, &expected)? {
            Witnessed::Found(witness) => {
                if found.is_some() {
                    return Err(Refusal::Evidence(EvidenceRefusal::AmbiguousReceipt));
                }
                found = Some(witness);
            }
            Witnessed::Incomplete => incomplete = true,
            Witnessed::Waiting => {}
        }
    }
    Ok(match (found, incomplete) {
        (_, true) => Witnessed::Incomplete,
        (Some(witness), false) => Witnessed::Found(witness),
        (None, false) => Witnessed::Waiting,
    })
}

#[cfg(test)]
#[path = "transport/provider_tests.rs"]
mod tests;
