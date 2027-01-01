//! `Cirno-Labs/th07/src/player.cpp` / `player.h`: Reimu, Marisa and Sakuya
//! with real `player00/01/02.anm` & `etama.anm` sprites, shots and bombs.
//! The 3D `Stage` (`.std` background) lives in top-level `src/stage.rs`.

pub mod shots;
pub mod sht_parser;

pub use crate::bomb::{ActiveBombState, BombSpec};
pub use sht_parser::{ShtFile, ShtHeader};
pub use shots::{
    BombCancelRegion, BombDamageRegion, OptionState, PlayerBullet, PlayerBulletTimer, ShtEntryKey,
    MAX_BULLET_HISTORY, MAX_PLAYER_BULLETS,
};

use crate::spriteengine::{draw_solid_rect, global_anm, AnmManager, AnmVm};
use crate::stage;
use crate::core::button;
use crate::gamemanager::{GameState, ItemKind, ShotType};
use crate::sound::{global_sound, sfx};
use crate::gui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};
pub use crate::stage::Stage;
pub use crate::stage::std_parser::StdFile;

/// `enum PlayerState` (`Player.hpp:15-22`).
#[repr(i8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerState {
    Alive = 0,
    Spawning = 1,
    Dead = 2,
    Invulnerable = 3,
    Border = 4,
}

/// `enum BorderState` (`Player.hpp:52-57`).
#[repr(i8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderState {
    None = 0,
    Active = 1,
    Ready = 2,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub x: f32,
    pub y: f32,
    /// Playfield-local player coordinates matching C++ `Player::position`
    /// (`0..384`, `0..448`), kept in sync with screen-space `(x, y)` so
    /// movement and shot spawning preserve exact local-space IEEE-754 rounding.
    pub(crate) local_x: f32,
    pub(crate) local_y: f32,
    /// Cached player collision box centre (`hitboxMin/Max`, `grazeTestMin/Max`)
    /// used while `playerState == Spawning`: C++ only refreshes these boxes in
    /// `HandleInput`, which is skipped for Dead/Spawning, so they stay at the
    /// old death position until the respawn invulnerability ends.
    pub respawn_hitbox_center: [f32; 2],
    pub(crate) local_respawn_hitbox_center: [f32; 2],
    /// `Player::pos.z` (0.49 normally, 0.2 after the death respawn reset).
    pub z: f32,
    pub focused: bool,
    pub move_dir: i8,
    pub anim_tick: i32,
    pub invuln_timer: i32,
    pub invuln_timer_sub: f32,
    pub invuln_timer_prev: i32,
    pub bomb_timer: i32,
    pub active_bomb: Option<ActiveBombState>,
    /// `Player::isBombing` (`Player.hpp:245`): true for normal bombs, cleared
    /// by Sakuya B focused (`BombSakuyaBCalcFocus`) even while `bombInfo.isInUse`.
    pub is_bombing: bool,
    /// `g_Supervisor.effectiveFramerateMultiplier` sampled before
    /// `Player::OnUpdate` (C++ Player chain priority 8 runs before EnemyManager 10).
    pub effective_framerate_multiplier: f32,
    pub deathbomb_timer: i32,
    pub anm_key: String,
    pub player_state: PlayerState,
    pub border_state: BorderState,
    /// `Player::borderTimer` current (set to 540 on activation, kept constant
    /// while `invulnerabilityTimer` counts down for the cherry+ ratio).
    pub border_timer: i32,
    pub border_effect: Option<usize>,
    pub respawn_timer: i32,
    pub border_invulnerability_time: i32,
    pub bullet_grace_period: i32,
    pub player_vm: AnmVm,
    pub option_vms: [AnmVm; 2],
    pub previous_horizontal_speed: f32,
    pub previous_vertical_speed: f32,
    pub horizontal_movement_speed_multiplier_during_bomb: f32,
    pub vertical_movement_speed_multiplier_during_bomb: f32,
    /// `Player::effect`: attached special effect (e.g. bomb invulnerability).
    pub effect: Option<usize>,
    /// Deferred side effects consumed by `CombatWorld::update`.
    /// Each `MoveRandom` death drop pre-rolls `(target_x, target_y)` during
    /// `UpdateDeath` so its RNG draws precede `Player::UpdateBullets` like C++.
    pub pending_spawn_items: Vec<(ItemKind, f32, f32)>,
    pub pending_activate_all_items: bool,
    pub pending_remove_all_items: bool,
    pub pending_clear_bullets: bool,
    /// `CaptureScore = 0; isCapturing = 0` from `BreakBorder` / `UpdateDeath`.
    pub pending_spellcard_fail: bool,
    pub pending_game_over: bool,
    pub pending_screen_shakes: Vec<(i32, f32, f32)>,
    pub pending_stop_bullet_movement: bool,
    /// Deferred `Gui::ShowBombNamePortrait(sprite, name)` request.
    pub pending_bomb_banner: Option<(i32, String)>,
    /// Deferred `Gui::EndPlayerSpellcard()` request.
    pub pending_end_bomb_banner: bool,
    pub sht_header: Option<ShtHeader>,
    pub sht: Option<ShtFile>,
    pub sht_focus: Option<ShtFile>,
    pub bullets: Vec<PlayerBullet>,
    pub shot_type: ShotType,

    // `Player` option / shot state (`Player.hpp:229-282`).
    pub option_state: OptionState,
    pub option_angle: f32,
    pub focus_movement_timer: i32,
    pub focus_movement_timer_sub: f32,
    pub options_position: [[f32; 2]; 2],
    pub(crate) local_options_position: [[f32; 2]; 2],
    pub focus_effect: Option<usize>,
    pub timers: [PlayerBulletTimer; 3],
    pub fire_bullet_timer: i32,
    pub fire_bullet_timer_sub: f32,
    pub fire_bullet_prev: i32,
    pub position_of_last_enemy_hit: [f32; 2],
    pub sakuya_target_position: [f32; 2],
    pub(crate) local_pos_of_last_enemy_hit: [f32; 2],
    pub(crate) local_sakuya_target_position: [f32; 2],
    pub targeting_enemy: bool,
    pub bomb_damage_regions: [BombDamageRegion; 112],
    pub bomb_cancel_regions: [BombCancelRegion; 96],
    pub item_type: i32,
    pub bomb_particle_time: u8,
    pub next_bullet_uid: u64,
}

/// `Player.cpp:1966-1984` / `Player.cpp:2314-2332`: `ZunColor` queued into
/// `g_Stage.SmoothBlendColor` while the Supernatural Border is active.
fn border_stage_blend_color(invuln_timer: i32) -> u32 {
    let gray = if invuln_timer >= 510 {
        128 - (540 - invuln_timer) * 80 / 30
    } else if invuln_timer < 30 {
        128 - invuln_timer * 80 / 30
    } else {
        48
    };
    let gray = gray.clamp(0, 255) as u32;
    (128u32 << 24) | (gray << 16) | (gray << 8) | gray
}

impl Default for Player {
    fn default() -> Self {
        Self::new(ShotType::ReimuA)
    }
}

fn make_player_vm(
    anm_key: &str,
    script_id: u32,
    mgr: Option<&AnmManager>,
) -> AnmVm {
    let mut vm = AnmVm::with_script(anm_key, script_id);
    vm.visible = false;
    if let Some(mgr) = mgr {
        vm.tick(mgr);
    }
    vm
}

impl Player {
    /// `Player::AngleFrom` (`player.cpp`): angle from `pos` to the player;
    /// zero distance returns pi/2.
    #[must_use]
    pub fn angle_from(&self, pos: [f32; 2]) -> f32 {
        let x = self.x - pos[0];
        let y = self.y - pos[1];
        if x == 0.0 && y == 0.0 {
            return 1.570_796_4;
        }
        y.atan2(x)
    }

    #[must_use]
    pub(crate) fn local_xy(&self) -> [f32; 2] {
        let lx = if (self.x - (PLAYFIELD_X + self.local_x)).abs() > 1e-3 {
            self.x - PLAYFIELD_X
        } else {
            self.local_x
        };
        let ly = if (self.y - (PLAYFIELD_Y + self.local_y)).abs() > 1e-3 {
            self.y - PLAYFIELD_Y
        } else {
            self.local_y
        };
        [lx, ly]
    }

    #[must_use]
    pub(crate) fn angle_from_local(&self, local_pos: [f32; 2]) -> f32 {
        let [px, py] = self.local_xy();
        let x = px - local_pos[0];
        let y = py - local_pos[1];
        if x == 0.0 && y == 0.0 {
            return 1.570_796_4;
        }
        y.atan2(x)
    }

    #[must_use]
    pub fn new(shot_type: ShotType) -> Self {
        let anm_key = match shot_type {
            ShotType::ReimuA | ShotType::ReimuB => "player00.anm",
            ShotType::MarisaA | ShotType::MarisaB => "player01.anm",
            ShotType::SakuyaA | ShotType::SakuyaB => "player02.anm",
        }
        .to_owned();

        if let Ok(mut anm) = global_anm().lock() {
            let _ = anm.load_anm(&anm_key);
            let _ = anm.load_anm("etama.anm");
        }

        let sht = crate::assets::read_game_file(sht_parser::SHOOTER_FILES[shot_type as usize])
            .ok()
            .and_then(|bytes| ShtFile::parse(&bytes).ok());
        let sht_focus = crate::assets::read_game_file(
            sht_parser::SHOOTER_FILES_FOCUS[shot_type as usize],
        )
        .ok()
        .and_then(|bytes| ShtFile::parse(&bytes).ok());
        let sht_header = sht.as_ref().map(|file| file.header.clone());
        let respawn_timer = sht_header.as_ref().map_or(15, |h| h.initial_respawn_timer);
        let local_x = PLAYFIELD_W * 0.5;
        let local_y = PLAYFIELD_H - 64.0;
        let x = PLAYFIELD_X + local_x;
        let y = PLAYFIELD_Y + local_y;
        let (player_vm, option_vms) = {
            let guard = global_anm().lock().ok();
            let mgr = guard.as_deref();
            (
                make_player_vm(&anm_key, 0, mgr),
                [
                    make_player_vm(&anm_key, 128, mgr),
                    make_player_vm(&anm_key, 129, mgr),
                ],
            )
        };

        Self {
            x,
            y,
            local_x,
            local_y,
            respawn_hitbox_center: [x, y],
            local_respawn_hitbox_center: [local_x, local_y],
            z: 0.49,
            focused: false,
            move_dir: 0,
            anim_tick: 0,
            invuln_timer: 120,
            invuln_timer_sub: 0.0,
            invuln_timer_prev: -999,
            bomb_timer: 0,
            active_bomb: None,
            is_bombing: false,
            effective_framerate_multiplier: 1.0,
            deathbomb_timer: 0,
            anm_key,
            player_state: PlayerState::Spawning,
            border_state: BorderState::None,
            border_timer: 0,
            border_effect: None,
            respawn_timer,
            border_invulnerability_time: 0,
            bullet_grace_period: 0,
            player_vm,
            option_vms,
            previous_horizontal_speed: 0.0,
            previous_vertical_speed: 0.0,
            horizontal_movement_speed_multiplier_during_bomb: 1.0,
            vertical_movement_speed_multiplier_during_bomb: 1.0,
            effect: None,
            pending_spawn_items: Vec::new(),
            pending_activate_all_items: false,
            pending_remove_all_items: false,
            pending_clear_bullets: false,
            pending_spellcard_fail: false,
            pending_game_over: false,
            pending_screen_shakes: Vec::new(),
            pending_stop_bullet_movement: false,
            pending_bomb_banner: None,
            pending_end_bomb_banner: false,
            sht_header,
            sht,
            sht_focus,
            bullets: Vec::with_capacity(128),
            shot_type,
            option_state: OptionState::Unfocused,
            option_angle: -std::f32::consts::FRAC_PI_2,
            focus_movement_timer: 0,
            focus_movement_timer_sub: 0.0,
            options_position: [[x, y], [x, y]],
            local_options_position: [[local_x, local_y], [local_x, local_y]],
            focus_effect: None,
            timers: [
                PlayerBulletTimer::default(),
                PlayerBulletTimer::default(),
                PlayerBulletTimer::default(),
            ],
            fire_bullet_timer: -1,
            fire_bullet_timer_sub: 0.0,
            fire_bullet_prev: -999,
            position_of_last_enemy_hit: [-999.0, -999.0],
            sakuya_target_position: [-999.0, -999.0],
            local_pos_of_last_enemy_hit: [-999.0, -999.0],
            local_sakuya_target_position: [-999.0, -999.0],
            targeting_enemy: false,
            bomb_damage_regions: [BombDamageRegion::default(); 112],
            bomb_cancel_regions: [BombCancelRegion::default(); 96],
            item_type: 6,
            bomb_particle_time: 0,
            next_bullet_uid: 0,
        }
    }

