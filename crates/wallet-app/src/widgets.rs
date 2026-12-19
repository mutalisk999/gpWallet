//! Shared visual building blocks and small formatting helpers.

use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qrcode::{Color, EcLevel, QrCode};
use wallet_core::i18n::t;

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
        .rounded(px(14.))
        .shadow_sm()
}

/// Rounded square logo mark used on auth screens and the sidebar.
pub fn brand_mark(size_px: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(size_px))
        .h(px(size_px))
        .rounded(px(size_px * 0.28))
        .bg(rgb(theme::ACCENT))
        .text_color(rgb(theme::WHITE))
        .font_weight(FontWeight::BOLD)
        .text_size(px(size_px * 0.5))
        .child("G")
}

/// Heading inside a card (one level below the page title).
pub fn card_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_lg()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme::TEXT))
        .child(text.into())
}

/// Page heading row with the title on the left and controls on the right.
pub fn page_header(title: impl Into<SharedString>, right: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .child(page_title(title))
        .child(right)
}

/// Label/value row used inside summary boxes.
pub fn kv_row(label: &str, value: impl Into<SharedString>, mono: bool) -> Div {
    let mut value_el = div().text_color(rgb(theme::TEXT)).child(value.into());
    if mono {
        value_el = value_el.font_family(theme::MONO_FONT);
    }
    div()
        .flex()
        .flex_row()
        .items_start()
        .justify_between()
        .gap_4()
        .w_full()
        .child(
            div()
                .flex_none()
                .text_color(rgb(theme::TEXT_DIM))
                .child(label.to_string()),
        )
        .child(div().flex().justify_end().child(value_el))
}

/// Monospace text for addresses, transaction IDs and URLs.
pub fn mono(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::MONO_FONT)
        .text_sm()
        .text_color(rgb(theme::TEXT))
        .child(text.into())
}

/// Smaller, muted monospace text for secondary identifiers.
pub fn mono_dim(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::MONO_FONT)
        .text_xs()
        .text_color(rgb(theme::TEXT_DIM))
        .child(text.into())
}

/// Right-aligned row for dialog / form action buttons.
pub fn action_row() -> Div {
    div().flex().flex_row().justify_end().gap_2()
}

/// Full-window dimmed backdrop that hosts a modal card; blocks clicks behind it.
/// Callers may attach `.on_click` for click-outside dismissal (the modal card
/// should stop propagation so clicks inside it never reach the backdrop).
pub fn overlay_backdrop(id: &'static str, content: impl IntoElement) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(theme::BACKDROP))
        .occlude()
        .child(content)
}

/// Hairline separator between groups of related content.
pub fn divider() -> Div {
    div().w_full().h(px(1.)).bg(rgb(theme::BORDER))
}

/// Small filled status dot.
pub fn dot(color: u32, size_px: f32) -> Div {
    div()
        .flex_none()
        .w(px(size_px))
        .h(px(size_px))
        .rounded_full()
        .bg(rgb(color))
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
        .text_2xl()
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

/// Visual variants of the standard button. Each variant defines its own
/// normal / hover / active / disabled palette and whether it is outlined.
#[derive(Clone, Copy)]
enum ButtonVariant {
    Primary,
    Secondary,
    Danger,
}

struct ButtonPalette {
    bg: u32,
    hover_bg: u32,
    active_bg: u32,
    fg: u32,
    outlined: bool,
    focus_border: u32,
}

impl ButtonVariant {
    fn palette(self) -> ButtonPalette {
        match self {
            Self::Primary => ButtonPalette {
                bg: theme::ACCENT,
                hover_bg: theme::ACCENT_HOVER,
                active_bg: theme::ACCENT_ACTIVE,
                fg: theme::WHITE,
                outlined: false,
                focus_border: theme::WHITE,
            },
            Self::Secondary => ButtonPalette {
                bg: theme::CARD_HOVER,
                hover_bg: theme::CARD_HOVER_STRONG,
                active_bg: theme::CARD,
                fg: theme::TEXT,
                outlined: true,
                focus_border: theme::ACCENT_TEXT,
            },
            Self::Danger => ButtonPalette {
                bg: theme::DANGER,
                hover_bg: theme::DANGER_HOVER,
                active_bg: theme::DANGER_ACTIVE,
                fg: theme::WHITE,
                outlined: false,
                focus_border: theme::WHITE,
            },
        }
    }
}

fn button_base(id: impl Into<ElementId>, variant: ButtonVariant, enabled: bool) -> Stateful<Div> {
    let ButtonPalette {
        bg,
        hover_bg,
        active_bg,
        fg,
        outlined,
        focus_border,
    } = variant.palette();
    let idle_bg = if enabled { bg } else { theme::CARD_HOVER };
    let idle_border = if outlined {
        if enabled {
            theme::BORDER_STRONG
        } else {
            theme::BORDER
        }
    } else {
        idle_bg
    };
    div()
        .id(id)
        .role(Role::Button)
        .flex()
        .items_center()
        .justify_center()
        .h(px(38.))
        .px(px(18.))
        .rounded(px(9.))
        .border_1()
        .border_color(rgb(idle_border))
        .bg(rgb(idle_bg))
        .text_color(rgb(if enabled { fg } else { theme::TEXT_FAINT }))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .when(enabled, move |d| {
            d.tab_index(0)
                .focus_visible(move |s| s.border_color(rgb(focus_border)))
                .cursor_pointer()
                .hover(move |s| {
                    s.bg(rgb(hover_bg)).border_color(rgb(if outlined {
                        theme::BORDER_STRONG
                    } else {
                        hover_bg
                    }))
                })
                .active(move |s| {
                    s.bg(rgb(active_bg)).border_color(rgb(if outlined {
                        theme::BORDER_STRONG
                    } else {
                        active_bg
                    }))
                })
        })
}

fn button_with_label(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    enabled: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    button_base(id, variant, enabled)
        .aria_label(label.clone())
        .child(label)
}

pub fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    button_with_label(id, label, ButtonVariant::Primary, enabled)
}

