//! A session no process holds: its app's link or its resume command, both
//! from `sessions.surfaces`. This decides only which of the two fits where
//! the session last ran, and which terminal gets the command.
use super::*;

pub(super) fn resolve(
    request: &SessionOpenRequest,
    report: &SessionLocationReport,
    surfaces: &SessionSurfaces,
    platform: Platform,
) -> SessionOpenPlan {
    let origin = report
        .latest
        .as_ref()
        .or(report.original.as_ref())
        .or_else(|| report.previous.first());
    if origin.is_some_and(|l| l.runtime.as_deref() == Some("wsl")) {
        return unavailable(
            "Resuming the original WSL distribution and terminal profile is unavailable.",
        );
    }
    let command = command(request, origin, surfaces, platform);
    let as_terminal =
        request.prefer_terminal || request.use_default_terminal || origin.is_some_and(terminal);
    if !as_terminal {
        if let Some(url) = app_link(report, origin, surfaces) {
            let mut p = link(url, None);
            p.can_resume_default = command.is_ok();
            return p;
        }
    }
    match command {
        Ok(command) => launch(request, origin, command),
        Err(reason) => unavailable(reason),
    }
}

/// The link of a Claude session its desktop app has no record of: opening it
/// imports the session there. Every other link opens what the app already has.
const IMPORT_LINK: &str = "claude://resume?";

/// The link that reopens the session in its own app, when it belongs there. A
/// session that never ran in Claude's app is not imported into it.
fn app_link(
    report: &SessionLocationReport,
    origin: Option<&SessionLocation>,
    surfaces: &SessionSurfaces,
) -> Option<String> {
    let url = url(surfaces, SessionSurfaceKind::App)?;
    if let Some(mapped) = &report.desktop_link {
        return Some(mapped.clone());
    }
    let imports = url.starts_with(IMPORT_LINK);
    (!imports || origin.is_some_and(|l| l.application == "Claude")).then_some(url)
}

/// The core's resume command, as the terminal adapters take it, or why there
/// is none.
fn command(
    request: &SessionOpenRequest,
    origin: Option<&SessionLocation>,
    surfaces: &SessionSurfaces,
    platform: Platform,
) -> Result<SessionOpenCommand, String> {
    let Some(surface) = surface(surfaces, SessionSurfaceKind::Terminal) else {
        return Err("This provider does not support resuming a local session.".into());
    };
    let Some(command) = surface.command.as_ref().filter(|_| surface.available) else {
        return Err(surface.detail.clone().unwrap_or_else(|| {
            "Agent Relay cannot resume this session. No new session was started.".into()
        }));
    };
    let Some((executable, args)) = command.argv.split_first() else {
        return Err("The core did not provide a resume command.".into());
    };
    // The core knows no folder for a Codex thread discovery does not list.
    let Some(cwd) = [
        command.directory.as_ref(),
        origin.and_then(|l| l.cwd.as_ref()),
        request.directory.as_ref(),
    ]
    .into_iter()
    .flatten()
    .find(|path| absolute_directory(path, platform)) else {
        return Err("The original working directory is unknown. Open the project in a terminal to resume this session.".into());
    };
    Ok(SessionOpenCommand {
        executable: executable.clone(),
        args: args.to_vec(),
        cwd: cwd.clone(),
        environment: Some(environment(&request.source, origin, command)),
    })
}

/// The provider stores to resume with. The core names this provider's own,
/// from where the session is kept; one it leaves out is the default. The
/// other providers' are the original process's, for agents this one starts.
fn environment(
    source: &str,
    origin: Option<&SessionLocation>,
    command: &SessionResumeCommand,
) -> BTreeMap<String, String> {
    let own = format!("{}_", source.to_ascii_uppercase());
    let mut environment = origin
        .and_then(|l| l.provider_environment.clone())
        .unwrap_or_default();
    environment.retain(|key, _| !key.starts_with(&own));
    environment.extend(command.env.clone());
    environment
}

fn launch(
    request: &SessionOpenRequest,
    origin: Option<&SessionLocation>,
    command: SessionOpenCommand,
) -> SessionOpenPlan {
    if !request.use_default_terminal
        && origin.is_some_and(|l| l.focus_capability.as_deref() == Some("tmux"))
    {
        let mut p=unavailable("The original session ran inside tmux. Restoring its socket and pane is unavailable. You can explicitly resume in your default terminal.");
        p.can_resume_default = true;
        return p;
    }
    // A command runs in a terminal: an app the session last ran in hosts none.
    let target = origin
        .filter(|l| !request.use_default_terminal && terminal(l))
        .cloned();
    let mut p = plan(SessionOpenAction::Resume, target);
    p.can_resume_default = !request.use_default_terminal && origin.is_some();
    p.command = Some(command);
    p
}
