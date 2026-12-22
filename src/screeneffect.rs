//! `Cirno-Labs/th07/src/screeneffect.cpp` full-screen fade/shake/flash effects.

use crate::spriteengine::draw_solid_rect;
use crate::core::Rng;
use crate::timer::Timer;
use crate::gui::{PLAYFIELD_H, PLAYFIELD_W, PLAYFIELD_X, PLAYFIELD_Y};

/// `ScreenEffect::StartEffect` type values.
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenEffectType {
    /// Type 0: fade in, full screen (`OnUpdateFadeIn` / `OnDrawScreen`).
    FadeIn = 0,
    /// Type 1: screen shake (`OnUpdateShake`).
    Shake = 1,
    /// Type 2: fade out over the play area (`OnUpdateFadeOut` / `OnDrawPlayArea`).
    FadeOut = 2,
    /// Type 3: play-area flash cycles (`OnUpdateFlash` / `OnDrawFlash`).
    Flash = 3,
    /// Type 4: fade out over the whole screen (`OnUpdateFadeOut` / `OnDrawScreen`).
    FadeOutFullscreen = 4,
}

/// Legacy alias used by existing callers.
pub type ScreenEffectKind = ScreenEffectType;

/// Active screen effect instance mirroring `struct ScreenEffect` (`0x30` bytes
/// in the reference).
#[derive(Clone, Debug)]
pub struct ScreenEffect {
    pub kind: ScreenEffectType,
    pub timer: Timer,
    pub duration: i32,
    pub alpha: i32,
    /// `a` argument of `StartEffect` (color / shakeFrom / flashes).
    pub arg1: u32,
    /// `b` argument of `StartEffect` (shakeTo / flashColor).
    pub arg2: u32,
    /// `c` argument of `StartEffect` (unused by all retail callers).
    pub arg3: u32,
    pub shake_offset: [f32; 2],
    pub finished: bool,
}

impl ScreenEffect {
    /// Equivalent of `new ScreenEffect` followed by `StartEffect` field setup.
    #[must_use]
    pub fn new(kind: ScreenEffectType, duration: i32, arg1: u32, arg2: u32, arg3: u32) -> Self {
        Self {
            kind,
            timer: Timer::new(),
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
            ScreenEffectType::FadeIn => {
                // OnUpdateFadeIn: alpha starts at 255 and fades to 0.
                if self.duration != 0 {
                    let a = 255.0f32 - self.timer.as_float() * 255.0f32 / self.duration as f32;
                    self.alpha = (a as i32).max(0);
                }
                if self.timer >= self.duration {
                    self.finished = true;
                    return false;
                }
                self.timer.tick();
            }
            ScreenEffectType::FadeOut | ScreenEffectType::FadeOutFullscreen => {
                // OnUpdateFadeOut: alpha fades from 0 to 255.
                if self.duration != 0 {
                    let a = self.timer.as_float() * 255.0f32 / self.duration as f32;
                    self.alpha = (a as i32).max(0);
                }
                if self.timer >= self.duration {
                    self.finished = true;
                    return false;
                }
                self.timer.tick();
            }
            ScreenEffectType::Flash => {
                // OnUpdateFlash: alpha falls from flashColor's alpha each cycle.
                if self.timer < self.duration {
                    let base = ((self.arg2 >> 24) & 0xff) as i32;
                    let dec = (base as f32 * self.timer.as_float() / self.duration as f32) as i32;
                    self.alpha = (base - dec).max(0);
                } else {
                    self.alpha = 0;
                    self.arg1 = self.arg1.wrapping_sub(1);
                    if self.arg1 == 0 {
                        self.finished = true;
                        return false;
                    }
                    self.timer.set(0);
                }
                self.timer.tick();
            }
            ScreenEffectType::Shake => {
                // OnUpdateShake: frozen game holds still; stage frame <= 1 ends.
                if time_stopped {
                    return true;
                }
                if stage_frame <= 1 {
                    self.finished = true;
                    return false;
                }
                self.timer.tick();
                if self.timer >= self.duration {
                    self.finished = true;
                    return false;
                }
                let from = self.arg1 as f32;
                let to = self.arg2 as f32;
                let mut shake = (to - from) * self.timer.as_float();
                shake /= self.duration as f32;
                shake += from;
                self.shake_offset[0] = match rng.get_random_u32_in_range(3) {
                    0 => 0.0,
                    1 => shake,
                    _ => -shake,
                };
                self.shake_offset[1] = match rng.get_random_u32_in_range(3) {
                    0 => 0.0,
                    1 => shake,
                    _ => -shake,
                };
            }
        }
        true
    }

