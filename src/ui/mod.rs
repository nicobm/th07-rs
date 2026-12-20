//! Touhou 07 HUD, dialogue (`MSG`), and bitmap text (`AsciiManager`).

pub mod ascii_manager;
pub mod dialogue;
pub mod msg_parser;

use crate::anm::{draw_solid_rect, global_anm};
use crate::game::{Difficulty, GameState, CHERRY_PLUS_MAX};
use ascii_manager::{draw_text_centered, draw_text_shadow};

pub const PLAYFIELD_X: f32 = 32.0;
pub const PLAYFIELD_Y: f32 = 16.0;
pub const PLAYFIELD_W: f32 = 384.0;
pub const PLAYFIELD_H: f32 = 448.0;

/// Official `g_SpellcardTimeColors[4]` table (`Gui.cpp:22`).
pub const SPELLCARD_TIME_COLORS: [u32; 4] = [
    0xffa0_d0ff,
    0xffa0_80ff,
    0xffe0_80c0,
    0xffff_4040,
];

/// Returns the ARGB timer color for the remaining spellcard seconds (`Gui.cpp:22`).
#[must_use]
pub const fn spellcard_timer_color(secs: i32) -> u32 {
    if secs < 5 {
        SPELLCARD_TIME_COLORS[3]
    } else if secs < 10 {
        SPELLCARD_TIME_COLORS[2]
    } else if secs < 20 {
        SPELLCARD_TIME_COLORS[1]
    } else {
        SPELLCARD_TIME_COLORS[0]
    }
}

/// Maps a boss name to its exact sprite index inside `front.anm` entry 1
/// (`data/front/ename.png`), matching `some100/th07/src/th07/Gui.hpp`.
#[must_use]
pub fn boss_name_sprite_id(name: &str) -> Option<i32> {
    match name {
        "Cirno" => Some(0),
        "Letty Whiterock" => Some(1),
        "Chen" => Some(3),
        "Alice Margatroid" => Some(5),
        "Lily White" => Some(6),
        "Prismriver Sisters" => Some(7),
        "Youmu Konpaku" => Some(9),
        "Yuyuko Saigyouji" => Some(11),
        "Ran Yakumo" => Some(13),
        "Yukari Yakumo" => Some(15),
        _ => None,
    }
}

