use super::*;
use std::time::Instant;

pub(super) fn selected_session(
    socket: Option<&std::path::Path>,
    requested: Option<String>,
    requested_source: Option<String>,
    lookup_deadline: Instant,
) -> Result<(String, String, String), Failure> {
    let session = requested.or_else(calling_session).ok_or_else(|| {
        Failure::new(
            "session_required",
            "Pass --session <id> when the calling session cannot be identified.",
            2,
        )
    })?;
    let (source, id) = session_parts(session, requested_source)?;
    if id.is_empty() || id.len() > 512 || source.as_deref().is_some_and(|s| !share_source(s)) {
        return Err(Failure::new(
            "session_required",
            "Choose one local session with --session <source:id>.",
            2,
        ));
    }
    let search_id = id.replace('"', "\\\"");
    let mut cursor: Option<String> = None;
    let mut matching: Vec<Value> = Vec::new();
    for _ in 0..1000 {
        let remaining = lookup_deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(Failure::new(
                "session_lookup_timeout",
                "Local session lookup did not finish within 120 seconds.",
                7,
            ));
        }
        let rows = cli::call(
            socket,
            "uploader.sessions.query",
            json!({"query":format!("id:\"{search_id}\""),"limit":100,"cursor":cursor}),
            remaining.min(Duration::from_secs(40)),
        )
        .map_err(|_| {
            if Instant::now() >= lookup_deadline {
                Failure::new(
                    "session_lookup_timeout",
                    "Local session lookup did not finish within 120 seconds.",
                    7,
                )
            } else {
                Failure::new("unavailable", "Local sessions are unavailable.", 7)
            }
        })?;
        let found = rows["sessions"]
            .as_array()
            .ok_or_else(|| fail("unavailable"))?;
        matching.extend(
            found
                .iter()
                .filter(|row| {
                    row["session_id"] == id
                        && source
                            .as_deref()
                            .is_none_or(|source| row["source"] == source)
                })
                .cloned(),
        );
        cursor = rows["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() || matching.len() > 1 {
            break;
        }
    }
    if matching.len() != 1 || cursor.is_some() {
        return Err(Failure::new(
            "session_required",
            "Choose one local session with --session <source:id>.",
            2,
        ));
    }
    let row = &matching[0];
    let source = row["source"].as_str().ok_or_else(|| fail("unavailable"))?;
    if !share_source(source) {
        return Err(Failure::new(
            "invalid_source",
            "This session source cannot be shared.",
            5,
        ));
    }
    Ok((
        source.to_owned(),
        id,
        row["status"].as_str().unwrap_or("unknown").to_owned(),
    ))
}

fn share_source(source: &str) -> bool {
    !source.is_empty()
        && source.len() <= 64
        && source
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

pub(super) fn session_parts(
    session: String,
    requested_source: Option<String>,
) -> Result<(Option<String>, String), Failure> {
    let (source, id) = match requested_source {
        Some(source) => {
            if session.starts_with(&format!("{source}:")) {
                return Err(Failure::new(
                    "invalid_request",
                    "Pass the session source either in --session <source:id> or with --source, not both.",
                    2,
                ));
            }
            (Some(source), session)
        }
        None => match session.split_once(':') {
            Some((source, id)) => (Some(source.to_owned()), id.to_owned()),
            None => (None, session),
        },
    };
    Ok((source, id))
}

/// The session socket verifies the calling process, including nested agents.
/// Environment session tags alone are insufficient proof of the caller.
pub(super) fn calling_session() -> Option<String> {
    let executable = std::env::current_exe().ok()?;
    let output = std::process::Command::new(executable)
        .arg("whoami")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: Value = serde_json::from_slice(&output.stdout).ok()?;
    session_from_whoami(&value)
}

pub(super) fn session_from_whoami(value: &Value) -> Option<String> {
    value["data"]["session_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}
