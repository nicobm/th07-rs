//! 100% pure-Rust translation of Touhou 07 (`東方妖々夢　～ Perfect Cherry Blossom.`,
//! v1.00b), based on the matching C++ decompilation `Cirno-Labs/th07`.
//!
//! Game modules mirror Cirno-Labs' top-level `src/` source layout. Rust-only
//! platform/support modules live in `app`, `assets`, `audio`, `compat`,
//! `core`, `installer`, `platform` and `version`.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::panic)]

pub mod app;
pub mod archive;
pub mod ascii;
pub mod assets;
pub mod audio;
pub mod bomb;
pub mod bullet;
pub mod chain;
pub mod compat;
pub mod core;
pub mod debugprint;
pub mod dsutil;
pub mod effect;
pub mod enemy;
pub mod ending;
pub mod enemyscript;
pub mod file;
pub mod gamemanager;
pub mod gdisurface;
pub mod gui;
pub mod installer;
pub mod item;
pub mod lzss;
pub mod mainmenu;
pub mod midi;
pub mod musicscreen;
#[cfg(feature = "platform")]
pub mod platform;
pub mod player;
pub mod replay;
pub mod resultscreen;
pub mod screeneffect;
pub mod sound;
pub mod spriteengine;
pub mod stage;
pub mod timer;
pub mod unsorted;
pub mod version;

#[cfg(all(
    feature = "platform",
    not(any(feature = "vulkan", feature = "gl"))
))]
compile_error!("the `platform` feature requires either `vulkan` or `gl`");
#[cfg(all(feature = "vulkan", feature = "gl"))]
compile_error!(
    "the `vulkan` and `gl` features are mutually exclusive; use \
     `--no-default-features --features gl` for the pure OpenGL/EGL build"
);
