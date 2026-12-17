use super::*;

pub(super) fn status(socket: Option<&Path>) -> Result<(String, String), Failure> {
    let value = cli::call(socket, "account.status", json!({}), Duration::from_secs(40))
        .map_err(|_| unavailable())?;
    if value["state"] != "signed_in" || value["needs_sign_in"] == true {
        return Err(sign_in());
    }
    let site = value["site_url"].as_str().ok_or_else(sign_in)?;
    let workspace = value["workspace_id"].as_str().ok_or_else(sign_in)?;
    Ok((site.to_owned(), workspace.to_owned()))
}

pub(super) fn calling_session(explicit: Option<&str>) -> Result<String, Failure> {
    if let Some(session) = explicit {
        if !session.trim().is_empty()
            && session.len() <= 128
            && !session.chars().any(char::is_control)
        {
            return Ok(session.to_owned());
        }
        return Err(invalid());
    }
    let exe = std::env::current_exe().map_err(|_| session_required())?;
    let output = std::process::Command::new(exe)
        .arg("whoami")
        .output()
        .map_err(|_| session_required())?;
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|_| session_required())?;
    if !output.status.success() {
        return Err(session_required());
    }
    session_from_whoami(&value).ok_or_else(session_required)
}

pub(super) fn session_from_whoami(value: &Value) -> Option<String> {
    value["data"]["session_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

pub(super) fn state_path(session: &str) -> Result<PathBuf, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    let key = format!("{:x}", Sha256::digest(session.as_bytes()));
    Ok(home
        .join(".agentworkforce/desktop/control-connect")
        .join(format!("{key}.json")))
}

/// A failed session lookup cannot prove that no other session has a saved
/// Control seat. Check only for filenames; room tokens are never opened here.
pub(super) fn any_control_state_file() -> Result<bool, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    let root = home.join(".agentworkforce/desktop/control-connect");
    control_state_file_at(&root)
}

