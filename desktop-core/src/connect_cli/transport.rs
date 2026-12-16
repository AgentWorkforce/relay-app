use super::*;

fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        Some('[') => {
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        }
        Some(']') => {
            while let Some(next) = chars.next() {
                if next == '\u{7}' {
                    break;
                }
                if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                    chars.next();
                    break;
                }
            }
        }
        _ => {}
    }
}

pub(super) fn safe_plain_text(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            skip_escape(&mut chars);
        } else if (!c.is_control() || c == '\n' || c == '\t')
            && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            result.push(c);
        }
    }
    result
}
pub(super) fn safe_plain_value(value: &Value) -> Value {
    match value {
        Value::String(text) => json!(safe_plain_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(safe_plain_value).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), safe_plain_value(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub(super) fn random_key() -> Result<String, Failure> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|_| unavailable())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn code_failure(code: &str, status: u16, action: &str) -> Failure {
    match code {
        "connect_expired" | "connect_ended" | "connect_not_found" => gone(),
        "connect_full" | "connect_name_taken" | "connect_binding_in_use" => {
            failure("connect_full", "The room is full or that name is taken.", 5)
        }
        "connect_recipient_not_found" => failure(
            "recipient_not_found",
            "The recipient is not in this room.",
            5,
        ),
        "connect_message_limit" => {
            failure("message_limit", "This room reached its message limit.", 5)
        }
        "connect_rate_limited" => rate_limited(),
        "connect_unread" => failure(
            "connect_unread",
            "Unread Connect messages remain. Run connect wait, or repeat connect end --force to discard them.",
            5,
        ),
        "connect_create_conflict" => failure(
            "create_key_conflict",
            "The saved create key was reused with different room options.",
            5,
        ),
        "connect_invalid_request" => invalid(),
        "connect_unauthorized" => failure(
            "seat_unauthorized",
            "This Connect seat cannot perform that action.",
            5,
        ),
        "connect_forbidden" | "connect_auth_rejected" => failure(
            "access_refused",
            "This Connect seat cannot perform that action.",
            5,
        ),
        // A proxy may answer 401/403 with HTML. Without a structured room
        // refusal, the seat's validity is unknown, so retain its private state.
        _ if status == 401 || status == 403 => unavailable(),
        // A gateway can return an unstructured 410. Only the room's named
        // terminal codes justify discarding a saved seat.
        _ if status == 410 => unavailable(),
        _ if action == "leave" && status == 404 => failure(
            "leave_unavailable",
            "This site does not support connect leave yet.",
            5,
        ),
        _ => unavailable(),
    }
}

pub(super) fn http(
    site: &str,
    room: Option<&str>,
    action: &str,
    method: &str,
    token: Option<&str>,
    body: Option<Value>,
    timeout: Duration,
) -> Result<Value, Failure> {
    let base = site.trim_end_matches('/');
    let url = match room {
        Some(id) if room_id(id) => format!("{base}/cloud/connect/{id}/{action}"),
        None if action == "create" => format!("{base}/cloud/connect"),
        _ => return Err(invalid()),
    };
    let answer = connect_http::send_blocking(
        method,
        &url,
        token,
        body.as_ref(),
        timeout,
        connect_http::MAX_ROOM,
    )
    .map_err(|_| unavailable())?;
    if answer.ok() {
        return Ok(answer.inner().clone());
    }
    let code = answer.body["error"]["code"]
        .as_str()
        .or_else(|| answer.body["error"].as_str())
        .unwrap_or("");
    let mut error = code_failure(code, answer.status, action);
    if error.code == "connect_unread" {
        if let Some(count) = answer.body["count"].as_u64().or_else(|| {
            answer.body["error"]["count"]
                .as_u64()
                .or_else(|| answer.body["error"]["unread_count"].as_u64())
        }) {
            error.message = format!(
                "{count} Connect messages remain unread. Run connect wait, or repeat connect end --force to discard them."
            );
        }
    }
    error.retry_after = answer.body["retry_after_seconds"]
        .as_u64()
        .or_else(|| answer.body["retryAfterSeconds"].as_u64())
        .or_else(|| {
            answer.body["error"]["retry_after_seconds"]
                .as_u64()
                .or_else(|| answer.body["error"]["retryAfterSeconds"].as_u64())
        });
    if let (Some(room), Some(token)) = (room, token) {
        error.seat_fingerprint = Some(seat_fingerprint(site, room, token));
    }
    Err(error)
}

pub(super) fn active<'a>(
    state: &'a Option<State>,
    site: &str,
) -> Result<(&'a State, &'a str), Failure> {
    let state = state
        .as_ref()
        .ok_or_else(|| failure("not_joined", "Join or create a Connect room first.", 4))?;
    if state.site != site {
        return Err(failure(
            "wrong_site",
            "This room belongs to another Agent Relay site.",
            5,
        ));
    }
    let token = state.token.as_deref().ok_or_else(|| {
        if state.role == "host" {
            return create_uncertain();
        }
        failure(
            "join_pending",
            "Repeat connect join with the original link.",
            4,
        )
    })?;
    Ok((state, token))
}
