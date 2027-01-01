# Verification ledger

This ledger complements the C++ -> Rust translation ledger in
[TRANSLATION_LEDGER.md](TRANSLATION_LEDGER.md). The translation ledger measures
how much authored C++ source is covered by tested Rust modules; this ledger
measures how much format/pipeline and runtime verification evidence exists and
which required scenarios are still uncovered.

All numbers are computed by the Rust binary `tools/bin/verify-ledger.rs`. It
reads only repository files and never runs Python, shell scripts, or manual
counts.

## Metrics and denominators

### Golden format / pipeline checks

Rows in `tools/verify-ledger/formats.tsv` list the byte-exact formats and data
pipelines required by the port. Each row points to a real Rust test
(`test:<path>::<test-name>`). A row is `covered` only when the referenced file
contains that `#[test]` function; `-` marks an uncovered requirement. The
metric is `covered rows / total rows`.

### Required scenarios

Rows in `tools/verify-ledger/scenarios.tsv` list game and subsystem flows that
must be verified:

- `headless` rows point to Rust tests (`test:<path>::<test-name>`) that run
  under `cargo test` without game assets.
- `live-assets` rows point to cases in `tools/verify_gameplay.rs`
  (`example:<path>::<case-name>`) that are executed with real user-supplied
  TH07 assets. `-` marks an uncovered scenario and documents the remaining gap.

The summary reports headless coverage, live-asset coverage, and combined
scenario coverage separately so missing live-asset coverage does not hide
behind unit tests, and headless tests are not confused with asset-backed
checks.

### World-record replay parity (1:1 behavioral oracle)

Rows in `tools/verify-ledger/replays.tsv` track full-run and per-stage
behavioral parity against the 36 TH07 v1.00b World Record `.rpy` recordings
bundled in `tools/replays/` (with provenance in `tools/replays/manifest.json`;
all 6 shot types across Easy, Normal, Hard, Lunatic, Extra and Phantasm — 156
stages total). `verify-ledger` validates that every listed `.rpy` file is
present in `tools/replays/` with a valid `T7RP` header, and
`tools/bin/replay-parity.rs` executes them headlessly through the real
`th07-rs` engine, verifying natural completion, exact stage order, and exact
end-of-stage and final scores down to the last point.

### Engineering guardrails

The tool checks repository-level constraints directly from the checkout:

- `unsafe_code = "forbid"` is present in `Cargo.toml`.
- `unwrap_used = "deny"` and `panic = "deny"` clippy lints are present.
- No Python, shell, JavaScript, TypeScript, Perl, Ruby, Lua, PHP or other
  non-Rust script files exist outside `.git/` and `target/`.

The tool also reports the number of Rust `#[test]` functions found in the
repository as an informational count; test count itself is not treated as a
coverage percentage.

## How to use it

Run from the repository root:

```bash
# Print the verification summary
cargo run --release --bin verify-ledger

# Regenerate README.md and this document
cargo run --release --bin verify-ledger -- --write

# CI-style check that generated sections are current
cargo run --release --bin verify-ledger -- --check

# Run against an explicit repository root
cargo run --release --bin verify-ledger -- --root /path/to/repo
```

`--check` validates the TSV registries, checks that every `test:` reference is
backed by a real `#[test]` function and every `example:` case name appears as a
string literal in the referenced harness file, rejects unsafe/absolute or
parent-traversal evidence paths, and verifies that the generated README and
documentation blocks are current. It does not execute the tests or game.

