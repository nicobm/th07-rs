//! `Cirno-Labs/th07/src/ascii.cpp` / `ascii.h`: ASCII text rendering
//! (`AsciiText`) using the real `ascii.anm` (`data/ascii/ascii.png`) 16x16
//! bitmap font (`sprites[(ch as u8) - 1]`), with an automatic built-in 5x7
//! fallback when `ascii.anm` is not loaded (e.g., headless tests). Pause and
//! continue menu modules live below.

pub mod pause_menu;
pub mod continue_menu;

use crate::spriteengine::{draw_solid_rect, global_anm};

/// Minimal 5x7 bitmap glyph rows for printable ASCII `0x20..=0x7E`.
fn glyph_5x7(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        'D' => [0x1c, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1c],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0f],
        'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1b, 0x11],
        'X' => [0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        '0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
        '1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        '2' => [0x0e, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1f],
        '3' => [0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e],
        '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        '5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        '6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x0c],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '-' => [0x00, 0x00, 0x00, 0x1f, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1f, 0x04, 0x04, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '[' => [0x0e, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0e],
        ']' => [0x0e, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0e],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '~' => [0x00, 0x00, 0x0c, 0x13, 0x00, 0x00, 0x00],
        '*' => [0x00, 0x15, 0x0e, 0x1f, 0x0e, 0x15, 0x00],
        '>' => [0x10, 0x08, 0x04, 0x02, 0x04, 0x08, 0x10],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1f],
        '=' => [0x00, 0x00, 0x1f, 0x00, 0x1f, 0x00, 0x00],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        ' ' => [0x00; 7],
        _ => [0x00; 7],
    }
}

fn draw_text_anm_impl(
    anm: &crate::spriteengine::AnmManager,
    text: &str,
    x: f32,
    y: f32,
    scale: f32,
    color: u32,
) -> bool {
    if anm.get_entry_sprite("ascii.anm", 0, 32).is_none() {
        return false;
    }
    let adv = 6.2 * scale;
    let glyph_size = 7.6 * scale;
    let sp_scale = glyph_size / 16.0;
    let half_h = 3.5 * scale;
    let mut cx = x;
    for ch in text.chars() {
        if ch == ' ' {
            cx += adv;
            continue;
        }
        if ch.is_ascii() && ('!'..='~').contains(&ch) {
            let sp_id = (ch as i32) - 1;
            let _ = anm.draw_entry_sprite(
                "ascii.anm",
                0,
                sp_id,
                cx + adv * 0.5,
                y + half_h,
                sp_scale,
                sp_scale,
                0.0,
                color,
                false,
            );
        }
        cx += adv;
    }
    true
}

fn draw_text_bitmap(text: &str, x: f32, y: f32, scale: f32, color: u32) {
    let adv = 6.2 * scale;
    let mut cx = x;
    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (0x10 >> rx)) != 0 {
                    draw_solid_rect(
                        cx + rx as f32 * scale,
                        y + ry as f32 * scale,
                        scale,
                        scale,
                        color,
                        false,
                    );
                }
            }
        }
        cx += adv;
    }
}

/// Lock-free variant of [`draw_text`] for callers that already hold the
/// `global_anm()` mutex (avoids recursive `Mutex` deadlock).
pub fn draw_text_with_anm(
    anm: &crate::spriteengine::AnmManager,
    text: &str,
    x: f32,
    y: f32,
    scale: f32,
    color: u32,
) {
    if !draw_text_anm_impl(anm, text, x, y, scale, color) {
        draw_text_bitmap(text, x, y, scale, color);
    }
}

/// Lock-free shadow variant of [`draw_text_shadow`].
pub fn draw_text_shadow_with_anm(
    anm: &crate::spriteengine::AnmManager,
    text: &str,
    x: f32,
    y: f32,
    scale: f32,
    color: u32,
) {
    let alpha = color & 0xff00_0000;
    draw_text_with_anm(anm, text, x + scale * 0.7, y + scale * 0.7, scale, alpha);
    draw_text_with_anm(anm, text, x, y, scale, color);
}

/// Draws crisp text at `(x, y)` with scale `scale` and ARGB `color`.
/// Uses the real `ascii.anm` font glyphs when loaded (`sp = ch - 1`), falling
/// back to the built-in 5x7 bitmap font when assets are absent.
pub fn draw_text(text: &str, x: f32, y: f32, scale: f32, color: u32) {
    if let Ok(anm) = global_anm().lock() {
        draw_text_with_anm(&anm, text, x, y, scale, color);
    } else {
        draw_text_bitmap(text, x, y, scale, color);
    }
}

