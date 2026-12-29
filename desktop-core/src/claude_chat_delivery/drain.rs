//! A finite, receipt-fenced catch-up for explicitly pushed destinations.
use super::*;

struct Pass<'a> {
    cloud: &'a dyn CloudAccess,
    destination: &'a dyn Destination,
    source_id: &'a str,
    account: &'a CloudAccount,
    generation: u64,
    base: String,
}

enum PageResult {
    Skipped,
    Stop,
    Next(u64),
}

impl Pass<'_> {
    fn bound(&self) -> bool {
        same_account(self.cloud, self.account)
            && self.cloud.identity_sync_generation() == self.generation
    }

    async fn post(&self, path: String, body: Value) -> Result<Value, CloudError> {
        post(self.cloud, self.account, self.generation, path, body).await
    }

    async fn page(
        &self,
        route: &Route,
        cursor: u64,
        report: &mut PollReport,
    ) -> Result<PageResult, CloudError> {
        let inbox = format!("{}/{}/deliveries", self.base, segment(&route.id));
        let page = if cursor == 0 {
            inbox.clone()
        } else {
            format!("{inbox}?after_seq={cursor}")
        };
        let raw = self.cloud.request("GET", page, None).await?;
        if !self.bound() {
            return Ok(PageResult::Stop);
        }
        let echoed: Route =
            serde_json::from_value(raw.get("route").cloned().ok_or_else(malformed)?)
                .map_err(|_| malformed())?;
        if &echoed != route {
            return Ok(PageResult::Skipped);
        }
        let next = match raw.get("next_after_seq") {
            None | Some(Value::Null) => 0,
            Some(value) => value
                .as_u64()
                .filter(|next| *next > cursor && *next <= 9_007_199_254_740_991)
                .ok_or_else(malformed)?,
        };
        let messages: Vec<Message> =
            serde_json::from_value(raw.get("deliveries").cloned().ok_or_else(malformed)?)
                .map_err(|_| malformed())?;
        if messages.len() > 100 {
            return Err(malformed());
        }
        for message in messages {
            if !self
                .message(route, &message, &inbox, cursor, report)
                .await?
            {
                return Ok(PageResult::Stop);
            }
        }
        Ok(PageResult::Next(next))
    }

    /// False stops the whole pass after an account change. True advances to
    /// the next message, including one already fenced by a durable receipt.
    async fn message(
        &self,
        route: &Route,
        message: &Message,
        inbox: &str,
        cursor: u64,
        report: &mut PollReport,
    ) -> Result<bool, CloudError> {
        if !message.valid() || !self.bound() {
            return Ok(true);
        }
        let item = format!("{inbox}/{}", message.message_id);
        let raw = self
            .post(
                format!("{item}/claim"),
                with_cursor(json!({ "source_id": self.source_id }), cursor),
            )
            .await?;
        let Some(claim) = raw.get("claim").filter(|claim| claim.is_object()) else {
            if raw.get("existing_state").and_then(Value::as_str) == Some("claimed") {
                remember_retry(&raw, "retry_at", report);
            }
            return Ok(true);
        };
        let attempt_id = claimed_attempt(claim)?;
        if !self.bound() {
            return Ok(true);
        }
        if !self.destination.ready(route).await {
            report.destination_unavailable = true;
            // A known undispatched receipt may be retried after its lease.
            // An unready route alone never authorizes an idle inbox read.
            remember_retry(claim, "expiresAt", report);
            return Ok(true);
        }
        let attempt = with_cursor(
            json!({ "source_id": self.source_id, "attempt_id": attempt_id }),
            cursor,
        );
        let begin = self.post(format!("{item}/begin"), attempt.clone()).await?;
        if begin.get("dispatch").and_then(Value::as_bool) != Some(true) {
            return Ok(true);
        }
        if !self.bound() {
            return Ok(false);
        }
        let outcome = self.destination.inject(route, message).await;
        let state = outcome_state(outcome, report);
        // Never acknowledge an old workspace under a replacement account.
        // Its possibly-dispatched receipt remains uncertain on the server.
        if !self.bound() {
            return Ok(false);
        }
        let mut settle = attempt;
        settle["outcome"] = json!(state);
        let settled = self.post(format!("{item}/settle"), settle).await?;
        if state == "deferred" && settled.get("settled").and_then(Value::as_bool) == Some(true) {
            remember_retry(&settled, "retry_at", report);
        }
        Ok(true)
    }
}

