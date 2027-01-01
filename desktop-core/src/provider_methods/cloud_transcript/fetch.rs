//! Credentials may finish rotating after the response deadline; content work may not start then.
use super::*;
use crate::account::Account;
use agent_relay_node::relay::cloud_session::CloudAccount;
use agent_relay_node::relay::workspace::Secret;
pub(super) struct Scope {
    account: CloudAccount,
    generation: u64,
    core: std::sync::Weak<Core>,
}
impl Scope {
    pub(super) fn capture(
        account: &Account,
        core: std::sync::Weak<Core>,
    ) -> Result<Self, RpcError> {
        Ok(Self {
            account: account
                .account()
                .ok_or_else(|| overview_error(CloudError::SignedOut))?,
            generation: account.identity_sync_generation(),
            core,
        })
    }
    pub(super) fn check(&self, account: &Account) -> Result<(), RpcError> {
        if self.core.upgrade().is_none()
            || account.account().as_ref() != Some(&self.account)
            || account.identity_sync_generation() != self.generation
        {
            Err(overview_error(CloudError::SignedOut))
        } else {
            Ok(())
        }
    }
}
pub(super) async fn fetch(
    account: &Account,
    scope: &Scope,
    query: &str,
    budget: &Budget,
) -> Fetched {
    match attempt(account, scope, query, budget).await {
        Ok(value) => value,
        Err(error) => Fetched::Failed(error),
    }
}
async fn credential(
    account: &Account,
    scope: &Scope,
    budget: &Budget,
    refused: Option<Secret>,
) -> Result<(String, Secret), RpcError> {
    budget.check()?;
    scope.check(account)?;
    budget.check()?;
    // Do not cancel this await: refresh tokens rotate and must be persisted.
    let result = account.pinned_credential_result(refused).await;
    budget.check()?;
    scope.check(account)?;
    let (site, bearer) = result.map_err(overview_error)?;
    if site != scope.account.site_url {
        return Err(overview_error(CloudError::SignedOut));
    }
    Ok((site, bearer))
}
fn send(
    site: &str,
    bearer: &Secret,
    query: &str,
    budget: &Budget,
) -> Result<cloud_http::Answer, RpcError> {
    let timeout = budget.remaining()?.min(cloud_session::REQUEST_TIMEOUT);
    // Already on the bounded blocking lane: no second blocking-pool queue.
    let answer = cloud_http::send_blocking(
        "GET",
        &format!("{}{query}", cloud_session::api_base(site)),
        Some(bearer.expose()),
        None,
        timeout,
    )
    .map_err(|error| overview_error(CloudError::from(error)))?;
    budget.check()?;
    Ok(answer)
}
async fn attempt(
    account: &Account,
    scope: &Scope,
    query: &str,
    budget: &Budget,
) -> Result<Fetched, RpcError> {
    let result = attempt_with(
        |refused| credential(account, scope, budget, refused),
        |site, bearer| std::future::ready(send(&site, &bearer, query, budget)),
        budget,
    )
    .await?;
    scope.check(account)?;
    Ok(result)
}
async fn attempt_with<A, AF, S, SF>(
    mut auth: A,
    mut send: S,
    budget: &Budget,
) -> Result<Fetched, RpcError>
where
    A: FnMut(Option<Secret>) -> AF,
    AF: std::future::Future<Output = Result<(String, Secret), RpcError>>,
    S: FnMut(String, Secret) -> SF,
    SF: std::future::Future<Output = Result<cloud_http::Answer, RpcError>>,
{
    budget.check()?;
    let first = auth(None).await;
    budget.check()?;
    let (site, bearer) = first?;
    let mut answer = send(site, bearer.clone()).await?;
    budget.check()?;
    if answer.status == 401 {
        let renewed = auth(Some(bearer)).await;
        budget.check()?;
        let (site, bearer) = renewed?;
        answer = send(site, bearer).await?;
        budget.check()?;
    }
    let retry_after = answer.retry_after_secs.map(Duration::from_secs);
    Ok(classify(&answer, retry_after))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test(start_paused = true)]
    async fn one_renewal_and_second_get_share_the_original_deadline() {
        let budget = Budget::new();
        let mut auths = 0;
        let mut sends = 0;
        let got = attempt_with(
            |refused| {
                auths += 1;
                async move {
                    if refused.is_some() {
                        tokio::time::sleep(Duration::from_secs(10)).await;
                    }
                    Ok(("synthetic".into(), Secret::new("synthetic")))
                }
            },
            |_, _| {
                sends += 1;
                let first = sends == 1;
                async move {
                    tokio::time::sleep(Duration::from_secs(if first { 5 } else { 10 })).await;
                    Ok(cloud_http::Answer {
                        status: if first { 401 } else { 200 },
                        body: json!({"events":[]}),
                        retry_after_secs: None,
                    })
                }
            },
            &budget,
        )
        .await
        .unwrap();
        assert!(matches!(got, Fetched::Page(_)));
        assert_eq!((auths, sends), (2, 2));
        assert_eq!(budget.remaining().unwrap(), Duration::from_secs(2));
    }
    #[tokio::test(start_paused = true)]
    async fn a_completed_late_renewal_does_not_start_the_second_get() {
        let budget = Budget::new();
        let mut auths = 0;
        let mut sends = 0;
        let result = attempt_with(
            |refused| {
                auths += 1;
                async move {
                    if refused.is_some() {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    }
                    Ok(("synthetic".into(), Secret::new("synthetic")))
                }
            },
            |_, _| {
                sends += 1;
                async {
                    tokio::time::sleep(Duration::from_secs(26)).await;
                    Ok(cloud_http::Answer {
                        status: 401,
                        body: Value::Null,
                        retry_after_secs: None,
                    })
                }
            },
            &budget,
        )
        .await;
        assert!(result.is_err());
        assert_eq!((auths, sends), (2, 1));
    }
    #[tokio::test]
    async fn rejected_and_unreachable_auth_do_not_get_opaque_fallback_retries() {
        for error in [CloudError::Rejected, CloudError::Unreachable] {
            let expected = overview_error(error);
            let message = expected.message.clone();
            let mut sends = 0;
            let result = attempt_with(
                |_| std::future::ready(Err(expected.clone())),
                |_, _| {
                    sends += 1;
                    std::future::ready(Ok(cloud_http::Answer {
                        status: 200,
                        body: Value::Null,
                        retry_after_secs: None,
                    }))
                },
                &Budget::new(),
            )
            .await;
            assert_eq!(result.err().unwrap().message, message);
            assert_eq!(sends, 0);
        }
    }
}
