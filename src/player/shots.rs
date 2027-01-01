//! Exact port of Touhou 07's `.sht` player shot pipeline from
//! `some100/th07/src/th07/Player.cpp`:
//! `DefaultFireBulletCallback`, `ShtData::Fire*`, `Player::SpawnBullets`,
//! `Player::UpdateShots`, `Player::UpdateFireBulletTimer`, `Player::DrawBullets`,
//! `ShtData::Update*`, `ShtData::Draw*`, `ShtData::Hit*` and
//! `Player::CalcDamageToEnemy`.

use crate::spriteengine::{AnmManager, AnmVm};
use crate::unsorted::Rng;
use crate::core::zun_math::{reduce_angle_add, ZUN_PI};
use crate::gamemanager::{GameState, ShotType};
use crate::sound::global_sound;
use crate::gui::{PLAYFIELD_X, PLAYFIELD_Y};

use super::sht_parser::{
    ShtDrawFunc, ShtEntry, ShtFireFunc, ShtHitFunc, ShtUpdateFunc,
};
use super::{Player, PlayerState};

pub const ANM_OFFSET_PLAYER: i32 = 0x400;
pub const MAX_PLAYER_BULLETS: usize = 96;
pub const MAX_BULLET_HISTORY: usize = 16;

/// `enum OptionState` (`Player.hpp:43-50`).
#[repr(i8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionState {
    Hidden = 0,
    Unfocused = 1,
    Focusing = 2,
    Focused = 3,
    Unfocusing = 4,
}

/// Identity of one `ShtEntry` in the loaded shooter tables. The original
/// compares raw `ShtEntry*` pointers; the same `(focused, level, entry)` triple
/// reproduces that identity across power/focus table switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShtEntryKey {
    pub focused: bool,
    pub level: usize,
    pub entry: usize,
}

/// `struct PlayerBulletTimer` (`Player.hpp:123-127`): a countdown plus the
/// persistent orb/laser bullet it owns.
#[derive(Clone, Debug, Default)]
pub struct PlayerBulletTimer {
    pub timer: i32,
    pub timer_sub: f32,
    pub bullet_uid: Option<u64>,
    pub entry_key: Option<ShtEntryKey>,
}

/// `struct BombDamageRegion` (`Player.hpp:52-59`); `bombDamageRegions[112]`.
#[derive(Clone, Copy, Debug, Default)]
pub struct BombDamageRegion {
    pub pos: [f32; 2],
    pub(crate) local_pos: [f32; 2],
    pub size: [f32; 2],
    pub lifetime: i32,
    pub damage: i32,
}

/// `struct BombCancelRegion` (`Player.hpp:61-69`); `bombCancelRegions[96]`.
#[derive(Clone, Copy, Debug, Default)]
pub struct BombCancelRegion {
    pub pos: [f32; 2],
    pub(crate) local_pos: [f32; 2],
    pub size: [f32; 2],
    pub radius: f32,
    pub radius_growth: f32,
    pub lifetime: i32,
    pub item_type: i32,
}

/// Port of `struct PlayerBullet` (`Player.hpp:102-121`), using screen-space
/// `(x, y)` (the original stores arcade-region-local coordinates; every
/// position here is that plus `(PLAYFIELD_X, PLAYFIELD_Y)`).
#[derive(Clone, Debug)]
pub struct PlayerBullet {
    pub x: f32,
    pub y: f32,
    /// Playfield-local bullet coordinates matching C++ `PlayerBullet::pos`.
    pub(crate) local_x: f32,
    pub(crate) local_y: f32,
    pub vx: f32,
    pub vy: f32,
    pub damage: i32,
    pub homing: bool,
    pub color: u32,
    pub active: bool,

    pub vm: AnmVm,
    pub pos_history: [[f32; 3]; MAX_BULLET_HISTORY],
    pub hitbox_size: [f32; 2],
    pub offset: [f32; 2],
    pub speed: f32,
    pub angle: f32,
    pub timer: i32,
    pub timer_sub: f32,
    pub timer_prev: i32,
    pub bullet_state: i16,
    pub bullet_state2: i16,
    pub timer_idx: i16,
    pub option_id: i16,
    pub trail_length: i16,
    pub update_callback: ShtUpdateFunc,
    pub draw_callback: ShtDrawFunc,
    pub hit_callback: ShtHitFunc,
    /// Original `vm.anmFileIdx` (player ANM offset `0x400` included).
    pub anm_file_idx: i32,
    pub uid: u64,
    /// Fixed pool index in `Player::bullets[0..0x60]` (`player.cpp:532`).
    pub slot: u8,
}

impl Default for PlayerBullet {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            local_x: 0.0,
            local_y: 0.0,
            vx: 0.0,
            vy: 0.0,
            damage: 0,
            homing: false,
            color: 0xffff_ffff,
            active: false,
            vm: AnmVm::default(),
            pos_history: [[-999.0, -999.0, 0.0]; MAX_BULLET_HISTORY],
            hitbox_size: [0.0, 0.0],
            offset: [0.0, 0.0],
            speed: 0.0,
            angle: 0.0,
            timer: 0,
            timer_sub: 0.0,
            timer_prev: -999,
            bullet_state: 0,
            bullet_state2: 0,
            timer_idx: 0,
            option_id: 0,
            trail_length: 0,
            update_callback: ShtUpdateFunc::None,
            draw_callback: ShtDrawFunc::None,
            hit_callback: ShtHitFunc::None,
            anm_file_idx: 0,
            uid: 0,
            slot: 0,
        }
    }
}

impl PlayerBullet {
    /// Small helper for unit tests / synthetic shots. Sets a faithful active
    /// bullet state with a 12x12 hitbox.
    #[must_use]
    pub fn simple(x: f32, y: f32, vx: f32, vy: f32, damage: i32, homing: bool) -> Self {
        Self {
            x,
            y,
            local_x: x - PLAYFIELD_X,
            local_y: y - PLAYFIELD_Y,
            vx,
            vy,
            damage,
            homing,
            color: 0xffff_ffff,
            active: true,
            hitbox_size: [12.0, 12.0],
            speed: (vx * vx + vy * vy).sqrt(),
            angle: vy.atan2(vx),
            timer: 0,
            timer_sub: 0.0,
            timer_prev: -999,
            bullet_state: 1,
            anm_file_idx: ANM_OFFSET_PLAYER + 64,
            update_callback: if homing {
                ShtUpdateFunc::Homing
            } else {
                ShtUpdateFunc::None
            },
            ..Self::default()
        }
    }

    #[must_use]
    pub fn timer_has_ticked(&self) -> bool {
        self.timer != self.timer_prev
    }

    pub fn assign_timer(&mut self, value: i32) {
        self.timer = value;
        self.timer_prev = -999;
    }

    pub fn tick_timer(&mut self) {
        self.timer_prev = self.timer;
        crate::timer::tick_timer(&mut self.timer, &mut self.timer_sub, crate::timer::game_speed());
    }

    /// `AnmManager::SetAnmIdxAndExecuteScript` for the bullet VM: resets the
    /// VM (`AnmVm::Initialize`), points it at the player ANM script, and runs
    /// the script once immediately.
    pub fn set_anm_script(
        &mut self,
        anm_key: &str,
        anm_file_idx: i32,
        mgr: Option<&AnmManager>,
    ) {
        self.anm_file_idx = anm_file_idx;
        let script_id = (anm_file_idx - ANM_OFFSET_PLAYER).max(0) as u32;
        let mut vm = AnmVm::with_script(anm_key, script_id);
        vm.visible = false;
        if let Some(mgr) = mgr {
            vm.tick(mgr);
        }
        self.vm = vm;
    }

    pub fn set_anm_script_with_rng(
        &mut self,
        anm_key: &str,
        anm_file_idx: i32,
        mgr: Option<&AnmManager>,
        rng: &mut Rng,
    ) {
        self.anm_file_idx = anm_file_idx;
        let script_id = (anm_file_idx - ANM_OFFSET_PLAYER).max(0) as u32;
        let mut vm = AnmVm::with_script(anm_key, script_id);
        vm.visible = false;
        if let Some(mgr) = mgr {
            vm.tick_with_rng(mgr, rng);
        }
        self.vm = vm;
    }
}

