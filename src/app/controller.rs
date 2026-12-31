//! Plug-and-play, 100% safe pure-Rust Linux joystick/gamepad backend
//! (`Controller.cpp` equivalent for Linux).
//!
//! Uses only standard file I/O (`std::fs`) with zero `unsafe` and zero C
//! libraries:
//! - Background hotplug monitor scans `/dev/input/js*` (Linux `joydev`,
//!   preferred because the kernel normalizes every analog axis to
//!   `-32767..=32767`) and falls back to `/dev/input/event*` (`evdev`) when a
//!   gamepad has no `js*` sibling (e.g., distros/containers without `joydev`).
//! - Reads `/sys/class/input/<node>/device/capabilities/{abs,key}` and
//!   `properties` to filter out accelerometers, motion sensors, touchpads,
//!   tablets, and mice, and to identify exact `ABS_*` / `BTN_*` codes so
//!   resting analog triggers (`-32767`) never cause phantom directional input.
//! - Ignores stale kernel `JS_EVENT_INIT` axis/button values so connecting a
//!   controller never leaves `UP` or any button stuck pressed.
//! - Connecting or disconnecting a controller while the game is already running
//!   takes effect automatically within ~250 ms; disconnecting immediately
//!   clears that device's inputs so no button or direction can ever stick.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use crate::core::{button, ControllerMapping, INVALID_BUTTON};

const JS_EVENT_BUTTON: u8 = 0x01;
const JS_EVENT_AXIS: u8 = 0x02;
const JS_EVENT_INIT: u8 = 0x80;

const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;

const INPUT_PROP_ACCELEROMETER: u16 = 0x06;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_HAT0X: u16 = 0x10;
const ABS_HAT0Y: u16 = 0x11;

const BTN_MISC: u16 = 0x100;
const BTN_LEFT: u16 = 0x110;
const BTN_JOYSTICK: u16 = 0x120;
const BTN_A: u16 = 0x130; // BTN_SOUTH — Xbox A / PS Cross
const BTN_B: u16 = 0x131; // BTN_EAST — Xbox B / PS Circle
const BTN_X: u16 = 0x133; // BTN_NORTH — Xbox X / PS Square
const BTN_TR: u16 = 0x137; // Xbox RB / PS R1
#[cfg(test)]
const BTN_SELECT: u16 = 0x13a; // Xbox View / Back (intentionally unmapped)
const BTN_START: u16 = 0x13b; // Xbox Menu (≡) / Start
const BTN_THUMBR: u16 = 0x13e;
const BTN_TOOL_PEN: u16 = 0x140;
const BTN_TOUCH: u16 = 0x14a;
const BTN_DPAD_UP: u16 = 0x220;
const BTN_DPAD_DOWN: u16 = 0x221;
const BTN_DPAD_LEFT: u16 = 0x222;
const BTN_DPAD_RIGHT: u16 = 0x223;
const BTN_TRIGGER_HAPPY1: u16 = 0x2c0;
const BTN_TRIGGER_HAPPY40: u16 = 0x2e7;
const KEY_MAX: u16 = 0x2ff;

/// Default radial deadzone (normalized `0.0..=1.0`) for modern circular analog
/// sticks when `pad_axis_x` / `pad_axis_y` is at TH07's default (`600`) or `0`.
const DEFAULT_RADIAL_DEADZONE: f32 = 0.28;
const HAT_THRESHOLD: i32 = 16_384;

/// Maps normalized circular analog stick coordinates (`-32767..=32767`) to
/// 8-way `TH_BUTTON_*` directional bits using a radial deadzone and 8 equal
/// 45-degree sectors (eliminating the diagonal deadzone/narrow-cone artifact
/// of square per-axis thresholds on circular thumbsticks).
#[must_use]
pub fn stick_direction_bits(stick_x: i32, stick_y: i32, pad_x: i16, pad_y: i16) -> u16 {
    let avg_cfg = match (pad_x > 0, pad_y > 0) {
        (true, true) => (f32::from(pad_x.clamp(200, 950)) + f32::from(pad_y.clamp(200, 950))) * 0.5,
        (true, false) => f32::from(pad_x.clamp(200, 950)),
        (false, true) => f32::from(pad_y.clamp(200, 950)),
        (false, false) => 600.0,
    };
    let radial_deadzone = ((avg_cfg / 600.0) * DEFAULT_RADIAL_DEADZONE).clamp(0.12, 0.55);

    let nx = stick_x as f32 / 32_767.0;
    let ny = stick_y as f32 / 32_767.0;
    if nx.hypot(ny) < radial_deadzone {
        return 0;
    }

    let angle = ny.atan2(nx);
    let sector =
        ((angle + std::f32::consts::PI) / std::f32::consts::FRAC_PI_4 + 0.5).floor() as i32 & 7;
    match sector {
        0 => button::TH_BUTTON_LEFT,
        1 => button::TH_BUTTON_UP | button::TH_BUTTON_LEFT,
        2 => button::TH_BUTTON_UP,
        3 => button::TH_BUTTON_UP | button::TH_BUTTON_RIGHT,
        4 => button::TH_BUTTON_RIGHT,
        5 => button::TH_BUTTON_DOWN | button::TH_BUTTON_RIGHT,
        6 => button::TH_BUTTON_DOWN,
        7 => button::TH_BUTTON_DOWN | button::TH_BUTTON_LEFT,
        _ => 0,
    }
}

