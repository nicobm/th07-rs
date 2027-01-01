# th07-rs _(th07)_

Rust translation of the th07 (東方妖々夢　～ Perfect Cherry Blossom.) decompilation

**Work in progress — playable Linux port.** Pure safe Rust port of **東方妖々夢　～ Perfect Cherry Blossom.** (v1.00b) for 64-bit Linux. Primary C++ reference: [Cirno-Labs/th07](https://github.com/Cirno-Labs/th07), a matching C++ decompilation of the original game. Wayland-only, no C/C++ game code, no game data. The repository is `th07-rs`; the Cargo package and binary are `th07`.

## Install

Dependencies: the Rust toolchain, a Wayland session with runtime-loaded `libwayland-client` and `libxkbcommon`, Vulkan or OpenGL/EGL (Mesa Zink), PipeWire/PulseAudio, and optional Japanese fonts for in-game text. Application code, tests, tools, and this repository's build script are 100% safe Rust: no crate build script compiles C/C++, this repository invokes no external commands (`git`, `ldconfig`, `fc-list`, `fc-match`, `gsettings`, `dbus-send`), and no such commands are invoked at runtime. (The upstream `wgpu` build script does one best-effort `git rev-parse` for documentation URLs and falls back to packaged metadata when unavailable; see [docs/NATIVE_DEPENDENCIES.md](docs/NATIVE_DEPENDENCIES.md).) The build is either pure Vulkan or pure OpenGL/EGL, never both:

```bash
# Pure Vulkan (default):
cargo build --release

# Pure OpenGL/EGL without Vulkan:
cargo build --release --no-default-features --features gl

cargo run --release -- install "/path/to/touhou7_archive.zip"
th07
```

The two Cargo features `vulkan` and `gl` are mutually exclusive; enabling both fails at compile time, so `cargo build --release --features gl` (which would keep `vulkan` active through the default features) is rejected. The default `vulkan` build does not compile `glow` or `khronos-egl`, and the `gl` build does not compile the `wgpu` Vulkan backend (`ash`).

At build time `build.rs` reads git metadata through pure-Rust `gix` (no `git` subprocess) and scans system library/ICD directories with `std::fs` (no `ldconfig` subprocess) to check for a Vulkan loader and ICD JSON on the host, warning with the exact pure-GL command when the default Vulkan-only build is requested on a machine without Vulkan. Cargo resolves features before `build.rs` runs, so `build.rs` cannot switch automatically from `vulkan` to `gl`; it only detects and warns. That is why the two build commands above are explicit. `--release` is recommended for playable performance.

System C libraries are still loaded dynamically at runtime for Wayland, XKB, and GPU presentation; see [docs/NATIVE_DEPENDENCIES.md](docs/NATIVE_DEPENDENCIES.md) for the audited list and the high-effort plan to remove them.

## Usage

```bash
th07
th07 --assets "/path/to/touhou7_folder"
th07 --version    # th07 v1.0.0 (commit <short-hash>)
```

Use `TH07_NO_AUDIO=1` to disable audio. The graphics backend is fixed at build time (pure Vulkan or pure OpenGL/EGL). Controls: `WASD` move, `J` shoot/confirm, `K` bomb/cancel, `L` focus, `I` skip dialogue, `Enter` accept, `Esc` pause/back, `F11`/`Alt+Enter` fullscreen; classic arrows/`Z`/`X`/`Shift` also work. USB/Bluetooth gamepads use the Xbox layout with plug-and-play hotplug (`A` shoot/confirm, `B` bomb/cancel, `RB` focus, `X` skip, `Start` pause/menu).

## Required Game Files

No game data is included. Supply your own Japanese v1.00b copy:

| File | SHA-256 |
| :--- | :--- |
| `Th07.dat` | `5fe8d772191505bf208f966da8070ee0a9e0d0ee8567a8827ef3a362bcb0c287` |
| `Thbgm.dat` | `e4ac97b24ffa46d0bf769e6d202b697625d7318bd8e2590ad7a8bf569d8759c5` |

`Th07.exe` is never needed. Both archives include all 20 tracks listed in `thbgm.fmt`.

## Technologies

- 100% Rust: application code, tests, tools, generators and validators are all written in Rust; no Python, shell-script or other-language tooling.
- Rust 2024, `#![forbid(unsafe_code)]`, no `unwrap`/`panic` lint violations.
- `winit` (Wayland-only, `wayland-dlopen`, without the `sctk-adwaita`/fontconfig CSD feature); `wgpu` (pure Vulkan default via `wgpu/vulkan`, or pure OpenGL/EGL via `--no-default-features --features gl` with `wgpu/gles`; the two features are mutually exclusive).
- Pure-Rust `oxisound-pulse` audio streaming 20 PCM tracks from `Thbgm.dat` (native Pulse/PipeWire protocol; no `libpulse` or `libasound`).
- `ab_glyph`, `flate2` pure-Rust backend, `png`, `jpeg-decoder`; no SDL or X11. Build identity uses pure-Rust `gix`.

## Translation Ledger

The generated coverage and verification ledger is documented in
[docs/TRANSLATION_LEDGER.md](docs/TRANSLATION_LEDGER.md). Percentages are
computed by `cargo run --release --bin port-ledger` from the C++ function
inventory snapshot and the Rust module ledger.

<!-- PORT-LEDGER:START -->
| Measure | Functions | Authored C++ bytes |
| :--- | ---: | ---: |
| C++ reference authored functions exact | 694 / 694 (100.00%) | 381,170 / 381,170 (100.00%) |
| Rust implementation present (verified + ported + partial) | 694 / 694 (100.00%) | 381,170 / 381,170 (100.00%) |
| Rust verified by module tests | 694 / 694 (100.00%) | 381,170 / 381,170 (100.00%) |
<!-- PORT-LEDGER:END -->

## Verification Ledger

The generated verification coverage ledger is documented in
[docs/VERIFICATION_LEDGER.md](docs/VERIFICATION_LEDGER.md). Percentages are
computed by `cargo run --release --bin verify-ledger` from Rust test evidence,
required runtime scenario rows, the 36 bundled World Record `.rpy` recordings
in `tools/replays/` (156 stages across Easy/Normal/Hard/Lunatic, Extra and
Phantasm), and repository guardrails. Reproduce the 1:1 replay parity check
against your local assets with:

```bash
cargo run --release --bin replay-parity -- --assets "/path/to/touhou7_folder"
```

<!-- VERIFY-LEDGER:START -->
| Metric | Covered | Required | Coverage |
| :--- | ---: | ---: | ---: |
| Golden format / pipeline checks | 23 | 23 | 100.00% |
| Headless scenarios | 16 | 16 | 100.00% |
| Live-asset scenarios | 20 | 20 | 100.00% |
| All required scenarios | 36 | 36 | 100.00% |
| World-record replay parity (1:1) | 7 | 36 | 19.44% |
| World-record replay stages exact | 64 | 156 | 41.03% |
| Engineering guardrails | 3 | 3 | 100.00% |
<!-- VERIFY-LEDGER:END -->

## Thanks

- [Cirno-Labs/th07](https://github.com/Cirno-Labs/th07) for the matching C++ decompilation (GPL-3.0-only).
- [some100/th07](https://github.com/some100/th07) for the earlier decompilation used by the original port (CC0-1.0).
- [N0zoM1z0/th07](https://github.com/N0zoM1z0/th07) for the matching source reconstruction reference (MIT).
- Team Shanghai Alice (ZUN) for *東方妖々夢　～ Perfect Cherry Blossom.*

## Contributing

Questions and pull requests are welcome in GitHub Issues. Keep the crate 100% safe Rust — all code and tooling in the repository must be Rust, with no Python, shell scripts or other languages — and do not add copyrighted game data.

## License

GNU General Public License, version 3 only (`GPL-3.0-only`). See [LICENSE](LICENSE). Copyright © 2026 Nicolás (nicobm) and th07-rs contributors. Based on [Cirno-Labs/th07](https://github.com/Cirno-Labs/th07) (GPL-3.0-only). Touhou Project assets remain © Team Shanghai Alice.
