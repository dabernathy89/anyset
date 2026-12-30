//! Field Instrument Overlays — Mid-Screen Lookahead (with Complete Early),
//! Exercise Info Sheet (Warm Bone Faceplate + Cap Math + Last Time + RepDB Cues),
//! Mid-Block Swap Sheet, RIR Help, and Location Picker.

use anyset_domain::ExecutionMode;
use rune::{Color, Cx, El, ScrollSpec, Tx, col, el, row, text, text_input};

use crate::app::{Overlay, State, format_lb, short_unit_label};
use crate::seed::{EQUIPMENT_CATALOG, LocationPreset};
use crate::theme::{
    BG_RECESS, BG_SLAB, BORDER_HAIRLINE, KEYCAP_LIP, SAFETY_ORANGE, STATE_FATIGUED, STATE_READY,
    SUPERSET_VIOLET, TEXT_PRIMARY, TEXT_SECONDARY, bone_faceplate, header_keycap, keycap, mono,
    primary_cta, sans,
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
        Overlay::AddEquipment => Some(add_equipment_sheet(s, now_ms, insets)),
        Overlay::RirHelp => Some(rir_help_sheet(insets)),
        Overlay::Settings => Some(settings_sync_sheet(s, insets)),
        Overlay::Lookahead => Some(lookahead_sheet(s, now_ms, insets)),
        Overlay::Info {
            exercise_id,
            block_idx,
            slot_idx,
        } => Some(info_sheet(s, exercise_id, *block_idx, *slot_idx, insets)),
        Overlay::Swap {
            block_idx,
            slot_idx,
        } => Some(swap_sheet(s, *block_idx, *slot_idx, insets)),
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
                .child(close_overlay_btn()),
        )
        .child(content)
}

/// Compact edge-to-edge bottom sheet with tap-outside scrim dismiss and proper safe-area insets.
fn bottom_sheet(key: &'static str, title: impl Into<String>, insets: SafeInsets, content: El) -> El {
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
                        .pb(8.0)
                        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
                        .child(
                            text(title.into())
                                .font(sans(18.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY)),
                        )
                        .child(close_overlay_btn()),
                )
                .child(content),
        )
}

/// Mid-screen Lookahead sheet leaving the top session bar AND bottom main CTA live underneath.
fn lookahead_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
    let Some(active) = &s.active else {
        return el();
    };
    let cur_blk = active.blocks.get(active.block_idx);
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
        .grow(1.0)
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

    let complete_early_btn = keycap(
        "complete_early_btn",
        format!("Complete {cur_title} early ({logged_n} of {total_m} logged)"),
        false,
        48.0,
    )
    .w_full()
    .on_press(move |st: &mut State, tx: &mut Tx| st.complete_current_block_early(now_ms, tx));

    el().key("lookahead_sheet")
        .on_escape(|st: &mut State, tx: &mut Tx| {
            st.overlay = Overlay::None;
            tx.haptic(rune::Haptic::Selection);
        })
        .pin(
            Some(12.0 + insets.left),
            Some(56.0 + insets.top),
            Some(12.0 + insets.right),
            Some(136.0 + insets.bottom),
        )
        .px(14.0)
        .py(14.0)
        .radius(10.0)
        .fill(Color::srgb(BG_SLAB))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(SAFETY_ORANGE))
        .child(
            col()
                .w_full()
                .h_full()
                .min_h(0.0)
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            text("UP NEXT QUEUE")
                                .font(mono(14.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY)),
                        )
                        .child(close_overlay_btn()),
                )
                .child(queue)
                .child(complete_early_btn),
        )
}

