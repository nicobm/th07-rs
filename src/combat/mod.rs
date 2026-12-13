//! Touhou 07 combat engine: complete `.ecl` timeline & subroutine VM (jumps,
//! conditionals, math/RNG, call stack, callbacks, spellcards, lasers), real
//! `stg{N}enm.anm` enemy/boss sprites, real `etama.anm` bullet/item sprites,
//! grazing, and Supernatural Border / bomb bullet cancellation.

pub mod ecl_parser;

use crate::anm::{draw_solid_rect, global_anm, AnmManager, AnmVm};
use crate::core::Rng;
use crate::game::{GameState, Item, ItemKind};
use crate::player::Player;
use crate::sound::{global_sound, sfx};
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};
pub use ecl_parser::EclFile;

#[derive(Clone, Debug)]
pub struct EnemyBullet {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub angle: f32,
    pub radius: f32,
    pub sprite_id: i32,
    pub color: u32,
    pub grazed: bool,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct EnemyLaser {
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    pub length: f32,
    pub width: f32,
    pub timer: i32,
    pub active_start: i32,
    pub duration: i32,
    pub color: u32,
    pub grazed: bool,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveMode {
    /// `ENEMY_MOVE_AXIS`: `vx`/`vy` are integrated directly.
    Axis,
    /// `ENEMY_MOVE_POLAR`: `angle`/`speed` with angular velocity + acceleration.
    Polar,
    /// `ENEMY_MOVE_ORBIT`: circular motion around `move_interp_start_pos`.
    Orbit,
}

#[derive(Clone, Debug)]
pub struct Enemy {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub speed: f32,
    pub angle: f32,
    pub angular_vel: f32,
    pub accel: f32,
    /// `Enemy::moveMode` from `EnemyManager.hpp`.
    pub move_mode: MoveMode,
    /// `ECL_MOVE_ORBIT` state.
    pub orbit_angle: f32,
    pub orbit_angle_vel: f32,
    pub orbit_radius: f32,
    pub orbit_radial_vel: f32,
    pub move_interp_start_pos: [f32; 3],
    pub move_interp_timer: i32,
    pub move_interp_start_time: i32,
    /// `ECL_SET_MOVEMENT_BOUNDS` / `ECL_DISABLE_MOVEMENT_BOUNDS`.
    pub has_move_bounds: bool,
    pub lower_move_limit: [f32; 2],
    pub upper_move_limit: [f32; 2],
    pub hp: i32,
    pub max_hp: i32,
    pub invuln_timer: i32,
    pub item_drop: i32,
    pub score_value: u64,
    pub is_boss: bool,
    pub name: &'static str,
    pub spellcard: Option<String>,
    pub timer: i32,
    pub max_timer: i32,
    pub sub_id: Option<usize>,
    pub pc: usize,
    pub ecl_time: i32,
    /// `ECL_SET_WAIT_TIMER` (45): while non-zero the ECL context time is held.
    pub wait_timer: i32,
    pub call_stack: Vec<(usize, usize, i32)>,
    pub life_cb_threshold: i32,
    pub life_cb_sub: Option<usize>,
    pub timer_cb_threshold: i32,
    pub timer_cb_sub: Option<usize>,
    pub death_cb_sub: Option<usize>,
    pub vars_i: [i32; 8],
    pub vars_f: [f32; 8],
    pub vm: AnmVm,
    pub active: bool,
}

pub struct CombatWorld {
    pub stage_num: i32,
    pub enm_anm: String,
    pub ecl: Option<EclFile>,
    pub timeline_idx: usize,
    pub timeline_time: i32,
    pub pending_msg: Option<i32>,
    pub enemies: Vec<Enemy>,
    pub bullets: Vec<EnemyBullet>,
    pub lasers: Vec<EnemyLaser>,
    pub items: Vec<Item>,
    pub rng: Rng,
    pub boss_spawned: bool,
    pub stage_cleared: bool,
    pub clear_timer: i32,
}

struct EclStepOutputs {
    new_bullets: Vec<EnemyBullet>,
    new_lasers: Vec<EnemyLaser>,
    new_items: Vec<Item>,
    new_enemies: Vec<(usize, f32, f32, i32, i32, u64)>,
    clear_bullets: Option<bool>, // Some(true) = spawn items, Some(false) = no items
    clear_lasers: bool,
    remove_non_boss_enemies: bool,
}

impl Default for EclStepOutputs {
    fn default() -> Self {
        Self {
            new_bullets: Vec::new(),
            new_lasers: Vec::new(),
            new_items: Vec::new(),
            new_enemies: Vec::new(),
            clear_bullets: None,
            clear_lasers: false,
            remove_non_boss_enemies: false,
        }
    }
}

/// Shortest squared distance from point `(px, py)` to segment `(x0, y0)-(x1, y1)`.
fn point_to_segment_dist_sq(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 0.0001 {
        return (px - x0) * (px - x0) + (py - y0) * (py - y0);
    }
    let t = (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0);
    let cx = x0 + dx * t;
    let cy = y0 + dy * t;
    (px - cx) * (px - cx) + (py - cy) * (py - cy)
}

impl CombatWorld {
    pub fn new(stage: i32) -> Self {
        let ecl_name = format!("ecldata{stage}.ecl");
        let enm_anm = format!("stg{stage}enm.anm");
        if let Ok(mut anm) = global_anm().lock() {
            let _ = anm.load_anm(&enm_anm);
            let _ = anm.load_anm("etama.anm");
        }
        let ecl = crate::assets::read_game_file(&ecl_name)
            .ok()
            .and_then(|b| EclFile::parse(&b).ok());
        Self {
            stage_num: stage,
            enm_anm,
            ecl,
            timeline_idx: 0,
            timeline_time: 0,
            pending_msg: None,
            enemies: Vec::with_capacity(64),
            bullets: Vec::with_capacity(1024),
            lasers: Vec::with_capacity(32),
            items: Vec::with_capacity(256),
            rng: Rng::new((stage as u16).wrapping_mul(0x1337).wrapping_add(7)),
            boss_spawned: false,
            stage_cleared: false,
            clear_timer: 0,
        }
    }

    pub fn stage_boss_info(stage: i32) -> (&'static str, &'static str, &'static str) {
        match stage {
            1 => ("Letty Whiterock", "Cold Sign \"Lingering Cold\"", "th07_03.wav"),
            2 => ("Chen", "Hermit Sign \"Phoenix Egg\"", "th07_05.wav"),
            3 => ("Alice Margatroid", "Blue Sign \"Benevolent Orleans Dolls\"", "th07_07.wav"),
            4 => ("Prismriver Sisters", "Noisy Sign \"Phantom Dinning\"", "th07_09.wav"),
            5 => ("Youmu Konpaku", "Human World Sword \"Fasting of the Young Preta\"", "th07_11.wav"),
            6 => ("Yuyuko Saigyouji", "Ghostly Elegance \"Light Trap of Passing Away\"", "th07_13.wav"),
            7 => ("Ran Yakumo", "Shikigami \"Banquet of Twelve General Gods\"", "th07_16.wav"),
            _ => ("Yukari Yakumo", "Barrier \"Boundary of Life and Death\"", "th07_18.wav"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_enemy(
        enm_anm: &str,
        mgr: Option<&AnmManager>,
        sub_id: usize,
        screen_x: f32,
        screen_y: f32,
        life: i32,
        item_drop: i32,
        score_value: u64,
    ) -> Enemy {
        let mut vm = AnmVm::with_script(enm_anm, 0);
        // Never lock `global_anm()` here: callers already hold the frame's
        // `AnmManager` guard (a std `Mutex` is not re-entrant).
        if let Some(mgr) = mgr {
            vm.tick(mgr);
        }
        Enemy {
            x: screen_x,
            y: screen_y,
            vx: 0.0,
            vy: 1.0,
            speed: 1.0,
            angle: std::f32::consts::FRAC_PI_2,
            angular_vel: 0.0,
            accel: 0.0,
            move_mode: MoveMode::Axis,
            orbit_angle: 0.0,
            orbit_angle_vel: 0.0,
            orbit_radius: 0.0,
            orbit_radial_vel: 0.0,
            move_interp_start_pos: [screen_x, screen_y, 0.0],
            move_interp_timer: 0,
            move_interp_start_time: 0,
            has_move_bounds: false,
            lower_move_limit: [0.0, 0.0],
            upper_move_limit: [0.0, 0.0],
            hp: life,
            max_hp: life,
            invuln_timer: 0,
            item_drop,
            score_value,
            is_boss: false,
            name: "Fairy",
            spellcard: None,
            timer: 0,
            max_timer: 60 * 60,
            sub_id: Some(sub_id),
            pc: 0,
            ecl_time: 0,
            wait_timer: 0,
            call_stack: Vec::new(),
            life_cb_threshold: 0,
            life_cb_sub: None,
            timer_cb_threshold: 0,
            timer_cb_sub: None,
            death_cb_sub: None,
            vars_i: [0; 8],
            vars_f: [0.0; 8],
            vm,
            active: true,
        }
    }

    /// Cancels all enemy bullets into auto-collecting Star / Cherry items.
    pub fn cancel_all_bullets(&mut self, state: &mut GameState) {
        for b in &mut self.bullets {
            if b.active {
                b.active = false;
                self.items.push(Item {
                    kind: ItemKind::Star,
                    x: b.x,
                    y: b.y,
                    vy: -1.5,
                    auto_collect: true,
                    active: true,
                });
                state.add_cherry(100);
            }
        }
        self.bullets.clear();
        self.lasers.clear();
    }

    fn step_ecl_timeline(&mut self, dialogue_active: bool, mgr: Option<&AnmManager>) {
        if dialogue_active {
            return;
        }
        // Borrow the timeline out of `self.ecl` instead of deep-cloning the
        // whole `.ecl` file every frame (that clone dominated the update cost).
        let Some(ecl) = self.ecl.as_ref() else {
            return;
        };
        let Some(tl) = ecl.timelines.first() else {
            return;
        };

        while self.timeline_idx < tl.len() {
            let ins = &tl[self.timeline_idx];
            if i32::from(ins.time) > self.timeline_time {
                break;
            }
            match ins.opcode {
                0..=7 => {
                    let sub_id = ins.arg0.max(0) as usize;
                    let mut ex = ins.arg_f32(0);
                    let mut ey = ins.arg_f32(1);
                    if ex <= -990.0 {
                        ex = 32.0 + self.rng.get_random_f32_in_range(PLAYFIELD_W - 64.0);
                    }
                    if ey <= -990.0 {
                        ey = 16.0 + self.rng.get_random_f32_in_range(120.0);
                    }
                    let (life, item_drop, score) = if ins.opcode % 2 == 0 {
                        (
                            ins.arg_i32(3).max(15),
                            ins.arg_i32(4),
                            ins.arg_i32(5).max(500) as u64,
                        )
                    } else {
                        (60, 0, 1000)
                    };
                    let enemy = Self::make_enemy(
                        &self.enm_anm,
                        mgr,
                        sub_id,
                        PLAYFIELD_X + ex,
                        PLAYFIELD_Y + ey,
                        life,
                        item_drop,
                        score,
                    );
                    self.enemies.push(enemy);
                }
                10 => {
                    self.pending_msg = Some(i32::from(ins.arg0));
                }
                12 => {
                    if self.pending_msg.is_some() {
                        return;
                    }
                }
                _ => {}
            }
            self.timeline_idx += 1;
        }
        self.timeline_time += 1;
    }

    fn set_int_var(e: &mut Enemy, var_id: i32, val: i32) {
        if (10000..=10003).contains(&var_id) {
            e.vars_i[(var_id - 10000) as usize] = val;
        } else if (10012..=10015).contains(&var_id) {
            e.vars_i[(var_id - 10012 + 4) as usize] = val;
        }
    }

    /// `Enemy::ClampPos()` — clamps to `ECL_SET_MOVEMENT_BOUNDS` when armed.
    fn clamp_pos(e: &mut Enemy) {
        if !e.has_move_bounds {
            return;
        }
        e.x = e.x.clamp(e.lower_move_limit[0], e.upper_move_limit[0]);
        e.y = e.y.clamp(e.lower_move_limit[1], e.upper_move_limit[1]);
    }

    /// Reads an ECL int variable slot, mirroring `EclManager::GetVarValue`.
    fn get_int_var(e: &Enemy, var_id: i32) -> i32 {
        if (10000..=10003).contains(&var_id) {
            e.vars_i[(var_id - 10000) as usize]
        } else if (10012..=10015).contains(&var_id) {
            e.vars_i[(var_id - 10012 + 4) as usize]
        } else {
            0
        }
    }

    fn set_float_var(e: &mut Enemy, var_id: i32, val: f32) {
        if (10004..=10011).contains(&var_id) {
            e.vars_f[(var_id - 10004) as usize] = val;
        }
    }

    fn jump_by_offset(e: &mut Enemy, instrs: &[ecl_parser::EclInstr], cur_off: usize, rel: i32, new_time: i32) {
        let target = (cur_off as isize + rel as isize).max(0) as usize;
        if let Some(idx) = instrs.iter().position(|i| i.byte_offset >= target) {
            e.pc = idx;
            e.ecl_time = new_time;
        } else {
            e.pc = instrs.len();
        }
    }

    /// Executes one frame of an enemy's `.ecl` subroutine instructions.
    #[allow(clippy::too_many_arguments)]
    fn run_enemy_ecl(
        e: &mut Enemy,
        ecl: &EclFile,
        enm_anm: &str,
        mgr: Option<&AnmManager>,
        player_x: f32,
        player_y: f32,
        state: &mut GameState,
        rng: &mut Rng,
        out: &mut EclStepOutputs,
    ) {
        // `ECL_SET_WAIT_TIMER` (45) holds the context time for N frames.
        if e.wait_timer > 0 {
            e.wait_timer -= 1;
            return;
        }

        // Trigger life / timer callbacks
        if let Some(sub) = e.life_cb_sub {
            if e.hp <= e.life_cb_threshold {
                e.life_cb_sub = None;
                e.sub_id = Some(sub);
                e.pc = 0;
                e.ecl_time = 0;
            }
        }
        if let Some(sub) = e.timer_cb_sub {
            if e.timer >= e.timer_cb_threshold {
                e.timer_cb_sub = None;
                e.sub_id = Some(sub);
                e.pc = 0;
                e.ecl_time = 0;
            }
        }

        // `g_GameManager.difficultyMask` is `1 << difficulty` and an instruction
        // is *skipped* when the bit for the current difficulty is set
        // (`skipInstrOnDifficulty & difficultyMask != 0`).
        let diff_mask = 1u8 << ((state.difficulty as u8).min(3));
        let mut steps = 0usize;

        while steps < 48 {
            let Some(sub_id) = e.sub_id else {
                break;
            };
            let Some(instrs) = ecl.subs.get(sub_id) else {
                break;
            };
            if e.pc >= instrs.len() {
                if let Some((ret_sub, ret_pc, ret_time)) = e.call_stack.pop() {
                    e.sub_id = Some(ret_sub);
                    e.pc = ret_pc;
                    e.ecl_time = ret_time;
                    continue;
                }
                break;
            }
            let ins = &instrs[e.pc];
            if ins.time as i32 > e.ecl_time {
                break;
            }
            steps += 1;

            if ins.difficulty_mask != 0 && (ins.difficulty_mask & diff_mask) != 0 {
                e.pc += 1;
                continue;
            }

            let resolve_i = |enemy: &Enemy, idx: usize, rng: &mut Rng| -> i32 {
                let raw = ins.arg_i32(idx);
                if (ins.param_mask & (1 << idx)) == 0 {
                    return raw;
                }
                match raw {
                    10000..=10003 => enemy.vars_i[(raw - 10000) as usize],
                    10012..=10015 => enemy.vars_i[(raw - 10012 + 4) as usize],
                    10016 => state.difficulty as i32,
                    10017 => state.rank,
                    10025 => enemy.ecl_time,
                    10027 => enemy.hp,
                    10028 => state.shot_type as i32,
                    10055 => rng.get_random_u16() as i32,
                    _ => raw,
                }
            };
            let resolve_f = |enemy: &Enemy, idx: usize, rng: &mut Rng| -> f32 {
                let raw_i = ins.arg_i32(idx);
                let raw_f = ins.arg_f32(idx);
                if (ins.param_mask & (1 << idx)) == 0 {
                    return raw_f;
                }
                match raw_i {
                    10004..=10011 => enemy.vars_f[(raw_i - 10004) as usize],
                    10018 => enemy.x - PLAYFIELD_X,
                    10019 => enemy.y - PLAYFIELD_Y,
                    10021 => player_x - PLAYFIELD_X,
                    10022 => player_y - PLAYFIELD_Y,
                    10024 => (player_y - enemy.y).atan2(player_x - enemy.x),
                    10026 => ((player_x - enemy.x).powi(2) + (player_y - enemy.y).powi(2)).sqrt(),
                    10045 => enemy.angle,
                    10047 => enemy.speed,
                    10060 => rng.get_random_f32() * std::f32::consts::TAU - std::f32::consts::PI,
                    _ => raw_f,
                }
            };

            let cur_off = ins.byte_offset;
            match ins.id {
                1 => {
                    e.active = false;
                    return;
                }
                2 => {
                    // ECL_JUMP: arg0 = new_time, arg1 = relative byte offset
                    let new_time = ins.arg_i32(0);
                    let rel = ins.arg_i32(1);
                    Self::jump_by_offset(e, instrs, cur_off, rel, new_time);
                    continue;
                }
                3 => {
                    // ECL_DEC_JUMP: decrement the int variable named by arg2;
                    // fall through to ECL_JUMP while it stays above zero.
                    let var = ins.arg_i32(2);
                    let cur = Self::get_int_var(e, var).wrapping_sub(1);
                    Self::set_int_var(e, var, cur);
                    if cur > 0 {
                        let new_time = ins.arg_i32(0);
                        let rel = ins.arg_i32(1);
                        Self::jump_by_offset(e, instrs, cur_off, rel, new_time);
                        continue;
                    }
                }
                4 => {
                    let var = ins.arg_i32(0);
                    let val = resolve_i(e, 1, rng);
                    Self::set_int_var(e, var, val);
                }
                5 => {
                    let var = ins.arg_i32(0);
                    let val = resolve_f(e, 1, rng);
                    Self::set_float_var(e, var, val);
                }
                6 => {
                    // ECL_RAND
                    let var = ins.arg_i32(0);
                    let max = resolve_i(e, 1, rng).max(1) as u32;
                    Self::set_int_var(e, var, (rng.get_random_u32() % max) as i32);
                }
                7 => {
                    // ECL_RAND_ADD
                    let var = ins.arg_i32(0);
                    let max = resolve_i(e, 1, rng).max(1) as u32;
                    let base = resolve_i(e, 2, rng);
                    Self::set_int_var(e, var, base + (rng.get_random_u32() % max) as i32);
                }
                8 => {
                    // ECL_RAND_FLOAT
                    let var = ins.arg_i32(0);
                    let max = resolve_f(e, 1, rng);
                    Self::set_float_var(e, var, rng.get_random_f32() * max);
                }
                9 => {
                    // ECL_RAND_FLOAT_ADD
                    let var = ins.arg_i32(0);
                    let max = resolve_f(e, 1, rng);
                    let base = resolve_f(e, 2, rng);
                    Self::set_float_var(e, var, base + rng.get_random_f32() * max);
                }
                10 => {
                    let var = ins.arg_i32(0);
                    let v = if rng.get_random_u16() % 2 == 0 { 1 } else { -1 };
                    Self::set_int_var(e, var, v);
                }
                11 => {
                    let var = ins.arg_i32(0);
                    let v = if rng.get_random_u16() % 2 == 0 { 1.0 } else { -1.0 };
                    Self::set_float_var(e, var, v);
                }
                12..=16 => {
                    let var = ins.arg_i32(0);
                    let a = resolve_i(e, 1, rng);
                    let b = resolve_i(e, 2, rng);
                    let res = match ins.id {
                        12 => a.wrapping_add(b),
                        13 => a.wrapping_sub(b),
                        14 => a.wrapping_mul(b),
                        15 => if b != 0 { a / b } else { 0 },
                        _ => if b != 0 { a % b } else { 0 },
                    };
                    Self::set_int_var(e, var, res);
                }
                17 => {
                    // ECL_INC: increment the int variable named by arg0.
                    let var = ins.arg_i32(0);
                    let cur = Self::get_int_var(e, var).wrapping_add(1);
                    Self::set_int_var(e, var, cur);
                }
                18 => {
                    // ECL_DEC: decrement the int variable named by arg0.
                    let var = ins.arg_i32(0);
                    let cur = Self::get_int_var(e, var).wrapping_sub(1);
                    Self::set_int_var(e, var, cur);
                }
                19..=23 => {
                    let var = ins.arg_i32(0);
                    let a = resolve_f(e, 1, rng);
                    let b = resolve_f(e, 2, rng);
                    let res = match ins.id {
                        19 => a + b,
                        20 => a - b,
                        21 => a * b,
                        22 => if b.abs() > 1e-6 { a / b } else { 0.0 },
                        _ => if b.abs() > 1e-6 { a % b } else { 0.0 },
                    };
                    Self::set_float_var(e, var, res);
                }
                24 => {
                    let var = ins.arg_i32(0);
                    Self::set_float_var(e, var, resolve_f(e, 1, rng).sin());
                }
                25 => {
                    let var = ins.arg_i32(0);
                    Self::set_float_var(e, var, resolve_f(e, 1, rng).cos());
                }
                26 => {
                    // ECL_ATAN2: arg0 = target, then x1,y1,x2,y2
                    // (`atan2f(v4 - v2, v3 - v1)` in `EclManager.cpp`).
                    let var = ins.arg_i32(0);
                    let x1 = resolve_f(e, 1, rng);
                    let y1 = resolve_f(e, 2, rng);
                    let x2 = resolve_f(e, 3, rng);
                    let y2 = resolve_f(e, 4, rng);
                    Self::set_float_var(e, var, (y2 - y1).atan2(x2 - x1));
                }
                159 => {
                    // ECL_LERP: out = (v1 - v2) * v3 + v2
                    let var = ins.arg_i32(0);
                    let a = resolve_f(e, 1, rng);
                    let b = resolve_f(e, 2, rng);
                    let t = resolve_f(e, 3, rng);
                    Self::set_float_var(e, var, (a - b) * t + b);
                }
                28 | 30 | 32 | 34 | 36 | 38 => {
                    // Int conditional jumps: arg0=a, arg1=b, arg2=time, arg3=rel
                    let a = resolve_i(e, 0, rng);
                    let b = resolve_i(e, 1, rng);
                    let cond = match ins.id {
                        28 => a == b,
                        30 => a != b,
                        32 => a < b,
                        34 => a <= b,
                        36 => a > b,
                        _ => a >= b,
                    };
                    if cond {
                        let new_time = ins.arg_i32(2);
                        let rel = ins.arg_i32(3);
                        Self::jump_by_offset(e, instrs, cur_off, rel, new_time);
                        continue;
                    }
                }
                29 | 31 | 33 | 35 | 37 | 39 => {
                    // Float conditional jumps
                    let a = resolve_f(e, 0, rng);
                    let b = resolve_f(e, 1, rng);
                    let cond = match ins.id {
                        29 => (a - b).abs() < 1e-5,
                        31 => (a - b).abs() >= 1e-5,
                        33 => a < b,
                        35 => a <= b,
                        37 => a > b,
                        _ => a >= b,
                    };
                    if cond {
                        let new_time = ins.arg_i32(2);
                        let rel = ins.arg_i32(3);
                        Self::jump_by_offset(e, instrs, cur_off, rel, new_time);
                        continue;
                    }
                }
                40 => {
                    // ECL_NORMALIZE_ANGLE: `AddNormalizeAngle(v, 0.0f)`.
                    // The bounded helper (16 iterations, like `Global.cpp`)
                    // replaces two unbounded `while` loops that could spin
                    // forever on a huge or infinite angle.
                    let var = ins.arg_i32(0);
                    let a = resolve_f(e, 0, rng);
                    Self::set_float_var(e, var, crate::core::zun_math::reduce_angle(a));
                }
                45 => {
                    // ECL_SET_WAIT_TIMER: hold the context time for N frames.
                    e.wait_timer = resolve_i(e, 0, rng).max(0);
                }
                123 => {
                    // ECL_ADD_TIME: skip N frames of script time.
                    let amount = resolve_i(e, 0, rng).max(0);
                    e.ecl_time = e.ecl_time.saturating_add(amount);
                }
                125 => {
                    // ECL_SET_SCRIPT_WAIT_TIME: `g_Stage.scriptWaitTime`.
                    crate::player::stage::add_stage_script_wait(resolve_i(e, 0, rng));
                }
                41 => {
                    // ECL_SUB_CALL
                    let target_sub = resolve_i(e, 0, rng).max(0) as usize;
                    if e.call_stack.len() < 8 && target_sub < ecl.subs.len() {
                        e.call_stack.push((sub_id, e.pc + 1, e.ecl_time));
                        e.sub_id = Some(target_sub);
                        e.pc = 0;
                        e.ecl_time = 0;
                        continue;
                    }
                }
                42 => {
                    // ECL_SUB_RET
                    if let Some((ret_sub, ret_pc, ret_time)) = e.call_stack.pop() {
                        e.sub_id = Some(ret_sub);
                        e.pc = ret_pc;
                        e.ecl_time = ret_time;
                        continue;
                    }
                }
                46 => {
                    // ECL_SET_POS (+ `ClampPos()`)
                    e.x = PLAYFIELD_X + resolve_f(e, 0, rng);
                    e.y = PLAYFIELD_Y + resolve_f(e, 1, rng);
                    Self::clamp_pos(e);
                }
                47 => {
                    // ECL_SET_AXIS_SPEED → `ENEMY_MOVE_AXIS`
                    e.vx = resolve_f(e, 0, rng);
                    e.vy = resolve_f(e, 1, rng);
                    e.angle = e.vy.atan2(e.vx);
                    e.move_mode = MoveMode::Axis;
                }
                48 => {
                    // ECL_SET_ANGULAR_VEL → `ENEMY_MOVE_POLAR`
                    e.angular_vel = resolve_f(e, 0, rng);
                    e.move_mode = MoveMode::Polar;
                }
                49 => {
                    // ECL_SET_MOVE_SPEED → `ENEMY_MOVE_POLAR`
                    e.speed = resolve_f(e, 0, rng);
                    e.vx = e.angle.cos() * e.speed;
                    e.vy = e.angle.sin() * e.speed;
                    e.move_mode = MoveMode::Polar;
                }
                50 => {
                    // ECL_SET_MOVE_ACCEL → `ENEMY_MOVE_POLAR`
                    e.accel = resolve_f(e, 0, rng);
                    e.move_mode = MoveMode::Polar;
                }
                51 => {
                    // ECL_RAND_FLOAT_RANGE: out = rand * (max - min) + min
                    let var = ins.arg_i32(0);
                    let min = resolve_f(e, 1, rng);
                    let max = resolve_f(e, 2, rng);
                    Self::set_float_var(e, var, rng.get_random_f32_in_range(max - min) + min);
                }
                53 => {
                    // ECL_MOVE_AT_PLAYER → `ENEMY_MOVE_POLAR`
                    e.angle = (player_y - e.y).atan2(player_x - e.x) + resolve_f(e, 0, rng);
                    e.speed = resolve_f(e, 1, rng);
                    e.vx = e.angle.cos() * e.speed;
                    e.vy = e.angle.sin() * e.speed;
                    e.move_mode = MoveMode::Polar;
                }
                54 => {
                    // ECL_MOVE_DIR_TIME: angle + speed → `ENEMY_MOVE_POLAR`
                    e.angle = resolve_f(e, 0, rng);
                    e.speed = resolve_f(e, 1, rng);
                    e.vx = e.angle.cos() * e.speed;
                    e.vy = e.angle.sin() * e.speed;
                    e.move_mode = MoveMode::Polar;
                }
                55 => {
                    // ECL_MOVE_POS_TIME: head for (x, y) over `duration` frames.
                    let tx = PLAYFIELD_X + resolve_f(e, 0, rng);
                    let ty = PLAYFIELD_Y + resolve_f(e, 1, rng);
                    let dur = resolve_f(e, 3, rng).max(1.0);
                    e.vx = (tx - e.x) / dur;
                    e.vy = (ty - e.y) / dur;
                    e.angle = e.vy.atan2(e.vx);
                    e.move_mode = MoveMode::Axis;
                }
                56 => {
                    // ECL_MOVE_ORBIT → `ENEMY_MOVE_ORBIT`
                    e.move_interp_timer = resolve_i(e, 0, rng).max(0);
                    e.move_interp_start_time = e.move_interp_timer;
                    e.move_interp_start_pos = [
                        PLAYFIELD_X + resolve_f(e, 1, rng),
                        PLAYFIELD_Y + resolve_f(e, 2, rng),
                        0.0,
                    ];
                    e.orbit_angle = resolve_f(e, 4, rng);
                    e.orbit_angle_vel = resolve_f(e, 5, rng);
                    e.orbit_radius = resolve_f(e, 6, rng);
                    e.orbit_radial_vel = resolve_f(e, 7, rng);
                    e.move_mode = MoveMode::Orbit;
                }
                57 => {
                    // ECL_SET_ORBIT_RADIUS
                    e.orbit_radius = resolve_f(e, 0, rng);
                    e.orbit_radial_vel = resolve_f(e, 1, rng);
                }
                58 => {
                    // ECL_SET_ORBIT_ANGLE
                    e.orbit_angle = resolve_f(e, 0, rng);
                    e.orbit_angle_vel = resolve_f(e, 1, rng);
                }
                59..=61 => {
                    // ECL_SET_MOVE_INTERP_TIMER_{POLAR,RADIAL,INTERP}:
                    // arm a timed movement mode (the orbit/interp timers).
                    let frames = resolve_i(e, 0, rng).max(0);
                    e.move_interp_timer = frames;
                    e.move_interp_start_time = frames;
                    e.move_mode = if ins.id == 60 {
                        MoveMode::Orbit
                    } else {
                        MoveMode::Polar
                    };
                }
                62 => {
                    // ECL_SET_MOVEMENT_BOUNDS (playfield-local → screen space)
                    e.lower_move_limit = [
                        PLAYFIELD_X + resolve_f(e, 0, rng),
                        PLAYFIELD_Y + resolve_f(e, 1, rng),
                    ];
                    e.upper_move_limit = [
                        PLAYFIELD_X + resolve_f(e, 2, rng),
                        PLAYFIELD_Y + resolve_f(e, 3, rng),
                    ];
                    e.has_move_bounds = true;
                    Self::clamp_pos(e);
                }
                63 => {
                    // ECL_DISABLE_MOVEMENT_BOUNDS
                    e.has_move_bounds = false;
                }
                111 => {
                    // ECL_SET_TIMER
                    e.timer = resolve_i(e, 0, rng);
                }
                64..=72 => {
                    let sprite_type = ins.arg_i32(0).clamp(0, 15);
                    let color_idx = ins.arg_i32(1).clamp(0, 15);
                    let count1 = resolve_i(e, 2, rng).clamp(1, 32);
                    let count2 = resolve_i(e, 3, rng).clamp(1, 6);
                    let spd1 = resolve_f(e, 4, rng).clamp(0.6, 8.0);
                    let spd2 = resolve_f(e, 5, rng).clamp(0.4, 8.0);
                    let ang1 = resolve_f(e, 6, rng);
                    let ang2 = resolve_f(e, 7, rng);

                    let aimed = matches!(ins.id, 64 | 66 | 68);
                    let ring = matches!(ins.id, 66 | 67 | 68 | 69 | 71);
                    let base = if aimed {
                        (player_y - e.y).atan2(player_x - e.x) + ang1
                    } else {
                        ang1
                    };
                    let sprite_id = (sprite_type * 16 + color_idx).clamp(0, 167);
                    let col = match color_idx % 4 {
                        0 => 0xffff_6688,
                        1 => 0xff66_bbff,
                        2 => 0xff88_ffaa,
                        _ => 0xffff_ee77,
                    };

                    for layer in 0..count2 {
                        let t = if count2 > 1 {
                            layer as f32 / (count2 - 1) as f32
                        } else {
                            0.0
                        };
                        let spd = spd1 + (spd2 - spd1) * t;
                        for k in 0..count1 {
                            let a = if ring {
                                base + (k as f32 / count1 as f32) * std::f32::consts::TAU
                                    + if matches!(ins.id, 68 | 69) {
                                        std::f32::consts::PI / count1 as f32
                                    } else {
                                        0.0
                                    }
                            } else if ins.id == 70 || ins.id == 72 {
                                base + (rng.get_random_f32() - 0.5) * ang2.max(0.6)
                            } else {
                                base + (k as f32 - (count1 - 1) as f32 * 0.5) * ang2
                            };
                            out.new_bullets.push(EnemyBullet {
                                x: e.x,
                                y: e.y,
                                vx: a.cos() * spd,
                                vy: a.sin() * spd,
                                angle: a,
                                radius: 4.0,
                                sprite_id,
                                color: col,
                                grazed: false,
                                active: true,
                            });
                        }
                    }
                }
                80 => out.clear_bullets = Some(true),
                82 | 83 => {
                    // ECL_SPAWN_LASER_PATTERN_FIXED / MOVING
                    let angle = resolve_f(e, 2, rng);
                    let length = resolve_f(e, 4, rng).clamp(80.0, 520.0);
                    let width = resolve_f(e, 5, rng).clamp(6.0, 28.0);
                    let dur = resolve_i(e, 7, rng).clamp(45, 240);
                    out.new_lasers.push(EnemyLaser {
                        x: e.x,
                        y: e.y,
                        angle,
                        length,
                        width,
                        timer: 0,
                        active_start: 30,
                        duration: dur,
                        color: 0xffff_77dd,
                        grazed: false,
                        active: true,
                    });
                }
                90 => {
                    // ECL_BEGIN_SPELLCARD
                    let (_, default_spell, _) = Self::stage_boss_info(state.stage);
                    let name = if ins.args.len() > 16 {
                        let raw = &ins.args[16..];
                        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                        let decoded = crate::compat::shift_jis::decode_shift_jis(&raw[..end]);
                        if decoded.is_empty() {
                            default_spell.to_owned()
                        } else {
                            decoded
                        }
                    } else {
                        default_spell.to_owned()
                    };
                    e.spellcard = Some(name);
                    out.clear_bullets = Some(true);
                }
                91 => {
                    // ECL_END_SPELLCARD
                    e.spellcard = None;
                    state.add_score(100_000);
                    out.clear_bullets = Some(true);
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx::ENEMY_SPELLCARD_END);
                    }
                }
                92 | 93 => {
                    // ECL_SPAWN_ENEMY_ABS / REL
                    let child_sub = resolve_i(e, 0, rng).max(0) as usize;
                    let cx = resolve_f(e, 1, rng);
                    let cy = resolve_f(e, 2, rng);
                    let (sx, sy) = if ins.id == 92 {
                        (PLAYFIELD_X + cx, PLAYFIELD_Y + cy)
                    } else {
                        (e.x + cx, e.y + cy)
                    };
                    let life = resolve_i(e, 4, rng).max(15);
                    out.new_enemies.push((child_sub, sx, sy, life, 0, 1000));
                }
                94 => out.remove_non_boss_enemies = true,
                95 => {
                    // ECL_SET_ANM: `stg{N}enm.anm` script index in arg0.
                    // Uses the manager borrowed from `update` — never
                    // `global_anm().lock()` (that would re-enter the frame's
                    // own guard and deadlock the game loop).
                    let script_id = resolve_i(e, 0, rng).max(0) as u32;
                    e.vm = AnmVm::with_script(enm_anm, script_id);
                    if let Some(mgr) = mgr {
                        e.vm.tick(mgr);
                    }
                }
                99 => {
                    e.is_boss = resolve_i(e, 0, rng) >= 0;
                    if e.is_boss {
                        let (name, spell, bgm) = Self::stage_boss_info(state.stage);
                        e.name = name;
                        e.spellcard = Some(spell.to_owned());
                        if let Ok(mut snd) = global_sound().lock() {
                            snd.play_bgm_by_name(bgm);
                        }
                    }
                }
                105 => {
                    let sfx_id = resolve_i(e, 0, rng).max(0) as usize;
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx_id);
                    }
                }
                107 => {
                    e.death_cb_sub = Some(resolve_i(e, 0, rng).max(0) as usize);
                }
                110 | 139 => {
                    let life = resolve_i(e, 0, rng).max(10);
                    e.hp = life;
                    e.max_hp = life;
                }
                112 => e.life_cb_threshold = resolve_i(e, 0, rng),
                113 => e.life_cb_sub = Some(resolve_i(e, 0, rng).max(0) as usize),
                114 => {
                    // ECL_SET_TIMER_CALLBACK_THRESHOLD: also resets the timer
                    // (`enemy->timer = 0`) like `EclManager.cpp`.
                    e.timer_cb_threshold = resolve_i(e, 0, rng);
                    e.timer = 0;
                }
                115 => e.timer_cb_sub = Some(resolve_i(e, 0, rng).max(0) as usize),
                119 | 124 | 154 => {
                    let kind = if ins.id == 154 {
                        ItemKind::Point
                    } else if ins.id == 124 {
                        match resolve_i(e, 0, rng) {
                            0 => ItemKind::Power,
                            1 => ItemKind::Point,
                            2 => ItemKind::BigPower,
                            3 => ItemKind::Bomb,
                            4 => ItemKind::FullPower,
                            5 => ItemKind::Life,
                            _ => ItemKind::Cherry,
                        }
                    } else if state.power < 128 {
                        ItemKind::Power
                    } else {
                        ItemKind::Point
                    };
                    out.new_items.push(Item {
                        kind,
                        x: e.x,
                        y: e.y,
                        vy: -2.0,
                        auto_collect: false,
                        active: true,
                    });
                }
                134 => out.clear_lasers = true,
                142 => e.invuln_timer = resolve_i(e, 0, rng).max(0),
                146 => out.clear_bullets = Some(false),
                148 => {
                    e.life_cb_threshold = resolve_i(e, 0, rng);
                    e.life_cb_sub = Some(resolve_i(e, 1, rng).max(0) as usize);
                }
                160 => {
                    let amt = resolve_i(e, 0, rng);
                    if state.add_cherry_plus(amt) {
                        if let Ok(snd) = global_sound().lock() {
                            snd.play_sfx(sfx::BORDER_ACTIVATE);
                        }
                    }
                }
                _ => {}
            }
            e.pc += 1;
        }
        e.ecl_time += 1;
    }

    /// Advances enemies, bullets, lasers, items, collisions, and Supernatural Border.
    /// Returns `true` if the player ran out of lives (Game Over).
    pub fn update(
        &mut self,
        player: &mut Player,
        state: &mut GameState,
        bomb_activated: bool,
        dialogue_active: bool,
    ) -> bool {
        state.stage_frame += 1;

        if bomb_activated {
            self.cancel_all_bullets(state);
            for e in &mut self.enemies {
                if e.active && e.invuln_timer == 0 {
                    e.hp -= 240;
                }
            }
        }

        if state.tick_border() {
            self.cancel_all_bullets(state);
            if let Ok(snd) = global_sound().lock() {
                snd.play_sfx(sfx::BORDER_BREAK);
            }
        }

        // Exactly ONE `global_anm()` lock for the whole frame. `run_enemy_ecl`,
        // `make_enemy` and `AnmVm::tick` all borrow this guard: taking the
        // manager lock again inside them re-enters a non-reentrant std::Mutex
        // and hangs the loop on the first `ECL_SET_ANM` (95) instruction.
        let mut out = EclStepOutputs::default();
        let anm_guard = global_anm().lock().ok();
        let mgr = anm_guard.as_deref();

        self.step_ecl_timeline(dialogue_active, mgr);

        {
            // Borrow the ECL script without deep-cloning it every frame.
            let Self {
                enemies,
                ecl,
                enm_anm,
                rng,
                ..
            } = self;
            for e in enemies.iter_mut() {
                if !e.active {
                    continue;
                }
                e.timer += 1;
                if e.invuln_timer > 0 {
                    e.invuln_timer -= 1;
                }
                if let Some(ecl) = ecl.as_ref() {
                    Self::run_enemy_ecl(
                        e,
                        ecl,
                        enm_anm.as_str(),
                        mgr,
                        player.x,
                        player.y,
                        state,
                        rng,
                        &mut out,
                    );
                }
                if let Some(mgr) = mgr {
                    e.vm.tick(mgr);
                }

                // `EclManager.cpp` movement block, keyed by `Enemy::moveMode`.
                match e.move_mode {
                    MoveMode::Axis => {}
                    MoveMode::Polar => {
                        e.angle =
                            crate::core::zun_math::reduce_angle(e.angle + e.angular_vel);
                        e.speed += e.accel;
                        e.vx = e.angle.cos() * e.speed;
                        e.vy = e.angle.sin() * e.speed;
                    }
                    MoveMode::Orbit => {
                        e.orbit_angle =
                            crate::core::zun_math::reduce_angle(e.orbit_angle + e.orbit_angle_vel);
                        e.orbit_radius += e.orbit_radial_vel;
                        let tx = e.move_interp_start_pos[0]
                            + e.orbit_angle.cos() * e.orbit_radius;
                        let ty = e.move_interp_start_pos[1]
                            + e.orbit_angle.sin() * e.orbit_radius;
                        e.vx = tx - e.x;
                        e.vy = ty - e.y;
                        e.angle = e.vy.atan2(e.vx);
                        if e.move_interp_start_time > 0 {
                            e.move_interp_timer -= 1;
                            if e.move_interp_timer <= 0 {
                                e.move_mode = MoveMode::Axis;
                            }
                        }
                    }
                }
                e.x += e.vx;
                e.y += e.vy;
                Self::clamp_pos(e);

                if !e.is_boss
                    && (e.y > PLAYFIELD_Y + PLAYFIELD_H + 40.0
                        || e.y < PLAYFIELD_Y - 80.0
                        || e.x < PLAYFIELD_X - 64.0
                        || e.x > PLAYFIELD_X + PLAYFIELD_W + 64.0)
                {
                    e.active = false;
                }
            }
        }

        if let Some(spawn_items) = out.clear_bullets {
            if spawn_items {
                self.cancel_all_bullets(state);
            } else {
                self.bullets.clear();
            }
        }
        if out.clear_lasers {
            self.lasers.clear();
        }
        if out.remove_non_boss_enemies {
            self.enemies.retain(|e| e.is_boss);
        }
        for (sub, sx, sy, life, drop_id, sc) in out.new_enemies {
            let enemy = Self::make_enemy(&self.enm_anm, mgr, sub, sx, sy, life, drop_id, sc);
            self.enemies.push(enemy);
        }
        self.bullets.extend(out.new_bullets);
        self.lasers.extend(out.new_lasers);
        self.items.extend(out.new_items);
        drop(anm_guard);

        // Homing & player bullet hits
        for pb in &mut player.bullets {
            if !pb.active {
                continue;
            }
            if pb.homing {
                if let Some(target) = self.enemies.iter().find(|e| e.active) {
                    let ang = (target.y - pb.y).atan2(target.x - pb.x);
                    pb.vx = pb.vx * 0.8 + ang.cos() * 11.0 * 0.2;
                    pb.vy = pb.vy * 0.8 + ang.sin() * 11.0 * 0.2;
                }
            }
            for e in &mut self.enemies {
                if !e.active || e.invuln_timer > 0 {
                    continue;
                }
                let hit_r = if e.is_boss { 28.0 } else { 16.0 };
                let dx = pb.x - e.x;
                let dy = pb.y - e.y;
                if dx * dx + dy * dy <= hit_r * hit_r {
                    pb.active = false;
                    e.hp -= pb.damage;
                    state.add_score(100);
                    state.add_cherry(20);
                    if state.add_cherry_plus(35) {
                        if let Ok(snd) = global_sound().lock() {
                            snd.play_sfx(sfx::BORDER_ACTIVATE);
                        }
                    }
                    break;
                }
            }
        }

        // Defeated enemies & item drops
        let mut boss_defeated = false;
        for e in &mut self.enemies {
            if e.active && e.hp <= 0 {
                if let Some(cb) = e.death_cb_sub.take() {
                    e.hp = 1;
                    e.sub_id = Some(cb);
                    e.pc = 0;
                    e.ecl_time = 0;
                    continue;
                }
                e.active = false;
                if e.is_boss {
                    boss_defeated = true;
                    state.add_score(250_000);
                    for i in 0..10 {
                        let ox = (i as f32 - 4.5) * 14.0;
                        self.items.push(Item {
                            kind: if i % 2 == 0 { ItemKind::Point } else { ItemKind::Cherry },
                            x: e.x + ox,
                            y: e.y,
                            vy: -2.5,
                            auto_collect: true,
                            active: true,
                        });
                    }
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx::ENEMY_SPELLCARD_END);
                    }
                } else {
                    state.add_score(e.score_value);
                    let kind = match e.item_drop {
                        0 => ItemKind::Power,
                        1 => ItemKind::Point,
                        2 => ItemKind::BigPower,
                        3 => ItemKind::Bomb,
                        4 => ItemKind::FullPower,
                        5 => ItemKind::Life,
                        6 => ItemKind::Cherry,
                        _ => match self.rng.get_random_u16() % 3 {
                            0 => ItemKind::Power,
                            1 => ItemKind::Point,
                            _ => ItemKind::Cherry,
                        },
                    };
                    self.items.push(Item {
                        kind,
                        x: e.x,
                        y: e.y,
                        vy: -2.0,
                        auto_collect: false,
                        active: true,
                    });
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx::ENEMY_DAMAGED);
                    }
                }
            }
        }
        self.enemies.retain(|e| e.active);
        if boss_defeated {
            self.cancel_all_bullets(state);
            self.stage_cleared = true;
            self.clear_timer = 150;
        }

        // Update bullets, lasers, graze, and player hit detection
        let mut hit_player = false;
        for b in &mut self.bullets {
            if !b.active {
                continue;
            }
            b.x += b.vx;
            b.y += b.vy;
            if b.x < PLAYFIELD_X - 16.0
                || b.x > PLAYFIELD_X + PLAYFIELD_W + 16.0
                || b.y < PLAYFIELD_Y - 16.0
                || b.y > PLAYFIELD_Y + PLAYFIELD_H + 16.0
            {
                b.active = false;
                continue;
            }
            let dx = b.x - player.x;
            let dy = b.y - player.y;
            let dist_sq = dx * dx + dy * dy;
            if !b.grazed && dist_sq < 24.0 * 24.0 {
                b.grazed = true;
                state.graze += 1;
                state.add_score(500);
                state.add_cherry(150);
                if state.add_cherry_plus(250) {
                    if let Ok(snd) = global_sound().lock() {
                        snd.play_sfx(sfx::BORDER_ACTIVATE);
                    }
                }
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::GRAZE);
                }
            }
            let hit_r = b.radius + 2.2;
            if player.invuln_timer == 0 && dist_sq < hit_r * hit_r {
                b.active = false;
                hit_player = true;
            }
        }
        self.bullets.retain(|b| b.active);

        for l in &mut self.lasers {
            if !l.active {
                continue;
            }
            l.timer += 1;
            if l.timer >= l.duration {
                l.active = false;
                continue;
            }
            if l.timer >= l.active_start {
                let x1 = l.x + l.angle.cos() * l.length;
                let y1 = l.y + l.angle.sin() * l.length;
                let d_sq = point_to_segment_dist_sq(player.x, player.y, l.x, l.y, x1, y1);
                let graze_r = l.width * 0.5 + 16.0;
                if !l.grazed && d_sq < graze_r * graze_r {
                    l.grazed = true;
                    state.graze += 1;
                    state.add_score(500);
                }
                let hit_r = (l.width * 0.35).max(2.5);
                if player.invuln_timer == 0 && d_sq < hit_r * hit_r {
                    hit_player = true;
                }
            }
        }
        self.lasers.retain(|l| l.active);

        if hit_player {
            if state.border_timer > 0 {
                state.border_timer = 0;
                player.invuln_timer = 120;
                self.cancel_all_bullets(state);
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::BORDER_BREAK);
                }
            } else {
                state.lives -= 1;
                state.bombs = state.shot_type.initial_bombs();
                state.cherry = (state.cherry * 2) / 3;
                state.cherry_plus = 0;
                player.invuln_timer = 180;
                self.cancel_all_bullets(state);
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::PICHUN);
                }
                if state.lives < 0 {
                    return true;
                }
            }
        }

        // Update items & Point-of-Collection auto-collect
        let at_poc = player.y <= PLAYFIELD_Y + 116.0 && state.power >= 128;
        for item in &mut self.items {
            if !item.active {
                continue;
            }
            if at_poc || state.border_timer > 0 {
                item.auto_collect = true;
            }
            if item.auto_collect {
                let ang = (player.y - item.y).atan2(player.x - item.x);
                item.x += ang.cos() * 7.5;
                item.y += ang.sin() * 7.5;
            } else {
                item.vy = (item.vy + 0.08).min(2.6);
                item.y += item.vy;
            }
            let dx = item.x - player.x;
            let dy = item.y - player.y;
            if dx * dx + dy * dy < 22.0 * 22.0 {
                item.active = false;
                match item.kind {
                    ItemKind::Power => {
                        state.power = (state.power + 1).min(128);
                        state.add_score(1_000);
                    }
                    ItemKind::BigPower => {
                        state.power = (state.power + 8).min(128);
                        state.add_score(5_000);
                    }
                    ItemKind::FullPower => {
                        state.power = 128;
                        state.add_score(10_000);
                    }
                    ItemKind::Point => {
                        if state.collect_point_item(at_poc) {
                            if let Ok(snd) = global_sound().lock() {
                                snd.play_sfx(sfx::EXTEND);
                            }
                        }
                    }
                    ItemKind::Bomb => state.bombs = (state.bombs + 1).min(8),
                    ItemKind::Life => state.lives = (state.lives + 1).min(8),
                    ItemKind::Cherry => {
                        state.add_cherry(1_000);
                        if state.add_cherry_plus(1_000) {
                            if let Ok(snd) = global_sound().lock() {
                                snd.play_sfx(sfx::BORDER_ACTIVATE);
                            }
                        }
                        state.add_score(2_000);
                    }
                    ItemKind::Star => {
                        state.add_score(500);
                        state.add_cherry(100);
                    }
                }
                if let Ok(snd) = global_sound().lock() {
                    snd.play_sfx(sfx::ITEM_GET);
                }
            } else if item.y > PLAYFIELD_Y + PLAYFIELD_H + 16.0 {
                item.active = false;
            }
        }
        self.items.retain(|i| i.active);

        if self.stage_cleared && self.clear_timer > 0 {
            self.clear_timer -= 1;
        }
        false
    }

    #[must_use]
    pub fn active_boss(&self) -> Option<&Enemy> {
        self.enemies.iter().find(|e| e.active && e.is_boss)
    }

    pub fn draw(&self) {
        let anm_guard = global_anm().lock().ok();

        for item in &self.items {
            let local_sp = match item.kind {
                ItemKind::Power => 14,
                ItemKind::Point => 15,
                ItemKind::BigPower => 16,
                ItemKind::Bomb => 17,
                ItemKind::FullPower => 18,
                ItemKind::Life => 19,
                ItemKind::Cherry => 20,
                ItemKind::Star => 21,
            };
            let drew = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_entry_sprite("etama.anm", 1, local_sp, item.x, item.y, 1.0, 1.0, 0.0, 0xffff_ffff, false)
            });
            if !drew {
                let col = match item.kind {
                    ItemKind::Power | ItemKind::BigPower | ItemKind::FullPower => 0xffff_4444,
                    ItemKind::Point => 0xff44_88ff,
                    ItemKind::Bomb => 0xff44_ff66,
                    ItemKind::Life => 0xffff_44cc,
                    ItemKind::Cherry => 0xffff_aadd,
                    ItemKind::Star => 0xffff_ee88,
                };
                draw_solid_rect(item.x - 4.0, item.y - 4.0, 8.0, 8.0, col, false);
            }
        }

        for e in &self.enemies {
            let sp_id = if e.vm.active_sprite_id >= 0 {
                e.vm.active_sprite_id
            } else if e.is_boss {
                32
            } else {
                0
            };
            let drew = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_sprite(&self.enm_anm, sp_id, e.x, e.y, 1.0, 1.0, 0.0, 0xffff_ffff, false)
            });
            if !drew {
                if e.is_boss {
                    draw_solid_rect(e.x - 18.0, e.y - 22.0, 36.0, 44.0, 0xffff_77cc, false);
                } else {
                    draw_solid_rect(e.x - 10.0, e.y - 10.0, 20.0, 20.0, 0xff77_bbff, false);
                }
            }
        }

        // Lasers (rendered as segmented glowing beams)
        for l in &self.lasers {
            let active = l.timer >= l.active_start;
            let w = if active { l.width } else { 2.0 };
            let col = if active { l.color } else { 0x88ff_ccff };
            let steps = (l.length / 10.0).ceil().max(1.0) as usize;
            for i in 0..steps {
                let d = i as f32 * 10.0;
                let px = l.x + l.angle.cos() * d;
                let py = l.y + l.angle.sin() * d;
                draw_solid_rect(px - w * 0.5, py - w * 0.5, w, w, col, true);
            }
        }

        for b in &self.bullets {
            let rot = b.angle + std::f32::consts::FRAC_PI_2;
            let drew = anm_guard.as_ref().is_some_and(|anm| {
                anm.draw_entry_sprite("etama.anm", 0, b.sprite_id, b.x, b.y, 1.0, 1.0, rot, 0xffff_ffff, false)
            });
            if !drew {
                let d = b.radius * 2.0;
                draw_solid_rect(b.x - b.radius, b.y - b.radius, d, d, b.color, true);
                draw_solid_rect(b.x - 2.0, b.y - 2.0, 4.0, 4.0, 0xffff_ffff, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::ecl_parser::EclInstr;
    use crate::game::{Difficulty, ShotType};
    use std::sync::mpsc;
    use std::time::Duration;

    /// Builds a synthetic `EclInstr` whose 32-bit little-endian `args` are `args`.
    fn ins(id: i16, time: u32, byte_offset: usize, args: &[i32]) -> EclInstr {
        let mut bytes = Vec::with_capacity(args.len() * 4);
        for a in args {
            bytes.extend_from_slice(&a.to_le_bytes());
        }
        EclInstr {
            byte_offset,
            time,
            id,
            size: 12,
            difficulty_mask: 0,
            param_mask: 0,
            args: bytes,
        }
    }

    fn world_with_sub(sub: Vec<EclInstr>) -> CombatWorld {
        let mut world = CombatWorld::new(1);
        world.enemies.clear();
        world.ecl = Some(EclFile {
            sub_count: 1,
            timeline_count: 0,
            timelines: Vec::new(),
            subs: vec![sub],
        });
        world
    }

    fn enemy_running(sub_id: usize) -> Enemy {
        let mut e = CombatWorld::make_enemy("stg1enm.anm", None, 1, 192.0, 100.0, 100, 0, 1000);
        e.sub_id = Some(sub_id);
        e
    }

    fn step_enemy(e: &mut Enemy, world: &CombatWorld) {
        let ecl = world.ecl.as_ref().expect("synthetic ecl");
        let mut state = GameState::default();
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            e,
            ecl,
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
        );
    }

    #[test]
    fn laser_segment_distance_check() {
        let d_on = point_to_segment_dist_sq(50.0, 10.0, 0.0, 10.0, 100.0, 10.0);
        assert!(d_on < 0.001);
        let d_off = point_to_segment_dist_sq(50.0, 20.0, 0.0, 10.0, 100.0, 10.0);
        assert!((d_off - 100.0).abs() < 0.01);
    }

    #[test]
    fn inc_and_dec_operate_on_the_named_variable() {
        // ECL_SET_INT var1 = 5, then INC INC DEC, mirroring
        // `*GET_INT_PTR(enemy, 0) += 1` in `EclManager.cpp`.
        let world = world_with_sub(vec![
            ins(4, 0, 0, &[10000, 5]),
            ins(17, 0, 12, &[10000]),
            ins(17, 0, 24, &[10000]),
            ins(18, 0, 36, &[10000]),
        ]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert_eq!(e.vars_i[0], 6);
    }

    #[test]
    fn dec_jump_loops_until_the_counter_hits_zero() {
        // var1 = 3, then ECL_DEC_JUMP back onto itself (relative offset 0).
        let world = world_with_sub(vec![
            ins(3, 0, 0, &[0, 0, 10000]),
            ins(1, 0, 12, &[]), // ECL_UNIMP: deactivate
        ]);
        let mut e = enemy_running(0);
        e.vars_i[0] = 3;
        step_enemy(&mut e, &world);
        assert_eq!(e.vars_i[0], 0);
        assert!(
            !e.active,
            "DEC_JUMP should fall through to the next instruction"
        );
    }

    #[test]
    fn skip_instr_on_difficulty_matches_gamemanager_difficulty_mask() {
        let mut skipped = ins(4, 0, 0, &[10000, 7]);
        skipped.difficulty_mask = 1 << (Difficulty::Normal as u8);

        let ecl = world_with_sub(vec![skipped.clone()]);
        let mut e = enemy_running(0);
        let mut state = GameState::new(Difficulty::Normal, ShotType::ReimuA, 1, false);
        let mut rng = Rng::new(1);
        let mut out = EclStepOutputs::default();
        CombatWorld::run_enemy_ecl(
            &mut e,
            ecl.ecl.as_ref().unwrap(),
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
        );
        assert_eq!(
            e.vars_i[0], 0,
            "instruction marked for Normal must be skipped"
        );

        // The same instruction still runs on Easy.
        let ecl = world_with_sub(vec![skipped]);
        let mut e = enemy_running(0);
        let mut state = GameState::new(Difficulty::Easy, ShotType::ReimuA, 1, false);
        CombatWorld::run_enemy_ecl(
            &mut e,
            ecl.ecl.as_ref().unwrap(),
            "stg1enm.anm",
            None,
            0.0,
            0.0,
            &mut state,
            &mut rng,
            &mut out,
        );
        assert_eq!(e.vars_i[0], 7);
    }

    #[test]
    fn wait_timer_holds_ecl_time() {
        let world = world_with_sub(vec![ins(45, 0, 0, &[2])]);
        let mut e = enemy_running(0);
        step_enemy(&mut e, &world);
        assert_eq!(e.wait_timer, 2, "ECL_SET_WAIT_TIMER arms the hold");
        assert_eq!(e.ecl_time, 1);

        // The next two frames are held: `ecl_time` stays put.
        step_enemy(&mut e, &world);
        assert_eq!(e.wait_timer, 1);
        assert_eq!(e.ecl_time, 1, "wait timer must hold the context time");

        step_enemy(&mut e, &world);
        assert_eq!(e.wait_timer, 0);
        assert_eq!(e.ecl_time, 1);

        step_enemy(&mut e, &world);
        assert_eq!(e.ecl_time, 2);
    }

    #[test]
    fn orbit_mode_moves_toward_the_orbit_target() {
        let mut world = world_with_sub(Vec::new());
        let mut e = enemy_running(0);
        e.sub_id = None;
        e.move_mode = MoveMode::Orbit;
        e.move_interp_start_pos = [192.0, 200.0, 0.0];
        e.orbit_angle = 0.0;
        e.orbit_angle_vel = 0.0;
        e.orbit_radius = 50.0;
        e.orbit_radial_vel = 0.0;
        e.move_interp_start_time = 0;
        e.x = 192.0;
        e.y = 200.0;
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        world.update(&mut player, &mut state, false, false);

        let e = &world.enemies[0];
        assert!(e.x > 192.0, "orbit target is +50 on x, so the enemy moves right");
        assert!((e.y - 200.0).abs() < 0.01, "y should not change at angle 0");
    }

    #[test]
    fn movement_bounds_clamp_the_enemy() {
        let world_ins = vec![
            ins(
                62,
                0,
                0,
                &[
                    100.0f32.to_bits() as i32,
                    100.0f32.to_bits() as i32,
                    200.0f32.to_bits() as i32,
                    200.0f32.to_bits() as i32,
                ],
            ),
            ins(47, 0, 12, &[40.0f32.to_bits() as i32, 0]),
        ];
        let mut world = world_with_sub(world_ins);
        let mut e = enemy_running(0);
        e.x = 150.0;
        e.y = 100.0; // above the lower y bound
        world.enemies.push(e);

        let mut player = Player::new(ShotType::ReimuA);
        let mut state = GameState::default();
        for _ in 0..3 {
            world.update(&mut player, &mut state, false, false);
        }
        let e = &world.enemies[0];
        assert!(e.y >= PLAYFIELD_Y + 100.0 - 0.001, "lower bound must clamp y");
        assert!(
            e.x <= PLAYFIELD_X + 200.0 + 0.001,
            "upper bound must clamp x (got {})",
            e.x
        );
    }

    /// `ECL_SET_ANM` (95) used to re-lock `global_anm()` while `update` already
    /// held it, which deadlocked the whole game on the first enemy that set a
    /// sprite (in-game froze ~1s after the stage started). This test drives
    /// `update` on a watchdog timer: if the manager lock is ever taken twice on
    /// one thread again, it fails instead of hanging silently.
    #[test]
    fn set_anm_does_not_deadlock_the_update_loop() {
        let mut world = world_with_sub(vec![ins(95, 0, 0, &[3])]);
        world.enemies.push(enemy_running(0));

        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let mut player = Player::new(ShotType::ReimuA);
            let mut state = GameState::default();
            for _ in 0..3 {
                world.update(&mut player, &mut state, false, false);
            }
            let _ = tx.send(world.enemies[0].vm.script_id);
        });

        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(script_id) => {
                assert_eq!(script_id, 3, "ECL_SET_ANM should select script 3");
                handle.join().expect("update thread panicked");
            }
            Err(_) => panic!(
                "combat update deadlocked: global_anm() locked twice on one thread \
                 (non-reentrant std::sync::Mutex)"
            ),
        }
    }
}
