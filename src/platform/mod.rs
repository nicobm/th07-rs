//! Native platform backend: Wayland window/input via `winit`, with either pure
//! Vulkan rendering via `wgpu` (default `vulkan` feature) or pure OpenGL/EGL
//! (Mesa Zink) rendering (`--no-default-features --features gl`). No SDL, no
//! X11, no native build toolchain.
//!
//! Everything here is feature-gated (`platform`). With `--no-default-features`
//! the crate stays headless and its tests need no display or GPU.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;

use wgpu::util::DeviceExt;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::platform::wayland::EventLoopBuilderExtWayland;
use winit::window::{Fullscreen, Window, WindowAttributes, WindowLevel};

use crate::core::button;

const LOGICAL_WIDTH: f32 = 640.0;
const LOGICAL_HEIGHT: f32 = 480.0;

/// Default client area for windowed mode (`1024x768`). The game still starts
/// borderless fullscreen on the active monitor; leaving fullscreen restores
/// this fixed window size.
pub const DEFAULT_WINDOW_WIDTH: u32 = 1024;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 768;
const D3DCLEAR_TARGET: u32 = 0x0000_0001;

const SHADER: &str = r#"
struct VertexInput {
    @location(0) clip_pos: vec4f,
    @location(1) uv: vec2f,
    @location(2) color: vec4f,
    @location(3) fog_color_op: vec4f,
    @location(4) fog_factor: f32,
};

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) fog_color_op: vec4f,
    @location(3) fog_factor: f32,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.position = input.clip_pos;
    out.uv = input.uv;
    out.color = input.color;
    out.fog_color_op = input.fog_color_op;
    out.fog_factor = input.fog_factor;
    return out;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4f {
    return input.color;
}

@group(0) @binding(0) var sprite_texture: texture_2d<f32>;
@group(0) @binding(1) var sprite_sampler: sampler;

@fragment
fn fs_textured(input: VertexOutput) -> @location(0) vec4f {
    let tex = textureSample(sprite_texture, sprite_sampler, input.uv);
    var out_color: vec4f;
    if (input.fog_color_op.w > 0.5) {
        out_color = vec4f(min(tex.rgb + input.color.rgb, vec3f(1.0)), tex.a * input.color.a);
    } else {
        out_color = tex * input.color;
    }
    if (out_color.a < (4.0 / 255.0)) {
        discard;
    }
    let rgb = mix(input.fog_color_op.xyz, out_color.rgb, input.fog_factor);
    return vec4f(rgb, out_color.a);
}
"#;

/// GPU vertex matching `SHADER`'s `VertexInput` (64 bytes, tightly packed).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct GpuVertex {
    pub clip_pos: [f32; 4],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    /// `xyz` = linear fog RGB, `w` = `0.0` (modulate) or `1.0` (add).
    pub fog_color_op: [f32; 4],
    pub fog_factor: f32,
    pub _pad: f32,
}

const _: () = assert!(std::mem::size_of::<GpuVertex>() == 64);

fn vertices_as_bytes(verts: &[GpuVertex]) -> Vec<u8> {
    let mut out = Vec::with_capacity(std::mem::size_of_val(verts));
    for v in verts {
        for f in v.clip_pos {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in v.uv {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in v.color {
            out.extend_from_slice(&f.to_le_bytes());
        }
        for f in v.fog_color_op {
            out.extend_from_slice(&f.to_le_bytes());
        }
        out.extend_from_slice(&v.fog_factor.to_le_bytes());
        out.extend_from_slice(&v._pad.to_le_bytes());
    }
    out
}

/// Identifies a cached GPU texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextureKey {
    SolidWhite,
    Anm(i32),
    Surface(i32),
}

/// Pipeline key selecting blend mode and depth state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PipelineKey {
    pub additive: bool,
    pub z_write: bool,
    pub z_test: bool,
}

/// One queued quad (4 vertices in triangle-strip order `[TL, TR, BL, BR]`).
#[derive(Clone, Copy, Debug)]
pub struct DrawQuad {
    pub vertices: [GpuVertex; 4],
    pub texture: TextureKey,
    pub pipeline: PipelineKey,
    pub is_3d: bool,
    pub viewport: [f32; 6],
}

/// Decodes a D3D `A8R8G8B8` color into `[r, g, b, a]` in `0.0..=1.0`.
#[must_use]
pub fn decode_argb(color: u32) -> [f32; 4] {
    [
        f32::from(((color >> 16) & 0xff) as u8) / 255.0,
        f32::from(((color >> 8) & 0xff) as u8) / 255.0,
        f32::from((color & 0xff) as u8) / 255.0,
        f32::from(((color >> 24) & 0xff) as u8) / 255.0,
    ]
}

struct InputState {
    bits: AtomicU16,
    closing: AtomicBool,
    pending_resize: AtomicU64,
}

impl InputState {
    fn new() -> Self {
        Self {
            bits: AtomicU16::new(0),
            closing: AtomicBool::new(false),
            pending_resize: AtomicU64::new(0),
        }
    }

    fn bits(&self) -> u16 {
        self.bits.load(Ordering::Relaxed)
    }

    fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Clone, Copy)]
enum PlatformEvent {
    SetFullscreen(bool),
}

static EVENT_PROXY: OnceLock<EventLoopProxy<PlatformEvent>> = OnceLock::new();
static IS_FULLSCREEN: AtomicBool = AtomicBool::new(true);
static REBIND_CAPTURE: AtomicBool = AtomicBool::new(false);

const DEFAULT_PRIMARY_KEYS: [KeyCode; 9] = [
    KeyCode::KeyJ,   // 0: Shoot
    KeyCode::KeyK,   // 1: Bomb
    KeyCode::KeyL,   // 2: Focus
    KeyCode::Escape, // 3: Menu / Back
    KeyCode::KeyW,   // 4: Up
    KeyCode::KeyS,   // 5: Down
    KeyCode::KeyA,   // 6: Left
    KeyCode::KeyD,   // 7: Right
    KeyCode::KeyI,   // 8: Skip
];

const ACTION_BITS: [u16; 9] = [
    button::TH_BUTTON_SHOOT,
    button::TH_BUTTON_BOMB,
    button::TH_BUTTON_FOCUS,
    button::TH_BUTTON_MENU,
    button::TH_BUTTON_UP,
    button::TH_BUTTON_DOWN,
    button::TH_BUTTON_LEFT,
    button::TH_BUTTON_RIGHT,
    button::TH_BUTTON_SKIP,
];

fn primary_keys() -> &'static Mutex<[KeyCode; 9]> {
    static KEYS: OnceLock<Mutex<[KeyCode; 9]>> = OnceLock::new();
    KEYS.get_or_init(|| Mutex::new(DEFAULT_PRIMARY_KEYS))
}

fn captured_key_slot() -> &'static Mutex<Option<KeyCode>> {
    static SLOT: OnceLock<Mutex<Option<KeyCode>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

/// Requests borderless fullscreen (`true`) or windowed (`false`) mode on the
/// live Wayland window.
pub fn set_fullscreen(enabled: bool) {
    IS_FULLSCREEN.store(enabled, Ordering::Relaxed);
    if let Some(proxy) = EVENT_PROXY.get() {
        let _ = proxy.send_event(PlatformEvent::SetFullscreen(enabled));
    }
}

/// Returns whether the Wayland window is currently in fullscreen mode.
#[must_use]
pub fn is_fullscreen() -> bool {
    IS_FULLSCREEN.load(Ordering::Relaxed)
}

/// Starts capturing the next non-repeat key press for live Key Config rebinding.
pub fn begin_key_capture() {
    if let Ok(mut slot) = captured_key_slot().lock() {
        *slot = None;
    }
    REBIND_CAPTURE.store(true, Ordering::Relaxed);
}

/// Cancels any pending Key Config key capture.
pub fn cancel_key_capture() {
    REBIND_CAPTURE.store(false, Ordering::Relaxed);
    if let Ok(mut slot) = captured_key_slot().lock() {
        *slot = None;
    }
}

/// Polls whether a key was captured since [`begin_key_capture`].
#[must_use]
pub fn poll_captured_key() -> Option<KeyCode> {
    captured_key_slot().lock().ok().and_then(|mut s| s.take())
}

/// Rebinds one of the 9 primary gameplay actions on the fly (swapping if
/// another action already used `code`).
pub fn set_primary_key(action: usize, code: KeyCode) {
    if action >= DEFAULT_PRIMARY_KEYS.len() {
        return;
    }
    if let Ok(mut keys) = primary_keys().lock() {
        let old = keys[action];
        if let Some(other) = keys.iter().position(|&k| k == code) {
            keys[other] = old;
        }
        keys[action] = code;
    }
}

/// Restores all 9 primary keyboard bindings to their defaults (WASD + JKLI + Esc).
pub fn reset_default_keys() {
    if let Ok(mut keys) = primary_keys().lock() {
        *keys = DEFAULT_PRIMARY_KEYS;
    }
}