/// Draws text with a 1-pixel drop shadow rendered in a separate pass behind
/// all foreground glyphs so shadows never clip adjacent characters.
pub fn draw_text_shadow(text: &str, x: f32, y: f32, scale: f32, color: u32) {
    let alpha = color & 0xff00_0000;
    draw_text(text, x + scale * 0.7, y + scale * 0.7, scale, alpha);
    draw_text(text, x, y, scale, color);
}

/// Draws horizontally centered text around `center_x`.
pub fn draw_text_centered(text: &str, center_x: f32, y: f32, scale: f32, color: u32) {
    let w = text.chars().count() as f32 * 6.2 * scale;
    draw_text_shadow(text, center_x - w * 0.5, y, scale, color);
}

/// `MAX_POPUP1` from `AsciiManager.hpp` (`720`).
pub const MAX_POPUP1: usize = 720;
/// `MAX_POPUP2` from `AsciiManager.hpp` (`3`), used for point-bullet popups.
pub const MAX_POPUP2: usize = 3;
/// `AsciiManager::DrawStrings` (`AsciiManager.cpp:261-330`): draws an ASCII
/// string with the real `ascii.anm` 16x16 glyph sprites, anchored top-left at
/// `(x, y)`, advancing by `font_spacing * scale_x` per character.
#[allow(clippy::too_many_arguments)]
pub fn draw_ascii_string(
    anm: &crate::spriteengine::AnmManager,
    text: &str,
    x: f32,
    y: f32,
    scale_x: f32,
    scale_y: f32,
    font_spacing: f32,
    color: u32,
) {
    let mut px = x;
    let mut py = y;
    let char_width = font_spacing * scale_x;
    for byte in text.bytes() {
        if byte == b'\n' {
            py += 16.0 * scale_y;
            px = x;
        } else if byte == b' ' {
            px += char_width;
        } else if (33..127).contains(&byte) {
            let sp_id = i32::from(byte) - 1;
            let _ = anm.draw_entry_sprite(
                "ascii.anm",
                0,
                sp_id,
                px + 8.0 * scale_x,
                py + 8.0 * scale_y,
                scale_x,
                scale_y,
                0.0,
                color,
                false,
            );
            px += char_width;
        } else {
            px += char_width;
        }
    }
}

/// `AsciiText::strings[0x100]` queue capacity (`ascii.h`).
pub const ASCII_STRING_CAPACITY: usize = 0x100;
/// `struct AsciiString` (`ascii.h`): text queued by `AsciiText::AddString`.
#[derive(Clone, Debug, PartialEq)]
pub struct AsciiString {
    pub text: String,
    pub pos: [f32; 3],
    pub color: u32,
    pub scale_y: f32,
    pub scale_x: f32,
    /// Drawn with the second glyph set, in white.
    pub highlight: i32,
    /// Drawn inside the play area's viewport.
    pub in_arena: i32,
}

/// Safe state mirroring `AsciiText`'s queued-string portion (`ascii.h`).
#[derive(Clone, Debug, PartialEq)]
pub struct AsciiText {
    pub strings: Vec<AsciiString>,
    pub color: u32,
    pub scale_y: f32,
    pub scale_x: f32,
    pub in_arena: i32,
    pub highlight: i32,
    pub glyph_width: i32,
}

impl Default for AsciiText {
    fn default() -> Self {
        Self::new()
    }
}

impl AsciiText {
    /// `AsciiText::Initialize`: white, unit scale, glyph width 14.
    #[must_use]
    pub fn new() -> Self {
        Self {
            strings: Vec::new(),
            color: 0xffff_ffff,
            scale_y: 1.0,
            scale_x: 1.0,
            in_arena: 0,
            highlight: 0,
            glyph_width: 14,
        }
    }

    /// `AsciiText::AddString` (`ascii.cpp`): copies the current style into
    /// the next slot, up to `0x100` queued strings; highlight is only kept
    /// when `g_App.HasFlag0Or8()`.
    pub fn add_string(&mut self, pos: [f32; 3], text: &str, has_flag_0_or_8: bool) {
        if self.strings.len() >= ASCII_STRING_CAPACITY {
            return;
        }
        self.strings.push(AsciiString {
            text: text.to_owned(),
            pos,
            color: self.color,
            scale_y: self.scale_y,
            scale_x: self.scale_x,
            highlight: if has_flag_0_or_8 { self.highlight } else { 0 },
            in_arena: self.in_arena,
        });
    }

