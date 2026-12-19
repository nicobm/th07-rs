//! Pure-Rust translation of Touhou 07's `ScreenEffect.cpp` (`some100/th07`).
//!
//! Covers all five official effect types: fullscreen fade-out, screen shake,
//! play-area fade-in, fullscreen fade-in, and play-area pulse.

use crate::anm::draw_solid_rect;
use crate::core::rng::Rng;
use crate::ui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};

/// Screen effect kind matching `ScreenEffect.hpp` (`SCREEN_EFFECT_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenEffectKind {
    FadeOut,
    Shake,
    FadeInPlayArea,
    FadeInFullscreen,
    Pulse,
}

/// Active screen effect instance mirroring `struct ScreenEffect`.
#[derive(Clone, Debug)]
pub struct ScreenEffect {
    pub kind: ScreenEffectKind,
    pub timer: i32,
    pub duration: i32,
    pub alpha: i32,
    pub arg1: u32,
    pub arg2: u32,
    pub arg3: u32,
    pub shake_offset: [f32; 2],
    pub finished: bool,
}

impl ScreenEffect {
    /// Creates a new screen effect (`ScreenEffect::RegisterChain`).
    #[must_use]
    pub const fn new(kind: ScreenEffectKind, duration: i32, arg1: u32, arg2: u32, arg3: u32) -> Self {
        Self {
            kind,
            timer: 0,
            duration,
            alpha: 0,
            arg1,
            arg2,
            arg3,
            shake_offset: [0.0, 0.0],
            finished: false,
        }
    }

    /// Advances the effect by one frame. Returns `true` while still alive.
    pub fn update(&mut self, time_stopped: bool, stage_frame: i32, rng: &mut Rng) -> bool {
        if self.finished {
            return false;
        }
        match self.kind {
            ScreenEffectKind::FadeOut => {
                // `ScreenEffect::OnUpdateFadeOut` (`0x0044a5a0`)
                if self.duration != 0 {
                    let a = 255.0 - self.timer as f32 * 255.0 / self.duration as f32;
                    self.alpha = (a as i32).max(0);
                }
                if self.timer >= self.duration {
                    self.finished = true;
                    return false;
                }
                self.timer += 1;
            }
            ScreenEffectKind::FadeInPlayArea | ScreenEffectKind::FadeInFullscreen => {
                // `ScreenEffect::OnUpdateFadeIn` (`0x0044ae90`)
                if self.duration != 0 {
                    let a = self.timer as f32 * 255.0 / self.duration as f32;
                    self.alpha = (a as i32).max(0);
                }
                if self.timer >= self.duration {
                    self.finished = true;
                    return false;
                }
                self.timer += 1;
            }
            ScreenEffectKind::Pulse => {
                // `ScreenEffect::OnUpdatePulse` (`0x0044af80`)
                if self.timer < self.duration {
                    let base_a = ((self.arg2 >> 24) & 0xff) as i32;
                    let dec = if self.duration != 0 {
                        (base_a as f32 * self.timer as f32 / self.duration as f32) as i32
                    } else {
                        0
                    };
                    self.alpha = (base_a - dec).max(0);
                } else {
                    self.alpha = 0;
                    if self.arg1 <= 1 {
                        self.arg1 = 0;
                        self.finished = true;
                        return false;
                    }
                    self.arg1 -= 1;
                    self.timer = 0;
                }
                self.timer += 1;
            }
            ScreenEffectKind::Shake => {
                // `ScreenEffect::OnUpdateScreenShake` (`0x0044b0e0`)
                if time_stopped {
                    return true;
                }
                if stage_frame <= 1 {
                    self.shake_offset = [0.0, 0.0];
                    self.finished = true;
                    return false;
                }
                self.timer += 1;
                if self.timer >= self.duration {
                    self.shake_offset = [0.0, 0.0];
                    self.finished = true;
                    return false;
                }
                let start = self.arg1 as f32;
                let end = self.arg2 as f32;
                let mag = if self.duration != 0 {
                    (end - start) * self.timer as f32 / self.duration as f32 + start
                } else {
                    start
                };
                self.shake_offset[0] = match rng.get_random_u32() % 3 {
                    0 => 0.0,
                    1 => mag,
                    _ => -mag,
                };
                self.shake_offset[1] = match rng.get_random_u32() % 3 {
                    0 => 0.0,
                    1 => mag,
                    _ => -mag,
                };
            }
        }
        true
    }

