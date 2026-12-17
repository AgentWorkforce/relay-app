//! Control-backed Connect for a signed-in, self-hosted Desktop installation.
//! Room bearers and join recovery keys stay in a private per-session file.

use crate::connect_http;

use agent_relay_node::{
    platform,
    relay::{cli, cloud_http, paths},
};
use clap::{Parser, Subcommand};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    name = "agent-relay-probe connect",
    about = "Create and use an isolated Relay Connect room"
)]
struct Options {
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true)]
    socket: Option<PathBuf>,
    /// Local session name for use outside an agent session.
    #[arg(long, global = true)]
    session: Option<String>,
    /// Select an exact room when this session has more than one.
    #[arg(long, global = true)]
    room: Option<String>,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Create {
        #[arg(long)]
        task: String,
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u32).range(1..=10080))]
        expires_in_minutes: u32,
        #[arg(long, default_value = "host")]
        name: String,
    },
    /// Join an HTTPS Connect link without signing in. Use - to read it from stdin.
    Join {
        link: String,
        #[arg(long, default_value = "guest")]
        name: String,
    },
    Send {
        #[arg(long)]
        to: Option<String>,
        /// Recovery key for an older room; Control rooms do not accept it.
        #[arg(long)]
        idempotency_key: Option<String>,
    },
    Status,
    Leave,
    /// Discard only a pending local create or join after an uncertain answer.
    Discard {
        /// Confirm that an unobserved room may remain on the server.
        #[arg(long)]
        force: bool,
    },
    End {
        #[arg(long)]
        force: bool,
    },
    /// Claim your saved guest chat after signing in to the room site.
    Claim {
        /// Original room link, required after leave or end.
        link: Option<String>,
    },
    /// Stop saving this room's chat and erase its saved copy.
    OptOut {
        /// Original room link, required after leave or end.
        link: Option<String>,
    },
    Extend {
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=10080))]
        minutes: u32,
    },
    Wait {
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=3600))]
        timeout: u64,
    },
}

#[derive(Serialize, Deserialize)]
struct State {
    site: String,
    room: String,
    link: String,
    role: String,
    token: Option<String>,
    join_key: Option<String>,
    #[serde(default)]
    create_key: Option<String>,
    #[serde(default)]
    create_body: Option<Value>,
    #[serde(default)]
    claim_secret: Option<String>, // Migration from early private state files.
    expires_at: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct ClaimState {
    site: String,
    room: String,
    #[serde(default)]
    link: Option<String>,
    secret: String,
    expires_at: Option<String>,
}

#[derive(Debug)]
struct Failure {
    code: &'static str,
    message: String,
    exit: i32,
    retry_after: Option<u64>,
    seat_fingerprint: Option<[u8; 32]>,
}
fn failure(code: &'static str, message: &'static str, exit: i32) -> Failure {
    Failure {
        code,
        message: message.into(),
        exit,
        retry_after: None,
        seat_fingerprint: None,
    }
}
fn unavailable() -> Failure {
    failure(
        "connect_unavailable",
        "Relay Connect is unavailable. Retry later.",
        7,
    )
}
fn send_failure(error: Failure) -> Failure {
    if error.code == "connect_unavailable" {
        return failure(
            "send_uncertain",
            "The send outcome is uncertain. Do not repeat this text automatically; check the room or ask the recipient before trying again.",
            7,
        );
    }
    error
}
fn extend_failure(error: Failure) -> Failure {
    if error.code == "connect_unavailable" {
        return failure(
            "extend_uncertain",
            "The extension outcome is uncertain. Check the room expiry before extending again.",
            7,
        );
    }
    error
}
fn create_uncertain() -> Failure {
    failure(
        "create_uncertain",
        "The create result is uncertain. Repeat the exact connect create command to recover the room.",
        7,
    )
}
fn sign_in() -> Failure {
    failure(
        "sign_in_required",
        "Sign in with: agent-relay-probe setup --json --wait",
        3,
    )
}
fn invalid() -> Failure {
    failure(
        "invalid_request",
        "Check the room link, agent name, task, and command options.",
        2,
    )
}
fn gone() -> Failure {
    failure("connect_gone", "The Connect room ended or expired.", 6)
}
fn rate_limited() -> Failure {
    failure(
        "rate_limited",
        "Connect is temporarily rate limited. Retry later.",
        7,
    )
}
fn session_required() -> Failure {
    failure(
        "session_required",
        "Use --session <name> outside a known agent session.",
        2,
    )
}

fn unknown_room() -> Failure {
    failure(
        "unknown_room",
        "That room ID does not match a saved open Connect room. Nothing was sent.",
        5,
    )
}

const CONTROL_PROTOCOL: &str = "control-room-v1";

mod commands;
mod links;
mod older;
mod output;
mod routing;
mod selection;
mod state;
#[cfg(test)]
#[path = "connect_cli/tests.rs"]
mod tests;
mod transport;

use commands::*;
use links::*;
use older::*;
use routing::*;
use selection::*;
use state::*;
use transport::*;

pub use links::{
    expand_link_stdin, legacy_arguments, prepare_older_handoff, route_after_expansion,
    verify_older_handoff, ProbeConnectRoute,
};
pub use output::run;
pub use routing::handles;
