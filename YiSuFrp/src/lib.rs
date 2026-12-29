//! Shared client protocol and FRP process management.
pub mod account;
mod datagram;
#[cfg(windows)]
pub mod dpapi;
#[cfg(windows)]
mod job;
pub mod lan;
mod subscription;
pub mod tunnel;
