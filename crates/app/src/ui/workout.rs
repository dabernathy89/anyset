//! Workout Execution HUD — Warm-up, Active Set (Sequential / Superset),
//! Signal Teal Long Rest, Solar Yellow Short Pause, Stretch, and Summary.

use std::collections::BTreeMap;

use anyset_domain::ExecutionMode;
use anyset_engine::{BlockRole, TempoPhases, parse_tempo_cue};
use rune::text::Icon;
use rune::{Color, Cx, El, ScrollSpec, Tx, col, el, icon, row, text};

use crate::app::{
    ActiveBlock, ActiveWorkout, Overlay, State, WorkoutPhase, execution_mode_badge, format_lb,
    format_mmss, is_conditioning_mode, load_unit_label, short_unit_label, split_label,
};
use crate::assets::exercise_fallback_code;
use crate::theme::{
    BG_CANVAS, BG_KEYCAP, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, ICON_EDIT, ICON_INFO, ICON_SWAP,
    ICON_TEMPO_DOWN, ICON_TEMPO_HOLD, ICON_TEMPO_UP, KEYCAP_LIP, SAFETY_ORANGE, SIGNAL_TEAL,
    SOLAR_YELLOW, STATE_READY, SUPERSET_VIOLET, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
    header_keycap, icon_keycap, keycap, mono, primary_cta, recessed_well, sans, segmented_rail,
    start_peak_faceplate,
};

fn schedule_second_tick(cx: &mut Cx<State>, now_ms: i64) {
    let next_sec_ms = ((now_ms / 1000) + 1) * 1000;
    cx.wake_at_unix(next_sec_ms);
}

