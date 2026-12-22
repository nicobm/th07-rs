# Cirno-Labs rewrite plan

This branch (`rewrite/cirno-labs`) replaces the port's C++ reference with the
clean-room matching decompilation
[`Cirno-Labs/th07`](https://github.com/Cirno-Labs/th07), pinned at commit
`a67fa3569ed179490c3385fe02b05deedaf83d7a`.

## Policy

- Sole C++ reference: `Cirno-Labs/th07` (GPL-3.0-only). Do not use other
  Touhou decompilations or ports as reference while rewriting.
- Repository license: GPL-3.0-only (standard GPLv3 text in `LICENSE`, matching
  Cirno-Labs/th07), copyright © 2026 Nicolás (nicobm) and th07-rs contributors.
- Preserve the pure-Rust architecture: `#![forbid(unsafe_code)]`,
  `#![deny(clippy::unwrap_used, clippy::panic)]`, Wayland + Vulkan/GL,
  pure-Rust audio, and no non-Rust tooling.
- Keep the existing automated verification, ledgers and formats covered while
  modules are replaced. The final cutover to `main` happens only after all
  modules compile, pass tests/clippy, and the ledgers are regenerated for the
  Cirno-Labs module layout.
- Rust source layout mirrors the Cirno-Labs top-level `src/` files
  (`lzss.rs`, `archive.rs`, `timer.rs`, `chain.rs`, `unsorted.rs`,
  `spriteengine.rs`, `enemy.rs`, `enemyscript.rs`, ...). Legacy module paths
  are kept only as thin re-export shims until the final cutover.
- Platform-specific Windows APIs in the C++ reference are mapped to the
  existing pure-Rust Linux backends rather than copied literally.

## Module map

| Cirno-Labs C++ source(s) | Rust target(s) | Rewrite status |
| :--- | :--- | :--- |
| `src/lzss.cpp`, `src/lzss.h` | `src/lzss.rs` | ported from Cirno-Labs exact tree codec |
| `src/archive.cpp`, `src/archive.h` | `src/archive.rs` | archive reader/order aligned |
| `src/file.cpp`, `src/file_globals.cpp`, `src/filemodes.cpp` | `src/file.rs`, `src/assets/mod.rs`, `src/installer/mod.rs` | safe Rust File API ported; asset discovery/installer backend reused |
| `src/debugprint.cpp` | `src/debugprint.rs` | ported (`DebugPrint` no-op in release); legacy `core::debug_print` shim kept |
| `src/timer.h`, `src/unsorted437903.cpp` (`Timer::Add/Sub`), `src/unsorted.h` (`Tick`), `src/ascii.cpp` (`NextTick`) | `src/timer.rs` | ported from Cirno-Labs Timer + App::TickTimer |
| `src/chain.cpp`, `src/chain.h` | `src/chain.rs` | semantics aligned (restart count reset, calc/draw added-callback quirk); legacy layout retained |
| `src/unsorted.cpp`, `src/unsorted*.cpp` (math/globals/helpers, `Rng`, `Log`, input/file helpers) | `src/unsorted.rs`, `src/core/*`, `src/compat/*` | RNG, `AddNormalizeAngle`/`Rotate2D`, `Log`, input bit helpers and file helpers aligned with Cirno-Labs; platform backends reused |
| `src/spriteengine.cpp`, `src/sprite.h` | `src/spriteengine.rs`, `src/spriteengine/parser.rs` | moved to top-level with `SpriteEngine`/`Sprite` aliases; ANM parser/VM tests retained; legacy `crate::anm` shim kept |
| `src/enemy.cpp`, `src/enemy.h`, `src/enemyscript.cpp`, `src/enemyscript.h` | `src/enemy.rs`, `src/enemyscript.rs` | ECL parser/timeline structures in top-level enemyscript; enemy VM/behaviors moved to top-level enemy (still shares the monolithic combat engine with bullet/item logic pending deeper split); legacy `crate::combat` shim kept |
| `src/bullet.cpp`, `src/bullet.h` | `src/bullet.rs`, `src/enemy.rs`, `src/player/shots.rs` | bullet tables/types in top-level bullet; bullet pool/update inside top-level enemy module; legacy `combat::bullet_manager` shim kept |
| `src/item.cpp`, `src/item.h` | `src/item.rs`, `src/enemy.rs`, `src/gamemanager.rs` | item tables, ring spawn, collect/convert/recycle and PoC rules aligned; legacy `combat::item_manager` shim kept |
| `src/player.cpp`, `src/player.h` | `src/player.rs`, `src/player/shots.rs`, `src/player/sht_parser.rs` | moved to top-level player module; movement/shots/bombs/collision tests retained |
| `src/bomb.cpp` | `src/bomb.rs` | moved to top-level; all six shot bombs/focus effects retained; legacy `player::bomb_data` shim kept |
| `src/screeneffect.cpp`, `src/screeneffect.h` | `src/screeneffect.rs` | ported types 0-4 order/callbacks; `effect` shim kept |
| `src/effect.cpp`, `src/effect.h` | `src/effect.rs` | moved to top-level and aligned SpawnEffect/SpawnEffectWithVelocity/SpawnReservedEffect/OnUpdate/OnDraw/Added/Deleted names; tests retained |
| `src/stage.cpp`, `src/stage.h` | `src/stage.rs`, `src/stage/std_parser.rs` | moved to top-level; HermiteInterpolate named/aligned, stage VM/camera/fog/draw tests retained; legacy `player::stage`/`player::std_parser` re-export shims |
| `src/gamemanager.cpp`, `src/gamemanager.h` | `src/gamemanager.rs`, `src/app.rs`, `src/replay/controller.rs` | moved to top-level; IsInPlayArea/ChecksumBytes/IncrementStatCounter/AddSubRank/SubSubRank and checksum-key reroll ordering aligned, legacy `crate::game` shim kept |
| `src/replay.cpp`, `src/replay.h`, `src/replay_globals.cpp` | `src/replay.rs`, `src/replay/file_format.rs`, `src/replay/controller.rs` | moved to top-level replay module; format/controller tests retained |
| `src/unsorted431a0f.cpp`, `src/gdisurface.h` | `src/gdisurface.rs` | text/DIB surface format table, alpha inversion, texture copy and rasterizer pipeline moved to top-level; legacy `ui::text_helper` shim kept |
| `src/gui.cpp`, `src/gui.h` | `src/gui.rs`, `src/gui/dialogue.rs`, `src/gui/msg_parser.rs` | moved to top-level gui module; HUD/dialogue MSG tests retained; legacy `crate::ui` shim kept |
| `src/ascii.cpp`, `src/ascii.h` | `src/ascii.rs`, `src/ascii/pause_menu.rs`, `src/ascii/retry_menu.rs` | moved to top-level ascii module; text/popup/PauseMenu/RetryMenu behavior retained; legacy `ui::ascii_manager`/`pause_menu`/`retry_menu` shims kept |
| `src/musicscreen.cpp`, `src/musicscreen.h` | `src/musicscreen.rs` | parser, Added/Deleted callbacks, UpdateIntro/UpdateList and OnUpdate state aligned; legacy `screens::music_room` shim kept |
| `src/resultscreen.cpp`, `src/resultscreen.h` | `src/resultscreen.rs` | moved to top-level; result-screen flows/tests retained, legacy `screens::result_screen` shim kept |
| `src/mainmenu.cpp`, `src/mainmenu.h` | `src/mainmenu.rs`, `src/mainmenu/score_file.rs`, `src/mainmenu/ending.rs` | moved menus/screens to top-level mainmenu module; legacy `crate::screens` shim kept |
| `src/ending.cpp`, `src/ending.h` | `src/ending.rs`, `src/mainmenu/ending.rs` | `.end` parser, exact `data/end*.end` tables, fade curves and `@F`->`@R` fallthrough aligned; legacy `screens::end_script` shim kept; UI screen reuses them |
| `src/sound.cpp`, `src/sound.h`, `src/dsutil.cpp`, `src/dsutil.h`, `src/midi.cpp`, `src/midi.h` | `src/sound.rs`, `src/sound/bgm.rs`, `src/midi.rs`, `src/audio/*` | sound and midi moved to top-level with `BgmFormat`/`FindTrackIndex`/`QueueSound`/`PlayQueuedSounds`, `MidiShortMsg`/`MidiChunk`/`SwapBytes16`/`ReadVarLen`/`MidiPlayer`; DSound/MIDI backends reused, remaining helpers pending |
| `src/app.h`, `src/unsorted437903.cpp` (`App`), `src/input_globals.cpp`, `src/renderer_globals.cpp`, `src/debugprint.cpp`, `src/common.h` | `src/app.rs`, `src/app/controller.rs`, `src/platform/mod.rs`, `src/core/*` | app/supervisor moved to top-level; platform backends reused, legacy `crate::system` shim kept |

## Cutover checklist

- [x] Relicense repository to GPL-3.0-only and pin the Cirno-Labs reference.
- [x] Port `lzss.cpp` exact tree compressor/decompressor.
- [ ] Port remaining modules in the map above.
- [ ] Regenerate translation ledger mapping against Cirno-Labs.
- [ ] Regenerate verification ledger evidence.
- [ ] `cargo test`, clippy, release build, ledgers, `th07 --version` green.
- [ ] Replace `main` in a single cutover merge.
