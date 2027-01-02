//! Today Launchpad — "Recommend, Never Force" (DESIGN.md §6.D).

use anyset_domain::{ExecutionMode, MuscleGroup, PreSetWarmupMode, SplitKind};
use anyset_engine::{BlockRole, LoadBasis};
use rune::{Color, Cx, El, ScrollSpec, Tx, col, el, row, text};

use crate::app::{
    AddExerciseTarget, MuscleSheetTab, Overlay, State, WorkoutPhase, execution_mode_badge,
    format_finish_clock, format_lb, format_mmss, format_relative_age, is_conditioning_mode,
    split_label,
};
use crate::theme::{
    BG_CANVAS, BG_KEYCAP, BG_KEYCAP_PRESSED, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, ICON_INFO,
    ICON_SWAP, KEYCAP_LIP, ORANGE_LIP, SAFETY_ORANGE, SIGNAL_TEAL, SOLAR_YELLOW, STATE_FATIGUED,
    SUPERSET_VIOLET, TEXT_PRIMARY, TEXT_SECONDARY, header_keycap, icon_keycap, keycap, mono,
    primary_cta, recovery_gauge, sans,
};

const SPLIT_GRID: [(SplitKind, &str, &str); 6] = [
    (SplitKind::Lower, "split_lower", "Lower"),
    (SplitKind::Upper, "split_upper", "Upper"),
    (SplitKind::FullBody, "split_full", "Full Body"),
    (SplitKind::Push, "split_push", "Push"),
    (SplitKind::Pull, "split_pull", "Pull"),
    (SplitKind::Conditioning, "split_conditioning", "Conditioning"),
];

const EXTRA_SPLITS: [(SplitKind, &str, &str); 2] = [
    (SplitKind::ArmsDelts, "split_arms_delts", "Arms & Delts"),
    (SplitKind::ChestBack, "split_chest_back", "Chest & Back"),
];

const DURATIONS: [u16; 6] = [20, 30, 45, 60, 75, 90];

