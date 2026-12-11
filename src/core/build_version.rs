//! `BuildVersion.hpp` — this translation targets the 1.02h release.

pub const BUILD_VERSION: u32 = BUILD_VERSION_102H;
pub const GAME_VERSION: u32 = 0x0102;

pub const BUILD_VERSION_008P: u32 = 0x00081;
pub const BUILD_VERSION_013: u32 = 0x00130;
pub const BUILD_VERSION_013A: u32 = 0x00131;
pub const BUILD_VERSION_100: u32 = 0x01000;
pub const BUILD_VERSION_101: u32 = 0x01010;
pub const BUILD_VERSION_102: u32 = 0x01020;
pub const BUILD_VERSION_102B: u32 = 0x01022;
pub const BUILD_VERSION_102C: u32 = 0x01023;
pub const BUILD_VERSION_102D: u32 = 0x01024;
pub const BUILD_VERSION_102F: u32 = 0x01026;
pub const BUILD_VERSION_102G: u32 = 0x01027;
pub const BUILD_VERSION_102H: u32 = 0x01028;

pub const BUILD_ORDER_008P: i32 = 0;
pub const BUILD_ORDER_100: i32 = 1;
pub const BUILD_ORDER_101: i32 = 2;
pub const BUILD_ORDER_102: i32 = 3;
pub const BUILD_ORDER_102B: i32 = 4;
pub const BUILD_ORDER_102C: i32 = 5;
pub const BUILD_ORDER_013: i32 = 6;
pub const BUILD_ORDER_102D: i32 = 7;
pub const BUILD_ORDER_102F: i32 = 8;
pub const BUILD_ORDER_013A: i32 = 9;
pub const BUILD_ORDER_102G: i32 = 10;
pub const BUILD_ORDER_102H: i32 = 11;

pub const BUILD_ORDER: i32 = BUILD_ORDER_102H;

#[must_use]
pub const fn built_before(version_order: i32) -> bool {
    BUILD_ORDER < version_order
}

#[must_use]
pub const fn built_since(version_order: i32) -> bool {
    BUILD_ORDER >= version_order
}
