# th07-rs

A **100% pure-Rust translation** of **Touhou 07 (`東方妖々夢 ～ Perfect Cherry Blossom`, version 1.00b)** for 64-bit Linux, based on the matching C++ decompilations [some100/th07](https://github.com/some100/th07) and [Cirno-Labs/th07](https://github.com/Cirno-Labs/th07) and built on the same pure-Rust architecture as [nicobm/th06-rs](https://github.com/nicobm/th06-rs).

It runs natively on Wayland with Vulkan (and automatic OpenGL / Mesa Zink fallback), a CJK-capable pure-Rust Adwaita CSD title bar (so `東方妖々夢` renders properly on GNOME / Fedora Silverblue as well as server-side decorators like LXQt/KDE), and a 100% pure-Rust `oxisound-pulse` audio mixer (native PulseAudio/PipeWire socket protocol), with **zero SDL, zero X11, zero C/C++ game code, and zero `-devel` build packages required**.

> **Important:** This repository contains **no game data or copyrighted assets**. You must legally own a copy of *Touhou Youyoumu ~ Perfect Cherry Blossom* (v1.00b) by Team Shanghai Alice and supply your own game files.

## How to build & install

```bash
cargo build --release --bin th07
```

Verify your game assets and install the binary, desktop entry, and icon into `~/.local` (no `sudo` required):

```bash
cargo run --release -- verify "/path/to/TH07 _ Perfect Cherry Blossom.zip"
cargo run --release -- install "/path/to/TH07 _ Perfect Cherry Blossom.zip"
th07
```

Or run directly without installing:

```bash
cargo run --release -- --assets "/path/to/TH07 ~ Perfect Cherry Blossom"
```

## Required Game Assets (v1.00b Japanese)

| File | Role | Official v1.00b SHA-256 |
| :--- | :--- | :--- |
| `Th07.dat` | PBG4 archive (ANM v2, STD, ECL, MSG, SFX WAVs, `thbgm.fmt`) | `5fe8d772191505bf208f966da8070ee0a9e0d0ee8567a8827ef3a362bcb0c287` |
| `Thbgm.dat` | 20-track lossless stereo PCM soundtrack | `e4ac97b24ffa46d0bf769e6d202b697625d7318bd8e2590ad7a8bf569d8759c5` |
| `Th07.exe` | *(optional reference check only; never executed)* | `35467eaf8dc7fc85f024f16fb2037255f151cefda33cf4867bc9122aaa2e80ca` |

Clean `Th07.dat` is automatically prioritized over fan-patched `th07e.dat` if both are present.

## Controls

| Action | Primary (WASD + JKL) | Classic Alternatives |
| :--- | :--- | :--- |
| Move | `W` / `A` / `S` / `D` | Arrow keys |
| Shoot / Confirm | `J` | `Z`, `Space` |
| Bomb / Cancel | `K` | `X` |
| Focus (slow + visible hitbox) | `L` | `Left Shift` / `Right Shift` |
| Pause (in-game) | `Enter` | `Esc` |
| Toggle Fullscreen | `F11` / `Alt+Enter` | — |
| Instant Quit (when paused) | `Q` | — |

## Testing & Verification

```bash
cargo test
cargo run --example list_assets -- "/path/to/TH07 ~ Perfect Cherry Blossom"
cargo run --example verify_assets -- "/path/to/TH07 ~ Perfect Cherry Blossom"
cargo run --example check_anm -- "/path/to/TH07 ~ Perfect Cherry Blossom" title00.anm
```

## Credits

- **[some100/th07](https://github.com/some100/th07)** and **[Cirno-Labs/th07](https://github.com/Cirno-Labs/th07)** for the matching C++ decompilations of Touhou 07.
- **[nicobm/th06-rs](https://github.com/nicobm/th06-rs)** for the pure-Rust Wayland/Vulkan/`oxisound-pulse` engine template.
- **Team Shanghai Alice (ZUN)** for *Touhou Youyoumu ~ Perfect Cherry Blossom*.
