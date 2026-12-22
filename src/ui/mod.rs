//! Legacy module path shim; the HUD/dialogue VM lives in top-level
//! `src/gui.rs` matching `Cirno-Labs/th07/src/gui.cpp`.

pub use crate::gui::*;

pub mod ascii_manager;
pub mod pause_menu;
pub mod retry_menu;
pub mod text_helper;
