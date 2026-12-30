//! Per-Location Equipment Manager — typed load caps (per-hand dumbbells, barbell plates,
//! 2:1 cable stacks) and weighted, stackable resistance bands (weights explicit, color optional).

use anyset_domain::EquipmentConstraint;
use rune::{Color, Cx, El, ScrollSpec, Tx, col, el, row, text};

use crate::app::{State, equipment_label, format_lb};
use crate::theme::{
    BG_CANVAS, BG_RECESS, BG_SLAB, BORDER_HAIRLINE, KEYCAP_LIP, SAFETY_ORANGE, STATE_READY,
    TEXT_PRIMARY, TEXT_SECONDARY, header_keycap, keycap, mono, sans,
};

pub fn equipment_screen(s: &State, cx: &mut Cx<State>) -> El {
    let now_ms = cx.unix_ms();
    let loc_name = s
        .active_location()
        .map(|l| l.name.as_str())
        .unwrap_or("Location");

    let top_bar = row()
        .w_full()
        .h(48.0)
        .justify_between()
        .items_center()
        .pb(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_HAIRLINE))
        .child(
            header_keycap("eq_back_btn", "← Today").on_press(move |st: &mut State, tx: &mut Tx| {
                st.close_equipment_manager(now_ms, tx);
            }),
        )
        .child(
            text(format!("{loc_name} Equipment"))
                .font(sans(17.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        );

    // Location switcher strip
    let mut loc_tabs = row().w_full().gap(6.0);
    for loc in &s.locations {
        let id = loc.id.clone();
        let active = loc.id == s.active_location_id;
        loc_tabs = loc_tabs.child(
            keycap(format!("eq_loc_{}", loc.id), loc.name.clone(), active, 42.0)
                .grow(1.0)
                .on_press(move |st: &mut State, tx: &mut Tx| {
                    st.select_location(&id, now_ms, tx);
                }),
        );
    }

    let mut list = col()
        .key("eq_scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .scroll(ScrollSpec::default());

    for eq in &s.location_equipment {
        let eq_id = eq.equipment_id.clone();
        let eq_id_dec = eq_id.clone();
        let eq_id_inc = eq_id.clone();
        let title = equipment_label(&eq.equipment_id);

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
                    .child(
                        col()
                            .gap(2.0)
                            .child(
                                text(title)
                                    .font(sans(16.0, 700.0))
                                    .color(Color::srgb(TEXT_PRIMARY)),
                            )
                            .child(
                                text(eq.notes.clone().unwrap_or_else(|| {
                                    eq.constraint.load_model_tag().replace('_', " ")
                                }))
                                .font(sans(12.0, 400.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                            ),
                    )
                    .child(
                        keycap(
                            format!("eq_toggle_{}", eq.equipment_id),
                            if eq.available { "ACTIVE" } else { "OFF" },
                            eq.available,
                            38.0,
                        )
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.toggle_equipment(&eq_id, now_ms, tx);
                        }),
                    ),
            );

        // Specialized typed controls per load model
        match &eq.constraint {
            EquipmentConstraint::FreeWeight {
                per_hand,
                min_lb,
                max_lb,
                increment_lb,
                ..
            } => {
                let cap_summary = if *per_hand {
                    format!(
                        "{}–{} lb each ({} lb total pair) · {} lb step",
                        format_lb(*min_lb),
                        format_lb(*max_lb),
                        format_lb(*max_lb * 2.0),
                        format_lb(*increment_lb)
                    )
                } else {
                    format!("{}–{} lb max", format_lb(*min_lb), format_lb(*max_lb))
                };
                card = card
                    .child(
                        text(cap_summary)
                            .font(mono(12.0, 700.0))
                            .color(Color::srgb(SAFETY_ORANGE)),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(8.0)
                            .items_center()
                            .child(
                                keycap(format!("cap_dec_{}", eq.equipment_id), "−5 lb", false, 44.0)
                                    .grow(1.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.adjust_free_weight_cap(&eq_id_dec, -5.0, now_ms, tx);
                                    }),
                            )
                            .child(
                                el().grow(1.2)
                                    .h(44.0)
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
                                        .font(mono(14.0, 700.0))
                                        .color(Color::srgb(TEXT_PRIMARY)),
                                    ),
                            )
                            .child(
                                keycap(format!("cap_inc_{}", eq.equipment_id), "+5 lb", false, 44.0)
                                    .grow(1.0)
                                    .on_press(move |st: &mut State, tx: &mut Tx| {
                                        st.adjust_free_weight_cap(&eq_id_inc, 5.0, now_ms, tx);
                                    }),
                            ),
                    );
            }
            EquipmentConstraint::SelectorizedStack {
                min_lb,
                max_lb,
                increment_lb,
                add_on_pin_lb,
                pulley_ratio,
            } => {
                let ratio_str = match pulley_ratio {
                    anyset_domain::PulleyRatio::OneToOne => "1:1 pulley",
                    anyset_domain::PulleyRatio::TwoToOne => "2:1 pulley (felt = 50% pin)",
                };
                card = card.child(
                    text(format!(
                        "Stack {}–{} lb · {} lb step · pin +{} lb · {ratio_str}",
                        format_lb(*min_lb),
                        format_lb(*max_lb),
                        format_lb(*increment_lb),
                        format_lb(add_on_pin_lb.unwrap_or(0.0))
                    ))
                    .font(mono(12.0, 500.0))
                    .color(Color::srgb(STATE_READY)),
                );
            }
            EquipmentConstraint::PlateLoaded {
                bar_weight_lb,
                max_total_lb,
                smallest_plate_pair_lb,
                ..
            } => {
                card = card.child(
                    text(format!(
                        "Bar {} lb · Max {} lb · Min pair {} lb",
                        format_lb(*bar_weight_lb),
                        format_lb(max_total_lb.unwrap_or(500.0)),
                        format_lb(*smallest_plate_pair_lb)
                    ))
                    .font(mono(12.0, 500.0))
                    .color(Color::srgb(TEXT_SECONDARY)),
                );
            }
            EquipmentConstraint::ResistanceBands {
                bands,
                allow_stacking,
                uses,
            } => {
                let max_stack = eq.constraint.max_setting_lb().unwrap_or(0.0);
                card = card.child(
                    text(format!(
                        "{} bands · Max stack {} lb · Weight-first (color optional)",
                        bands.len(),
                        format_lb(max_stack)
                    ))
                    .font(mono(12.0, 700.0))
                    .color(Color::srgb(STATE_READY)),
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
                                .color(Color::srgb(TEXT_PRIMARY)),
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

                // Add new weighted band row + stacking toggle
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
                    .child(
                        keycap(
                            "band_stack_toggle",
                            format!(
                                "Band Stacking: {} · Cap Boost: {}",
                                if *allow_stacking { "ON" } else { "OFF" },
                                if uses.cap_boost { "ON" } else { "OFF" }
                            ),
                            *allow_stacking,
                            40.0,
                        )
                        .w_full()
                        .on_press(move |st: &mut State, tx: &mut Tx| {
                            st.toggle_band_stacking(now_ms, tx);
                        }),
                    );
            }
            EquipmentConstraint::Station { .. } => {}
        }

        list = list.child(card);
    }

    col()
        .key("equipment_screen")
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(10.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(top_bar)
        .child(loc_tabs)
        .child(list)
}
