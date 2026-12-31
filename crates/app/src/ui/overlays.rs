//! Field Instrument Overlays — Mid-Screen Lookahead (with Complete Early),
//! Exercise Info Sheet (Warm Bone Faceplate + Cap Math + Last Time + RepDB Cues),
//! Mid-Block Swap Sheet, RIR Help, and Location Picker.

use anyset_android_bridge::RestAlertMode;
use anyset_domain::{EquipmentConstraint, ExecutionMode};
use rune::{Align, Color, Cx, El, ScrollSpec, Tx, col, el, icon, row, text, text_input};

use crate::app::{
    InfoReturn, Overlay, State, VisionScanState, equipment_label, format_lb, format_relative_age,
    history_display_weight_lb, history_unit_tag, muscle_label, pattern_label, short_unit_label,
    split_label,
};
use crate::assets::{equipment_fallback_code, exercise_fallback_code};
use crate::seed::{EQUIPMENT_CATALOG, LocationPreset};
use crate::theme::{
    BG_CANVAS, BG_KEYCAP, BG_KEYCAP_PRESSED, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, ICON_EDIT,
    KEYCAP_LIP, SAFETY_ORANGE, SOLAR_YELLOW, STATE_FATIGUED, STATE_READY, SUPERSET_VIOLET,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, bone_faceplate, header_keycap, keycap, mono,
    primary_cta, sans, start_peak_faceplate, thumbnail_faceplate,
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
                (
                    blk.and_then(|b| b.slots.get(s_idx)),
                    blk.map(|b| b.total_rounds),
                )
            } else {
                let blk = s.plan.blocks.get(b_idx);
                (
                    blk.and_then(|b| b.exercises.get(s_idx)),
                    blk.map(|b| b.sets),
                )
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

    let mut hist_header = row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(8.0)
        .child(
            text(if hist.total_logged_sets > 0 {
                format!("EXERCISE HISTORY ({} SETS)", hist.total_logged_sets)
            } else {
                "EXERCISE HISTORY".to_string()
            })
            .font(mono(12.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        );
    if let Some(e1rm) = hist.best_e1rm_lb {
        hist_header = hist_header.child(
            text(format!("BEST {} LB e1RM", format_lb(e1rm)))
                .font(mono(12.0, 700.0))
                .color(Color::srgb(STATE_READY)),
        );
    }

    let mut hist_section = col()
        .key("info_history_section")
        .w_full()
        .gap(6.0)
        .child(hist_header);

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
        body = body.child(
            keycap("info_swap_btn", "Swap This Exercise", false, 44.0)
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
    let mut list = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default())
        .child(
            text("Mid-block swaps keep already-logged sets credited to their original exercise.")
                .font(sans(12.0, 400.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );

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

            let ex_id_info = ex_id.clone();
            list = list.child(
                row()
                    .key(format!("swap_cand_{idx}"))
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
                        format!("swap_thumb_{idx}"),
                        thumb.as_ref(),
                        thumb_code,
                        thumb_alt,
                        48.0,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(cand.name)
                                    .font(sans(15.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .wrap(),
                            )
                            .child(
                                text(if cand.avoids_cap {
                                    format!("{target_str} · AVOIDS CAP")
                                } else {
                                    target_str
                                })
                                .font(mono(12.0, 600.0))
                                .color(Color::srgb(if cand.avoids_cap {
                                    STATE_READY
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
                                keycap(format!("swap_info_{idx}"), "Info", false, 40.0).on_press(
                                    move |st: &mut State, tx: &mut Tx| {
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
                                    },
                                ),
                            )
                            .child(
                                keycap(format!("swap_pick_{idx}"), "Use", false, 40.0).on_press(
                                    move |st: &mut State, tx: &mut Tx| {
                                        st.apply_swap(block_idx, slot_idx, &ex_id, tx);
                                    },
                                ),
                            ),
                    ),
            );
        }
    }

    modal_shell("swap_sheet", "Swap Exercise", insets, list)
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

fn editor_custom_step_chip(key: impl Into<String>, custom_value_lb: Option<f32>) -> El {
    let key_s = key.into();
    let active = custom_value_lb.is_some();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let lip = if active { 1.0 } else { 3.0 };
    let fg = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    let a11y_label = match custom_value_lb {
        Some(v) => format!("Edit custom increment ({} lb)", format_lb(v)),
        None => "Custom increment".to_string(),
    };

    let inner = match custom_value_lb {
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
    section_label: &str,
    presets: &[f32],
    current_step: f32,
    now_ms: i64,
) -> El {
    let matches_preset = presets.iter().any(|&p| (p - current_step).abs() < 0.01);
    let mut chips = row().w_full().gap(6.0).items_center();
    for &p in presets {
        let active = (p - current_step).abs() < 0.01;
        let id_owned = eq_id.to_string();
        let slug = eq_key_slug(p);
        chips = chips.child(
            editor_chip(format!("inc_preset_{eq_id}_{slug}"), format_lb(p), active, 48.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_equipment_increment(&id_owned, p, now_ms, tx);
                }),
        );
    }
    let custom_val = (!matches_preset).then_some(current_step);
    let id_custom = eq_id.to_string();
    chips = chips.child(
        editor_custom_step_chip(format!("inc_custom_{eq_id}"), custom_val)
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

    let model_label = match &eq.constraint {
        EquipmentConstraint::FreeWeight { per_hand: true, .. } => "FREE WEIGHT · PER HAND",
        EquipmentConstraint::FreeWeight { per_hand: false, .. } => "FREE WEIGHT · SINGLE",
        EquipmentConstraint::PlateLoaded { .. } => "PLATE-LOADED BAR / SLED",
        EquipmentConstraint::SelectorizedStack { .. } => "SELECTORIZED WEIGHT STACK",
        EquipmentConstraint::ResistanceBands { .. } => "LB-RATED RESISTANCE BANDS",
        EquipmentConstraint::Station { .. } => "STATION / RACK / BENCH",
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
                )
                .child(
                    text("Changes save immediately and update Today's plan.")
                        .font(sans(11.5, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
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
            let is_discrete = discrete_lb.as_ref().is_some_and(|l| !l.is_empty());
            let unit_ea = if *per_hand { " lb ea" } else { " lb" };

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
                                .label(format!("Remove {} lb", format_lb(w)))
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
                                            text(format_lb(w))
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
                                    .label("New discrete weight in pounds")
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .single_line()
                                    .placeholder("e.g. 53", Color::srgb(TEXT_SECONDARY))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .on_edit(|st: &mut State| &mut st.eq_discrete_input),
                            )
                            .child(
                                text(if *per_hand { "lb ea" } else { "lb" })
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
                                "LIGHTEST (PER HAND)"
                            } else {
                                "LIGHTEST (MIN LB)"
                            }))
                            .child(editor_stepper_row(
                                "fw_min_dec",
                                format!("−{}", format_lb(step)),
                                format!("{}{unit_ea}", format_lb(*min_lb)),
                                "fw_min_inc",
                                format!("+{}", format_lb(step)),
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_min(&id_min_d, -step, now_ms, tx);
                                },
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_min(&id_min_i, step, now_ms, tx);
                                },
                            )),
                    )
                    .child(
                        col()
                            .key("fw_max_section")
                            .w_full()
                            .gap(5.0)
                            .child(editor_section_label(if *per_hand {
                                "HEAVIEST (PER HAND)"
                            } else {
                                "HEAVIEST (MAX LB)"
                            }))
                            .child(editor_stepper_row(
                                "fw_max_dec",
                                format!("−{}", format_lb(step)),
                                format!("{}{unit_ea}", format_lb(*max_lb)),
                                "fw_max_inc",
                                format!("+{}", format_lb(step)),
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_cap(&id_max_d, -step, now_ms, tx);
                                },
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_cap(&id_max_i, step, now_ms, tx);
                                },
                            )),
                    )
                    .child(editor_increment_block(
                        equipment_id,
                        if *per_hand {
                            "INCREMENT PER HAND (LB)"
                        } else {
                            "WEIGHT INCREMENT (LB)"
                        },
                        &[1.0, 2.5, 5.0, 10.0],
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
            let max_delta = step.max(25.0);
            let using_inv = plate_pairs.as_ref().is_some_and(|p| !p.is_empty());

            let mut bar_presets = row().w_full().gap(6.0);
            for preset in [45.0f32, 35.0, 20.0] {
                let id_p = equipment_id.to_string();
                let active = (*bar_weight_lb - preset).abs() < 0.01;
                bar_presets = bar_presets.child(
                    editor_chip(
                        format!("bar_preset_{}", preset as i32),
                        format!("{} lb", preset as i32),
                        active,
                        48.0,
                    )
                    .grow(1.0)
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.set_plate_bar_weight(&id_p, preset, now_ms, tx);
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
                            "−5 lb",
                            format!("{} lb", format_lb(*bar_weight_lb)),
                            "bar_inc",
                            "+5 lb",
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_plate_bar_weight(&id_bd, -5.0, now_ms, tx);
                            },
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_plate_bar_weight(&id_bi, 5.0, now_ms, tx);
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
                            format!("{} lb", format_lb(max_lb)),
                            "plate_max_inc",
                            format!("+{}", format_lb(max_delta)),
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_plate_max(&id_md, -max_delta, now_ms, tx);
                            },
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_plate_max(&id_mi, max_delta, now_ms, tx);
                            },
                        )),
                )
                .child(editor_increment_block(
                    equipment_id,
                    "SMALLEST PLATE PAIR — BOTH SIDES (LB)",
                    &[1.0, 2.5, 5.0, 10.0],
                    step,
                    now_ms,
                ))
                .child(
                    text(format!(
                        "Smallest plate per side: {} lb",
                        format_lb(step / 2.0)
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
                                text(format!("{} lb", format_lb(plate)))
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
            let active_pin = add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0);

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
            for (val, key) in [(2.5f32, "pin_2_5"), (5.0, "pin_5"), (7.5, "pin_7_5")] {
                let id_pv = equipment_id.to_string();
                let is_sel = active_pin.is_some_and(|p| (p - val).abs() < 0.01);
                pin_row = pin_row.child(
                    editor_chip(key, format_lb(val), is_sel, 48.0)
                        .grow(1.0)
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.set_stack_add_on_pin(&id_pv, Some(val), now_ms, tx);
                        }),
                );
            }

            let is_two_to_one = *pulley_ratio == anyset_domain::PulleyRatio::TwoToOne;
            let pulley_helper = if is_two_to_one {
                "120 on stack feels like 60"
            } else {
                "120 on stack feels like 120"
            };

            body = body
                .child(
                    col()
                        .w_full()
                        .gap(5.0)
                        .child(editor_section_label("LIGHTEST (MIN LB)"))
                        .child(editor_stepper_row(
                            "stack_min_dec",
                            format!("−{}", format_lb(step)),
                            format!("{} lb", format_lb(*min_lb)),
                            "stack_min_inc",
                            format!("+{}", format_lb(step)),
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_stack_min(&id_mind, -step, now_ms, tx);
                            },
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_stack_min(&id_mini, step, now_ms, tx);
                            },
                        )),
                )
                .child(
                    col()
                        .w_full()
                        .gap(5.0)
                        .child(editor_section_label("HEAVIEST (MAX LB)"))
                        .child(editor_stepper_row(
                            "stack_max_dec",
                            format!("−{}", format_lb(step)),
                            format!("{} lb", format_lb(*max_lb)),
                            "stack_max_inc",
                            format!("+{}", format_lb(step)),
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_stack_cap(&id_maxd, -step, now_ms, tx);
                            },
                            move |st: &mut State, tx: &mut Tx| {
                                st.adjust_stack_cap(&id_maxi, step, now_ms, tx);
                            },
                        )),
                )
                .child(editor_increment_block(
                    equipment_id,
                    "STACK STEP (LB)",
                    &[5.0, 10.0, 15.0, 20.0],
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
                                .child(editor_section_label("ADD-ON PIN (LB)"))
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
            body = body.child(
                text("A band is its resistance weight. Color only helps you find it.")
                    .font(sans(13.0, 400.0))
                    .color(Color::srgb(TEXT_SECONDARY))
                    .wrap(),
            );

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

            for b in bands {
                let expanded = s.eq_expanded_band_id.as_deref() == Some(b.id.as_str());
                let b_id_exp = b.id.clone();
                let range_str = match (b.min_lb, b.max_lb) {
                    (Some(lo), Some(hi)) => format!("{}–{} stretch", format_lb(lo), format_lb(hi)),
                    _ => "1 rating".into(),
                };
                let count_str = if b.count >= 2 { "Pair" } else { "Single" };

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
                    .label(format!("Edit {} lb band", format_lb(b.effective_lb)))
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
                                    "{} lb · {range_str} · {count_str}",
                                    format_lb(b.effective_lb)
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
                    let eq_c1 = equipment_id.to_string();
                    let eq_c2 = equipment_id.to_string();
                    let b_c1 = b.id.clone();
                    let b_c2 = b.id.clone();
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
                                    "−5 lb",
                                    format!("{} lb", format_lb(b.effective_lb)),
                                    "band_eff_inc",
                                    "+5 lb",
                                    move |st: &mut State, tx: &mut Tx| {
                                        st.adjust_band_effective_lb(
                                            &eq_eff_d, &b_eff_d, -5.0, now_ms, tx,
                                        );
                                    },
                                    move |st: &mut State, tx: &mut Tx| {
                                        st.adjust_band_effective_lb(
                                            &eq_eff_i, &b_eff_i, 5.0, now_ms, tx,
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
                                        "−5 lb",
                                        format!("{} lb", format_lb(min_v)),
                                        "band_min_inc",
                                        "+5 lb",
                                        move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_band_min_lb(
                                                &eq_mnd, &b_mnd, -5.0, now_ms, tx,
                                            );
                                        },
                                        move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_band_min_lb(
                                                &eq_mni, &b_mni, 5.0, now_ms, tx,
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
                                        "−5 lb",
                                        format!("{} lb", format_lb(max_v)),
                                        "band_max_inc",
                                        "+5 lb",
                                        move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_band_max_lb(
                                                &eq_mxd, &b_mxd, -5.0, now_ms, tx,
                                            );
                                        },
                                        move |st: &mut State, tx: &mut Tx| {
                                            st.adjust_band_max_lb(
                                                &eq_mxi, &b_mxi, 5.0, now_ms, tx,
                                            );
                                        },
                                    )),
                            );
                    }

                    expanded_panel = expanded_panel.child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .child(
                                editor_chip("band_count_1", "Single", b.count < 2, 48.0)
                                    .grow(1.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.set_band_count(&eq_c1, &b_c1, 1, now_ms, tx);
                                    }),
                            )
                            .child(
                                editor_chip("band_count_2", "Matching Pair", b.count >= 2, 48.0)
                                    .grow(1.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.set_band_count(&eq_c2, &b_c2, 2, now_ms, tx);
                                    }),
                            ),
                    );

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
                            .label(format!("Delete {} lb band", format_lb(b.effective_lb)))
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
                        keycap("band_new_dec", "−5", false, 48.0)
                            .w(54.0)
                            .on_press(|st: &mut State, tx: &mut Tx| st.adjust_new_band_lb(-5, tx)),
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
                                text(format!("{} lb band", s.new_band_lb))
                                    .font(mono(13.5, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            ),
                    )
                    .child(
                        keycap("band_new_inc", "+5", false, 48.0)
                            .w(54.0)
                            .on_press(|st: &mut State, tx: &mut Tx| st.adjust_new_band_lb(5, tx)),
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
                let shown: Vec<String> = all_sums.iter().take(10).map(|w| format_lb(*w)).collect();
                let tail = if all_sums.len() > 10 {
                    format!(" … ({} total)", all_sums.len())
                } else {
                    String::new()
                };
                format!("{} lb{tail}", shown.join(", "))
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
                                format!("−{}", format_lb(step)),
                                format!("+{} lb", format_lb(max_lb)),
                                "station_max_inc",
                                format!("+{}", format_lb(step)),
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_station_max_added_weight(
                                        &id_sd, -step, now_ms, tx,
                                    );
                                },
                                move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_station_max_added_weight(
                                        &id_si, step, now_ms, tx,
                                    );
                                },
                            )),
                    )
                    .child(editor_increment_block(
                        equipment_id,
                        "ADDED WEIGHT STEP (LB)",
                        &[1.0, 2.5, 5.0, 10.0],
                        step,
                        now_ms,
                    ));
            } else {
                body = body.child(
                    text("No weight settings needed — toggle On/Off to control exercise availability.")
                        .key("station_unweighted_note")
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                );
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

    modal_shell("settings_sync_sheet", "Sync & Export", insets, body)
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
