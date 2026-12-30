//! Anyset Phase 0 vertical slice — Option C (Field Instrument) in Anomaly Rune.

use rune::tok::TextStyle;
use rune::{Color, Cx, El, col, el, row, text};

use crate::app::Phase;
use crate::State;

// Field Instrument (Option C) palette tokens from DESIGN.md
const BG_CANVAS: u32 = 0x121514;
const BG_SLAB: u32 = 0x1B201E;
const BG_KEYCAP: u32 = 0x2A312E;
const BG_WELL: u32 = 0x0A0D0C;
const BEZEL: u32 = 0x070908;
const BORDER_LINE: u32 = 0x343C38;
const TEXT_BONE: u32 = 0xF0EDE6;
const TEXT_SEC: u32 = 0xABB0A6;
const RAIL_DONE: u32 = 0x8A9087;
const SAFETY_ORANGE: u32 = 0xFF5A1F;
const ORANGE_LIP: u32 = 0x8F2C08;
const SIGNAL_TEAL: u32 = 0x2DD4BF;

fn keycap(key: &'static str, label: &'static str, w: f32, h: f32, on_tap: fn(&mut State)) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .size(w, h)
        .radius(8.0)
        .fill(Color::srgb(BG_KEYCAP))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(BEZEL))
        .center()
        .on_press(on_tap)
        .child(
            text(label)
                .font(TextStyle::new(18.0, 700.0))
                .color(Color::srgb(TEXT_BONE)),
        )
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let [top, right, bottom, left] = cx.safe_area();
    let bottom_pad = bottom.max(cx.keyboard_inset());

    let session_bar = row()
        .w_full()
        .h(44.0)
        .justify_between()
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], Color::srgb(BORDER_LINE))
        .child(
            text("09:16")
                .font(TextStyle::new(14.0, 700.0))
                .color(Color::srgb(TEXT_BONE)),
        )
        .child(
            text("Exercise 1 of 4")
                .font(TextStyle::new(14.0, 500.0))
                .color(Color::srgb(TEXT_SEC)),
        )
        .child(
            text("30 min left")
                .font(TextStyle::new(14.0, 500.0))
                .color(Color::srgb(TEXT_BONE)),
        );

    let body = match s.phase {
        Phase::ActiveSet => active_set_body(s),
        Phase::LongRest => long_rest_body(s),
    };

    col()
        .w_full()
        .h_full()
        .pt(12.0 + top)
        .pr(16.0 + right)
        .pb(12.0 + bottom_pad)
        .pl(16.0 + left)
        .gap(12.0)
        .fill(Color::srgb(BG_CANVAS))
        .child(session_bar)
        .child(body)
}

