use super::*;

pub(super) fn handle_status(ctx: Context<'_>) -> Outcome {
    let Context {
        session,
        state,
        site,
        _lock,
        ..
    } = ctx;
    let (s, token) = active(&state, &site)?;
    let older_unknown = older_room_for_session(&session).is_err();
    let current = http(
        &site,
        Some(&s.room),
        "status",
        "GET",
        Some(token),
        None,
        Duration::from_secs(30),
    );
    Ok((status_with_known_room(s, older_unknown, current)?, None))
}