/// Human-readable ASCII label for a key code (shown in Options -> Key Config).
#[must_use]
pub fn key_code_label(code: KeyCode) -> String {
    match code {
        KeyCode::Escape => "ESC".to_owned(),
        KeyCode::Space => "SPACE".to_owned(),
        KeyCode::Enter => "ENTER".to_owned(),
        KeyCode::Tab => "TAB".to_owned(),
        KeyCode::Backspace => "BKSP".to_owned(),
        KeyCode::ShiftLeft => "LSHIFT".to_owned(),
        KeyCode::ShiftRight => "RSHIFT".to_owned(),
        KeyCode::ControlLeft => "LCTRL".to_owned(),
        KeyCode::ControlRight => "RCTRL".to_owned(),
        KeyCode::AltLeft => "LALT".to_owned(),
        KeyCode::AltRight => "RALT".to_owned(),
        KeyCode::ArrowUp => "UP".to_owned(),
        KeyCode::ArrowDown => "DOWN".to_owned(),
        KeyCode::ArrowLeft => "LEFT".to_owned(),
        KeyCode::ArrowRight => "RIGHT".to_owned(),
        other => {
            let dbg = format!("{other:?}");
            if let Some(ch) = dbg.strip_prefix("Key") {
                ch.to_owned()
            } else if let Some(d) = dbg.strip_prefix("Digit") {
                d.to_owned()
            } else {
                dbg.to_ascii_uppercase()
            }
        }
    }
}

/// Returns the formatted label of the primary key currently bound to `action`.
#[must_use]
pub fn primary_key_label(action: usize) -> String {
    let code = primary_keys()
        .lock()
        .ok()
        .and_then(|keys| keys.get(action).copied())
        .unwrap_or(KeyCode::Escape);
    key_code_label(code)
}

#[must_use]
fn key_bit(key: KeyCode) -> u16 {
    if let Ok(keys) = primary_keys().lock() {
        for (i, &bound) in keys.iter().enumerate() {
            if bound == key {
                return ACTION_BITS[i];
            }
        }
    }
    match key {
        KeyCode::KeyZ | KeyCode::Space => button::TH_BUTTON_SHOOT,
        KeyCode::KeyX => button::TH_BUTTON_BOMB,
        KeyCode::ShiftLeft | KeyCode::ShiftRight => button::TH_BUTTON_FOCUS,
        KeyCode::ArrowUp => button::TH_BUTTON_UP,
        KeyCode::ArrowDown => button::TH_BUTTON_DOWN,
        KeyCode::ArrowLeft => button::TH_BUTTON_LEFT,
        KeyCode::ArrowRight => button::TH_BUTTON_RIGHT,
        KeyCode::ControlLeft | KeyCode::ControlRight => button::TH_BUTTON_SKIP,
        KeyCode::Enter => button::TH_BUTTON_ENTER,
        KeyCode::KeyQ => button::TH_BUTTON_Q,
        KeyCode::KeyR => button::TH_BUTTON_RESET,
        _ => 0,
    }
}

fn parse_key_name(name: &str) -> u16 {
    match name.trim().to_ascii_lowercase().as_str() {
        "up" | "w" => button::TH_BUTTON_UP,
        "down" | "s" => button::TH_BUTTON_DOWN,
        "left" | "a" => button::TH_BUTTON_LEFT,
        "right" | "d" => button::TH_BUTTON_RIGHT,
        "shoot" | "j" | "z" => button::TH_BUTTON_SHOOT,
        "bomb" | "k" | "x" => button::TH_BUTTON_BOMB,
        "focus" | "l" | "shift" => button::TH_BUTTON_FOCUS,
        "menu" | "esc" => button::TH_BUTTON_MENU,
        "skip" | "i" | "ctrl" => button::TH_BUTTON_SKIP,
        "enter" => button::TH_BUTTON_ENTER,
        "q" => button::TH_BUTTON_Q,
        "r" => button::TH_BUTTON_RESET,
        _ => 0,
    }
}

fn debug_key_bits() -> u16 {
    static DEBUG_BITS: OnceLock<u16> = OnceLock::new();
    *DEBUG_BITS.get_or_init(|| {
        let Ok(keys) = std::env::var("TH07_DEBUG_KEYS") else {
            return 0;
        };
        keys.split(',').fold(0u16, |acc, k| acc | parse_key_name(k))
    })
}

fn script_key_bits(frame: u32) -> u16 {
    static SCRIPT_KEYS: OnceLock<Vec<(u32, u32, u16)>> = OnceLock::new();
    let entries = SCRIPT_KEYS.get_or_init(|| {
        let Ok(spec) = std::env::var("TH07_SCRIPT_KEYS") else {
            return Vec::new();
        };
        let mut parsed = Vec::new();
        for item in spec.split(',') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            let Some((range, key)) = item.split_once(':') else {
                continue;
            };
            let (start, end) = if let Some((a, b)) = range.split_once('-') {
                let Ok(s) = a.trim().parse::<u32>() else {
                    continue;
                };
                let Ok(e) = b.trim().parse::<u32>() else {
                    continue;
                };
                (s, e)
            } else {
                let Ok(s) = range.trim().parse::<u32>() else {
                    continue;
                };
                (s, s)
            };
            let bit = parse_key_name(key);
            if bit != 0 {
                parsed.push((start, end, bit));
            }
        }
        parsed
    });
    entries
        .iter()
        .filter(|&&(s, e, _)| frame >= s && frame <= e)
        .fold(0u16, |acc, &(_, _, bit)| acc | bit)
}

/// Maps scripted harness key bits to a representative `KeyCode` so Key
/// Config capture can be exercised by `TH07_SCRIPT_KEYS` (normal gameplay
/// input still comes from winit events when no script env is set).
fn scripted_capture_code(bits: u16) -> Option<KeyCode> {
    if bits & button::TH_BUTTON_Q != 0 {
        Some(KeyCode::KeyQ)
    } else if bits & button::TH_BUTTON_RESET != 0 {
        Some(KeyCode::KeyR)
    } else if bits & button::TH_BUTTON_ENTER != 0 {
        Some(KeyCode::Enter)
    } else if bits & button::TH_BUTTON_UP != 0 {
        Some(KeyCode::ArrowUp)
    } else if bits & button::TH_BUTTON_DOWN != 0 {
        Some(KeyCode::ArrowDown)
    } else if bits & button::TH_BUTTON_LEFT != 0 {
        Some(KeyCode::ArrowLeft)
    } else if bits & button::TH_BUTTON_RIGHT != 0 {
        Some(KeyCode::ArrowRight)
    } else {
        None
    }
}

/// `GameWindow::InitD3dRendering` backend selection replacement: each binary
/// compiles exactly one graphics backend selected at build time by the
/// mutually exclusive `vulkan` / `gl` Cargo features.
#[cfg(all(feature = "vulkan", not(feature = "gl")))]
fn backend_order() -> [wgpu::Backends; 1] {
    [wgpu::Backends::VULKAN]
}

#[cfg(all(feature = "gl", not(feature = "vulkan")))]
fn backend_order() -> [wgpu::Backends; 1] {
    [wgpu::Backends::GL]
}

#[cfg(all(feature = "vulkan", feature = "gl"))]
fn backend_order() -> [wgpu::Backends; 0] {
    []
}

fn has_xkbcommon_lib() -> bool {
    if let Ok(out) = std::process::Command::new("ldconfig").arg("-p").output()
        && out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("libxkbcommon.so.0") || text.contains("libxkbcommon.so") {
                return true;
            }
        }
    let mut dirs: Vec<std::path::PathBuf> = vec![
        "/usr/lib".into(),
        "/usr/lib64".into(),
        "/lib".into(),
        "/lib64".into(),
        "/usr/lib/x86_64-linux-gnu".into(),
        "/usr/lib/aarch64-linux-gnu".into(),
    ];
    if let Ok(ld_path) = std::env::var("LD_LIBRARY_PATH") {
        for p in std::env::split_paths(&ld_path) {
            dirs.push(p);
        }
    }
    dirs.iter().any(|dir| {
        dir.join("libxkbcommon.so.0").exists() || dir.join("libxkbcommon.so").exists()
    })
}

fn check_wayland_runtime_deps() -> Result<(), String> {
    // Probe `libxkbcommon.so.0` before starting `winit` so missing XKB fails
    // with a friendly distro install hint instead of an `XKBNotFound` panic.
    if has_xkbcommon_lib() {
        return Ok(());
    }
    let hint = detect_xkb_install_hint();
    let toolbox_note = if std::path::Path::new("/run/.toolboxenv").exists()
        || std::path::Path::new("/run/.containerenv").exists()
    {
        "\nNote: you are running inside a container/toolbox. Exit toolbox and run `~/.local/bin/th07` (or the app menu launcher) directly on your host desktop, or install `libxkbcommon` inside toolbox."
    } else {
        ""
    };
    Err(format!(
        "Missing required Wayland keyboard library `libxkbcommon.so.0` (XKBNotFound).\nInstall it with: {hint}{toolbox_note}"
    ))
}

