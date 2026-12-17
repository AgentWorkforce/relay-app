use super::*;
use std::time::Instant;

const UPLOAD_WAIT: Duration = Duration::from_secs(120);
const CREATE_CALL_WAIT: Duration = Duration::from_secs(120);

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
    source: &str,
    id: &str,
    mut state: String,
    upload: bool,
    deadline: Instant,
) -> Result<bool, Failure> {
    if state == "uploaded" {
        return Ok(false);
    }
    if !upload {
        return Err(session_not_uploaded(source, id));
    }
    cli::call(
        socket,
        "uploader.sessions.include",
        json!({"session_keys":[format!("{source}:{id}")]}),
        Duration::from_secs(40),
    )
    .map_err(|_| fail("unavailable"))?;
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_secs(2));
        state = selected_session(socket, Some(id.to_owned()), Some(source.to_owned()))?.2;
        if state == "uploaded" {
            return Ok(true);
        }
    }
    Err(upload_timeout(&state))
}

fn create_response(
    socket: Option<&std::path::Path>,
    binding: &(String, String),
    source: &str,
    id: &str,
    expires_in_days: u8,
    upload: bool,
    deadline: Instant,
) -> Result<Value, Failure> {
    loop {
        if upload && Instant::now() >= deadline {
            return Err(server_not_ready_timeout());
        }
        match request_with_timeout(
            socket,
            binding,
            "create",
            json!({"sessionId":id,"source":source,"expiresInDays":expires_in_days}),
            CREATE_CALL_WAIT,
        ) {
            Ok(value) => return Ok(value),
            Err(error) if upload && error.code == "session_not_uploaded" => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(server_not_ready_timeout());
                }
                std::thread::sleep(remaining.min(Duration::from_secs(2)));
            }
            Err(error) if error.code == "session_not_uploaded" => {
                return Err(session_not_uploaded(source, id));
            }
            Err(error) if error.code == "unavailable" => return Err(uncertain_create()),
            Err(error) => return Err(error),
        }
    }
}

pub(super) fn create(
    socket: Option<&std::path::Path>,
    binding: &(String, String),
    session: &Option<String>,
    source: &Option<String>,
    expires_in_days: u8,
    upload: bool,
) -> Result<Value, Failure> {
    let (source, id, state) = selected_session(socket, session.clone(), source.clone())?;
    let deadline = Instant::now() + UPLOAD_WAIT;
    let uploaded_for_share = ensure_uploaded(socket, &source, &id, state, upload, deadline)?;
    let created = create_response(
        socket,
        binding,
        &source,
        &id,
        expires_in_days,
        upload,
        deadline,
    )?;
    if created["url"].as_str().is_none_or(str::is_empty)
        || created["share"]["id"].as_str().is_none()
        || created["share"]["expiresAt"].as_str().is_none()
    {
        return Err(uncertain_create());
    }
    Ok(
        json!({"url":created["url"],"id":created["share"]["id"],"expiresAt":created["share"]["expiresAt"],
        "exposes":"full transcript","audience":"anyone with the link and an Agent Relay account",
        "uploadedForShare":uploaded_for_share,"uploadRequested":upload,
        "uploadInclusionPersistsAfterRevokeOrTimeout":uploaded_for_share}),
    )
}
