//! FlyStation design system (redesign 2026-12-11): all tokens live
//! here; pages and widgets use only these helpers — iced's default
//! gray styles never show through anywhere.
//!
//! Dark "hardware" theme by default (bg #0B0E14, cyan signal
//! #22D3EE, purple #7C5CFF); light is a derived AA-contrast
//! palette with the same accent. Inter/JetBrains Mono fonts are embedded
//! in the binary (see `main`: `Application::font`), monospace is for
//! values (ms, Hz, %, hex, key codes).

use iced::widget::{button, container, scrollable, slider, text, text_input};
use iced::{Background, Border, Color, Element, Font, Theme};

/// Dark theme — exact palette tokens.
pub const BG: Color = hex(0x0B, 0x0E, 0x14);
pub const SURFACE: Color = hex(0x12, 0x16, 0x1F);
pub const SURFACE2: Color = hex(0x1A, 0x20, 0x29);
pub const OVERLAY: Color = hex(0x20, 0x28, 0x36);
pub const BORDER: Color = hex(0x2A, 0x33, 0x42);
pub const BORDER_HOVER: Color = hex(0x3A, 0x46, 0x58);
pub const ACCENT: Color = hex(0x22, 0xD3, 0xEE);
pub const ACCENT2: Color = hex(0x7C, 0x5C, 0xFF);
pub const SUCCESS: Color = hex(0x34, 0xD3, 0x99);
pub const WARNING: Color = hex(0xFF, 0xB0, 0x20);
pub const DANGER: Color = hex(0xFF, 0x4D, 0x5E);
pub const INFO: Color = hex(0x60, 0xA5, 0xFA);
pub const TEXT: Color = hex(0xE8, 0xED, 0xF5);
pub const TEXT_DIM: Color = hex(0x9A, 0xA7, 0xB8);
pub const TEXT_MUTED: Color = hex(0x5C, 0x6B, 0x7F);

/// Light theme: crisp white cards on a cooler canvas, explicit dark ink
/// for AA contrast, visible borders and deeper semantic colors.
pub const BG_LIGHT: Color = hex(0xE9, 0xEE, 0xF6);
pub const CARD_LIGHT: Color = hex(0xFF, 0xFF, 0xFF);
pub const SURFACE2_LIGHT: Color = hex(0xF3, 0xF6, 0xFB);
pub const OVERLAY_LIGHT: Color = hex(0xFF, 0xFF, 0xFF);
pub const BORDER_LIGHT: Color = hex(0xB4, 0xC1, 0xD2);
pub const BORDER_HOVER_LIGHT: Color = hex(0x7F, 0x91, 0xA8);
pub const TEXT_LIGHT: Color = hex(0x0B, 0x12, 0x20);
pub const TEXT_DIM_LIGHT: Color = hex(0x3A, 0x46, 0x57);
pub const TEXT_MUTED_LIGHT: Color = hex(0x52, 0x60, 0x75);
pub const ACCENT_LIGHT: Color = hex(0x0B, 0x6A, 0x84);
pub const SUCCESS_LIGHT: Color = hex(0x04, 0x78, 0x57);
pub const WARNING_LIGHT: Color = hex(0xA9, 0x4E, 0x08);
pub const DANGER_LIGHT: Color = hex(0xC8, 0x1E, 0x1E);
pub const INFO_LIGHT: Color = hex(0x1D, 0x4E, 0xD8);

/// Compatibility names (some widgets take them directly).
#[allow(dead_code)] // compatibility alias for widgets
pub const ACCENT_DARK: Color = ACCENT;
pub const ON_ACCENT_DARK: Color = hex(0x04, 0x24, 0x2E);
pub const ON_ACCENT_LIGHT: Color = Color::WHITE;

/// Shift layers 1–4 (index 0 — Base, cyan).
pub const SHIFT_COLORS: [Color; 4] = [
    hex(0xF4, 0x72, 0xB6),
    hex(0xA7, 0x8B, 0xFA),
    hex(0xFB, 0xBF, 0x24),
    hex(0x34, 0xD3, 0x99),
];

