use super::*;

pub(super) fn saved_state_result(options: &Options) -> Result<Option<State>, Failure> {
    let session = calling_session(options.session.as_deref())?;
    let path = state_path(&session)?;
    read_state(&path)
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) struct OlderRooms {
    pub(super) ids: Vec<String>,
    pub(super) pending: bool,
}

impl OlderRooms {
    pub(super) fn add(&mut self, id: &str) {
        if !self.ids.iter().any(|known| known == id) {
            self.ids.push(id.to_owned());
        }
    }
    pub(super) fn merge(&mut self, other: OlderRooms) {
        for id in other.ids {
            self.add(&id);
        }
        self.pending |= other.pending;
    }
    pub(super) fn is_empty(&self) -> bool {
        self.ids.is_empty() && !self.pending
    }
}

pub(super) fn old_state_unreadable() -> Failure {
    failure(
        "old_room_unreadable",
        "Could not verify the older Connect room. Nothing was sent; retry after the older room state is available.",
        5,
    )
}

pub(super) fn old_room_ended(row: &Value, id: &str) -> bool {
    let site = match row["cloud_site"].as_str() {
        Some(site) => site,
        None => agent_relay_node::relay::links::built_in_site_url(),
    };
    let Ok(parsed) = url::Url::parse(site) else {
        return false;
    };
    let url = format!(
        "{}/connect/{id}.json",
        parsed.origin().ascii_serialization()
    );
    let Ok(answer) = connect_http::send_blocking(
        "GET",
        &url,
        None,
        None,
        Duration::from_secs(2),
        connect_http::MAX_PROJECTION,
    ) else {
        return false;
    };
    matches!(answer.status, 404 | 410)
        && matches!(
            answer.body["error"]["code"]
                .as_str()
                .or_else(|| answer.body["error"].as_str()),
            Some("connect_ended" | "connect_expired" | "connect_not_found")
        )
}

/// Older Connect keeps its own private local room store. A host may extend a
/// room after this member's saved expiry, so only a confirmed ended response
/// excludes that membership. An uncertain response remains a possible room.
pub(super) fn older_room_in(data_dir: &Path, session: &str) -> Result<OlderRooms, Failure> {
    let path = data_dir.join("connect-sessions.json");
    if !path.exists() {
        return Ok(OlderRooms::default());
    }
    let meta = fs::symlink_metadata(&path).map_err(|_| old_state_unreadable())?;
    if !meta.is_file()
        || meta.len() > 4 * 1024 * 1024
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(old_state_unreadable());
    }
    let value: Value = serde_json::from_slice(&fs::read(path).map_err(|_| old_state_unreadable())?)
        .map_err(|_| old_state_unreadable())?;
    if value["version"] != 1 {
        return Err(old_state_unreadable());
    }
    let rows = value["sessions"]
        .as_array()
        .ok_or_else(old_state_unreadable)?;
    let mut found = OlderRooms::default();
    for row in rows.iter().filter(|row| row["target"]["id"] == session) {
        let id = row["connect_id"]
            .as_str()
            .ok_or_else(old_state_unreadable)?;
        let expiry = row["expires_at"]
            .as_str()
            .ok_or_else(old_state_unreadable)?;
        let _saved_expiry =
            chrono::DateTime::parse_from_rfc3339(expiry).map_err(|_| old_state_unreadable())?;
        if !legacy_id(id) && !room_id(id) {
            return Err(old_state_unreadable());
        }
        if old_room_ended(row, id) {
            continue;
        }
        found.add(id);
    }
    found.pending = value["join_attempts"].as_object().is_some_and(|rows| {
        rows.iter().any(|(key, row)| {
            key.split_once(':').is_some_and(|(_, id)| id == session)
                && row["expires_at_ms"]
                    .as_i64()
                    .is_some_and(|expires| expires > chrono::Utc::now().timestamp_millis())
        })
    });
    Ok(found)
}

pub(super) fn socket_is_same_session(identity: &Value, session: &str) -> bool {
    identity["data"]["session_id"].as_str() == Some(session)
}

#[cfg(not(windows))]
pub(super) fn old_socket_absent(socket: &Path) -> bool {
    !socket.exists()
}

