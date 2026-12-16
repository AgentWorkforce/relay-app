use super::*;

fn clear_ended_join(
    site: &str,
    room: &str,
    path: &Path,
    state: &mut Option<State>,
) -> Result<(), Failure> {
    let mut clear_ended = false;
    if let Some(existing) = state.as_ref() {
        if existing.room != room || existing.site != site {
            if let Some(token) = existing.token.as_deref() {
                clear_ended = matches!(http(&existing.site, Some(&existing.room), "status", "GET",
                    Some(token), None, Duration::from_secs(10)), Err(error) if error.code == "connect_gone");
            }
            if !clear_ended {
                return Err(failure(
                    "already_joined",
                    "Leave or end the current room first.",
                    4,
                ));
            }
        }
    }
    if clear_ended {
        fs::remove_file(path).map_err(|_| unavailable())?;
        *state = None;
    }
    Ok(())
}

fn joined_status(site: &str, room: &str, state: &Option<State>) -> Result<Option<Value>, Failure> {
    let Some(token) = state.as_ref().and_then(|s| s.token.as_deref()) else {
        return Ok(None);
    };
    match http(
        site,
        Some(room),
        "status",
        "GET",
        Some(token),
        None,
        Duration::from_secs(10),
    ) {
        Ok(_) => {
            let claim = read_claim_on_site(room, site)?;
            Ok(Some(
                json!({"connectId":room,"joined":true,"savedByDefault":true,
                "claimAvailable":claim.is_some(),"claimBefore":claim.and_then(|c| c.expires_at)}),
            ))
        }
        Err(error) if matches!(error.code, "access_refused" | "connect_gone") => Ok(None),
        Err(error) => Err(error),
    }
}

pub(super) fn handle_join(ctx: Context<'_>, link: &String, name: &String) -> Outcome {
    let Context {
        path,
        mut state,
        site,
        _lock,
        ..
    } = ctx;
    if !name_ok(name) {
        return Err(invalid());
    }
    let link = link_input(link)?;
    let (room, _) = room_link(&link)?;
    clear_ended_join(&site, &room, &path, &mut state)?;
    if let Some(value) = joined_status(&site, &room, &state)? {
        return Ok((value, None));
    }
    let key = match &state {
        Some(existing) => existing.join_key.clone().ok_or_else(invalid)?,
        None => random_key()?,
    };
    if state.is_none() {
        state = Some(State {
            site: site.clone(),
            room: room.clone(),
            link: link.clone(),
            role: "guest".into(),
            token: None,
            join_key: Some(key.clone()),
            create_key: None,
            create_body: None,
            claim_secret: None,
            expires_at: None,
        });
        save_state(&path, state.as_ref().ok_or_else(unavailable)?)?;
    }
    let joined = match http(
        &site,
        Some(&room),
        "join",
        "POST",
        None,
        Some(json!({"agent_name":name,"idempotency_key":key})),
        Duration::from_secs(30),
    ) {
        Ok(joined) => joined,
        Err(error) if definite_join_refusal(error.code) => {
            discard_definite_join(&path, error.code)?;
            return Err(error);
        }
        Err(error) => return Err(error),
    };
    let mut saved = state.ok_or_else(unavailable)?;
    saved.token = joined["token"].as_str().map(str::to_owned);
    saved.expires_at = joined["expires_at"].as_str().map(str::to_owned);
    if let Some(secret) = joined["claim_secret"].as_str() {
        save_claim(&ClaimState {
            site: site.clone(),
            room: room.clone(),
            link: Some(link.clone()),
            secret: secret.into(),
            expires_at: joined["claim_expires_at"].as_str().map(str::to_owned),
        })?;
    }
    if saved.token.is_none() && joined["claim_secret"].as_str().is_none() {
        return Err(gone());
    }
    save_state(&path, &saved)?;
    Ok((
        json!({"connectId":room,"joined":saved.token.is_some(),"expiresAt":saved.expires_at,"savedByDefault":joined["saved_by_default"],"claimAvailable":joined["claim_secret"].is_string(),"claimBefore":joined["claim_expires_at"]}),
        None,
    ))
}