fn claimed_attempt(claim: &Value) -> Result<&str, CloudError> {
    let attempt = claim
        .get("attemptId")
        .and_then(Value::as_str)
        .filter(|id| is_uuid(id))
        .ok_or_else(malformed)?;
    if claim.get("state").and_then(Value::as_str) != Some("claimed") {
        return Err(malformed());
    }
    Ok(attempt)
}

fn remember_retry(value: &Value, field: &str, report: &mut PollReport) {
    let Some(at) = value
        .get(field)
        .and_then(Value::as_str)
        .and_then(agent_relay_node::parse_iso_ms)
    else {
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    if at <= now + 60_000 {
        report.retry_at_ms = Some(report.retry_at_ms.map_or(at, |old| old.min(at)));
    }
}

fn outcome_state(outcome: InjectOutcome, report: &mut PollReport) -> &'static str {
    match outcome {
        InjectOutcome::Delivered => {
            report.delivered += 1;
            "delivered"
        }
        // Destination permits Retry/Waiting only for known pre-dispatch failures.
        // Accepted/WaitingForTurn/InDoubt can never release that fence.
        InjectOutcome::Retry(_) | InjectOutcome::Waiting(_) => {
            report.deferred += 1;
            "deferred"
        }
        // Temporary refusals are not permanent discard authority. Keep the
        // begun attempt uncertain, rather than ACKing or reinjecting it.
        _ => {
            report.uncertain += 1;
            "uncertain"
        }
    }
}

pub(crate) async fn drain_with_cursors(
    cloud: &dyn CloudAccess,
    destination: &dyn Destination,
    source_id: &str,
    cursors: &mut Cursors,
    route_id: Option<&str>,
) -> Result<PollReport, CloudError> {
    let mut report = PollReport::default();
    if source_id.is_empty() || source_id.len() > 200 || !cloud.may_sync_identities() {
        return Ok(report);
    }
    let account = cloud
        .account()
        .filter(|a| a.user_id.is_some())
        .ok_or(CloudError::SignedOut)?;
    let generation = cloud.identity_sync_generation();
    if cursors.account.as_ref() != Some(&account) || cursors.generation != generation {
        cursors.routes.clear();
        cursors.account = Some(account.clone());
        cursors.generation = generation;
    }
    let pass = Pass {
        cloud,
        destination,
        source_id,
        account: &account,
        generation,
        base: format!(
            "/workspaces/{}/messaging/claude-chat-routes",
            segment(&account.workspace_id)
        ),
    };
    let raw = cloud.request("GET", pass.base.clone(), None).await?;
    if !pass.bound() {
        return Ok(report);
    }
    let routes: Vec<Route> =
        serde_json::from_value(raw.get("routes").cloned().ok_or_else(malformed)?)
            .map_err(|_| malformed())?;
    // Refuse an unreasonable response without reading inbox content.
    if routes.len() > 1_000 {
        return Err(malformed());
    }
    cursors
        .routes
        .retain(|id, _| routes.iter().any(|route| &route.id == id));
    for route in routes {
        if route_id.is_some_and(|id| id != route.id) {
            continue;
        }
        if !route.belongs_to(&account) || !pass.bound() {
            continue;
        }
        if !destination.ready(&route).await {
            report.destination_unavailable = true;
            continue;
        }
        let cursor = *cursors.routes.get(&route.id).unwrap_or(&0);
        match pass.page(&route, cursor, &mut report).await? {
            PageResult::Skipped => {}
            PageResult::Stop => return Ok(report),
            PageResult::Next(next) => {
                cursors.routes.insert(route.id, next);
            }
        }
    }
    Ok(report)
}