fn detect_xkb_install_hint() -> &'static str {
    let lower = std::fs::read_to_string("/etc/os-release")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if lower.contains("id=fedora")
        || lower.contains("id_like=fedora")
        || lower.contains("silverblue")
    {
        "sudo dnf install libxkbcommon"
    } else if lower.contains("id=void") || lower.contains("void linux") {
        "sudo xbps-install libxkbcommon"
    } else if lower.contains("id=debian")
        || lower.contains("id=ubuntu")
        || lower.contains("id_like=debian")
        || lower.contains("id_like=ubuntu")
    {
        "sudo apt install libxkbcommon0"
    } else if lower.contains("id=arch") || lower.contains("id_like=arch") {
        "sudo pacman -S libxkbcommon"
    } else if lower.contains("opensuse") || lower.contains("suse") {
        "sudo zypper install libxkbcommon0"
    } else if lower.contains("id=alpine") {
        "sudo apk add libxkbcommon"
    } else {
        "your distribution's `libxkbcommon` package"
    }
}

#[expect(
    deprecated,
    reason = "the window must exist before the event loop starts so wgpu can bind its surface"
)]
fn create_window(
    event_loop: &EventLoop<PlatformEvent>,
    attrs: WindowAttributes,
) -> Result<Window, winit::error::OsError> {
    event_loop.create_window(attrs)
}

struct WaylandHandler {
    _window: Arc<Window>,
    input: Arc<InputState>,
    alt_pressed: bool,
}

