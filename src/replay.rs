//! `Cirno-Labs/th07/src/replay.cpp` replay system (`T7RP` format + recording/playback).
//! Submodules split out the on-disk format and live controller.

pub mod controller;
pub mod file_format;

pub use controller::{ReplayController, ReplayMode};
pub use file_format::*;

/// `ReplayManager::replayEventFlags` bits (`ReplayManager.cpp` and event sites).
pub mod replay_event {
    pub const BOMB_USED: u16 = 0x0001;
    pub const PLAYER_HIT: u16 = 0x0002;
    pub const PLAYER_DEATH: u16 = 0x0004;
    pub const BORDER_ACTIVATED: u16 = 0x0008;
    pub const BORDER_BROKEN: u16 = 0x0010;
    pub const ENEMY_KILLED: u16 = 0x0020;
    pub const ITEM_COLLECTED: u16 = 0x0040;
    pub const PAUSED: u16 = 0x0100;
}
