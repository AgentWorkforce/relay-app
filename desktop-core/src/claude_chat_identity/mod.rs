//! Native Claude Chat call provenance.
//!
//! A shared local MCP connection carries no thread identity. A fresh receipt
//! returned by that connection can instead be located in the provider's
//! authenticated native tool-result stream. The witness names the thread that
//! actually received that result; it is not permission to execute a tool.
//!
//! No action may run before a witness exists. The dispatch consumer enforces
//! the current account, workspace, generation, native registration, expiry,
//! cancellation and one-use dispatch state. It creates no identity, credential,
//! attestation or sender override; sending uses an existing native registration.

mod authority;
mod completion;
mod dispatch;
mod evidence;
mod peer;
pub(crate) mod provider;
mod registry;
mod stdio;
mod transport;

/// App-owned helper entry; native authority is verified in Core.
pub use stdio::main;

pub(crate) use dispatch::Manager;

pub(crate) use peer::arguments as helper_arguments;
