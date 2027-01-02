//! Field Instrument Overlays — Mid-Screen Lookahead (with Complete Early),
//! Exercise Info Sheet (Warm Bone Faceplate + Cap Math + Last Time + RepDB Cues),
//! Mid-Block Swap Sheet, RIR Help, and Location Picker.

use anyset_android_bridge::RestAlertMode;
use anyset_domain::{
    EquipmentConstraint, ExerciseCategory, ExecutionMode, ExercisePreference, LoadDisplayMode,
    MovementPattern, MuscleGroup, MuscleTarget, PRIORITY_EXTRA_SETS, PreSetWarmupMode, SetKind,
};
use rune::{Align, Color, Cx, El, ScrollSpec, Tx, col, el, icon, row, text, text_input};

use crate::app::{
    AddExerciseTarget, HistoryImportStep, HistoryPrSort, HistoryTab, InfoReturn,
    MAX_SPECIALIZED_MUSCLES, MuscleSheetTab, Overlay, State, VisionScanState, block_min_rounds,
    catalog_category_label, default_load_display_for_equipment, equipment_label, format_lb,
    format_relative_age, format_utc_date, history_display_weight_lb, is_conditioning_mode,
    is_erg_equipment, is_loaded_conditioning_equipment, load_display_label,
    matches_equipment_filter, muscle_label, muscle_slug, pattern_label, readiness_status_word,
    split_label,
};
use crate::units::{
    DistanceUnit, WeightUnit, default_coarse_delta_display, display_step_in_unit, display_weight,
    equipment_step_presets, plate_max_delta_display, sheet_pin_presets, sheet_step_presets,
    step_in_display_unit, to_canonical_lb,
};
use crate::assets::{equipment_fallback_code, exercise_fallback_code};
use crate::seed::{EQUIPMENT_CATALOG, LocationPreset};
use crate::theme::{
    BG_CANVAS, BG_KEYCAP, BG_KEYCAP_PRESSED, BG_RECESS, BG_SLAB, BORDER_HAIRLINE,
    ICON_CHEVRON_DOWN, ICON_CHEVRON_RIGHT, ICON_EDIT, ICON_INFO, ICON_RESET, ICON_SWAP,
    KEYCAP_LIP, ORANGE_LIP, SAFETY_ORANGE, SOLAR_YELLOW, STATE_FATIGUED, STATE_READY,
    SUPERSET_VIOLET, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, bone_faceplate, e1rm_bar_sparkline,
    header_keycap, icon_keycap, keycap, mono, primary_cta, readiness_color, readiness_pips,
    recovery_gauge, sans, start_peak_faceplate, thumbnail_faceplate,
};
use crate::ui::equipment::{category_filter_grid, equipment_search_bar};

#[derive(Clone, Copy)]
pub(crate) struct SafeInsets {
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
    pub(crate) left: f32,
}

pub fn overlay_layer(s: &State, cx: &mut Cx<State>) -> Option<El> {
    let now_ms = cx.unix_ms();
    let scale = cx.env().scale;
    let [top, right, bottom, left] = cx.safe_area();
    let insets = SafeInsets {
        top,
        right,
        bottom: bottom.max(cx.keyboard_inset()),
        left,
    };
    match &s.overlay {
        Overlay::None => None,
        Overlay::LocationPicker => Some(location_picker_sheet(s, now_ms, insets)),
        Overlay::NewLocation => Some(new_location_sheet(s, now_ms, insets)),
        Overlay::AddEquipment => Some(add_equipment_sheet(s, now_ms, scale, insets)),
        Overlay::EquipmentEditor { equipment_id } => Some(equipment_editor_sheet(
            s,
            equipment_id,
            now_ms,
            scale,
            insets,
        )),
        Overlay::EditWeightIncrement { equipment_id } => Some(edit_weight_increment_sheet(
            s,
            equipment_id,
            now_ms,
            insets,
        )),
        Overlay::VisionScan => Some(vision_scan_sheet(s, now_ms, insets)),
        Overlay::History => Some(history_sheet(s, now_ms, insets)),
        Overlay::ExerciseCatalog => Some(exercise_catalog_sheet(s, scale, insets)),
        Overlay::CustomExerciseEditor { editing_id, .. } => Some(custom_exercise_editor_sheet(
            s,
            editing_id.as_deref(),
            now_ms,
            insets,
        )),
        Overlay::ConfirmDeleteCustomExercise { exercise_id } => {
            Some(confirm_delete_custom_exercise_sheet(
                s,
                exercise_id,
                now_ms,
                insets,
            ))
        }
        Overlay::TrainingPlan => Some(bottom_sheet(
            "training_plan_sheet",
            "Training Plan",
            insets,
            training_plan_section(s, now_ms),
        )),
        Overlay::MuscleReadiness { tab } => Some(muscle_readiness_sheet(s, *tab, now_ms, insets)),
        Overlay::SessionDetail { session_id } => {
            Some(session_detail_sheet(s, session_id, now_ms, insets))
        }
        Overlay::ConfirmDeleteSession { session_id } => {
            Some(confirm_delete_session_sheet(s, session_id, now_ms, insets))
        }
        Overlay::ImportOpenSet => Some(import_openset_sheet(s, now_ms, insets)),
        Overlay::ImportHistory { step } => Some(import_history_sheet(s, *step, now_ms, insets)),
        Overlay::CustomWorkouts => Some(crate::ui::custom_workouts::custom_workouts_sheet(
            s, now_ms, insets,
        )),
        Overlay::CustomWorkoutBuilder => Some(
            crate::ui::custom_workouts::custom_workout_builder_sheet(s, now_ms, insets),
        ),
        Overlay::CustomBlockEditor { block_idx } => Some(
            crate::ui::custom_workouts::custom_block_editor_sheet(s, *block_idx, now_ms, insets),
        ),
        Overlay::ConfirmDeleteCustomWorkout { workout_id } => Some(
            crate::ui::custom_workouts::confirm_delete_custom_workout_sheet(
                s, workout_id, now_ms, insets,
            ),
        ),
        Overlay::ConfirmDiscardCustomDraft => Some(
            crate::ui::custom_workouts::confirm_discard_custom_draft_sheet(insets),
        ),
        Overlay::RirHelp => Some(rir_help_sheet(insets)),
        Overlay::Settings => Some(settings_sync_sheet(s, now_ms, insets)),
        Overlay::Lookahead => Some(lookahead_sheet(s, now_ms, insets)),
        Overlay::ConfirmEndWorkout => Some(confirm_end_workout_sheet(s, now_ms, insets)),
        Overlay::ConfirmDiscardWorkout => Some(confirm_discard_workout_sheet(s, now_ms, insets)),
        Overlay::Info {
            exercise_id,
            block_idx,
            slot_idx,
            return_to,
        } => Some(info_sheet(
            s,
            exercise_id,
            *block_idx,
            *slot_idx,
            return_to.clone(),
            now_ms,
            scale,
            insets,
        )),
        Overlay::Swap {
            block_idx,
            slot_idx,
        } => Some(swap_sheet(s, *block_idx, *slot_idx, now_ms, scale, insets)),
        Overlay::EditLoggedSet { block_idx, set_id } => {
            Some(edit_logged_set_sheet(s, *block_idx, set_id, now_ms, insets))
        }
        Overlay::AddExercisePicker { target } => {
            Some(add_exercise_picker_sheet(s, *target, now_ms, scale, insets))
        }
    }
}

/// Edge-to-edge full-screen sheet respecting Android status bar, gesture bar, and IME keyboard.
pub(crate) fn modal_shell(
    key: &'static str,
    title: impl Into<String>,
    insets: SafeInsets,
    content: El,
) -> El {
    modal_shell_with_close_label(key, title, "Close", insets, content)
}

pub(crate) fn modal_shell_with_close_label(
    key: &'static str,
    title: impl Into<String>,
    close_label: &'static str,
    insets: SafeInsets,
    content: El,
) -> El {
    modal_shell_with_header_actions(key, title, close_label, None, insets, content)
}

fn modal_shell_with_header_actions(
    key: &'static str,
    title: impl Into<String>,
    close_label: &'static str,
    header_extra: Option<El>,
    insets: SafeInsets,
    content: El,
) -> El {
    let mut actions = row().gap(6.0).items_center();
    if let Some(extra) = header_extra {
        actions = actions.child(extra);
    }
    actions = actions.child(header_keycap("overlay_close_btn", close_label).on_press(
        |st: &mut State, tx: &mut Tx| {
            st.dismiss_current_overlay(tx);
        },
    ));

    col()
        .key(key)
        .role("dialog")
        .modal_tx(false, |st: &mut State, tx: &mut Tx| {
            st.dismiss_current_overlay(tx);
        })
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .w_full()
        .h_full()
        .min_h(0.0)
        .pt(12.0 + insets.top)
        .pr(14.0 + insets.right)
        .pb(14.0 + insets.bottom)
        .pl(14.0 + insets.left)
        .gap(10.0)
        .fill(Color::srgb(BG_SLAB))
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(8.0)
                .pb(8.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text(title.into())
                        .font(sans(18.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                )
                .child(actions),
        )
        .child(content)
}

/// Compact edge-to-edge bottom sheet with tap-outside scrim dismiss and proper safe-area insets.
fn bottom_sheet(key: &'static str, title: impl Into<String>, insets: SafeInsets, content: El) -> El {
    bottom_sheet_inner(key, title, "Close", insets, content)
}

fn bottom_sheet_with_close_label(
    key: &'static str,
    title: impl Into<String>,
    close_label: &'static str,
    insets: SafeInsets,
    content: El,
) -> El {
    bottom_sheet_inner(key, title, close_label, insets, content)
}

fn bottom_sheet_inner(
    key: &'static str,
    title: impl Into<String>,
    close_label: &'static str,
    insets: SafeInsets,
    content: El,
) -> El {
    let close_btn =
        header_keycap("overlay_close_btn", close_label).on_press(|st: &mut State, tx: &mut Tx| {
            st.dismiss_current_overlay(tx);
        });

    col()
        .key(key)
        .role("dialog")
        .modal_tx(false, |st: &mut State, tx: &mut Tx| {
            st.dismiss_current_overlay(tx);
        })
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .w_full()
        .h_full()
        .min_h(0.0)
        .pt(48.0 + insets.top)
        .fill(Color::srgba_u8(9, 11, 10, 200))
        .child(
            // Tapping the dimmed backdrop dismisses the sheet
            el().key("sheet_backdrop")
                .w_full()
                .grow(1.0)
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.dismiss_current_overlay(tx);
                }),
        )
        .child(
            col()
                .key(format!("{key}_panel"))
                .w_full()
                .min_h(0.0)
                .pt(14.0)
                .pr(14.0 + insets.right)
                .pb(16.0 + insets.bottom)
                .pl(14.0 + insets.left)
                .gap(12.0)
                .fill(Color::srgb(BG_SLAB))
                .border_sides([2.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .pb(8.0)
                        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            text(title.into())
                                .font(sans(18.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(close_btn),
                )
                .child(content),
        )
}

/// Bottom-anchored Up Next Queue sheet covering the bottom thumb stack cleanly with tap-outside dismiss.
fn lookahead_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let Some(active) = &s.active else {
        return el();
    };
    let cur_blk = active.blocks.get(active.block_idx);
    let is_cur_superset = cur_blk.is_some_and(|b| b.execution_mode == ExecutionMode::Superset);
    let cur_title = cur_blk
        .and_then(|b| {
            if b.execution_mode == ExecutionMode::Superset {
                Some("superset".to_string())
            } else {
                b.slots
                    .first()
                    .and_then(|sl| s.catalog.get(&sl.exercise_id))
                    .map(|e| e.name.clone())
            }
        })
        .unwrap_or_else(|| "exercise".into());
    let logged_n = cur_blk.map(|b| b.logged_sets.len()).unwrap_or(0);
    let total_m = cur_blk.map(|b| b.total_rounds as usize).unwrap_or(0);

    let mut queue = col()
        .w_full()
        .max_h(400.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    for (idx, blk) in active.blocks.iter().enumerate() {
        let is_cur = idx == active.block_idx;
        let is_ss = blk.execution_mode == ExecutionMode::Superset;
        let names: Vec<String> = blk
            .slots
            .iter()
            .map(|sl| {
                s.catalog
                    .get(&sl.exercise_id)
                    .map(|e| e.name.clone())
                    .unwrap_or_else(|| sl.exercise_id.clone())
            })
            .collect();
        let status = if blk.completed {
            "DONE".to_string()
        } else if is_cur {
            format!("NOW · {}/{}", blk.current_round, blk.total_rounds)
        } else {
            format!(
                "UPCOMING · {} {}",
                blk.total_rounds,
                if is_ss { "rds" } else { "sets" }
            )
        };

        let is_multi_slot = blk.slots.len() > 1;
        let mut row_card = col()
            .key(format!("lookahead_blk_{idx}"))
            .w_full()
            .px(10.0)
            .py(10.0)
            .gap(8.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides(
                [1.0, 1.0, 1.0, if is_ss { 3.0 } else { 1.0 }],
                Color::srgb(if is_cur {
                    SAFETY_ORANGE
                } else if is_ss {
                    SUPERSET_VIOLET
                } else {
                    BORDER_HAIRLINE
                }),
            );

        if is_multi_slot {
            let group_tag = blk
                .group_label
                .as_deref()
                .map(|g| format!("SUPERSET {g}"))
                .unwrap_or_else(|| "SUPERSET".to_string());
            row_card = row_card.child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .child(
                        text(group_tag)
                            .font(mono(11.0, 700.0))
                            .color(Color::srgb(SUPERSET_VIOLET)),
                    )
                    .child(
                        text(status)
                            .font(mono(11.0, 700.0))
                            .color(Color::srgb(if is_cur {
                                SAFETY_ORANGE
                            } else {
                                TEXT_SECONDARY
                            })),
                    ),
            );

            for (s_idx, sl) in blk.slots.iter().enumerate() {
                let slot_ex_id = sl.exercise_id.clone();
                let slot_name = names
                    .get(s_idx)
                    .cloned()
                    .unwrap_or_else(|| sl.exercise_id.clone());
                let slot_badge = blk
                    .group_label
                    .as_deref()
                    .map(|g| format!("{g}{}", s_idx + 1))
                    .unwrap_or_else(|| format!("{}", s_idx + 1));

                let mut slot_row = row()
                    .key(format!("lookahead_blk_{idx}_slot_{s_idx}"))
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
                                text(slot_badge)
                                    .font(mono(10.0, 700.0))
                                    .color(Color::srgb(SUPERSET_VIOLET)),
                            )
                            .child(
                                text(slot_name.clone())
                                    .font(sans(14.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .wrap(),
                            ),
                    );

                if !blk.completed {
                    slot_row = slot_row.child(
                        row()
                            .gap(6.0)
                            .items_center()
                            .child(
                                icon_keycap(
                                    format!("la_info_{idx}_{s_idx}"),
                                    &ICON_INFO,
                                    format!("Info for {slot_name}"),
                                    48.0,
                                    20.0,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.open_exercise_info(
                                        slot_ex_id.clone(),
                                        Some(idx),
                                        Some(s_idx),
                                        InfoReturn::Lookahead,
                                        tx,
                                    );
                                }),
                            )
                            .child(
                                icon_keycap(
                                    format!("la_swap_{idx}_{s_idx}"),
                                    &ICON_SWAP,
                                    format!("Swap {slot_name}"),
                                    48.0,
                                    20.0,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.overlay = Overlay::Swap {
                                        block_idx: idx,
                                        slot_idx: s_idx,
                                    };
                                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                                }),
                            ),
                    );
                }

                row_card = row_card.child(slot_row);
            }
        } else {
            row_card = row_card.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text(names.join(" + "))
                            .font(sans(14.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .wrap(),
                    )
                    .child(
                        text(status)
                            .font(mono(11.0, 700.0))
                            .color(Color::srgb(if is_cur {
                                SAFETY_ORANGE
                            } else {
                                TEXT_SECONDARY
                            }))
                            .wrap(),
                    ),
            );
        }

        if !blk.completed {
            let min_rounds = block_min_rounds(blk);
            let at_min = blk.total_rounds <= min_rounds;
            let at_max = blk.total_rounds >= 10;
            let unit_word = if is_ss { "rds" } else { "sets" };

            let dec_btn = el()
                .key(format!("la_sets_dec_{idx}"))
                .role("button")
                .label(format!("Decrease {unit_word} for block {}", idx + 1))
                .focusable(true)
                .w(48.0)
                .h(48.0)
                .radius(6.0)
                .fill(Color::srgb(if at_min { BG_RECESS } else { BG_KEYCAP }))
                .border_sides(
                    [1.0, 1.0, if at_min { 1.0 } else { 3.0 }, 1.0],
                    Color::srgb(if at_min { BORDER_HAIRLINE } else { KEYCAP_LIP }),
                )
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.adjust_active_block_sets(idx, -1, now_ms, tx);
                })
                .child(
                    text("−")
                        .font(mono(20.0, 700.0))
                        .color(Color::srgb(if at_min {
                            TEXT_SECONDARY
                        } else {
                            TEXT_PRIMARY
                        })),
                );

            let inc_btn = el()
                .key(format!("la_sets_inc_{idx}"))
                .role("button")
                .label(format!("Increase {unit_word} for block {}", idx + 1))
                .focusable(true)
                .w(48.0)
                .h(48.0)
                .radius(6.0)
                .fill(Color::srgb(if at_max { BG_RECESS } else { BG_KEYCAP }))
                .border_sides(
                    [1.0, 1.0, if at_max { 1.0 } else { 3.0 }, 1.0],
                    Color::srgb(if at_max { BORDER_HAIRLINE } else { KEYCAP_LIP }),
                )
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.adjust_active_block_sets(idx, 1, now_ms, tx);
                })
                .child(
                    text("+")
                        .font(mono(20.0, 700.0))
                        .color(Color::srgb(if at_max {
                            TEXT_SECONDARY
                        } else {
                            TEXT_PRIMARY
                        })),
                );

            let stepper = row()
                .gap(6.0)
                .items_center()
                .child(dec_btn)
                .child(
                    text(format!("{} {unit_word}", blk.total_rounds))
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .min_w(54.0)
                        .align(Align::Center),
                )
                .child(inc_btn);

            if is_multi_slot {
                row_card = row_card.child(
                    row()
                        .w_full()
                        .pt(6.0)
                        .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .child(stepper)
                        .child(
                            text("SHARED ROUNDS")
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        ),
                );
            } else {
                let first_ex_id = blk
                    .slots
                    .first()
                    .map(|sl| sl.exercise_id.clone())
                    .unwrap_or_default();
                let first_ex_name = names
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "exercise".to_string());

                row_card = row_card.child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .child(stepper)
                        .child(
                            row()
                                .gap(6.0)
                                .items_center()
                                .child(
                                    icon_keycap(
                                        format!("la_info_{idx}"),
                                        &ICON_INFO,
                                        format!("Info for {first_ex_name}"),
                                        48.0,
                                        20.0,
                                    )
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.open_exercise_info(
                                            first_ex_id.clone(),
                                            Some(idx),
                                            Some(0),
                                            InfoReturn::Lookahead,
                                            tx,
                                        );
                                    }),
                                )
                                .child(
                                    icon_keycap(
                                        format!("la_swap_{idx}"),
                                        &ICON_SWAP,
                                        format!("Swap {first_ex_name}"),
                                        48.0,
                                        20.0,
                                    )
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.overlay = Overlay::Swap {
                                            block_idx: idx,
                                            slot_idx: 0,
                                        };
                                        tx.haptic(rune::Haptic::Impact(
                                            rune::ImpactStrength::Light,
                                        ));
                                    }),
                                ),
                        ),
                );
            }
        }
        queue = queue.child(row_card);
    }

    let action_title = match (logged_n == 0, is_cur_superset) {
        (true, true) => "Skip current superset",
        (true, false) => "Skip current exercise",
        (false, true) => "Complete superset early",
        (false, false) => "Complete exercise early",
    };
    let action_sub = if is_cur_superset {
        format!("{logged_n} of {total_m} rounds logged")
    } else {
        format!("{cur_title} · {logged_n} of {total_m} logged")
    };
    let complete_early_btn = el()
        .key("complete_early_btn")
        .role("button")
        .label(format!("{action_title} ({action_sub})"))
        .focusable(true)
        .w_full()
        .min_h(52.0)
        .px(12.0)
        .py(10.0)
        .radius(6.0)
        .fill(Color::srgb(BG_KEYCAP))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
        .center()
        .on_press(move |st: &mut State, tx: &mut Tx| st.complete_current_block_early(now_ms, tx))
        .child(
            col()
                .w_full()
                .min_w(0.0)
                .items_center()
                .gap(2.0)
                .child(
                    text(action_title)
                        .key("complete_early_title")
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .align(Align::Center)
                        .wrap(),
                )
                .child(
                    text(action_sub)
                        .key("complete_early_sub")
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .align(Align::Center)
                        .wrap(),
                ),
        );

    let add_ex_btn = keycap(
        "la_add_exercise_btn",
        "+ Add Exercise to Workout",
        false,
        52.0,
    )
    .w_full()
    .on_press(|st: &mut State, tx: &mut Tx| {
        st.open_add_exercise_picker(AddExerciseTarget::ActiveWorkout, tx);
    });

    bottom_sheet(
        "lookahead_sheet",
        "Up Next Queue",
        insets,
        col()
            .w_full()
            .min_h(0.0)
            .gap(10.0)
            .child(queue)
            .child(add_ex_btn)
            .child(complete_early_btn),
    )
}