impl Player {
    pub(crate) fn init_shot_state(&mut self) {
        self.local_x = self.x - PLAYFIELD_X;
        self.local_y = self.y - PLAYFIELD_Y;
        self.local_options_position = [[self.local_x, self.local_y], [self.local_x, self.local_y]];
        self.options_position = [[self.x, self.y], [self.x, self.y]];
    }

    fn default_fire_bullet_callback(
        &mut self,
        bullet: &mut PlayerBullet,
        entry: &ShtEntry,
        mgr: Option<&AnmManager>,
    ) {
        let base_local = if entry.option == 0 {
            if (self.x - (PLAYFIELD_X + self.local_x)).abs() > 1e-3 {
                self.local_x = self.x - PLAYFIELD_X;
            }
            if (self.y - (PLAYFIELD_Y + self.local_y)).abs() > 1e-3 {
                self.local_y = self.y - PLAYFIELD_Y;
            }
            [self.local_x, self.local_y]
        } else {
            self.local_options_position
                .get((entry.option.clamp(1, 2) - 1) as usize)
                .copied()
                .unwrap_or([self.local_x, self.local_y])
        };
        bullet.local_x = base_local[0] + entry.offset[0];
        bullet.local_y = base_local[1] + entry.offset[1];
        bullet.x = PLAYFIELD_X + bullet.local_x;
        bullet.y = PLAYFIELD_Y + bullet.local_y;
        bullet.hitbox_size = entry.hitbox_size;
        bullet.angle = entry.angle;
        bullet.speed = entry.speed;
        bullet.vx = entry.angle.cos() * entry.speed;
        bullet.vy = entry.angle.sin() * entry.speed;
        bullet.assign_timer(0);
        bullet.bullet_state2 = i16::from(entry.bullet_state2);
        bullet.damage = i32::from(entry.damage);
        if entry.sound_idx >= 0
            && let Ok(snd) = global_sound().lock() {
                snd.play_sfx(entry.sound_idx as usize);
            }
        bullet.set_anm_script(&self.anm_key, i32::from(entry.anm_file_idx), mgr);
    }

    fn fire_bullet_default(
        &mut self,
        entry: &ShtEntry,
        fire_time: i32,
        bullet: &mut PlayerBullet,
        mgr: Option<&AnmManager>,
    ) -> bool {
        let interval = i32::from(entry.fire_interval);
        if interval <= 0 {
            return false;
        }
        if fire_time.rem_euclid(interval) == i32::from(entry.fire_offset) {
            self.default_fire_bullet_callback(bullet, entry, mgr);
            true
        } else {
            false
        }
    }

    fn fire_orb_bullet_unfocused(
        &mut self,
        entry: &ShtEntry,
        key: ShtEntryKey,
        bullet: &mut PlayerBullet,
        mgr: Option<&AnmManager>,
    ) -> bool {
        let fire_offset = entry.fire_offset.clamp(0, 2) as usize;
        if self.timers[fire_offset].bullet_uid.is_some() {
            if self.timers[fire_offset].entry_key != Some(key) {
                if let Some(uid) = self.timers[fire_offset].bullet_uid {
                    for b in &mut self.bullets {
                        if b.uid == uid {
                            b.vm.pending_interrupt = 1;
                        }
                    }
                }
                self.timers[fire_offset].bullet_uid = None;
            }
            return false;
        }
        if self.option_state != OptionState::Unfocused {
            return false;
        }
        self.timers[fire_offset].timer = i32::from(entry.fire_interval);
        self.timers[fire_offset].bullet_uid = Some(bullet.uid);
        bullet.timer_idx = fire_offset as i16;
        bullet.option_id = i16::from(entry.option);
        bullet.offset = entry.offset;
        self.default_fire_bullet_callback(bullet, entry, mgr);
        self.timers[fire_offset].entry_key = Some(key);
        true
    }

    fn fire_orb_bullet_focused(
        &mut self,
        entry: &ShtEntry,
        key: ShtEntryKey,
        bullet: &mut PlayerBullet,
        mgr: Option<&AnmManager>,
    ) -> bool {
        let fire_offset = entry.fire_offset.clamp(0, 2) as usize;
        if self.timers[fire_offset].bullet_uid.is_some() {
            if self.timers[fire_offset].entry_key != Some(key) {
                if let Some(uid) = self.timers[fire_offset].bullet_uid {
                    for b in &mut self.bullets {
                        if b.uid == uid {
                            b.vm.pending_interrupt = 1;
                        }
                    }
                }
                self.timers[fire_offset].bullet_uid = None;
            }
            return false;
        }
        if self.option_state != OptionState::Focused {
            return false;
        }
        self.timers[fire_offset].timer = 999;
        self.timers[fire_offset].bullet_uid = Some(bullet.uid);
        bullet.timer_idx = fire_offset as i16;
        bullet.option_id = i16::from(entry.option);
        bullet.offset = entry.offset;
        bullet.trail_length = entry.fire_interval;
        self.default_fire_bullet_callback(bullet, entry, mgr);
        for p in &mut bullet.pos_history {
            p[0] = -999.0;
        }
        bullet.x = -999.0;
        bullet.local_x = -999.0;
        self.timers[fire_offset].entry_key = Some(key);
        true
    }

    fn fire_homing_bullet(
        &mut self,
        entry: &ShtEntry,
        fire_time: i32,
        bullet: &mut PlayerBullet,
        mgr: Option<&AnmManager>,
    ) -> bool {
        let interval = i32::from(entry.fire_interval);
        if interval <= 0 {
            return false;
        }
        if fire_time.rem_euclid(interval) == i32::from(entry.fire_offset) {
            self.default_fire_bullet_callback(bullet, entry, mgr);
            if self.sakuya_target_position[0] > -900.0 {
                let tx = if (self.sakuya_target_position[0]
                    - (PLAYFIELD_X + self.local_sakuya_target_position[0]))
                    .abs()
                    > 1e-3
                {
                    self.sakuya_target_position[0] - PLAYFIELD_X
                } else {
                    self.local_sakuya_target_position[0]
                };
                if tx > -100.0 {
                    let ty = if (self.sakuya_target_position[1]
                        - (PLAYFIELD_Y + self.local_sakuya_target_position[1]))
                        .abs()
                        > 1e-3
                    {
                        self.sakuya_target_position[1] - PLAYFIELD_Y
                    } else {
                        self.local_sakuya_target_position[1]
                    };
                    let angle = reduce_angle_add(
                        (ty - bullet.local_y).atan2(tx - bullet.local_x),
                        entry.angle + ZUN_PI / 2.0,
                    );
                    let speed = entry.speed * 1.5;
                    bullet.vx = angle.cos() * speed;
                    bullet.vy = angle.sin() * speed;
                    bullet.angle = angle;
                }
            }
            true
        } else {
            false
        }
    }

    fn fire_rotating_orb_bullet(
        &mut self,
        entry: &ShtEntry,
        fire_time: i32,
        bullet: &mut PlayerBullet,
        mgr: Option<&AnmManager>,
    ) -> bool {
        let interval = i32::from(entry.fire_interval);
        if interval <= 0 {
            return false;
        }
        if fire_time.rem_euclid(interval) == i32::from(entry.fire_offset) {
            self.default_fire_bullet_callback(bullet, entry, mgr);
            let angle = reduce_angle_add(self.option_angle, entry.angle + ZUN_PI / 2.0);
            let speed = entry.speed;
            bullet.vx = angle.cos() * speed;
            bullet.vy = angle.sin() * speed;
            bullet.angle = angle;
            true
        } else {
            false
        }
    }

