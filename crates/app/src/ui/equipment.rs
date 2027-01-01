//! Per-Location Equipment & Gyms Manager — unlimited custom locations,
//! scannable equipment rows opening the dedicated full-screen Typed Equipment Editor.

use rune::{Color, Cx, El, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};

use crate::app::{
    EquipmentFilterCategory, Overlay, State, equipment_constraint_summary, equipment_label,
    matches_equipment_filter,
};
use crate::assets::equipment_fallback_code;
use crate::theme::{
    BG_CANVAS, BG_KEYCAP, BG_KEYCAP_PRESSED, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, KEYCAP_LIP,
    SAFETY_ORANGE, TEXT_PRIMARY, TEXT_SECONDARY, header_keycap, keycap, mono, primary_cta, sans,
    thumbnail_faceplate,
};

pub fn equipment_search_bar(
    edit: &TextEdit,
    input_key: &'static str,
    clear_key: &'static str,
    is_add_modal: bool,
) -> El {
    let mut bar = row()
        .w_full()
        .h(48.0)
        .pl(12.0)
        .pr(if edit.text.is_empty() { 12.0 } else { 4.0 })
        .gap(6.0)
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .items_center()
        .child(
            text_input(edit, sans(14.0, 500.0))
                .key(input_key)
                .label(if is_add_modal {
                    "Search equipment to add"
                } else {
                    "Search equipment"
                })
                .grow(1.0)
                .min_w(0.0)
                .single_line()
                .placeholder("Search equipment…", Color::srgb(TEXT_SECONDARY))
                .color(Color::srgb(TEXT_PRIMARY))
                .on_edit(move |st: &mut State| {
                    if is_add_modal {
                        &mut st.add_eq_search
                    } else {
                        &mut st.eq_search
                    }
                }),
        );

    if !edit.text.is_empty() {
        bar = bar.child(
            el().key(clear_key)
                .role("button")
                .label("Clear search")
                .focusable(true)
                .w(40.0)
                .h(40.0)
                .radius(6.0)
                .center()
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    if is_add_modal {
                        st.clear_add_eq_search(tx);
                    } else {
                        st.clear_eq_search(tx);
                    }
                })
                .child(
                    text("×")
                        .font(mono(18.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
                ),
        );
    }

    bar
}

pub fn category_filter_grid(
    selected: EquipmentFilterCategory,
    key_prefix: &'static str,
    is_add_modal: bool,
) -> El {
    let build_row = |cats: &[EquipmentFilterCategory]| -> El {
        let mut r = row().w_full().gap(6.0).items_center();
        for &cat in cats {
            let active = selected == cat;
            let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
            let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
            let bottom_lip = if active { 1.0 } else { 3.0 };
            let fg = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };
            let key = format!("{key_prefix}_{}", cat.key_suffix());
            r = r.child(
                el().key(key)
                    .role("button")
                    .label(cat.label())
                    .focusable(true)
                    .grow(1.0)
                    .min_w(0.0)
                    .h(44.0)
                    .px(4.0)
                    .radius(6.0)
                    .fill(Color::srgb(fill))
                    .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
                    .center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        if is_add_modal {
                            st.set_add_eq_category(cat, tx);
                        } else {
                            st.set_eq_category(cat, tx);
                        }
                    })
                    .child(
                        text(cat.label())
                            .font(sans(12.0, 700.0))
                            .color(Color::srgb(fg)),
                    ),
            );
        }
        r
    };

    col()
        .w_full()
        .gap(6.0)
        .child(build_row(&EquipmentFilterCategory::ALL[0..3]))
        .child(build_row(&EquipmentFilterCategory::ALL[3..6]))
}