/// Layer color by index: 0 = Base (accent), 1..=4 — SHIFT_COLORS.
pub fn layer_color(index: usize) -> Color {
    if index == 0 {
        ACCENT
    } else {
        SHIFT_COLORS[(index - 1) % SHIFT_COLORS.len()]
    }
}

const fn hex(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

/// UI font (embedded in the binary).
pub const UI_FONT: Font = Font::with_name("Inter");
/// Monospace font for values: ms, Hz, %, hex, key codes.
pub const MONO: Font = Font::with_name("JetBrains Mono");

/// Typography scale: 11/12/13/15/18/22/28.
pub const T_HINT: f32 = 11.0;
pub const T_SMALL: f32 = 12.0;
pub const T_BODY: f32 = 13.0;
pub const T_MEDIUM: f32 = 15.0;
pub const T_HEADING: f32 = 22.0;
pub const T_HERO: f32 = 28.0;

/// Grid/frame: sidebar is user-resizable 76..=232 px (labels from
/// 212 px, below that icons + help marks only), topbar 56, statusbar 28.
pub const SIDEBAR_W: f32 = 232.0;
pub const SIDEBAR_MIN_W: f32 = 76.0;
pub const SIDEBAR_LABEL_MIN_W: f32 = 212.0;
pub const TOPBAR_H: f32 = 56.0;
pub const STATUSBAR_H: f32 = 28.0;
pub const RADIUS_S: f32 = 8.0;
pub const RADIUS_M: f32 = 12.0;
pub const RADIUS_L: f32 = 16.0;

pub fn app_theme(dark: bool) -> Theme {
    let palette = if dark {
        iced::theme::Palette {
            background: BG,
            text: TEXT,
            primary: ACCENT,
            success: SUCCESS,
            danger: DANGER,
        }
    } else {
        iced::theme::Palette {
            background: BG_LIGHT,
            text: TEXT_LIGHT,
            primary: ACCENT_LIGHT,
            success: SUCCESS_LIGHT,
            danger: DANGER_LIGHT,
        }
    };
    Theme::custom("FlyStation".to_string(), palette)
}

/// Whether the palette is dark: in iced 0.13.0 Palette has no is_dark,
/// so we determine it by background luminance.
pub fn palette_is_dark(p: &iced::theme::Palette) -> bool {
    let bg = p.background;
    0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b < 0.5
}

fn dark_flag(theme: &Theme) -> bool {
    palette_is_dark(&theme.palette())
}

/// Semantic colors picked for the active theme (the bright dark-theme
/// variants are unreadable on white, so views should use these helpers).
pub fn success_color(theme: &Theme) -> Color {
    if dark_flag(theme) {
        SUCCESS
    } else {
        SUCCESS_LIGHT
    }
}

pub fn warning_color(theme: &Theme) -> Color {
    if dark_flag(theme) {
        WARNING
    } else {
        WARNING_LIGHT
    }
}

pub fn danger_color(theme: &Theme) -> Color {
    if dark_flag(theme) {
        DANGER
    } else {
        DANGER_LIGHT
    }
}

/// Semantic color when only the dark/light flag is available (canvas
/// widgets built before a `Theme` exists in the view function).
pub fn success_for(dark: bool) -> Color {
    if dark {
        SUCCESS
    } else {
        SUCCESS_LIGHT
    }
}

pub fn warning_for(dark: bool) -> Color {
    if dark {
        WARNING
    } else {
        WARNING_LIGHT
    }
}

pub fn danger_for(dark: bool) -> Color {
    if dark {
        DANGER
    } else {
        DANGER_LIGHT
    }
}

pub fn info_for(dark: bool) -> Color {
    if dark {
        INFO
    } else {
        INFO_LIGHT
    }
}

pub fn muted_for(dark: bool) -> Color {
    if dark {
        TEXT_MUTED
    } else {
        TEXT_MUTED_LIGHT
    }
}

/// Card surface: in dark — SURFACE (#12161F ≈ mix 0.032),
/// border BORDER (mix 0.14); radius 12. In light — pure white cards
/// on the cooler canvas with a clearly visible border.
pub fn card_style(theme: &Theme) -> container::Style {
    let p = theme.palette();
    let dark = palette_is_dark(&p);
    let bg = if dark { SURFACE } else { CARD_LIGHT };
    let border = if dark { BORDER } else { BORDER_LIGHT };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(p.text),
        border: Border {
            color: border,
            width: 1.0,
            radius: RADIUS_M.into(),
        },
        shadow: if dark {
            iced::Shadow::default()
        } else {
            iced::Shadow {
                color: Color::from_rgba(0.06, 0.10, 0.18, 0.08),
                offset: iced::Vector::new(0.0, 2.0),
                blur_radius: 8.0,
            }
        },
    }
}

