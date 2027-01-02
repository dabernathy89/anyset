//! Field Instrument UI for Custom Workouts:
//! - Custom Workouts Library (`Overlay::CustomWorkouts`)
//! - Custom Workout Builder & Scratchpad (`Overlay::CustomWorkoutBuilder`)
//! - Block & Slot Configuration Sheet (`Overlay::CustomBlockEditor`)
//! - Delete & Unsaved-Draft Discard Confirmations

use anyset_domain::{CustomWorkoutLocation, ExecutionMode, LoadDisplayMode};
use anyset_engine::total_to_display_setting_opt;
use rune::{Align, Color, El, ScrollSpec, Tx, col, el, row, text, text_input};

use crate::app::{
    AddExerciseTarget, CustomBuilderReturn, InfoReturn, Overlay, State, equipment_label,
    execution_mode_badge, format_lb, format_mmss, format_relative_age, is_conditioning_mode,
};
use crate::theme::{
    BG_CANVAS, BG_KEYCAP, BG_KEYCAP_PRESSED, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, KEYCAP_LIP,
    ORANGE_LIP, SAFETY_ORANGE, STATE_FATIGUED, STATE_READY, SUPERSET_VIOLET, TEXT_PRIMARY,
    TEXT_SECONDARY, keycap, mono, primary_cta, sans,
};
use crate::ui::overlays::{
    SafeInsets, modal_shell, modal_shell_with_close_label,
};

