//! Pure-Rust translation of Touhou 07's `BombData.cpp` (`some100/th07`).
//!
//! Contains the exact bomb durations, invulnerability timers, cherry-drain
//! math, viewport darkening curve, and Reimu A orb launch angles for all 12
//! shot-type / focus combinations.

use std::f32::consts::{FRAC_PI_2, TAU};

use crate::core::zun_math::reduce_angle;
use crate::game::{Difficulty, ShotType};

/// Official timing and cherry-drain parameters for one player spellcard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BombSpec {
    /// `bombInfo->bombDuration` (frames).
    pub duration: i32,
    /// `player->invulnerabilityTimer` (frames).
    pub invuln_frames: i32,
    /// `minCost` passed to `BombData::ComputeBombCherryDrain`.
    pub min_cherry_cost: i32,
    /// `scale` passed to `BombData::ComputeBombCherryDrain`.
    pub cherry_scale: f32,
    /// Official English spellcard title.
    pub name: &'static str,
}

impl BombSpec {
    /// Returns the exact `BombData.cpp` parameters for `(shot_type, focused)`.
    #[must_use]
    pub const fn for_shot(shot_type: ShotType, focused: bool) -> Self {
        match (shot_type, focused) {
            (ShotType::ReimuA, false) => Self {
                duration: 140,
                invuln_frames: 200,
                min_cherry_cost: 4000,
                cherry_scale: 0.20,
                name: "Spirit Sign \"Fantasy Seal -Spread-\"",
            },
            (ShotType::ReimuA, true) => Self {
                duration: 300,
                invuln_frames: 360,
                min_cherry_cost: 5000,
                cherry_scale: 0.22,
                name: "Spirit Sign \"Fantasy Seal -Concentrate-\"",
            },
            (ShotType::ReimuB, false) => Self {
                duration: 140,
                invuln_frames: 200,
                min_cherry_cost: 3000,
                cherry_scale: 0.17,
                name: "Dream Sign \"Duplex Barrier\"",
            },
            (ShotType::ReimuB, true) => Self {
                duration: 190,
                invuln_frames: 250,
                min_cherry_cost: 3000,
                cherry_scale: 0.17,
                name: "Dream Land \"Great Duplex Barrier\"",
            },
            (ShotType::MarisaA, false) => Self {
                duration: 200,
                invuln_frames: 250,
                min_cherry_cost: 8000,
                cherry_scale: 0.30,
                name: "Magic Sign \"Milky Way\"",
            },
            (ShotType::MarisaA, true) => Self {
                duration: 260,
                invuln_frames: 310,
                min_cherry_cost: 9000,
                cherry_scale: 0.33,
                name: "Magic Space \"Asteroid Belt\"",
            },
            (ShotType::MarisaB, false) => Self {
                duration: 300,
                invuln_frames: 300,
                min_cherry_cost: 8000,
                cherry_scale: 0.35,
                name: "Love Sign \"Non-Directional Laser\"",
            },
            (ShotType::MarisaB, true) => Self {
                duration: 340,
                invuln_frames: 390,
                min_cherry_cost: 10000,
                cherry_scale: 0.41,
                name: "Love Storm \"Starlight Typhoon\"",
            },
            (ShotType::SakuyaA, false) => Self {
                duration: 160,
                invuln_frames: 210,
                min_cherry_cost: 6000,
                cherry_scale: 0.28,
                name: "Illusion Image \"Luna Clock\"",
            },
            (ShotType::SakuyaA, true) => Self {
                duration: 250,
                invuln_frames: 290,
                min_cherry_cost: 6500,
                cherry_scale: 0.29,
                name: "Illusion World \"The World\"",
            },
            (ShotType::SakuyaB, false) => Self {
                duration: 160,
                invuln_frames: 260,
                min_cherry_cost: 5500,
                cherry_scale: 0.26,
                name: "Time Sign \"Perfect Square\"",
            },
            (ShotType::SakuyaB, true) => Self {
                duration: 300,
                invuln_frames: 420,
                min_cherry_cost: 6000,
                cherry_scale: 0.29,
                name: "Time Sign \"Private Square\"",
            },
        }
    }
}

/// Exact port of `BombData::ComputeBombCherryDrain` (`BombData.cpp:88-113`).
///
/// Returns the per-frame cherry drain (rounded down to a multiple of 10).
#[must_use]
pub fn compute_bomb_cherry_drain(
    cherry: i32,
    cherry_start: i32,
    difficulty: Difficulty,
    spec: &BombSpec,
) -> i32 {
    let duration = spec.duration.max(1);
    let mut drain = ((cherry.saturating_sub(cherry_start)) as f32 * spec.cherry_scale) as i32;
    match difficulty {
        Difficulty::Hard => drain /= 2,
        Difficulty::Lunatic => drain /= 4,
        Difficulty::Extra | Difficulty::Phantasm => drain /= 3,
        Difficulty::Easy | Difficulty::Normal => {}
    }
    drain /= duration;
    drain -= drain % 10;

    let mut min_cost = spec.min_cherry_cost / duration;
    min_cost -= min_cost % 10;

    drain.max(min_cost)
}

