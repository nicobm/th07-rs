//! `ZunColor.hpp` — D3DCOLOR helpers and the game's palette constants.

pub const COLOR_RGB_MASK: u32 = 0x00ff_ffff;
pub const COLOR_ALPHA_MASK: u32 = 0xff00_0000;
pub const COLOR_ALPHA_SHIFT: u32 = 24;

#[must_use]
pub const fn color_rgb(color: u32) -> u32 {
    color & COLOR_RGB_MASK
}

#[must_use]
pub const fn color_alpha(color: u32) -> u32 {
    (color & COLOR_ALPHA_MASK) >> COLOR_ALPHA_SHIFT
}

#[must_use]
pub const fn color_set_alpha(color: u32, alpha: u32) -> u32 {
    (alpha << COLOR_ALPHA_SHIFT) | color_rgb(color)
}

#[must_use]
pub const fn color_combine_alpha(color: u32, alpha: u32) -> u32 {
    (alpha & COLOR_ALPHA_MASK) | color_rgb(color)
}

#[must_use]
pub const fn color_set_unmasked(color: u32, alpha: u32) -> u32 {
    (alpha << COLOR_ALPHA_SHIFT) | color
}

#[must_use]
pub const fn color_greyscale(shade: u32) -> u32 {
    COLOR_ALPHA_MASK | (shade << 16) | (shade << 8) | shade
}

pub const COLOR_BLACK: u32 = color_greyscale(0x00);
pub const COLOR_DARK_GREY: u32 = color_greyscale(0x50);
pub const COLOR_ASHEN_GREY: u32 = color_greyscale(0x60);
pub const COLOR_GREY: u32 = color_greyscale(0x80);
pub const COLOR_MEDIUM_GREY: u32 = color_greyscale(0xa0);
pub const COLOR_LIGHT_GREY: u32 = color_greyscale(0xc0);
pub const COLOR_WHITE: u32 = color_greyscale(0xff);

pub const COLOR_TRANSPARENT_WHITE: u32 = 0x80ff_ffff;
pub const COLOR_RED: u32 = 0xffff_0000;
pub const COLOR_BLUE: u32 = 0xff00_00ff;
pub const COLOR_YELLOW: u32 = 0xffff_ff00;
pub const COLOR_LIGHT_RED: u32 = 0xffff_8080;
pub const COLOR_PASTEL_RED: u32 = 0xffff_6060;
pub const COLOR_PASTEL_BLUE: u32 = 0xffc0_c0ff;
pub const COLOR_PASTEL_YELLOW: u32 = 0xffff_ffc0;
pub const COLOR_SUNSHINEYELLOW: u32 = 0xffff_ff40;
pub const COLOR_PINK: u32 = 0xffff_e0e0;
pub const COLOR_LIGHTCYAN: u32 = 0xffe0_ffff;
pub const COLOR_LAVENDER: u32 = 0xffe0_e0ff;
pub const COLOR_BABY_BLUE: u32 = 0xff80_c0ff;
pub const COLOR_LIGHTBLUE: u32 = 0xffd0_d0ff;
pub const COLOR_LIGHT_YELLOW: u32 = 0xffff_ff80;
pub const COLOR_PALEBLUE: u32 = 0xffc0_b0ff;
pub const COLOR_NEONBLUE: u32 = 0xff40_40ff;
pub const COLOR_DEEPBLUE: u32 = 0xff30_30ff;
pub const COLOR_GUI_1: u32 = 0xffe8_f0ff;
pub const COLOR_GUI_2: u32 = 0xffff_e8f0;
pub const COLOR_BARELY_BLUE: u32 = 0xfff0_f0ff;
pub const COLOR_BARELY_RED: u32 = 0xffff_f0f0;
pub const COLOR_DIRTY_PALE_RED: u32 = 0xffc0_a0a0;

pub const COLOR_NONE: u32 = 0x0000_0000;
pub const COLOR_TRANSPARENT: u32 = 0x0000_0000;
pub const COLOR_MENU_ACTIVE_BACKGROUND: u32 = 0x4000_0000;
pub const COLOR_START_MENU_ITEM_INACTIVE: u32 = 0x8030_0000;
pub const COLOR_MENU_ITEM_HIGHLIGHT: u32 = 0x8000_00ff;
pub const COLOR_MENU_ITEM_DEFAULT: u32 = 0x8020_2050;

pub const COLOR_END_TEXT_SHADOW: u32 = 0x00c0_d0d0;
pub const COLOR_MUSIC_ROOM_SONG_TITLE_TEXT: u32 = 0x00c0_e0ff;
pub const COLOR_MUSIC_ROOM_SONG_TITLE_SHADOW: u32 = 0x0030_2080;
pub const COLOR_MUSIC_ROOM_SONG_DESC_TEXT: u32 = 0x00ff_e0c0;
pub const COLOR_MUSIC_ROOM_SONG_DESC_SHADOW: u32 = 0x0030_0000;

// D3DCOLOR is 0xAARRGGBB but stored as BGRA bytes on x86.
pub const COLOR_BLUE_BYTE_IDX: usize = 0;
pub const COLOR_GREEN_BYTE_IDX: usize = 1;
pub const COLOR_RED_BYTE_IDX: usize = 2;
pub const COLOR_ALPHA_BYTE_IDX: usize = 3;

#[must_use]
pub const fn color_channel(color: u32, channel: usize) -> u8 {
    ((color >> (channel * 8)) & 0xff) as u8
}

#[must_use]
pub const fn blue(color: u32) -> u8 {
    color_channel(color, COLOR_BLUE_BYTE_IDX)
}
#[must_use]
pub const fn green(color: u32) -> u8 {
    color_channel(color, COLOR_GREEN_BYTE_IDX)
}
#[must_use]
pub const fn red(color: u32) -> u8 {
    color_channel(color, COLOR_RED_BYTE_IDX)
}
#[must_use]
pub const fn alpha(color: u32) -> u8 {
    color_channel(color, COLOR_ALPHA_BYTE_IDX)
}

/// `ZunColor::Multiply(u8 src, u8 factor)` (`ZunColor.hpp:8-15`):
/// `(src * factor) >> 7`, saturating at 255.
#[must_use]
pub const fn multiply_channel(src: u8, factor: u8) -> u8 {
    let tmp = ((src as u32) * (factor as u32)) >> 7;
    if tmp >= 256 { 255 } else { tmp as u8 }
}

/// Applies `ZunColor::Multiply` to all four channels of a `0xAARRGGBB` color.
#[must_use]
pub const fn multiply_color(src: u32, factor: u32) -> u32 {
    let b = multiply_channel((src & 0xff) as u8, (factor & 0xff) as u8) as u32;
    let g = multiply_channel(((src >> 8) & 0xff) as u8, ((factor >> 8) & 0xff) as u8) as u32;
    let r = multiply_channel(((src >> 16) & 0xff) as u8, ((factor >> 16) & 0xff) as u8) as u32;
    let a = multiply_channel(((src >> 24) & 0xff) as u8, ((factor >> 24) & 0xff) as u8) as u32;
    (a << 24) | (r << 16) | (g << 8) | b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zun_color_multiply_matches_cpp_shift_and_clamp() {
        assert_eq!(multiply_channel(255, 128), 255);
        assert_eq!(multiply_channel(100, 48), 37);
        assert_eq!(multiply_channel(255, 255), 255);
        assert_eq!(multiply_channel(200, 200), 255);
        assert_eq!(multiply_color(0xffff_ffff, 0x8080_8080), 0xffff_ffff);
        assert_eq!(multiply_color(0xff80_4020, 0x8040_2040), 0xff40_1010);
    }
}
