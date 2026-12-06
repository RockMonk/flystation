//! Тема FlyStation (UI 2.0): графитовая тёмная / светлая палитра
//! с нейтральным шалфейным акцентом — не похожим на циан reWASD
//! и оранжевый Flydigi. Helpers стилей для карточек, навигации,
//! чипов и основных кнопок; страницы используют их вместо дефолтных
//! виджетов, чтобы интерфейс был единым.

use iced::widget::{button, container, text};
use iced::{Background, Border, Color, Theme};

pub const ACCENT_DARK: Color = Color::from_rgb(0.56, 0.74, 0.62); // #8FBC9F шалфей
pub const ACCENT_LIGHT: Color = Color::from_rgb(0.20, 0.45, 0.32); // #337351 глубже для контраста на белом
pub const ON_ACCENT_DARK: Color = Color::from_rgb(0.06, 0.14, 0.10);
pub const ON_ACCENT_LIGHT: Color = Color::WHITE;
pub const SUCCESS: Color = Color::from_rgb(0.25, 0.73, 0.31);
pub const DANGER: Color = Color::from_rgb(0.97, 0.32, 0.29);
pub const WARNING: Color = Color::from_rgb(0.82, 0.60, 0.13);

pub fn app_theme(dark: bool) -> Theme {
    let palette = if dark {
        iced::theme::Palette {
            background: Color::from_rgb(0.078, 0.086, 0.102), // #14161A
            text: Color::from_rgb(0.90, 0.91, 0.93),          // #E6E8EC
            primary: ACCENT_DARK,
            success: SUCCESS,
            danger: DANGER,
        }
    } else {
        iced::theme::Palette {
            background: Color::from_rgb(1.0, 1.0, 1.0), // #FFFFFF белый для контраста
            text: Color::from_rgb(0.078, 0.086, 0.102), // #14161A почти чёрный
            primary: ACCENT_LIGHT,
            success: SUCCESS,
            danger: DANGER,
        }
    };
    Theme::custom("FlyStation".to_string(), palette)
}

/// Тёмная ли палитра: в iced 0.13.0 у Palette нет is_dark,
/// определяем по яркости фона.
pub fn palette_is_dark(p: &iced::theme::Palette) -> bool {
    let bg = p.background;
    0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b < 0.5
}

/// Панель/карточка: фон чуть светлее (тёмная) или серее (светлая)
/// основного фона, заметная граница, радиус 12.
pub fn card_style(theme: &Theme) -> container::Style {
    let p = theme.palette();
    let dark = palette_is_dark(&p);
    let bg = mix(p.background, p.text, if dark { 0.045 } else { 0.035 });
    let border = mix(p.background, p.text, if dark { 0.14 } else { 0.30 });
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(p.text),
        border: Border {
            color: border,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..container::Style::default()
    }
}

/// Приглушённый текст (подписи, пояснения): в светлой теме темнее,
/// чтобы не выглядел блеклым.
pub fn muted_style(theme: &Theme) -> text::Style {
    let p = theme.palette();
    let t = if palette_is_dark(&p) { 0.62 } else { 0.52 };
    text::Style {
        color: Some(mix(p.background, p.text, t)),
    }
}

/// Акцентный текст (заголовки, активные значения).
pub fn accent_style(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(theme.palette().primary),
    }
}

pub fn danger_style(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(theme.palette().danger),
    }
}

/// Основная кнопка (Применить): акцентная заливка, тёмный текст.
pub fn primary_style(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let base = p.primary;
    let bg = match status {
        button::Status::Hovered => mix(base, p.text, 0.12),
        button::Status::Pressed => mix(base, p.background, 0.15),
        button::Status::Disabled => mix(base, p.background, 0.55),
        _ => base,
    };
    let on = if palette_is_dark(&p) {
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
            radius: 8.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

/// Кнопка навигации: активная — акцентная полоса-заливка,
/// неактивная — прозрачная с приглушённым текстом.
pub fn nav_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let p = theme.palette();
        if active {
            let bg = mix(
                p.background,
                p.primary,
                if palette_is_dark(&p) { 0.16 } else { 0.12 },
            );
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: p.primary,
                border: Border {
                    radius: 8.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        } else {
            let bg = match status {
                button::Status::Hovered => mix(p.background, p.text, 0.06),
                button::Status::Pressed => mix(p.background, p.text, 0.10),
                _ => p.background,
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: mix(
                    p.background,
                    p.text,
                    if palette_is_dark(&p) { 0.75 } else { 0.62 },
                ),
                border: Border {
                    radius: 8.0.into(),
                    ..Border::default()
                },
                ..button::Style::default()
            }
        }
    }
}

/// Чип-переключатель (виды, панели, режимы): активный — акцентная
/// обводка и текст, неактивный — нейтральная заливка.
pub fn chip_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let p = theme.palette();
        let dark = palette_is_dark(&p);
        let border_color = if active {
            p.primary
        } else {
            mix(p.background, p.text, if dark { 0.16 } else { 0.30 })
        };
        let bg = match status {
            button::Status::Hovered => mix(p.background, p.text, 0.08),
            button::Status::Pressed => mix(p.background, p.text, 0.12),
            _ => mix(p.background, p.text, if active { 0.05 } else { 0.03 }),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                p.primary
            } else {
                mix(p.background, p.text, if dark { 0.8 } else { 0.7 })
            },
            border: Border {
                color: border_color,
                width: 1.0,
                radius: 8.0.into(),
            },
            ..button::Style::default()
        }
    }
}

/// Нейтральная кнопка действия (Сохранить, Обновить…).
pub fn secondary_style(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let bg = match status {
        button::Status::Hovered => mix(p.background, p.text, 0.10),
        button::Status::Pressed => mix(p.background, p.text, 0.14),
        button::Status::Disabled => mix(p.background, p.text, 0.03),
        _ => mix(p.background, p.text, 0.06),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if status == button::Status::Disabled {
            mix(p.background, p.text, 0.35)
        } else {
            p.text
        },
        border: Border {
            color: mix(
                p.background,
                p.text,
                if palette_is_dark(&p) { 0.16 } else { 0.28 },
            ),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..button::Style::default()
    }
}

/// Опасное действие (удалить, подтвердить удаление).
pub fn danger_style_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let bg = match status {
        button::Status::Hovered => mix(p.background, p.danger, 0.22),
        button::Status::Pressed => mix(p.background, p.danger, 0.30),
        _ => mix(p.background, p.danger, 0.12),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: p.danger,
        border: Border {
            color: mix(p.background, p.danger, 0.4),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..button::Style::default()
    }
}

/// Линейная смесь двух цветов (t: 0 → a, 1 → b).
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
}
