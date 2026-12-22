//! `Cirno-Labs/th07/src/timer.h` `Timer` (with `Add`/`Sub` from
//! `unsorted437903.cpp`, `Tick` from `unsorted.h`, and `NextTick` from
//! `ascii.cpp`).

use std::sync::OnceLock;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Timer {
    pub previous: i32,
    pub sub_frame: f32,
    pub current: i32,
}

/// Backwards-compatible alias used by the existing port.
pub type ZunTimer = Timer;

const _: () = assert!(std::mem::size_of::<Timer>() == 0xc);

/// The C++ `Timer::Tick` calls `g_App.TickTimer`; the supervisor installs its
/// ticker here during initialization. Before that, one frame per tick keeps
/// standalone use predictable.
static TICK_TIMER: OnceLock<fn(&mut i32, &mut f32)> = OnceLock::new();

pub fn set_tick_timer(f: fn(&mut i32, &mut f32)) {
    let _ = TICK_TIMER.set(f);
}

fn default_tick_timer(current: &mut i32, sub_frame: &mut f32) {
    *current += 1;
    *sub_frame = 0.0;
}

/// `App::TickTimer`: advances the frame count by one, or by a fraction of a
/// frame into `sub_frame` while the game runs slow (`game_speed <= 0.99`).
pub fn tick_timer(frames: &mut i32, sub_frame: &mut f32, game_speed: f32) {
    if game_speed <= 0.99 {
        *sub_frame += game_speed;
        if *sub_frame >= 1.0 {
            *frames += 1;
            *sub_frame -= 1.0;
        }
    } else {
        *frames += 1;
    }
}

impl Timer {
    #[must_use]
    pub fn new() -> Self {
        let mut this = Self {
            previous: 0,
            sub_frame: 0.0,
            current: 0,
        };
        this.initialize();
        this
    }

    pub fn initialize(&mut self) {
        self.current = 0;
        self.previous = -999;
        self.sub_frame = 0.0;
    }

    /// `Timer::Set(frames)`.
    pub fn set(&mut self, frames: i32) {
        self.current = frames;
        self.sub_frame = 0.0;
        self.previous = -999;
    }

    /// Kept for the existing port; equivalent to `set`.
    pub fn set_current(&mut self, value: i32) {
        self.set(value);
    }

    /// `Timer::Add`: advances by `frames`, preserving fractional frames when
    /// `game_speed <= 0.99`. Bit 5 of `state_flags` adds an extra full frame.
    pub fn add(&mut self, frames: i32, state_flags: u32, game_speed: f32) {
        if ((state_flags >> 5) & 1) != 0 {
            self.current += 1;
            self.sub_frame = 0.0;
            self.previous = -999;
        }
        if game_speed > 0.99 {
            self.current += frames;
        } else if frames < 0 {
            self.sub(-frames, state_flags, game_speed);
        } else {
            self.previous = self.current;
            self.sub_frame += game_speed * frames as f32;
            while self.sub_frame >= 1.0 {
                self.current += 1;
                self.sub_frame -= 1.0;
            }
        }
    }

    /// `Timer::Sub`: the reverse of [`Timer::add`].
    pub fn sub(&mut self, frames: i32, state_flags: u32, game_speed: f32) {
        if ((state_flags >> 5) & 1) != 0 {
            self.current -= 1;
            self.sub_frame = 0.0;
            self.previous = -999;
        }
        if game_speed > 0.99 {
            self.current -= frames;
        } else if frames < 0 {
            self.add(-frames, state_flags, game_speed);
        } else {
            self.previous = self.current;
            self.sub_frame -= game_speed * frames as f32;
            while self.sub_frame < 0.0 {
                self.current -= 1;
                self.sub_frame += 1.0;
            }
        }
    }

    /// `Timer::Tick`: advances one frame through `g_App.TickTimer`.
    pub fn tick(&mut self) -> i32 {
        self.next_tick()
    }

    /// `Timer::NextTick`: ticks and returns the new frame count.
    pub fn next_tick(&mut self) -> i32 {
        self.previous = self.current;
        let ticker = TICK_TIMER.get().copied().unwrap_or(default_tick_timer);
        ticker(&mut self.current, &mut self.sub_frame);
        self.current
    }

    /// Legacy alias used by existing code paths.
    pub fn increment(&mut self, value: i32) {
        self.add(value, 0, 1.0);
    }

    /// Legacy alias used by existing code paths.
    pub fn decrement(&mut self, value: i32) {
        self.sub(value, 0, 1.0);
    }

    #[must_use]
    pub fn as_float(&self) -> f32 {
        self.current as f32 + self.sub_frame
    }

    /// Legacy alias for [`Timer::as_float`].
    #[must_use]
    pub fn value_f32(&self) -> f32 {
        self.as_float()
    }

    #[must_use]
    pub fn as_frames(&self) -> i32 {
        self.current
    }

    #[must_use]
    pub fn has_ticked(&self) -> bool {
        self.current != self.previous
    }

    #[must_use]
    pub fn has_ticked_to(&self, frames: i32) -> bool {
        self.current != self.previous && self.current == frames
    }
}

impl Default for Timer {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq<i32> for Timer {
    fn eq(&self, other: &i32) -> bool {
        self.current == *other
    }
}
impl PartialOrd<i32> for Timer {
    fn partial_cmp(&self, other: &i32) -> Option<std::cmp::Ordering> {
        self.current.partial_cmp(other)
    }
}
impl std::ops::Rem<i32> for Timer {
    type Output = i32;
    fn rem(self, divisor: i32) -> i32 {
        self.current % divisor
    }
}
impl std::ops::AddAssign<i32> for Timer {
    fn add_assign(&mut self, value: i32) {
        self.increment(value);
    }
}
impl std::ops::SubAssign<i32> for Timer {
    fn sub_assign(&mut self, value: i32) {
        self.decrement(value);
    }
}
impl From<Timer> for f32 {
    fn from(timer: Timer) -> Self {
        timer.as_float()
    }
}
impl From<Timer> for i32 {
    fn from(timer: Timer) -> Self {
        timer.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_sub_preserve_fractional_frames_while_slow() {
        let mut timer = Timer::new();
        timer.add(1, 0, 0.5);
        assert_eq!(timer.current, 0);
        assert!((timer.sub_frame - 0.5).abs() < f32::EPSILON);
        timer.add(1, 0, 0.5);
        assert_eq!(timer.current, 1);
        assert!(timer.sub_frame.abs() < f32::EPSILON);

        timer.sub(1, 0, 0.5);
        assert_eq!(timer.current, 0);
        assert!((timer.sub_frame - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn state_flag_bit5_adds_an_extra_frame() {
        let mut timer = Timer::new();
        timer.set(10);
        timer.add(3, 0x20, 1.0);
        assert_eq!(timer.current, 14);
        assert_eq!(timer.previous, -999);

        timer.sub(2, 0x20, 1.0);
        assert_eq!(timer.current, 11);
    }

    #[test]
    fn tick_timer_slow_fraction_and_next_tick_identity() {
        let mut frames = 0;
        let mut sub = 0.0f32;
        tick_timer(&mut frames, &mut sub, 0.5);
        assert_eq!(frames, 0);
        tick_timer(&mut frames, &mut sub, 0.5);
        assert_eq!(frames, 1);
        assert!(sub.abs() < f32::EPSILON);

        let mut timer = Timer::new();
        timer.set_current(5);
        let next = timer.next_tick();
        assert_eq!(next, 6);
        assert!(timer.has_ticked_to(6));
        assert!(timer.has_ticked());
    }
}
