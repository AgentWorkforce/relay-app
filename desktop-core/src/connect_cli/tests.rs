use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
};

#[path = "tests/compat.rs"]
mod compat;
#[path = "tests/recovery.rs"]
mod recovery;
#[path = "tests/routing.rs"]
mod routing;
#[path = "tests/transport.rs"]
mod transport;
