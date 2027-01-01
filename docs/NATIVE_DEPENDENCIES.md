# Native dependency audit

This document records the non-Rust dependency surface of `th07-rs`: what the
build executes, what the runtime loads, what was removed, and what remains only
because replacing it requires a high-effort window/rendering rewrite.

The repository itself is 100% safe Rust (`#![forbid(unsafe_code)]` in the
library and binary, `unsafe_code = "forbid"` in `Cargo.toml`). No C, C++,
assembly, Python, JavaScript, or shell scripts are stored or built here, and
there is no `vendor/` directory or local `[patch]`.

## Build-time

| Item | Before | After | Classification |
| :--- | :--- | :--- | :--- |
| Git build identity | `build.rs` ran `git rev-parse` / `git status` | `build.rs` uses pure-Rust `gix` (build-dependency) | Removed subprocess (low/medium effort) |
| Vulkan loader probe | `build.rs` ran `ldconfig -p` plus directory scan | `std::fs` directory scan only | Removed subprocess (low effort) |
| Wayland CSD adwaita | `winit` feature `wayland-csd-adwaita` enabled `sctk-adwaita`, `tiny-skia`, fontconfig/`fc-match` flow and a binary re-exec | Feature removed; `sctk-adwaita`, `tiny-skia`, `tiny-skia-path` no longer in the lockfile or tree | Removed optional C-adjacent dependency (medium effort) |
| `cc` / `pkg-config` | Present as build-dependencies of `wayland-backend` / `wayland-sys` / optional `smithay-client-toolkit/xkbcommon`; `cc` only compiles a C shim with feature `wayland-backend/log` (not enabled), `wayland-sys/build.rs` returns early when `wayland-sys/dlopen` is enabled (via `winit/wayland-dlopen`), and `smithay-client-toolkit`'s `xkbcommon` feature is inactive | Unchanged: the crates remain in the active dependency graph but no C compiler or `pkg-config` probe runs for this feature set | Unavoidable without replacing `winit` (high effort) |
| `wgpu` build script | `wgpu/build.rs` runs a best-effort `git rev-parse HEAD` in the crate source directory to set `WGPU_DOCS_COMMIT` for hosted documentation image URLs (falls back to `.cargo_vcs_info.json`/`trunk`) | Cannot be disabled or patched without vendoring/patching `wgpu`; it does not compile C or affect runtime behavior | Unavoidable without replacing `wgpu` (high effort) |

`cargo tree -e features -i cc` and `-i pkg-config` still show the crates as
build-dependencies of the Wayland stack. Their build scripts are no-ops for
this feature set: no `.c` file is compiled and no `pkg-config` link flags are
added. Auditing every active `build.rs` locates only the `wgpu` `git` probe and
standard Rust-toolchain `rustc` version probes; there is no `cmake` or `bindgen`
in the active graph. `ldd target/release/th07` confirms no link-time dependency
on libwayland, libxkbcommon, libvulkan, EGL, GLES, or libpulse.

## Runtime dynamic libraries (`dlopen`)

| Library | Loaded by | Reason it remains | Replaceable? |
| :--- | :--- | :--- | :--- |
| `libwayland-client.so.0` | `wayland-sys` via `dlib` (`winit/wayland-dlopen`) | `winit` Wayland backend uses the system Wayland client protocol implementation | High effort: `wayland-backend` pure-Rust `rs` backend + `wayland-client` + `wl_shm` presentation and a replacement window loop |
| `libxkbcommon.so.0` | `xkbcommon-dl` via `dlib` (pulled by `winit`) | Maps Wayland keycodes to keysyms/modifiers through the system XKB library | High effort: raw evdev keycodes or a pure-Rust XKB keymap parser, plus removal of `winit` |
| `libvulkan.so.1` | `ash` via `libloading` in `wgpu-hal` (default `vulkan` feature) | GPU presentation and rendering through the Vulkan driver | High effort: CPU RGBA framebuffer renderer and a pure-Rust Wayland presentation path |
| `libEGL.so` / `libGLESv2.so` | `khronos-egl` / `wgpu-hal` via `libloading` (`gl` feature only) | Mesa Zink OpenGL/EGL fallback when Vulkan is unavailable | High effort: same CPU renderer plan as Vulkan |

