use super::*;
use std::time::Instant;

pub(super) const UPLOAD_WAIT: Duration = Duration::from_secs(120);
pub(super) const CREATE_CALL_WAIT: Duration = Duration::from_secs(120);

pub(super) fn with_upload_inclusion(mut error: Failure, included: bool) -> Failure {
    if included && !error.message.contains("remains included") {
        error.message.push_str(
            " This session remains included for workspace uploads until explicitly excluded.",
        );
    }
    error
}

pub(super) fn create_timeout_if_ready(
    deadline: Option<Instant>,
    observed_at: Instant,
    state: &str,
) -> Option<Duration> {
    (state == "uploaded" && deadline.is_none_or(|until| observed_at < until))
        .then_some(CREATE_CALL_WAIT)
}

fn session_not_uploaded(source: &str, id: &str) -> Failure {
    Failure::new(
        "session_not_uploaded",
        format!(
            "Session {source}:{id} must be uploaded first. Run sessions include --session {source}:{id}, or repeat share create with --upload."
        ),
        4,
    )
}

fn upload_timeout(state: &str) -> Failure {
    Failure::new(
        "upload_timeout",
        if state == "waiting" {
            "The session is still in the organization's upload hold after 120 seconds. It remains included for workspace uploads until explicitly excluded; no link was made."
        } else {
            "The session upload did not finish within 120 seconds. It remains included for workspace uploads until explicitly excluded; no link was made."
        },
        7,
    )
}

fn server_not_ready_timeout() -> Failure {
    Failure::new(
        "upload_timeout",
        "The uploaded session was not readable within 120 seconds. This session remains included for workspace uploads until explicitly excluded, even if no link was made.",
        7,
    )
}

fn ensure_uploaded(
    socket: Option<&std::path::Path>,
    binding: &ShareBinding,
    source: &str,
    id: &str,
    mut state: String,
    upload: bool,
    deadline: Option<Instant>,
) -> Result<bool, Failure> {
    if state == "uploaded" {
        return Ok(false);
    }
    if !upload {
        return Err(session_not_uploaded(source, id));
    }
    request_with_timeout(
        socket,
        binding,
        "include",
        json!({"sessionId":id,"source":source}),
        time_left(deadline, Duration::from_secs(40))?,
    )
    .map_err(|error| if error.code == "unavailable" {
        Failure::new("unavailable", "The include result is uncertain. Check the session's upload status; it may remain included for workspace uploads until explicitly excluded.", 7)
    } else { error })?;
    let until = deadline.ok_or_else(|| fail("unavailable"))?;
    while Instant::now() < until {
        std::thread::sleep(
            Duration::from_secs(2).min(until.saturating_duration_since(Instant::now())),
        );
        if Instant::now() >= until {
            return Err(upload_timeout(&state));
        }
        state = selected_session(socket, Some(format!("{source}:{id}")), None, until)
            .map_err(|error| {
                if error.code == "session_lookup_timeout" {
                    upload_timeout(&state)
                } else {
                    with_upload_inclusion(error, true)
                }
            })?
            .2;
        if state == "uploaded" {
            return Ok(true);
        }
    }
    Err(upload_timeout(&state))
}

fn create_response(
    socket: Option<&std::path::Path>,
    binding: &ShareBinding,
    source: &str,
    id: &str,
    expires_in_days: u8,
    upload: bool,
    deadline: Option<Instant>,
    uploaded_for_share: bool,
) -> Result<Value, Failure> {
    loop {
        let Some(create_timeout) = create_timeout_if_ready(deadline, Instant::now(), "uploaded")
        else {
            return Err(with_upload_inclusion(
                server_not_ready_timeout(),
                uploaded_for_share,
            ));
        };
        match request_with_timeout(
            socket,
            binding,
            "create",
            json!({"sessionId":id,"source":source,"expiresInDays":expires_in_days}),
            create_timeout,
        ) {
            Ok(value) => return Ok(value),
            Err(error) if upload && error.code == "session_not_uploaded" => {
                let remaining = deadline
                    .unwrap_or_else(Instant::now)
                    .saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(with_upload_inclusion(
                        server_not_ready_timeout(),
                        uploaded_for_share,
                    ));
                }
                std::thread::sleep(remaining.min(Duration::from_secs(2)));
            }
            Err(error) if error.code == "session_not_uploaded" => {
                return Err(with_upload_inclusion(
                    session_not_uploaded(source, id),
                    uploaded_for_share,
                ));
            }
            Err(error) if error.code == "unavailable" => {
                return Err(with_upload_inclusion(
                    uncertain_create(),
                    uploaded_for_share,
                ))
            }
            Err(error) => return Err(with_upload_inclusion(error, uploaded_for_share)),
        }
    }
}

pub(super) fn create(
    socket: Option<&std::path::Path>,
    binding: &ShareBinding,
    session: &Option<String>,
    source: &Option<String>,
    expires_in_days: u8,
    upload: bool,
    deadline: Option<Instant>,
) -> Result<Value, Failure> {
    let lookup_until = deadline.unwrap_or_else(|| Instant::now() + UPLOAD_WAIT);
    let (source, id, state) = selected_session(socket, session.clone(), source.clone(), lookup_until)
        .map_err(|error| {
            if upload && error.code == "session_lookup_timeout" {
                Failure::new(
                    "upload_timeout",
                    "The 120-second upload deadline expired during local session lookup; no link was made.",
                    7,
                )
            } else {
                error
            }
        })?;
    let uploaded_for_share =
        ensure_uploaded(socket, binding, &source, &id, state, upload, deadline)?;
    let created = create_response(
        socket,
        binding,
        &source,
        &id,
        expires_in_days,
        upload,
        deadline,
        uploaded_for_share,
    )?;
    if created["url"].as_str().is_none_or(str::is_empty)
        || created["share"]["id"].as_str().is_none()
        || created["share"]["expiresAt"].as_str().is_none()
    {
        return Err(with_upload_inclusion(
            uncertain_create(),
            uploaded_for_share,
        ));
    }
    Ok(
        json!({"url":created["url"],"id":created["share"]["id"],"expiresAt":created["share"]["expiresAt"],
        "exposes":"full transcript","audience":"anyone with the link and an Agent Relay account",
        "uploadedForShare":uploaded_for_share,"uploadRequested":upload,
        "uploadInclusionPersistsAfterRevokeOrTimeout":uploaded_for_share}),
    )
}
