//! `ContinueMenu` from `Cirno-Labs/th07/src/ascii.cpp` (continue /
//! return-to-title prompts, animation interrupts, timers, sounds, and the
//! continue reset of `GameManager` state).

use crate::spriteengine::{AnmManager, AnmVm};
use crate::core::button;
use crate::gamemanager::{Difficulty, GameState};
use crate::sound::{global_sound, sfx};

const CONTINUE_MENU_STATE_INIT: i32 = 0;
const CONTINUE_MENU_STATE_SELECTING_CONTINUE: i32 = 1;
const CONTINUE_MENU_STATE_SELECTING_RETURN: i32 = 2;
const CONTINUE_MENU_STATE_CONTINUE_GAME: i32 = 3;
const CONTINUE_MENU_STATE_RETURN_TO_MENU: i32 = 4;

/// `ANM_OFFSET_ASCII_2` (0xfe): entry 2 (`pause.png`) sprite/script base.
const ASCII_2_BASE: u32 = 0xfe;
/// `ANM_SCRIPT_ASCII_CONTINUE_MENU` (`ANM_OFFSET_ASCII_2 + 10`).
const CONTINUE_MENU_SCRIPT_BASE: u32 = ASCII_2_BASE + 10;
/// `ANM_SCRIPT_ASCII_CONTINUE_MENU_LIVES` (`ANM_OFFSET_ASCII_2 + 14`).
const CONTINUE_MENU_LIVES_SCRIPT: u32 = ASCII_2_BASE + 14;
/// `ANM_SPRITE_ASCII_CONTINUE_MENU_LIVES` (`ANM_OFFSET_ASCII_1 + 116`).
const CONTINUE_MENU_LIVES_SPRITE: i32 = 0x92 + 116;
/// `CONTINUE_MENU_SPRITES` (5 used menu sprites).
const CONTINUE_MENU_SPRITES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContinueMenuOutcome {
    Continue,
    ResultFromGame,
    ReplayEnd,
    ContinueGame,
}

pub struct ContinueMenu {
    pub cur_state: i32,
    pub num_frames: i32,
    pub menu_sprites: [AnmVm; CONTINUE_MENU_SPRITES],
}

