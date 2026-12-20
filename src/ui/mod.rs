//! Touhou 07 HUD, dialogue (`MSG`), and bitmap text (`AsciiManager`).

pub mod ascii_manager;
pub mod dialogue;
pub mod msg_parser;

use crate::anm::{draw_colored_quad, global_anm, AnmManager, AnmVm};
use crate::game::GameState;
use crate::sound::global_sound;
use ascii_manager::{draw_ascii_string, draw_text_shadow};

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

/// Persistent `GuiImpl::vms0[14]` state for the in-game frame/bezel.
///
/// `front.anm` scripts 0..13 drive the two logo panels (0/1), the sidebar
/// labels (2..8), life/bomb icons (9/10), the boss name banner (11), the
/// tiled purple backdrop (12), and the 128x16 border strip (13).
pub struct GuiHud {
    pub vms0: Vec<AnmVm>,
    pub frame_counter: i32,
    pub boss_present: bool,
    pub boss_bar_state: i32,
    pub boss_bar_alpha: u32,
    pub boss_bar: f32,
    pub boss_bar_eased: f32,
}

impl Default for GuiHud {
    fn default() -> Self {
        Self::new()
    }
}

impl GuiHud {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vms0: Vec::new(),
            frame_counter: 0,
            boss_present: false,
            boss_bar_state: 0,
            boss_bar_alpha: 0,
            boss_bar: 0.0,
            boss_bar_eased: 0.0,
        }
    }

    /// `Gui::ActualAddedCallback`: initializes the 14 front UI VMs on a fresh
    /// stage load and always resets the boss-bar + frame-counter state.
    pub fn reset_for_stage(&mut self, reinit_vms: bool, anm: Option<&AnmManager>) {
        self.frame_counter = 0;
        self.boss_present = false;
        self.boss_bar_state = 0;
        self.boss_bar_alpha = 0;
        self.boss_bar = 0.0;
        self.boss_bar_eased = 0.0;
        if reinit_vms || self.vms0.len() != 14 {
            let mut vms: Vec<AnmVm> = (0..14)
                .map(|k| AnmVm::with_script("front.anm", k as u32))
                .collect();
            if let Some(mgr) = anm {
                for vm in &mut vms {
                    // `SetAndExecuteScript`: starts hidden, then executes the
                    // first frame's instructions immediately.
                    vm.visible = false;
                    vm.tick(mgr);
                }
            }
            self.vms0 = vms;
        }
    }

    /// `Gui::UpdateGui`: executes all `vms0` scripts once per frame.
    pub fn tick_vms(&mut self, anm: &AnmManager) {
        for vm in &mut self.vms0 {
            vm.tick(anm);
        }
    }

    /// Per-frame GUI bookkeeping: stage-6 delayed theme, boss bar easing.
    pub fn advance(&mut self, stage: i32, boss_present: bool, boss_hp: f32) {
        self.frame_counter += 1;
        if stage == 6 && self.frame_counter == 300 {
            // `Gui.cpp:138-141`: Stage 6 starts silent and starts its stage
            // theme (loaded slot 0) once the opening reaches frame 300.
            if let Ok(mut snd) = global_sound().lock() {
                snd.play_loaded_audio(0);
            }
        }
        self.update_boss_state(boss_present, boss_hp);
    }

    fn update_boss_state(&mut self, present: bool, hp_ratio: f32) {
        self.boss_present = present;
        if present {
            if self.boss_bar_state == 0 {
                if let Some(vm) = self.vms0.get_mut(11) {
                    vm.pending_interrupt = 1;
                }
                self.boss_bar_state = 1;
                self.boss_bar_alpha = 0;
            } else {
                if self.vms0.get(11).is_some_and(|vm| vm.stopped) {
                    self.boss_bar_state = 2;
                }
                if self.boss_bar_alpha < 252 {
                    self.boss_bar_alpha += 4;
                } else {
                    self.boss_bar_alpha = 255;
                }
            }
        } else if self.boss_bar_state != 0 {
            if self.boss_bar_state <= 2 {
                if let Some(vm) = self.vms0.get_mut(11) {
                    vm.pending_interrupt = 2;
                }
                self.boss_bar_state = 3;
            }
            self.boss_bar_alpha = self.boss_bar_alpha.saturating_sub(4);
            if self.vms0.get(11).is_some_and(|vm| vm.stopped) {
                self.boss_bar_state = 0;
                self.boss_bar_eased = 0.0;
                self.boss_bar_alpha = 0;
            }
        }
        if self.boss_bar_state >= 2 {
            if hp_ratio > self.boss_bar_eased {
                self.boss_bar_eased = (self.boss_bar_eased + 0.01).min(hp_ratio);
            } else if hp_ratio < self.boss_bar_eased {
                self.boss_bar_eased = (self.boss_bar_eased - 0.02).max(hp_ratio);
            }
        }
        if present {
            self.boss_bar = hp_ratio;
        }
    }
}

