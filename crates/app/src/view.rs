//! Top-level Anomaly Rune view router for Anyset (Option C: Field Instrument).

use rune::{Color, Cx, El, col, el};

use crate::app::{Screen, State};
use crate::theme::BG_CANVAS;
use crate::ui::{equipment, overlays, today, workout};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let [top, right, bottom, left] = cx.safe_area();
    let bottom_pad = bottom.max(cx.keyboard_inset());

    let screen_el = match s.screen {
        Screen::Today => today::today_screen(s, cx),
        Screen::EquipmentManager => equipment::equipment_screen(s, cx),
        Screen::Warmup => workout::warmup_screen(s, cx),
        Screen::Workout => workout::workout_screen(s, cx),
        Screen::Stretch => workout::stretch_screen(s, cx),
        Screen::Summary => workout::summary_screen(s, cx),
    };

    let mut root = el()
        .key("anyset_root")
        .w_full()
        .h_full()
        .fill(Color::srgb(BG_CANVAS))
        .child(
            col()
                .key("safe_frame")
                .w_full()
                .h_full()
                .min_h(0.0)
                .pt(10.0 + top)
                .pr(14.0 + right)
                .pb(10.0 + bottom_pad)
                .pl(14.0 + left)
                .child(screen_el),
        );

    if let Some(ov) = overlays::overlay_layer(s, cx) {
        root = root.child(ov);
    }

    root
}
