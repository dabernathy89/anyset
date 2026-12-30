//! Locked Option C ("Field Instrument") visual tokens and tactile keycap primitives
//! matching `DESIGN.md` with zero blur shaders and 120Hz solid-fill geometry.

use rune::tok::TextStyle;
use rune::{Color, El, col, el, row, text};

// Locked Field Instrument color tokens (DESIGN.md §3)
pub const BG_CANVAS: u32 = 0x121514;
pub const BG_SLAB: u32 = 0x1B201E;
pub const BG_RECESS: u32 = 0x0C0E0D;
pub const BG_KEYCAP: u32 = 0x252B28;
pub const BG_KEYCAP_PRESSED: u32 = 0x181D1B;
pub const KEYCAP_LIP: u32 = 0x090B0A;
pub const BORDER_HAIRLINE: u32 = 0x2F3733;
pub const BG_FACEPLATE: u32 = 0xE8E4DA;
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

/// Compact header action keycap (e.g. `Info`, `Swap`, `Equipment`).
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

/// Segmented 10-pip hardware recovery gauge (used on Today launchpad).
pub fn recovery_gauge(label: &str, readiness: f32) -> El {
    let filled = ((readiness.clamp(0.0, 1.0) * 10.0).round() as usize).clamp(0, 10);
    let color = if readiness >= 0.72 {
        STATE_READY
    } else if readiness >= 0.45 {
        SOLAR_YELLOW
    } else {
        STATE_FATIGUED
    };

    let mut pips = row().gap(3.0).items_center();
    for i in 0..10 {
        pips = pips.child(
            el().w(10.0)
                .h(10.0)
                .radius(2.0)
                .fill(Color::srgb(if i < filled { color } else { BG_RECESS }))
                .border_sides(
                    [1.0, 1.0, 1.0, 1.0],
                    Color::srgb(if i < filled { color } else { BORDER_HAIRLINE }),
                ),
        );
    }

    row()
        .w_full()
        .justify_between()
        .items_center()
        .child(
            text(label.to_string())
                .font(sans(13.0, 600.0))
                .color(Color::srgb(TEXT_PRIMARY)),
        )
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(pips)
                .child(
                    text(format!("{:>3}%", (readiness * 100.0).round() as u32))
                        .font(mono(12.0, 700.0))
                        .color(Color::srgb(TEXT_SECONDARY)),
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
        .border_sides([1.0, 1.0, 2.0, 1.0], Color::srgb(KEYCAP_LIP))
        .child(
            text(title.into())
                .font(sans(14.0, 700.0))
                .color(Color::srgb(BG_CANVAS)),
        )
        .child(
            text(subtitle.into())
                .font(mono(12.0, 500.0))
                .color(Color::srgb(0x3B423E)),
        )
}
