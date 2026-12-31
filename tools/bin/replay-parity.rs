//! Headless TH07 v1.00b Replay Parity Oracle.
//!
//! Plays real `.rpy` (`T7RP`) replay recordings through the live `th07-rs`
//! engine (`Supervisor::tick`) without any window or GPU rasterizer, verifying
//! 1:1 behavioral parity against the original game:
//! - Every recorded stage is played in order to natural completion.
//! - Every stage ends with the exact recorded score (`ReplayStage::score`).
//! - The final score matches `ReplayData::score`.
//! - No desync, early game-over, or frame-limit timeout occurs.
//!
//! Usage:
//!   cargo run --release --bin replay-parity -- --assets <DIR> [--dir <REPLAYS_DIR>] [REPLAY.rpy ...]

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::panic)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use th07::app::{Supervisor, SupervisorState};
use th07::assets::{init_assets, AssetIndex};
use th07::gamemanager::Difficulty;
use th07::replay::{parse_replay, ReplayController};

const MAX_FRAMES_PER_REPLAY: u64 = 400_000;

#[derive(Clone, Debug)]
struct ExpectedStage {
    stage_num: i32, // 1..=6, 7 Extra, 8 Phantasm
    expected_end_score: u64,
    expected_frames: usize,
    initial_seed: u16,
    recorded_events: Vec<u16>,
    recorded_inputs: Vec<u16>,
}

#[derive(Clone, Debug)]
struct ReplayPlan {
    raw_bytes: Vec<u8>,
    difficulty: u8,
    shot_type: u8,
    final_score: u64,
    stages: Vec<ExpectedStage>,
}

#[derive(Clone, Debug)]
struct ObservedStage {
    stage_num: i32,
    end_score: u64,
    frames: u64,
    lives: i32,
    bombs: i32,
    power: i32,
    graze: i32,
    cherry: i32,
    rng_seed: u16,
    rng_count: u32,
}

fn parse_replay_plan(path: &Path) -> Result<ReplayPlan, String> {
    let raw_bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let bundle = parse_replay(&raw_bytes)?;
    let difficulty = Difficulty::ALL
        .get(bundle.data.difficulty as usize)
        .copied()
        .unwrap_or(Difficulty::Normal);

    let mut stages = Vec::new();
    for (slot, stage_opt) in bundle.stages.iter().enumerate() {
        let Some(stage) = stage_opt.as_deref() else {
            continue;
        };
        let stage_num = ReplayController::stage_num_from_slot(slot, difficulty);
        stages.push(ExpectedStage {
            stage_num,
            expected_end_score: u64::from(stage.score),
            expected_frames: stage.inputs.len(),
            initial_seed: stage.stage_rng_seed as u16,
            recorded_events: stage.inputs.iter().map(|i| i.input_key).collect(),
            recorded_inputs: stage.inputs.iter().map(|i| i.frame_num).collect(),
        });
    }
    if stages.is_empty() {
        return Err(format!("{}: replay contains 0 stages", path.display()));
    }

    Ok(ReplayPlan {
        raw_bytes,
        difficulty: bundle.data.difficulty,
        shot_type: bundle.data.shot_type,
        final_score: u64::from(bundle.data.score.max(0) as u32),
        stages,
    })
}

