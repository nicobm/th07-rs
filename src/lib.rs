//! 100% pure-Rust translation of Touhou 07 (`東方妖々夢　～ Perfect Cherry Blossom.`,
//! v1.00b), based on the matching C++ decompilation `Cirno-Labs/th07`.
//!
//! Rewritten modules mirror Cirno-Labs' top-level `src/` source layout; the
//! legacy module paths remain as re-export shims until the cutover.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::panic)]

pub mod anm;
pub mod app;
pub mod archive;
pub mod ascii;
pub mod assets;
pub mod audio;
pub mod bomb;
pub mod bullet;
pub mod chain;
pub mod combat;
pub mod compat;
pub mod core;
pub mod debugprint;
pub mod effect;
pub mod enemy;
pub mod ending;
pub mod enemyscript;
pub mod file;
pub mod game;
pub mod gamemanager;
pub mod gdisurface;
pub mod gui;
pub mod installer;
pub mod item;
pub mod lzss;
pub mod mainmenu;
pub mod midi;
pub mod musicscreen;
pub mod pbg4;
#[cfg(feature = "vulkan")]
pub mod platform;
pub mod player;
pub mod replay;
pub mod resultscreen;
pub mod screens;
pub mod screeneffect;
pub mod sound;
pub mod spriteengine;
pub mod stage;
pub mod system;
pub mod timer;
pub mod ui;
pub mod unsorted;
pub mod version;