Actual execution still requires:

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
cargo run --example verify_gameplay -- /path/to/touhou7_assets
cargo run --release --bin replay-parity -- --assets /path/to/touhou7_assets
```

Live-asset scenarios require the user's copyrighted TH07 game assets
(`Th07.dat`, `Thbgm.dat`) and therefore cannot run in a plain source checkout
without assets. `verify_gameplay` runs the live captures with
`TH07_NO_AUDIO=1`, so live audio output is listed separately as an uncovered
scenario.

### Headless verification harness

For automated `verify_gameplay` runs only, the harness sets
`TH07_HEADLESS=1`, `TH07_FAST_FRAMES=1`, `TH07_FAST_BOOT=1` and
`TH07_NO_AUDIO=1`:

- `TH07_HEADLESS=1` creates the Wayland toplevel with `.with_visible(false)` and
  without fullscreen mapping, so captures do not cover the desktop.
- `TH07_FAST_FRAMES=1` advances game logic at 60 Hz ticks without wall-clock
  frame sleeping; non-capture frames skip swapchain acquisition/presentation,
  and the capture frame renders offscreen with the compiled Vulkan or GL
  backend before dumping the PNG.
- `TH07_FAST_BOOT=1` is reserved for harness fast startup; `TH07_NO_AUDIO=1`
  disables live audio for deterministic captures.
- `TH07_SCRIPT_KEYS` feeds menu/gameplay inputs and also supplies the key
  event for the automated Key Config capture/rebind case; normal runs without
  the harness environment continue to use real winit keyboard events.
- Cases that write `Th07.cfg`, `score.dat` or `replay/` use a temporary sandbox
  directory with links to the real assets, so the user's asset directory is
  never modified.
- `TH07_VERIFY_START=ending|staff_roll` is a harness-only direct start state
  used to render the official ending/staff-roll screens from real assets
  without replaying the full six-stage campaign.
- The live-audio case temporarily removes `TH07_NO_AUDIO`/`TH07_FAST_FRAMES`,
  creates a synthetic sandbox `Thbgm.dat` tone (plus real SFX from `Th07.dat`),
  and records the Pulse/PipeWire monitor source to assert non-silent output.

Do **not** set these variables for human play, visual debugging or interactive
playtests: normal runs leave them unset and keep the visible fullscreen Wayland
window. These modes are exclusively for the scripted captures and assertions in
`tools/verify_gameplay.rs`.

`--check` validates evidence references and table freshness, not that the
referenced tests currently pass or that live captures match a visual target.
When a test or gameplay case is added, renamed or removed, update the matching
TSV row with its real evidence and run `--write` and `--check`. Use `-` for
gaps instead of pointing at unrelated tests or inventing coverage.

Line/branch coverage via `cargo llvm-cov` is intentionally not computed by this
tool because it requires external LLVM profiling tools (`llvm-profdata` and
`llvm-cov`) that are not part of the repository. When those tools are
available, run `cargo llvm-cov --all-targets --summary-only` as a separate
diagnostic; do not copy its output by hand into these tables.

## Current scope and limitations

- A `covered` row measures **verification evidence backed by an existing Rust
  test or scripted gameplay case**, not total semantic equivalence or exact
  visual parity. A format test proves only the checked fields/bytes; a scenario
  proves only its scripted assertions.
- Live-asset scenarios require the copyrighted TH07 assets and are not run by
  `--check` in a source checkout.
- Guardrails check the declared lint configuration and script inventory; they
  do not replace running clippy, `cargo test`, the release build or the gameplay
  harness.

## Generated verification ledger

The generated verification ledger tables below (and the summary block in
`README.md`) are produced only by `verify-ledger --write`; do not hand-edit
them.

<!-- VERIFICATION-LEDGER:START -->
> Generated by `cargo run --release --bin verify-ledger -- --write`. Do not edit the tables manually.

### Summary

| Metric | Covered | Required | Coverage |
| :--- | ---: | ---: | ---: |
| Golden format / pipeline checks | 23 | 23 | 100.00% |
| Headless scenarios | 16 | 16 | 100.00% |
| Live-asset scenarios | 20 | 20 | 100.00% |
| All required scenarios | 36 | 36 | 100.00% |
| World-record replay parity (1:1) | 7 | 36 | 19.44% |
| World-record replay stages exact | 64 | 156 | 41.03% |
| Engineering guardrails | 3 | 3 | 100.00% |

Detected Rust `#[test]` functions: 450.