/// Exact port of `BombData::DarkenViewport` (`BombData.cpp:32-61`).
///
/// Returns the grayscale channel (`48..=128`) used to dim the stage background
/// during an active player spellcard.
#[must_use]
pub fn darken_viewport_gray(timer: i32, duration: i32) -> u8 {
    let v = if timer < 60 {
        128 - timer.max(0) * 80 / 60
    } else if timer >= duration - 60 {
        128 - (duration - timer).max(0) * 80 / 60
    } else {
        48
    };
    v.clamp(0, 255) as u8
}

/// Exact port of the Reimu A orb launch angle (`BombData.cpp:166-174`).
#[must_use]
pub fn reimu_a_orb_angle(index: i32, start_x_local: f32) -> f32 {
    let signed = if start_x_local < 192.0 { index } else { -index };
    reduce_angle(signed as f32 * TAU / 8.0 - FRAC_PI_2)
}

/// Runtime state of an active player spellcard.
#[derive(Clone, Copy, Debug)]
pub struct ActiveBombState {
    pub spec: BombSpec,
    pub timer: i32,
    pub cherry_drain_per_frame: i32,
    pub start_x_local: f32,
    pub active: bool,
}

impl ActiveBombState {
    #[must_use]
    pub fn start(
        shot_type: ShotType,
        focused: bool,
        cherry: i32,
        cherry_start: i32,
        difficulty: Difficulty,
        start_x_local: f32,
    ) -> Self {
        let spec = BombSpec::for_shot(shot_type, focused);
        let cherry_drain_per_frame =
            compute_bomb_cherry_drain(cherry, cherry_start, difficulty, &spec);
        Self {
            spec,
            timer: 0,
            cherry_drain_per_frame,
            start_x_local,
            active: true,
        }
    }

    /// Advances the bomb timer by one frame. Returns `true` while still active.
    pub fn tick(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.timer += 1;
        if self.timer >= self.spec.duration {
            self.active = false;
            false
        } else {
            true
        }
    }

    /// Returns the darkening overlay ARGB color for the current frame.
    #[must_use]
    pub fn darken_overlay_argb(&self) -> u32 {
        let g = darken_viewport_gray(self.timer, self.spec.duration);
        let alpha = (128u32).saturating_sub(g as u32);
        alpha << 24
    }
}

#[cfg(test)]
mod tests {
    use super::{
        compute_bomb_cherry_drain, darken_viewport_gray, reimu_a_orb_angle, ActiveBombState,
        BombSpec,
    };
    use crate::game::{Difficulty, ShotType};
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn bomb_specs_match_bomb_data_cpp_durations_and_invuln() {
        let ra = BombSpec::for_shot(ShotType::ReimuA, false);
        assert_eq!(ra.duration, 140);
        assert_eq!(ra.invuln_frames, 200);
        let raf = BombSpec::for_shot(ShotType::ReimuA, true);
        assert_eq!(raf.duration, 300);
        assert_eq!(raf.invuln_frames, 360);
        let mbf = BombSpec::for_shot(ShotType::MarisaB, true);
        assert_eq!(mbf.duration, 340);
        assert_eq!(mbf.invuln_frames, 390);
        let sbf = BombSpec::for_shot(ShotType::SakuyaB, true);
        assert_eq!(sbf.duration, 300);
        assert_eq!(sbf.invuln_frames, 420);
    }

    #[test]
    fn cherry_drain_scales_by_difficulty_and_enforces_minimum() {
        let spec = BombSpec::for_shot(ShotType::ReimuA, false);
        let normal = compute_bomb_cherry_drain(50_000, 0, Difficulty::Normal, &spec);
        let hard = compute_bomb_cherry_drain(50_000, 0, Difficulty::Hard, &spec);
        let lunatic = compute_bomb_cherry_drain(50_000, 0, Difficulty::Lunatic, &spec);
        assert_eq!(normal % 10, 0);
        assert!(normal >= hard && hard >= lunatic);

        // Low cherry falls back to min_cherry_cost / duration rounded down to 10s.
        assert_eq!(compute_bomb_cherry_drain(0, 0, Difficulty::Normal, &spec), 20);
    }

    #[test]
    fn darken_viewport_gray_ramps_down_holds_and_ramps_up() {
        assert_eq!(darken_viewport_gray(0, 140), 128);
        assert_eq!(darken_viewport_gray(60, 140), 48);
        assert_eq!(darken_viewport_gray(70, 140), 48);
        assert_eq!(darken_viewport_gray(140, 140), 128);
    }

    #[test]
    fn reimu_a_orb_angle_mirrors_around_playfield_center() {
        let left = reimu_a_orb_angle(1, 100.0);
        let right = reimu_a_orb_angle(1, 280.0);
        assert!((left - (-FRAC_PI_2 + std::f32::consts::FRAC_PI_4)).abs() < 1e-4);
        assert!((right - (-FRAC_PI_2 - std::f32::consts::FRAC_PI_4)).abs() < 1e-4);
    }

    #[test]
    fn active_bomb_state_expires_at_spec_duration() {
        let mut bomb = ActiveBombState::start(ShotType::ReimuA, false, 0, 0, Difficulty::Normal, 192.0);
        for _ in 0..139 {
            assert!(bomb.tick());
        }
        assert!(!bomb.tick());
        assert!(!bomb.active);
    }
}