fn run_single_replay(plan: &ReplayPlan) -> Result<Vec<ObservedStage>, String> {
    let mut sup = Supervisor::new();
    sup.config.music_mode = 0; // Off
    sup.config.play_sounds = 0;
    sup.config.frameskip_config = 0;
    sup.config.slow_mode = 0;
    sup.start_replay_bytes(&plan.raw_bytes)?;
    if std::env::var_os("TH07_TRACE_ITEMS").is_some() {
        eprintln!("  [sht] {:?}", sup.player.sht_header);
    }
    if std::env::var_os("TH07_DUMP_SHT").is_some() {
        for (label, file) in [("unfocused", &sup.player.sht), ("focused", &sup.player.sht_focus)] {
            if let Some(file) = file {
                eprintln!("=== SHT {label} levels={} ===", file.levels.len());
                for (li, level) in file.levels.iter().enumerate() {
                    eprintln!("  level[{li}] maxPower={} entries={}", level.required_power, level.entries.len());
                    for (ei, e) in level.entries.iter().enumerate() {
                        eprintln!("    [{ei}] {:?}", e);
                    }
                }
            }
        }
    }

    let trace_stage: Option<i32> = env::var("TH07_TRACE_STAGE")
        .ok()
        .and_then(|v| v.parse().ok());
    if let Ok(tl_str) = env::var("TH07_DUMP_TIMELINE")
        && let Some(ecl) = sup.combat.as_ref().and_then(|c| c.ecl.as_ref())
    {
        for tok in tl_str.split(',') {
            if let Ok(ti) = tok.trim().parse::<usize>()
                && let Some(tl) = ecl.timelines.get(ti)
            {
                eprintln!("=== ECL timeline {ti} ({} instrs) ===", tl.len());
                for (ii, ins) in tl.iter().enumerate() {
                    eprintln!(
                        "  [{ii:03}] t={:4} op={:2} arg0={:3} size={:3} args_f={:?} args_i={:?}",
                        ins.time,
                        ins.opcode,
                        ins.arg0,
                        ins.size,
                        (0..ins.args.len() / 4)
                            .map(|k| ins.arg_f32(k))
                            .collect::<Vec<_>>(),
                        (0..ins.args.len() / 4)
                            .map(|k| ins.arg_i32(k))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }
    if let Ok(sub_str) = env::var("TH07_DUMP_SUB")
        && let Some(ecl) = sup.combat.as_ref().and_then(|c| c.ecl.as_ref())
    {
        for tok in sub_str.split(',') {
            if let Ok(sid) = tok.trim().parse::<usize>()
                && let Some(sub) = ecl.subs.get(sid)
            {
                eprintln!("=== ECL sub {sid} ({} instrs) ===", sub.len());
                for (ii, ins) in sub.iter().enumerate() {
                    eprintln!(
                        "  [{ii:02}] t={:4} id={:3} diff=0x{:02x} pmask=0x{:02x} args_i={:?}",
                        ins.time,
                        ins.id,
                        ins.difficulty_mask,
                        ins.param_mask,
                        (0..ins.args.len() / 4)
                            .map(|k| ins.arg_i32(k))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }
    let trace_events_offset: Option<usize> = env::var("TH07_TRACE_EVENTS").ok().map(|v| {
        if v == "0" {
            0
        } else {
            1
        }
    });
    let trace_events = trace_events_offset.is_some();
    let parsed_bundle = if trace_events {
        parse_replay(&plan.raw_bytes).ok()
    } else {
        None
    };
    if let Some(bundle) = parsed_bundle.as_ref()
        && let Some(st0) = bundle.stages.iter().flatten().next()
    {
        let first_in: Vec<u16> = st0.inputs.iter().take(4).map(|i| i.frame_num).collect();
        let first_ev: Vec<u16> = st0.inputs.iter().take(4).map(|i| i.input_key).collect();
        eprintln!(
            "  [hdr] shot={} diff={} slow_mode={} shot_slow={} fx_qual={} fskip={} in0..4={first_in:?} ev0..4={first_ev:?}",
            bundle.data.shot_type,
            bundle.data.difficulty,
            bundle.data.cfg.slow_mode,
            bundle.data.cfg.shot_slow,
            bundle.data.cfg.effect_quality,
            bundle.data.cfg.frameskip_config,
        );
    }
    let trace_frame_range: Option<(u64, u64)> = env::var("TH07_TRACE_FRAMES").ok().and_then(|s| {
        let (a, b) = s.split_once("..")?;
        Some((a.parse().ok()?, b.parse().ok()?))
    });
    let mut event_diffs_printed = 0usize;

    let mut observed: Vec<ObservedStage> = Vec::new();
    let mut active_stage: i32 = sup.game.stage;
    let mut stage_frames: u64 = 0;
    let mut last_score = sup.game.score;
    let mut last_lives = sup.game.lives;
    let mut last_bombs = sup.game.bombs;
    let mut last_power = sup.game.power;
    let mut last_graze = sup.game.graze;
    let mut last_cherry = sup.game.cherry;
    let mut last_cherry_plus = sup.game.cherry_plus;
    let mut last_spellcards = sup.game.spell_cards_captured;
    let mut last_point_items = sup.game.point_items;
    let mut last_extends = sup.game.extends_from_points;
    let mut last_cherry_max = sup.game.cherry_max;
    let mut finished_naturally = false;
    let dump_ecl_spec: Option<(i32, usize)> = std::env::var("TH07_DUMP_ECL_SUB")
        .ok()
        .and_then(|s| {
            if let Some((st, sub)) = s.split_once(':') {
                Some((st.parse().ok()?, sub.parse().ok()?))
            } else {
                Some((1, s.parse().ok()?))
            }
        });
    let mut dumped_ecl = false;
    let dump_ecl_now = |sup: &Supervisor, target_stage: i32, sub_id: usize| {
        if sup.game.stage == target_stage
            && let Some(combat) = sup.combat.as_ref()
            && let Some(ecl) = combat.ecl.as_ref()
            && let Some(sub) = ecl.subs.get(sub_id)
        {
            eprintln!("  [ecl-dump S{target_stage}] sub {sub_id} ({} instrs)", sub.len());
            for ins in sub {
                let argc = ins.args.len() / 4;
                let args: Vec<i32> = (0..argc).map(|k| ins.arg_i32(k)).collect();
                eprintln!(
                    "    t={:3} op={:3} diff=0x{:02x} mask=0x{:02x} args={args:?}",
                    ins.time, ins.id, ins.difficulty_mask, ins.param_mask
                );
            }
            return true;
        }
        false
    };
    if let Some((st, sub_id)) = dump_ecl_spec {
        dumped_ecl = dump_ecl_now(&sup, st, sub_id);
    }
    let dump_anm_spec: Option<(String, u32)> = std::env::var("TH07_DUMP_ANM_SCRIPT")
        .ok()
        .and_then(|s| {
            let (name, sid) = s.split_once(':')?;
            Some((name.to_owned(), sid.parse().ok()?))
        });
    let mut dumped_anm = false;
    let dump_anm_now = |anm_name: &str, sid: u32| -> bool {
        if let Ok(anm) = th07::spriteengine::global_anm().lock()
            && let Some(loaded) = anm.get(anm_name)
        {
            let base = loaded.script_sprite_offsets.get(&sid).copied().unwrap_or(0);
            let sp_dims: Vec<(i32, f32, f32)> = loaded
                .sprites
                .iter()
                .map(|(&k, v)| (k, v.width, v.height))
                .collect();
            eprintln!("  [anm-dump] {anm_name} script {sid} sprite_base={base} sprites={sp_dims:?}");
            if let Some(instrs) = loaded.scripts.get(&sid) {
                for ins in instrs {
                    let argc = ins.args.len() / 4;
                    let args: Vec<i32> = (0..argc).map(|k| ins.arg_i32(k)).collect();
                    eprintln!("    off={:3} t={:3} op={:2} fl=0x{:x} args={args:?}", ins.offset, ins.time, ins.opcode, ins.flags);
                }
            } else {
                eprintln!("    <script {sid} not found; scripts={:?}>", loaded.scripts.keys().collect::<std::collections::BTreeSet<_>>());
            }
            return true;
        }
        false
    };
    if let Some((ref name, sid)) = dump_anm_spec {
        dumped_anm = dump_anm_now(name, sid);
    }

    for _step in 0..MAX_FRAMES_PER_REPLAY {
        sup.tick(0);

        if sup.state == SupervisorState::InGame {
            let stage_now = sup.game.stage;
            if stage_now != active_stage {
                let (rng_seed, rng_count) = th07::core::global::with_rng(|r| {
                    (r.get_seed(), r.get_generated())
                });
                if trace_events {
                    eprintln!(
                        "  [stage-end S{active_stage}] spellcards={} point_items={} extends={} cherry={} cherry_max={} cherry_plus={} bombs={} lives={} power={} graze={} score={}",
                        last_spellcards,
                        last_point_items,
                        last_extends,
                        last_cherry,
                        last_cherry_max,
                        last_cherry_plus,
                        last_bombs,
                        last_lives,
                        last_power,
                        last_graze,
                        last_score
                    );
                    if let Some(next_rec) = parsed_bundle
                        .as_ref()
                        .and_then(|b| b.stages.get(active_stage as usize))
                        .and_then(|s| s.as_ref())
                    {
                        eprintln!(
                            "  [rec-hdr   S{}] spellcards={} point_items={} extends={} cherry={} cherry_max={} cherry_plus={} bombs={} lives={} power={} graze={} rank={} pcombo={} score={}",
                            active_stage + 1,
                            next_rec.spell_cards_captured,
                            next_rec.point_items_collected_for_extend,
                            next_rec.extends_from_point_items,
                            next_rec.cherry,
                            next_rec.cherry_max,
                            next_rec.cherry_plus,
                            next_rec.bombs_remaining,
                            next_rec.lives_remaining,
                            next_rec.current_power,
                            next_rec.graze_in_total,
                            next_rec.rank,
                            next_rec.power_item_count_for_score,
                            next_rec.score * 10
                        );
                    }
                }
                observed.push(ObservedStage {
                    stage_num: active_stage,
                    end_score: last_score,
                    frames: stage_frames,
                    lives: last_lives,
                    bombs: last_bombs,
                    power: last_power,
                    graze: last_graze,
                    cherry: last_cherry,
                    rng_seed,
                    rng_count,
                });
                active_stage = stage_now;
                stage_frames = 0;
                if !dumped_ecl && let Some((st, sub_id)) = dump_ecl_spec {
                    dumped_ecl = dump_ecl_now(&sup, st, sub_id);
                }
                if !dumped_anm && let Some((ref name, sid)) = dump_anm_spec {
                    dumped_anm = dump_anm_now(name, sid);
                }
                continue;
            } else {
                stage_frames += 1;
            }
            if let Some((lo, hi)) = trace_frame_range
                && trace_stage.is_none_or(|s| s == stage_now)
            {
                let f = stage_frames.saturating_sub(1);
                if (lo..=hi).contains(&f) {
                    let enemies_desc: String = sup
                        .combat
                        .as_ref()
                        .map(|c| {
                            c.enemies
                                .iter()
                                .filter(|e| e.active)
                                .map(|e| {
                                    format!(
                                        "(sub={:?} pos=({:.2},{:.2}) v=({:.2},{:.2}) hp={} hb=({:.1},{:.1}) t={} h={} i={} s={} sc={} sp={})",
                                        e.sub_id, e.x, e.y, e.vx, e.vy, e.hp, e.hitbox[0], e.hitbox[1], e.ecl_time,
                                        u8::from(e.hidden), u8::from(e.is_in_bounds), u8::from(e.stays_offscreen),
                                        e.vm.script_id, e.vm.active_sprite_id
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_default();
                    let rec_ev = plan
                        .stages
                        .get(observed.len())
                        .and_then(|s| s.recorded_events.get(f as usize + 1).copied())
                        .unwrap_or(0);
                    let (rng_seed, rng_count) = th07::core::global::with_rng(|r| {
                        (r.get_seed(), r.get_generated())
                    });
                    let fx_active = th07::effect::global_effects()
                        .lock()
                        .map_or(0, |fx| fx.active_effects);
                    let pb_s1 = sup.player.bullets.iter().filter(|b| b.bullet_state == 1).count();
                    let pb_s2 = sup.player.bullets.iter().filter(|b| b.bullet_state == 2).count();
                    let pbullets_desc: String = format!(
                        "{}({}+{}) {}",
                        sup.player.bullets.len(),
                        pb_s1,
                        pb_s2,
                        sup.player
                            .bullets
                            .iter()
                            .filter(|b| b.bullet_state == 1 || (b.bullet_state == 2 && b.bullet_state2 == 3))
                            .take(32)
                            .map(|b| {
                                format!(
                                    "(s{} t{} vt{} {:.1},{:.1} hb={:.0}x{:.0} d={})",
                                    b.bullet_state, b.timer, b.vm.time, b.x, b.y, b.hitbox_size[0], b.hitbox_size[1], b.damage
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    );
                    let items_desc: String = sup
                        .combat
                        .as_ref()
                        .map(|c| {
                            let mut active: Vec<_> = c
                                .items
                                .iter()
                                .filter(|it| it.active)
                                .map(|it| {
                                    let d = ((it.x - sup.player.x).powi(2)
                                        + (it.y - sup.player.y).powi(2))
                                    .sqrt();
                                    (d, it.kind, it.state, it.x, it.y, it.timer)
                                })
                                .collect();
                            active.sort_by(|a, b| a.0.total_cmp(&b.0));
                            let total = active.len();
                            let top: String = active
                                .into_iter()
                                .take(5)
                                .map(|(d, k, s, x, y, t)| {
                                    format!("({k:?}/{s:?} d={d:.1} ({x:.1},{y:.1}) t={t})")
                                })
                                .collect::<Vec<_>>()
                                .join(" ");
                            format!("{total}:[{top}]")
                        })
                        .unwrap_or_default();
                    let ebullets_desc: String = sup
                        .combat
                        .as_ref()
                        .map(|c| {
                            let mut active: Vec<_> = c
                                .bullets
                                .iter()
                                .filter(|b| b.active)
                                .map(|b| {
                                    let d = ((b.x - sup.player.x).powi(2)
                                        + (b.y - sup.player.y).powi(2))
                                    .sqrt();
                                    (d, b.bullet_type, b.x, b.y, b.vx, b.vy, b.ex_flags, b.timer2)
                                })
                                .collect();
                            active.sort_by(|a, b| a.0.total_cmp(&b.0));
                            let total = active.len();
                            let top: String = active
                                .into_iter()
                                .take(3)
                                .map(|(d, bt, x, y, vx, vy, ex, t)| {
                                    format!("(t{bt} d={d:.1} ({x:.1},{y:.1}) v=({vx:.2},{vy:.2}) ex=0x{ex:x} t={t})")
                                })
                                .collect::<Vec<_>>()
                                .join(" ");
                            format!("{total}:[{top}]")
                        })
                        .unwrap_or_default();
                    let lasers_desc = sup
                        .combat
                        .as_ref()
                        .map(|c| {
                            c.lasers
                                .iter()
                                .enumerate()
                                .filter(|(_, l)| l.active)
                                .map(|(i, l)| {
                                    format!(
                                        "(#{i} id={} st={:?} ({:.1},{:.1}) a={:.3} so={:.1} eo={:.1} w={:.1} t={})",
                                        l.id, l.state, l.x, l.y, l.angle, l.start_offset, l.end_offset, l.width, l.timer
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .unwrap_or_default();
                    eprintln!(
                        "  [f={f}] in=0x{:04x} app=0x{:04x} p=({:.2},{:.2}) ev=0x{:04x}/rec[f+1]=0x{:04x} tl={} fx={} rng=0x{rng_seed:04x}#{rng_count} eb={ebullets_desc} lasers=[{lasers_desc}] items={items_desc} pb=[{pbullets_desc}] enemies=[{enemies_desc}]",
                        plan.stages
                            .get(observed.len())
                            .and_then(|s| s.recorded_inputs.get(f as usize))
                            .copied()
                            .unwrap_or(0),
                        sup.prev_game_input,
                        sup.player.x,
                        sup.player.y,
                        sup.game.last_replay_event_flags,
                        rec_ev,
                        sup.combat.as_ref().map_or(0, |c| c.timeline_time),
                        fx_active,
                    );
                }
            }
            if let Some(ev_off) = trace_events_offset
                && event_diffs_printed < 100000
            {
                let stage_idx = observed.len();
                if let Some(exp_stage) = plan.stages.get(stage_idx) {
                    let f = (stage_frames as usize).saturating_sub(1);
                    let obs_ev = sup.game.last_replay_event_flags;
                    // Vanilla TH07 records frame `f`'s events in `frames[f + 1].events`;
                    // vpatch-recorded replays store them in `frames[f].events`.
                    let rec_ev = exp_stage.recorded_events.get(f + ev_off).copied().unwrap_or(0);
                    let rec_ev_other = exp_stage
                        .recorded_events
                        .get(f + (1 - ev_off))
                        .copied()
                        .unwrap_or(0);
                    if obs_ev != rec_ev {
                        event_diffs_printed += 1;
                        let (rng_seed, rng_count) = th07::core::global::with_rng(|r| {
                            (r.get_seed(), r.get_generated())
                        });
                        eprintln!(
                            "  [ev-diff S{stage_now} f={f}] obs=0x{obs_ev:04x} rec[f+{ev_off}]=0x{rec_ev:04x} other=0x{rec_ev_other:04x} pos=({:.2},{:.2}) score={} power={} cherry={} rng=0x{rng_seed:04x}#{rng_count}",
                            sup.player.x,
                            sup.player.y,
                            sup.game.score / 10,
                            sup.game.power,
                            sup.game.cherry,
                        );
                    }
                }
            }
            if trace_stage == Some(stage_now)
                && (sup.game.lives != last_lives
                    || sup.game.bombs != last_bombs
                    || stage_frames <= 5)
            {
                let (rng_seed, rng_count) = th07::core::global::with_rng(|r| {
                    (r.get_seed(), r.get_generated())
                });
                eprintln!(
                    "  [trace S{stage_now} f={stage_frames}] score={} lives={} bombs={} power={} pos=({:.4},{:.4}) pstate={:?} rng=0x{rng_seed:04x}#{rng_count}",
                    sup.game.score,
                    sup.game.lives,
                    sup.game.bombs,
                    sup.game.power,
                    sup.player.x,
                    sup.player.y,
                    sup.player.player_state,
                );
            }
            last_score = sup.game.score;
            last_lives = sup.game.lives;
            last_bombs = sup.game.bombs;
            last_power = sup.game.power;
            last_graze = sup.game.graze;
            last_cherry = sup.game.cherry;
            last_cherry_plus = sup.game.cherry_plus;
            last_spellcards = sup.game.spell_cards_captured;
            last_point_items = sup.game.point_items;
            last_extends = sup.game.extends_from_points;
            last_cherry_max = sup.game.cherry_max;
        } else {
            let (rng_seed, rng_count) =
                th07::core::global::with_rng(|r| (r.get_seed(), r.get_generated()));
            observed.push(ObservedStage {
                stage_num: active_stage,
                end_score: last_score,
                frames: stage_frames,
                lives: last_lives,
                bombs: last_bombs,
                power: last_power,
                graze: last_graze,
                cherry: last_cherry,
                rng_seed,
                rng_count,
            });
            finished_naturally = true;
            break;
        }
    }

    if !finished_naturally {
        return Err(format!(
            "did not finish naturally within {MAX_FRAMES_PER_REPLAY} frames (stages observed: {}, last score: {last_score})",
            observed.len()
        ));
    }

    Ok(observed)
}

fn verify_plan(plan: &ReplayPlan, observed: &[ObservedStage]) -> Result<(), String> {
    if observed.len() != plan.stages.len() {
        return Err(format!(
            "stage count mismatch: expected {} stages, played {} (last observed: {:?})",
            plan.stages.len(),
            observed.len(),
            observed.last()
        ));
    }
    for (exp, obs) in plan.stages.iter().zip(observed.iter()) {
        if obs.stage_num != exp.stage_num {
            return Err(format!(
                "stage order mismatch: expected Stage {}, got Stage {}",
                exp.stage_num, obs.stage_num
            ));
        }
        let obs_score_tens = obs.end_score / 10;
        if obs_score_tens != exp.expected_end_score {
            let diff = obs_score_tens as i64 - exp.expected_end_score as i64;
            return Err(format!(
                "Stage {} DESYNC: expected end score {}, got {} (diff {diff:+}, frames={}, rec_inputs={}, lives={}, bombs={}, power={}, graze={}, cherry={}, init_seed=0x{:04x}, rng=0x{:04x}#{})",
                exp.stage_num,
                exp.expected_end_score,
                obs_score_tens,
                obs.frames,
                exp.expected_frames,
                obs.lives,
                obs.bombs,
                obs.power,
                obs.graze,
                obs.cherry,
                exp.initial_seed,
                obs.rng_seed,
                obs.rng_count,
            ));
        }
    }
    if let Some(last) = observed.last()
        && last.end_score / 10 != plan.final_score
    {
        return Err(format!(
            "final score mismatch: expected {}, got {} (diff={}, shot={})",
            plan.final_score, last.end_score / 10, plan.difficulty, plan.shot_type
        ));
    }
    Ok(())
}

fn collect_replays(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("rpy"))
        {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

fn main() -> ExitCode {
    let mut assets_dir: Option<PathBuf> = None;
    let mut replays: Vec<PathBuf> = Vec::new();

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--assets" => {
                let Some(val) = args.next() else {
                    eprintln!("error: --assets requires a directory");
                    return ExitCode::from(2);
                };
                assets_dir = Some(PathBuf::from(val));
            }
            "--dir" => {
                let Some(val) = args.next() else {
                    eprintln!("error: --dir requires a directory");
                    return ExitCode::from(2);
                };
                match collect_replays(Path::new(&val)) {
                    Ok(mut list) => replays.append(&mut list),
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                }
            }
            "-h" | "--help" => {
                println!(
                    "Usage: replay-parity --assets <ASSETS_DIR> [--dir <REPLAY_DIR>] [REPLAY.rpy ...]\n\
                     When no replay files or --dir are passed, defaults to tools/replays/."
                );
                return ExitCode::SUCCESS;
            }
            other => replays.push(PathBuf::from(other)),
        }
    }

    let Some(assets_dir) = assets_dir else {
        eprintln!("error: --assets <DIR> is required");
        return ExitCode::from(2);
    };
    let index = AssetIndex::scan(&assets_dir);
    if !index.has_required_archives() {
        eprintln!(
            "error: {} does not contain Th07.dat",
            assets_dir.display()
        );
        return ExitCode::from(2);
    }
    if let Err(err) = init_assets(index) {
        eprintln!("error: failed to initialize assets: {err}");
        return ExitCode::from(2);
    }

    if replays.is_empty() {
        let default_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/replays");
        if default_dir.is_dir() {
            match collect_replays(&default_dir) {
                Ok(mut list) => replays.append(&mut list),
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(2);
                }
            }
        }
    }
    if replays.is_empty() {
        eprintln!("error: pass at least one .rpy file or --dir <REPLAY_DIR>");
        return ExitCode::from(2);
    }

    let mut passed = 0usize;
    let total = replays.len();

    for path in &replays {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let plan = match parse_replay_plan(path) {
            Ok(plan) => plan,
            Err(err) => {
                eprintln!("[FAIL] {name}: {err}");
                continue;
            }
        };
        match run_single_replay(&plan) {
            Ok(observed) => match verify_plan(&plan, &observed) {
                Ok(()) => {
                    passed += 1;
                    println!(
                        "[PASS] {name}: {} stage(s), exact score {}",
                        observed.len(),
                        plan.final_score,
                    );
                }
                Err(err) => {
                    eprintln!("[FAIL] {name}: {err}");
                    for (idx, obs) in observed.iter().enumerate() {
                        let exp_score = plan
                            .stages
                            .get(idx)
                            .map_or(0, |s| s.expected_end_score);
                        let exp_frames = plan.stages.get(idx).map_or(0, |s| s.expected_frames);
                        eprintln!(
                            "       Stage {}: score={} (exp {}) frames={} (rec {}) lives={} bombs={} power={} graze={} cherry={} rng=0x{:04x}#{}",
                            obs.stage_num,
                            obs.end_score / 10,
                            exp_score,
                            obs.frames,
                            exp_frames,
                            obs.lives,
                            obs.bombs,
                            obs.power,
                            obs.graze,
                            obs.cherry,
                            obs.rng_seed,
                            obs.rng_count,
                        );
                    }
                }
            },
            Err(err) => {
                eprintln!("[FAIL] {name}: {err}");
            }
        }
    }

    println!("Replay parity summary: {passed} / {total} passed");
    if passed == total {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
