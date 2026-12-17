//! Agent Relay Desktop's `agent-relay-probe`: the public core's command line
//! with the private layer's plugins and commands, and the session collector's.

use agent_relay_desktop_core::{
    account, claude_attestation, command_line, feed_headers, feed_verify, history, mcp_headers,
};
use agent_relay_node::relay::daemon::{self, PluginBuilder};

const DIRECT_OLDER_CONNECT: &str = "AGENT_RELAY_PROBE_DIRECT_OLDER_CONNECT";

fn main() {
    let older_handoff = std::env::var_os(DIRECT_OLDER_CONNECT);
    std::env::remove_var(DIRECT_OLDER_CONNECT);
    let given: Vec<String> = std::env::args().skip(1).collect();
    let arguments = command_line::without_relay_word(given.clone());
    // Offline maintenance never enters install/profile/account/daemon startup.
    if let Some(code) = history::storage_maintenance::dispatch(&arguments) {
        std::process::exit(code);
    }
    // Before any startup work, so the core and the collector notice an
    // installer replacing this executable while they are still starting.
    agent_relay_desktop_core::executable_identity::capture_at_start();
    daemon::set_plugin_builder(PluginBuilder {
        profile: account::client_profile,
        session_sources: history::sources::session_sources,
        finish: |local, config, options| {
            let plugins = account::with_account(local, config, options.headless);
            agent_relay_desktop_core::subscription_usage::install(plugins, config)
        },
    });
    // The first pass has already checked room selection and removed options
    // that the older client cannot parse. Do not select a room a second time.
    if let Some(marker) = older_handoff {
        dispatch_older_handoff(&marker, &given, &arguments);
    }
    // Hooks and header helpers earlier versions wrote say `relay <command>`.
    if let Some((text, code)) = command_line::answer(&arguments) {
        if code == 0 {
            print!("{text}");
        } else {
            eprint!("{text}");
        }
        std::process::exit(code);
    }
    if let [command, rest @ ..] = arguments.as_slice() {
        match command.as_str() {
            "copilot-mcp-observe" => std::process::exit(
                agent_relay_desktop_core::copilot_dispatch::observer::run(rest),
            ),
            "copilot-mcp" => {
                std::process::exit(agent_relay_desktop_core::copilot_dispatch::main(rest))
            }
            "setup" => std::process::exit(agent_relay_desktop_core::onboarding::run(rest)),
            "share" => std::process::exit(agent_relay_desktop_core::share::run(rest)),
            "connect" => dispatch_connect(rest),
            "mcp-headers" => std::process::exit(mcp_headers::run(rest)),
            "feed-headers" => std::process::exit(feed_headers::run(rest)),
            "feed" => std::process::exit(feed_verify::run(rest)),
            "service-callers" => std::process::exit(
                agent_relay_desktop_core::service_callers::command::run(rest),
            ),
            "claude-attestation-hook" => std::process::exit(claude_attestation::hook::main(rest)),
            agent_relay_desktop_core::cursor_dispatch::SUBCOMMAND => {
                std::process::exit(agent_relay_desktop_core::cursor_dispatch::main(rest))
            }
            agent_relay_desktop_core::antigravity_dispatch::SUBCOMMAND => {
                std::process::exit(agent_relay_desktop_core::antigravity_dispatch::main(rest))
            }
            agent_relay_desktop_core::cursor_guide::SUBCOMMAND => {
                std::process::exit(agent_relay_desktop_core::cursor_guide::main(rest))
            }
            "teammate-context-hook" => {
                std::process::exit(agent_relay_desktop_core::teammate_context::main(rest))
            }
            _ => {}
        }
    }
    if arguments.len() != given.len() {
        // The core parses the process's own arguments: run it without the word.
        run_again(&arguments, None);
    }
    if history::probe::surface::handles(&arguments) {
        history::probe::main();
    } else {
        agent_relay_node::cli::main();
    }
}

fn dispatch_older_handoff(marker: &std::ffi::OsStr, given: &[String], arguments: &[String]) -> ! {
    if given != arguments {
        invalid_older_handoff();
    }
    let [word, rest @ ..] = arguments else {
        invalid_older_handoff();
    };
    if word != "connect" {
        invalid_older_handoff();
    }
    match agent_relay_desktop_core::connect_cli::verify_older_handoff(
        marker.to_str().unwrap_or(""),
        rest,
    ) {
        Ok(()) => agent_relay_node::cli::main(),
        Err(refusal) => print_connect_refusal(refusal),
    }
    std::process::exit(0)
}

fn invalid_older_handoff() -> ! {
    eprintln!("old_room_changed: Invalid older Connect handoff. Nothing was sent.");
    std::process::exit(5)
}

fn print_connect_refusal((code, json, message): (i32, bool, String)) -> ! {
    if json {
        println!("{message}");
    } else {
        eprintln!("{message}");
    }
    std::process::exit(code)
}

fn dispatch_connect(rest: &[String]) {
    let expanded = agent_relay_desktop_core::connect_cli::expand_link_stdin(rest);
    let control = agent_relay_desktop_core::connect_cli::handles(&expanded);
    match agent_relay_desktop_core::connect_cli::route_after_expansion(rest, &expanded, control) {
        agent_relay_desktop_core::connect_cli::ProbeConnectRoute::Control => {
            std::process::exit(agent_relay_desktop_core::connect_cli::run(&expanded))
        }
        agent_relay_desktop_core::connect_cli::ProbeConnectRoute::RefuseLegacy {
            code,
            json,
            message,
        } => {
            print_connect_refusal((code, json, message));
        }
        agent_relay_desktop_core::connect_cli::ProbeConnectRoute::Legacy => {
            let legacy = agent_relay_desktop_core::connect_cli::legacy_arguments(rest);
            if legacy != rest {
                let marker =
                    match agent_relay_desktop_core::connect_cli::prepare_older_handoff(rest) {
                        Ok(marker) => marker,
                        Err(refusal) => print_connect_refusal(refusal),
                    };
                let mut forwarded = vec!["connect".to_owned()];
                forwarded.extend(legacy);
                run_again(&forwarded, Some(&marker));
            }
        }
    }
}

/// Runs this binary again with `arguments`, in this process where the
/// platform can, and exits as it does.
fn run_again(arguments: &[String], older_handoff: Option<&str>) -> ! {
    let mut command = std::process::Command::new(
        std::env::current_exe()
            .unwrap_or_else(|_| std::env::args().next().unwrap_or_default().into()),
    );
    command.args(arguments);
    if let Some(marker) = older_handoff {
        command.env(DIRECT_OLDER_CONNECT, marker);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        eprintln!("Agent Relay could not run {}: {error}", arguments[0]);
        std::process::exit(1);
    }
    #[cfg(windows)]
    {
        match command.status() {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(error) => {
                eprintln!("Agent Relay could not run {}: {error}", arguments[0]);
                std::process::exit(1);
            }
        }
    }
}
