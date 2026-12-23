//! The player's program.

#[cfg(windows)]
pub mod bridge;
pub mod engine;
#[cfg(windows)]
pub mod keys;
pub mod settings;
