//! Today Launchpad — "Recommend, Never Force" (DESIGN.md §6.D).

use anyset_domain::{ExecutionMode, MuscleGroup, SplitKind};
use anyset_engine::BlockRole;
use rune::{Color, Cx, El, ScrollSpec, Tx, col, el, row, text};

use crate::app::{
    Overlay, State, execution_mode_badge, format_finish_clock, format_lb, is_conditioning_mode,
    short_unit_label, split_label,
};
use crate::theme::{
    BG_CANVAS, BG_KEYCAP, BG_KEYCAP_PRESSED, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, ICON_INFO,
    ICON_SWAP, KEYCAP_LIP, ORANGE_LIP, SAFETY_ORANGE, SIGNAL_TEAL, SOLAR_YELLOW, SUPERSET_VIOLET,
    TEXT_PRIMARY, TEXT_SECONDARY, header_keycap, icon_keycap, mono, recovery_gauge, sans,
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

pub fn today_screen(s: &State, cx: &mut Cx<State>) -> El {
    let now_ms = cx.unix_ms();
    let next_min_ms = ((now_ms / 60_000) + 1) * 60_000;
    cx.wake_at_unix(next_min_ms);
    let offset_sec = s.platform.local_utc_offset_sec(now_ms / 1000);
    let finish_hhmm = format_finish_clock(now_ms, s.plan.estimated_duration_min, offset_sec);

    let loc_name = s
        .active_location()
        .map(|l| l.name.as_str())
        .unwrap_or("Home Gym");
    let eq_count = s.available_equipment_count();

    let pending = s.pending_outbox_count();
    let sync_label = match &s.sync_status {
        crate::app::SyncStatus::Syncing => "Sync…".to_string(),
        crate::app::SyncStatus::Synced { .. } if pending == 0 => "Sync ✓".to_string(),
        _ if pending > 0 => format!("Sync ({pending})"),
        _ => "Sync".to_string(),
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
    let rec_tag = if is_overridden {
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

    // Compact 4-row muscle recovery gauges
    let gauge_muscles = [
        ("Chest", MuscleGroup::Chest),
        ("Back / Lats", MuscleGroup::Lats),
        ("Quads", MuscleGroup::Quads),
        ("Hamstrings", MuscleGroup::Hamstrings),
    ];
    let mut gauges = col()
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(6.0)
        .radius(8.0)
        .fill(Color::srgb(BG_SLAB))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP));
    for (label, m) in gauge_muscles {
        let ready = s
            .recovery
            .muscles
            .get(&m)
            .map(|ms| ms.readiness)
            .unwrap_or(1.0);
        gauges = gauges.child(recovery_gauge(label, ready));
    }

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
            let unit = short_unit_label(spec);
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
                        format_lb(ex.display_setting_lb)
                    )
                } else {
                    format!("{} rounds · {badge}", block.sets)
                }
            } else if ex.display_setting_lb > 0.0 {
                format!(
                    "{}×{}-{} @ {} {unit}",
                    block.sets,
                    ex.reps_min,
                    ex.reps_max,
                    format_lb(ex.display_setting_lb)
                )
            } else {
                format!("{}×{}-{} reps", block.sets, ex.reps_min, ex.reps_max)
            };
            let cap_note = if is_conditioning_mode(block.execution_mode) {
                None
            } else {
                ex.cap_adaptation.as_ref().map(|c| {
                    format!(
                        "Capped at {} — {}-{} reps",
                        format_lb(c.capped_setting_lb),
                        c.adapted_reps.0,
                        c.adapted_reps.1
                    )
                })
            };

            let has_cap_note = cap_note.is_some();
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
                            text(cap_note.unwrap_or(target))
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
                        .child(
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
                            }),
                        ),
                );
            card = card.child(row_el);
        }
        plan_rows = plan_rows.child(card);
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
        format!("{}m", s.plan.warmup_min.max(6))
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

    let mut toggles = col().w_full().gap(4.0).child(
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
    );

    if let Some(note) = &s.plan.plyo_note {
        toggles = toggles.child(
            text(note.clone())
                .font(mono(11.0, 500.0))
                .color(Color::srgb(SOLAR_YELLOW))
                .wrap(),
        );
    }

    // 3x2 Split Override keycap grid + expandable More splits row
    let mut split_row_1 = row().w_full().gap(6.0);
    let mut split_row_2 = row().w_full().gap(6.0);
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

    let extra_active = matches!(
        s.plan.chosen_split,
        SplitKind::ArmsDelts | SplitKind::ChestBack
    );
    let more_open = s.show_more_splits || extra_active;
    let more_label = if extra_active {
        format!(
            "Extra splits · {} active",
            split_label(s.plan.chosen_split)
        )
    } else if more_open {
        "Hide extra splits ▴".to_string()
    } else {
        "More splits: Arms & Delts, Chest & Back ▾".to_string()
    };
    let more_toggle = el()
        .key("split_more_toggle")
        .role("button")
        .label(more_label.clone())
        .focusable(true)
        .w_full()
        .h(48.0)
        .px(10.0)
        .radius(6.0)
        .fill(Color::srgb(if more_open {
            BG_KEYCAP_PRESSED
        } else {
            BG_KEYCAP
        }))
        .border_sides(
            [1.0, 1.0, if more_open { 1.0 } else { 3.0 }, 1.0],
            Color::srgb(if more_open {
                BORDER_HAIRLINE
            } else {
                KEYCAP_LIP
            }),
        )
        .center()
        .child(
            text(more_label)
                .font(sans(13.0, 600.0))
                .color(Color::srgb(if more_open {
                    TEXT_PRIMARY
                } else {
                    TEXT_SECONDARY
                })),
        )
        .on_press(|st: &mut State, tx: &mut Tx| st.toggle_more_splits(tx));

    let mut split_section = col()
        .w_full()
        .gap(6.0)
        .child(split_row_1)
        .child(split_row_2)
        .child(more_toggle);

    if more_open {
        let mut split_row_3 = row().w_full().gap(6.0);
        for &(kind, key, label) in &EXTRA_SPLITS {
            let active = s.plan.chosen_split == kind;
            split_row_3 = split_row_3.child(
                split_keycap(key, label, active)
                    .on_press(move |st: &mut State, tx: &mut Tx| st.set_split(kind, now_ms, tx)),
            );
        }
        split_section = split_section.child(split_row_3);
    }

    // 6-option Time Budget row (guaranteed zero overflow at 360dp: 52dp x 48dp each)
    let mut dur_row = row().w_full().gap(4.0);
    for mins in DURATIONS {
        let active = s.target_duration_min == mins;
        dur_row = dur_row.child(
            duration_keycap(mins, active)
                .on_press(move |st: &mut State, tx: &mut Tx| st.set_duration(mins, now_ms, tx)),
        );
    }

    // Scrollable middle region
    let scroll_body = col()
        .key("today_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(hero_header)
        .child(gauges)
        .child(
            text("TODAY'S PLAN")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(plan_rows)
        .child(toggles)
        .child(
            text("OVERRIDE SPLIT")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(split_section)
        .child(
            text("TIME BUDGET")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(dur_row)
        .child(
            text("Exercise data by RepDB (repdb.co)")
                .font(mono(11.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );

    let has_blocks = !s.plan.blocks.is_empty();
    let cta_label = if has_blocks {
        format!(
            "START {} — DONE BY {finish_hhmm}",
            split_label(s.plan.chosen_split).to_uppercase()
        )
    } else {
        "OPEN EQUIPMENT".to_string()
    };
    let start_btn = el()
        .key("start_workout_btn")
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
        });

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