    /// Resets per-stage shot/timer state, matching `Player::AddedCallback`'s
    /// fresh `PlayerBullet[96]` table and `fireBulletTimer = -1`.
    pub fn reset_stage_shots(&mut self) {
        // `Player::RegisterChain` memsets the player and `Player::AddedCallback`
        // re-centers it at `(384/2, 448-64)` in playfield-local coordinates.
        self.local_x = PLAYFIELD_W * 0.5;
        self.local_y = PLAYFIELD_H - 64.0;
        self.x = PLAYFIELD_X + self.local_x;
        self.y = PLAYFIELD_Y + self.local_y;
        self.local_options_position = [[self.local_x, self.local_y], [self.local_x, self.local_y]];
        self.respawn_hitbox_center = [self.x, self.y];
        self.local_respawn_hitbox_center = [self.local_x, self.local_y];
        self.z = 0.49;
        self.focused = false;
        self.move_dir = 0;
        self.anim_tick = 0;
        self.bomb_timer = 0;
        self.active_bomb = None;
        self.is_bombing = false;
        self.effective_framerate_multiplier = 1.0;
        self.deathbomb_timer = 0;
        self.pending_bomb_banner = None;
        self.pending_end_bomb_banner = false;
        self.bullets.clear();
        self.fire_bullet_timer = -1;
        self.fire_bullet_timer_sub = 0.0;
        self.fire_bullet_prev = -999;
        self.timers = [
            PlayerBulletTimer::default(),
            PlayerBulletTimer::default(),
            PlayerBulletTimer::default(),
        ];
        self.focus_effect = None;
        self.option_angle = -std::f32::consts::FRAC_PI_2;
        self.option_state = OptionState::Unfocused;
        self.focus_movement_timer = 0;
        self.focus_movement_timer_sub = 0.0;
        self.options_position = [[self.x, self.y], [self.x, self.y]];
        self.position_of_last_enemy_hit = [-999.0, -999.0];
        self.sakuya_target_position = [-999.0, -999.0];
        self.local_pos_of_last_enemy_hit = [-999.0, -999.0];
        self.local_sakuya_target_position = [-999.0, -999.0];
        self.targeting_enemy = false;
        self.bomb_particle_time = 0;
        self.player_state = PlayerState::Spawning;
        self.border_state = BorderState::None;
        self.border_timer = 0;
        self.border_effect = None;
        self.respawn_timer = self
            .sht_header
            .as_ref()
            .map_or(15, |h| h.initial_respawn_timer);
        self.border_invulnerability_time = 0;
        self.bullet_grace_period = 0;
        self.set_invuln_timer(120);
        self.previous_horizontal_speed = 0.0;
        self.previous_vertical_speed = 0.0;
        {
            let guard = global_anm().lock().ok();
            let mgr = guard.as_deref();
            self.player_vm = make_player_vm(&self.anm_key, 0, mgr);
            self.option_vms = [
                make_player_vm(&self.anm_key, 128, mgr),
                make_player_vm(&self.anm_key, 129, mgr),
            ];
        }
        self.pending_spawn_items.clear();
        self.pending_activate_all_items = false;
        self.pending_remove_all_items = false;
        self.pending_clear_bullets = false;
        self.pending_spellcard_fail = false;
        self.pending_game_over = false;
        self.pending_screen_shakes.clear();
        self.pending_stop_bullet_movement = false;
        self.horizontal_movement_speed_multiplier_during_bomb = 1.0;
        self.vertical_movement_speed_multiplier_during_bomb = 1.0;
        self.effect = None;
        for region in &mut self.bomb_damage_regions {
            *region = BombDamageRegion::default();
        }
        for region in &mut self.bomb_cancel_regions {
            *region = BombCancelRegion::default();
        }
        self.item_type = 6;
        self.init_shot_state();
    }

    /// C++ collision checks call `Die()` only for `PLAYER_STATE_ALIVE` (and
    /// `BreakBorder` for `PLAYER_STATE_BORDER`); invulnerable/dead/spawning
    /// states ignore hits.
    #[must_use]
    pub fn can_be_hit(&self) -> bool {
        matches!(self.player_state, PlayerState::Alive | PlayerState::Border)
    }

    /// `g_Player.bombInfo.isInUse` equivalent (distinct from `isBombing`).
    #[must_use]
    pub fn is_bomb_in_use(&self) -> bool {
        self.active_bomb.is_some() || self.bomb_timer > 0
    }

    /// `Player::Die` (`player.cpp:1070-1079`): rerolls checksum keys, sets the
    /// DEAD state and leaves the respawn/death animation countdown to `update_death`.
    pub fn die(&mut self) {
        crate::core::global::with_rng(|rng| self.die_with_rng(rng));
    }

    /// Sets `Player::stateTimer` (`Timer::Set(frames)`), clearing fractional
    /// state and setting `previous = -999` so `HasTicked()` is true.
    pub fn set_invuln_timer(&mut self, value: i32) {
        self.invuln_timer = value;
        self.invuln_timer_sub = 0.0;
        self.invuln_timer_prev = -999;
    }

    /// `Player::stateTimer.HasTicked()` (`player.cpp:749`).
    #[must_use]
    pub fn state_timer_has_ticked(&self) -> bool {
        self.invuln_timer != self.invuln_timer_prev
    }

    /// `Player::Die` using the caller's live `Rng` (e.g. `CombatWorld::rng`) so
    /// checksum-key and death-effect draws happen immediately in `g_Rng` order
    /// (`player.cpp:1070-1079`).
    pub fn die_with_rng(&mut self, rng: &mut crate::unsorted::Rng) {
        self.die_with_rng_and_mgr(&GameState::default(), None, rng);
    }