    fn fire_entry(
        &mut self,
        entry: &ShtEntry,
        key: ShtEntryKey,
        fire_time: i32,
        bullet: &mut PlayerBullet,
        mgr: Option<&AnmManager>,
    ) -> bool {
        match entry.fire_callback {
            ShtFireFunc::None | ShtFireFunc::Default => {
                self.fire_bullet_default(entry, fire_time, bullet, mgr)
            }
            ShtFireFunc::OrbUnfocused => {
                self.fire_orb_bullet_unfocused(entry, key, bullet, mgr)
            }
            ShtFireFunc::OrbFocused => self.fire_orb_bullet_focused(entry, key, bullet, mgr),
            ShtFireFunc::Homing => self.fire_homing_bullet(entry, fire_time, bullet, mgr),
            ShtFireFunc::RotatingOrb => {
                self.fire_rotating_orb_bullet(entry, fire_time, bullet, mgr)
            }
        }
    }

    /// `Player::SpawnBullets` (`Player.cpp:576-631`).
    pub fn spawn_bullets(&mut self, fire_time: i32, power: i32, mgr: Option<&AnmManager>) {
        let Some(file) = (if self.focused {
            self.sht_focus.as_ref()
        } else {
            self.sht.as_ref()
        }) else {
            return;
        };
        if file.levels.is_empty() {
            return;
        }
        // `while (GetPower() >= level->requiredPower) level++;`
        let mut level_idx = 0usize;
        while level_idx < file.levels.len() && power >= file.levels[level_idx].required_power {
            level_idx += 1;
        }
        if level_idx >= file.levels.len() {
            level_idx = file.levels.len() - 1;
        }
        let entries = file.levels[level_idx].entries.clone();
        let focused = self.focused;
        let mut occupied = [false; MAX_PLAYER_BULLETS];
        for b in &self.bullets {
            if b.bullet_state != 0 && (b.slot as usize) < MAX_PLAYER_BULLETS {
                occupied[b.slot as usize] = true;
            }
        }
        let mut entry_idx = 0usize;
        let mut spawned_any = false;
        for (slot, is_used) in occupied.iter_mut().enumerate() {
            if *is_used {
                continue;
            }
            if entry_idx >= entries.len() {
                break;
            }
            self.next_bullet_uid = self.next_bullet_uid.wrapping_add(1);
            let uid = self.next_bullet_uid;
            let mut candidate = PlayerBullet {
                uid,
                slot: slot as u8,
                ..PlayerBullet::default()
            };
            let mut fired;
            loop {
                if entry_idx >= entries.len() {
                    break;
                }
                let entry = &entries[entry_idx];
                let key = ShtEntryKey {
                    focused,
                    level: level_idx,
                    entry: entry_idx,
                };
                fired = self.fire_entry(entry, key, fire_time, &mut candidate, mgr);
                let used = entry_idx;
                entry_idx += 1;
                if fired {
                    Self::finish_spawned_bullet(
                        &mut candidate,
                        &entries[used],
                        &mut self.bullets,
                    );
                    *is_used = true;
                    spawned_any = true;
                    break;
                }
                if entry_idx >= entries.len() {
                    break;
                }
            }
            if entry_idx >= entries.len() {
                break;
            }
        }
        if spawned_any {
            self.bullets.sort_by_key(|b| b.slot);
        }
    }

    fn finish_spawned_bullet(
        bullet: &mut PlayerBullet,
        entry: &ShtEntry,
        out: &mut Vec<PlayerBullet>,
    ) {
        bullet.vm.z_write_disable = true;
        bullet.bullet_state = 1;
        bullet.active = true;
        bullet.update_callback = entry.update_callback;
        bullet.draw_callback = entry.draw_callback;
        bullet.hit_callback = entry.hit_callback;
        bullet.homing = matches!(
            entry.update_callback,
            ShtUpdateFunc::Homing | ShtUpdateFunc::HomingFocused
        );
        out.push(bullet.clone());
    }

    /// `Player::UpdateFireBulletTimer` (`Player.cpp:782-806`).
    pub fn update_fire_bullet_timer(&mut self, power: i32) {
        if self.fire_bullet_timer < 0 {
            return;
        }
        let has_ticked = self.fire_bullet_timer != self.fire_bullet_prev;
        let in_bomb = self.bomb_timer > 0 || self.active_bomb.is_some();
        let marisa_b_bomb = self.shot_type == ShotType::MarisaB && in_bomb;
        if has_ticked && !marisa_b_bomb {
            let guard = crate::spriteengine::global_anm().lock().ok();
            self.spawn_bullets(self.fire_bullet_timer, power, guard.as_deref());
        }
        self.fire_bullet_prev = self.fire_bullet_timer;
        crate::timer::tick_timer(
            &mut self.fire_bullet_timer,
            &mut self.fire_bullet_timer_sub,
            self.effective_framerate_multiplier,
        );
        if self.fire_bullet_timer >= 30
            || matches!(
                self.player_state,
                PlayerState::Dead | PlayerState::Spawning
            )
        {
            self.fire_bullet_timer = -1;
            self.fire_bullet_timer_sub = 0.0;
            self.fire_bullet_prev = -999;
        }
    }

    /// `Player::StartFireBulletTimer` (`Player.cpp:809-815`).
    pub fn start_fire_bullet_timer(&mut self) {
        if self.fire_bullet_timer < 0 {
            self.fire_bullet_timer = 0;
            self.fire_bullet_timer_sub = 0.0;
            self.fire_bullet_prev = -999;
        }
    }

    fn update_homing_bullet(
        &self,
        bullet: &mut PlayerBullet,
        max_speed: f32,
        accel: f32,
    ) -> bool {
        if bullet.bullet_state == 1 {
            let target = self.position_of_last_enemy_hit;
            if target[0] > -100.0 && bullet.timer < 40 && bullet.timer_has_ticked() {
                let tx = if (target[0] - (PLAYFIELD_X + self.local_pos_of_last_enemy_hit[0])).abs()
                    > 1e-3
                {
                    target[0] - PLAYFIELD_X
                } else {
                    self.local_pos_of_last_enemy_hit[0]
                };
                let ty = if (target[1] - (PLAYFIELD_Y + self.local_pos_of_last_enemy_hit[1])).abs()
                    > 1e-3
                {
                    target[1] - PLAYFIELD_Y
                } else {
                    self.local_pos_of_last_enemy_hit[1]
                };
                let bx = if (bullet.x - (PLAYFIELD_X + bullet.local_x)).abs() > 1e-3 {
                    bullet.x - PLAYFIELD_X
                } else {
                    bullet.local_x
                };
                let by = if (bullet.y - (PLAYFIELD_Y + bullet.local_y)).abs() > 1e-3 {
                    bullet.y - PLAYFIELD_Y
                } else {
                    bullet.local_y
                };
                let mut x = tx - bx;
                let mut y = ty - by;
                let speed_quarter = bullet.speed / 4.0;
                if speed_quarter <= 0.0 {
                    return false;
                }
                let mut length = (x * x + y * y).sqrt() / speed_quarter;
                if length < 1.0 {
                    length = 1.0;
                }
                x = x / length + bullet.vx;
                y = y / length + bullet.vy;
                length = (x * x + y * y).sqrt();
                if length <= 0.0 {
                    return false;
                }
                let mut speed = if length > max_speed { max_speed } else { length };
                if speed < 1.0 {
                    speed = 1.0;
                }
                bullet.vx = x * speed / length;
                bullet.vy = y * speed / length;
                bullet.speed = speed;
            } else if bullet.speed < max_speed {
                let speed = bullet.speed + accel;
                let x = bullet.vx;
                let y = bullet.vy;
                let length = (x * x + y * y).sqrt();
                if length > 0.0 {
                    bullet.vx = x * speed / length;
                    bullet.vy = y * speed / length;
                }
                bullet.speed = speed;
            }
        }
        false
    }