    /// `AsciiText::AddFormat` (`ascii.cpp`): formats and queues the string.
    pub fn add_format(&mut self, pos: [f32; 3], text: &str, has_flag_0_or_8: bool) {
        self.add_string(pos, text, has_flag_0_or_8);
    }

    pub fn set_color(&mut self, color: u32) {
        self.color = color;
    }

    pub fn set_highlight(&mut self, highlight: i32) {
        self.highlight = highlight;
    }
}

/// `AsciiPopup` (`ascii.h`) alias for the popup state.
pub type AsciiPopup = ScorePopup;

/// Maximum number of floating score popups (`AsciiManager.cpp::MAX_POPUP1 + MAX_POPUP2`).
pub const MAX_SCORE_POPUPS: usize = MAX_POPUP1 + MAX_POPUP2;

/// A single floating score popup (`AsciiManagerPopup` in `AsciiManager.hpp`).
#[derive(Clone, Debug)]
pub struct ScorePopup {
    pub x: f32,
    pub y: f32,
    /// Digits stored least-significant first (matching `AsciiManager::CreatePopup1`).
    pub digits: [u8; 8],
    pub digit_count: usize,
    pub color: u32,
    pub timer: i32,
    pub active: bool,
}

impl ScorePopup {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            digits: [0; 8],
            digit_count: 0,
            color: 0xffff_ffff,
            timer: 0,
            active: false,
        }
    }

    /// Sprite ID inside `ascii.anm` entry 0 matching `AsciiManager::DrawPopups`
    /// (animates through fade frames at `timer >= 52` and `timer >= 56`).
    #[must_use]
    pub fn sprite_id_for_digit(digit: u8, timer: i32) -> i32 {
        let base = digit as i32;
        if timer < 52 || digit == 10 {
            base
        } else if timer < 56 {
            base + 11
        } else {
            base + 21
        }
    }

    /// `AsciiManager::DrawPopups` distance-based alpha. Note that the game
    /// compares the screen-space popup position against the playfield-local
    /// player position (the original C++ does the same and adds
    /// `arcadeRegionTopLeftPos` to popups on creation).
    #[must_use]
    pub fn alpha_for_player(&self, player_local_x: f32, player_local_y: f32) -> u32 {
        let dx = player_local_x - self.x;
        let dy = player_local_y - self.y;
        let dist_sq = (dx * dx + dy * dy) as i32;
        if dist_sq > 4096 {
            208
        } else if dist_sq > 1024 {
            ((dist_sq - 1024) * 128 / 3072 + 80) as u32
        } else {
            80
        }
    }
}

/// Deferred `AsciiManager::CreatePopup1` / `CreatePopup2` call emitted by
/// gameplay code and consumed by `Supervisor`'s `PopupManager`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupRequest {
    /// `1` = `CreatePopup1` ring (720 slots), `2` = `CreatePopup2` ring (3 slots).
    pub ring: u8,
    /// Playfield-local `(x, y)` (the manager adds `arcadeRegionTopLeftPos`).
    pub x: f32,
    pub y: f32,
    pub value: i32,
    pub color: u32,
}

impl PopupRequest {
    #[must_use]
    pub const fn popup1(x: f32, y: f32, value: i32, color: u32) -> Self {
        Self {
            ring: 1,
            x,
            y,
            value,
            color,
        }
    }

    #[must_use]
    pub const fn popup2(x: f32, y: f32, value: i32, color: u32) -> Self {
        Self {
            ring: 2,
            x,
            y,
            value,
            color,
        }
    }
}

/// Fixed-size ring pools of floating score popups mirroring
/// `AsciiManager::popups` (`nextPopupIndex1` over 720 slots and
/// `nextPopupIndex2` over the trailing 3 slots).
pub struct PopupManager {
    popups: Vec<ScorePopup>,
    next_idx1: usize,
    next_idx2: usize,
}

impl Default for PopupManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PopupManager {
    #[must_use]
    pub fn new() -> Self {
        Self {
            popups: vec![ScorePopup::empty(); MAX_SCORE_POPUPS],
            next_idx1: 0,
            next_idx2: 0,
        }
    }

    pub fn clear(&mut self) {
        for p in &mut self.popups {
            p.active = false;
            p.timer = 0;
        }
        self.next_idx1 = 0;
        self.next_idx2 = 0;
    }