/// Nested panel (SURFACE2): inspectors, secondary cards.
pub fn surface2_style(theme: &Theme) -> container::Style {
    let p = theme.palette();
    let dark = palette_is_dark(&p);
    let bg = if dark { SURFACE2 } else { SURFACE2_LIGHT };
    let border = if dark { BORDER } else { BORDER_LIGHT };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(p.text),
        border: Border {
            color: border,
            width: 1.0,
            radius: RADIUS_M.into(),
        },
        ..container::Style::default()
    }
}

/// Popover/modal/command palette (OVERLAY #202836, radius 16).
pub fn overlay_style(theme: &Theme) -> container::Style {
    let p = theme.palette();
    let dark = palette_is_dark(&p);
    let bg = if dark { OVERLAY } else { OVERLAY_LIGHT };
    let border = if dark {
        BORDER_HOVER
    } else {
        BORDER_HOVER_LIGHT
    };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(p.text),
        border: Border {
            color: border,
            width: if dark { 1.0 } else { 1.5 },
            radius: RADIUS_L.into(),
        },
        shadow: iced::Shadow {
            color: Color::from_rgba(0.02, 0.05, 0.12, if dark { 0.45 } else { 0.22 }),
            offset: iced::Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
    }
}

/// Compact status-bar notification pill: kind-tinted OVERLAY surface with
/// a matching border; designed to fit inside the 28px bottom bar.
pub fn status_toast_style(accent: Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let p = theme.palette();
        let dark = palette_is_dark(&p);
        let bg = if dark {
            mix(OVERLAY, accent, 0.14)
        } else {
            mix(OVERLAY_LIGHT, accent, 0.12)
        };
        let border = mix(bg, accent, if dark { 0.55 } else { 0.70 });
        container::Style {
            background: Some(Background::Color(bg)),
            text_color: Some(p.text),
            border: Border {
                color: border,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..container::Style::default()
        }
    }
}

/// Muted text (captions, explanations): TEXT_DIM in dark, dark slate in light.
pub fn muted_style(theme: &Theme) -> text::Style {
    let p = theme.palette();
    text::Style {
        color: Some(if palette_is_dark(&p) {
            TEXT_DIM
        } else {
            TEXT_DIM_LIGHT
        }),
    }
}

/// Very muted text (TEXT_MUTED): status hints.
pub fn faint_style(theme: &Theme) -> text::Style {
    let p = theme.palette();
    text::Style {
        color: Some(if palette_is_dark(&p) {
            TEXT_MUTED
        } else {
            TEXT_MUTED_LIGHT
        }),
    }
}

/// Accent text (headings, active values).
pub fn accent_style(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(theme.palette().primary),
    }
}

pub fn danger_style(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(danger_color(theme)),
    }
}

pub fn success_style(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(success_color(theme)),
    }
}

pub fn warning_style(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(warning_color(theme)),
    }
}

