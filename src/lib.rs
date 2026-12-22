//! 100% pure-Rust translation of Touhou 07 (`東方妖々夢　～ Perfect Cherry Blossom.`,
//! v1.00b), based on the matching C++ decompilation `some100/th07`.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::panic)]

pub mod anm;
pub mod assets;
pub mod audio;
pub mod combat;
pub mod compat;
pub mod core;
pub mod effect;
pub mod game;
pub mod installer;
pub mod pbg4;
#[cfg(feature = "vulkan")]
pub mod platform;
pub mod player;
pub mod replay;
pub mod screens;
pub mod sound;
pub mod system;
pub mod ui;
pub mod version;
