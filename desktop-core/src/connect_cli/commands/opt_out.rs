use super::*;

pub(super) fn handle_opt_out(ctx: Context<'_>, link: &Option<String>) -> Outcome {
    let Context {
        state, site, _lock, ..
    } = ctx;
    let original_link = link.as_deref().map(link_input).transpose()?;
    let room = match original_link.as_deref() {
        Some(link) => room_link(link)?.0,
        None => state.as_ref().map(|s| s.room.clone()).ok_or_else(|| {
            failure(
                "link_required",
                "Pass the original room link after leaving or ending a room.",
                2,
            )
        })?,
    };
    let claim = match original_link.as_deref() {
        Some(link) => read_claim_for_link(&room, link)?,
        None => read_claim_on_site(&room, &site)?,
    };
    if claim.as_ref().is_some_and(|claim| claim.site != site) {
        return Err(failure(
            "wrong_site",
            "The saved claim belongs to another site.",
            5,
        ));
    }
    let seat = state
        .as_ref()
        .filter(|s| s.room == room && original_link.as_deref().is_none_or(|link| s.link == link))
        .and_then(|s| s.token.as_deref());
    if seat.is_none() && claim.is_none() {
        return Err(failure(
            "claim_missing",
            "No active seat or private claim secret is saved for that room.",
            4,
        ));
    }
    let first = if let Some(token) = seat {
        http(
            &site,
            Some(&room),
            "opt-out",
            "POST",
            Some(token),
            Some(json!({})),
            Duration::from_secs(30),
        )
    } else {
        Err(gone())
    };
    let result = match (first, claim.as_ref()) {
        (Ok(value), _) => value,
        (Err(error), None) => return Err(error),
        (Err(error), Some(_))
            if !matches!(error.code, "connect_gone" | "access_refused") && seat.is_some() =>
        {
            return Err(error);
        }
        (Err(_), Some(claim)) => http(
            &site,
            Some(&room),
            "opt-out",
            "POST",
            None,
            Some(json!({"claim_secret":claim.secret})),
            Duration::from_secs(30),
        )?,
    };
    if let Some(claim) = claim.as_ref() {
        remove_claim(claim)?;
    }
    Ok((result, None))
}
