//! Pure-Rust translation of `PauseMenu` from
//! `some100/th07/src/th07/AsciiManager.cpp` (states, confirmation prompts,
//! animation interrupts, input timings and sounds).

use crate::anm::{AnmManager, AnmVm};
use crate::core::button;
use crate::game::GameState;
use crate::sound::{global_sound, sfx};

const PAUSE_MENU_STATE_INIT: i32 = 0;
const PAUSE_MENU_STATE_SELECTING_UNPAUSE: i32 = 1;
const PAUSE_MENU_STATE_SELECTING_RETURN: i32 = 2;
const PAUSE_MENU_STATE_SELECTING_RESTART: i32 = 3;
const PAUSE_MENU_STATE_UNPAUSING: i32 = 4;
const PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_YES: i32 = 5;
const PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_NO: i32 = 6;
const PAUSE_MENU_STATE_CONFIRM_RESTART_SELECTING_YES: i32 = 7;
const PAUSE_MENU_STATE_CONFIRM_RESTART_SELECTING_NO: i32 = 8;
const PAUSE_MENU_STATE_RETURN_TO_MENU: i32 = 9;
const PAUSE_MENU_STATE_RESTART_STAGE: i32 = 10;

/// `ANM_OFFSET_ASCII_2` (0xfe): entry 2 (`pause.png`) sprite/script base.
const ASCII_2_BASE: u32 = 0xfe;
/// `ANM_SPRITE_ASCII_PAUSE_MENU_DIFFICULTY` (base + 15).
const PAUSE_MENU_DIFFICULTY_SPRITE: i32 = 0xfe + 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseMenuOutcome {
    Continue,
    Unpause,
    ReturnToMenu,
    RestartStage,
}

pub struct PauseMenu {
    pub cur_state: i32,
    pub num_frames: i32,
    pub menu_sprites: [AnmVm; 10],
}

