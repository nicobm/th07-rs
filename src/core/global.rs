//! Selected globals from `Global.hpp` / `Global.cpp`: input bits, the RNG,
//! the memory manager, the error log and the simple file-system helpers.

use crate::compat::{BOOL, FALSE};
use crate::core::ZunMemory;
use crate::unsorted::Rng;
use std::ffi::CStr;
use std::io::Write;
use std::sync::atomic::{AtomicI32, AtomicU16, Ordering};

pub const CHARACTER_COUNT: i32 = 2;
pub const SHOTTYPES_PER_CHARACTER: i32 = 2;
pub const SHOTTYPE_COUNT: i32 = CHARACTER_COUNT * SHOTTYPES_PER_CHARACTER;

#[must_use]
pub const fn shottype_id(character: i32, shottype: i32) -> i32 {
    character * SHOTTYPES_PER_CHARACTER + shottype
}

pub type ControllerButton = i16;
pub const INVALID_BUTTON: ControllerButton = -1;
#[must_use]
pub const fn is_invalid_button(button: ControllerButton) -> bool {
    button < 0
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouhouButtonIndex {
    Shoot = 0,
    Bomb = 1,
    Focus = 2,
    Menu = 3,
    Up = 4,
    Down = 5,
    Left = 6,
    Right = 7,
    Skip = 8,
}

pub mod button {
    use super::TouhouButtonIndex as I;
    #[must_use]
    pub const fn bit(index: I) -> u16 {
        1u16 << (index as u16)
    }

    pub const TH_BUTTON_SHOOT: u16 = bit(I::Shoot);
    pub const TH_BUTTON_BOMB: u16 = bit(I::Bomb);
    pub const TH_BUTTON_FOCUS: u16 = bit(I::Focus);
    pub const TH_BUTTON_MENU: u16 = bit(I::Menu);
    pub const TH_BUTTON_UP: u16 = bit(I::Up);
    pub const TH_BUTTON_DOWN: u16 = bit(I::Down);
    pub const TH_BUTTON_LEFT: u16 = bit(I::Left);
    pub const TH_BUTTON_RIGHT: u16 = bit(I::Right);
    pub const TH_BUTTON_SKIP: u16 = bit(I::Skip);
    pub const TH_BUTTON_Q: u16 = 1 << 9;
    pub const TH_BUTTON_S: u16 = 1 << 10;
    pub const TH_BUTTON_HOME: u16 = 1 << 11;
    pub const TH_BUTTON_ENTER: u16 = 1 << 12;
    pub const TH_BUTTON_RESET: u16 = 1 << 14;

    pub const TH_BUTTON_UP_LEFT: u16 = TH_BUTTON_UP | TH_BUTTON_LEFT;
    pub const TH_BUTTON_UP_RIGHT: u16 = TH_BUTTON_UP | TH_BUTTON_RIGHT;
    pub const TH_BUTTON_DOWN_LEFT: u16 = TH_BUTTON_DOWN | TH_BUTTON_LEFT;
    pub const TH_BUTTON_DOWN_RIGHT: u16 = TH_BUTTON_DOWN | TH_BUTTON_RIGHT;
    pub const TH_BUTTON_DIRECTION: u16 =
        TH_BUTTON_DOWN | TH_BUTTON_RIGHT | TH_BUTTON_UP | TH_BUTTON_LEFT;
    pub const TH_BUTTON_SELECTMENU: u16 = TH_BUTTON_ENTER | TH_BUTTON_SHOOT;
    pub const TH_BUTTON_RETURNMENU: u16 = TH_BUTTON_MENU | TH_BUTTON_BOMB;
    pub const TH_BUTTON_WRONG_CHEATCODE: u16 = TH_BUTTON_SHOOT
        | TH_BUTTON_BOMB
        | TH_BUTTON_MENU
        | TH_BUTTON_Q
        | TH_BUTTON_S
        | TH_BUTTON_ENTER;
    pub const TH_BUTTON_ANY: u16 = 0xffff;
    pub const TH_BUTTON_REPLAY_CAPTURE: u16 =
        TH_BUTTON_SHOOT | TH_BUTTON_BOMB | TH_BUTTON_FOCUS | TH_BUTTON_SKIP | TH_BUTTON_DIRECTION;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ControllerMapping {
    pub shoot_button: ControllerButton,
    pub bomb_button: ControllerButton,
    pub focus_button: ControllerButton,
    pub menu_button: ControllerButton,
    pub up_button: ControllerButton,
    pub down_button: ControllerButton,
    pub left_button: ControllerButton,
    pub right_button: ControllerButton,
    pub skip_button: ControllerButton,
}

#[cfg(target_pointer_width = "32")]
const _: () = assert!(std::mem::size_of::<ControllerMapping>() == 0x12);

static PREVIOUS_FRAME_KEYS: AtomicU16 = AtomicU16::new(0);
static CUR_FRAME_INPUT: AtomicU16 = AtomicU16::new(0);
static IS_EIGTH_FRAME_INPUT: AtomicU16 = AtomicU16::new(0);
static COUNT_FRAMES_HELD: AtomicU16 = AtomicU16::new(0);
static FOCUS_TIMER: AtomicU16 = AtomicU16::new(0);
static READ_FILE_SIZE: AtomicI32 = AtomicI32::new(0);

pub fn set_read_file_size(size: i32) {
    READ_FILE_SIZE.store(size, Ordering::Relaxed);
}

#[must_use]
pub fn read_file_size() -> i32 {
    READ_FILE_SIZE.load(Ordering::Relaxed)
}

#[must_use]
pub fn is_pressed(key: u16) -> bool {
    CUR_FRAME_INPUT.load(Ordering::Relaxed) & key != 0
}

#[must_use]
pub fn was_pressed(key: u16) -> bool {
    let cur = CUR_FRAME_INPUT.load(Ordering::Relaxed);
    (cur & key != 0) && (cur & key) != (PREVIOUS_FRAME_KEYS.load(Ordering::Relaxed) & key)
}

#[must_use]
pub fn was_pressed_repeating(key: u16) -> bool {
    was_pressed(key) || (is_pressed(key) && IS_EIGTH_FRAME_INPUT.load(Ordering::Relaxed) != 0)
}

pub fn set_frame_input(previous: u16, current: u16, eighth: u16) {
    PREVIOUS_FRAME_KEYS.store(previous, Ordering::Relaxed);
    CUR_FRAME_INPUT.store(current, Ordering::Relaxed);
    IS_EIGTH_FRAME_INPUT.store(eighth, Ordering::Relaxed);
}

#[must_use]
pub fn cur_frame_input() -> u16 {
    CUR_FRAME_INPUT.load(Ordering::Relaxed)
}
#[must_use]
pub fn previous_frame_keys() -> u16 {
    PREVIOUS_FRAME_KEYS.load(Ordering::Relaxed)
}

pub fn set_count_frames_inputs_were_held(value: u16) {
    COUNT_FRAMES_HELD.store(value, Ordering::Relaxed);
}
#[must_use]
pub fn count_frames_inputs_were_held() -> u16 {
    COUNT_FRAMES_HELD.load(Ordering::Relaxed)
}

pub fn set_focus_timer(value: u16) {
    FOCUS_TIMER.store(value, Ordering::Relaxed);
}
#[must_use]
pub fn focus_timer() -> u16 {
    FOCUS_TIMER.load(Ordering::Relaxed)
}

pub fn init_rng(seed: u16) {
    RNG.with(|rng| rng.borrow_mut().initialize(seed));
}

pub fn with_rng<R>(f: impl FnOnce(&mut Rng) -> R) -> R {
    RNG.with(|rng| f(&mut rng.borrow_mut()))
}

#[must_use]
pub fn get_rng() -> Rng {
    RNG.with(|rng| *rng.borrow())
}

pub fn set_rng(rng: Rng) {
    RNG.with(|slot| *slot.borrow_mut() = rng);
}

thread_local! {
    pub static ZUN_MEMORY_MGR: std::cell::RefCell<ZunMemory> =
        const { std::cell::RefCell::new(ZunMemory::new()) };
    pub static RNG: std::cell::RefCell<Rng> = const { std::cell::RefCell::new(Rng::new(0)) };
}

/// `GameErrorContext` from `Global.hpp`; a 0x800-byte log buffer plus a flag.
pub struct GameErrorContext {
    pub buffer: Vec<u8>,
    pub show_message_box: BOOL,
}

impl Default for GameErrorContext {
    fn default() -> Self {
        Self::new()
    }
}

impl GameErrorContext {
    #[must_use]
    pub fn new() -> Self {
        let mut this = Self {
            buffer: Vec::with_capacity(0x800),
            show_message_box: FALSE,
        };
        this.log("TH_ERR_LOGGER_START");
        this
    }

    pub fn reset_context(&mut self) {
        self.buffer.clear();
        self.buffer.push(0);
    }

    pub fn log(&mut self, message: &str) {
        self.buffer.extend_from_slice(message.as_bytes());
        self.buffer.push(b'\n');
    }

    pub fn fatal(&mut self, message: &str) {
        self.show_message_box = 1;
        self.log(message);
    }

    /// Writes `./log.txt` when anything was logged, like the original `Flush`.
    pub fn flush(&mut self) {
        if !self.buffer.is_empty() && self.buffer.last() != Some(&0) {
            self.log("---------------------------------------------------------- \n");
            if let Ok(mut file) = std::fs::File::create("./log.txt") {
                let _ = file.write_all(&self.buffer);
            }
        }
    }

    /// C-style varargs convenience: formats a NUL-terminated format string.
    pub fn log_fmt(&mut self, fmt: &CStr, args: &[&dyn std::fmt::Display]) {
        let mut text = fmt.to_string_lossy().into_owned();
        for arg in args {
            if let Some(pos) = text.find("%s") {
                text.replace_range(pos..pos + 2, &arg.to_string());
            } else if let Some(pos) = text.find("%d") {
                text.replace_range(pos..pos + 2, &arg.to_string());
            }
        }
        self.log(&text);
    }
}

thread_local! {
    pub static GAME_ERROR_CONTEXT: std::cell::RefCell<GameErrorContext> =
        std::cell::RefCell::new(GameErrorContext::new());
}

pub mod file_system {
    use crate::compat::BOOL;

    /// The game reads loose files from disk; PBG4 archives are opened through
    /// `DatArchive` instead.
    ///
    /// Note: `assets::read_game_file` takes the global asset lock itself, so
    /// this must **not** wrap it in `with_assets` (that would re-enter a
    /// non-reentrant `std::sync::Mutex` and deadlock).
    #[must_use]
    pub fn open_path(filepath: &str, _is_external_resource: BOOL) -> Option<Vec<u8>> {
        crate::assets::read_game_file(filepath).ok()
    }

    pub fn write_data_to_file(path: &str, data: &[u8]) -> i32 {
        match std::fs::write(path, data) {
            Ok(()) => 0,
            Err(_) => -1,
        }
    }
}
