//! Text rendering (`AsciiManager`) using the real `ascii.anm` (`data/ascii/ascii.png`)
//! 16x16 bitmap font from Touhou 07 (`sprites[(ch as u8) - 1]`, matching
//! `some100/th07/src/th07/AsciiManager.cpp`), with an automatic built-in 5x7
//! fallback when `ascii.anm` is not loaded (e.g., headless tests).

use crate::anm::{draw_solid_rect, global_anm};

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

/// Draws crisp text at `(x, y)` with scale `scale` and ARGB `color`.
/// Uses the real `ascii.anm` font glyphs when loaded (`sp = ch - 1`), falling
/// back to the built-in 5x7 bitmap font when assets are absent.
pub fn draw_text(text: &str, x: f32, y: f32, scale: f32, color: u32) {
    let adv = 6.2 * scale;
    let glyph_size = 7.6 * scale;
    let sp_scale = glyph_size / 16.0;
    let half_h = 3.5 * scale;

    if let Ok(anm) = global_anm().lock() {
        if anm.get_entry_sprite("ascii.anm", 0, 32).is_some() {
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
            return;
        }
    }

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

/// Maximum number of floating score popups (`AsciiManager.cpp::MAX_POPUP1 + MAX_POPUP2`).
pub const MAX_SCORE_POPUPS: usize = 515;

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
}

/// Fixed-size ring pool of floating score popups mirroring `AsciiManager::popups`.
pub struct PopupManager {
    popups: Vec<ScorePopup>,
    next_idx: usize,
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
            next_idx: 0,
        }
    }

    pub fn clear(&mut self) {
        for p in &mut self.popups {
            p.active = false;
            p.timer = 0;
        }
        self.next_idx = 0;
    }

    /// Mirrors `AsciiManager::CreatePopup1` (screen-space `(x, y)` inside playfield).
    pub fn spawn(&mut self, x: f32, y: f32, mut value: i32, color: u32) {
        if self.next_idx >= self.popups.len() {
            self.next_idx = 0;
        }
        let popup = &mut self.popups[self.next_idx];
        self.next_idx += 1;

        popup.active = true;
        popup.timer = 0;
        popup.x = x;
        popup.y = y;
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

    /// Advances every active popup upward by `0.5 px/frame` for 60 frames.
    pub fn update(&mut self) {
        for p in &mut self.popups {
            if !p.active {
                continue;
            }
            p.y -= 0.5;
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

    /// Draws all active popups using `ascii.anm` entry 0 digit sprites, with a
    /// clean `draw_text` fallback when headless.
    pub fn draw(&self) {
        let has_anm = global_anm()
            .lock()
            .ok()
            .is_some_and(|anm| anm.get_entry_sprite("ascii.anm", 0, 0).is_some());

        for p in &self.popups {
            if !p.active || p.digit_count == 0 {
                continue;
            }
            let fade = if p.timer > 45 {
                let rem = (60 - p.timer).max(0) as u32;
                (rem * 255 / 15).min(255)
            } else {
                255
            };
            let color = (fade << 24) | (p.color & 0x00ff_ffff);
            let total_w = p.digit_count as f32 * 8.0;
            let start_x = p.x - total_w * 0.5;

            if has_anm {
                if let Ok(anm) = global_anm().lock() {
                    let mut dx = start_x + 4.0;
                    for idx in (0..p.digit_count).rev() {
                        let digit = p.digits[idx];
                        let sp_id = ScorePopup::sprite_id_for_digit(digit, p.timer);
                        let _ = anm.draw_entry_sprite(
                            "ascii.anm",
                            0,
                            sp_id,
                            dx,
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
    use super::{PopupManager, ScorePopup};

    #[test]
    fn popup_lifecycle_and_digit_sprite_fade_frames() {
        let mut mgr = PopupManager::new();
        assert_eq!(mgr.active_count(), 0);

        mgr.spawn(200.0, 300.0, 1250, 0xffff_ee88);
        assert_eq!(mgr.active_count(), 1);
        assert_eq!(ScorePopup::sprite_id_for_digit(5, 0), 5);
        assert_eq!(ScorePopup::sprite_id_for_digit(5, 52), 16);
        assert_eq!(ScorePopup::sprite_id_for_digit(5, 56), 26);
        assert_eq!(ScorePopup::sprite_id_for_digit(10, 58), 10);

        for _ in 0..60 {
            mgr.update();
        }
        assert_eq!(mgr.active_count(), 1);
        mgr.update();
        assert_eq!(mgr.active_count(), 0);
    }

    #[test]
    fn popup_zero_and_negative_values_encode_single_glyph() {
        let mut mgr = PopupManager::new();
        mgr.spawn(100.0, 100.0, 0, 0xffff_ffff);
        mgr.spawn(120.0, 100.0, -1, 0xffff_ffff);
        assert_eq!(mgr.active_count(), 2);
        assert_eq!(mgr.popups[0].digit_count, 1);
        assert_eq!(mgr.popups[0].digits[0], 0);
        assert_eq!(mgr.popups[1].digit_count, 1);
        assert_eq!(mgr.popups[1].digits[0], 10);
    }
}