impl ApplicationHandler<PlatformEvent> for WaylandHandler {
    fn resumed(&mut self, _event_loop: &ActiveEventLoop) {}

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: PlatformEvent) {
        match event {
            PlatformEvent::SetFullscreen(enabled) => {
                let next = if enabled {
                    Some(Fullscreen::Borderless(None))
                } else {
                    None
                };
                self._window.set_fullscreen(next);
                if !enabled {
                    let _ = self._window.request_inner_size(winit::dpi::PhysicalSize::new(
                        DEFAULT_WINDOW_WIDTH,
                        DEFAULT_WINDOW_HEIGHT,
                    ));
                }
                IS_FULLSCREEN.store(enabled, Ordering::Relaxed);
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.input.closing.store(true, Ordering::Relaxed);
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    let packed = (u64::from(size.width) << 32) | u64::from(size.height);
                    self.input.pending_resize.store(packed, Ordering::Relaxed);
                }
            }
            WindowEvent::ModifiersChanged(mods) => {
                self.alt_pressed = mods.state().alt_key();
            }
            WindowEvent::Focused(false) => {
                self.alt_pressed = false;
                self.input.bits.store(0, Ordering::Relaxed);
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state,
                        repeat,
                        ..
                    },
                ..
            } => {
                if matches!(code, KeyCode::AltLeft | KeyCode::AltRight) {
                    self.alt_pressed = state == ElementState::Pressed;
                }
                if state == ElementState::Pressed
                    && !repeat
                    && (code == KeyCode::F11 || (code == KeyCode::Enter && self.alt_pressed))
                {
                    let enable = self._window.fullscreen().is_none();
                    let next = if enable {
                        Some(Fullscreen::Borderless(None))
                    } else {
                        None
                    };
                    self._window.set_fullscreen(next);
                    if !enable {
                        let _ = self._window.request_inner_size(winit::dpi::PhysicalSize::new(
                            DEFAULT_WINDOW_WIDTH,
                            DEFAULT_WINDOW_HEIGHT,
                        ));
                    }
                    IS_FULLSCREEN.store(enable, Ordering::Relaxed);
                    // Swallow Alt+Enter so it never triggers pause or menu confirm.
                    let bits = &self.input.bits;
                    let current = bits.load(Ordering::Relaxed);
                    bits.store(current & !button::TH_BUTTON_ENTER, Ordering::Relaxed);
                    return;
                }
                if REBIND_CAPTURE.load(Ordering::Relaxed) {
                    if state == ElementState::Pressed && !repeat {
                        if let Ok(mut slot) = captured_key_slot().lock() {
                            *slot = Some(code);
                        }
                        REBIND_CAPTURE.store(false, Ordering::Relaxed);
                        self.input.bits.store(0, Ordering::Relaxed);
                    }
                    return;
                }
                let bit = key_bit(code);
                if bit != 0 {
                    let bits = &self.input.bits;
                    let current = bits.load(Ordering::Relaxed);
                    let next = match state {
                        ElementState::Pressed => current | bit,
                        ElementState::Released => current & !bit,
                    };
                    bits.store(next, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    }
}

struct CachedTexture {
    generation: u64,
    bind_group_repeat: wgpu::BindGroup,
    bind_group_clamp: wgpu::BindGroup,
}

struct RenderFrameState {
    viewport: [f32; 6],
    fog_enabled: bool,
    fog_color: [f32; 3],
    fog_start: f32,
    fog_end: f32,
    z_test: bool,
    z_write: bool,
    clear_color: Option<u32>,
    quads: Vec<DrawQuad>,
}

impl Default for RenderFrameState {
    fn default() -> Self {
        Self {
            viewport: [0.0, 0.0, LOGICAL_WIDTH, LOGICAL_HEIGHT, 0.0, 1.0],
            fog_enabled: false,
            fog_color: [0.0, 0.0, 0.0],
            fog_start: 1000.0,
            fog_end: 5000.0,
            z_test: true,
            z_write: true,
            clear_color: None,
            quads: Vec::with_capacity(256),
        }
    }
}

thread_local! {
    static FRAME_STATE: std::cell::RefCell<RenderFrameState> =
        std::cell::RefCell::new(RenderFrameState::default());
}

struct Batch {
    texture: TextureKey,
    pipeline: PipelineKey,
    is_3d: bool,
    clamp_uv: bool,
    viewport: [f32; 6],
    first_vertex: u32,
    vertex_count: u32,
}

struct VulkanBackend {
    _instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,
    pipelines: HashMap<PipelineKey, wgpu::RenderPipeline>,
    legacy_pipeline: wgpu::RenderPipeline,
    legacy_textured_pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler_repeat: wgpu::Sampler,
    sampler_clamp: wgpu::Sampler,
    textures: HashMap<TextureKey, CachedTexture>,
    vertex_buffer: Option<wgpu::Buffer>,
    vertex_buffer_capacity: usize,
    scratch_vertices: Vec<GpuVertex>,
    scratch_batches: Vec<Batch>,
    input: Arc<InputState>,
    width: u32,
    height: u32,
    frames: AtomicU32,
    bgra: bool,
    surface_supports_copy_src: bool,
    dump_path: Option<std::path::PathBuf>,
    dump_at_frame: u32,
    exit_after_frames: Option<u32>,
    fast_frames: bool,
}

impl VulkanBackend {
    fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("th07-depth"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        tex.create_view(&wgpu::TextureViewDescriptor::default())
    }

    fn build_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
        layout: &wgpu::PipelineLayout,
        key: PipelineKey,
    ) -> wgpu::RenderPipeline {
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 16,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 24,
                    shader_location: 2,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 40,
                    shader_location: 3,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32,
                    offset: 56,
                    shader_location: 4,
                },
            ],
        };
        let blend = if key.additive {
            wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::OVER,
            }
        } else {
            wgpu::BlendState::ALPHA_BLENDING
        };
        let depth_compare = if key.z_test {
            wgpu::CompareFunction::LessEqual
        } else {
            wgpu::CompareFunction::Always
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("th07-quad-pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(vertex_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_textured"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(key.z_write),
                depth_compare: Some(depth_compare),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    fn build_legacy_pipeline(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        layout: &wgpu::PipelineLayout,
        textured: bool,
    ) -> wgpu::RenderPipeline {
        const LEGACY_SHADER: &str = r#"
struct VertexInput {
    @location(0) position: vec4f,
    @location(1) uv: vec2f,
};
struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) color: vec4f,
    @location(1) uv: vec2f,
};
@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.position = input.position;
    out.color = vec4f(input.uv.x, input.uv.y, 1.0, 1.0);
    out.uv = input.uv;
    return out;
}
@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4f {
    return input.color;
}
@group(0) @binding(0) var sprite_texture: texture_2d<f32>;
@group(0) @binding(1) var sprite_sampler: sampler;
@fragment
fn fs_textured(input: VertexOutput) -> @location(0) vec4f {
    return textureSample(sprite_texture, sprite_sampler, input.uv);
}
"#;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("th07-legacy-shader"),
            source: wgpu::ShaderSource::Wgsl(LEGACY_SHADER.into()),
        });
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 16,
                    shader_location: 1,
                },
            ],
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("th07-legacy-pipeline"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(vertex_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: if textured {
                    Some("fs_textured")
                } else {
                    Some("fs_main")
                },
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    }

    fn request_backend(
        event_loop: &EventLoop<PlatformEvent>,
        window: &Arc<Window>,
        backends: wgpu::Backends,
    ) -> Result<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter), String> {
        let mut instance_desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(
            event_loop.owned_display_handle(),
        ));
        instance_desc.backends = backends;
        let instance = wgpu::Instance::new(instance_desc);
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("{backends:?} surface: {e}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("{backends:?} adapter: {e}"))?;
        Ok((instance, surface, adapter))
    }

    fn new(width: u32, height: u32, title: &str) -> Result<Self, String> {
        check_wayland_runtime_deps()?;
        let owned_title = title.to_owned();
        let (tx, rx) = std::sync::mpsc::channel::<Result<Self, String>>();

        thread::Builder::new()
            .name("th07-wayland".to_owned())
            .spawn(move || {
                let setup =
                    (|| -> Result<(Self, EventLoop<PlatformEvent>, Arc<Window>), String> {
                        let mut builder = EventLoop::<PlatformEvent>::with_user_event();
                        builder.with_wayland().with_any_thread(true);
                        let event_loop = builder
                            .build()
                            .map_err(|e| format!("Wayland event loop: {e}"))?;
                        let _ = EVENT_PROXY.set(event_loop.create_proxy());

                        // Automated `verify_gameplay` harness only: keep the
                        // Wayland toplevel hidden and avoid fullscreen mapping so
                        // captures do not cover the desktop. Normal runs keep
                        // the original borderless-fullscreen window.
                        let headless = std::env::var_os("TH07_HEADLESS").is_some();
                        let mut attrs = WindowAttributes::default()
                            .with_title(&owned_title)
                            .with_inner_size(winit::dpi::PhysicalSize::new(width, height))
                            .with_resizable(false)
                            .with_visible(!headless);
                        if headless {
                            IS_FULLSCREEN.store(false, Ordering::Relaxed);
                        } else {
                            attrs =
                                attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
                        }
                        if std::env::var_os("TH07_ALWAYS_ON_TOP").is_some() {
                            attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
                        }
                        let window = Arc::new(
                            create_window(&event_loop, attrs)
                                .map_err(|e| format!("Wayland window: {e}"))?,
                        );

                        let order = backend_order();

                        let mut chosen = None;
                        let mut errors = Vec::new();
                        for backend in order {
                            match Self::request_backend(&event_loop, &window, backend) {
                                Ok(res) => {
                                    chosen = Some(res);
                                    break;
                                }
                                Err(err) => errors.push(err),
                            }
                        }
                        let (instance, surface, adapter) =
                            chosen.ok_or_else(|| errors.join("; "))?;
                        let info = adapter.get_info();
                        let _ = VIDEO_ADAPTER_INFO.set(format!(
                            "{} ({:?}, driver: {})",
                            info.name, info.backend, info.driver
                        ));
                        crate::debug_print!(
                            "GPU adapter: {} ({:?}, driver={})\n",
                            info.name,
                            info.backend,
                            info.driver
                        );

                        let (device, queue) = pollster::block_on(
                            adapter.request_device(&wgpu::DeviceDescriptor {
                                label: Some("th07-gpu"),
                                required_features: wgpu::Features::empty(),
                                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                                    .using_resolution(adapter.limits()),
                                default_queue: wgpu::QueueDescriptor::default(),
                                experimental_features: wgpu::ExperimentalFeatures::default(),
                                memory_hints: wgpu::MemoryHints::default(),
                                trace: wgpu::Trace::Off,
                            }),
                        )
                        .map_err(|e| format!("GPU device: {e}"))?;

                        let caps = surface.get_capabilities(&adapter);
                        let preferred_format = caps
                            .formats
                            .iter()
                            .copied()
                            .find(|f| {
                                matches!(
                                    f,
                                    wgpu::TextureFormat::Bgra8Unorm
                                        | wgpu::TextureFormat::Rgba8Unorm
                                )
                            })
                            .or_else(|| caps.formats.first().copied())
                            .ok_or_else(|| "no surface texture format".to_owned())?;

                        let mut config = surface
                            .get_default_config(&adapter, width, height)
                            .ok_or_else(|| "no surface configuration".to_owned())?;
                        config.format = preferred_format;
                        let surface_supports_copy_src =
                            caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
                        if surface_supports_copy_src {
                            config.usage |= wgpu::TextureUsages::COPY_SRC;
                        }
                        surface.configure(&device, &config);

                        let bind_group_layout =
                            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                                label: Some("th07-sprite-bind-group"),
                                entries: &[
                                    wgpu::BindGroupLayoutEntry {
                                        binding: 0,
                                        visibility: wgpu::ShaderStages::FRAGMENT,
                                        ty: wgpu::BindingType::Texture {
                                            sample_type: wgpu::TextureSampleType::Float {
                                                filterable: true,
                                            },
                                            view_dimension: wgpu::TextureViewDimension::D2,
                                            multisampled: false,
                                        },
                                        count: None,
                                    },
                                    wgpu::BindGroupLayoutEntry {
                                        binding: 1,
                                        visibility: wgpu::ShaderStages::FRAGMENT,
                                        ty: wgpu::BindingType::Sampler(
                                            wgpu::SamplerBindingType::Filtering,
                                        ),
                                        count: None,
                                    },
                                ],
                            });
                        let pipeline_layout =
                            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                                label: Some("th07-pipeline-layout"),
                                bind_group_layouts: &[Some(&bind_group_layout)],
                                immediate_size: 0,
                            });
                        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                            label: Some("th07-shader"),
                            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
                        });

                        let mut pipelines = HashMap::new();
                        for additive in [false, true] {
                            for z_write in [false, true] {
                                for z_test in [false, true] {
                                    let key = PipelineKey {
                                        additive,
                                        z_write,
                                        z_test,
                                    };
                                    pipelines.insert(
                                        key,
                                        Self::build_pipeline(
                                            &device,
                                            &shader,
                                            preferred_format,
                                            &pipeline_layout,
                                            key,
                                        ),
                                    );
                                }
                            }
                        }

                        let legacy_pipeline = Self::build_legacy_pipeline(
                            &device,
                            preferred_format,
                            &pipeline_layout,
                            false,
                        );
                        let legacy_textured_pipeline = Self::build_legacy_pipeline(
                            &device,
                            preferred_format,
                            &pipeline_layout,
                            true,
                        );

                        let sampler_repeat = device.create_sampler(&wgpu::SamplerDescriptor {
                            address_mode_u: wgpu::AddressMode::Repeat,
                            address_mode_v: wgpu::AddressMode::Repeat,
                            address_mode_w: wgpu::AddressMode::ClampToEdge,
                            mag_filter: wgpu::FilterMode::Linear,
                            min_filter: wgpu::FilterMode::Linear,
                            ..Default::default()
                        });
                        let sampler_clamp = device.create_sampler(&wgpu::SamplerDescriptor {
                            address_mode_u: wgpu::AddressMode::ClampToEdge,
                            address_mode_v: wgpu::AddressMode::ClampToEdge,
                            address_mode_w: wgpu::AddressMode::ClampToEdge,
                            mag_filter: wgpu::FilterMode::Linear,
                            min_filter: wgpu::FilterMode::Linear,
                            ..Default::default()
                        });

                        let depth_view = Self::create_depth_view(&device, width, height);

                        let mut backend = Self {
                            _instance: instance,
                            device,
                            queue,
                            surface,
                            surface_config: config,
                            depth_view,
                            pipelines,
                            legacy_pipeline,
                            legacy_textured_pipeline,
                            bind_group_layout,
                            sampler_repeat,
                            sampler_clamp,
                            textures: HashMap::new(),
                            vertex_buffer: None,
                            vertex_buffer_capacity: 0,
                            scratch_vertices: Vec::with_capacity(4096),
                            scratch_batches: Vec::with_capacity(64),
                            input: Arc::new(InputState::new()),
                            width,
                            height,
                            frames: AtomicU32::new(0),
                            bgra: matches!(
                                preferred_format,
                                wgpu::TextureFormat::Bgra8Unorm
                                    | wgpu::TextureFormat::Bgra8UnormSrgb
                            ),
                            surface_supports_copy_src,
                            dump_path: std::env::var_os("TH07_DUMP_FRAME")
                                .map(std::path::PathBuf::from),
                            dump_at_frame: std::env::var("TH07_DUMP_AT_FRAME")
                                .ok()
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(120),
                            exit_after_frames: std::env::var("TH07_EXIT_AFTER_FRAMES")
                                .ok()
                                .and_then(|s| s.parse().ok()),
                            fast_frames: std::env::var_os("TH07_FAST_FRAMES").is_some(),
                        };
                        backend.upload_texture(
                            TextureKey::SolidWhite,
                            1,
                            1,
                            1,
                            &[255, 255, 255, 255],
                        );

                        Ok((backend, event_loop, window))
                    })();

                match setup {
                    Ok((backend, event_loop, window)) => {
                        let input = backend.input.clone();
                        let _ = tx.send(Ok(backend));
                        let mut handler = WaylandHandler {
                            _window: window,
                            input,
                            alt_pressed: false,
                        };
                        let _ = event_loop.run_app(&mut handler);
                    }
                    Err(error) => {
                        let _ = tx.send(Err(error));
                    }
                }
            })
            .map_err(|e| format!("Wayland event thread: {e}"))?;

        rx.recv()
            .map_err(|e| format!("Wayland setup channel: {e}"))?
    }

    fn resize_if_needed(&mut self) {
        let packed = self.input.pending_resize.swap(0, Ordering::Relaxed);
        if packed == 0 {
            return;
        }
        let w = (packed >> 32) as u32;
        let h = (packed & 0xffff_ffff) as u32;
        if w > 0 && h > 0 && (w != self.width || h != self.height) {
            self.width = w;
            self.height = h;
            self.surface_config.width = w;
            self.surface_config.height = h;
            self.surface.configure(&self.device, &self.surface_config);
            self.depth_view = Self::create_depth_view(&self.device, w, h);
        }
    }

    fn upload_texture(
        &mut self,
        key: TextureKey,
        generation: u64,
        tex_width: u32,
        tex_height: u32,
        rgba: &[u8],
    ) {
        if tex_width == 0
            || tex_height == 0
            || rgba.len() < (tex_width as usize * tex_height as usize * 4)
        {
            return;
        }
        if let Some(existing) = self.textures.get(&key)
            && existing.generation == generation {
                return;
            }
        let row_bytes = tex_width as usize * 4;
        let bytes_per_row = (row_bytes as u32).div_ceil(256) * 256;
        let mut padded = vec![0u8; bytes_per_row as usize * tex_height as usize];
        for row in 0..tex_height as usize {
            let src = row * row_bytes;
            let dst = row * bytes_per_row as usize;
            padded[dst..dst + row_bytes].copy_from_slice(&rgba[src..src + row_bytes]);
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("th07-texture"),
            size: wgpu::Extent3d {
                width: tex_width,
                height: tex_height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(tex_height),
            },
            wgpu::Extent3d {
                width: tex_width,
                height: tex_height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let make_bind_group = |sampler: &wgpu::Sampler| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        };
        let bind_group_repeat = make_bind_group(&self.sampler_repeat);
        let bind_group_clamp = make_bind_group(&self.sampler_clamp);
        self.textures.insert(
            key,
            CachedTexture {
                generation,
                bind_group_repeat,
                bind_group_clamp,
            },
        );
    }

    fn dump_frame(&self, texture: &wgpu::Texture) {
        let Some(path) = &self.dump_path else { return };
        let bytes_per_row = (self.width * 4).div_ceil(256) * 256;
        let size = bytes_per_row * self.height;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("th07-frame-dump"),
            size: size as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(std::iter::once(encoder.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        if rx.recv().ok().and_then(Result::ok).is_none() {
            return;
        }
        {
            let mapped = match buffer.slice(..).get_mapped_range() {
                Ok(mapped) => mapped,
                Err(_) => return,
            };
            let row_bytes = self.width as usize * 4;
            let mut tight = Vec::with_capacity(row_bytes * self.height as usize);
            for row in 0..self.height as usize {
                let start = row * bytes_per_row as usize;
                tight.extend_from_slice(&mapped[start..start + row_bytes]);
            }
            if self.bgra {
                for pixel in tight.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
            }
            if path.extension().and_then(|e| e.to_str()) == Some("png") {
                if let Ok(file) = std::fs::File::create(path) {
                    let mut encoder =
                        png::Encoder::new(std::io::BufWriter::new(file), self.width, self.height);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    if let Ok(mut writer) = encoder.write_header() {
                        let _ = writer.write_image_data(&tight);
                    }
                }
            } else {
                let _ = std::fs::write(path, &tight);
            }
        }
        buffer.unmap();
    }

    fn encode_batches(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        clear: wgpu::Color,
        vertex_buffer: Option<&wgpu::Buffer>,
        batches: &[Batch],
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("th07-main-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        if let Some(vbuf) = vertex_buffer {
            pass.set_vertex_buffer(0, vbuf.slice(..));
            // Preserve the original 4:3 aspect ratio with black pillarbox/letterbox
            // bars whenever the window or fullscreen monitor is wider/taller.
            let scale =
                (self.width as f32 / LOGICAL_WIDTH).min(self.height as f32 / LOGICAL_HEIGHT);
            let canvas_w = (LOGICAL_WIDTH * scale).round().max(1.0);
            let canvas_h = (LOGICAL_HEIGHT * scale).round().max(1.0);
            let ox = ((self.width as f32 - canvas_w) * 0.5).floor().max(0.0);
            let oy = ((self.height as f32 - canvas_h) * 0.5).floor().max(0.0);
            let mut current_pipeline: Option<PipelineKey> = None;

            for batch in batches {
                if current_pipeline != Some(batch.pipeline)
                    && let Some(pipeline) = self.pipelines.get(&batch.pipeline) {
                        pass.set_pipeline(pipeline);
                        current_pipeline = Some(batch.pipeline);
                    }
                if let Some(tex) = self.textures.get(&batch.texture) {
                    let bg = if batch.clamp_uv {
                        &tex.bind_group_clamp
                    } else {
                        &tex.bind_group_repeat
                    };
                    pass.set_bind_group(0, bg, &[]);
                }
                let [vx, vy, vw, vh, min_z, max_z] = batch.viewport;
                let sc_x = ((ox + vx * scale).round() as i64).clamp(0, self.width as i64) as u32;
                let sc_y = ((oy + vy * scale).round() as i64).clamp(0, self.height as i64) as u32;
                let sc_w = ((vw * scale).round() as i64)
                    .clamp(1, (self.width as i64 - sc_x as i64).max(1))
                    as u32;
                let sc_h = ((vh * scale).round() as i64)
                    .clamp(1, (self.height as i64 - sc_y as i64).max(1))
                    as u32;
                pass.set_scissor_rect(sc_x, sc_y, sc_w, sc_h);

                if batch.is_3d {
                    pass.set_viewport(
                        ox + vx * scale,
                        oy + vy * scale,
                        (vw * scale).max(1.0),
                        (vh * scale).max(1.0),
                        min_z.clamp(0.0, 1.0),
                        max_z.clamp(0.0, 1.0),
                    );
                } else {
                    pass.set_viewport(ox, oy, canvas_w, canvas_h, 0.0, 1.0);
                }
                pass.draw(
                    batch.first_vertex..batch.first_vertex + batch.vertex_count,
                    0..1,
                );
            }
        }
    }

    fn finish_exit_after_frames(&self, frame_no: u32) {
        if let Some(limit) = self.exit_after_frames
            && frame_no + 1 >= limit
        {
            self.input.closing.store(true, Ordering::Relaxed);
        }
    }

    fn render_batched(&mut self, clear_color: Option<u32>, quads: &[DrawQuad]) {
        let frame_no = self.frames.fetch_add(1, Ordering::Relaxed);
        let fast_frames = self.fast_frames;
        let should_dump = self.dump_path.is_some() && frame_no == self.dump_at_frame;

        if fast_frames && !should_dump {
            // Fast-forward verification mode: game logic still advances one
            // 60 Hz tick per loop iteration, but no swapchain acquire/present
            // happens except on the exact capture frame.
            self.finish_exit_after_frames(frame_no);
            return;
        }

        self.resize_if_needed();
        let frame = if fast_frames {
            None
        } else {
            Some(match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(frame) => frame,
                wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                    // Drop the acquired image before reconfiguring the surface;
                    // reconfiguring while `frame` is alive invalidates it and
                    // panics in `Surface::release_texture` on present/drop.
                    drop(frame);
                    self.surface.configure(&self.device, &self.surface_config);
                    return;
                }
                wgpu::CurrentSurfaceTexture::Outdated
                | wgpu::CurrentSurfaceTexture::Lost => {
                    self.surface.configure(&self.device, &self.surface_config);
                    return;
                }
                _ => return,
            })
        };

        let pillarboxed =
            (self.width as f32 * LOGICAL_HEIGHT - self.height as f32 * LOGICAL_WIDTH).abs() > 1.0;
        let clear = if pillarboxed {
            wgpu::Color::BLACK
        } else if let Some(color) = clear_color {
            let [r, g, b, a] = decode_argb(color);
            wgpu::Color {
                r: f64::from(r),
                g: f64::from(g),
                b: f64::from(b),
                a: f64::from(a),
            }
        } else {
            wgpu::Color::BLACK
        };

        // Reuse scratch buffers across frames so bullet-heavy spell cards
        // perform zero per-frame heap or GPU buffer allocations.
        let mut all_vertices = std::mem::take(&mut self.scratch_vertices);
        let mut batches = std::mem::take(&mut self.scratch_batches);
        all_vertices.clear();
        batches.clear();

        // When pillarboxed/letterboxed and a stage clears with a non-black fog
        // color, fill only the 4:3 canvas so the sidebars stay pure black.
        if pillarboxed
            && let Some(color) = clear_color
                && (color & 0x00ff_ffff) != 0 {
                    let rgba = decode_argb(color);
                    let mk = |x: f32, y: f32| GpuVertex {
                        clip_pos: [x, y, 1.0, 1.0],
                        uv: [0.5, 0.5],
                        color: rgba,
                        fog_color_op: [0.0, 0.0, 0.0, 0.0],
                        fog_factor: 1.0,
                        _pad: 0.0,
                    };
                    all_vertices.extend_from_slice(&[
                        mk(-1.0, 1.0),
                        mk(1.0, 1.0),
                        mk(-1.0, -1.0),
                        mk(-1.0, -1.0),
                        mk(1.0, 1.0),
                        mk(1.0, -1.0),
                    ]);
                    batches.push(Batch {
                        texture: TextureKey::SolidWhite,
                        pipeline: PipelineKey {
                            additive: false,
                            z_write: false,
                            z_test: false,
                        },
                        is_3d: false,
                        clamp_uv: true,
                        viewport: [0.0, 0.0, LOGICAL_WIDTH, LOGICAL_HEIGHT, 0.0, 1.0],
                        first_vertex: 0,
                        vertex_count: 6,
                    });
                }

        for quad in quads {
            let tex_key = if self.textures.contains_key(&quad.texture) {
                quad.texture
            } else {
                TextureKey::SolidWhite
            };
            let first = all_vertices.len() as u32;
            let v = &quad.vertices;
            all_vertices.extend_from_slice(&[v[0], v[1], v[2], v[2], v[1], v[3]]);
            let clamp_uv = !quad.is_3d
                && quad.vertices.iter().all(|vert| {
                    vert.uv[0] >= -0.001
                        && vert.uv[0] <= 1.001
                        && vert.uv[1] >= -0.001
                        && vert.uv[1] <= 1.001
                });

            let can_merge = batches.last().is_some_and(|b| {
                b.texture == tex_key
                    && b.pipeline == quad.pipeline
                    && b.is_3d == quad.is_3d
                    && b.clamp_uv == clamp_uv
                    && b.viewport == quad.viewport
            });
            if can_merge {
                if let Some(last) = batches.last_mut() {
                    last.vertex_count += 6;
                }
            } else {
                batches.push(Batch {
                    texture: tex_key,
                    pipeline: quad.pipeline,
                    is_3d: quad.is_3d,
                    clamp_uv,
                    viewport: quad.viewport,
                    first_vertex: first,
                    vertex_count: 6,
                });
            }
        }

        if !all_vertices.is_empty() {
            let bytes = vertices_as_bytes(&all_vertices);
            if bytes.len() > self.vertex_buffer_capacity {
                let next_cap = bytes.len().max(256 * 1024).next_power_of_two();
                self.vertex_buffer = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("th07-frame-vertices"),
                    size: next_cap as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                self.vertex_buffer_capacity = next_cap;
            }
            if let Some(buf) = self.vertex_buffer.as_ref() {
                self.queue.write_buffer(buf, 0, &bytes);
            }
        }
        let vertex_buffer = if all_vertices.is_empty() {
            None
        } else {
            self.vertex_buffer.as_ref()
        };

        let (view, offscreen) = if let Some(frame) = &frame {
            (
                frame
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default()),
                None,
            )
        } else {
            let offscreen = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("th07-dump-offscreen"),
                size: wgpu::Extent3d {
                    width: self.width.max(1),
                    height: self.height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                texture_binding_view_dimension: None,
                format: self.surface_config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = offscreen.create_view(&wgpu::TextureViewDescriptor::default());
            (view, Some(offscreen))
        };
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.encode_batches(&mut encoder, &view, clear, vertex_buffer, &batches);
        self.queue.submit(std::iter::once(encoder.finish()));

        if let Some(frame) = frame {
            if should_dump {
                if self.surface_supports_copy_src {
                    self.dump_frame(&frame.texture);
                } else {
                    let fallback = self.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("th07-dump-offscreen"),
                        size: wgpu::Extent3d {
                            width: self.width.max(1),
                            height: self.height.max(1),
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        texture_binding_view_dimension: None,
                        format: self.surface_config.format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    });
                    let fallback_view =
                        fallback.create_view(&wgpu::TextureViewDescriptor::default());
                    let mut off_encoder = self
                        .device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                    self.encode_batches(
                        &mut off_encoder,
                        &fallback_view,
                        clear,
                        vertex_buffer,
                        &batches,
                    );
                    self.queue.submit(std::iter::once(off_encoder.finish()));
                    self.dump_frame(&fallback);
                }
            }
            self.scratch_vertices = all_vertices;
            self.scratch_batches = batches;
            self.queue.present(frame);
        } else {
            self.scratch_vertices = all_vertices;
            self.scratch_batches = batches;
            if let Some(offscreen) = &offscreen {
                self.dump_frame(offscreen);
            }
        }
        self.finish_exit_after_frames(frame_no);
    }

    fn draw_legacy_textured(
        &self,
        vertices: &[u8],
        count: u32,
        rgba: &[u8],
        tex_width: u32,
        tex_height: u32,
        dump: bool,
    ) {
        if tex_width == 0 || tex_height == 0 || rgba.len() < (tex_width * tex_height * 4) as usize {
            return;
        }
        let bytes_per_row = (tex_width * 4).div_ceil(256) * 256;
        let mut padded = vec![0u8; bytes_per_row as usize * tex_height as usize];
        for row in 0..tex_height as usize {
            let src = row * tex_width as usize * 4;
            let dst = row * bytes_per_row as usize;
            padded[dst..dst + tex_width as usize * 4]
                .copy_from_slice(&rgba[src..src + tex_width as usize * 4]);
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("th07-legacy-texture"),
            size: wgpu::Extent3d {
                width: tex_width,
                height: tex_height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &padded,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(tex_height),
            },
            wgpu::Extent3d {
                width: tex_width,
                height: tex_height,
                depth_or_array_layers: 1,
            },
        );
        let texture_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler_clamp),
                },
            ],
        });
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("th07-legacy-vertices"),
                contents: vertices,
                usage: wgpu::BufferUsages::VERTEX,
            });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.legacy_textured_pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            pass.draw(0..count, 0..1);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        if dump {
            self.dump_frame(&frame.texture);
        }
        self.queue.present(frame);
    }

    fn draw_legacy(&self, color: u32, vertices: Option<(&[u8], u32)>, dump: bool) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let [r, g, b, a] = decode_argb(color);
        let clear = wgpu::Color {
            r: f64::from(r),
            g: f64::from(g),
            b: f64::from(b),
            a: f64::from(a),
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some((bytes, count)) = vertices {
                let buffer = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("th07-legacy-vertices"),
                        contents: bytes,
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                pass.set_pipeline(&self.legacy_pipeline);
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..count, 0..1);
            }
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        if dump {
            self.dump_frame(&frame.texture);
        }
        self.queue.present(frame);
    }
}

