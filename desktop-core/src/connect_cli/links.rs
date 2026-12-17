use super::*;

pub(super) fn room_id(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
pub(super) fn link_parts(link: &str) -> Result<(String, String), Failure> {
    let url = url::Url::parse(link).map_err(|_| invalid())?;
    if url.scheme() != "https"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(invalid());
    }
    let id = url.path().strip_prefix("/connect/").ok_or_else(invalid)?;
    if !room_id(id)
        && !(id.len() == 43
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'))
    {
        return Err(invalid());
    }
    Ok((id.to_owned(), url.origin().ascii_serialization()))
}

pub(super) fn room_link(link: &str) -> Result<(String, String), Failure> {
    let (id, site) = link_parts(link)?;
    if !room_id(&id) {
        return Err(invalid());
    }
    Ok((id, site))
}
pub(super) fn invite_site(link: &str) -> Result<(String, String), Failure> {
    let (id, origin) = room_link(link)?;
    let projection = format!("{origin}/connect/{id}.json");
    let answer = connect_http::send_blocking(
        "GET",
        &projection,
        None,
        None,
        Duration::from_secs(10),
        connect_http::MAX_PROJECTION,
    )
    .map_err(|_| unavailable())?;
    if answer.status == 410 {
        return Err(gone());
    }
    if answer.status == 429 {
        return Err(rate_limited());
    }
    if answer.status >= 500 || (300..400).contains(&answer.status) {
        return Err(unavailable());
    }
    if !answer.ok() || answer.inner()["link"].as_str() != Some(link) {
        return Err(failure(
            "invalid_link",
            "This site did not confirm that Connect link.",
            5,
        ));
    }
    if !is_control_protocol(answer.inner()) {
        return Err(failure(
            "unsupported_protocol",
            "This Connect link uses another room protocol.",
            5,
        ));
    }
    let api = answer.inner()["join_url"]
        .as_str()
        .or_else(|| answer.inner()["joinUrl"].as_str())
        .and_then(|value| url::Url::parse(value).ok())
        .filter(|url| url.scheme() == "https" && url.path() == format!("/cloud/connect/{id}/join"))
        .map(|url| url.origin().ascii_serialization())
        .unwrap_or(origin);
    Ok((id, api))
}
pub(super) fn link_input(value: &str) -> Result<String, Failure> {
    if value != "-" {
        return Ok(value.to_owned());
    }
    let mut input = String::new();
    io::stdin()
        .take(2049)
        .read_to_string(&mut input)
        .map_err(|_| invalid())?;
    let link = input.trim();
    if link.is_empty() || link.len() > 2048 {
        return Err(invalid());
    }
    Ok(link.to_owned())
}

/// Read a piped room link once before choosing the old or Control command.
pub fn expand_link_stdin(arguments: &[String]) -> Vec<String> {
    let Ok(options) = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    ) else {
        return arguments.to_vec();
    };
    if !matches!(&options.command, Command::Join { link, .. } if link == "-")
        && !matches!(&options.command, Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } if link == "-")
    {
        return arguments.to_vec();
    }
    let Ok(link) = link_input("-") else {
        return arguments.to_vec();
    };
    let mut expanded = arguments.to_vec();
    if let Some(position) = expanded.iter().position(|part| part == "-") {
        expanded[position] = link;
    }
    expanded
}

/// The older command does not know the Control-only session and socket flags.
/// Re-execution strips them without changing the older command's own options.
pub fn legacy_arguments(arguments: &[String]) -> Vec<String> {
    let mut result = Vec::with_capacity(arguments.len());
    let mut index = 0;
    while index < arguments.len() {
        let part = &arguments[index];
        if part == "--" {
            result.extend_from_slice(&arguments[index..]);
            break;
        }
        if part == "--session" || part == "--socket" || part == "--room" {
            index += 2;
            continue;
        }
        if part.starts_with("--session=")
            || part.starts_with("--socket=")
            || part.starts_with("--room=")
        {
            index += 1;
            continue;
        }
        result.push(part.clone());
        index += 1;
    }
    result
}