pub(super) fn control_state_file_at(root: &Path) -> Result<bool, Failure> {
    if !root.exists() {
        return Ok(false);
    }
    let meta = fs::symlink_metadata(root).map_err(|_| unavailable())?;
    if !meta.is_dir()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect state directory is not private to you.",
            5,
        ));
    }
    for (index, entry) in fs::read_dir(root).map_err(|_| unavailable())?.enumerate() {
        if index >= 1024 {
            return Err(unavailable());
        }
        let entry = entry.map_err(|_| unavailable())?;
        if entry
            .path()
            .extension()
            .is_some_and(|value| value == "json")
        {
            return Ok(true);
        }
    }
    Ok(false)
}
pub(super) fn session_lock(path: &Path) -> Result<File, Failure> {
    let lock = path.with_extension("lock");
    platform::fs::create_private_dir_all(lock.parent().ok_or_else(unavailable)?)
        .map_err(|_| unavailable())?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    let file = platform::fs::no_follow(platform::fs::private(&mut options))
        .open(&lock)
        .map_err(|_| unavailable())?;
    let meta = file.metadata().map_err(|_| unavailable())?;
    if !meta.is_file()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect lock is not a private file owned by you.",
            5,
        ));
    }
    FileExt::try_lock_exclusive(&file).map_err(|_| {
        failure(
            "connect_busy",
            "Another Connect command is updating this session. Retry shortly.",
            7,
        )
    })?;
    Ok(file)
}
pub(super) fn updates_local_state(command: &Command) -> bool {
    matches!(
        command,
        Command::Create { .. }
            | Command::Join { .. }
            | Command::Leave
            | Command::End { .. }
            | Command::Extend { .. }
            | Command::Claim { .. }
            | Command::OptOut { .. }
            | Command::Discard { .. }
    )
}
pub(super) fn claim_root() -> Result<PathBuf, Failure> {
    let home = paths::home().map_err(|_| unavailable())?;
    Ok(home.join(".agentworkforce/desktop/control-connect/claims"))
}
pub(super) fn room_claim_dir(root: &Path, room: &str) -> PathBuf {
    let key = format!("{:x}", Sha256::digest(room.as_bytes()));
    root.join(key)
}
pub(super) fn claim_path_at(root: &Path, site: &str, room: &str) -> PathBuf {
    let key = format!("{:x}", Sha256::digest(site.as_bytes()));
    room_claim_dir(root, room).join(format!("{key}.json"))
}
pub(super) fn claim_path(site: &str, room: &str) -> Result<PathBuf, Failure> {
    Ok(claim_path_at(&claim_root()?, site, room))
}
pub(super) fn legacy_claim_path(room: &str) -> Result<PathBuf, Failure> {
    let key = format!("{:x}", Sha256::digest(room.as_bytes()));
    Ok(claim_root()?.join(format!("{key}.json")))
}
pub(super) fn save_claim(claim: &ClaimState) -> Result<(), Failure> {
    let path = claim_path(&claim.site, &claim.room)?;
    save_claim_at(&path, claim)?;
    let legacy = legacy_claim_path(&claim.room)?;
    if legacy.exists()
        && read_claim_at(&legacy)?
            .is_some_and(|old| old.site == claim.site && old.room == claim.room)
    {
        fs::remove_file(legacy).map_err(|_| unavailable())?;
    }
    Ok(())
}
pub(super) fn save_claim_at(path: &Path, claim: &ClaimState) -> Result<(), Failure> {
    platform::fs::write_private(
        &path,
        &serde_json::to_vec(claim).map_err(|_| unavailable())?,
    )
    .map_err(|_| unavailable())
}
pub(super) fn read_claims_at(root: &Path, room: &str) -> Result<Vec<ClaimState>, Failure> {
    if !root.exists() {
        return Ok(Vec::new());
    }
    let meta = fs::symlink_metadata(root).map_err(|_| unavailable())?;
    if !meta.is_dir()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect claims directory is not private to you.",
            5,
        ));
    }
    let mut claims = Vec::new();
    let legacy = root.join(format!("{:x}.json", Sha256::digest(room.as_bytes())));
    if let Some(claim) = read_claim_at(&legacy)? {
        if claim.room == room {
            claims.push(claim);
        }
    }
    let directory = room_claim_dir(root, room);
    if !directory.exists() {
        return Ok(claims);
    }
    let meta = fs::symlink_metadata(&directory).map_err(|_| unavailable())?;
    if !meta.is_dir()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect room claims directory is not private to you.",
            5,
        ));
    }
    for (index, entry) in fs::read_dir(directory)
        .map_err(|_| unavailable())?
        .enumerate()
    {
        if index >= 128 {
            return Err(failure(
                "claim_unavailable",
                "Too many sites have saved Connect claims for this room.",
                5,
            ));
        }
        let path = entry.map_err(|_| unavailable())?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let Some(claim) = read_claim_at(&path)? else {
            continue;
        };
        if claim.room == room {
            claims.push(claim);
        }
    }
    Ok(claims)
}
pub(super) fn read_claim_selected(
    room: &str,
    site: Option<&str>,
    link: Option<&str>,
) -> Result<Option<ClaimState>, Failure> {
    let claims = read_claims_at(&claim_root()?, room)?;
    select_claim(claims, site, link)
}
pub(super) fn select_claim(
    claims: Vec<ClaimState>,
    site: Option<&str>,
    link: Option<&str>,
) -> Result<Option<ClaimState>, Failure> {
    let mut matching: Vec<ClaimState> = claims
        .into_iter()
        .filter(|claim| site.is_none_or(|site| claim.site == site))
        .collect();
    if let Some(link) = link {
        let exact: Vec<ClaimState> = matching
            .iter()
            .filter(|claim| claim.link.as_deref() == Some(link))
            .cloned()
            .collect();
        if exact.len() == 1 {
            return Ok(exact.into_iter().next());
        }
        // A different saved link must never select this room's claim merely
        // because its UUID matches. Only files predating the stored link may
        // use the unique-claim compatibility path below.
        matching.retain(|claim| claim.link.is_none());
    }
    if matching.len() > 1 {
        return Err(failure("claim_ambiguous", "More than one site has a saved claim for this room ID. Use the original link for the intended site.", 5));
    }
    Ok(matching.pop())
}
pub(super) fn read_claim_on_site(room: &str, site: &str) -> Result<Option<ClaimState>, Failure> {
    read_claim_selected(room, Some(site), None)
}
pub(super) fn read_claim_for_link(room: &str, link: &str) -> Result<Option<ClaimState>, Failure> {
    read_claim_selected(room, None, Some(link))
}
pub(super) fn remove_claim(claim: &ClaimState) -> Result<(), Failure> {
    let path = claim_path(&claim.site, &claim.room)?;
    if path.exists() {
        fs::remove_file(path).map_err(|_| unavailable())?;
    }
    let legacy = legacy_claim_path(&claim.room)?;
    if legacy.exists()
        && read_claim_at(&legacy)?
            .is_some_and(|old| old.site == claim.site && old.room == claim.room)
    {
        fs::remove_file(legacy).map_err(|_| unavailable())?;
    }
    Ok(())
}
pub(super) fn read_claim_at(path: &Path) -> Result<Option<ClaimState>, Failure> {
    if !path.exists() {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(&path).map_err(|_| unavailable())?;
    if !meta.is_file()
        || meta.len() > 16 * 1024
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect claim is not a private file owned by you.",
            5,
        ));
    }
    let claim: ClaimState = serde_json::from_slice(&fs::read(path).map_err(|_| unavailable())?)
        .map_err(|_| unavailable())?;
    if claim
        .expires_at
        .as_deref()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .is_some_and(|at| at <= chrono::Utc::now())
    {
        fs::remove_file(path).map_err(|_| unavailable())?;
        return Ok(None);
    }
    Ok(Some(claim))
}
pub(super) fn read_state(path: &Path) -> Result<Option<State>, Failure> {
    if !path.exists() {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(path).map_err(|_| unavailable())?;
    if !meta.is_file()
        || !platform::fs::owned_by_current_user(&meta)
        || !platform::fs::private_to_owner(&meta, 0o077)
    {
        return Err(failure(
            "unsafe_state",
            "Connect state is not a private file owned by you.",
            5,
        ));
    }
    serde_json::from_slice(&fs::read(path).map_err(|_| unavailable())?)
        .map(Some)
        .map_err(|_| unavailable())
}
pub(super) fn save_state(path: &Path, state: &State) -> Result<(), Failure> {
    platform::fs::write_private(path, &serde_json::to_vec(state).map_err(|_| unavailable())?)
        .map_err(|_| unavailable())
}