fn info_sheet(s: &State, exercise_id: &str, block_idx: usize, slot_idx: usize, insets: SafeInsets) -> El {
    let spec = s.catalog.get(exercise_id);
    let name = spec.map(|e| e.name.as_str()).unwrap_or(exercise_id);
    let muscles_str = spec
        .map(|e| {
            e.muscles
                .iter()
                .map(|m| {
                    format!(
                        "{:?}{}",
                        m.muscle,
                        if m.weight >= 0.99 { "" } else { " (sec)" }
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_else(|| "Primary muscles".into());

    let prescribed = s
        .active
        .as_ref()
        .and_then(|a| a.blocks.get(block_idx))
        .and_then(|b| b.slots.get(slot_idx))
        .or_else(|| {
            s.plan
                .blocks
                .get(block_idx)
                .and_then(|b| b.exercises.get(slot_idx))
        });

    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default())
        .child(bone_faceplate(
            name,
            format!("MUSCLES: {muscles_str}"),
        ));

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
                    .color(Color::srgb(TEXT_PRIMARY)),
                );
            if let Some(band_lb) = p.suggested_band_boost_lb {
                cap_box = cap_box.child(
                    text(format!(
                        "Band boost option: add your {} lb resistance band across your back.",
                        format_lb(band_lb)
                    ))
                    .font(mono(12.0, 600.0))
                    .color(Color::srgb(STATE_READY)),
                );
            }
            body = body.child(cap_box);
        }
    }

    // Last-session history
    let last_sets = s.last_session_sets(exercise_id);
    if !last_sets.is_empty() {
        let hist_str = last_sets
            .iter()
            .filter_map(|ws| {
                Some(format!(
                    "{}×{}",
                    format_lb(ws.actual_weight_lb?),
                    ws.actual_reps?
                ))
            })
            .collect::<Vec<_>>()
            .join("  ·  ");
        body = body.child(
            col()
                .w_full()
                .px(10.0)
                .py(10.0)
                .gap(4.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .child(
                    text("LAST TIME (TOTAL LOAD)")
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    text(hist_str)
                        .font(mono(13.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                ),
        );
    }

    // RepDB Form Cues & Tips
    if let Some(sp) = spec {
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

    body = body.child(
        text("Exercise data by RepDB (repdb.co)")
            .font(mono(11.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY)),
    );

    modal_shell("info_sheet", "Exercise Info", insets, body)
}

fn swap_sheet(s: &State, block_idx: usize, slot_idx: usize, insets: SafeInsets) -> El {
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
                .color(Color::srgb(TEXT_SECONDARY)),
        );

    if candidates.is_empty() {
        list = list.child(
            text("No other same-pattern exercises available with your current location equipment.")
                .font(sans(14.0, 500.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        );
    } else {
        for (idx, cand) in candidates.into_iter().enumerate() {
            let ex_id = cand.exercise_id.clone();
            let spec = s.catalog.get(&ex_id);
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

            list = list.child(
                row()
                    .key(format!("swap_cand_{idx}"))
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(8.0)
                    .radius(6.0)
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
                        keycap(format!("swap_pick_{idx}"), "Use", false, 40.0).on_press(
                            move |st: &mut State, tx: &mut Tx| {
                                st.apply_swap(block_idx, slot_idx, &ex_id, tx);
                            },
                        ),
                    ),
            );
        }
    }

    modal_shell("swap_sheet", "Swap Exercise", insets, list)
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
                .color(Color::srgb(TEXT_SECONDARY)),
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

fn add_equipment_sheet(s: &State, now_ms: i64, insets: SafeInsets) -> El {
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
        list = list.child(
            row()
                .key(format!("add_eq_row_{eq_id}"))
                .w_full()
                .px(10.0)
                .py(10.0)
                .gap(8.0)
                .radius(6.0)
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

fn settings_sync_sheet(s: &State, insets: SafeInsets) -> El {
    let pending = s.pending_outbox_count();
    let seq = s.last_synced_seq();
    let endpoint = if s.sync_config.is_configured() {
        s.sync_config.base_url.clone()
    } else {
        "Not configured (local-first offline mode)".to_string()
    };

    let status_line = match &s.sync_status {
        crate::app::SyncStatus::Idle => format!("Ready · {pending} ops queued · seq #{seq}"),
        crate::app::SyncStatus::Syncing => "Syncing outbox with Cloudflare UserLiftingDO…".into(),
        crate::app::SyncStatus::Synced { pushed, pulled, seq } => {
            format!("Synced ✓ · pushed {pushed}, pulled {pulled} · seq #{seq}")
        }
        crate::app::SyncStatus::Error(msg) => format!("Sync note: {msg}"),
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
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(format!("Pending outbox: {pending} ops · Last seq: #{seq}"))
                        .font(mono(12.0, 500.0))
                        .color(Color::srgb(STATE_READY)),
                ),
        )
        .child(
            col()
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(4.0)
                .radius(6.0)
                .fill(Color::srgb(BG_RECESS))
                .child(
                    text("CLOUDFLARE WORKER / DO SYNC")
                        .font(mono(11.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    text(format!("Endpoint: {endpoint}"))
                        .font(mono(12.0, 600.0))
                        .color(Color::srgb(TEXT_PRIMARY)),
                )
                .child(
                    text(format!("User ID: {}", s.sync_config.user_id))
                        .font(mono(12.0, 500.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                )
                .child(
                    text(status_line)
                        .font(sans(13.0, 500.0))
                        .color(Color::srgb(SAFETY_ORANGE)),
                ),
        )
        .child(
            keycap("settings_sync_now_btn", "SYNC OUTBOX NOW", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| st.trigger_sync(tx)),
        )
        .child(
            keycap("settings_export_openset_btn", "SHARE LATEST OPENSET v1 JSON", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.share_openset_json("settings_export_openset_btn", tx);
                }),
        );

    if let Some(fb) = &s.share_feedback {
        body = body.child(
            text(fb.clone())
                .font(mono(12.0, 500.0))
                .color(Color::srgb(STATE_READY)),
        );
    }

    body = body.child(
        text("Exercise data by RepDB (repdb.co) · OpenSet v1 compatible")
            .font(mono(11.0, 400.0))
            .color(Color::srgb(TEXT_SECONDARY)),
    );

    modal_shell("settings_sync_sheet", "Sync & Export", insets, body)
}