/// Draws the Touhou 07 arcade frame, sidebar HUD, Cherry/Border gauge,
/// boss HP bar, spellcard timer, and bottom boss position marker.
pub fn draw_hud(
    state: &GameState,
    boss_name: Option<&str>,
    boss_hp_ratio: Option<f32>,
    boss_x: Option<f32>,
    spellcard_name: Option<&str>,
    spellcard_secs: Option<i32>,
    fps: f32,
) {
    // Frame borders around the 384x448 playfield (official `front.anm` background
    // texture tinted dark violet with clean solid fallback)
    let frame_col = 0xff16_0c24;
    draw_solid_rect(0.0, 0.0, 640.0, PLAYFIELD_Y, frame_col, false);
    draw_solid_rect(
        0.0,
        PLAYFIELD_Y + PLAYFIELD_H,
        640.0,
        480.0 - (PLAYFIELD_Y + PLAYFIELD_H),
        frame_col,
        false,
    );
    draw_solid_rect(0.0, 0.0, PLAYFIELD_X, 480.0, frame_col, false);
    draw_solid_rect(
        PLAYFIELD_X + PLAYFIELD_W,
        0.0,
        640.0 - (PLAYFIELD_X + PLAYFIELD_W),
        480.0,
        frame_col,
        false,
    );
    if let Ok(anm) = global_anm().lock() {
        let _ = anm.draw_entry_sprite("front.anm", 0, 0, 528.0, 240.0, 1.75, 1.88, 0.0, 0x55aa_88cc, false);
    }

    // Subtle cherry-blossom accent line around playfield
    let border_col = if state.border_timer > 0 {
        0xffff_88cc
    } else {
        0xff6b_3f7c
    };
    draw_solid_rect(PLAYFIELD_X - 1.0, PLAYFIELD_Y - 1.0, PLAYFIELD_W + 2.0, 1.0, border_col, false);
    draw_solid_rect(PLAYFIELD_X - 1.0, PLAYFIELD_Y + PLAYFIELD_H, PLAYFIELD_W + 2.0, 1.0, border_col, false);
    draw_solid_rect(PLAYFIELD_X - 1.0, PLAYFIELD_Y, 1.0, PLAYFIELD_H, border_col, false);
    draw_solid_rect(PLAYFIELD_X + PLAYFIELD_W, PLAYFIELD_Y, 1.0, PLAYFIELD_H, border_col, false);

    // Right sidebar (x = 432..628)
    let sx = 432.0;

    // Difficulty badge
    let (diff_label, diff_col) = match state.difficulty {
        Difficulty::Easy => ("EASY", 0xff66_ff88),
        Difficulty::Normal => ("NORMAL", 0xff66_ccff),
        Difficulty::Hard => ("HARD", 0xffff_aa44),
        Difficulty::Lunatic => ("LUNATIC", 0xffff_55aa),
        Difficulty::Extra => ("EXTRA", 0xffcc_77ff),
        Difficulty::Phantasm => ("PHANTASM", 0xffff_66dd),
    };
    draw_text_centered(diff_label, 528.0, 22.0, 2.0, diff_col);

    // Scores
    draw_text_shadow("HiScore", sx, 54.0, 1.5, 0xffdd_bbff);
    draw_text_shadow(&format!("{:09}", state.hi_score), sx + 74.0, 54.0, 1.5, 0xffff_ffff);

    draw_text_shadow("Score", sx, 76.0, 1.5, 0xffdd_bbff);
    draw_text_shadow(&format!("{:09}", state.score), sx + 74.0, 76.0, 1.5, 0xffff_ffff);

    // Lives & Bombs (Player / Spell) using real `front.anm` star icons (sp 10 & 11)
    draw_text_shadow("Player", sx, 110.0, 1.5, 0xffff_aacc);
    for i in 0..state.lives.min(8) {
        let ix = sx + 78.0 + i as f32 * 16.0;
        let drew = global_anm().lock().ok().is_some_and(|anm| {
            anm.draw_entry_sprite("front.anm", 0, 10, ix, 115.0, 1.0, 1.0, 0.0, 0xffff_ffff, false)
        });
        if !drew {
            draw_solid_rect(ix - 5.0, 110.0, 10.0, 10.0, 0xffff_55aa, false);
        }
    }

    draw_text_shadow("Spell", sx, 134.0, 1.5, 0xffaa_ffaa);
    for i in 0..state.bombs.min(8) {
        let ix = sx + 78.0 + i as f32 * 16.0;
        let drew = global_anm().lock().ok().is_some_and(|anm| {
            anm.draw_entry_sprite("front.anm", 0, 11, ix, 139.0, 1.0, 1.0, 0.0, 0xffff_ffff, false)
        });
        if !drew {
            draw_solid_rect(ix - 5.0, 134.0, 10.0, 10.0, 0xff55_ff88, false);
        }
    }

    // Power / Graze / Point
    let power_str = if state.power >= 128 {
        "MAX".to_owned()
    } else {
        format!("{}", state.power)
    };
    draw_text_shadow("Power", sx, 168.0, 1.5, 0xffff_8866);
    draw_text_shadow(&power_str, sx + 74.0, 168.0, 1.5, 0xffff_ffff);

    draw_text_shadow("Graze", sx, 190.0, 1.5, 0xffcc_ccff);
    draw_text_shadow(&format!("{}", state.graze), sx + 74.0, 190.0, 1.5, 0xffff_ffff);

    draw_text_shadow("Point", sx, 212.0, 1.5, 0xff88_ccff);
    draw_text_shadow(
        &format!("{}/{}", state.point_items, state.next_extend_points),
        sx + 74.0,
        212.0,
        1.5,
        0xffff_ffff,
    );

    // Cherry & Supernatural Border Gauge (signature TH07 mechanic!)
    draw_text_shadow("Cherry", sx, 246.0, 1.5, 0xffff_bbee);
    draw_text_shadow(&format!("{}", state.cherry), sx + 74.0, 246.0, 1.5, 0xffff_ddff);
    draw_text_shadow("Max", sx, 266.0, 1.3, 0xffcc_99cc);
    draw_text_shadow(&format!("{}", state.cherry_max), sx + 74.0, 266.0, 1.3, 0xffee_ccff);

    // Cherry+ bar (0..50000)
    let bar_x = sx;
    let bar_y = 288.0;
    let bar_w = 184.0;
    let bar_h = 12.0;
    draw_solid_rect(bar_x, bar_y, bar_w, bar_h, 0xff2c_1838, false);
    if state.border_timer > 0 {
        let ratio = (state.border_timer as f32 / 600.0).clamp(0.0, 1.0);
        draw_solid_rect(bar_x, bar_y, bar_w * ratio, bar_h, 0xffff_66cc, false);
        draw_text_centered("SUPERNATURAL BORDER!", bar_x + bar_w * 0.5, bar_y + 18.0, 1.2, 0xffff_ccff);
    } else {
        let ratio = (state.cherry_plus as f32 / CHERRY_PLUS_MAX as f32).clamp(0.0, 1.0);
        draw_solid_rect(bar_x, bar_y, bar_w * ratio, bar_h, 0xffff_99cc, false);
        draw_text_shadow(
            &format!("+{} / {}", state.cherry_plus, CHERRY_PLUS_MAX),
            bar_x,
            bar_y + 17.0,
            1.2,
            0xffff_ccee,
        );
    }

    // Stage & Character badge
    draw_text_centered(
        &format!("STAGE {}", state.stage_label()),
        528.0,
        344.0,
        1.8,
        0xffff_eeff,
    );
    draw_text_centered(state.shot_type.label(), 528.0, 370.0, 1.3, 0xffcc_bbff);
    let drew_logo = global_anm().lock().ok().is_some_and(|anm| {
        anm.draw_entry_sprite("front.anm", 0, 1, 528.0, 424.0, 0.9, 0.9, 0.0, 0xddff_ffff, false)
    });
    if !drew_logo {
        draw_text_centered("PERFECT CHERRY BLOSSOM", 528.0, 404.0, 1.1, 0xaaee_aacc);
    }
    draw_text_shadow(&format!("{fps:4.1}fps"), 560.0, 460.0, 1.2, 0xffcc_ddff);

    // Boss HP bar & Spellcard banner inside playfield top
    if let Some(hp_ratio) = boss_hp_ratio {
        let bx = PLAYFIELD_X + 12.0;
        let by = PLAYFIELD_Y + 8.0;
        let bw = PLAYFIELD_W - 24.0;
        draw_solid_rect(bx, by, bw, 6.0, 0xaa22_0022, false);
        draw_solid_rect(bx, by, bw * hp_ratio.clamp(0.0, 1.0), 6.0, 0xffff_66aa, false);
        if let Some(name) = boss_name {
            let drew_name = boss_name_sprite_id(name).is_some_and(|sp_id| {
                global_anm().lock().ok().is_some_and(|anm| {
                    let _ = anm.draw_entry_sprite(
                        "front.anm",
                        0,
                        9,
                        bx + 64.0,
                        by + 16.0,
                        1.0,
                        1.0,
                        0.0,
                        0xccff_ffff,
                        false,
                    );
                    anm.draw_entry_sprite(
                        "front.anm",
                        1,
                        sp_id,
                        bx + 64.0,
                        by + 16.0,
                        1.0,
                        1.0,
                        0.0,
                        0xffff_ffff,
                        false,
                    )
                })
            });
            if !drew_name {
                draw_text_shadow(name, bx, by + 10.0, 1.3, 0xffff_eeff);
            }
        }
        if let Some(secs) = spellcard_secs {
            let col = spellcard_timer_color(secs);
            draw_text_shadow(&format!("{secs:02}"), bx + bw - 26.0, by + 10.0, 1.6, col);
        }
        if let Some(sc) = spellcard_name {
            if sc.is_ascii() {
                draw_text_shadow(sc, bx, by + 26.0, 1.2, 0xffff_ccff);
            } else {
                draw_spellcard_banner(sc, bx, by + 24.0);
            }
        }
    }

    // Bottom boss position marker (introduced in TH07!)
    if let Some(bx) = boss_x {
        let clamped = bx.clamp(PLAYFIELD_X + 8.0, PLAYFIELD_X + PLAYFIELD_W - 8.0);
        draw_solid_rect(clamped - 14.0, PLAYFIELD_Y + PLAYFIELD_H + 3.0, 28.0, 8.0, 0xffff_66aa, false);
        draw_text_centered("ENEMY", clamped, PLAYFIELD_Y + PLAYFIELD_H + 4.0, 0.9, 0xffff_ffff);
    }
}

