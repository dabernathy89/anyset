//! Field Instrument Overlays — Mid-Screen Lookahead (with Complete Early),
//! Exercise Info Sheet (Warm Bone Faceplate + Cap Math + Last Time + RepDB Cues),
//! Mid-Block Swap Sheet, RIR Help, and Location Picker.

use anyset_android_bridge::RestAlertMode;
use anyset_domain::{EquipmentConstraint, ExercisePreference, ExecutionMode};
use rune::{Align, Color, Cx, El, ScrollSpec, Tx, col, el, row, text, text_input};

use crate::app::{
    InfoReturn, Overlay, State, VisionScanState, equipment_label, format_lb, format_relative_age,
    history_display_weight_lb, history_unit_tag, muscle_label, pattern_label, short_unit_label,
    split_label,
};
use crate::assets::{equipment_fallback_code, exercise_fallback_code};
use crate::seed::{EQUIPMENT_CATALOG, LocationPreset};
use crate::theme::{
    BG_KEYCAP, BG_KEYCAP_PRESSED, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, KEYCAP_LIP, SAFETY_ORANGE,
    SOLAR_YELLOW, STATE_FATIGUED, STATE_READY, SUPERSET_VIOLET, TEXT_PRIMARY, TEXT_SECONDARY,
    bone_faceplate, header_keycap, keycap, mono, primary_cta, sans, start_peak_faceplate,
    thumbnail_faceplate,
};

#[derive(Clone, Copy)]
struct SafeInsets {
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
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
        Overlay::EditWeightIncrement { equipment_id } => Some(edit_weight_increment_sheet(
            s,
            equipment_id,
            now_ms,
            insets,
        )),
        Overlay::VisionScan => Some(vision_scan_sheet(s, now_ms, insets)),
        Overlay::History => Some(history_sheet(s, insets)),
        Overlay::ImportOpenSet => Some(import_openset_sheet(s, now_ms, insets)),
        Overlay::RirHelp => Some(rir_help_sheet(insets)),
        Overlay::Settings => Some(settings_sync_sheet(s, now_ms, insets)),
        Overlay::Lookahead => Some(lookahead_sheet(s, now_ms, insets)),
        Overlay::WorkoutAlerts => Some(workout_alerts_sheet(s, now_ms, insets)),
        Overlay::ConfirmEndWorkout => Some(confirm_end_workout_sheet(s, now_ms, insets)),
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
        } => Some(swap_sheet(s, *block_idx, *slot_idx, scale, insets)),
    }
}

fn close_overlay_btn() -> El {
    header_keycap("overlay_close_btn", "Close").on_press(|st: &mut State, tx: &mut Tx| {
        st.overlay = Overlay::None;
        tx.haptic(rune::Haptic::Selection);
    })
}

/// Edge-to-edge full-screen sheet respecting Android status bar, gesture bar, and IME keyboard.
fn modal_shell(key: &'static str, title: impl Into<String>, insets: SafeInsets, content: El) -> El {
    modal_shell_with_close_label(key, title, "Close", insets, content)
}

