# Cirno-Labs rewrite plan

This project aligns the port with the clean-room matching decompilation
[`Cirno-Labs/th07`](https://github.com/Cirno-Labs/th07), pinned at commit
`a67fa3569ed179490c3385fe02b05deedaf83d7a`, while cross-checking behavior
against [`some100/th07`](https://github.com/some100/th07) and
[`N0zoM1z0/th07`](https://github.com/N0zoM1z0/th07).

## Policy

- Primary C++ reference for layout, names and ordering: `Cirno-Labs/th07`
  (GPL-3.0-only, pinned `a67fa3569ed179490c3385fe02b05deedaf83d7a`).
- Secondary references allowed for behavior/parity cross-checking:
  `some100/th07` (CC0-1.0) and `N0zoM1z0/th07` (MIT, © 2026 N0zoM1z0).
- Repository license: GPL-3.0-only (standard GPLv3 text in `LICENSE`, matching
  Cirno-Labs/th07), copyright © 2026 Nicolás (nicobm) and th07-rs contributors.
  GPL-3.0-only is compatible with CC0-1.0 and MIT; retain applicable notices in
  `THIRD_PARTY_NOTICES.md`.
- Preserve the pure-Rust architecture: `#![forbid(unsafe_code)]`,
  `#![deny(clippy::unwrap_used, clippy::panic)]`, Rust 2024, Linux-only
  Wayland/winit + compile-time pure Vulkan or pure OpenGL/EGL, pure-Rust `oxisound` audio and no non-Rust
  tooling (system Wayland/XKB/GPU libraries are dynamically loaded at runtime; see
  `docs/NATIVE_DEPENDENCIES.md`).
- Keep the existing automated verification, ledgers and formats covered.
  All development happens directly on `main`; do not keep or create additional
  branches.
- Rust game modules mirror the Cirno-Labs top-level `src/` files
  (`lzss.rs`, `archive.rs`, `timer.rs`, `chain.rs`, `unsorted.rs`,
  `spriteengine.rs`, `enemy.rs`, `enemyscript.rs`, ...). Legacy compatibility
  module paths (`anm`, `combat`, `game`, `screens`, `system`, `ui`, `pbg4`,
  `core::midi`, ...) have been removed; imports use the Cirno-Labs module names
  directly.
- Existing gameplay logic may be reused and then compared against the Cirno-Labs
  functions; names and ordering follow the Cirno-Labs references.
- Platform-specific Windows APIs in the C++ reference are mapped to the
  existing pure-Rust Linux backends rather than copied literally.

## Module map

| Cirno-Labs C++ source(s) | Rust target(s) | Rewrite status |
| :--- | :--- | :--- |
| `src/lzss.cpp`, `src/lzss.h` | `src/lzss.rs` | ported from Cirno-Labs exact tree codec |
| `src/archive.cpp`, `src/archive.h` | `src/archive.rs` | archive reader/order aligned |
| `src/file.cpp`, `src/file_globals.cpp`, `src/filemodes.cpp` | `src/file.rs`, `src/assets/mod.rs`, `src/installer/mod.rs` | safe Rust File API ported; asset discovery/installer backend reused |
| `src/debugprint.cpp` | `src/debugprint.rs` | ported (`DebugPrint` no-op in release) |
| `src/timer.h`, `src/unsorted437903.cpp` (`Timer::Add/Sub`), `src/unsorted.h` (`Tick`), `src/ascii.cpp` (`NextTick`) | `src/timer.rs` | ported from Cirno-Labs Timer + App::TickTimer |
| `src/chain.cpp`, `src/chain.h` | `src/chain.rs` | semantics aligned (restart count reset, calc/draw added-callback quirk) |
| `src/unsorted.cpp`, `src/unsorted*.cpp` (math/globals/helpers, `Rng`, `Log`, input/file helpers) | `src/unsorted.rs`, `src/core/*`, `src/compat/*` | RNG, `AddNormalizeAngle`/`Rotate2D`, `Log`, input bit helpers and file helpers aligned with Cirno-Labs; platform backends reused |
| `src/spriteengine.cpp`, `src/sprite.h` | `src/spriteengine.rs`, `src/spriteengine/parser.rs` | top-level module with `SpriteEngine`/`Sprite` aliases; ANM parser/VM tests retained |
| `src/enemy.cpp`, `src/enemy.h`, `src/enemyscript.cpp`, `src/enemyscript.h` | `src/enemy.rs`, `src/enemyscript.rs` | ECL parser/timeline structures in top-level enemyscript; enemy VM/behaviors in top-level enemy (still shares the combat engine with bullet/item logic pending deeper split) |
| `src/bullet.cpp`, `src/bullet.h` | `src/bullet.rs`, `src/enemy.rs`, `src/player/shots.rs` | bullet tables/types, commands, spawn/despawn effects, laser runtime types/ops and emission helpers in top-level bullet; bullet pool orchestration still inside `CombatWorld` in `enemy.rs` |
| `src/item.cpp`, `src/item.h` | `src/item.rs`, `src/enemy.rs`, `src/gamemanager.rs` | item tables, ring spawn, collect/convert/recycle and PoC rules aligned |
| `src/player.cpp`, `src/player.h` | `src/player.rs`, `src/player/shots.rs`, `src/player/sht_parser.rs` | top-level player module; movement/shots/bombs/collision tests retained |
| `src/bomb.cpp` | `src/bomb.rs` | top-level module; all six shot bombs/focus effects retained |
| `src/screeneffect.cpp`, `src/screeneffect.h` | `src/screeneffect.rs` | ported types 0-4 order/callbacks |
| `src/effect.cpp`, `src/effect.h` | `src/effect.rs` | top-level module aligned SpawnEffect/SpawnEffectWithVelocity/SpawnReservedEffect/OnUpdate/OnDraw/Added/Deleted names; tests retained |
| `src/stage.cpp`, `src/stage.h` | `src/stage.rs`, `src/stage/std_parser.rs` | top-level module; HermiteInterpolate named/aligned, stage VM/camera/fog/draw tests retained |
| `src/gamemanager.cpp`, `src/gamemanager.h` | `src/gamemanager.rs`, `src/app.rs`, `src/replay/controller.rs` | top-level module; IsInPlayArea/ChecksumBytes/IncrementStatCounter/AddSubRank/SubSubRank and checksum-key reroll ordering aligned |
| `src/replay.cpp`, `src/replay.h`, `src/replay_globals.cpp` | `src/replay.rs`, `src/replay/file_format.rs`, `src/replay/controller.rs` | top-level replay module; format/controller tests retained |
| `src/unsorted431a0f.cpp`, `src/gdisurface.h` | `src/gdisurface.rs` | text/DIB surface format table, alpha inversion, texture copy and rasterizer pipeline in top-level module |
| `src/gui.cpp`, `src/gui.h` | `src/gui.rs`, `src/gui/dialogue.rs`, `src/gui/msg_parser.rs` | top-level gui module; HUD/dialogue MSG tests retained |
| `src/ascii.cpp`, `src/ascii.h` | `src/ascii.rs`, `src/ascii/pause_menu.rs`, `src/ascii/continue_menu.rs` | top-level ascii module; text/popup/PauseMenu/ContinueMenu behavior retained |
| `src/musicscreen.cpp`, `src/musicscreen.h` | `src/musicscreen.rs` | parser, Added/Deleted callbacks, UpdateIntro/UpdateList and OnUpdate state aligned |
| `src/resultscreen.cpp`, `src/resultscreen.h` | `src/resultscreen.rs` | top-level module with result-screen flows plus `score.dat`/TH7K parsers/writers merged in |
| `src/mainmenu.cpp`, `src/mainmenu.h` | `src/mainmenu.rs` | top-level mainmenu module |
| `src/ending.cpp`, `src/ending.h` | `src/ending.rs` | `.end` parser, exact `data/end*.end` tables, fade curves, `@F`->`@R` fallthrough and EndingScreen merged into top-level ending module |
| `src/sound.cpp`, `src/sound.h`, `src/dsutil.cpp`, `src/dsutil.h`, `src/midi.cpp`, `src/midi.h` | `src/sound.rs`, `src/dsutil.rs`, `src/midi.rs`, `src/audio/*` | sound, streaming/BgmFormat and midi top-level with `BgmFormat`/`FindTrackIndex`/`QueueSound`/`PlayQueuedSounds` (queued preload/load/stop/fade/pause/resume commands), `MidiShortMsg`/`MidiChunk`/`SwapBytes16`/`ReadVarLen`/`MidiPlayer`; DSound/MIDI backends reused |
| `src/app.h`, `src/unsorted437903.cpp` (`App`), `src/input_globals.cpp`, `src/renderer_globals.cpp`, `src/debugprint.cpp`, `src/common.h` | `src/app.rs`, `src/app/controller.rs`, `src/platform/mod.rs`, `src/core/*` | app/supervisor top-level; Linux Wayland/winit + pure Vulkan or pure OpenGL/EGL and oxisound backends reused |

## Replay corpus audit

`Cirno-Labs/th07/replays/` ships a 36-recording world-record corpus covering
all six shot types and difficulties. The pure-Rust audit tool parses the whole
corpus with the port's `T7RP` reader:

```bash
cargo run --release --example replay_audit -- /path/to/Cirno-Labs/th07/replays
```

All 36 files parse successfully (header/checksum/LZSS/stage layout). Replay
recording was also aligned with the reference layout: an initial empty frame,
one empty frame at each stage end, a second empty frame added on save, the
stage-ending score stored in `ReplayStage::score`, stage-2..6 playback
restoring the previous stage's score, and one-frame-delayed live gameplay
input matching `g_PlayButtons`/`RecordOnUpdate` ordering.

For first-divergence analysis, `TH07_TRACE_REPLAY=1` emits a per-frame
`[trace]` line with input, score, lives, bombs, power, graze, cherries,
player state/position, entity counts, global/combat RNG state and boss HP;
player killbox hits and enemy-bullet hits are logged as `[hit]` and
`[bullet-hit]`. Full-route live playback of the external corpus still exposes
gameplay/RNG-order divergence and remains a future verification target beyond
the 20-scenario live harness.

## Cutover checklist

- [x] Relicense repository to GPL-3.0-only and pin the Cirno-Labs reference.
- [x] Port `lzss.cpp` exact tree compressor/decompressor.
- [x] Remove legacy compatibility shims and import Cirno-Labs modules directly.
- [x] Regenerate translation ledger mapping against Cirno-Labs (`config/symbols.csv` with exact function sizes).
- [x] Port remaining modules/behaviors in the map above; live `verify_gameplay` passed all 20 asset scenarios.
- [x] Regenerate verification ledger evidence.
- [x] `cargo test`, clippy, release build, ledgers, `th07 --version` green.
- [x] Replace `main` in a single cutover merge.