Audio has no C runtime library: `oxisound-pulse` speaks the native PulseAudio
protocol over a Unix socket in pure Rust and does not link or load `libpulse` or
`libasound`.

The standard Rust/Linux runtime (`libc.so.6`, `libm.so.6`, `libgcc_s.so.1`,
`ld-linux-x86-64.so.2`) is linked by the toolchain and is not removable in
practice. It is reported by `ldd` and is the only shared-library surface shown
by `ldd`; the graphics/Wayland/XKB libraries above are opened at runtime with
`dlopen` and therefore do not appear in `ldd`.

## External processes

- Runtime (`src/`): none. The `ldconfig`, `fc-list`, `fc-match`, and re-exec
  `Command::new` calls were removed.
- Build (`build.rs`): none. `git` and `ldconfig` calls were removed.
- Dependency build scripts: `wgpu/build.rs` runs a best-effort
  `git rev-parse HEAD` for its documentation URL environment variable; standard
  Rust crates (`libc`, `rustix`, `proc-macro2`, `quote`, `thiserror`, etc.) probe
  `rustc --version` as part of normal toolchain detection. No `pkg-config` probe
  or C compiler runs for the active feature set. Removing the `wgpu` probe
  requires replacing `wgpu`.
- Test harnesses (`tools/cli.rs`, `tools/verify_gameplay.rs`): spawn the locally
  built `th07` binary or verification child process for integration tests; these
  are test-only and not runtime/build dependencies.
- No `gsettings`, `dbus-send`, `notify-send`, or similar code exists in the
  repository.

## High-effort plan: zero system C libraries outside the standard runtime

Not performed in this change. It would require replacing the window/GPU stack:

1. **CPU renderer in pure Rust**: rasterize the existing `GpuVertex` quads and
   RGBA texture atlases into an RGBA8888 framebuffer using pure-Rust blitting
   (reuse `decode_argb`, texture sync/upload, and the existing 640x480 logical
   coordinate transform). Keep a software depth/alpha pipeline equivalent to the
   current shader (`modulate`, `add`, fog, alpha discard) and validate frame
   hashes against current Vulkan/GL captures.
2. **Wayland presentation without libwayland**: use `wayland-client` with the
   pure-Rust `rs` backend (`wayland-backend` without `client_system`/`dlopen`),
   `wayland-protocols` for `wl_shm`, `xdg_shell`, and presentation/seat input;
   copy framebuffer rows into `wl_shm` buffers. Drop `winit` and its
   `wayland-dlopen`/`xkbcommon-dl` dependencies.
3. **Input without libxkbcommon**: read Linux evdev keycodes directly (or use
   raw Wayland keycodes) and map them through the existing key-binding table;
   keep gamepad support through the existing pure-Rust path if available.
4. **Remove GPU features and crates**: delete `wgpu`, `pollster`, `ash`,
   `wgpu-hal`, `wgpu-core`, `naga`, `khronos-egl`, `glow`, and the `vulkan`/`gl`
   Cargo features; retain only pure-Rust image/audio/font crates.
5. **Verification strategy**: keep `TH07_HEADLESS=1` offscreen capture, compare
   deterministic framebuffer hashes against baseline Vulkan/GL captures (title,
   Stage 1, menu, boss, pause), add unit tests for the software rasterizer and
   shm buffer layout, and run the full `verify_gameplay` scenario matrix under a
   headless Wayland compositor. `ldd` and runtime `dlopen` audits must then show
   only the standard Rust/Linux runtime libraries.