/// Primary button: cyan (a cyan→blue gradient is not achievable with a single
/// Background in iced — hover shifts toward INFO, which gives the same feel).
pub fn primary_style(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let dark = palette_is_dark(&p);
    let base = p.primary;
    let info = if dark { INFO } else { INFO_LIGHT };
    let bg = match status {
        button::Status::Hovered => mix(base, info, 0.45),
        button::Status::Pressed => mix(base, p.background, 0.18),
        button::Status::Disabled => mix(base, p.background, 0.55),
        _ => base,
    };
    let on = if dark {
        ON_ACCENT_DARK
    } else {
        ON_ACCENT_LIGHT
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if status == button::Status::Disabled {
            mix(on, bg, 0.5)
        } else {
            on
        },
        border: Border {
            color: bg,
            width: 1.0,
            radius: RADIUS_S.into(),
        },
        ..button::Style::default()
    }
}

/// Transparent button (ghost): hover — SURFACE2 + BORDER_HOVER border.
pub fn ghost_style(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let dark = palette_is_dark(&p);
    let bg = match status {
        button::Status::Hovered => mix(p.background, p.text, if dark { 0.068 } else { 0.08 }),
        button::Status::Pressed => mix(p.background, p.text, if dark { 0.10 } else { 0.13 }),
        _ => Color::TRANSPARENT,
    };
    let border_c = match status {
        button::Status::Hovered => mix(p.background, p.text, if dark { 0.21 } else { 0.32 }),
        _ => Color::TRANSPARENT,
    };
    button::Style {
        background: if bg.a > 0.0 {
            Some(Background::Color(bg))
        } else {
            None
        },
        text_color: mix(p.background, p.text, if dark { 0.85 } else { 0.95 }),
        border: Border {
            color: border_c,
            width: 1.0,
            radius: RADIUS_S.into(),
        },
        ..button::Style::default()
    }
}

/// Navigation button: active — accent stripe fill + a 2px accent
/// focus ring for gamepad focus.
#[allow(dead_code)] // compatibility alias for nav_style_focused(false)
pub fn nav_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    nav_style_focused(active, false)
}

pub fn nav_style_focused(
    active: bool,
    focused: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let p = theme.palette();
        let dark = palette_is_dark(&p);
        let (bg, fg, border_c, border_w) = if active {
            (
                mix(p.background, p.primary, 0.16),
                p.primary,
                p.primary,
                1.0,
            )
        } else {
            let bg = match status {
                button::Status::Hovered => {
                    mix(p.background, p.text, if dark { 0.06 } else { 0.09 })
                }
                button::Status::Pressed => {
                    mix(p.background, p.text, if dark { 0.10 } else { 0.14 })
                }
                _ => p.background,
            };
            (
                bg,
                mix(p.background, p.text, if dark { 0.75 } else { 0.84 }),
                if dark {
                    mix(p.background, p.text, 0.14)
                } else {
                    BORDER_LIGHT
                },
                if focused { 2.0 } else { 1.0 },
            )
        };
        let (border_c, border_w) = if focused {
            (p.primary, 2.0)
        } else {
            (border_c, border_w)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border {
                color: border_c,
                width: border_w,
                radius: RADIUS_S.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Chip toggle (views, panels, modes): active — accent
/// outline and text, inactive — neutral SURFACE2 fill.
pub fn chip_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let p = theme.palette();
        let dark = palette_is_dark(&p);
        let border_color = if active {
            p.primary
        } else if dark {
            mix(p.background, p.text, 0.14)
        } else {
            BORDER_LIGHT
        };
        let bg = match status {
            button::Status::Hovered => mix(p.background, p.text, if dark { 0.068 } else { 0.09 }),
            button::Status::Pressed => mix(p.background, p.text, if dark { 0.10 } else { 0.14 }),
            _ if active => mix(p.background, p.primary, if dark { 0.05 } else { 0.14 }),
            _ => mix(p.background, p.text, if dark { 0.032 } else { 0.05 }),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                p.primary
            } else {
                mix(p.background, p.text, if dark { 0.8 } else { 0.9 })
            },
            border: Border {
                color: border_color,
                width: 1.0,
                radius: RADIUS_S.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Neutral action button (Save, Refresh…).
pub fn secondary_style(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let dark = palette_is_dark(&p);
    let bg = match status {
        button::Status::Hovered => mix(p.background, p.text, if dark { 0.068 } else { 0.10 }),
        button::Status::Pressed => mix(p.background, p.text, if dark { 0.10 } else { 0.14 }),
        button::Status::Disabled => mix(p.background, p.text, if dark { 0.03 } else { 0.04 }),
        _ => mix(p.background, p.text, if dark { 0.045 } else { 0.075 }),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if status == button::Status::Disabled {
            mix(p.background, p.text, if dark { 0.35 } else { 0.46 })
        } else {
            p.text
        },
        border: Border {
            color: if dark {
                mix(p.background, p.text, 0.14)
            } else {
                BORDER_LIGHT
            },
            width: 1.0,
            radius: RADIUS_S.into(),
        },
        ..button::Style::default()
    }
}

/// Dangerous action (delete, confirm deletion).
pub fn danger_style_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let dark = palette_is_dark(&p);
    let bg = match status {
        button::Status::Hovered => mix(p.background, p.danger, if dark { 0.22 } else { 0.20 }),
        button::Status::Pressed => mix(p.background, p.danger, if dark { 0.30 } else { 0.28 }),
        _ => mix(p.background, p.danger, if dark { 0.12 } else { 0.10 }),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: p.danger,
        border: Border {
            color: mix(p.background, p.danger, if dark { 0.4 } else { 0.65 }),
            width: 1.0,
            radius: RADIUS_S.into(),
        },
        ..button::Style::default()
    }
}

/// Custom scrollbar colors: thumb border_hover, hover/drag — accent,
/// track transparent. The width is set by [`thin_scrollable`] (4 px rail
/// and scroller, embedded with a 6 px gap); this style only colors it.
pub fn scrollable_style(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let p = theme.palette();
    let dark = dark_flag(theme);
    let thumb = match status {
        scrollable::Status::Active => mix(p.background, p.text, if dark { 0.14 } else { 0.30 }),
        scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. } => p.primary,
    };
    let rail = |color: Color| scrollable::Rail {
        background: None,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
        scroller: scrollable::Scroller {
            color,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 4.0.into(),
            },
        },
    };
    let _ = dark;
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail(thumb),
        horizontal_rail: rail(thumb),
        gap: None,
    }
}