fn modal_shell_with_close_label(
    key: &'static str,
    title: impl Into<String>,
    close_label: &'static str,
    insets: SafeInsets,
    content: El,
) -> El {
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
                .pb(8.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text(title.into())
                        .font(sans(18.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(header_keycap("overlay_close_btn", close_label).on_press(
                    |st: &mut State, tx: &mut Tx| {
                        st.dismiss_current_overlay(tx);
                    },
                )),
        )
        .child(content)
}

/// Compact edge-to-edge bottom sheet with tap-outside scrim dismiss and proper safe-area insets.
fn bottom_sheet(key: &'static str, title: impl Into<String>, insets: SafeInsets, content: El) -> El {
    bottom_sheet_with_header_actions(key, title, None, insets, content)
}

fn bottom_sheet_with_header_actions(
    key: &'static str,
    title: impl Into<String>,
    header_extra: Option<El>,
    insets: SafeInsets,
    content: El,
) -> El {
    let mut actions = row().gap(6.0).items_center();
    if let Some(extra) = header_extra {
        actions = actions.child(extra);
    }
    actions = actions.child(close_overlay_btn());

    col()
        .key(key)
        .role("dialog")
        .modal_tx(false, |st: &mut State, tx: &mut Tx| {
            st.overlay = Overlay::None;
            tx.haptic(rune::Haptic::Selection);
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
                    st.overlay = Overlay::None;
                    tx.haptic(rune::Haptic::Selection);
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
                        .child(actions),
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
            format!("UPCOMING · {} sets", blk.total_rounds)
        };

        let mut row_card = row()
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
            )
            .justify_between()
            .items_center()
            .child(
                col()
                    .grow(1.0)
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

        if !blk.completed {
            row_card = row_card.child(
                keycap(format!("la_swap_{idx}"), "Swap", false, 36.0).on_press(
                    move |st: &mut State, tx: &mut Tx| {
                        st.overlay = Overlay::Swap {
                            block_idx: idx,
                            slot_idx: 0,
                        };
                        tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                    },
                ),
            );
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

    let alerts_btn = header_keycap("lookahead_settings_btn", "Alerts").on_press(
        |st: &mut State, tx: &mut Tx| {
            st.overlay = Overlay::WorkoutAlerts;
            tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
        },
    );

    bottom_sheet_with_header_actions(
        "lookahead_sheet",
        "Up Next Queue",
        Some(alerts_btn),
        insets,
        col()
            .w_full()
            .min_h(0.0)
            .gap(12.0)
            .child(queue)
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

fn workout_alerts_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    bottom_sheet(
        "workout_alerts_sheet",
        "Rest Alerts & Display",
        insets,
        workout_timer_display_controls(s, now_ms),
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

    let (prescribed, planned_sets) = match (block_idx, slot_idx) {
        (Some(b_idx), Some(s_idx)) => {
            if let Some(a) = &s.active {
                let blk = a.blocks.get(b_idx);
                let slot = blk
                    .and_then(|b| b.slots.get(s_idx))
                    .filter(|p| p.exercise_id == exercise_id);
                (slot, slot.and(blk.map(|b| b.total_rounds)))
            } else {
                let blk = s.plan.blocks.get(b_idx);
                let slot = blk
                    .and_then(|b| b.exercises.get(s_idx))
                    .filter(|p| p.exercise_id == exercise_id);
                (slot, slot.and(blk.map(|b| b.sets)))
            }
        }
        _ => (None, None),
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
            format!("MUSCLES: {muscles_str}"),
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
                    format_lb(p.display_setting_lb),
                    short_unit_label(spec),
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
                        format_lb(cap.uncapped_setting_lb),
                        short_unit_label(spec),
                        format_lb(cap.capped_setting_lb),
                        short_unit_label(spec),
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
                        "Band boost option: add your {} lb resistance band across your back.",
                        format_lb(band_lb)
                    ))
                    .font(mono(12.0, 600.0))
                    .color(Color::srgb(STATE_READY))
                    .wrap(),
                );
            }
            body = body.child(cap_box);
        }
    }

    // Exercise history (all-time SQLite sessions + cross-location best e1RM)
    let hist = s.exercise_history_summary(exercise_id);
    let now_sec = now_ms / 1000;
    let unit_tag = history_unit_tag(spec);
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

    let e1rm_label = match (working_e1rm, all_time_pr) {
        (Some(w), Some(pr)) if (pr - w).abs() >= 2.0 => {
            Some(format!("WORKING {} LB · PR {} LB", format_lb(w.round()), format_lb(pr.round())))
        }
        (_, Some(pr)) => Some(format!("BEST {} LB e1RM", format_lb(pr.round()))),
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
                    text("No prior sets logged yet for this exercise.")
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
                        format!("{} × {}", format_lb(disp_w), reps)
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
                        parts.push(format!("{}m", format_lb(d)));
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

fn swap_sheet(s: &State, block_idx: usize, slot_idx: usize, scale: f32, insets: SafeInsets) -> El {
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
                    format_lb(cand.prescribed.display_setting_lb),
                    short_unit_label(spec),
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
                                        st.apply_swap(block_idx, slot_idx, &ex_id, tx);
                                    }),
                            ),
                    ),
            );
        }
    }

    content = content.child(list);

    modal_shell("swap_sheet", "Swap Exercise", insets, content)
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
                    st.overlay = Overlay::None;
                    tx.haptic(rune::Haptic::Selection);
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
                .child(text("3 RIR  — Controlled volume / ramp").font(mono(13.0, 600.0)).color(Color::srgb(TEXT_PRIMARY))),
        );
    bottom_sheet("rir_help_sheet", "What is RIR?", insets, body)
}