pub fn equipment_screen(s: &State, cx: &mut Cx<State>) -> El {
    let now_ms = cx.unix_ms();
    let scale = cx.env().scale;
    let loc_name = s
        .active_location()
        .map(|l| l.name.as_str())
        .unwrap_or("Location");

    let top_bar = row()
        .w_full()
        .h(48.0)
        .justify_between()
        .items_center()
        .gap(6.0)
        .pb(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            header_keycap("eq_back_btn", "← Today").on_press(move |st: &mut State, tx: &mut Tx| {
                st.close_equipment_manager(now_ms, tx);
            }),
        )
        .child(
            header_keycap("eq_manage_locs_btn", format!("{loc_name} ▾")).on_press(
                |st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::LocationPicker;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                },
            ),
        )
        .child(
            row()
                .gap(6.0)
                .child(header_keycap("eq_scan_btn", "Scan").on_press(
                    |st: &mut State, tx: &mut Tx| {
                        st.overlay = Overlay::VisionScan;
                        tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                    },
                ))
                .child(header_keycap("eq_add_gear_btn", "+ Gear").on_press(
                    |st: &mut State, tx: &mut Tx| {
                        st.overlay = Overlay::AddEquipment;
                        tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                    },
                )),
        );

    // Horizontally scrollable location bar (scales cleanly to unlimited locations + "+ New")
    let mut loc_strip = row()
        .key("eq_loc_strip")
        .w_full()
        .h(44.0)
        .gap(6.0)
        .items_center()
        .scroll_x();

    for loc in &s.locations {
        let id = loc.id.clone();
        let active = loc.id == s.active_location_id;
        loc_strip = loc_strip.child(
            keycap(format!("eq_loc_{}", loc.id), loc.name.clone(), active, 40.0).on_press(
                move |st: &mut State, tx: &mut Tx| {
                    st.select_location(&id, now_ms, tx);
                },
            ),
        );
    }
    loc_strip = loc_strip.child(
        keycap("eq_new_loc_btn", "+ New Gym", false, 40.0).on_press(
            |st: &mut State, tx: &mut Tx| {
                st.overlay = Overlay::NewLocation;
                tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
            },
        ),
    );

    let total_count = s.location_equipment.len();
    let available_count = s.location_equipment.iter().filter(|e| e.available).count();
    let filtered_equipment: Vec<_> = s
        .location_equipment
        .iter()
        .filter(|eq| {
            let title = equipment_label(&eq.equipment_id);
            matches_equipment_filter(
                &eq.equipment_id,
                title,
                eq.notes.as_deref(),
                &s.eq_search.text,
                s.eq_category,
            )
        })
        .collect();
    let filtered_count = filtered_equipment.len();

    let filter_header = col()
        .w_full()
        .gap(8.0)
        .child(equipment_search_bar(
            &s.eq_search,
            "eq_search_input",
            "eq_search_clear",
            false,
        ))
        .child(category_filter_grid(s.eq_category, "eq_cat", false))
        .child(
            text(format!(
                "{available_count} of {total_count} on · Showing {filtered_count} · Tap any row to edit"
            ))
            .font(mono(11.0, 600.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        );

    let mut list = col()
        .key("eq_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .scroll(ScrollSpec::default());

    if s.location_equipment.is_empty() {
        list = list.child(
            col()
                .w_full()
                .px(14.0)
                .py(18.0)
                .gap(10.0)
                .radius(8.0)
                .fill(Color::srgb(BG_SLAB))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                .child(
                    text(format!("No equipment added to {loc_name} yet."))
                        .font(sans(16.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                )
                .child(
                    text("Add dumbbells, barbells, cable stacks, weighted bands, or cardio & conditioning stations — Anyset will adapt every workout to what is here.")
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                )
                .child(
                    keycap("eq_empty_scan_btn", "Scan Gym Photos (Gemini Decision 2)", false, 48.0)
                        .w_full()
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.overlay = Overlay::VisionScan;
                            tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                        }),
                )
                .child(
                    primary_cta("eq_empty_add_btn", "+ ADD EQUIPMENT", false).on_press(
                        |st: &mut State, tx: &mut Tx| {
                            st.overlay = Overlay::AddEquipment;
                            tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                        },
                    ),
                ),
        );
    } else if filtered_equipment.is_empty() {
        let query = s.eq_search.text.trim();
        let empty_title = if !query.is_empty() {
            format!("No equipment matches \"{query}\"")
        } else {
            format!("No equipment in {}", s.eq_category.label())
        };
        let empty_hint = if !query.is_empty() && s.eq_category != EquipmentFilterCategory::All {
            format!(
                "Try clearing the \"{}\" filter or searching all equipment.",
                s.eq_category.label()
            )
        } else {
            "Clear filters to see everything in this gym, or add new equipment.".to_string()
        };
        list = list.child(
            col()
                .key("eq_filter_empty")
                .w_full()
                .px(14.0)
                .py(18.0)
                .gap(10.0)
                .radius(8.0)
                .fill(Color::srgb(BG_SLAB))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
                .child(
                    text(empty_title)
                        .font(sans(16.0, 700.0))
                        .color(Color::srgb(TEXT_PRIMARY))
                        .wrap(),
                )
                .child(
                    text(empty_hint)
                        .font(sans(13.0, 400.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                )
                .child(
                    keycap("eq_clear_filters_btn", "Clear Filters", false, 48.0)
                        .w_full()
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.clear_eq_filters(tx);
                        }),
                )
                .child(
                    keycap("eq_empty_filter_add_btn", "+ Add Equipment", false, 48.0)
                        .w_full()
                        .on_press(|st: &mut State, tx: &mut Tx| {
                            st.overlay = Overlay::AddEquipment;
                            tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                        }),
                ),
        );
    }

    for eq in filtered_equipment {
        let eq_id_edit = eq.equipment_id.clone();
        let eq_id_toggle = eq.equipment_id.clone();
        let title = equipment_label(&eq.equipment_id);
        let summary = if eq.available {
            equipment_constraint_summary(eq, s.units)
        } else {
            format!("Off · {}", equipment_constraint_summary(eq, s.units))
        };
        let eq_icon = s.assets.equipment_image(&eq.equipment_id, 48.0, scale);

        let toggle_fill = if eq.available {
            BG_KEYCAP_PRESSED
        } else {
            BG_KEYCAP
        };
        let toggle_border = if eq.available {
            SAFETY_ORANGE
        } else {
            KEYCAP_LIP
        };
        let toggle_lip = if eq.available { 1.0 } else { 3.0 };
        let toggle_fg = if eq.available {
            SAFETY_ORANGE
        } else {
            TEXT_SECONDARY
        };

        let eq_row = row()
            .key(format!("eq_card_{}", eq.equipment_id))
            .w_full()
            .min_h(68.0)
            .px(10.0)
            .py(10.0)
            .gap(8.0)
            .radius(8.0)
            .fill(Color::srgb(BG_SLAB))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
            .items_center()
            .child(
                row()
                    .key(format!("eq_edit_{}", eq.equipment_id))
                    .role("button")
                    .label(format!("Edit {title}: {summary}"))
                    .focusable(true)
                    .grow(1.0)
                    .min_w(0.0)
                    .min_h(48.0)
                    .gap(10.0)
                    .items_center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.open_equipment_editor(&eq_id_edit, tx);
                    })
                    .child(thumbnail_faceplate(
                        format!("eq_icon_{}", eq.equipment_id),
                        eq_icon.as_ref(),
                        equipment_fallback_code(&eq.equipment_id),
                        format!("{title} icon"),
                        48.0,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(title)
                                    .font(sans(15.5, 700.0))
                                    .color(Color::srgb(if eq.available {
                                        TEXT_PRIMARY
                                    } else {
                                        TEXT_SECONDARY
                                    }))
                                    .wrap(),
                            )
                            .child(
                                text(summary)
                                    .font(mono(11.5, 500.0))
                                    .color(Color::srgb(TEXT_SECONDARY))
                                    .wrap(),
                            ),
                    )
                    .child(
                        text("›")
                            .font(mono(20.0, 700.0))
                            .color(Color::srgb(TEXT_SECONDARY)),
                    ),
            )
            .child(
                el().key(format!("eq_toggle_{}", eq.equipment_id))
                    .role("button")
                    .label(format!(
                        "Turn {title} {}",
                        if eq.available { "off" } else { "on" }
                    ))
                    .focusable(true)
                    .w(54.0)
                    .h(48.0)
                    .radius(6.0)
                    .fill(Color::srgb(toggle_fill))
                    .border_sides([1.0, 1.0, toggle_lip, 1.0], Color::srgb(toggle_border))
                    .center()
                    .on_press(move |st: &mut State, tx: &mut Tx| {
                        st.toggle_equipment(&eq_id_toggle, now_ms, tx);
                    })
                    .child(
                        text(if eq.available { "On" } else { "Off" })
                            .font(sans(13.0, 700.0))
                            .color(Color::srgb(toggle_fg)),
                    ),
            );

        list = list.child(eq_row);
    }

    // Persistent "+ Add Equipment" button at bottom of list when non-empty
    if !s.location_equipment.is_empty() {
        list = list.child(
            keycap("eq_bottom_add_btn", "+ Add Equipment to This Gym", false, 48.0)
                .w_full()
                .on_press(|st: &mut State, tx: &mut Tx| {
                    st.overlay = Overlay::AddEquipment;
                    tx.haptic(rune::Haptic::Impact(rune::ImpactStrength::Light));
                }),
        );
    }

    col()
        .key("equipment_screen")
        .on_escape(move |st: &mut State, tx: &mut Tx| {
            st.close_equipment_manager(now_ms, tx);
        })
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(top_bar)
        .child(loc_strip)
        .child(filter_header)
        .child(list)
}