static BACKEND: OnceLock<Mutex<Option<VulkanBackend>>> = OnceLock::new();
static VIDEO_ADAPTER_INFO: OnceLock<String> = OnceLock::new();

/// Human-readable graphics backend selected at compile time.
#[cfg(all(feature = "vulkan", not(feature = "gl")))]
pub const VIDEO_BACKEND_NAME: &str = "Vulkan (wgpu)";

/// Human-readable graphics backend selected at compile time.
#[cfg(all(feature = "gl", not(feature = "vulkan")))]
pub const VIDEO_BACKEND_NAME: &str = "OpenGL/EGL (wgpu)";

/// Human-readable graphics backend selected at compile time.
#[cfg(not(any(feature = "vulkan", feature = "gl")))]
pub const VIDEO_BACKEND_NAME: &str = "none";

/// Adapter details reported by wgpu after [`init`] succeeds.
#[must_use]
pub fn video_adapter_info() -> Option<&'static str> {
    VIDEO_ADAPTER_INFO.get().map(String::as_str)
}

fn backend() -> Option<MutexGuard<'static, Option<VulkanBackend>>> {
    BACKEND.get_or_init(|| Mutex::new(None)).lock().ok()
}

/// Creates the Wayland window and GPU device. Idempotent.
pub fn init(width: u32, height: u32, title: &str) -> Result<(), String> {
    let mut guard = backend().ok_or_else(|| "platform mutex poisoned".to_owned())?;
    if guard.is_some() {
        return Ok(());
    }
    let created = VulkanBackend::new(width, height, title)?;
    *guard = Some(created);
    Ok(())
}