fn debug_enabled() -> bool {
    static DEBUG: OnceLock<bool> = OnceLock::new();
    *DEBUG.get_or_init(|| std::env::var_os("TH07_DEBUG_GAMEPAD").is_some())
}

/// Converts a raw `[i16; 9]` array from `Th07Config::controller_mapping` into a
/// [`ControllerMapping`].
#[must_use]
pub const fn mapping_from_cfg(raw: [i16; 9]) -> ControllerMapping {
    ControllerMapping {
        shoot_button: raw[0],
        bomb_button: raw[1],
        focus_button: raw[2],
        menu_button: raw[3],
        up_button: raw[4],
        down_button: raw[5],
        left_button: raw[6],
        right_button: raw[7],
        skip_button: raw[8],
    }
}

/// Decoded 8-byte Linux `struct js_event`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsEvent {
    pub time: u32,
    pub value: i16,
    pub event_type: u8,
    pub number: u8,
}

impl JsEvent {
    #[must_use]
    pub fn from_le_bytes(buf: [u8; 8]) -> Self {
        Self {
            time: u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]),
            value: i16::from_le_bytes([buf[4], buf[5]]),
            event_type: buf[6],
            number: buf[7],
        }
    }

    #[must_use]
    pub const fn kind(self) -> u8 {
        self.event_type & !JS_EVENT_INIT
    }

    #[must_use]
    pub const fn is_init(self) -> bool {
        self.event_type & JS_EVENT_INIT != 0
    }
}

/// Decoded Linux `struct input_event` (evdev).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvdevEvent {
    pub event_type: u16,
    pub code: u16,
    pub value: i32,
}

impl EvdevEvent {
    #[cfg(target_pointer_width = "64")]
    pub const BYTE_SIZE: usize = 24;
    #[cfg(target_pointer_width = "32")]
    pub const BYTE_SIZE: usize = 16;

    #[must_use]
    pub fn from_le_bytes(buf: &[u8]) -> Option<Self> {
        if buf.len() < Self::BYTE_SIZE {
            return None;
        }
        let off = Self::BYTE_SIZE - 8;
        Some(Self {
            event_type: u16::from_le_bytes([buf[off], buf[off + 1]]),
            code: u16::from_le_bytes([buf[off + 2], buf[off + 3]]),
            value: i32::from_le_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]),
        })
    }
}

/// Parses a Linux sysfs hex bitmask into an ascending list of set bit indices.
#[must_use]
pub fn parse_linux_bitmask(text: &str) -> Vec<u16> {
    let word_bits = usize::BITS as usize;
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut set_bits = Vec::new();
    for (word_idx, word) in words.iter().rev().enumerate() {
        let Ok(val) = usize::from_str_radix(word, 16) else {
            continue;
        };
        if val == 0 {
            continue;
        }
        for bit in 0..word_bits {
            if (val & (1usize << bit)) != 0 {
                let code = word_idx * word_bits + bit;
                if let Ok(code_u16) = u16::try_from(code) {
                    set_bits.push(code_u16);
                }
            }
        }
    }
    set_bits
}

/// Computes the exact `joydev` button-index -> Linux `BTN_*` mapping from
/// `capabilities/key`, mirroring `drivers/input/joydev.c`.
#[must_use]
pub fn joydev_button_map_from_key_bits(key_bits: &[u16]) -> Vec<u16> {
    let mut out = Vec::new();
    for &code in key_bits {
        if (BTN_JOYSTICK..=KEY_MAX).contains(&code) {
            out.push(code);
        }
    }
    for &code in key_bits {
        if (BTN_MISC..BTN_JOYSTICK).contains(&code) {
            out.push(code);
        }
    }
    out
}

/// Returns `true` if `key_bits` advertises a real joystick or gamepad.
#[must_use]
pub fn is_gamepad_key_caps(key_bits: &[u16]) -> bool {
    let has_pad_btn = key_bits.iter().any(|&code| {
        (BTN_JOYSTICK..=BTN_THUMBR).contains(&code)
            || (BTN_TRIGGER_HAPPY1..=BTN_TRIGGER_HAPPY40).contains(&code)
    });
    if !has_pad_btn {
        return false;
    }
    let has_pointer_btn = key_bits
        .iter()
        .any(|&code| matches!(code, BTN_LEFT | BTN_TOUCH | BTN_TOOL_PEN));
    !(has_pointer_btn && !key_bits.contains(&BTN_A))
}

