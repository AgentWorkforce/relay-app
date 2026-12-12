//! Managed native Devin ACP transport and its authenticated Core handoff.
mod api;
mod bridge;
mod control;
mod helper;
mod preference;
mod proof;
mod requests;
mod runtime;
mod session;
mod settings;
mod setup;
mod transport;
mod turns;
mod wire;
pub(crate) use api::{route, which, Registry};
pub(crate) use preference::call;
pub(crate) use settings::refresh_account;
pub fn main(args: &[String]) -> i32 {
    helper::main(args)
}