    /// Computes the ARGB color for drawing (`alpha << 24 | rgb`).
    #[must_use]
    pub fn draw_color(&self) -> u32 {
        let a = (self.alpha.clamp(0, 255) as u32) << 24;
        let rgb = match self.kind {
            ScreenEffectKind::Pulse => self.arg2 & 0x00ff_ffff,
            _ => self.arg1 & 0x00ff_ffff,
        };
        a | rgb
    }

    /// Submits the overlay quad for this effect (no-op for `Shake`).
    pub fn draw(&self) {
        if self.finished {
            return;
        }
        let col = self.draw_color();
        match self.kind {
            ScreenEffectKind::FadeOut | ScreenEffectKind::FadeInFullscreen => {
                draw_solid_rect(0.0, 0.0, 640.0, 480.0, col, false);
            }
            ScreenEffectKind::FadeInPlayArea | ScreenEffectKind::Pulse => {
                draw_solid_rect(PLAYFIELD_X, PLAYFIELD_Y, PLAYFIELD_W, PLAYFIELD_H, col, false);
            }
            ScreenEffectKind::Shake => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ScreenEffect, ScreenEffectKind};
    use crate::core::rng::Rng;

    #[test]
    fn fade_out_and_fade_in_match_screen_effect_cpp() {
        let mut rng = Rng::new(1);
        let mut fade_out = ScreenEffect::new(ScreenEffectKind::FadeOut, 10, 0x0011_2233, 0, 0);
        assert!(fade_out.update(false, 10, &mut rng));
        assert_eq!(fade_out.alpha, 255);
        assert_eq!(fade_out.draw_color(), 0xff11_2233);
        for _ in 0..9 {
            assert!(fade_out.update(false, 10, &mut rng));
        }
        assert!(!fade_out.update(false, 10, &mut rng));

        let mut fade_in = ScreenEffect::new(ScreenEffectKind::FadeInPlayArea, 10, 0x00ff_ffff, 0, 0);
        assert!(fade_in.update(false, 10, &mut rng));
        assert_eq!(fade_in.alpha, 0);
        for _ in 0..10 {
            let _ = fade_in.update(false, 10, &mut rng);
        }
        assert!(fade_in.finished);
    }

    #[test]
    fn pulse_repeats_for_arg1_cycles() {
        let mut rng = Rng::new(2);
        let mut pulse = ScreenEffect::new(ScreenEffectKind::Pulse, 2, 2, 0x80ff_00aa, 0);
        // First cycle: t=0 -> t=1 -> reset at t=2 (arg1: 2 -> 1)
        assert!(pulse.update(false, 10, &mut rng));
        assert_eq!(pulse.alpha, 0x80);
        assert!(pulse.update(false, 10, &mut rng));
        assert!(pulse.update(false, 10, &mut rng));
        assert_eq!(pulse.arg1, 1);
        // Second cycle starts at timer=1 (matching ScreenEffect.cpp:229-231) and finishes next frame.
        assert!(pulse.update(false, 10, &mut rng));
        assert!(!pulse.update(false, 10, &mut rng));
    }

    #[test]
    fn shake_honors_time_stop_and_resets_offset_on_exit() {
        let mut rng = Rng::new(3);
        let mut shake = ScreenEffect::new(ScreenEffectKind::Shake, 4, 8, 2, 0);
        assert!(shake.update(true, 10, &mut rng));
        assert_eq!(shake.shake_offset, [0.0, 0.0]);
        for _ in 0..3 {
            assert!(shake.update(false, 10, &mut rng));
        }
        assert!(!shake.update(false, 10, &mut rng));
        assert_eq!(shake.shake_offset, [0.0, 0.0]);
    }
}