/// Default Xbox-style `ControllerMapping`:
/// - `A` (0) = Shoot / Confirm
/// - `B` (1) = Bomb / Cancel
/// - `RB` (5) = Focus (slow movement)
/// - `X` (2) = Skip dialogue
#[must_use]
pub const fn default_xbox_mapping() -> ControllerMapping {
    ControllerMapping {
        shoot_button: 0,
        bomb_button: 1,
        focus_button: 5,
        menu_button: INVALID_BUTTON,
        up_button: INVALID_BUTTON,
        down_button: INVALID_BUTTON,
        left_button: INVALID_BUTTON,
        right_button: INVALID_BUTTON,
        skip_button: 2,
    }
}

/// Returns `true` if `m` is a legacy placeholder mapping.
#[must_use]
pub const fn is_legacy_placeholder_mapping(m: ControllerMapping) -> bool {
    let is_0_to_8 = m.shoot_button == 0
        && m.bomb_button == 1
        && m.focus_button == 2
        && m.menu_button == 3
        && m.up_button == 4
        && m.down_button == 5
        && m.left_button == 6
        && m.right_button == 7
        && m.skip_button == 8;
    let is_default_th07_placeholder = m.shoot_button == 0
        && m.bomb_button == 1
        && m.focus_button == 2
        && m.menu_button == 3
        && m.up_button == INVALID_BUTTON
        && m.down_button == INVALID_BUTTON
        && m.left_button == INVALID_BUTTON
        && m.right_button == INVALID_BUTTON
        && m.skip_button == INVALID_BUTTON;
    let is_shoot_focus_overlap = m.shoot_button == 0
        && m.bomb_button == 1
        && (m.focus_button == 0 || m.focus_button == 2)
        && m.menu_button == INVALID_BUTTON
        && m.up_button == INVALID_BUTTON
        && m.down_button == INVALID_BUTTON
        && m.left_button == INVALID_BUTTON
        && m.right_button == INVALID_BUTTON
        && m.skip_button == INVALID_BUTTON;
    is_0_to_8 || is_default_th07_placeholder || is_shoot_focus_overlap
}