impl Default for PauseMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl PauseMenu {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cur_state: PAUSE_MENU_STATE_INIT,
            num_frames: 0,
            menu_sprites: std::array::from_fn(|_| AnmVm::default()),
        }
    }

    /// Called when the pause menu is opened from gameplay (`isInPauseMenu = 1`).
    pub fn begin(&mut self) {
        self.cur_state = PAUSE_MENU_STATE_INIT;
        self.num_frames = 0;
    }

    fn play_sfx(idx: usize) {
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(idx);
        }
    }

    fn hide_visible_sprites(&mut self, interrupt: i32) {
        for vm in &mut self.menu_sprites {
            if vm.visible {
                vm.pending_interrupt = interrupt;
            }
        }
    }

    fn set_invisible_all(&mut self) {
        for vm in &mut self.menu_sprites {
            vm.visible = false;
        }
    }

    /// `PauseMenu::OnUpdate` (`AsciiManager.cpp:443-790`).
    #[allow(clippy::too_many_arguments, clippy::collapsible_match)]
    pub fn update(
        &mut self,
        input: u16,
        prev_input: u16,
        game: &GameState,
        slow_mode: u8,
        is_replay: bool,
        allow_audio_unpause: bool,
        anm: Option<&AnmManager>,
    ) -> PauseMenuOutcome {
        let pressed = |mask: u16| {
            (input & mask) != 0 && (input & mask) != (prev_input & mask)
        };
        let mut state = self.cur_state;
        let mut outcome = PauseMenuOutcome::Continue;

        if pressed(button::TH_BUTTON_MENU) && state != PAUSE_MENU_STATE_UNPAUSING {
            Self::play_sfx(sfx::SELECT);
            state = PAUSE_MENU_STATE_UNPAUSING;
            self.hide_visible_sprites(2);
            self.num_frames = 0;
        }
        if pressed(button::TH_BUTTON_Q) && state != PAUSE_MENU_STATE_RETURN_TO_MENU {
            Self::play_sfx(sfx::SELECT);
            state = PAUSE_MENU_STATE_RETURN_TO_MENU;
            self.hide_visible_sprites(2);
            self.num_frames = 0;
        }
        if !is_replay
            && pressed(button::TH_BUTTON_RESET)
            && state != PAUSE_MENU_STATE_RETURN_TO_MENU
        {
            Self::play_sfx(sfx::SELECT);
            state = PAUSE_MENU_STATE_RESTART_STAGE;
            self.hide_visible_sprites(2);
            self.num_frames = 0;
        }

        if state == PAUSE_MENU_STATE_INIT {
            for (i, vm) in self.menu_sprites.iter_mut().enumerate() {
                let mut fresh = AnmVm::with_script("ascii.anm", ASCII_2_BASE + i as u32);
                fresh.visible = false;
                if let Some(mgr) = anm {
                    fresh.tick(mgr);
                }
                *vm = fresh;
            }
            for vm in self.menu_sprites.iter_mut().take(4) {
                vm.pending_interrupt = 1;
            }
            self.menu_sprites[7].active_sprite_id =
                PAUSE_MENU_DIFFICULTY_SPRITE + game.difficulty as i32;
            if !game.practice {
                self.menu_sprites[8].visible = false;
            }
            if slow_mode == 0 {
                self.menu_sprites[9].visible = false;
            }
            if is_replay {
                self.menu_sprites[3].finished = true;
                self.menu_sprites[3].visible = false;
            }
            state = PAUSE_MENU_STATE_SELECTING_UNPAUSE;
            self.num_frames = 0;
        }

        match state {
            PAUSE_MENU_STATE_SELECTING_UNPAUSE => {
                self.menu_sprites[1].color = 0xffff_ffff;
                self.menu_sprites[3].color = 0x8030_3030;
                self.menu_sprites[2].color = 0x8030_3030;
                self.menu_sprites[1].offset = [-4.0, -4.0, 0.0];
                self.menu_sprites[3].offset = [0.0, 0.0, 0.0];
                self.menu_sprites[2].offset = self.menu_sprites[3].offset;
                if self.num_frames >= 4 {
                    if !is_replay {
                        if pressed(button::TH_BUTTON_UP) {
                            state = PAUSE_MENU_STATE_SELECTING_RESTART;
                            Self::play_sfx(sfx::SHOOTING);
                        }
                    } else if pressed(button::TH_BUTTON_UP) {
                        state = PAUSE_MENU_STATE_SELECTING_RETURN;
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if pressed(button::TH_BUTTON_DOWN) {
                        state = PAUSE_MENU_STATE_SELECTING_RETURN;
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if pressed(button::TH_BUTTON_SELECTMENU) {
                        Self::play_sfx(sfx::SELECT);
                        for vm in self.menu_sprites.iter_mut().take(4) {
                            vm.pending_interrupt = 2;
                        }
                        state = PAUSE_MENU_STATE_UNPAUSING;
                        self.num_frames = 0;
                    }
                }
            }
            PAUSE_MENU_STATE_SELECTING_RETURN => {
                self.menu_sprites[3].color = 0x8030_3030;
                self.menu_sprites[1].color = 0x8030_3030;
                self.menu_sprites[2].color = 0xffff_ffff;
                self.menu_sprites[3].offset = [0.0, 0.0, 0.0];
                self.menu_sprites[1].offset = self.menu_sprites[3].offset;
                self.menu_sprites[2].offset = [-4.0, -4.0, 0.0];
                if self.num_frames >= 4 {
                    if pressed(button::TH_BUTTON_UP) {
                        state = PAUSE_MENU_STATE_SELECTING_UNPAUSE;
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if is_replay {
                        if pressed(button::TH_BUTTON_DOWN) {
                            state = PAUSE_MENU_STATE_SELECTING_UNPAUSE;
                            Self::play_sfx(sfx::SHOOTING);
                        }
                    } else if pressed(button::TH_BUTTON_DOWN) {
                        state = PAUSE_MENU_STATE_SELECTING_RESTART;
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if pressed(button::TH_BUTTON_SELECTMENU) {
                        Self::play_sfx(sfx::SELECT);
                        for vm in self.menu_sprites.iter_mut().take(4) {
                            vm.pending_interrupt = 2;
                        }
                        for vm in self.menu_sprites.iter_mut().take(7).skip(4) {
                            vm.pending_interrupt = 1;
                        }
                        state = PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_NO;
                        self.num_frames = 0;
                    }
                }
            }
            PAUSE_MENU_STATE_SELECTING_RESTART => {
                self.menu_sprites[2].color = 0x8030_3030;
                self.menu_sprites[1].color = 0x8030_3030;
                self.menu_sprites[3].color = 0xffff_ffff;
                self.menu_sprites[2].offset = [0.0, 0.0, 0.0];
                self.menu_sprites[1].offset = self.menu_sprites[2].offset;
                self.menu_sprites[3].offset = [-4.0, -4.0, 0.0];
                if self.num_frames >= 4 {
                    if pressed(button::TH_BUTTON_UP) {
                        state = PAUSE_MENU_STATE_SELECTING_RETURN;
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if pressed(button::TH_BUTTON_DOWN) {
                        state = PAUSE_MENU_STATE_SELECTING_UNPAUSE;
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if pressed(button::TH_BUTTON_SELECTMENU) {
                        Self::play_sfx(sfx::SELECT);
                        for vm in self.menu_sprites.iter_mut().take(4) {
                            vm.pending_interrupt = 2;
                        }
                        for vm in self.menu_sprites.iter_mut().take(7).skip(4) {
                            vm.pending_interrupt = 1;
                        }
                        state = PAUSE_MENU_STATE_CONFIRM_RESTART_SELECTING_NO;
                        self.num_frames = 0;
                    }
                }
            }
            PAUSE_MENU_STATE_UNPAUSING => {
                if self.num_frames >= 20 {
                    state = PAUSE_MENU_STATE_INIT;
                    self.set_invisible_all();
                    if allow_audio_unpause {
                        if let Ok(snd) = global_sound().lock() {
                            snd.unpause_bgm();
                        }
                    }
                    outcome = PauseMenuOutcome::Unpause;
                }
            }
            PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_YES
            | PAUSE_MENU_STATE_CONFIRM_RESTART_SELECTING_YES => {
                self.menu_sprites[5].color = 0xffff_8080;
                self.menu_sprites[6].color = 0x8080_8080;
                self.menu_sprites[5].offset = [-4.0, -4.0, 0.0];
                self.menu_sprites[6].offset = [0.0, 0.0, 0.0];
                if self.num_frames >= 4 {
                    if pressed(button::TH_BUTTON_UP) || pressed(button::TH_BUTTON_DOWN) {
                        state = if state == PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_YES {
                            PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_NO
                        } else {
                            PAUSE_MENU_STATE_CONFIRM_RESTART_SELECTING_NO
                        };
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if pressed(button::TH_BUTTON_SELECTMENU) {
                        Self::play_sfx(sfx::SELECT);
                        for vm in self.menu_sprites.iter_mut().take(7).skip(4) {
                            vm.pending_interrupt = 2;
                        }
                        state = if state == PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_YES {
                            PAUSE_MENU_STATE_RETURN_TO_MENU
                        } else {
                            PAUSE_MENU_STATE_RESTART_STAGE
                        };
                        self.num_frames = 0;
                    }
                }
            }
            PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_NO
            | PAUSE_MENU_STATE_CONFIRM_RESTART_SELECTING_NO => {
                self.menu_sprites[5].color = 0x8080_8080;
                self.menu_sprites[6].color = 0xffff_8080;
                self.menu_sprites[5].offset = [0.0, 0.0, 0.0];
                self.menu_sprites[6].offset = [-4.0, -4.0, 0.0];
                if self.num_frames >= 4 {
                    if pressed(button::TH_BUTTON_UP) || pressed(button::TH_BUTTON_DOWN) {
                        state = if state == PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_NO {
                            PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_YES
                        } else {
                            PAUSE_MENU_STATE_CONFIRM_RESTART_SELECTING_YES
                        };
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if pressed(button::TH_BUTTON_SELECTMENU) {
                        Self::play_sfx(sfx::SELECT);
                        for vm in self.menu_sprites.iter_mut().take(4) {
                            vm.pending_interrupt = 1;
                        }
                        for vm in self.menu_sprites.iter_mut().take(7).skip(4) {
                            vm.pending_interrupt = 2;
                        }
                        state = if state == PAUSE_MENU_STATE_CONFIRM_RETURN_SELECTING_NO {
                            PAUSE_MENU_STATE_SELECTING_RETURN
                        } else {
                            PAUSE_MENU_STATE_SELECTING_RESTART
                        };
                        self.num_frames = 0;
                    }
                }
            }
            PAUSE_MENU_STATE_RETURN_TO_MENU => {
                if self.num_frames >= 20 {
                    state = PAUSE_MENU_STATE_INIT;
                    self.set_invisible_all();
                    outcome = PauseMenuOutcome::ReturnToMenu;
                }
            }
            PAUSE_MENU_STATE_RESTART_STAGE => {
                if self.num_frames >= 20 {
                    state = PAUSE_MENU_STATE_INIT;
                    self.set_invisible_all();
                    outcome = PauseMenuOutcome::RestartStage;
                }
            }
            _ => {}
        }

        self.cur_state = state;
        if let Some(mgr) = anm {
            for vm in &mut self.menu_sprites {
                vm.tick(mgr);
            }
        }
        self.num_frames += 1;
        outcome
    }

    /// `PauseMenu::OnDraw` (`AsciiManager.cpp:792-820`).
    pub fn draw(&self, anm: &AnmManager) {
        for vm in &self.menu_sprites {
            if vm.visible {
                let _ = anm.draw_vm(vm);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PauseMenu, PauseMenuOutcome};
    use crate::core::button;
    use crate::game::GameState;

    fn step(
        pm: &mut PauseMenu,
        input: u16,
        prev: u16,
        replay: bool,
    ) -> PauseMenuOutcome {
        let game = GameState::default();
        pm.update(input, prev, &game, 0, replay, true, None)
    }

    fn press(pm: &mut PauseMenu, mask: u16, replay: bool) -> PauseMenuOutcome {
        let out = step(pm, 0, 0, replay);
        let out2 = step(pm, mask, 0, replay);
        let _ = out;
        out2
    }

    #[test]
    fn pause_menu_selection_confirmation_and_return_match_ascii_manager_cpp() {
        let mut pm = PauseMenu::new();
        pm.begin();
        for _ in 0..5 {
            assert_eq!(step(&mut pm, 0, 0, false), PauseMenuOutcome::Continue);
        }
        assert_eq!(pm.cur_state, 1);
        // Down: Resume -> Return to Title.
        press(&mut pm, button::TH_BUTTON_DOWN, false);
        assert_eq!(pm.cur_state, 2);
        // Confirm opens "Return?" with NO selected by default.
        press(&mut pm, button::TH_BUTTON_SHOOT, false);
        assert_eq!(pm.cur_state, 6);
        for _ in 0..3 {
            step(&mut pm, 0, 0, false);
        }
        // Toggle to YES, confirm -> ReturnToMenu transition.
        press(&mut pm, button::TH_BUTTON_UP, false);
        assert_eq!(pm.cur_state, 5);
        press(&mut pm, button::TH_BUTTON_SHOOT, false);
        assert_eq!(pm.cur_state, 9);
        let mut outcome = PauseMenuOutcome::Continue;
        for _ in 0..20 {
            outcome = step(&mut pm, 0, 0, false);
        }
        assert_eq!(outcome, PauseMenuOutcome::ReturnToMenu);
        assert_eq!(pm.cur_state, 0);
    }

    #[test]
    fn pause_menu_escape_q_reset_and_replay_rules() {
        // Escape starts the 20-frame unpause transition.
        let mut pm = PauseMenu::new();
        pm.begin();
        step(&mut pm, 0, 0, false);
        step(&mut pm, button::TH_BUTTON_MENU, 0, false);
        assert_eq!(pm.cur_state, 4);
        let mut outcome = PauseMenuOutcome::Continue;
        for _ in 0..20 {
            outcome = step(&mut pm, 0, 0, false);
        }
        assert_eq!(outcome, PauseMenuOutcome::Unpause);

        // Q goes straight to ReturnToMenu state.
        let mut pm = PauseMenu::new();
        pm.begin();
        step(&mut pm, 0, 0, false);
        step(&mut pm, button::TH_BUTTON_Q, 0, false);
        assert_eq!(pm.cur_state, 9);

        // Reset reloads the stage in story mode but is ignored in replays.
        let mut pm = PauseMenu::new();
        pm.begin();
        step(&mut pm, 0, 0, false);
        step(&mut pm, button::TH_BUTTON_RESET, 0, true);
        assert_eq!(pm.cur_state, 1);
        step(&mut pm, 0, 0, false);
        step(&mut pm, button::TH_BUTTON_RESET, 0, false);
        assert_eq!(pm.cur_state, 10);
        for _ in 0..20 {
            outcome = step(&mut pm, 0, 0, false);
        }
        assert_eq!(outcome, PauseMenuOutcome::RestartStage);
    }
}
