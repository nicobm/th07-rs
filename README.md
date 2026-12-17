# th07-rs

A **100% pure-Rust translation** of **Touhou 07 (`東方妖々夢 ～ Perfect Cherry Blossom`, version 1.00b)** for 64-bit Linux, based on the matching C++ decompilation [some100/th07](https://github.com/some100/th07) and built on the same pure-Rust architecture as [nicobm/th06-rs](https://github.com/nicobm/th06-rs).

It runs natively on Wayland with Vulkan (and automatic OpenGL / Mesa Zink fallback), a CJK-capable pure-Rust Adwaita CSD title bar (so `東方妖々夢` renders properly on GNOME / Fedora Silverblue as well as server-side decorators like LXQt/KDE), and a 100% pure-Rust `oxisound-pulse` audio mixer (native PulseAudio/PipeWire socket protocol), with **zero SDL, zero network, zero X11, zero C/C++ game code, and zero `-devel` build packages required**.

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

## Implementation status

This is an in-progress translation of [`some100/th07`](https://github.com/some100/th07).
The engine (formats, game logic, stages, ECL VM, rendering queue) is written in
safe Rust; `unsafe` is confined to the Win32/DirectSound C-ABI shims in
`src/audio/dsound_shim.rs`, `src/audio/zwave.rs`, `src/core/chain.rs` and
`src/core/memory.rs`, which model pointer-based APIs from the original binary.
The code path the game actually uses for audio is the safe, pure-Rust
`oxisound-pulse` mixer, and those shims are candidates for removal.

| Area | State |
| :--- | :--- |
| `Th07.dat` PBG4 archive, LZSS, `.anm` v2, `.std`, `.ecl`, `.msg` parsers | complete |
| ANM v2 script VM | the complete opcode set: sprite / transform / colour / UV-scroll, `ANM_JUMP` and `ANM_DEC_JUMP` with real byte offsets + script time, `ANM_WAIT`, the five interpolation channels (pos / colour / alpha / rotation / scale with `ANM_EASE_*`), int/float arithmetic and RNG (`10000..=10009` var banks), conditional jumps (67–78), blend/z-write/camera-mode flags, `ANM_STOP` (freezes, keeps velocities, revivable) vs `ANM_EXIT` (terminal) and interrupt labels (`ANM_INTERRUPT_LABEL` 21 + the `0xffffffff` default) driven by `ECL_SET_PRIMARY_VM_INTERRUPT`/`ECL_SET_VM_INTERRUPT` (128/129) | complete |
| Title / Extra / Phantasm / Practice / Replay / Result / Music Room / Options menus | complete |
| `.std` 3D stage backdrop: position keyframes, `STD_JUMP` (instruction index + time), camera pos / look-at / up / fov interpolation with `StageEaseMode`, the tangent/bezier camera channels (14–28, `InterpCubic`), `STD_BG_SCRIPT1/2` (29/30) background VMs drawn through `stg{N}bg.anm` scripts `0x300+n`, `STD_HALT` + `ECL_SET_SCRIPT_WAIT_TIME`, fog | complete |
| ECL enemy VM: jumps, sub calls, interrupts (108/109), arithmetic, RNG, comparisons, `ECL_SET_WAIT_TIMER`, `ECL_ADD_TIME`, movement modes (`AXIS` / `POLAR` / `ORBIT` / `INTERP` with `ANM_EASE_*`), `ECL_MOVE_POS_TIME` (55), value interpolation (`ECL_INIT_INTERP` 27 with `MathLerp`/`MathCubicInterp`), movement bounds, exit angles (52/155), `ECL_VEC_FROM_ANGLE_MAG` (151), `ECL_SET_PRIMARY_VM_ROT_Z` (150), bullet/laser spawn (`ECL_SPAWN_PREV_BULLET_PATTERN` 77 included), damage gating (`canBeDamaged`/`isHittable`/`canDie`, 103/104/116), spellcards, life/timer/periodic callbacks (112–115, 144; `ECL_BIND_TIMER_CALLBACK_TO_DEATH` 133), the per-enemy flags `noStackRet` (130), `hasNoCollision` (132), `isSurvivalSpellcard` (135), `isProjectile` (136), `despawn_on_oob` (137) and `freeze_ecl_during_bomb` (161), boss-side variable reads/writes (`ECL_GET_BOSS_INT/_FLOAT` 43/44, `ECL_SET_BOSS_RUN_INTERRUPT` 145), `ECL_REMOVE_BULLETS_RADIUS` (143), `ECL_SET_BULLET_SOUND` (81), `ECL_SET_DEATH_ANM` (98), `ECL_SET_NUM_BOSS_LIFE_MARKERS` (126), the no-op `ECL_IDFK` (147), the ANM VM interrupts (`ECL_SET_PRIMARY_VM_INTERRUPT` 128 / `ECL_SET_VM_INTERRUPT` 129 → `ANM_INTERRUPT_LABEL` 21 with the `0xffffffff` default label; `ANM_STOP` freezes and can be revived) and the effect opcodes 100/117/118/140/149; `ECL_SET_TRAIL` (138) in the enemy-trail row | substantial |
| ECL variable space | local int/float banks, `LOCAL_INT3`/`FLOAT3`, the stage-wide `g_GlobalEclVars` (`GLOBAL_INT_1..4` / `GLOBAL_FLOAT_1..4`, shared by every enemy) and the engine-backed variables that map onto fields (`POS_X/Y`, `ANGLE`, `ANGULAR_VELOCITY`, `SPEED`, `ACCELERATION`, `ORBIT_*`, `MOVE_INTERP_*`, `LIFE`, `CUR_TIME`, `LAST_DAMAGE`, `BOSS_ID`, `DELTA_POS_*`, `ITEMDROP`, `SCORE`, boss life thresholds) are readable **and writable** |
| Bullet engine | `SpawnBulletPattern`/`SpawnSingleBullet` argument layout, all 9 aim modes, `count2` speed layering, rank-scaled counts/speeds, `ECL_SET_SHOOT_INTERVAL`(+rand), shoot offset, bullet enable/disable, sprite-height hitboxes, and the per-bullet command list (`ECL_INIT_BULLET_CMD`, 79: burst speed, target velocity, angle accel, relative/absolute/aimed direction change, spawn delay, wall bounce `0x400`/`0x800` with `UpdateBulletBounce`); missing: spawn effects |
| Enemy collision | player shots use `hitboxSize` + half-damage `grazeSize`, contact hitboxes, `canDie`/`isHittable`, `hasNoCollision` (132) and the projectile enemy behaviour of 136 (graze every 6 frames, 10 life per hitbox contact, no player damage); enemy trails not implemented |
| Life/timer callbacks | `ECL_SET_LIFE_CALLBACK_THRESHOLD`/`_SUB` (112/113) plus the indexed `ECL_SET_LIFE_CALLBACK` (148): all four `lifeCallbackThreshold[4]` markers are armed, the first one the HP drops below fires its sub, clamps the life up to the marker, resets the per-phase bullet parameters and **wipes every non-boss enemy** (the spell-card transition) |
| Lasers | `ECL_SPAWN_LASER_PATTERN_FIXED`/`_MOVING` (82/83) with the full `EnemyLaserShooter` layout, the three-phase state machine (`spawning` warning ramp → `active` → `despawning` shrink, `flags & 1` alpha fade), `speed1` beam growth with `startLength` clamping, hitbox window, plus the control ops `ECL_SET_LASER_IDX` (84), `ECL_ADD_LASER_ANGLE` (85), `ECL_AIM_LASER_ANGLE_AT_PLAYER` (86), `ECL_SET_LASER_POS_REL` (87), `ECL_STOP_LASER` (89), `ECL_SET_LASER_ANGLE` (152), `ECL_SET_LASER_HIDE_WARNING` (156), `ECL_SET_LASER_START_LEN` (157) and `ECL_SET_LASER_OFFSETS` (158) routed through stable laser ids | complete for fixed/moving beams |
| Effects | `EffectManager` pool (400 normal + 8 special slots, 34-type `g_EffectMapping`), burst / gather / orbit / weather physics, camera- and player-following effects, `ECL_SPAWN_EFFECT` (100, enemy-attached orbit aura), `ECL_SPAWN_PARTICLES` (117), `ECL_SPAWN_MOVING_PARTICLES` (118), `ECL_SET_GLOBAL_EFFECT_COLOR_MUL` (140), `ECL_SET_SPECIAL_EFFECT_POS` (149) and the spell ring (`ECL_BEGIN_SPELLCARD` 90 / `END_SPELLCARD` 91, released with `Enemy::ResetEffectArray`); layers 0/2/3 draw as 2D sprites, the 3D weather layer (1) is not drawn yet | partial |
| Enemy trails | `ECL_SET_TRAIL` (138): 96-node history of position/velocity/angle, history-keeping OOB despawn, trail hitboxes every 6th node with the `flags & 2` taper and the `flags & 16` head-hide; the ribbon itself is approximated with sprite ghosts every `trailNodeStep` nodes (no triangle-strip mesh yet) | partial |
| EX instruction table (`EnemyEclInstr.cpp`) | `ECL_RUN_EX_INS` (121) / `ECL_SET_EX_INS` (122) dispatch with a persistent per-frame call, plus EX 0 (`SetPosToBoss`), 1 (`AliceCurveBullets`), 3 (no-op), 4 (`DespawnLargeBulletAndSavePos`) and 5 (`CopyMainBossMovement`); the sprite-swap / laser-reflection / `ScreenEffect` / game-speed / music-fade entries (2, 6–23) are explicit no-ops because the port does not model their bullet internals yet | partial |
| Secondary enemy ANM VMs (`ECL_SET_SUB_ANM`, 96) | `Enemy::vms[2]` slots run their own ANM scripts next to the primary sprite (`vms[0]` rotates with the enemy, `vms[1]` counter-rotates) and are cleared when the script ends or `arg1 = -1` |
| Replay format | byte-exact `T7RP`: `ReplayHeader`/`ReplayData`/stage blocks, rolling-key obfuscation, `0x3f000318` checksum, LZSS body, `parse_replay` validation and `serialize_replay` layout; recording/playback driving the game loop is not wired yet | partial |
| Replay recording/playback wiring, `score.dat` history, endings | partial (data + screens exist, TH07 replay bytes are parsed/serialized but not recorded or played back in-game) |

Two hangs that made the first in-game frame freeze have been fixed:

- `global_anm()` was locked for the whole combat update **and** re-locked inside
  the ECL handler for `ECL_SET_ANM` (95). A `std::sync::Mutex` is not
  re-entrant, so the very first enemy that changed its sprite dead-locked the
  game loop (this is the "title screen → in-game → frozen after a second"
  symptom). The update now takes exactly one lock per frame and passes
  `&AnmManager` down to the VM. `combat::tests::set_anm_does_not_deadlock_the_update_loop`
  runs the update on a watchdog so the regression cannot come back silently.
- `std::sync::Mutex` was also re-entered in `file_system::open_path` (asset lock
  → `read_game_file` → asset lock). It now calls `read_game_file` directly.

Additionally, two unbounded loops that could freeze a frame are now bounded:
`STD_JUMP` to an instruction index past the end of the `.std` script (that field
is an index, not a frame number, as in `Stage.cpp`), and
`ECL_NORMALIZE_ANGLE` on very large angles (now uses the bounded
`AddNormalizeAngle` port instead of two unbounded `while` loops).

## Testing & Verification

```bash
cargo test
cargo run --example list_assets -- "/path/to/TH07 ~ Perfect Cherry Blossom"
cargo run --example verify_assets -- "/path/to/TH07 ~ Perfect Cherry Blossom"
cargo run --example check_anm -- "/path/to/TH07 ~ Perfect Cherry Blossom" title00.anm
cargo run --release --example verify_gameplay -- "/path/to/TH07 ~ Perfect Cherry Blossom"
```

`TH07_TRACE_FRAMES=1 th07` prints a one-line state summary every 60 frames
(`frame`, supervisor state, stage, enemy/bullet/item counts, fps); if a run ever
stalls, the last line shows where. `TH07_DUMP_FRAME` / `TH07_DUMP_AT_FRAME` /
`TH07_EXIT_AFTER_FRAMES` / `TH07_SCRIPT_KEYS` are the headless frame-capture
knobs used by `verify_gameplay`.

## Credits

- **[some100/th07](https://github.com/some100/th07)** for the matching C++ decompilations of Touhou 07.
- **[GensokyoClub/th06](https://github.com/GensokyoClub/th06)** for the matching C++ decompilations of Touhou 06.
- **[nicobm/th06-rs](https://github.com/nicobm/th06-rs)** for the pure-Rust Wayland/Vulkan/`oxisound-pulse` engine template.
- **Team Shanghai Alice (ZUN)** for *Touhou Youyoumu ~ Perfect Cherry Blossom*.