#[must_use]
pub const fn sanitize_mapping(m: ControllerMapping) -> ControllerMapping {
    if is_legacy_placeholder_mapping(m) {
        default_xbox_mapping()
    } else {
        m
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum EvdevAxisMode {
    #[default]
    Signed16,
    Unsigned8,
    Unsigned16,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct EvdevAxisTracker {
    seen: bool,
    mode: EvdevAxisMode,
    last_raw: i32,
}

impl EvdevAxisTracker {
    pub fn normalize(&mut self, value: i32) -> i32 {
        if !self.seen {
            self.seen = true;
            self.last_raw = value;
            self.mode = if (120..=136).contains(&value) {
                EvdevAxisMode::Unsigned8
            } else if (28_672..=36_864).contains(&value) {
                EvdevAxisMode::Unsigned16
            } else {
                EvdevAxisMode::Signed16
            };
            return 0;
        }

        if value < 0 {
            self.mode = EvdevAxisMode::Signed16;
        } else if value > 255 && self.mode == EvdevAxisMode::Unsigned8 {
            self.mode = if value > 32_767 {
                EvdevAxisMode::Unsigned16
            } else {
                EvdevAxisMode::Signed16
            };
        } else if self.mode == EvdevAxisMode::Unsigned8
            && value == 0
            && (120..=136).contains(&self.last_raw)
        {
            self.mode = EvdevAxisMode::Signed16;
        }

        self.last_raw = value;

        match self.mode {
            EvdevAxisMode::Signed16 => value.clamp(-32_767, 32_767),
            EvdevAxisMode::Unsigned8 => {
                let scaled = ((i64::from(value) - 128) * 32_767) / 127;
                scaled.clamp(-32_767, 32_767) as i32
            }
            EvdevAxisMode::Unsigned16 => {
                let scaled = ((i64::from(value) - 32_768) * 32_767) / 32_767;
                scaled.clamp(-32_767, 32_767) as i32
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeviceState {
    pub num_buttons: u16,
    pub verified_gamepad: bool,
    pub raw_buttons: [u8; 32],
    pub pressed_btn_codes: HashSet<u16>,
    pub stick_x: i32,
    pub stick_y: i32,
    pub hat_x: i32,
    pub hat_y: i32,
    pub axis_map: Vec<u16>,
    pub button_map: Vec<u16>,
    pub init_centered_axes: HashSet<u8>,
    pub evdev_button_indices: HashMap<u16, usize>,
    pub evdev_x_range: EvdevAxisTracker,
    pub evdev_y_range: EvdevAxisTracker,
}

impl DeviceState {
    pub fn apply_js_event(&mut self, ev: JsEvent) {
        let idx = ev.number as usize;
        match ev.kind() {
            JS_EVENT_BUTTON => {
                if (ev.number as u16) + 1 > self.num_buttons {
                    self.num_buttons = (ev.number as u16) + 1;
                }
                if self.num_buttons >= 2 {
                    self.verified_gamepad = true;
                }
                if ev.is_init() {
                    return;
                }
                let pressed = ev.value != 0;
                if idx < self.raw_buttons.len() {
                    self.raw_buttons[idx] = if pressed { 0x80 } else { 0 };
                }
                if let Some(&code) = self.button_map.get(idx) {
                    if pressed {
                        self.pressed_btn_codes.insert(code);
                    } else {
                        self.pressed_btn_codes.remove(&code);
                    }
                }
            }
            JS_EVENT_AXIS => {
                let val = i32::from(ev.value);
                if ev.is_init() {
                    if val.abs() < 8_000 {
                        self.init_centered_axes.insert(ev.number);
                    }
                    return;
                }
                if let Some(&abs_code) = self.axis_map.get(idx) {
                    match abs_code {
                        ABS_X => self.stick_x = val,
                        ABS_Y => self.stick_y = val,
                        ABS_HAT0X => self.hat_x = val,
                        ABS_HAT0Y => self.hat_y = val,
                        _ => {}
                    }
                } else {
                    match ev.number {
                        0 => self.stick_x = val,
                        1 => self.stick_y = val,
                        n if self.init_centered_axes.contains(&n)
                            && (n == 4 || n == 6)
                            && (val == 0 || val.abs() >= 30_000) =>
                        {
                            self.hat_x = val;
                        }
                        n if self.init_centered_axes.contains(&n)
                            && (n == 5 || n == 7)
                            && (val == 0 || val.abs() >= 30_000) =>
                        {
                            self.hat_y = val;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    pub fn apply_evdev_event(&mut self, ev: EvdevEvent) {
        match ev.event_type {
            EV_KEY => {
                let pressed = ev.value != 0;
                if pressed {
                    self.pressed_btn_codes.insert(ev.code);
                } else {
                    self.pressed_btn_codes.remove(&ev.code);
                }
                if let Some(&idx) = self.evdev_button_indices.get(&ev.code)
                    && idx < self.raw_buttons.len() {
                        self.raw_buttons[idx] = if pressed { 0x80 } else { 0 };
                    }
            }
            EV_ABS => match ev.code {
                ABS_X => self.stick_x = self.evdev_x_range.normalize(ev.value),
                ABS_Y => self.stick_y = self.evdev_y_range.normalize(ev.value),
                ABS_HAT0X => self.hat_x = ev.value.clamp(-1, 1) * 32_767,
                ABS_HAT0Y => self.hat_y = ev.value.clamp(-1, 1) * 32_767,
                _ => {}
            },
            _ => {}
        }
    }

    #[must_use]
    pub fn to_input_bits(&self, mapping: ControllerMapping, pad_x: i16, pad_y: i16) -> u16 {
        if !self.verified_gamepad {
            return 0;
        }
        let mapping = sanitize_mapping(mapping);
        let mut bits = 0u16;

        // Radial deadzone + 8 equal 45-degree sectors for the circular analog
        // stick, plus independent digital D-pad hat checks.
        bits |= stick_direction_bits(self.stick_x, self.stick_y, pad_x, pad_y);

        if self.hat_x <= -HAT_THRESHOLD {
            bits |= button::TH_BUTTON_LEFT;
        }
        if self.hat_x >= HAT_THRESHOLD {
            bits |= button::TH_BUTTON_RIGHT;
        }
        if self.hat_y <= -HAT_THRESHOLD {
            bits |= button::TH_BUTTON_UP;
        }
        if self.hat_y >= HAT_THRESHOLD {
            bits |= button::TH_BUTTON_DOWN;
        }

        let has_semantic_gamepad =
            self.button_map.contains(&BTN_A) || self.evdev_button_indices.contains_key(&BTN_A);

        if has_semantic_gamepad {
            for &code in &self.pressed_btn_codes {
                match code {
                    BTN_A => bits |= button::TH_BUTTON_SHOOT,
                    BTN_B => bits |= button::TH_BUTTON_BOMB,
                    BTN_TR => bits |= button::TH_BUTTON_FOCUS,
                    BTN_X => bits |= button::TH_BUTTON_SKIP,
                    BTN_START => bits |= button::TH_BUTTON_MENU,
                    // `BTN_SELECT` (Back/View) is intentionally unmapped:
                    // TH07's pause/menu button is not Select.
                    BTN_DPAD_UP => bits |= button::TH_BUTTON_UP,
                    BTN_DPAD_DOWN => bits |= button::TH_BUTTON_DOWN,
                    BTN_DPAD_LEFT => bits |= button::TH_BUTTON_LEFT,
                    BTN_DPAD_RIGHT => bits |= button::TH_BUTTON_RIGHT,
                    _ => {}
                }
            }
        } else {
            let is_raw_pressed = |btn: i16| -> bool {
                if btn < 0 {
                    return false;
                }
                self.raw_buttons
                    .get(btn as usize)
                    .is_some_and(|&v| v & 0x80 != 0)
            };
            if is_raw_pressed(mapping.shoot_button) {
                bits |= button::TH_BUTTON_SHOOT;
            }
            if is_raw_pressed(mapping.bomb_button) {
                bits |= button::TH_BUTTON_BOMB;
            }
            if is_raw_pressed(mapping.focus_button) {
                bits |= button::TH_BUTTON_FOCUS;
            }
            if is_raw_pressed(mapping.menu_button) {
                bits |= button::TH_BUTTON_MENU;
            }
            if is_raw_pressed(mapping.up_button) {
                bits |= button::TH_BUTTON_UP;
            }
            if is_raw_pressed(mapping.down_button) {
                bits |= button::TH_BUTTON_DOWN;
            }
            if is_raw_pressed(mapping.left_button) {
                bits |= button::TH_BUTTON_LEFT;
            }
            if is_raw_pressed(mapping.right_button) {
                bits |= button::TH_BUTTON_RIGHT;
            }
            if is_raw_pressed(mapping.skip_button) {
                bits |= button::TH_BUTTON_SKIP;
            }
            if is_raw_pressed(7) || is_raw_pressed(9) {
                bits |= button::TH_BUTTON_MENU;
            }
        }

        bits
    }
}

#[derive(Default)]
struct GamepadHub {
    devices: HashMap<PathBuf, DeviceState>,
    claimed_sysfs_parents: HashMap<PathBuf, PathBuf>,
}

fn hub() -> &'static Mutex<GamepadHub> {
    static HUB: OnceLock<Mutex<GamepadHub>> = OnceLock::new();
    HUB.get_or_init(|| Mutex::new(GamepadHub::default()))
}

fn sysfs_device_dir(node_name: &str) -> PathBuf {
    Path::new("/sys/class/input").join(node_name).join("device")
}

fn is_ignored_sensor_device(sys_dev: &Path) -> bool {
    if let Ok(props_txt) = fs::read_to_string(sys_dev.join("properties")) {
        let props = parse_linux_bitmask(&props_txt);
        if props.contains(&INPUT_PROP_ACCELEROMETER) {
            return true;
        }
    }
    if let Ok(name) = fs::read_to_string(sys_dev.join("name")) {
        let lower = name.to_ascii_lowercase();
        if lower.contains("motion")
            || lower.contains("accelerometer")
            || lower.contains("imu")
            || lower.contains("gyro")
            || lower.contains("touchpad")
            || lower.contains("touchscreen")
            || lower.contains("tablet")
            || lower.contains("mouse")
            || lower.contains("keyboard")
        {
            return true;
        }
    }
    false
}

fn has_js_sibling(sys_dev: &Path) -> bool {
    let Ok(entries) = fs::read_dir(sys_dev) else {
        return false;
    };
    entries.flatten().any(|e| {
        e.file_name()
            .to_str()
            .is_some_and(|n| n.starts_with("js") && n[2..].chars().all(|c| c.is_ascii_digit()))
    })
}

fn try_spawn_joydev_reader(dev_path: PathBuf, node_name: &str) {
    let sys_dev = sysfs_device_dir(node_name);
    if is_ignored_sensor_device(&sys_dev) {
        return;
    }

    let axis_map = fs::read_to_string(sys_dev.join("capabilities/abs"))
        .map(|s| parse_linux_bitmask(&s))
        .unwrap_or_default();
    let (button_map, verified_gamepad) = match fs::read_to_string(sys_dev.join("capabilities/key"))
    {
        Ok(key_txt) => {
            let key_bits = parse_linux_bitmask(&key_txt);
            if !is_gamepad_key_caps(&key_bits) {
                return;
            }
            (joydev_button_map_from_key_bits(&key_bits), true)
        }
        Err(_) => (Vec::new(), false),
    };

    let Ok(mut file) = File::open(&dev_path) else {
        return;
    };

    if debug_enabled() {
        let name = fs::read_to_string(sys_dev.join("name"))
            .unwrap_or_else(|_| node_name.to_owned())
            .trim()
            .to_owned();
        eprintln!(
            "[th07-gamepad] opened {} ({name}), abs={axis_map:?}, buttons={}",
            dev_path.display(),
            button_map.len()
        );
    }

    let parent_canon = fs::canonicalize(&sys_dev).ok();
    {
        let Ok(mut guard) = hub().lock() else {
            return;
        };
        if guard.devices.contains_key(&dev_path) {
            return;
        }
        let num_buttons = button_map.len().min(32) as u16;
        let state = DeviceState {
            num_buttons,
            verified_gamepad,
            axis_map,
            button_map,
            ..DeviceState::default()
        };
        guard.devices.insert(dev_path.clone(), state);
        if let Some(parent) = parent_canon {
            guard.claimed_sysfs_parents.insert(dev_path.clone(), parent);
        }
    }

    let node_label = node_name.to_owned();
    let _ = thread::Builder::new()
        .name(format!("th07-pad-{node_label}"))
        .spawn(move || {
            let mut buf = [0u8; 8];
            while file.read_exact(&mut buf).is_ok() {
                let ev = JsEvent::from_le_bytes(buf);
                if debug_enabled() && !ev.is_init() {
                    eprintln!(
                        "[th07-gamepad] {node_label}: type={} num={} val={}",
                        ev.kind(),
                        ev.number,
                        ev.value
                    );
                }
                if let Ok(mut guard) = hub().lock()
                    && let Some(dev) = guard.devices.get_mut(&dev_path) {
                        dev.apply_js_event(ev);
                    }
            }
            if debug_enabled() {
                eprintln!("[th07-gamepad] disconnected {}", dev_path.display());
            }
            if let Ok(mut guard) = hub().lock() {
                guard.devices.remove(&dev_path);
                guard.claimed_sysfs_parents.remove(&dev_path);
            }
        });
}

fn try_spawn_evdev_reader(dev_path: PathBuf, node_name: &str) {
    let sys_dev = sysfs_device_dir(node_name);
    if is_ignored_sensor_device(&sys_dev) || has_js_sibling(&sys_dev) {
        return;
    }

    let Ok(key_txt) = fs::read_to_string(sys_dev.join("capabilities/key")) else {
        return;
    };
    let key_bits = parse_linux_bitmask(&key_txt);
    if !is_gamepad_key_caps(&key_bits) {
        return;
    }

    let parent_canon = fs::canonicalize(&sys_dev).ok();
    {
        let Ok(guard) = hub().lock() else {
            return;
        };
        if guard.devices.contains_key(&dev_path) {
            return;
        }
        if let Some(ref parent) = parent_canon
            && guard.claimed_sysfs_parents.values().any(|p| p == parent) {
                return;
            }
    }

    let Ok(mut file) = File::open(&dev_path) else {
        return;
    };

    if debug_enabled() {
        let name = fs::read_to_string(sys_dev.join("name"))
            .unwrap_or_else(|_| node_name.to_owned())
            .trim()
            .to_owned();
        eprintln!("[th07-gamepad] opened evdev {} ({name})", dev_path.display());
    }

    let button_codes = joydev_button_map_from_key_bits(&key_bits);
    let mut evdev_button_indices = HashMap::new();
    for (idx, code) in button_codes.iter().copied().enumerate().take(32) {
        evdev_button_indices.insert(code, idx);
    }

    {
        let Ok(mut guard) = hub().lock() else {
            return;
        };
        if guard.devices.contains_key(&dev_path) {
            return;
        }
        let state = DeviceState {
            num_buttons: button_codes.len().min(32) as u16,
            verified_gamepad: true,
            evdev_button_indices,
            ..DeviceState::default()
        };
        guard.devices.insert(dev_path.clone(), state);
        if let Some(parent) = parent_canon {
            guard.claimed_sysfs_parents.insert(dev_path.clone(), parent);
        }
    }

    let node_label = node_name.to_owned();
    let _ = thread::Builder::new()
        .name(format!("th07-ev-{node_label}"))
        .spawn(move || {
            let mut buf = [0u8; EvdevEvent::BYTE_SIZE];
            while file.read_exact(&mut buf).is_ok() {
                if let Some(ev) = EvdevEvent::from_le_bytes(&buf) {
                    if debug_enabled() && (ev.event_type == EV_KEY || ev.event_type == EV_ABS) {
                        eprintln!(
                            "[th07-gamepad] evdev {node_label}: type={} code={:#x} val={}",
                            ev.event_type, ev.code, ev.value
                        );
                    }
                    if let Ok(mut guard) = hub().lock()
                        && let Some(dev) = guard.devices.get_mut(&dev_path) {
                            dev.apply_evdev_event(ev);
                        }
                }
            }
            if debug_enabled() {
                eprintln!("[th07-gamepad] disconnected evdev {}", dev_path.display());
            }
            if let Ok(mut guard) = hub().lock() {
                guard.devices.remove(&dev_path);
                guard.claimed_sysfs_parents.remove(&dev_path);
            }
        });
}

fn scan_input_devices() {
    let Ok(entries) = fs::read_dir("/dev/input") else {
        return;
    };
    let mut js_nodes = Vec::new();
    let mut event_nodes = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if let Some(suffix) = name_str.strip_prefix("js") {
            if !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
                js_nodes.push((entry.path(), name_str.to_owned()));
            }
        } else if let Some(suffix) = name_str.strip_prefix("event")
            && !suffix.is_empty() && suffix.chars().all(|c| c.is_ascii_digit()) {
                event_nodes.push((entry.path(), name_str.to_owned()));
            }
    }
    js_nodes.sort();
    event_nodes.sort();

    let existing: HashSet<PathBuf> = hub()
        .lock()
        .map(|g| g.devices.keys().cloned().collect())
        .unwrap_or_default();

    for (path, name) in js_nodes {
        if !existing.contains(&path) {
            try_spawn_joydev_reader(path, &name);
        }
    }
    for (path, name) in event_nodes {
        if !existing.contains(&path) {
            try_spawn_evdev_reader(path, &name);
        }
    }
}

/// Ensures the background hotplug scanner thread is running (once per process).
pub fn ensure_monitor_started() {
    if cfg!(test) || std::env::var_os("TH07_NO_GAMEPAD").is_some() {
        return;
    }
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        scan_input_devices();
        let _ = thread::Builder::new()
            .name("th07-gamepad-hotplug".to_owned())
            .spawn(|| loop {
                thread::sleep(Duration::from_millis(250));
                scan_input_devices();
            });
    });
}

/// Number of verified gamepads currently opened by the hotplug monitor.
#[must_use]
pub fn connected_device_count() -> usize {
    ensure_monitor_started();
    hub().lock().map_or(0, |guard| guard.devices.len())
}

/// Polls all connected Linux gamepads and returns the combined `TH_BUTTON_*`
/// bitmask using `mapping` and the configured axis deadzones.
#[must_use]
pub fn poll_input_bits(mapping: ControllerMapping, pad_x: i16, pad_y: i16) -> u16 {
    ensure_monitor_started();
    let Ok(guard) = hub().lock() else {
        return 0;
    };
    let mut bits = 0u16;
    for dev in guard.devices.values() {
        bits |= dev.to_input_bits(mapping, pad_x, pad_y);
    }
    bits
}

#[cfg(test)]
mod tests {
    use super::*;

    const BTN_Y: u16 = 0x134;
    const BTN_TL: u16 = 0x136;

    fn xbox_button_map() -> Vec<u16> {
        vec![BTN_A, BTN_B, BTN_X, BTN_Y, BTN_TL, BTN_TR, BTN_SELECT, BTN_START]
    }

    #[test]
    fn parses_linux_sysfs_bitmask_words_msb_to_lsb() {
        let bits = parse_linux_bitmask("3003f");
        assert_eq!(bits, vec![0, 1, 2, 3, 4, 5, 16, 17]);

        let multi = parse_linux_bitmask("1 1");
        assert_eq!(multi, vec![0, usize::BITS as u16]);
    }

    #[test]
    fn rejects_zero_button_motion_sensors_and_tablets() {
        assert!(!is_gamepad_key_caps(&parse_linux_bitmask("0")));
        assert!(!is_gamepad_key_caps(&parse_linux_bitmask("1f0000 0 0 0 0")));
        assert!(is_gamepad_key_caps(&[BTN_A, BTN_B, BTN_START]));
    }

    #[test]
    fn js_event_init_does_not_stick_up_or_buttons() {
        let mut dev = DeviceState {
            verified_gamepad: true,
            axis_map: vec![ABS_X, ABS_Y, 2, 3, 4, 5, ABS_HAT0X, ABS_HAT0Y],
            button_map: xbox_button_map(),
            ..DeviceState::default()
        };
        dev.apply_js_event(JsEvent {
            time: 0,
            value: -32767,
            event_type: JS_EVENT_AXIS | JS_EVENT_INIT,
            number: 1,
        });
        dev.apply_js_event(JsEvent {
            time: 0,
            value: 1,
            event_type: JS_EVENT_BUTTON | JS_EVENT_INIT,
            number: 0,
        });
        assert_eq!(dev.to_input_bits(default_xbox_mapping(), 600, 600), 0);
    }

    #[test]
    fn xbox_layout_maps_buttons_without_overlap() {
        let mut dev = DeviceState {
            verified_gamepad: true,
            axis_map: vec![ABS_X, ABS_Y, ABS_HAT0X, ABS_HAT0Y],
            button_map: xbox_button_map(),
            ..DeviceState::default()
        };
        let map = default_xbox_mapping();

        dev.apply_js_event(JsEvent { time: 1, value: 1, event_type: JS_EVENT_BUTTON, number: 0 });
        assert_eq!(dev.to_input_bits(map, 600, 600), button::TH_BUTTON_SHOOT);
        dev.apply_js_event(JsEvent { time: 2, value: 0, event_type: JS_EVENT_BUTTON, number: 0 });

        dev.apply_js_event(JsEvent { time: 3, value: 1, event_type: JS_EVENT_BUTTON, number: 1 });
        assert_eq!(dev.to_input_bits(map, 600, 600), button::TH_BUTTON_BOMB);
        dev.apply_js_event(JsEvent { time: 4, value: 0, event_type: JS_EVENT_BUTTON, number: 1 });

        dev.apply_js_event(JsEvent { time: 5, value: 1, event_type: JS_EVENT_BUTTON, number: 5 });
        assert_eq!(dev.to_input_bits(map, 600, 600), button::TH_BUTTON_FOCUS);
        dev.apply_js_event(JsEvent { time: 6, value: 0, event_type: JS_EVENT_BUTTON, number: 5 });

        dev.apply_js_event(JsEvent { time: 7, value: 1, event_type: JS_EVENT_BUTTON, number: 7 });
        assert_eq!(dev.to_input_bits(map, 600, 600), button::TH_BUTTON_MENU);
        dev.apply_js_event(JsEvent { time: 8, value: 0, event_type: JS_EVENT_BUTTON, number: 7 });

        // SELECT / Back must not trigger pause (`TH_BUTTON_MENU`) or confirm.
        dev.apply_js_event(JsEvent { time: 9, value: 1, event_type: JS_EVENT_BUTTON, number: 6 });
        assert_eq!(
            dev.to_input_bits(map, 600, 600) & (button::TH_BUTTON_MENU | button::TH_BUTTON_ENTER),
            0
        );
    }

    #[test]
    fn evdev_fallback_normalizes_dualsense_and_xbox_axes() {
        let mut dev = DeviceState {
            verified_gamepad: true,
            evdev_button_indices: HashMap::from([(BTN_A, 0), (BTN_B, 1), (BTN_TR, 5)]),
            ..DeviceState::default()
        };
        let map = default_xbox_mapping();

        dev.apply_evdev_event(EvdevEvent { event_type: EV_ABS, code: ABS_X, value: 128 });
        assert_eq!(dev.to_input_bits(map, 600, 600), 0);

        dev.apply_evdev_event(EvdevEvent { event_type: EV_ABS, code: ABS_X, value: 255 });
        assert_ne!(dev.to_input_bits(map, 600, 600) & button::TH_BUTTON_RIGHT, 0);

        dev.apply_evdev_event(EvdevEvent { event_type: EV_KEY, code: BTN_B, value: 1 });
        assert_ne!(dev.to_input_bits(map, 600, 600) & button::TH_BUTTON_BOMB, 0);
    }

    #[test]
    fn radial_8way_stick_detects_all_diagonals_without_deadzone_gap() {
        assert_eq!(stick_direction_bits(0, 0, 600, 600), 0);
        assert_eq!(stick_direction_bits(5_000, 5_000, 600, 600), 0);

        let r = 0.40_f32 * 32_767.0;
        let cases = [
            (0.0_f32, button::TH_BUTTON_RIGHT),
            (45.0, button::TH_BUTTON_DOWN | button::TH_BUTTON_RIGHT),
            (90.0, button::TH_BUTTON_DOWN),
            (135.0, button::TH_BUTTON_DOWN | button::TH_BUTTON_LEFT),
            (180.0, button::TH_BUTTON_LEFT),
            (-135.0, button::TH_BUTTON_UP | button::TH_BUTTON_LEFT),
            (-90.0, button::TH_BUTTON_UP),
            (-45.0, button::TH_BUTTON_UP | button::TH_BUTTON_RIGHT),
            (30.0, button::TH_BUTTON_DOWN | button::TH_BUTTON_RIGHT),
            (60.0, button::TH_BUTTON_DOWN | button::TH_BUTTON_RIGHT),
            (-30.0, button::TH_BUTTON_UP | button::TH_BUTTON_RIGHT),
            (-60.0, button::TH_BUTTON_UP | button::TH_BUTTON_RIGHT),
            (120.0, button::TH_BUTTON_DOWN | button::TH_BUTTON_LEFT),
            (150.0, button::TH_BUTTON_DOWN | button::TH_BUTTON_LEFT),
            (-120.0, button::TH_BUTTON_UP | button::TH_BUTTON_LEFT),
            (-150.0, button::TH_BUTTON_UP | button::TH_BUTTON_LEFT),
        ];
        for (deg, expected) in cases {
            let rad = deg.to_radians();
            let x = (rad.cos() * r).round() as i32;
            let y = (rad.sin() * r).round() as i32;
            assert_eq!(
                stick_direction_bits(x, y, 600, 600),
                expected,
                "angle {deg} deg"
            );
        }
    }
}
