//! Per-Location Equipment & Gyms Manager — unlimited custom locations,
//! add/remove equipment, typed load caps, and independent weighted-band settings.

use anyset_domain::EquipmentConstraint;
use rune::{Color, Cx, El, ScrollSpec, TextEdit, Tx, col, el, icon, row, text, text_input};

use crate::app::{
    EquipmentFilterCategory, Overlay, State, equipment_label, format_lb, matches_equipment_filter,
};
use crate::assets::equipment_fallback_code;
use crate::theme::{
    BG_CANVAS, BG_KEYCAP, BG_KEYCAP_PRESSED, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, ICON_EDIT,
    KEYCAP_LIP, SAFETY_ORANGE, STATE_FATIGUED, STATE_READY, TEXT_PRIMARY, TEXT_SECONDARY,
    header_keycap, keycap, mono, primary_cta, sans, thumbnail_faceplate,
};

fn preset_key_slug(v: f32) -> String {
    format_lb(v).replace('.', "_")
}

fn step_chip(
    key: impl Into<String>,
    label: impl Into<String>,
    active: bool,
) -> El {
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
        .h(42.0)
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

fn custom_step_chip(
    key: impl Into<String>,
    custom_value_lb: Option<f32>,
) -> El {
    let key_s = key.into();
    let active = custom_value_lb.is_some();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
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
            .gap(5.0)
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
        .h(42.0)
        .min_w(0.0)
        .px(6.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(inner)
}

fn editable_pin_keycap(key: impl Into<String>, label: impl Into<String>, active: bool) -> El {
    let key_s = key.into();
    let label_s = label.into();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
    let fg = if active { SAFETY_ORANGE } else { TEXT_PRIMARY };

    el().key(key_s)
        .role("button")
        .label(format!("Edit {label_s}"))
        .focusable(true)
        .h(40.0)
        .min_w(0.0)
        .px(10.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(
            row()
                .items_center()
                .gap(6.0)
                .child(
                    text(label_s)
                        .font(sans(13.0, 700.0))
                        .color(Color::srgb(fg)),
                )
                .child(icon(&ICON_EDIT, 12.0).color(Color::srgb(fg))),
        )
}

fn increment_control_block(
    eq_id: &str,
    section_label: &str,
    presets: &[f32],
    current_step: f32,
    is_discrete_list: bool,
    now_ms: i64,
) -> El {
    let matches_preset = !is_discrete_list
        && presets
            .iter()
            .any(|&p| (p - current_step).abs() < 0.01);

    let mut chips = row().w_full().gap(6.0).items_center();
    for &p in presets {
        let active = !is_discrete_list && (p - current_step).abs() < 0.01;
        let id_owned = eq_id.to_string();
        let slug = preset_key_slug(p);
        chips = chips.child(
            step_chip(format!("inc_preset_{eq_id}_{slug}"), format_lb(p), active)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_equipment_increment(&id_owned, p, now_ms, tx);
                }),
        );
    }

    let custom_val = (!is_discrete_list && !matches_preset).then_some(current_step);
    let id_custom = eq_id.to_string();
    chips = chips.child(
        custom_step_chip(format!("inc_custom_{eq_id}"), custom_val)
            .grow(1.9)
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.open_increment_editor(&id_custom, tx);
            }),
    );

    col()
        .w_full()
        .gap(4.0)
        .child(
            text(section_label.to_string())
                .font(mono(11.0, 600.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(chips)
}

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
                "{available_count} of {total_count} on · Showing {filtered_count}"
            ))
            .font(mono(11.0, 600.0))
            .color(Color::srgb(TEXT_SECONDARY)),
        );

    let mut list = col()
        .key("eq_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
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
        let eq_id = eq.equipment_id.clone();
        let eq_id_rm = eq_id.clone();
        let eq_id_dec = eq_id.clone();
        let eq_id_inc = eq_id.clone();
        let eq_id_aux = eq_id.clone();
        let title = equipment_label(&eq.equipment_id);

        let subtitle = eq.notes.clone().unwrap_or_else(|| {
            eq.constraint.load_model_tag().replace('_', " ")
        });
        let eq_icon = s.assets.equipment_image(&eq.equipment_id, 44.0, scale);

        let mut card = col()
            .key(format!("eq_card_{}", eq.equipment_id))
            .w_full()
            .px(12.0)
            .py(12.0)
            .gap(8.0)
            .radius(8.0)
            .fill(Color::srgb(BG_SLAB))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .items_center()
                    .gap(8.0)
                    .child(thumbnail_faceplate(
                        format!("eq_icon_{}", eq.equipment_id),
                        eq_icon.as_ref(),
                        equipment_fallback_code(&eq.equipment_id),
                        format!("{title} icon"),
                        44.0,
                    ))
                    .child(
                        // grow(1.0) + min_w(0.0) + wrap() guarantees zero horizontal clipping
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(title)
                                    .font(sans(16.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY))
                                    .wrap(),
                            )
                            .child(
                                text(subtitle)
                                    .font(sans(12.0, 400.0))
                                    .color(Color::srgb(TEXT_SECONDARY))
                                    .wrap(),
                            ),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .child(
                                keycap(
                                    format!("eq_toggle_{}", eq.equipment_id),
                                    if eq.available { "On" } else { "Off" },
                                    eq.available,
                                    36.0,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.toggle_equipment(&eq_id, now_ms, tx);
                                }),
                            )
                            .child(
                                el().key(format!("eq_remove_{}", eq.equipment_id))
                                    .role("button")
                                    .label(format!("Remove {title}"))
                                    .focusable(true)
                                    .h(36.0)
                                    .px(10.0)
                                    .radius(6.0)
                                    .fill(Color::srgb(BG_RECESS))
                                    .border_sides([1.0, 1.0, 2.0, 1.0], Color::srgb(KEYCAP_LIP))
                                    .center()
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.remove_equipment_from_location(&eq_id_rm, now_ms, tx);
                                    })
                                    .child(
                                        text("×")
                                            .font(mono(16.0, 700.0))
                                            .color(Color::srgb(STATE_FATIGUED)),
                                    ),
                            ),
                    ),
            );

        // Specialized typed controls per load model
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
                let cap_summary = if let Some(list) = discrete_lb.as_ref().filter(|l| !l.is_empty())
                {
                    let joined = list
                        .iter()
                        .map(|w| format_lb(*w))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    format!("{joined} lb · discrete list")
                } else if *per_hand {
                    format!(
                        "{}–{} lb each ({} lb pair) · {} lb step",
                        format_lb(*min_lb),
                        format_lb(*max_lb),
                        format_lb(*max_lb * 2.0),
                        format_lb(step)
                    )
                } else {
                    format!(
                        "{}–{} lb · {} lb step",
                        format_lb(*min_lb),
                        format_lb(*max_lb),
                        format_lb(step)
                    )
                };
                card = card
                    .child(
                        text(cap_summary)
                            .font(mono(12.0, 700.0))
                            .color(Color::srgb(SAFETY_ORANGE))
                            .wrap(),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                keycap(
                                    format!("cap_dec_{}", eq.equipment_id),
                                    format!("−{} lb", format_lb(step)),
                                    false,
                                    44.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_cap(&eq_id_dec, -step, now_ms, tx);
                                }),
                            )
                            .child(
                                el().grow(1.3)
                                    .min_w(0.0)
                                    .h(44.0)
                                    .px(6.0)
                                    .radius(6.0)
                                    .fill(Color::srgb(BG_RECESS))
                                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                                    .center()
                                    .child(
                                        text(format!(
                                            "MAX {} lb{}",
                                            format_lb(*max_lb),
                                            if *per_hand { " ea" } else { "" }
                                        ))
                                        .font(mono(13.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    format!("cap_inc_{}", eq.equipment_id),
                                    format!("+{} lb", format_lb(step)),
                                    false,
                                    44.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_cap(&eq_id_inc, step, now_ms, tx);
                                }),
                            ),
                    )
                    .child(increment_control_block(
                        &eq.equipment_id,
                        if *per_hand {
                            "INCREMENT PER HAND (LB)"
                        } else {
                            "WEIGHT INCREMENT (LB)"
                        },
                        &[1.0, 2.5, 5.0, 10.0],
                        step,
                        is_discrete,
                        now_ms,
                    ));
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
                let ratio_label = match pulley_ratio {
                    anyset_domain::PulleyRatio::OneToOne => "Pulley: 1:1",
                    anyset_domain::PulleyRatio::TwoToOne => "Pulley: 2:1 (half)",
                };
                let pin_summary = match add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0) {
                    Some(pin) => format!("+{} lb pin", format_lb(pin)),
                    None => "no pin".to_string(),
                };
                let pin_btn_label = match add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0) {
                    Some(pin) => format!("Pin: +{} lb", format_lb(pin)),
                    None => "Pin: None".to_string(),
                };
                let eq_id_pin = eq.equipment_id.clone();
                card = card
                    .child(
                        text(format!(
                            "Stack {}–{} lb · {} lb step · {pin_summary}",
                            format_lb(*min_lb),
                            format_lb(*max_lb),
                            format_lb(step),
                        ))
                        .font(mono(12.0, 500.0))
                        .color(Color::srgb(STATE_READY))
                        .wrap(),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                keycap(
                                    format!("stack_dec_{}", eq.equipment_id),
                                    format!("−{} lb", format_lb(step)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_stack_cap(&eq_id_dec, -step, now_ms, tx);
                                }),
                            )
                            .child(
                                el().grow(1.2)
                                    .min_w(0.0)
                                    .h(40.0)
                                    .px(6.0)
                                    .radius(6.0)
                                    .fill(Color::srgb(BG_RECESS))
                                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                                    .center()
                                    .child(
                                        text(format!("MAX {} lb", format_lb(*max_lb)))
                                            .font(mono(13.0, 700.0))
                                            .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    format!("stack_inc_{}", eq.equipment_id),
                                    format!("+{} lb", format_lb(step)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_stack_cap(&eq_id_inc, step, now_ms, tx);
                                }),
                            ),
                    )
                    .child(increment_control_block(
                        &eq.equipment_id,
                        "STACK STEP (LB)",
                        &[5.0, 10.0, 15.0, 20.0],
                        step,
                        false,
                        now_ms,
                    ))
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                keycap(
                                    format!("stack_pulley_{}", eq.equipment_id),
                                    ratio_label,
                                    *pulley_ratio == anyset_domain::PulleyRatio::TwoToOne,
                                    40.0,
                                )
                                .grow(1.3)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.toggle_stack_pulley(&eq_id_aux, now_ms, tx);
                                }),
                            )
                            .child(
                                editable_pin_keycap(
                                    format!("stack_pin_{}", eq.equipment_id),
                                    pin_btn_label,
                                    add_on_pin_lb.is_some_and(|p| p > 0.0),
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.open_increment_editor(&eq_id_pin, tx);
                                }),
                            ),
                    );
            }
            EquipmentConstraint::PlateLoaded {
                bar_weight_lb,
                max_total_lb,
                smallest_plate_pair_lb,
                ..
            } => {
                let max_lb = max_total_lb.unwrap_or(405.0);
                let step = if smallest_plate_pair_lb.is_finite() && *smallest_plate_pair_lb > 0.0 {
                    *smallest_plate_pair_lb
                } else {
                    5.0
                };
                let max_delta = step.max(25.0);
                card = card
                    .child(
                        text(format!(
                            "Bar {} lb · Max {} lb · {} lb step ({}/side)",
                            format_lb(*bar_weight_lb),
                            format_lb(max_lb),
                            format_lb(step),
                            format_lb(step / 2.0),
                        ))
                        .font(mono(12.0, 500.0))
                        .color(Color::srgb(TEXT_SECONDARY))
                        .wrap(),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                keycap(
                                    format!("plate_dec_{}", eq.equipment_id),
                                    format!("−{} lb", format_lb(max_delta)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_plate_max(&eq_id_dec, -max_delta, now_ms, tx);
                                }),
                            )
                            .child(
                                el().grow(1.2)
                                    .min_w(0.0)
                                    .h(40.0)
                                    .radius(6.0)
                                    .fill(Color::srgb(BG_RECESS))
                                    .center()
                                    .child(
                                        text(format!("MAX {} lb", format_lb(max_lb)))
                                            .font(mono(13.0, 700.0))
                                            .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    format!("plate_inc_{}", eq.equipment_id),
                                    format!("+{} lb", format_lb(max_delta)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_plate_max(&eq_id_inc, max_delta, now_ms, tx);
                                }),
                            ),
                    )
                    .child(increment_control_block(
                        &eq.equipment_id,
                        "MIN JUMP — BOTH SIDES (LB)",
                        &[1.0, 2.5, 5.0, 10.0],
                        step,
                        false,
                        now_ms,
                    ));
            }
            EquipmentConstraint::ResistanceBands {
                bands,
                allow_stacking,
                uses,
            } => {
                let max_stack = eq.constraint.max_setting_lb().unwrap_or(0.0);
                card = card.child(
                    text(format!(
                        "{} bands · Max stack {} lb",
                        bands.len(),
                        format_lb(max_stack)
                    ))
                    .font(mono(12.0, 700.0))
                    .color(Color::srgb(STATE_READY))
                    .wrap(),
                );

                for b in bands {
                    let b_id = b.id.clone();
                    let range_txt = match (b.min_lb, b.max_lb) {
                        (Some(lo), Some(hi)) => format!(" ({}–{} lb)", format_lb(lo), format_lb(hi)),
                        _ => String::new(),
                    };
                    let color_txt = b
                        .color_tag
                        .as_ref()
                        .map(|c| format!(" · {c}"))
                        .unwrap_or_default();
                    card = card.child(
                        row()
                            .key(format!("band_row_{}", b.id))
                            .w_full()
                            .px(10.0)
                            .py(8.0)
                            .gap(8.0)
                            .radius(6.0)
                            .fill(Color::srgb(BG_RECESS))
                            .justify_between()
                            .items_center()
                            .child(
                                text(format!(
                                    "{} lb{range_txt}{color_txt}",
                                    format_lb(b.effective_lb)
                                ))
                                .font(mono(13.0, 700.0))
                                .color(Color::srgb(TEXT_PRIMARY))
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap(),
                            )
                            .child(
                                keycap(format!("band_rm_{}", b.id), "Remove", false, 34.0).on_press(
                                    move |st: &mut State, tx: &mut Tx| {
                                        st.remove_weighted_band(&b_id, now_ms, tx);
                                    },
                                ),
                            ),
                    );
                }

                // Add new weighted band row
                card = card
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                keycap("band_new_dec", "−5", false, 42.0).on_press(
                                    |st: &mut State, tx: &mut Tx| st.adjust_new_band_lb(-5, tx),
                                ),
                            )
                            .child(
                                el().grow(1.0)
                                    .min_w(0.0)
                                    .h(42.0)
                                    .radius(6.0)
                                    .fill(Color::srgb(BG_RECESS))
                                    .center()
                                    .child(
                                        text(format!("{} lb band", s.new_band_lb))
                                            .font(mono(13.0, 700.0))
                                            .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap("band_new_inc", "+5", false, 42.0).on_press(
                                    |st: &mut State, tx: &mut Tx| st.adjust_new_band_lb(5, tx),
                                ),
                            )
                            .child(
                                keycap("band_add_btn", "+ Add", false, 42.0).on_press(
                                    move |st: &mut State, tx: &mut Tx| {
                                        st.add_weighted_band(now_ms, tx);
                                    },
                                ),
                            ),
                    )
                    // TWO SEPARATE, INDEPENDENT TOGGLE KEYCAPS (no longer 1 button for 2 settings!)
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .child(
                                keycap(
                                    "band_stack_toggle",
                                    if *allow_stacking {
                                        "Stacking: ON"
                                    } else {
                                        "Stacking: OFF"
                                    },
                                    *allow_stacking,
                                    42.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.toggle_band_stacking(now_ms, tx);
                                }),
                            )
                            .child(
                                keycap(
                                    "band_cap_boost_toggle",
                                    if uses.cap_boost {
                                        "Cap Boost: ON"
                                    } else {
                                        "Cap Boost: OFF"
                                    },
                                    uses.cap_boost,
                                    42.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.toggle_band_cap_boost(now_ms, tx);
                                }),
                            ),
                    );
            }
            EquipmentConstraint::Station {
                supports_added_weight: true,
                max_added_weight_lb,
                added_weight_increment_lb,
            } => {
                let max_lb = max_added_weight_lb.unwrap_or(90.0);
                let step = added_weight_increment_lb
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or(5.0);
                card = card
                    .child(
                        text(format!(
                            "Added weight 0–{} lb · {} lb step",
                            format_lb(max_lb),
                            format_lb(step),
                        ))
                        .font(mono(12.0, 500.0))
                        .color(Color::srgb(STATE_READY))
                        .wrap(),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                keycap(
                                    format!("station_dec_{}", eq.equipment_id),
                                    format!("−{} lb", format_lb(step)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_station_max_added_weight(
                                        &eq_id_dec, -step, now_ms, tx,
                                    );
                                }),
                            )
                            .child(
                                el().grow(1.2)
                                    .min_w(0.0)
                                    .h(40.0)
                                    .px(6.0)
                                    .radius(6.0)
                                    .fill(Color::srgb(BG_RECESS))
                                    .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
                                    .center()
                                    .child(
                                        text(format!("MAX +{} lb", format_lb(max_lb)))
                                            .font(mono(13.0, 700.0))
                                            .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    format!("station_inc_{}", eq.equipment_id),
                                    format!("+{} lb", format_lb(step)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_station_max_added_weight(
                                        &eq_id_inc, step, now_ms, tx,
                                    );
                                }),
                            ),
                    )
                    .child(increment_control_block(
                        &eq.equipment_id,
                        "ADDED WEIGHT STEP (LB)",
                        &[1.0, 2.5, 5.0, 10.0],
                        step,
                        false,
                        now_ms,
                    ));
            }
            EquipmentConstraint::Station { .. } => {}
        }

        list = list.child(card);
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