#[must_use]
pub fn is_initialized() -> bool {
    backend().map(|guard| guard.is_some()).unwrap_or(false)
}

#[must_use]
pub fn raw_input_bits() -> u16 {
    let Some(guard) = backend() else { return 0 };
    let Some(backend) = guard.as_ref() else {
        return 0;
    };
    let frame = backend.frames.load(Ordering::Relaxed);
    let mut scripted = script_key_bits(frame);
    if scripted != 0
        && REBIND_CAPTURE.load(Ordering::Relaxed)
        && let Some(code) = scripted_capture_code(scripted)
        && let Ok(mut slot) = captured_key_slot().lock()
        && slot.is_none()
    {
        *slot = Some(code);
        REBIND_CAPTURE.store(false, Ordering::Relaxed);
        scripted = 0;
    }
    backend.input.bits() | debug_key_bits() | scripted
}

#[must_use]
pub fn is_closing() -> bool {
    backend()
        .and_then(|guard| guard.as_ref().map(|b| b.input.is_closing()))
        .unwrap_or(false)
}

#[must_use]
pub fn has_texture_gen(key: TextureKey, generation: u64) -> bool {
    let Some(guard) = backend() else {
        return false;
    };
    let Some(backend) = guard.as_ref() else {
        return false;
    };
    backend
        .textures
        .get(&key)
        .is_some_and(|tex| tex.generation == generation)
}

pub fn sync_texture(key: TextureKey, generation: u64, width: u32, height: u32, rgba: &[u8]) {
    let Some(mut guard) = backend() else { return };
    if let Some(backend) = guard.as_mut() {
        backend.upload_texture(key, generation, width, height, rgba);
    }
}

pub fn unload_texture(key: TextureKey) {
    let Some(mut guard) = backend() else { return };
    if let Some(backend) = guard.as_mut() {
        backend.textures.remove(&key);
    }
}

pub fn begin_frame() {
    FRAME_STATE.with(|cell| {
        cell.borrow_mut().quads.clear();
    });
}