    fn write_popup(&mut self, slot: usize, x: f32, y: f32, mut value: i32, color: u32) {
        let popup = &mut self.popups[slot];
        popup.active = true;
        popup.timer = 0;
        popup.x = x + crate::gui::PLAYFIELD_X;
        popup.y = y + crate::gui::PLAYFIELD_Y;
        popup.color = color;
        let mut count = 0usize;
        if value >= 0 {
            while value != 0 && count < popup.digits.len() {
                popup.digits[count] = (value % 10) as u8;
                value /= 10;
                count += 1;
            }
        } else {
            popup.digits[0] = 10;
            count = 1;
        }
        if count == 0 {
            popup.digits[0] = 0;
            count = 1;
        }
        popup.digit_count = count;
    }

    /// Mirrors `AsciiManager::CreatePopup1` (`AsciiManager.cpp:366-403`).
    pub fn create_popup1(&mut self, x: f32, y: f32, value: i32, color: u32) {
        if self.next_idx1 >= MAX_POPUP1 {
            self.next_idx1 = 0;
        }
        let slot = self.next_idx1;
        self.next_idx1 += 1;
        self.write_popup(slot, x, y, value, color);
    }

    /// Mirrors `AsciiManager::CreatePopup2` (`AsciiManager.cpp:405-442`).
    pub fn create_popup2(&mut self, x: f32, y: f32, value: i32, color: u32) {
        if self.next_idx2 >= MAX_POPUP2 {
            self.next_idx2 = 0;
        }
        let slot = MAX_POPUP1 + self.next_idx2;
        self.next_idx2 += 1;
        self.write_popup(slot, x, y, value, color);
    }

    /// Applies a deferred gameplay popup request emitted by `CombatWorld`.
    pub fn apply_request(&mut self, request: PopupRequest) {
        if request.ring == 2 {
            self.create_popup2(request.x, request.y, request.value, request.color);
        } else {
            self.create_popup1(request.x, request.y, request.value, request.color);
        }
    }

    /// Mirrors `AsciiManager::OnUpdate` (`AsciiManager.cpp:40-74`): active
    /// popups drift upward by `0.5 * effectiveFramerateMultiplier` and expire
    /// once `timer > 60`. Callers skip this while paused/in retry menu.
    pub fn update(&mut self, framerate_multiplier: f32) {
        for p in &mut self.popups {
            if !p.active {
                continue;
            }
            p.y -= 0.5 * framerate_multiplier;
            p.timer += 1;
            if p.timer > 60 {
                p.active = false;
            }
        }
    }

    #[must_use]
    pub fn active_count(&self) -> usize {
        self.popups.iter().filter(|p| p.active).count()
    }