fn session_bar(_s: &State, active: &ActiveWorkout, now_ms: i64) -> El {
    let elapsed_sec = ((now_ms - active.started_at_ms) / 1000).max(0);
    let est_rem_min: i64 = active
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.completed)
        .map(|(i, b)| {
            let rem_sets = if i == active.block_idx {
                b.total_rounds
                    .saturating_sub(b.current_round.saturating_sub(1))
            } else {
                b.total_rounds
            } as f32;
            let sec_per_set = 45.0 * (b.slots.len() as f32) + (b.rest_between_sets_sec as f32);
            let warmup_sec = (b.remaining_warmup_sets() as f32) * 55.0;
            ((rem_sets * sec_per_set + warmup_sec) / 60.0).ceil() as i64
        })
        .sum::<i64>()
        .max(1);
    let cur_blk = (active.block_idx + 1).min(active.blocks.len().max(1));
    let total_blk = active.blocks.len().max(1);

    let status_slot = if active.phase == WorkoutPhase::ActiveSet {
        if let Some(since_ms) = active.rest_overrun_since_ms {
            let over_sec = ((now_ms - since_ms) / 1000).max(0);
            el().key("session_overrun_pill")
                .px(6.0)
                .py(2.0)
                .radius(4.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(TEXT_PRIMARY))
                .child(
                    text(format!("+{}", format_mmss(over_sec)))
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
        } else {
            text(format!("~{est_rem_min}m"))
                .font(mono(12.0, 600.0))
                .color(Color::srgb(TEXT_PRIMARY))
        }
    } else {
        text(format!("~{est_rem_min}m"))
            .font(mono(13.0, 600.0))
            .color(Color::srgb(TEXT_PRIMARY))
    };

    row()
        .key("session_bar")
        .w_full()
        .h(48.0)
        .justify_between()
        .items_center()
        .gap(6.0)
        .pb(4.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            el().key("workout_back_today_btn")
                .role("button")
                .label("Return to Today")
                .focusable(true)
                .px(10.0)
                .h(44.0)
                .radius(6.0)
                .fill(Color::srgb(BG_KEYCAP))
                .border_sides([1.0, 1.0, 2.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.return_to_today_keeping_session(now_ms, tx);
                })
                .child(
                    text("← Today")
                        .font(sans(12.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .justify_between()
                .items_center()
                .gap(4.0)
                .px(4.0)
                .child(
                    text(format_mmss(elapsed_sec))
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(format!("Blk {cur_blk}/{total_blk}"))
                        .font(sans(13.0, 600.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(status_slot),
        )
        .child(
            el().key("end_session_btn")
                .role("button")
                .label("End")
                .focusable(true)
                .px(12.0)
                .h(44.0)
                .radius(6.0)
                .fill(Color::srgb(BG_KEYCAP))
                .border_sides([1.0, 1.0, 2.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::ConfirmEndWorkout;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                })
                .child(
                    text("End")
                        .font(sans(12.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                ),
        )
}

fn up_next_dock(s: &State, active: &ActiveWorkout) -> El {
    let cur_blk = active.blocks.get(active.block_idx);
    let (primary_line, secondary_line) = if let Some(blk) = cur_blk {
        let next_block_name = active
            .blocks
            .get(active.block_idx + 1)
            .and_then(|nb| nb.slots.first())
            .and_then(|sl| s.catalog.get(&sl.exercise_id))
            .map(|e| e.name.as_str())
            .unwrap_or(if s.include_stretch && !active.stretch_ids.is_empty() {
                "Post-workout stretch"
            } else {
                "Finish session"
            });

        if active.phase == WorkoutPhase::WarmupSet {
            let slot = blk.slots.get(blk.active_slot);
            let spec = slot.and_then(|sl| s.catalog.get(&sl.exercise_id));
            let unit = short_unit_label(spec);
            let working_summary = if let Some(sl) = slot {
                if sl.display_setting_lb > 0.0 {
                    format!(
                        "NEXT  Set 1 of {} · {} {unit} × {}-{}",
                        blk.total_rounds,
                        format_lb(sl.display_setting_lb),
                        sl.reps_min,
                        sl.reps_max
                    )
                } else {
                    format!("NEXT  Set 1 of {} · {}-{} reps", blk.total_rounds, sl.reps_min, sl.reps_max)
                }
            } else {
                format!("NEXT  Set 1 of {}", blk.total_rounds)
            };
            (
                working_summary,
                format!("Then: {next_block_name} · tap for queue"),
            )
        } else if blk.execution_mode == ExecutionMode::Superset {
            let other_slot = (blk.active_slot + 1) % blk.slots.len().max(1);
            let other_name = blk
                .slots
                .get(other_slot)
                .and_then(|sl| s.catalog.get(&sl.exercise_id))
                .map(|e| e.name.as_str())
                .unwrap_or("Next exercise");
            let lbl = blk.group_label.as_deref().unwrap_or("A");
            (
                format!("NEXT  {lbl}{}: {other_name}", other_slot + 1),
                format!("After superset: {next_block_name} · tap for queue"),
            )
        } else if blk.current_round < blk.total_rounds {
            (
                format!(
                    "NEXT  Set {} of {}, same exercise",
                    blk.current_round + 1,
                    blk.total_rounds
                ),
                format!("Then: {next_block_name} · tap for queue"),
            )
        } else {
            (
                format!("NEXT  {next_block_name}"),
                "Last set of this exercise · tap for queue".to_string(),
            )
        }
    } else {
        ("NEXT  Finish session".into(), "Tap for queue".into())
    };

    row()
        .key("up_next_dock")
        .role("button")
        .label("Up next lookahead")
        .focusable(true)
        .w_full()
        .h(64.0)
        .px(12.0)
        .radius(8.0)
        .fill(Color::srgb(BG_SLAB))
        .border_sides([1.0, 1.0, 2.0, 1.0], Color::srgb(KEYCAP_LIP))
        .justify_between()
        .items_center()
        .on_press(|st: &mut State, tx: &mut Tx| {
            st.overlay = if st.overlay == Overlay::Lookahead {
                Overlay::None
            } else {
                Overlay::Lookahead
            };
            tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
        })
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(primary_line)
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                )
                .child(
                    text(secondary_line)
                        .font(sans(12.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                ),
        )
        .child(
            text("QUEUE ▴")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(SAFETY_ORANGE)),
        )
}

pub fn warmup_screen(s: &State, cx: &mut Cx<State>) -> El {
    let now_ms = cx.unix_ms();
    schedule_second_tick(cx, now_ms);
    let Some(active) = &s.active else {
        return el();
    };
    let drills_len = active.warmup_drills.len();
    let ramps_len = active.warmup_ramp.len();
    let total_steps = drills_len + ramps_len;
    if total_steps == 0 {
        return el();
    }

    let first_main = active
        .blocks
        .iter()
        .find(|b| b.role == BlockRole::Main)
        .or_else(|| active.blocks.first());
    let first_ex = first_main
        .and_then(|b| b.slots.first())
        .and_then(|sl| s.catalog.get(&sl.exercise_id));
    let ex_name = first_ex.map(|e| e.name.as_str()).unwrap_or("Opening Lift");
    let unit = load_unit_label(first_ex);

    let in_mobility = active.warmup_drill_idx < drills_len;
    let current_step_1based = if in_mobility {
        active.warmup_drill_idx + 1
    } else {
        drills_len + active.warmup_idx + 1
    };

    let skip_btn = keycap("skip_warmup_btn", "Skip", false, 48.0).on_press(
        move |st: &mut State, tx: &mut Tx| st.skip_warmup(now_ms, tx),
    );

    if in_mobility {
        let drill = &active.warmup_drills[active.warmup_drill_idx];
        let scale = cx.env().scale;
        let drill_spec = s.catalog.get(&drill.exercise_id);
        let start_img = s
            .assets
            .exercise_start_image(drill_spec, &drill.exercise_id, 180.0, scale);
        let peak_img = s
            .assets
            .exercise_peak_image(drill_spec, &drill.exercise_id, 180.0, scale);
        let fallback_code = exercise_fallback_code(&drill.name);
        let single_position =
            peak_img.is_none() && drill_spec.is_some_and(|e| e.image_peak.is_none());

        // Compact preview of the next up to 3 remaining warm-up items (drills + ramps)
        let mut upcoming = col().w_full().gap(6.0);
        let mut preview_count = 0usize;
        for d in active.warmup_drills.iter().skip(active.warmup_drill_idx + 1) {
            if preview_count >= 3 {
                break;
            }
            preview_count += 1;
            upcoming = upcoming.child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .child(
                        text(d.name.clone())
                            .font(sans(13.0, 600.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    )
                    .child(
                        text(d.prescription.clone())
                            .font(mono(12.0, 600.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    ),
            );
        }
        for (idx, r) in active.warmup_ramp.iter().enumerate() {
            if preview_count >= 3 {
                break;
            }
            preview_count += 1;
            upcoming = upcoming.child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .child(
                        text(format!("Warm-up {}: {ex_name}", idx + 1))
                            .font(sans(13.0, 600.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    )
                    .child(
                        text(format!("{} × {}", format_lb(r.display_setting_lb), r.reps))
                            .font(mono(12.0, 600.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    ),
            );
        }

        let cta_label = if active.warmup_drill_idx + 1 < drills_len {
            "DONE — NEXT DRILL"
        } else if ramps_len > 0 {
            "START WARM-UP SETS"
        } else {
            "START WORKING SETS"
        };

        let mut middle = col()
            .key("warmup_mobility_scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(10.0)
            .scroll(ScrollSpec::default())
            .child(start_peak_faceplate(
                "warmup_drill_illus",
                &drill.name,
                start_img.as_ref(),
                peak_img.as_ref(),
                &fallback_code,
                single_position,
            ))
            .child(
                recessed_well().px(16.0).py(16.0).child(
                    col()
                        .w_full()
                        .gap(8.0)
                        .child(
                            text(drill.prescription.clone())
                                .font(mono(28.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .wrap(),
                        )
                        .child(
                            text(drill.cue.clone())
                                .font(sans(14.0, 400.0))
                                .color(Color::srgb(TEXT_SECONDARY))
                                .wrap(),
                        ),
                ),
            );

        if preview_count > 0 {
            middle = middle.child(
                col()
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(8.0)
                    .radius(8.0)
                    .fill(Color::srgb(BG_SLAB))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .child(
                        text("UP NEXT IN WARM-UP")
                            .font(mono(11.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    )
                    .child(upcoming),
            );
        }

        return col()
            .key("warmup_mobility_screen")
            .on_escape(move |st: &mut State, tx: &mut Tx| {
                st.return_to_today_keeping_session(now_ms, tx);
            })
            .w_full()
            .h_full()
            .gap(10.0)
            .fill(Color::srgb(BG_CANVAS))
            .child(session_bar(s, active, now_ms))
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text("WARM-UP · MOBILITY")
                                    .font(mono(12.0, 700.0))
                                    .color(Color::srgb(SAFETY_ORANGE)),
                            )
                            .child(
                                text(drill.name.clone())
                                    .font(sans(22.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .wrap(),
                            ),
                    )
                    .child(skip_btn),
            )
            .child(
                text(format!("STEP {current_step_1based} OF {total_steps}"))
                    .font(mono(13.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
            )
            .child(segmented_rail(current_step_1based, total_steps, SAFETY_ORANGE))
            .child(middle)
            .child(
                primary_cta("log_warmup_btn", cta_label, false)
                    .on_press(move |st: &mut State, tx: &mut Tx| st.complete_warmup_step(now_ms, tx)),
            );
    }

    let Some(ramp) = active.warmup_ramp.get(active.warmup_idx) else {
        return el();
    };
    let dropped_90_note = first_main
        .and_then(|b| b.slots.first())
        .is_some_and(|sl| sl.reps_min >= 15);

    let mut screen_col = col()
        .key("warmup_ramp_screen")
        .on_escape(move |st: &mut State, tx: &mut Tx| {
            st.return_to_today_keeping_session(now_ms, tx);
        })
        .w_full()
        .h_full()
        .gap(12.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(session_bar(s, active, now_ms))
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(8.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text("WARM-UP · SETS")
                                .font(mono(12.0, 700.0))
                                .color(Color::srgb(SAFETY_ORANGE)),
                        )
                        .child(
                            text(ex_name)
                                .font(sans(22.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .wrap(),
                        ),
                )
                .child(skip_btn),
        )
        .child(
            text(format!(
                "SET {} OF {}  ·  STEP {current_step_1based} OF {total_steps}",
                active.warmup_idx + 1,
                ramps_len
            ))
            .font(mono(13.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(segmented_rail(
            current_step_1based,
            total_steps,
            SAFETY_ORANGE,
        ))
        .child(
            recessed_well().px(16.0).py(20.0).child(
                row()
                    .w_full()
                    .gap(16.0)
                    .child(
                        col()
                            .grow(1.0)
                            .gap(4.0)
                            .child(
                                text(format_lb(ramp.display_setting_lb))
                                    .font(mono(52.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            )
                            .child(
                                text(unit)
                                    .font(mono(13.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .pl(14.0)
                            .gap(4.0)
                            .border_sides([0.0, 0.0, 0.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                            .child(
                                text(format!("{}", ramp.reps))
                                    .font(mono(52.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            )
                            .child(
                                text("REPS · SMOOTH")
                                    .font(mono(13.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    ),
            ),
        );

    if dropped_90_note {
        screen_col = screen_col.child(
            text("90% warm-up set skipped — working sets are already 15+ reps at the equipment cap.")
                .font(sans(13.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    }

    screen_col
        .child(el().grow(1.0))
        .child(
            primary_cta(
                "log_warmup_btn",
                if active.warmup_idx + 1 < ramps_len {
                    format!(
                        "LOG WARM-UP {}  —  {} × {}",
                        active.warmup_idx + 1,
                        format_lb(ramp.display_setting_lb),
                        ramp.reps
                    )
                } else {
                    "START WORKING SETS".to_string()
                },
                false,
            )
            .on_press(move |st: &mut State, tx: &mut Tx| st.complete_warmup_step(now_ms, tx)),
        )
}

pub fn workout_screen(s: &State, cx: &mut Cx<State>) -> El {
    let now_ms = cx.unix_ms();
    schedule_second_tick(cx, now_ms);
    let Some(active) = &s.active else {
        return el();
    };
    let Some(blk) = active.blocks.get(active.block_idx) else {
        return el();
    };

    let body = match active.phase {
        WorkoutPhase::WarmupSet => warmup_set_body(s, active, blk, now_ms),
        WorkoutPhase::ActiveSet => {
            if is_conditioning_mode(blk.execution_mode) {
                conditioning_station_body(s, active, blk, now_ms)
            } else {
                active_set_body(s, active, blk, now_ms)
            }
        }
        WorkoutPhase::LongRest => long_rest_body(s, active, blk, now_ms),
        WorkoutPhase::ShortPause => short_pause_body(s, active, blk, now_ms),
    };

    col()
        .key("workout_screen")
        .on_escape(move |st: &mut State, tx: &mut Tx| {
            st.return_to_today_keeping_session(now_ms, tx);
        })
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(session_bar(s, active, now_ms))
        .child(body)
}

fn warmup_set_body(s: &State, active: &ActiveWorkout, blk: &ActiveBlock, now_ms: i64) -> El {
    let slot_idx = blk.active_slot;
    let Some(slot) = blk.slots.get(slot_idx) else {
        return el();
    };
    let Some((warmup_idx, total_warmups, ramp)) = blk.current_warmup_set() else {
        return active_set_body(s, active, blk, now_ms);
    };
    let spec = s.catalog.get(&slot.exercise_id);
    let ex_name = spec.map(|e| e.name.as_str()).unwrap_or(&slot.exercise_id);
    let unit = load_unit_label(spec);
    let unit_short = short_unit_label(spec);
    let b_idx = active.block_idx;
    let is_superset = blk.execution_mode == ExecutionMode::Superset;

    let header_actions = row()
        .gap(6.0)
        .child(
            icon_keycap("info_btn", &ICON_INFO, "Exercise info", 44.0, 20.0).on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.open_active_exercise_info(tx);
                },
            ),
        )
        .child(
            icon_keycap("swap_btn", &ICON_SWAP, "Swap exercise", 44.0, 20.0).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::Swap {
                        block_idx: b_idx,
                        slot_idx,
                    };
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                },
            ),
        )
        .child(
            header_keycap("skip_block_warmup_btn", "Skip").on_press(
                move |st: &mut State, tx: &mut Tx| st.skip_block_warmup(now_ms, tx),
            ),
        );

    let header = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(8.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("WARM-UP SET")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(SAFETY_ORANGE)),
                )
                .child(
                    text(ex_name)
                        .font(sans(22.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                ),
        )
        .child(header_actions);

    let superset_strip = if is_superset {
        let lbl = blk.group_label.as_deref().unwrap_or("A");
        let mut strip = col()
            .w_full()
            .pl(10.0)
            .py(4.0)
            .gap(4.0)
            .border_sides([0.0, 0.0, 0.0, 3.0], Color::srgb(SUPERSET_VIOLET));
        for (idx, sl) in blk.slots.iter().enumerate() {
            let name = s
                .catalog
                .get(&sl.exercise_id)
                .map(|e| e.name.as_str())
                .unwrap_or(&sl.exercise_id);
            let is_cur = idx == blk.active_slot;
            strip = strip.child(
                text(format!(
                    "{lbl}{}  {}{}",
                    idx + 1,
                    name,
                    if is_cur { "  ◀ WARM-UP" } else { "" }
                ))
                .font(mono(12.0, if is_cur { 700.0 } else { 400.0 }))
                .color(Color::srgb(if is_cur {
                    TEXT_PRIMARY
                } else {
                    TEXT_SECONDARY
                })),
            );
        }
        strip
    } else {
        el().h(0.0)
    };

    let rest_note = if ramp.rest_sec > 0 {
        format!(" · Rest ~{}s after", ramp.rest_sec)
    } else {
        String::new()
    };
    let working_context = format!(
        "Working sets: {}×{}-{} @ {} {unit_short}{rest_note}",
        blk.total_rounds,
        slot.reps_min,
        slot.reps_max,
        format_lb(slot.display_setting_lb)
    );

    let locked = now_ms < active.cta_lock_until_ms;
    let cta_label = if warmup_idx + 1 < total_warmups {
        format!(
            "LOG WARM-UP {}  —  {} × {}",
            warmup_idx + 1,
            format_lb(ramp.display_setting_lb),
            ramp.reps
        )
    } else {
        "START WORKING SETS".to_string()
    };

    col()
        .key("block_warmup_body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(header)
        .child(superset_strip)
        .child(
            text(format!("WARM-UP {} OF {}", warmup_idx + 1, total_warmups))
                .font(sans(18.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
        .child(segmented_rail(
            warmup_idx + 1,
            total_warmups,
            SAFETY_ORANGE,
        ))
        .child(
            recessed_well().px(16.0).py(20.0).child(
                row()
                    .w_full()
                    .gap(16.0)
                    .child(
                        col()
                            .grow(1.0)
                            .gap(4.0)
                            .child(
                                text(format_lb(ramp.display_setting_lb))
                                    .font(mono(52.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            )
                            .child(
                                text(unit)
                                    .font(mono(13.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .pl(14.0)
                            .gap(4.0)
                            .border_sides([0.0, 0.0, 0.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                            .child(
                                text(format!("{}", ramp.reps))
                                    .font(mono(52.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            )
                            .child(
                                text("REPS · SMOOTH")
                                    .font(mono(13.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    ),
            ),
        )
        .child(
            text(working_context)
                .font(mono(12.0, 500.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
        .child(el().grow(1.0))
        .child(
            primary_cta("log_block_warmup_btn", cta_label, locked)
                .on_press(move |st: &mut State, tx: &mut Tx| st.log_block_warmup_set(now_ms, tx)),
        )
        .child(up_next_dock(s, active))
}

fn conditioning_station_body(
    s: &State,
    active: &ActiveWorkout,
    blk: &ActiveBlock,
    now_ms: i64,
) -> El {
    let slot_idx = blk.active_slot;
    let Some(slot) = blk.slots.get(slot_idx) else {
        return el();
    };
    let spec = s.catalog.get(&slot.exercise_id);
    let ex_name = spec.map(|e| e.name.as_str()).unwrap_or(&slot.exercise_id);
    let b_idx = active.block_idx;

    let elapsed_sec = ((now_ms - active.station_started_at_ms) / 1000).max(0);
    let base_mode_tag = execution_mode_badge(blk.execution_mode);
    let mode_tag = if blk.role == BlockRole::CardioFinisher {
        format!("CARDIO FINISHER · {base_mode_tag}")
    } else {
        base_mode_tag.to_string()
    };
    let counter_label = format!("STATION {} OF {}", blk.current_round, blk.total_rounds);

    // Compute live projected pace (/500m for SkiErg/RowErg, /km for Run/Sled)
    let is_erg = spec.is_some_and(|e| matches!(e.primary_equipment.as_str(), "ski_erg" | "rower"));
    let pace_text = if active.input_distance_m > 0.0 && elapsed_sec > 0 {
        let unit_dist = if is_erg { 500.0 } else { 1000.0 };
        let sec_per_unit = ((elapsed_sec as f32) * (unit_dist / active.input_distance_m)).round() as i64;
        format!(
            "{} {}",
            format_mmss(sec_per_unit),
            if is_erg { "/500m" } else { "/km" }
        )
    } else if active.input_distance_m > 0.0 {
        format!("{}m target", format_lb(active.input_distance_m))
    } else {
        format!("RPE {:.1}", active.input_rpe)
    };

    let mut header_actions = row()
        .gap(6.0)
        .child(
            icon_keycap("info_btn", &ICON_INFO, "Exercise info", 44.0, 20.0).on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.open_active_exercise_info(tx);
                },
            ),
        )
        .child(
            icon_keycap("swap_btn", &ICON_SWAP, "Swap exercise", 44.0, 20.0).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::Swap {
                        block_idx: b_idx,
                        slot_idx,
                    };
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                },
            ),
        );
    if blk.role != BlockRole::Main {
        header_actions = header_actions.child(
            header_keycap("skip_block_btn", "Skip").on_press(move |st: &mut State, tx: &mut Tx| {
                st.skip_current_block(now_ms, tx);
            }),
        );
    }

    let header = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(8.0)
        .child(
            text(ex_name)
                .font(sans(22.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
        .child(header_actions);

    // Safety Orange work band + 96sp recessed hardware stopwatch
    let stopwatch_band = col()
        .w_full()
        .px(14.0)
        .py(14.0)
        .gap(8.0)
        .radius(10.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([3.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
        .child(
            row()
                .w_full()
                .justify_between()
                .child(
                    text(mode_tag)
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(SAFETY_ORANGE)),
                )
                .child(
                    text(pace_text)
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(STATE_READY)),
                ),
        )
        .child(
            text(format_mmss(elapsed_sec))
                .font(mono(84.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        );

    // Today's logged station splits
    let mut ledger = col().w_full().gap(4.0);
    for row_item in blk.logged_sets.iter().rev().take(3) {
        let dur = row_item.duration_sec.map(|d| format_mmss(d.round() as i64)).unwrap_or_else(|| "--:--".into());
        let dist = row_item.distance_m.map(|d| format!("{}m · ", format_lb(d))).unwrap_or_default();
        let rpe = row_item.rpe.map(|r| format!(" · RPE {r:.1}")).unwrap_or_default();
        ledger = ledger.child(
            text(format!(
                "Lap {}   {dist}{dur}{rpe}",
                row_item.set_number
            ))
            .font(mono(13.0, 500.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        );
    }

    let step_m = active.distance_step_m;
    let dist_row = row()
        .w_full()
        .h(58.0)
        .gap(8.0)
        .child(
            keycap("dist_dec", format!("−{}", format_lb(step_m)), false, 58.0)
                .w(74.0)
                .on_press(move |st: &mut State, tx: &mut Tx| st.adjust_distance_m(-step_m, tx)),
        )
        .child(
            el().grow(1.0)
                .min_w(0.0)
                .h(58.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .child(
                    text(if active.input_distance_m > 0.0 {
                        format!("{} m", format_lb(active.input_distance_m))
                    } else {
                        format!("{} lb", format_lb(active.input_weight_lb))
                    })
                    .font(mono(19.0, 700.0))
                    .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            keycap("dist_inc", format!("+{}", format_lb(step_m)), false, 58.0)
                .w(74.0)
                .on_press(move |st: &mut State, tx: &mut Tx| st.adjust_distance_m(step_m, tx)),
        );

    let rpe_row = row()
        .w_full()
        .h(58.0)
        .gap(8.0)
        .child(
            keycap("rpe_dec", "−0.5", false, 58.0)
                .w(74.0)
                .on_press(|st: &mut State, tx: &mut Tx| st.adjust_rpe(-0.5, tx)),
        )
        .child(
            el().grow(1.0)
                .min_w(0.0)
                .h(58.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .child(
                    text(format!("RPE {:.1}", active.input_rpe))
                        .font(mono(19.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            keycap("rpe_inc", "+0.5", false, 58.0)
                .w(74.0)
                .on_press(|st: &mut State, tx: &mut Tx| st.adjust_rpe(0.5, tx)),
        );

    let locked = now_ms < active.cta_lock_until_ms;
    let cta = primary_cta(
        "log_set_btn",
        format!("LAP / COMPLETE STATION {}", blk.current_round),
        locked,
    )
    .on_press(move |st: &mut State, tx: &mut Tx| st.log_current_set(now_ms, tx));

    col()
        .key("conditioning_station_body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(header)
        .child(
            text(counter_label)
                .font(sans(18.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
        .child(segmented_rail(
            blk.current_round as usize,
            blk.total_rounds as usize,
            SAFETY_ORANGE,
        ))
        .child(stopwatch_band)
        .child(ledger)
        .child(el().grow(1.0))
        .child(dist_row)
        .child(rpe_row)
        .child(cta)
        .child(up_next_dock(s, active))
}

fn active_set_body(s: &State, active: &ActiveWorkout, blk: &ActiveBlock, now_ms: i64) -> El {
    let slot_idx = blk.active_slot;
    let Some(slot) = blk.slots.get(slot_idx) else {
        return el();
    };
    let spec = s.catalog.get(&slot.exercise_id);
    let ex_name = spec.map(|e| e.name.as_str()).unwrap_or(&slot.exercise_id);
    let b_idx = active.block_idx;
    let is_superset = blk.execution_mode == ExecutionMode::Superset;

    // Exercise title + Info & Swap (plus 1-tap Skip for optional Plyo Primer blocks)
    let mut active_actions = row()
        .gap(6.0)
        .child(
            icon_keycap("info_btn", &ICON_INFO, "Exercise info", 44.0, 20.0).on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.open_active_exercise_info(tx);
                },
            ),
        )
        .child(
            icon_keycap("swap_btn", &ICON_SWAP, "Swap exercise", 44.0, 20.0).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::Swap {
                        block_idx: b_idx,
                        slot_idx,
                    };
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                },
            ),
        );
    if blk.role != BlockRole::Main {
        active_actions = active_actions.child(
            header_keycap("skip_block_btn", "Skip").on_press(move |st: &mut State, tx: &mut Tx| {
                st.skip_current_block(now_ms, tx);
            }),
        );
    }

    let title_col = if blk.role == BlockRole::PlyoPrimer {
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(
                text("PLYO PRIMER")
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(SOLAR_YELLOW)),
            )
            .child(
                text(ex_name)
                    .font(sans(22.0, 700.0))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .wrap(),
            )
    } else {
        col().grow(1.0).min_w(0.0).child(
            text(ex_name)
                .font(sans(22.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .wrap(),
        )
    };

    let header = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(8.0)
        .child(title_col)
        .child(active_actions);

    // Superset 3dp Violet rail pairing fixed-order A1 / A2 headers
    let superset_strip = if is_superset {
        let lbl = blk.group_label.as_deref().unwrap_or("A");
        let mut strip = col()
            .w_full()
            .pl(10.0)
            .py(4.0)
            .gap(4.0)
            .border_sides([0.0, 0.0, 0.0, 3.0], Color::srgb(SUPERSET_VIOLET));
        for (idx, sl) in blk.slots.iter().enumerate() {
            let name = s
                .catalog
                .get(&sl.exercise_id)
                .map(|e| e.name.as_str())
                .unwrap_or(&sl.exercise_id);
            let is_cur = idx == blk.active_slot;
            strip = strip.child(
                text(format!(
                    "{lbl}{}  {}{}",
                    idx + 1,
                    name,
                    if is_cur { "  ◀ NOW" } else { "" }
                ))
                .font(mono(12.0, if is_cur { 700.0 } else { 400.0 }))
                .color(Color::srgb(if is_cur {
                    TEXT_PRIMARY
                } else {
                    TEXT_SECONDARY
                })),
            );
        }
        strip
    } else {
        el().h(0.0)
    };

    // Counter without redundant "N left after this"
    let counter_label = if is_superset {
        format!("ROUND {} OF {}", blk.current_round, blk.total_rounds)
    } else {
        format!("SET {} OF {}", blk.current_round, blk.total_rounds)
    };

    // Recessed 56sp two-column target well (Load | Reps · 2 RIR) + optional static tempo cue
    let unit_label = load_unit_label(spec);
    let rir_str = format!("REPS · {} RIR ⓘ", format_lb(slot.target_rir));
    let mut well_inner = col().w_full().gap(12.0).child(
        row()
            .w_full()
            .gap(12.0)
            .child(
                col()
                    .grow(1.0)
                    .gap(4.0)
                    .child(
                        text(if slot.display_setting_lb > 0.0 {
                            format_lb(slot.display_setting_lb)
                        } else {
                            "BW".to_string()
                        })
                        .font(mono(48.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                    )
                    .child(
                        text(unit_label)
                            .font(mono(12.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    ),
            )
            .child(
                col()
                    .grow(1.3)
                    .pl(12.0)
                    .gap(4.0)
                    .border_sides([0.0, 0.0, 0.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .child(
                        text(format!("{}-{}", slot.reps_min, slot.reps_max))
                            .font(mono(48.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY)),
                    )
                    .child(
                        el().key("rir_help_btn")
                            .role("button")
                            .label("What is RIR")
                            .focusable(true)
                            .on_press(|st: &mut State, tx: &mut Tx| {
                                st.overlay = Overlay::RirHelp;
                                tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                            })
                            .child(
                                text(rir_str)
                                    .font(mono(12.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    ),
            ),
    );
    if s.show_high_rep_tempo_cues {
        if let Some(phases) = slot.tempo_cue.as_deref().and_then(parse_tempo_cue) {
            well_inner = well_inner.child(tempo_instrument_strip(phases));
        }
    }
    let hero_well = recessed_well().px(14.0).py(16.0).child(well_inner);

    // Today's logged sets only (tappable to edit/delete; shows exercise name if mid-block swapped!)
    let mut ledger = col().w_full().gap(6.0);
    for row_item in blk.logged_sets.iter().rev().take(3) {
        let swap_tag = if row_item.exercise_id != slot.exercise_id {
            format!(" · {}", row_item.exercise_name)
        } else {
            String::new()
        };
        let set_id_tap = row_item.set_id.clone();
        ledger = ledger.child(
            row()
                .key(format!("logged_set_row_{}", row_item.set_id))
                .role("button")
                .label(format!(
                    "Edit set {}, {} by {} at {} RIR",
                    row_item.set_number,
                    format_lb(row_item.display_weight_lb),
                    row_item.reps,
                    format_lb(row_item.rir)
                ))
                .focusable(true)
                .w_full()
                .min_h(48.0)
                .px(10.0)
                .py(6.0)
                .gap(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .justify_between()
                .items_center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.open_edit_logged_set(b_idx, set_id_tap.clone(), tx);
                })
                .child(
                    text(format!(
                        "Set {}   {} × {} · {} RIR{swap_tag}",
                        row_item.set_number,
                        format_lb(row_item.display_weight_lb),
                        row_item.reps,
                        format_lb(row_item.rir)
                    ))
                    .font(mono(13.0, 500.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
                )
                .child(
                    text("Edit ›")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        );
    }

    // Fixed Bottom Thumb Stack (weight row, reps row, CTA with 600ms lock, Up Next dock)
    let at_max = active
        .max_display_weight_lb
        .is_some_and(|m| active.input_weight_lb >= m - 0.01);
    let unit_short = short_unit_label(spec);

    let weight_row = row()
        .w_full()
        .h(60.0)
        .gap(8.0)
        .child(
            keycap("weight_dec", "−", false, 60.0)
                .w(72.0)
                .on_press(|st: &mut State, tx: &mut Tx| st.dec_weight(tx)),
        )
        .child(
            el().grow(1.0)
                .h(60.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .child(
                    text(format!("{} {unit_short}", format_lb(active.input_weight_lb)))
                        .font(mono(19.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            keycap("weight_inc", if at_max { "MAX" } else { "+" }, false, 60.0)
                .w(72.0)
                .on_press(|st: &mut State, tx: &mut Tx| st.inc_weight(tx)),
        );

    let reps_row = row()
        .w_full()
        .h(60.0)
        .gap(8.0)
        .child(
            keycap("reps_dec", "−", false, 60.0)
                .w(72.0)
                .on_press(|st: &mut State, tx: &mut Tx| st.dec_reps(tx)),
        )
        .child(
            el().grow(1.0)
                .h(60.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .child(
                    text(format!("{} reps", active.input_reps))
                        .font(mono(19.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            keycap("reps_inc", "+", false, 60.0)
                .w(72.0)
                .on_press(|st: &mut State, tx: &mut Tx| st.inc_reps(tx)),
        );

    let locked = now_ms < active.cta_lock_until_ms;
    let cta_text = format!(
        "LOG SET {}  —  {} × {}",
        blk.current_round,
        format_lb(active.input_weight_lb),
        active.input_reps
    );
    let cta = primary_cta("log_set_btn", cta_text, locked)
        .on_press(move |st: &mut State, tx: &mut Tx| st.log_current_set(now_ms, tx));

    let body_col = col()
        .key("active_set_body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(header)
        .child(superset_strip)
        .child(
            text(counter_label)
                .font(sans(18.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
        .child(segmented_rail(
            blk.current_round as usize,
            blk.total_rounds as usize,
            SAFETY_ORANGE,
        ))
        .child(hero_well);

    body_col
        .child(ledger)
        .child(el().grow(1.0))
        .child(weight_row)
        .child(reps_row)
        .child(cta)
        .child(up_next_dock(s, active))
}

/// Proportional Field Instrument tempo rhythm strip:
/// each active phase (`DOWN`, optional `HOLD`, `UP`, optional `TOP`) scales horizontally by its
/// duration in seconds with directional stroke icons and discrete 1-second beat pips.
fn tempo_instrument_strip(phases: TempoPhases) -> El {
    let mut phase_defs: Vec<(&'static Icon, &'static str, u8)> = Vec::with_capacity(4);
    if phases.down > 0 {
        phase_defs.push((&ICON_TEMPO_DOWN, "DOWN", phases.down));
    }
    if phases.hold > 0 {
        phase_defs.push((&ICON_TEMPO_HOLD, "HOLD", phases.hold));
    }
    if phases.up > 0 {
        phase_defs.push((&ICON_TEMPO_UP, "UP", phases.up));
    }
    if phases.top > 0 {
        phase_defs.push((&ICON_TEMPO_HOLD, "TOP", phases.top));
    }

    let mut timeline = row()
        .key("active_tempo_cue")
        .w_full()
        .pt(10.0)
        .gap(6.0)
        .items_stretch()
        .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE));

    for (phase_icon, phase_label, secs) in phase_defs {
        let mut pips = row().w_full().gap(3.0).items_center();
        for _ in 0..(secs as usize) {
            pips = pips.child(
                el().grow(1.0)
                    .h(4.0)
                    .radius(2.0)
                    .fill(Color::srgb(TEXT_MUTED)),
            );
        }

        timeline = timeline.child(
            col()
                .grow(secs as f32)
                .min_w(48.0)
                .h(54.0)
                .px(8.0)
                .py(6.0)
                .justify_between()
                .radius(6.0)
                .fill(Color::srgb(BG_SLAB))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    row()
                        .w_full()
                        .gap(4.0)
                        .items_center()
                        .justify_center()
                        .child(icon(phase_icon, 12.0).color(Color::srgb(TEXT_PRIMARY)))
                        .child(
                            text(format!("{secs}s"))
                                .font(mono(13.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY)),
                        ),
                )
                .child(
                    row().w_full().justify_center().child(
                        text(phase_label)
                            .font(mono(10.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    ),
                )
                .child(pips),
        );
    }

    timeline
}

fn long_rest_body(s: &State, active: &ActiveWorkout, blk: &ActiveBlock, now_ms: i64) -> El {
    let elapsed_sec = ((now_ms - active.rest_started_at_ms) / 1000) as i32;
    let rem_sec = active.rest_duration_sec - elapsed_sec;
    let is_overrun = rem_sec < 0;
    let timer_str = if is_overrun {
        format!("+{}", format_mmss((-rem_sec) as i64))
    } else {
        format_mmss(rem_sec as i64)
    };
    let progress = if active.rest_duration_sec > 0 {
        (elapsed_sec as f32 / active.rest_duration_sec as f32).clamp(0.0, 1.0)
    } else {
        1.0
    };

    let next_round = (blk.current_round + 1).min(blk.total_rounds);
    let slot = blk.slots.first();
    let spec = slot.and_then(|sl| s.catalog.get(&sl.exercise_id));
    let ex_name = spec.map(|e| e.name.as_str()).unwrap_or("Next set");

    // Signal Teal Long Rest Band (bone-white overrun — never red!)
    let band_fill = if is_overrun { BG_SLAB } else { SIGNAL_TEAL };
    let band_fg = if is_overrun { TEXT_PRIMARY } else { BG_CANVAS };

    let rest_band = col()
        .w_full()
        .px(16.0)
        .py(16.0)
        .gap(8.0)
        .radius(10.0)
        .fill(Color::srgb(band_fill))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
        .child(
            row()
                .w_full()
                .justify_between()
                .child(
                    text(if is_overrun { "REST OVERRUN" } else { "LONG REST" })
                        .font(mono(14.0, 700.0))
                        .color(Color::srgb(band_fg)),
                )
                .child(
                    text(format!("then SET {next_round} OF {}", blk.total_rounds))
                        .font(mono(14.0, 700.0))
                        .color(Color::srgb(band_fg)),
                ),
        )
        .child(
            text(timer_str)
                .font(mono(84.0, 700.0))
                .color(Color::srgb(band_fg)),
        )
        // Continuous progress bar (distinct from Short Pause individual pips!)
        .child(
            el().w_full()
                .h(8.0)
                .radius(4.0)
                .fill(Color::srgb(BG_RECESS))
                .child(
                    el().w_frac(progress)
                        .h(8.0)
                        .radius(4.0)
                        .fill(Color::srgb(if is_overrun {
                            TEXT_PRIMARY
                        } else {
                            BG_CANVAS
                        })),
                ),
        );

    // Actionable Setup Card
    let setup_card = col()
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(4.0)
        .radius(8.0)
        .fill(Color::srgb(BG_SLAB))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
        .child(
            text("SET UP NOW")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            text(format!(
                "{ex_name} · {} {}",
                format_lb(active.input_weight_lb),
                short_unit_label(spec)
            ))
            .font(sans(16.0, 700.0))
            .color(Color::srgb(TEXT_PRIMARY)),
        )
        .child(
            text(match slot {
                Some(sl) => format!(
                    "Target {}-{} reps · {} RIR",
                    sl.reps_min,
                    sl.reps_max,
                    format_lb(sl.target_rir)
                ),
                None => String::new(),
            })
            .font(sans(13.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        );

    // Last logged set summary with a single Edit icon button opening the shared Edit Set sheet
    let last_set_bar = match (
        active.last_logged_set_id.as_ref(),
        active.last_logged_block_idx,
    ) {
        (Some(set_id), Some(last_b_idx)) => {
            if let Some(last_row) = active
                .blocks
                .get(last_b_idx)
                .and_then(|b| b.logged_sets.iter().find(|r| &r.set_id == set_id))
            {
                let edit_set_id = last_row.set_id.clone();
                let w_str = format_lb(last_row.display_weight_lb);
                let rir_str = format_lb(last_row.rir);
                let summary_str = format!(
                    "Set {} · {w_str} × {} · {rir_str} RIR",
                    last_row.set_number, last_row.reps
                );
                row()
                    .key("rest_last_set_bar")
                    .w_full()
                    .min_h(58.0)
                    .px(12.0)
                    .py(6.0)
                    .gap(10.0)
                    .radius(8.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .justify_between()
                    .items_center()
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text("LAST SET")
                                    .font(mono(10.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            )
                            .child(
                                text(summary_str.clone())
                                    .font(mono(13.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .wrap(),
                            ),
                    )
                    .child(
                        icon_keycap(
                            "rest_edit_last_set_btn",
                            &ICON_EDIT,
                            format!("Edit {summary_str}"),
                            48.0,
                            20.0,
                        )
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.open_edit_logged_set(last_b_idx, edit_set_id.clone(), tx);
                        }),
                    )
            } else {
                el().h(0.0)
            }
        }
        _ => el().h(0.0),
    };

    // Quick RIR correction row for the set just logged
    let mut rir_row = row().w_full().gap(6.0);
    for rir_val in [0.0f32, 1.0, 2.0, 3.0] {
        let selected = (active.input_rir - rir_val).abs() < 0.1;
        rir_row = rir_row.child(
            keycap(
                format!("rir_set_{}", rir_val as u8),
                format!("{} RIR", rir_val as u8),
                selected,
                48.0,
            )
            .grow(1.0)
            .min_w(0.0)
            .px(4.0)
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.adjust_last_logged_rir(rir_val, now_ms, tx);
            }),
        );
    }

    let adjust_row = row()
        .w_full()
        .h(56.0)
        .gap(8.0)
        .child(
            keycap("rest_minus_15", "−15 s", false, 56.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| st.adjust_rest_sec(-15, now_ms, tx)),
        )
        .child(
            keycap("rest_plus_15", "+15 s", false, 56.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| st.adjust_rest_sec(15, now_ms, tx)),
        );

    let skip_btn = keycap("skip_rest_btn", "SKIP REST → NEXT SET", false, 64.0)
        .w_full()
        .on_press(move |st: &mut State, tx: &mut Tx| st.skip_rest(now_ms, tx));

    col()
        .key("long_rest_body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(rest_band)
        .child(setup_card)
        .child(last_set_bar)
        .child(
            text("ADJUST LAST SET RIR")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(rir_row)
        .child(el().grow(1.0))
        .child(adjust_row)
        .child(skip_btn)
        .child(up_next_dock(s, active))
}

fn short_pause_body(s: &State, active: &ActiveWorkout, blk: &ActiveBlock, now_ms: i64) -> El {
    let elapsed_sec = ((now_ms - active.rest_started_at_ms) / 1000) as i32;
    let rem_sec = (active.rest_duration_sec - elapsed_sec).max(0);
    let slot = blk.slots.get(blk.active_slot);
    let ex_name = slot
        .and_then(|sl| s.catalog.get(&sl.exercise_id))
        .map(|e| e.name.as_str())
        .unwrap_or("Myo-Rep Burst");

    // Individual second pips (grayscale-distinct from Long Rest continuous bar!)
    let total_pips = active.rest_duration_sec.clamp(5, 20);
    let mut pips = row().w_full().gap(3.0);
    for i in 0..total_pips {
        let filled = i < rem_sec;
        pips = pips.child(
            el().grow(1.0)
                .h(10.0)
                .radius(2.0)
                .fill(Color::srgb(if filled { BG_CANVAS } else { BG_KEYCAP })),
        );
    }

    let hands_free_go = active.hands_free_myo_reps && rem_sec == 0;
    let pause_band = col()
        .w_full()
        .px(16.0)
        .py(16.0)
        .gap(8.0)
        .radius(10.0)
        .fill(Color::srgb(if hands_free_go { SAFETY_ORANGE } else { SOLAR_YELLOW }))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
        .child(
            row()
                .w_full()
                .justify_between()
                .child(
                    text(if hands_free_go {
                        "GO! PERFORM MINI-BURST"
                    } else {
                        "SHORT PAUSE · MYO-REP"
                    })
                    .font(mono(13.0, 700.0))
                    .color(Color::srgb(BG_CANVAS)),
                )
                .child(
                    text(format!("BURST {} OF 3", active.short_pause_burst))
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(BG_CANVAS)),
                ),
        )
        .child(
            text(if hands_free_go {
                "GO".to_string()
            } else {
                format!("{rem_sec}")
            })
            .font(mono(88.0, 700.0))
            .color(Color::srgb(BG_CANVAS)),
        )
        .child(pips);

    // Compute opening set + mini-bursts + total reps for the current myo-rep round
    let round_start = blk
        .logged_sets
        .iter()
        .rposition(|r| !r.is_myo_mini)
        .unwrap_or(0);
    let round_rows = &blk.logged_sets[round_start..];
    let mut summary_parts = Vec::new();
    let mut total_reps: u32 = 0;
    let mut burst_num: u16 = 0;
    for r in round_rows {
        total_reps += r.reps as u32;
        if r.is_myo_mini {
            burst_num += 1;
            summary_parts.push(format!("Burst {burst_num}: {}", r.reps));
        } else {
            summary_parts.push(format!("Opening {} × {}", format_lb(r.display_weight_lb), r.reps));
        }
    }
    let ledger_line1 = if summary_parts.is_empty() {
        "Myo-rep round ready".to_string()
    } else {
        summary_parts.join(" · ")
    };

    let burst_ledger = col()
        .key("short_pause_ledger")
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(2.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            text(ledger_line1)
                .font(mono(12.0, 500.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
        .child(
            text(format!("Total: {total_reps} reps"))
                .font(mono(14.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        );

    let ctrl_row_1 = row()
        .w_full()
        .gap(8.0)
        .child(
            keycap("end_short_pause_btn", "End the set here", false, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(8.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.end_short_pause_set_here(now_ms, tx);
                }),
        )
        .child(
            keycap(
                "hands_free_myo_toggle",
                if active.hands_free_myo_reps {
                    "Hands-Free: ON"
                } else {
                    "Hands-Free: OFF"
                },
                active.hands_free_myo_reps,
                48.0,
            )
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .on_press(move |st: &mut State, tx: &mut Tx| st.toggle_hands_free_myo_reps(now_ms, tx)),
        );

    let mut burst_picker_row = row().w_full().gap(6.0);
    for reps in [3u16, 4, 5, 6, 7] {
        let selected = active.input_reps == reps;
        burst_picker_row = burst_picker_row.child(
            keycap(
                format!("burst_reps_{reps}"),
                format!("{reps}"),
                selected,
                52.0,
            )
            .grow(1.0)
            .min_w(0.0)
            .px(4.0)
            .label(format!("{reps} mini-reps"))
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.set_short_pause_burst_reps(reps, tx);
            }),
        );
    }

    col()
        .key("short_pause_body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        // Exercise header + divided rail stay visible during Short Pause (DESIGN.md §6.C)
        .child(
            text(ex_name)
                .font(sans(20.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .wrap(),
        )
        .child(segmented_rail(
            active.short_pause_burst as usize,
            3,
            SOLAR_YELLOW,
        ))
        .child(pause_band)
        .child(burst_ledger)
        .child(el().grow(1.0))
        .child(ctrl_row_1)
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(
                    text("BURST REPS")
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(burst_picker_row),
        )
        .child(
            primary_cta(
                "go_now_btn",
                format!("GO NOW — LOG {} MINI-REPS", active.input_reps),
                false,
            )
            .on_press(move |st: &mut State, tx: &mut Tx| st.go_now_from_short_pause(now_ms, tx)),
        )
        .child(up_next_dock(s, active))
}

pub fn stretch_screen(s: &State, cx: &mut Cx<State>) -> El {
    let now_ms = cx.unix_ms();
    let scale = cx.env().scale;
    schedule_second_tick(cx, now_ms);
    let Some(active) = &s.active else {
        return el();
    };
    let stretch_id = active
        .stretch_ids
        .get(active.stretch_idx)
        .map(String::as_str)
        .unwrap_or("stretch");
    let spec = s.catalog.get(stretch_id);
    let name = spec.map(|e| e.name.as_str()).unwrap_or(stretch_id);
    let start_img = s.assets.exercise_start_image(spec, stretch_id, 180.0, scale);
    let peak_img = s.assets.exercise_peak_image(spec, stretch_id, 180.0, scale);
    let fallback_code = exercise_fallback_code(name);
    let single_position = peak_img.is_none() && spec.is_some_and(|e| e.image_peak.is_none());
    let is_unilateral = spec.is_some_and(|e| e.is_unilateral);
    let hold_sec = s.stretch_hold_sec;
    let cue = spec
        .and_then(|e| e.instructions.first())
        .map(String::as_str)
        .unwrap_or("Hold gently and breathe smoothly.");

    let started = active.stretch_started_at_ms.unwrap_or(now_ms);
    let rem = (hold_sec - ((now_ms - started) / 1000) as i32).max(0);

    let mut well_inner = col().w_full().gap(8.0).child(
        text(format!("0:{rem:02}"))
            .font(mono(64.0, 700.0))
            .color(Color::srgb(TEXT_PRIMARY)),
    );
    if is_unilateral {
        let (side_text, side_color) = if active.stretch_side == 0 {
            ("LEFT SIDE · THEN RIGHT", SOLAR_YELLOW)
        } else {
            ("SWITCH SIDES · RIGHT SIDE", STATE_READY)
        };
        well_inner = well_inner.child(
            text(side_text)
                .key("stretch_side_badge")
                .font(mono(13.0, 700.0))
                .color(Color::srgb(side_color))
                .wrap(),
        );
    }
    well_inner = well_inner.child(
        text(cue)
            .font(sans(14.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY))
            .wrap(),
    );

    let ctrl_row_1 = row()
        .w_full()
        .h(48.0)
        .gap(6.0)
        .child(
            keycap("stretch_dur_30", "30s", hold_sec == 30, 48.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_stretch_hold_sec(30, now_ms, tx);
                }),
        )
        .child(
            keycap("stretch_dur_45", "45s", hold_sec == 45, 48.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_stretch_hold_sec(45, now_ms, tx);
                }),
        )
        .child(
            keycap(
                "stretch_auto_toggle",
                if s.stretch_auto_advance {
                    "Auto: ON"
                } else {
                    "Auto: OFF"
                },
                s.stretch_auto_advance,
                48.0,
            )
            .grow(1.4)
            .on_press(|st: &mut State, tx: &mut Tx| st.toggle_stretch_auto_advance(tx)),
        );

    let ctrl_row_2 = row()
        .w_full()
        .h(52.0)
        .gap(8.0)
        .child(
            keycap("prev_stretch_btn", "← Prev", false, 52.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| st.prev_stretch(now_ms, tx)),
        )
        .child(
            keycap("skip_stretch_btn", "Skip This", false, 52.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| st.skip_stretch(now_ms, tx)),
        );

    let cta_label = if is_unilateral && active.stretch_side == 0 {
        "SWITCH SIDES"
    } else if active.stretch_idx + 1 < active.stretch_ids.len() {
        "NEXT STRETCH"
    } else {
        "FINISH WORKOUT"
    };

    let stretch_middle = col()
        .key("stretch_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(start_peak_faceplate(
            "stretch_illus",
            name,
            start_img.as_ref(),
            peak_img.as_ref(),
            &fallback_code,
            single_position,
        ))
        .child(recessed_well().px(16.0).py(16.0).child(well_inner));

    col()
        .key("stretch_screen")
        .on_escape(move |st: &mut State, tx: &mut Tx| {
            st.return_to_today_keeping_session(now_ms, tx);
        })
        .w_full()
        .h_full()
        .gap(10.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(session_bar(s, active, now_ms))
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(8.0)
                .child(
                    text("POST-WORKOUT STRETCH")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                )
                .child(
                    text("Workout saved")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(STATE_READY)),
                ),
        )
        .child(
            text(name)
                .font(sans(22.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .wrap(),
        )
        .child(segmented_rail(
            active.stretch_idx + 1,
            active.stretch_ids.len().max(1),
            TEXT_PRIMARY,
        ))
        .child(stretch_middle)
        .child(ctrl_row_1)
        .child(ctrl_row_2)
        .child(
            primary_cta("next_stretch_btn", cta_label, false)
                .on_press(move |st: &mut State, tx: &mut Tx| st.next_stretch(now_ms, tx)),
        )
}

pub fn summary_screen(s: &State, cx: &mut Cx<State>) -> El {
    let now_ms = cx.unix_ms();
    let Some(active) = &s.active else {
        return el();
    };
    let ended_ms = active.ended_at_ms.unwrap_or(now_ms);
    let elapsed_min = (((ended_ms - active.started_at_ms) / 60_000).max(1)) as u32;
    let total_sets = active.all_session_sets.len();

    // Credit effective sets per muscle using each set's own `exercise_id` (mid-block swap accurate!)
    let mut muscle_sets: BTreeMap<String, f32> = BTreeMap::new();
    for ws in &active.all_session_sets {
        if let Some(spec) = s.catalog.get(&ws.exercise_id) {
            for mc in &spec.muscles {
                let key = format!("{:?}", mc.muscle);
                *muscle_sets.entry(key).or_insert(0.0) += mc.weight;
            }
        }
    }

    let mut vol_rows = col().w_full().gap(6.0);
    for (m, count) in muscle_sets.into_iter().take(6) {
        vol_rows = vol_rows.child(
            row()
                .w_full()
                .justify_between()
                .child(
                    text(m)
                        .font(sans(14.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(format!("{count:.1} eff. sets"))
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(STATE_READY)),
                ),
        );
    }

    let outbox_pending = s.store.pending_outbox(500).map(|v| v.len()).unwrap_or(0);
    let openset_bytes = active
        .openset_preview
        .as_ref()
        .map(|j| j.len())
        .unwrap_or(0);

    col()
        .key("summary_screen")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(12.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(
            text("SESSION COMPLETE")
                .font(mono(13.0, 700.0))
                .color(Color::srgb(STATE_READY)),
        )
        .child(
            text(split_label(active.split_kind).to_uppercase())
                .font(sans(26.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
        .child(
            recessed_well().px(14.0).py(16.0).child(
                row()
                    .w_full()
                    .justify_between()
                    .child(
                        col()
                            .child(
                                text(format!("{total_sets}"))
                                    .font(mono(40.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            )
                            .child(
                                text("SETS LOGGED")
                                    .font(mono(12.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    )
                    .child(
                        col()
                            .child(
                                text(format!("{elapsed_min}m"))
                                    .font(mono(40.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            )
                            .child(
                                text("DURATION")
                                    .font(mono(12.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    ),
            ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(8.0)
                .scroll(ScrollSpec::default())
                .child(
                    text("MUSCLE VOLUME CREDITED (PER-SET)")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    col()
                        .w_full()
                        .px(12.0)
                        .py(10.0)
                        .radius(8.0)
                        .fill(Color::srgb(BG_SLAB))
                        .child(vol_rows),
                )
                .child(
                    text(format!(
                        "Saved locally to SQLite · {outbox_pending} ops queued for sync · OpenSet v1 export ready ({openset_bytes} B)"
                    ))
                    .font(mono(11.0, 500.0))
                    .color(Color::srgb(TEXT_MUTED)),
                ),
        )
        .child(
            keycap("share_openset_btn", "SHARE OPENSET v1 JSON", false, 52.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| st.share_openset_json("share_openset_btn", tx)),
        )
        .child(
            primary_cta("summary_done_btn", "DONE — BACK TO TODAY", false)
                .on_press(move |st: &mut State, tx: &mut Tx| st.finish_summary_to_today(now_ms, tx)),
        )
}