### Engineering guardrails

| Check | Status | Detail |
| :--- | :--- | :--- |
| unsafe code forbidden | pass | Cargo.toml [lints.rust] unsafe_code = forbid |
| unwrap/panic clippy denies | pass | Cargo.toml [lints.clippy] unwrap_used/panic = deny |
| Rust-only tooling/scripts | pass | 0 non-Rust scripts found |

Guardrails passing: 3 / 3 (100.00%).

### Golden format / pipeline coverage

| Check | Family | Evidence | Status | Notes |
| :--- | :--- | :--- | :--- | :--- |
| PBG4 archive container | archive | `test:src/archive.rs::synthetic_pbg4_roundtrip` | covered | PBG4 header, entry table, case-insensitive lookup and per-entry decompression |
| PBG4 LZSS codec | archive | `test:tools/byte_exact.rs::lzss_roundtrip_matches_pbg4_codec` | covered | LZSS compress/decompress round-trip matching the PBG4 codec |
| Th07.cfg 56-byte layout | config | `test:tools/byte_exact.rs::th07_cfg_roundtrip_exact_56_bytes` | covered | 0x38-byte configuration struct round-trip |
| T7RP replay header and stages | replay | `test:src/replay/file_format.rs::replay_roundtrip_keeps_header_data_and_stages` | covered | 0x54-byte T7RP header, stage blocks and input payload round-trip |
| T7RP replay checksum validation | replay | `test:src/replay/file_format.rs::corrupted_replay_fails_the_checksum` | covered | Corrupted replay payload rejected by checksum verification |
| T7RP replay obfuscation | replay | `test:tools/byte_exact.rs::replay_obfuscation_and_checksum` | covered | Replay encrypt/decrypt and checksum stability |
| thbgm.fmt 52-byte record | audio | `test:tools/byte_exact.rs::thbgm_fmt_record_parsing` | covered | 0x34-byte track record layout, offsets, loop and PCM format fields |
| WAV PCM parser and stereo mixer | audio | `test:src/audio/output.rs::wav_parser_reads_8bit_mono_with_junk_and_rejects_unsupported_depth` | covered | RIFF/WAVE chunk parsing for 8/16-bit PCM, mono/stereo upmix and unsupported-depth rejection |
| MIDI SMF parsing and playback | audio | `test:src/midi.rs::playback_delivers_note_messages_and_loops` | covered | SMF parsing, tempo/loop sequencing and software-synth note delivery |
| TextHelper DIB/texture pipeline | ui | `test:src/gdisurface.rs::render_text_to_texture_pipeline_clips_to_dest_rect_and_honors_x_pos` | covered | 2x supersampled glyph rasterization, alpha inversion, surface copy and destination-rect clipping |
| ANM bytecode VM | anm | `test:src/spriteengine.rs::anm_jump_uses_the_byte_offset_and_time` | covered | ANM instruction offsets, jump targets and script timing |
| SHT shot-data parsing | player | `test:src/player/sht_parser.rs::parses_synthetic_sht_header_and_levels` | covered | SHT header, shot levels and bullet entries |
| STD stage-script execution | stage | `test:src/stage.rs::jump_uses_instruction_index_and_time` | covered | STD script instruction indexing and jump timing |
| Shift-JIS/CP932 decoder | text | `test:src/compat/shift_jis.rs::decodes_fullwidth_music_note_and_kanji` | covered | CP932 fullwidth/kanji and music-note decoding |
| score.dat TH7K container | score | `test:src/resultscreen.rs::score_dat_th7k_roundtrip` | covered | TH7K high-score container serialization and parse round-trip |
| score.dat checksum and CLRD/PSCR | score | `test:src/resultscreen.rs::decode_official_score_dat_computes_rotl3_checksum` | covered | ROTL3 official score.dat checksum, CLRD/PSCR state and unlock flags |
| Ending .end script parser | ending | `test:src/ending.rs::parses_core_end_script_directives_and_text` | covered | Shift-JIS .end directive and dialogue parser |
| Ending fade curve | ending | `test:src/ending.rs::fade_overlay_matches_ending_cpp_bounds` | covered | Fade-out/in black/white curve and completion bounds |
| ZUN trig helper | math | `test:src/core/zun_math.rs::sincosmul_uses_cos_x_and_sin_y` | covered | Inline sincosf/trig helper semantics |
| RNG seed sequence | rng | `test:src/unsorted.rs::known_seed_sequence` | covered | Deterministic TH07 RNG sequence for a known seed |
| THTX embedded texture formats | anm | `test:src/spriteengine/parser.rs::decode_thtx_formats_match_d3d_pixel_layouts` | covered | A8R8G8B8/A1R5G5B5/R5G6B5/R8G8B8/A4R4G4B4/Gray8 THTX pixel conversion |
| PNG/JPEG external image decoding | anm | `test:src/spriteengine/parser.rs::decode_png_and_jpeg_images_to_rgba8888` | covered | Synthetic PNG RGBA and baseline JPEG RGB decode to RGBA8888 |
| CLI version identity | cli | `test:tools/cli.rs::version_reports_package_and_commit_without_assets` | covered | --version/-V/version report package SemVer and embedded git commit without assets |