#[cfg(windows)]
pub(super) fn old_socket_absent(socket: &Path) -> bool {
    // An immediate local pipe open distinguishes a missing core from a busy
    // pipe. Other errors are handled as present but unreadable by the caller.
    match OpenOptions::new().read(true).write(true).open(socket) {
        Ok(_) => false,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

pub(super) fn old_socket_reply(
    socket: &Path,
    path: &str,
    timeout: Duration,
) -> Result<Option<(u16, Vec<u8>)>, Failure> {
    match cli::socket_response_with_headers(socket, "GET", path, &[], timeout, &[]) {
        Ok(answer) => Ok(Some(answer)),
        Err(_) if old_socket_absent(socket) => Ok(None),
        Err(_) => Err(old_state_unreadable()),
    }
}

pub(super) fn older_room_on_socket(
    socket: &Path,
    session: &str,
) -> Result<Option<OlderRooms>, Failure> {
    let Some((200, identity)) = old_socket_reply(socket, "/whoami", Duration::from_secs(2))? else {
        return Ok(None);
    };
    let identity: Value = serde_json::from_slice(&identity).map_err(|_| old_state_unreadable())?;
    if !socket_is_same_session(&identity, session) {
        return Ok(None);
    }
    let Some((200, bytes)) =
        old_socket_reply(socket, "/connect/local-state", Duration::from_secs(2))?
    else {
        return Ok(None);
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| old_state_unreadable())?;
    if value["ok"] != true {
        return Ok(None);
    }
    if value["data"]["active"] != true {
        return Ok(Some(OlderRooms::default()));
    }
    let mut found = OlderRooms::default();
    match old_socket_reply(socket, "/connect/status", Duration::from_secs(3))? {
        Some((200, bytes)) => {
            let status: Value =
                serde_json::from_slice(&bytes).map_err(|_| old_state_unreadable())?;
            let id = status["data"]["connect_id"]
                .as_str()
                .ok_or_else(old_state_unreadable)?;
            if !legacy_id(id) && !room_id(id) {
                return Err(old_state_unreadable());
            }
            let expiry = status["data"]["expires_at"]
                .as_str()
                .ok_or_else(old_state_unreadable)?;
            let expires =
                chrono::DateTime::parse_from_rfc3339(expiry).map_err(|_| old_state_unreadable())?;
            if expires > chrono::Utc::now() {
                found.add(id);
            }
        }
        Some((code, bytes)) if code == 404 || code == 410 => {
            let status: Value =
                serde_json::from_slice(&bytes).map_err(|_| old_state_unreadable())?;
            let error = status["error"]["code"].as_str();
            if !matches!(
                error,
                Some("connect_ended" | "connect_expired" | "connect_not_found")
            ) {
                found.pending = true;
            }
        }
        _ => found.pending = true,
    }
    Ok(Some(found))
}

pub(super) fn older_room_for_session(session: &str) -> Result<OlderRooms, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    let env = |key: &str| std::env::var(key).ok();
    // A custom desktop data directory still advertises its current socket.
    // Ask both the desktop and the older private core before looking at the
    // ordinary on-disk locations.
    let mut found = OlderRooms::default();
    if let Ok(socket) =
        cli::pointed_socket(&home, &agent_relay_node::relay::outbound::Build::Production)
    {
        if let Some(rooms) = older_room_on_socket(&socket, session)? {
            found.merge(rooms);
        }
    }
    let private = home.join(".agentworkforce/connect-cli/com.agentrelay.desktop.connect");
    let private_socket = agent_relay_node::relay::outbound::default_socket(
        &env,
        &private,
        agent_relay_node::relay::peer::current_uid(),
    );
    if let Some(rooms) = older_room_on_socket(&private_socket, session)? {
        found.merge(rooms);
    }
    let desktop = agent_relay_node::relay::app_store::default_data_dir(&env, &home);
    found.merge(older_room_in(&desktop, session)?);
    found.merge(older_room_in(&private, session)?);
    Ok(found)
}

/// The room the pinned older client would use now. It prefers its private
/// core, then an older Desktop core. A saved file alone cannot prove where a
/// send, leave or status request would go.
pub(super) fn older_client_target(session: &str) -> Result<Option<String>, Failure> {
    let home = paths::home().map_err(|_| old_state_unreadable())?;
    let env = |key: &str| std::env::var(key).ok();
    let private = home.join(".agentworkforce/connect-cli/com.agentrelay.desktop.connect");
    let private_socket = agent_relay_node::relay::outbound::default_socket(
        &env,
        &private,
        agent_relay_node::relay::peer::current_uid(),
    );
    if !old_socket_absent(&private_socket) {
        match older_room_on_socket(&private_socket, session)? {
            Some(rooms) if rooms.ids.len() == 1 && !rooms.pending => {
                return Ok(rooms.ids.into_iter().next());
            }
            Some(rooms) if rooms.is_empty() && older_room_in(&private, session)?.is_empty() => {}
            _ => return Err(old_state_unreadable()),
        }
    }
    let Ok(desktop) =
        cli::pointed_socket(&home, &agent_relay_node::relay::outbound::Build::Production)
    else {
        return Ok(None);
    };
    if old_socket_absent(&desktop) {
        return Ok(None);
    }
    match older_room_on_socket(&desktop, session)? {
        Some(rooms) if rooms.ids.len() == 1 && !rooms.pending => Ok(rooms.ids.into_iter().next()),
        Some(rooms) if rooms.is_empty() => Ok(None),
        _ => Err(old_state_unreadable()),
    }
}