fn location_picker_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let can_delete = s.locations.len() > 1;
    let mut list = col()
        .w_full()
        .max_h(340.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    for loc in &s.locations {
        let id = loc.id.clone();
        let id_del = loc.id.clone();
        let active = loc.id == s.active_location_id;
        let mut r = row()
            .key(format!("loc_row_{}", loc.id))
            .w_full()
            .gap(6.0)
            .items_center()
            .child(
                keycap(
                    format!("loc_pick_{}", loc.id),
                    format!("{}{}", loc.name, if active { "  ✓" } else { "" }),
                    active,
                    48.0,
                )
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| st.select_location(&id, now_ms, tx)),
            );
        if can_delete {
            r = r.child(
                el().key(format!("loc_del_{}", loc.id))
                    .role("button")
                    .label(format!("Delete {}", loc.name))
                    .focusable(true)
                    .h(48.0)
                    .px(12.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 2.0, 1.0], Color::srgb(KEYCAP_LIP))
                    .center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.delete_location_by_id(&id_del, now_ms, tx);
                    })
                    .child(
                        text("Delete")
                            .font(sans(12.0, 700.0))
                            .color(Color::srgb(STATE_FATIGUED)),
                    ),
            );
        }
        list = list.child(r);
    }

    let footer = col()
        .w_full()
        .gap(8.0)
        .child(
            primary_cta("loc_new_btn", "+ CREATE NEW LOCATION", false).on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::NewLocation;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                },
            ),
        )
        .child(
            keycap("loc_manage_eq", "Edit Active Gym Equipment →", false, 46.0)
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

    let mut list = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    let mut last_cat = "";
    let mut added_any = false;
    for tmpl in EQUIPMENT_CATALOG {
        if existing.contains(tmpl.id) {
            continue;
        }
        added_any = true;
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
                    keycap(format!("add_eq_btn_{eq_id}"), "+ Add", false, 38.0).on_press(
                        move |st: &mut State, tx: &mut Tx| {
                            st.add_equipment_to_location(eq_id, now_ms, tx);
                        },
                    ),
                ),
        );
    }

    if !added_any {
        list = list.child(
            text("Every equipment item in the catalog is already added to this location.")
                .font(sans(14.0, 500.0))
                .color(Color::srgb(STATE_READY))
                .wrap(),
        );
    }

    modal_shell("add_equipment_sheet", "Add Equipment", insets, list)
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