/// Draws the Touhou 07 in-game frame/bezel and HUD from `front.anm`,
/// matching `Gui::DrawGameScene` + `Gui::DrawStageElements` (`Gui.cpp`).
pub fn draw_hud(
    hud: &GuiHud,
    state: &GameState,
    boss_present: bool,
    boss_name: Option<&str>,
    boss_hp_ratio: Option<f32>,
    spellcard_name: Option<&str>,
    spellcard_secs: Option<i32>,
) {
    let Ok(anm) = global_anm().lock() else {
        return;
    };
    if hud.vms0.len() < 14 {
        return;
    }
    let vms = &hud.vms0;

    // `Gui::DrawGameScene` (`Gui.cpp:1456-1490`): tiled 32x32 backdrop
    // (vms0[12], front.anm sprite 12) and 128x16 top/bottom border strips
    // (vms0[13], sprite 13).
    let vm12 = &vms[12];
    let mut y = 0.0f32;
    while y < 464.0 {
        let _ = anm.draw_vm_screen_at(vm12, 0.0, y);
        y += 32.0;
    }
    let mut x = 416.0f32;
    while x < 624.0 {
        let mut yy = 16.0f32;
        while yy < 464.0 {
            let _ = anm.draw_vm_screen_at(vm12, x, yy);
            yy += 32.0;
        }
        x += 32.0;
    }
    let vm13 = &vms[13];
    let mut x = 0.0f32;
    while x < 624.0 {
        let _ = anm.draw_vm_screen_at(vm13, x, 0.0);
        let _ = anm.draw_vm_screen_at(vm13, x, 464.0);
        x += 128.0;
    }
    let _ = anm.draw_vm(&vms[0]);
    let _ = anm.draw_vm(&vms[1]);
    for vm in &vms[2..=8] {
        let _ = anm.draw_vm(vm);
    }

    // Sidebar item-row backdrop strips and bottom panel accent.
    for row_y in [48.0f32, 64.0, 96.0, 112.0, 144.0, 160.0, 176.0] {
        let _ = anm.draw_vm_screen_at(vm13, 496.0, row_y);
    }
    let _ = anm.draw_vm_screen_at(vm13, 512.0, 464.0);

    // Life / bomb icons (vms0[9]/[10]).
    let lives = state.lives.max(0);
    for i in 0..lives {
        let _ = anm.draw_vm_screen_at(&vms[9], 496.0 + i as f32 * 16.0, 96.0);
    }
    let bombs = state.bombs.max(0);
    for i in 0..bombs {
        let _ = anm.draw_vm_screen_at(&vms[10], 496.0 + i as f32 * 16.0, 112.0);
    }
    for x in [32.0f32, 160.0, 288.0] {
        let _ = anm.draw_vm_screen_at(vm13, x, 464.0);
    }

    // Score / HiScore (`Gui.cpp:1561-1606`).
    const WHITE: u32 = 0xffff_ffff;
    let score = state.score;
    if score < 100_000_000 {
        draw_ascii_string(
            &anm,
            &format!("{score:08}"),
            496.0,
            64.0,
            1.0,
            1.0,
            14.0,
            WHITE,
        );
        draw_ascii_string(&anm, "0", 608.0, 64.0, 1.0, 1.0, 14.0, WHITE);
    } else {
        draw_ascii_string(
            &anm,
            &format!("{:09}", score.min(999_999_999)),
            496.0,
            64.0,
            0.9,
            1.0,
            14.0,
            WHITE,
        );
        draw_ascii_string(&anm, "0", 609.4, 64.0, 1.0, 1.0, 14.0, WHITE);
    }
    let hi = state.hi_score;
    if hi < 100_000_000 {
        draw_ascii_string(
            &anm,
            &format!("{hi:08}"),
            496.0,
            48.0,
            1.0,
            1.0,
            14.0,
            WHITE,
        );
        draw_ascii_string(&anm, "0", 608.0, 48.0, 1.0, 1.0, 14.0, WHITE);
    } else {
        draw_ascii_string(
            &anm,
            &format!("{:09}", hi.min(999_999_999)),
            496.0,
            48.0,
            0.9,
            1.0,
            14.0,
            WHITE,
        );
        draw_ascii_string(&anm, "0", 609.4, 48.0, 1.0, 1.0, 14.0, WHITE);
    }

    // Graze and point items (`Gui.cpp:1607-1622`).
    draw_ascii_string(
        &anm,
        &format!("{}", state.graze),
        496.0,
        160.0,
        1.0,
        1.0,
        14.0,
        WHITE,
    );
    draw_ascii_string(
        &anm,
        &format!("{}/{}", state.point_items, state.next_extend_points),
        496.0,
        176.0,
        1.0,
        1.0,
        14.0,
        WHITE,
    );

    // Power bar + label (`Gui.cpp:1624-1678`).
    if state.power > 0 {
        draw_colored_quad(
            496.0,
            144.0,
            496.0 + state.power as f32,
            160.0,
            0xe0e0_e0ff,
            0xe0e0_e0ff,
            0x80e0_e0ff,
            0x80e0_e0ff,
        );
    }
    if state.power < 128 {
        draw_ascii_string(
            &anm,
            &format!("{}", state.power),
            496.0,
            144.0,
            1.0,
            1.0,
            14.0,
            WHITE,
        );
    } else {
        draw_ascii_string(&anm, "MAX", 496.0, 144.0, 1.0, 1.0, 14.0, WHITE);
    }

    // Boss health bar, life markers, name strip and timer
    // (`Gui.cpp:1832-1914`).
    if (boss_present || hud.boss_bar_state > 0) && (boss_hp_ratio.is_some() || hud.boss_bar_state > 0) {
        let alpha = hud.boss_bar_alpha;
        let right = 64.0 + hud.boss_bar_eased * 320.0;
        if right > 64.0 {
            let c1 = (alpha << 24) | 0x00ff_ffff;
            let c2 = (alpha << 24) | 0x0020_2060;
            draw_colored_quad(64.0, 19.0, right, 23.0, c1, c1, c2, c2);
        }
        let markers = state.boss_life_markers.max(0);
        if markers > 0 {
            let marker_gap = i32::from(markers <= 5) + 1;
            for j in 0..markers {
                let left = j as f32 * 26.0 / markers as f32 + 35.0;
                let right_m = (j + 1) as f32 * 26.0 / markers as f32 + 35.0
                    - marker_gap as f32;
                let shade = (0x00ff_ffffu32).saturating_sub((j as u32) * 255 / 9);
                let c1 = (alpha << 24) | shade;
                let c2 = (alpha << 24) | 0x0020_2020;
                draw_colored_quad(left, 19.0, right_m, 23.0, c1, c1, c2, c2);
            }
        }
        if let Some(vm11) = vms.get(11) {
            if vm11.visible {
                let _ = anm.draw_vm(vm11);
                if let Some(name) = boss_name {
                    if let Some(sp_id) = boss_name_sprite_id(name) {
                        let _ = anm.draw_entry_sprite(
                            "front.anm",
                            1,
                            sp_id,
                            vm11.pos[0] + 64.0,
                            vm11.pos[1] + 8.0,
                            1.0,
                            1.0,
                            0.0,
                            vm11.color,
                            false,
                        );
                    }
                }
            }
        }
        if let Some(secs) = spellcard_secs {
            let time_color = (alpha << 24) | (spellcard_timer_color(secs) & 0x00ff_ffff);
            draw_ascii_string(
                &anm,
                &format!("{:02}", secs.min(99)),
                384.0,
                16.0,
                1.0,
                1.0,
                14.0,
                time_color,
            );
        }
    }
    if let Some(sc) = spellcard_name {
        if sc.is_ascii() {
            draw_text_shadow(sc, PLAYFIELD_X + 12.0, PLAYFIELD_Y + 26.0, 1.2, 0xffff_ccff);
        } else {
            draw_spellcard_banner(sc, PLAYFIELD_X + 12.0, PLAYFIELD_Y + 24.0);
        }
    }
    let _ = boss_hp_ratio;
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
    use super::{
        boss_name_sprite_id, spellcard_timer_color, GuiHud, SPELLCARD_TIME_COLORS,
    };

    #[test]
    fn gui_hud_initializes_fourteen_front_vms_and_resets_boss_state() {
        let mut hud = GuiHud::new();
        hud.reset_for_stage(true, None);
        assert_eq!(hud.vms0.len(), 14);
        for (i, vm) in hud.vms0.iter().enumerate() {
            assert_eq!(vm.anm_key, "front.anm");
            assert_eq!(vm.script_id, i as u32);
        }
        hud.frame_counter = 42;
        hud.boss_bar_state = 2;
        hud.boss_bar_alpha = 200;
        hud.boss_bar_eased = 0.5;
        hud.reset_for_stage(false, None);
        assert_eq!(hud.vms0.len(), 14);
        assert_eq!(hud.frame_counter, 0);
        assert_eq!(hud.boss_bar_state, 0);
        assert_eq!(hud.boss_bar_alpha, 0);
        assert_eq!(hud.boss_bar_eased, 0.0);
    }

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
