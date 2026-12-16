use super::*;

pub(super) fn handle_extend(ctx: Context<'_>, minutes: &u32) -> Outcome {
    let Context {
        path,
        mut state,
        site,
        _lock,
        ..
    } = ctx;
    let (s, token) = active(&state, &site)?;
    let result = http(
        &site,
        Some(&s.room),
        "extend",
        "POST",
        Some(token),
        Some(json!({"extend_by_minutes":minutes})),
        Duration::from_secs(30),
    )
    .map_err(extend_failure)?;
    let mut saved = state.take().ok_or_else(unavailable)?;
    saved.expires_at = result["expires_at"].as_str().map(str::to_owned);
    save_state(&path, &saved)?;
    Ok((result, None))
}