fn preview_settings_summary(constraint: &EquipmentConstraint, unit_suffix: &str) -> (usize, String) {
    let vals = constraint.available_settings_lb();
    let count = vals.len();
    if vals.is_empty() {
        return (0, "No achievable settings".into());
    }
    let formatted = if count <= 7 {
        vals.iter()
            .map(|w| format_lb(*w))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        let head = vals[..4]
            .iter()
            .map(|w| format_lb(*w))
            .collect::<Vec<_>>()
            .join(", ");
        let tail = vals[count - 2..]
            .iter()
            .map(|w| format_lb(*w))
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

    let current_step = eq.constraint.weight_increment_lb().unwrap_or(5.0);
    let typed_step = s
        .increment_input
        .text
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && (0.25..=100.0).contains(v));

    let typed_pin = {
        let raw = s.pin_input.text.trim();
        if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
            Some(None)
        } else {
            raw.parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && (0.0..=50.0).contains(v))
                .map(|v| if v == 0.0 { None } else { Some(v) })
        }
    };

    let (subtitle, presets, unit_suffix, is_plate_loaded, is_stack, current_pin) =
        match &eq.constraint {
            EquipmentConstraint::FreeWeight { per_hand: true, .. } => (
                "Step between dumbbell weights (per hand). Enter any increment from 0.25 to 100 lb.",
                vec![0.5f32, 1.0, 1.25, 2.5, 5.0, 10.0],
                " lb ea",
                false,
                false,
                None,
            ),
            EquipmentConstraint::FreeWeight { .. } => (
                "Step between weights. Enter any increment from 0.25 to 100 lb.",
                vec![0.5f32, 1.0, 1.25, 2.5, 5.0, 10.0],
                " lb",
                false,
                false,
                None,
            ),
            EquipmentConstraint::PlateLoaded { .. } => (
                "Smallest plate jump, both sides together (e.g. 2.5 lb = two 1.25 lb micro-plates).",
                vec![0.5f32, 1.0, 1.25, 2.5, 5.0, 10.0],
                " lb",
                true,
                false,
                None,
            ),
            EquipmentConstraint::SelectorizedStack { add_on_pin_lb, .. } => (
                "Weight step between stack plates, plus an optional add-on pin.",
                vec![5.0f32, 7.5, 10.0, 12.5, 15.0, 20.0],
                " lb",
                false,
                true,
                add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0),
            ),
            EquipmentConstraint::Station { .. } => (
                "Step between added dip-belt or vest weights.",
                vec![0.5f32, 1.0, 1.25, 2.5, 5.0, 10.0],
                " lb",
                false,
                false,
                None,
            ),
            EquipmentConstraint::ResistanceBands { .. } => (
                "Weight increment.",
                vec![1.0f32, 2.5, 5.0, 10.0],
                " lb",
                false,
                false,
                None,
            ),
        };

    // Quick-pick preset row (split cleanly into 2 rows of 3 if >4 presets so nothing crowds)
    let mut preset_block = col().w_full().gap(6.0);
    for chunk in presets.chunks(3) {
        let mut r = row().w_full().gap(6.0).items_center();
        for &val in chunk {
            let eq_id_owned = equipment_id.to_string();
            let active = (typed_step.unwrap_or(current_step) - val).abs() < 0.01;
            let slug = format_lb(val).replace('.', "_");
            r = r.child(
                sheet_chip(
                    format!("sheet_inc_preset_{slug}"),
                    format!("{} lb", format_lb(val)),
                    active,
                )
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_equipment_increment(&eq_id_owned, val, now_ms, tx);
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
                .placeholder("e.g. 1.25, 2, 2.5, 7.5", Color::srgb(TEXT_SECONDARY))
                .color(Color::srgb(TEXT_PRIMARY))
                .on_edit(|st: &mut State| &mut st.increment_input),
        )
        .child(
            text("lb")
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
                "CUSTOM STEP — BOTH SIDES TOGETHER (LB)"
            } else if is_stack {
                "CUSTOM STACK STEP (LB)"
            } else {
                "CUSTOM INCREMENT (LB)"
            })
            .font(mono(11.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(step_input_box);

    if is_plate_loaded {
        let per_side = typed_step.unwrap_or(current_step) / 2.0;
        body = body.child(
            text(format!(
                "Smallest plate per side: {} lb",
                format_lb(per_side)
            ))
            .font(mono(12.0, 500.0))
            .color(Color::srgb(STATE_READY))
            .wrap(),
        );
    }

    if is_stack {
        let active_pin = typed_pin.unwrap_or(current_pin);
        let mut pin_presets = row().w_full().gap(6.0).items_center();
        let eq_none = equipment_id.to_string();
        pin_presets = pin_presets.child(
            sheet_chip("pin_preset_none", "None", active_pin.is_none())
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_stack_add_on_pin(&eq_none, None, now_ms, tx);
                }),
        );
        for val in [2.5f32, 5.0, 7.5] {
            let eq_p = equipment_id.to_string();
            let slug = format_lb(val).replace('.', "_");
            let active = active_pin.is_some_and(|p| (p - val).abs() < 0.01);
            pin_presets = pin_presets.child(
                sheet_chip(
                    format!("pin_preset_{slug}"),
                    format!("+{}", format_lb(val)),
                    active,
                )
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_stack_add_on_pin(&eq_p, Some(val), now_ms, tx);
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
                    .placeholder("Blank or 0 for none (e.g. 2.5, 3.3)", Color::srgb(TEXT_SECONDARY))
                    .color(Color::srgb(TEXT_PRIMARY))
                    .on_edit(|st: &mut State| &mut st.pin_input),
            )
            .child(
                text("lb")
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
    if let Some(step) = typed_step {
        match &mut preview_constraint {
            EquipmentConstraint::FreeWeight {
                increment_lb,
                discrete_lb,
                ..
            } => {
                *increment_lb = step;
                *discrete_lb = None;
            }
            EquipmentConstraint::PlateLoaded {
                smallest_plate_pair_lb,
                ..
            } => {
                *smallest_plate_pair_lb = step;
            }
            EquipmentConstraint::SelectorizedStack {
                increment_lb,
                add_on_pin_lb,
                ..
            } => {
                *increment_lb = step;
                if let Some(pin_val) = typed_pin {
                    *add_on_pin_lb = pin_val;
                }
            }
            EquipmentConstraint::Station {
                supports_added_weight: true,
                added_weight_increment_lb,
                ..
            } => {
                *added_weight_increment_lb = Some(step);
            }
            _ => {}
        }
    }
    let (count, preview_text) = preview_settings_summary(&preview_constraint, unit_suffix);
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

    bottom_sheet(
        "edit_weight_increment_sheet",
        format!("{title} · Increment"),
        insets,
        body,
    )
}

fn settings_sync_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let pending = s.pending_outbox_count();
    let seq = s.last_synced_seq();

    let status_line = match &s.sync_status {
        crate::app::SyncStatus::Idle => format!("Ready · {pending} ops queued · seq #{seq}"),
        crate::app::SyncStatus::Syncing => "Syncing outbox with Cloudflare UserLiftingDO…".into(),
        crate::app::SyncStatus::Synced { pushed, pulled, seq } => {
            format!("Synced ✓ · pushed {pushed}, pulled {pulled} · seq #{seq}")
        }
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

    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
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
                    text("Auth Token (optional)")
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
        .child(workout_timer_display_controls(s, now_ms))
        .child(
            keycap("settings_export_openset_btn", "SHARE LATEST OPENSET v1 JSON", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.share_openset_json("settings_export_openset_btn", tx);
                }),
        )
        .child(
            keycap("settings_import_openset_btn", "IMPORT OPENSET v1 WORKOUT →", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::ImportOpenSet;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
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

fn history_sheet(s: &State, insets: SafeInsets) -> El {
    let sessions = s.store.list_workout_sessions().unwrap_or_default();

    // Compute best RIR-normalized e1RM per exercise across all locations (Home <-> Commercial continuity)
    let mut best_by_ex: std::collections::BTreeMap<String, f32> = std::collections::BTreeMap::new();
    for ws in &s.history {
        if let Some(e1rm) = anyset_engine::best_exercise_e1rm_lb(&ws.exercise_id, &s.history) {
            best_by_ex
                .entry(ws.exercise_id.clone())
                .and_modify(|v| *v = v.max(e1rm))
                .or_insert(e1rm);
        }
    }

    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(
            text("ESTIMATED 1RM (CROSS-LOCATION)")
                .font(mono(12.0, 700.0))
                .color(Color::srgb(SAFETY_ORANGE)),
        );

    if best_by_ex.is_empty() {
        body = body.child(
            text("Complete your first sets to track RIR-normalized strength curves across locations.")
                .font(sans(13.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    } else {
        for (idx, (ex_id, e1rm)) in best_by_ex.into_iter().take(10).enumerate() {
            let name = s
                .catalog
                .get(&ex_id)
                .map(|e| e.name.as_str())
                .unwrap_or(&ex_id);
            let ex_id_tap = ex_id.clone();
            body = body.child(
                row()
                    .key(format!("history_ex_{idx}"))
                    .role("button")
                    .label(format!("Exercise info for {name}"))
                    .focusable(true)
                    .w_full()
                    .px(10.0)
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
                        text(name)
                            .font(sans(14.0, 600.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    )
                    .child(
                        text(format!("{} lb e1RM  ›", format_lb(e1rm)))
                            .font(mono(13.0, 700.0))
                            .color(Color::srgb(STATE_READY)),
                    ),
            );
        }
    }

    body = body.child(
        text(format!("RECENT SESSIONS ({})", sessions.len()))
            .font(mono(12.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY)),
    );

    if sessions.is_empty() {
        body = body.child(
            text("No completed sessions yet — start today's workout to log your first session.")
                .font(sans(13.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    } else {
        for sess in sessions.iter().take(12) {
            let loc_name = s
                .locations
                .iter()
                .find(|l| l.id == sess.location_id)
                .map(|l| l.name.as_str())
                .unwrap_or(&sess.location_id);
            body = body.child(
                row()
                    .w_full()
                    .px(10.0)
                    .py(10.0)
                    .gap(8.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_RECESS))
                    .justify_between()
                    .items_center()
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(split_label(sess.chosen_split))
                                    .font(sans(15.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .wrap(),
                            )
                            .child(
                                text(format!("{loc_name} · {}m budget", sess.target_duration_min))
                                    .font(mono(12.0, 500.0))
                                    .color(Color::srgb(TEXT_SECONDARY))
                                    .wrap(),
                            ),
                    )
                    .child(
                        text(sess.status.to_uppercase())
                            .font(mono(11.0, 700.0))
                            .color(Color::srgb(STATE_READY)),
                    ),
            );
        }
    }

    modal_shell("history_sheet", "History & Strength", insets, body)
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
                                                    "Confidence {:.0}% · {} lb each",
                                                    cap.confidence * 100.0,
                                                    format_lb(*db_cap_lb)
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
                            .child(
                                row()
                                    .w_full()
                                    .gap(6.0)
                                    .child(
                                        keycap("vision_cap_dec", "−5 lb", false, 38.0)
                                            .grow(1.0)
                                            .on_press(|st: &mut State, tx: &mut Tx| {
                                                st.adjust_vision_db_cap(-5.0, tx);
                                            }),
                                    )
                                    .child(
                                        keycap("vision_cap_inc", "+5 lb", false, 38.0)
                                            .grow(1.0)
                                            .on_press(|st: &mut State, tx: &mut Tx| {
                                                st.adjust_vision_db_cap(5.0, tx);
                                            }),
                                    ),
                            ),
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

    body = body.child(
        primary_cta("openset_import_start_btn", "IMPORT & START WORKOUT", false).on_press(
            move |st: &mut State, tx: &mut Tx| st.import_and_start_openset(now_ms, tx),
        ),
    );

    modal_shell("import_openset_sheet", "Import OpenSet v1", insets, body)
}
