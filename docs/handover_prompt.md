# Handover prompt: TH07 replay parity (Stage 2 score + Stage 3 EX divergence)

## Objective

Continue the pure-Rust TH07 replay-parity work in `/home/vm/Proyectos/th07-rs`.
The immediate target is `tools/replays/th7_udEaSB.rpy` (Easy, SakuyaB).
Stage 1 already passes exactly. Stage 2 is now extremely close (all state exact
except a +2,960 raw-point score delta), and Stage 3 currently diverges and dies.
Run the full replay and ideally the whole corpus after fixing Stage 3.

Follow `/home/vm/Proyectos/th07-rs/AGENTS.md`:

- 100% Rust repository; do not add or use Python/Shell/JS/etc. one-off helpers
  (temporary helpers must be Rust and removed before committing).
- Work directly on `main`, commit in English with technical summary, do not push.
- Preserve `#![forbid(unsafe_code)]`, clippy denies, and pure-Rust architecture.
- Before committing: `cargo test`, `cargo clippy --all-targets -- -D warnings`,
  `cargo build --release`, `cargo run --release --bin port-ledger -- --check`,
  `cargo run --release --bin verify-ledger -- --check`. Update ledgers if tests/
  coverage change. `cargo fmt` is not installed in this environment.
- Primary reference: `/tmp/cirno-th07` (`Cirno-Labs/th07`); secondary:
  `/tmp/opencode/some100-th07` and `/tmp/opencode/n0zo-th07`. Assets:
  `/tmp/th07-assets`.

## Current git state

Previous baseline commit before this work: `0135821 Extend replay-parity stage-scoped ECL dump and enemy bullet trace`.
The current stage of the work is committed on `main` together with this handover
document. Treat any files modified after that commit as new work.

Files changed in this commit:

- `src/bullet.rs`
- `src/enemy.rs`
- `src/gamemanager.rs`
- `src/player.rs`
- `src/gui.rs`
- `src/player/shots.rs`
- `tools/bin/replay-parity.rs`
- `docs/handover_prompt.md` (this file)

The temporary `tools/tmp_ecl_ops.rs` helper was removed before the commit (recreate
it in Rust if you need to dump ECL op 121/122 sub tables, or use the existing
`TH07_DUMP_ECL_SUB` / `TH07_DUMP_ANM_SCRIPT` diagnostics in `replay-parity`).

### Essential gameplay fixes in this commit (keep and verify)

1. **Bullet fixed-pool slot order** (`src/bullet.rs`, `src/enemy.rs`):
   - `EnemyBullet.slot: u16`, `CombatWorld.bullet_cursor: usize`.
   - `MAX_BULLETS` changed from 2048 to C++ `0x400` (1024).
   - `insert_spawned_bullets` implements `SpawnSingleBullet` next-fit circular
     allocation from `bulletsStart` and keeps `self.bullets` sorted by pool slot.
   - All bullet spawn paths (ECL patterns, EX instructions, end-of-loop flush)
     use this helper. EX scans and bullet updates now iterate in C++ pool order.
2. **Item fixed-pool slot order** (`src/gamemanager.rs`, `src/enemy.rs`):
   - `Item.slot: u16`, `CombatWorld.item_cursor: usize`, `MAX_ITEMS = 0x44c`.
   - `alloc_item_slot`/`insert_item(s)` implements `ItemManager::SpawnItem`
     next-fit ring allocation and keeps `self.items` sorted by pool slot.
   - Item spawns from ECL/bullet clears/death drops/range clears/clear bonus use
     helpers; `out.new_items` flushed after each enemy's ECL and after bonus clears.
