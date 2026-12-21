# th07-rs _(th07)_

Rust translation of the th07 (東方妖々夢　～ Perfect Cherry Blossom.) decompilation

**Work in progress — playable Linux port under active development!**

A **100% pure-Rust translation** of [some100/th07](https://github.com/some100/th07)'s **matching C++ decompilation** of the Japanese v1.00b release of **東方妖々夢　～ Perfect Cherry Blossom.** for 64-bit Linux, built on the same pure-Rust architecture as [nicobm/th06-rs](https://github.com/nicobm/th06-rs). It runs natively on Wayland with Vulkan (and automatic OpenGL / Mesa Zink fallback), a CJK-capable pure-Rust Adwaita CSD title bar (so `東方妖々夢　～ Perfect Cherry Blossom.` renders properly on GNOME / Fedora Silverblue as well as server-side decorators like LXQt/KDE), and a 100% pure-Rust `oxisound-pulse` audio mixer (native PulseAudio/PipeWire socket protocol, registering the game title as its PipeWire/PulseAudio client name), with no SDL, no X11, no C/C++ game code, no network, and no `-devel` build packages required.

`th07-rs` is **100% safe Rust** across the entire crate — enforced at compile time via `#![forbid(unsafe_code)]` and `#![deny(clippy::unwrap_used, clippy::panic)]` (plus `[lints]` in `Cargo.toml`), verified warning-free under `cargo clippy --all-targets -- -D warnings` (both default and `--no-default-features` builds), and audited with `cargo audit` (0 security vulnerabilities) — covering graphics, CJK window decorations, audio, compression, image decoding, font rendering, plug-and-play Linux gamepads, and all engine subsystems using pure-Rust libraries while preserving faithful C++ gameplay behavior and byte-exact 2003 on-disk formats.

> **Important:** This repository contains **no game data or copyrighted assets**. You must legally own the original Japanese v1.00b edition of *東方妖々夢　～ Perfect Cherry Blossom.* by Team Shanghai Alice and supply your own game files.

The repository is named `th07-rs` while the Cargo package and binary are named `th07`.

## Table of Contents

- [Background](#background)
- [Install](#install)
- [Usage](#usage)
- [Game Assets (v1.00b Japanese)](#game-assets-v100b-japanese)
- [Project Layout](#project-layout)
- [Testing & Verification](#testing--verification)
- [Troubleshooting](#troubleshooting)
- [Maintainers](#maintainers)
- [Thanks](#thanks)
- [Contributing](#contributing)
- [License](#license)

## Background

**[some100/th07](https://github.com/some100/th07)** is a **100% implemented matching C++ decompilation** (~99.78% byte-accurate) targeting the 32-bit Windows MSVC 7.0 executable (`Th07.exe` v1.00b). **`th07-rs`** is a faithful source-level translation of that decompilation into native **64-bit Linux (`x86_64`)** Rust — **not** a static recompilation of the `.exe`.

It preserves:

- **Byte-exact 2003 on-disk binary formats**: PBG4 + LZSS archives (`Th07.dat`), `.ANM` v2 / `.STD` / `.ECL` / `.MSG` parsers, `Thbgm.dat` + 52-byte `thbgm.fmt` soundtrack records, the `0x54`-byte `T7RP` replay container + rolling-key obfuscation + `0x3f000318` checksum, `score.dat` (`TH7K`) records, and 56-byte (`0x38`) `Th07.cfg` settings (verified by [`tools/byte_exact.rs`](tools/byte_exact.rs)).
- **Faithful v1.00b gameplay logic**: deterministic PRNG, Cherry & Supernatural Border mechanics, all 6 shot types (Reimu A/B, Marisa A/B, Sakuya A/B), Extra & Phantasm difficulties, physics, frame timings, and ZUN quirks matching the C++ decompilation.
- **Clean Linux-native architecture**: Wayland input/windowing with CJK-capable Adwaita CSD decorations, Vulkan + OpenGL/Mesa Zink rendering in an `800×600` window scaling the logical `640×480` canvas (with automatic 4:3 pillarboxed/letterboxed fullscreen), Shift-JIS (CP932) text decoding with system font fallback, pure-Rust `oxisound-pulse` (PipeWire/PulseAudio) stereo BGM/SFX mixing, and ergonomic **WASD + JKL** keyboard bindings (rebindable in-game via Options → Key Config) alongside classic controls.

### Implementation Status

| Area | Details | State |
| :--- | :--- | :--- |
| Asset & binary parsers | `Th07.dat` PBG4 archive, LZSS codec, `.anm` v2, `.std`, `.ecl`, `.msg`, `thbgm.fmt` | Complete |
| ANM v2 script VM | Full opcode set: sprite / transform / colour / UV-scroll, `ANM_JUMP` & `ANM_DEC_JUMP` with real byte offsets + script time, `ANM_WAIT`, all five interpolation channels (pos / colour / alpha / rotation / scale with `ANM_EASE_*`), int/float arithmetic & RNG (`10000..=10009` var banks), conditional jumps (67–78), blend/z-write/camera-mode flags, `ANM_STOP` (freezes, keeps velocities, revivable) vs `ANM_EXIT` (terminal), and interrupt labels (`ANM_INTERRUPT_LABEL` 21 + `0xffffffff` default) driven by `ECL_SET_PRIMARY_VM_INTERRUPT`/`ECL_SET_VM_INTERRUPT` (128/129) | Complete |
| Menus & UI screens | Title with idle attract-mode demo playback (cycles embedded `data/demo/demorpy0..2.rpy` after 900 idle frames, any key exits, per-demo fade/music/exit frame limits), Extra/Phantasm difficulty select (locked until `Clrd`/`Catk` unlock, ineligible characters/shots skipped), Practice (stage list gated by `Clrd` and showing `Pscr` HI-Score/play count), Replay, Result, 20-track Music Room, and the full 9-row Options menu (initial lives 0–4, color mode, BGM OFF/WAV/MIDI, SFX, windowed/fullscreen, slow mode, reset defaults, Key Config with live 9-action rebinding/Shot Slow toggle/reset, exit) | Complete |
| Result screen (`ResultScreen`) | Full `ResultScreen.cpp` flow: name entry alphabet grid (cursor/backspace/scroll navigation, 30-frame guard, char 94 space / 95 confirm), HSCR score insertion with 10th-place cutoff, official `Hscr`/`Lsnm`/`Plst` `score.dat` layout, final stats (score/difficulty/clear % from `totalPlayTime`/retries/deaths/bombs/spellcards/slowdown), Practice skip to replay prompt, `REPLAY_SAVE_PROMPT`/`CANNOT_SAVE`/15-slot select, overwrite confirm, replay-name grid/save, `EXITING` 60-frame return; title-menu mode with 0..8 difficulty selector (Phantasm lock skip), cursor char/shot score pages (6 wide), spellcard list groups/pages, overall statistics + play/continue/retry/practice counters, INIT/EXITING timers and score.dat write on exit | Complete |
| Score popups (`AsciiManager`) | Exact `CreatePopup1`/`CreatePopup2` ring pools (720 + 3 slots, arcade-region offset), pause-safe `0.5 * framerateMultiplier` drift, 60-frame expiry, distance-based alpha, digit fade sprites (52/56), and gameplay popups for every item pickup, enemy-clear projectile/trail, point-bullet and cherry/star score path | Complete |
| `.std` 3D stage backdrop | Position keyframes, `STD_JUMP` (instruction index + time), camera pos / look-at / up / fov interpolation with `StageEaseMode`, tangent/bezier camera channels (14–28, `InterpCubic`), `STD_BG_SCRIPT1/2` (29/30) background VMs drawn through `stg{N}bg.anm` scripts `0x300+n`, `STD_HALT` + `ECL_SET_SCRIPT_WAIT_TIME`, fog | Complete |
| Lasers | `ECL_SPAWN_LASER_PATTERN_FIXED`/`_MOVING` (82/83) with full `EnemyLaserShooter` layout, three-phase state machine (`spawning` warning ramp → `active` → `despawning` shrink, `startTime == 0` immediate active, `flags & 1` alpha fade), `speed1 * effectiveFramerateMultiplier` beam growth with `startLength` clamping, `startOffset >= 640` beam culling, hitbox window, expired `laser_ids` slot cleanup for `ECL_TEST_LASER_NOT_IN_USE` (88), control opcodes (`84`–`87`, `89`, `152`, `156`–`158`) routed through stable laser IDs, and real `etama.anm` beam sprites (`scripts 10..13`) plus additive orb cap (`g_BulletSpriteOffset16Px`) | Complete (fixed/moving beams) |
| ECL enemy VM | Jumps, sub calls, interrupts (108/109), arithmetic, RNG, comparisons, `ECL_SET_WAIT_TIMER`, `ECL_ADD_TIME`, movement modes (`AXIS` / `POLAR` / `ORBIT` / `INTERP` with `ANM_EASE_*`, all scaled by `effectiveFramerateMultiplier`), `ECL_MOVE_POS_TIME` (55), value interpolation (`ECL_INIT_INTERP` 27), movement bounds, exit angles (52/155), `ECL_VEC_FROM_ANGLE_MAG` (151), `ECL_SET_PRIMARY_VM_ROT_Z` (150), bullet/laser spawn (`ECL_SPAWN_PREV_BULLET_PATTERN` 77), damage gating (103/104/116), spellcards, boss health segments (139), life/timer/periodic callbacks (112–115, 133, 144, 148), per-enemy flags (`noStackRet` 130, `hasNoCollision` 132, `isSurvivalSpellcard` 135, `isProjectile` 136, `despawn_on_oob` 137, `freeze_ecl_during_bomb` 161), boss variable reads/writes (43/44, 145), `ECL_REMOVE_BULLETS_RADIUS` (143), `ECL_SET_SPECIAL_EFFECT_POS` (149) with 1/16 ring-follow easing, `ECL_SET_BULLET_SOUND` (81), `ECL_SET_DEATH_ANM` (98), `ECL_SET_NUM_BOSS_LIFE_MARKERS` (126), secondary ANM VMs (`ECL_SET_SUB_ANM` 96), ANM VM interrupts (128/129), `ECL_SET_NUM_BOSS_LIFE_MARKERS` also adding 1800 to `totalPlayTime`, and full timeline opcodes 0–12 (boss-gated spawns, movement-area RNG with z stream, `SetPower` 11, msg/boss waits) | Complete |
| ECL variable space | Local int/float banks (`LOCAL_INT3`/`FLOAT3`), stage-wide `g_GlobalEclVars` (`GLOBAL_INT_1..4` / `GLOBAL_FLOAT_1..4`), and engine-backed fields (`POS_X/Y`, `ANGLE`, `ANGULAR_VELOCITY`, `SPEED`, `ACCELERATION`, `ORBIT_*`, `MOVE_INTERP_*`, `LIFE`, `CUR_TIME`, `LAST_DAMAGE`, `BOSS_ID`, `DELTA_POS_*`, `ITEMDROP`, `SCORE`, boss life thresholds) readable **and writable** | Complete |
| Bullet engine | `SpawnBulletPattern`/`SpawnSingleBullet` layout, accurate `etama.anm` entry/sprite mapping (including butterflies, knives, and 64px bubbles), all 9 aim modes, `count2` speed layering, rank-scaled counts/speeds, `ECL_SET_SHOOT_INTERVAL` (+rand), shoot offset, bullet enable/disable, sprite-height hitboxes, real `g_BulletTypeInfos` normal/spawn/donut ANM template VMs (script-driven fast/normal/slow `flags & 2/4/8` durations, spawn-effect sprites/offset tables, alpha fades, `autoRotate`, additive blend), `BULLET_DESPAWN` donut animations with half-speed drift and persistent despawn slots for collision kills, `RemoveAllBullets`/`DespawnBullets` clear paths, and laser `LASER_DESPAWNING` transitions via `RemoveAllBullets`/`DespawnBullets`, `effectiveFramerateMultiplier` scaling of spawned bullet velocity and shoot-interval replays, per-bullet command list (`ECL_INIT_BULLET_CMD` 79: burst speed, target velocity, angle accel, relative/absolute/aimed direction change, `0x2000` spawn-delay chain, wall bounce `0x400`/`0x800`, all with `effectiveFramerateMultiplier` scaling, loop/bounce SFX, sprite-bounds bounce check, spawnDelay bounds gating while collisions still run, and template-base sprite restoration in `StopBulletMovement`), exact sprite-size `IsInBounds` culling with the 128-frame `outOfBoundsTime` hysteresis for command bullets, `screenClearTime` 10-frame spawn suppression, per-stage `itemType` (`Star` on stages 6/7/8 dialogue), and `ECL_CLEAR_LASERS` (134) only unlinking enemy laser slots | Complete |
| Enemy collision | Player shots (`hitboxSize` + half-damage `grazeSize`), exact `CheckBulletPlayerCollision` box scaling (projectiles: `CheckGraze` with size/0.7 every 6 frames + `CalcKillboxCollision` with size/1.5; regular bodies lose 10 life on contact), contact hitboxes, trail-node hitboxes, `canDie`/`isHittable`, `hasNoCollision` (132), exact sprite-size `IsInBounds` enemy OOB despawn with `isInBounds` entry hysteresis and trail-tail checks, boss life/timer marker minion wipes with immediate non-dying death callbacks, Extra/Phantasm `invisibleOnBomb` boss spellcard hiding with collision suppression and 1-frame `spellcardDelayTimer` linger, one-frame `useColor2` hit flash + boss-marker damage tint, `SOUND_ENEMY_DAMAGED` retrigger timing and pitched death sounds | Complete |
| Item system | `ItemManager` ring-buffer spawning, power-to-cherry conversion at max power, `MoveRandom` 60-frame interpolation, PoC/grab-box collection from `.sht` headers, full-power score sequence, all 10 item types (`PointBullet`/`CherrySmall`/`Star` included), per-item `etama.anm` sprite VM scripts 28–37 (spawn/step/despawn), above-field/offscreen sprite swap + alpha fade and `isOnscreen` state, cherry/cherry-plus gains, despawn-to-cherry, auto-collect and point extends, `BORDER_ACTIVE`-driven collection, `PLAYER_STATE_SPAWNING` fall behavior, and `effectiveFramerateMultiplier` scaling | Complete |
| Game state (`GameManager`) | `AddedCallback` per-difficulty and per-practice-stage initial Cherry/CherryMax, NEXT_STAGE resets (`subrank`, `guiScore` sync, player recenter/state reset) (normalized `cherryStart = 0`) plus practice power setup, point-item extend thresholds, `AddCherry`/`AddCherryPlus`/`IncreaseCherry`/`IncreaseCherryMax` saturation and max-cherry status popups, 50,000 Cherry+ Border activation, rank/subrank, rolling score/high score, slow-mode bullet-count frame lag (`bulletLagTime`/`slowModeSlowActive`), attract-mode demo playback, and continue resets | Substantial |
| Player state & respawn | `PlayerState`/`BorderState`, `HandlePlayerInputs` with exact movement-area clamp (`8,16 / 368x416`), `effectiveFramerateMultiplier` scaling for movement/shots/option steering, active-dialogue `HasCurrentMsgIdx` gating (blocks new shoot timer, option-angle steering and bombs while movement/existing shots continue), `UpdateBorderAndBombState`, `UpdateDeath`/`Respawn`/`UpdateState` timers, death-penalty power items and cherry penalty, bullet grace period, `playerSprite`/`optionsSprite` ANM VMs (idle/move/stop scripts), sprite scale/color/blend death/respawn animation, bomb invulnerability, `BombCancelRegion` growing/expiring cancel fields + `CalcBombCollision`, and full Supernatural Border activation (`ActivateBorder` `Ready` deferral for active bombs/dialogue/spawning/invulnerable/dead-respawn states, same-frame Cherry+ activation resolution from ECL 160/enemy damage/items, fixed 540-frame timers, both activation SFX at actual activation, effect 28, `cherryPlus` drain formula, invulnerability effect expiry cleanup, natural break rewards/effects, manual/hit `BreakBorder` effect 28/29 ring, respawn bomb-speed multiplier reset), plus active-dialogue `GuiImpl::RunMsg` natural Border break/auto-collect and bomb lock while the player still updates, exact `Stage::SmoothBlendColor`/`color2` stage-background blending for `BombData::DarkenViewport` and Border dimming (including `AnmManager::SetColor`/`SetColorWithMulEnabled` global color modulation), and the effect-28 Border ring drawn by `EffectManager` rather than a duplicate player sprite | Complete |
| Pause menu (`PauseMenu`) | Full 11-state `AsciiManager.cpp` state machine: INIT/selection/confirm-yes-no/unpause/return/restart timers (4/20 frames), raw MENU/Q/RESET shortcuts, replay restart suppression, `pause.png` menu sprites/colors/ANM scripts, SELECT/SHOOTING/PAUSED sounds, BGM `AUDIO_PAUSE`/`AUDIO_UNPAUSE`, and Stage 6 frame-300 audio exception | Complete |
| Retry / continue menu (`RetryMenu`) | Full 5-state `AsciiManager.cpp` state machine: INIT sprite/script setup with continue-life digit icon, exact `curState += SELECTING_RETURN` fallthrough default, 4/30/20-frame timers, yes/no colors and `-4,-4` offsets, interrupt animations, SELECT/SHOOTING sounds, BGM `AUDIO_PAUSE`/`AUDIO_UNPAUSE`, practice/replay/Extra/maxRetries early result routing, `GameManager` continue reset (`numRetries`, score, config/Extra/Practice lives, initial bombs, power, graze-in-stage, point-item counters, cherry), and `maxRetries` 3/4/5 from `Plst.gameHours` | Complete |
| In-game bezel & HUD (`Gui.cpp`) | Persistent `GuiImpl::vms0[14]` `front.anm` scripts: tiled 32x32 purple backdrop, 128x16 top/bottom border strips, animated logo/label panels, life/bomb icons, exact score/high-score/graze/point/power-bar layout with 16px `ascii.anm` glyphs, rolling `guiScore` counter with retries digit and saved `highScore`/continues digit, boss health bar/life markers/name banner fade+easing (frozen and hidden while a dialogue message is active), boss timer from `timerCallbackThreshold - timer` with low-time warning sound, Stage 6 frame-300 loaded-BGM trigger, `GuiFormattedText` `bonusScore`/`statusPopup`/`spellCardBonus` slide-in/timers wired from full-power, border, spellcard and boss-clear events, `AsciiManager` cherry gauge (`cherryGauge` slide/fade, 6-digit cherry, max and 5-digit Cherry+ colors/scale, border-active ring), 4 distance/damage-tinted boss markers, 8-segment boss health bar from `ECL_SET_BOSS_HEALTH` with per-phase colors, full player/enemy spellcard cut-in banners (`face_*.anm` portraits/decor, `text.anm` animated names, `ascii.anm` name backgrounds, capture-bonus + attempt/success digits, `SOUND_BOMB`), stage intro/BGM announcement VMs (`std{N}txt.anm` scripts 0..5 via `MSG_MUSIC`), and the full `MSG_STAGERESULTS` stage-clear tally + rank/life-count bonus formula (`stage*1e6`, graze/point/cherry, Extra/Phantasm lives/bombs, difficulty multipliers, applied ×10) | Complete |
| Audio & BGM routing (`Supervisor.cpp`) | `LoadAudio`/`PlayLoadedAudio`/`PlayAudio`/`StopAudio` 16-slot preload semantics with `.mid`→`.wav` normalization, stage BGM paths read from `stageN.std` (`bgmPaths[0..1]`), Stage 6 silent start + `bgm/th07_13b.mid` slot 2 preload, `MSG_MUSIC` slot-indexed switching (fixes boss-theme restart), EX 20 *Resurrection Butterfly* BGM, and ending `@m`/`@M` load/play/fade commands | Complete |
| Spellcards & capture scoring | `g_SpellcardScore[141]`, `BeginSpellcard` capture state (`isCapturing`, `captureScore`, `scoreDrainRate`, spellcard index, graze bonus), per-frame score drain `captureScore * rate / 60` rounded to 10, failure paths (bomb `usedBomb`, death, border break, timer callback timeout with 25% cherry penalty and bullet removal), `MSG_STAGERESULTS` point-extend disable on stage 6/Extra/Phantasm, `EndSpellcard` `DespawnBullets`/`RemoveAllEnemies` bonus score + capture bonus + `spell_cards_captured`, boss-death outside-spellcard cleanup, `BulletManager::DespawnBullets` score popups/items, and full `Catk` history (official 0x78-byte layout, `nameCsum` validation/reset, per-shot/total attempts/successes/high scores, `score.dat` roundtrip, wired to ResultScreen spellcard list) | Complete |
| Player collision & graze | Exact `CalcBombCollision`, `CalcKillboxCollision`, `CheckGraze`, `CalcItemBoxCollision`, `CalcLaserHitbox` and `ScoreGraze`: `.sht`-header hitbox/graze/grab boxes, 48 px laser graze margin gated by `timer % 12 == 0`, bomb-region priority, invulnerable/border bullet consumption, `RerollRng` stream consumption, effect-8 graze particles, border-active cherry/cherryMax +30/+80, spellcard `grazeBonusScore`, and `HasCurrentMsgIdx`-driven timer clamp for persistent orb/laser shots | Complete |
| Player bombs (`BombData.cpp`) | All 12 `BombReimuA/B`, `BombMarisaA/B`, `BombSakuyaA/B` (unfocused/focused) calc + draw paths with projectile arrays, damage regions, cancel regions, `SpawnBombInvulnEffect` (effect 25), cherry drain, screen shakes, `StopBulletMovement` (Sakuya B), per-bomb sounds/effects, 128-slot `PlayerBombProjectile` state, `effectiveFramerateMultiplier` scaling, exact `Draw`/`DrawNoRotation` calls and per-shot VM counts/positions (including `BombSakuyaADraw`'s missing arcade offset quirk and `BombMarisaACalcFocus`'s 8-slot history), and the separate `Player::isBombing` / `bombInfo.isInUse` flags (Sakuya B focused clears `isBombing`, affecting point-bullet rewards) | Substantial |
| Effects | `EffectManager` pool (400 normal + 8 special slots, 34-type `g_EffectMapping`), burst/gather/orbit/weather physics with `effectiveFramerateMultiplier` init scaling and exact degenerate-axis orbit fallback, per-variant z-write flags (`SpawnEffect`/`SpawnSpecialEffect` vs `SpawnEffectEx`), camera- and player-following effects, ECL opcodes 100/117/118/140/149 (with `g_BulletColor` default palette and enemy-owned effect `UpdateEffects` order + `AnmVm::active` gate), spell ring (90/91), `ModifyEffect1eAcceleration`, playfield `ScreenEffect` shake & pulse overlays, and camera-projected 3D weather billboards (layer 1) | Complete |
| Enemy trails | `ECL_SET_TRAIL` (138): 96-node position/velocity/angle history, history-keeping OOB despawn, trail hitboxes every 6th node with `flags & 2` taper and `flags & 16` head-hide, repeated-sprite ghost trails (`flags & 8 == 0`) and tapered triangle-strip ribbons (`flags & 8`), plus enemy primary/sub-VM `offset`, `anchor`, `autoRotate` and color2 rendering | Complete |
| EX instructions (`EnemyEclInstr.cpp`) | Complete 24-entry table (`0..=23`) with `ECL_RUN_EX_INS` (121) / `ECL_SET_EX_INS` (122) dispatch: boss sync (including `disableMovement` and `bosses[bossId]` lookup), Alice curve & split patterns, Prismriver laser reflections & along-laser shots, Youmu slow-motion game speed / spellcard-background VM interrupts / curve / redirect, Yuyuko butterfly count / transform / enemy spawn / Resurrection Butterfly BGM, screen flash/shake, and Ran/Yukari dir-change emitters | Complete |
| Replays, `score.dat` & endings | Byte-exact `T7RP` replay format (`ReplayHeader`/`ReplayData`/stage blocks, obfuscation, checksum, LZSS), live per-stage recording with the decomp’s swapped `frameNum`=raw input / `inputKey`=`replayEventFlags` layout, all event-flag sources (bomb/hit/death/border/enemy/item/pause), full stage snapshot fields, 30-frame FPS samples, `replay/th7_XX.rpy` save-slot writer, deterministic playback from the Replay menu, full official `TH7K` score data (`Hscr`/`Lsnm`/`Catk`/`Clrd`/`Pscr`/`Plst`), Extra/Phantasm unlock evaluation, practice high-score/play-count persistence and stage unlock gating, and ending screens | Complete |

---

### Technologies Used

- **Language:** 100% pure Rust (Edition 2024), including all developer and verification tools in [`tools/`](tools/).
- **Windowing & Input:** `winit` (Wayland-only via `wayland-dlopen` and `wayland-csd-adwaita`, with automatic CJK+Latin font selection for GNOME/Adwaita client-side window titles).
- **Graphics:** `wgpu` (`default-features = false`, only the pure-Rust `vulkan` / `gles` / `wgsl` features) defaulting to Vulkan (`wgpu::Backends::VULKAN`) with automatic fallback to OpenGL / Mesa Zink (`wgpu::Backends::GL`).
- **Audio:** Non-blocking **100% pure-Rust** stereo mixer backed directly by [`oxisound-core`](https://crates.io/crates/oxisound-core) + [`oxisound-pulse`](https://crates.io/crates/oxisound-pulse) (the `oxisound` facade and its default `cpal`/`alsa` feature are not used), speaking the native PulseAudio/PipeWire IPC protocol directly over Unix sockets with zero C audio libraries (`no alsa-lib`, `no libpulse`, `no cpal`), streaming lossless 20-track PCM BGM from `Thbgm.dat` (with exact `thbgm.fmt` loop points) and polyphonic `se_*.wav` sound effects from `Th07.dat`. The audio client is opened with the canonical game title (`東方妖々夢　～ Perfect Cherry Blossom.`) as its PipeWire/PulseAudio client name, so volume mixers show the game title instead of `oxisound`.
- **Text & Compression:** `ab_glyph` for optional Japanese TrueType fonts with a built-in 5×7 ASCII bitmap fallback, and `flate2` (`rust_backend`) / `png` / `jpeg-decoder` for assets and frame dumps.

---

## Install

### Dependencies

### Minimum System Requirements

- **OS:** Any 64-bit (`x86_64`) Linux distribution (Fedora, Debian, Ubuntu, Arch, Void, Alpine, openSUSE, NixOS, SteamOS, etc.).
- **Display & Graphics:** A Wayland desktop session with a Vulkan-capable GPU driver (or OpenGL / Mesa Zink fallback via `TH07_BACKEND=gl`).
- **Audio:** PipeWire or PulseAudio (standard on modern Linux desktops; optional via `TH07_NO_AUDIO=1`).
- **Game Data:** Your own legal copy of *Touhou 07 v1.00b* (see [Game Assets](#game-assets-v100b-japanese)).

### What Each Package Does (in plain language)

Cargo manages all Rust libraries automatically, and **`th07-rs` requires zero C/C++ `-devel` packages (`alsa-lib-devel`, `libasound2-dev`, `pkg-config`, SDL, X11 headers)** to compile.

| Package | Needed For | What It Does |
| :--- | :--- | :--- |
| **`cargo` / `rust`** | Build & install | The Rust compiler and package manager — downloads the pure-Rust crates and compiles `th07`. |
| **`gcc`** *(+ `musl-dev` on Alpine)* | Build & install | Provides the standard system linker (`cc`/`ld`) that Cargo uses to produce the final Linux binary. No C/C++ game code is compiled. |
| **`wayland-libs`** (`libwayland-client0` / `wayland`) | Running the game | Lets `th07` open and display a native Wayland window (loaded dynamically at runtime). |
| **`libxkbcommon`** (`libxkbcommon0`) | Running the game | Translates keyboard layouts and key presses on Wayland. |
| **`mesa-vulkan-drivers`** (`vulkan-icd-loader` / `vulkan-loader`) | Running the game | GPU driver library used to render graphics with Vulkan (falls back to OpenGL / Mesa Zink automatically). |
| **Japanese fonts** *(optional)* | Running the game | Renders Japanese dialogue, spellcard names, and the `東方妖々夢　～ Perfect Cherry Blossom.` window title cleanly (`DroidSansFallback` / `Noto Sans CJK`). |

### Packages by Distribution

| Distribution | Build & Install Packages | Runtime & Optional Japanese Fonts |
| :--- | :--- | :--- |
| **Fedora / Workstation / Silverblue** | `cargo` `gcc` | `wayland-libs` `libxkbcommon` `mesa-vulkan-drivers` `google-droid-sans-fonts` |
| **Debian / Ubuntu** | `cargo` `gcc` | `libwayland-client0` `libxkbcommon0` `mesa-vulkan-drivers` `fonts-droid-fallback` |
| **Arch Linux** | `rust` `gcc` | `wayland` `libxkbcommon` `vulkan-icd-loader` `noto-fonts-cjk` |
| **Void Linux** | `rust` `gcc` | `wayland` `libxkbcommon` |
| **Alpine Linux (`musl`)** | `rust` `cargo` `gcc` `musl-dev` | `libxkbcommon` `wayland-libs-client` `vulkan-loader` `mesa-vulkan-dri3` |

### Building Cleanly with Distrobox or Fedora `toolbox` (Optional)

You do **not** need to install `cargo` or `gcc` directly onto your host system (especially useful on immutable/atomic distros like Fedora Silverblue, Bazzite, or SteamOS). You can install the build tools inside a container, build and install `th07` into your shared `~/.local` home directory, and then run `th07` natively on the host:

- **Using [Distrobox](https://distrobox.it/) (any Linux distro):**
  ```bash
  distrobox create -n th07-build --image fedora:latest
  distrobox enter th07-build
  sudo dnf install -y cargo gcc
  cargo run --release -- install "/path/to/touhou7_archive.zip"
  exit
  # Now run natively on your host:
  th07
  ```
- **Using Fedora `toolbox` (Fedora Workstation / Silverblue / Kinoite):**
  ```bash
  toolbox create
  toolbox enter
  sudo dnf install -y cargo gcc
  cargo run --release -- install "/path/to/touhou7_archive.zip"
  exit
  # Now run natively on your host:
  th07
  ```

> **Missing Japanese fonts?** Building **never fails** and the game **never crashes** if Japanese TrueType fonts (`DroidSansFallbackFull.ttf` / Noto CJK) are absent on a minimal system — `th07-rs` gracefully falls back to its built-in 5×7 ASCII bitmap font.

---

### Build

```bash
cargo build --release --bin th07
```

## Usage

### Installing or running directly

Verify your game assets and install the binary, desktop entry, and icon into `~/.local` (no `sudo` required):

```bash
cargo run --release -- verify "/path/to/touhou7_archive.zip"
cargo run --release -- install "/path/to/touhou7_archive.zip"
th07
```

`verify` scans a folder (any nesting) or `.zip`, prints the SHA-256 checksums of `Th07.dat` and `Thbgm.dat` when they match official v1.00b, and checks that every track listed in `thbgm.fmt` is present and playable in `Thbgm.dat`. The original `Th07.exe` is never required, checked, or executed.

`install` accepts either a **folder (any directory tree)** or a **`.zip` archive**, validates `Th07.dat` and `Thbgm.dat` (including all 20 BGM tracks), and installs without root privileges (copying existing `Th07.cfg`/`Score.dat` only if the installed copies do not exist yet):

- Binary: `~/.local/bin/th07`
- Game data, saves (`score.dat`, `Th07.cfg`), and `replay/`: `~/.local/share/th07-rs/`
- Application icon: `~/.local/share/icons/hicolor/scalable/apps/th07-rs.svg`
- Desktop launcher: `~/.local/share/applications/th07-rs.desktop`

To run without installing:

```bash
cargo run --release -- --assets "/path/to/touhou7_folder"
# or:
TH07_ASSETS_DIR="/path/to/touhou7_folder" cargo run --release
```

Asset lookup priority on startup:
1. `--assets <DIR>`
2. `TH07_ASSETS_DIR` environment variable
3. `~/.local/share/th07-rs` (or `$XDG_DATA_HOME/th07-rs`)
4. Current working directory (`.`)

Runtime environment flags:
- `TH07_BACKEND=gl` — force OpenGL / Mesa Zink fallback instead of Vulkan.
- `TH07_NO_AUDIO=1` — disable `oxisound-pulse` audio output.
- `TH07_NO_GAMEPAD=1` — disable Linux gamepad hotplug polling.
- `TH07_ALWAYS_ON_TOP=1` — keep the Wayland window above other windows.
- `TH07_TRACE_FRAMES=1` — print a one-line state summary every 60 frames (`frame`, supervisor state, stage, enemy/bullet/item counts, fps).
- `TH07_DUMP_FRAME` / `TH07_DUMP_AT_FRAME` / `TH07_EXIT_AFTER_FRAMES` / `TH07_SCRIPT_KEYS` — scripted frame-capture knobs used by `verify_gameplay`.

### Controls

Both ergonomic **WASD + JKL** and classic Touhou bindings are active simultaneously (and primary bindings can be customized live in **Options → Key Config**):

| Action | Primary (WASD + JKL) | Classic Alternatives |
| :--- | :--- | :--- |
| Move | `W` / `A` / `S` / `D` | Arrow keys |
| Shoot / Confirm | `J` | `Z`, `Space` |
| Bomb / Cancel | `K` | `X` |
| Focus (slow + visible hitbox) | `L` | `Left Shift` / `Right Shift` |
| Pause (in-game) | `Enter` | `Esc` |
| Back / Cancel (menus) | `Esc` | `K`, `X` |
| Fast-forward dialogue (Skip) | `U` | `Left Ctrl` / `Right Ctrl` |
| Toggle Fullscreen | `F11` / `Alt+Enter` | — |
| Instant Quit (when paused) | `Q` | — |

**Plug-and-play Linux Gamepad / Joystick support (Xbox layout):** Connect any USB or Bluetooth gamepad (Xbox, PlayStation DualShock/DualSense, Switch Pro, 8BitDo, or generic HID joystick) at any time — before launch or mid-game — and it works immediately with zero configuration: Left Stick / D-Pad moves, `A`/`Cross` shoots & confirms, `B`/`Circle` bombs & cancels, `RB`/`R1` focuses (slow movement), `X`/`Square` fast-forwards dialogue, and `Start`/`Menu (≡)` pauses (`Select`/`Back` is intentionally unmapped; `TH07_NO_GAMEPAD=1` disables polling if needed).

---

## Game Assets (v1.00b Japanese)

The authentic v1.00b release of Touhou 07 is **100% in Japanese** (encoded in Shift-JIS). No official English translation ever existed; English versions circulate only as community fan patches (`th07e.dat` or `thpatch`/`thcrap`).

Compare your files against the official **SHA-256** checksums of the two required Japanese assets (matching [some100/th07](https://github.com/some100/th07)):

| Original File | Role | Official v1.00b SHA-256 |
| :--- | :--- | :--- |
| `Th07.dat` | PBG4 archive (ANM v2, STD, ECL, MSG, SFX WAVs, `thbgm.fmt`) | `5fe8d772191505bf208f966da8070ee0a9e0d0ee8567a8827ef3a362bcb0c287` |
| `Thbgm.dat` | 20-track lossless stereo PCM soundtrack | `e4ac97b24ffa46d0bf769e6d202b697625d7318bd8e2590ad7a8bf569d8759c5` |

The original `Th07.exe` is not required: the port never executes it. Only these two asset archives are needed. Clean Japanese `Th07.dat` is automatically prioritized over fan-patched `th07e.dat` if both exist in the same folder. `th07 verify <DIR|ZIP>` reports the matching SHA-256 hashes and verifies all 20 tracks in `thbgm.fmt` against `Thbgm.dat`.

---

## Project Layout

```text
th07-rs/
├── Cargo.toml             # Crate manifest
├── Cargo.lock             # Pinned pure-Rust dependency lockfile
├── LICENSE                # MIT License
├── assets/
│   └── th07-rs.svg        # Original TH07 scalable launcher icon
├── tools/                 # Pure-Rust asset inspectors, byte-exact tests & gameplay verifier
└── src/
    ├── lib.rs             # Crate root exporting engine submodules
    ├── anm/               # ANM v2 parser, sprite animation VM, texture atlas & text rendering
    ├── assets/            # Asset discovery (`Th07.dat`, `Thbgm.dat`, loose saves/replays)
    ├── audio/             # Pure-Rust `oxisound-pulse` stereo mixer
    ├── bin/               # `th07` CLI & game entrypoint
    ├── combat/            # Bullets, enemies, lasers, trails, `ItemManager` pool, ECL VM & all 24 EX ops
    ├── compat/            # Shift-JIS (CP932) decoder, D3D8/D3DX math & Win32 shims
    ├── core/              # Safe calc/draw chains, PRNG, timers, math, colors, globals
    ├── effect/            # `EffectManager` pool (400 normal + 8 special) & `ScreenEffect` fades/shakes/pulses
    ├── game/              # `GameState`, Cherry & Supernatural Border mechanics, 20-track Music Room
    ├── installer/         # Pure-Rust SHA-256 verifier, ZIP reader & rootless ~/.local installer
    ├── pbg4/              # PBG4 archive reader & LZSS compression/decompression
    ├── platform/          # Wayland (`winit`), Vulkan/GL (`wgpu`), CJK CSD, offscreen frame dump
    ├── player/            # Player shots, `BombData` spellcard specs, Stage 3D geometry & STD engine
    ├── replay/            # `T7RP` replay format, live recorder/player & `Th07.cfg` (56-byte) codec
    ├── screens/           # Title, menus, `musiccmt.txt`, `.end` ending scripts & `score.dat` (`TH7K`)
    ├── sound/             # `SoundPlayer`, `thbgm.fmt` parser & `Thbgm.dat` PCM streamer
    ├── system/            # `Supervisor`, 60 FPS Wayland/Vulkan main loop & Linux gamepad backend
    └── ui/                # HUD GUI (`front.anm`, `ename.png`), score popups, `AsciiManager` & `MSG` VM
```

---

## Testing & Verification

Safety and code-quality guarantees enforced across the crate (`Cargo.toml`, `src/lib.rs`, and `src/bin/th07.rs`):

- `#![forbid(unsafe_code)]` — zero `unsafe` blocks anywhere in the crate or tools.
- `#![deny(clippy::unwrap_used, clippy::panic)]` — zero `.unwrap()` or `panic!()` calls.
- Warning-free Clippy builds (`-D warnings`) across all targets and feature sets.
- Dependency vulnerability auditing via `cargo audit` (0 security advisories).

```bash
cargo clippy --all-targets -- -D warnings
cargo clippy --no-default-features --all-targets -- -D warnings
cargo audit
cargo test                 # 324 unit tests + 5 byte-exact tests
cargo build --examples     # helper utilities in tools/
```

Asset inspection and full archive verification against your local copy of `Th07.dat`:

```bash
cargo run --example list_assets -- "/path/to/touhou7_folder"
cargo run --example verify_assets -- "/path/to/touhou7_folder"
cargo run --example check_anm -- "/path/to/touhou7_folder" title00.anm
```

End-to-end live Wayland verification (tests title screen, menu navigation, Stage 1 gameplay, and OpenGL/Zink fallback against real assets):

```bash
cargo build --bin th07
cargo run --example verify_gameplay -- "/path/to/touhou7_folder"
```

If a run ever stalls, launch with `TH07_TRACE_FRAMES=1 th07` to print a one-line state summary every 60 frames (`frame`, supervisor state, stage, enemy/bullet/item counts, and FPS).

---

## Troubleshooting

- **Alpine Linux (`musl`) dynamic linking:** Because `winit` and `wgpu` load `libwayland-client.so` and `libvulkan.so` dynamically via `dlopen`, compile dynamically on `musl` targets:
  ```bash
  RUSTFLAGS="-C target-feature=-crt-static" cargo build --release --bin th07
  ```
- **Missing Wayland or XKB libraries in minimal containers:** On Fedora Silverblue, exit `toolbox` and launch `~/.local/bin/th07` directly on the host, or install `libxkbcommon` inside the container. (Audio uses pure-Rust `oxisound-pulse` directly over the host's PipeWire/PulseAudio socket.)
- **Vulkan driver issues:** Force the OpenGL / Mesa Zink backend with `TH07_BACKEND=gl th07`.
- **Running `th07` without assets:** The binary prints terminal instructions explaining which v1.00b assets are required and how to pass them via `install` or `--assets`.

---

## Maintainers

- [nicobm](https://github.com/nicobm)

## Thanks

- **[some100/th07](https://github.com/some100/th07)** for the matching C++ decompilation of Touhou 07.
- **[GensokyoClub/th06](https://github.com/GensokyoClub/th06)** for the foundational matching C++ decompilation of Touhou 06.
- **[nicobm/th06-rs](https://github.com/nicobm/th06-rs)** for the pure-Rust Wayland / Vulkan / `oxisound-pulse` engine architecture.
- **Team Shanghai Alice (ZUN)** for *東方妖々夢　～ Perfect Cherry Blossom.*

## Contributing

Questions and bug reports are welcome in [GitHub Issues](https://github.com/nicobm/th07-rs/issues). Pull requests are accepted; keep the crate 100% safe Rust, avoid adding copyrighted game data, and make sure formatting, Clippy, and the test suite pass before opening one.

## License

Released under the **MIT License** ([`LICENSE`](LICENSE), © 2026 Nicolás (nicobm)), based on [some100/th07](https://github.com/some100/th07) (CC0 1.0 Universal). Original Touhou Project assets and music remain the property of Team Shanghai Alice and are not included in this repository.