/// Thin embedded scrollbar (user report 2026-12-19): iced's default
/// scrollbar is 10 px wide and floats OVER the content, covering the right
/// edge of settings panels (sticks/triggers/gyro inspectors). A 4 px rail
/// and scroller with a 6 px spacing is embedded into the layout instead:
/// it reserves its own space and never overlaps the content. The rail is
/// transparent and the scroller is hidden when nothing overflows, so an
/// always-present embedded scrollbar stays invisible on short pages.
pub fn thin_scrollable<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> scrollable::Scrollable<'a, Message> {
    scrollable(content)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(4.0)
                .scroller_width(4.0)
                .spacing(6),
        ))
        .style(scrollable_style)
}

/// Custom slider: rail SURFACE2/BORDER, accent fill,
/// handle — circular with an accent outline (2px focus ring while dragging).
pub fn slider_style(theme: &Theme, status: slider::Status) -> slider::Style {
    let p = theme.palette();
    let dark = dark_flag(theme);
    let filled = p.primary;
    let empty = if dark {
        BORDER
    } else {
        mix(p.background, p.text, 0.32)
    };
    let border_w = if status == slider::Status::Dragged {
        2.0
    } else {
        1.5
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(filled), Background::Color(empty)),
            width: 4.0,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: 2.0.into(),
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 8.0 },
            background: Background::Color(if dark { SURFACE2 } else { p.background }),
            border_width: border_w,
            border_color: p.primary,
        },
    }
}