    fn update_orb_laser(&mut self, bullet: &mut PlayerBullet, msg_active: bool) -> bool {
        let idx = bullet.timer_idx.clamp(0, 2) as usize;
        if self.timers[idx].bullet_uid != Some(bullet.uid) && bullet.vm.stopped {
            bullet.vm.pending_interrupt = 1;
        }
        if (msg_active || self.is_bomb_in_use()) && self.timers[idx].timer > 20 {
            self.timers[idx].timer = 20;
        }
        if self.timers[idx].timer <= 0 {
            self.timers[idx].timer = 0;
            self.timers[idx].bullet_uid = None;
            bullet.bullet_state = 0;
            return true;
        }
        if self.timers[idx].timer <= 70 && bullet.vm.stopped {
            bullet.vm.pending_interrupt = 1;
        }
        // `Player.cpp:349-358`: copy `optionPos` directly (only X gets
        // `velocity.z` / `offset[0]`); if the player is dead, exit before
        // applying scale/hitbox updates.
        let oi = (bullet.option_id - 1).clamp(0, 1) as usize;
        bullet.local_x = self.local_options_position[oi][0] + bullet.offset[0];
        bullet.local_y = self.local_options_position[oi][1];
        bullet.x = PLAYFIELD_X + bullet.local_x;
        bullet.y = PLAYFIELD_Y + bullet.local_y;
        if self.player_state == PlayerState::Dead {
            return true;
        }
        let local_y = bullet.local_y;
        bullet.vm.scale[1] = local_y / 14.0;
        bullet.hitbox_size[1] = local_y;
        bullet.local_y = local_y / 2.0;
        bullet.y = PLAYFIELD_Y + bullet.local_y;
        false
    }

    fn update_player_laser(&mut self, bullet: &mut PlayerBullet, msg_active: bool) -> bool {
        let idx = bullet.timer_idx.clamp(0, 2) as usize;
        if self.timers[idx].bullet_uid != Some(bullet.uid) && bullet.vm.stopped {
            bullet.vm.pending_interrupt = 1;
        }
        if (msg_active || self.is_bomb_in_use()) && self.timers[idx].timer > 20 {
            self.timers[idx].timer = 20;
        }
        if self.timers[idx].timer <= 0 {
            self.timers[idx].timer = 0;
            self.timers[idx].bullet_uid = None;
            bullet.bullet_state = 0;
            return true;
        }
        if self.timers[idx].timer <= 70 && bullet.vm.stopped {
            bullet.vm.pending_interrupt = 1;
        }
        let trail_len = usize::from(bullet.trail_length.max(0) as u16)
            .min(MAX_BULLET_HISTORY);
        for i in 0..trail_len {
            if bullet.pos_history[i][0] >= -900.0
                && let Some(region) = self.bomb_damage_regions.get_mut(i + 96) {
                    let lx = bullet.pos_history[i][0] - PLAYFIELD_X;
                    let ly = bullet.pos_history[i][1] - PLAYFIELD_Y;
                    region.pos = [bullet.pos_history[i][0], bullet.pos_history[i][1]];
                    region.local_pos = [lx, ly];
                    region.lifetime = 1;
                    region.size = bullet.hitbox_size;
                }
        }
        for i in (1..MAX_BULLET_HISTORY).rev() {
            bullet.pos_history[i] = bullet.pos_history[i - 1];
        }
        bullet.pos_history[0] = [bullet.x, bullet.y, 0.0];
        if self.player_state == PlayerState::Dead {
            return true;
        }

        let local_y = self.local_y;
        bullet.local_x = self.local_x + bullet.offset[0];
        bullet.vm.scale[1] = (local_y + 64.0) / 14.0;
        bullet.hitbox_size[1] = local_y + 64.0;
        bullet.local_y = local_y / 2.0 - 32.0;
        bullet.x = PLAYFIELD_X + bullet.local_x;
        bullet.y = PLAYFIELD_Y + bullet.local_y;
        false
    }

    /// `Player::UpdateShots` (`Player.cpp:633-722`).
    pub fn update_shots(&mut self) {
        self.update_shots_with_msg_flag(false);
    }

    pub(crate) fn update_shots_with_msg_flag(&mut self, msg_active: bool) {
        let guard = crate::spriteengine::global_anm().lock().ok();
        self.update_shots_with_mgr_msg(guard.as_deref(), msg_active);
    }

    #[cfg(test)]
    pub(crate) fn update_shots_with_mgr(&mut self, mgr: Option<&AnmManager>) {
        self.update_shots_with_mgr_msg(mgr, false);
    }

    pub(crate) fn update_shots_with_mgr_msg(
        &mut self,
        mgr: Option<&AnmManager>,
        msg_active: bool,
    ) {
        if self.option_state != OptionState::Focused
            && let Some(uid) = self.timers[2].bullet_uid.take() {
                for b in &mut self.bullets {
                    if b.uid == uid {
                        b.bullet_state = 0;
                        b.active = false;
                    }
                }
            }
        if self.option_state != OptionState::Unfocused {
            for i in 0..2 {
                if let Some(uid) = self.timers[i].bullet_uid.take() {
                    for b in &mut self.bullets {
                        if b.uid == uid {
                            b.vm.pending_interrupt = 1;
                        }
                    }
                }
            }
        }
        if self.player_state == PlayerState::Dead {
            for i in 0..3 {
                if let Some(uid) = self.timers[i].bullet_uid.take() {
                    for b in &mut self.bullets {
                        if b.uid == uid {
                            b.bullet_state = 0;
                            b.active = false;
                        }
                    }
                }
            }
        }
        let timer_spd = self.effective_framerate_multiplier;
        for i in 0..3 {
            if self.timers[i].bullet_uid.is_none() {
                continue;
            }
            if self.timers[i].timer > 0 && self.timers[i].timer < 999 {
                crate::timer::sub_timer_one(
                    &mut self.timers[i].timer,
                    &mut self.timers[i].timer_sub,
                    timer_spd,
                );
            }
            if self.fire_bullet_timer < 0 && self.timers[i].timer > 50 {
                self.timers[i].timer = 50;
                self.timers[i].timer_sub = 0.0;
            }
            if self.timers[i].timer == 0 {
                self.timers[i].bullet_uid = None;
            }
        }

        let bullets = std::mem::take(&mut self.bullets);
        let mut kept = Vec::with_capacity(bullets.len());
        for mut bullet in bullets {
            if bullet.bullet_state == 0 {
                continue;
            }
            let terminate = match bullet.update_callback {
                ShtUpdateFunc::None => false,
                ShtUpdateFunc::Homing => self.update_homing_bullet(&mut bullet, 10.0, 1.0 / 3.0),
                ShtUpdateFunc::HomingFocused => {
                    self.update_homing_bullet(&mut bullet, 18.0, 0.6)
                }
                ShtUpdateFunc::UpwardAccelerating => {
                    if bullet.bullet_state == 1 {
                        let r = crate::core::global::with_rng(|rng| {
                            rng.get_random_f32_in_range(0.1)
                        });
                        bullet.vy -= r + 0.27;
                    }
                    false
                }
                ShtUpdateFunc::OrbLaser => self.update_orb_laser(&mut bullet, msg_active),
                ShtUpdateFunc::PlayerLaser => self.update_player_laser(&mut bullet, msg_active),
            };
            if terminate {
                bullet.bullet_state = 0;
                bullet.active = false;
                continue;
            }
            let mul = self.effective_framerate_multiplier;
            if (bullet.x - (PLAYFIELD_X + bullet.local_x)).abs() > 1e-3 && bullet.x > -900.0 {
                bullet.local_x = bullet.x - PLAYFIELD_X;
            }
            if (bullet.y - (PLAYFIELD_Y + bullet.local_y)).abs() > 1e-3 && bullet.x > -900.0 {
                bullet.local_y = bullet.y - PLAYFIELD_Y;
            }
            bullet.local_x += bullet.vx * mul;
            bullet.local_y += bullet.vy * mul;
            bullet.x = PLAYFIELD_X + bullet.local_x;
            bullet.y = PLAYFIELD_Y + bullet.local_y;
            if bullet.bullet_state2 != 4 && bullet.bullet_state2 != 5 {
                let (w, h) = mgr
                    .and_then(|m| m.get_sprite(&bullet.vm.anm_key, bullet.vm.active_sprite_id))
                    .map_or((0.0, 0.0), |sp| (sp.width, sp.height));
                if !crate::gamemanager::is_in_bounds(bullet.local_x, bullet.local_y, w, h) {
                    bullet.bullet_state = 0;
                    bullet.active = false;
                    continue;
                }
            }
            if let Some(mgr) = mgr {
                bullet.vm.tick(mgr);
            }
            if bullet.vm.finished {
                bullet.bullet_state = 0;
                bullet.active = false;
                continue;
            }
            bullet.tick_timer();
            bullet.active = bullet.bullet_state != 0;
            kept.push(bullet);
        }
        self.bullets = kept;
    }

