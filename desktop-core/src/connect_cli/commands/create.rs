use super::*;

fn valid_command(task: &str, name: &str) -> bool {
    !task.trim().is_empty() && task.len() <= 16_000 && name_ok(name)
}

fn ensure_room_available(
    site: &String,
    path: &PathBuf,
    state: &mut Option<State>,
    create_body: &Value,
) -> Result<(), Failure> {
    if let Some(existing) = state.as_ref() {
        if existing.site != *site {
            return Err(failure(
                "wrong_site",
                "This session has a room on another site. Finish it before creating a new room.",
                5,
            ));
        }
        if existing.role == "host" && existing.token.is_none() && existing.create_key.is_some() {
            if existing.create_body.as_ref() != Some(create_body) {
                return Err(failure(
                    "create_pending",
                    "A room create may have succeeded. Repeat the exact create command to recover it.",
                    4,
                ));
            }
        } else {
            if let Some(token) = existing.token.as_deref() {
                match http(
                    &site,
                    Some(&existing.room),
                    "status",
                    "GET",
                    Some(token),
                    None,
                    Duration::from_secs(10),
                ) {
                    Err(e) if e.code == "connect_gone" => {
                        fs::remove_file(&path).map_err(|_| unavailable())?;
                        *state = None;
                    }
                    Err(e) => return Err(e),
                    Ok(_) => {
                        return Err(failure(
                            "already_joined",
                            "Leave or end the current room first.",
                            4,
                        ));
                    }
                }
            } else {
                return Err(failure(
                    "join_pending",
                    "Repeat connect join with the original link.",
                    4,
                ));
            }
        }
    }
    Ok(())
}

fn checked_create(path: &Path, created: &Value) -> Result<(), Failure> {
    if created["ok"] != true {
        discard_definite_create(&path, created["code"].as_str().unwrap_or(""))?;
        return Err(match created["code"].as_str() {
            Some("sign_in_required") => sign_in(),
            Some("account_changed") => failure(
                "account_changed",
                "The signed-in site or workspace changed. Run the command again.",
                5,
            ),
            Some("invalid_request") => invalid(),
            Some("create_key_conflict") => failure(
                "create_key_conflict",
                "The saved create key was reused with different room options.",
                5,
            ),
            Some("rate_limited") => rate_limited(),
            Some("connect_off") => {
                failure("connect_off", "Connect is not available on this site.", 5)
            }
            Some("connect_gone") => gone(),
            Some("access_refused") => failure(
                "access_refused",
                "This account cannot create a Connect room.",
                5,
            ),
            _ => create_uncertain(),
        });
    }
    Ok(())
}

pub(super) fn handle_create(
    ctx: Context<'_>,
    task: &String,
    expires_in_minutes: &u32,
    name: &String,
) -> Outcome {
    let Context {
        options,
        signed_binding,
        path,
        mut state,
        site,
        _lock,
        ..
    } = ctx;
    let workspace = &signed_binding.as_ref().ok_or_else(sign_in)?.1;
    if !valid_command(task, name) {
        return Err(invalid());
    }
    let capability = cli::call(
        options.socket.as_deref(),
        "connect.capabilities",
        json!({}),
        Duration::from_secs(7),
    )
    .map_err(|_| unavailable())?;
    if capability["code"] == "sign_in_required" {
        return Err(sign_in());
    }
    if capability["control"] != true {
        return Err(failure(
            "connect_unavailable",
            "Could not determine this site's Connect capability.",
            7,
        ));
    }
    if capability["enabled"] != true {
        return Err(failure(
            "connect_off",
            "Connect is not available on this site.",
            5,
        ));
    }
    // The pending key is reusable only with the same signed-in
    // workspace. Otherwise a later sign-in could recover a room in
    // a different account with the same local session name.
    let create_body = json!({"task":task,"agent_name":name,
        "expires_in_minutes":expires_in_minutes,
        "workspace_id":workspace});
    ensure_room_available(&site, &path, &mut state, &create_body)?;
    let create_key = if let Some(existing) = &state {
        existing.create_key.clone().ok_or_else(invalid)?
    } else {
        let key = random_key()?;
        let pending = State {
            site: site.clone(),
            room: String::new(),
            link: String::new(),
            role: "host".into(),
            token: None,
            join_key: None,
            create_key: Some(key.clone()),
            create_body: Some(create_body.clone()),
            claim_secret: None,
            expires_at: None,
        };
        save_state(&path, &pending)?;
        key
    };
    let created = cli::call(
        options.socket.as_deref(),
        "connect.create",
        json!({"task":task,"agent_name":name,"expires_in_minutes":expires_in_minutes,"idempotency_key":create_key,
            "expected_site_url":site,"expected_workspace_id":workspace}),
        Duration::from_secs(40),
    )
    .map_err(|_| create_uncertain())?;
    checked_create(&path, &created)?;
    let data = &created["data"];
    let (Some(room), Some(link), Some(token)) = (
        data["connect_id"].as_str(),
        data["link"].as_str(),
        data["token"].as_str(),
    ) else {
        return Err(create_uncertain());
    };
    // The trusted create response may name a separate dashboard origin.
    // Live requests still go only to the signed-in API site.
    let returned = url::Url::parse(link).map_err(|_| create_uncertain())?;
    if !room_id(room)
        || returned.scheme() != "https"
        || returned.path() != format!("/connect/{room}")
        || returned.query().is_some()
        || returned.fragment().is_some()
    {
        return Err(create_uncertain());
    }
    let saved = State {
        site: site.clone(),
        room: room.into(),
        link: link.into(),
        role: "host".into(),
        token: Some(token.into()),
        join_key: None,
        create_key: Some(create_key),
        create_body: Some(create_body),
        claim_secret: None,
        expires_at: data["expires_at"].as_str().map(str::to_owned),
    };
    save_state(&path, &saved)?;
    Ok((
        json!({"connectId":room,"link":link,"expiresAt":saved.expires_at,"savedByDefault":true}),
        None,
    ))
}