/// Custom input field: SURFACE2, border BORDER→BORDER_HOVER/active=accent.
pub fn text_input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let p = theme.palette();
    let dark = dark_flag(theme);
    let border_c = match status {
        text_input::Status::Focused => p.primary,
        text_input::Status::Hovered => {
            if dark {
                mix(p.background, p.text, 0.21)
            } else {
                BORDER_HOVER_LIGHT
            }
        }
        _ => {
            if dark {
                mix(p.background, p.text, 0.14)
            } else {
                BORDER_LIGHT
            }
        }
    };
    text_input::Style {
        background: Background::Color(if dark { SURFACE } else { CARD_LIGHT }),
        border: Border {
            color: border_c,
            width: if status == text_input::Status::Focused {
                2.0
            } else {
                1.0
            },
            radius: RADIUS_S.into(),
        },
        icon: if dark {
            mix(p.background, p.text, 0.6)
        } else {
            TEXT_DIM_LIGHT
        },
        placeholder: if dark {
            mix(p.background, p.text, 0.38)
        } else {
            TEXT_MUTED_LIGHT
        },
        value: p.text,
        selection: p.primary,
    }
}

/// Linear blend of two colors (t: 0 → a, 1 → b).
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_endpoints_and_clamp() {
        let a = Color::BLACK;
        let b = Color::WHITE;
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
        assert_eq!(mix(a, b, -1.0), a);
        assert_eq!(mix(a, b, 2.0), b);
    }

    #[test]
    fn themes_have_opposite_darkness() {
        assert!(palette_is_dark(&app_theme(true).palette()));
        assert!(!palette_is_dark(&app_theme(false).palette()));
    }

    fn linear_channel(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(c: Color) -> f32 {
        0.2126 * linear_channel(c.r) + 0.7152 * linear_channel(c.g) + 0.0722 * linear_channel(c.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (la, lb) = (luminance(a), luminance(b));
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn light_theme_has_strong_contrast() {
        assert!(contrast(TEXT_LIGHT, CARD_LIGHT) >= 12.0);
        assert!(contrast(TEXT_DIM_LIGHT, CARD_LIGHT) >= 7.0);
        assert!(contrast(TEXT_MUTED_LIGHT, BG_LIGHT) >= 4.5);
        assert!(contrast(BORDER_LIGHT, CARD_LIGHT) >= 1.5);
        for (name, color) in [
            ("accent", ACCENT_LIGHT),
            ("success", SUCCESS_LIGHT),
            ("warning", WARNING_LIGHT),
            ("danger", DANGER_LIGHT),
            ("info", INFO_LIGHT),
        ] {
            assert!(
                contrast(color, CARD_LIGHT) >= 4.5,
                "{name} contrast on white is too low"
            );
        }
    }

    #[test]
    fn dark_tokens_match_spec() {
        // Mockup tokens: bg #0B0E14, accent #22D3EE, shift layers.
        assert_eq!(BG, hex(0x0B, 0x0E, 0x14));
        assert_eq!(ACCENT, hex(0x22, 0xD3, 0xEE));
        assert_eq!(ACCENT2, hex(0x7C, 0x5C, 0xFF));
        assert_eq!(layer_color(0), ACCENT);
        assert_eq!(layer_color(1), hex(0xF4, 0x72, 0xB6));
        assert_eq!(layer_color(4), hex(0x34, 0xD3, 0x99));
        assert_eq!(layer_color(5), layer_color(1));
    }

    #[test]
    fn custom_styles_build_for_both_themes() {
        for dark in [true, false] {
            let th = app_theme(dark);
            let _ = scrollable_style(&th, scrollable::Status::Active);
            let _ = slider_style(&th, slider::Status::Active);
            let _ = slider_style(&th, slider::Status::Dragged);
            let _ = text_input_style(&th, text_input::Status::Active);
            let _ = text_input_style(&th, text_input::Status::Focused);
            let _ = overlay_style(&th);
            let _ = card_style(&th);
            let _ = ghost_style(&th, button::Status::Active);
        }
    }

    #[test]
    fn thin_scrollable_builds_into_element() {
        // Smoke: the thin embedded scrollbar helper (4 px rail/scroller,
        // 6 px spacing — never floats over the content) builds into an
        // Element for any message type.
        let el: Element<'_, ()> = thin_scrollable(text("content")).into();
        let _ = el;
    }
}