    /// ARGB color passed to `DrawColorRect`/`OnDrawFlash`.
    #[must_use]
    pub fn draw_color(&self) -> u32 {
        let alpha = (self.alpha.clamp(0, 255) as u32) << 24;
        let rgb = match self.kind {
            ScreenEffectType::Flash => self.arg2 & 0x00ff_ffff,
            _ => self.arg1 & 0x00ff_ffff,
        };
        alpha | rgb
    }

    /// Draws the effect overlay (no-op for shake).
    pub fn draw(&self) {
        if self.finished {
            return;
        }
        let color = self.draw_color();
        match self.kind {
            ScreenEffectType::FadeIn | ScreenEffectType::FadeOutFullscreen => {
                draw_solid_rect(0.0, 0.0, 640.0, 480.0, color, false);
            }
            ScreenEffectType::FadeOut | ScreenEffectType::Flash => {
                draw_solid_rect(PLAYFIELD_X, PLAYFIELD_Y, PLAYFIELD_W, PLAYFIELD_H, color, false);
            }
            ScreenEffectType::Shake => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ScreenEffect, ScreenEffectType};
    use crate::core::Rng;

    #[test]
    fn fade_in_and_fade_out_match_screeneffect_cpp() {
        let mut rng = Rng::new(1);
        // Type 0: full-screen fade-in starts opaque at 255.
        let mut fade_in = ScreenEffect::new(ScreenEffectType::FadeIn, 10, 0x0011_2233, 0, 0);
        assert!(fade_in.update(false, 10, &mut rng));
        assert_eq!(fade_in.alpha, 255);
        assert_eq!(fade_in.draw_color(), 0xff11_2233);
        for _ in 0..9 {
            assert!(fade_in.update(false, 10, &mut rng));
        }
        assert!(!fade_in.update(false, 10, &mut rng));

        // Type 2: play-area fade-out starts transparent at 0.
        let mut fade_out = ScreenEffect::new(ScreenEffectType::FadeOut, 10, 0x00ff_ffff, 0, 0);
        assert!(fade_out.update(false, 10, &mut rng));
        assert_eq!(fade_out.alpha, 0);
        for _ in 0..10 {
            let _ = fade_out.update(false, 10, &mut rng);
        }
        assert!(fade_out.finished);
    }

    #[test]
    fn flash_repeats_for_arg1_cycles() {
        let mut rng = Rng::new(2);
        let mut flash = ScreenEffect::new(ScreenEffectType::Flash, 2, 2, 0x80ff_00aa, 0);
        assert!(flash.update(false, 10, &mut rng));
        assert_eq!(flash.alpha, 0x80);
        assert!(flash.update(false, 10, &mut rng));
        assert!(flash.update(false, 10, &mut rng));
        assert_eq!(flash.arg1, 1);
        // The second cycle starts at timer=1 and finishes after this frame.
        assert!(flash.update(false, 10, &mut rng));
        assert!(!flash.update(false, 10, &mut rng));
        assert_eq!(flash.alpha, 0);
    }

    #[test]
    fn shake_honors_freeze_and_stage_frame_boundary() {
        let mut rng = Rng::new(3);
        let mut shake = ScreenEffect::new(ScreenEffectType::Shake, 4, 8, 2, 0);
        assert!(shake.update(true, 10, &mut rng));
        assert_eq!(shake.shake_offset, [0.0, 0.0]);
        assert!(!shake.update(false, 1, &mut rng));
        assert!(!shake.update(false, 10, &mut rng));
    }
}