3. **EX timing improvement** (`src/enemy.rs`):
   - The enemy loop was changed from destructuring `self` to taking `enemies` out
     with `std::mem::take`, so `self.apply_ex_ins` can run inside the loop.
   - Pending `out.new_bullets` / `out.new_items` are flushed after each enemy's
     ECL and before EX application.
   - All queued `out.ex_requests` (persistent + one-shot) are applied right after
     each enemy's ECL block, before `'enemy_body` movement/collision, by swapping
     `self.enemies` in/out around `apply_ex_ins`.
   - Persistent EX push was moved from function start to after the instruction
     loop (so persistent EX changed by opcode 122 runs same frame).
   - This is improved but **still not exact** (see remaining gaps below).

Diagnostic/debug changes currently in tree (clean up or keep deliberately gated):

- `src/player/shots.rs`: `TH07_FORCE_INVULN` early returns. NOTE: this oracle is
  now misleading because bypassing `calc_killbox_collision` changes graze/other
  behavior; the real baseline run is the reliable test.
- `src/enemy.rs`: `TH07_TRACE_ITEMS`, `TH07_TRACE_EX`, `TH07_TRACE_SPELLS`,
  `TH07_TRACE_GRAZE`; stage-2 item trace block near item collision.
- `tools/bin/replay-parity.rs`: `TH07_TRACE_ITEMS` sht header line, stage-end
  stats print (`last_spellcards`, `last_point_items`, `last_extends`,
  `last_cherry_max`), event diff print limit changed from 30 to 100000.
- `src/gamemanager.rs` + `src/enemy.rs` + `src/player.rs` + `src/gui.rs`:
  temporary `TH07_TRACE_SCORE` instrumentation (`add_score_tag` and a point-item
  `SCORE\tpoint...` eprintln). Remove or gate cleanly before final commit.

## Verified current results

Build/run baseline (no invuln):

```bash
cargo build --release
TH07_HEADLESS=1 TH07_FAST_FRAMES=1 TH07_FAST_BOOT=1 \
  ./target/release/replay-parity --assets /tmp/th07-assets \
  tools/replays/th7_udEaSB.rpy