    /// `Player::Die` (`player.cpp:1070-1079`) with optional borrowed `AnmManager`
    /// so callers already holding the global ANM lock (combat collision loops)
    /// spawn reserved Effect 12 + 16x Effect 6 immediately without deferring
    /// their 32 `g_Rng` draws to later in the frame.
    pub fn die_with_rng_and_mgr(
        &mut self,
        state: &GameState,
        mgr: Option<&AnmManager>,
        rng: &mut crate::unsorted::Rng,
    ) {
        GameState::reroll_checksum_keys_rng(rng);
        let pos = [self.x - PLAYFIELD_X, self.y - PLAYFIELD_Y, 0.0];
        let (cam_pos, cam_look) = stage::global_camera();
        let ctx = crate::effect::EffectCtx {
            cam_pos,
            cam_look,
            player_pos: pos,
            cherry: state.cherry,
            cherry_max: state.cherry_max,
        };
        let guard = if mgr.is_none() {
            global_anm().lock().ok()
        } else {
            None
        };
        let mgr_ref = mgr.or(guard.as_deref());
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            fx.spawn_reserved_effect(12, pos, 3, 1, 0xff40_40ff, rng, &ctx, mgr_ref);
            fx.spawn_effect(6, pos, 16, 0xffff_ffff, rng, &ctx, mgr_ref);
        }
        self.player_state = PlayerState::Dead;
        self.set_invuln_timer(0);
        self.player_vm.color = 0xffff_ffff;
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(sfx::PICHUN);
        }
    }

    /// `Player::StopBombState` / `BreakBorder` (`player.cpp:1923-1970`).
    pub fn break_border(&mut self, state: &mut GameState, manual_bomb: bool) {
        crate::core::global::with_rng(|rng| {
            self.break_border_with_rng(state, manual_bomb, None, rng);
        });
    }

    /// `Player::StopBombState` (`player.cpp:1923-1970`) using the caller's live
    /// `Rng` and optional borrowed `AnmManager`, immediately spawning reserved
    /// Effect 28 and 32x Effect 29 so `g_Rng` advances at the exact C++ call site.
    pub fn break_border_with_rng(
        &mut self,
        state: &mut GameState,
        manual_bomb: bool,
        mgr: Option<&AnmManager>,
        rng: &mut crate::unsorted::Rng,
    ) {
        if let Some(slot) = self.border_effect.take()
            && let Ok(mut fx) = crate::effect::global_effects().lock()
        {
            fx.clear_effect(slot);
        }
        let pos = [self.x - PLAYFIELD_X, self.y - PLAYFIELD_Y, 0.0];
        let (cam_pos, cam_look) = stage::global_camera();
        let ctx = crate::effect::EffectCtx {
            cam_pos,
            cam_look,
            player_pos: pos,
            cherry: state.cherry,
            cherry_max: state.cherry_max,
        };
        let guard = if mgr.is_none() {
            global_anm().lock().ok()
        } else {
            None
        };
        let mgr_ref = mgr.or(guard.as_deref());
        let effect_slot = if let Ok(mut fx) = crate::effect::global_effects().lock() {
            let slot = fx.spawn_reserved_effect(
                28,
                pos,
                4,
                1,
                0xffff_ffff,
                rng,
                &ctx,
                mgr_ref,
            );
            if let Some(slot) = slot
                && let Some(effect) = fx.effect_mut(slot)
            {
                let vm = &mut effect.vm;
                vm.interp_start[4] = 0;
                vm.interp_end[4] = 30;
                vm.interp_ease[4] = 0;
                vm.scale_interp_initial = [1.0 / 16.0, 1.0 / 16.0];
                vm.scale_interp_final = [1.3, 1.3];
                vm.interp_start[2] = 0;
                vm.interp_end[2] = 30;
                vm.interp_ease[2] = 1;
                let alpha = (vm.color >> 24) & 0xff;
                vm.color_interp_initial = (vm.color & 0x00ff_ffff) | (alpha << 24);
                vm.color_interp_final = vm.color & 0x00ff_ffff;
                vm.vars_i[0] = 30;
            }
            for i in 0..32 {
                let angle = -std::f32::consts::PI
                    + i as f32 * std::f32::consts::PI / 16.0;
                if let Some(slot) = fx.spawn_effect(
                    29,
                    pos,
                    1,
                    0xffff_ffff,
                    rng,
                    &ctx,
                    mgr_ref,
                ) && let Some(effect) = fx.effect_mut(slot)
                {
                    effect.direction = [angle.cos(), angle.sin(), 0.0];
                }
            }
            slot
        } else {
            None
        };
        self.border_effect = effect_slot;
        self.border_state = BorderState::None;
        self.border_timer = 0;
        self.player_state = PlayerState::Invulnerable;
        self.set_invuln_timer(40);
        self.border_invulnerability_time = 40;
        state.replay_event_flags |= crate::replay::replay_event::BORDER_BROKEN;
        state.border_timer = 0;
        state.cherry_plus = 0;
        self.pending_spellcard_fail = true;
        // `SpawnCancelRegionCircle(&this->pos, 32.0f, 16.0f, 50, 8)`
        let [plx, ply] = self.local_xy();
        self.spawn_cancel_region_circle_local(plx, ply, 32.0, 16.0, 50, 8);
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(sfx::BOMB_MARISA_A_FOCUS);
            snd.play_sfx(sfx::BORDER_BREAK);
        }
        if manual_bomb {
            self.pending_remove_all_items = true;
        }
    }

    /// `Player::ActivateBorder` (`Player.cpp:2078-2128`).
    ///
    /// `mgr` lets callers already holding the global `AnmManager` lock (the
    /// combat update) spawn the border effect without re-entering the mutex.
    fn activate_border_with_rng(
        &mut self,
        state: &mut GameState,
        mgr: Option<&AnmManager>,
        rng: &mut crate::unsorted::Rng,
    ) {
        if let Some(slot) = self.border_effect.take()
            && let Ok(mut fx) = crate::effect::global_effects().lock() {
                fx.clear_effect(slot);
            }
        if let Some(slot) = self.effect.take()
            && let Ok(mut fx) = crate::effect::global_effects().lock() {
                fx.clear_effect(slot);
            }
        self.border_state = BorderState::Active;
        self.player_state = PlayerState::Border;
        state.replay_event_flags |= crate::replay::replay_event::BORDER_ACTIVATED;
        // `Player::ActivateBorder` (`Player.cpp:2103-2104`): both timers are
        // reset to the fixed 540-frame duration.
        self.border_timer = crate::gamemanager::BORDER_DURATION_FRAMES;
        self.set_invuln_timer(self.border_timer);
        state.border_timer = self.border_timer;
        state.pending_status_popup = Some((0, 2));
        let pos = [self.x - PLAYFIELD_X, self.y - PLAYFIELD_Y];
        let (cam_pos, cam_look) = stage::global_camera();
        let ctx = crate::effect::EffectCtx {
            cam_pos,
            cam_look,
            player_pos: [pos[0], pos[1], 0.0],
            cherry: state.cherry,
            cherry_max: state.cherry_max,
        };
        let guard = if mgr.is_none() {
            global_anm().lock().ok()
        } else {
            None
        };
        let mgr_ref = mgr.or(guard.as_deref());
        let slot = if let Ok(mut fx) = crate::effect::global_effects().lock() {
            let slot = fx.spawn_reserved_effect(
                28,
                [pos[0], pos[1], 0.0],
                4,
                0,
                0xffff_ffff,
                rng,
                &ctx,
                mgr_ref,
            );
            if let Some(slot) = slot
                && let Some(effect) = fx.effect_mut(slot) {
                    let vm = &mut effect.vm;
                    vm.interp_start[4] = 0;
                    vm.interp_end[4] = self.invuln_timer;
                    vm.interp_ease[4] = 0;
                    vm.scale_interp_initial = [1.0, 1.0];
                    vm.scale_interp_final = [0.25, 0.25];
                    vm.vars_i[0] = self.invuln_timer;
                    vm.angle_vel[2] *= -1.0;
                }
            slot
        } else {
            None
        };
        self.border_effect = slot;
        // `Player.cpp:2129-2130`: both activation samples play on actual
        // activation, after deferred `BORDER_READY` has resolved.
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(sfx::BORDER_ACTIVATE);
            snd.play_sfx(sfx::BORDER_ACTIVATE2);
        }
    }

    /// `Player::BreakBorderNaturally` (`Player.cpp:1973-2025`).
    pub fn break_border_naturally(&mut self, state: &mut GameState) {
        state.increase_cherry_max(10_000);
        state.increase_cherry(10_000);
        let cherry_diff = state.cherry.saturating_mul(10);
        state.add_score_tag(cherry_diff.max(0) as u64, "border_break");
        state.pending_status_popup = Some((cherry_diff, 4));
        state.cherry_plus = 0;
        if let Ok(snd) = global_sound().lock() {
            snd.play_sfx(sfx::BORDER_BREAK);
        }
        if self.player_state == PlayerState::Spawning {
            self.player_vm.scale = [1.0, 1.0];
            self.player_vm.color = 0xffff_ffff;
            self.player_vm.additive = false;
            self.player_vm.blend_mode = 0;
            self.set_invuln_timer(240);
            self.respawn_timer = self
                .sht_header
                .as_ref()
                .map_or(15, |h| h.initial_respawn_timer);
        }
        self.player_state = PlayerState::Invulnerable;
        self.set_invuln_timer(40);
        self.border_invulnerability_time = 40;
        self.border_state = BorderState::None;
        self.border_timer = 0;
        state.border_timer = 0;
        if let Some(slot) = self.border_effect.take()
            && let Ok(mut fx) = crate::effect::global_effects().lock() {
                fx.clear_effect(slot);
            }
    }

    /// `Player::ActivateBorder` deferral rules (`Player.cpp:2081-2101`):
    /// a running bomb, active dialogue, spawning/invulnerable state, or a
    /// pending death respawn defers activation to `BORDER_READY`; a dead
    /// player with a nonzero respawn timer breaks the queued Border instead.
    pub(crate) fn try_activate_border(&mut self, state: &mut GameState, msg_active: bool) {
        self.try_activate_border_with_mgr(state, msg_active, None);
    }

    pub(crate) fn try_activate_border_with_mgr(
        &mut self,
        state: &mut GameState,
        msg_active: bool,
        mgr: Option<&AnmManager>,
    ) {
        crate::core::global::with_rng(|rng| {
            self.try_activate_border_with_rng(state, msg_active, mgr, rng);
        });
    }

    pub(crate) fn try_activate_border_with_rng(
        &mut self,
        state: &mut GameState,
        msg_active: bool,
        mgr: Option<&AnmManager>,
        rng: &mut crate::unsorted::Rng,
    ) {
        if self.is_bomb_in_use() || msg_active {
            self.border_state = BorderState::Ready;
            return;
        }
        match self.player_state {
            PlayerState::Spawning | PlayerState::Invulnerable => {
                self.border_state = BorderState::Ready;
            }
            PlayerState::Dead => {
                if self.respawn_timer != 0 {
                    self.break_border_with_rng(state, false, mgr, rng);
                } else {
                    self.border_state = BorderState::Ready;
                }
            }
            _ => self.activate_border_with_rng(state, mgr, rng),
        }
    }

    fn sync_border_state(&mut self, state: &mut GameState, msg_active: bool) {
        if state.border_timer > 0 {
            if matches!(self.border_state, BorderState::None | BorderState::Ready) {
                self.try_activate_border(state, msg_active);
            }
        } else if self.border_state != BorderState::None
            && self.player_state != PlayerState::Border
        {
            self.border_state = BorderState::None;
            self.border_timer = 0;
        }
    }

    /// `Player::UpdateBorderAndBombState` (`Player.cpp:1667-1753`).
    fn update_border_and_bomb_state(
        &mut self,
        input: u16,
        _prev_input: u16,
        state: &mut GameState,
        msg_active: bool,
    ) -> bool {
        let mut bomb_just_activated = false;
        // `IS_PRESSED_GAME(TH_BUTTON_BOMB)` is a held-input test, not an edge.
        let bomb_held = (input & button::TH_BUTTON_BOMB) != 0;

        if self.border_state != BorderState::None && !self.is_bomb_in_use() && bomb_held {
            self.break_border(state, true);
            self.is_bombing = false;
            return false;
        }

        // `player.cpp:1512-1515`: deferred `bombState == 2` (`Ready`) activates
        // AFTER checking manual Bomb press to break an existing/queued border.
        self.sync_border_state(state, msg_active);

        if self.border_invulnerability_time != 0 {
            self.border_invulnerability_time -= 1;
        }
        if let Some(mut bomb) = self.active_bomb.take() {
            state.cherry = (state.cherry - bomb.cherry_drain_per_frame).max(0);
            let active = {
                let guard = global_anm().lock().ok();
                bomb.calc(self, state, guard.as_deref())
            };
            if active {
                self.bomb_timer = (bomb.duration - bomb.timer + 1).max(1);
                self.active_bomb = Some(bomb);
            } else {
                self.bomb_timer = 0;
            }
        } else {
            self.bomb_timer = 0;
            self.is_bombing = false;
            if bomb_held
                && !msg_active
                && self.respawn_timer != 0
                && state.bombs > 0
                && self.border_invulnerability_time == 0
            {
                state.replay_event_flags |= crate::replay::replay_event::BOMB_USED;
                state.bombs_used += 1;
                state.bombs -= 1;
                crate::core::global::with_rng(|rng| {
                    // `AddBombsUsed(1)` + `AddBombs(-1)` (`player.cpp:1541-1542`).
                    GameState::reroll_checksum_keys_rng(rng);
                    GameState::reroll_checksum_keys_rng(rng);
                });
                self.is_bombing = true;
                state.sub_sub_rank(200);
                let mut bomb = ActiveBombState::start(
                    state.shot_type,
                    self.focused,
                    state.cherry,
                    0,
                    state.difficulty,
                    self.x - PLAYFIELD_X,
                );
                let initial_respawn = self
                    .sht_header
                    .as_ref()
                    .map_or(15, |h| h.initial_respawn_timer);
                self.respawn_timer = (self.respawn_timer + 6).min(initial_respawn);
                bomb_just_activated = true;
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::BOMB);
                }
                let active = {
                    let guard = global_anm().lock().ok();
                    bomb.calc(self, state, guard.as_deref())
                };
                if active {
                    self.bomb_timer = (bomb.duration - bomb.timer + 1).max(1);
                    self.active_bomb = Some(bomb);
                }
            }
        }
        bomb_just_activated
    }

    /// `Player::HandlePlayerInputs` movement/option/shoot-start portion
    /// (`Player.cpp:1264-1420`).
    fn handle_player_inputs(&mut self, input: u16, state: &GameState, msg_active: bool) {
        self.focused = (input & button::TH_BUTTON_FOCUS) != 0;

        // `Player.cpp:1253-1287`: Up overrides Down, and Right overrides Left
        // when opposite directions are held together.
        let left = (input & button::TH_BUTTON_LEFT) != 0;
        let right = (input & button::TH_BUTTON_RIGHT) != 0;
        let up = (input & button::TH_BUTTON_UP) != 0;
        let down = (input & button::TH_BUTTON_DOWN) != 0;
        let mut dx = 0.0f32;
        let mut dy = 0.0f32;
        if up {
            dy = -1.0;
            if left {
                dx = -1.0;
            }
            if right {
                dx = 1.0;
            }
        } else if down {
            dy = 1.0;
            if left {
                dx = -1.0;
            }
            if right {
                dx = 1.0;
            }
        } else {
            if left {
                dx = -1.0;
            }
            if right {
                dx = 1.0;
            }
        }
        self.move_dir = if dx < 0.0 {
            -1
        } else if dx > 0.0 {
            1
        } else {
            0
        };
        let is_diag = dx != 0.0 && dy != 0.0;
        let speed = if let Some(h) = &self.sht_header {
            match (self.focused, is_diag) {
                (false, false) => h.speed,
                (true, false) => h.speed_focus,
                (false, true) => h.speed_diagonal,
                (true, true) => h.speed_diagonal_focus,
            }
        } else {
            let (fast, slow) = state.shot_type.move_speeds();
            let base = if self.focused { slow } else { fast };
            if is_diag {
                base * std::f32::consts::FRAC_1_SQRT_2
            } else {
                base
            }
        };
        let horizontal_velocity = dx * speed;
        let vertical_velocity = dy * speed;
        let mul = self.effective_framerate_multiplier;
        let velocity_x = horizontal_velocity
            * self.horizontal_movement_speed_multiplier_during_bomb
            * mul;
        let velocity_y = vertical_velocity
            * self.vertical_movement_speed_multiplier_during_bomb
            * mul;

        // `Player.cpp:1389-1405`: `playerMovementAreaTopLeftPos (8,16)` size
        // `(368,416)` in playfield-local coordinates. Integrate in local `f32`
        // matching C++ `player->position`, resyncing if a caller mutated `(x, y)`.
        if (self.x - (PLAYFIELD_X + self.local_x)).abs() > 1e-3 {
            self.local_x = self.x - PLAYFIELD_X;
        }
        if (self.y - (PLAYFIELD_Y + self.local_y)).abs() > 1e-3 {
            self.local_y = self.y - PLAYFIELD_Y;
        }
        self.local_x = (self.local_x + velocity_x).clamp(8.0, 8.0 + 368.0);
        self.local_y = (self.local_y + velocity_y).clamp(16.0, 16.0 + 416.0);
        self.x = PLAYFIELD_X + self.local_x;
        self.y = PLAYFIELD_Y + self.local_y;

        // `HandlePlayerInputs`: directional sprite script transitions
        // (`ANM_SCRIPT_PLAYER_MOVING/STOPPING_LEFT/RIGHT`).
        if horizontal_velocity < 0.0 && self.previous_horizontal_speed >= 0.0 {
            self.set_player_anim_script(1);
        } else if horizontal_velocity == 0.0 && self.previous_horizontal_speed < 0.0 {
            self.set_player_anim_script(2);
        }
        if horizontal_velocity > 0.0 && self.previous_horizontal_speed <= 0.0 {
            self.set_player_anim_script(3);
        } else if horizontal_velocity == 0.0 && self.previous_horizontal_speed > 0.0 {
            self.set_player_anim_script(4);
        }
        self.previous_horizontal_speed = horizontal_velocity;
        self.previous_vertical_speed = vertical_velocity;

        // `HandlePlayerInputs`: option placement state machine.
        self.update_options(state);

        // `Player.cpp:1608-1646`: both shoot-timer startup and the rotating
        // option-angle steering are gated on `!g_Gui.HasCurrentMsgIdx()`.
        let shoot_held =
            (input & button::TH_BUTTON_SHOOT) != 0 && !msg_active;
        if shoot_held && !self.focused {
            let pi = std::f32::consts::PI;
            if velocity_x != 0.0 {
                let angle_step = -(velocity_x / 4.0) * pi / 5.0 / 10.0;
                self.option_angle -= angle_step;
                if self.option_angle < -(7.0 * pi / 10.0) {
                    self.option_angle = -(7.0 * pi / 10.0);
                } else if self.option_angle > -(3.0 * pi / 10.0) {
                    self.option_angle = -(3.0 * pi / 10.0);
                }
            } else if (self.option_angle - (-pi / 2.0)).abs() > pi / 100.0 {
                let angle_step = if self.option_angle < -pi / 2.0 {
                    pi / 50.0 * mul
                } else {
                    -pi / 50.0 * mul
                };
                self.option_angle += angle_step;
            } else {
                self.option_angle = -pi / 2.0;
            }
        }
        if shoot_held {
            self.start_fire_bullet_timer();
        }
    }

    /// `Player::UpdateDeath` (`Player.cpp:1756-1868`). Returns `true` when
    /// `OnUpdate` must jump immediately to `Respawn()`.
    fn update_death(&mut self, state: &mut GameState) -> bool {
        if self.respawn_timer != 0 {
            if self.border_state == BorderState::Active {
                self.break_border(state, false);
                return false;
            }
            self.respawn_timer -= 1;
            if self.respawn_timer == 0 {
                state.replay_event_flags |= crate::replay::replay_event::PLAYER_DEATH;
                state.deaths += 1;
                state.power_item_count_for_score = 0;
                self.pending_spellcard_fail = true;
                // `AddDeaths(1)` + power update (`player.cpp:1592-1631`).
                crate::core::global::with_rng(|rng| {
                    GameState::reroll_checksum_keys_rng(rng);
                    GameState::reroll_checksum_keys_rng(rng);
                });
                if state.lives > 0 {
                    if state.power <= 16 {
                        state.power = 0;
                    } else {
                        state.power -= 16;
                    }
                    crate::core::global::with_rng(|rng| {
                        let mut push_drop = |kind: ItemKind| {
                            let tx = PLAYFIELD_X + rng.get_random_f32_in_range(288.0) + 48.0;
                            let ty = PLAYFIELD_Y + rng.get_random_f32_in_range(192.0) - 64.0;
                            self.pending_spawn_items.push((kind, tx, ty));
                        };
                        push_drop(ItemKind::BigPower);
                        for _ in 0..5 {
                            push_drop(ItemKind::Power);
                        }
                    });
                    let cherry_mult = self
                        .sht_header
                        .as_ref()
                        .map_or(1.0 / 3.0, |h| h.cherry_penalty_multiplier);
                    let max_penalty = match self.shot_type {
                        ShotType::SakuyaA | ShotType::SakuyaB => 60_000.0,
                        _ => 100_000.0,
                    };
                    let mut penalty = ((state.cherry as f32) * cherry_mult).min(max_penalty) as i32;
                    penalty -= penalty % 10;
                    state.cherry = (state.cherry - penalty).max(0);
                    self.pending_activate_all_items = true;
                } else {
                    state.power = 0;
                    crate::core::global::with_rng(|rng| {
                        for _ in 0..5 {
                            let tx = PLAYFIELD_X + rng.get_random_f32_in_range(288.0) + 48.0;
                            let ty = PLAYFIELD_Y + rng.get_random_f32_in_range(192.0) - 64.0;
                            self.pending_spawn_items.push((ItemKind::FullPower, tx, ty));
                        }
                    });
                }
                state.sub_sub_rank(1600);
            }
        } else {
            let invuln_scale = self.invuln_timer as f32 / 30.0;
            self.player_vm.scale = [1.0 - invuln_scale, 3.0 * invuln_scale + 1.0];
            let alpha = (255.0 - self.invuln_timer as f32 * 255.0 / 30.0).clamp(0.0, 255.0)
                as u32;
            self.player_vm.color = (alpha << 24) | 0x00ff_ffff;
            self.player_vm.additive = true;
            self.player_vm.blend_mode = 1;
            self.previous_horizontal_speed = 0.0;
            self.previous_vertical_speed = 0.0;
            if self.invuln_timer >= 30 {
                // C++ moves `position` here but leaves `hitboxMin/Max` and
                // `grazeTestMin/Max` at the last `HandleInput` position until
                // Spawning ends and `HandleInput` runs again.
                self.respawn_hitbox_center = [self.x, self.y];
                self.local_respawn_hitbox_center = self.local_xy();
                self.player_state = PlayerState::Spawning;
                self.local_x = PLAYFIELD_W * 0.5;
                self.local_y = PLAYFIELD_H - 64.0;
                self.x = PLAYFIELD_X + self.local_x;
                self.y = PLAYFIELD_Y + self.local_y;
                self.z = 0.2;
                self.set_invuln_timer(0);
                self.player_vm.scale = [3.0, 3.0];
                self.set_player_anim_script(0);
                if state.lives <= 0 {
                    self.pending_game_over = true;
                } else {
                    state.lives -= 1;
                    crate::core::global::with_rng(GameState::reroll_checksum_keys_rng);
                    state.bombs = self.sht_header.as_ref().map_or(
                        state.shot_type.initial_bombs(),
                        |h| h.initial_bombs.round() as i32,
                    );
                    return true;
                }
            }
        }
        false
    }

    /// `Player::Respawn` (`Player.cpp:1870-1894`).
    fn respawn(&mut self) {
        self.bullet_grace_period = 60;
        let invuln_scale = 1.0 - self.invuln_timer as f32 / 30.0;
        self.player_vm.scale = [1.0 - invuln_scale, 2.0 * invuln_scale + 1.0];
        self.player_vm.additive = true;
        self.player_vm.blend_mode = 1;
        let alpha = (self.invuln_timer.max(0) as u32 * 255 / 30).min(255);
        self.player_vm.color = (alpha << 24) | 0x00ff_ffff;
        self.respawn_timer = 0;
        self.vertical_movement_speed_multiplier_during_bomb = 1.0;
        self.horizontal_movement_speed_multiplier_during_bomb = 1.0;
        if self.invuln_timer >= 30 {
            self.player_state = PlayerState::Invulnerable;
            self.player_vm.scale = [1.0, 1.0];
            self.player_vm.color = 0xffff_ffff;
            self.player_vm.additive = false;
            self.player_vm.blend_mode = 0;
            self.set_invuln_timer(240);
            self.respawn_timer = self
                .sht_header
                .as_ref()
                .map_or(15, |h| h.initial_respawn_timer);
        }
    }

    /// `Player::UpdateState` (`Player.cpp:1896-1970`).
    fn update_state(&mut self, state: &mut GameState) {
        if self.bullet_grace_period != 0 {
            self.bullet_grace_period -= 1;
            self.pending_clear_bullets = true;
        }
        if self.player_state == PlayerState::Invulnerable
            && let Some(slot) = self.effect
                && let Ok(mut fx) = crate::effect::global_effects().lock() {
                    fx.set_effect_pos(
                        slot,
                        [self.x - PLAYFIELD_X, self.y - PLAYFIELD_Y, 0.0],
                    );
                }
        let spd = self.effective_framerate_multiplier;
        match self.player_state {
            PlayerState::Invulnerable => {
                self.invuln_timer_prev = self.invuln_timer;
                crate::timer::sub_timer_one(&mut self.invuln_timer, &mut self.invuln_timer_sub, spd);
                if self.invuln_timer <= 0 {
                    if let Some(slot) = self.effect.take()
                        && let Ok(mut fx) = crate::effect::global_effects().lock()
                    {
                        fx.clear_effect(slot);
                    }
                    self.player_state = PlayerState::Alive;
                    self.set_invuln_timer(0);
                    self.player_vm.color = 0xffff_ffff;
                    self.player_vm.scale = [1.0, 1.0];
                    self.player_vm.additive = false;
                    self.player_vm.blend_mode = 0;
                } else if self.invuln_timer % 8 < 2 {
                    self.player_vm.color = 0xff40_4040;
                } else {
                    self.player_vm.color = 0xffff_ffff;
                }
            }
            PlayerState::Border => {
                let total = self.border_timer.max(1);
                state.cherry_plus =
                    (self.invuln_timer.max(0).saturating_mul(50_000)) / total;
                if let Some(slot) = self.border_effect
                    && let Ok(mut fx) = crate::effect::global_effects().lock() {
                        fx.set_effect_pos(
                            slot,
                            [self.x - PLAYFIELD_X, self.y - PLAYFIELD_Y, 0.0],
                        );
                    }
                self.invuln_timer_prev = self.invuln_timer;
                crate::timer::sub_timer_one(&mut self.invuln_timer, &mut self.invuln_timer_sub, spd);
                state.border_timer = self.invuln_timer.max(0);
                if self.invuln_timer <= 0 {
                    self.player_vm.color = 0xffff_ffff;
                    self.break_border_naturally(state);
                } else {
                    if self.invuln_timer % 4 < 2 {
                        self.player_vm.color = 0xffff_0000;
                    } else {
                        self.player_vm.color = 0xffff_ffff;
                    }
                    stage::smooth_blend_color(border_stage_blend_color(self.invuln_timer));
                }
            }
            _ => {
                self.invuln_timer_prev = self.invuln_timer;
                crate::timer::tick_timer(&mut self.invuln_timer, &mut self.invuln_timer_sub, spd);
                if self.player_state == PlayerState::Alive {
                    self.player_vm.color = 0xffff_ffff;
                    self.player_vm.scale = [1.0, 1.0];
                    self.player_vm.additive = false;
                    self.player_vm.blend_mode = 0;
                }
            }
        }
    }

    pub fn update(&mut self, input: u16, prev_input: u16, state: &mut GameState) -> bool {
        self.update_with_msg(input, prev_input, state, false)
    }

    /// `Player::OnUpdate` with `g_Gui.HasCurrentMsgIdx()` visibility: during
    /// an active dialogue the player still moves/ticks and existing shots
    /// update, but `HandlePlayerInputs` refuses to start a new shoot timer or
    /// steer the rotating options and `UpdateBorderAndBombState` refuses to
    /// start a new bomb.
    pub fn update_with_msg(
        &mut self,
        input: u16,
        prev_input: u16,
        state: &mut GameState,
        msg_active: bool,
    ) -> bool {
        self.pending_bomb_banner = None;
        self.pending_end_bomb_banner = false;
        self.anim_tick += 1;

        // `UpdateBombProjectiles` clears all bomb damage-region widths every
        // frame before `UpdateShots` (via PlayerLaser) repopulates them.
        self.clear_bomb_damage_regions();

        let bomb_just_activated =
            self.update_border_and_bomb_state(input, prev_input, state, msg_active);

        if self.player_state == PlayerState::Dead {
            if self.update_death(state) {
                self.respawn();
            }
        } else if self.player_state == PlayerState::Spawning {
            self.respawn();
        }
        self.update_state(state);

        if !matches!(
            self.player_state,
            PlayerState::Dead | PlayerState::Spawning
        ) {
            self.handle_player_inputs(input, state, msg_active);
        }

        // `ExecuteScript(&playerSprite)` + options VMs.
        if let Ok(anm) = global_anm().lock() {
            self.player_vm.tick(&anm);
            if self.option_state != OptionState::Hidden {
                self.option_vms[0].tick(&anm);
                self.option_vms[1].tick(&anm);
            }
        }

        // `UpdateShots` then `UpdateFireBulletTimer`, matching `Player::OnUpdate`.
        self.update_shots_with_msg_flag(msg_active);
        self.update_fire_bullet_timer(state.power);
        self.update_ui();

        bomb_just_activated
    }

    fn spawn_focus_effect(&mut self, state: &GameState) {
        let (cam_pos, cam_look) = stage::global_camera();
        let ctx = crate::effect::EffectCtx {
            cam_pos,
            cam_look,
            player_pos: [
                self.x - PLAYFIELD_X,
                self.y - PLAYFIELD_Y,
                0.0,
            ],
            cherry: state.cherry,
            cherry_max: state.cherry_max,
        };
        let guard = global_anm().lock().ok();
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            self.focus_effect = crate::core::global::with_rng(|rng| {
                fx.spawn_reserved_effect(
                    24,
                    [self.x - PLAYFIELD_X, self.y - PLAYFIELD_Y, 0.0],
                    2,
                    0,
                    0xffff_ffff,
                    rng,
                    &ctx,
                    guard.as_deref(),
                )
            });
        }
    }

    fn interrupt_focus_effect(&mut self) {
        if let Some(slot) = self.focus_effect.take()
            && let Ok(mut fx) = crate::effect::global_effects().lock()
                && let Some(effect) = fx.effect_mut(slot) {
                    effect.vm.pending_interrupt = 1;
                }
    }

    fn set_player_anim_script(&mut self, script_id: u32) {
        let guard = global_anm().lock().ok();
        let mgr = guard.as_deref();
        self.player_vm = make_player_vm(&self.anm_key, script_id, mgr);
    }

    /// `Player::HandlePlayerInputs` option-position/state block
    /// (`Player.cpp:1413-1610`), including Sakuya B's rotating option spread.
    fn update_options(&mut self, state: &GameState) {
        self.local_options_position[0] = [self.local_x, self.local_y];
        self.local_options_position[1] = [self.local_x, self.local_y];
        let focused = self.focused;
        let pi = std::f32::consts::PI;

        if self.shot_type != ShotType::SakuyaB {
            let mut offset_x = 0.0f32;
            let mut offset_y = 0.0f32;
            let mut phase = self.option_state;
            for _ in 0..4 {
                let mut fallthrough = false;
                match phase {
                    OptionState::Hidden => {
                        self.focus_movement_timer = 0;
                        self.focus_movement_timer_sub = 0.0;
                    }
                    OptionState::Unfocused => {
                        offset_x = 24.0;
                        self.focus_movement_timer = 0;
                        self.focus_movement_timer_sub = 0.0;
                        if focused {
                            self.option_state = OptionState::Focusing;
                            self.spawn_focus_effect(state);
                            phase = OptionState::Focusing;
                            fallthrough = true;
                        }
                    }
                    OptionState::Focusing => {
                        crate::timer::tick_timer(
                            &mut self.focus_movement_timer,
                            &mut self.focus_movement_timer_sub,
                            self.effective_framerate_multiplier,
                        );
                        let mut t = (self.focus_movement_timer as f32
                            + self.focus_movement_timer_sub)
                            / 8.0;
                        offset_y = -32.0 + (1.0 - t) * 32.0;
                        t *= t;
                        offset_x = -16.0 * t + 24.0;
                        if self.focus_movement_timer >= 8 {
                            self.option_state = OptionState::Focused;
                        }
                        if !focused {
                            self.option_state = OptionState::Unfocusing;
                            self.focus_movement_timer = 8 - self.focus_movement_timer;
                            self.focus_movement_timer_sub = 0.0;
                            self.interrupt_focus_effect();
                            phase = OptionState::Unfocusing;
                            fallthrough = true;
                        }
                    }
                    OptionState::Focused => {
                        offset_x = 8.0;
                        offset_y = -32.0;
                        self.focus_movement_timer = 0;
                        self.focus_movement_timer_sub = 0.0;
                        if !focused {
                            self.option_state = OptionState::Unfocusing;
                            self.interrupt_focus_effect();
                            phase = OptionState::Unfocusing;
                            fallthrough = true;
                        }
                    }
                    OptionState::Unfocusing => {
                        crate::timer::tick_timer(
                            &mut self.focus_movement_timer,
                            &mut self.focus_movement_timer_sub,
                            self.effective_framerate_multiplier,
                        );
                        let mut t = (self.focus_movement_timer as f32
                            + self.focus_movement_timer_sub)
                            / 8.0;
                        offset_y = -32.0 + 32.0 * t;
                        t *= t;
                        t = 1.0 - t;
                        offset_x = -16.0 * t + 24.0;
                        if self.focus_movement_timer >= 8 {
                            self.option_state = OptionState::Unfocused;
                        }
                        if focused {
                            self.option_state = OptionState::Focusing;
                            self.focus_movement_timer = 8 - self.focus_movement_timer;
                            self.focus_movement_timer_sub = 0.0;
                            self.spawn_focus_effect(state);
                            phase = OptionState::Focusing;
                            fallthrough = true;
                        }
                    }
                }
                if !fallthrough {
                    break;
                }
            }
            self.local_options_position[0][0] -= offset_x;
            self.local_options_position[1][0] += offset_x;
            self.local_options_position[0][1] += offset_y;
            self.local_options_position[1][1] += offset_y;
        } else {
            let mut phase = self.option_state;
            for _ in 0..4 {
                let mut fallthrough = false;
                match phase {
                    OptionState::Hidden => {
                        self.focus_movement_timer = 0;
                        self.focus_movement_timer_sub = 0.0;
                    }
                    OptionState::Unfocused => {
                        let ox = (self.option_angle + pi / 2.0).cos() * 24.0;
                        let oy = (self.option_angle + pi / 2.0).sin() * 24.0;
                        self.focus_movement_timer = 0;
                        self.focus_movement_timer_sub = 0.0;
                        if focused {
                            self.option_state = OptionState::Focusing;
                            self.spawn_focus_effect(state);
                            phase = OptionState::Focusing;
                            fallthrough = true;
                        } else {
                            self.local_options_position[0][0] -= ox;
                            self.local_options_position[1][0] += ox;
                            self.local_options_position[0][1] -= oy;
                            self.local_options_position[1][1] += oy;
                        }
                    }
                    OptionState::Focusing => {
                        if !focused {
                            self.option_state = OptionState::Unfocusing;
                            self.focus_movement_timer = 8 - self.focus_movement_timer;
                            self.focus_movement_timer_sub = 0.0;
                            self.interrupt_focus_effect();
                            phase = OptionState::Unfocusing;
                            fallthrough = true;
                        } else {
                            crate::timer::tick_timer(
                                &mut self.focus_movement_timer,
                                &mut self.focus_movement_timer_sub,
                                self.effective_framerate_multiplier,
                            );
                            let t = (self.focus_movement_timer as f32
                                + self.focus_movement_timer_sub)
                                / 8.0;
                            let ox = (self.option_angle + pi / 2.0).cos() * 24.0;
                            let oy = (self.option_angle + pi / 2.0).sin() * 24.0;
                            let mut tx = (self.option_angle + pi / 14.0).cos() * 24.0;
                            let mut ty = (self.option_angle + pi / 14.0).sin() * 24.0;
                            tx = (tx - ox) * t + ox;
                            ty = (ty - oy) * t + oy;
                            self.local_options_position[1][0] += tx;
                            self.local_options_position[1][1] += ty;
                            tx = (self.option_angle - pi / 14.0).cos() * 24.0;
                            ty = (self.option_angle - pi / 14.0).sin() * 24.0;
                            tx = (tx + ox) * t - ox;
                            ty = (ty + oy) * t - oy;
                            if self.focus_movement_timer >= 8 {
                                self.option_state = OptionState::Focused;
                            }
                            self.local_options_position[0][0] += tx;
                            self.local_options_position[0][1] += ty;
                        }
                    }
                    OptionState::Focused => {
                        self.focus_movement_timer = 0;
                        self.focus_movement_timer_sub = 0.0;
                        if !focused {
                            self.option_state = OptionState::Unfocusing;
                            self.interrupt_focus_effect();
                            phase = OptionState::Unfocusing;
                            fallthrough = true;
                        } else {
                            let tx = (self.option_angle + pi / 14.0).cos() * 24.0;
                            let ty = (self.option_angle + pi / 14.0).sin() * 24.0;
                            self.local_options_position[1][0] += tx;
                            self.local_options_position[1][1] += ty;
                            let tx = (self.option_angle - pi / 14.0).cos() * 24.0;
                            let ty = (self.option_angle - pi / 14.0).sin() * 24.0;
                            self.local_options_position[0][0] += tx;
                            self.local_options_position[0][1] += ty;
                        }
                    }
                    OptionState::Unfocusing => {
                        if focused {
                            self.option_state = OptionState::Focusing;
                            self.focus_movement_timer = 8 - self.focus_movement_timer;
                            self.focus_movement_timer_sub = 0.0;
                            self.spawn_focus_effect(state);
                            phase = OptionState::Focusing;
                            fallthrough = true;
                        } else {
                            crate::timer::tick_timer(
                                &mut self.focus_movement_timer,
                                &mut self.focus_movement_timer_sub,
                                self.effective_framerate_multiplier,
                            );
                            let t = 1.0
                                - (self.focus_movement_timer as f32
                                    + self.focus_movement_timer_sub)
                                    / 8.0;
                            let ox = (self.option_angle + pi / 2.0).cos() * 24.0;
                            let oy = (self.option_angle + pi / 2.0).sin() * 24.0;
                            let mut tx = (self.option_angle + pi / 14.0).cos() * 24.0;
                            let mut ty = (self.option_angle + pi / 14.0).sin() * 24.0;
                            tx = (tx - ox) * t + ox;
                            ty = (ty - oy) * t + oy;
                            self.local_options_position[1][0] += tx;
                            self.local_options_position[1][1] += ty;
                            tx = (self.option_angle - pi / 14.0).cos() * 24.0;
                            ty = (self.option_angle - pi / 14.0).sin() * 24.0;
                            tx = (tx + ox) * t - ox;
                            ty = (ty + oy) * t - oy;
                            if self.focus_movement_timer >= 8 {
                                self.option_state = OptionState::Unfocused;
                            }
                            self.local_options_position[0][0] += tx;
                            self.local_options_position[0][1] += ty;
                        }
                    }
                }
                if !fallthrough {
                    break;
                }
            }
        }
        self.options_position = [
            [
                PLAYFIELD_X + self.local_options_position[0][0],
                PLAYFIELD_Y + self.local_options_position[0][1],
            ],
            [
                PLAYFIELD_X + self.local_options_position[1][0],
                PLAYFIELD_Y + self.local_options_position[1][1],
            ],
        ];
    }

    /// `Player::UpdateUI` resets the homing target positions every frame
    /// (`Player.cpp:2187-2191`); `EnemyManager::OnUpdate` repopulates them
    /// later in the same frame.
    fn update_ui(&mut self) {
        self.position_of_last_enemy_hit = [-999.0, -999.0];
        self.sakuya_target_position = [-999.0, -999.0];
        self.local_pos_of_last_enemy_hit = [-999.0, -999.0];
        self.local_sakuya_target_position = [-999.0, -999.0];
        self.targeting_enemy = false;
    }

    pub fn draw(&self, state: &GameState, frame: i32) {
        self.draw_inner(state, frame, true);
    }

    /// `Player::OnDrawHighPrio`: while `isInContinueMenu` is set, bullets and the
    /// bomb overlay still draw but the player sprite/options are suppressed.
    pub fn draw_in_continue_menu(&self, state: &GameState, frame: i32) {
        self.draw_inner(state, frame, false);
    }

    fn draw_inner(&self, state: &GameState, frame: i32, show_player: bool) {
        let anm_guard = global_anm().lock().ok();

        // Player shots: real `.sht` ANM scripts via `DrawBullets` /
        // `DrawBulletExplosions` + `ShtData::DrawBulletWithTrail`.
        if let Some(anm) = anm_guard.as_ref() {
            let drew_any = self.draw_bullets(anm);
            if !drew_any {
                for b in &self.bullets {
                    if b.bullet_state == 0 {
                        continue;
                    }
                    if b.x < PLAYFIELD_X
                        || b.x > PLAYFIELD_X + PLAYFIELD_W
                        || b.y < PLAYFIELD_Y
                        || b.y > PLAYFIELD_Y + PLAYFIELD_H
                    {
                        continue;
                    }
                    draw_solid_rect(b.x - 3.0, b.y - 8.0, 6.0, 16.0, b.color, true);
                }
            }
        }

        // `BombData::Bomb*Draw`: per-shot bomb projectile VMs.
        if let Some(bomb) = &self.active_bomb
            && let Some(anm) = anm_guard.as_ref() {
                bomb.draw(self, anm);
            }

        // Player sprite VM (`playerSprite` scripts 0..4).
        if show_player {
            let drew_player = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_vm_screen_at(&self.player_vm, self.x, self.y)
            });
            if !drew_player
                && (self.player_vm.color >> 24) > 0
                && self.player_vm.scale[0].abs() > 0.05
                && self.player_vm.scale[1].abs() > 0.05
            {
                let body_col = match state.shot_type {
                    ShotType::ReimuA | ShotType::ReimuB => 0xffee_3344,
                    ShotType::MarisaA | ShotType::MarisaB => 0xffff_dd44,
                    ShotType::SakuyaA | ShotType::SakuyaB => 0xff66_88ee,
                };
                draw_solid_rect(self.x - 9.0, self.y - 14.0, 18.0, 28.0, body_col, false);
            }
        }

        // Player options (`OPTION_HIDDEN` hides them): positions and spread
        // come from `HandlePlayerInputs` (`optionsPosition[0..1]`).
        if show_player
            && self.option_state != OptionState::Hidden
            && matches!(
                self.player_state,
                PlayerState::Alive | PlayerState::Border | PlayerState::Invulnerable
            )
        {
            let opt_rot = frame as f32 * 0.08;
            for (i, pos) in self.options_position.iter().enumerate() {
                let ox = pos[0].clamp(PLAYFIELD_X + 6.0, PLAYFIELD_X + PLAYFIELD_W - 6.0);
                let oy = pos[1].clamp(PLAYFIELD_Y + 6.0, PLAYFIELD_Y + PLAYFIELD_H - 6.0);
                let drew = anm_guard.as_ref().is_some_and(|anm| {
                    anm.draw_vm_screen_at(&self.option_vms[i], ox, oy)
                });
                if !drew {
                    let _ = anm_guard.as_ref().is_some_and(|anm| {
                        anm.draw_sprite(&self.anm_key, 128, ox, oy, 1.0, 1.0, opt_rot, 0xffff_ffff, false)
                    });
                }
            }
        }

        // `Player::OnDrawHighPrio` border dimming (`Player.cpp:2302-2334`).
        if self.player_state == PlayerState::Border && self.invuln_timer > 0 {
            stage::smooth_blend_color(border_stage_blend_color(self.invuln_timer));
        }

        // TH07 signature visible focus hitbox!
        if show_player
            && self.focused
            && !matches!(
                self.player_state,
                PlayerState::Dead | PlayerState::Spawning
            )
        {
            let rot = frame as f32 * 0.06;
            let drew_hb = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_entry_sprite("etama.anm", 1, 22, self.x, self.y, 0.55, 0.55, rot, 0xddff_ffff, true)
            });
            if !drew_hb {
                draw_solid_rect(self.x - 4.0, self.y - 4.0, 8.0, 8.0, 0xffff_4466, false);
                draw_solid_rect(self.x - 2.0, self.y - 2.0, 4.0, 4.0, 0xffff_ffff, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sht_parser::{
        ShtDrawFunc, ShtEntry, ShtFireFunc, ShtHeader, ShtHitFunc, ShtLevel, ShtUpdateFunc,
    };
    use super::*;
    use crate::unsorted::Rng;

    fn entry(
        interval: i16,
        offset: i16,
        damage: i16,
        fire_callback: ShtFireFunc,
        update_callback: ShtUpdateFunc,
    ) -> ShtEntry {
        ShtEntry {
            fire_interval: interval,
            fire_offset: offset,
            offset: [1.0, 2.0],
            hitbox_size: [4.0, 6.0],
            angle: -std::f32::consts::FRAC_PI_2,
            speed: 10.0,
            damage,
            option: 0,
            bullet_state2: 0,
            anm_file_idx: 1024 + 64,
            sound_idx: -1,
            fire_callback,
            update_callback,
            draw_callback: ShtDrawFunc::None,
            hit_callback: ShtHitFunc::None,
        }
    }

    fn header() -> ShtHeader {
        ShtHeader {
            num_levels: 3,
            initial_bombs: 3.0,
            initial_respawn_timer: 120,
            hitbox_radius: 2.0,
            grab_item_radius: 24.0,
            item_collect_speed: 8.0,
            item_collect_radius: 32.0,
            cherry_penalty_multiplier: 1.0 / 3.0,
            poc_y: 116.0,
            speed: 4.0,
            speed_focus: 1.6,
            speed_diagonal: 2.828427,
            speed_diagonal_focus: 1.1313709,
        }
    }

    fn make_sht() -> ShtFile {
        let mut e0 = entry(5, 0, 7, ShtFireFunc::Default, ShtUpdateFunc::None);
        e0.hitbox_size = [4.0, 6.0];
        e0.angle = -std::f32::consts::FRAC_PI_2;
        e0.speed = 10.0;
        ShtFile {
            header: header(),
            levels: vec![
                ShtLevel {
                    entry_offset: 0,
                    required_power: 8,
                    entries: vec![e0],
                },
                ShtLevel {
                    entry_offset: 0,
                    required_power: 16,
                    entries: vec![entry(5, 0, 20, ShtFireFunc::Default, ShtUpdateFunc::None)],
                },
                ShtLevel {
                    entry_offset: 0,
                    required_power: 999,
                    entries: vec![entry(5, 0, 33, ShtFireFunc::Default, ShtUpdateFunc::None)],
                },
            ],
        }
    }

    fn player_with_sht() -> Player {
        let mut p = Player::new(ShotType::ReimuA);
        let sht = make_sht();
        p.sht_header = Some(sht.header.clone());
        p.sht_focus = Some(sht.clone());
        p.sht = Some(sht);
        p
    }

    #[test]
    fn sht_spawn_bullets_selects_level_and_applies_entry_fields() {
        let mut p = player_with_sht();
        p.spawn_bullets(0, 0, None);
        assert_eq!(p.bullets.len(), 1);
        let b = &p.bullets[0];
        assert!((b.x - (p.x + 1.0)).abs() < 1e-4);
        assert!((b.y - (p.y + 2.0)).abs() < 1e-4);
        assert_eq!(b.damage, 7);
        assert_eq!(b.hitbox_size, [4.0, 6.0]);
        assert!((b.vx).abs() < 1e-4);
        assert!((b.vy + 10.0).abs() < 1e-4);
        assert_eq!(b.bullet_state, 1);
        assert_eq!(b.anm_file_idx, 1088);
        assert_eq!(b.vm.script_id, 64);
        assert!(b.vm.z_write_disable);

        // Power 8 selects the next level (required_power 8 is its threshold).
        p.bullets.clear();
        p.spawn_bullets(0, 8, None);
        assert_eq!(p.bullets[0].damage, 20);
        p.bullets.clear();
        p.spawn_bullets(0, 128, None);
        assert_eq!(p.bullets[0].damage, 33);

        // `fireTime % fireInterval == fireOffset` gates Default fire.
        p.bullets.clear();
        p.spawn_bullets(1, 0, None);
        assert!(p.bullets.is_empty());
    }

    #[test]
    fn fire_bullet_timer_resets_after_thirty_frames() {
        let mut p = player_with_sht();
        let mut st = GameState::new(crate::gamemanager::Difficulty::Normal, ShotType::ReimuA, 1, false);
        st.power = 0;
        if let Some(sht) = p.sht.as_mut() {
            sht.levels[0].entries[0].speed = 0.0;
        }
        for _ in 0..30 {
            p.update(button::TH_BUTTON_SHOOT, 0, &mut st);
        }
        assert_eq!(p.bullets.len(), 6, "fires at timers 0,5,10,15,20,25");
        assert_eq!(p.fire_bullet_timer, -1);
        p.update(button::TH_BUTTON_SHOOT, 0, &mut st);
        assert_eq!(p.bullets.len(), 7, "holding shoot restarts timer at 0");
    }

    #[test]
    fn orb_unfocused_keeps_one_persistent_bullet_per_timer() {
        let mut p = player_with_sht();
        let mut orb = entry(10, 0, 3, ShtFireFunc::OrbUnfocused, ShtUpdateFunc::OrbLaser);
        orb.option = 1;
        orb.bullet_state2 = 4;
        orb.hit_callback = ShtHitFunc::SpawnHitParticles;
        if let Some(sht) = p.sht.as_mut() {
            sht.levels[0].entries = vec![orb];
        }
        p.option_state = OptionState::Unfocused;

        p.spawn_bullets(0, 0, None);
        assert_eq!(p.bullets.len(), 1);
        assert!(p.timers[0].bullet_uid.is_some());
        assert_eq!(p.timers[0].timer, 10);
        p.spawn_bullets(0, 0, None);
        assert_eq!(p.bullets.len(), 1, "occupied timer refuses a second orb");
        assert_eq!(p.bullets[0].option_id, 1);
        assert_eq!(p.bullets[0].bullet_state2, 4);
    }

    #[test]
    fn update_shots_culls_bounds_except_orb_states() {
        let mut p = Player::new(ShotType::ReimuA);
        p.bullets.push(PlayerBullet::simple(
            PLAYFIELD_X + 20.0,
            PLAYFIELD_Y - 100.0,
            0.0,
            0.0,
            10,
            false,
        ));
        p.update_shots();
        assert!(p.bullets.is_empty(), "normal shots outside playfield are culled");

        let mut orb = PlayerBullet::simple(
            PLAYFIELD_X + 20.0,
            PLAYFIELD_Y - 100.0,
            0.0,
            0.0,
            10,
            false,
        );
        orb.bullet_state2 = 4;
        p.bullets.push(orb);
        p.update_shots();
        assert_eq!(p.bullets.len(), 1, "state2 4/5 bullets skip bounds culls");
    }

    #[test]
    fn calc_damage_to_enemy_uses_hitbox_rect_and_marks_explosion() {
        let mut p = Player::new(ShotType::ReimuA);
        let mut b = PlayerBullet::simple(100.0, 100.0, 0.0, -8.0, 20, false);
        b.hitbox_size = [10.0, 10.0];
        p.bullets.push(b);
        let mut rng = Rng::new(1);
        let mut hit_by_bomb = 0;

        let miss = p.calc_damage_to_enemy(
            [130.0, 100.0],
            [20.0, 20.0],
            false,
            &mut rng,
            None,
            None,
            &mut hit_by_bomb,
        );
        assert_eq!(miss, 0);
        assert_eq!(p.bullets[0].bullet_state, 1);

        let dmg = p.calc_damage_to_enemy(
            [100.0, 100.0],
            [20.0, 20.0],
            false,
            &mut rng,
            None,
            None,
            &mut hit_by_bomb,
        );
        assert_eq!(dmg, 20);
        assert_eq!(p.bullets[0].bullet_state, 2);
        assert_eq!(p.bullets[0].anm_file_idx, 1088 + 32);
        assert!((p.bullets[0].vy + 1.0).abs() < 1e-4, "velocity is /8 on hit");

        // During a bomb player shot damage is /3 (minimum 1).
        let mut p2 = Player::new(ShotType::ReimuA);
        let b2 = PlayerBullet::simple(100.0, 100.0, 0.0, 0.0, 20, false);
        p2.bullets.push(b2);
        let dmg2 = p2.calc_damage_to_enemy(
            [100.0, 100.0],
            [20.0, 20.0],
            true,
            &mut rng,
            None,
            None,
            &mut hit_by_bomb,
        );
        assert_eq!(dmg2, 6);
    }

    #[test]
    fn movement_selects_player_sprite_scripts_and_option_vms() {
        let mut p = player_with_sht();
        let mut st = GameState::default();
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        assert_eq!(p.player_vm.script_id, 0);
        assert_eq!(p.option_vms[0].script_id, 128);
        assert_eq!(p.option_vms[1].script_id, 129);

        p.update(button::TH_BUTTON_RIGHT, 0, &mut st);
        assert_eq!(p.player_vm.script_id, 3, "moving right script");
        p.update(0, 0, &mut st);
        assert_eq!(p.player_vm.script_id, 4, "stopping right script");
        p.update(button::TH_BUTTON_LEFT, 0, &mut st);
        assert_eq!(p.player_vm.script_id, 1, "moving left script");
        p.update(0, 0, &mut st);
        assert_eq!(p.player_vm.script_id, 2, "stopping left script");
    }

    #[test]
    fn player_death_and_respawn_timers_match_cpp() {
        let mut p = player_with_sht();
        let mut st = GameState {
            power: 32,
            ..GameState::default()
        };
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        assert_eq!(p.z, 0.49, "AddedCallback starts the player at z=0.49");
        p.die();
        assert_eq!(p.player_state, PlayerState::Dead);

        // 15-frame respawnTimer countdown, then penalty items/cherry.
        for _ in 0..15 {
            p.update(0, 0, &mut st);
        }
        assert_eq!(st.power, 16);
        assert_eq!(st.deaths, 1);
        assert_eq!(
            st.replay_event_flags & crate::replay::replay_event::PLAYER_DEATH,
            crate::replay::replay_event::PLAYER_DEATH
        );
        assert_eq!(p.pending_spawn_items.len(), 6);
        assert_eq!(p.pending_spawn_items[0].0, ItemKind::BigPower);
        assert!(p.pending_activate_all_items);
        assert_eq!(p.respawn_timer, 0);

        // The remaining death animation reaches invulnTimer 30, transitions to
        // SPAWNING, spends one life and resets bombs.
        let mut guard = 0;
        while p.player_state == PlayerState::Dead && guard < 100 {
            p.update(0, 0, &mut st);
            guard += 1;
        }
        assert_eq!(p.player_state, PlayerState::Spawning);
        assert_eq!(p.z, 0.2, "UpdateDeath respawn reset sets z=0.2");
        assert_eq!(st.lives, 1);
        assert_eq!(st.bombs, p.sht_header.as_ref().map_or(0, |h| h.initial_bombs.round() as i32));

        // Spawning animates for 30 frames, then becomes 240-frame invulnerable.
        guard = 0;
        while p.player_state == PlayerState::Spawning && guard < 100 {
            p.update(0, 0, &mut st);
            guard += 1;
        }
        assert_eq!(p.player_state, PlayerState::Invulnerable);
        assert_eq!(p.invuln_timer, 239);
        assert_eq!(p.bullet_grace_period, 59);

        for _ in 0..239 {
            p.update(0, 0, &mut st);
        }
        assert_eq!(p.player_state, PlayerState::Alive);
        assert_eq!(p.invuln_timer, 0);
        assert!(p.can_be_hit());
    }

    #[test]
    fn bomb_activation_sets_invulnerable_and_removes_items() {
        let mut p = player_with_sht();
        let mut st = GameState {
            bombs: 3,
            ..GameState::default()
        };
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        let activated = p.update(button::TH_BUTTON_BOMB, 0, &mut st);
        assert!(activated);
        assert_eq!(st.bombs, 2);
        assert_eq!(st.bombs_used, 1);
        assert_eq!(
            st.replay_event_flags & crate::replay::replay_event::BOMB_USED,
            crate::replay::replay_event::BOMB_USED
        );
        assert!(p.active_bomb.is_some());
        assert_eq!(p.player_state, PlayerState::Invulnerable);
        assert!(p.pending_remove_all_items);
        assert_eq!(p.bomb_timer, BombSpec::for_shot(ShotType::ReimuA, false).duration);

        for _ in 0..139 {
            p.update(0, 0, &mut st);
        }
        assert!(p.active_bomb.is_some());
        p.update(0, 0, &mut st);
        assert!(p.active_bomb.is_none());
        assert_eq!(p.bomb_timer, 0);
    }

    #[test]
    fn border_activation_defers_for_dialogue_and_active_bombs() {
        let mut p = player_with_sht();
        let mut st = GameState {
            border_timer: 540,
            ..GameState::default()
        };
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;

        p.update_with_msg(0, 0, &mut st, true);
        assert_eq!(p.border_state, BorderState::Ready);
        assert_eq!(p.player_state, PlayerState::Alive);
        p.update_with_msg(0, 0, &mut st, false);
        assert_eq!(p.border_state, BorderState::Active);
        assert_eq!(p.player_state, PlayerState::Border);

        // A bomb in use also defers the next Border activation.
        let mut p = player_with_sht();
        let mut st = GameState {
            border_timer: 540,
            ..GameState::default()
        };
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        p.bomb_timer = 10;
        p.update(0, 0, &mut st);
        assert_eq!(p.border_state, BorderState::Ready);
        assert_eq!(p.bomb_timer, 0);
        p.update(0, 0, &mut st);
        assert_eq!(p.border_state, BorderState::Active);
    }

    #[test]
    fn dead_player_with_pending_respawn_breaks_queued_border() {
        let mut p = player_with_sht();
        let mut st = GameState {
            border_timer: 540,
            cherry: 10_000,
            ..GameState::default()
        };
        p.player_state = PlayerState::Dead;
        p.respawn_timer = 15;
        p.border_state = BorderState::None;
        p.update(0, 0, &mut st);
        assert_eq!(p.border_state, BorderState::None);
        assert_eq!(st.border_timer, 0);
        assert_eq!(p.player_state, PlayerState::Invulnerable);
        assert_eq!(st.cherry, 10_000);
        assert!(p.border_effect.is_some());
        assert_eq!(
            st.replay_event_flags & crate::replay::replay_event::BORDER_BROKEN,
            crate::replay::replay_event::BORDER_BROKEN
        );
    }

    #[test]
    fn invulnerability_effect_clears_on_expiry_and_respawn_resets_bomb_speed() {
        let mut p = player_with_sht();
        let ctx = crate::effect::EffectCtx {
            cam_pos: [0.0; 3],
            cam_look: [0.0, 0.0, 1.0],
            player_pos: [0.0; 3],
            cherry: 0,
            cherry_max: 50_000,
        };
        let slot = {
            let mut fx = crate::effect::global_effects().lock().expect("effects");
            let mut rng = crate::unsorted::Rng::new(1);
            fx.spawn_reserved_effect(
                25,
                [0.0, 0.0, 0.0],
                3,
                0,
                0xffff_ffff,
                &mut rng,
                &ctx,
                None,
            )
            .expect("special effect slot")
        };
        p.effect = Some(slot);
        p.player_state = PlayerState::Invulnerable;
        p.invuln_timer = 1;
        let mut st = GameState::default();
        p.update(0, 0, &mut st);
        assert_eq!(p.player_state, PlayerState::Alive);
        assert_eq!(p.effect, None);
        assert!(!crate::effect::global_effects()
            .lock()
            .expect("effects")
            .effects[slot]
            .in_use);

        p.horizontal_movement_speed_multiplier_during_bomb = 0.25;
        p.vertical_movement_speed_multiplier_during_bomb = 0.25;
        p.invuln_timer = 30;
        p.respawn();
        assert_eq!(p.horizontal_movement_speed_multiplier_during_bomb, 1.0);
        assert_eq!(p.vertical_movement_speed_multiplier_during_bomb, 1.0);
    }

    #[test]
    fn active_dialogue_blocks_new_bombs_but_still_updates_player() {
        let mut p = player_with_sht();
        let mut st = GameState {
            bombs: 3,
            ..GameState::default()
        };
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        let start_x = p.x;
        let activated = p.update_with_msg(
            button::TH_BUTTON_BOMB | button::TH_BUTTON_RIGHT,
            0,
            &mut st,
            true,
        );
        assert!(!activated);
        assert_eq!(st.bombs, 3);
        assert!(p.active_bomb.is_none());
        assert!(p.x > start_x, "movement still runs while dialogue is active");
    }

    #[test]
    fn active_dialogue_blocks_shooting_and_option_steering() {
        let mut p = player_with_sht();
        let mut st = GameState::default();
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        p.option_angle = 0.0;
        let start_angle = p.option_angle;
        assert_eq!(p.fire_bullet_timer, -1);

        p.update_with_msg(button::TH_BUTTON_SHOOT, 0, &mut st, true);
        assert_eq!(
            p.fire_bullet_timer, -1,
            "shoot held during dialogue must not start the fire timer"
        );
        assert_eq!(
            p.option_angle, start_angle,
            "shoot-held option steering is disabled during dialogue"
        );

        p.update_with_msg(button::TH_BUTTON_SHOOT, 0, &mut st, false);
        assert!(
            p.fire_bullet_timer >= 0,
            "shoot held outside dialogue starts the fire timer"
        );
    }

    #[test]
    fn break_border_sets_invulnerability_and_pending_cancel() {
        let mut p = player_with_sht();
        let mut st = GameState {
            border_timer: 200,
            cherry_plus: 1234,
            ..GameState::default()
        };
        p.player_state = PlayerState::Border;
        p.border_state = BorderState::Active;
        p.break_border(&mut st, true);
        assert_eq!(p.bomb_cancel_regions[0].radius, 32.0);
        assert_eq!(p.bomb_cancel_regions[0].radius_growth, 16.0);
        assert_eq!(p.bomb_cancel_regions[0].lifetime, 50);
        assert_eq!(p.bomb_cancel_regions[0].item_type, 8);
        assert_eq!(p.border_state, BorderState::None);
        assert_eq!(p.player_state, PlayerState::Invulnerable);
        assert_eq!(p.invuln_timer, 40);
        assert_eq!(p.border_invulnerability_time, 40);
        assert_eq!(st.border_timer, 0);
        assert_eq!(st.cherry_plus, 0);
        assert!(p.border_effect.is_some());
        assert!(p.pending_remove_all_items);
        assert_eq!(
            st.replay_event_flags & crate::replay::replay_event::BORDER_BROKEN,
            crate::replay::replay_event::BORDER_BROKEN
        );
    }

    #[test]
    fn border_activates_with_effect_and_breaks_naturally() {
        let mut p = player_with_sht();
        let mut st = GameState {
            cherry: 50_000,
            cherry_max: 50_000,
            border_timer: 540,
            ..GameState::default()
        };
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        p.update(0, 0, &mut st);
        assert_eq!(p.border_state, BorderState::Active);
        assert_eq!(p.player_state, PlayerState::Border);
        assert_eq!(p.border_timer, 540);
        assert_eq!(p.invuln_timer, 539);
        assert_eq!(st.border_timer, 539);
        assert_eq!(st.cherry_plus, 50_000);
        assert_eq!(
            st.replay_event_flags & crate::replay::replay_event::BORDER_ACTIVATED,
            crate::replay::replay_event::BORDER_ACTIVATED
        );
        assert!(p.border_effect.is_some());

        let mut guard = 0;
        while p.border_state == BorderState::Active && guard < 600 {
            p.update(0, 0, &mut st);
            guard += 1;
        }
        assert_eq!(p.border_state, BorderState::None);
        assert_eq!(p.player_state, PlayerState::Invulnerable);
        assert_eq!(p.invuln_timer, 40);
        assert_eq!(p.border_invulnerability_time, 40);
        assert_eq!(st.border_timer, 0);
        assert_eq!(st.cherry_max, 60_000);
        assert_eq!(st.cherry, 60_000);
        assert_eq!(st.score, 600_000);
        assert_eq!(st.cherry_plus, 0);
    }

    #[test]
    fn border_waits_while_player_is_invulnerable() {
        let mut p = player_with_sht();
        let mut st = GameState {
            border_timer: 540,
            ..GameState::default()
        };
        p.player_state = PlayerState::Invulnerable;
        p.invuln_timer = 2;
        p.update(0, 0, &mut st);
        assert_eq!(p.border_state, BorderState::Ready);
        assert_eq!(st.border_timer, 540);
        assert_eq!(p.invuln_timer, 1);
        p.update(0, 0, &mut st);
        assert_eq!(p.player_state, PlayerState::Alive);
        p.update(0, 0, &mut st);
        assert_eq!(p.border_state, BorderState::Active);
        assert_eq!(p.player_state, PlayerState::Border);
        assert!(st.border_timer < 540);
    }

    #[test]
    fn bomb_cancel_regions_grow_expire_and_collide() {
        let mut p = player_with_sht();
        let idx = p.spawn_cancel_region_circle(100.0, 100.0, 32.0, 16.0, 2, 8);
        assert_eq!(idx, 0);
        // First update: lifetime 2 -> 1, radius 32 -> 48.
        p.clear_bomb_damage_regions();
        assert_eq!(p.bomb_cancel_regions[0].lifetime, 1);
        assert_eq!(p.bomb_cancel_regions[0].radius, 48.0);
        assert_eq!(p.calc_bomb_collision([110.0, 100.0], [10.0, 10.0]), 2);
        assert_eq!(p.item_type, 8);
        assert_eq!(p.calc_bomb_collision([160.0, 100.0], [10.0, 10.0]), 0);
        // Second update: lifetime 1 -> 0, radius 48 -> 64 (still active).
        p.clear_bomb_damage_regions();
        assert_eq!(p.bomb_cancel_regions[0].lifetime, 0);
        assert_eq!(p.bomb_cancel_regions[0].radius, 64.0);
        assert_eq!(p.calc_bomb_collision([130.0, 100.0], [10.0, 10.0]), 2);
        // Third update clears the expired region.
        p.clear_bomb_damage_regions();
        assert_eq!(p.bomb_cancel_regions[0].radius, 0.0);
        assert_eq!(p.calc_bomb_collision([110.0, 100.0], [10.0, 10.0]), 0);

        let rect = p.spawn_cancel_region_rect(192.0, 224.0, 62.0, 448.0, 6);
        assert_eq!(rect, 0);
        assert_eq!(p.calc_bomb_collision([192.0, 224.0], [10.0, 10.0]), 2);
        assert_eq!(p.item_type, 6);
        assert_eq!(p.calc_bomb_collision([240.0, 224.0], [10.0, 10.0]), 0);
    }

    #[test]
    fn player_collision_boxes_match_sht_header_and_cpp_rules() {
        let mut p = player_with_sht();
        let mut st = GameState::default();
        let mut rng = Rng::new(123);
        p.player_state = PlayerState::Alive;
        p.x = 100.0;
        p.y = 100.0;

        // ShtHeader: hitboxRadius 2.0 -> half extent 1.0; grabItemRadius 24 -> 12.
        assert_eq!(p.hitbox_half_size(), [1.0, 1.0]);
        assert_eq!(p.graze_half_size(), [12.0, 12.0]);
        // Killbox is the bullet box [4x4] against player box [2x2].
        assert_eq!(p.calc_killbox_collision(&mut st, &mut rng, [95.0, 100.0], [4.0, 4.0]), 0);
        assert_eq!(p.player_state, PlayerState::Alive);
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            for e in &mut fx.effects[..crate::effect::MAX_NORMAL_EFFECTS] {
                e.in_use = false;
            }
        }
        let before_gen = rng.generation_count;
        st.replay_event_flags = 0;
        assert_eq!(p.calc_killbox_collision(&mut st, &mut rng, [102.0, 100.0], [4.0, 4.0]), 1);
        assert_eq!(p.player_state, PlayerState::Dead);
        assert_eq!(
            st.replay_event_flags & crate::replay::replay_event::PLAYER_HIT,
            crate::replay::replay_event::PLAYER_HIT
        );
        // `RerollLifeChecksumKeys` (5 u32 + 3 f32 = 16 u16 draws) +
        // `Player::Die` (`RerollChecksumKeys` = 4 u16 draws + 16x Effect 6
        // `EffectInitDrift` * 2 f32 draws * 2 u16 = 64 u16 draws) = 84.
        assert_eq!(rng.generation_count, before_gen + 84);

        // Graze box is grazeHalf(12) + bulletHalf(2) + 20 = 34 from center.
        let mut p = player_with_sht();
        p.player_state = PlayerState::Alive;
        p.x = 100.0;
        p.y = 100.0;
        assert_eq!(p.check_graze([133.0, 100.0], [4.0, 4.0]), 1);
        assert_eq!(p.check_graze([135.0, 100.0], [4.0, 4.0]), 0);
        p.player_state = PlayerState::Spawning;
        assert_eq!(p.check_graze([100.0, 100.0], [4.0, 4.0]), 0);

        // Bomb regions take priority over the killbox and keep their item type.
        let mut p = player_with_sht();
        p.player_state = PlayerState::Alive;
        p.x = 100.0;
        p.y = 100.0;
        p.spawn_cancel_region_circle(100.0, 100.0, 32.0, 0.0, 5, 8);
        assert_eq!(p.calc_killbox_collision(&mut st, &mut rng, [102.0, 100.0], [4.0, 4.0]), 2);
        assert_eq!(p.item_type, 8);
        assert_eq!(p.player_state, PlayerState::Alive);

        // Border contact breaks the border instead of dying.
        let mut p = player_with_sht();
        p.player_state = PlayerState::Border;
        p.border_state = BorderState::Active;
        p.x = 100.0;
        p.y = 100.0;
        assert_eq!(p.calc_killbox_collision(&mut st, &mut rng, [100.0, 100.0], [4.0, 4.0]), 1);
        assert_eq!(p.player_state, PlayerState::Invulnerable);
        assert!(p.border_effect.is_some());

        // Invulnerable states still consume bullets (HIT) without dying.
        // Move away from the cancel region created by BreakBorder.
        p.player_state = PlayerState::Invulnerable;
        p.x = 200.0;
        p.y = 200.0;
        assert_eq!(p.calc_killbox_collision(&mut st, &mut rng, [200.0, 200.0], [4.0, 4.0]), 1);
        assert_eq!(p.player_state, PlayerState::Invulnerable);
    }

    #[test]
    fn laser_hitbox_rotates_player_and_has_48px_graze_margin() {
        let mut p = player_with_sht();
        let mut st = GameState::default();
        let mut rng = Rng::new(7);
        p.x = 100.0;
        p.y = 150.0;
        p.player_state = PlayerState::Alive;

        // Horizontal beam centered at (150,150): hitbox y = 5 -> 5 px half.
        assert_eq!(
            p.calc_laser_hitbox(&mut st, &mut rng, [150.0, 150.0], [100.0, 10.0], [100.0, 150.0], 0.0, false),
            1
        );
        assert_eq!(p.player_state, PlayerState::Dead);

        // Rotating the player around the laser origin moves them off the beam.
        let mut p = player_with_sht();
        p.player_state = PlayerState::Alive;
        p.x = 150.0;
        p.y = 100.0;
        assert_eq!(
            p.calc_laser_hitbox(&mut st, &mut rng, [150.0, 100.0], [100.0, 10.0], [100.0, 100.0], std::f32::consts::FRAC_PI_2, false),
            0
        );
        assert_eq!(p.player_state, PlayerState::Alive);

        // Graze margin expands the rectangle by 48 px and is gated by canGraze.
        let mut p = player_with_sht();
        p.player_state = PlayerState::Alive;
        p.x = 150.0;
        p.y = 150.0;
        assert_eq!(
            p.calc_laser_hitbox(&mut st, &mut rng, [150.0, 100.0], [100.0, 10.0], [100.0, 100.0], 0.0, false),
            0
        );
        assert_eq!(
            p.calc_laser_hitbox(&mut st, &mut rng, [150.0, 100.0], [100.0, 10.0], [100.0, 100.0], 0.0, true),
            2
        );
    }

    #[test]
    fn player_movement_and_bullets_stay_inside_playfield() {
        let mut p = player_with_sht();
        let mut st = GameState::new(crate::gamemanager::Difficulty::Normal, ShotType::ReimuA, 1, false);
        st.power = 128;
        if let Some(sht) = p.sht.as_mut() {
            sht.levels[2].entries[0].speed = 10.0;
        }

        // Slam left and shoot for 80 frames
        for _ in 0..80 {
            p.update(button::TH_BUTTON_LEFT | button::TH_BUTTON_SHOOT, 0, &mut st);
            assert!(p.x >= PLAYFIELD_X + 8.0 && p.x <= PLAYFIELD_X + 376.0);
            assert!(p.y >= PLAYFIELD_Y + 16.0 && p.y <= PLAYFIELD_Y + 432.0);
            for b in &p.bullets {
                assert!(
                    b.x >= PLAYFIELD_X && b.x <= PLAYFIELD_X + PLAYFIELD_W,
                    "bullet escaped horizontally: {}",
                    b.x
                );
                assert!(
                    b.y >= PLAYFIELD_Y && b.y <= PLAYFIELD_Y + PLAYFIELD_H,
                    "bullet escaped vertically: {}",
                    b.y
                );
            }
        }
    }

    #[test]
    fn dialogue_clamps_persistent_orb_and_laser_shot_timers() {
        for update_callback in [ShtUpdateFunc::OrbLaser, ShtUpdateFunc::PlayerLaser] {
            let mut p = player_with_sht();
            p.option_state = OptionState::Focused;
            p.sht_header = None;
            p.x = PLAYFIELD_X + 192.0;
            p.y = PLAYFIELD_Y + 300.0;
            p.options_position = [[p.x, p.y], [p.x, p.y]];
            let mut b = PlayerBullet {
                active: true,
                bullet_state: 1,
                update_callback,
                timer_idx: 0,
                option_id: 1,
                hitbox_size: [12.0, 12.0],
                timer: 0,
                ..PlayerBullet::default()
            };
            b.uid = 7;
            p.timers[0].timer = 100;
            p.timers[0].bullet_uid = Some(7);
            p.bullets.push(b);
            p.update_shots_with_msg_flag(true);
            assert_eq!(
                p.timers[0].timer, 20,
                "{update_callback:?} must clamp while dialogue is active"
            );
        }
    }

    #[test]
    fn update_shots_scales_velocity_by_effective_framerate_multiplier() {
        let mut p = player_with_sht();
        p.player_state = PlayerState::Alive;
        p.effective_framerate_multiplier = 2.0;
        let b = PlayerBullet::simple(PLAYFIELD_X + 100.0, PLAYFIELD_Y + 100.0, 2.0, -1.0, 10, false);
        p.bullets.push(b);
        p.update_shots_with_mgr(None);
        assert_eq!(p.bullets.len(), 1);
        assert!((p.bullets[0].x - (PLAYFIELD_X + 104.0)).abs() < 1e-4);
        assert!((p.bullets[0].y - (PLAYFIELD_Y + 98.0)).abs() < 1e-4);
    }

    #[test]
    fn held_bomb_chains_after_bomb_end_and_opposite_directions_follow_cpp_priority() {
        let mut p = player_with_sht();
        let mut st = GameState {
            bombs: 3,
            ..GameState::default()
        };
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        assert!(p.update(button::TH_BUTTON_BOMB, 0, &mut st));
        assert_eq!(st.bombs, 2);
        let mut ended = false;
        for _ in 0..600 {
            p.update(button::TH_BUTTON_BOMB, button::TH_BUTTON_BOMB, &mut st);
            if p.active_bomb.is_none() {
                ended = true;
                break;
            }
        }
        assert!(ended, "first bomb finishes");
        assert_eq!(st.bombs, 2, "the frame the bomb ends does not spend another bomb");
        p.update(button::TH_BUTTON_BOMB, button::TH_BUTTON_BOMB, &mut st);
        assert_eq!(
            st.bombs, 1,
            "holding Bomb starts the next bomb like IS_PRESSED_GAME"
        );
        assert!(p.active_bomb.is_some());

        let mut p = Player::new(ShotType::ReimuA);
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        p.x = PLAYFIELD_X + 100.0;
        p.y = PLAYFIELD_Y + 100.0;
        let mut st = GameState::default();
        let speed = ShotType::ReimuA.move_speeds().0;
        p.update(
            button::TH_BUTTON_LEFT | button::TH_BUTTON_RIGHT,
            0,
            &mut st,
        );
        assert!(
            (p.x - (PLAYFIELD_X + 100.0 + speed)).abs() < 1e-4,
            "Right wins over Left"
        );
        p.update(
            button::TH_BUTTON_UP | button::TH_BUTTON_DOWN,
            0,
            &mut st,
        );
        assert!(
            (p.y - (PLAYFIELD_Y + 100.0 - speed)).abs() < 1e-4,
            "Up wins over Down"
        );
    }

    #[test]
    fn angle_from_matches_player_cpp() {
        let mut p = Player::new(ShotType::ReimuA);
        p.x = 100.0;
        p.y = 100.0;
        assert!((p.angle_from([100.0, 50.0]) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!((p.angle_from([100.0, 100.0]) - 1.570_796_4).abs() < 1e-6);
        assert!((p.angle_from([150.0, 100.0]) - std::f32::consts::PI).abs() < 1e-6);
    }

    #[test]
    fn player_movement_scales_and_clamps_to_cpp_movement_area() {
        let mut p = Player::new(ShotType::ReimuA);
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        p.x = PLAYFIELD_X + 100.0;
        p.y = PLAYFIELD_Y + 100.0;
        p.effective_framerate_multiplier = 2.0;
        let mut st = GameState::default();
        let base_speed = ShotType::ReimuA.move_speeds().0;
        let before = p.x;
        p.update(button::TH_BUTTON_RIGHT, 0, &mut st);
        assert!((p.x - (before + base_speed * 2.0)).abs() < 1e-4);

        p.x = PLAYFIELD_X + 9.0;
        p.effective_framerate_multiplier = 1.0;
        p.update(button::TH_BUTTON_LEFT, 0, &mut st);
        assert!((p.x - (PLAYFIELD_X + 8.0)).abs() < 1e-4);
        p.x = PLAYFIELD_X + 375.0;
        p.update(button::TH_BUTTON_RIGHT, 0, &mut st);
        assert!((p.x - (PLAYFIELD_X + 376.0)).abs() < 1e-4);
        p.y = PLAYFIELD_Y + 17.0;
        p.update(button::TH_BUTTON_UP, 0, &mut st);
        assert!((p.y - (PLAYFIELD_Y + 16.0)).abs() < 1e-4);
        p.y = PLAYFIELD_Y + 431.0;
        p.update(button::TH_BUTTON_DOWN, 0, &mut st);
        assert!((p.y - (PLAYFIELD_Y + 432.0)).abs() < 1e-4);
    }

    #[test]
    fn die_with_rng_and_border_with_rng_advance_passed_rng() {
        if let Ok(mut fx) = crate::effect::global_effects().lock() {
            for e in &mut fx.effects[..crate::effect::MAX_NORMAL_EFFECTS] {
                e.in_use = false;
            }
        }
        let mut p = Player::new(ShotType::ReimuA);
        p.player_state = PlayerState::Alive;
        let mut rng = crate::unsorted::Rng::new(0x1234);
        let before_die = rng.generation_count;
        p.die_with_rng(&mut rng);
        assert_eq!(p.player_state, PlayerState::Dead);
        // 16x Effect 6 (`EffectInitDrift`: 2 draws each = 32) plus checksum reroll.
        assert!(
            rng.generation_count - before_die >= 32,
            "die_with_rng must immediately draw death effect RNG from the caller's Rng"
        );

        let mut p2 = Player::new(ShotType::ReimuA);
        p2.player_state = PlayerState::Alive;
        let mut st = GameState::default();
        let before_border = rng.generation_count;
        p2.try_activate_border_with_rng(&mut st, false, None, &mut rng);
        assert_eq!(p2.border_state, BorderState::Active);
        assert_eq!(p2.player_state, PlayerState::Border);
        assert!(rng.generation_count >= before_border);

        // `Player::StopBombState` spawns 32x Effect 29 immediately (`EffectInitConverge`:
        // 1 RNG draw each = 32 draws) from the caller's Rng.
        let before_break = rng.generation_count;
        p2.break_border_with_rng(&mut st, false, None, &mut rng);
        assert_eq!(p2.border_state, BorderState::None);
        assert_eq!(p2.player_state, PlayerState::Invulnerable);
        assert!(
            rng.generation_count - before_break >= 32,
            "break_border_with_rng must immediately draw 32 Effect 29 RNG calls"
        );
    }

    #[test]
    fn player_bullets_reuse_lowest_free_slot_in_fixed_pool_order() {
        let mut p = player_with_sht();
        p.player_state = PlayerState::Alive;
        p.invuln_timer = 0;
        p.respawn_timer = 15;
        p.x = PLAYFIELD_X + 192.0;
        p.y = PLAYFIELD_Y + 300.0;

        // Seed slots 0, 2, 3 (leaving slot 1 free).
        for slot in [0u8, 2, 3] {
            p.bullets.push(PlayerBullet {
                active: true,
                bullet_state: 1,
                slot,
                x: p.x,
                y: p.y - 20.0,
                ..PlayerBullet::default()
            });
        }

        // Fire one wave: the first spawned bullet must claim slot 1, and
        // `p.bullets` must remain sorted in ascending `0..0x60` slot order.
        p.spawn_bullets(0, 0, None);
        assert!(
            p.bullets.iter().any(|b| b.slot == 1),
            "first freed slot 1 must be reused"
        );
        let slots: Vec<u8> = p.bullets.iter().map(|b| b.slot).collect();
        let mut sorted = slots.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            slots, sorted,
            "player bullets must remain strictly sorted by unique fixed-pool slot"
        );
    }

    #[test]
    fn update_death_prerolls_move_random_drop_targets() {
        let mut p = Player::new(ShotType::MarisaA);
        p.player_state = PlayerState::Dead;
        p.respawn_timer = 1;
        p.x = PLAYFIELD_X + 192.0;
        p.y = PLAYFIELD_Y + 300.0;
        let mut st = GameState {
            lives: 2,
            power: 64,
            ..GameState::default()
        };

        p.update(0, 0, &mut st);
        assert_eq!(
            p.pending_spawn_items.len(),
            6,
            "normal death with lives > 0 must pre-roll 1 BigPower + 5 Power drops"
        );
        assert_eq!(p.pending_spawn_items[0].0, ItemKind::BigPower);
        for &(kind, tx, ty) in &p.pending_spawn_items {
            assert!(
                (PLAYFIELD_X + 48.0..=PLAYFIELD_X + 336.0).contains(&tx),
                "pre-rolled MoveRandom target_x out of C++ [48, 336) playfield range: {tx}"
            );
            assert!(
                (PLAYFIELD_Y - 64.0..=PLAYFIELD_Y + 128.0).contains(&ty),
                "pre-rolled MoveRandom target_y out of C++ [-64, 128) playfield range: {ty}"
            );
            let _ = kind;
        }
    }

    #[test]
    fn death_to_spawning_transition_runs_respawn_once_and_lasts_30_frames() {
        // `player.cpp:2000-2009`: `if (playerState == 2) { if (UpdateDyingState) goto respawn; }
        // else if (playerState == 1) { respawn: UpdateRespawningState; }` — the
        // `Dead -> Spawning` transition must invoke `respawn()` only once on
        // the transition frame, not twice.
        let mut p = Player::new(ShotType::SakuyaA);
        p.player_state = PlayerState::Dead;
        p.respawn_timer = 0;
        p.invuln_timer = 29;
        let mut st = GameState {
            lives: 2,
            ..GameState::default()
        };

        // Transition frame: `update_death` sees `invuln_timer == 29` (still < 30),
        // then `update_state` increments `invuln_timer` to 30.
        p.update(0, 0, &mut st);
        assert_eq!(p.player_state, PlayerState::Dead);
        assert_eq!(p.invuln_timer, 30);

        // Next frame: `update_death` transitions `Dead -> Spawning` (`invuln_timer = 0`),
        // `respawn()` runs ONCE (setting `y` for `invuln_timer == 0`), and `update_state`
        // increments `invuln_timer` to 1.
        p.update(0, 0, &mut st);
        assert_eq!(p.player_state, PlayerState::Spawning);
        assert_eq!(p.invuln_timer, 1);

        // 29 more frames keep `Spawning` (`invuln_timer` 1..=29 -> 2..=30);
        // the next frame sees `invuln_timer >= 30` and transitions to `Invulnerable`.
        for _ in 0..29 {
            p.update(0, 0, &mut st);
            assert_eq!(p.player_state, PlayerState::Spawning);
        }
        p.update(0, 0, &mut st);
        assert_eq!(p.player_state, PlayerState::Invulnerable);
    }

    #[test]
    fn spawning_hitbox_stays_at_death_position_until_handle_input_runs_again() {
        // `Player::CheckHit` reads the cached `hitboxMin/Max` refreshed only by
        // `HandleInput`; while `playerState == Spawning`, the position has
        // moved to the spawn point but the hitbox is still at the death point.
        let mut p = player_with_sht();
        let mut st = GameState { lives: 2, ..GameState::default() };
        let mut rng = Rng::new(123);
        p.player_state = PlayerState::Dead;
        p.respawn_timer = 0;
        p.invuln_timer = 30;
        p.x = 100.0;
        p.y = 100.0;
        p.update(0, 0, &mut st);
        assert_eq!(p.player_state, PlayerState::Spawning);
        assert_eq!([p.x, p.y], [PLAYFIELD_X + PLAYFIELD_W * 0.5, PLAYFIELD_Y + PLAYFIELD_H - 64.0]);

        st.replay_event_flags = 0;
        assert_eq!(p.calc_killbox_collision(&mut st, &mut rng, [100.0, 100.0], [4.0, 4.0]), 1);
        assert_ne!(
            st.replay_event_flags & crate::replay::replay_event::PLAYER_HIT,
            0,
            "stale death-position hitbox must still report hits during Spawning"
        );
        st.replay_event_flags = 0;
        assert_eq!(
            p.calc_killbox_collision(&mut st, &mut rng, [p.x, p.y], [4.0, 4.0]),
            0,
            "the spawn point itself is not the active hitbox while Spawning"
        );
    }

    #[test]
    fn calc_damage_skips_fractional_slowdown_frames_when_state_timer_unchanged() {
        // `player.cpp:749`: `if (!this->stateTimer.HasTicked()) return 0;`.
        let mut p = Player::new(ShotType::SakuyaB);
        p.player_state = PlayerState::Alive;
        p.set_invuln_timer(0);
        p.effective_framerate_multiplier = 0.5;
        let mut st = GameState::default();
        let mut rng = crate::unsorted::Rng::new(1);

        // First slow frame: sub_frame 0.0 -> 0.5, integer `invuln_timer` stays 0,
        // so `state_timer_has_ticked()` is false and `calc_damage_to_enemy` returns 0.
        p.update(0, 0, &mut st);
        assert!(!p.state_timer_has_ticked());
        p.bullets.push(PlayerBullet::simple(200.0, 200.0, 0.0, -8.0, 24, false));
        let mut hit_by_bomb = 0;
        let dmg_skip = p.calc_damage_to_enemy(
            [200.0, 200.0],
            [32.0, 32.0],
            false,
            &mut rng,
            None,
            None,
            &mut hit_by_bomb,
        );
        assert_eq!(dmg_skip, 0, "fractional slowdown frame must not deal damage");
        assert_eq!(p.bullets[0].bullet_state, 1, "bullet must remain unconsumed");

        // Second slow frame: sub_frame 0.5 -> 1.0 -> invuln_timer ticks 0 -> 1,
        // so `state_timer_has_ticked()` is true and damage applies normally.
        p.bullets[0].y = 204.0;
        p.update(0, 0, &mut st);
        assert!(p.state_timer_has_ticked());
        let dmg_hit = p.calc_damage_to_enemy(
            [200.0, 200.0],
            [32.0, 32.0],
            false,
            &mut rng,
            None,
            None,
            &mut hit_by_bomb,
        );
        assert_eq!(dmg_hit, 24, "integer-tick slowdown frame deals normal damage");
    }

    #[test]
    fn fire_homing_bullet_preserves_base_speed_for_subsequent_homing_updates() {
        // `player.cpp:209-211`: Sakuya A homing fire sets initial velocity at
        // `1.5 * entry.speed` without overwriting `bullet.speed`, so subsequent
        // homing frames keep steering at `entry.speed`.
        let mut p = player_with_sht();
        p.x = 200.0;
        p.y = 300.0;
        p.sakuya_target_position = [200.0, 100.0];
        let entry = ShtEntry {
            fire_interval: 5,
            fire_offset: 0,
            offset: [0.0, 0.0],
            hitbox_size: [12.0, 12.0],
            angle: -std::f32::consts::FRAC_PI_2,
            speed: 10.0,
            damage: 14,
            option: 0,
            bullet_state2: 1,
            anm_file_idx: 0,
            sound_idx: -1,
            fire_callback: ShtFireFunc::Homing,
            update_callback: ShtUpdateFunc::Homing,
            draw_callback: ShtDrawFunc::None,
            hit_callback: ShtHitFunc::None,
        };
        if let Some(sht) = p.sht.as_mut() {
            sht.levels[0].entries = vec![entry.clone()];
        }
        p.spawn_bullets(0, 0, None);
        assert_eq!(p.bullets.len(), 1);
        let b = &p.bullets[0];
        assert!(
            (b.speed - 10.0).abs() < 1e-4,
            "bullet.speed must stay at entry.speed (10.0), got {}",
            b.speed
        );
        let vel_mag = b.vx.hypot(b.vy);
        assert!(
            (vel_mag - 15.0).abs() < 1e-3,
            "initial velocity magnitude must be 1.5 * entry.speed (15.0), got {vel_mag}"
        );
    }
}
