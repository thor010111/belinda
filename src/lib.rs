//! Belinda, a scrolling window manager for macOS.
//!
//! Everything that decides where windows go is platform independent and lives in [`manager`]: it takes events and
//! returns effects. The `mac` module turns macOS notifications into those events and carries the effects out.

pub mod action;
pub mod anim;
pub mod config;
pub mod geometry;
pub mod ipc;
pub mod keys;
pub mod manager;
pub mod settings;
pub mod strip;
pub mod swipe;

#[cfg(target_os = "macos")]
pub mod mac;
