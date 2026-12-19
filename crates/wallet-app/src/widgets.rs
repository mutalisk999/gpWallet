//! Shared visual building blocks and small formatting helpers.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qrcode::{Color, EcLevel, QrCode};

use crate::theme;

pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .bg(rgb(theme::CARD))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .rounded(px(12.))
}

pub fn surface_box() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .bg(rgb(theme::SURFACE))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .rounded(px(10.))
}

pub fn page_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_xl()
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(theme::TEXT))
        .child(text.into())
}

pub fn section_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::TEXT_DIM))
        .child(text.into())
}

pub fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .text_color(rgb(theme::TEXT_DIM))
        .child(text.into())
}

pub fn faint(text: impl Into<SharedString>) -> Div {
    div()
        .text_xs()
        .text_color(rgb(theme::TEXT_FAINT))
        .child(text.into())
}

pub fn field_label(text: impl Into<SharedString>) -> Div {
    div()
        .text_sm()
        .text_color(rgb(theme::TEXT_DIM))
        .mb(px(4.))
        .child(text.into())
}

fn button_base(
    id: impl Into<ElementId>,
    bg: u32,
    hover_bg: u32,
    fg: u32,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(38.))
        .px(px(18.))
        .rounded(px(8.))
        .bg(rgb(if enabled { bg } else { theme::BORDER }))
        .text_color(rgb(if enabled { fg } else { theme::TEXT_FAINT }))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .when(enabled, |d| {
            d.cursor_pointer().hover(move |s| s.bg(rgb(hover_bg)))
        })
}

pub fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    button_base(
        id,
        theme::ACCENT,
        theme::ACCENT_HOVER,
        theme::WHITE,
        enabled,
    )
    .child(label.into())
}

pub fn secondary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    button_base(id, theme::CARD_HOVER, 0x263245, theme::TEXT, enabled).child(label.into())
}

pub fn danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    button_base(id, 0xb62324, 0xd32f2f, theme::WHITE, enabled).child(label.into())
}

/// Small compact button used inside rows/cards.
pub fn small_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(10.))
        .rounded(px(6.))
        .bg(rgb(theme::CARD_HOVER))
        .text_color(rgb(if enabled {
            theme::TEXT
        } else {
            theme::TEXT_FAINT
        }))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .when(enabled, |d| {
            d.cursor_pointer().hover(|s| s.bg(rgb(0x263245)))
        })
        .child(label.into())
}

/// Selectable chip/tab. `active_color` is the background when selected.
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    active_color: u32,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(14.))
        .rounded(px(8.))
        .bg(rgb(if active { active_color } else { theme::CARD }))
        .border_1()
        .border_color(rgb(if active { active_color } else { theme::BORDER }))
        .text_color(rgb(if active {
            theme::WHITE
        } else {
            theme::TEXT_DIM
        }))
        .text_sm()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| {
            s.bg(rgb(if active {
                active_color
            } else {
                theme::CARD_HOVER
            }))
        })
        .child(label.into())
}

pub fn badge(text: impl Into<SharedString>, bg: u32, fg: u32) -> Div {
    div()
        .px(px(8.))
        .py(px(2.))
        .rounded(px(4.))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(text.into())
}

pub fn error_box(msg: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .p_3()
        .rounded(px(8.))
        .bg(rgb(theme::DANGER_SOFT))
        .border_1()
        .border_color(rgb(0x6e2b2b))
        .text_sm()
        .text_color(rgb(0xffb4ae))
        .child(msg.into())
}

pub fn warn_box(msg: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .p_3()
        .rounded(px(8.))
        .bg(rgb(theme::WARN_SOFT))
        .border_1()
        .border_color(rgb(0x6b5520))
        .text_sm()
        .text_color(rgb(0xf2cc60))
        .child(msg.into())
}

pub fn info_box(msg: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .p_3()
        .rounded(px(8.))
        .bg(rgb(theme::ACCENT_SOFT))
        .border_1()
        .border_color(rgb(0x2a4a7a))
        .text_sm()
        .text_color(rgb(0xbcd4ff))
        .child(msg.into())
}

pub fn copy_text(cx: &mut App, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
}

pub fn open_url(cx: &mut App, url: &str) {
    cx.open_url(url);
}

// ---------------------------------------------------------------------------
// QR code
// ---------------------------------------------------------------------------

struct QrMatrix {
    width: usize,
    cells: Vec<bool>,
}

/// Render `data` as a QR code. Falls back to a short text placeholder on error.
pub fn qr_view(data: &str, size_px: f32) -> AnyElement {
    let Ok(code) = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M) else {
        return div()
            .size(px(size_px))
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(rgb(theme::TEXT_FAINT))
            .child("二维码生成失败")
            .into_any_element();
    };
    let matrix = QrMatrix {
        width: code.width(),
        cells: code
            .to_colors()
            .into_iter()
            .map(|c| c == Color::Dark)
            .collect(),
    };
    div()
        .w(px(size_px))
        .h(px(size_px))
        .flex_none()
        .bg(rgb(theme::WHITE))
        .rounded(px(8.))
        .overflow_hidden()
        .child(
            canvas(
                move |bounds, _window, _cx| (bounds, matrix),
                |_bounds, (area, matrix), window, _cx| {
                    let quiet = 2.0f32;
                    let total = matrix.width as f32 + quiet * 2.0;
                    let cell = area.size.width / total;
                    for y in 0..matrix.width {
                        for x in 0..matrix.width {
                            if matrix.cells[y * matrix.width + x] {
                                let ox = area.origin.x + cell * (x as f32 + quiet);
                                let oy = area.origin.y + cell * (y as f32 + quiet);
                                let b = Bounds::new(
                                    point(ox, oy),
                                    size(cell + px(0.35), cell + px(0.35)),
                                );
                                window.paint_quad(fill(b, rgb(0x000000)));
                            }
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Formatting helpers (UI must not depend on alloy/bitcoin types)
// ---------------------------------------------------------------------------

/// Format an integer raw amount string with the given decimals, trimming trailing zeros.
pub fn fmt_units(raw: &str, decimals: u8) -> String {
    let digits = raw.trim();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return raw.to_string();
    }
    let trimmed = digits.trim_start_matches('0');
    let digits = if trimmed.is_empty() { "0" } else { trimmed };
    let d = decimals as usize;
    if d == 0 {
        return digits.to_string();
    }
    let (int_part, frac_src) = if digits.len() > d {
        (&digits[..digits.len() - d], &digits[digits.len() - d..])
    } else {
        ("0", digits)
    };
    let mut frac = String::with_capacity(d);
    for _ in 0..d.saturating_sub(frac_src.len()) {
        frac.push('0');
    }
    frac.push_str(frac_src);
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        int_part.to_string()
    } else {
        format!("{int_part}.{frac}")
    }
}

pub fn short_addr(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 20 {
        return s.to_string();
    }
    let head: String = chars[..10].iter().collect();
    let tail: String = chars[chars.len() - 8..].iter().collect();
    format!("{head}…{tail}")
}

pub fn short_txid(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 22 {
        return s.to_string();
    }
    let head: String = chars[..12].iter().collect();
    let tail: String = chars[chars.len() - 10..].iter().collect();
    format!("{head}…{tail}")
}

/// Format a unix timestamp as `YYYY-MM-DD HH:MM UTC`.
pub fn format_time(unix: u64) -> String {
    let secs = unix as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} UTC",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60
    )
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