```

Latest observed results after bullet+item slot fixes:

- Stage 1: `score=1959911 (exp 1959911)`, `frames=12034 (rec 12038)`,
  `lives=2 bombs=4 power=128 graze=1155 cherry=175720` — exact score/state.
  Only event diffs are 3 item-collected bit transitions at f=11854/11862/11863.
  The -4 frame count also appears on Stage 2, likely a stage-transition/input
  convention, not gameplay.
- Stage 2: `score=7262127 (exp 7261831)` => **+296 raw tens = +2,960 raw score**.
  Everything else is exact:
  - graze `2268`, cherry `239100`, cherry_max `327910`, point_items `124`,
    spellcards total `6` (= 4 captured in Stage2), lives `3`, bombs `2`,
    power `128`, extends `1`.
  - `frames=18703 (rec 18707)`.
  - Only event diffs in Stage 2 are 3 item-collected bit transitions at
    f=8951, 11592, 11594 (same single-frame item-event pattern as Stage 1).
  - No enemy-kill/border/hit/player-death event diffs.
- Stage 3: **fails**. Dies at stage frame `15547` (rec length `26032`), lives=0.
  First event diff at f=7701 (alternating item event bit like a 1-frame lag
  through ~7756), first real player hit at f=11223. `item_base` / `score_base`
  logs under `/tmp/opencode/item_base.txt`, `/tmp/opencode/score_base.txt`.

## Stage 2 spellcard data (latest baseline)

```
begin sf=3634 idx=10 "仙符「鳳凰卵 -Easy-」"
end   sf=4854 idx=10 failed=false capturing=true cap=1543530 graze=180560
begin sf=8938 idx=14 "式符「飛翔晴明 -Easy-」"
end   sf=11528 idx=14 failed=false capturing=true cap=560210 graze=1165120
begin sf=13782 idx=18 "天符「天仙鳴動 -Easy-」"
end   sf=16871 idx=18 failed=false capturing=true cap=688420 graze=2708680
begin sf=16881 idx=22 "仙符「屍解永遠 -Easy-」"
end   sf=18491 idx=22 failed=false capturing=true cap=1332320 graze=251780
```

Stage 2 score-category breakdown from `TH07_TRACE_SCORE=1` (raw units):

```
border_break      12,717,000
cherry             1,650,000
clear_bonus        2,116,300
damage               274,670
graze              2,226,000
kill                 543,590
point             39,393,420
point_bullet       1,153,750
spell              8,430,620
stage_clear_bonus  4,867,800
--------------------------------
sum               53,022,160  (expected increment 53,019,200, diff +2,960)
```

Hypotheses for the +2,960 raw score difference (all state fields exact, so
small ordering/timing differences):

- Point items score from current cherry when `cherry > 50,000` (TH07
  `ItemManager.cpp`: below-PoC/auto point item score becomes `cherry -
  cherryStart`), so any frame/order difference in cherry progression can change
  point-item score. Item pool slot ordering reduced diff from +3,420 to +2,960,
  so remaining spawn/collection ordering still matters.
- EndSpellcard (ECL opcode 91) ordering: C++ executes it inline during the ECL
  instruction (`DespawnBullets` then `RemoveAllEnemies` then AddScore); Rust
  defers `despawn_bullets`/score to after the enemy loop, while bonus enemy items
  are flushed inside the loop. That reverses item pool insertion order.
- Border-break score is `cherry * 10`; diff 2,960 is not a multiple of 100, so it
  is not solely a cherry-at-break difference, but could contribute combined
  with another category.
- Spell graze bonus terms are `2500 + (cherry / 1500) * 20`; a single term can be
  non-multiple of 100.
- PointBullet score depends on `graze` total at collection frame
  (`graze / 40 * 10 + 300`).
- Damage score `hurt/5*10` per enemy hit frame can differ if hit distribution
  differs slightly while kill frames stay same.

## Key Stage 2 EX instruction facts

- `sub56`: at t=400, ECL opcode 121 `[1, 0]` => EX1 (`ExInsAliceCurveBullets`)
  with selector 0; this is the last instruction before wait at t=430. Executed in
  Stage 2 at sf=9498, 10018, 10538, 11058. EX1 selector 0 affects all live
  bullets with offsets 2/4/6/8 and draws one RNG float per matching bullet; pool
  slot iteration order is critical.
- `sub64`: EX2 (`ExInsTurnBulletsIntoOtherBullets`) at t=370/374/378/382 (args
  `[2,0..3]`) and t=672..684; executed at sf=14651..14663 and 15413..15425.
- `sub62`, `sub65`, `sub67`: opcode 122 persistent EX0 `[0, 0]` (follow boss 0)
  from t=0, cleared at t=100/60; EX0 trace starts sf=9178.
- `sub66`: persistent EX3 variants at t=295 etc (later Stage 2).
- Stage 2 ECL timeline/op dump can be inspected with `TH07_DUMP_ECL_SUB=2:56`
  (or recreate a temporary Rust example to list subs containing ops 121/122).

## Stage 3 facts

Stage 3 ECL op 121/122 usage:

- `sub28`: t=60 op121 `[4,0]` (EX4 DespawnLargeBulletAndSavePos)
- `sub43`: t=0 op122 `[5,0]` (persistent EX5 CopyMainBossMovement)
- `sub44`: t=90 op121 `[6,0]`, t=180 `[6,1]` (EX6 split/shoot backwards)
- `sub45`: t=50/100/150 op121 `[6,0], [6,1], [6,2]`
- `sub51`, `sub53`, `sub55`, `sub58`: t=0 op122 `[5,0]`
- `sub56`: t=0 op122 `[-1,0]` (clear persistent)

Because Stage 3 heavily uses EX4/5/6 and persistent EX5, remaining EX-ordering
inaccuracies are the prime suspect for Stage 3 bullets diverging and killing the
player at f=11223.

## Remaining known parity gaps (highest priority)

1. **One-shot EX (`ECL_RUN_EX_INS`, opcode 121) is still deferred** until after
   the whole `run_enemy_ecl_from` returns. In C++ it executes immediately during
   instruction dispatch. Needs a pause/early-return mechanism like the existing
   spawn-enemy early return:
   - When opcode 121 is reached, push the request (or return it), advance `pc`,
     and return early BEFORE the postamble (`moveMode`, `shootInterval`,
     interps, `ecl_time++`).
   - Caller flushes pending bullets/items, applies just that EX (with the
     enemies swap), then resumes `run_enemy_ecl_from` with remaining same-frame
     instructions; postamble/time++ must run only once at final exit.
   - `spawn_enemy_now` has its own nested resume loop (around `src/enemy.rs`
     ~1848) that also needs the same pause/EX handling for spawn scripts.
2. **Persistent EX timing** is still slightly late: C++ calls
   `currentContext.func` inside `EclManager::RunEcl` exit after moveMode and
   shootInterval, BEFORE interps and `time++`. Current Rust runs it after
   `update_interps`. Check Stage 2/3 followers' interps; move execution to exact
   point or restructure `run_enemy_ecl_from` to call back into EX.
3. **EndSpellcard (opcode 91) side effects are deferred**. In C++
   `EclManager::EndSpellcard` runs inline: `DespawnBullets(8000,true)` first,
   then `RemoveAllEnemies(8000, score)`, then AddScore/ShowBonus/spellCardsCaptured,
   clears special effects. Rust currently handles clear_non_boss part inside the
   enemy loop and `despawn_bullets`/score after the loop, reversing item order
   and timing. Consider executing the whole EndSpellcard inline in the enemy loop
   (self is now accessible via the enemy-swap pattern).
4. **Item spawn script timing**: C++ `ItemManager::SpawnItem` calls
   `SetAnmIdxAndExecuteScript` immediately (script frame 0 at spawn, possibly
   consuming RNG interleaved with enemy update). Rust defers item sprite first
   tick to `ItemManager::OnUpdate` or post-update sweep. Verify whether item
   spawn ANM scripts consume RNG; if so, tick immediately at spawn.
5. **Pending bullet/item batching granularity**: current flush is after each
   enemy's ECL frame block, not after each spawn instruction. Combined with
   exact inline one-shot EX, spawn ordering during a single ECL frame may still
   differ. Consider flushing at the right instruction boundaries or writing
   directly into pools.
6. **Stage 3 item event lag at f=7701..7756** and earlier Stage 1/2 item event
   bit one-frame transitions: investigate whether these are real 1-frame item
   collection timing differences or replay event indexing/harness artifact.
   Replay recording stores `frameEvents` in `stage.inputs[f].input_key`;
   replay-parity compares observed frame f against `recorded_events[f+1]`.
   In Stage 3, events alternate opposite for ~55 frames and then a real hit
   occurs later at f=11223 (probably EX divergence, not item lag).
7. Check `add_cherry_plus` normalization: Rust normalizes `cherryStart = 0` and
   replay snapshots store normalized values (`ReplayManager.cpp:215-217`,
   `394-399`), so this appears correct. Border activation event frames match
   recordings.

## Useful commands / diagnostics

```bash
# Baseline parity oracle
TH07_HEADLESS=1 TH07_FAST_FRAMES=1 TH07_FAST_BOOT=1 \
  ./target/release/replay-parity --assets /tmp/th07-assets \
  tools/replays/th7_udEaSB.rpy

