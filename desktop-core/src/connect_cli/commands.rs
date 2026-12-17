use super::*;

mod claim;
mod create;
mod end;
mod extend;
mod join;
mod opt_out;
mod send;
mod status;
mod wait;

type Outcome = Result<(Value, Option<(State, Vec<String>)>), Failure>;
struct Context<'a> {
    options: &'a Options,
    signed_binding: Option<(String, String)>,
    session: String,
    path: PathBuf,
    _lock: Option<File>,
    state: Option<State>,
    site: String,
}

fn session_for_command(options: &Options) -> Result<String, Failure> {
    let error = match calling_session(options.session.as_deref()) {
        Ok(session) => return Ok(session),
        Err(error) => error,
    };
    if options.session.is_some() {
        return Err(error);
    }
    let link = match &options.command {
        Command::Claim { link: Some(link) } | Command::OptOut { link: Some(link) } => link,
        _ => return Err(error),
    };
    let link = link_input(link)?;
    Ok(format!("link:{}", room_link(&link)?.0))
}

fn site_for_command(
    options: &Options,
    state: &Option<State>,
    signed_binding: &Option<(String, String)>,
) -> Result<String, Failure> {
    match &options.command {
        Command::Create { .. } | Command::Claim { .. } => signed_binding
            .as_ref()
            .map(|binding| binding.0.clone())
            .ok_or_else(sign_in),
        Command::Join { link, .. } => {
            let link = link_input(link)?;
            let (room, _) = room_link(&link)?;
            match state.as_ref() {
                Some(existing)
                    if existing.role == "guest"
                        && existing.room == room
                        && existing.link == link =>
                {
                    Ok(existing.site.clone())
                }
                _ => Ok(invite_site(&link)?.1),
            }
        }
        Command::OptOut { link: Some(link) } => {
            let link = link_input(link)?;
            let (room, _) = room_link(&link)?;
            let claim = read_claim_for_link(&room, &link)?;
            optout_site(
                state.as_ref().filter(|seat| seat.link == link),
                &room,
                claim.as_ref(),
            )
        }
        _ => state
            .as_ref()
            .map(|state| state.site.clone())
            .ok_or_else(|| failure("not_joined", "Join or create a Connect room first.", 4)),
    }
}

fn migrate_claim(path: &Path, state: &mut Option<State>) -> Result<(), Failure> {
    let Some(state_ref) = state.as_mut() else {
        return Ok(());
    };
    let Some(old_secret) = state_ref.claim_secret.take() else {
        return Ok(());
    };
    save_claim(&ClaimState {
        site: state_ref.site.clone(),
        room: state_ref.room.clone(),
        link: Some(state_ref.link.clone()),
        secret: old_secret,
        expires_at: None,
    })?;
    save_state(path, state_ref)
}

fn dispatch(ctx: Context<'_>) -> Outcome {
    match &ctx.options.command {
        Command::Create {
            task,
            expires_in_minutes,
            name,
        } => create::handle_create(ctx, task, expires_in_minutes, name),
        Command::Join { link, name } => join::handle_join(ctx, link, name),
        Command::Status => status::handle_status(ctx),
        Command::Send {
            to,
            idempotency_key,
        } => send::handle_send(ctx, to, idempotency_key),
        Command::Extend { minutes } => extend::handle_extend(ctx, minutes),
        Command::End { .. } | Command::Leave => end::handle_end(ctx),
        Command::Claim { link } => claim::handle_claim(ctx, link),
        Command::OptOut { link } => opt_out::handle_opt_out(ctx, link),
        Command::Wait { timeout } => wait::handle_wait(ctx, timeout),
        Command::Discard { .. } => Err(invalid()),
    }
}

pub(super) fn run_command(
    options: &Options,
) -> Result<(Value, Option<(State, Vec<String>)>), Failure> {
    if options.room.is_some() && !is_room_command(&options.command) {
        return Err(invalid());
    }
    let signed_binding = if matches!(
        &options.command,
        Command::Create { .. } | Command::Claim { .. }
    ) {
        Some(status(options.socket.as_deref())?)
    } else {
        None
    };
    let session = session_for_command(options)?;
    let path = state_path(&session)?;
    let _lock = if updates_local_state(&options.command) {
        Some(session_lock(&path)?)
    } else {
        None
    };
    let mut state = read_state(&path)?;
    if let Command::Discard { force } = options.command {
        return Ok((discard_pending(&path, state.as_ref(), force)?, None));
    }
    require_room_selection(options, &session, &state)?;
    let site = site_for_command(options, &state, &signed_binding)?;
    migrate_claim(&path, &mut state)?;
    let ctx = Context {
        options,
        signed_binding,
        session,
        path,
        _lock,
        state,
        site,
    };
    dispatch(ctx)
}
