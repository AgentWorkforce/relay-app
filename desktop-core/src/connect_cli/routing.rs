use super::*;

pub(super) fn is_control_protocol(projection: &Value) -> bool {
    projection["protocol"].as_str() == Some(CONTROL_PROTOCOL)
}

pub(super) fn link_protocol(link: &str) -> Result<Option<String>, Failure> {
    let (room, site) = link_parts(link)?;
    // Older rooms use an opaque invite token rather than a UUID. This
    // published Control protocol only issues UUID room IDs.
    if !room_id(&room) {
        return Ok(None);
    }
    let url = format!("{site}/connect/{room}.json");
    let answer = connect_http::send_blocking(
        "GET",
        &url,
        None,
        None,
        Duration::from_secs(5),
        connect_http::MAX_PROJECTION,
    )
    .map_err(|_| unavailable())?;
    protocol_from_projection(&answer, link)
}

pub(super) fn legacy_id(id: &str) -> bool {
    (32..=64).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub(super) fn legacy_link_or_id(input: &str) -> bool {
    if legacy_id(input) {
        return true;
    }
    let Ok(url) = url::Url::parse(input) else {
        return false;
    };
    if url.scheme() != "https"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    let Some(path) = url.path().strip_prefix("/connect/") else {
        return false;
    };
    if let Some(id) = path.strip_suffix("/join") {
        return legacy_id(id);
    }
    legacy_id(path) && !room_id(path)
}

pub(super) fn protocol_from_projection(
    answer: &cloud_http::Answer,
    link: &str,
) -> Result<Option<String>, Failure> {
    if answer.status == 404 {
        return Ok(None);
    }
    if answer.status == 410 {
        return Ok(answer.inner()["protocol"].as_str().map(str::to_owned));
    }
    if answer.status == 429 {
        return Err(rate_limited());
    }
    if answer.status >= 500 || (300..400).contains(&answer.status) {
        return Err(unavailable());
    }
    if !answer.ok() {
        return Err(failure(
            "invalid_link",
            "This site did not confirm that Connect link.",
            5,
        ));
    }
    let protocol = answer.inner()["protocol"].as_str();
    if protocol != Some(CONTROL_PROTOCOL) {
        return Ok(protocol.map(str::to_owned));
    }
    if answer.inner()["link"].as_str() != Some(link) {
        return Err(failure(
            "invalid_link",
            "This site did not confirm that Connect link.",
            5,
        ));
    }
    Ok(protocol.map(str::to_owned))
}

pub(super) fn handles_capability(answer: &Value) -> bool {
    answer["control"] == true
}

/// Select by a saved seat or the server's explicit room protocol.
pub fn handles(arguments: &[String]) -> bool {
    let options = Options::try_parse_from(
        std::iter::once("connect".to_owned()).chain(arguments.iter().cloned()),
    );
    let Ok(options) = options else {
        if arguments.iter().any(|part| {
            matches!(part.as_str(), "--help" | "-h" | "--room") || part.starts_with("--room=")
        }) {
            return true;
        }
        // Invalid Control options on a new room cannot redirect text from
        // an existing room. Keep the older create/join parser available.
        if matches!(
            command_word(arguments),
            Some("create" | "join" | "observer")
        ) {
            return false;
        }
        return any_control_state_file().unwrap_or(true);
    };
    if options.room.is_some() && !is_room_command(&options.command) {
        return true;
    }
    match &options.command {
        Command::Discard { .. } => true,
        Command::Join { link, .. } => handles_join(&options, link),
        Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } => {
            handles_saved_link(link)
        }
        Command::Claim { .. } | Command::OptOut { .. } => true,
        Command::Create { .. } => handles_create(&options),
        other if is_room_command(other) => handles_room(&options),
        _ => false,
    }
}

fn command_word(arguments: &[String]) -> Option<&str> {
    let mut index = 0;
    while let Some(part) = arguments.get(index) {
        match part.as_str() {
            "--json" => index += 1,
            "--session" | "--socket" | "--room" => index += 2,
            part if part.starts_with("--session=")
                || part.starts_with("--socket=")
                || part.starts_with("--room=") =>
            {
                index += 1;
            }
            part if part.starts_with('-') => return None,
            command => return Some(command),
        }
    }
    None
}

fn handles_join(options: &Options, link: &str) -> bool {
    if link == "-" {
        return true;
    }
    if let Ok((room, _)) = room_link(link) {
        if saved_state_for(options).is_some_and(|state| state.room == room) {
            return true;
        }
    }
    handles_link(link)
}

fn handles_saved_link(link: &str) -> bool {
    if link == "-" {
        return true;
    }
    if let Ok((room, _)) = room_link(link) {
        if !matches!(read_claim_for_link(&room, link), Ok(None)) {
            return true;
        }
    }
    handles_link(link)
}

fn handles_create(options: &Options) -> bool {
    let capability = cli::call(
        options.socket.as_deref(),
        "connect.capabilities",
        json!({}),
        Duration::from_secs(7),
    )
    .ok();
    if capability.as_ref().is_some_and(handles_capability) {
        return true;
    }
    create_without_capability(saved_state_result(options))
}

pub(super) fn create_without_capability(saved: Result<Option<State>, Failure>) -> bool {
    saved.is_err_and(|error| error.code == "unsafe_state")
}

fn handles_room(options: &Options) -> bool {
    let state = match saved_state_result(options) {
        Ok(state) => state,
        Err(error) if error.code == "session_required" => {
            return any_control_state_file().unwrap_or(true);
        }
        Err(_) => return true,
    };
    if state.is_none() && options.room.is_none() {
        return false;
    }
    let Ok(session) = calling_session(options.session.as_deref()) else {
        return true;
    };
    let selection = older_room_for_session(&session).and_then(|old| {
        choose_room(
            state.as_ref(),
            &old,
            options.room.as_deref(),
            &room_action(options),
        )
    });
    !matches!(selection, Ok(RoomRoute::Legacy))
}

pub(super) fn is_room_command(command: &Command) -> bool {
    matches!(
        command,
        Command::Send { .. }
            | Command::Status
            | Command::Leave
            | Command::End { .. }
            | Command::Extend { .. }
            | Command::Wait { .. }
    )
}

pub(super) fn handles_link(link: &str) -> bool {
    if legacy_link_or_id(link) {
        return false;
    }
    match link_protocol(link) {
        Ok(protocol) => protocol.as_deref() == Some(CONTROL_PROTOCOL),
        Err(error) if error.code == "invalid_request" => false,
        // A network or server error is not evidence that the room is old.
        Err(_) => true,
    }
}

pub(super) fn saved_state_for(options: &Options) -> Option<State> {
    saved_state_result(options).ok().flatten()
}