fn split_keycap(key: &'static str, label: &'static str, active: bool) -> El {
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
    let text_col = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h(48.0)
        .px(6.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(
            text(label)
                .font(sans(13.0, 700.0))
                .color(Color::srgb(text_col)),
        )
}

fn duration_keycap(mins: u16, active: bool) -> El {
    let label = format!("{mins}m");
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
    let text_col = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    el().key(format!("dur_{mins}"))
        .role("button")
        .label(format!("{mins} minutes"))
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h(48.0)
        .px(4.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(
            text(label)
                .font(mono(13.0, 700.0))
                .color(Color::srgb(text_col)),
        )
}

/// Shows the training days and goal behind the recommended split, and opens them for editing.
fn training_plan_link(s: &State) -> El {
    let profile = s.training_profile;
    let mixed = profile.goal == anyset_engine::TrainingGoal::Mixed;
    let summary = match (profile.lifting_days, mixed) {
        (None, false) => "Set days & goal".to_string(),
        (Some(lift), false) => format!("{lift} lifting days"),
        (lift, true) => format!(
            "{} lifting · {} conditioning",
            lift.unwrap_or(3),
            profile.conditioning_days
        ),
    };
    row()
        .key("today_training_plan_btn")
        .role("button")
        .label(format!("Training plan: {summary}"))
        .focusable(true)
        .w_full()
        .h(44.0)
        .px(4.0)
        .justify_between()
        .items_center()
        .gap(8.0)
        .on_press(|st: &mut State, tx: &mut Tx| st.open_training_plan(tx))
        .child(
            text("Training plan")
                .font(sans(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            text(format!("{summary} →"))
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
}

pub fn today_screen(s: &State, cx: &mut Cx<State>) -> El {
    let now_ms = cx.unix_ms();
    if s.active.is_some() {
        let next_sec_ms = ((now_ms / 1000) + 1) * 1000;
        cx.wake_at_unix(next_sec_ms);
    } else {
        let next_min_ms = ((now_ms / 60_000) + 1) * 60_000;
        cx.wake_at_unix(next_min_ms);
    }
    let offset_sec = s.platform.local_utc_offset_sec(now_ms / 1000);
    let finish_hhmm = format_finish_clock(now_ms, s.plan.estimated_duration_min, offset_sec);
    let loc_name = s
        .active_location()
        .map(|l| l.name.as_str())
        .unwrap_or("Home Gym");
    let eq_count = s.available_equipment_count();

    let sync_label = match &s.sync_status {
        crate::app::SyncStatus::Syncing => "Sync…".to_string(),
        _ => "Settings".to_string(),
    };

    let top_bar = row()
        .w_full()
        .h(48.0)
        .justify_between()
        .items_center()
        .gap(6.0)
        .pb(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            header_keycap("location_btn", format!("{loc_name} ▾")).on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::LocationPicker;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                },
            ),
        )
        .child(
            row()
                .gap(6.0)
                .child(
                    header_keycap("equipment_btn", format!("Gear ({eq_count})")).on_press(
                        |st: &mut State, tx: &mut Tx| st.open_equipment_manager(tx),
                    ),
                )
                .child(header_keycap("history_btn", "Hist").on_press(
                    |st: &mut State, tx: &mut Tx| {
                        st.overlay = Overlay::History;
                        tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                    },
                ))
                .child(header_keycap("sync_settings_btn", sync_label).on_press(
                    |st: &mut State, tx: &mut Tx| {
                        st.overlay = Overlay::Settings;
                        tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                    },
                )),
        );

    let is_overridden = s.plan.chosen_split != s.plan.recommended_split;
    let rec_tag = if s.active.is_some() {
        "NEXT WORKOUT".to_string()
    } else if is_overridden {
        format!(
            "OVERRIDE · REC: {}",
            split_label(s.plan.recommended_split).to_uppercase()
        )
    } else {
        "RECOMMENDED".to_string()
    };

    let finish_readout = col()
        .key("today_finish_clock")
        .items_end()
        .gap(1.0)
        .child(
            text(format!("~{}m", s.plan.estimated_duration_min))
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            row()
                .items_center()
                .gap(4.0)
                .child(
                    text("done by")
                        .font(sans(12.0, 500.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    text(finish_hhmm.clone())
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        );

    let hero_header = col()
        .w_full()
        .gap(3.0)
        .child(
            text(rec_tag)
                .font(mono(12.0, 700.0))
                .color(Color::srgb(if is_overridden {
                    SAFETY_ORANGE
                } else {
                    TEXT_SECONDARY
                })),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .items_end()
                .gap(8.0)
                .child(
                    text(split_label(s.plan.chosen_split).to_uppercase())
                        .font(sans(22.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                )
                .child(finish_readout),
        )
        .child(
            text(s.plan.reason_summary.clone())
                .key("today_rationale_line")
                .w_full()
                .font(sans(13.0, 500.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );

    // Shown when returning after 15+ days off, while loads are reduced for re-entry
    let reacclimation_banner = s
        .plan
        .reacclimation_notice
        .filter(|_| !s.reacclimation_dismissed)
        .map(|notice| {
            col()
                .key("today_reacclimation_banner")
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SOLAR_YELLOW))
                .child(
                    col()
                        .w_full()
                        .gap(3.0)
                        .child(
                            text(format!("RE-ACCLIMATION · {} DAYS OFF", notice.days_inactive))
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(SOLAR_YELLOW))
                                .wrap(),
                        )
                        .child(
                            text(format!(
                                "{} days since last session · Working loads scaled −{}% for re-entry",
                                notice.days_inactive, notice.load_reduction_pct
                            ))
                            .font(sans(13.0, 400.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .wrap(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            keycap("reacclimation_keep_btn", "Keep Re-Entry", false, 48.0)
                                .grow(1.0)
                                .min_w(0.0)
                                .px(8.0)
                                .on_press(|st: &mut State, tx: &mut Tx| {
                                    st.keep_reentry_loads(tx);
                                }),
                        )
                        .child(
                            keycap("reacclimation_full_load_btn", "Use Full Load", false, 48.0)
                                .grow(1.0)
                                .min_w(0.0)
                                .px(8.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.use_full_load_reacclimation(now_ms, tx);
                                }),
                        ),
                )
        });

    // Tappable recovery gauge slab -> muscle readiness & targets sheet
    let combined_pct = (s.recovery.systemic_readiness * 100.0).round() as u32;
    let gauge_muscles = [
        ("Chest", MuscleGroup::Chest),
        ("Back / Lats", MuscleGroup::Lats),
        ("Quads", MuscleGroup::Quads),
        ("Hamstrings", MuscleGroup::Hamstrings),
    ];
    let mut gauges = col()
        .key("today_recovery_card")
        .role("button")
        .label(format!(
            "Configure muscle recovery and targets, combined {combined_pct} percent"
        ))
        .focusable(true)
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(4.0)
        .radius(8.0)
        .fill(Color::srgb(BG_SLAB))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
        .on_press(|st: &mut State, tx: &mut Tx| {
            st.open_muscle_readiness(MuscleSheetTab::Readiness, tx);
        })
        .child(
            text("MUSCLE RECOVERY")
                .key("today_recovery_heading")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );
    let mut gauge_rows = col().key("today_gauges").w_full().gap(4.0);
    for (label, m) in gauge_muscles {
        let ready = s
            .recovery
            .muscles
            .get(&m)
            .map(|ms| ms.readiness)
            .unwrap_or(1.0);
        gauge_rows = gauge_rows.child(recovery_gauge(label, ready));
    }
    gauges = gauges.child(gauge_rows);
    gauges = gauges.child(
        row()
            .w_full()
            .pt(6.0)
            .gap(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
            .justify_between()
            .items_center()
            .child(
                text(format!("Combined {combined_pct}%"))
                    .font(mono(11.0, 600.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
            )
            .child(
                text("Configure ›")
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(SAFETY_ORANGE)),
            ),
    );

    // Planned exercises list (tappable to view Exercise Info & History, or Swap directly from Today)
    let mut plan_rows = col()
        .w_full()
        .gap(6.0);

    for (b_idx, block) in s.plan.blocks.iter().enumerate() {
        let is_ss = block.execution_mode == ExecutionMode::Superset;
        let is_plyo = block.role == BlockRole::PlyoPrimer;
        let is_cardio = block.role == BlockRole::CardioFinisher;
        let left_width = if is_ss || is_plyo || is_cardio { 3.0 } else { 1.0 };
        let border_col = if is_ss {
            SUPERSET_VIOLET
        } else if is_plyo {
            SOLAR_YELLOW
        } else if is_cardio {
            SIGNAL_TEAL
        } else {
            KEYCAP_LIP
        };
        let mut card = col()
            .key(format!("plan_block_{b_idx}"))
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(6.0)
            .radius(8.0)
            .fill(Color::srgb(BG_SLAB))
            .border_sides([1.0, 1.0, 1.0, left_width], Color::srgb(border_col));

        if is_plyo || is_cardio {
            card = card.child(
                text(if is_plyo {
                    "PLYO PRIMER · BEFORE LIFTS"
                } else {
                    "CARDIO FINISHER · AFTER LIFTS"
                })
                .font(mono(10.0, 700.0))
                .color(Color::srgb(if is_plyo { SOLAR_YELLOW } else { SIGNAL_TEAL })),
            );
        }

        for (s_idx, ex) in block.exercises.iter().enumerate() {
            let spec = s.catalog.get(&ex.exercise_id);
            let name = spec.map(|e| e.name.as_str()).unwrap_or(&ex.exercise_id);
            let unit = s.units.short_unit_label(spec);
            let prefix = if let Some(lbl) = &block.group_label {
                format!("{lbl}{}  ", s_idx + 1)
            } else {
                String::new()
            };
            let target = if is_conditioning_mode(block.execution_mode) {
                let badge = execution_mode_badge(block.execution_mode);
                if ex.display_setting_lb > 0.0 {
                    format!(
                        "{} rounds · {} @ {} {unit}",
                        block.sets,
                        badge,
                        s.units.format_weight_value(ex.display_setting_lb)
                    )
                } else {
                    format!("{} rounds · {badge}", block.sets)
                }
            } else if ex.display_setting_lb > 0.0 {
                // "~" marks a starting guess for a lift that has never been logged.
                let approx = if ex.load_basis == LoadBasis::StartingGuess { "~" } else { "" };
                format!(
                    "{}×{}-{} @ {approx}{} {unit} · {} RIR",
                    block.sets,
                    ex.reps_min,
                    ex.reps_max,
                    s.units.format_weight_value(ex.display_setting_lb),
                    format_lb(ex.target_rir)
                )
            } else {
                format!(
                    "{}×{}-{} reps · {} RIR",
                    block.sets,
                    ex.reps_min,
                    ex.reps_max,
                    format_lb(ex.target_rir)
                )
            };
            let cap_note = if is_conditioning_mode(block.execution_mode) {
                None
            } else {
                ex.cap_adaptation.as_ref().map(|c| {
                    format!(
                        "Capped at {} — {}-{} reps · {} RIR",
                        s.units.format_weight_with_unit(c.capped_setting_lb),
                        c.adapted_reps.0,
                        c.adapted_reps.1,
                        format_lb(ex.target_rir)
                    )
                })
            };

            let has_cap_note = cap_note.is_some();
            let warmup_suffix = if ex.warmup_sets.is_empty() {
                String::new()
            } else {
                format!(" · +{} warm-up", ex.warmup_sets.len())
            };
            let detail_line = format!("{}{warmup_suffix}", cap_note.unwrap_or(target));
            let row_el = row()
                .key(format!("plan_ex_{b_idx}_{s_idx}"))
                .w_full()
                .justify_between()
                .items_center()
                .gap(8.0)
                .child(
                    col()
                        .key(format!("today_ex_body_{b_idx}_{s_idx}"))
                        .role("button")
                        .label(format!("Exercise info for {name}"))
                        .focusable(true)
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.open_planned_exercise_info(b_idx, s_idx, tx);
                        })
                        .child(
                            text(format!("{prefix}{name}"))
                                .font(sans(15.0, 600.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .wrap(),
                        )
                        .child(
                            text(detail_line)
                                .font(mono(12.0, 500.0))
                                .color(Color::srgb(if has_cap_note {
                                    SAFETY_ORANGE
                                } else {
                                    TEXT_SECONDARY
                                }))
                                .wrap(),
                        ),
                )
                .child(
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(
                            icon_keycap(
                                format!("today_info_{b_idx}_{s_idx}"),
                                &ICON_INFO,
                                format!("Exercise info for {name}"),
                                38.0,
                                18.0,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.open_planned_exercise_info(b_idx, s_idx, tx);
                            }),
                        )
                        .children(s.active.is_none().then(|| {
                            icon_keycap(
                                format!("today_swap_{b_idx}_{s_idx}"),
                                &ICON_SWAP,
                                format!("Swap {name}"),
                                38.0,
                                18.0,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.overlay = Overlay::Swap {
                                    block_idx: b_idx,
                                    slot_idx: s_idx,
                                };
                                tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                            })
                        })),
                );
            card = card.child(row_el);
        }
        plan_rows = plan_rows.child(card);
    }

    if let Some(cap_note) = &s.plan.volume_cap_note {
        plan_rows = plan_rows.child(
            col()
                .key("today_volume_cap_note")
                .w_full()
                .px(10.0)
                .py(8.0)
                .gap(4.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text("VOLUME CAP")
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(cap_note.clone())
                        .font(mono(11.0, 500.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                ),
        );
    }

    // Optional session blocks budgeted inside target duration (Warm-up, Plyo, Cardio, Stretch)
    let toggle_cap = |key: &'static str, title: &'static str, sub: String, active: bool| -> El {
        let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
        let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
        let bottom_lip = if active { 1.0 } else { 3.0 };
        let title_col = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };
        let sub_col = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };

        col()
            .key(key)
            .role("button")
            .label(format!("{title} {sub}"))
            .focusable(true)
            .grow(1.0)
            .min_w(0.0)
            .h(46.0)
            .px(4.0)
            .radius(6.0)
            .fill(Color::srgb(fill))
            .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
            .center()
            .gap(1.0)
            .child(
                text(title)
                    .font(sans(12.0, 700.0))
                    .color(Color::srgb(title_col)),
            )
            .child(
                text(sub)
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(sub_col)),
            )
    };

    let warmup_sub = if s.include_warmup {
        let min_floor = if s.include_pre_set_warmups { 3 } else { 6 };
        format!("{}m", s.plan.warmup_min.max(min_floor))
    } else {
        "OFF".to_string()
    };
    let plyo_sub = if s.include_plyo {
        if s.plan.plyo_min > 0 {
            format!("{}m", s.plan.plyo_min)
        } else {
            "ON".to_string()
        }
    } else {
        "OFF".to_string()
    };
    let cardio_sub = if s.include_cardio {
        if s.plan.cardio_min > 0 {
            format!("{}m", s.plan.cardio_min)
        } else {
            "ON".to_string()
        }
    } else {
        "OFF".to_string()
    };
    let stretch_sub = if s.include_stretch {
        format!("{}m", s.plan.stretch_min.max(5))
    } else {
        "OFF".to_string()
    };

    let pre_set_warmup_count: usize = s
        .plan
        .blocks
        .iter()
        .flat_map(|b| b.exercises.iter())
        .map(|e| e.warmup_sets.len())
        .sum();
    let pre_set_sub = if s.include_pre_set_warmups {
        let sets_word = if pre_set_warmup_count == 1 {
            "set"
        } else {
            "sets"
        };
        if s.plan.pre_set_warmup_min > 0 {
            format!("{pre_set_warmup_count} {sets_word} · {}m", s.plan.pre_set_warmup_min)
        } else {
            "ON".to_string()
        }
    } else {
        "OFF".to_string()
    };
    let pre_set_fill = if s.include_pre_set_warmups {
        BG_KEYCAP_PRESSED
    } else {
        BG_KEYCAP
    };
    let pre_set_border = if s.include_pre_set_warmups {
        SAFETY_ORANGE
    } else {
        KEYCAP_LIP
    };
    let pre_set_lip = if s.include_pre_set_warmups { 1.0 } else { 3.0 };

    let mut toggles = col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(
                    toggle_cap("toggle_warmup", "Warm-up", warmup_sub, s.include_warmup)
                        .on_press(move |st: &mut State, tx: &mut Tx| st.toggle_warmup(now_ms, tx)),
                )
                .child(
                    toggle_cap("toggle_plyo", "Plyo", plyo_sub, s.include_plyo)
                        .on_press(move |st: &mut State, tx: &mut Tx| st.toggle_plyo(now_ms, tx)),
                )
                .child(
                    toggle_cap("toggle_cardio", "Cardio", cardio_sub, s.include_cardio)
                        .on_press(move |st: &mut State, tx: &mut Tx| st.toggle_cardio(now_ms, tx)),
                )
                .child(
                    toggle_cap("toggle_stretch", "Stretch", stretch_sub, s.include_stretch)
                        .on_press(move |st: &mut State, tx: &mut Tx| st.toggle_stretch(now_ms, tx)),
                ),
        )
        .child(
            row()
                .key("toggle_pre_set_warmups")
                .role("button")
                .label(format!("Pre-Set Warm-ups {pre_set_sub}"))
                .focusable(true)
                .w_full()
                .h(44.0)
                .px(12.0)
                .radius(6.0)
                .fill(Color::srgb(pre_set_fill))
                .border_sides(
                    [1.0, 1.0, pre_set_lip, 1.0],
                    Color::srgb(pre_set_border),
                )
                .justify_between()
                .items_center()
                .gap(8.0)
                .on_press(move |st: &mut State, tx: &mut Tx| st.toggle_pre_set_warmups(now_ms, tx))
                .child(
                    text("Pre-Set Warm-ups")
                        .font(sans(12.0, 700.0))
                        .color(Color::srgb(if s.include_pre_set_warmups {
                            SAFETY_ORANGE
                        } else {
                            TEXT_PRIMARY
                        })),
                )
                .child(
                    text(pre_set_sub)
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(if s.include_pre_set_warmups {
                            TEXT_PRIMARY
                        } else {
                            TEXT_SECONDARY
                        })),
                ),
        );

    if s.include_pre_set_warmups {
        let mut mode_row = row().key("today_pre_set_warmup_modes").w_full().gap(6.0);
        for (mode, key, label) in [
            (
                PreSetWarmupMode::SmartPerLift,
                "today_preset_warmup_smart",
                "Smart Per-Lift",
            ),
            (
                PreSetWarmupMode::PerMovementPattern,
                "today_preset_warmup_pattern",
                "Per Pattern",
            ),
        ] {
            let active = s.pre_set_warmup_mode == mode;
            mode_row = mode_row.child(
                keycap(key, label, active, 42.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .px(8.0)
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.set_workout_pre_set_warmup_mode(mode, now_ms, tx);
                    }),
            );
        }
        toggles = toggles.child(mode_row);
    }

    if let Some(note) = &s.plan.plyo_note {
        toggles = toggles.child(
            text(note.clone())
                .font(mono(11.0, 500.0))
                .color(Color::srgb(SOLAR_YELLOW))
                .wrap(),
        );
    }

    // Split Override keycap grid (3 rows: 3 + 3 + 2, all splits directly visible)
    let mut split_row_1 = row().w_full().gap(6.0);
    let mut split_row_2 = row().w_full().gap(6.0);
    let mut split_row_3 = row().w_full().gap(6.0);
    for (idx, &(kind, key, label)) in SPLIT_GRID.iter().enumerate() {
        let active = s.plan.chosen_split == kind;
        let btn = split_keycap(key, label, active)
            .on_press(move |st: &mut State, tx: &mut Tx| st.set_split(kind, now_ms, tx));
        if idx < 3 {
            split_row_1 = split_row_1.child(btn);
        } else {
            split_row_2 = split_row_2.child(btn);
        }
    }
    for &(kind, key, label) in &EXTRA_SPLITS {
        let active = s.plan.chosen_split == kind;
        split_row_3 = split_row_3.child(
            split_keycap(key, label, active)
                .on_press(move |st: &mut State, tx: &mut Tx| st.set_split(kind, now_ms, tx)),
        );
    }

    let split_section = col()
        .w_full()
        .gap(6.0)
        .child(split_row_1)
        .child(split_row_2)
        .child(split_row_3)
        .child(training_plan_link(s));

    // 6-option Time Budget row (guaranteed zero overflow at 360dp: 52dp x 48dp each)
    let mut dur_row = row().w_full().gap(4.0);
    for mins in DURATIONS {
        let active = s.target_duration_min == mins;
        dur_row = dur_row.child(
            duration_keycap(mins, active)
                .on_press(move |st: &mut State, tx: &mut Tx| st.set_duration(mins, now_ms, tx)),
        );
    }

    // Active workout banner (when paused on Today or recovered on cold launch)
    let active_banner_and_cta: Option<(El, String)> = s.active.as_ref().map(|active| {
        let elapsed_sec = ((now_ms - active.started_at_ms) / 1000).max(0);
        let logged_count = active.all_session_sets.len();
        let sets_word = if logged_count == 1 { "set" } else { "sets" };
        let cur_blk = (active.block_idx + 1).min(active.blocks.len().max(1));
        let total_blk = active.blocks.len().max(1);

        let stale = active.is_stale(now_ms);
        let phase_badge: Option<(String, u32)> = match active.phase {
            _ if stale => None,
            WorkoutPhase::LongRest => {
                let rest_elapsed = ((now_ms - active.rest_started_at_ms) / 1000) as i32;
                let rem_sec = active.rest_duration_sec - rest_elapsed;
                if rem_sec < 0 {
                    Some((
                        format!("OVER +{}", format_mmss((-rem_sec) as i64)),
                        TEXT_PRIMARY,
                    ))
                } else {
                    Some((format!("REST {}", format_mmss(rem_sec as i64)), SIGNAL_TEAL))
                }
            }
            WorkoutPhase::ShortPause => {
                let rest_elapsed = ((now_ms - active.rest_started_at_ms) / 1000) as i32;
                let rem_sec = (active.rest_duration_sec - rest_elapsed).max(0);
                Some((format!("PAUSE {rem_sec}s"), SOLAR_YELLOW))
            }
            WorkoutPhase::WarmupSet => Some(("WARM-UP".to_string(), SAFETY_ORANGE)),
            WorkoutPhase::ActiveSet => None,
        };

        let status_note: Option<String> = if stale {
            Some(format!(
                "Last active: {}",
                format_relative_age(active.last_activity_ms() / 1000, now_ms / 1000)
            ))
        } else if s.active_recovered {
            Some("Recovered after restart · Your logged sets are safe".to_string())
        } else {
            None
        };

        let mut line1 = row()
            .w_full()
            .justify_between()
            .items_center()
            .gap(8.0)
            .child(
                text(if stale {
                    "UNFINISHED WORKOUT".to_string()
                } else {
                    format!("WORKOUT IN PROGRESS · {}", format_mmss(elapsed_sec))
                })
                .font(mono(11.0, 700.0))
                .color(Color::srgb(SAFETY_ORANGE))
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
            );
        if let Some((badge_text, badge_color)) = &phase_badge {
            line1 = line1.child(
                text(badge_text.clone())
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(*badge_color)),
            );
        }

        let mut banner = col()
            .key("today_resume_banner")
            .w_full()
            .px(12.0)
            .py(12.0)
            .gap(6.0)
            .radius(8.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
            .child(line1)
            .child(
                text(format!(
                    "{} · Block {cur_blk} of {total_blk} · {logged_count} {sets_word} logged",
                    active
                        .custom_workout_name
                        .as_deref()
                        .unwrap_or_else(|| split_label(active.split_kind))
                ))
                .font(sans(15.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .wrap(),
            );

        if let Some(note) = status_note {
            banner = banner.child(
                text(note)
                    .font(mono(11.0, 500.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .wrap(),
            );
        }

        let actions = row()
            .w_full()
            .gap(8.0)
            .pt(2.0)
            .child(
                keycap("today_finish_active_btn", "Finish / Save", false, 48.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.finalize_workout(now_ms, tx);
                    }),
            )
            .child(
                el().key("today_discard_active_btn")
                    .role("button")
                    .label("Discard active workout")
                    .focusable(true)
                    .grow(1.0)
                    .min_w(0.0)
                    .h(48.0)
                    .px(12.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_KEYCAP))
                    .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
                    .center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.request_discard_active_workout(now_ms, tx);
                    })
                    .child(
                        text("Discard")
                            .font(sans(14.0, 700.0))
                            .color(Color::srgb(STATE_FATIGUED)),
                    ),
            );
        banner = banner.child(actions);

        let cta_label = match phase_badge {
            _ if stale => "RESUME WORKOUT".to_string(),
            Some((badge, _)) => format!("RESUME  —  {badge}"),
            None => format!("RESUME WORKOUT  —  {}", format_mmss(elapsed_sec)),
        };
        (banner, cta_label)
    });

    // Scrollable middle region
    let mut scroll_body = col()
        .key("today_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default());

    let mut resume_cta_label: Option<String> = None;
    if let Some((banner, cta)) = active_banner_and_cta {
        scroll_body = scroll_body.child(banner);
        resume_cta_label = Some(cta);
    }

    scroll_body = scroll_body.child(hero_header.key("today_hero_header"));
    // The re-entry choice is about starting a workout, so it waits until none is running.
    if let Some(banner) = reacclimation_banner.filter(|_| s.active.is_none()) {
        scroll_body = scroll_body.child(banner);
    }
    scroll_body = scroll_body
        .child(gauges)
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(8.0)
                .child(
                    text(if s.active.is_some() {
                        "NEXT PLAN"
                    } else {
                        "TODAY'S PLAN"
                    })
                    .key("today_plan_heading")
                    .font(mono(12.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    keycap(
                        "today_custom_workouts_btn",
                        if s.custom_workouts.is_empty() {
                            "Saved Workouts".to_string()
                        } else {
                            format!("Saved ({})", s.custom_workouts.len())
                        },
                        false,
                        36.0,
                    )
                    .px(10.0)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.open_custom_workouts_library(tx);
                    }),
                ),
        )
        .child(plan_rows.key("today_plan_rows"))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(
                    keycap(
                        "today_add_exercise_btn",
                        "+ Add Exercise",
                        false,
                        48.0,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .px(8.0)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.open_add_exercise_picker(AddExerciseTarget::TodayPlan, tx);
                    }),
                )
                .child(
                    keycap(
                        "today_customize_plan_btn",
                        "Customize Plan",
                        false,
                        48.0,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .px(8.0)
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.open_custom_builder_from_today_plan(now_ms, tx);
                    }),
                ),
        )
        .child(toggles.key("today_toggles"));

    if s.active.is_some() {
        scroll_body = scroll_body.child(
            text("Changes here apply to your next workout, not the one in progress.")
                .key("today_active_preview_note")
                .font(mono(11.0, 500.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    }

    scroll_body = scroll_body
        .child(
            text("OVERRIDE SPLIT")
                .key("today_override_heading")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(split_section.key("today_split_section"))
        .child(
            text("TIME BUDGET")
                .key("today_time_budget_heading")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(dur_row.key("today_dur_row"))
        .child(
            text("Exercise data by RepDB (repdb.co)")
                .key("today_repdb_attribution")
                .font(mono(11.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );

    let start_btn = if let Some(cta_label) = resume_cta_label {
        primary_cta("resume_workout_btn", cta_label, false)
            .on_press(move |st: &mut State, tx: &mut Tx| st.resume_active_workout(now_ms, tx))
    } else if s.plan.blocks.is_empty() && s.plan.volume_cap_note.is_some() {
        primary_cta("start_workout_btn", "WEEKLY TARGETS MET", true)
            .on_press(move |st: &mut State, tx: &mut Tx| st.start_workout(now_ms, tx))
    } else {
        let has_blocks = !s.plan.blocks.is_empty();
        let cta_label = if has_blocks {
            format!(
                "START {} — DONE BY {finish_hhmm}",
                split_label(s.plan.chosen_split).to_uppercase()
            )
        } else {
            "OPEN EQUIPMENT".to_string()
        };
        el().key("start_workout_btn")
            .role("button")
            .label(cta_label.clone())
            .focusable(true)
            .w_full()
            .h(70.0)
            .px(10.0)
            .radius(8.0)
            .fill(Color::srgb(SAFETY_ORANGE))
            .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(ORANGE_LIP))
            .center()
            .child(
                text(cta_label)
                    .font(mono(14.0, 700.0))
                    .color(Color::srgb(BG_CANVAS)),
            )
            .on_press(move |st: &mut State, tx: &mut Tx| {
                if st.plan.blocks.is_empty() {
                    st.open_equipment_manager(tx);
                } else {
                    st.start_workout(now_ms, tx);
                }
            })
    };

    col()
        .key("today_screen")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(top_bar)
        .child(scroll_body)
        .child(
            el().w_full()
                .pt(6.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .fill(Color::srgb(BG_RECESS))
                .child(start_btn),
        )
}
