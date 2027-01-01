//! Locked Option C ("Field Instrument") visual tokens and tactile keycap primitives
//! matching `DESIGN.md` with zero blur shaders and 120Hz solid-fill geometry.

use rune::text::Icon;
use rune::tok::TextStyle;
use rune::{Color, El, Image, SurfaceFit, col, el, icon, row, text};

/// Crisp 24×24 stroke vector icon for Exercise Info (`circle + i`).
pub static ICON_INFO: Icon = Icon::svg(
    "anyset-info",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"/><line x1="12" y1="11.5" x2="12" y2="16.5"/><circle cx="12" cy="8" r="1.15" fill="currentColor" stroke="none"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for Exercise Swap (opposing horizontal arrows).
pub static ICON_SWAP: Icon = Icon::svg(
    "anyset-swap",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 3 20 7 16 11"/><line x1="4" y1="7" x2="20" y2="7"/><polyline points="8 21 4 17 8 13"/><line x1="20" y1="17" x2="4" y2="17"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for editable custom fields (pencil).
pub static ICON_EDIT: Icon = Icon::svg(
    "anyset-edit",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for collapsed disclosure rows (right chevron).
pub static ICON_CHEVRON_RIGHT: Icon = Icon::svg(
    "anyset-chevron-right",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 6 15 12 9 18"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for expanded disclosure rows (down chevron).
pub static ICON_CHEVRON_DOWN: Icon = Icon::svg(
    "anyset-chevron-down",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for restoring default values (counter-clockwise reset).
pub static ICON_RESET: Icon = Icon::svg(
    "anyset-reset",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><polyline points="3 3 3 8 8 8"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for eccentric lowering tempo phase (down arrow).
pub static ICON_TEMPO_DOWN: Icon = Icon::svg(
    "anyset-tempo-down",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="4.5" x2="12" y2="19"/><polyline points="6.5 13.5 12 19 17.5 13.5"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for stretch/isometric hold tempo phase (pause bars).
pub static ICON_TEMPO_HOLD: Icon = Icon::svg(
    "anyset-tempo-hold",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><line x1="8.5" y1="6" x2="8.5" y2="18"/><line x1="15.5" y1="6" x2="15.5" y2="18"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for concentric lifting tempo phase (up arrow).
pub static ICON_TEMPO_UP: Icon = Icon::svg(
    "anyset-tempo-up",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="19.5" x2="12" y2="5"/><polyline points="6.5 10.5 12 5 17.5 10.5"/></svg>"#,
);

/// Crisp 24×24 stroke vector icon for haptic tempo beat toggle (geometric metronome).
pub static ICON_TEMPO_BEAT: Icon = Icon::svg(
    "anyset-tempo-beat",
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 20L10 5h4l3.5 15H6.5z"/><line x1="12" y1="16" x2="18" y2="7.5"/><line x1="5" y1="20" x2="19" y2="20"/></svg>"#,
);

// Locked Field Instrument color tokens (DESIGN.md §3)
pub const BG_CANVAS: u32 = 0x121514;
pub const BG_SLAB: u32 = 0x1B201E;
pub const BG_RECESS: u32 = 0x0C0E0D;
pub const BG_KEYCAP: u32 = 0x252B28;
pub const BG_KEYCAP_PRESSED: u32 = 0x181D1B;
pub const KEYCAP_LIP: u32 = 0x090B0A;
pub const BORDER_HAIRLINE: u32 = 0x2F3733;
pub const BG_FACEPLATE: u32 = 0xE8E4DA;
pub const BG_FACEPLATE_WELL: u32 = 0xDDD8CC;
pub const BORDER_FACEPLATE_INNER: u32 = 0xC5BFB1;
pub const FACEPLATE_SUBINK: u32 = 0x3B423E;
pub const TEXT_PRIMARY: u32 = 0xF0EDE6;
pub const TEXT_SECONDARY: u32 = 0x9CA6A0;
pub const TEXT_MUTED: u32 = 0x636E68;
pub const SAFETY_ORANGE: u32 = 0xFF5A1F;
pub const ORANGE_LIP: u32 = 0x8F2C08;
pub const SIGNAL_TEAL: u32 = 0x2DD4BF;
pub const SOLAR_YELLOW: u32 = 0xFACC15;
pub const SUPERSET_VIOLET: u32 = 0xC084FC;
pub const STATE_READY: u32 = 0x34D399;
pub const STATE_FATIGUED: u32 = 0xF87171;

pub fn sans(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight)
}

pub fn mono(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).mono()
}

/// Tactile physical keycap button (`4dp` radius, `2px` bottom lip; collapses lip when `active`).
pub fn keycap(
    key: impl Into<String>,
    label: impl Into<String>,
    active: bool,
    height: f32,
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
        .h(height)
        .px(12.0)
        .radius(6.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, bottom_lip, 1.0], Color::srgb(border))
        .center()
        .child(
            text(label_s)
                .font(sans(14.0, 700.0))
                .color(Color::srgb(text_col)),
        )
}

/// Compact header action keycap (e.g. `Equipment`, `Hist`, `Sync`).
pub fn header_keycap(key: impl Into<String>, label: impl Into<String>) -> El {
    let key_s = key.into();
    let label_s = label.into();
    el().key(key_s)
        .role("button")
        .label(label_s.clone())
        .focusable(true)
        .h(44.0)
        .px(12.0)
        .radius(6.0)
        .fill(Color::srgb(BG_KEYCAP))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
        .center()
        .child(
            text(label_s)
                .font(sans(14.0, 700.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
}

/// Square tactile physical keycap rendering a centered vector SVG icon with an accessible label.
pub fn icon_keycap(
    key: impl Into<String>,
    ic: &'static Icon,
    a11y_label: impl Into<String>,
    size: f32,
    icon_size: f32,
) -> El {
    el().key(key.into())
        .role("button")
        .label(a11y_label.into())
        .focusable(true)
        .w(size)
        .h(size)
        .radius(6.0)
        .fill(Color::srgb(BG_KEYCAP))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(KEYCAP_LIP))
        .center()
        .child(icon(ic, icon_size).color(Color::srgb(TEXT_PRIMARY)))
}

/// Full-width Safety Orange primary CTA keycap (`72dp` tall, `3px` dark orange lip).
pub fn primary_cta(key: impl Into<String>, label: impl Into<String>, locked: bool) -> El {
    let key_s = key.into();
    let label_s = label.into();
    let fill = if locked { BG_KEYCAP } else { SAFETY_ORANGE };
    let lip = if locked { KEYCAP_LIP } else { ORANGE_LIP };
    let fg = if locked { TEXT_SECONDARY } else { BG_CANVAS };

    el().key(key_s)
        .role("button")
        .label(label_s.clone())
        .focusable(true)
        .w_full()
        .h(70.0)
        .radius(8.0)
        .fill(Color::srgb(fill))
        .border_sides([1.0, 1.0, 3.0, 1.0], Color::srgb(lip))
        .center()
        .child(
            text(label_s)
                .font(mono(16.0, 700.0))
                .color(Color::srgb(fg)),
        )
}

/// Recessed telemetry well (`#0C0E0D`) for numbers, timers, and segmented rails.
pub fn recessed_well() -> El {
    el().w_full()
        .radius(8.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
}

/// Compact pure-Rune e1RM bar chart (`values` chronological oldest -> newest).
/// Zero decorative gradients or curves — solid instrument bars inside a `BG_RECESS` well.
pub fn e1rm_bar_sparkline(values: &[f32], height: f32, bar_width: f32) -> El {
    let inner_h = height.max(12.0);
    let pad_x = if bar_width >= 10.0 { 8.0 } else { 4.0 };
    let pad_y = if bar_width >= 10.0 { 6.0 } else { 4.0 };
    let gap = if bar_width >= 10.0 { 5.0 } else { 3.0 };

    let min = values
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);
    let max = values
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let is_flat = !min.is_finite() || !max.is_finite() || (max - min).abs() < 0.01;
    let floor = min * 0.9;
    let range = (max - floor).max(1.0);

    let last_idx = values.len().saturating_sub(1);
    let latest_rising = values.len() >= 2 && values[last_idx] >= values[last_idx - 1];

    let mut bars = row()
        .h(inner_h)
        .gap(gap)
        .items_end();

    for (idx, &val) in values.iter().enumerate() {
        let norm = if is_flat {
            0.62
        } else {
            ((val - floor) / range).clamp(0.18, 1.0)
        };
        let bar_h = (inner_h * norm).max(4.0);
        let fill_col = if idx == last_idx {
            if latest_rising {
                STATE_READY
            } else {
                TEXT_PRIMARY
            }
        } else {
            TEXT_SECONDARY
        };
        bars = bars.child(
            el().w(bar_width)
                .h(bar_h)
                .radius(2.0)
                .fill(Color::srgb(fill_col)),
        );
    }

    el().px(pad_x)
        .py(pad_y)
        .radius(4.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_HAIRLINE))
        .center()
        .child(bars)
}

/// Segmented set/round progress rail (`1..=total`, active highlighted in Safety Orange or custom).
pub fn segmented_rail(current_1based: usize, total: usize, active_color: u32) -> El {
    let count = total.max(1);
    let mut rail = row()
        .w_full()
        .h(26.0)
        .px(6.0)
        .py(4.0)
        .gap(5.0)
        .items_center()
        .radius(6.0)
        .fill(Color::srgb(BG_RECESS))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP));

    for idx in 1..=count {
        let (fill, border, h) = if idx < current_1based {
            (TEXT_SECONDARY, TEXT_SECONDARY, 12.0)
        } else if idx == current_1based {
            (active_color, active_color, 16.0)
        } else {
            (BG_RECESS, TEXT_MUTED, 12.0)
        };
        rail = rail.child(
            el().grow(1.0)
                .h(h)
                .radius(2.0)
                .fill(Color::srgb(fill))
                .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(border)),
        );
    }
    rail
}

/// Semantic readiness color matching Field Instrument gauge thresholds.
pub fn readiness_color(readiness: f32) -> u32 {
    if readiness >= 0.72 {
        STATE_READY
    } else if readiness >= 0.45 {
        SOLAR_YELLOW
    } else {
        STATE_FATIGUED
    }
}

/// Plain-language recovery polarity word paired with the segmented pip gauge.
pub fn recovery_status_word(readiness: f32) -> &'static str {
    if readiness >= 0.72 {
        "FRESH"
    } else if readiness >= 0.45 {
        "PARTLY"
    } else {
        "TIRED"
    }
}

/// 10-pip hardware readiness gauge bar (reused on Today and the 18-Muscle sheet).
pub fn readiness_pips(readiness: f32) -> El {
    let filled = ((readiness.clamp(0.0, 1.0) * 10.0).round() as usize).clamp(0, 10);
    let color = readiness_color(readiness);

    let mut pips = row().gap(2.5).items_center();
    for i in 0..10 {
        pips = pips.child(
            el().w(8.0)
                .h(9.0)
                .radius(2.0)
                .fill(Color::srgb(if i < filled { color } else { BG_RECESS }))
                .border_sides(
                    [1.0, 1.0, 1.0, 1.0],
                    Color::srgb(if i < filled { color } else { BORDER_HAIRLINE }),
                ),
        );
    }
    pips
}

/// Segmented 10-pip hardware recovery gauge (used on Today launchpad).
pub fn recovery_gauge(label: &str, readiness: f32) -> El {
    let clamped = readiness.clamp(0.0, 1.0);
    let pct = (clamped * 100.0).round() as u32;
    let status = recovery_status_word(clamped);
    let color = readiness_color(clamped);
    row()
        .w_full()
        .justify_between()
        .items_center()
        .gap(8.0)
        .label(format!("{label}: {status} {pct}%"))
        .child(
            text(label.to_string())
                .font(sans(13.0, 600.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(readiness_pips(readiness))
                .child(
                    row()
                        .w(78.0)
                        .justify_end()
                        .items_center()
                        .gap(4.0)
                        .child(
                            text(status)
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(color)),
                        )
                        .child(
                            text(format!("{pct:>3}%"))
                                .font(mono(11.0, 700.0))
                                .color(Color::srgb(TEXT_SECONDARY)),
                        ),
                ),
        )
}

/// Warm Bone faceplate (`#E8E4DA`) framing RepDB exercise/equipment metadata cleanly on dark matte UI.
pub fn bone_faceplate(title: impl Into<String>, subtitle: impl Into<String>) -> El {
    col()
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(3.0)
        .radius(6.0)
        .fill(Color::srgb(BG_FACEPLATE))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
        .child(
            text(title.into())
                .font(sans(14.0, 700.0))
                .color(Color::srgb(BG_CANVAS))
                .wrap(),
        )
        .child(
            text(subtitle.into())
                .font(mono(12.0, 500.0))
                .color(Color::srgb(FACEPLATE_SUBINK))
                .wrap(),
        )
}

/// Compact square Warm Bone (`#E8E4DA`) faceplate with crisp `1dp` dark bezel for Swap
/// exercise thumbnails and Equipment Manager / Add Equipment icons.
pub fn thumbnail_faceplate(
    key: impl Into<String>,
    image: Option<&Image>,
    fallback_code: impl Into<String>,
    alt_label: impl Into<String>,
    size: f32,
) -> El {
    let key_s = key.into();
    let alt_s = alt_label.into();
    let inner = match image.filter(|img| img.error().is_none()) {
        Some(img) => el()
            .key(format!("{key_s}_img"))
            .w_full()
            .h_full()
            .radius(4.0)
            .pixels_fit(img.pixels(), SurfaceFit::Fit)
            .role("img")
            .label(alt_s),
        None => el()
            .key(format!("{key_s}_fallback"))
            .w_full()
            .h_full()
            .radius(4.0)
            .fill(Color::srgb(BG_FACEPLATE_WELL))
            .center()
            .role("img")
            .label(alt_s)
            .child(
                text(fallback_code.into())
                    .font(mono(if size >= 46.0 { 12.0 } else { 11.0 }, 700.0))
                    .color(Color::srgb(BG_CANVAS)),
            ),
    };

    el().key(key_s)
        .w(size)
        .h(size)
        .min_w(size)
        .min_h(size)
        .px(3.0)
        .py(3.0)
        .radius(6.0)
        .fill(Color::srgb(BG_FACEPLATE))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
        .center()
        .child(inner)
}

/// Single Warm Bone (`#E8E4DA`) exercise illustration plate with `1dp` dark bezel and phase tag.
fn illustration_tile(
    key: String,
    phase_label: &str,
    image: Option<&Image>,
    fallback_code: &str,
    alt_label: String,
    img_height: f32,
) -> El {
    let media = match image.filter(|img| img.error().is_none()) {
        Some(img) => el()
            .key(format!("{key}_img"))
            .w_full()
            .h(img_height)
            .radius(4.0)
            .pixels_fit(img.pixels(), SurfaceFit::Fit)
            .role("img")
            .label(alt_label),
        None => col()
            .key(format!("{key}_fallback"))
            .w_full()
            .h(img_height)
            .radius(4.0)
            .fill(Color::srgb(BG_FACEPLATE_WELL))
            .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(BORDER_FACEPLATE_INNER))
            .center()
            .gap(4.0)
            .role("img")
            .label(alt_label)
            .child(
                text(fallback_code.to_string())
                    .font(mono(18.0, 700.0))
                    .color(Color::srgb(BG_CANVAS)),
            )
            .child(
                text(phase_label.to_string())
                    .font(mono(10.0, 600.0))
                    .color(Color::srgb(FACEPLATE_SUBINK)),
            ),
    };

    col()
        .key(key)
        .grow(1.0)
        .min_w(0.0)
        .px(6.0)
        .py(6.0)
        .gap(4.0)
        .radius(6.0)
        .fill(Color::srgb(BG_FACEPLATE))
        .border_sides([1.0, 1.0, 1.0, 1.0], Color::srgb(KEYCAP_LIP))
        .child(
            text(phase_label.to_string())
                .font(mono(10.0, 700.0))
                .color(Color::srgb(FACEPLATE_SUBINK)),
        )
        .child(media)
}

/// Side-by-side Start → Peak (or single-position stretch) Warm Bone (`#E8E4DA`) illustration
/// faceplates for the Exercise Info sheet.
pub fn start_peak_faceplate(
    key_prefix: &str,
    exercise_name: &str,
    start_img: Option<&Image>,
    peak_img: Option<&Image>,
    fallback_code: &str,
    single_position: bool,
) -> El {
    if single_position {
        return row()
            .key(format!("{key_prefix}_frame"))
            .w_full()
            .child(illustration_tile(
                format!("{key_prefix}_start"),
                "POSITION",
                start_img,
                fallback_code,
                format!("{exercise_name} position illustration"),
                156.0,
            ));
    }

    row()
        .key(format!("{key_prefix}_frame"))
        .w_full()
        .gap(6.0)
        .items_center()
        .child(illustration_tile(
            format!("{key_prefix}_start"),
            "START",
            start_img,
            fallback_code,
            format!("{exercise_name} start position"),
            144.0,
        ))
        .child(
            text("→")
                .font(mono(14.0, 700.0))
                .color(Color::srgb(TEXT_SECONDARY)),
        )
        .child(illustration_tile(
            format!("{key_prefix}_peak"),
            "PEAK",
            peak_img,
            fallback_code,
            format!("{exercise_name} peak position"),
            144.0,
        ))
}
