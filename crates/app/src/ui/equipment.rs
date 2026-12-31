//! Per-Location Equipment & Gyms Manager — unlimited custom locations,
//! add/remove equipment, typed load caps, and independent weighted-band settings.

use anyset_domain::EquipmentConstraint;
use rune::{Color, Cx, El, ScrollSpec, Tx, col, el, icon, row, text};

use crate::app::{Overlay, State, equipment_label, format_lb};
use crate::assets::equipment_fallback_code;
use crate::units::{
    WeightUnit, default_coarse_delta_display, display_step_in_unit, display_weight,
    equipment_step_presets, plate_max_delta_display, step_in_display_unit, to_canonical_lb,
};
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
    custom_value_display: Option<f32>,
    unit: WeightUnit,
) -> El {
    let key_s = key.into();
    let active = custom_value_display.is_some();
    let fill = if active { BG_KEYCAP_PRESSED } else { BG_KEYCAP };
    let border = if active { SAFETY_ORANGE } else { KEYCAP_LIP };
    let bottom_lip = if active { 1.0 } else { 3.0 };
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
    section_label: String,
    unit: WeightUnit,
    is_stack: bool,
    current_step_lb: f32,
    is_discrete_list: bool,
    now_ms: i64,
) -> El {
    let presets = equipment_step_presets(unit, is_stack);
    let current_step_disp = display_step_in_unit(current_step_lb, unit);
    let matches_preset = !is_discrete_list
        && presets
            .iter()
            .any(|&p| (p - current_step_disp).abs() < 0.01);

    let mut chips = row().w_full().gap(6.0).items_center();
    for &p in presets {
        let active = !is_discrete_list && (p - current_step_disp).abs() < 0.01;
        let id_owned = eq_id.to_string();
        let slug = preset_key_slug(p);
        let canonical_lb = to_canonical_lb(p, unit);
        chips = chips.child(
            step_chip(format!("inc_preset_{eq_id}_{slug}"), format_lb(p), active)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.set_equipment_increment(&id_owned, canonical_lb, now_ms, tx);
                }),
        );
    }

    let custom_val = (!is_discrete_list && !matches_preset).then_some(current_step_disp);
    let id_custom = eq_id.to_string();
    chips = chips.child(
        custom_step_chip(format!("inc_custom_{eq_id}"), custom_val, unit)
            .grow(1.9)
            .on_press(move |st: &mut State, tx: &mut Tx| {
                st.open_increment_editor(&id_custom, tx);
            }),
    );

    col()
        .w_full()
        .gap(4.0)
        .child(
            text(section_label)
                .font(mono(11.0, 600.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(chips)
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
    }

    for eq in &s.location_equipment {
        let eq_id = eq.equipment_id.clone();
        let eq_id_rm = eq_id.clone();
        let eq_id_dec = eq_id.clone();
        let eq_id_inc = eq_id.clone();
        let eq_id_aux = eq_id.clone();
        let title = equipment_label(&eq.equipment_id);

        let unit = s.units.weight;
        let unit_s = unit.short();
        let unit_u = unit.upper();
        let subtitle = eq
            .notes
            .as_deref()
            .filter(|n| unit == WeightUnit::Lb || (!n.contains(" lb") && !n.contains(" LB")))
            .map(ToString::to_string)
            .unwrap_or_else(|| eq.constraint.load_model_tag().replace('_', " "));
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
                let step_disp = step_in_display_unit(step, unit);
                let is_discrete = discrete_lb.as_ref().is_some_and(|l| !l.is_empty());
                let cap_summary = if let Some(list) = discrete_lb.as_ref().filter(|l| !l.is_empty())
                {
                    let joined = list
                        .iter()
                        .map(|w| s.units.format_weight_value(*w))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    format!("{joined} {unit_s} · discrete list")
                } else if *per_hand {
                    let pair_disp = display_weight(*max_lb, unit) * 2.0;
                    format!(
                        "{}–{} {unit_s} each ({} {unit_s} pair) · {} {unit_s} step",
                        s.units.format_weight_value(*min_lb),
                        s.units.format_weight_value(*max_lb),
                        format_lb(pair_disp),
                        format_lb(display_step_in_unit(step, unit))
                    )
                } else {
                    format!(
                        "{}–{} {unit_s} · {} {unit_s} step",
                        s.units.format_weight_value(*min_lb),
                        s.units.format_weight_value(*max_lb),
                        format_lb(display_step_in_unit(step, unit))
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
                                    format!("−{} {unit_s}", format_lb(step_disp)),
                                    false,
                                    44.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_cap_in_unit(
                                        &eq_id_dec, -step_disp, now_ms, tx,
                                    );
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
                                            "MAX {} {unit_s}{}",
                                            s.units.format_weight_value(*max_lb),
                                            if *per_hand { " ea" } else { "" }
                                        ))
                                        .font(mono(13.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    format!("cap_inc_{}", eq.equipment_id),
                                    format!("+{} {unit_s}", format_lb(step_disp)),
                                    false,
                                    44.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_free_weight_cap_in_unit(
                                        &eq_id_inc, step_disp, now_ms, tx,
                                    );
                                }),
                            ),
                    )
                    .child(increment_control_block(
                        &eq.equipment_id,
                        if *per_hand {
                            format!("INCREMENT PER HAND ({unit_u})")
                        } else {
                            format!("WEIGHT INCREMENT ({unit_u})")
                        },
                        unit,
                        false,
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
                let step_disp = step_in_display_unit(step, unit);
                let ratio_label = match pulley_ratio {
                    anyset_domain::PulleyRatio::OneToOne => "Pulley: 1:1",
                    anyset_domain::PulleyRatio::TwoToOne => "Pulley: 2:1 (half)",
                };
                let pin_summary = match add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0) {
                    Some(pin) => format!("+{} pin", s.units.format_weight_with_unit(pin)),
                    None => "no pin".to_string(),
                };
                let pin_btn_label = match add_on_pin_lb.filter(|v| v.is_finite() && *v > 0.0) {
                    Some(pin) => format!("Pin: +{}", s.units.format_weight_with_unit(pin)),
                    None => "Pin: None".to_string(),
                };
                let eq_id_pin = eq.equipment_id.clone();
                card = card
                    .child(
                        text(format!(
                            "Stack {}–{} {unit_s} · {} {unit_s} step · {pin_summary}",
                            s.units.format_weight_value(*min_lb),
                            s.units.format_weight_value(*max_lb),
                            format_lb(display_step_in_unit(step, unit)),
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
                                    format!("−{} {unit_s}", format_lb(step_disp)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_stack_cap_in_unit(
                                        &eq_id_dec, -step_disp, now_ms, tx,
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
                                        text(format!(
                                            "MAX {} {unit_s}",
                                            s.units.format_weight_value(*max_lb)
                                        ))
                                        .font(mono(13.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    format!("stack_inc_{}", eq.equipment_id),
                                    format!("+{} {unit_s}", format_lb(step_disp)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_stack_cap_in_unit(
                                        &eq_id_inc, step_disp, now_ms, tx,
                                    );
                                }),
                            ),
                    )
                    .child(increment_control_block(
                        &eq.equipment_id,
                        format!("STACK STEP ({unit_u})"),
                        unit,
                        true,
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
                let max_delta = plate_max_delta_display(step, unit);
                let step_disp = display_step_in_unit(step, unit);
                card = card
                    .child(
                        text(format!(
                            "Bar {} {unit_s} · Max {} {unit_s} · {} {unit_s} step ({}/side)",
                            s.units.format_weight_value(*bar_weight_lb),
                            s.units.format_weight_value(max_lb),
                            format_lb(step_disp),
                            format_lb(step_disp / 2.0),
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
                                    format!("−{} {unit_s}", format_lb(max_delta)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_plate_max_in_unit(
                                        &eq_id_dec, -max_delta, now_ms, tx,
                                    );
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
                                        text(format!(
                                            "MAX {} {unit_s}",
                                            s.units.format_weight_value(max_lb)
                                        ))
                                        .font(mono(13.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    format!("plate_inc_{}", eq.equipment_id),
                                    format!("+{} {unit_s}", format_lb(max_delta)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_plate_max_in_unit(
                                        &eq_id_inc, max_delta, now_ms, tx,
                                    );
                                }),
                            ),
                    )
                    .child(increment_control_block(
                        &eq.equipment_id,
                        format!("MIN JUMP — BOTH SIDES ({unit_u})"),
                        unit,
                        false,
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
                        "{} bands · Max stack {}",
                        bands.len(),
                        s.units.format_weight_with_unit(max_stack)
                    ))
                    .font(mono(12.0, 700.0))
                    .color(Color::srgb(STATE_READY))
                    .wrap(),
                );

                for b in bands {
                    let b_id = b.id.clone();
                    let range_txt = match (b.min_lb, b.max_lb) {
                        (Some(lo), Some(hi)) => format!(
                            " ({}–{} {unit_s})",
                            s.units.format_weight_value(lo),
                            s.units.format_weight_value(hi)
                        ),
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
                                    "{}{range_txt}{color_txt}",
                                    s.units.format_weight_with_unit(b.effective_lb)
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
                let band_delta = default_coarse_delta_display(unit);
                card = card
                    .child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_center()
                            .child(
                                keycap(
                                    "band_new_dec",
                                    format!("−{}", format_lb(band_delta)),
                                    false,
                                    42.0,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_new_band_in_unit(-band_delta, tx);
                                }),
                            )
                            .child(
                                el().grow(1.0)
                                    .min_w(0.0)
                                    .h(42.0)
                                    .radius(6.0)
                                    .fill(Color::srgb(BG_RECESS))
                                    .center()
                                    .child(
                                        text(format!(
                                            "{} band",
                                            s.units.format_weight_with_unit(s.new_band_lb)
                                        ))
                                        .font(mono(13.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    "band_new_inc",
                                    format!("+{}", format_lb(band_delta)),
                                    false,
                                    42.0,
                                )
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_new_band_in_unit(band_delta, tx);
                                }),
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
                let step_disp = step_in_display_unit(step, unit);
                card = card
                    .child(
                        text(format!(
                            "Added weight 0–{} {unit_s} · {} {unit_s} step",
                            s.units.format_weight_value(max_lb),
                            format_lb(display_step_in_unit(step, unit)),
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
                                    format!("−{} {unit_s}", format_lb(step_disp)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_station_max_added_weight_in_unit(
                                        &eq_id_dec, -step_disp, now_ms, tx,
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
                                        text(format!(
                                            "MAX +{} {unit_s}",
                                            s.units.format_weight_value(max_lb)
                                        ))
                                        .font(mono(13.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(
                                    format!("station_inc_{}", eq.equipment_id),
                                    format!("+{} {unit_s}", format_lb(step_disp)),
                                    false,
                                    40.0,
                                )
                                .grow(1.0)
                                .on_press(move |st: &mut State, tx: &mut Tx| {
                                    st.adjust_station_max_added_weight_in_unit(
                                        &eq_id_inc, step_disp, now_ms, tx,
                                    );
                                }),
                            ),
                    )
                    .child(increment_control_block(
                        &eq.equipment_id,
                        format!("ADDED WEIGHT STEP ({unit_u})"),
                        unit,
                        false,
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
        .child(list)
}