fn active_set_body(s: &State) -> El {
    let header = row()
        .w_full()
        .justify_between()
        .items_center()
        .child(
            text(s.exercise_name)
                .font(TextStyle::new(24.0, 700.0))
                .color(Color::srgb(TEXT_BONE)),
        )
        .child(
            el().key("info_btn")
                .role("button")
                .label("Info")
                .focusable(true)
                .size(64.0, 44.0)
                .radius(8.0)
                .fill(Color::srgb(BG_KEYCAP))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(BEZEL))
                .center()
                .on_press(|s: &mut State| s.show_cap_info = !s.show_cap_info)
                .child(
                    text("Info")
                        .font(TextStyle::new(14.0, 700.0))
                        .color(Color::srgb(TEXT_BONE)),
                ),
        );

    let set_counter = text(format!("SET {} OF {}", s.current_set, s.total_sets))
        .font(TextStyle::new(18.0, 700.0))
        .color(Color::srgb(TEXT_BONE));

    let mut rail = row()
        .w_full()
        .h(28.0)
        .px(6.0)
        .py(5.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .fill(Color::srgb(BG_WELL))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BEZEL));

    for idx in 1..=s.total_sets {
        let seg_fill = if idx < s.current_set {
            Color::srgb(RAIL_DONE)
        } else if idx == s.current_set {
            Color::srgb(SAFETY_ORANGE)
        } else {
            Color::srgb(BG_WELL)
        };
        let seg_border = if idx == s.current_set {
            Color::srgb(SAFETY_ORANGE)
        } else {
            Color::srgb(RAIL_DONE)
        };
        rail = rail.child(
            el().grow(1.0)
                .h(if idx == s.current_set { 16.0 } else { 12.0 })
                .radius(3.0)
                .fill(seg_fill)
                .border_sides([1.0, 1.0, 1.0, 1.0], seg_border),
        );
    }

    let hero = row()
        .w_full()
        .px(16.0)
        .py(18.0)
        .gap(16.0)
        .radius(10.0)
        .fill(Color::srgb(BG_WELL))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BEZEL))
        .child(
            col()
                .grow(1.0)
                .gap(4.0)
                .child(
                    text(format!("{}", s.weight_per_hand_lb))
                        .font(TextStyle::new(50.0, 700.0))
                        .color(Color::srgb(TEXT_BONE)),
                )
                .child(
                    text("LB EACH HAND")
                        .font(TextStyle::new(13.0, 700.0))
                        .color(Color::srgb(TEXT_SEC)),
                ),
        )
        .child(
            col()
                .grow(1.3)
                .pl(14.0)
                .gap(4.0)
                .border_sides([0.0, 0.0, 0.0, 1.0], Color::srgb(BORDER_LINE))
                .child(
                    text(format!("{}-{}", s.target_reps_min, s.target_reps_max))
                        .font(TextStyle::new(50.0, 700.0))
                        .color(Color::srgb(TEXT_BONE)),
                )
                .child(
                    text("REPS · 2 RIR")
                        .font(TextStyle::new(13.0, 700.0))
                        .color(Color::srgb(TEXT_SEC)),
                ),
        );

    let ledger = if let Some((w, r)) = s.last_logged {
        text(format!("Set 1   {w} x {r} · 2 RIR"))
            .font(TextStyle::new(14.0, 500.0))
            .color(Color::srgb(TEXT_SEC))
    } else {
        text("").font(TextStyle::new(14.0, 400.0))
    };

    let cap_banner = if s.show_cap_info {
        el().w_full()
            .px(12.0)
            .py(10.0)
            .radius(8.0)
            .fill(Color::srgb(BG_SLAB))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_LINE))
            .child(
                text("Home Gym cap: 55 lb each. 8-12 became 15-17 at 2 RIR.")
                    .font(TextStyle::new(14.0, 500.0))
                    .color(Color::srgb(TEXT_BONE)),
            )
    } else {
        el().h(0.0)
    };

    let at_max = s.weight_per_hand_lb >= s.max_per_hand_lb;
    let weight_row = row()
        .w_full()
        .h(62.0)
        .gap(8.0)
        .child(keycap("weight_dec", "-", 72.0, 62.0, State::dec_weight))
        .child(
            el().grow(1.0)
                .h(62.0)
                .radius(8.0)
                .fill(Color::srgb(BG_WELL))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BEZEL))
                .center()
                .child(
                    text(format!("{} lb each", s.weight_per_hand_lb))
                        .font(TextStyle::new(20.0, 700.0))
                        .color(Color::srgb(TEXT_BONE)),
                ),
        )
        .child(keycap(
            "weight_inc",
            if at_max { "MAX" } else { "+" },
            72.0,
            62.0,
            State::inc_weight,
        ));

    let reps_row = row()
        .w_full()
        .h(62.0)
        .gap(8.0)
        .child(keycap("reps_dec", "-", 72.0, 62.0, State::dec_reps))
        .child(
            el().grow(1.0)
                .h(62.0)
                .radius(8.0)
                .fill(Color::srgb(BG_WELL))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BEZEL))
                .center()
                .child(
                    text(format!("{} reps", s.reps))
                        .font(TextStyle::new(20.0, 700.0))
                        .color(Color::srgb(TEXT_BONE)),
                ),
        )
        .child(keycap("reps_inc", "+", 72.0, 62.0, State::inc_reps));

    let cta = el()
        .key("log_set")
        .role("button")
        .label("Log set")
        .focusable(true)
        .w_full()
        .h(70.0)
        .radius(10.0)
        .fill(Color::srgb(SAFETY_ORANGE))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(ORANGE_LIP))
        .center()
        .on_press(State::log_set)
        .child(
            text(format!(
                "LOG SET {}  —  {} x {}",
                s.current_set, s.weight_per_hand_lb, s.reps
            ))
            .font(TextStyle::new(17.0, 700.0))
            .color(Color::srgb(BG_CANVAS)),
        );

    let dock = row()
        .w_full()
        .h(64.0)
        .px(12.0)
        .radius(8.0)
        .fill(Color::srgb(BG_SLAB))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BEZEL))
        .justify_between()
        .items_center()
        .child(
            col()
                .gap(2.0)
                .child(
                    text(format!("NEXT  Set {} of {}, same weight", (s.current_set + 1).min(s.total_sets), s.total_sets))
                        .font(TextStyle::new(14.0, 700.0))
                        .color(Color::srgb(TEXT_BONE)),
                )
                .child(
                    text("then Seated Shoulder Press + Row superset")
                        .font(TextStyle::new(13.0, 400.0))
                        .color(Color::srgb(TEXT_SEC)),
                ),
        );

    col()
        .key("active_body")
        .w_full()
        .grow(1.0)
        .gap(10.0)
        .child(header)
        .child(set_counter)
        .child(rail)
        .child(hero)
        .child(ledger)
        .child(cap_banner)
        .child(el().grow(1.0))
        .child(weight_row)
        .child(reps_row)
        .child(cta)
        .child(dock)
}