fn workout_timer_display_controls(s: &State, now_ms: i64) -> El {
    let mut alert_row = row().w_full().gap(6.0);
    for mode in RestAlertMode::ALL {
        let active = s.rest_alert_mode == mode;
        alert_row = alert_row.child(
            keycap(
                format!("alert_mode_{}", mode.as_setting_str()),
                mode.label(),
                active,
                42.0,
            )
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.set_rest_alert_mode(mode, now_ms, tx);
            }),
        );
    }

    col()
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .child(
            text("WORKOUT TIMER & DISPLAY")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            text("Rest Alerts (ducks workout music cleanly)")
                .font(mono(11.0, 600.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
        .child(alert_row)
        .child(
            keycap(
                "keep_screen_on_toggle",
                if s.keep_screen_on {
                    "Keep Screen On: ON"
                } else {
                    "Keep Screen On: OFF"
                },
                s.keep_screen_on,
                44.0,
            )
            .w_full()
            .on_press(|st: &mut State, tx: &mut Tx| st.toggle_keep_screen_on(tx)),
        )
        .child(
            text("Active on Warm-up, Workout & Stretch; auto-clears on Today & Summary.")
                .font(sans(12.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
}

fn format_mmss_sec(sec: f32) -> String {
    let s = sec.round().max(0.0) as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn info_sheet(
    s: &State,
    exercise_id: &str,
    block_idx: Option<usize>,
    slot_idx: Option<usize>,
    return_to: InfoReturn,
    now_ms: i64,
    scale: f32,
    insets: SafeInsets,
) -> El {
    let spec = s.catalog.get(exercise_id);
    let name = spec.map(|e| e.name.as_str()).unwrap_or(exercise_id);
    let start_img = s.assets.exercise_start_image(spec, exercise_id, 180.0, scale);
    let peak_img = s.assets.exercise_peak_image(spec, exercise_id, 180.0, scale);
    let fallback_code = exercise_fallback_code(name);
    let single_position = start_img.is_some()
        && peak_img.is_none()
        && spec.is_some_and(|e| e.image_peak.is_none());

    let muscles_str = spec
        .map(|e| {
            e.muscles
                .iter()
                .map(|m| {
                    format!(
                        "{}{}",
                        muscle_label(m.muscle),
                        if m.weight >= 0.99 { "" } else { " (sec)" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_else(|| "Primary muscles".into());

    let (prescribed, planned_sets, active_slot_ctx) = match (block_idx, slot_idx) {
        (Some(b_idx), Some(s_idx)) => {
            if let Some(a) = &s.active {
                let blk = a.blocks.get(b_idx);
                let slot = blk
                    .and_then(|b| b.slots.get(s_idx))
                    .filter(|p| p.exercise_id == exercise_id);
                let ctx = slot.and(blk).map(|b| (b_idx, s_idx, b.execution_mode));
                (slot, slot.and(blk.map(|b| b.total_rounds)), ctx)
            } else {
                let blk = s.plan.blocks.get(b_idx);
                let slot = blk
                    .and_then(|b| b.exercises.get(s_idx))
                    .filter(|p| p.exercise_id == exercise_id);
                (slot, slot.and(blk.map(|b| b.sets)), None)
            }
        }
        _ => (None, None, None),
    };
    let eff_units = match active_slot_ctx {
        Some((b_idx, s_idx, _)) => s.effective_units_for_slot(b_idx, s_idx),
        None => s.units,
    };

    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(start_peak_faceplate(
            "info_illus",
            name,
            start_img.as_ref(),
            peak_img.as_ref(),
            &fallback_code,
            single_position,
        ))
        .child(bone_faceplate(
            name,
            if s.catalog.is_custom(exercise_id) {
                format!("CUSTOM · MUSCLES: {muscles_str}")
            } else {
                format!("MUSCLES: {muscles_str}")
            },
        ));

    // Per-exercise preference controls (Favorite / Dislike / Exclude) — 48dp tactile keycaps
    let cur_pref = s.exercise_preferences.get(exercise_id).copied();
    let pref_keycap = |key: &'static str,
                       label: &'static str,
                       active: bool,
                       accent_hex: u32,
                       ex_id: String,
                       pref: ExercisePreference| {
        let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
        let border = if active { accent_hex } else { KEYCAP_LIP };
        let bottom_lip = if active { 1.0 } else { 3.0 };
        let text_col = if active { accent_hex } else { TEXT_PRIMARY };
        el().key(key)
            .role("button")
            .label(if active {
                format!("{label} (active — tap to clear)")
            } else {
                label.to_string()
            })
            .focusable(true)
            .grow(1.0)
            .min_w(0.0)
            .h(48.0)
            .px(6.0)
            .radius(6.0)
            .fill(Color::srgb(fill))
            .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
            .center()
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.set_exercise_preference(&ex_id, pref, now_ms, tx);
            })
            .child(
                text(label)
                    .font(sans(13.0, 700.0))
                    .color(Color::srgb(text_col)),
            )
    };

    body = body.child(
        row()
            .key("info_pref_bar")
            .w_full()
            .gap(8.0)
            .child(pref_keycap(
                "pref_favorite_btn",
                "Favorite",
                cur_pref == Some(ExercisePreference::Favorite),
                STATE_READY,
                exercise_id.to_string(),
                ExercisePreference::Favorite,
            ))
            .child(pref_keycap(
                "pref_dislike_btn",
                "Dislike",
                cur_pref == Some(ExercisePreference::Disliked),
                SOLAR_YELLOW,
                exercise_id.to_string(),
                ExercisePreference::Disliked,
            ))
            .child(pref_keycap(
                "pref_exclude_btn",
                "Exclude",
                cur_pref == Some(ExercisePreference::Excluded),
                STATE_FATIGUED,
                exercise_id.to_string(),
                ExercisePreference::Excluded,
            )),
    );

    if cur_pref == Some(ExercisePreference::Excluded) {
        body = body.child(
            text("Excluded from automatic plans; shown at the bottom of Swap (tap again to restore).")
                .key("pref_excluded_note")
                .font(sans(12.0, 500.0))
                .color(Color::srgb(STATE_FATIGUED))
                .wrap(),
        );
    }

    // Per-exercise session-only unit override (only when opened for an active workout slot)
    if let Some((b_idx, s_idx, exec_mode)) = active_slot_ctx {
        let eq = spec.map(|e| e.primary_equipment.as_str()).unwrap_or("");
        let is_cond = is_conditioning_mode(exec_mode);
        let is_loaded = is_loaded_conditioning_equipment(eq);
        let is_erg = is_erg_equipment(eq);
        let active_has_dist = s.active.as_ref().is_some_and(|a| {
            a.block_idx == b_idx
                && a.blocks.get(b_idx).is_some_and(|b| b.active_slot == s_idx)
                && a.input_distance_m > 0.0
        });
        let show_weight = !is_cond || is_loaded;
        let show_dist = is_cond
            && (is_erg
                || active_has_dist
                || matches!(
                    eq,
                    "sled_turf" | "sandbag" | "treadmill" | "rower" | "ski_erg" | "air_bike"
                )
                || spec.is_some_and(|sp| sp.category == ExerciseCategory::Cardio && !is_loaded));

        if show_weight || show_dist {
            let weight_ov = show_weight && s.is_slot_weight_overridden(b_idx, s_idx);
            let dist_ov = show_dist && s.is_slot_distance_overridden(b_idx, s_idx);
            let any_ov = weight_ov || dist_ov;
            let status_tag = if any_ov {
                "OVERRIDE · THIS WORKOUT"
            } else {
                "MATCHES GLOBAL"
            };

            let mut units_card = col()
                .key("info_workout_units_card")
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides(
                    [1.0, 1.0, 1.0, if any_ov { 3.0 } else { 1.0 }],
                    Color::srgb(if any_ov {
                        SAFETY_ORANGE
                    } else {
                        BORDER_HAIRLINE
                    }),
                )
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .child(
                            text("THIS WORKOUT UNITS")
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        )
                        .child(
                            text(status_tag)
                                .key("info_workout_units_status")
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(if any_ov {
                                    SAFETY_ORANGE
                                } else {
                                    TEXT_SECONDARY
                                })),
                        ),
                );

            if show_weight {
                units_card = units_card.child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            keycap(
                                "info_unit_weight_lb",
                                "LB (Pounds)",
                                eff_units.weight == WeightUnit::Lb,
                                44.0,
                            )
                            .grow(1.0)
                            .min_w(0.0)
                            .px(8.0)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.set_slot_weight_unit(b_idx, s_idx, WeightUnit::Lb, now_ms, tx);
                            }),
                        )
                        .child(
                            keycap(
                                "info_unit_weight_kg",
                                "KG (Kilograms)",
                                eff_units.weight == WeightUnit::Kg,
                                44.0,
                            )
                            .grow(1.0)
                            .min_w(0.0)
                            .px(8.0)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.set_slot_weight_unit(b_idx, s_idx, WeightUnit::Kg, now_ms, tx);
                            }),
                        ),
                );
            }

            if show_dist {
                units_card = units_card.child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(
                            keycap(
                                "info_unit_dist_metric",
                                "KM / M",
                                eff_units.distance == DistanceUnit::Metric,
                                44.0,
                            )
                            .grow(1.0)
                            .min_w(0.0)
                            .px(8.0)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.set_slot_distance_unit(
                                    b_idx,
                                    s_idx,
                                    DistanceUnit::Metric,
                                    now_ms,
                                    tx,
                                );
                            }),
                        )
                        .child(
                            keycap(
                                "info_unit_dist_imperial",
                                "MI / FT",
                                eff_units.distance == DistanceUnit::Imperial,
                                44.0,
                            )
                            .grow(1.0)
                            .min_w(0.0)
                            .px(8.0)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.set_slot_distance_unit(
                                    b_idx,
                                    s_idx,
                                    DistanceUnit::Imperial,
                                    now_ms,
                                    tx,
                                );
                            }),
                        ),
                );
            }

            units_card = units_card.child(
                text("Applies only to this exercise in this workout. Your global Settings unit stays unchanged.")
                    .font(sans(12.0, 400.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .wrap(),
            );

            body = body.child(units_card);
        }
    }

    // Overview metadata well: movement pattern, required equipment, and today's planned target
    if spec.is_some() || prescribed.is_some() {
        let mut overview = col()
            .key("info_overview_card")
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(6.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE));

        if let Some(sp) = spec {
            let mut tags = vec![pattern_label(sp.pattern).to_uppercase()];
            if sp.is_compound {
                tags.push("COMPOUND".into());
            } else {
                tags.push("ISOLATION".into());
            }
            if sp.is_unilateral {
                tags.push("UNILATERAL".into());
            }
            if sp.is_bodyweight {
                tags.push("BODYWEIGHT".into());
            }
            let eq_req = sp.required_equipment();
            let eq_str = if eq_req.is_empty() {
                "Bodyweight / None".to_string()
            } else {
                eq_req
                    .into_iter()
                    .map(equipment_label)
                    .collect::<Vec<_>>()
                    .join(" + ")
            };

            overview = overview
                .child(
                    text(tags.join(" · "))
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                )
                .child(
                    text(format!("Equipment: {eq_str}"))
                        .font(sans(13.0, 500.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                );
        }

        if let Some(p) = prescribed {
            let sets_prefix = planned_sets.map(|n| format!("{n}×")).unwrap_or_default();
            let target_line = if p.display_setting_lb > 0.0 {
                format!(
                    "{sets_prefix}{}-{} @ {} {} · {} RIR",
                    p.reps_min,
                    p.reps_max,
                    eff_units.format_weight_value(p.display_setting_lb),
                    eff_units.short_unit_label(spec),
                    format_lb(p.target_rir)
                )
            } else {
                format!(
                    "{sets_prefix}{}-{} reps · {} RIR",
                    p.reps_min,
                    p.reps_max,
                    format_lb(p.target_rir)
                )
            };
            overview = overview.child(
                row()
                    .w_full()
                    .pt(4.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .child(
                        text("TODAY'S TARGET")
                            .font(mono(11.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    )
                    .child(
                        text(target_line)
                            .font(mono(12.0, 700.0))
                            .color(Color::srgb(SAFETY_ORANGE))
                            .wrap(),
                    ),
            );
        }

        body = body.child(overview);
    }

    // Weight-cap adaptation + optional band boost explanation
    if let Some(p) = prescribed {
        if let Some(cap) = &p.cap_adaptation {
            let mut cap_box = col()
                .w_full()
                .px(12.0)
                .py(12.0)
                .gap(4.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 3.0], Color::srgb(SAFETY_ORANGE))
                .child(
                    text("EQUIPMENT CAP ADAPTATION")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(SAFETY_ORANGE)),
                )
                .child(
                    text(format!(
                        "Uncapped target was {} {}. Location cap is {} {}, so reps expanded from {}-{} to {}-{} at {} RIR.",
                        eff_units.format_weight_value(cap.uncapped_setting_lb),
                        eff_units.short_unit_label(spec),
                        eff_units.format_weight_value(cap.capped_setting_lb),
                        eff_units.short_unit_label(spec),
                        cap.baseline_reps.0,
                        cap.baseline_reps.1,
                        cap.adapted_reps.0,
                        cap.adapted_reps.1,
                        format_lb(p.target_rir)
                    ))
                    .font(sans(13.0, 400.0))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .wrap(),
                );
            if let Some(band_lb) = p.suggested_band_boost_lb {
                cap_box = cap_box.child(
                    text(format!(
                        "Band boost option: add your {} resistance band across your back.",
                        eff_units.format_weight_with_unit(band_lb)
                    ))
                    .font(mono(12.0, 600.0))
                    .color(Color::srgb(STATE_READY))
                    .wrap(),
                );
            }
            body = body.child(cap_box);
        }
    }

    // Exercise history (all-time SQLite sessions + cross-location best e1RM + trend bars)
    let now_sec = now_ms / 1000;
    let hist = s.exercise_history_summary_at(exercise_id, now_sec);
    let unit_tag = eff_units.history_unit_tag(spec);
    let working_est = spec.and_then(|sp| {
        anyset_engine::working_exercise_e1rm(
            exercise_id,
            &s.history,
            now_sec,
            sp.default_rep_max,
            s.default_target_rir,
        )
    });
    let working_e1rm = prescribed
        .and_then(|p| p.working_e1rm_lb)
        .or_else(|| working_est.as_ref().map(|e| e.working_e1rm_lb));
    let all_time_pr = prescribed
        .and_then(|p| p.all_time_pr_lb)
        .or_else(|| working_est.as_ref().map(|e| e.all_time_pr_lb))
        .or(hist.best_e1rm_lb);
    let reaccl_pct = match prescribed {
        Some(p) => p.reacclimation_pct,
        None => working_est
            .as_ref()
            .and_then(|e| e.reacclimation_pct()),
    };
    let progression_cue = prescribed
        .and_then(|p| p.progression_cue.as_deref())
        .or_else(|| working_est.as_ref().and_then(|e| e.progression_cue.as_deref()));

    let unit_u = eff_units.weight_upper();
    let e1rm_label = match (working_e1rm, all_time_pr) {
        (Some(w), Some(pr)) if (pr - w).abs() >= 2.0 => Some(format!(
            "WORKING {} {unit_u} · PR {} {unit_u}",
            eff_units.format_weight_value(w.round()),
            eff_units.format_weight_value(pr.round())
        )),
        (_, Some(pr)) => Some(format!(
            "BEST {} {unit_u} e1RM",
            eff_units.format_weight_value(pr.round())
        )),
        _ => None,
    };

    let mut hist_header = col()
        .w_full()
        .gap(2.0)
        .child(
            text(if hist.total_logged_sets > 0 {
                format!("EXERCISE HISTORY ({} SETS)", hist.total_logged_sets)
            } else {
                "EXERCISE HISTORY".to_string()
            })
            .font(mono(12.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        );
    if let Some(lbl) = e1rm_label {
        hist_header = hist_header.child(
            text(lbl)
                .key("info_e1rm_summary")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(STATE_READY))
                .wrap(),
        );
    }

    let mut hist_section = col()
        .key("info_history_section")
        .w_full()
        .gap(6.0)
        .child(hist_header);

    if let Some(trend) = &hist.trend {
        if trend.points_lb.len() >= 2 {
            let min_pt = trend
                .points_lb
                .iter()
                .copied()
                .fold(f32::INFINITY, f32::min);
            let headline = match trend.delta_30d_lb {
                Some(delta) => format!(
                    "{} ({} / 30d)",
                    eff_units.format_e1rm(trend.latest_e1rm_lb),
                    eff_units.format_delta(delta)
                ),
                None => eff_units.format_e1rm(trend.latest_e1rm_lb),
            };
            let headline_color = match trend.delta_30d_lb {
                Some(d) if d >= 0.0 => STATE_READY,
                _ => TEXT_SECONDARY,
            };

            hist_section = hist_section.child(
                col()
                    .key("info_e1rm_trend_box")
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(8.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap(8.0)
                            .child(
                                text(format!("e1RM TREND ({} SESSIONS)", trend.points_lb.len()))
                                    .font(mono(11.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            )
                            .child(
                                text(headline)
                                    .font(mono(12.0, 700.0))
                                    .color(Color::srgb(headline_color)),
                            ),
                    )
                    .child(e1rm_bar_sparkline(&trend.points_lb, 44.0, 14.0))
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .child(
                                text(format!("Low {}", eff_units.format_e1rm(min_pt)))
                                    .font(mono(11.0, 500.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            )
                            .child(
                                text(format!("Best {}", eff_units.format_e1rm(trend.best_e1rm_lb)))
                                    .font(mono(11.0, 700.0))
                                    .color(Color::srgb(STATE_READY)),
                            ),
                    ),
            );
        }
    }

    if let Some(pct) = reaccl_pct {
        let gap_days = working_est
            .as_ref()
            .map(|e| e.days_since_last_exposure.floor() as u16)
            .unwrap_or(15);
        hist_section = hist_section.child(
            col()
                .key("info_progression_note")
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SOLAR_YELLOW))
                .child(
                    text(format!("Scaled −{pct}% after {gap_days}-day gap for re-entry"))
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(SOLAR_YELLOW))
                        .wrap(),
                ),
        );
    } else if let Some(cue) = progression_cue {
        hist_section = hist_section.child(
            col()
                .key("info_progression_note")
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(STATE_READY))
                .child(
                    text(cue.to_string())
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(STATE_READY))
                        .wrap(),
                ),
        );
    }

    if hist.sessions.is_empty() {
        hist_section = hist_section.child(
            col()
                .key("info_history_empty")
                .w_full()
                .px(12.0)
                .py(10.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text(if prescribed.is_some_and(|p| p.load_basis == anyset_engine::LoadBasis::StartingGuess) {
                        "No prior sets logged yet, so the suggested weight is a cautious guess. Your first logged set replaces it."
                    } else {
                        "No prior sets logged yet for this exercise."
                    })
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                ),
        );
    } else {
        for (sess_idx, sess) in hist.sessions.iter().enumerate() {
            let age = format_relative_age(sess.completed_at, now_sec);
            let session_label = match (sess_idx == 0, &sess.location_name) {
                (true, Some(loc)) => format!("LAST TIME · {loc} · {age}"),
                (true, None) => format!("LAST TIME · {age}"),
                (false, Some(loc)) => format!("{loc} · {age}"),
                (false, None) => age,
            };
            let is_conditioning_sess = sess
                .sets
                .iter()
                .all(|ws| ws.actual_weight_lb.is_none() && (ws.actual_distance_m.is_some() || ws.actual_duration_sec.is_some()));

            let mut sess_card = col()
                .key(format!("info_hist_sess_{sess_idx}"))
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(4.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides(
                    [1.0, 1.0, 1.0, if sess_idx == 0 { 3.0 } else { 1.0 }],
                    Color::srgb(if sess_idx == 0 {
                        STATE_READY
                    } else {
                        BORDER_HAIRLINE
                    }),
                )
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .child(
                            text(session_label)
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(if sess_idx == 0 {
                                    STATE_READY
                                } else {
                                    TEXT_SECONDARY
                                }))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(
                            text(if is_conditioning_sess { "STATION" } else { unit_tag })
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        ),
                );

            for (set_i, ws) in sess.sets.iter().enumerate() {
                let (metric_text, effort_text) = if let (Some(w_total), Some(reps)) =
                    (ws.actual_weight_lb, ws.actual_reps)
                {
                    let disp_w = history_display_weight_lb(w_total, spec);
                    let metric = if disp_w > 0.0 {
                        format!("{} × {}", eff_units.format_weight_value(disp_w), reps)
                    } else {
                        format!("BW × {reps}")
                    };
                    let effort = ws
                        .actual_rir
                        .map(|r| format!("{} RIR", format_lb(r)))
                        .unwrap_or_default();
                    (metric, effort)
                } else if let Some(reps) = ws.actual_reps {
                    let effort = ws
                        .actual_rir
                        .map(|r| format!("{} RIR", format_lb(r)))
                        .unwrap_or_default();
                    (format!("BW × {reps}"), effort)
                } else {
                    let mut parts = Vec::new();
                    if let Some(d) = ws.actual_distance_m {
                        parts.push(eff_units.format_distance(d));
                    }
                    if let Some(dur) = ws.actual_duration_sec {
                        parts.push(format_mmss_sec(dur));
                    }
                    let effort = ws
                        .actual_rpe
                        .map(|r| format!("RPE {r:.1}"))
                        .unwrap_or_default();
                    (
                        if parts.is_empty() {
                            "Completed".into()
                        } else {
                            parts.join(" · ")
                        },
                        effort,
                    )
                };

                sess_card = sess_card.child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .child(
                            text(format!("Set {}", set_i + 1))
                                .font(mono(12.0, 500.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        )
                        .child(
                            text(metric_text)
                                .font(mono(13.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY)),
                        )
                        .child(
                            text(effort_text)
                                .font(mono(12.0, 500.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        ),
                );
            }

            hist_section = hist_section.child(sess_card);
        }
    }
    body = body.child(hist_section);

    // RepDB Form Cues & Tips
    if let Some(sp) = spec {
        if !sp.instructions.is_empty() || !sp.tips.is_empty() {
            body = body.child(
                text("FORM CUES")
                    .font(mono(12.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
            );
            for step in &sp.instructions {
                body = body.child(
                    text(format!("• {step}"))
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                );
            }
            for tip in &sp.tips {
                body = body.child(
                    text(format!("TIP: {tip}"))
                        .font(sans(13.0, 600.0))
                        .color(Color::srgb(STATE_READY))
                        .wrap(),
                );
            }
        }
    }

    if s.catalog.is_custom(exercise_id) {
        let edit_id = exercise_id.to_string();
        body = body.child(
            keycap("info_edit_custom_btn", "Edit Custom Exercise", false, 48.0)
                .w_full()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.open_edit_custom_exercise(&edit_id, tx);
                }),
        );
    }

    if let (Some(b_idx), Some(s_idx)) = (block_idx, slot_idx) {
        if prescribed.is_some() {
            body = body.child(
                keycap("info_swap_btn", "Swap This Exercise", false, 48.0)
                    .w_full()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.overlay = Overlay::Swap {
                            block_idx: b_idx,
                            slot_idx: s_idx,
                        };
                        tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                    }),
            );
        }
    }

    body = body.child(
        text("Exercise data by RepDB (repdb.co)")
            .font(mono(11.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY)),
    );

    let close_label = if return_to == InfoReturn::None {
        "Close"
    } else {
        "Back"
    };
    modal_shell_with_close_label("info_sheet", "Exercise Info", close_label, insets, body)
}

fn swap_sheet(
    s: &State,
    block_idx: usize,
    slot_idx: usize,
    now_ms: i64,
    scale: f32,
    insets: SafeInsets,
) -> El {
    let candidates = s.swap_candidates(block_idx, slot_idx);
    let prefer_mode = s.swap_prefer_mode;

    let mode_toggle = row()
        .key("swap_mode_toggle")
        .w_full()
        .gap(8.0)
        .child(
            keycap("swap_mode_today", "Just Today", !prefer_mode, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(6.0)
                .on_press(|st: &mut State, tx: &mut Tx| st.set_swap_prefer_mode(false, tx)),
        )
        .child(
            keycap("swap_mode_prefer", "Prefer From Now On", prefer_mode, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(6.0)
                .on_press(|st: &mut State, tx: &mut Tx| st.set_swap_prefer_mode(true, tx)),
        );

    let mut content = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(mode_toggle)
        .child(
            text(if prefer_mode {
                "Picking a lift swaps it now and marks it Favorite for future automatic plans."
            } else {
                "Mid-block swaps keep already-logged sets credited to their original exercise."
            })
            .font(sans(12.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY))
            .wrap(),
        );

    let mut list = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    if candidates.is_empty() {
        list = list.child(
            text("No other same-pattern exercises available with your current location equipment.")
                .font(sans(14.0, 500.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .wrap(),
        );
    } else {
        for (idx, cand) in candidates.into_iter().enumerate() {
            let ex_id = cand.exercise_id.clone();
            let spec = s.catalog.get(&ex_id);
            let pref = s.exercise_preferences.get(&ex_id).copied();
            let thumb = s.assets.exercise_start_image(spec, &ex_id, 48.0, scale);
            let thumb_code = exercise_fallback_code(&cand.name);
            let thumb_alt = format!("{} illustration", cand.name);
            let target_str = if cand.prescribed.display_setting_lb > 0.0 {
                format!(
                    "{} {} × {}-{} reps",
                    s.units.format_weight_value(cand.prescribed.display_setting_lb),
                    s.units.short_unit_label(spec),
                    cand.prescribed.reps_min,
                    cand.prescribed.reps_max
                )
            } else {
                format!("{}-{} reps", cand.prescribed.reps_min, cand.prescribed.reps_max)
            };

            let mut badges = row().gap(6.0).items_center();
            let mut has_badge = false;
            if pref == Some(ExercisePreference::Favorite) {
                has_badge = true;
                badges = badges.child(
                    text("FAVORITE")
                        .font(mono(10.0, 700.0))
                        .color(Color::srgb(STATE_READY)),
                );
            }
            if cand.avoids_cap {
                has_badge = true;
                badges = badges.child(
                    text("AVOIDS CAP")
                        .font(mono(10.0, 700.0))
                        .color(Color::srgb(STATE_READY)),
                );
            }
            let is_excluded = pref == Some(ExercisePreference::Excluded);
            if pref == Some(ExercisePreference::Disliked) {
                has_badge = true;
                badges = badges.child(
                    text("DISLIKED")
                        .font(mono(10.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                );
            }
            if is_excluded {
                has_badge = true;
                badges = badges.child(
                    text("EXCLUDED")
                        .key(format!("swap_excluded_badge_{idx}"))
                        .font(mono(10.0, 700.0))
                        .color(Color::srgb(STATE_FATIGUED)),
                );
            }

            let mut meta = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(cand.name)
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(if is_excluded {
                            TEXT_SECONDARY
                        } else {
                            TEXT_PRIMARY
                        }))
                        .wrap(),
                )
                .child(
                    text(target_str)
                        .font(mono(12.0, 600.0))
                        .color(Color::srgb(if cand.avoids_cap {
                            STATE_READY
                        } else {
                            TEXT_SECONDARY
                        }))
                        .wrap(),
                );
            if has_badge {
                meta = meta.child(badges);
            }

            let ex_id_info = ex_id.clone();
            list = list.child(
                row()
                    .key(format!("swap_cand_{idx}"))
                    .w_full()
                    .px(10.0)
                    .py(10.0)
                    .gap(8.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .justify_between()
                    .items_center()
                    .child(thumbnail_faceplate(
                        format!("swap_thumb_{idx}"),
                        thumb.as_ref(),
                        thumb_code,
                        thumb_alt,
                        44.0,
                    ))
                    .child(meta)
                    .child(
                        row()
                            .gap(6.0)
                            .items_center()
                            .child(
                                keycap(format!("swap_info_{idx}"), "Info", false, 48.0)
                                    .px(10.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.open_exercise_info(
                                            ex_id_info.clone(),
                                            None,
                                            None,
                                            InfoReturn::Swap {
                                                block_idx,
                                                slot_idx,
                                            },
                                            tx,
                                        );
                                    }),
                            )
                            .child(
                                keycap(format!("swap_pick_{idx}"), "Use", false, 48.0)
                                    .px(12.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.apply_swap(block_idx, slot_idx, &ex_id, now_ms, tx);
                                    }),
                            ),
                    ),
            );
        }
    }

    content = content.child(list);

    modal_shell("swap_sheet", "Swap Exercise", insets, content)
}

fn add_exercise_picker_sheet(
    s: &State,
    target: AddExerciseTarget,
    now_ms: i64,
    scale: f32,
    insets: SafeInsets,
) -> El {
    let (target_loc_name, target_eq) = s.add_exercise_target_equipment(target);
    let loc_name = target_loc_name.as_deref().unwrap_or("No Location");
    let candidates = s.filtered_add_exercise_candidates(40);
    let has_query = !s.add_exercise_search.text.is_empty();

    let mut search_box = row()
        .w_full()
        .h(48.0)
        .px(12.0)
        .gap(8.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .items_center()
        .child(
            text_input(&s.add_exercise_search, sans(15.0, 500.0))
                .key("add_ex_search_input")
                .label("Search exercises")
                .grow(1.0)
                .min_w(0.0)
                .single_line()
                .placeholder("Search exercises…", Color::srgb(TEXT_SECONDARY))
                .color(Color::srgb(TEXT_PRIMARY))
                .on_edit(|st: &mut State| &mut st.add_exercise_search),
        );
    if has_query {
        search_box = search_box.child(
            el().key("add_ex_search_clear")
                .role("button")
                .label("Clear search")
                .focusable(true)
                .w(40.0)
                .h(40.0)
                .radius(4.0)
                .center()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.add_exercise_search = rune::TextEdit::default();
                    tx.haptic(rune::Haptic::Selection);
                })
                .child(
                    text("×")
                        .font(mono(18.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                ),
        );
    }

    let avail_toggle = if target_eq.is_some() {
        keycap(
            "add_ex_avail_toggle",
            format!(
                "Available at {loc_name}: {}",
                if s.add_exercise_available_only { "ON" } else { "OFF" }
            ),
            s.add_exercise_available_only,
            44.0,
        )
        .w_full()
        .on_press(|st: &mut State, tx: &mut Tx| {
            st.add_exercise_available_only = !st.add_exercise_available_only;
            tx.haptic(rune::Haptic::Selection);
        })
    } else {
        el().key("add_ex_noloc_note")
            .w_full()
            .px(10.0)
            .py(8.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
            .child(
                text("NO LOCATION · SHOWING ALL EXERCISES (UNCONSTRAINED)")
                    .font(mono(11.0, 600.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .wrap(),
            )
    };

    let cat_specs: [(Option<ExerciseCategory>, &'static str, &'static str); 4] = [
        (None, "add_ex_cat_all", "All"),
        (Some(ExerciseCategory::Strength), "add_ex_cat_strength", "Strength"),
        (Some(ExerciseCategory::Plyometrics), "add_ex_cat_plyo", "Plyo"),
        (Some(ExerciseCategory::Cardio), "add_ex_cat_cardio", "Cardio"),
    ];
    let mut cat_row = row().w_full().gap(6.0);
    for (cat, key, label) in cat_specs {
        let active = s.add_exercise_category == cat;
        cat_row = cat_row.child(
            keycap(key, label, active, 42.0)
                .grow(1.0)
                .min_w(0.0)
                .px(4.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.add_exercise_category = cat;
                    tx.haptic(rune::Haptic::Selection);
                }),
        );
    }

    let mut list = col()
        .key("add_ex_list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    if candidates.is_empty() {
        let mut empty_col = col()
            .w_full()
            .px(12.0)
            .py(20.0)
            .gap(10.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
            .items_center()
            .child(
                text(if s.add_exercise_available_only {
                    "No matching exercises with current gym filter."
                } else {
                    "No matching exercises found."
                })
                .font(sans(14.0, 500.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .align(Align::Center)
                .wrap(),
            );
        if s.add_exercise_available_only {
            empty_col = empty_col.child(
                keycap("add_ex_show_all_btn", "Show All Equipment", false, 48.0).on_press(
                    |st: &mut State, tx: &mut Tx| {
                        st.add_exercise_available_only = false;
                        tx.haptic(rune::Haptic::Selection);
                    },
                ),
            );
        }
        empty_col = empty_col.child(
            keycap(
                "add_ex_empty_create_custom",
                "+ Create Custom Exercise",
                false,
                48.0,
            )
            .on_press(move |st: &mut State, tx: &mut Tx| {
                let q = st.add_exercise_search.text.trim().to_string();
                let prefill = if q.is_empty() { None } else { Some(q) };
                st.open_new_custom_exercise(
                    prefill,
                    crate::app::CustomEditorReturn::AddExercise(target),
                    tx,
                );
            }),
        );
        list = list.child(empty_col);
    } else {
        for (idx, (spec, presc)) in candidates.into_iter().enumerate() {
            let ex_id = spec.id.clone();
            let ex_id_info = ex_id.clone();
            let is_custom = s.catalog.is_custom(&ex_id);
            let thumb = s.assets.exercise_start_image(Some(spec), &ex_id, 44.0, scale);
            let thumb_code = exercise_fallback_code(&spec.name);
            let thumb_alt = format!("{} illustration", spec.name);
            let sets = spec.default_sets.clamp(2, 4);
            let unit = s.units.short_unit_label(Some(spec));
            let is_cond = spec.category == ExerciseCategory::Cardio
                || spec.pattern == anyset_domain::MovementPattern::Conditioning;
            let preview = if is_cond {
                if presc.display_setting_lb > 0.0 {
                    format!(
                        "{sets} rounds @ {} {unit}",
                        s.units.format_weight_value(presc.display_setting_lb)
                    )
                } else {
                    format!("{sets} rounds · conditioning")
                }
            } else if presc.display_setting_lb > 0.0 {
                format!(
                    "{sets}×{}-{} @ {} {unit}",
                    presc.reps_min,
                    presc.reps_max,
                    s.units.format_weight_value(presc.display_setting_lb)
                )
            } else {
                format!("{sets}×{}-{} reps", presc.reps_min, presc.reps_max)
            };

            let is_avail =
                anyset_engine::exercise_available(spec, &s.location_equipment);
            let sub_text = if !is_avail {
                format!("{preview} · NEEDS GEAR")
            } else {
                preview
            };

            let mut title_row = row().w_full().gap(6.0).items_center().child(
                text(spec.name.clone())
                    .font(sans(14.0, 700.0))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .grow(1.0)
                    .min_w(0.0)
                    .wrap(),
            );
            if is_custom {
                title_row = title_row.child(
                    text("CUSTOM")
                        .font(mono(10.0, 700.0))
                        .color(Color::srgb(SAFETY_ORANGE)),
                );
            }

            list = list.child(
                row()
                    .key(format!("add_ex_row_{idx}"))
                    .w_full()
                    .min_h(64.0)
                    .px(10.0)
                    .py(8.0)
                    .gap(8.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .justify_between()
                    .items_center()
                    .child(
                        row()
                            .key(format!("add_ex_info_{ex_id_info}"))
                            .role("button")
                            .label(format!("Exercise info for {}", spec.name))
                            .focusable(true)
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(8.0)
                            .items_center()
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.open_exercise_info(
                                    ex_id_info.clone(),
                                    None,
                                    None,
                                    InfoReturn::AddExercise(target),
                                    tx,
                                );
                            })
                            .child(thumbnail_faceplate(
                                format!("add_ex_thumb_{idx}"),
                                thumb.as_ref(),
                                thumb_code,
                                thumb_alt,
                                44.0,
                            ))
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .gap(2.0)
                                    .child(title_row)
                                    .child(
                                        text(sub_text)
                                            .font(mono(11.0, 600.0))
                                            .color(Color::srgb(if is_avail {
                                                TEXT_SECONDARY
                                            } else {
                                                SOLAR_YELLOW
                                            }))
                                            .wrap(),
                                    ),
                            ),
                    )
                    .child(
                        keycap(format!("add_ex_pick_{ex_id}"), "+ Add", false, 48.0).on_press(
                            move |st: &mut State, tx: &mut Tx| {
                                st.add_exercise_to_session(target, &ex_id, now_ms, tx);
                            },
                        ),
                    ),
            );
        }
    }

    let title = match target {
        AddExerciseTarget::TodayPlan
        | AddExerciseTarget::ActiveWorkout
        | AddExerciseTarget::CustomBuilder => "Add Exercise",
        AddExerciseTarget::CustomBuilderSupersetPartner(_) => "Add Superset Partner",
        AddExerciseTarget::CustomBuilderReplaceSlot(_, _) => "Replace Exercise",
    };
    let close_label = match target {
        AddExerciseTarget::TodayPlan => "Close",
        AddExerciseTarget::ActiveWorkout
        | AddExerciseTarget::CustomBuilder
        | AddExerciseTarget::CustomBuilderSupersetPartner(_)
        | AddExerciseTarget::CustomBuilderReplaceSlot(_, _) => "Back",
    };
    modal_shell_with_header_actions(
        "add_exercise_picker_sheet",
        title,
        close_label,
        Some(
            header_keycap("add_ex_new_custom_btn", "+ Custom").on_press(
                move |st: &mut State, tx: &mut Tx| {
                    let q = st.add_exercise_search.text.trim().to_string();
                    let prefill = if q.is_empty() { None } else { Some(q) };
                    st.open_new_custom_exercise(
                        prefill,
                        crate::app::CustomEditorReturn::AddExercise(target),
                        tx,
                    );
                },
            ),
        ),
        insets,
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(8.0)
            .child(search_box)
            .child(avail_toggle)
            .child(cat_row)
            .child(list),
    )
}

fn edit_logged_set_sheet(
    s: &State,
    block_idx: usize,
    set_id: &str,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let Some(row_item) = s
        .active
        .as_ref()
        .and_then(|a| a.blocks.get(block_idx))
        .and_then(|b| b.logged_sets.iter().find(|r| r.set_id == set_id))
    else {
        return bottom_sheet(
            "edit_logged_set_sheet",
            "Edit Logged Set",
            insets,
            text("Logged set not found.")
                .font(sans(14.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    };

    let spec = s.catalog.get(&row_item.exercise_id);
    let eff_units = s.effective_units_for_logged_set(block_idx, &row_item.exercise_id);
    let unit_short = eff_units.short_unit_label(spec);
    let title = format!("Edit Set {} · {}", row_item.set_number, row_item.exercise_name);
    let at_max = s
        .edit_set_max_lb
        .is_some_and(|m| s.edit_set_weight_lb >= m - 0.01);

    let weight_row = row()
        .w_full()
        .h(56.0)
        .gap(8.0)
        .child(
            keycap("edit_set_weight_dec", "−", false, 56.0)
                .w(68.0)
                .label("Decrease weight")
                .on_press(|st: &mut State, tx: &mut Tx| st.dec_edit_set_weight(tx)),
        )
        .child(
            el().grow(1.0)
                .min_w(0.0)
                .h(56.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .child(
                    text(format!(
                        "{} {unit_short}",
                        eff_units.format_weight_value(s.edit_set_weight_lb)
                    ))
                        .font(mono(18.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            keycap("edit_set_weight_inc", if at_max { "MAX" } else { "+" }, false, 56.0)
                .w(68.0)
                .label("Increase weight")
                .on_press(|st: &mut State, tx: &mut Tx| st.inc_edit_set_weight(tx)),
        );

    let reps_row = row()
        .w_full()
        .h(56.0)
        .gap(8.0)
        .child(
            keycap("edit_set_reps_dec", "−", false, 56.0)
                .w(68.0)
                .label("Decrease reps")
                .on_press(|st: &mut State, tx: &mut Tx| st.adjust_edit_set_reps(-1, tx)),
        )
        .child(
            el().grow(1.0)
                .min_w(0.0)
                .h(56.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .child(
                    text(format!("{} reps", s.edit_set_reps))
                        .font(mono(18.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            keycap("edit_set_reps_inc", "+", false, 56.0)
                .w(68.0)
                .label("Increase reps")
                .on_press(|st: &mut State, tx: &mut Tx| st.adjust_edit_set_reps(1, tx)),
        );

    let mut rir_row = row().w_full().gap(6.0);
    for (idx, (rir_val, label)) in [
        (0.0f32, "0"),
        (1.0, "1"),
        (2.0, "2"),
        (3.0, "3"),
        (4.0, "4+"),
    ]
    .into_iter()
    .enumerate()
    {
        let selected = if idx == 4 {
            s.edit_set_rir >= 3.9
        } else {
            (s.edit_set_rir - rir_val).abs() < 0.1
        };
        rir_row = rir_row.child(
            keycap(format!("edit_set_rir_{idx}"), label, selected, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(4.0)
                .label(format!("{label} RIR"))
                .on_press(move |st: &mut State, tx: &mut Tx| st.set_edit_set_rir(rir_val, tx)),
        );
    }

    let delete_btn = el()
        .key("edit_set_delete_btn")
        .role("button")
        .label("Delete set")
        .focusable(true)
        .w_full()
        .h(52.0)
        .px(12.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
        .center()
        .on_press(move |st: &mut State, tx: &mut Tx| st.delete_edited_logged_set(now_ms, tx))
        .child(
            text("DELETE SET")
                .font(mono(14.0, 700.0))
                .color(Color::srgb(STATE_FATIGUED)),
        );

    let save_btn = primary_cta("edit_set_save_btn", "SAVE CHANGES", false)
        .h(64.0)
        .on_press(move |st: &mut State, tx: &mut Tx| st.save_edited_logged_set(now_ms, tx));

    let body = col()
        .w_full()
        .gap(10.0)
        .child(
            text("WEIGHT")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(weight_row)
        .child(
            text("REPS")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(reps_row)
        .child(
            text("RIR (REPS IN RESERVE)")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(rir_row)
        .child(delete_btn)
        .child(save_btn);

    bottom_sheet("edit_logged_set_sheet", title, insets, body)
}

fn confirm_end_workout_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let Some(active) = &s.active else {
        return el();
    };
    let logged_sets = active.all_session_sets.len();
    let total_blocks = active.blocks.len();
    let completed_blocks = active.blocks.iter().filter(|b| b.completed).count();
    let remaining_blocks = total_blocks.saturating_sub(completed_blocks);
    let elapsed_sec = ((now_ms - active.started_at_ms) / 1000).max(0);
    let elapsed_str = format!("{}:{:02}", elapsed_sec / 60, elapsed_sec % 60);

    let title = if remaining_blocks > 0 {
        "End workout early?"
    } else {
        "End workout?"
    };
    let detail = if logged_sets == 0 {
        "No working sets logged yet. Ending now will finish the session early and take you to the summary."
    } else if remaining_blocks > 0 {
        "Your logged sets will be saved to the session summary. Remaining exercises will be skipped."
    } else {
        "Your logged sets will be saved and this session will be marked complete."
    };

    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            text(detail)
                .font(sans(14.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(12.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .justify_between()
                .items_center()
                .child(
                    text(format!(
                        "{logged_sets} {} · {completed_blocks}/{total_blocks} blocks",
                        if logged_sets == 1 { "set" } else { "sets" }
                    ))
                    .font(mono(13.0, 600.0))
                    .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(elapsed_str)
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                ),
        )
        .child(
            keycap("cancel_end_workout_btn", "KEEP TRAINING", false, 54.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.dismiss_current_overlay(tx);
                }),
        )
        .child(
            el().key("confirm_end_workout_btn")
                .role("button")
                .label("End workout")
                .focusable(true)
                .w_full()
                .h(54.0)
                .px(12.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| st.finalize_workout(now_ms, tx))
                .child(
                    text("END WORKOUT")
                        .font(mono(15.0, 700.0))
                        .color(Color::srgb(STATE_FATIGUED)),
                ),
        );

    bottom_sheet("confirm_end_workout_sheet", title, insets, body)
}

fn confirm_discard_workout_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let Some(active) = &s.active else {
        return el();
    };
    let logged_sets = active.all_session_sets.len();
    let sets_word = if logged_sets == 1 { "set" } else { "sets" };
    let elapsed_sec = ((active.end_ms_if_closed_at(now_ms) - active.started_at_ms) / 1000).max(0);
    let elapsed_str = crate::app::format_mmss(elapsed_sec);

    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            text(format!(
                "This ends your {} session. Its {logged_sets} logged {sets_word} won't count toward your progress or recovery. This can't be undone.",
                split_label(active.split_kind)
            ))
            .font(sans(14.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY))
            .wrap(),
        )
        .child(
            row()
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(12.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .justify_between()
                .items_center()
                .child(
                    text(format!("{logged_sets} {sets_word} logged"))
                        .font(mono(13.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(elapsed_str)
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                ),
        )
        .child(
            keycap("cancel_discard_workout_btn", "KEEP WORKOUT", false, 54.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::None;
                    tx.haptic(rune::Haptic::Selection);
                }),
        )
        .child(
            el().key("confirm_discard_workout_btn")
                .role("button")
                .label("Discard workout")
                .focusable(true)
                .w_full()
                .h(54.0)
                .px(12.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| st.discard_active_workout(now_ms, tx))
                .child(
                    text("DISCARD WORKOUT")
                        .font(mono(15.0, 700.0))
                        .color(Color::srgb(STATE_FATIGUED)),
                ),
        );

    bottom_sheet("confirm_discard_workout_sheet", "Discard workout?", insets, body)
}

fn rir_help_sheet(insets: SafeInsets) -> El {
    let body = col()
        .w_full()
        .gap(10.0)
        .child(
            text("RIR = Reps In Reserve")
                .font(sans(16.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
        .child(
            text("2 RIR means finish the set when you feel you could still perform 2 more clean reps with solid form.")
                .font(sans(14.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
        .child(
            col()
                .w_full()
                .px(10.0)
                .py(10.0)
                .gap(4.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .child(text("0 RIR  — True muscular failure").font(mono(13.0, 600.0)).color(Color::srgb(TEXT_PRIMARY)))
                .child(text("1 RIR  — One hard rep left").font(mono(13.0, 600.0)).color(Color::srgb(TEXT_PRIMARY)))
                .child(text("2 RIR  — Target hypertrophy zone").font(mono(13.0, 600.0)).color(Color::srgb(STATE_READY)))
                .child(text("3 RIR  — Light / controlled volume").font(mono(13.0, 600.0)).color(Color::srgb(TEXT_PRIMARY))),
        );
    bottom_sheet("rir_help_sheet", "What is RIR?", insets, body)
}

fn location_picker_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    // Dedicated focused Rename view when renaming a location — zero nested cards,
    // no competing gym rows or footer CTAs, and clean keyboard-safe layout.
    if let Some(target_id) = s.renaming_location_id.as_deref() {
        let current_name = s
            .locations
            .iter()
            .find(|l| l.id == target_id)
            .map(|l| l.name.as_str())
            .unwrap_or("Location");
        let trimmed = s.rename_location_input.text.trim();
        let is_empty = trimmed.is_empty();
        let input_border = if is_empty {
            STATE_FATIGUED
        } else {
            SAFETY_ORANGE
        };

        let mut input_row = row()
            .key("loc_rename_box")
            .w_full()
            .h(52.0)
            .pl(12.0)
            .pr(if s.rename_location_input.text.is_empty() {
                12.0
            } else {
                6.0
            })
            .gap(6.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(input_border))
            .items_center()
            .child(
                text_input(&s.rename_location_input, sans(16.0, 600.0))
                    .key("loc_rename_input")
                    .label("Location name")
                    .grow(1.0)
                    .min_w(0.0)
                    .single_line()
                    .placeholder("e.g. Home Gym, Garage, Work Gym", Color::srgb(TEXT_SECONDARY))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .on_edit(|st: &mut State| &mut st.rename_location_input),
            );

        if !s.rename_location_input.text.is_empty() {
            input_row = input_row.child(
                el().key("loc_rename_clear_btn")
                    .role("button")
                    .label("Clear location name")
                    .focusable(true)
                    .w(40.0)
                    .h(40.0)
                    .radius(6.0)
                    .center()
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.clear_rename_location_input(tx);
                    })
                    .child(
                        text("×")
                            .font(mono(18.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    ),
            );
        }

        let save_fill = if is_empty { BG_KEYCAP } else { SAFETY_ORANGE };
        let save_lip = if is_empty { KEYCAP_LIP } else { ORANGE_LIP };
        let save_fg = if is_empty { TEXT_SECONDARY } else { BG_CANVAS };

        let mut body = col()
            .key("loc_rename_view")
            .w_full()
            .gap(12.0)
            .child(
                text(format!("Enter a new name for {current_name}."))
                    .font(sans(13.5, 400.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .wrap(),
            )
            .child(input_row);

        if is_empty {
            body = body.child(
                text("Location name can't be empty.")
                    .key("loc_rename_error")
                    .font(sans(12.5, 500.0))
                    .color(Color::srgb(STATE_FATIGUED))
                    .wrap(),
            );
        }

        body = body.child(
            row()
                .key("loc_rename_actions")
                .w_full()
                .pt(4.0)
                .gap(8.0)
                .items_center()
                .child(
                    keycap("loc_rename_cancel_btn", "Cancel", false, 48.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.cancel_rename_location(tx);
                        }),
                )
                .child(
                    el().key("loc_rename_save_btn")
                        .role("button")
                        .label("Save location name")
                        .focusable(true)
                        .grow(1.5)
                        .min_w(0.0)
                        .h(48.0)
                        .px(12.0)
                        .radius(6.0)
                        .fill(Color::srgb(save_fill))
                        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(save_lip))
                        .center()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.commit_rename_location(now_ms, tx);
                        })
                        .child(
                            text("Save Name")
                                .font(sans(14.0, 700.0))
                                .color(Color::srgb(save_fg)),
                        ),
                ),
        );

        return bottom_sheet_with_close_label(
            "location_picker_sheet",
            "Rename Location",
            "← Back",
            insets,
            body,
        );
    }

    let can_delete = s.locations.len() > 1;
    let mut list = col()
        .w_full()
        .max_h(440.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default());

    for loc in &s.locations {
        let id = loc.id.clone();
        let id_rename = loc.id.clone();
        let id_default = loc.id.clone();
        let id_del = loc.id.clone();
        let active = loc.id == s.active_location_id;

        let slab_border = if active {
            SAFETY_ORANGE
        } else {
            BORDER_HAIRLINE
        };

        let mut tags = row().gap(8.0).items_center();
        if active {
            tags = tags.child(
                text("ACTIVE")
                    .font(mono(10.5, 700.0))
                    .color(Color::srgb(SAFETY_ORANGE)),
            );
        }
        if loc.is_default {
            tags = tags.child(
                text("DEFAULT")
                    .key(format!("loc_default_badge_{}", loc.id))
                    .font(mono(10.5, 700.0))
                    .color(Color::srgb(STATE_READY)),
            );
        }

        let subtitle = if active {
            "Current gym"
        } else {
            "Tap to switch"
        };

        let mut info_col = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(3.0)
            .child(
                text(loc.name.clone())
                    .font(sans(16.0, 700.0))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .wrap(),
            );
        if active || loc.is_default {
            info_col = info_col.child(tags);
        }
        info_col = info_col.child(
            text(subtitle)
                .font(sans(12.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );

        let primary_row = row()
            .key(format!("loc_top_row_{}", loc.id))
            .w_full()
            .gap(8.0)
            .items_center()
            .child(
                el().key(format!("loc_pick_{}", loc.id))
                    .role("button")
                    .label(format!("Switch to {}", loc.name))
                    .focusable(true)
                    .grow(1.0)
                    .min_w(0.0)
                    .min_h(52.0)
                    .py(2.0)
                    .items_center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.select_location(&id, now_ms, tx);
                    })
                    .child(info_col),
            )
            .child(
                icon_keycap(
                    format!("loc_rename_{}", loc.id),
                    &ICON_EDIT,
                    format!("Rename {}", loc.name),
                    48.0,
                    18.0,
                )
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.start_rename_location(&id_rename, tx);
                }),
            );

        let mut slab = col()
            .key(format!("loc_row_{}", loc.id))
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(8.0)
            .radius(8.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(slab_border))
            .child(primary_row);

        if !loc.is_default || can_delete {
            let mut util_row = row()
                .key(format!("loc_actions_{}", loc.id))
                .w_full()
                .pt(8.0)
                .gap(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .justify_between()
                .items_center();

            if !loc.is_default {
                util_row = util_row.child(
                    el().key(format!("loc_set_default_{}", loc.id))
                        .role("button")
                        .label(format!("Set {} as default location", loc.name))
                        .focusable(true)
                        .h(44.0)
                        .px(12.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_KEYCAP))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .center()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.set_default_location(&id_default, now_ms, tx);
                        })
                        .child(
                            text("Set Default")
                                .font(sans(12.5, 600.0))
                                .color(Color::srgb(TEXT_PRIMARY)),
                        ),
                );
            } else {
                util_row = util_row.child(
                    text("Opens on launch")
                        .font(sans(12.5, 400.0))
                        .color(Color::srgb(TEXT_MUTED)),
                );
            }

            if can_delete {
                util_row = util_row.child(
                    el().key(format!("loc_del_{}", loc.id))
                        .role("button")
                        .label(format!("Delete {}", loc.name))
                        .focusable(true)
                        .h(44.0)
                        .px(10.0)
                        .radius(6.0)
                        .center()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.delete_location_by_id(&id_del, now_ms, tx);
                        })
                        .child(
                            text("Delete")
                                .font(sans(12.5, 600.0))
                                .color(Color::srgb(STATE_FATIGUED)),
                        ),
                );
            }

            slab = slab.child(util_row);
        }

        list = list.child(slab);
    }

    let footer = col()
        .w_full()
        .pt(2.0)
        .gap(8.0)
        .child(
            primary_cta("loc_new_btn", "+ CREATE NEW LOCATION", false).on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.renaming_location_id = None;
                    st.rename_location_input = rune::TextEdit::default();
                    st.overlay = Overlay::NewLocation;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                },
            ),
        )
        .child(
            keycap("loc_manage_eq", "Edit Active Gym Equipment →", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| st.open_equipment_manager(tx)),
        );

    bottom_sheet(
        "location_picker_sheet",
        format!("Locations ({})", s.locations.len()),
        insets,
        col()
            .w_full()
            .gap(12.0)
            .child(list)
            .child(footer),
    )
}

fn new_location_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let input_box = el()
        .w_full()
        .h(48.0)
        .px(12.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
        .items_center()
        .child(
            text_input(&s.new_location_name, sans(15.0, 500.0))
                .key("new_loc_name_input")
                .w_full()
                .single_line()
                .placeholder("e.g. Hotel Gym, Garage, Work Gym", Color::srgb(TEXT_SECONDARY))
                .color(Color::srgb(TEXT_PRIMARY))
                .on_edit(|st: &mut State| &mut st.new_location_name),
        );

    let mut presets = col().w_full().gap(6.0);
    for preset in LocationPreset::ALL {
        let active = s.new_location_preset == preset;
        let count = preset.default_equipment_ids().len();
        let label = if count == 0 {
            format!("{} (build from scratch)", preset.label())
        } else {
            format!("{} ({count} starter items)", preset.label())
        };
        presets = presets.child(
            keycap(format!("preset_{:?}", preset), label, active, 44.0)
                .w_full()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.new_location_preset = preset;
                    tx.haptic(rune::Haptic::Selection);
                }),
        );
    }

    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(
            text("LOCATION NAME")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(input_box)
        .child(
            text("STARTER EQUIPMENT PRESET (OPTIONAL)")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(presets)
        .child(el().grow(1.0))
        .child(
            primary_cta("create_location_confirm_btn", "CREATE LOCATION", false).on_press(
                move |st: &mut State, tx: &mut Tx| st.create_custom_location(now_ms, tx),
            ),
        );

    modal_shell("new_location_sheet", "New Location", insets, body)
}

fn add_equipment_sheet(s: &State, now_ms: i64, scale: f32, insets: SafeInsets) -> El {
    let existing: std::collections::HashSet<&str> = s
        .location_equipment
        .iter()
        .map(|e| e.equipment_id.as_str())
        .collect();

    let remaining_templates: Vec<_> = EQUIPMENT_CATALOG
        .iter()
        .filter(|tmpl| !existing.contains(tmpl.id))
        .collect();
    let remaining_count = remaining_templates.len();
    let filtered_templates: Vec<_> = remaining_templates
        .into_iter()
        .filter(|tmpl| {
            matches_equipment_filter(
                tmpl.id,
                tmpl.name,
                Some(tmpl.summary),
                &s.add_eq_search.text,
                s.add_eq_category,
            )
        })
        .collect();
    let filtered_count = filtered_templates.len();

    let filter_header = col()
        .w_full()
        .gap(8.0)
        .child(equipment_search_bar(
            &s.add_eq_search,
            "add_eq_search_input",
            "add_eq_search_clear",
            true,
        ))
        .child(category_filter_grid(
            s.add_eq_category,
            "add_eq_cat",
            true,
        ))
        .child(
            text(format!(
                "Showing {filtered_count} of {remaining_count} available to add"
            ))
            .font(mono(11.0, 600.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        );

    let mut list = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    if remaining_count == 0 {
        list = list.child(
            text("Every equipment item in the catalog is already added to this location.")
                .font(sans(14.0, 500.0))
                .color(Color::srgb(STATE_READY))
                .wrap(),
        );
    } else if filtered_templates.is_empty() {
        let query = s.add_eq_search.text.trim();
        let empty_title = if !query.is_empty() {
            format!("No equipment matches \"{query}\"")
        } else {
            format!("No equipment left in {}", s.add_eq_category.label())
        };
        list = list.child(
            col()
                .key("add_eq_filter_empty")
                .w_full()
                .px(14.0)
                .py(18.0)
                .gap(10.0)
                .radius(8.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text(empty_title)
                        .font(sans(15.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                )
                .child(
                    text("Clear filters to browse all remaining equipment.")
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                )
                .child(
                    keycap("add_eq_clear_filters_btn", "Clear Filters", false, 48.0)
                        .w_full()
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.clear_add_eq_filters(tx);
                        }),
                ),
        );
    } else {
        let mut last_cat = "";
        for tmpl in filtered_templates {
            if tmpl.category != last_cat {
                last_cat = tmpl.category;
                list = list.child(
                    text(tmpl.category.to_uppercase())
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(SAFETY_ORANGE)),
                );
            }
            let eq_id = tmpl.id;
            let icon = s.assets.equipment_image(eq_id, 42.0, scale);
            list = list.child(
                row()
                    .key(format!("add_eq_row_{eq_id}"))
                    .w_full()
                    .px(10.0)
                    .py(10.0)
                    .gap(10.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .justify_between()
                    .items_center()
                    .child(thumbnail_faceplate(
                        format!("add_eq_icon_{eq_id}"),
                        icon.as_ref(),
                        equipment_fallback_code(eq_id),
                        format!("{} icon", tmpl.name),
                        42.0,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(tmpl.name)
                                    .font(sans(15.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .wrap(),
                            )
                            .child(
                                text(tmpl.summary)
                                    .font(sans(12.0, 400.0))
                                    .color(Color::srgb(TEXT_SECONDARY))
                                    .wrap(),
                            ),
                    )
                    .child(
                        keycap(format!("add_eq_btn_{eq_id}"), "+ Add", false, 44.0).on_press(
                            move |st: &mut State, tx: &mut Tx| {
                                st.add_equipment_to_location(eq_id, now_ms, tx);
                            },
                        ),
                    ),
            );
        }
    }

    let content = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(filter_header)
        .child(list);

    modal_shell("add_equipment_sheet", "Add Equipment", insets, content)
}

fn sheet_chip(key: impl Into<String>, label: impl Into<String>, active: bool) -> El {
    let key_s = key.into();
    let label_s = label.into();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
    let text_col = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    el().key(key_s)
        .role("button")
        .label(label_s.clone())
        .focusable(true)
        .h(40.0)
        .min_w(0.0)
        .px(6.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(
            text(label_s)
                .font(mono(12.0, 700.0))
                .color(Color::srgb(text_col)),
        )
}

fn preview_settings_summary(
    constraint: &EquipmentConstraint,
    unit: WeightUnit,
    unit_suffix: &str,
) -> (usize, String) {
    let vals = constraint.available_settings_lb();
    let count = vals.len();
    if vals.is_empty() {
        return (0, "No achievable settings".into());
    }
    let fmt = |w: f32| format_lb(display_weight(w, unit));
    let formatted = if count <= 7 {
        vals.iter()
            .map(|w| fmt(*w))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        let head = vals[..4]
            .iter()
            .map(|w| fmt(*w))
            .collect::<Vec<_>>()
            .join(", ");
        let tail = vals[count - 2..]
            .iter()
            .map(|w| fmt(*w))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{head} … {tail}")
    };
    (count, format!("{formatted}{unit_suffix}"))
}

fn edit_weight_increment_sheet(
    s: &State,
    equipment_id: &str,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let title = equipment_label(equipment_id);
    let Some(eq) = s
        .location_equipment
        .iter()
        .find(|e| e.equipment_id == equipment_id)
    else {
        return bottom_sheet(
            "edit_weight_increment_sheet",
            format!("{title} · Increment"),
            insets,
            text("Equipment not found in this location.")
                .font(sans(14.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    };

    let unit = s.units.weight;
    let unit_s = unit.short();
    let unit_u = unit.upper();
    let (min_step, max_step) = unit.increment_bounds();
    let (min_pin, max_pin) = unit.pin_bounds();

    let current_step_lb = eq.constraint.weight_increment_lb().unwrap_or(5.0);
    let current_step_disp = display_step_in_unit(current_step_lb, unit);
    let typed_step_disp = s
        .increment_input
        .text
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && (min_step..=max_step).contains(v));

    let typed_pin_disp = {
        let raw = s.pin_input.text.trim();
        if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
            Some(None)
        } else {
            raw.parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && (0.0..=max_pin).contains(v))
                .map(|v| {
                    if v == 0.0 {
                        None
                    } else if v >= min_pin {
                        Some(v)
                    } else {
                        None
                    }
                })
        }
    };

    let (subtitle, unit_suffix, is_plate_loaded, is_stack, current_pin_lb) = match &eq.constraint {
        EquipmentConstraint::FreeWeight { per_hand: true, .. } => (
            format!(
                "Step between dumbbell weights (per hand). Enter any increment from {} to {} {unit_s}.",
                format_lb(min_step),
                format_lb(max_step)
            ),
            format!(" {unit_s} ea"),
            false,
            false,
            None,
        ),
        EquipmentConstraint::FreeWeight { .. } => (
            format!(
                "Step between weights. Enter any increment from {} to {} {unit_s}.",
                format_lb(min_step),
                format_lb(max_step)
            ),
            format!(" {unit_s}"),
            false,
            false,
            None,
        ),
        EquipmentConstraint::PlateLoaded { .. } => (
            format!(
                "Smallest plate jump, both sides together (e.g. 2.5 {unit_s} = two 1.25 {unit_s} micro-plates)."
            ),
            format!(" {unit_s}"),
            true,
            false,
            None,
        ),
        EquipmentConstraint::SelectorizedStack { add_on_pin_lb, .. } => (
            "Weight step between stack plates, plus an optional add-on pin.".to_string(),
            format!(" {unit_s}"),
            false,
            true,
            add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0),
        ),
        EquipmentConstraint::Station { .. } => (
            "Step between added dip-belt or vest weights.".to_string(),
            format!(" {unit_s}"),
            false,
            false,
            None,
        ),
        EquipmentConstraint::ResistanceBands { .. } => (
            "Weight increment.".to_string(),
            format!(" {unit_s}"),
            false,
            false,
            None,
        ),
    };
    let presets = sheet_step_presets(unit, is_stack);
    let current_pin_disp = current_pin_lb.map(|p| display_weight(p, unit));

    // Quick-pick preset row (split cleanly into 2 rows of 3 if >4 presets so nothing crowds)
    let mut preset_block = col().w_full().gap(6.0);
    for chunk in presets.chunks(3) {
        let mut r = row().w_full().gap(6.0).items_center();
        for &val in chunk {
            let eq_id_owned = equipment_id.to_string();
            let active = (typed_step_disp.unwrap_or(current_step_disp) - val).abs() < 0.01;
            let slug = format_lb(val).replace('.', "_");
            let canonical_lb = to_canonical_lb(val, unit);
            r = r.child(
                sheet_chip(
                    format!("sheet_inc_preset_{slug}"),
                    format!("{} {unit_s}", format_lb(val)),
                    active,
                )
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_equipment_increment(&eq_id_owned, canonical_lb, now_ms, tx);
                }),
            );
        }
        preset_block = preset_block.child(r);
    }

    let step_input_box = row()
        .w_full()
        .h(48.0)
        .px(12.0)
        .gap(8.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
        .items_center()
        .child(
            text_input(&s.increment_input, mono(16.0, 700.0))
                .key("custom_increment_input")
                .grow(1.0)
                .min_w(0.0)
                .single_line()
                .placeholder(
                    if unit == WeightUnit::Kg {
                        "e.g. 0.5, 1.25, 2.5, 5"
                    } else {
                        "e.g. 1.25, 2, 2.5, 7.5"
                    },
                    Color::srgb(TEXT_SECONDARY),
                )
                .color(Color::srgb(TEXT_PRIMARY))
                .on_edit(|st: &mut State| &mut st.increment_input),
        )
        .child(
            text(unit_s)
                .font(mono(13.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );

    let mut body = col()
        .w_full()
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(
            text(subtitle)
                .font(sans(13.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
        .child(
            text(if is_stack {
                "STACK STEP PRESETS"
            } else {
                "QUICK PRESETS"
            })
            .font(mono(11.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(preset_block)
        .child(
            text(if is_plate_loaded {
                format!("CUSTOM STEP — BOTH SIDES TOGETHER ({unit_u})")
            } else if is_stack {
                format!("CUSTOM STACK STEP ({unit_u})")
            } else {
                format!("CUSTOM INCREMENT ({unit_u})")
            })
            .font(mono(11.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(step_input_box);

    if is_plate_loaded {
        let per_side = typed_step_disp.unwrap_or(current_step_disp) / 2.0;
        body = body.child(
            text(format!(
                "Smallest plate per side: {} {unit_s}",
                format_lb(per_side)
            ))
            .font(mono(12.0, 500.0))
            .color(Color::srgb(STATE_READY))
            .wrap(),
        );
    }

    if is_stack {
        let active_pin = typed_pin_disp.unwrap_or(current_pin_disp);
        let mut pin_presets = row().w_full().gap(6.0).items_center();
        let eq_none = equipment_id.to_string();
        pin_presets = pin_presets.child(
            sheet_chip("pin_preset_none", "None", active_pin.is_none())
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_stack_add_on_pin(&eq_none, None, now_ms, tx);
                }),
        );
        for &val in sheet_pin_presets(unit) {
            let eq_p = equipment_id.to_string();
            let slug = format_lb(val).replace('.', "_");
            let active = active_pin.is_some_and(|p| (p - val).abs() < 0.01);
            let canonical_pin_lb = to_canonical_lb(val, unit);
            pin_presets = pin_presets.child(
                sheet_chip(
                    format!("pin_preset_{slug}"),
                    format!("+{}", format_lb(val)),
                    active,
                )
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_stack_add_on_pin(&eq_p, Some(canonical_pin_lb), now_ms, tx);
                }),
            );
        }

        let pin_input_box = row()
            .w_full()
            .h(46.0)
            .px(12.0)
            .gap(8.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
            .items_center()
            .child(
                text_input(&s.pin_input, mono(15.0, 700.0))
                    .key("custom_pin_input")
                    .grow(1.0)
                    .min_w(0.0)
                    .single_line()
                    .placeholder(
                        if unit == WeightUnit::Kg {
                            "Blank or 0 for none (e.g. 1.25, 2.5)"
                        } else {
                            "Blank or 0 for none (e.g. 2.5, 3.3)"
                        },
                        Color::srgb(TEXT_SECONDARY),
                    )
                    .color(Color::srgb(TEXT_PRIMARY))
                    .on_edit(|st: &mut State| &mut st.pin_input),
            )
            .child(
                text(unit_s)
                    .font(mono(13.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
            );

        body = body
            .child(
                text("ADD-ON PIN (OPTIONAL)")
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
            )
            .child(pin_presets)
            .child(pin_input_box);
    }

    // Build live preview constraint from current input
    let mut preview_constraint = eq.constraint.clone();
    if let Some(step_disp) = typed_step_disp {
        let step_lb = to_canonical_lb(step_disp, unit);
        match &mut preview_constraint {
            EquipmentConstraint::FreeWeight {
                increment_lb,
                discrete_lb,
                ..
            } => {
                *increment_lb = step_lb;
                *discrete_lb = None;
            }
            EquipmentConstraint::PlateLoaded {
                smallest_plate_pair_lb,
                ..
            } => {
                *smallest_plate_pair_lb = step_lb;
            }
            EquipmentConstraint::SelectorizedStack {
                increment_lb,
                add_on_pin_lb,
                ..
            } => {
                *increment_lb = step_lb;
                if let Some(pin_val_disp) = typed_pin_disp {
                    *add_on_pin_lb = pin_val_disp.map(|v| to_canonical_lb(v, unit));
                }
            }
            EquipmentConstraint::Station {
                supports_added_weight: true,
                added_weight_increment_lb,
                ..
            } => {
                *added_weight_increment_lb = Some(step_lb);
            }
            _ => {}
        }
    }
    let (count, preview_text) = preview_settings_summary(&preview_constraint, unit, &unit_suffix);
    body = body.child(
        col()
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(4.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
            .child(
                text(format!("ACHIEVABLE WEIGHTS ({count})"))
                    .font(mono(10.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
            )
            .child(
                text(preview_text)
                    .font(mono(12.0, 700.0))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .wrap(),
            ),
    );

    if let Some(err) = &s.increment_error {
        body = body.child(
            text(err.clone())
                .font(sans(13.0, 600.0))
                .color(Color::srgb(STATE_FATIGUED))
                .wrap(),
        );
    }

    let eq_id_save = equipment_id.to_string();
    body = body.child(
        primary_cta("save_increment_btn", "SAVE INCREMENT", false).on_press(
            move |st: &mut State, tx: &mut Tx| {
                st.apply_custom_increment(&eq_id_save, now_ms, tx);
            },
        ),
    );

    bottom_sheet_returning(
        "edit_weight_increment_sheet",
        format!("{title} · Increment"),
        insets,
        body,
    )
}

/// Compact bottom sheet whose backdrop and Close button call `dismiss_current_overlay`
/// so nested sheets (like `EditWeightIncrement`) return cleanly to their parent overlay.
fn bottom_sheet_returning(
    key: &'static str,
    title: impl Into<String>,
    insets: SafeInsets,
    content: El,
) -> El {
    let close_btn = header_keycap("overlay_close_btn", "Close").on_press(
        |st: &mut State, tx: &mut Tx| {
            st.dismiss_current_overlay(tx);
        },
    );

    col()
        .key(key)
        .role("dialog")
        .modal_tx(false, |st: &mut State, tx: &mut Tx| {
            st.dismiss_current_overlay(tx);
        })
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .w_full()
        .h_full()
        .min_h(0.0)
        .pt(48.0 + insets.top)
        .fill(Color::srgba_u8(9, 11, 10, 200))
        .child(
            el().key("sheet_backdrop")
                .w_full()
                .grow(1.0)
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.dismiss_current_overlay(tx);
                }),
        )
        .child(
            col()
                .key(format!("{key}_panel"))
                .w_full()
                .min_h(0.0)
                .pt(14.0)
                .pr(14.0 + insets.right)
                .pb(16.0 + insets.bottom)
                .pl(14.0 + insets.left)
                .gap(12.0)
                .fill(Color::srgb(BG_SLAB))
                .border_sides([2.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .pb(8.0)
                        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            text(title.into())
                                .font(sans(18.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(close_btn),
                )
                .child(content),
        )
}

const BAND_COLORS: &[(&str, &str, Option<u32>)] = &[
    ("none", "No color", None),
    ("yellow", "Yellow", Some(0xFACC15)),
    ("red", "Red", Some(0xEF4444)),
    ("black", "Black", Some(0x111413)),
    ("purple", "Purple", Some(0xA855F7)),
    ("green", "Green", Some(0x22C55E)),
    ("blue", "Blue", Some(0x3B82F6)),
    ("gray", "Gray", Some(0x9CA3AF)),
];

const STANDARD_PLATE_SIZES: &[f32] = &[45.0, 35.0, 25.0, 10.0, 5.0, 2.5, 1.25];

fn band_color_hex(tag: &str) -> Option<u32> {
    BAND_COLORS
        .iter()
        .find(|(_, label, _)| label.eq_ignore_ascii_case(tag))
        .and_then(|(_, _, hex)| *hex)
}

fn eq_key_slug(v: f32) -> String {
    format_lb(v).replace('.', "_")
}

fn editor_section_label(label: impl Into<String>) -> El {
    text(label.into())
        .font(mono(11.0, 700.0))
        .color(Color::srgb(TEXT_SECONDARY))
}

fn editor_chip(key: impl Into<String>, label: impl Into<String>, active: bool, h: f32) -> El {
    let key_s = key.into();
    let label_s = label.into();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let lip = if active { 1.0 } else { 3.0 };
    let fg = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    el().key(key_s)
        .role("button")
        .label(label_s.clone())
        .focusable(true)
        .h(h)
        .min_w(0.0)
        .px(6.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, lip, 1.0], Color::srgb(border))
        .center()
        .child(
            text(label_s)
                .font(mono(12.5, 700.0))
                .color(Color::srgb(fg)),
        )
}

fn editor_toggle_row(
    key: impl Into<String>,
    label: impl Into<String>,
    helper: impl Into<String>,
    active: bool,
) -> El {
    let key_s = key.into();
    let label_s = label.into();
    let helper_s = helper.into();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let lip = if active { 1.0 } else { 3.0 };
    let state_txt = if active { "ON" } else { "OFF" };
    let state_col = if active { SAFETY_ORANGE } else { TEXT_SECONDARY };

    row()
        .key(key_s)
        .role("button")
        .label(format!("{label_s}: {state_txt}"))
        .focusable(true)
        .w_full()
        .min_h(52.0)
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, lip, 1.0], Color::srgb(border))
        .justify_between()
        .items_center()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(label_s)
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                )
                .child(
                    text(helper_s)
                        .font(sans(11.5, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                ),
        )
        .child(
            text(state_txt)
                .font(mono(12.5, 700.0))
                .color(Color::srgb(state_col)),
        )
}

fn editor_custom_step_chip(
    key: impl Into<String>,
    custom_value_display: Option<f32>,
    unit: WeightUnit,
) -> El {
    let key_s = key.into();
    let active = custom_value_display.is_some();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let lip = if active { 1.0 } else { 3.0 };
    let fg = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    let a11y_label = match custom_value_display {
        Some(v) => format!("Edit custom increment ({} {})", format_lb(v), unit.short()),
        None => "Custom increment".to_string(),
    };

    let inner = match custom_value_display {
        Some(v) => col()
            .center()
            .gap(1.0)
            .child(
                text("CUSTOM")
                    .font(mono(8.5, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
            )
            .child(
                row()
                    .items_center()
                    .gap(4.0)
                    .child(
                        text(format_lb(v))
                            .font(mono(12.0, 700.0))
                            .color(Color::srgb(fg)),
                    )
                    .child(icon(&ICON_EDIT, 11.0).color(Color::srgb(fg))),
            ),
        None => row()
            .items_center()
            .gap(4.0)
            .child(
                text("Custom")
                    .font(mono(12.0, 700.0))
                    .color(Color::srgb(fg)),
            )
            .child(icon(&ICON_EDIT, 11.0).color(Color::srgb(TEXT_SECONDARY))),
    };

    el().key(key_s)
        .role("button")
        .label(a11y_label)
        .focusable(true)
        .h(48.0)
        .min_w(0.0)
        .px(6.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, lip, 1.0], Color::srgb(border))
        .center()
        .child(inner)
}

fn editor_increment_block(
    eq_id: &str,
    section_label: impl Into<String>,
    unit: WeightUnit,
    is_stack: bool,
    current_step_lb: f32,
    now_ms: i64,
) -> El {
    let presets = equipment_step_presets(unit, is_stack);
    let current_step_disp = display_step_in_unit(current_step_lb, unit);
    let matches_preset = presets
        .iter()
        .any(|&p| (p - current_step_disp).abs() < 0.01);
    let mut chips = row().w_full().gap(6.0).items_center();
    for &p in presets {
        let active = (p - current_step_disp).abs() < 0.01;
        let id_owned = eq_id.to_string();
        let slug = eq_key_slug(p);
        let canonical_lb = to_canonical_lb(p, unit);
        chips = chips.child(
            editor_chip(format!("inc_preset_{eq_id}_{slug}"), format_lb(p), active, 48.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_equipment_increment(&id_owned, canonical_lb, now_ms, tx);
                }),
        );
    }
    let custom_val = (!matches_preset).then_some(current_step_disp);
    let id_custom = eq_id.to_string();
    chips = chips.child(
        editor_custom_step_chip(format!("inc_custom_{eq_id}"), custom_val, unit)
            .grow(1.7)
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.open_increment_editor(&id_custom, tx);
            }),
    );

    col()
        .w_full()
        .gap(5.0)
        .child(editor_section_label(section_label))
        .child(chips)
}

fn editor_stepper_row(
    dec_key: impl Into<String>,
    dec_label: impl Into<String>,
    readout: impl Into<String>,
    inc_key: impl Into<String>,
    inc_label: impl Into<String>,
    on_dec: impl Fn(&mut State, &mut Tx) + 'static,
    on_inc: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            keycap(dec_key, dec_label, false, 48.0)
                .grow(1.0)
                .on_press(on_dec),
        )
        .child(
            el().grow(1.3)
                .min_w(0.0)
                .h(48.0)
                .px(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .child(
                    text(readout.into())
                        .font(mono(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            keycap(inc_key, inc_label, false, 48.0)
                .grow(1.0)
                .on_press(on_inc),
        )
}

/// Full-screen Typed Equipment Editor covering all 5 `EquipmentConstraint` variants
/// with a sticky live `"WHAT THIS CHANGES"` preview and instant SQLite persistence.
fn equipment_editor_sheet(
    s: &State,
    equipment_id: &str,
    now_ms: i64,
    scale: f32,
    insets: SafeInsets,
) -> El {
    let title = equipment_label(equipment_id);
    let loc_name = s
        .active_location()
        .map(|l| l.name.clone())
        .unwrap_or_else(|| "Location".into());

    let Some(eq) = s
        .location_equipment
        .iter()
        .find(|e| e.equipment_id == equipment_id)
    else {
        return modal_shell(
            "equipment_editor_sheet",
            title,
            insets,
            text("Equipment not found at this location.")
                .font(sans(14.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    };

    let eq_id_toggle = equipment_id.to_string();
    let eq_id_rm = equipment_id.to_string();
    let eq_icon = s.assets.equipment_image(equipment_id, 64.0, scale);
    let category_label = EQUIPMENT_CATALOG
        .iter()
        .find(|t| t.id == equipment_id)
        .map(|t| t.category)
        .unwrap_or("Equipment");

    let unit = s.units.weight;
    let unit_s = unit.short();
    let unit_u = unit.upper();
    let model_label = match &eq.constraint {
        EquipmentConstraint::FreeWeight { per_hand: true, .. } => "FREE WEIGHT · PER HAND".to_string(),
        EquipmentConstraint::FreeWeight { per_hand: false, .. } => "FREE WEIGHT · SINGLE".to_string(),
        EquipmentConstraint::PlateLoaded { .. } => "PLATE-LOADED BAR / SLED".to_string(),
        EquipmentConstraint::SelectorizedStack { .. } => "SELECTORIZED WEIGHT STACK".to_string(),
        EquipmentConstraint::ResistanceBands { .. } => format!("{unit_u}-RATED RESISTANCE BANDS"),
        EquipmentConstraint::Station { .. } => "STATION / RACK / BENCH".to_string(),
    };

    let on_fill = if eq.available {
        BG_KEYCAP_PRESSED
    } else {
        BG_KEYCAP
    };
    let on_border = if eq.available {
        SAFETY_ORANGE
    } else {
        KEYCAP_LIP
    };
    let on_lip = if eq.available { 1.0 } else { 3.0 };
    let on_fg = if eq.available {
        SAFETY_ORANGE
    } else {
        TEXT_SECONDARY
    };

    let top_bar = row()
        .w_full()
        .min_h(48.0)
        .justify_between()
        .items_center()
        .gap(8.0)
        .pb(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            header_keycap("eq_editor_back_btn", "← Back")
                .h(48.0)
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::None;
                    tx.haptic(rune::Haptic::Selection);
                }),
        )
        .child(
            text(title)
                .font(sans(18.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
        )
        .child(
            el().key("eq_editor_toggle_btn")
                .role("button")
                .label(format!(
                    "Turn {title} {}",
                    if eq.available { "off" } else { "on" }
                ))
                .focusable(true)
                .w(58.0)
                .h(48.0)
                .radius(6.0)
                .fill(Color::srgb(on_fill))
                .border_sides([1.0, 1.0, on_lip, 1.0], Color::srgb(on_border))
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.toggle_equipment(&eq_id_toggle, now_ms, tx);
                })
                .child(
                    text(if eq.available { "On" } else { "Off" })
                        .font(sans(13.5, 700.0))
                        .color(Color::srgb(on_fg)),
                ),
        );

    let identity_strip = row()
        .w_full()
        .px(10.0)
        .py(10.0)
        .gap(12.0)
        .radius(8.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
        .items_center()
        .child(thumbnail_faceplate(
            format!("eq_editor_icon_{equipment_id}"),
            eq_icon.as_ref(),
            equipment_fallback_code(equipment_id),
            format!("{title} icon"),
            64.0,
        ))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(model_label)
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(SAFETY_ORANGE))
                        .wrap(),
                )
                .child(
                    text(format!("{category_label} · {loc_name}"))
                        .font(sans(13.5, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                ),
        );

    let mut body = col()
        .key("eq_editor_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .scroll(ScrollSpec::default())
        .child(identity_strip);

    match &eq.constraint {
        EquipmentConstraint::FreeWeight {
            per_hand,
            min_lb,
            max_lb,
            increment_lb,
            discrete_lb,
        } => {
            let step = if increment_lb.is_finite() && *increment_lb > 0.0 {
                *increment_lb
            } else {
                5.0
            };
            let step_disp = step_in_display_unit(step, unit);
            let is_discrete = discrete_lb.as_ref().is_some_and(|l| !l.is_empty());
            let unit_ea = if *per_hand {
                format!(" {unit_s} ea")
            } else {
                format!(" {unit_s}")
            };

            let id_range = equipment_id.to_string();
            let id_disc = equipment_id.to_string();
            body = body.child(
                col()
                    .w_full()
                    .gap(5.0)
                    .child(editor_section_label("WEIGHT MODEL"))
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .child(
                                editor_chip("fw_mode_range", "Even Steps", !is_discrete, 48.0)
                                    .grow(1.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.set_free_weight_mode_range(&id_range, now_ms, tx);
                                    }),
                            )
                            .child(
                                editor_chip("fw_mode_discrete", "Discrete List", is_discrete, 48.0)
                                    .label("Discrete Weight List")
                                    .grow(1.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.set_free_weight_mode_discrete(&id_disc, now_ms, tx);
                                    }),
                            ),
                    ),
            );

            if is_discrete {
                let weights = discrete_lb.as_deref().unwrap_or(&[]);
                let mut chip_grid = col().w_full().gap(6.0);
                for chunk in weights.chunks(4) {
                    let mut r = row().w_full().gap(6.0);
                    for &w in chunk {
                        let id_rm_w = equipment_id.to_string();
                        let slug = eq_key_slug(w);
                        r = r.child(
                            el().key(format!("fw_discrete_chip_{slug}"))
                                .role("button")
                                .label(format!("Remove {}", s.units.format_weight_with_unit(w)))
                                .focusable(true)
                                .grow(1.0)
                                .min_w(0.0)
                                .h(48.0)
                                .px(6.0)
                                .radius(6.0)
                                .fill(Color::srgb(BG_KEYCAP))
                                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
                                .center()
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.remove_free_weight_discrete(&id_rm_w, w, now_ms, tx);
                                })
                                .child(
                                    row()
                                        .gap(4.0)
                                        .items_center()
                                        .child(
                                            text(s.units.format_weight_value(w))
                                                .font(mono(13.0, 700.0))
                                                .color(Color::srgb(TEXT_PRIMARY)),
                                        )
                                        .child(
                                            text("×")
                                                .font(mono(13.0, 700.0))
                                                .color(Color::srgb(TEXT_SECONDARY)),
                                        ),
                                ),
                        );
                    }
                    chip_grid = chip_grid.child(r);
                }

                let id_add = equipment_id.to_string();
                let add_row = row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(
                        row()
                            .grow(1.0)
                            .min_w(0.0)
                            .h(48.0)
                            .px(12.0)
                            .gap(6.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                            .items_center()
                            .child(
                                text_input(&s.eq_discrete_input, mono(15.0, 700.0))
                                    .key("eq_discrete_input")
                                    .label(format!("New discrete weight in {unit_s}"))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .single_line()
                                    .placeholder(
                                        if unit == WeightUnit::Kg { "e.g. 24" } else { "e.g. 53" },
                                        Color::srgb(TEXT_SECONDARY),
                                    )
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .on_edit(|st: &mut State| &mut st.eq_discrete_input),
                            )
                            .child(
                                text(if *per_hand {
                                    format!("{unit_s} ea")
                                } else {
                                    unit_s.to_string()
                                })
                                    .font(mono(12.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    )
                    .child(
                        el().key("fw_discrete_add_btn")
                            .role("button")
                            .label("Add weight")
                            .focusable(true)
                            .h(48.0)
                            .px(14.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_KEYCAP))
                            .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
                            .center()
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.add_free_weight_discrete(&id_add, now_ms, tx);
                            })
                            .child(
                                text("+ Add")
                                    .font(sans(13.5, 700.0))
                                    .color(Color::srgb(SAFETY_ORANGE)),
                            ),
                    );

                body = body.child(
                    col()
                        .key("fw_discrete_section")
                        .w_full()
                        .gap(6.0)
                        .child(editor_section_label(if *per_hand {
                            "WEIGHTS PER HAND · TAP TO REMOVE"
                        } else {
                            "DISCRETE WEIGHTS · TAP TO REMOVE"
                        }))
                        .child(chip_grid)
                        .child(add_row),
                );
            } else {
                let id_min_d = equipment_id.to_string();
                let id_min_i = equipment_id.to_string();
                let id_max_d = equipment_id.to_string();
                let id_max_i = equipment_id.to_string();

                body = body
                    .child(
                        col()
                            .key("fw_min_section")
                            .w_full()
                            .gap(5.0)
                            .child(editor_section_label(if *per_hand {
                                format!("LIGHTEST (PER HAND · {unit_u})")
                            } else {
                                format!("LIGHTEST (MIN {unit_u})")
                            }))
                            .child(editor_stepper_row(
                                "fw_min_dec",
                                format!("−{}", format_lb(step_disp)),
                                format!("{}{unit_ea}", s.units.format_weight_value(*min_lb)),
                                "fw_min_inc",
                                format!("+{}", format_lb(step_disp)),
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_min_in_unit(
                                        &id_min_d, -step_disp, now_ms, tx,
                                    );
                                },
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_min_in_unit(
                                        &id_min_i, step_disp, now_ms, tx,
                                    );
                                },
                            )),
                    )
                    .child(
                        col()
                            .key("fw_max_section")
                            .w_full()
                            .gap(5.0)
                            .child(editor_section_label(if *per_hand {
                                format!("HEAVIEST (PER HAND · {unit_u})")
                            } else {
                                format!("HEAVIEST (MAX {unit_u})")
                            }))
                            .child(editor_stepper_row(
                                "fw_max_dec",
                                format!("−{}", format_lb(step_disp)),
                                format!("{}{unit_ea}", s.units.format_weight_value(*max_lb)),
                                "fw_max_inc",
                                format!("+{}", format_lb(step_disp)),
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_cap_in_unit(
                                        &id_max_d, -step_disp, now_ms, tx,
                                    );
                                },
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_cap_in_unit(
                                        &id_max_i, step_disp, now_ms, tx,
                                    );
                                },
                            )),
                    )
                    .child(editor_increment_block(
                        equipment_id,
                        if *per_hand {
                            format!("INCREMENT PER HAND ({unit_u})")
                        } else {
                            format!("WEIGHT INCREMENT ({unit_u})")
                        },
                        unit,
                        false,
                        step,
                        now_ms,
                    ));
            }
        }
        EquipmentConstraint::PlateLoaded {
            bar_weight_lb,
            max_total_lb,
            smallest_plate_pair_lb,
            plate_pairs,
        } => {
            let max_lb = max_total_lb.unwrap_or(405.0);
            let step = if smallest_plate_pair_lb.is_finite() && *smallest_plate_pair_lb > 0.0 {
                *smallest_plate_pair_lb
            } else {
                5.0
            };
            let max_delta = plate_max_delta_display(step, unit);
            let step_disp = display_step_in_unit(step, unit);
            let bar_delta = default_coarse_delta_display(unit);
            let using_inv = plate_pairs.as_ref().is_some_and(|p| !p.is_empty());

            let bar_preset_vals: &[f32] = match unit {
                WeightUnit::Lb => &[45.0, 35.0, 20.0],
                WeightUnit::Kg => &[20.0, 15.0, 10.0],
            };
            let cur_bar_disp = display_weight(*bar_weight_lb, unit);
            let mut bar_presets = row().w_full().gap(6.0);
            for &preset in bar_preset_vals {
                let id_p = equipment_id.to_string();
                let active = (cur_bar_disp - preset).abs() < 0.5;
                let canonical_bar_lb = to_canonical_lb(preset, unit);
                bar_presets = bar_presets.child(
                    editor_chip(
                        format!("bar_preset_{}", preset as i32),
                        format!("{} {unit_s}", preset as i32),
                        active,
                        48.0,
                    )
                    .grow(1.0)
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.set_plate_bar_weight(&id_p, canonical_bar_lb, now_ms, tx);
                    }),
                );
            }

            let id_bd = equipment_id.to_string();
            let id_bi = equipment_id.to_string();
            let id_md = equipment_id.to_string();
            let id_mi = equipment_id.to_string();

            body = body
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(editor_section_label("EMPTY BAR / SLED WEIGHT"))
                        .child(bar_presets)
                        .child(editor_stepper_row(
                            "bar_dec",
                            format!("−{} {unit_s}", format_lb(bar_delta)),
                            s.units.format_weight_with_unit(*bar_weight_lb),
                            "bar_inc",
                            format!("+{} {unit_s}", format_lb(bar_delta)),
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_plate_bar_weight_in_unit(&id_bd, -bar_delta, now_ms, tx);
                            },
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_plate_bar_weight_in_unit(&id_bi, bar_delta, now_ms, tx);
                            },
                        )),
                )
                .child(
                    col()
                        .w_full()
                        .gap(5.0)
                        .child(editor_section_label("MAX TOTAL LOAD"))
                        .child(editor_stepper_row(
                            "plate_max_dec",
                            format!("−{}", format_lb(max_delta)),
                            s.units.format_weight_with_unit(max_lb),
                            "plate_max_inc",
                            format!("+{}", format_lb(max_delta)),
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_plate_max_in_unit(&id_md, -max_delta, now_ms, tx);
                            },
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_plate_max_in_unit(&id_mi, max_delta, now_ms, tx);
                            },
                        )),
                )
                .child(editor_increment_block(
                    equipment_id,
                    format!("SMALLEST PLATE PAIR — BOTH SIDES ({unit_u})"),
                    unit,
                    false,
                    step,
                    now_ms,
                ))
                .child(
                    text(format!(
                        "Smallest plate per side: {} {unit_s}",
                        format_lb(step_disp / 2.0)
                    ))
                    .font(mono(11.5, 500.0))
                    .color(Color::srgb(STATE_READY))
                    .wrap(),
                );

            // Collapsible Plate Pairs Inventory
            let inv_status = if using_inv {
                format!(
                    "Using inventory ({} loads)",
                    eq.constraint.available_settings_lb().len()
                )
            } else {
                "Unlimited plates".into()
            };
            let arrow = if s.eq_show_plate_inventory { "▾" } else { "▸" };
            let mut inv_section = col()
                .w_full()
                .gap(8.0)
                .child(
                    row()
                        .key("plate_inv_toggle")
                        .role("button")
                        .label("Toggle plate inventory pairs")
                        .focusable(true)
                        .w_full()
                        .min_h(48.0)
                        .px(12.0)
                        .py(8.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_KEYCAP))
                        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.toggle_plate_inventory_visible(tx);
                        })
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(1.0)
                                .child(
                                    text("Plate Inventory (pairs)")
                                        .font(sans(14.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                )
                                .child(
                                    text(inv_status)
                                        .font(mono(11.5, 500.0))
                                        .color(Color::srgb(TEXT_SECONDARY)),
                                ),
                        )
                        .child(
                            text(arrow)
                                .font(mono(16.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        ),
                );

            if s.eq_show_plate_inventory {
                let id_use = equipment_id.to_string();
                let id_unlim = equipment_id.to_string();
                inv_section = inv_section.child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .child(
                            editor_chip("plate_inv_mode_use", "Use Inventory", using_inv, 48.0)
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.set_plate_inventory_enabled(&id_use, true, now_ms, tx);
                                }),
                        )
                        .child(
                            editor_chip(
                                "plate_inv_mode_unlimited",
                                "Unlimited Plates",
                                !using_inv,
                                48.0,
                            )
                            .grow(1.0)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.set_plate_inventory_enabled(&id_unlim, false, now_ms, tx);
                            }),
                        ),
                );

                for &plate in STANDARD_PLATE_SIZES {
                    let count = plate_pairs
                        .as_deref()
                        .unwrap_or(&[])
                        .iter()
                        .find(|(w, _)| (*w - plate).abs() < 0.01)
                        .map(|(_, c)| *c)
                        .unwrap_or(0);
                    let slug = eq_key_slug(plate);
                    let id_pd = equipment_id.to_string();
                    let id_pi = equipment_id.to_string();
                    inv_section = inv_section.child(
                        row()
                            .w_full()
                            .min_h(48.0)
                            .px(10.0)
                            .py(4.0)
                            .gap(8.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                            .items_center()
                            .child(
                                text(s.units.format_weight_with_unit(plate))
                                    .font(mono(13.5, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .grow(1.0)
                                    .min_w(0.0),
                            )
                            .child(
                                keycap(format!("plate_pair_dec_{slug}"), "−", false, 40.0)
                                    .w(48.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.adjust_plate_pair_count(&id_pd, plate, -1, now_ms, tx);
                                    }),
                            )
                            .child(
                                text(format!("{count} pairs"))
                                    .font(mono(12.5, 700.0))
                                    .color(Color::srgb(if count > 0 {
                                        TEXT_PRIMARY
                                    } else {
                                        TEXT_SECONDARY
                                    })),
                            )
                            .child(
                                keycap(format!("plate_pair_inc_{slug}"), "+", false, 40.0)
                                    .w(48.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.adjust_plate_pair_count(&id_pi, plate, 1, now_ms, tx);
                                    }),
                            ),
                    );
                }
            }

            body = body.child(inv_section);
        }
        EquipmentConstraint::SelectorizedStack {
            min_lb,
            max_lb,
            increment_lb,
            add_on_pin_lb,
            pulley_ratio,
        } => {
            let step = if increment_lb.is_finite() && *increment_lb > 0.0 {
                *increment_lb
            } else {
                10.0
            };
            let step_disp = step_in_display_unit(step, unit);
            let active_pin = add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0);
            let active_pin_disp = active_pin.map(|p| display_weight(p, unit));

            let id_mind = equipment_id.to_string();
            let id_mini = equipment_id.to_string();
            let id_maxd = equipment_id.to_string();
            let id_maxi = equipment_id.to_string();
            let id_pin_none = equipment_id.to_string();
            let id_pin_custom = equipment_id.to_string();
            let id_p1 = equipment_id.to_string();
            let id_p2 = equipment_id.to_string();

            let mut pin_row = row().w_full().gap(6.0).child(
                editor_chip("pin_none", "None", active_pin.is_none(), 48.0)
                    .grow(1.0)
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.set_stack_add_on_pin(&id_pin_none, None, now_ms, tx);
                    }),
            );
            for &val in sheet_pin_presets(unit) {
                let id_pv = equipment_id.to_string();
                let key = format!("pin_{}", eq_key_slug(val));
                let is_sel = active_pin_disp.is_some_and(|p| (p - val).abs() < 0.05);
                let canonical_pin_lb = to_canonical_lb(val, unit);
                pin_row = pin_row.child(
                    editor_chip(key, format_lb(val), is_sel, 48.0)
                        .grow(1.0)
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.set_stack_add_on_pin(&id_pv, Some(canonical_pin_lb), now_ms, tx);
                        }),
                );
            }

            let is_two_to_one = *pulley_ratio == anyset_domain::PulleyRatio::TwoToOne;
            let pulley_helper = match (unit, is_two_to_one) {
                (WeightUnit::Lb, true) => "120 lb on stack feels like 60 lb",
                (WeightUnit::Lb, false) => "120 lb on stack feels like 120 lb",
                (WeightUnit::Kg, true) => "60 kg on stack feels like 30 kg",
                (WeightUnit::Kg, false) => "60 kg on stack feels like 60 kg",
            };

            body = body
                .child(
                    col()
                        .w_full()
                        .gap(5.0)
                        .child(editor_section_label(format!("LIGHTEST (MIN {unit_u})")))
                        .child(editor_stepper_row(
                            "stack_min_dec",
                            format!("−{}", format_lb(step_disp)),
                            s.units.format_weight_with_unit(*min_lb),
                            "stack_min_inc",
                            format!("+{}", format_lb(step_disp)),
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_stack_min_in_unit(&id_mind, -step_disp, now_ms, tx);
                            },
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_stack_min_in_unit(&id_mini, step_disp, now_ms, tx);
                            },
                        )),
                )
                .child(
                    col()
                        .w_full()
                        .gap(5.0)
                        .child(editor_section_label(format!("HEAVIEST (MAX {unit_u})")))
                        .child(editor_stepper_row(
                            "stack_max_dec",
                            format!("−{}", format_lb(step_disp)),
                            s.units.format_weight_with_unit(*max_lb),
                            "stack_max_inc",
                            format!("+{}", format_lb(step_disp)),
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_stack_cap_in_unit(&id_maxd, -step_disp, now_ms, tx);
                            },
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_stack_cap_in_unit(&id_maxi, step_disp, now_ms, tx);
                            },
                        )),
                )
                .child(editor_increment_block(
                    equipment_id,
                    format!("STACK STEP ({unit_u})"),
                    unit,
                    true,
                    step,
                    now_ms,
                ))
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(
                            row()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .child(editor_section_label(format!("ADD-ON PIN ({unit_u})")))
                                .child(
                                    el().key(format!("stack_pin_{equipment_id}"))
                                        .role("button")
                                        .label("Edit custom stack step and add-on pin")
                                        .focusable(true)
                                        .px(8.0)
                                        .py(4.0)
                                        .radius(4.0)
                                        .on_press(move |st: &mut State, tx: &mut Tx| {
                                            st.open_increment_editor(&id_pin_custom, tx);
                                        })
                                        .child(
                                            row()
                                                .gap(4.0)
                                                .items_center()
                                                .child(
                                                    text("Custom pin")
                                                        .font(mono(11.0, 700.0))
                                                        .color(Color::srgb(TEXT_SECONDARY)),
                                                )
                                                .child(
                                                    icon(&ICON_EDIT, 11.0)
                                                        .color(Color::srgb(TEXT_SECONDARY)),
                                                ),
                                        ),
                                ),
                        )
                        .child(pin_row),
                )
                .child(
                    col()
                        .w_full()
                        .gap(5.0)
                        .child(editor_section_label("PULLEY RATIO"))
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .child(
                                    editor_chip("pulley_1_1", "1:1 Actual", !is_two_to_one, 48.0)
                                        .grow(1.0)
                                        .on_press(move |st: &mut State, tx: &mut Tx| {
                                            st.set_stack_pulley_ratio(
                                                &id_p1,
                                                anyset_domain::PulleyRatio::OneToOne,
                                                now_ms,
                                                tx,
                                            );
                                        }),
                                )
                                .child(
                                    editor_chip(
                                        "pulley_2_1",
                                        "2:1 Half Felt",
                                        is_two_to_one,
                                        48.0,
                                    )
                                    .grow(1.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.set_stack_pulley_ratio(
                                            &id_p2,
                                            anyset_domain::PulleyRatio::TwoToOne,
                                            now_ms,
                                            tx,
                                        );
                                    }),
                                ),
                        )
                        .child(
                            text(pulley_helper)
                                .font(mono(11.5, 500.0))
                                .color(Color::srgb(STATE_READY)),
                        ),
                );
        }
        EquipmentConstraint::ResistanceBands {
            bands,
            allow_stacking,
            uses,
        } => {
            if bands.is_empty() {
                body = body.child(
                    el().w_full()
                        .px(12.0)
                        .py(14.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                        .child(
                            text("No bands added yet — add your first band by weight rating.")
                                .font(sans(13.0, 500.0))
                                .color(Color::srgb(TEXT_SECONDARY))
                                .wrap(),
                        ),
                );
            }

            let band_delta = default_coarse_delta_display(unit);
            for b in bands {
                let expanded = s.eq_expanded_band_id.as_deref() == Some(b.id.as_str());
                let b_id_exp = b.id.clone();
                let range_str = match (b.min_lb, b.max_lb) {
                    (Some(lo), Some(hi)) => format!(
                        "{}–{} stretch",
                        s.units.format_weight_value(lo),
                        s.units.format_weight_value(hi)
                    ),
                    _ => "1 rating".into(),
                };

                let mut color_badge = row().gap(5.0).items_center();
                if let Some(tag) = &b.color_tag {
                    if let Some(hex) = band_color_hex(tag) {
                        color_badge = color_badge
                            .child(
                                el().w(14.0)
                                    .h(14.0)
                                    .radius(3.0)
                                    .fill(Color::srgb(hex))
                                    .border_sides(
                                        [1.0, 1.0, 1.0, 1.0],
                                        Color::srgb(if hex == 0x111413 {
                                            TEXT_MUTED
                                        } else {
                                            BORDER_HAIRLINE
                                        }),
                                    ),
                            )
                            .child(
                                text(tag.clone())
                                    .font(sans(12.0, 600.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            );
                    }
                }

                let header_row = row()
                    .key(format!("band_expand_{}", b.id))
                    .role("button")
                    .label(format!("Edit {} band", s.units.format_weight_with_unit(b.effective_lb)))
                    .focusable(true)
                    .w_full()
                    .min_h(56.0)
                    .px(12.0)
                    .py(8.0)
                    .gap(8.0)
                    .items_center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.toggle_expand_band(&b_id_exp, tx);
                    })
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(format!(
                                    "{} · {range_str}",
                                    s.units.format_weight_with_unit(b.effective_lb)
                                ))
                                    .font(mono(13.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                .wrap(),
                            )
                            .child(color_badge),
                    )
                    .child(
                        text(if expanded { "▾" } else { "▸" })
                            .font(mono(16.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    );

                let mut band_card = col()
                    .key(format!("band_row_{}", b.id))
                    .w_full()
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides(
                        [1.0, 1.0, 1.0, 1.0],
                        Color::srgb(if expanded {
                            SAFETY_ORANGE
                        } else {
                            KEYCAP_LIP
                        }),
                    )
                    .child(header_row);

                if expanded {
                    let has_range = b.min_lb.is_some() && b.max_lb.is_some();
                    let eq_eff_d = equipment_id.to_string();
                    let eq_eff_i = equipment_id.to_string();
                    let b_eff_d = b.id.clone();
                    let b_eff_i = b.id.clone();
                    let eq_one = equipment_id.to_string();
                    let eq_rng = equipment_id.to_string();
                    let b_one = b.id.clone();
                    let b_rng = b.id.clone();
                    let b_rm = b.id.clone();

                    let mut expanded_panel = col()
                        .w_full()
                        .px(10.0)
                        .pb(10.0)
                        .pt(6.0)
                        .gap(10.0)
                        .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            col()
                                .w_full()
                                .gap(4.0)
                                .child(editor_section_label("RESISTANCE RATING"))
                                .child(editor_stepper_row(
                                    "band_eff_dec",
                                    format!("−{} {unit_s}", format_lb(band_delta)),
                                    s.units.format_weight_with_unit(b.effective_lb),
                                    "band_eff_inc",
                                    format!("+{} {unit_s}", format_lb(band_delta)),
                                    move |st: &mut State, tx: &mut Tx| {
                                        st.adjust_band_effective_in_unit(
                                            &eq_eff_d, &b_eff_d, -band_delta, now_ms, tx,
                                        );
                                    },
                                    move |st: &mut State, tx: &mut Tx| {
                                        st.adjust_band_effective_in_unit(
                                            &eq_eff_i, &b_eff_i, band_delta, now_ms, tx,
                                        );
                                    },
                                )),
                        )
                        .child(
                            row()
                                .w_full()
                                .gap(6.0)
                                .child(
                                    editor_chip("band_range_one", "One Weight", !has_range, 48.0)
                                        .grow(1.0)
                                        .on_press(move |st: &mut State, tx: &mut Tx| {
                                            st.set_band_stretch_range_mode(
                                                &eq_one, &b_one, false, now_ms, tx,
                                            );
                                        }),
                                )
                                .child(
                                    editor_chip(
                                        "band_range_stretch",
                                        "Stretch Range",
                                        has_range,
                                        48.0,
                                    )
                                    .grow(1.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.set_band_stretch_range_mode(
                                            &eq_rng, &b_rng, true, now_ms, tx,
                                        );
                                    }),
                                ),
                        );

                    if has_range {
                        let min_v = b.min_lb.unwrap_or(10.0);
                        let max_v = b.max_lb.unwrap_or(30.0);
                        let eq_mnd = equipment_id.to_string();
                        let eq_mni = equipment_id.to_string();
                        let eq_mxd = equipment_id.to_string();
                        let eq_mxi = equipment_id.to_string();
                        let b_mnd = b.id.clone();
                        let b_mni = b.id.clone();
                        let b_mxd = b.id.clone();
                        let b_mxi = b.id.clone();

                        expanded_panel = expanded_panel
                            .child(
                                col()
                                    .w_full()
                                    .gap(4.0)
                                    .child(editor_section_label("STRETCH MIN"))
                                    .child(editor_stepper_row(
                                        "band_min_dec",
                                        format!("−{} {unit_s}", format_lb(band_delta)),
                                        s.units.format_weight_with_unit(min_v),
                                        "band_min_inc",
                                        format!("+{} {unit_s}", format_lb(band_delta)),
                                        move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_band_min_in_unit(
                                                &eq_mnd, &b_mnd, -band_delta, now_ms, tx,
                                            );
                                        },
                                        move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_band_min_in_unit(
                                                &eq_mni, &b_mni, band_delta, now_ms, tx,
                                            );
                                        },
                                    )),
                            )
                            .child(
                                col()
                                    .w_full()
                                    .gap(4.0)
                                    .child(editor_section_label("STRETCH MAX"))
                                    .child(editor_stepper_row(
                                        "band_max_dec",
                                        format!("−{} {unit_s}", format_lb(band_delta)),
                                        s.units.format_weight_with_unit(max_v),
                                        "band_max_inc",
                                        format!("+{} {unit_s}", format_lb(band_delta)),
                                        move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_band_max_in_unit(
                                                &eq_mxd, &b_mxd, -band_delta, now_ms, tx,
                                            );
                                        },
                                        move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_band_max_in_unit(
                                                &eq_mxi, &b_mxi, band_delta, now_ms, tx,
                                            );
                                        },
                                    )),
                            );
                    }

                    // 2-row labeled color swatch grid (NEVER color-only!)
                    let mut color_grid = col()
                        .w_full()
                        .gap(6.0)
                        .child(editor_section_label("COLOR TAG (OPTIONAL)"));
                    for chunk in BAND_COLORS.chunks(4) {
                        let mut cr = row().w_full().gap(5.0);
                        for &(slug, label, hex_opt) in chunk {
                            let is_sel = match (&b.color_tag, hex_opt) {
                                (None, None) => true,
                                (Some(cur), Some(_)) => cur.eq_ignore_ascii_case(label),
                                _ => false,
                            };
                            let eq_col = equipment_id.to_string();
                            let b_col = b.id.clone();
                            let next_val = if hex_opt.is_some() { Some(label) } else { None };
                            let fill = if is_sel { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
                            let border = if is_sel { SAFETY_ORANGE } else { KEYCAP_LIP };
                            let lip = if is_sel { 1.0 } else { 3.0 };
                            let fg = if is_sel { SAFETY_ORANGE } else { TEXT_PRIMARY };

                            let mut inner = row().gap(4.0).items_center();
                            if let Some(hex) = hex_opt {
                                inner = inner.child(
                                    el().w(12.0)
                                        .h(12.0)
                                        .radius(2.0)
                                        .fill(Color::srgb(hex))
                                        .border_sides(
                                            [1.0, 1.0, 1.0, 1.0],
                                            Color::srgb(if hex == 0x111413 {
                                                TEXT_MUTED
                                            } else {
                                                BORDER_HAIRLINE
                                            }),
                                        ),
                                );
                            }
                            inner = inner.child(
                                text(if hex_opt.is_some() { label } else { "None" })
                                    .font(sans(11.0, 700.0))
                                    .color(Color::srgb(fg)),
                            );

                            cr = cr.child(
                                el().key(format!("band_color_{slug}"))
                                    .role("button")
                                    .label(format!("Color tag {label}"))
                                    .focusable(true)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .h(48.0)
                                    .px(4.0)
                                    .radius(6.0)
                                    .fill(Color::srgb(fill))
                                    .border_sides([1.0, 1.0, lip, 1.0], Color::srgb(border))
                                    .center()
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.set_band_color_tag(
                                            &eq_col, &b_col, next_val, now_ms, tx,
                                        );
                                    })
                                    .child(inner),
                            );
                        }
                        color_grid = color_grid.child(cr);
                    }

                    expanded_panel = expanded_panel.child(color_grid).child(
                        el().key(format!("band_rm_{}", b.id))
                            .role("button")
                            .label(format!("Delete {} band", s.units.format_weight_with_unit(b.effective_lb)))
                            .focusable(true)
                            .w_full()
                            .h(48.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_SLAB))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(STATE_FATIGUED))
                            .center()
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.remove_weighted_band(&b_rm, now_ms, tx);
                            })
                            .child(
                                text("Delete Band")
                                    .font(sans(13.5, 700.0))
                                    .color(Color::srgb(STATE_FATIGUED)),
                            ),
                    );

                    band_card = band_card.child(expanded_panel);
                }

                body = body.child(band_card);
            }

            // Add new band row
            body = body.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(
                        keycap(
                            "band_new_dec",
                            format!("−{}", format_lb(band_delta)),
                            false,
                            48.0,
                        )
                            .w(54.0)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.adjust_new_band_in_unit(-band_delta, tx);
                            }),
                    )
                    .child(
                        el().grow(1.0)
                            .min_w(0.0)
                            .h(48.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                            .center()
                            .child(
                                text(format!(
                                    "{} band",
                                    s.units.format_weight_with_unit(s.new_band_lb)
                                ))
                                    .font(mono(13.5, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            ),
                    )
                    .child(
                        keycap(
                            "band_new_inc",
                            format!("+{}", format_lb(band_delta)),
                            false,
                            48.0,
                        )
                            .w(54.0)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.adjust_new_band_in_unit(band_delta, tx);
                            }),
                    )
                    .child(
                        el().key("band_add_btn")
                            .role("button")
                            .label("Add band")
                            .focusable(true)
                            .h(48.0)
                            .px(12.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_KEYCAP))
                            .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
                            .center()
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.add_weighted_band(now_ms, tx);
                            })
                            .child(
                                text("+ Add")
                                    .font(sans(13.5, 700.0))
                                    .color(Color::srgb(SAFETY_ORANGE)),
                            ),
                    ),
            );

            // Stacking toggle + live stack sums preview
            let all_sums = eq.constraint.available_settings_lb();
            let sums_txt = if all_sums.is_empty() {
                "None yet".into()
            } else {
                let shown: Vec<String> = all_sums
                    .iter()
                    .take(10)
                    .map(|w| s.units.format_weight_value(*w))
                    .collect();
                let tail = if all_sums.len() > 10 {
                    format!(" … ({} total)", all_sums.len())
                } else {
                    String::new()
                };
                format!("{} {unit_s}{tail}", shown.join(", "))
            };
            body = body
                .child(
                    editor_toggle_row(
                        "band_stack_toggle",
                        "Allow Stacking",
                        "Combine 2–3 bands for heavier resistance",
                        *allow_stacking,
                    )
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.toggle_band_stacking(now_ms, tx);
                    }),
                )
                .child(
                    col()
                        .w_full()
                        .px(10.0)
                        .py(8.0)
                        .gap(3.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                        .child(
                            text("AVAILABLE STACKS")
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        )
                        .child(
                            text(sums_txt)
                                .font(mono(12.0, 700.0))
                                .color(Color::srgb(STATE_READY))
                                .wrap(),
                        ),
                );

            // THREE independent BandUses toggles
            let eq_u1 = equipment_id.to_string();
            let eq_u2 = equipment_id.to_string();
            body = body.child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(editor_section_label("USE FOR"))
                    .child(
                        editor_toggle_row(
                            "band_use_standalone",
                            "Standalone Exercises",
                            "Band presses, rows, curls, and face pulls",
                            uses.standalone,
                        )
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.toggle_band_use_standalone(&eq_u1, now_ms, tx);
                        }),
                    )
                    .child(
                        editor_toggle_row(
                            "band_use_assistance",
                            "Assisted Pull-Ups & Dips",
                            "Suggests lightest band needed to hit target reps",
                            uses.assistance,
                        )
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.toggle_band_use_assistance(&eq_u2, now_ms, tx);
                        }),
                    )
                    .child(
                        editor_toggle_row(
                            "band_use_cap_boost",
                            "Weight-Cap Boost",
                            "Offers bands to boost capped dumbbell lifts",
                            uses.cap_boost,
                        )
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.toggle_band_cap_boost(now_ms, tx);
                        }),
                    ),
            );
        }
        EquipmentConstraint::Station {
            supports_added_weight,
            max_added_weight_lb,
            added_weight_increment_lb,
        } => {
            let id_st = equipment_id.to_string();
            body = body.child(
                editor_toggle_row(
                    "station_added_toggle",
                    "Supports Added Weight",
                    "Dip belt, weighted vest, or dumbbell held between feet",
                    *supports_added_weight,
                )
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.toggle_station_supports_added_weight(&id_st, now_ms, tx);
                }),
            );

            if *supports_added_weight {
                let max_lb = max_added_weight_lb.unwrap_or(90.0);
                let step = added_weight_increment_lb
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(5.0);
                let step_disp = step_in_display_unit(step, unit);
                let id_sd = equipment_id.to_string();
                let id_si = equipment_id.to_string();
                body = body
                    .child(
                        col()
                            .key("station_max_section")
                            .w_full()
                            .gap(5.0)
                            .child(editor_section_label("MAX ADDED WEIGHT"))
                            .child(editor_stepper_row(
                                "station_max_dec",
                                format!("−{}", format_lb(step_disp)),
                                format!("+{}", s.units.format_weight_with_unit(max_lb)),
                                "station_max_inc",
                                format!("+{}", format_lb(step_disp)),
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_station_max_added_weight_in_unit(
                                        &id_sd, -step_disp, now_ms, tx,
                                    );
                                },
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_station_max_added_weight_in_unit(
                                        &id_si, step_disp, now_ms, tx,
                                    );
                                },
                            )),
                    )
                    .child(editor_increment_block(
                        equipment_id,
                        format!("ADDED WEIGHT STEP ({unit_u})"),
                        unit,
                        false,
                        step,
                        now_ms,
                    ));
            }
        }
    }

    if let Some(msg) = &s.eq_editor_feedback {
        body = body.child(
            el().key("eq_editor_feedback")
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SOLAR_YELLOW))
                .child(
                    text(msg.clone())
                        .font(sans(12.5, 600.0))
                        .color(Color::srgb(SOLAR_YELLOW))
                        .wrap(),
                ),
        );
    }

    // Destructive footer inside scroll
    body = body.child(
        el().key("eq_editor_remove_btn")
            .role("button")
            .label(format!("Remove {title} from {loc_name}"))
            .focusable(true)
            .w_full()
            .h(48.0)
            .mt(6.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(STATE_FATIGUED))
            .center()
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.remove_equipment_and_close_editor(&eq_id_rm, now_ms, tx);
            })
            .child(
                text(format!("Remove from {loc_name}"))
                    .font(sans(13.5, 700.0))
                    .color(Color::srgb(STATE_FATIGUED)),
            ),
    );

    // Sticky bottom live preview + DONE CTA
    let preview_line = s.equipment_live_preview(eq);
    let sticky_footer = col()
        .w_full()
        .gap(8.0)
        .pt(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            col()
                .key("eq_live_preview")
                .w_full()
                .px(12.0)
                .py(8.0)
                .gap(3.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .child(
                    text("WHAT THIS CHANGES")
                        .font(mono(10.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    text(preview_line)
                        .font(mono(12.5, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                ),
        )
        .child(
            primary_cta("eq_editor_done_btn", "DONE", false).on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::None;
                    tx.haptic(rune::Haptic::Selection);
                },
            ),
        );

    col()
        .key("equipment_editor_sheet")
        .role("dialog")
        .modal_tx(false, |st: &mut State, tx: &mut Tx| {
            st.overlay = Overlay::None;
            tx.haptic(rune::Haptic::Selection);
        })
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .w_full()
        .h_full()
        .min_h(0.0)
        .pt(10.0 + insets.top)
        .pr(14.0 + insets.right)
        .pb(12.0 + insets.bottom)
        .pl(14.0 + insets.left)
        .gap(10.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(top_bar)
        .child(body)
        .child(sticky_footer)
}

fn settings_sync_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let pending = s.pending_outbox_count();
    let seq = s.last_synced_seq();

    let status_line = match &s.sync_status {
        crate::app::SyncStatus::Idle => format!("Ready · {pending} ops queued · seq #{seq}"),
        crate::app::SyncStatus::Syncing => "Syncing outbox with Cloudflare UserLiftingDO…".into(),
        crate::app::SyncStatus::Synced { pushed, pulled, unapplied: 0, seq } => {
            format!("Synced ✓ · pushed {pushed}, pulled {pulled} · seq #{seq}")
        }
        crate::app::SyncStatus::Synced { pushed, pulled, unapplied, seq } => format!(
            "Synced · pushed {pushed}, pulled {pulled}, {unapplied} could not be applied · seq #{seq}"
        ),
        crate::app::SyncStatus::Error(msg) => format!("Sync note: {msg}"),
    };

    let field_box = |input: El| -> El {
        el().w_full()
            .h(44.0)
            .px(10.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
            .items_center()
            .child(input)
    };

    let units_section = col()
        .key("settings_units_section")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .child(
            text("UNITS")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            text("Weight")
                .font(mono(11.0, 600.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    keycap(
                        "unit_weight_lb",
                        "LB (Pounds)",
                        s.units.weight == WeightUnit::Lb,
                        48.0,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.set_weight_unit(WeightUnit::Lb, tx);
                    }),
                )
                .child(
                    keycap(
                        "unit_weight_kg",
                        "KG (Kilograms)",
                        s.units.weight == WeightUnit::Kg,
                        48.0,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.set_weight_unit(WeightUnit::Kg, tx);
                    }),
                ),
        )
        .child(
            text("Distance & Pace")
                .font(mono(11.0, 600.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    keycap(
                        "unit_dist_metric",
                        "KM / M",
                        s.units.distance == DistanceUnit::Metric,
                        48.0,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.set_distance_unit(DistanceUnit::Metric, tx);
                    }),
                )
                .child(
                    keycap(
                        "unit_dist_imperial",
                        "MI / FT",
                        s.units.distance == DistanceUnit::Imperial,
                        48.0,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.set_distance_unit(DistanceUnit::Imperial, tx);
                    }),
                ),
        )
        .child(
            text("SkiErg & RowErg always display /500m pace")
                .font(sans(12.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );

    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(units_section)
        .child(training_preferences_section(s, now_ms))
        .child(
            col()
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(4.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .child(
                    text("LOCAL STORAGE")
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    text(s.db_label.clone())
                        .font(mono(12.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                )
                .child(
                    text(format!("Pending outbox: {pending} ops · Last seq: #{seq}"))
                        .font(mono(12.0, 500.0))
                        .color(Color::srgb(STATE_READY))
                        .wrap(),
                ),
        )
        .child(
            col()
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .child(
                    text("CLOUDFLARE WORKER / DO SYNC")
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    text("Worker URL")
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(field_box(
                    text_input(&s.sync_url_input, mono(13.0, 500.0))
                        .key("sync_url_input")
                        .w_full()
                        .single_line()
                        .placeholder("https://anyset-api.your-domain.workers.dev", Color::srgb(TEXT_SECONDARY))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .on_edit(|st: &mut State| &mut st.sync_url_input),
                ))
                .child(
                    text("User ID")
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(field_box(
                    text_input(&s.sync_user_input, mono(13.0, 500.0))
                        .key("sync_user_input")
                        .w_full()
                        .single_line()
                        .placeholder("default-user", Color::srgb(TEXT_SECONDARY))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .on_edit(|st: &mut State| &mut st.sync_user_input),
                ))
                .child(
                    text("Auth Token")
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(field_box(
                    text_input(&s.sync_token_input, mono(13.0, 500.0))
                        .key("sync_token_input")
                        .w_full()
                        .single_line()
                        .placeholder("Bearer token", Color::srgb(TEXT_SECONDARY))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .on_edit(|st: &mut State| &mut st.sync_token_input),
                ))
                .child(
                    keycap("settings_save_config_btn", "SAVE SYNC CONFIG", false, 42.0)
                        .w_full()
                        .on_press(|st: &mut State, tx: &mut Tx| st.save_sync_inputs(tx)),
                )
                .child(
                    text(status_line)
                        .font(sans(13.0, 500.0))
                        .color(Color::srgb(SAFETY_ORANGE))
                        .wrap(),
                ),
        )
        .child(
            primary_cta("settings_sync_now_btn", "SYNC OUTBOX NOW", false)
                .on_press(|st: &mut State, tx: &mut Tx| st.trigger_sync(tx)),
        )
        .child(
            col()
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .child(
                    text("MUSCLES & ADAPTATION")
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    text({
                        let priority_n = s.specialized_muscles().len();
                        let combined_pct = (s.recovery.systemic_readiness * 100.0).round() as u32;
                        format!(
                            "Combined {combined_pct}% · {priority_n} of {MAX_SPECIALIZED_MUSCLES} priority"
                        )
                    })
                    .font(mono(12.0, 600.0))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .wrap(),
                )
                .child(
                    keycap("settings_training_plan_btn", "Training Days & Goal →", false, 48.0)
                        .w_full()
                        .on_press(|st: &mut State, tx: &mut Tx| st.open_training_plan(tx)),
                )
                .child(
                    keycap(
                        "settings_muscle_targets_btn",
                        "Muscle Targets & Priority →",
                        false,
                        48.0,
                    )
                    .w_full()
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.open_muscle_readiness(MuscleSheetTab::Targets, tx);
                    }),
                ),
        )
        .child(workout_timer_display_controls(s, now_ms))
        .child(
            keycap("settings_export_openset_btn", "SHARE LATEST OPENSET v1 JSON", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.share_openset_json("settings_export_openset_btn", tx);
                }),
        )
        .child(
            keycap("settings_catalog_btn", "EXERCISE LIBRARY →", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.open_exercise_catalog(tx);
                }),
        )
        .child(
            keycap("settings_import_openset_btn", "IMPORT OPENSET v1 WORKOUT →", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::ImportOpenSet;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                }),
        )
        .child(
            keycap("settings_import_history_btn", "IMPORT OPENSET v1 HISTORY →", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.open_history_importer(tx);
                }),
        );

    if let Some(fb) = &s.share_feedback {
        body = body.child(
            text(fb.clone())
                .font(mono(12.0, 500.0))
                .color(Color::srgb(STATE_READY))
                .wrap(),
        );
    }

    body = body.child(
        text("Exercise data by RepDB (repdb.co) · OpenSet v1 compatible")
            .font(mono(11.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY))
            .wrap(),
    );

    modal_shell("settings_sync_sheet", "Settings", insets, body)
}

fn pref_toggle_row(
    key: &'static str,
    title: &'static str,
    helper: &'static str,
    active: bool,
    on_tap: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .w_full()
        .pt(8.0)
        .justify_between()
        .items_center()
        .gap(10.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                )
                .child(
                    text(helper)
                        .font(sans(12.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                ),
        )
        .child(
            keycap(key, if active { "ON" } else { "OFF" }, active, 48.0)
                .w(68.0)
                .on_press(on_tap),
        )
}

fn rest_scale_keycap(
    key: &'static str,
    title: &'static str,
    mult: &'static str,
    active: bool,
) -> El {
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
    let title_col = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };
    let mult_col = if active { TEXT_PRIMARY } else { TEXT_SECONDARY };

    col()
        .key(key)
        .role("button")
        .label(format!("{title} {mult}"))
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h(48.0)
        .px(6.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .gap(1.0)
        .child(
            text(title)
                .font(sans(13.0, 700.0))
                .color(Color::srgb(title_col)),
        )
        .child(
            text(mult)
                .font(mono(11.0, 700.0))
                .color(Color::srgb(mult_col)),
        )
}

fn training_plan_section(s: &State, now_ms: i64) -> El {
    let profile = s.training_profile;
    let mixed = profile.goal == anyset_engine::TrainingGoal::Mixed;
    let choice = |key: String, label: &str, a11y: String, active: bool| -> El {
        keycap(key, label.to_string(), active, 48.0).label(a11y).grow(1.0).min_w(0.0).px(4.0)
    };
    let setting = |title: &str, options: El| -> El {
        col()
            .w_full()
            .gap(6.0)
            .child(
                text(title.to_string())
                    .font(sans(14.0, 700.0))
                    .color(Color::srgb(TEXT_PRIMARY)),
            )
            .child(options)
    };

    let mut goal_row = row().w_full().gap(6.0);
    for (goal, key, label) in [
        (anyset_engine::TrainingGoal::BuildMuscle, "plan_goal_muscle", "Build muscle"),
        (anyset_engine::TrainingGoal::Mixed, "plan_goal_mixed", "Lift + condition"),
    ] {
        goal_row = goal_row.child(
            choice(key.into(), label, format!("Goal: {label}"), profile.goal == goal).on_press(
                move |st: &mut State, tx: &mut Tx| st.set_training_goal(goal, now_ms, tx),
            ),
        );
    }

    let mut lifting_row = row().w_full().gap(4.0);
    for days in [None, Some(2u8), Some(3), Some(4), Some(5), Some(6)] {
        let (key, label, a11y) = match days {
            None => ("auto".to_string(), "Auto".to_string(), "Lifting days: automatic".to_string()),
            Some(d) => (d.to_string(), d.to_string(), format!("{d} lifting days a week")),
        };
        lifting_row = lifting_row.child(
            choice(format!("plan_lifting_{key}"), &label, a11y, profile.lifting_days == days)
                .on_press(move |st: &mut State, tx: &mut Tx| st.set_lifting_days(days, now_ms, tx)),
        );
    }

    let mut section = col()
        .key("training_plan_section")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .child(setting("Goal", goal_row))
        .child(setting("Lifting Days per Week", lifting_row));

    if mixed {
        let mut conditioning_row = row().w_full().gap(4.0);
        for days in 1..=4u8 {
            conditioning_row = conditioning_row.child(
                choice(
                    format!("plan_conditioning_{days}"),
                    &days.to_string(),
                    format!("{days} conditioning days a week"),
                    profile.conditioning_days == days,
                )
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_conditioning_days(days, now_ms, tx)
                }),
            );
        }
        section = section.child(setting("Conditioning Days per Week", conditioning_row));
    }

    let effect = match (mixed, profile.lifting_days) {
        (false, None) => "Auto recommends Full Body up to three lifting days a week, and splits beyond that.",
        (true, None) | (_, Some(0..=3)) => "Lifting days are Full Body, so each muscle is trained often.",
        (_, Some(_)) => "Lifting days follow the split that is most due.",
    };
    section.child(
        text(format!("{effect} You can change any day on Today."))
            .font(sans(12.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY))
            .wrap(),
    )
}

fn training_preferences_section(s: &State, now_ms: i64) -> El {
    let mut rir_row = row().w_full().gap(6.0);
    for (val, key, label) in [
        (1.0f32, "pref_rir_1", "1 RIR"),
        (2.0f32, "pref_rir_2", "2 RIR"),
        (3.0f32, "pref_rir_3", "3 RIR"),
    ] {
        let active = (s.default_target_rir - val).abs() < 0.25;
        rir_row = rir_row.child(
            keycap(key, label, active, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(6.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_default_target_rir(val, now_ms, tx);
                }),
        );
    }

    let mut rest_row = row().w_full().gap(6.0);
    for (scale, key, title, mult) in [
        (0.75f32, "pref_rest_short", "Short", "0.75×"),
        (1.0f32, "pref_rest_std", "Standard", "1.0×"),
        (1.25f32, "pref_rest_ext", "Long", "1.25×"),
    ] {
        let active = (s.rest_duration_scale - scale).abs() < 0.1;
        rest_row = rest_row.child(
            rest_scale_keycap(key, title, mult, active).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.set_rest_duration_scale(scale, now_ms, tx);
                },
            ),
        );
    }

    let mut pre_set_mode_row = row().w_full().gap(6.0);
    for (mode, key, label) in [
        (
            PreSetWarmupMode::SmartPerLift,
            "pref_pre_set_warmup_smart",
            "Smart Per-Lift",
        ),
        (
            PreSetWarmupMode::PerMovementPattern,
            "pref_pre_set_warmup_pattern",
            "Per Pattern",
        ),
    ] {
        let active = s.default_pre_set_warmup_mode == mode;
        pre_set_mode_row = pre_set_mode_row.child(
            keycap(key, label, active, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(8.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_default_pre_set_warmup_mode(mode, now_ms, tx);
                }),
        );
    }

    let info_open = s.show_pre_set_warmup_style_info;
    let mut pre_set_style_block = col()
        .w_full()
        .pt(8.0)
        .gap(6.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(
                    text("Pre-Set Warm-up Style")
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    el().key("pref_pre_set_warmup_style_info")
                        .role("button")
                        .label("Explain pre-set warm-up styles")
                        .focusable(true)
                        .w(28.0)
                        .h(28.0)
                        .center()
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.toggle_pre_set_warmup_style_info(tx);
                        })
                        .child(icon(&ICON_INFO, 16.0).color(Color::srgb(if info_open {
                            SAFETY_ORANGE
                        } else {
                            TEXT_SECONDARY
                        }))),
                ),
        )
        .child(pre_set_mode_row);

    if info_open {
        pre_set_style_block = pre_set_style_block.child(
            col()
                .key("pre_set_warmup_style_info_card")
                .w_full()
                .px(10.0)
                .py(8.0)
                .gap(6.0)
                .radius(6.0)
                .fill(Color::srgb(BG_SLAB))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text("Smart Per-Lift: Full warm-up sets for cold compounds, and 1 quick feeler set for isolations or muscles already warm from earlier in the workout.")
                        .font(sans(12.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                )
                .child(
                    text("Per Pattern: Full warm-up sets only before the first compound of each new movement pattern, skipping follow-up lifts and isolations.")
                        .font(sans(12.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                ),
        );
    }

    col()
        .key("training_preferences_section")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            text("TRAINING PREFERENCES")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(pref_toggle_row(
            "pref_supersets_toggle",
            "Antagonist Supersets",
            "Pair opposing lifts to save time",
            s.allow_supersets,
            move |st: &mut State, tx: &mut Tx| st.toggle_allow_supersets(now_ms, tx),
        ))
        .child(
            col()
                .w_full()
                .pt(8.0)
                .gap(6.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text("Default Target RIR")
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(rir_row),
        )
        .child(pref_toggle_row(
            "pref_rest_auto_advance_toggle",
            "Rest Auto-Advance at 0:00",
            "Opens next set automatically; counts overrun in session bar",
            s.rest_auto_advance,
            |st: &mut State, tx: &mut Tx| st.toggle_rest_auto_advance(tx),
        ))
        .child(
            col()
                .w_full()
                .pt(8.0)
                .gap(6.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text("Rest Length Scale")
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(rest_row),
        )
        .child(pref_toggle_row(
            "pref_hands_free_myo_toggle",
            "Hands-Free Myo-Reps Default",
            "Auto-cues GO at 0s during Short Pause",
            s.default_hands_free_myo_reps,
            |st: &mut State, tx: &mut Tx| st.toggle_default_hands_free_myo_reps(tx),
        ))
        .child(pref_toggle_row(
            "pref_high_rep_tempo_toggle",
            "Tempo Cues on High-Rep Sets",
            "Shows pacing guide on sets of 15+ reps",
            s.show_high_rep_tempo_cues,
            move |st: &mut State, tx: &mut Tx| st.toggle_show_high_rep_tempo_cues(now_ms, tx),
        ))
        .child(pref_toggle_row(
            "pref_pre_set_warmups_toggle",
            "Pre-Set Warm-ups",
            "Warm-up sets before lifts (separate from pre-workout warm-up)",
            s.default_pre_set_warmups,
            move |st: &mut State, tx: &mut Tx| st.toggle_default_pre_set_warmups(now_ms, tx),
        ))
        .child(pre_set_style_block)
        .child(pref_toggle_row(
            "pref_advanced_lifts_toggle",
            "Advanced Lifts in Auto-Picks",
            "Adds Olympic lifts, pistol squats & high-skill moves",
            s.include_advanced_lifts,
            move |st: &mut State, tx: &mut Tx| st.toggle_include_advanced_lifts(now_ms, tx),
        ))
        .child(
            el().w_full()
                .pt(8.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text(format!(
                        "Last duration: {}m (saved from Today)",
                        s.target_duration_min
                    ))
                    .font(mono(11.0, 500.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .wrap(),
                ),
        )
}

fn history_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let now_sec = now_ms / 1000;
    let sessions = s.store.list_workout_sessions().unwrap_or_default();
    let set_counts = s.store.list_session_set_counts().unwrap_or_default();

    // Build all-history ExerciseTrendSummary entries (no 14-day cutoff, no take(10) cap). Sets are
    // grouped first so each trend reads only its own exercise's sets.
    let mut sets_by_ex: std::collections::BTreeMap<&str, Vec<&anyset_domain::WorkoutSet>> =
        std::collections::BTreeMap::new();
    for ws in &s.history {
        sets_by_ex.entry(&ws.exercise_id).or_default().push(ws);
    }
    let mut trends: Vec<anyset_engine::ExerciseTrendSummary> = sets_by_ex
        .into_iter()
        .filter_map(|(ex_id, sets)| anyset_engine::compute_exercise_trend(ex_id, sets, now_sec))
        .collect();
    let total_pr_count = trends.len();

    let tabs = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            keycap(
                "history_tab_sessions",
                format!("Sessions ({})", sessions.len()),
                s.history_tab == HistoryTab::Sessions,
                48.0,
            )
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .on_press(|st: &mut State, tx: &mut Tx| {
                st.set_history_tab(HistoryTab::Sessions, tx);
            }),
        )
        .child(
            keycap(
                "history_tab_prs",
                format!("Exercise PRs ({total_pr_count})"),
                s.history_tab == HistoryTab::ExercisePrs,
                48.0,
            )
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .on_press(|st: &mut State, tx: &mut Tx| {
                st.set_history_tab(HistoryTab::ExercisePrs, tx);
            }),
        );

    let mut scroll_body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    match s.history_tab {
        HistoryTab::Sessions => {
            if let Some(res) = &s.history_import_result {
                scroll_body = scroll_body.child(
                    col()
                        .key("history_import_result_banner")
                        .w_full()
                        .px(12.0)
                        .py(8.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(STATE_READY))
                        .child(
                            text(res.clone())
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(STATE_READY))
                                .wrap(),
                        ),
                );
            }

            // 7-Day Volume Summary Strip
            // Same window as the weekly set counts
            let week_cutoff = anyset_engine::weekly_window_start(
                now_sec,
                s.platform.local_utc_offset_sec(now_sec),
            );
            let sess_7d = sessions
                .iter()
                .filter(|sess| sess.started_at >= week_cutoff)
                .count();
            let mut muscle_vols: Vec<(anyset_domain::MuscleGroup, f32)> = s
                .recovery
                .muscles
                .values()
                .filter(|m| m.weekly_effective_sets >= 0.1)
                .map(|m| (m.muscle, m.weekly_effective_sets))
                .collect();
            // Hard sets, not the sum of muscle credit, which would count a bench press set twice
            let hard_sets_7d = s
                .history
                .iter()
                .filter(|ws| ws.completed_at.is_some_and(|ts| ts >= week_cutoff))
                .filter(|ws| {
                    s.catalog
                        .get(&ws.exercise_id)
                        .is_some_and(|ex| anyset_engine::counts_toward_weekly_volume(ex, ws))
                })
                .count();
            muscle_vols.sort_by(|a, b| {
                b.1.total_cmp(&a.1)
                    .then_with(|| muscle_label(a.0).cmp(muscle_label(b.0)))
            });
            let top_muscles = if muscle_vols.is_empty() {
                "No hard sets logged in the last 7 days.".to_string()
            } else {
                muscle_vols
                    .into_iter()
                    .take(3)
                    .map(|(m, v)| format!("{} {}", muscle_label(m), format_lb(v)))
                    .collect::<Vec<_>>()
                    .join(" · ")
            };

            scroll_body = scroll_body.child(
                col()
                    .key("history_7d_volume_strip")
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(4.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .child(
                        text(format!(
                            "LAST 7 DAYS · {sess_7d} {} · {hard_sets_7d} {}",
                            if sess_7d == 1 { "SESSION" } else { "SESSIONS" },
                            if hard_sets_7d == 1 { "HARD SET" } else { "HARD SETS" }
                        ))
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(SAFETY_ORANGE))
                        .wrap(),
                    )
                    .child(
                        text(top_muscles)
                            .font(mono(12.0, 600.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .wrap(),
                    ),
            );

            if sessions.is_empty() {
                scroll_body = scroll_body.child(
                    col()
                        .key("history_sessions_empty")
                        .w_full()
                        .px(12.0)
                        .py(14.0)
                        .gap(4.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            text("No workouts logged yet.")
                                .font(sans(14.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY)),
                        )
                        .child(
                            text("Start Today's session or import past OpenSet v1 history to populate e1RM baselines and trends.")
                                .font(sans(13.0, 400.0))
                                .color(Color::srgb(TEXT_SECONDARY))
                                .wrap(),
                        )
                        .child(
                            keycap(
                                "history_empty_import_btn",
                                "IMPORT OPENSET v1 HISTORY →",
                                false,
                                48.0,
                            )
                            .w_full()
                            .mt(6.0)
                            .on_press(|st: &mut State, tx: &mut Tx| {
                                st.open_history_importer(tx);
                            }),
                        ),
                );
            } else {
                for sess in &sessions {
                    let loc_name = s.location_display_name(&sess.location_id);
                    let sess_title = sess
                        .name
                        .as_deref()
                        .unwrap_or_else(|| split_label(sess.chosen_split));
                    let age = format_relative_age(sess.started_at, now_sec);
                    let dur_min = match sess.ended_at {
                        Some(end) if end > sess.started_at => ((end - sess.started_at) / 60).max(1),
                        _ => sess.target_duration_min as i64,
                    };
                    let sets_n = set_counts.get(&sess.id).copied().unwrap_or(0);
                    let sid_tap = sess.id.clone();

                    let title_row = row().w_full().gap(8.0).items_center().child(
                        text(sess_title)
                            .font(sans(15.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    );

                    scroll_body = scroll_body.child(
                        row()
                            .key(format!("history_sess_{}", sess.id))
                            .role("button")
                            .label(format!("Open {sess_title} session from {age}"))
                            .focusable(true)
                            .w_full()
                            .min_h(68.0)
                            .px(12.0)
                            .py(10.0)
                            .gap(10.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                            .justify_between()
                            .items_center()
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.open_session_detail(sid_tap.clone(), tx);
                            })
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .gap(4.0)
                                    .child(title_row)
                                    .child(
                                        text(format!(
                                            "{age} · {loc_name} · {dur_min}m · {sets_n} {}",
                                            if sets_n == 1 { "set" } else { "sets" }
                                        ))
                                        .font(mono(12.0, 500.0))
                                        .color(Color::srgb(TEXT_SECONDARY))
                                        .wrap(),
                                    ),
                            )
                            .child(
                                text("›")
                                    .font(mono(18.0, 700.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    );
                }
            }
        }
        HistoryTab::ExercisePrs => {
            let query = s.history_pr_search.text.trim().to_lowercase();
            let has_query = !query.is_empty();

            let mut search_bar = row()
                .w_full()
                .h(48.0)
                .pl(12.0)
                .pr(if has_query { 4.0 } else { 12.0 })
                .gap(6.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .items_center()
                .child(
                    text_input(&s.history_pr_search, sans(14.0, 500.0))
                        .key("history_pr_search_input")
                        .label("Search logged exercises")
                        .grow(1.0)
                        .min_w(0.0)
                        .single_line()
                        .placeholder("Search logged exercises…", Color::srgb(TEXT_SECONDARY))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .on_edit(|st: &mut State| &mut st.history_pr_search),
                );
            if has_query {
                search_bar = search_bar.child(
                    el().key("history_pr_search_clear")
                        .role("button")
                        .label("Clear search")
                        .focusable(true)
                        .w(40.0)
                        .h(40.0)
                        .radius(4.0)
                        .center()
                        .on_press(|st: &mut State, tx: &mut Tx| st.clear_history_pr_search(tx))
                        .child(
                            text("×")
                                .font(mono(18.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        ),
                );
            }

            let sort_row = row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(
                    keycap(
                        "history_sort_recent",
                        "Recent",
                        s.history_pr_sort == HistoryPrSort::Recent,
                        48.0,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.set_history_pr_sort(HistoryPrSort::Recent, tx);
                    }),
                )
                .child(
                    keycap(
                        "history_sort_best",
                        "Best e1RM",
                        s.history_pr_sort == HistoryPrSort::BestE1rm,
                        48.0,
                    )
                    .grow(1.0)
                    .min_w(0.0)
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.set_history_pr_sort(HistoryPrSort::BestE1rm, tx);
                    }),
                );

            scroll_body = scroll_body.child(search_bar).child(sort_row);

            if has_query {
                trends.retain(|t| {
                    let name = s
                        .catalog
                        .get(&t.exercise_id)
                        .map(|e| e.name.as_str())
                        .unwrap_or(&t.exercise_id);
                    name.to_lowercase().contains(&query)
                        || t.exercise_id.to_lowercase().contains(&query)
                });
            }

            match s.history_pr_sort {
                HistoryPrSort::Recent => trends.sort_by(|a, b| {
                    b.last_performed_at
                        .cmp(&a.last_performed_at)
                        .then_with(|| b.best_e1rm_lb.total_cmp(&a.best_e1rm_lb))
                        .then_with(|| a.exercise_id.cmp(&b.exercise_id))
                }),
                HistoryPrSort::BestE1rm => trends.sort_by(|a, b| {
                    b.best_e1rm_lb
                        .total_cmp(&a.best_e1rm_lb)
                        .then_with(|| b.last_performed_at.cmp(&a.last_performed_at))
                        .then_with(|| a.exercise_id.cmp(&b.exercise_id))
                }),
            }

            if trends.is_empty() {
                if has_query {
                    scroll_body = scroll_body.child(
                        col()
                            .key("history_prs_search_empty")
                            .w_full()
                            .px(12.0)
                            .py(14.0)
                            .gap(10.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                            .child(
                                text(format!(
                                    "No logged exercises match \"{}\".",
                                    s.history_pr_search.text.trim()
                                ))
                                .font(sans(13.0, 500.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .wrap(),
                            )
                            .child(
                                keycap("history_prs_reset_search_btn", "Clear Search", false, 48.0)
                                    .w_full()
                                    .on_press(|st: &mut State, tx: &mut Tx| {
                                        st.clear_history_pr_search(tx);
                                    }),
                            ),
                    );
                } else {
                    scroll_body = scroll_body.child(
                        text("Complete your first working sets to track RIR-normalized strength curves across locations.")
                            .font(sans(13.0, 400.0))
                            .color(Color::srgb(TEXT_SECONDARY))
                            .wrap(),
                    );
                }
            } else {
                for (idx, trend) in trends.iter().enumerate() {
                    let name = s
                        .catalog
                        .get(&trend.exercise_id)
                        .map(|e| e.name.as_str())
                        .unwrap_or(&trend.exercise_id);
                    let age = format_relative_age(trend.last_performed_at, now_sec);
                    let has_trend = trend.points_lb.len() >= 2;
                    let sub_line = if has_trend {
                        format!("{age} · {} sessions", trend.session_count)
                    } else {
                        format!("{age} · First session")
                    };
                    let ex_id_tap = trend.exercise_id.clone();

                    let mut right_col = col().items_end().gap(2.0).child(
                        text(s.units.format_e1rm(trend.best_e1rm_lb))
                            .font(mono(13.0, 700.0))
                            .color(Color::srgb(STATE_READY)),
                    );
                    if let Some(delta) = trend.delta_30d_lb {
                        let d_col = if delta >= 0.0 {
                            STATE_READY
                        } else {
                            TEXT_SECONDARY
                        };
                        right_col = right_col.child(
                            text(format!("{} / 30d", s.units.format_delta(delta)))
                                .font(mono(11.0, 600.0))
                                .color(Color::srgb(d_col)),
                        );
                    }

                    let mut pr_row = row()
                        .key(format!("history_ex_{idx}"))
                        .role("button")
                        .label(format!("Exercise info for {name}"))
                        .focusable(true)
                        .w_full()
                        .min_h(64.0)
                        .px(12.0)
                        .py(10.0)
                        .gap(8.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .justify_between()
                        .items_center()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.open_exercise_info(
                                ex_id_tap.clone(),
                                None,
                                None,
                                InfoReturn::History,
                                tx,
                            );
                        })
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(name)
                                        .font(sans(14.0, 600.0))
                                        .color(Color::srgb(TEXT_PRIMARY))
                                        .wrap(),
                                )
                                .child(
                                    text(sub_line)
                                        .font(mono(11.0, 500.0))
                                        .color(Color::srgb(TEXT_SECONDARY))
                                        .wrap(),
                                ),
                        );

                    if has_trend {
                        let start = trend.points_lb.len().saturating_sub(5);
                        pr_row = pr_row.child(e1rm_bar_sparkline(&trend.points_lb[start..], 24.0, 5.0));
                    }

                    pr_row = pr_row.child(right_col);
                    scroll_body = scroll_body.child(pr_row);
                }
            }
        }
    }

    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(tabs)
        .child(scroll_body);

    modal_shell_with_header_actions(
        "history_sheet",
        "History & Strength",
        "Close",
        Some(
            header_keycap("history_catalog_btn", "Exercises").on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.open_exercise_catalog(tx);
                },
            ),
        ),
        insets,
        body,
    )
}

fn session_detail_sheet(s: &State, session_id: &str, now_ms: i64, insets: SafeInsets) -> El {
    let now_sec = now_ms / 1000;
    let detail = s.store.get_session_detail(session_id).ok().flatten();
    let Some((sess, blocks, sets)) = detail else {
        return modal_shell_with_close_label(
            "session_detail_sheet",
            "Session Detail",
            "Back",
            insets,
            col()
                .w_full()
                .gap(10.0)
                .child(
                    text("Session not found.")
                        .font(sans(14.0, 500.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                ),
        );
    };

    let loc_name = s.location_display_name(&sess.location_id);
    let sess_title = sess
        .name
        .as_deref()
        .unwrap_or_else(|| split_label(sess.chosen_split));
    let age = format_relative_age(sess.started_at, now_sec);
    let date_str = format_utc_date(sess.started_at);
    let dur_label = match sess.ended_at {
        Some(end) if end > sess.started_at => format!("{}m actual", ((end - sess.started_at) / 60).max(1)),
        _ => format!("{}m budget", sess.target_duration_min),
    };
    let total_sets = sets.iter().filter(|ws| ws.set_kind.counts_as_set()).count();
    let overridden = sess.chosen_split != sess.recommended_split;

    // Metadata well
    let mut meta_top = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(8.0)
        .child(
            text(sess.status.to_uppercase())
                .font(mono(11.0, 700.0))
                .color(Color::srgb(STATE_READY)),
        );
    if overridden {
        meta_top = meta_top.child(
            text(format!(
                "Anyset suggested {}",
                split_label(sess.recommended_split)
            ))
            .key("session_suggested_split")
            .font(sans(12.0, 500.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        );
    }

    let meta_well = col()
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(6.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .child(meta_top)
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(8.0)
                .child(
                    text(format!("{age} · {date_str}"))
                        .font(mono(12.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                )
                .child(
                    text(dur_label)
                        .font(mono(12.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(8.0)
                .child(
                    text(loc_name)
                        .font(sans(13.0, 600.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                )
                .child(
                    text(format!(
                        "{total_sets} {}",
                        if total_sets == 1 { "set" } else { "sets" }
                    ))
                    .font(mono(12.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
                ),
        );

    let credited_list = s.credited_muscle_volume(&sets);

    let mut vol_well = col()
        .key("session_credited_volume")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(6.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            text("CREDITED MUSCLE VOLUME")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );
    if credited_list.is_empty() {
        vol_well = vol_well.child(
            text("No hard strength sets in this session.")
                .font(sans(13.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    } else {
        for chunk in credited_list.chunks(2) {
            let mut r = row().w_full().gap(12.0).items_center();
            for &(mg, val) in chunk {
                r = r.child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .justify_between()
                        .items_center()
                        .gap(6.0)
                        .child(
                            text(muscle_label(mg))
                                .font(sans(13.0, 500.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(
                            text(format_lb(val))
                                .font(mono(12.0, 700.0))
                                .color(Color::srgb(STATE_READY)),
                        ),
                );
            }
            if chunk.len() == 1 {
                r = r.child(el().grow(1.0));
            }
            vol_well = vol_well.child(r);
        }
    }

    let mut scroll_body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(meta_well)
        .child(vol_well)
        .child(
            text(format!("LOGGED BLOCKS ({})", blocks.len()))
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );

    for (blk_idx, blk) in blocks.iter().enumerate() {
        let planned_name = s
            .catalog
            .get(&blk.planned_exercise_id)
            .map(|e| e.name.as_str())
            .unwrap_or(&blk.planned_exercise_id);
        let blk_sets: Vec<&anyset_domain::WorkoutSet> = sets
            .iter()
            .filter(|ws| ws.block_id == blk.id)
            .collect();
        let is_ss = blk.execution_mode == ExecutionMode::Superset;

        // Detect mid-block swaps while preserving distinct swapped exercise names in order
        let mut swapped_to: Vec<String> = Vec::new();
        for ws in &blk_sets {
            if ws.exercise_id != blk.planned_exercise_id {
                if !swapped_to.contains(&ws.exercise_id) {
                    swapped_to.push(ws.exercise_id.clone());
                }
            }
        }
        let has_swap = !swapped_to.is_empty();

        let mut blk_card = col()
            .key(format!("session_blk_{blk_idx}"))
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(6.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides(
                [1.0, 1.0, 1.0, if is_ss { 3.0 } else { 1.0 }],
                Color::srgb(if is_ss {
                    SUPERSET_VIOLET
                } else {
                    BORDER_HAIRLINE
                }),
            )
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .child(
                        text(format!("{} · {planned_name}", blk_idx + 1))
                            .font(sans(14.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    ),
            );

        if has_swap {
            let swap_names = swapped_to
                .iter()
                .map(|id| {
                    s.catalog
                        .get(id)
                        .map(|e| e.name.as_str())
                        .unwrap_or(id.as_str())
                })
                .collect::<Vec<_>>()
                .join(", ");
            blk_card = blk_card.child(
                text(format!("Swapped from {planned_name} → {swap_names}"))
                    .key(format!("session_swap_note_{blk_idx}"))
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(SOLAR_YELLOW))
                    .wrap(),
            );
        }

        if blk_sets.is_empty() {
            blk_card = blk_card.child(
                text("No sets logged for this block.")
                    .font(sans(12.0, 400.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .wrap(),
            );
        } else {
            let mut set_no = 0;
            for ws in &blk_sets {
                let set_spec = s.catalog.get(&ws.exercise_id);
                let is_swapped_set = ws.exercise_id != blk.planned_exercise_id;
                let (metric_text, effort_text) = if let (Some(w_total), Some(reps)) =
                    (ws.actual_weight_lb, ws.actual_reps)
                {
                    let disp_w = history_display_weight_lb(w_total, set_spec);
                    let unit_s = s.units.weight_short();
                    let unit = if set_spec.is_some_and(|e| e.load_display == anyset_domain::LoadDisplayMode::PerHandPair) {
                        format!("{unit_s} ea")
                    } else {
                        unit_s.to_string()
                    };
                    let metric = if disp_w > 0.0 {
                        format!("{} {unit} × {reps}", s.units.format_weight_value(disp_w))
                    } else {
                        format!("BW × {reps}")
                    };
                    let effort = ws
                        .actual_rir
                        .map(|r| format!("{} RIR", format_lb(r)))
                        .unwrap_or_default();
                    (metric, effort)
                } else if let Some(reps) = ws.actual_reps {
                    let effort = ws
                        .actual_rir
                        .map(|r| format!("{} RIR", format_lb(r)))
                        .unwrap_or_default();
                    (format!("BW × {reps}"), effort)
                } else {
                    let mut parts = Vec::new();
                    if let Some(d) = ws.actual_distance_m {
                        parts.push(s.units.format_distance(d));
                    }
                    if let Some(dur) = ws.actual_duration_sec {
                        parts.push(format_mmss_sec(dur));
                    }
                    let effort = ws
                        .actual_rpe
                        .map(|r| format!("RPE {r:.1}"))
                        .unwrap_or_default();
                    (
                        if parts.is_empty() {
                            "Completed".into()
                        } else {
                            parts.join(" · ")
                        },
                        effort,
                    )
                };

                let row_label = match ws.set_kind {
                    SetKind::Warmup => "Warm-up".to_string(),
                    SetKind::MyoMini => "Mini-burst".to_string(),
                    _ => {
                        set_no += 1;
                        format!("Set {set_no}")
                    }
                };
                let set_label = if is_swapped_set {
                    let actual_name = set_spec
                        .map(|e| e.name.as_str())
                        .unwrap_or(&ws.exercise_id);
                    format!("{row_label} ({actual_name})")
                } else {
                    row_label
                };

                blk_card = blk_card.child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .pt(2.0)
                        .child(
                            text(set_label)
                                .font(mono(12.0, 500.0))
                                .color(Color::srgb(if is_swapped_set {
                                    SOLAR_YELLOW
                                } else {
                                    TEXT_SECONDARY
                                }))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(
                            text(metric_text)
                                .font(mono(12.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY)),
                        )
                        .child(
                            text(effort_text)
                                .font(mono(12.0, 500.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        ),
                );
            }
        }

        scroll_body = scroll_body.child(blk_card);
    }

    let sid_share = sess.id.clone();
    let sid_del = sess.id.clone();
    let mut footer = col()
        .w_full()
        .pt(8.0)
        .gap(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE));

    if let Some(fb) = &s.share_feedback {
        footer = footer.child(
            text(fb.clone())
                .font(mono(12.0, 500.0))
                .color(Color::srgb(STATE_READY))
                .wrap(),
        );
    }

    footer = footer
        .child({
            let sid_save = session_id.to_string();
            keycap(
                "session_save_custom_btn",
                "SAVE AS CUSTOM WORKOUT",
                false,
                48.0,
            )
            .w_full()
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.open_custom_builder_from_session(&sid_save, now_ms, tx);
            })
        })
        .child(
            keycap(
                "session_share_openset_btn",
                "SHARE OPENSET v1 JSON",
                false,
                52.0,
            )
            .w_full()
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.share_session_openset(&sid_share, "session_share_openset_btn", tx);
            }),
        )
        .child(
            if s.is_session_in_progress(session_id) {
                text("In progress. Finish or discard it from Today before deleting it.")
                    .key("session_in_progress_note")
                    .font(mono(12.0, 500.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .wrap()
            } else {
            el().key("session_delete_btn")
                .role("button")
                .label("Delete session")
                .focusable(true)
                .w_full()
                .h(52.0)
                .px(12.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.request_delete_session(sid_del.clone(), tx);
                })
                .child(
                    text("DELETE SESSION")
                        .font(mono(14.0, 700.0))
                        .color(Color::srgb(STATE_FATIGUED)),
                )
            },
        );

    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(scroll_body)
        .child(footer);

    modal_shell_with_close_label(
        "session_detail_sheet",
        sess_title,
        "Back",
        insets,
        body,
    )
}

fn compact_chip(
    key: impl Into<String>,
    label: impl Into<String>,
    active: bool,
    height: f32,
    font_size: f32,
) -> El {
    let label_s = label.into();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
    let text_col = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    el().key(key.into())
        .role("button")
        .label(label_s.clone())
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h(height)
        .px(4.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(
            text(label_s)
                .font(sans(font_size, 700.0))
                .color(Color::srgb(text_col))
                .wrap(),
        )
}

fn muscle_short_label(m: MuscleGroup) -> &'static str {
    match m {
        MuscleGroup::HipFlexors => "Hip Flex.",
        other => muscle_label(other),
    }
}

fn pattern_short_label(p: MovementPattern) -> &'static str {
    match p {
        MovementPattern::HorizontalPush => "Horiz. Push",
        MovementPattern::VerticalPush => "Vert. Push",
        MovementPattern::HorizontalPull => "Horiz. Pull",
        MovementPattern::VerticalPull => "Vert. Pull",
        MovementPattern::ElbowFlexion => "Bicep / Curl",
        MovementPattern::ElbowExtension => "Tricep Ext.",
        other => pattern_label(other),
    }
}

fn exercise_catalog_sheet(s: &State, scale: f32, insets: SafeInsets) -> El {
    let matched_ids = s.filtered_catalog_ids();
    let matched_total = matched_ids.len();
    let total_catalog = s.catalog.len();
    let custom_count = s.catalog.custom_count();
    let adv_count = s.active_catalog_advanced_filter_count();
    let query_trimmed = s.catalog_search.text.trim().to_string();
    let loc_name = s
        .active_location()
        .map(|l| l.name.as_str())
        .unwrap_or("current gym");

    // Search input row with inline clear button
    let mut search_bar = row()
        .w_full()
        .h(48.0)
        .pl(12.0)
        .pr(if s.catalog_search.text.is_empty() {
            12.0
        } else {
            4.0
        })
        .gap(6.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .items_center()
        .child(
            text_input(&s.catalog_search, sans(14.0, 500.0))
                .key("catalog_search_input")
                .label("Search exercises")
                .grow(1.0)
                .min_w(0.0)
                .single_line()
                .placeholder(
                    format!("Search {total_catalog}+ exercises…"),
                    Color::srgb(TEXT_SECONDARY),
                )
                .color(Color::srgb(TEXT_PRIMARY))
                .on_edit(|st: &mut State| &mut st.catalog_search),
        );
    if !s.catalog_search.text.is_empty() {
        search_bar = search_bar.child(
            el().key("catalog_search_clear")
                .role("button")
                .label("Clear search")
                .focusable(true)
                .w(40.0)
                .h(40.0)
                .radius(6.0)
                .fill(Color::srgb(BG_KEYCAP))
                .border_sides([1.0, 1.0, 2.0, 1.0], Color::srgb(KEYCAP_LIP))
                .center()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.catalog_search = rune::TextEdit::default();
                    tx.haptic(rune::Haptic::Selection);
                })
                .child(
                    text("×")
                        .font(mono(16.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        );
    }

    // Filter row 1: Available Here + expandable Filters drawer toggle
    let avail_label = if s.catalog_available_only {
        "Available Here: ON"
    } else {
        "Available Here: OFF"
    };
    let filters_label = match (s.catalog_filters_expanded, adv_count) {
        (true, 0) => "Filters ▴".to_string(),
        (true, n) => format!("Filters ({n}) ▴"),
        (false, 0) => "Filters ▾".to_string(),
        (false, n) => format!("Filters ({n}) ▾"),
    };
    let filter_row_1 = row()
        .w_full()
        .gap(6.0)
        .child(
            compact_chip(
                "catalog_avail_toggle",
                avail_label,
                s.catalog_available_only,
                44.0,
                12.0,
            )
            .grow(1.3)
            .on_press(|st: &mut State, tx: &mut Tx| {
                st.catalog_available_only = !st.catalog_available_only;
                tx.haptic(rune::Haptic::Selection);
            }),
        )
        .child(
            compact_chip(
                "catalog_filters_toggle",
                filters_label,
                s.catalog_filters_expanded || adv_count > 0,
                44.0,
                12.0,
            )
            .grow(1.0)
            .on_press(|st: &mut State, tx: &mut Tx| {
                st.catalog_filters_expanded = !st.catalog_filters_expanded;
                tx.haptic(rune::Haptic::Selection);
            }),
        );

    // Filter row 2: 5 category chips guaranteed to fit at 360dp
    let cats: [(&str, &str, Option<ExerciseCategory>); 5] = [
        ("catalog_cat_all", "All", None),
        ("catalog_cat_strength", "Strength", Some(ExerciseCategory::Strength)),
        ("catalog_cat_plyo", "Plyo", Some(ExerciseCategory::Plyometrics)),
        ("catalog_cat_cardio", "Cardio", Some(ExerciseCategory::Cardio)),
        ("catalog_cat_stretch", "Stretch", Some(ExerciseCategory::Stretching)),
    ];
    let mut filter_row_2 = row().w_full().gap(4.0);
    for (key, label, cat_opt) in cats {
        let active = s.catalog_category == cat_opt;
        filter_row_2 = filter_row_2.child(
            compact_chip(key, label, active, 42.0, 11.5).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.catalog_category = cat_opt;
                    tx.haptic(rune::Haptic::Selection);
                },
            ),
        );
    }

    let mut top_controls = col()
        .w_full()
        .gap(6.0)
        .child(search_bar)
        .child(filter_row_1)
        .child(filter_row_2);

    // Expandable Muscle Group & Movement Pattern drawer
    let mut scroll_body = col()
        .key("catalog_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    if s.catalog_filters_expanded {
        let mut drawer = col()
            .key("catalog_filter_drawer")
            .w_full()
            .px(10.0)
            .py(10.0)
            .gap(8.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
            .child(
                text("MUSCLE GROUP")
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
            );

        for chunk in MuscleGroup::ALL.chunks(3) {
            let mut r = row().w_full().gap(4.0);
            for &m in chunk {
                let active = s.catalog_muscle_filter == Some(m);
                let key = format!("catalog_muscle_{m:?}").to_lowercase();
                r = r.child(
                    compact_chip(key, muscle_short_label(m), active, 40.0, 11.5).on_press(
                        move |st: &mut State, tx: &mut Tx| {
                            st.catalog_muscle_filter = if st.catalog_muscle_filter == Some(m) {
                                None
                            } else {
                                Some(m)
                            };
                            tx.haptic(rune::Haptic::Selection);
                        },
                    ),
                );
            }
            drawer = drawer.child(r);
        }

        drawer = drawer.child(
            text("MOVEMENT PATTERN")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );
        const ALL_PATTERNS: [MovementPattern; 17] = [
            MovementPattern::HorizontalPush,
            MovementPattern::VerticalPush,
            MovementPattern::HorizontalPull,
            MovementPattern::VerticalPull,
            MovementPattern::Squat,
            MovementPattern::Hinge,
            MovementPattern::HipThrust,
            MovementPattern::LateralRaise,
            MovementPattern::RearDelt,
            MovementPattern::ElbowFlexion,
            MovementPattern::ElbowExtension,
            MovementPattern::CalfRaise,
            MovementPattern::Core,
            MovementPattern::Carry,
            MovementPattern::Conditioning,
            MovementPattern::Plyometric,
            MovementPattern::Mobility,
        ];
        for chunk in ALL_PATTERNS.chunks(2) {
            let mut r = row().w_full().gap(4.0);
            for &p in chunk {
                let active = s.catalog_pattern_filter == Some(p);
                let key = format!("catalog_pattern_{p:?}").to_lowercase();
                r = r.child(
                    compact_chip(key, pattern_short_label(p), active, 40.0, 11.5).on_press(
                        move |st: &mut State, tx: &mut Tx| {
                            st.catalog_pattern_filter = if st.catalog_pattern_filter == Some(p) {
                                None
                            } else {
                                Some(p)
                            };
                            tx.haptic(rune::Haptic::Selection);
                        },
                    ),
                );
            }
            if chunk.len() == 1 {
                r = r.child(el().grow(1.0).min_w(0.0));
            }
            drawer = drawer.child(r);
        }

        drawer = drawer.child(
            keycap("catalog_clear_filters_btn", "Clear Filters", false, 44.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.clear_catalog_filters(tx);
                }),
        );
        scroll_body = scroll_body.child(drawer);
    }

    // Count strip
    let count_line = format!(
        "{matched_total} exercises · {custom_count} custom{}",
        if s.catalog_available_only {
            " · Current gym only"
        } else {
            ""
        }
    );
    top_controls = top_controls.child(
        text(count_line)
            .font(mono(11.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY))
            .wrap(),
    );

    // Results or empty state
    if matched_ids.is_empty() {
        let msg = if !query_trimmed.is_empty() && s.catalog_available_only {
            format!("No exercises match \"{query_trimmed}\" at {loc_name}.")
        } else if !query_trimmed.is_empty() {
            format!("No exercises match \"{query_trimmed}\".")
        } else if s.catalog_available_only {
            format!("No exercises match these filters at {loc_name}.")
        } else {
            "No exercises match these filters.".to_string()
        };
        let prefill = if query_trimmed.is_empty() {
            None
        } else {
            Some(query_trimmed)
        };
        let mut empty_card = col()
            .key("catalog_empty_state")
            .w_full()
            .px(12.0)
            .py(14.0)
            .gap(10.0)
            .radius(6.0)
            .fill(Color::srgb(BG_RECESS))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
            .child(
                text(msg)
                    .font(sans(14.0, 600.0))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .wrap(),
            );
        if s.catalog_available_only {
            empty_card = empty_card.child(
                keycap("catalog_show_all_eq_btn", "Show All Equipment", false, 48.0)
                    .w_full()
                    .on_press(|st: &mut State, tx: &mut Tx| {
                        st.catalog_available_only = false;
                        tx.haptic(rune::Haptic::Selection);
                    }),
            );
        }
        empty_card = empty_card.child(
            keycap(
                "catalog_empty_create_custom_btn",
                "+ Create Custom Exercise",
                false,
                48.0,
            )
            .w_full()
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.open_new_custom_exercise(
                    prefill.clone(),
                    crate::app::CustomEditorReturn::Catalog,
                    tx,
                );
            }),
        );
        scroll_body = scroll_body.child(empty_card);
    } else {
        for ex_id in matched_ids.iter().take(60) {
            let Some(spec) = s.catalog.get(ex_id) else {
                continue;
            };
            let is_custom = s.catalog.is_custom(ex_id);
            let thumb = s.assets.exercise_start_image(Some(spec), ex_id, 44.0, scale);
            let thumb_code = exercise_fallback_code(&spec.name);
            let primary_muscle = spec
                .muscles
                .first()
                .map(|m| muscle_label(m.muscle))
                .unwrap_or(catalog_category_label(spec.category));
            let eq_str = equipment_label(&spec.primary_equipment);
            let ex_id_tap = ex_id.clone();

            let mut title_row = row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(
                    text(spec.name.clone())
                        .font(sans(15.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                );
            if is_custom {
                title_row = title_row.child(
                    el().px(6.0)
                        .py(2.0)
                        .radius(4.0)
                        .fill(Color::srgb(BG_KEYCAP_PRESSED))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
                        .child(
                            text("CUSTOM")
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(SAFETY_ORANGE)),
                        ),
                );
            }

            scroll_body = scroll_body.child(
                row()
                    .key(format!("catalog_ex_{ex_id}"))
                    .role("button")
                    .label(format!("Exercise info for {}", spec.name))
                    .focusable(true)
                    .w_full()
                    .min_h(64.0)
                    .px(10.0)
                    .py(8.0)
                    .gap(10.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .items_center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.open_exercise_info(ex_id_tap.clone(), None, None, InfoReturn::Catalog, tx);
                    })
                    .child(thumbnail_faceplate(
                        format!("cat_thumb_{ex_id}"),
                        thumb.as_ref(),
                        thumb_code,
                        format!("{} illustration", spec.name),
                        44.0,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(title_row)
                            .child(
                                text(format!("{primary_muscle} · {eq_str}"))
                                    .font(mono(11.5, 500.0))
                                    .color(Color::srgb(TEXT_SECONDARY))
                                    .wrap(),
                            ),
                    )
                    .child(
                        text("›")
                            .font(mono(16.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    ),
            );
        }

        if matched_total > 60 {
            scroll_body = scroll_body.child(
                text(format!(
                    "Showing first 60 of {matched_total} — refine search to see more…"
                ))
                .font(mono(11.5, 500.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
            );
        }
    }

    let content = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(top_controls)
        .child(scroll_body);

    modal_shell_with_header_actions(
        "exercise_catalog_sheet",
        "Exercise Library",
        "Close",
        Some(
            header_keycap("catalog_new_custom_btn", "+ Custom").on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.open_new_custom_exercise(None, crate::app::CustomEditorReturn::Catalog, tx);
                },
            ),
        ),
        insets,
        content,
    )
}

fn custom_exercise_editor_sheet(
    s: &State,
    editing_id: Option<&str>,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let is_editing = editing_id.is_some();
    let title = if is_editing {
        "Edit Custom Exercise"
    } else {
        "New Custom Exercise"
    };

    let mut form = col()
        .key("custom_ex_form_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .scroll(ScrollSpec::default());

    // 1. Exercise Name
    form = form
        .child(
            text("EXERCISE NAME")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            el().w_full()
                .h(48.0)
                .px(12.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .items_center()
                .child(
                    text_input(&s.custom_ex_name, sans(15.0, 600.0))
                        .key("custom_ex_name_input")
                        .label("Custom exercise name")
                        .w_full()
                        .single_line()
                        .placeholder("e.g. Pendulum Squat, Seal Row", Color::srgb(TEXT_SECONDARY))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .on_edit(|st: &mut State| &mut st.custom_ex_name),
                ),
        );

    // 2. Category (4 keycaps)
    let cats = [
        ("custom_ex_cat_strength", ExerciseCategory::Strength),
        ("custom_ex_cat_plyo", ExerciseCategory::Plyometrics),
        ("custom_ex_cat_cardio", ExerciseCategory::Cardio),
        ("custom_ex_cat_stretch", ExerciseCategory::Stretching),
    ];
    let mut cat_row = row().w_full().gap(6.0);
    for (key, cat) in cats {
        let active = s.custom_ex_category == cat;
        cat_row = cat_row.child(
            compact_chip(key, catalog_category_label(cat), active, 48.0, 12.5).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.custom_ex_category = cat;
                    tx.haptic(rune::Haptic::Selection);
                },
            ),
        );
    }
    form = form
        .child(
            text("CATEGORY")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(cat_row);

    // 3. Movement Pattern (core 12 in 2-col grid + expandable remaining 5)
    const CORE_PATTERNS: [MovementPattern; 12] = [
        MovementPattern::HorizontalPush,
        MovementPattern::VerticalPush,
        MovementPattern::HorizontalPull,
        MovementPattern::VerticalPull,
        MovementPattern::Squat,
        MovementPattern::Hinge,
        MovementPattern::HipThrust,
        MovementPattern::LateralRaise,
        MovementPattern::ElbowFlexion,
        MovementPattern::ElbowExtension,
        MovementPattern::Core,
        MovementPattern::Conditioning,
    ];
    const EXTRA_PATTERNS: [MovementPattern; 5] = [
        MovementPattern::RearDelt,
        MovementPattern::CalfRaise,
        MovementPattern::Carry,
        MovementPattern::Plyometric,
        MovementPattern::Mobility,
    ];
    let mut pat_col = col().w_full().gap(6.0);
    for chunk in CORE_PATTERNS.chunks(2) {
        let mut r = row().w_full().gap(6.0);
        for &p in chunk {
            let active = s.custom_ex_pattern == p;
            let key = format!("custom_ex_pat_{p:?}").to_lowercase();
            r = r.child(
                compact_chip(key, pattern_short_label(p), active, 48.0, 12.5).on_press(
                    move |st: &mut State, tx: &mut Tx| {
                        st.custom_ex_pattern = p;
                        tx.haptic(rune::Haptic::Selection);
                    },
                ),
            );
        }
        pat_col = pat_col.child(r);
    }
    pat_col = pat_col.child(
        compact_chip(
            "custom_ex_more_patterns_toggle",
            if s.custom_ex_more_patterns_expanded {
                "Fewer patterns ▴"
            } else {
                "More patterns (5) ▾"
            },
            s.custom_ex_more_patterns_expanded,
            44.0,
            12.0,
        )
        .on_press(|st: &mut State, tx: &mut Tx| {
            st.custom_ex_more_patterns_expanded = !st.custom_ex_more_patterns_expanded;
            tx.haptic(rune::Haptic::Selection);
        }),
    );
    if s.custom_ex_more_patterns_expanded {
        for chunk in EXTRA_PATTERNS.chunks(2) {
            let mut r = row().w_full().gap(6.0);
            for &p in chunk {
                let active = s.custom_ex_pattern == p;
                let key = format!("custom_ex_pat_{p:?}").to_lowercase();
                r = r.child(
                    compact_chip(key, pattern_short_label(p), active, 48.0, 12.5).on_press(
                        move |st: &mut State, tx: &mut Tx| {
                            st.custom_ex_pattern = p;
                            tx.haptic(rune::Haptic::Selection);
                        },
                    ),
                );
            }
            if chunk.len() == 1 {
                r = r.child(el().grow(1.0).min_w(0.0));
            }
            pat_col = pat_col.child(r);
        }
    }
    form = form
        .child(
            text("MOVEMENT PATTERN")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(pat_col);

    // 4. Primary Muscle (required 1-select) & Secondary Muscles (collapsible multi-select)
    let mut primary_grid = col().w_full().gap(6.0);
    for chunk in MuscleGroup::ALL.chunks(3) {
        let mut r = row().w_full().gap(6.0);
        for &m in chunk {
            let active = s.custom_ex_primary_muscle == Some(m);
            let key = format!("custom_ex_primary_{m:?}").to_lowercase();
            r = r.child(
                compact_chip(key, muscle_short_label(m), active, 48.0, 11.5).on_press(
                    move |st: &mut State, tx: &mut Tx| {
                        st.custom_ex_primary_muscle = Some(m);
                        st.custom_ex_secondary_muscles.remove(&m);
                        st.custom_ex_error = None;
                        tx.haptic(rune::Haptic::Selection);
                    },
                ),
            );
        }
        primary_grid = primary_grid.child(r);
    }
    form = form
        .child(
            text("PRIMARY MUSCLE (REQUIRED)")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(primary_grid);

    let sec_count = s.custom_ex_secondary_muscles.len();
    let sec_label = match (s.custom_ex_secondary_expanded, sec_count) {
        (true, 0) => "SECONDARY MUSCLES (OPTIONAL) ▴".to_string(),
        (true, n) => format!("SECONDARY MUSCLES ({n}) ▴"),
        (false, 0) => "SECONDARY MUSCLES (OPTIONAL) ▾".to_string(),
        (false, n) => format!("SECONDARY MUSCLES ({n}) ▾"),
    };
    form = form.child(
        compact_chip(
            "custom_ex_secondary_toggle",
            sec_label,
            s.custom_ex_secondary_expanded || sec_count > 0,
            44.0,
            11.5,
        )
        .on_press(|st: &mut State, tx: &mut Tx| {
            st.custom_ex_secondary_expanded = !st.custom_ex_secondary_expanded;
            tx.haptic(rune::Haptic::Selection);
        }),
    );
    if s.custom_ex_secondary_expanded {
        let mut sec_grid = col().w_full().gap(6.0);
        for chunk in MuscleGroup::ALL.chunks(3) {
            let mut r = row().w_full().gap(6.0);
            for &m in chunk {
                let is_primary = s.custom_ex_primary_muscle == Some(m);
                let active = !is_primary && s.custom_ex_secondary_muscles.contains(&m);
                let key = format!("custom_ex_sec_{m:?}").to_lowercase();
                r = r.child(
                    compact_chip(key, muscle_short_label(m), active, 44.0, 11.5).on_press(
                        move |st: &mut State, tx: &mut Tx| {
                            if st.custom_ex_primary_muscle == Some(m) {
                                return;
                            }
                            if !st.custom_ex_secondary_muscles.insert(m) {
                                st.custom_ex_secondary_muscles.remove(&m);
                            }
                            tx.haptic(rune::Haptic::Selection);
                        },
                    ),
                );
            }
            sec_grid = sec_grid.child(r);
        }
        form = form.child(sec_grid);
    }

    // 5. Equipment & Load Display Model
    let mut eq_items: Vec<(&'static str, &'static str)> = Vec::with_capacity(EQUIPMENT_CATALOG.len() + 1);
    eq_items.push(("none", "Bodyweight / None"));
    for tpl in EQUIPMENT_CATALOG {
        eq_items.push((tpl.id, tpl.name));
    }
    let mut eq_grid = col().w_full().gap(6.0);
    for chunk in eq_items.chunks(2) {
        let mut r = row().w_full().gap(6.0);
        for &(eq_id, eq_name) in chunk {
            let active = s.custom_ex_equipment == eq_id;
            let eq_id_owned = eq_id.to_string();
            r = r.child(
                compact_chip(format!("custom_ex_eq_{eq_id}"), eq_name, active, 48.0, 12.0)
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.custom_ex_equipment = eq_id_owned.clone();
                        st.custom_ex_load_display = default_load_display_for_equipment(eq_id);
                        tx.haptic(rune::Haptic::Selection);
                    }),
            );
        }
        if chunk.len() == 1 {
            r = r.child(el().grow(1.0).min_w(0.0));
        }
        eq_grid = eq_grid.child(r);
    }
    form = form
        .child(
            text("EQUIPMENT")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(eq_grid);

    let load_modes_row1 = [
        ("custom_ex_load_per_hand", LoadDisplayMode::PerHandPair),
        ("custom_ex_load_total", LoadDisplayMode::TotalLoad),
        ("custom_ex_load_stack", LoadDisplayMode::StackSetting),
    ];
    let load_modes_row2 = [
        ("custom_ex_load_band", LoadDisplayMode::BandResistance),
        ("custom_ex_load_bw", LoadDisplayMode::BodyweightPlus),
    ];
    let mut lr1 = row().w_full().gap(6.0);
    for (key, mode) in load_modes_row1 {
        let active = s.custom_ex_load_display == mode;
        lr1 = lr1.child(
            compact_chip(key, load_display_label(mode), active, 48.0, 12.0).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.custom_ex_load_display = mode;
                    tx.haptic(rune::Haptic::Selection);
                },
            ),
        );
    }
    let mut lr2 = row().w_full().gap(6.0);
    for (key, mode) in load_modes_row2 {
        let active = s.custom_ex_load_display == mode;
        lr2 = lr2.child(
            compact_chip(key, load_display_label(mode), active, 48.0, 12.0).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.custom_ex_load_display = mode;
                    tx.haptic(rune::Haptic::Selection);
                },
            ),
        );
    }
    form = form
        .child(
            text("LOAD DISPLAY MODEL")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(lr1)
        .child(lr2);

    // 6. Form Notes (Optional)
    form = form
        .child(
            text("FORM NOTES (OPTIONAL)")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(
            el().w_full()
                .min_h(88.0)
                .px(12.0)
                .py(10.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text_input(&s.custom_ex_notes, sans(13.5, 400.0))
                        .key("custom_ex_notes_input")
                        .label("Form notes")
                        .w_full()
                        .placeholder(
                            "Tempo, seat height, setup cues (one per line)…",
                            Color::srgb(TEXT_SECONDARY),
                        )
                        .color(Color::srgb(TEXT_PRIMARY))
                        .on_edit(|st: &mut State| &mut st.custom_ex_notes),
                ),
        );

    let mut footer = col().w_full().gap(8.0).pt(8.0).border_sides(
        [1.0, 0.0, 0.0, 0.0],
        Color::srgb(BORDER_HAIRLINE),
    );
    if let Some(err) = &s.custom_ex_error {
        footer = footer.child(
            col()
                .key("custom_ex_error")
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 3.0], Color::srgb(STATE_FATIGUED))
                .child(
                    text(err.clone())
                        .font(sans(12.5, 600.0))
                        .color(Color::srgb(STATE_FATIGUED))
                        .wrap(),
                ),
        );
    }
    footer = footer.child(
        primary_cta("custom_ex_save_btn", "SAVE CUSTOM EXERCISE", false).on_press(
            move |st: &mut State, tx: &mut Tx| {
                st.save_custom_exercise(now_ms, tx);
            },
        ),
    );
    if let Some(del_id) = editing_id {
        let del_id_owned = del_id.to_string();
        footer = footer.child(
            el().key("custom_ex_delete_btn")
                .role("button")
                .label("Delete custom exercise")
                .focusable(true)
                .w_full()
                .h(48.0)
                .radius(6.0)
                .fill(Color::srgb(BG_KEYCAP))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::ConfirmDeleteCustomExercise {
                        exercise_id: del_id_owned.clone(),
                    };
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                })
                .child(
                    text("DELETE CUSTOM EXERCISE")
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(STATE_FATIGUED)),
                ),
        );
    }

    let content = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(form)
        .child(footer);

    modal_shell("custom_exercise_editor_sheet", title, insets, content)
}

fn confirm_delete_custom_exercise_sheet(
    s: &State,
    exercise_id: &str,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let name = s
        .catalog
        .get(exercise_id)
        .map(|e| e.name.as_str())
        .unwrap_or(exercise_id);
    let del_id = exercise_id.to_string();
    let cancel_id = exercise_id.to_string();

    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            text(format!(
                "Remove \"{name}\" from your Exercise Library? Future plans and swaps will no longer use it. Any previously logged sets remain in History."
            ))
            .font(sans(14.0, 400.0))
            .color(Color::srgb(TEXT_PRIMARY))
            .wrap(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    keycap("confirm_delete_custom_cancel", "Cancel", false, 48.0)
                        .grow(1.0)
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.overlay = Overlay::CustomExerciseEditor {
                                editing_id: Some(cancel_id.clone()),
                                return_to: crate::app::CustomEditorReturn::Catalog,
                            };
                            tx.haptic(rune::Haptic::Selection);
                        }),
                )
                .child(
                    el().key("confirm_delete_custom_yes")
                        .role("button")
                        .label(format!("Delete {name}"))
                        .focusable(true)
                        .grow(1.0)
                        .h(48.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_KEYCAP))
                        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
                        .center()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.confirm_delete_custom_exercise(&del_id, now_ms, tx);
                        })
                        .child(
                            text("DELETE")
                                .font(mono(14.0, 700.0))
                                .color(Color::srgb(STATE_FATIGUED)),
                        ),
                ),
        );

    bottom_sheet(
        "confirm_delete_custom_sheet",
        "Delete custom exercise?",
        insets,
        body,
    )
}

fn confirm_delete_session_sheet(
    s: &State,
    session_id: &str,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let detail = s.store.get_session_detail(session_id).ok().flatten();
    let (split_name, set_count) = match detail {
        Some((sess, _, sets)) => {
            let n = sets
                .iter()
                .filter(|ws| ws.set_kind.counts_as_set())
                .count();
            (split_label(sess.chosen_split).to_string(), n)
        }
        None => ("Session".to_string(), 0),
    };

    let sid_confirm = session_id.to_string();

    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            text("Delete this session? Logged sets will be removed and Today's recovery will recalculate.")
                .font(sans(14.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .px(12.0)
                .py(10.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .justify_between()
                .items_center()
                .child(
                    text(split_name)
                        .font(sans(14.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(format!(
                        "{set_count} {}",
                        if set_count == 1 { "set" } else { "sets" }
                    ))
                    .font(mono(13.0, 600.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
                ),
        )
        .child(
            keycap("cancel_delete_session_btn", "KEEP SESSION", false, 52.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.dismiss_current_overlay(tx);
                }),
        )
        .child(
            el().key("confirm_delete_session_btn")
                .role("button")
                .label("Confirm delete session")
                .focusable(true)
                .w_full()
                .h(52.0)
                .px(12.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.confirm_delete_session(&sid_confirm, now_ms, tx);
                })
                .child(
                    text("DELETE SESSION")
                        .font(mono(14.0, 700.0))
                        .color(Color::srgb(STATE_FATIGUED)),
                ),
        );

    bottom_sheet("confirm_delete_session_sheet", "Delete session?", insets, body)
}

fn vision_scan_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let loc_name = s
        .active_location()
        .map(|l| l.name.as_str())
        .unwrap_or("This Gym");

    let body_key = match &s.vision_state {
        VisionScanState::Idle | VisionScanState::Error(_) => "vision_body_idle",
        VisionScanState::Scanning { .. } => "vision_body_scanning",
        VisionScanState::Review { .. } => "vision_body_review",
    };

    let mut body = col()
        .key(body_key)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default());

    match &s.vision_state {
        VisionScanState::Idle | VisionScanState::Error(_) => {
            if let VisionScanState::Error(err) = &s.vision_state {
                body = body.child(
                    col()
                        .w_full()
                        .px(12.0)
                        .py(10.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 3.0], Color::srgb(STATE_FATIGUED))
                        .child(
                            text(err.clone())
                                .font(sans(13.0, 500.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .wrap(),
                        ),
                );
            }

            body = body
                .child(
                    col()
                        .w_full()
                        .px(12.0)
                        .py(12.0)
                        .gap(6.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .child(
                            text("PRIVACY & MODEL DISCLOSURE")
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(SAFETY_ORANGE)),
                        )
                        .child(
                            text("Selected gym photos are sent to Google Gemini (gemini-decision-2) via your Cloudflare Worker to detect 34 canonical equipment types + dumbbell max weight in one zero-output-token pass.")
                                .font(sans(13.0, 400.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .wrap(),
                        )
                        .child(
                            keycap(
                                "vision_eval_toggle",
                                if s.vision_store_for_eval {
                                    "Store scan metadata for eval: ON"
                                } else {
                                    "Keep photos off server (eval storage: OFF)"
                                },
                                s.vision_store_for_eval,
                                42.0,
                            )
                            .w_full()
                            .on_press(|st: &mut State, tx: &mut Tx| {
                                st.vision_store_for_eval = !st.vision_store_for_eval;
                                tx.haptic(rune::Haptic::Selection);
                            }),
                        ),
                )
                .child(
                    primary_cta("vision_pick_photos_btn", "PICK GYM PHOTOS (UP TO 6)", false)
                        .on_press(|st: &mut State, tx: &mut Tx| st.launch_photo_scanner(tx)),
                )
                .child(
                    keycap("vision_demo_scan_btn", "Try Offline Demo Scan (Preview Review UI)", false, 46.0)
                        .w_full()
                        .on_press(|st: &mut State, tx: &mut Tx| st.run_offline_demo_scan(tx)),
                );

            if let Some(ev) = &s.last_vision_eval {
                body = body.child(
                    col()
                        .w_full()
                        .px(12.0)
                        .py(10.0)
                        .gap(4.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .child(
                            text("LAST SCAN EVAL METRICS")
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(STATE_READY)),
                        )
                        .child(
                            text(format!(
                                "{} · {} ms · Precision {:.0}% · Recall {:.0}%",
                                ev.model,
                                ev.latency_ms,
                                ev.precision * 100.0,
                                ev.recall * 100.0
                            ))
                            .font(mono(12.0, 600.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .wrap(),
                        ),
                );
            }
        }
        VisionScanState::Scanning { frame_count } => {
            body = body.child(
                col()
                    .w_full()
                    .px(14.0)
                    .py(24.0)
                    .gap(8.0)
                    .radius(8.0)
                    .fill(Color::srgb(BG_RECESS))
                    .child(
                        text("SCANNING WITH GEMINI DECISION 2…")
                            .font(mono(14.0, 700.0))
                            .color(Color::srgb(SAFETY_ORANGE))
                            .wrap(),
                    )
                    .child(
                        text(format!(
                            "Evaluating 34 equipment checks + dumbbell cap across {frame_count} frame(s)."
                        ))
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                    ),
            );
        }
        VisionScanState::Review {
            response,
            selected_ids,
            apply_db_cap,
            db_cap_lb,
        } => {
            let env_str = response
                .environment_class
                .as_ref()
                .map(|e| format!(" · {}", e.choice.replace('_', " ")))
                .unwrap_or_default();
            body = body.child(
                text(format!(
                    "{} · {} ms · {} frame(s){env_str}",
                    response.model, response.latency_ms, response.frame_count
                ))
                .font(mono(12.0, 600.0))
                .color(Color::srgb(STATE_READY))
                .wrap(),
            );

            // Dumbbell cap guess from photo (when predicted)
            if let Some(cap) = &response.dumbbell_cap {
                if cap.estimated_max_per_hand_lb.is_some() {
                    body = body.child(
                        col()
                            .w_full()
                            .px(12.0)
                            .py(10.0)
                            .gap(8.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .border_sides([1.0, 1.0, 1.0, 3.0], Color::srgb(SOLAR_YELLOW))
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
                                                text("DUMBBELL CAP · GUESS FROM PHOTO")
                                                    .font(mono(11.0, 700.0))
                                                    .color(Color::srgb(SOLAR_YELLOW))
                                                    .wrap(),
                                            )
                                            .child(
                                                text(format!(
                                                    "Confidence {:.0}% · {} each",
                                                    cap.confidence * 100.0,
                                                    s.units.format_weight_with_unit(*db_cap_lb)
                                                ))
                                                .font(mono(13.0, 700.0))
                                                .color(Color::srgb(TEXT_PRIMARY))
                                                .wrap(),
                                            ),
                                    )
                                    .child(
                                        keycap(
                                            "vision_cap_toggle",
                                            if *apply_db_cap { "Apply" } else { "Skip" },
                                            *apply_db_cap,
                                            36.0,
                                        )
                                        .on_press(|st: &mut State, tx: &mut Tx| {
                                            st.toggle_vision_apply_cap(tx);
                                        }),
                                    ),
                            )
                            .child({
                                let db_delta = default_coarse_delta_display(s.units.weight);
                                let unit_s = s.units.weight_short();
                                row()
                                    .w_full()
                                    .gap(6.0)
                                    .child(
                                        keycap(
                                            "vision_cap_dec",
                                            format!("−{} {unit_s}", format_lb(db_delta)),
                                            false,
                                            38.0,
                                        )
                                        .grow(1.0)
                                        .on_press(move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_vision_db_cap(-db_delta, tx);
                                        }),
                                    )
                                    .child(
                                        keycap(
                                            "vision_cap_inc",
                                            format!("+{} {unit_s}", format_lb(db_delta)),
                                            false,
                                            38.0,
                                        )
                                        .grow(1.0)
                                        .on_press(move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_vision_db_cap(db_delta, tx);
                                        }),
                                    )
                            }),
                    );
                }
            }

            // Tier 1: Auto-Added (p >= 0.85)
            body = body.child(
                text(format!("AUTO-ADDED (p ≥ 85%) · {}", response.auto_added.len()))
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(STATE_READY)),
            );
            for det in &response.auto_added {
                let id = det.equipment_id.clone();
                let checked = selected_ids.contains(&det.equipment_id);
                body = body.child(
                    keycap(
                        format!("vision_item_{}", det.equipment_id),
                        format!(
                            "{} {}  ({:.0}%)",
                            if checked { "✓" } else { "○" },
                            det.label,
                            det.probability * 100.0
                        ),
                        checked,
                        44.0,
                    )
                    .w_full()
                    .on_press(move |st: &mut State, tx: &mut Tx| st.toggle_vision_item(&id, tx)),
                );
            }

            // Tier 2: Verify ("Are these here?" 0.35 <= p < 0.85)
            if !response.verify.is_empty() {
                body = body.child(
                    text(format!("ARE THESE HERE? (35–85%) · {}", response.verify.len()))
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(SOLAR_YELLOW)),
                );
                for det in &response.verify {
                    let id = det.equipment_id.clone();
                    let checked = selected_ids.contains(&det.equipment_id);
                    body = body.child(
                        keycap(
                            format!("vision_item_{}", det.equipment_id),
                            format!(
                                "{} {}  ({:.0}%)",
                                if checked { "✓" } else { "+" },
                                det.label,
                                det.probability * 100.0
                            ),
                            checked,
                            44.0,
                        )
                        .w_full()
                        .on_press(move |st: &mut State, tx: &mut Tx| st.toggle_vision_item(&id, tx)),
                    );
                }
            }

            let count = selected_ids.len();
            body = body.child(
                primary_cta(
                    "vision_apply_btn",
                    format!("APPLY {count} ITEMS TO {}", loc_name.to_uppercase()),
                    count == 0,
                )
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.apply_vision_scan_to_location(now_ms, tx);
                }),
            );
        }
    }

    modal_shell("vision_scan_sheet", format!("Scan {loc_name}"), insets, body)
}

fn import_openset_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(
            text("Paste any OpenSet v1 JSON workout (strength, supersets, or FOR_TIME / EMOM / INTERVAL conditioning blocks) to run it directly in Anyset.")
                .font(sans(13.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        )
        .child(
            keycap("openset_load_sample_btn", "Load Sample Conditioning + Strength OpenSet Plan", false, 44.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| st.load_sample_conditioning_openset(tx)),
        )
        .child(
            el().w_full()
                .min_h(180.0)
                .px(10.0)
                .py(10.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text_input(&s.openset_import_input, mono(12.0, 400.0))
                        .key("openset_json_input")
                        .w_full()
                        .min_h(160.0)
                        .return_inserts_newline(true)
                        .placeholder("{ \"openset_version\": \"1.0\", ... }", Color::srgb(TEXT_SECONDARY))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .on_edit(|st: &mut State| &mut st.openset_import_input),
                ),
        );

    if let Some(err) = &s.openset_import_error {
        body = body.child(
            text(err.clone())
                .font(mono(12.0, 600.0))
                .color(Color::srgb(STATE_FATIGUED))
                .wrap(),
        );
    }

    body = body
        .child(
            keycap(
                "openset_import_save_custom_btn",
                "SAVE TO CUSTOM WORKOUTS",
                false,
                52.0,
            )
            .w_full()
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.import_openset_to_custom_workout(now_ms, tx);
            }),
        )
        .child(
            primary_cta("openset_import_start_btn", "IMPORT & START WORKOUT", false).on_press(
                move |st: &mut State, tx: &mut Tx| st.import_and_start_openset(now_ms, tx),
            ),
        );

    modal_shell("import_openset_sheet", "Import OpenSet v1", insets, body)
}

fn import_history_sheet(
    s: &State,
    step: HistoryImportStep,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let step_idx = match step {
        HistoryImportStep::Source => 0usize,
        HistoryImportStep::Mapping => 1,
        HistoryImportStep::Preview => 2,
    };
    let step_label = match step {
        HistoryImportStep::Source => "STEP 1 OF 3 · SOURCE",
        HistoryImportStep::Mapping => "STEP 2 OF 3 · MAP EXERCISES",
        HistoryImportStep::Preview => "STEP 3 OF 3 · PREVIEW & IMPORT",
    };

    let mut rail = row().key("hist_step_rail").w_full().gap(6.0);
    for i in 0..3usize {
        let fill = if i < step_idx {
            STATE_READY
        } else if i == step_idx {
            SAFETY_ORANGE
        } else {
            BORDER_HAIRLINE
        };
        rail = rail.child(
            el().key(format!("hist_rail_{i}"))
                .grow(1.0)
                .h(4.0)
                .radius(2.0)
                .fill(Color::srgb(fill)),
        );
    }

    let step_header = col()
        .key("hist_step_header")
        .w_full()
        .gap(6.0)
        .child(
            text(step_label)
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(rail);

    let mut scroll_body = col()
        .key("hist_scroll_body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default());

    let footer: El;

    match step {
        HistoryImportStep::Source => {
            scroll_body = scroll_body
                .child(
                    text("Paste OpenSet v1 JSON history (a history bundle, workout list, or exported Anyset session).")
                        .key("hist_step1_intro")
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                )
                .child(
                    el().key("hist_json_well")
                        .w_full()
                        .min_h(260.0)
                        .px(10.0)
                        .py(10.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            text_input(&s.history_import_input, mono(11.0, 400.0))
                                .key("hist_json_input")
                                .label("OpenSet v1 history JSON")
                                .w_full()
                                .min_h(240.0)
                                .return_inserts_newline(true)
                                .placeholder(
                                    "{ \"openset_version\": \"1.0\", \"type\": \"history\", \"sessions\": [...] }",
                                    Color::srgb(TEXT_SECONDARY),
                                )
                                .color(Color::srgb(TEXT_PRIMARY))
                                .on_edit(|st: &mut State| &mut st.history_import_input),
                        ),
                )
                .child(
                    text("Accepts OpenSet v1 history bundles, workout arrays, or single exported workouts · supports load_lb / load_kg, rir / rpe, and conditioning/erg metrics.")
                        .key("hist_format_hint")
                        .font(mono(10.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                );

            if let Some(err) = &s.history_import_error {
                scroll_body = scroll_body.child(
                    col()
                        .key("hist_parse_error")
                        .w_full()
                        .px(10.0)
                        .py(8.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(STATE_FATIGUED))
                        .child(
                            text(err.clone())
                                .font(mono(11.0, 600.0))
                                .color(Color::srgb(STATE_FATIGUED))
                                .wrap(),
                        ),
                );
            }

            footer = primary_cta("hist_parse_btn", "PARSE & REVIEW MAPPINGS →", false).on_press(
                move |st: &mut State, tx: &mut Tx| st.parse_openset_history_and_advance(now_ms, tx),
            );
        }

        HistoryImportStep::Mapping => {
            if let Some(parsed) = &s.history_import_parsed {
                let (exact_n, needs_n, skipped_n) =
                    parsed.mapping_counts(&s.history_import_overrides);

                scroll_body = scroll_body.child(
                    col()
                        .key("hist_mapping_summary")
                        .w_full()
                        .px(12.0)
                        .py(10.0)
                        .gap(4.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            text(format!(
                                "{} · {} SESSIONS · {} SETS",
                                parsed.source_kind.to_uppercase(),
                                parsed.sessions.len(),
                                parsed.total_sets
                            ))
                            .font(mono(11.0, 700.0))
                            .color(Color::srgb(STATE_READY))
                            .wrap(),
                        )
                        .child(
                            text(format!(
                                "{exact_n} Exact · {needs_n} To Map · {skipped_n} Skipped"
                            ))
                            .font(mono(12.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .wrap(),
                        ),
                );

                // Section 1: Unmapped / ambiguous names first
                let mut unmapped_idx = 0usize;
                for m in &parsed.matches {
                    if let anyset_openset::ExerciseMatch::NeedsMapping {
                        raw_name,
                        set_count,
                        suggestions,
                    } = m
                    {
                        let i = unmapped_idx;
                        unmapped_idx += 1;
                        let current_ov = s.history_import_overrides.get(raw_name);
                        let is_skipped = matches!(current_ov, Some(None));
                        let mapped_id = match current_ov {
                            Some(Some(id)) => Some(id.as_str()),
                            _ => None,
                        };
                        let border_col = if mapped_id.is_some() {
                            STATE_READY
                        } else if is_skipped {
                            BORDER_HAIRLINE
                        } else {
                            SOLAR_YELLOW
                        };
                        let status_text = if let Some(id) = mapped_id {
                            let cname = s
                                .catalog
                                .get(id)
                                .map(|e| e.name.as_str())
                                .unwrap_or(id);
                            if s.catalog.is_custom(id) {
                                format!("CUSTOM → {cname}")
                            } else {
                                format!("MAPPED → {cname}")
                            }
                        } else if is_skipped {
                            "SKIPPED".to_string()
                        } else {
                            "PICK MATCH, CREATE CUSTOM, OR SKIP".to_string()
                        };
                        let status_col = if mapped_id.is_some() {
                            STATE_READY
                        } else if is_skipped {
                            TEXT_SECONDARY
                        } else {
                            SOLAR_YELLOW
                        };

                        let raw_for_skip = raw_name.clone();
                        let mut card = col()
                            .key(format!("hist_unmapped_card_{i}"))
                            .w_full()
                            .px(12.0)
                            .py(10.0)
                            .gap(8.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_SLAB))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(border_col))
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
                                                text(format!("\"{raw_name}\" · {set_count} sets"))
                                                    .font(sans(14.0, 700.0))
                                                    .color(Color::srgb(TEXT_PRIMARY))
                                                    .wrap(),
                                            )
                                            .child(
                                                text(status_text)
                                                    .font(mono(10.0, 700.0))
                                                    .color(Color::srgb(status_col))
                                                    .wrap(),
                                            ),
                                    )
                                    .child(
                                        keycap(
                                            format!("hist_map_skip_{i}"),
                                            if is_skipped { "Skipped" } else { "Skip" },
                                            is_skipped,
                                            44.0,
                                        )
                                        .px(12.0)
                                        .on_press(move |st: &mut State, tx: &mut Tx| {
                                            if matches!(
                                                st.history_import_overrides.get(&raw_for_skip),
                                                Some(None)
                                            ) {
                                                st.clear_history_mapping(&raw_for_skip, tx);
                                            } else {
                                                st.set_history_mapping(
                                                    raw_for_skip.clone(),
                                                    None,
                                                    tx,
                                                );
                                            }
                                        }),
                                    ),
                            );

                        for (j, (sug_id, sug_name, _score)) in suggestions.iter().enumerate() {
                            let is_picked = mapped_id == Some(sug_id.as_str());
                            let raw_for_pick = raw_name.clone();
                            let id_for_pick = sug_id.clone();
                            card = card.child(
                                keycap(
                                    format!("hist_map_pick_{i}_{j}"),
                                    if is_picked {
                                        format!("✓ {sug_name}")
                                    } else {
                                        sug_name.clone()
                                    },
                                    is_picked,
                                    44.0,
                                )
                                .w_full()
                                .px(10.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.set_history_mapping(
                                        raw_for_pick.clone(),
                                        Some(id_for_pick.clone()),
                                        tx,
                                    );
                                }),
                            );
                        }

                        let custom_mapped_name = mapped_id
                            .filter(|id| s.catalog.is_custom(id))
                            .and_then(|id| s.catalog.get(id))
                            .map(|e| e.name.clone());
                        let raw_for_custom = raw_name.clone();
                        card = card.child(
                            keycap(
                                format!("hist_map_custom_{i}"),
                                match &custom_mapped_name {
                                    Some(cname) => format!("✓ Custom: {cname}"),
                                    None => "+ Create Custom Exercise".to_string(),
                                },
                                custom_mapped_name.is_some(),
                                44.0,
                            )
                            .w_full()
                            .px(10.0)
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.open_new_custom_exercise(
                                    Some(raw_for_custom.clone()),
                                    crate::app::CustomEditorReturn::HistoryImport {
                                        raw_name: raw_for_custom.clone(),
                                    },
                                    tx,
                                );
                            }),
                        );
                        scroll_body = scroll_body.child(card);
                    }
                }

                // Section 2: Exact matches collapsed by default
                let exact_items: Vec<(&str, &str)> = parsed
                    .matches
                    .iter()
                    .filter_map(|m| match m {
                        anyset_openset::ExerciseMatch::ExactMatch {
                            raw_name,
                            exercise_name,
                            ..
                        } => Some((raw_name.as_str(), exercise_name.as_str())),
                        _ => None,
                    })
                    .collect();

                if !exact_items.is_empty() {
                    scroll_body = scroll_body.child(
                        keycap(
                            "hist_toggle_exact_btn",
                            if s.history_import_show_exact {
                                format!("Exact Catalog Matches ({}) ▴", exact_items.len())
                            } else {
                                format!("Exact Catalog Matches ({}) ▾", exact_items.len())
                            },
                            false,
                            48.0,
                        )
                        .w_full()
                        .px(12.0)
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.toggle_history_exact_matches(tx);
                        }),
                    );

                    if s.history_import_show_exact {
                        let mut exact_box = col()
                            .key("hist_exact_list")
                            .w_full()
                            .px(12.0)
                            .py(8.0)
                            .gap(6.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE));
                        for (idx, (raw_n, ex_n)) in exact_items.iter().enumerate() {
                            exact_box = exact_box.child(
                                row()
                                    .key(format!("hist_exact_row_{idx}"))
                                    .w_full()
                                    .justify_between()
                                    .gap(8.0)
                                    .child(
                                        text(raw_n.to_string())
                                            .font(mono(11.0, 600.0))
                                            .color(Color::srgb(TEXT_SECONDARY))
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .wrap(),
                                    )
                                    .child(
                                        text(format!("→ {ex_n}"))
                                            .font(sans(12.0, 600.0))
                                            .color(Color::srgb(STATE_READY))
                                            .wrap(),
                                    ),
                            );
                        }
                        scroll_body = scroll_body.child(exact_box);
                    }
                }
            }

            footer = row()
                .key("hist_mapping_footer")
                .w_full()
                .gap(8.0)
                .child(
                    keycap("hist_back_to_source_btn", "← Back", false, 56.0)
                        .px(14.0)
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.go_history_import_step(HistoryImportStep::Source, tx);
                        }),
                )
                .child(
                    primary_cta("hist_to_preview_btn", "PREVIEW IMPORT →", false)
                        .grow(1.0)
                        .min_w(0.0)
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.go_history_import_step(HistoryImportStep::Preview, tx);
                        }),
                );
        }

        HistoryImportStep::Preview => {
            let batch_opt = s.build_history_import_preview();
            let new_sets = batch_opt
                .as_ref()
                .map(|b| b.preview.new_sets_count)
                .unwrap_or(0);

            if let Some(batch) = batch_opt {
                let p = &batch.preview;
                let stat_cell = |key: &'static str, value: String, label: &'static str, color: u32| {
                    col()
                        .key(key)
                        .grow(1.0)
                        .min_w(0.0)
                        .px(8.0)
                        .py(10.0)
                        .gap(2.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .items_center()
                        .child(
                            text(value)
                                .font(mono(20.0, 700.0))
                                .color(Color::srgb(color)),
                        )
                        .child(
                            text(label)
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        )
                };

                scroll_body = scroll_body.child(
                    row()
                        .key("hist_preview_telemetry")
                        .w_full()
                        .gap(6.0)
                        .child(stat_cell(
                            "hist_stat_sessions",
                            p.sessions_count.to_string(),
                            "SESSIONS",
                            TEXT_PRIMARY,
                        ))
                        .child(stat_cell(
                            "hist_stat_new",
                            p.new_sets_count.to_string(),
                            "NEW SETS",
                            if p.new_sets_count > 0 {
                                STATE_READY
                            } else {
                                TEXT_SECONDARY
                            },
                        ))
                        .child(stat_cell(
                            "hist_stat_dupes",
                            p.duplicate_sets_skipped.to_string(),
                            "DUPLICATES",
                            TEXT_SECONDARY,
                        )),
                );

                if p.unmapped_count > 0 {
                    scroll_body = scroll_body.child(
                        col()
                            .key("hist_preview_unmapped_note")
                            .w_full()
                            .px(10.0)
                            .py(8.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SOLAR_YELLOW))
                            .child(
                                text(format!(
                                    "{} unmapped exercise(s) will be skipped. Go Back to map them if needed.",
                                    p.unmapped_count
                                ))
                                .font(sans(12.0, 500.0))
                                .color(Color::srgb(SOLAR_YELLOW))
                                .wrap(),
                            ),
                    );
                }

                if !p.top_e1rms.is_empty() {
                    let mut table = col()
                        .key("hist_e1rm_table")
                        .w_full()
                        .px(12.0)
                        .py(10.0)
                        .gap(6.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            text("COMPUTED DAY-1 E1RM BASELINES")
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        );

                    for (idx, (_, ex_name, e1rm)) in p.top_e1rms.iter().enumerate() {
                        table = table.child(
                            row()
                                .key(format!("hist_e1rm_row_{idx}"))
                                .w_full()
                                .pt(if idx > 0 { 6.0 } else { 0.0 })
                                .justify_between()
                                .items_center()
                                .gap(8.0)
                                .border_sides(
                                    [if idx > 0 { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
                                    Color::srgb(BORDER_HAIRLINE),
                                )
                                .child(
                                    text(ex_name.clone())
                                        .font(sans(13.0, 600.0))
                                        .color(Color::srgb(TEXT_PRIMARY))
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .wrap(),
                                )
                                .child(
                                    text(format!("{} e1RM", s.units.format_e1rm(*e1rm)))
                                        .font(mono(12.0, 700.0))
                                        .color(Color::srgb(STATE_READY)),
                                ),
                        );
                    }
                    scroll_body = scroll_body.child(table);
                }

                if !p.warnings.is_empty() {
                    let mut warn_box = col()
                        .key("hist_preview_warnings")
                        .w_full()
                        .px(10.0)
                        .py(8.0)
                        .gap(4.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            text(format!("WARNINGS ({})", p.warnings.len()))
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        );
                    for (idx, w) in p.warnings.iter().take(4).enumerate() {
                        warn_box = warn_box.child(
                            text(w.clone())
                                .key(format!("hist_warn_{idx}"))
                                .font(sans(11.0, 400.0))
                                .color(Color::srgb(TEXT_SECONDARY))
                                .wrap(),
                        );
                    }
                    scroll_body = scroll_body.child(warn_box);
                }

                scroll_body = scroll_body.child(
                    text("Re-importing the same OpenSet JSON safely skips duplicates. Today's plan and History recalculate immediately.")
                        .key("hist_reassurance")
                        .font(sans(12.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                );
            }

            if let Some(err) = &s.history_import_error {
                scroll_body = scroll_body.child(
                    text(err.clone())
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(STATE_FATIGUED))
                        .wrap(),
                );
            }

            let cta_label = if new_sets == 0 {
                "NOTHING NEW TO IMPORT".to_string()
            } else {
                format!("IMPORT {new_sets} SETS")
            };

            footer = row()
                .key("hist_preview_footer")
                .w_full()
                .gap(8.0)
                .child(
                    keycap("hist_back_to_mapping_btn", "← Back", false, 56.0)
                        .px(14.0)
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.go_history_import_step(HistoryImportStep::Mapping, tx);
                        }),
                )
                .child(
                    primary_cta("hist_commit_btn", cta_label, new_sets == 0)
                        .grow(1.0)
                        .min_w(0.0)
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.commit_history_import(now_ms, tx);
                        }),
                );
        }
    }

    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(step_header)
        .child(scroll_body)
        .child(footer);

    modal_shell("import_history_sheet", "Import OpenSet History", insets, body)
}

const MUSCLE_REGION_GROUPS: [(&str, &[MuscleGroup]); 4] = [
    (
        "UPPER PUSH",
        &[
            MuscleGroup::Chest,
            MuscleGroup::FrontDelts,
            MuscleGroup::SideDelts,
            MuscleGroup::Triceps,
        ],
    ),
    (
        "UPPER PULL",
        &[
            MuscleGroup::Lats,
            MuscleGroup::UpperBack,
            MuscleGroup::RearDelts,
            MuscleGroup::Traps,
            MuscleGroup::Biceps,
            MuscleGroup::Forearms,
        ],
    ),
    (
        "LEGS & HIPS",
        &[
            MuscleGroup::Quads,
            MuscleGroup::Hamstrings,
            MuscleGroup::Glutes,
            MuscleGroup::Calves,
            MuscleGroup::Adductors,
            MuscleGroup::HipFlexors,
        ],
    ),
    ("CORE & BACK", &[MuscleGroup::Abs, MuscleGroup::Erectors]),
];

fn muscle_readiness_sheet(
    s: &State,
    tab: MuscleSheetTab,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let specialized = s.specialized_muscles();
    let custom_count = s.customized_muscle_count();
    let priority_summary = if specialized.is_empty() {
        format!("Priority: 0 of {MAX_SPECIALIZED_MUSCLES}")
    } else {
        let names = specialized
            .iter()
            .map(|m| muscle_label(*m))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "Priority: {} of {MAX_SPECIALIZED_MUSCLES} · {names}",
            specialized.len()
        )
    };
    let custom_summary = if custom_count == 0 {
        None
    } else if custom_count == 1 {
        Some("Custom targets: 1 muscle".to_string())
    } else {
        Some(format!("Custom targets: {custom_count} muscles"))
    };

    let tab_switcher = row()
        .w_full()
        .gap(6.0)
        .child(
            keycap(
                "muscle_tab_readiness",
                "Readiness",
                tab == MuscleSheetTab::Readiness,
                48.0,
            )
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .on_press(|st: &mut State, tx: &mut Tx| {
                st.set_muscle_sheet_tab(MuscleSheetTab::Readiness, tx);
            }),
        )
        .child(
            keycap(
                "muscle_tab_targets",
                "Targets & Priority",
                tab == MuscleSheetTab::Targets,
                48.0,
            )
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .on_press(|st: &mut State, tx: &mut Tx| {
                st.set_muscle_sheet_tab(MuscleSheetTab::Targets, tx);
            }),
        );

    let combined_ready = s.recovery.systemic_readiness;

    let mut summary_strip = col()
        .key("muscle_systemic_summary")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(5.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .child(recovery_gauge("Combined", combined_ready))
        .child(
            text(priority_summary)
                .font(mono(11.0, 600.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    if let Some(custom_line) = custom_summary {
        summary_strip = summary_strip.child(
            text(custom_line)
                .font(mono(11.0, 600.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        );
    }

    let mut scroll = col()
        .key(match tab {
            MuscleSheetTab::Readiness => "muscle_readiness_scroll",
            MuscleSheetTab::Targets => "muscle_targets_scroll",
        })
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(summary_strip);

    if tab == MuscleSheetTab::Targets {
        let mut helper_row = row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(10.0)
            .child(
                text(format!(
                    "Tap a muscle to customize its sets or recovery. Prioritize up to {MAX_SPECIALIZED_MUSCLES} (+{PRIORITY_EXTRA_SETS:.0} sets/wk each)."
                ))
                .font(sans(13.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .grow(1.0)
                .min_w(0.0)
                .wrap(),
            );
        if s.has_any_muscle_overrides() {
            helper_row = helper_row.child(
                keycap("muscle_targets_reset_btn", "Reset all", false, 48.0)
                    .label("Reset all muscles to defaults")
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.reset_muscle_targets(now_ms, tx);
                    }),
            );
        }
        scroll = scroll.child(helper_row);
    }

    for (group_idx, (group_name, muscles)) in MUSCLE_REGION_GROUPS.iter().enumerate() {
        let mut group_col = col().w_full().gap(6.0).child(
            text(*group_name)
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .pt(if group_idx == 0 { 2.0 } else { 6.0 }),
        );

        for &muscle in *muscles {
            let slug = muscle_slug(muscle);
            let label = muscle_label(muscle);
            let is_spec = s.is_muscle_specialized(muscle);
            let status = s.recovery.muscles.get(&muscle);
            let readiness = status.map(|st| st.readiness).unwrap_or(1.0);
            let completed = status.map(|st| st.weekly_effective_sets).unwrap_or(0.0);
            let target_sets = s.muscle_target_for(muscle).effective_weekly_target_sets();
            let recovery_hours = s.muscle_target_for(muscle).recovery_hours;

            match tab {
                MuscleSheetTab::Readiness => {
                    let word = readiness_status_word(readiness);
                    let word_col = readiness_color(readiness);
                    let pct = (readiness * 100.0).round() as u32;

                    let mut name_row = row().grow(1.0).min_w(0.0).gap(6.0).items_center().child(
                        text(label)
                            .font(sans(14.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .wrap(),
                    );
                    if is_spec {
                        name_row = name_row.child(
                            el().px(5.0)
                                .py(2.0)
                                .radius(4.0)
                                .fill(Color::srgb(BG_KEYCAP_PRESSED))
                                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
                                .child(
                                    text("PRIORITY")
                                        .font(mono(10.0, 700.0))
                                        .color(Color::srgb(SAFETY_ORANGE)),
                                ),
                        );
                    }

                    let row_card = col()
                        .key(format!("muscle_row_{slug}"))
                        .w_full()
                        .min_h(56.0)
                        .px(10.0)
                        .py(9.0)
                        .gap(6.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            row()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .gap(8.0)
                                .child(name_row)
                                .child(
                                    text(format!("{completed:.1} / {target_sets:.0} sets"))
                                        .font(mono(12.0, 600.0))
                                        .color(Color::srgb(TEXT_SECONDARY)),
                                ),
                        )
                        .child(
                            row()
                                .w_full()
                                .justify_between()
                                .items_center()
                                .gap(8.0)
                                .child(readiness_pips(readiness))
                                .child(
                                    row()
                                        .gap(8.0)
                                        .items_center()
                                        .child(
                                            text(word)
                                                .font(mono(11.0, 700.0))
                                                .color(Color::srgb(word_col)),
                                        )
                                        .child(
                                            text(format!("{pct:>3}%"))
                                                .font(mono(12.0, 700.0))
                                                .color(Color::srgb(TEXT_PRIMARY)),
                                        ),
                                ),
                        );
                    group_col = group_col.child(row_card);
                }
                MuscleSheetTab::Targets => {
                    let is_expanded = s.is_muscle_target_expanded(muscle);
                    let is_customized = s.is_muscle_target_customized(muscle);
                    let std_target = MuscleTarget::standard(muscle, 0);
                    let spec_label = if is_spec {
                        "Priority +4"
                    } else {
                        "Prioritize"
                    };
                    let at_cap = !is_spec && specialized.len() >= MAX_SPECIALIZED_MUSCLES;
                    let spec_btn = el()
                        .key(format!("muscle_spec_{slug}"))
                        .role("button")
                        .label(format!(
                            "{} {label}",
                            if is_spec {
                                "Remove priority and its 4 extra weekly sets for"
                            } else {
                                "Prioritize with 4 extra weekly sets:"
                            }
                        ))
                        .focusable(true)
                        .w(112.0)
                        .h(48.0)
                        .px(8.0)
                        .radius(6.0)
                        .fill(Color::srgb(if is_spec {
                            BG_KEYCAP_PRESSED
                        } else {
                            BG_KEYCAP
                        }))
                        .border_sides(
                            [1.0, 1.0, if is_spec { 1.0 } else { 3.0 }, 1.0],
                            Color::srgb(if is_spec { SAFETY_ORANGE } else { KEYCAP_LIP }),
                        )
                        .center()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.toggle_muscle_specialization(muscle, now_ms, tx);
                        })
                        .child(
                            text(spec_label)
                                .font(sans(13.0, 700.0))
                                .color(Color::srgb(if is_spec {
                                    SAFETY_ORANGE
                                } else if at_cap {
                                    TEXT_SECONDARY
                                } else {
                                    TEXT_PRIMARY
                                })),
                        );

                    let mut title_line = row().w_full().gap(6.0).items_center().child(
                        icon(
                            if is_expanded {
                                &ICON_CHEVRON_DOWN
                            } else {
                                &ICON_CHEVRON_RIGHT
                            },
                            14.0,
                        )
                        .color(Color::srgb(if is_expanded || is_customized {
                            TEXT_PRIMARY
                        } else {
                            TEXT_SECONDARY
                        })),
                    );
                    title_line = title_line.child(
                        text(label)
                            .font(sans(15.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .wrap(),
                    );
                    if is_customized {
                        title_line = title_line.child(
                            el().px(5.0)
                                .py(1.5)
                                .radius(4.0)
                                .fill(Color::srgb(BG_KEYCAP))
                                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                                .child(
                                    text("CUSTOM")
                                        .font(mono(10.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                ),
                        );
                    }

                    let row_toggle = col()
                        .key(format!("muscle_row_toggle_{slug}"))
                        .role("button")
                        .label(if is_expanded {
                            format!("Collapse {label} target and recovery")
                        } else {
                            format!(
                                "Customize {label} target and recovery ({target_sets:.0} sets per week, {recovery_hours:.0} hours)"
                            )
                        })
                        .focusable(true)
                        .grow(1.0)
                        .min_w(0.0)
                        .min_h(48.0)
                        .justify_center()
                        .gap(2.0)
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.toggle_muscle_target_expanded(muscle, tx);
                        })
                        .child(title_line)
                        .child(
                            text(format!("{target_sets:.0} sets/wk · {recovery_hours:.0}h"))
                                .font(mono(11.0, 600.0))
                                .color(Color::srgb(if is_customized {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_SECONDARY
                                }))
                                .pl(20.0),
                        );

                    let card_border = if is_expanded {
                        TEXT_MUTED
                    } else {
                        BORDER_HAIRLINE
                    };
                    let mut card = col()
                        .key(format!("muscle_target_card_{slug}"))
                        .w_full()
                        .px(10.0)
                        .py(8.0)
                        .gap(8.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_RECESS))
                        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(card_border))
                        .child(
                            row()
                                .w_full()
                                .items_center()
                                .gap(8.0)
                                .child(row_toggle)
                                .child(spec_btn),
                        );

                    if is_expanded {
                        let stepper_btn = |key: String, sym: &'static str, a11y: String| -> El {
                            el().key(key)
                                .role("button")
                                .label(a11y)
                                .focusable(true)
                                .w(48.0)
                                .h(48.0)
                                .radius(6.0)
                                .fill(Color::srgb(BG_KEYCAP))
                                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
                                .center()
                                .child(
                                    text(sym)
                                        .font(mono(18.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                )
                        };

                        let tgt_row = row()
                            .w_full()
                            .gap(8.0)
                            .items_center()
                            .child(
                                text("Target")
                                    .font(sans(13.0, 600.0))
                                    .color(Color::srgb(TEXT_SECONDARY))
                                    .w(72.0),
                            )
                            .child(
                                stepper_btn(
                                    format!("muscle_tgt_dec_{slug}"),
                                    "−",
                                    format!("Decrease weekly target sets for {label}"),
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_muscle_weekly_target(muscle, -1.0, now_ms, tx);
                                }),
                            )
                            .child(
                                el().grow(1.0).min_w(0.0).center().child(
                                    text(format!("{target_sets:.0} sets/wk"))
                                        .font(mono(14.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                ),
                            )
                            .child(
                                stepper_btn(
                                    format!("muscle_tgt_inc_{slug}"),
                                    "+",
                                    format!("Increase weekly target sets for {label}"),
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_muscle_weekly_target(muscle, 1.0, now_ms, tx);
                                }),
                            );

                        let rec_row = row()
                            .w_full()
                            .gap(8.0)
                            .items_center()
                            .child(
                                text("Recovery")
                                    .font(sans(13.0, 600.0))
                                    .color(Color::srgb(TEXT_SECONDARY))
                                    .w(72.0),
                            )
                            .child(
                                stepper_btn(
                                    format!("muscle_rec_dec_{slug}"),
                                    "−",
                                    format!("Decrease recovery hours for {label}"),
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_muscle_recovery_hours(muscle, -6.0, now_ms, tx);
                                }),
                            )
                            .child(
                                el().grow(1.0).min_w(0.0).center().child(
                                    text(format!("{recovery_hours:.0}h"))
                                        .font(mono(14.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                ),
                            )
                            .child(
                                stepper_btn(
                                    format!("muscle_rec_inc_{slug}"),
                                    "+",
                                    format!("Increase recovery hours for {label}"),
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_muscle_recovery_hours(muscle, 6.0, now_ms, tx);
                                }),
                            );

                        // Resetting keeps the priority, so count its extra sets here as well.
                        let std_sets = std_target.weekly_target_sets
                            + if is_spec { PRIORITY_EXTRA_SETS } else { 0.0 };
                        let std_hours = std_target.recovery_hours;
                        let default_footer = if is_customized {
                            el().key(format!("muscle_use_default_{slug}"))
                                .role("button")
                                .label(format!(
                                    "Use default target and recovery for {label} ({std_sets:.0} sets, {std_hours:.0} hours)"
                                ))
                                .focusable(true)
                                .w_full()
                                .h(48.0)
                                .px(12.0)
                                .radius(6.0)
                                .fill(Color::srgb(BG_KEYCAP))
                                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
                                .center()
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.reset_muscle_target_to_default(muscle, now_ms, tx);
                                })
                                .child(
                                    row()
                                        .gap(8.0)
                                        .items_center()
                                        .child(
                                            icon(&ICON_RESET, 15.0)
                                                .color(Color::srgb(TEXT_PRIMARY)),
                                        )
                                        .child(
                                            text(format!(
                                                "Use default ({std_sets:.0} sets/wk · {std_hours:.0}h)"
                                            ))
                                            .font(sans(13.0, 700.0))
                                            .color(Color::srgb(TEXT_PRIMARY)),
                                        ),
                                )
                        } else {
                            el().w_full()
                                .pt(2.0)
                                .child(
                                    text(format!(
                                        "Using default ({std_sets:.0} sets/wk · {std_hours:.0}h)"
                                    ))
                                    .font(mono(11.0, 500.0))
                                    .color(Color::srgb(TEXT_SECONDARY)),
                                )
                        };

                        card = card.child(
                            col()
                                .key(format!("muscle_custom_inputs_{slug}"))
                                .w_full()
                                .pt(10.0)
                                .gap(8.0)
                                .border_sides(
                                    [1.0, 0.0, 0.0, 0.0],
                                    Color::srgb(BORDER_HAIRLINE),
                                )
                                .child(tgt_row)
                                .child(rec_row)
                                .child(default_footer),
                        );
                    }
                    group_col = group_col.child(card);
                }
            }
        }
        scroll = scroll.child(group_col);
    }

    let mut shell_body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(tab_switcher);

    if tab == MuscleSheetTab::Targets {
        if let Some(note) = &s.muscle_editor_note {
            shell_body = shell_body.child(
                el().key("muscle_editor_note")
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SOLAR_YELLOW))
                    .child(
                        text(note.clone())
                            .font(mono(12.0, 600.0))
                            .color(Color::srgb(SOLAR_YELLOW))
                            .wrap(),
                    ),
            );
        }
    }

    shell_body = shell_body.child(scroll);

    modal_shell("muscle_readiness_sheet", "Muscle Readiness", insets, shell_body)
}