pub fn end_frame() {
    let (clear_color, quads) = FRAME_STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        (state.clear_color.take(), std::mem::take(&mut state.quads))
    });
    let Some(mut guard) = backend() else { return };
    if let Some(backend) = guard.as_mut() {
        backend.render_batched(clear_color, &quads);
    }
}

pub fn clear(flags: u32, color: u32) {
    if flags & D3DCLEAR_TARGET != 0 {
        let color = std::env::var("TH07_DEBUG_CLEAR")
            .ok()
            .and_then(|value| u32::from_str_radix(value.trim_start_matches("0x"), 16).ok())
            .unwrap_or(color);
        FRAME_STATE.with(|cell| cell.borrow_mut().clear_color = Some(color));
    }
}

pub fn set_viewport(x: u32, y: u32, width: u32, height: u32, min_z: f32, max_z: f32) {
    FRAME_STATE.with(|cell| {
        cell.borrow_mut().viewport = [
            x as f32,
            y as f32,
            width.max(1) as f32,
            height.max(1) as f32,
            min_z,
            max_z,
        ];
    });
}

pub fn set_fog(enabled: Option<bool>, color: Option<u32>, start: Option<f32>, end: Option<f32>) {
    FRAME_STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        if let Some(on) = enabled {
            state.fog_enabled = on;
        }
        if let Some(c) = color {
            let [r, g, b, _] = decode_argb(c);
            state.fog_color = [r, g, b];
        }
        if let Some(s) = start {
            state.fog_start = s;
        }
        if let Some(e) = end {
            state.fog_end = e;
        }
    });
}

pub fn set_z_test(enabled: bool) {
    FRAME_STATE.with(|cell| cell.borrow_mut().z_test = enabled);
}

pub fn set_z_write(enabled: bool) {
    FRAME_STATE.with(|cell| cell.borrow_mut().z_write = enabled);
}

#[must_use]
pub fn current_viewport() -> [f32; 6] {
    FRAME_STATE.with(|cell| cell.borrow().viewport)
}

#[must_use]
pub fn current_z_test() -> bool {
    FRAME_STATE.with(|cell| cell.borrow().z_test)
}

#[must_use]
pub fn current_fog() -> (bool, [f32; 3], f32, f32) {
    FRAME_STATE.with(|cell| {
        let s = cell.borrow();
        (s.fog_enabled, s.fog_color, s.fog_start, s.fog_end)
    })
}

pub fn queue_quad(quad: DrawQuad) {
    FRAME_STATE.with(|cell| cell.borrow_mut().quads.push(quad));
}

pub fn queue_colored_rect_xyzrwh(verts: &[(f32, f32, f32, u32); 4], additive: bool) {
    let viewport = current_viewport();
    let z_test = current_z_test();
    let mut gpu_verts = [GpuVertex::default(); 4];
    for (dst, &(x, y, z, color)) in gpu_verts.iter_mut().zip(verts.iter()) {
        *dst = GpuVertex {
            clip_pos: [x / 320.0 - 1.0, 1.0 - y / 240.0, z.clamp(0.0, 1.0), 1.0],
            uv: [0.5, 0.5],
            color: decode_argb(color),
            fog_color_op: [0.0, 0.0, 0.0, 0.0],
            fog_factor: 1.0,
            _pad: 0.0,
        };
    }
    queue_quad(DrawQuad {
        vertices: gpu_verts,
        texture: TextureKey::SolidWhite,
        pipeline: PipelineKey {
            additive,
            z_write: false,
            z_test,
        },
        is_3d: false,
        viewport,
    });
}

/// `IDirect3DDevice8::Present` bridge; presentation happens in [`end_frame`].
pub fn present() {}

/// Legacy textured draw helper kept for `render_demo` and `preview_anm`.
pub fn draw_textured_vertices(vertices: &[u8], count: u32, rgba: &[u8], width: u32, height: u32) {
    let Some(guard) = backend() else { return };
    if let Some(backend) = guard.as_ref() {
        backend.draw_legacy_textured(vertices, count, rgba, width, height, false);
    }
}

/// Debug variant of [`draw_textured_vertices`] that dumps the frame.
pub fn draw_textured_vertices_dump(
    vertices: &[u8],
    count: u32,
    rgba: &[u8],
    width: u32,
    height: u32,
) {
    let Some(guard) = backend() else { return };
    if let Some(backend) = guard.as_ref() {
        backend.draw_legacy_textured(vertices, count, rgba, width, height, true);
    }
}

/// Debug variant that dumps the rendered frame when `TH07_DUMP_FRAME` is set.
pub fn draw_vertices_dump(vertices: &[u8], count: u32) {
    let Some(guard) = backend() else { return };
    if let Some(backend) = guard.as_ref() {
        backend.draw_legacy(0, Some((vertices, count)), true);
    }
}

/// Pure-Rust Wayland CSD font selector for Japanese window titles.
///
/// Compositors without server-side decorations (such as GNOME / Mutter on
/// Fedora Silverblue) draw window title bars via `winit`'s pure-Rust
/// `sctk-adwaita` (`ab_glyph`), which queries `fc-match` for a single font
/// without glyph fallback. When the default UI font (e.g. Adwaita Sans or
/// Cantarell) lacks kanji glyphs, we verify a system CJK+Latin font using
/// pure-Rust `ab_glyph` (including variable-font bold `wght = 700.0` and every
/// non-control character in the title) and point `FONTCONFIG_FILE` at a tiny
/// temporary font directory containing only that font so `sctk-adwaita`
/// renders both kanji and Latin characters cleanly.
fn font_supports_title(path: &std::path::Path, title: &str) -> bool {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont, VariableFont};

    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };

    let check_weight = |bold: bool| -> bool {
        let Ok(mut font) = FontRef::try_from_slice(&bytes) else {
            return false;
        };
        if bold {
            font.set_variation(b"wght", 700.0);
        }
        if font.pt_to_px_scale(11.0).is_none() {
            return false;
        }
        let scaled = font.as_scaled(PxScale::from(16.0));
        for c in title.chars() {
            if c.is_control() {
                continue;
            }
            if font.glyph_id(c).0 == 0 {
                return false;
            }
            if !c.is_whitespace() && scaled.outline_glyph(scaled.scaled_glyph(c)).is_none() {
                return false;
            }
        }
        true
    };

    check_weight(false) && check_weight(true)
}

fn cjk_font_sort_key(path: &std::path::Path) -> (u8, String) {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    let tier = if lower.contains("sans") && !lower.contains("mono") {
        0
    } else if lower.contains("gothic") || lower.contains("wqy") || lower.contains("droidsansfallback")
    {
        1
    } else if !lower.contains("serif") && !lower.contains("mono") {
        2
    } else if lower.contains("serif") {
        3
    } else {
        4
    };
    (tier, lower)
}

fn collect_cjk_font_candidates_in_dir(
    dir: &std::path::Path,
    out: &mut Vec<std::path::PathBuf>,
    depth: usize,
) {
    const INDICATORS: &[&str] = &[
        "cjk",
        "droidsansfallback",
        "wqy",
        "japan",
        "ipa",
        "gothic",
        "han",
        "mplus",
        "vlgothic",
    ];
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_cjk_font_candidates_in_dir(&path, out, depth + 1);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "ttc" | "otf") {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if INDICATORS.iter().any(|ind| lower.contains(ind)) {
            out.push(path);
        }
    }
}

