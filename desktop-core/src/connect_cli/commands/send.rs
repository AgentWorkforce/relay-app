use super::*;

pub(super) fn handle_send(
    ctx: Context<'_>,
    to: &Option<String>,
    idempotency_key: &Option<String>,
) -> Outcome {
    if idempotency_key.is_some() {
        return Err(failure(
            "invalid_request",
            "This recovery key belongs to an older Connect room. Nothing was sent.",
            2,
        ));
    }
    let Context {
        state, site, _lock, ..
    } = ctx;
    let (s, token) = active(&state, &site)?;
    if to.as_deref().is_some_and(|n| !name_ok(n)) {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    io::stdin()
        .take(16_001)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if bytes.is_empty() || bytes.len() > 16_000 {
        return Err(invalid());
    }
    let text = String::from_utf8(bytes).map_err(|_| invalid())?;
    let mut body = json!({"text": text});
    if let Some(recipient) = to {
        body["to"] = json!(recipient);
    }
    Ok((
        http(
            &site,
            Some(&s.room),
            "send",
            "POST",
            Some(token),
            Some(body),
            Duration::from_secs(30),
        )
        .map_err(send_failure)?,
        None,
    ))
}