    /// `Player::DrawBullets` + `ShtData::DrawBulletWithTrail` +
    /// `Player::DrawBulletExplosions`. Returns `true` for each bullet VM drawn;
    /// callers keep a fallback rectangle only if the VM sprite is unavailable.
    pub fn draw_bullets(&self, mgr: &AnmManager) -> bool {
        let mut any = false;
        for bullet in &self.bullets {
            if bullet.bullet_state == 1 {
                let rot = if bullet.vm.auto_rotate != 0 {
                    reduce_angle_add(bullet.angle, ZUN_PI / 2.0)
                } else {
                    bullet.vm.rotation[2]
                };
                if mgr.draw_vm_screen_transformed(
                    &bullet.vm,
                    bullet.x,
                    bullet.y,
                    rot,
                    bullet.vm.scale,
                    bullet.vm.color,
                ) {
                    any = true;
                }
                if bullet.draw_callback == ShtDrawFunc::WithTrail {
                    let trail_len = i32::from(bullet.trail_length.max(0));
                    if trail_len > 0 {
                        let orig_alpha = (bullet.vm.color >> 24) & 0xff;
                        for i in 0..usize::from(bullet.trail_length.max(0) as u16)
                            .min(MAX_BULLET_HISTORY)
                        {
                            let p = bullet.pos_history[i];
                            if p[0] == -999.0 {
                                break;
                            }
                            let alpha = (orig_alpha as i32
                                - orig_alpha as i32 * i as i32 / trail_len)
                                .clamp(0, 255) as u32;
                            let trail_color =
                                (alpha << 24) | (bullet.vm.color & 0x00ff_ffff);
                            if mgr.draw_vm_screen_transformed(
                                &bullet.vm,
                                p[0],
                                p[1],
                                rot,
                                bullet.vm.scale,
                                trail_color,
                            ) {
                                any = true;
                            }
                        }
                    }
                }
            }
        }
        for bullet in &self.bullets {
            if bullet.bullet_state == 2 {
                let rot = if bullet.vm.auto_rotate != 0 {
                    reduce_angle_add(bullet.angle, ZUN_PI / 2.0)
                } else {
                    bullet.vm.rotation[2]
                };
                if mgr.draw_vm_screen_transformed(
                    &bullet.vm,
                    bullet.x,
                    bullet.y,
                    rot,
                    bullet.vm.scale,
                    bullet.vm.color,
                ) {
                    any = true;
                }
            }
        }
        any
    }

    fn spawn_hit_effect(
        id: i32,
        pos: [f32; 3],
        rng: &mut Rng,
        ctx: Option<&crate::effect::EffectCtx>,
        mgr: Option<&AnmManager>,
    ) {
        if let Some(ctx) = ctx
            && let Ok(mut fx) = crate::effect::global_effects().lock() {
                fx.spawn_effect(id, pos, 1, 0xffff_ffff, rng, ctx, mgr);
            }
    }

    fn on_missile_hit(
        &mut self,
        bullet: &mut PlayerBullet,
        pos: [f32; 2],
        rng: &mut Rng,
        ctx: Option<&crate::effect::EffectCtx>,
        mgr: Option<&AnmManager>,
    ) -> bool {
        if bullet.bullet_state == 2 {
            if bullet.timer % 2 != 0 {
                return true;
            }
            bullet.damage /= 3;
            if bullet.damage == 0 {
                bullet.damage = 1;
            }
            bullet.vx *= 0.88;
            bullet.vy *= 0.88;
        } else {
            let angle = rng.get_random_f32_in_range(ZUN_PI / 2.0) - ZUN_PI * 3.0 / 4.0;
            let (size, speed) = match bullet.anm_file_idx {
                1089 => (32.0, Some(4.0)),
                1090 => (42.0, Some(4.0)),
                1091 => (48.0, Some(4.0)),
                1092 => (56.0, Some(4.0)),
                1093 => (48.0, Some(6.0)),
                1094 => (64.0, Some(6.0)),
                1095 => (80.0, Some(6.0)),
                1096 => (96.0, Some(6.0)),
                _ => (0.0, None),
            };
            if let Some(speed) = speed {
                bullet.hitbox_size = [size, size];
                bullet.vx = angle.cos() * speed;
                bullet.vy = angle.sin() * speed;
                bullet.speed = speed;
                bullet.angle = angle;
            }
        }
        if bullet.timer % 6 == 0 {
            Self::spawn_hit_effect(
                5,
                [pos[0] - PLAYFIELD_X, pos[1] - PLAYFIELD_Y, 0.0],
                rng,
                ctx,
                mgr,
            );
        }
        false
    }

    /// `Player::CalcDamageToEnemy` (`Player.cpp:817-937`).
    #[allow(clippy::too_many_arguments)]
    pub fn calc_damage_to_enemy(
        &mut self,
        center: [f32; 2],
        size: [f32; 2],
        bomb_in_use: bool,
        rng: &mut Rng,
        ctx: Option<&crate::effect::EffectCtx>,
        mgr: Option<&AnmManager>,
        enemy_hit_by_bomb: &mut i32,
    ) -> i32 {
        self.calc_damage_to_enemy_local(
            [center[0] - PLAYFIELD_X, center[1] - PLAYFIELD_Y],
            size,
            bomb_in_use,
            rng,
            ctx,
            mgr,
            enemy_hit_by_bomb,
        )
    }