### Required scenario coverage

| Scenario | Kind | Evidence | Status | Notes |
| :--- | :--- | :--- | :--- | :--- |
| config_roundtrip | headless | `test:src/replay/file_format.rs::config_roundtrip_56_bytes` | covered | Th07.cfg 0x38-byte layout round-trip validation |
| score_dat_serialization | headless | `test:src/resultscreen.rs::score_dat_th7k_roundtrip` | covered | TH7K score table serialization and parse round-trip |
| replay_validation | headless | `test:src/replay/file_format.rs::corrupted_replay_fails_the_checksum` | covered | Corrupted replay checksum rejection |
| midi_playback | headless | `test:src/midi.rs::playback_delivers_note_messages_and_loops` | covered | SMF parsing, looping and software-synth note delivery |
| wav_dsound_streaming | headless | `test:src/audio/output.rs::streaming_bgm_loops_after_intro_and_stops_when_not_looping` | covered | WAV/PCM staging, loop restart and non-loop stop |
| text_helper_pipeline | headless | `test:src/gdisurface.rs::render_text_to_texture_pipeline_clips_to_dest_rect_and_honors_x_pos` | covered | DIB glyph rasterization through alpha inversion and texture blit |
| anm_vm | headless | `test:src/spriteengine.rs::anm_jump_uses_the_byte_offset_and_time` | covered | ANM bytecode interpreter execution and timing |
| ecl_vm | headless | `test:src/enemy.rs::move_pos_time_reaches_the_target_with_easing` | covered | ECL interpolation and movement instruction execution |
| player_collision | headless | `test:src/player.rs::player_collision_boxes_match_sht_header_and_cpp_rules` | covered | Player hitbox, graze and item collection checks |
| stage_script | headless | `test:src/stage.rs::jump_uses_instruction_index_and_time` | covered | STD stage-script VM and camera jump timing |
| music_room_parser | headless | `test:src/musicscreen.rs::parses_multiple_tracks_and_comment_lines` | covered | Music room track/comment parser |
| ending_fades | headless | `test:src/ending.rs::fade_overlay_matches_ending_cpp_bounds` | covered | Ending fade timing and overlay bounds |
| result_name_entry | headless | `test:src/resultscreen.rs::result_screen_name_entry_and_replay_save_flow_match_result_screen_cpp` | covered | Result-screen name entry and replay-save state flow |
| dialogue_msg | headless | `test:src/gui/dialogue.rs::msg_intro_lines_appear_enemy_and_freeze_match_gui_cpp` | covered | MSG dialogue intro timing and freeze behavior |
| key_config | headless | `test:src/platform/mod.rs::key_rebinding_swaps_conflicts_and_restores_defaults` | covered | Primary key rebinding, conflict swap and reset |
| service_loop_replay | headless | `test:src/app.rs::supervisor_records_and_replays_player_movement_deterministically` | covered | Supervisor frame loop deterministic replay of player movement |
| title_vulkan | live-assets | `example:tools/verify_gameplay.rs::title_vulkan` | covered | Boot title frame on Vulkan with real assets |
| stage1_vulkan | live-assets | `example:tools/verify_gameplay.rs::stage1_vulkan` | covered | Stage 1 gameplay frame differs from title and is non-blank |
| gl_zink_fallback | live-assets | `example:tools/verify_gameplay.rs::gl_zink_fallback` | covered | Title renders through OpenGL/EGL (Mesa Zink) in the pure gl-feature build |
| menu_open | live-assets | `example:tools/verify_gameplay.rs::menu_open` | covered | Difficulty Select menu opened with scripted confirm input renders non-blank |
| stage1_boss_and_spellcard | live-assets | `example:tools/verify_gameplay.rs::stage1_boss_and_spellcard` | covered | 4-life sandbox Stage 1 run captures the Cirno boss spellcard frame with active countdown |
| pause_menu | live-assets | `example:tools/verify_gameplay.rs::pause_menu` | covered | Pause menu overlay renders over Stage 1 after scripted Escape and differs from unpaused control |
| retry_flow | live-assets | `example:tools/verify_gameplay.rs::retry_flow` | covered | Idling Stage 1 until lives are exhausted renders the retry/continue menu frame |
| options_and_key_config_screens | live-assets | `example:tools/verify_gameplay.rs::options_and_key_config_screens` | covered | Options menu and Key Config screen render after scripted title-menu navigation |
| options_save | live-assets | `example:tools/verify_gameplay.rs::options_save` | covered | Changing Initial Lives in Options writes a parseable 56-byte Th07.cfg in an isolated temp sandbox |
| options_key_remap | live-assets | `example:tools/verify_gameplay.rs::options_key_remap` | covered | Key Config captures scripted Q for Shoot, updates the label and saves a parseable Th07.cfg in sandbox |
| music_room_navigation | live-assets | `example:tools/verify_gameplay.rs::music_room_navigation` | covered | Music room list renders and selecting a track updates the comment frame |
| result_menu_navigation | live-assets | `example:tools/verify_gameplay.rs::result_menu_navigation` | covered | Result menu difficulty-select screen and selected-difficulty score page render |
| result_name_entry_live | live-assets | `example:tools/verify_gameplay.rs::result_name_entry_live` | covered | Retry menu return-to-title path enters ResultScreen name entry and renders the alphabet grid with a clean score sandbox |
| demo_replay_playback | live-assets | `example:tools/verify_gameplay.rs::demo_replay_playback` | covered | Idle title transition plays the built-in demo replay frame distinct from the title screen |
| replay_browser_playback | live-assets | `example:tools/verify_gameplay.rs::replay_browser_playback` | covered | Replay Browser lists a sandbox .rpy, starts it and renders a non-blank gameplay frame |
| replay_record_and_playback | live-assets | `example:tools/verify_gameplay.rs::replay_record_and_playback` | covered | Retry-path Result sequence saves the live-recorded T7RP replay into sandbox replay/ and Replay Browser plays it back |
| stages_2_to_6_and_extra_phantasm | live-assets | `example:tools/verify_gameplay.rs::stages_2_to_6_and_extra_phantasm` | covered | Practice stages 2-6 and Extra/Phantasm stages render non-blank distinct frames using an unlocked score sandbox |
| ending_playback | live-assets | `example:tools/verify_gameplay.rs::ending_playback` | covered | Real .end epilogue and staff-roll screens render distinct non-blank frames from official assets with harness start state |
| all_shot_types_and_difficulties | live-assets | `example:tools/verify_gameplay.rs::all_shot_types_and_difficulties` | covered | All 6 shot types x 6 difficulties start Stage 1/Extra/Phantasm with an unlocked score sandbox and render non-blank frames |
| live_audio_bgm_sfx | live-assets | `example:tools/verify_gameplay.rs::live_audio_bgm_sfx` | covered | Live Pulse/PipeWire monitor captures non-silent synthetic BGM tone and real Th07.dat SFX output |