pub fn secondary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    button_with_label(id, label, ButtonVariant::Secondary, enabled)
}

pub fn danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    button_with_label(id, label, ButtonVariant::Danger, enabled)
}

/// Small compact button used inside rows/cards.
pub fn small_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .h(px(30.))
        .px(px(12.))
        .rounded(px(8.))
        .bg(rgb(if enabled {
            theme::CARD_HOVER
        } else {
            theme::CARD
        }))
        .border_1()
        .border_color(rgb(if enabled {
            theme::BORDER_STRONG
        } else {
            theme::BORDER
        }))
        .text_color(rgb(if enabled {
            theme::TEXT
        } else {
            theme::TEXT_FAINT
        }))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .when(enabled, |d| {
            d.tab_index(0)
                .focus_visible(|s| s.border_color(rgb(theme::ACCENT_TEXT)))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(theme::CARD_HOVER_STRONG)))
                .active(|s| s.bg(rgb(theme::CARD)))
        })
        .child(label)
}

/// Selectable chip/tab. `active_color` is the background when selected.
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    active_color: u32,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    // Active chips use a tinted fill with a coloured outline instead of a solid
    // accent fill: white text on orange/purple/green accents fails WCAG contrast.
    let active_fill = rgba((active_color << 8) | 0x2e);
    let active_fill_hover = rgba((active_color << 8) | 0x3d);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_selected(active)
        .tab_index(0)
        .focus_visible(move |s| s.border_color(rgb(theme::ACCENT_TEXT)))
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(14.))
        .rounded(px(8.))
        .bg(if active {
            active_fill
        } else {
            rgb(theme::CARD)
        })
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
            s.bg(if active {
                active_fill_hover
            } else {
                rgb(theme::CARD_HOVER)
            })
        })
        .active(move |s| {
            s.bg(if active {
                active_fill_hover
            } else {
                rgb(theme::CARD_HOVER)
            })
        })
        .child(label)
}

pub fn badge(text: impl Into<SharedString>, bg: u32, fg: u32) -> Div {
    div()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(6.))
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
        .border_color(rgb(theme::DANGER_BORDER))
        .text_sm()
        .text_color(rgb(theme::DANGER_TEXT))
        .child(msg.into())
}

pub fn warn_box(msg: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .p_3()
        .rounded(px(8.))
        .bg(rgb(theme::WARN_SOFT))
        .border_1()
        .border_color(rgb(theme::WARN_BORDER))
        .text_sm()
        .text_color(rgb(theme::WARN_TEXT))
        .child(msg.into())
}

pub fn info_box(msg: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .p_3()
        .rounded(px(8.))
        .bg(rgb(theme::ACCENT_SOFT))
        .border_1()
        .border_color(rgb(theme::ACCENT_BORDER))
        .text_sm()
        .text_color(rgb(theme::ACCENT_TEXT))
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

/// Recently encoded QR matrices keyed by payload.
type QrCacheEntries = Vec<(String, Arc<QrMatrix>)>;

/// Cache recently encoded QR matrices so re-rendering an address does not
/// re-run the encoder on the UI thread every frame.
fn qr_matrix(data: &str) -> Option<Arc<QrMatrix>> {
    const CACHE_CAPACITY: usize = 8;
    static CACHE: OnceLock<Mutex<QrCacheEntries>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let mut entries = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, matrix)) = entries.iter().find(|(key, _)| key == data) {
        return Some(matrix.clone());
    }
    let code = QrCode::with_error_correction_level(data.as_bytes(), EcLevel::M).ok()?;
    let matrix = Arc::new(QrMatrix {
        width: code.width(),
        cells: code
            .to_colors()
            .into_iter()
            .map(|c| c == Color::Dark)
            .collect(),
    });
    if entries.len() >= CACHE_CAPACITY {
        entries.remove(0);
    }
    entries.push((data.to_string(), matrix.clone()));
    Some(matrix)
}

/// Render `data` as a QR code. Falls back to a short text placeholder on error.
pub fn qr_view(data: &str, size_px: f32) -> AnyElement {
    let Some(matrix) = qr_matrix(data) else {
        return div()
            .size(px(size_px))
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(rgb(theme::TEXT_FAINT))
            .child(t("二维码生成失败"))
            .into_any_element();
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
                move |bounds, _window, _cx| (bounds, matrix.clone()),
                |_bounds, (area, matrix), window, _cx| {
                    // QR spec recommends a 4-module quiet zone for reliable scanning.
                    let quiet = 4.0f32;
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
                                window.paint_quad(fill(b, rgb(theme::QR_DARK)));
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