    /// Draws all active popups using `ascii.anm` entry 0 digit sprites and the
    /// exact `AsciiManager::DrawPopups` positioning/alpha rules, with a
    /// `draw_text` fallback when headless.
    pub fn draw(&self, player_local_x: f32, player_local_y: f32) {
        let has_anm = global_anm()
            .lock()
            .ok()
            .is_some_and(|anm| anm.get_entry_sprite("ascii.anm", 0, 0).is_some());

        for p in &self.popups {
            if !p.active || p.digit_count == 0 {
                continue;
            }
            let alpha = p.alpha_for_player(player_local_x, player_local_y);
            let color = (alpha << 24) | (p.color & 0x00ff_ffff);
            let start_x = p.x - (p.digit_count as f32 * 4.0);

            if has_anm {
                if let Ok(anm) = global_anm().lock() {
                    let mut dx = start_x;
                    for idx in (0..p.digit_count).rev() {
                        let digit = p.digits[idx];
                        let sp_id = ScorePopup::sprite_id_for_digit(digit, p.timer);
                        let _ = anm.draw_entry_sprite(
                            "ascii.anm",
                            0,
                            sp_id,
                            dx + 4.0,
                            p.y,
                            1.0,
                            1.0,
                            0.0,
                            color,
                            false,
                        );
                        dx += 8.0;
                    }
                }
            } else {
                let mut buf = String::with_capacity(p.digit_count);
                for idx in (0..p.digit_count).rev() {
                    let d = p.digits[idx];
                    if d == 10 {
                        buf.push('+');
                    } else {
                        buf.push((b'0' + d) as char);
                    }
                }
                draw_text(&buf, start_x, p.y - 4.0, 0.9, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AsciiText, PopupManager, ScorePopup, ASCII_STRING_CAPACITY, MAX_POPUP1, MAX_POPUP2,
        MAX_SCORE_POPUPS,
    };

    #[test]
    fn popup_lifecycle_and_digit_sprite_fade_frames() {
        let mut mgr = PopupManager::new();
        assert_eq!(mgr.active_count(), 0);
        assert_eq!(MAX_SCORE_POPUPS, MAX_POPUP1 + MAX_POPUP2);

        mgr.create_popup1(200.0, 300.0, 1250, 0xffff_ee88);
        assert_eq!(mgr.active_count(), 1);
        // `CreatePopup1` offsets by `arcadeRegionTopLeftPos` (32, 16).
        assert_eq!(mgr.popups[0].x, 232.0);
        assert_eq!(mgr.popups[0].y, 316.0);
        assert_eq!(ScorePopup::sprite_id_for_digit(5, 0), 5);
        assert_eq!(ScorePopup::sprite_id_for_digit(5, 52), 16);
        assert_eq!(ScorePopup::sprite_id_for_digit(5, 56), 26);
        assert_eq!(ScorePopup::sprite_id_for_digit(10, 58), 10);

        for _ in 0..60 {
            mgr.update(1.0);
        }
        assert_eq!(mgr.active_count(), 1);
        assert_eq!(mgr.popups[0].timer, 60);
        mgr.update(1.0);
        assert_eq!(mgr.active_count(), 0);
    }

    #[test]
    fn popup_zero_and_negative_values_encode_single_glyph() {
        let mut mgr = PopupManager::new();
        mgr.create_popup1(100.0, 100.0, 0, 0xffff_ffff);
        mgr.create_popup1(120.0, 100.0, -1, 0xffff_ffff);
        assert_eq!(mgr.active_count(), 2);
        assert_eq!(mgr.popups[0].digit_count, 1);
        assert_eq!(mgr.popups[0].digits[0], 0);
        assert_eq!(mgr.popups[1].digit_count, 1);
        assert_eq!(mgr.popups[1].digits[0], 10);
    }

    #[test]
    fn popup_rings_wrap_independently_and_update_scales_by_framerate() {
        let mut mgr = PopupManager::new();
        for i in 0..(MAX_POPUP1 + 5) {
            mgr.create_popup1(i as f32, 0.0, i as i32, 0xffff_ffff);
        }
        // Ring 1 wraps back to slot 0 after 720 entries.
        assert_eq!(mgr.popups[0].digit_count, (MAX_POPUP1 + 4).to_string().len());
        assert_eq!(mgr.next_idx1, 5);
        for i in 0..(MAX_POPUP2 + 2) {
            mgr.create_popup2(0.0, 0.0, 100 + i as i32, 0xffff_ffff);
        }
        assert_eq!(mgr.next_idx2, 2);
        assert_eq!(mgr.popups[MAX_POPUP1].digits[0], 3); // 103
        // `effectiveFramerateMultiplier` scales the upward drift.
        let before_y = mgr.popups[MAX_POPUP1].y;
        mgr.update(0.5);
        assert!((mgr.popups[MAX_POPUP1].y - (before_y - 0.25)).abs() < 1e-6);
    }

    #[test]
    fn popup_alpha_matches_distance_formula() {
        let mut p = ScorePopup::empty();
        p.x = 0.0;
        p.y = 0.0;
        assert_eq!(p.alpha_for_player(0.0, 0.0), 80);
        assert_eq!(p.alpha_for_player(32.0, 0.0), 80); // 1024 -> 80
        assert_eq!(p.alpha_for_player(0.0, 40.0), 104); // (1600-1024)*128/3072+80
        assert_eq!(p.alpha_for_player(64.0 + 1.0, 0.0), 208); // > 4096
    }

    #[test]
    fn ascii_text_add_string_copies_style_and_caps_queue() {
        let mut text = AsciiText::new();
        assert_eq!(text.glyph_width, 14);
        text.set_color(0xff11_2233);
        text.scale_x = 2.0;
        text.scale_y = 0.5;
        text.in_arena = 1;
        text.set_highlight(1);
        text.add_string([10.0, 20.0, 0.0], "hello", false);
        assert_eq!(text.strings.len(), 1);
        assert_eq!(text.strings[0].text, "hello");
        assert_eq!(text.strings[0].color, 0xff11_2233);
        assert_eq!(text.strings[0].scale_x, 2.0);
        assert_eq!(text.strings[0].scale_y, 0.5);
        assert_eq!(text.strings[0].in_arena, 1);
        assert_eq!(text.strings[0].highlight, 0, "HasFlag0Or8 false clears highlight");
        text.add_string([0.0; 3], "hi", true);
        assert_eq!(text.strings[1].highlight, 1);
        for i in 0..ASCII_STRING_CAPACITY {
            text.add_format([i as f32, 0.0, 0.0], "x", true);
        }
        assert_eq!(text.strings.len(), ASCII_STRING_CAPACITY);
    }
}