### World-record replay parity (`replay-parity`)

| Replay | Shot | Difficulty | Stages | Exact | Expected score | Status | Notes |
| :--- | :--- | :--- | ---: | ---: | ---: | :--- | :--- |
| `th7_udEaRA.rpy` | ReimuA | Easy | 6 | 3 | 1799871950 | desync | Stage 1-3 exact (1988005, 7332785, 18946110); desyncs in Stage 4 (frames 23317/34962) |
| `th7_udEaRB.rpy` | ReimuB | Easy | 6 | 2 | 2042271460 | desync | Stage 1+2 exact (2061852, 7376543); clears Stage 3 (diff -54); desyncs in Stage 4 (frames 11823/47778) |
| `th7_udEaMA.rpy` | MarisaA | Easy | 6 | 6 | 1950541980 | verified | All 6 stages exact (195054198) |
| `th7_udEaMB.rpy` | MarisaB | Easy | 6 | 3 | 1768291980 | desync | Stage 1-3 exact (1872239, 6948367, 18361591); desyncs in Stage 4 (frames 22859/39511) |
| `th7_udEaSA.rpy` | SakuyaA | Easy | 6 | 4 | 1777849120 | desync | Stage 1-4 exact (1847221, 6930229, 18333944, 67475326); desyncs in Stage 5 (frames 35943/36984) |
| `th7_udEaSB.rpy` | SakuyaB | Easy | 6 | 4 | 1929606150 | desync | Stage 1-4 exact (1959911, 7261831, 19131016, 73445043); desyncs in Stage 5 (frames 13456/29432) |
| `th7_udNoRA.rpy` | ReimuA | Normal | 6 | 3 | 2001369010 | desync | Stage 1-3 exact (2407695, 8475821, 21546905); desyncs in Stage 4 (frames 20816/34612) |
| `th7_udNoRB.rpy` | ReimuB | Normal | 6 | 3 | 2167768950 | desync | Stage 1-3 exact (2350643, 8600960, 22017343); desyncs in Stage 4 (frames 20185/33070) |
| `th7_udNoMA.rpy` | MarisaA | Normal | 6 | 1 | 2132017710 | desync | Stage 1 exact (2382734); desyncs in Stage 2 (frames 8548/19744) |
| `th7_udNoMB.rpy` | MarisaB | Normal | 6 | 5 | 2011470500 | desync | Stage 1-5 exact (2266095, 8219784, 20681201, 74341546, 106228597); desyncs in Stage 6 (frames 19074/42745) |
| `th7_udNoSA.rpy` | SakuyaA | Normal | 6 | 6 | 2014928480 | verified | All 6 stages exact (201492848) |
| `th7_udNoSB.rpy` | SakuyaB | Normal | 6 | 0 | 2104019460 | desync | Desyncs in Stage 1 (frames 7389/12225) |
| `th7_udHaRA.rpy` | ReimuA | Hard | 6 | 2 | 2548721870 | desync | Stage 1+2 exact (3583254, 12962064); desyncs in Stage 3 (frames 24175/27774) |
| `th7_udHaRB.rpy` | ReimuB | Hard | 6 | 2 | 2854468430 | desync | Stage 1+2 exact (3880738, 12745997); desyncs in Stage 3 (frames 16146/29973) |
| `th7_udHaMA.rpy` | MarisaA | Hard | 6 | 3 | 2576184230 | desync | Stage 1-3 exact (4016407, 13526134, 31016801); desyncs in Stage 4 (frames 20745/32077) |
| `th7_udHaMB.rpy` | MarisaB | Hard | 6 | 3 | 2387521220 | desync | Stage 1-3 exact (3307961, 11475681, 30202903); desyncs in Stage 4 (frames 20859/33078) |
| `th7_udHaSA.rpy` | SakuyaA | Hard | 6 | 1 | 2379101080 | desync | Stage 1 exact (3424488); desyncs in Stage 2 (frames 9019/21036) |
| `th7_udHaSB.rpy` | SakuyaB | Hard | 6 | 0 | 2795249510 | desync | Desyncs in Stage 1 (frames 11915/16424) |
| `th7_udLuRA.rpy` | ReimuA | Lunatic | 6 | 1 | 3207256600 | desync | Stage 1 exact (3672790); desyncs in Stage 2 (frames 13479/22456) |
| `th7_udLuRB.rpy` | ReimuB | Lunatic | 6 | 2 | 3643993290 | desync | Stage 1+2 exact (3937415, 14620132); desyncs in Stage 3 (frames 22347/33193) |
| `th7_udLuMA.rpy` | MarisaA | Lunatic | 6 | 2 | 3233977750 | desync | Stage 1+2 exact (3906526, 14913104); desyncs in Stage 3 (frames 20858/32575) |
| `th7_udLuMB.rpy` | MarisaB | Lunatic | 6 | 2 | 3095257470 | desync | Stage 1+2 exact (3709930, 13129540); desyncs in Stage 3 (frames 22616/32894) |
| `th7_udLuSA.rpy` | SakuyaA | Lunatic | 6 | 0 | 3257721510 | desync | Desyncs in Stage 1 (frames 5723/19083) |
| `th7_udLuSB.rpy` | SakuyaB | Lunatic | 6 | 1 | 4026942260 | desync | Stage 1 exact (4103009); desyncs in Stage 2 (frames 9972/22302) |
| `th7_udExRA.rpy` | ReimuA | Extra | 1 | 0 | 1400641310 | desync | Desyncs in Extra stage (frames 24865/80847) |
| `th7_udExRB.rpy` | ReimuB | Extra | 1 | 0 | 1509003300 | desync | Desyncs in Extra stage (frames 79873/90947) |
| `th7_udExMA.rpy` | MarisaA | Extra | 1 | 0 | 1306020210 | desync | Clears Extra stage (diff -2360, frames 73759/73762) |
| `th7_udExMB.rpy` | MarisaB | Extra | 1 | 0 | 1244834970 | desync | Desyncs in Extra stage (frames 64912/87846) |
| `th7_udExSA.rpy` | SakuyaA | Extra | 1 | 1 | 1277681830 | verified | Extra stage exact (127768183) |
| `th7_udExSB.rpy` | SakuyaB | Extra | 1 | 1 | 1430550290 | verified | Extra stage exact (143055029) |
| `th7_udPhRA.rpy` | ReimuA | Phantasm | 1 | 1 | 1580640510 | verified | Phantasm stage exact (158064051) |
| `th7_udPhRB.rpy` | ReimuB | Phantasm | 1 | 0 | 1727261160 | desync | Desyncs in Phantasm stage (frames 74511/95644) |
| `th7_udPhMA.rpy` | MarisaA | Phantasm | 1 | 0 | 1515839630 | desync | Desyncs in Phantasm stage (frames 22489/92264) |
| `th7_udPhMB.rpy` | MarisaB | Phantasm | 1 | 1 | 1507090340 | verified | Phantasm stage exact (150709034) |
| `th7_udPhSA.rpy` | SakuyaA | Phantasm | 1 | 1 | 1524310930 | verified | Phantasm stage exact (152431093) |
| `th7_udPhSB.rpy` | SakuyaB | Phantasm | 1 | 0 | 1671913330 | desync | Desyncs in Phantasm stage (frames 11248/92924) |
<!-- VERIFICATION-LEDGER:END -->
