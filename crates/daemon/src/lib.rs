//! halo-iro background daemon: owns the hardware handles, the 60 FPS
//! `CanvasRenderer` loop, and the Windows Named Pipe IPC server.
//!
//! Exposed as a library so integration tests can drive the real server loop
//! (`server::run_with`) on a throwaway pipe instance.
pub mod ambient;
pub mod commands;
mod engine;
pub mod idle;
pub mod openrgb_sdk;
pub mod power;
#[cfg(windows)]
mod room;
pub mod scheduler;
pub mod server;