fn find_cjk_latin_font(title: &str) -> Option<std::path::PathBuf> {
    const FAST_CANDIDATES: &[&str] = &[
        "/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        "/usr/share/fonts/droid/DroidSansFallbackFull.ttf",
        "/usr/share/fonts/wqy-microhei-fonts/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
        "/usr/share/fonts/google-noto-serif-cjk-vf-fonts/NotoSerifCJK-VF.ttc",
    ];

    // Tier 1: Fast-path well-known system CJK+Latin font paths.
    for &candidate in FAST_CANDIDATES {
        let p = std::path::Path::new(candidate);
        if p.is_file() && font_supports_title(p, title) {
            return Some(p.to_path_buf());
        }
    }

    // Tier 2: Dynamic fontconfig query for Japanese fonts.
    if let Ok(output) = std::process::Command::new("fc-list")
        .args([":lang=ja", "-f", "%{file}\n"])
        .output()
        && output.status.success() {
            let mut paths: Vec<std::path::PathBuf> = String::from_utf8_lossy(&output.stdout)
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_file())
                .collect();
            paths.sort_by_key(|p| cjk_font_sort_key(p));
            paths.dedup();
            for p in paths {
                if font_supports_title(&p, title) {
                    return Some(p);
                }
            }
        }

    // Tier 3: Pure-Rust directory walk fallback.
    let mut roots = vec![
        std::path::PathBuf::from("/usr/share/fonts"),
        std::path::PathBuf::from("/usr/local/share/fonts"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(std::path::PathBuf::from(home).join(".local/share/fonts"));
    }
    let mut walked = Vec::new();
    for root in &roots {
        collect_cjk_font_candidates_in_dir(root, &mut walked, 0);
    }
    walked.sort_by_key(|p| cjk_font_sort_key(p));
    walked.dedup();
    walked.into_iter().find(|p| font_supports_title(p, title))
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

fn write_csd_fontconfig(
    base: &std::path::Path,
    font_path: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let font_dir = base.join("fonts");
    let cache_dir = base.join("cache");
    std::fs::create_dir_all(&font_dir).ok()?;
    std::fs::create_dir_all(&cache_dir).ok()?;

    let ext = font_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("ttf");
    let link_path = font_dir.join(format!("title.{ext}"));
    let _ = std::fs::remove_file(&link_path);
    #[cfg(unix)]
    if std::os::unix::fs::symlink(font_path, &link_path).is_err() {
        std::fs::copy(font_path, &link_path).ok()?;
    }
    #[cfg(not(unix))]
    {
        std::fs::copy(font_path, &link_path).ok()?;
    }

    let conf_path = base.join("fonts.conf");
    let conf = format!(
        "<?xml version=\"1.0\"?>\n<fontconfig><dir>{}</dir><cachedir>{}</cachedir></fontconfig>\n",
        xml_escape(&font_dir.to_string_lossy()),
        xml_escape(&cache_dir.to_string_lossy()),
    );
    std::fs::write(&conf_path, conf).ok()?;
    Some(conf_path)
}

/// Rust 2024 made `std::env::set_var` unsafe (the crate forbids `unsafe`).
/// To give `sctk-adwaita`'s `fc-match` subprocess a CJK-capable font without
/// mutating the process environment, re-exec the binary once with
/// `FONTCONFIG_FILE` set on the child `Command` before any Wayland threads
/// are started. Returns the child exit status when a re-exec happened.
pub fn reexec_with_csd_fontconfig(title: &str) -> Option<std::process::ExitStatus> {
    if std::env::var_os("FONTCONFIG_FILE").is_some()
        || std::env::var_os("TH07_CSD_FONT_REEXEC").is_some()
        || title.is_ascii()
    {
        return None;
    }
    let font_path = find_cjk_latin_font(title)?;
    let base = std::env::temp_dir().join(format!("th07-csd-font-{}", std::process::id()));
    let conf_path = write_csd_fontconfig(&base, &font_path)?;
    let exe = std::env::current_exe().ok()?;
    std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env("FONTCONFIG_FILE", &conf_path)
        .env("TH07_CSD_FONT_REEXEC", "1")
        .status()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    static KEY_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn default_keys_use_wasd_jkli_enter_and_escape() {
        let _guard = KEY_TEST_LOCK.lock().expect("key test lock");
        assert_eq!(key_bit(KeyCode::KeyW), button::TH_BUTTON_UP);
        assert_eq!(key_bit(KeyCode::KeyS), button::TH_BUTTON_DOWN);
        assert_eq!(key_bit(KeyCode::KeyA), button::TH_BUTTON_LEFT);
        assert_eq!(key_bit(KeyCode::KeyD), button::TH_BUTTON_RIGHT);
        assert_eq!(key_bit(KeyCode::KeyJ), button::TH_BUTTON_SHOOT);
        assert_eq!(key_bit(KeyCode::KeyK), button::TH_BUTTON_BOMB);
        assert_eq!(key_bit(KeyCode::KeyL), button::TH_BUTTON_FOCUS);
        assert_eq!(key_bit(KeyCode::KeyI), button::TH_BUTTON_SKIP);
        assert_eq!(key_bit(KeyCode::Enter), button::TH_BUTTON_ENTER);
        assert_eq!(key_bit(KeyCode::Escape), button::TH_BUTTON_MENU);
        assert_eq!(parse_key_name("i"), button::TH_BUTTON_SKIP);
        assert_eq!(parse_key_name("enter"), button::TH_BUTTON_ENTER);
        assert_eq!(parse_key_name("esc"), button::TH_BUTTON_MENU);
    }

    #[test]
    fn key_rebinding_swaps_conflicts_and_restores_defaults() {
        let _guard = KEY_TEST_LOCK.lock().expect("key test lock");
        reset_default_keys();
        assert_eq!(primary_key_label(0), "J");
        assert_eq!(primary_key_label(4), "W");
        set_primary_key(0, KeyCode::KeyW);
        assert_eq!(primary_key_label(0), "W");
        assert_eq!(primary_key_label(4), "J");
        set_primary_key(99, KeyCode::KeyQ);
        assert_eq!(primary_key_label(0), "W");
        assert_eq!(primary_key_label(4), "J");
        reset_default_keys();
        assert_eq!(primary_key_label(0), "J");
        assert_eq!(primary_key_label(4), "W");
    }

    #[test]
    fn key_labels_and_d3d_argb_decode_match_platform_contract() {
        assert_eq!(key_code_label(KeyCode::Escape), "ESC");
        assert_eq!(key_code_label(KeyCode::ArrowUp), "UP");
        assert_eq!(key_code_label(KeyCode::KeyA), "A");
        assert_eq!(key_code_label(KeyCode::Digit7), "7");
        let rgba = decode_argb(0xff11_2233);
        assert!((rgba[0] - 0x11 as f32 / 255.0).abs() < 1e-6);
        assert!((rgba[1] - 0x22 as f32 / 255.0).abs() < 1e-6);
        assert!((rgba[2] - 0x33 as f32 / 255.0).abs() < 1e-6);
        assert_eq!(rgba[3], 1.0);
    }

    #[test]
    fn render_state_defaults_and_vertex_buffer_layout_match_game_window() {
        let state = RenderFrameState::default();
        assert_eq!(state.viewport, [0.0, 0.0, 640.0, 480.0, 0.0, 1.0]);
        assert!(state.z_test && state.z_write && !state.fog_enabled);
        assert_eq!(state.fog_start, 1000.0);
        assert_eq!(state.fog_end, 5000.0);
        assert!(state.clear_color.is_none());

        assert_eq!(std::mem::size_of::<GpuVertex>(), 64);
        let vertex = GpuVertex {
            clip_pos: [0.25, -0.5, 0.75, 1.0],
            uv: [0.125, 0.875],
            color: [1.0, 0.5, 0.25, 0.75],
            fog_color_op: [0.1, 0.2, 0.3, 1.0],
            fog_factor: 0.5,
            _pad: 0.0,
        };
        let bytes = vertices_as_bytes(&[vertex]);
        assert_eq!(bytes.len(), 64);
        let first = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        assert_eq!(first, 0.25);
        let uv_x = f32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        assert_eq!(uv_x, 0.125);
        let last = f32::from_le_bytes([bytes[56], bytes[57], bytes[58], bytes[59]]);
        assert_eq!(last, 0.5);
    }

    #[cfg(all(feature = "vulkan", not(feature = "gl")))]
    #[test]
    fn backend_order_is_vulkan_only() {
        assert_eq!(backend_order(), [wgpu::Backends::VULKAN]);
    }

    #[cfg(all(feature = "gl", not(feature = "vulkan")))]
    #[test]
    fn backend_order_is_gl_only() {
        assert_eq!(backend_order(), [wgpu::Backends::GL]);
    }

    #[test]
    fn starts_fullscreen_with_1024x768_default_windowed_size() {
        assert!(IS_FULLSCREEN.load(Ordering::Relaxed));
        assert_eq!(DEFAULT_WINDOW_WIDTH, 1024);
        assert_eq!(DEFAULT_WINDOW_HEIGHT, 768);
    }

    #[test]
    fn csd_font_supports_th07_window_title() {
        let title = crate::app::WINDOW_TITLE;
        let font_path = find_cjk_latin_font(title)
            .expect("expected a system CJK+Latin font supporting th07 WINDOW_TITLE");
        assert!(
            font_supports_title(&font_path, title),
            "selected font {} does not support full title",
            font_path.display()
        );
    }

    #[test]
    fn csd_font_noto_cjk_vf_renders_kanji_and_latin() {
        let title = crate::app::WINDOW_TITLE;
        let noto_vf =
            std::path::Path::new("/usr/share/fonts/google-noto-sans-cjk-vf-fonts/NotoSansCJK-VF.ttc");
        if noto_vf.is_file() {
            assert!(
                font_supports_title(noto_vf, title),
                "NotoSansCJK-VF.ttc should support all characters in WINDOW_TITLE"
            );
        }
        let adwaita = std::path::Path::new("/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf");
        if adwaita.is_file() {
            assert!(
                !font_supports_title(adwaita, title),
                "AdwaitaSans-Regular.ttf should not report CJK support"
            );
        }
    }

    #[test]
    fn csd_fontconfig_override_resolves_cjk_font() {
        let title = crate::app::WINDOW_TITLE;
        let font_path = find_cjk_latin_font(title).expect("expected system CJK font");
        let base = std::env::temp_dir().join(format!("th07-csd-font-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let conf_path = write_csd_fontconfig(&base, &font_path).expect("write_csd_fontconfig");

        let output = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", "Adwaita Sans:Bold"])
            .env("FONTCONFIG_FILE", &conf_path)
            .output()
            .expect("fc-match should run");
        assert!(output.status.success(), "fc-match failed");
        let resolved = String::from_utf8_lossy(&output.stdout);
        let expected_prefix = base.join("fonts");
        assert!(
            std::path::Path::new(resolved.trim()).starts_with(&expected_prefix),
            "expected resolved font '{}' to live under '{}'",
            resolved.trim(),
            expected_prefix.display()
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
