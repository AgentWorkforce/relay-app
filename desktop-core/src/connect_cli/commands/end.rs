use super::*;

pub(super) fn handle_end(ctx: Context<'_>) -> Outcome {
    let Context {
        options,
        path,
        state,
        site,
        _lock,
        ..
    } = ctx;
    if matches!(options.command, Command::Leave)
        && state
            .as_ref()
            .is_some_and(|s| s.role == "guest" && s.token.is_none())
    {
        let pending = state.as_ref().ok_or_else(unavailable)?;
        let claim = read_claim_on_site(&pending.room, &pending.site)?;
        fs::remove_file(&path).map_err(|_| unavailable())?;
        return Ok((
            json!({"left":true,"joinPending":true,"claimAvailable":claim.is_some(),
            "claimBefore":claim.and_then(|c| c.expires_at),"claimLink":pending.link}),
            None,
        ));
    }
    let (s, token) = active(&state, &site)?;
    let action = if matches!(options.command, Command::End { .. }) {
        "end"
    } else {
        "leave"
    };
    let result = match http(
        &site,
        Some(&s.room),
        action,
        "POST",
        Some(token),
        Some(if action == "end" {
            json!({"force":matches!(options.command, Command::End { force: true })})
        } else {
            json!({})
        }),
        Duration::from_secs(30),
    ) {
        Ok(result) => result,
        Err(error) if action == "leave" && error.code == "connect_gone" => {
            json!({"left":true,"roomEnded":true})
        }
        Err(error) => return Err(error),
    };
    fs::remove_file(&path).map_err(|_| unavailable())?;
    let mut claim = read_claim_on_site(&s.room, &s.site)?;
    if let (Some(saved), Some(expiry)) = (claim.as_mut(), result["claim_expires_at"].as_str()) {
        saved.expires_at = Some(expiry.to_owned());
        save_claim(saved)?;
    }
    Ok((
        json!({"result":result,"claimBefore":claim.as_ref().and_then(|c| c.expires_at.clone()),"claimLink":s.link,"claimAvailable":claim.is_some()}),
        None,
    ))
}