pub enum ProbeConnectRoute {
    Control,
    Legacy,
    RefuseLegacy {
        code: i32,
        json: bool,
        message: String,
    },
}

#[derive(Serialize, Deserialize)]
struct OlderHandoff {
    session: String,
    room: String,
    arguments_hash: String,
}

fn older_handoff_error(arguments: &[String]) -> (i32, bool, String) {
    const MESSAGE: &str = "The older Connect room or session changed. Nothing was sent; run the command again with --room <id>.";
    let json = arguments.iter().any(|part| part == "--json");
    let text = if json {
        json!({"error":{"code":"old_room_changed","message":MESSAGE}}).to_string()
    } else {
        format!("old_room_changed: {MESSAGE}")
    };
    (5, json, text)
}

fn older_arguments_hash(arguments: &[String]) -> String {
    let mut hash = Sha256::new();
    for part in arguments {
        hash.update(part.len().to_le_bytes());
        hash.update(part.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

/// Bind the stripped command to the exact older room and calling session
/// selected by the first pass. The second pass verifies both again.
pub fn prepare_older_handoff(arguments: &[String]) -> Result<String, (i32, bool, String)> {
    let refused = || older_handoff_error(arguments);
    let options = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    )
    .map_err(|_| refused())?;
    let room = options.room.as_deref().ok_or_else(refused)?;
    if options.session.is_some() || options.socket.is_some() {
        return Err(refused());
    }
    let session = calling_session(None).map_err(|_| refused())?;
    confirm_older_target(&options, &session, room).map_err(|_| refused())?;
    serde_json::to_string(&OlderHandoff {
        session,
        room: room.to_owned(),
        arguments_hash: older_arguments_hash(&legacy_arguments(arguments)),
    })
    .map_err(|_| refused())
}

/// A hand-set marker has no authority: it must pass the same room selection
/// check as --room and match the older core's live recipient.
pub fn verify_older_handoff(marker: &str, arguments: &[String]) -> Result<(), (i32, bool, String)> {
    let refused = || older_handoff_error(arguments);
    if marker.len() > 1024 || legacy_arguments(arguments) != arguments {
        return Err(refused());
    }
    let handoff: OlderHandoff = serde_json::from_str(marker).map_err(|_| refused())?;
    if !legacy_id(&handoff.room)
        || handoff.session.is_empty()
        || handoff.session.len() > 128
        || handoff.arguments_hash != older_arguments_hash(arguments)
    {
        return Err(refused());
    }
    let session = calling_session(None).map_err(|_| refused())?;
    if session != handoff.session {
        return Err(refused());
    }
    let options = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    )
    .map_err(|_| refused())?;
    confirm_older_target(&options, &session, &handoff.room).map_err(|_| refused())
}

fn confirm_older_target(options: &Options, session: &str, room: &str) -> Result<(), Failure> {
    let state = read_state(&state_path(session)?)?;
    let old = older_room_for_session(session)?;
    if choose_room(state.as_ref(), &old, Some(room), &room_action(options))? != RoomRoute::Legacy {
        return Err(unknown_room());
    }
    if older_client_target(session)?.as_deref() != Some(room) {
        return Err(old_state_unreadable());
    }
    Ok(())
}

/// Routing after reading a private piped link. The older Connect command
/// cannot read stdin, so never pass it a literal `-` as a room link.
pub fn route_after_expansion(
    arguments: &[String],
    expanded: &[String],
    control: bool,
) -> ProbeConnectRoute {
    if control {
        return ProbeConnectRoute::Control;
    }
    match legacy_link_refusal(arguments, expanded).or_else(|| legacy_context_refusal(arguments)) {
        Some((code, json, message)) => ProbeConnectRoute::RefuseLegacy {
            code,
            json,
            message,
        },
        None => ProbeConnectRoute::Legacy,
    }
}

/// The older client discovers its own current session and socket. Silently
/// discarding an explicit selector could send to another session's room.
fn legacy_context_refusal(arguments: &[String]) -> Option<(i32, bool, String)> {
    let options = arguments
        .iter()
        .take_while(|part| part.as_str() != "--")
        .collect::<Vec<_>>();
    let selected = options.iter().any(|part| {
        matches!(part.as_str(), "--session" | "--socket")
            || part.starts_with("--session=")
            || part.starts_with("--socket=")
    });
    if !selected {
        return None;
    }
    const MESSAGE: &str = "The older Connect command cannot use --session or --socket to select a room. Run it in that room's own agent terminal. Nothing was sent.";
    let json = options.iter().any(|part| part.as_str() == "--json");
    let text = if json {
        json!({"error":{"code":"not_joined","message":MESSAGE}}).to_string()
    } else {
        format!("not_joined: {MESSAGE}")
    };
    Some((4, json, text))
}

/// The older Connect command needs a link argument. It does not read stdin,
/// so refuse a piped older link without echoing its secret.
pub(super) fn legacy_link_refusal(
    arguments: &[String],
    expanded: &[String],
) -> Option<(i32, bool, String)> {
    if arguments == expanded {
        return None;
    }
    let options = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    )
    .ok()?;
    let piped_link = matches!(&options.command, Command::Join { link, .. } if link == "-")
        || matches!(&options.command, Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } if link == "-");
    if !piped_link {
        return None;
    }
    const MESSAGE: &str = "This link is from the older Connect. Pass it as an argument: agent-relay-probe connect join <link>.";
    let text = if options.json {
        json!({"error":{"code":"legacy_link","message":MESSAGE}}).to_string()
    } else {
        format!("legacy_link: {MESSAGE}")
    };
    Some((5, options.json, text))
}

