use super::*;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RoomRoute {
    Control,
    Legacy,
}

pub(super) fn command_arg(value: &str) -> String {
    let value = safe_plain_text(value);
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/:-".contains(&b))
    {
        return value;
    }
    #[cfg(windows)]
    {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    }
    #[cfg(not(windows))]
    {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub(super) fn room_action(options: &Options) -> String {
    let mut command = String::new();
    if options.json {
        command.push_str("--json ");
    }
    if let Some(session) = &options.session {
        command.push_str(&format!("--session {} ", command_arg(session)));
    }
    if let Some(socket) = &options.socket {
        command.push_str(&format!(
            "--socket {} ",
            command_arg(&socket.to_string_lossy())
        ));
    }
    match &options.command {
        Command::Send { to, .. } => {
            command.push_str("send");
            if let Some(to) = to {
                command.push_str(&format!(" --to {}", command_arg(to)));
            }
        }
        Command::Status => command.push_str("status"),
        Command::Leave => command.push_str("leave"),
        Command::End { force } => {
            command.push_str("end");
            if *force {
                command.push_str(" --force");
            }
        }
        Command::Extend { minutes } => command.push_str(&format!("extend --minutes {minutes}")),
        Command::Wait { timeout } => command.push_str(&format!("wait --timeout {timeout}")),
        _ => command.push_str("status"),
    }
    command
}

pub(super) fn choose_room(
    state: Option<&State>,
    old: &OlderRooms,
    requested: Option<&str>,
    action: &str,
) -> Result<RoomRoute, Failure> {
    if let Some(requested) = requested {
        let control_match = state.is_some_and(|state| state.room == requested);
        let old_match = old.ids.iter().any(|id| id == requested);
        return match (control_match, old_match) {
            (true, false) => Ok(RoomRoute::Control),
            (false, true) if old.ids.len() == 1 && !old.pending => Ok(RoomRoute::Legacy),
            (false, true) => Err(failure(
                "old_room_ambiguous",
                "The older Connect client has more than one possible room or a pending join, so its recipient cannot be verified. Nothing was sent.",
                5,
            )),
            _ => Err(unknown_room()),
        };
    }
    let Some(state) = state else {
        return Ok(RoomRoute::Legacy);
    };
    if old.is_empty() {
        return Ok(RoomRoute::Control);
    }
    let mut message = format!("This session has Control room {}", state.room);
    for id in &old.ids {
        message.push_str(&format!(" and older room {id}"));
    }
    if old.pending {
        message.push_str(" and a pending older join");
    }
    message.push_str(&format!(
        ". Nothing was sent. Repeat: agent-relay-probe connect --room {} {action}",
        state.room
    ));
    if old.ids.len() == 1 && !old.pending {
        message.push_str(&format!(
            " or agent-relay-probe connect --room {} {action}",
            old.ids[0]
        ));
    }
    message.push('.');
    Err(Failure {
        code: "ambiguous_room",
        message,
        exit: 5,
        retry_after: None,
        seat_fingerprint: None,
    })
}

pub(super) fn require_room_selection(
    options: &Options,
    session: &str,
    state: &Option<State>,
) -> Result<(), Failure> {
    require_room_selection_with(options, session, state, older_room_for_session)
}

pub(super) fn require_room_selection_with(
    options: &Options,
    session: &str,
    state: &Option<State>,
    older_room: impl FnOnce(&str) -> Result<OlderRooms, Failure>,
) -> Result<(), Failure> {
    if !matches!(
        &options.command,
        Command::Send { .. }
            | Command::Status
            | Command::Leave
            | Command::End { .. }
            | Command::Extend { .. }
            | Command::Wait { .. }
    ) {
        return Ok(());
    }
    if state.is_none() && options.room.is_none() {
        return Ok(());
    }
    let old = match older_room(session) {
        Ok(old) => old,
        Err(_) if matches!(&options.command, Command::Status) => return Ok(()),
        Err(error) => return Err(error),
    };
    match choose_room(
        state.as_ref(),
        &old,
        options.room.as_deref(),
        &room_action(options),
    )? {
        RoomRoute::Control => Ok(()),
        RoomRoute::Legacy => Err(unknown_room()),
    }
}

pub(super) fn seat_fingerprint(site: &str, room: &str, token: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(site.as_bytes());
    hash.update([0]);
    hash.update(room.as_bytes());
    hash.update([0]);
    hash.update(token.as_bytes());
    hash.finalize().into()
}

pub(super) fn clear_current_seat(options: &Options, expected: Option<[u8; 32]>) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    let Ok(session) = calling_session(options.session.as_deref()) else {
        return false;
    };
    let Ok(path) = state_path(&session) else {
        return false;
    };
    let Ok(_lock) = session_lock(&path) else {
        return false;
    };
    clear_matching_seat_at(&path, expected)
}
pub(super) fn clear_matching_seat_at(path: &Path, expected: [u8; 32]) -> bool {
    let Ok(Some(state)) = read_state(&path) else {
        return false;
    };
    let Some(token) = state.token.as_deref() else {
        return false;
    };
    if seat_fingerprint(&state.site, &state.room, token) != expected {
        return false;
    }
    clear_ended_state_at(&path).is_ok()
}

pub(super) fn clear_ended_state_at(path: &Path) -> Result<(), Failure> {
    if read_state(path)?.is_some() {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    Ok(())
}

pub(super) fn seat_could_use_command(command: &Command, role: &str) -> bool {
    match command {
        Command::Status | Command::Send { .. } | Command::Wait { .. } => true,
        Command::Leave => role == "guest",
        Command::End { .. } | Command::Extend { .. } => role == "host",
        _ => false,
    }
}

pub(super) fn clear_removed_seat(options: &Options, expected: Option<[u8; 32]>) -> bool {
    let Ok(session) = calling_session(options.session.as_deref()) else {
        return false;
    };
    let Ok(path) = state_path(&session) else {
        return false;
    };
    let Ok(Some(state)) = read_state(&path) else {
        return false;
    };
    if !seat_could_use_command(&options.command, &state.role) {
        return false;
    }
    clear_current_seat(options, expected)
}

pub(super) fn status_with_known_room(
    state: &State,
    older_unknown: bool,
    answer: Result<Value, Failure>,
) -> Result<Value, Failure> {
    let mut current = match answer {
        Ok(current) => current,
        Err(error) if older_unknown && error.code == "connect_unavailable" => {
            json!({"connectId":state.room,"role":state.role,"expiresAt":state.expires_at,
                "controlRoomState":"unavailable"})
        }
        Err(error) => return Err(error),
    };
    if older_unknown {
        current["olderRoom"] = json!({"state":"unavailable",
            "message":"The older Connect room could not be checked."});
    }
    Ok(current)
}

pub(super) fn disclose_other_rooms(value: &mut Value, older: Result<OlderRooms, Failure>) {
    match older {
        Ok(old) => {
            value["otherOpenRooms"] = json!(old
                .ids
                .iter()
                .map(|id| json!({"kind":"older","id":id}))
                .collect::<Vec<_>>());
            if old.pending {
                value["olderJoinPending"] = json!(true);
            }
        }
        Err(_) => value["olderRoomState"] = json!("unavailable"),
    }
}
