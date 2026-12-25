//! Shared client protocol and FRP process management.
pub mod account;
#[cfg(windows)]
pub mod dpapi;
#[cfg(windows)]
mod job;
pub mod lan;
pub mod tunnel;