pub(super) fn definite_join_refusal(code: &str) -> bool {
    matches!(
        code,
        "connect_full"
            | "connect_gone"
            | "invalid_request"
            | "access_refused"
            | "seat_unauthorized"
    )
}

pub(super) fn definite_create_refusal(code: &str) -> bool {
    matches!(
        code,
        "invalid_request" | "connect_gone" | "create_key_conflict"
    )
}

pub(super) fn discard_pending(
    path: &Path,
    state: Option<&State>,
    force: bool,
) -> Result<Value, Failure> {
    let Some(state) = state else {
        return Err(failure(
            "nothing_pending",
            "No pending Connect create or join is saved.",
            4,
        ));
    };
    if state.token.is_some() {
        return Err(failure(
            "room_active",
            "This room has an active seat. Use connect leave or connect end.",
            5,
        ));
    }
    if !force {
        return Err(failure("discard_requires_force", "An earlier create or join may have succeeded. Repeat connect discard --force to clear only its local recovery key; a room may remain on the server.", 5));
    }
    let kind = if state.create_key.is_some() {
        "create"
    } else {
        "join"
    };
    fs::remove_file(path).map_err(|_| unavailable())?;
    Ok(json!({"discarded":true,"pending":kind,"serverOutcome":"unknown"}))
}

pub(super) fn discard_definite_create(path: &Path, code: &str) -> Result<(), Failure> {
    if definite_create_refusal(code) {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    Ok(())
}

pub(super) fn discard_definite_join(path: &Path, code: &str) -> Result<(), Failure> {
    if definite_join_refusal(code) {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    Ok(())
}

pub(super) fn optout_site(
    active: Option<&State>,
    room: &str,
    claim: Option<&ClaimState>,
) -> Result<String, Failure> {
    if let Some(active) = active.filter(|active| active.room == room) {
        return Ok(active.site.clone());
    }
    claim.map(|claim| claim.site.clone()).ok_or_else(|| {
        failure(
            "claim_missing",
            "No private claim secret is saved for that room.",
            4,
        )
    })
}
pub(super) fn name_ok(name: &str) -> bool {
    (2..=48).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .as_bytes()
            .last()
            .is_some_and(u8::is_ascii_alphanumeric)
}