impl Default for ContinueMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl ContinueMenu {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cur_state: CONTINUE_MENU_STATE_INIT,
            num_frames: 0,
            menu_sprites: std::array::from_fn(|_| AnmVm::default()),
        }
    }

    /// Called when the last life is lost (`isInContinueMenu = 1`).
    pub fn begin(&mut self) {
        self.cur_state = CONTINUE_MENU_STATE_INIT;
        self.num_frames = 0;
    }

    fn play_sfx(idx: usize) {
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(idx);
        }
    }

    fn hide_all(&mut self) {
        for vm in &mut self.menu_sprites {
            vm.visible = false;
        }
    }

    fn init_sprites(&mut self, max_retries: i32, num_retries: u32, anm: Option<&AnmManager>) {
        for (i, vm) in self
            .menu_sprites
            .iter_mut()
            .take(CONTINUE_MENU_SPRITES - 1)
            .enumerate()
        {
            let mut fresh = AnmVm::with_script("ascii.anm", CONTINUE_MENU_SCRIPT_BASE + i as u32);
            fresh.visible = false;
            if let Some(mgr) = anm {
                fresh.tick(mgr);
            }
            fresh.pending_interrupt = 1;
            *vm = fresh;
        }
        let mut lives = AnmVm::with_script("ascii.anm", CONTINUE_MENU_LIVES_SCRIPT);
        lives.visible = false;
        if let Some(mgr) = anm {
            lives.tick(mgr);
        }
        lives.active_sprite_id =
            max_retries + CONTINUE_MENU_LIVES_SPRITE - num_retries as i32;
        lives.pending_interrupt = 1;
        self.menu_sprites[CONTINUE_MENU_SPRITES - 1] = lives;
    }

    fn select_continue(
        &mut self,
        state: &mut i32,
        up: bool,
        down: bool,
        select: bool,
    ) {
        self.menu_sprites[2].color = 0xffff_8080;
        self.menu_sprites[3].color = 0x8080_8080;
        self.menu_sprites[2].offset = [-4.0, -4.0, 0.0];
        self.menu_sprites[3].offset = [0.0, 0.0, 0.0];
        if self.num_frames >= 4 {
            if up || down {
                *state = CONTINUE_MENU_STATE_SELECTING_RETURN;
                Self::play_sfx(sfx::SHOOTING);
            }
            if select {
                Self::play_sfx(sfx::SELECT);
                for vm in &mut self.menu_sprites {
                    vm.pending_interrupt = 2;
                }
                *state = CONTINUE_MENU_STATE_CONTINUE_GAME;
                self.num_frames = 0;
            }
        }
    }

    /// `ContinueMenu::OnUpdate` (`AsciiManager.cpp:823-1022`).
    #[allow(clippy::too_many_arguments, clippy::collapsible_match)]
    pub fn update_continue_menu(
        &mut self,
        input: u16,
        prev_input: u16,
        game: &mut GameState,
        is_replay: bool,
        life_count: u8,
        initial_bombs: i32,
        max_retries: i32,
        anm: Option<&AnmManager>,
    ) -> ContinueMenuOutcome {
        if game.practice {
            return ContinueMenuOutcome::ResultFromGame;
        }
        if is_replay {
            return ContinueMenuOutcome::ReplayEnd;
        }
        if game.num_retries as i32 >= max_retries
            || matches!(game.difficulty, Difficulty::Extra | Difficulty::Phantasm)
        {
            return ContinueMenuOutcome::ResultFromGame;
        }

        let pressed = |mask: u16| {
            (input & mask) != 0 && (input & mask) != (prev_input & mask)
        };
        let up = pressed(button::TH_BUTTON_UP);
        let down = pressed(button::TH_BUTTON_DOWN);
        let select = pressed(button::TH_BUTTON_SELECTMENU);

        let mut state = self.cur_state;
        match state {
            CONTINUE_MENU_STATE_INIT => {
                if self.num_frames == 0 {
                    if let Ok(snd) = global_sound().lock() {
                        snd.pause_bgm();
                    }
                    self.init_sprites(max_retries, game.num_retries, anm);
                }
                if self.num_frames <= 8 {
                    // C++ `curState += CONTINUE_MENU_STATE_SELECTING_RETURN`:
                    // 0 + 2 == SELECTING_RETURN (the decompilation's `why +=?`).
                    state += CONTINUE_MENU_STATE_SELECTING_RETURN;
                    self.num_frames = 0;
                    // Fallthrough to `CONTINUE_MENU_STATE_SELECTING_CONTINUE`.
                    self.select_continue(&mut state, up, down, select);
                }
            }
            CONTINUE_MENU_STATE_SELECTING_CONTINUE => {
                self.select_continue(&mut state, up, down, select);
            }
            CONTINUE_MENU_STATE_SELECTING_RETURN => {
                self.menu_sprites[3].color = 0xffff_8080;
                self.menu_sprites[2].color = 0x8080_8080;
                self.menu_sprites[3].offset = [-4.0, -4.0, 0.0];
                self.menu_sprites[2].offset = [0.0, 0.0, 0.0];
                if self.num_frames >= 30 {
                    if up || down {
                        state = CONTINUE_MENU_STATE_SELECTING_CONTINUE;
                        Self::play_sfx(sfx::SHOOTING);
                    }
                    if select {
                        Self::play_sfx(sfx::SELECT);
                        for vm in &mut self.menu_sprites {
                            vm.pending_interrupt = 2;
                        }
                        state = CONTINUE_MENU_STATE_RETURN_TO_MENU;
                        self.num_frames = 0;
                    }
                }
            }
            CONTINUE_MENU_STATE_CONTINUE_GAME => {
                if self.num_frames >= 30 {
                    self.cur_state = CONTINUE_MENU_STATE_INIT;
                    self.num_frames = 0;
                    self.hide_all();
                    game.apply_retry_continue(life_count, initial_bombs);
                    if let Ok(snd) = global_sound().lock() {
                        snd.unpause_bgm();
                    }
                    return ContinueMenuOutcome::ContinueGame;
                }
            }
            CONTINUE_MENU_STATE_RETURN_TO_MENU => {
                if self.num_frames >= 20 {
                    self.cur_state = CONTINUE_MENU_STATE_INIT;
                    self.num_frames = 0;
                    self.hide_all();
                    return ContinueMenuOutcome::ResultFromGame;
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
        ContinueMenuOutcome::Continue
    }

    /// `ContinueMenu::OnDraw` (`AsciiManager.cpp:1025-1055`).
    pub fn draw_continue_menu(&self, anm: &AnmManager) {
        if matches!(
            self.cur_state,
            CONTINUE_MENU_STATE_SELECTING_CONTINUE | CONTINUE_MENU_STATE_SELECTING_RETURN
        ) {
            let _ = anm.draw_vm(&self.menu_sprites[4]);
        }
        for vm in &self.menu_sprites {
            if vm.visible {
                let _ = anm.draw_vm(vm);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ContinueMenu, ContinueMenuOutcome, CONTINUE_MENU_LIVES_SPRITE};
    use crate::core::button;
    use crate::gamemanager::{Difficulty, GameState, ShotType};

    fn default_state() -> GameState {
        GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false)
    }

    #[test]
    fn continue_menu_early_exits_match_ascii_manager_cpp() {
        let mut menu = ContinueMenu::new();
        menu.begin();

        let mut practice = default_state();
        practice.practice = true;
        assert_eq!(
            menu.update_continue_menu(0, 0, &mut practice, false, 2, 3, 3, None),
            ContinueMenuOutcome::ResultFromGame
        );

        let mut replay_state = default_state();
        assert_eq!(
            menu.update_continue_menu(0, 0, &mut replay_state, true, 2, 3, 3, None),
            ContinueMenuOutcome::ReplayEnd
        );

        let mut extra = GameState::new(Difficulty::Extra, ShotType::ReimuA, 7, false);
        assert_eq!(
            menu.update_continue_menu(0, 0, &mut extra, false, 2, 3, 3, None),
            ContinueMenuOutcome::ResultFromGame
        );

        let mut exhausted = default_state();
        exhausted.num_retries = 3;
        assert_eq!(
            menu.update_continue_menu(0, 0, &mut exhausted, false, 2, 3, 3, None),
            ContinueMenuOutcome::ResultFromGame
        );
    }

    #[test]
    fn continue_menu_initial_state_and_continue_flow_match_cpp() {
        let mut menu = ContinueMenu::new();
        let mut game = default_state();
        menu.begin();

        // INIT frame 0 initializes the 5 sprites (including the continue-life
        // icon), then `curState += SELECTING_RETURN` lands on state 2 while
        // falling through the SELECTING_CONTINUE body.
        let out = menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 3, None);
        assert_eq!(out, ContinueMenuOutcome::Continue);
        assert_eq!(menu.cur_state, 2);
        assert_eq!(menu.num_frames, 1);
        assert_eq!(menu.menu_sprites[4].active_sprite_id, CONTINUE_MENU_LIVES_SPRITE + 3);
        assert_eq!(menu.menu_sprites[4].pending_interrupt, 1);
        assert_eq!(menu.menu_sprites[2].color, 0xffff_8080);

        // Input is ignored until frame 30 in RETURN selection.
        menu.update_continue_menu(button::TH_BUTTON_UP, 0, &mut game, false, 2, 3, 3, None);
        assert_eq!(menu.cur_state, 2);
        for _ in 0..28 {
            menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 3, None);
        }
        assert_eq!(menu.num_frames, 30);
        menu.update_continue_menu(button::TH_BUTTON_UP, 0, &mut game, false, 2, 3, 3, None);
        assert_eq!(menu.cur_state, 1);
        // Color/offset updates for the newly selected state happen on the next
        // frame (the toggle arm runs the old state's body first).
        menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 3, None);
        assert_eq!(menu.menu_sprites[2].color, 0xffff_8080);
        assert_eq!(menu.menu_sprites[3].color, 0x8080_8080);
        assert_eq!(menu.menu_sprites[2].offset, [-4.0, -4.0, 0.0]);

        // Confirm Continue: all sprites get interrupt 2, then 30 frames later
        // the continue reset runs and GameManager resumes.
        menu.update_continue_menu(button::TH_BUTTON_SHOOT, 0, &mut game, false, 2, 3, 3, None);
        assert_eq!(menu.cur_state, 3);
        assert!(menu.menu_sprites.iter().all(|vm| vm.pending_interrupt == 2));
        game.score = 1_234_560;
        game.power = 64;
        game.bombs = 0;
        game.lives = 0;
        game.graze = 500;
        game.graze_in_stage = 12;
        game.point_items = 80;
        game.point_items_stage = 9;
        game.extends_from_points = 2;
        game.next_extend_points = 125;
        game.cherry = 34_000;
        for _ in 0..29 {
            assert_eq!(
                menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 3, None),
                ContinueMenuOutcome::Continue
            );
        }
        let out = menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 3, None);
        assert_eq!(out, ContinueMenuOutcome::ContinueGame);
        assert_eq!(menu.cur_state, 0);
        assert_eq!(menu.num_frames, 0);
        assert!(menu.menu_sprites.iter().all(|vm| !vm.visible));
        assert_eq!(game.num_retries, 1);
        assert_eq!(game.score, 10);
        assert_eq!(game.lives, 2);
        assert_eq!(game.bombs, 3);
        assert_eq!(game.power, 0);
        assert_eq!(game.graze_in_stage, 0);
        assert_eq!(game.point_items, 0);
        assert_eq!(game.point_items_stage, 0);
        assert_eq!(game.extends_from_points, 0);
        assert_eq!(game.next_extend_points, 50);
        assert_eq!(game.cherry, 0);
        // `grazeInTotal` is preserved by the C++ continue path.
        assert_eq!(game.graze, 500);
    }

    #[test]
    fn continue_menu_return_to_title_transition_takes_20_frames() {
        let mut menu = ContinueMenu::new();
        let mut game = default_state();
        menu.begin();
        menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 4, None);
        for _ in 0..29 {
            menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 4, None);
        }
        // The initial state after INIT is SELECTING_RETURN, so confirming
        // after the 30-frame delay chooses Return to Title.
        menu.update_continue_menu(button::TH_BUTTON_SHOOT, 0, &mut game, false, 2, 3, 4, None);
        assert_eq!(menu.cur_state, 4);
        for _ in 0..19 {
            assert_eq!(
                menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 4, None),
                ContinueMenuOutcome::Continue
            );
        }
        assert_eq!(
            menu.update_continue_menu(0, 0, &mut game, false, 2, 3, 4, None),
            ContinueMenuOutcome::ResultFromGame
        );
        assert_eq!(menu.cur_state, 0);
        assert_eq!(menu.num_frames, 0);
        assert!(menu.menu_sprites.iter().all(|vm| !vm.visible));
        assert_eq!(game.num_retries, 0);
    }
}