fn long_rest_body(s: &State) -> El {
    let mins = s.rest_seconds / 60;
    let secs = s.rest_seconds % 60;

    let band = col()
        .w_full()
        .px(16.0)
        .py(18.0)
        .gap(8.0)
        .radius(12.0)
        .fill(Color::srgb(SIGNAL_TEAL))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(BEZEL))
        .child(
            row()
                .w_full()
                .justify_between()
                .child(
                    text("REST")
                        .font(TextStyle::new(16.0, 700.0))
                        .color(Color::srgb(BG_CANVAS)),
                )
                .child(
                    text(format!("then SET {} OF {}", (s.current_set + 1).min(s.total_sets), s.total_sets))
                        .font(TextStyle::new(15.0, 700.0))
                        .color(Color::srgb(BG_CANVAS)),
                ),
        )
        .child(
            text(format!("{mins}:{secs:02}"))
                .font(TextStyle::new(84.0, 700.0))
                .color(Color::srgb(BG_CANVAS)),
        );

    let setup = col()
        .w_full()
        .px(16.0)
        .py(14.0)
        .gap(4.0)
        .radius(10.0)
        .fill(Color::srgb(BG_SLAB))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BEZEL))
        .child(
            text("SET UP NOW")
                .font(TextStyle::new(13.0, 700.0))
                .color(Color::srgb(TEXT_SEC)),
        )
        .child(
            text(format!("Keep the {}s. Bench flat.", s.weight_per_hand_lb))
                .font(TextStyle::new(18.0, 700.0))
                .color(Color::srgb(TEXT_BONE)),
        )
        .child(
            text(format!("{}-{} reps · 2 RIR", s.target_reps_min, s.target_reps_max))
                .font(TextStyle::new(14.0, 400.0))
                .color(Color::srgb(TEXT_SEC)),
        );

    let adjust_row = row()
        .w_full()
        .h(62.0)
        .gap(8.0)
        .child(
            el().key("rest_minus")
                .role("button")
                .label("-15 s")
                .focusable(true)
                .grow(1.0)
                .h(62.0)
                .radius(8.0)
                .fill(Color::srgb(BG_KEYCAP))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(BEZEL))
                .center()
                .on_press(|s: &mut State| s.rest_seconds = s.rest_seconds.saturating_sub(15))
                .child(
                    text("-15 s")
                        .font(TextStyle::new(16.0, 700.0))
                        .color(Color::srgb(TEXT_BONE)),
                ),
        )
        .child(
            el().key("rest_plus")
                .role("button")
                .label("+15 s")
                .focusable(true)
                .grow(1.0)
                .h(62.0)
                .radius(8.0)
                .fill(Color::srgb(BG_KEYCAP))
                .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(BEZEL))
                .center()
                .on_press(|s: &mut State| s.rest_seconds += 15)
                .child(
                    text("+15 s")
                        .font(TextStyle::new(16.0, 700.0))
                        .color(Color::srgb(TEXT_BONE)),
                ),
        );

    let skip = el()
        .key("skip_rest")
        .role("button")
        .label("Skip rest")
        .focusable(true)
        .w_full()
        .h(70.0)
        .radius(10.0)
        .fill(Color::srgb(BG_KEYCAP))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(BEZEL))
        .center()
        .on_press(State::skip_rest)
        .child(
            text("SKIP REST")
                .font(TextStyle::new(17.0, 700.0))
                .color(Color::srgb(TEXT_BONE)),
        );

    col()
        .key("rest_body")
        .w_full()
        .grow(1.0)
        .gap(12.0)
        .child(band)
        .child(setup)
        .child(el().grow(1.0))
        .child(adjust_row)
        .child(skip)
}