fn mode_chip(key: impl Into<String>, label: &'static str, active: bool) -> El {
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
    let text_col = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    el().key(key.into())
        .role("button")
        .label(label)
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .h(44.0)
        .px(4.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(
            text(label)
                .font(mono(11.0, 700.0))
                .color(Color::srgb(text_col)),
        )
}

fn location_chip(key: impl Into<String>, label: String, active: bool) -> El {
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
    let text_col = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    el().key(key.into())
        .role("button")
        .label(label.clone())
        .focusable(true)
        .grow(1.0)
        .min_w(0.0)
        .min_h(44.0)
        .px(8.0)
        .py(6.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(
            text(label)
                .font(sans(12.0, 600.0))
                .color(Color::srgb(text_col))
                .wrap(),
        )
}

fn mini_step_btn(key: impl Into<String>, symbol: &'static str, label: String, disabled: bool) -> El {
    el().key(key.into())
        .role("button")
        .label(label)
        .focusable(true)
        .w(44.0)
        .h(44.0)
        .radius(6.0)
        .fill(Color::srgb(if disabled { BG_RECESS } else { BG_KEYCAP }))
        .border_sides(
            [1.0, 1.0, if disabled { 1.0 } else { 3.0 }, 1.0],
            Color::srgb(if disabled { BORDER_HAIRLINE } else { KEYCAP_LIP }),
        )
        .center()
        .child(
            text(symbol)
                .font(mono(18.0, 700.0))
                .color(Color::srgb(if disabled {
                    TEXT_SECONDARY
                } else {
                    TEXT_PRIMARY
                })),
        )
}

pub(crate) fn custom_workouts_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let now_sec = now_ms / 1000;
    let has_active_workout = s.active.is_some() && s.screen != crate::app::Screen::Summary;

    let top_actions = row()
        .w_full()
        .gap(8.0)
        .child(
            el().key("cw_lib_new_btn")
                .role("button")
                .label("New custom workout")
                .focusable(true)
                .grow(1.4)
                .min_w(0.0)
                .h(48.0)
                .px(10.0)
                .radius(6.0)
                .fill(Color::srgb(SAFETY_ORANGE))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(ORANGE_LIP))
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.open_new_custom_workout(now_ms, CustomBuilderReturn::CustomWorkouts, tx);
                })
                .child(
                    text("+ NEW WORKOUT")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(BG_CANVAS)),
                ),
        )
        .child(
            keycap("cw_lib_import_btn", "Import JSON", false, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(8.0)
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.openset_import_error = None;
                    st.overlay = Overlay::ImportOpenSet;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                }),
        );

    let mut list = col()
        .key("cw_library_list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default());

    if let Some(msg) = &s.cw_feedback {
        list = list.child(
            el().key("cw_lib_feedback")
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
                .child(
                    text(msg.clone())
                        .font(mono(12.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                ),
        );
    }

    if has_active_workout {
        list = list.child(
            el().w_full()
                .px(10.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text("A workout is currently active. Finish or discard it before starting a custom workout.")
                        .font(sans(12.0, 500.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                ),
        );
    }

    if s.training_profile.goal == anyset_engine::TrainingGoal::Mixed {
        let exercises = s.ready_made_station_exercises();
        if !exercises.is_empty() {
            let stations: Vec<&str> = exercises
                .iter()
                .skip(1)
                .step_by(2)
                .filter_map(|id| s.catalog.get(id).map(|e| e.name.as_str()))
                .collect();
            list = list.child(
                col()
                    .key("cw_ready_made_stations")
                    .w_full()
                    .px(12.0)
                    .py(12.0)
                    .gap(8.0)
                    .radius(8.0)
                    .fill(Color::srgb(BG_RECESS))
                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                    .child(
                        text("READY-MADE")
                            .font(mono(10.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    )
                    .child(
                        text("Station Workout")
                            .font(sans(16.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY)),
                    )
                    .child(
                        text(format!("About 1 km of running or erg before each: {}", stations.join(" · ")))
                            .font(sans(13.0, 400.0))
                            .color(Color::srgb(TEXT_SECONDARY))
                            .wrap(),
                    )
                    .child(
                        keycap("cw_ready_made_open_btn", "Review & Start", false, 48.0)
                            .w_full()
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.open_ready_made_station_workout(now_ms, tx);
                            }),
                    ),
            );
        }
    }

    if s.custom_workouts.is_empty() {
        list = list.child(
            col()
                .key("cw_empty_state")
                .w_full()
                .px(14.0)
                .py(20.0)
                .gap(10.0)
                .radius(8.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text("NO CUSTOM WORKOUTS YET")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text("Build a reusable template or one-off scratchpad workout with strength sets, supersets, or EMOM / AMRAP / For Time / Interval conditioning blocks.")
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                )
                .child(
                    keycap(
                        "cw_empty_customize_today_btn",
                        "Customize Today's Plan",
                        false,
                        48.0,
                    )
                    .w_full()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.open_custom_builder_from_today_plan(now_ms, tx);
                    }),
                ),
        );
    } else {
        for (idx, cw) in s.custom_workouts.iter().enumerate() {
            let preview = s.materialize_custom_workout_preview(cw, now_ms);
            let (loc_label, gym_deleted) = s.custom_workout_location_label(&cw.location);
            let total_sets: u32 = cw.blocks.iter().map(|b| b.sets as u32).sum();
            let mut meta_parts = vec![
                format!(
                    "{} {}",
                    cw.blocks.len(),
                    if cw.blocks.len() == 1 { "block" } else { "blocks" }
                ),
                format!("{total_sets} sets"),
                format!("~{}m", preview.estimated_duration_min),
            ];
            if let Some(last) = cw.last_used_at {
                meta_parts.push(format!("Last {}", format_relative_age(last, now_sec)));
            }
            let ex_names: Vec<String> = cw
                .blocks
                .iter()
                .flat_map(|b| b.slots.iter())
                .take(4)
                .map(|sl| {
                    s.catalog
                        .get(&sl.exercise_id)
                        .map(|e| e.name.clone())
                        .unwrap_or_else(|| "Unknown exercise".into())
                })
                .collect();
            let ex_preview = if ex_names.is_empty() {
                "No exercises yet".to_string()
            } else {
                ex_names.join(" · ")
            };

            let id_start = cw.id.clone();
            let id_edit = cw.id.clone();
            let id_export = cw.id.clone();
            let export_key = format!("cw_export_{idx}");
            let start_disabled = has_active_workout || gym_deleted || cw.blocks.is_empty();

            let mut card = col()
                .key(format!("cw_card_{idx}"))
                .w_full()
                .px(12.0)
                .py(12.0)
                .gap(8.0)
                .radius(8.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides(
                    [1.0, 1.0, 1.0, 1.0],
                    Color::srgb(if gym_deleted {
                        STATE_FATIGUED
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
                            text(cw.name.clone())
                                .font(sans(16.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                        )
                        .child(
                            text(loc_label.to_uppercase())
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(if gym_deleted {
                                    STATE_FATIGUED
                                } else {
                                    TEXT_SECONDARY
                                })),
                        ),
                )
                .child(
                    text(meta_parts.join(" · "))
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                )
                .child(
                    text(ex_preview)
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                );

            if gym_deleted {
                card = card.child(
                    text("Gym deleted — tap Edit to choose a new location before starting.")
                        .font(mono(11.0, 600.0))
                        .color(Color::srgb(STATE_FATIGUED))
                        .wrap(),
                );
            }

            let actions = row()
                .w_full()
                .gap(6.0)
                .child(
                    el().key(format!("cw_start_{idx}"))
                        .role("button")
                        .label(format!("Start {}", cw.name))
                        .focusable(true)
                        .grow(1.2)
                        .min_w(0.0)
                        .h(48.0)
                        .px(8.0)
                        .radius(6.0)
                        .fill(Color::srgb(if start_disabled {
                            BG_KEYCAP
                        } else {
                            SAFETY_ORANGE
                        }))
                        .border_sides(
                            [1.0, 1.0, if start_disabled { 1.0 } else { 3.0 }, 1.0],
                            Color::srgb(if start_disabled {
                                BORDER_HAIRLINE
                            } else {
                                ORANGE_LIP
                            }),
                        )
                        .center()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.start_custom_workout_by_id(&id_start, now_ms, tx);
                        })
                        .child(
                            text("START")
                                .font(mono(12.0, 700.0))
                                .color(Color::srgb(if start_disabled {
                                    TEXT_SECONDARY
                                } else {
                                    BG_CANVAS
                                })),
                        ),
                )
                .child(
                    keycap(format!("cw_edit_{idx}"), "Edit", false, 48.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .px(6.0)
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.open_edit_custom_workout(&id_edit, tx);
                        }),
                )
                .child(
                    keycap(export_key.clone(), "Export", false, 48.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .px(6.0)
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.export_custom_workout_openset(&id_export, export_key.clone(), tx);
                        }),
                );

            list = list.child(card.child(actions));
        }
    }

    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(top_actions)
        .child(list);

    modal_shell("custom_workouts_sheet", "Saved Workouts", insets, body)
}

pub(crate) fn custom_workout_builder_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let preview = s.materialize_custom_workout_preview(&s.cw_draft, now_ms);
    let (_, gym_deleted) = s.custom_workout_location_label(&s.cw_draft.location);
    let is_editing_saved = s.cw_draft_editing_id.is_some();
    let has_active_workout = s.active.is_some() && s.screen != crate::app::Screen::Summary;

    let title = if is_editing_saved {
        "Edit Custom Workout"
    } else {
        "Custom Workout"
    };

    // Name field (optional for one-off scratchpad runs)
    let name_field = col()
        .w_full()
        .gap(4.0)
        .child(
            text("WORKOUT NAME (OPTIONAL FOR ONE-OFF)")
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
                    text_input(&s.cw_draft_name, sans(15.0, 600.0))
                        .key("cw_name_input")
                        .label("Custom workout name")
                        .w_full()
                        .single_line()
                        .placeholder("e.g., Garage Upper A, Hyrox Sim…", Color::srgb(TEXT_SECONDARY))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .on_edit(|st: &mut State| {
                            st.cw_draft_dirty = true;
                            &mut st.cw_draft_name
                        }),
                ),
        );

    // Direct gym selector: show each configured gym by name alongside No Location
    let is_no_loc = matches!(s.cw_draft.location, CustomWorkoutLocation::NoLocation);
    let selected_loc_id: Option<&str> = match &s.cw_draft.location {
        CustomWorkoutLocation::FixedLocation { location_id } => Some(location_id.as_str()),
        CustomWorkoutLocation::ActiveLocation => Some(s.active_location_id.as_str()),
        CustomWorkoutLocation::NoLocation => None,
    };

    let mut loc_chips: Vec<El> = Vec::with_capacity(s.locations.len() + 1);
    for (i, loc) in s.locations.iter().enumerate() {
        let selected = selected_loc_id == Some(loc.id.as_str());
        let lid = loc.id.clone();
        loc_chips.push(
            location_chip(format!("cw_pick_gym_{i}"), loc.name.clone(), selected).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.cw_set_location(
                        CustomWorkoutLocation::FixedLocation {
                            location_id: lid.clone(),
                        },
                        tx,
                    );
                },
            ),
        );
    }
    loc_chips.push(
        location_chip("cw_loc_none", "No Location".into(), is_no_loc).on_press(
            |st: &mut State, tx: &mut Tx| {
                st.cw_set_location(CustomWorkoutLocation::NoLocation, tx);
            },
        ),
    );

    let has_long_name = s.locations.iter().any(|l| l.name.chars().count() > 16);
    let per_row = if loc_chips.len() <= 3 && !has_long_name {
        3
    } else {
        2
    };

    let mut loc_section = col()
        .w_full()
        .gap(6.0)
        .child(
            text("LOCATION & EQUIPMENT CAPS")
                .font(mono(11.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );

    let mut iter = loc_chips.into_iter();
    loop {
        let mut r = row().w_full().gap(6.0);
        let mut count = 0;
        for chip in iter.by_ref().take(per_row) {
            r = r.child(chip);
            count += 1;
        }
        if count == 0 {
            break;
        }
        loc_section = loc_section.child(r);
    }

    let loc_hint = if gym_deleted {
        "Pinned gym was deleted — choose another gym or No Location."
    } else if is_no_loc {
        "Unconstrained · No gym weight caps or equipment limits apply."
    } else {
        "Uses selected gym's weight caps & increments; missing gear runs as overrides."
    };
    loc_section = loc_section.child(
        text(loc_hint)
            .font(mono(11.0, 500.0))
            .color(Color::srgb(if gym_deleted {
                STATE_FATIGUED
            } else {
                TEXT_SECONDARY
            }))
            .wrap(),
    );

    // Compact summary + Warm-up / Stretch toggles
    let total_sets: u32 = s.cw_draft.blocks.iter().map(|b| b.sets as u32).sum();
    let meta_and_toggles = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            col()
                .grow(1.2)
                .min_w(0.0)
                .px(10.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text(format!(
                        "{} blk · {total_sets} sets",
                        s.cw_draft.blocks.len()
                    ))
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(if s.cw_draft.blocks.is_empty() {
                        "~0m".to_string()
                    } else {
                        format!("~{}m est", preview.estimated_duration_min)
                    })
                    .font(mono(11.0, 500.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
                ),
        )
        .child(
            mode_chip(
                "cw_toggle_warmup",
                if s.cw_draft.include_warmup {
                    "Warmup ON"
                } else {
                    "Warmup"
                },
                s.cw_draft.include_warmup,
            )
            .on_press(|st: &mut State, tx: &mut Tx| st.cw_toggle_warmup(tx)),
        )
        .child(
            mode_chip(
                "cw_toggle_stretch",
                if s.cw_draft.include_stretch {
                    "Stretch ON"
                } else {
                    "Stretch"
                },
                s.cw_draft.include_stretch,
            )
            .on_press(|st: &mut State, tx: &mut Tx| st.cw_toggle_stretch(tx)),
        );

    // Scrollable body
    let mut scroll_body = col()
        .key("cw_builder_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(name_field)
        .child(loc_section)
        .child(meta_and_toggles);

    if let Some(msg) = &s.cw_feedback {
        scroll_body = scroll_body.child(
            el().key("cw_builder_feedback")
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
                .child(
                    text(msg.clone())
                        .font(mono(12.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                ),
        );
    }

    scroll_body = scroll_body.child(
        text(format!("BLOCKS ({})", s.cw_draft.blocks.len()))
            .font(mono(11.0, 700.0))
            .color(Color::srgb(TEXT_SECONDARY)),
    );

    if s.cw_draft.blocks.is_empty() {
        scroll_body = scroll_body.child(
            col()
                .w_full()
                .px(12.0)
                .py(18.0)
                .gap(6.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .items_center()
                .child(
                    text("Add exercises below to build your workout.")
                        .font(sans(14.0, 500.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .align(Align::Center)
                        .wrap(),
                ),
        );
    } else {
        for (b_idx, cb) in s.cw_draft.blocks.iter().enumerate() {
            let mat_blk = preview.blocks.get(b_idx);
            let is_ss = cb.execution_mode == ExecutionMode::Superset;
            // Strict DESIGN.md rule: Violet 3dp rail ONLY for Superset; monochrome badges for other modes.
            let left_w = if is_ss { 3.0 } else { 1.0 };
            let left_col = if is_ss {
                SUPERSET_VIOLET
            } else {
                BORDER_HAIRLINE
            };

            let blk_heading = if is_ss {
                format!(
                    "SUPERSET {}",
                    cb.group_label.as_deref().unwrap_or("A")
                )
            } else {
                format!("BLOCK {}", b_idx + 1)
            };
            let mode_badge = if cb.execution_mode == ExecutionMode::Sequential {
                None
            } else {
                Some(execution_mode_badge(cb.execution_mode))
            };

            let mut head_left = row().gap(6.0).items_center().child(
                text(blk_heading)
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(if is_ss {
                        SUPERSET_VIOLET
                    } else {
                        TEXT_SECONDARY
                    })),
            );
            if let Some(badge) = mode_badge {
                head_left = head_left.child(
                    text(format!("· {badge}"))
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                );
            }

            let mut card = col()
                .key(format!("cw_blk_card_{b_idx}"))
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(8.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, left_w], Color::srgb(left_col))
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap(8.0)
                        .child(head_left)
                        .child(
                            keycap(format!("cw_blk_config_{b_idx}"), "Configure", false, 44.0)
                                .px(10.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.cw_feedback = None;
                                    st.overlay = Overlay::CustomBlockEditor { block_idx: b_idx };
                                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                                }),
                        ),
                );

            for (s_idx, slot) in cb.slots.iter().enumerate() {
                let mat_slot = mat_blk.and_then(|mb| mb.exercises.get(s_idx));
                let spec = s.catalog.get(&slot.exercise_id);
                let is_missing = spec.is_none();
                let slot_prefix = if is_ss {
                    format!("{}{}  ", cb.group_label.as_deref().unwrap_or("A"), s_idx + 1)
                } else {
                    String::new()
                };
                let ex_name = spec
                    .map(|e| e.name.as_str())
                    .unwrap_or("Unknown exercise · Tap Configure to replace");

                let target_line = if is_missing {
                    format!("Missing ID: {}", slot.exercise_id)
                } else if let Some(p) = mat_slot {
                    let unit = s.units.short_unit_label(spec);
                    let load_str = if p.display_setting_lb > 0.0 {
                        format!("{} {unit}", s.units.format_weight_value(p.display_setting_lb))
                    } else {
                        "BW".to_string()
                    };
                    if is_conditioning_mode(cb.execution_mode) {
                        match cb.execution_mode {
                            ExecutionMode::Emom => {
                                format!("{}m EMOM · 1 min/rd", cb.sets)
                            }
                            ExecutionMode::Amrap => {
                                let mins = cb.block_time_cap_sec.unwrap_or(600) / 60;
                                format!("{mins}m AMRAP")
                            }
                            ExecutionMode::Interval => {
                                let work = cb.work_interval_sec.unwrap_or(60);
                                format!(
                                    "{}× {work}s work / {}s rest",
                                    cb.sets, cb.rest_between_sets_sec
                                )
                            }
                            _ => {
                                if let Some(cap) = cb.block_time_cap_sec {
                                    format!("{} rds · {}m cap", cb.sets, cap / 60)
                                } else {
                                    format!("{} rds · {load_str}", cb.sets)
                                }
                            }
                        }
                    } else if p.display_setting_lb > 0.0 {
                        let tag = if slot.target_weight_lb.is_some() {
                            "fixed"
                        } else {
                            "auto"
                        };
                        format!(
                            "{}×{}-{} @ {load_str} ({tag}) · {} RIR",
                            cb.sets,
                            p.reps_min,
                            p.reps_max,
                            format_lb(p.target_rir)
                        )
                    } else {
                        format!(
                            "{}×{}-{} reps · {} RIR",
                            cb.sets,
                            p.reps_min,
                            p.reps_max,
                            format_lb(p.target_rir)
                        )
                    }
                } else {
                    format!("{} sets", cb.sets)
                };

                let mut slot_col = col()
                    .w_full()
                    .gap(2.0)
                    .child(
                        text(format!("{slot_prefix}{ex_name}"))
                            .font(sans(15.0, 600.0))
                            .color(Color::srgb(if is_missing {
                                STATE_FATIGUED
                            } else {
                                TEXT_PRIMARY
                            }))
                            .wrap(),
                    )
                    .child(
                        text(target_line)
                            .font(mono(12.0, 500.0))
                            .color(Color::srgb(TEXT_SECONDARY))
                            .wrap(),
                    );

                if let Some(p) = mat_slot {
                    if let Some(cap) = &p.cap_adaptation {
                        slot_col = slot_col.child(
                            text(format!(
                                "CAPPED AT {} → {}-{} REPS",
                                s.units.format_weight_value(cap.capped_setting_lb),
                                cap.adapted_reps.0,
                                cap.adapted_reps.1
                            ))
                            .font(mono(11.0, 700.0))
                            .color(Color::srgb(SAFETY_ORANGE))
                            .wrap(),
                        );
                    }
                    if p.snapped_up_to_min {
                        slot_col = slot_col.child(
                            text(format!(
                                "SNAPPED UP TO MIN ({})",
                                s.units.format_weight_with_unit(p.display_setting_lb)
                            ))
                            .font(mono(11.0, 600.0))
                            .color(Color::srgb(TEXT_SECONDARY))
                            .wrap(),
                        );
                    }
                    if p.is_location_override && !p.missing_equipment.is_empty() {
                        let miss: Vec<&str> = p
                            .missing_equipment
                            .iter()
                            .map(|id| equipment_label(id))
                            .collect();
                        slot_col = slot_col.child(
                            text(format!("OVERRIDE · MISSING {}", miss.join(", ").to_uppercase()))
                                .font(mono(10.0, 700.0))
                                .color(Color::srgb(SAFETY_ORANGE))
                                .wrap(),
                        );
                    }
                }
                card = card.child(slot_col);
            }

            // Compact 360dp-safe bottom control row: sets/cap stepper + rest readout
            let sets_row = if cb.execution_mode == ExecutionMode::Emom {
                let mins = cb.sets;
                row()
                    .w_full()
                    .pt(6.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                    .justify_between()
                    .items_center()
                    .child(
                        row()
                            .gap(6.0)
                            .items_center()
                            .child(
                                mini_step_btn(
                                    format!("cw_blk_sets_dec_{b_idx}"),
                                    "−",
                                    format!("Decrease EMOM minutes for block {}", b_idx + 1),
                                    mins <= 1,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.cw_adjust_block_time_cap_min(b_idx, -1, tx);
                                }),
                            )
                            .child(
                                text(format!("{mins}m EMOM"))
                                    .font(mono(12.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .min_w(70.0)
                                    .align(Align::Center),
                            )
                            .child(
                                mini_step_btn(
                                    format!("cw_blk_sets_inc_{b_idx}"),
                                    "+",
                                    format!("Increase EMOM minutes for block {}", b_idx + 1),
                                    mins >= 60,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.cw_adjust_block_time_cap_min(b_idx, 1, tx);
                                }),
                            ),
                    )
                    .child(
                        text("CAP DRIVES ROUNDS")
                            .font(mono(10.0, 600.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    )
            } else {
                let unit_word = if is_ss || is_conditioning_mode(cb.execution_mode) {
                    "rds"
                } else {
                    "sets"
                };
                row()
                    .w_full()
                    .pt(6.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                    .justify_between()
                    .items_center()
                    .child(
                        row()
                            .gap(6.0)
                            .items_center()
                            .child(
                                mini_step_btn(
                                    format!("cw_blk_sets_dec_{b_idx}"),
                                    "−",
                                    format!("Decrease {unit_word} for block {}", b_idx + 1),
                                    cb.sets <= 1,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.cw_adjust_block_sets(b_idx, -1, tx);
                                }),
                            )
                            .child(
                                text(format!("{} {unit_word}", cb.sets))
                                    .font(mono(12.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .min_w(54.0)
                                    .align(Align::Center),
                            )
                            .child(
                                mini_step_btn(
                                    format!("cw_blk_sets_inc_{b_idx}"),
                                    "+",
                                    format!("Increase {unit_word} for block {}", b_idx + 1),
                                    cb.sets >= 10,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.cw_adjust_block_sets(b_idx, 1, tx);
                                }),
                            ),
                    )
                    .child(
                        text(format!("Rest {}", format_mmss(cb.rest_between_sets_sec as i64)))
                            .font(mono(11.0, 600.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    )
            };

            scroll_body = scroll_body.child(card.child(sets_row));
        }
    }

    scroll_body = scroll_body.child(
        keycap("cw_add_exercise_btn", "+ Add Exercise", false, 48.0)
            .w_full()
            .on_press(|st: &mut State, tx: &mut Tx| {
                st.open_add_exercise_picker(AddExerciseTarget::CustomBuilder, tx);
            }),
    );

    // Pinned bottom action bar
    let mut secondary_row = row().w_full().gap(6.0).child(
        keycap(
            "cw_save_btn",
            if is_editing_saved {
                "Save Changes"
            } else {
                "Save Template"
            },
            false,
            48.0,
        )
        .grow(1.2)
        .min_w(0.0)
        .px(8.0)
        .on_press(move |st: &mut State, tx: &mut Tx| {
            st.cw_save_draft(now_ms, tx);
        }),
    );

    if let Some(edit_id) = s.cw_draft_editing_id.clone() {
        secondary_row = secondary_row
            .child(
                keycap("cw_duplicate_btn", "Copy", false, 48.0)
                    .grow(0.8)
                    .min_w(0.0)
                    .px(6.0)
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.cw_duplicate_draft(now_ms, tx);
                    }),
            )
            .child(
                el().key("cw_delete_btn")
                    .role("button")
                    .label("Delete template")
                    .focusable(true)
                    .grow(0.8)
                    .min_w(0.0)
                    .h(48.0)
                    .px(6.0)
                    .radius(6.0)
                    .fill(Color::srgb(BG_KEYCAP))
                    .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
                    .center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.overlay = Overlay::ConfirmDeleteCustomWorkout {
                            workout_id: edit_id.clone(),
                        };
                        tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                    })
                    .child(
                        text("Delete")
                            .font(sans(13.0, 700.0))
                            .color(Color::srgb(STATE_FATIGUED)),
                    ),
            );
    }

    let start_disabled = s.cw_draft.blocks.is_empty() || gym_deleted || has_active_workout;
    let cta_label = if is_editing_saved && s.cw_draft_dirty {
        "SAVE & START WORKOUT"
    } else {
        "START WORKOUT"
    };

    let footer = col()
        .w_full()
        .pt(8.0)
        .gap(8.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(secondary_row)
        .child(
            primary_cta("cw_start_btn", cta_label, start_disabled).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.start_custom_workout_draft(now_ms, tx);
                },
            ),
        );

    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(scroll_body)
        .child(footer);

    modal_shell_with_close_label("custom_workout_builder_sheet", title, "Back", insets, body)
}

pub(crate) fn custom_block_editor_sheet(
    s: &State,
    block_idx: usize,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let Some(blk) = s.cw_draft.blocks.get(block_idx) else {
        return modal_shell_with_close_label(
            "custom_block_editor_sheet",
            "Configure Block",
            "Done",
            insets,
            text("Block not found.")
                .font(sans(14.0, 500.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        );
    };

    let total_blocks = s.cw_draft.blocks.len();
    let is_ss = blk.execution_mode == ExecutionMode::Superset;
    let is_multi_slot = blk.slots.len() > 1;
    let loc_eq = s
        .resolve_custom_workout_location(&s.cw_draft)
        .ok()
        .and_then(|(_, eq)| eq);

    let mode_row_1 = row()
        .w_full()
        .gap(6.0)
        .child(
            mode_chip("cw_mode_seq", "Standard", blk.execution_mode == ExecutionMode::Sequential)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_set_block_mode(block_idx, ExecutionMode::Sequential, tx);
                }),
        )
        .child(
            mode_chip("cw_mode_ss", "Superset", blk.execution_mode == ExecutionMode::Superset)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_set_block_mode(block_idx, ExecutionMode::Superset, tx);
                }),
        )
        .child(
            mode_chip("cw_mode_cluster", "Myo / Cluster", blk.execution_mode == ExecutionMode::Cluster)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_set_block_mode(block_idx, ExecutionMode::Cluster, tx);
                }),
        );

    let mode_row_2 = row()
        .w_full()
        .gap(6.0)
        .child(
            mode_chip("cw_mode_fortime", "For Time", blk.execution_mode == ExecutionMode::ForTime)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_set_block_mode(block_idx, ExecutionMode::ForTime, tx);
                }),
        )
        .child(
            mode_chip("cw_mode_interval", "Interval", blk.execution_mode == ExecutionMode::Interval)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_set_block_mode(block_idx, ExecutionMode::Interval, tx);
                }),
        )
        .child(
            mode_chip("cw_mode_emom", "EMOM", blk.execution_mode == ExecutionMode::Emom)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_set_block_mode(block_idx, ExecutionMode::Emom, tx);
                }),
        )
        .child(
            mode_chip("cw_mode_amrap", "AMRAP", blk.execution_mode == ExecutionMode::Amrap)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_set_block_mode(block_idx, ExecutionMode::Amrap, tx);
                }),
        );

    let mut scroll_body = col()
        .key("cw_block_editor_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .scroll(ScrollSpec::default());

    if let Some(msg) = &s.cw_feedback {
        scroll_body = scroll_body.child(
            el().w_full()
                .px(10.0)
                .py(8.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(SAFETY_ORANGE))
                .child(
                    text(msg.clone())
                        .font(mono(12.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                ),
        );
    }

    scroll_body = scroll_body.child(
        col()
            .w_full()
            .gap(6.0)
            .child(
                text("EXECUTION MODE")
                    .font(mono(11.0, 700.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
            )
            .child(mode_row_1)
            .child(mode_row_2),
    );

    if is_multi_slot {
        scroll_body = scroll_body.child(
            text("Split superset first to switch into a single-exercise conditioning or standard mode.")
                .font(mono(11.0, 500.0))
                .color(Color::srgb(TEXT_SECONDARY))
                .wrap(),
        );
    }

    // Superset partner controls
    if is_ss {
        let ss_btn = if blk.slots.len() < 2 {
            keycap("cw_blk_add_partner_btn", "+ Add Superset Partner (A2)", false, 48.0)
                .w_full()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.open_add_exercise_picker(
                        AddExerciseTarget::CustomBuilderSupersetPartner(block_idx),
                        tx,
                    );
                })
        } else {
            keycap("cw_blk_split_ss_btn", "Split Superset Into 2 Blocks", false, 48.0)
                .w_full()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_split_superset(block_idx, tx);
                })
        };
        scroll_body = scroll_body.child(ss_btn);
    }

    // Sets / Time Cap / Work Interval / Rest controls
    let mut timing_card = col()
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .radius(8.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE));

    if blk.execution_mode != ExecutionMode::Emom && blk.execution_mode != ExecutionMode::Amrap {
        let unit_word = if is_ss || is_conditioning_mode(blk.execution_mode) {
            "ROUNDS"
        } else {
            "SETS"
        };
        timing_card = timing_card.child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    text(unit_word)
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(
                            mini_step_btn("cw_ed_sets_dec", "−", "Decrease sets".into(), blk.sets <= 1)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.cw_adjust_block_sets(block_idx, -1, tx);
                                }),
                        )
                        .child(
                            text(format!("{}", blk.sets))
                                .font(mono(16.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .min_w(36.0)
                                .align(Align::Center),
                        )
                        .child(
                            mini_step_btn("cw_ed_sets_inc", "+", "Increase sets".into(), blk.sets >= 10)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.cw_adjust_block_sets(block_idx, 1, tx);
                                }),
                        ),
                ),
        );
    }

    if matches!(
        blk.execution_mode,
        ExecutionMode::Emom | ExecutionMode::Amrap | ExecutionMode::ForTime
    ) {
        let cap_min = blk.block_time_cap_sec.map(|c| c / 60).unwrap_or(0);
        let cap_label = if blk.execution_mode == ExecutionMode::Emom {
            "EMOM DURATION"
        } else {
            "TIME CAP"
        };
        let cap_text = if cap_min == 0 {
            "None".to_string()
        } else {
            format!("{cap_min}m")
        };
        timing_card = timing_card.child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    text(cap_label)
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(
                            mini_step_btn(
                                "cw_ed_cap_dec",
                                "−",
                                "Decrease time cap".into(),
                                cap_min == 0
                                    || (blk.execution_mode != ExecutionMode::ForTime && cap_min <= 1),
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.cw_adjust_block_time_cap_min(block_idx, -1, tx);
                            }),
                        )
                        .child(
                            text(cap_text)
                                .font(mono(15.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .min_w(52.0)
                                .align(Align::Center),
                        )
                        .child(
                            mini_step_btn(
                                "cw_ed_cap_inc",
                                "+",
                                "Increase time cap".into(),
                                cap_min >= 60,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.cw_adjust_block_time_cap_min(block_idx, 1, tx);
                            }),
                        ),
                ),
        );
    }

    if blk.execution_mode == ExecutionMode::Interval {
        let work_sec = blk.work_interval_sec.unwrap_or(60);
        timing_card = timing_card.child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    text("WORK INTERVAL")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(
                            mini_step_btn(
                                "cw_ed_work_dec",
                                "−",
                                "Decrease work interval".into(),
                                work_sec <= 15,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.cw_adjust_block_work_interval(block_idx, -15, tx);
                            }),
                        )
                        .child(
                            text(format_mmss(work_sec as i64))
                                .font(mono(15.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .min_w(52.0)
                                .align(Align::Center),
                        )
                        .child(
                            mini_step_btn(
                                "cw_ed_work_inc",
                                "+",
                                "Increase work interval".into(),
                                work_sec >= 300,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.cw_adjust_block_work_interval(block_idx, 15, tx);
                            }),
                        ),
                ),
        );
    }

    if !matches!(blk.execution_mode, ExecutionMode::Emom | ExecutionMode::Amrap) {
        timing_card = timing_card.child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    text("REST BETWEEN SETS")
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    row()
                        .gap(8.0)
                        .items_center()
                        .child(
                            mini_step_btn(
                                "cw_ed_rest_dec",
                                "−",
                                "Decrease rest".into(),
                                blk.rest_between_sets_sec == 0,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.cw_adjust_block_rest(block_idx, -15, tx);
                            }),
                        )
                        .child(
                            text(format_mmss(blk.rest_between_sets_sec as i64))
                                .font(mono(15.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .min_w(52.0)
                                .align(Align::Center),
                        )
                        .child(
                            mini_step_btn(
                                "cw_ed_rest_inc",
                                "+",
                                "Increase rest".into(),
                                blk.rest_between_sets_sec >= 300,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.cw_adjust_block_rest(block_idx, 15, tx);
                            }),
                        ),
                ),
        );
    }

    scroll_body = scroll_body.child(timing_card);

    // Per-slot Exercise & Target Overrides
    for (s_idx, slot) in blk.slots.iter().enumerate() {
        let spec = s.catalog.get(&slot.exercise_id);
        let ex_name = spec
            .map(|e| e.name.as_str())
            .unwrap_or("Unknown exercise");
        let load_display = spec
            .map(|e| e.load_display)
            .unwrap_or(LoadDisplayMode::TotalLoad);
        let constraint = spec.and_then(|ex| {
            loc_eq.as_deref().and_then(|eq_list| {
                eq_list
                    .iter()
                    .find(|le| le.available && le.equipment_id == ex.primary_equipment)
                    .map(|le| &le.constraint)
            })
        });
        let ex_id_info = slot.exercise_id.clone();

        let mut slot_card = col()
            .key(format!("cw_ed_slot_{s_idx}"))
            .w_full()
            .px(12.0)
            .py(10.0)
            .gap(10.0)
            .radius(8.0)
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
                        text(if is_ss {
                            format!(
                                "{}{} · {ex_name}",
                                blk.group_label.as_deref().unwrap_or("A"),
                                s_idx + 1
                            )
                        } else {
                            ex_name.to_string()
                        })
                        .font(sans(15.0, 700.0))
                        .color(Color::srgb(if spec.is_none() {
                            STATE_FATIGUED
                        } else {
                            TEXT_PRIMARY
                        }))
                        .grow(1.0)
                        .min_w(0.0)
                        .wrap(),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .child(
                                keycap(format!("cw_slot_replace_{s_idx}"), "Replace", false, 40.0)
                                    .px(8.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.open_add_exercise_picker(
                                            AddExerciseTarget::CustomBuilderReplaceSlot(
                                                block_idx, s_idx,
                                            ),
                                            tx,
                                        );
                                    }),
                            )
                            .children(spec.is_some().then(|| {
                                keycap(format!("cw_slot_info_{s_idx}"), "Info", false, 40.0)
                                    .px(8.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.open_exercise_info(
                                            ex_id_info.clone(),
                                            None,
                                            None,
                                            InfoReturn::CustomBlockEditor { block_idx },
                                            tx,
                                        );
                                    })
                            })),
                    ),
            );

        // Load override (Auto vs Fixed)
        let has_w = slot.target_weight_lb.is_some();
        let unit = s.units.short_unit_label(spec);
        let load_val = slot.target_weight_lb.map(|total| {
            let disp = total_to_display_setting_opt(total, load_display, constraint);
            format!("{} {unit}", s.units.format_weight_value(disp))
        });

        let mut load_row = row()
            .w_full()
            .justify_between()
            .items_center()
            .gap(6.0)
            .child(
                mode_chip(
                    format!("cw_slot_w_toggle_{s_idx}"),
                    if has_w { "Load: Fixed" } else { "Load: Auto" },
                    has_w,
                )
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.cw_toggle_slot_weight_override(block_idx, s_idx, now_ms, tx);
                }),
            );
        if let Some(val) = load_val {
            load_row = load_row.child(
                row()
                    .gap(6.0)
                    .items_center()
                    .child(
                        mini_step_btn(
                            format!("cw_slot_w_dec_{s_idx}"),
                            "−",
                            "Decrease target load".into(),
                            false,
                        )
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.cw_adjust_slot_weight(block_idx, s_idx, -1, tx);
                        }),
                    )
                    .child(
                        text(val)
                            .font(mono(12.0, 700.0))
                            .color(Color::srgb(TEXT_PRIMARY))
                            .min_w(64.0)
                            .align(Align::Center),
                    )
                    .child(
                        mini_step_btn(
                            format!("cw_slot_w_inc_{s_idx}"),
                            "+",
                            "Increase target load".into(),
                            false,
                        )
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.cw_adjust_slot_weight(block_idx, s_idx, 1, tx);
                        }),
                    ),
            );
        }
        slot_card = slot_card.child(load_row);

        // Reps override (Auto vs Fixed range)
        let has_reps = slot.target_reps_min.is_some() || slot.target_reps_max.is_some();
        slot_card = slot_card.child(
            row()
                .w_full()
                .justify_between()
                .items_center()
                .gap(6.0)
                .child(
                    mode_chip(
                        format!("cw_slot_r_toggle_{s_idx}"),
                        if has_reps { "Reps: Custom" } else { "Reps: Auto" },
                        has_reps,
                    )
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.cw_toggle_slot_reps_override(block_idx, s_idx, tx);
                    }),
                )
                .children(has_reps.then(|| {
                    let lo = slot.target_reps_min.unwrap_or(8);
                    let hi = slot.target_reps_max.unwrap_or(12);
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(
                            mini_step_btn(
                                format!("cw_slot_r_dec_{s_idx}"),
                                "−",
                                "Decrease target reps".into(),
                                lo <= 1 && hi <= 1,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.cw_adjust_slot_reps(block_idx, s_idx, -1, -1, tx);
                            }),
                        )
                        .child(
                            text(format!("{lo}-{hi}"))
                                .font(mono(13.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .min_w(52.0)
                                .align(Align::Center),
                        )
                        .child(
                            mini_step_btn(
                                format!("cw_slot_r_inc_{s_idx}"),
                                "+",
                                "Increase target reps".into(),
                                hi >= 50,
                            )
                            .on_press(move |st: &mut State, tx: &mut Tx| {
                                st.cw_adjust_slot_reps(block_idx, s_idx, 1, 1, tx);
                            }),
                        )
                })),
        );

        // RIR selector pills (Auto | 0 | 1 | 2 | 3)
        let mut rir_row = row().w_full().gap(4.0).child(
            mode_chip(
                format!("cw_slot_rir_auto_{s_idx}"),
                "Auto",
                slot.target_rir.is_none(),
            )
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.cw_set_slot_rir(block_idx, s_idx, None, tx);
            }),
        );
        for rir in [0u8, 1, 2, 3] {
            let active = slot
                .target_rir
                .is_some_and(|v| (v - (rir as f32)).abs() < 0.05);
            let lbl: &'static str = match rir {
                0 => "0 RIR",
                1 => "1 RIR",
                2 => "2 RIR",
                _ => "3 RIR",
            };
            rir_row = rir_row.child(
                mode_chip(format!("cw_slot_rir_{s_idx}_{rir}"), lbl, active).on_press(
                    move |st: &mut State, tx: &mut Tx| {
                        st.cw_set_slot_rir(block_idx, s_idx, Some(rir as f32), tx);
                    },
                ),
            );
        }
        slot_card = slot_card.child(rir_row);

        scroll_body = scroll_body.child(slot_card);
    }

    // Reorder + Remove block row
    let order_and_remove = row()
        .w_full()
        .gap(6.0)
        .child(
            keycap("cw_ed_move_up", "Move Up", false, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(6.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    if block_idx > 0 {
                        st.cw_move_block(block_idx, -1, tx);
                    }
                }),
        )
        .child(
            keycap("cw_ed_move_down", "Move Down", false, 48.0)
                .grow(1.0)
                .min_w(0.0)
                .px(6.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    if block_idx + 1 < total_blocks {
                        st.cw_move_block(block_idx, 1, tx);
                    }
                }),
        )
        .child(
            el().key("cw_ed_remove_block")
                .role("button")
                .label("Remove block")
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
                    st.cw_remove_block(block_idx, tx);
                })
                .child(
                    text("Remove")
                        .font(sans(13.0, 700.0))
                        .color(Color::srgb(STATE_FATIGUED)),
                ),
        );

    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(scroll_body)
        .child(order_and_remove);

    modal_shell_with_close_label(
        "custom_block_editor_sheet",
        format!("Block {} Config", block_idx + 1),
        "Done",
        insets,
        body,
    )
}