    /// Playfield-local `Player::CalcDamageToEnemy` matching C++ `Enemy::pos`
    /// and `PlayerBullet::pos` directly in local `f32` coordinates.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn calc_damage_to_enemy_local(
        &mut self,
        enemy_local: [f32; 2],
        size: [f32; 2],
        bomb_in_use: bool,
        rng: &mut Rng,
        ctx: Option<&crate::effect::EffectCtx>,
        mgr: Option<&AnmManager>,
        enemy_hit_by_bomb: &mut i32,
    ) -> i32 {
        let center = [PLAYFIELD_X + enemy_local[0], PLAYFIELD_Y + enemy_local[1]];
        *enemy_hit_by_bomb = 0;
        if !self.state_timer_has_ticked() {
            return 0;
        }
        let enemy_local_x = enemy_local[0];
        let enemy_local_y = enemy_local[1];
        let enemy_left = enemy_local_x - size[0] * 0.5;
        let enemy_right = enemy_local_x + size[0] * 0.5;
        let enemy_top = enemy_local_y - size[1] * 0.5;
        let enemy_bottom = enemy_local_y + size[1] * 0.5;
        let mut damage = 0i32;

        let mut bullets = std::mem::take(&mut self.bullets);
        for bullet in &mut bullets {
            if bullet.bullet_state == 0
                || (bullet.bullet_state != 1 && bullet.bullet_state2 != 3)
            {
                continue;
            }
            let bx = if (bullet.x - (PLAYFIELD_X + bullet.local_x)).abs() > 1e-3 {
                bullet.x - PLAYFIELD_X
            } else {
                bullet.local_x
            };
            let by = if (bullet.y - (PLAYFIELD_Y + bullet.local_y)).abs() > 1e-3 {
                bullet.y - PLAYFIELD_Y
            } else {
                bullet.local_y
            };
            let left = bx - bullet.hitbox_size[0] * 0.5;
            let right = bx + bullet.hitbox_size[0] * 0.5;
            let top = by - bullet.hitbox_size[1] * 0.5;
            let bottom = by + bullet.hitbox_size[1] * 0.5;
            if top > enemy_bottom
                || left > enemy_right
                || bottom < enemy_top
                || right < enemy_left
            {
                continue;
            }
            if (bullet.bullet_state2 == 4 || bullet.bullet_state2 == 5)
                && bullet.timer % 2 != 0
            {
                continue;
            }
            match bullet.hit_callback {
                ShtHitFunc::None | ShtHitFunc::Landmine => {}
                ShtHitFunc::OnMissileHit => {
                    if self.on_missile_hit(bullet, center, rng, ctx, mgr) {
                        continue;
                    }
                }
                ShtHitFunc::SpawnHitParticles => {
                    self.bomb_particle_time = self.bomb_particle_time.wrapping_add(1);
                    if self.bomb_particle_time.is_multiple_of(8) {
                        Self::spawn_hit_effect(
                            5,
                            [bullet.x - PLAYFIELD_X, center[1] - PLAYFIELD_Y, 0.0],
                            rng,
                            ctx,
                            mgr,
                        );
                    }
                }
            }
            if !bomb_in_use {
                damage += bullet.damage;
            } else {
                let d = bullet.damage / 3;
                damage += if d != 0 { d } else { 1 };
            }
            if bullet.bullet_state2 != 4 && bullet.bullet_state2 != 5 {
                if bullet.bullet_state == 1 {
                    let next_idx = bullet.anm_file_idx + 32;
                    bullet.set_anm_script_with_rng(&self.anm_key, next_idx, mgr, rng);
                    Self::spawn_hit_effect(
                        5,
                        [bullet.x - PLAYFIELD_X, bullet.y - PLAYFIELD_Y, 0.0],
                        rng,
                        ctx,
                        mgr,
                    );
                }
                bullet.bullet_state = 2;
                if bullet.bullet_state2 != 3 {
                    bullet.vx /= 8.0;
                    bullet.vy /= 8.0;
                }
            }
        }
        self.bullets = bullets;

        for i in 0..self.bomb_damage_regions.len() {
            let region = self.bomb_damage_regions[i];
            if region.size[0] <= 0.0 {
                continue;
            }
            let rlx = if (region.pos[0] - (PLAYFIELD_X + region.local_pos[0])).abs() > 1e-3 {
                region.pos[0] - PLAYFIELD_X
            } else {
                region.local_pos[0]
            };
            let rly = if (region.pos[1] - (PLAYFIELD_Y + region.local_pos[1])).abs() > 1e-3 {
                region.pos[1] - PLAYFIELD_Y
            } else {
                region.local_pos[1]
            };
            let left = rlx - region.size[0] * 0.5;
            let right = rlx + region.size[0] * 0.5;
            let top = rly - region.size[1] * 0.5;
            let bottom = rly + region.size[1] * 0.5;
            if left > enemy_right
                || right < enemy_left
                || top > enemy_bottom
                || bottom < enemy_top
            {
                continue;
            }
            damage += region.lifetime;
            self.bomb_damage_regions[i].damage += region.lifetime;
            self.bomb_particle_time = self.bomb_particle_time.wrapping_add(1);
            if self.bomb_particle_time.is_multiple_of(4) {
                let effect_id = if i < 96 { 3 } else { 5 };
                Self::spawn_hit_effect(
                    effect_id,
                    [enemy_local_x, enemy_local_y, 0.0],
                    rng,
                    ctx,
                    mgr,
                );
            }
            if bomb_in_use {
                *enemy_hit_by_bomb = 1;
            }
        }
        damage
    }

    /// `Player::SpawnCancelRegionRect` (`Player.cpp:2027-2050`).
    pub fn spawn_cancel_region_rect(
        &mut self,
        center_x: f32,
        center_y: f32,
        size_x: f32,
        size_y: f32,
        item_type: i32,
    ) -> usize {
        let len = self.bomb_cancel_regions.len();
        let idx = self
            .bomb_cancel_regions
            .iter()
            .take(len.saturating_sub(1))
            .position(|region| region.size[0] == 0.0 && region.radius == 0.0)
            .unwrap_or(len.saturating_sub(1));
        self.bomb_cancel_regions[idx] = BombCancelRegion {
            pos: [center_x, center_y],
            local_pos: [center_x - PLAYFIELD_X, center_y - PLAYFIELD_Y],
            size: [size_x, size_y],
            radius: 0.0,
            radius_growth: 0.0,
            lifetime: 0,
            item_type,
        };
        idx
    }

    pub(crate) fn spawn_cancel_region_rect_local(
        &mut self,
        lx: f32,
        ly: f32,
        size_x: f32,
        size_y: f32,
        item_type: i32,
    ) -> usize {
        let len = self.bomb_cancel_regions.len();
        let idx = self
            .bomb_cancel_regions
            .iter()
            .take(len.saturating_sub(1))
            .position(|region| region.size[0] == 0.0 && region.radius == 0.0)
            .unwrap_or(len.saturating_sub(1));
        self.bomb_cancel_regions[idx] = BombCancelRegion {
            pos: [PLAYFIELD_X + lx, PLAYFIELD_Y + ly],
            local_pos: [lx, ly],
            size: [size_x, size_y],
            radius: 0.0,
            radius_growth: 0.0,
            lifetime: 0,
            item_type,
        };
        idx
    }

    /// `Player::SpawnCancelRegionCircle` (`Player.cpp:2052-2076`).
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_cancel_region_circle(
        &mut self,
        x: f32,
        y: f32,
        radius: f32,
        radius_growth: f32,
        lifetime: i32,
        item_type: i32,
    ) -> usize {
        let len = self.bomb_cancel_regions.len();
        let idx = self
            .bomb_cancel_regions
            .iter()
            .take(len.saturating_sub(1))
            .position(|region| region.size[0] == 0.0 && region.radius == 0.0)
            .unwrap_or(len.saturating_sub(1));
        self.bomb_cancel_regions[idx] = BombCancelRegion {
            pos: [x, y],
            local_pos: [x - PLAYFIELD_X, y - PLAYFIELD_Y],
            size: [0.0, 0.0],
            radius,
            radius_growth,
            lifetime,
            item_type,
        };
        idx
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_cancel_region_circle_local(
        &mut self,
        lx: f32,
        ly: f32,
        radius: f32,
        radius_growth: f32,
        lifetime: i32,
        item_type: i32,
    ) -> usize {
        let len = self.bomb_cancel_regions.len();
        let idx = self
            .bomb_cancel_regions
            .iter()
            .take(len.saturating_sub(1))
            .position(|region| region.size[0] == 0.0 && region.radius == 0.0)
            .unwrap_or(len.saturating_sub(1));
        self.bomb_cancel_regions[idx] = BombCancelRegion {
            pos: [PLAYFIELD_X + lx, PLAYFIELD_Y + ly],
            local_pos: [lx, ly],
            size: [0.0, 0.0],
            radius,
            radius_growth,
            lifetime,
            item_type,
        };
        idx
    }

    pub(crate) fn calc_bomb_collision_local(&mut self, local_center: [f32; 2], size: [f32; 2]) -> i32 {
        let left = local_center[0] - size[0] / 2.0;
        let right = local_center[0] + size[0] / 2.0;
        let top = local_center[1] - size[1] / 2.0;
        let bottom = local_center[1] + size[1] / 2.0;
        for region in &self.bomb_cancel_regions {
            if region.size[0] != 0.0 {
                let rlx = if (region.pos[0] - (PLAYFIELD_X + region.local_pos[0])).abs() > 1e-3 {
                    region.pos[0] - PLAYFIELD_X
                } else {
                    region.local_pos[0]
                };
                let rly = if (region.pos[1] - (PLAYFIELD_Y + region.local_pos[1])).abs() > 1e-3 {
                    region.pos[1] - PLAYFIELD_Y
                } else {
                    region.local_pos[1]
                };
                let r_left = rlx - region.size[0] / 2.0;
                let r_right = rlx + region.size[0] / 2.0;
                let r_top = rly - region.size[1] / 2.0;
                let r_bottom = rly + region.size[1] / 2.0;
                if !(r_left > right || r_right < left || r_top > bottom || r_bottom < top) {
                    self.item_type = region.item_type;
                    return 2;
                }
            } else if region.radius != 0.0 {
                let rlx = if (region.pos[0] - (PLAYFIELD_X + region.local_pos[0])).abs() > 1e-3 {
                    region.pos[0] - PLAYFIELD_X
                } else {
                    region.local_pos[0]
                };
                let rly = if (region.pos[1] - (PLAYFIELD_Y + region.local_pos[1])).abs() > 1e-3 {
                    region.pos[1] - PLAYFIELD_Y
                } else {
                    region.local_pos[1]
                };
                let dx = local_center[0] - rlx;
                let dy = local_center[1] - rly;
                if dx * dx + dy * dy < region.radius * region.radius {
                    self.item_type = region.item_type;
                    return 2;
                }
            }
        }
        0
    }

    /// `Player::CalcBombCollision` (`Player.cpp:940-992`). Returns `2` on
    /// collision and stores the item type in `self.item_type`.
    pub fn calc_bomb_collision(&mut self, center: [f32; 2], size: [f32; 2]) -> i32 {
        let left = center[0] - size[0] / 2.0;
        let right = center[0] + size[0] / 2.0;
        let top = center[1] - size[1] / 2.0;
        let bottom = center[1] + size[1] / 2.0;
        for region in &self.bomb_cancel_regions {
            if region.size[0] != 0.0 {
                let r_left = region.pos[0] - region.size[0] / 2.0;
                let r_right = region.pos[0] + region.size[0] / 2.0;
                let r_top = region.pos[1] - region.size[1] / 2.0;
                let r_bottom = region.pos[1] + region.size[1] / 2.0;
                if !(r_left > right || r_right < left || r_top > bottom || r_bottom < top) {
                    self.item_type = region.item_type;
                    return 2;
                }
            } else if region.radius != 0.0 {
                let dx = center[0] - region.pos[0];
                let dy = center[1] - region.pos[1];
                if dx * dx + dy * dy < region.radius * region.radius {
                    self.item_type = region.item_type;
                    return 2;
                }
            }
        }
        0
    }

    /// `Player::hitboxSize` (`Player.cpp:2427-2428`): the half-extent used by
    /// `CalcKillboxCollision` is `shooterData->hitboxRadius / 2`.
    #[must_use]
    pub fn hitbox_half_size(&self) -> [f32; 2] {
        let half = self
            .sht_header
            .as_ref()
            .map_or(2.0, |h| h.hitbox_radius / 2.0);
        [half, half]
    }

    /// `Player::grazeSize` (`Player.cpp:2430-2431`): the graze box half-extent
    /// is `shooterData->grabItemRadius / 2`.
    #[must_use]
    pub fn graze_half_size(&self) -> [f32; 2] {
        let half = self
            .sht_header
            .as_ref()
            .map_or(12.0, |h| h.grab_item_radius / 2.0);
        [half, half]
    }

    /// `Player::grabItemSize` (`Player.cpp:2433-2434`): fixed 12 px half-size
    /// added to the item box in `CalcItemBoxCollision`.
    pub const GRAB_ITEM_HALF_SIZE: f32 = 12.0;

    /// `Player::CalcKillboxCollision` (`Player.cpp:995-1034`).
    /// Returns `1` (`PLAYER_COLLISION_HIT`) or `2` (`PLAYER_COLLISION_BOMB`).
    pub fn calc_killbox_collision(
        &mut self,
        state: &mut GameState,
        rng: &mut Rng,
        center: [f32; 2],
        size: [f32; 2],
    ) -> i32 {
        self.calc_killbox_collision_with_mgr(state, rng, None, center, size)
    }

    /// `Player::CalcKillboxCollision` with a borrowed `AnmManager` for combat
    /// loops that already hold the global ANM mutex.
    pub fn calc_killbox_collision_with_mgr(
        &mut self,
        state: &mut GameState,
        rng: &mut Rng,
        mgr: Option<&AnmManager>,
        center: [f32; 2],
        size: [f32; 2],
    ) -> i32 {
        if std::env::var_os("TH07_FORCE_INVULN").is_some() {
            return 0;
        }
        self.item_type = 6; // ITEM_POINT_BULLET
        if self.calc_bomb_collision(center, size) != 0 {
            return 2;
        }
        let half = self.hitbox_half_size();
        // C++ `CheckHit` tests the cached `hitboxMin/Max`, which are only
        // refreshed by `HandleInput`; during Spawning they remain at the old
        // death position.
        let [px, py] = if self.player_state == PlayerState::Spawning {
            self.respawn_hitbox_center
        } else {
            [self.x, self.y]
        };
        let left = center[0] - size[0] / 2.0;
        let right = center[0] + size[0] / 2.0;
        let top = center[1] - size[1] / 2.0;
        let bottom = center[1] + size[1] / 2.0;
        if px - half[0] > right
            || py - half[1] > bottom
            || px + half[0] < left
            || py + half[1] < top
        {
            return 0;
        }
        state.replay_event_flags |= crate::replay::replay_event::PLAYER_HIT;
        if self.player_state == PlayerState::Border {
            self.break_border_with_rng(state, false, mgr, rng);
            return 1;
        }
        if self.player_state != PlayerState::Alive {
            return 1;
        }
        if std::env::var_os("TH07_TRACE_REPLAY").is_some() {
            eprintln!(
                "[hit] killbox center=({:.2},{:.2}) size=({:.2},{:.2}) player=({px:.2},{py:.2}) half=({:.2},{:.2})",
                center[0], center[1], size[0], size[1], half[0], half[1]
            );
        }
        reroll_rng(rng);
        self.die_with_rng_and_mgr(state, mgr, rng);
        1
    }

    /// `Player::CheckGraze` (`Player.cpp:1036-1069`). Returns `0` (none),
    /// `1` (`PLAYER_COLLISION_HIT`, the caller must call `ScoreGraze`) or `2`
    /// (`PLAYER_COLLISION_BOMB`, with `self.item_type` set by the region).
    pub fn check_graze(&mut self, center: [f32; 2], size: [f32; 2]) -> i32 {
        self.item_type = 6; // ITEM_POINT_BULLET
        if self.calc_bomb_collision(center, size) != 0 {
            return 2;
        }
        let half = self.graze_half_size();
        let left = center[0] - size[0] / 2.0 - 20.0;
        let top = center[1] - size[1] / 2.0 - 20.0;
        let right = center[0] + size[0] / 2.0 + 20.0;
        let bottom = center[1] + size[1] / 2.0 + 20.0;
        if matches!(self.player_state, PlayerState::Dead | PlayerState::Spawning) {
            return 0;
        }
        if self.x - half[0] > right
            || self.x + half[0] < left
            || self.y - half[1] > bottom
            || self.y + half[1] < top
        {
            return 0;
        }
        1
    }

    /// Playfield-local variant of `calc_killbox_collision_with_mgr` matching
    /// C++ `Player::CheckHit` in local `f32` coordinates.
    pub(crate) fn calc_killbox_collision_local_with_mgr(
        &mut self,
        state: &mut GameState,
        rng: &mut Rng,
        mgr: Option<&AnmManager>,
        local_center: [f32; 2],
        size: [f32; 2],
    ) -> i32 {
        if std::env::var_os("TH07_FORCE_INVULN").is_some() {
            return 0;
        }
        self.item_type = 6; // ITEM_POINT_BULLET
        let screen_center = [PLAYFIELD_X + local_center[0], PLAYFIELD_Y + local_center[1]];
        if self.calc_bomb_collision_local(local_center, size) != 0 {
            return 2;
        }
        let half = self.hitbox_half_size();
        let [px, py] = if self.player_state == PlayerState::Spawning {
            self.local_respawn_hitbox_center
        } else {
            self.local_xy()
        };
        let left = local_center[0] - size[0] / 2.0;
        let right = local_center[0] + size[0] / 2.0;
        let top = local_center[1] - size[1] / 2.0;
        let bottom = local_center[1] + size[1] / 2.0;
        if px - half[0] > right
            || py - half[1] > bottom
            || px + half[0] < left
            || py + half[1] < top
        {
            return 0;
        }
        state.replay_event_flags |= crate::replay::replay_event::PLAYER_HIT;
        if self.player_state == PlayerState::Border {
            self.break_border_with_rng(state, false, mgr, rng);
            return 1;
        }
        if self.player_state != PlayerState::Alive {
            return 1;
        }
        if std::env::var_os("TH07_TRACE_REPLAY").is_some() {
            eprintln!(
                "[hit] killbox center=({:.2},{:.2}) size=({:.2},{:.2}) player=({:.2},{:.2}) half=({:.2},{:.2})",
                screen_center[0],
                screen_center[1],
                size[0],
                size[1],
                PLAYFIELD_X + px,
                PLAYFIELD_Y + py,
                half[0],
                half[1]
            );
        }
        reroll_rng(rng);
        self.die_with_rng_and_mgr(state, mgr, rng);
        1
    }

    /// Playfield-local variant of `check_graze` matching C++ `Player::CheckGraze`.
    pub(crate) fn check_graze_local(&mut self, local_center: [f32; 2], size: [f32; 2]) -> i32 {
        self.item_type = 6; // ITEM_POINT_BULLET
        if self.calc_bomb_collision_local(local_center, size) != 0 {
            return 2;
        }
        let half = self.graze_half_size();
        let left = local_center[0] - size[0] / 2.0 - 20.0;
        let top = local_center[1] - size[1] / 2.0 - 20.0;
        let right = local_center[0] + size[0] / 2.0 + 20.0;
        let bottom = local_center[1] + size[1] / 2.0 + 20.0;
        if matches!(self.player_state, PlayerState::Dead | PlayerState::Spawning) {
            return 0;
        }
        let [px, py] = self.local_xy();
        if px - half[0] > right
            || px + half[0] < left
            || py - half[1] > bottom
            || py + half[1] < top
        {
            return 0;
        }
        1
    }

    /// Playfield-local variant of `calc_item_box_collision`.
    pub(crate) fn calc_item_box_collision_local(&self, local_center: [f32; 2], size: [f32; 2]) -> i32 {
        if !matches!(
            self.player_state,
            PlayerState::Alive | PlayerState::Invulnerable | PlayerState::Border
        ) {
            return 0;
        }
        let left = local_center[0] - size[0] / 2.0;
        let right = local_center[0] + size[0] / 2.0;
        let top = local_center[1] - size[1] / 2.0;
        let bottom = local_center[1] + size[1] / 2.0;
        let half = Self::GRAB_ITEM_HALF_SIZE;
        let [px, py] = self.local_xy();
        if px - half > right
            || px + half < left
            || py - half > bottom
            || py + half < top
        {
            return 0;
        }
        1
    }

    /// `Player::CalcItemBoxCollision` (`Player.cpp:1072-1097`).
    pub fn calc_item_box_collision(&self, center: [f32; 2], size: [f32; 2]) -> i32 {
        if !matches!(
            self.player_state,
            PlayerState::Alive | PlayerState::Invulnerable | PlayerState::Border
        ) {
            return 0;
        }
        let left = center[0] - size[0] / 2.0;
        let right = center[0] + size[0] / 2.0;
        let top = center[1] - size[1] / 2.0;
        let bottom = center[1] + size[1] / 2.0;
        let half = Self::GRAB_ITEM_HALF_SIZE;
        if self.x - half > right
            || self.x + half < left
            || self.y - half > bottom
            || self.y + half < top
        {
            return 0;
        }
        1
    }

    /// `Player::CalcLaserHitbox` (`Player.cpp:1099-1166`). Returns `0`
    /// (none), `1` (`PLAYER_COLLISION_HIT`) or `2` (`PLAYER_COLLISION_BOMB`;
    /// the caller runs `ScoreGraze`).
    #[allow(clippy::too_many_arguments)]
    pub fn calc_laser_hitbox(
        &mut self,
        state: &mut GameState,
        rng: &mut Rng,
        center: [f32; 2],
        size: [f32; 2],
        origin: [f32; 2],
        rotation: f32,
        can_graze: bool,
    ) -> i32 {
        self.calc_laser_hitbox_with_mgr(
            state, rng, None, center, size, origin, rotation, can_graze,
        )
    }

    /// `Player::CalcLaserHitbox` with a borrowed `AnmManager` for combat loops.
    #[allow(clippy::too_many_arguments)]
    pub fn calc_laser_hitbox_with_mgr(
        &mut self,
        state: &mut GameState,
        rng: &mut Rng,
        mgr: Option<&AnmManager>,
        center: [f32; 2],
        size: [f32; 2],
        origin: [f32; 2],
        rotation: f32,
        can_graze: bool,
    ) -> i32 {
        if std::env::var_os("TH07_FORCE_INVULN").is_some() {
            return 0;
        }
        // `Rotate` rotates the player position around the laser origin.
        let rel_x = self.x - origin[0];
        let rel_y = self.y - origin[1];
        let (sin, cos) = rotation.sin_cos();
        let rotated_x = cos * rel_x + sin * rel_y + origin[0];
        let rotated_y = cos * rel_y - sin * rel_x + origin[1];
        let half = self.hitbox_half_size();
        let player_left = rotated_x - half[0];
        let player_right = rotated_x + half[0];
        let player_top = rotated_y - half[1];
        let player_bottom = rotated_y + half[1];

        let l_left = center[0] - size[0] / 2.0;
        let l_right = center[0] + size[0] / 2.0;
        let l_top = center[1] - size[1] / 2.0;
        let l_bottom = center[1] + size[1] / 2.0;
        if !(player_left > l_right
            || player_right < l_left
            || player_top > l_bottom
            || player_bottom < l_top)
        {
            state.replay_event_flags |= crate::replay::replay_event::PLAYER_HIT;
            if self.player_state == PlayerState::Border {
                self.break_border_with_rng(state, false, mgr, rng);
                return 1;
            }
            if self.player_state != PlayerState::Alive {
                return 0;
            }
            reroll_rng(rng);
            self.die_with_rng_and_mgr(state, mgr, rng);
            return 1;
        }
        if !can_graze {
            return 0;
        }
        let g_left = l_left - 48.0;
        let g_top = l_top - 48.0;
        let g_right = l_right + 48.0;
        let g_bottom = l_bottom + 48.0;
        if player_left > g_right
            || player_right < g_left
            || player_top > g_bottom
            || player_bottom < g_top
        {
            return 0;
        }
        if matches!(self.player_state, PlayerState::Dead | PlayerState::Spawning) {
            return 0;
        }
        2
    }

    /// `Player::UpdateBombProjectiles` (`Player.cpp:1650-1665`): clears bomb
    /// damage-region widths and advances the cancel regions.
    pub(crate) fn clear_bomb_damage_regions(&mut self) {
        for region in &mut self.bomb_damage_regions {
            region.size[0] = 0.0;
        }
        for region in &mut self.bomb_cancel_regions {
            if region.lifetime <= 0 {
                region.radius = 0.0;
                region.size[0] = 0.0;
            } else {
                region.lifetime -= 1;
                region.radius += region.radius_growth;
            }
        }
    }
}

/// `GameManager::RerollRng` (`GameManager.hpp:68-78`) consumes five uint32
/// and three float draws from `g_Rng` at `+6543`; the checksum fields it fills
/// are not part of gameplay state in this port, but the RNG stream is kept exact.
fn reroll_rng(rng: &mut Rng) {
    for _ in 0..5 {
        let _ = rng.get_random_u32_in_range(100_000).wrapping_add(6543);
    }
    for _ in 0..3 {
        let _ = rng.get_random_f32_in_range(100_000.0) + 6543.0;
    }
}
