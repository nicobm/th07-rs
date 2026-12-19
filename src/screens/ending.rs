//! Touhou 07 Ending & Staff Roll screen (`Ending.cpp`), playing
//! `th07_19.wav` ("Dream of a Spring Breeze") and `th07_20.wav`
//! ("Sakura, Sakura ~ Japanize Dream...").

use crate::anm::{draw_solid_rect, global_anm};
use crate::core::button;
use crate::game::GameState;
use crate::sound::global_sound;
use crate::ui::ascii_manager::draw_text_centered;

const STAFF_CREDITS: &[&str] = &[
    "TOUHOU YOUYOUMU",
    "~ PERFECT CHERRY BLOSSOM ~",
    "",
    "ORIGINAL GAME & MUSIC",
    "TEAM SHANGHAI ALICE (ZUN)",
    "",
    "MATCHING DECOMPILATIONS",
    "SOME100/TH07 & CIRNO-LABS/TH07",
    "",
    "100% PURE-RUST PORT",
    "TH07-RS (WAYLAND / VULKAN / OXISOUND)",
    "",
    "THANK YOU FOR PLAYING!",
    "SPRING HAS FINALLY ARRIVED IN GENSOKYO.",
];

pub struct EndingScreen {
    pub frame: i32,
    pub phase: u8, // 0 = epilogue, 1 = staff roll
    pub finished: bool,
}

impl Default for EndingScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl EndingScreen {
    #[must_use]
    pub fn new() -> Self {
        Self {
            frame: 0,
            phase: 0,
            finished: false,
        }
    }

    pub fn enter(&mut self) {
        self.frame = 0;
        self.phase = 0;
        self.finished = false;
        if let Ok(mut anm) = global_anm().lock() {
            let _ = anm.load_image("end00.jpg");
            let _ = anm.load_image("staff00.jpg");
            let _ = anm.load_anm("staff01.anm");
        }
        if let Ok(mut snd) = global_sound().lock() {
            snd.play_bgm_by_name("th07_19.wav");
        }
    }

    pub fn update(&mut self, input: u16, prev_input: u16) {
        self.frame += 1;
        let pressed = |b: u16| (input & b) != 0 && (prev_input & b) == 0;
        let advance = pressed(button::TH_BUTTON_SHOOT) || pressed(button::TH_BUTTON_ENTER);
        let cancel = pressed(button::TH_BUTTON_MENU);

        if cancel {
            self.finished = true;
            return;
        }
        if self.phase == 0 && (advance || self.frame > 300) {
            self.phase = 1;
            self.frame = 0;
            if let Ok(mut snd) = global_sound().lock() {
                snd.play_bgm_by_name("th07_20.wav");
            }
        } else if self.phase == 1 && (advance || self.frame > 720) {
            self.finished = true;
        }
    }

    pub fn draw(&self, game: &GameState) {
        draw_solid_rect(0.0, 0.0, 640.0, 480.0, 0xff1a_0d26, false);
        let bg = if self.phase == 0 {
            "end00.jpg"
        } else {
            "staff00.jpg"
        };
        let drew_bg = global_anm()
            .lock()
            .ok()
            .is_some_and(|anm| anm.draw_full_texture(bg, 0, 0xffff_ffff));
        if drew_bg {
            draw_solid_rect(0.0, 0.0, 640.0, 480.0, 0x7712_081a, false);
        }
        // Drifting cherry blossom petals
        for i in 0..36 {
            let fi = i as f32;
            let x = (fi * 37.0 + self.frame as f32 * 0.8) % 640.0;
            let y = (fi * 29.0 + self.frame as f32 * 1.1) % 480.0;
            draw_solid_rect(x, y, 4.0, 4.0, 0xaaff_bbee, true);
        }

        if self.phase == 0 {
            draw_text_centered("ALL CLEAR!", 320.0, 120.0, 3.0, 0xffff_ccff);
            draw_text_centered(
                &format!("CHARACTER: {}", game.shot_type.label()),
                320.0,
                190.0,
                1.6,
                0xffff_eeff,
            );
            draw_text_centered(
                &format!("DIFFICULTY: {}", game.difficulty.name()),
                320.0,
                224.0,
                1.6,
                0xffaa_eeff,
            );
            draw_text_centered(
                &format!("FINAL SCORE: {:09}", game.score),
                320.0,
                258.0,
                1.8,
                0xffff_ee77,
            );
            draw_text_centered(
                "PRESS J / ENTER FOR STAFF ROLL",
                320.0,
                380.0,
                1.3,
                0xffdd_ccee,
            );
        } else {
            let scroll_y = 460.0 - self.frame as f32 * 0.75;
            let has_staff_anm = global_anm()
                .lock()
                .ok()
                .is_some_and(|anm| anm.get_entry_sprite("staff01.anm", 0, 0).is_some());
            if has_staff_anm {
                if let Ok(anm) = global_anm().lock() {
                    let mut y = scroll_y;
                    for sp_id in 0..15i32 {
                        let h = if sp_id == 7 { 48.0 } else { 32.0 };
                        if y > -h && y < 480.0 + h {
                            let _ = anm.draw_entry_sprite(
                                "staff01.anm",
                                0,
                                sp_id,
                                320.0,
                                y,
                                1.0,
                                1.0,
                                0.0,
                                0xffff_ffff,
                                false,
                            );
                        }
                        y += h + 12.0;
                    }
                }
            } else {
                for (i, line) in STAFF_CREDITS.iter().enumerate() {
                    let y = scroll_y + i as f32 * 30.0;
                    if y > -20.0 && y < 500.0 {
                        let col = if i < 2 || i == STAFF_CREDITS.len() - 2 {
                            0xffff_ccff
                        } else {
                            0xffee_ddff
                        };
                        draw_text_centered(line, 320.0, y, 1.5, col);
                    }
                }
            }
        }
    }
}
