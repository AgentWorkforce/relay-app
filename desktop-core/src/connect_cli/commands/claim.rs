use super::*;

pub(super) fn handle_claim(ctx: Context<'_>, link: &Option<String>) -> Outcome {
    let Context {
        options,
        signed_binding,
        state,
        site,
        _lock,
        ..
    } = ctx;
    let workspace = &signed_binding.as_ref().ok_or_else(sign_in)?.1;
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
        None => read_claim_selected(&room, None, None)?,
    }
    .ok_or_else(|| {
        failure(
            "claim_missing",
            "No private claim secret is saved for that room.",
            4,
        )
    })?;
    if claim.site != site {
        return Err(failure(
            "wrong_site",
            "Sign in to the room site before claiming its saved chat.",
            5,
        ));
    }
    let answer = cli::call(
        options.socket.as_deref(),
        "connect.claim",
        json!({"connect_id":room,"claim_secret":claim.secret,
            "expected_site_url":site,"expected_workspace_id":workspace}),
        Duration::from_secs(40),
    )
    .map_err(|_| unavailable())?;
    if answer["ok"] != true {
        return Err(match answer["code"].as_str() {
            Some("sign_in_required") => sign_in(),
            Some("account_changed") => failure(
                "account_changed",
                "The signed-in site or workspace changed. Run the command again.",
                5,
            ),
            Some("claim_refused") => failure(
                "claim_refused",
                "The claim is invalid, used, or expired.",
                5,
            ),
            _ => unavailable(),
        });
    }
    remove_claim(&claim)?;
    Ok((json!({"claimed":true,"connectId":room}), None))
}