pub(crate) fn confirm_delete_custom_workout_sheet(
    s: &State,
    workout_id: &str,
    now_ms: i64,
    insets: SafeInsets,
) -> El {
    let name = s
        .custom_workouts
        .iter()
        .find(|w| w.id == workout_id)
        .map(|w| w.name.as_str())
        .unwrap_or("this template");
    let del_id = workout_id.to_string();

    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            text(format!(
                "Delete \"{name}\"? Past logged workouts in History will stay intact."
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
                    keycap("cw_del_cancel_btn", "Cancel", false, 48.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.dismiss_current_overlay(tx);
                        }),
                )
                .child(
                    el().key("cw_del_confirm_btn")
                        .role("button")
                        .label("Confirm delete custom workout")
                        .focusable(true)
                        .grow(1.0)
                        .min_w(0.0)
                        .h(48.0)
                        .px(12.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_SLAB))
                        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
                        .center()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.cw_confirm_delete_workout(&del_id, now_ms, tx);
                        })
                        .child(
                            text("DELETE")
                                .font(mono(13.0, 700.0))
                                .color(Color::srgb(STATE_FATIGUED)),
                        ),
                ),
        );

    modal_shell_with_close_label(
        "confirm_delete_custom_workout_sheet",
        "Delete Template",
        "Back",
        insets,
        body,
    )
}

