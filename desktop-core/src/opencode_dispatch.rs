//! `opencode-mcp`: OpenCode 1.x's per-chat attested hosted MCP transport.
//!
//! Cloud acts as an OpenCode chat when a call made with the OpenCode
//! provider grant carries the chat's id in `params._meta` under
//! [`META`]. OpenCode 2.x puts it there itself; OpenCode 1.x sends no
//! metadata, so its calls could not act as any chat. For 1.x:
//! - `opencode.jsonc` runs this build's probe as `opencode-mcp`, an
//!   app-owned stdio helper that hands each request to Core ([`ROUTE`]).
//!   The provider grant stays in Core and is never written to the file;
//! - Agent Relay's own OpenCode plugin (`opencode-agent-relay-mcp.js`,
//!   written by `mcp_settings::providers::opencode_plugin`) beside the entry
//!   runs on OpenCode's `tool.execute.before` for each call of this
//!   server's tools. It starts the probe as `opencode-mcp-ticket` with
//!   OpenCode's session id for the call in `AGENT_RELAY_OPENCODE_SESSION`,
//!   the same tag Agent Relay's relay plugin sets for a shell. Core
//!   ([`TICKET_ROUTE`]) believes that tag only when the relay's own caller
//!   attribution names exactly that session for the probe (the OpenCode
//!   process above it proven to hold it, or the managed server serving it
//!   alone), and returns a single-use ticket bound to that OpenCode process,
//!   the tool and its exact arguments. The plugin puts the ticket in the
//!   call's arguments;
//! - Core takes the ticket out of the helper's `tools/call`, checks the
//!   helper runs under that same OpenCode process with the same tool and
//!   arguments, and only then sets [`META`] to the session before it
//!   forwards the call. Any [`META`] the helper sent is dropped first.
//!
//! A call without a valid ticket goes out without [`META`], so Cloud refuses
//! any tool that acts as a chat, as it did before. A ticket that does not
//! match is refused. No chat can name another: the session comes from
//! OpenCode's execution context through the relay's caller check, never
//! from the model, and a ticket is random, single-use and bound to one
//! OpenCode process. Windows keeps OpenCode's remote entry: the relay's
//! OpenCode caller attribution is unavailable there.
mod route;
mod stdio;
mod tickets;

pub(crate) use route::{route, ticket};
pub use tickets::Tickets;

use crate::mcp_settings::Binding;
use agent_relay_node::relay::outbound::Request;
use std::path::Path;

/// The helper's subcommand, which OpenCode's MCP entry runs.
pub const SUBCOMMAND: &str = "opencode-mcp";
/// The subcommand Agent Relay's OpenCode plugin runs for a call's ticket.
pub const TICKET_SUBCOMMAND: &str = "opencode-mcp-ticket";
/// The query parameter that marks OpenCode's session-socket requests. They
/// ride on Copilot's paths, as Cursor's and Antigravity's do.
const QUERY: &str = "opencode";
/// Where the ticket command asks for a call's ticket.
pub(crate) const TICKET_ROUTE: &str = "/copilot/hook?opencode=ticket";
/// Where the helper hands Core a request.
pub(crate) const ROUTE: &str = "/copilot/mcp?opencode=mcp";
/// The reserved MCP metadata key Cloud reads an OpenCode chat from.
pub(crate) const META: &str = "ai.opencode/sessionID";
/// The environment variable that names the call's OpenCode session to the
/// ticket command, as the relay plugin names a shell's.
pub(crate) const SESSION_VAR: &str = "AGENT_RELAY_OPENCODE_SESSION";

/// One of OpenCode's session-socket routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Ticket,
    Mcp,
}

/// Which of OpenCode's routes `request` asks, if any.
pub(crate) fn which(request: &Request) -> Option<Route> {
    if request.method != "POST" {
        return None;
    }
    let marker = request
        .query
        .iter()
        .find(|(name, _)| name == QUERY)
        .map(|(_, value)| value.as_str())?;
    match (request.path.as_str(), marker) {
        ("/copilot/hook", "ticket") => Some(Route::Ticket),
        ("/copilot/mcp", "mcp") => Some(Route::Mcp),
        _ => None,
    }
}

/// Runs only when OpenCode launches this app-owned MCP helper.
pub fn main(args: &[String]) -> i32 {
    stdio::run(args)
}

/// Runs only when Agent Relay's OpenCode plugin asks for a call's ticket.
pub fn ticket_main(args: &[String]) -> i32 {
    stdio::ticket(args)
}

/// The command's arguments after the executable, as the MCP entry and the
/// plugin name them and Core expects to find them on the calling process:
/// `subcommand`, the binding, a site profile build's session socket, and
/// `--dev` for the development build.
pub(crate) fn arguments_for(
    subcommand: &str,
    binding: &Binding,
    development: bool,
    socket: Option<&Path>,
) -> Vec<String> {
    let mut args = vec![
        subcommand.into(),
        "--site".into(),
        binding.site_url.clone(),
        "--workspace".into(),
        binding.workspace_id.clone(),
        "--account".into(),
        binding.account_id.clone(),
    ];
    if let Some(socket) = socket {
        args.push("--socket".into());
        args.push(socket.to_string_lossy().into_owned());
    }
    if development {
        args.push("--dev".into());
    }
    args
}

/// The helper's arguments.
pub(crate) fn arguments(
    binding: &Binding,
    development: bool,
    socket: Option<&Path>,
) -> Vec<String> {
    arguments_for(SUBCOMMAND, binding, development, socket)
}

/// The ticket command's arguments: the helper's, with its own subcommand.
pub(crate) fn ticket_arguments(helper: &[String]) -> Vec<String> {
    let mut args = helper.to_vec();
    if let Some(first) = args.first_mut() {
        *first = TICKET_SUBCOMMAND.into();
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, path: &str, query: &[(&str, &str)]) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            query: query
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn only_opencodes_marked_posts_are_its_routes() {
        let q = |v| [("opencode", v)];
        assert_eq!(
            which(&request("POST", "/copilot/hook", &q("ticket"))),
            Some(Route::Ticket)
        );
        assert_eq!(
            which(&request("POST", "/copilot/mcp", &q("mcp"))),
            Some(Route::Mcp)
        );
        assert_eq!(which(&request("GET", "/copilot/mcp", &q("mcp"))), None);
        assert_eq!(which(&request("POST", "/copilot/mcp", &q("ticket"))), None);
        assert_eq!(
            which(&request("POST", "/copilot/mcp", &[("cursor", "mcp")])),
            None
        );
        assert_eq!(which(&request("POST", "/copilot/mcp", &[])), None);
    }

    #[test]
    fn the_ticket_command_shares_the_helpers_binding() {
        let binding = Binding {
            site_url: "https://agentrelay.example".into(),
            workspace_id: "w".into(),
            account_id: "a".into(),
        };
        let helper = arguments(&binding, true, Some(Path::new("/tmp/r.sock")));
        assert_eq!(helper[0], SUBCOMMAND);
        assert_eq!(
            &helper[helper.len() - 3..],
            ["--socket", "/tmp/r.sock", "--dev"]
        );
        let ticket = ticket_arguments(&helper);
        assert_eq!(ticket[0], TICKET_SUBCOMMAND);
        assert_eq!(ticket[1..], helper[1..]);
    }
}
