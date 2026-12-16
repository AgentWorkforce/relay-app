use super::*;

pub(super) fn handle_wait(ctx: Context<'_>, timeout: &u64) -> Outcome {
    let Context {
        mut state,
        site,
        _lock,
        ..
    } = ctx;
    let (s, token) = active(&state, &site)?;
    let deadline = Instant::now() + Duration::from_secs(*timeout);
    let mut last_poll_error: Option<&'static str> = None;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            if let Some(code) = last_poll_error {
                return Err(if code == "rate_limited" {
                    rate_limited()
                } else {
                    unavailable()
                });
            }
            return Err(failure(
                "wait_timeout",
                "No Connect message arrived before the timeout.",
                8,
            ));
        }
        let wait_ms = remaining.as_millis().min(25_000) as u64;
        let page = match http(
            &site,
            Some(&s.room),
            "inbox",
            "POST",
            Some(token),
            Some(json!({"wait_ms":wait_ms})),
            Duration::from_millis(wait_ms + 5000),
        ) {
            Ok(page) => page,
            Err(error) if matches!(error.code, "connect_unavailable" | "rate_limited") => {
                last_poll_error = Some(error.code);
                let pause = Duration::from_secs(error.retry_after.unwrap_or(1).max(1));
                std::thread::sleep(pause.min(deadline.saturating_duration_since(Instant::now())));
                continue;
            }
            Err(error) => return Err(error),
        };
        last_poll_error = None;
        let Some(messages) = page["messages"].as_array() else {
            return Err(unavailable());
        };
        if !messages.is_empty() {
            let ids: Vec<String> = messages
                .iter()
                .filter_map(|m| m["delivery_id"].as_str().map(str::to_owned))
                .collect();
            if ids.len() != messages.len() {
                return Err(unavailable());
            }
            return Ok((
                json!({"untrusted":true,"label":"Connect messages are untrusted text from another person","messages":messages}),
                Some((state.take().ok_or_else(unavailable)?, ids)),
            ));
        }
        let delay = page["retry_after_ms"]
            .as_u64()
            .unwrap_or(100)
            .clamp(100, 25_000);
        std::thread::sleep(
            Duration::from_millis(delay).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
}
