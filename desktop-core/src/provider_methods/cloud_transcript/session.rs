//! The sessions being followed, one follower each, and their reads from
//! Cloud with the account that opened them.

use super::follow::{Call, Follower, Source};
use super::frames::Frame;
use super::live::{self, Refused};
use super::{fetch, query_for, read_with_retries, segment, session_path_for, Fetched};
use crate::contract::cloud_transcript::{
    CloudTranscriptFollowParams, CloudTranscriptParams, CloudTranscriptUpdate,
};
use agent_relay_node::relay::cloud_session::{self, CloudAccount};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use agent_relay_node::relay::workspace::Secret;
use futures_util::future::BoxFuture;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use tokio::sync::mpsc;

/// The events held for a followed session.
const LIMIT: u32 = 200;
/// The longest content of one event, so a page fits a bridge reply.
const MAX_CONTENT: usize = 16_000;

/// A followed session: one account's, in one sign-in.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Followed {
    site_url: String,
    workspace_id: String,
    user_id: Option<String>,
    sign_in: u64,
    session_id: String,
    source: Option<String>,
}

type Followers = HashMap<Followed, Arc<Follower>>;

static FOLLOWERS: LazyLock<Mutex<Followers>> = LazyLock::new(Default::default);

fn followers() -> MutexGuard<'static, Followers> {
    FOLLOWERS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(in super::super) async fn follow(
    core: &Arc<Core>,
    request: CloudTranscriptFollowParams,
) -> Result<CloudTranscriptUpdate, RpcError> {
    let cloud = &core.plugins.cloud;
    let sign_in = cloud.identity_sync_generation();
    let account = cloud.account().ok_or_else(|| {
        RpcError::new(
            ErrorKind::NotSignedIn,
            "Sign in to Agent Relay Cloud to view this session.",
        )
    })?;
    let session = CloudSession::new(core.clone(), account, sign_in, &request)?;
    session.join().next(request.after.as_deref()).await
}

/// One session on Cloud, read only as the account it was opened with.
struct CloudSession {
    core: Arc<Core>,
    account: CloudAccount,
    followed: Followed,
    /// The session's path below the API base, and its events' query.
    path: String,
    events: String,
}

impl CloudSession {
    fn new(
        core: Arc<Core>,
        account: CloudAccount,
        sign_in: u64,
        request: &CloudTranscriptFollowParams,
    ) -> Result<CloudSession, RpcError> {
        let path = session_path_for(&account.workspace_id, &request.session_id)?;
        let params = CloudTranscriptParams {
            session_id: request.session_id.clone(),
            source: request.source.clone(),
            cursor: None,
            limit: Some(LIMIT),
        };
        let events = format!("{}&maxContent={MAX_CONTENT}", query_for(&path, &params)?);
        let followed = Followed {
            site_url: account.site_url.clone(),
            workspace_id: account.workspace_id.clone(),
            user_id: account.user_id.clone(),
            sign_in,
            session_id: request.session_id.trim().to_string(),
            source: request.source.clone(),
        };
        Ok(CloudSession {
            core,
            account,
            followed,
            path,
            events,
        })
    }

    /// A call on the session's follower, started when there is none.
    fn join(self) -> Call {
        let mut all = followers();
        if let Some(follower) = all.get(&self.followed) {
            return follower.call();
        }
        let follower = Follower::new(LIMIT as usize);
        let call = follower.call();
        all.insert(self.followed.clone(), follower.clone());
        tokio::spawn(async move {
            // Removed however the run ends, so the next call starts afresh.
            let _listed = Listed(self.followed.clone(), follower.clone());
            loop {
                follower.run(&self).await;
                // Under the lock, so no call joins one that is leaving.
                let mut all = followers();
                if follower.idle() || !self.current() {
                    all.remove(&self.followed);
                    return;
                }
            }
        });
        call
    }

    /// The bearer, unless another sign-in took over since. With `refused`,
    /// one Cloud refused, renewed.
    async fn bearer(&self, refused: Option<Secret>) -> Option<Secret> {
        let (site, bearer) = self.core.plugins.cloud.credential(refused).await?;
        (site == self.account.site_url && self.current()).then_some(bearer)
    }

    async fn connect(&self, url: String) -> Result<mpsc::Receiver<Frame>, Refused> {
        let bearer = self.bearer(None).await.ok_or(Refused::NO_ANSWER)?;
        match live::open(url.clone(), bearer.clone()).await {
            Err(refused) if refused.status == Some(401) => {
                let renewed = self.bearer(Some(bearer)).await.ok_or(refused)?;
                live::open(url, renewed).await
            }
            answer => answer,
        }
    }
}

struct Listed(Followed, Arc<Follower>);

impl Drop for Listed {
    fn drop(&mut self) {
        let mut all = followers();
        if all
            .get(&self.0)
            .is_some_and(|held| Arc::ptr_eq(held, &self.1))
        {
            all.remove(&self.0);
        }
    }
}

impl Source for CloudSession {
    fn named(&self) -> Option<&str> {
        let source = self.followed.source.as_deref()?.trim();
        (!source.is_empty()).then_some(source)
    }

    fn current(&self) -> bool {
        let cloud = &self.core.plugins.cloud;
        cloud.account().as_ref() == Some(&self.account)
            && cloud.identity_sync_generation() == self.followed.sign_in
            && !*self.core.shutdown_requested().borrow()
    }

    fn page(&self) -> BoxFuture<'_, Result<Value, RpcError>> {
        Box::pin(read_with_retries(
            |_| async {
                if self.current() {
                    fetch(self.core.plugins.cloud.as_ref(), &self.events).await
                } else {
                    Fetched::Failed(RpcError::new(
                        ErrorKind::NotSignedIn,
                        "The Agent Relay sign-in changed.",
                    ))
                }
            },
            tokio::time::sleep,
        ))
    }

    fn open<'a>(
        &'a self,
        source: &'a str,
        cursor: Option<&'a str>,
    ) -> BoxFuture<'a, Result<mpsc::Receiver<Frame>, Refused>> {
        let base = cloud_session::api_base(&self.account.site_url);
        Box::pin(self.connect(format!("{base}{}", live_query(&self.path, source, cursor))))
    }
}

fn live_query(path: &str, source: &str, cursor: Option<&str>) -> String {
    let mut query = format!(
        "{path}/live?source={}&maxContent={MAX_CONTENT}",
        segment(source)
    );
    if let Some(cursor) = cursor {
        query.push_str("&cursor=");
        query.push_str(&segment(cursor));
    }
    query
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_live_stream_is_asked_for_by_source_and_cursor() {
        assert_eq!(
            live_query("/p", "a b", None),
            "/p/live?source=a%20b&maxContent=16000"
        );
        let resumed = live_query("/p", "claude", Some("b96s1:x+/=&y"));
        let url = url::Url::parse(&format!("https://x{resumed}")).unwrap();
        let cursor = url
            .query_pairs()
            .find(|(name, _)| name == "cursor")
            .unwrap();
        assert_eq!(cursor.1, "b96s1:x+/=&y");
    }
}