# Event trace and spell/EX/item traces
TH07_HEADLESS=1 TH07_FAST_FRAMES=1 TH07_FAST_BOOT=1 TH07_TRACE_EVENTS=1 \
  ./target/release/replay-parity --assets /tmp/th07-assets \
  tools/replays/th7_udEaSB.rpy > /tmp/opencode/new.txt 2>&1

TH07_TRACE_SPELLS=1 TH07_TRACE_EX=1 TH07_TRACE_ITEMS=1
TH07_TRACE_FRAMES=100..110   # also prints obs/rec event and RNG state
TH07_TRACE_SCORE=1           # temporary category trace; sum with awk

# Sum score trace categories for a stage section (markers are printed at the
# transition OUT of a stage; adjust sec name accordingly):
awk -F'\t' '/stage-end S1/{sec="S2"; next} /stage-end S2/{sec="S3"; next} \
  /^SCORE\t/{if(sec!="") sum[sec"\t"$2]+=$3} END{for(k in sum) print k,sum[k]}' file
```

Other useful reference paths:

- `/tmp/cirno-th07/src/enemy.cpp`, `enemyscript.cpp`, `bullet.cpp`,
  `gamemanager.cpp`, `replay.cpp`
- `/tmp/opencode/some100-th07/src/th07/EnemyEclInstr.cpp`,
  `EclManager.cpp`, `BulletManager.cpp`, `ItemManager.cpp`, `ReplayManager.cpp`
- `/tmp/opencode/n0zo-th07` third reference
- Saved diagnostics: `/tmp/opencode/item_base.txt`, `/tmp/opencode/score_base.txt`,
  `/tmp/opencode/slot_base.txt`, `/tmp/opencode/slot_base_sp.txt`, etc.

## Suggested next steps

1. Implement exact inline one-shot EX (pause/resume at opcode 121) and exact
   persistent EX placement; handle nested `spawn_enemy_now` resume path.
2. Re-run `th7_udEaSB.rpy` baseline. Check whether Stage 2 +2,960 raw score
   disappears and Stage 3 stabilizes.
3. If Stage 2 score delta remains, make EndSpellcard inline (item ordering) and
   immediately tick item spawn scripts; compare point/spell/border/damage score
   categories and event bit diffs.
4. Once EaSB passes, run all corpus replays (`replay-parity` without a path),
   fix remaining stage-specific issues, update ledgers if needed.
5. Strip or keep useful env-gated diagnostics cleanly; remove temporary
   `TH07_TRACE_SCORE` tags if not wanted; run full verification commands from
   AGENTS.md; commit on `main` in English; do not push.
