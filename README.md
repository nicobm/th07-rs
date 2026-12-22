# th07-rs _(th07)_

Rust translation of the th07 (東方妖々夢　～ Perfect Cherry Blossom.) decompilation

**Work in progress — playable Linux port.** Pure safe Rust translation of [some100/th07](https://github.com/some100/th07)'s matching C++ decompilation of **東方妖々夢　～ Perfect Cherry Blossom.** (v1.00b) for 64-bit Linux, built on the same architecture as [th06-rs](https://github.com/nicobm/th06-rs). Wayland-only, no C/C++ game code, no game data. The repository is `th07-rs`; the Cargo package and binary are `th07`.

## Install

Dependencies: Rust + `gcc`/`cc`, a Wayland session, Vulkan (or OpenGL/Mesa Zink fallback), PipeWire/PulseAudio, optional Japanese fonts; `libxkbcommon` is needed for keyboard input.

```bash
cargo build --release
cargo run --release -- install "/path/to/touhou7_archive.zip"
th07
```

`--release` is recommended for playable performance.

## Usage

```bash
th07
th07 --assets "/path/to/touhou7_folder"
```

Use `TH07_BACKEND=gl` to force OpenGL/Zink and `TH07_NO_AUDIO=1` to disable audio. Controls: `WASD` move, `J` shoot/confirm, `K` bomb/cancel, `L` focus, `U` skip dialogue, `F11`/`Alt+Enter` fullscreen, `Esc`/`Enter` pause; classic arrows/`Z`/`X`/`Shift` also work. USB/Bluetooth gamepads use the Xbox layout.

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
- `winit` (Wayland-only) with CJK Adwaita CSD titles; `wgpu` (Vulkan, OpenGL fallback).
- Pure-Rust `oxisound-pulse` audio streaming 20 PCM tracks from `Thbgm.dat`.
- `ab_glyph`, `flate2` pure-Rust backend, `png`, `jpeg-decoder`; no SDL or X11.

## Translation Ledger

The generated coverage and verification ledger is documented in
[docs/TRANSLATION_LEDGER.md](docs/TRANSLATION_LEDGER.md). Percentages are
computed by `cargo run --release --bin port-ledger` from the C++ function
inventory snapshot and the Rust module ledger.

<!-- PORT-LEDGER:START -->
| Measure | Functions | Authored C++ bytes |
| :--- | ---: | ---: |
| C++ reference authored functions exact | 694 / 694 (100.00%) | 389,120 / 389,120 (100.00%) |
| Rust implementation present (verified + ported + partial) | 694 / 694 (100.00%) | 389,120 / 389,120 (100.00%) |
| Rust verified by module tests | 635 / 694 (91.50%) | 370,015 / 389,120 (95.09%) |
| Rust ported (not unit-verified per module) | 48 / 694 (6.92%) | 16,112 / 389,120 (4.14%) |
| Rust partial / approximate | 11 / 694 (1.59%) | 2,993 / 389,120 (0.77%) |
| Excluded (debug-only C++ code) | 0 / 694 (0.00%) | 0 / 389,120 (0.00%) |
<!-- PORT-LEDGER:END -->

## Thanks

- [some100/th07](https://github.com/some100/th07) for the matching C++ decompilation.
- [GensokyoClub/th06](https://github.com/GensokyoClub/th06) and [nicobm/th06-rs](https://github.com/nicobm/th06-rs) for the decompilation foundation and Rust architecture.
- Team Shanghai Alice (ZUN) for *東方妖々夢　～ Perfect Cherry Blossom.*

## Contributing

Questions and pull requests are welcome in [GitHub Issues](https://github.com/nicobm/th07-rs/issues). Keep the crate 100% safe Rust — all code and tooling in the repository must be Rust, with no Python, shell scripts or other languages — and do not add copyrighted game data.

## License

MIT. See [LICENSE](LICENSE). © 2026 Nicolás (nicobm), based on some100/th07 (CC0 1.0 Universal). Touhou Project assets remain © Team Shanghai Alice.