/// Rasterizes and caches a UTF-8 (Japanese) spellcard name for the playfield
/// top banner so `ab_glyph` only runs when the active spellcard changes.
fn draw_spellcard_banner(text: &str, x: f32, y: f32) {
    use std::sync::{Mutex, OnceLock};

    #[derive(Default)]
    struct Cache {
        text: String,
        w: u32,
        h: u32,
    }
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Cache::default()));
    let Ok(mut guard) = cache.lock() else {
        return;
    };
    if guard.text != text {
        if let Some((w, h, rgba)) = dialogue::rasterize_line_rgba(text, 13.0, 0xffff_ccff, 340) {
            if let Ok(mut anm) = global_anm().lock() {
                anm.upload_dynamic_rgba("__spellcard_name", w, h, rgba);
            }
            guard.text.clear();
            guard.text.push_str(text);
            guard.w = w;
            guard.h = h;
        }
    }
    if guard.w > 0 && guard.h > 0 {
        if let Ok(anm) = global_anm().lock() {
            let _ = anm.draw_texture_rect(
                "__spellcard_name",
                0,
                x,
                y,
                guard.w as f32,
                guard.h as f32,
                0xffff_ffff,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{boss_name_sprite_id, spellcard_timer_color, SPELLCARD_TIME_COLORS};

    #[test]
    fn spellcard_timer_uses_gui_cpp_palette() {
        assert_eq!(spellcard_timer_color(30), SPELLCARD_TIME_COLORS[0]);
        assert_eq!(spellcard_timer_color(15), SPELLCARD_TIME_COLORS[1]);
        assert_eq!(spellcard_timer_color(7), SPELLCARD_TIME_COLORS[2]);
        assert_eq!(spellcard_timer_color(3), SPELLCARD_TIME_COLORS[3]);
    }

    #[test]
    fn boss_name_maps_to_ename_anm_sprites() {
        assert_eq!(boss_name_sprite_id("Cirno"), Some(0));
        assert_eq!(boss_name_sprite_id("Letty Whiterock"), Some(1));
        assert_eq!(boss_name_sprite_id("Chen"), Some(3));
        assert_eq!(boss_name_sprite_id("Alice Margatroid"), Some(5));
        assert_eq!(boss_name_sprite_id("Lily White"), Some(6));
        assert_eq!(boss_name_sprite_id("Prismriver Sisters"), Some(7));
        assert_eq!(boss_name_sprite_id("Youmu Konpaku"), Some(9));
        assert_eq!(boss_name_sprite_id("Yuyuko Saigyouji"), Some(11));
        assert_eq!(boss_name_sprite_id("Ran Yakumo"), Some(13));
        assert_eq!(boss_name_sprite_id("Yukari Yakumo"), Some(15));
        assert_eq!(boss_name_sprite_id("Unknown"), None);
    }
}