pub(crate) fn confirm_discard_custom_draft_sheet(insets: SafeInsets) -> El {
    let body = col()
        .w_full()
        .gap(12.0)
        .child(
            text("Discard unsaved changes to this custom workout?")
                .font(sans(14.0, 400.0))
                .color(Color::srgb(TEXT_PRIMARY))
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    keycap("cw_discard_keep_btn", "Keep Editing", false, 48.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.overlay = Overlay::CustomWorkoutBuilder;
                            tx.haptic(rune::Haptic::Selection);
                        }),
                )
                .child(
                    el().key("cw_discard_confirm_btn")
                        .role("button")
                        .label("Discard unsaved draft")
                        .focusable(true)
                        .grow(1.0)
                        .min_w(0.0)
                        .h(48.0)
                        .px(12.0)
                        .radius(6.0)
                        .fill(Color::srgb(BG_SLAB))
                        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(STATE_FATIGUED))
                        .center()
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.discard_custom_draft(tx);
                        })
                        .child(
                            text("DISCARD")
                                .font(mono(13.0, 700.0))
                                .color(Color::srgb(STATE_FATIGUED)),
                        ),
                ),
        );

    let _ = STATE_READY; // keep token import clean if needed later
    modal_shell_with_close_label(
        "confirm_discard_custom_draft_sheet",
        "Unsaved Changes",
        "Back",
        insets,
        body,
    )
}
