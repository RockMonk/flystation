//! Vector icons on canvas. The iced font (Fira Sans) does not contain
//! the glyphs ↩ ↪ ● ▾ ▸ — they rendered as empty squares, so
//! all icon symbols are drawn as paths. The icon coordinate system is
//! 24×24, the widget scales it to its size; the color comes from
//! the theme (tone) or is set explicitly (dot).

use crate::theme;
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, LineCap, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Undo,
    Redo,
    Close,
    ChevronDown,
    ChevronRight,
    /// Profile list (navigation).
    Profiles,
    /// Gamepad ("Mapping" navigation).
    Mapping,
    /// Sun/brightness ("Lighting" navigation).
    Light,
    /// Sliders ("Settings" navigation).
    Settings,
    /// ABXY buttons ("Buttons" navigation).
    Buttons,
    /// Stick: circle, center dot and tick marks ("Sticks" navigation).
    Sticks,
    /// Triggers: two vertical bars ("Triggers" navigation).
    Triggers,
    /// Gyroscope: circle with an arrow ("Gyroscope" navigation).
    Gyro,
    /// Macros: lightning bolt ("Macros" navigation).
    Macros,
    /// Rumble: concentric arcs ("Rumble" navigation).
    Rumble,
    /// Tester: activity line ("Tester" navigation).
    Tester,
    /// Pause: two vertical bars (top bar).
    Pause,
    /// Search (command palette Ctrl+K).
    Search,
}

/// Icon color from the theme palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Text,
    Muted,
    Accent,
}

fn tone_color(tone: Tone, p: &iced::theme::Palette) -> Color {
    match tone {
        Tone::Text => p.text,
        Tone::Muted => theme::mix(p.background, p.text, 0.62),
        Tone::Accent => p.primary,
    }
}

struct IconCanvas {
    icon: Icon,
    tone: Tone,
}

pub fn icon<'a, M: Clone + 'a>(kind: Icon, size: f32, tone: Tone) -> Element<'a, M> {
    canvas::Canvas::new(IconCanvas { icon: kind, tone })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

struct DotCanvas {
    color: Color,
}

/// Colored status dot (replacement for the ● glyph).
pub fn dot<'a, M: Clone + 'a>(color: Color, size: f32) -> Element<'a, M> {
    canvas::Canvas::new(DotCanvas { color })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Mouse part for the icon: highlighted with the accent color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MousePart {
    Left,
    Right,
    Middle,
    Side,
    Extra,
    WheelUp,
    WheelDown,
}

impl MousePart {
    pub fn from_code(code: &str) -> Option<Self> {
        Some(match code {
            "BTN_LEFT" => Self::Left,
            "BTN_RIGHT" => Self::Right,
            "BTN_MIDDLE" => Self::Middle,
            "BTN_SIDE" => Self::Side,
            "BTN_EXTRA" => Self::Extra,
            "BTN_WHEEL_UP" => Self::WheelUp,
            "BTN_WHEEL_DOWN" => Self::WheelDown,
            _ => return None,
        })
    }
}

struct MouseCanvas {
    part: Option<MousePart>,
}

/// Vector mouse with the selected button/wheel highlighted.
pub fn mouse<'a, M: Clone + 'a>(part: Option<MousePart>, size: f32) -> Element<'a, M> {
    canvas::Canvas::new(MouseCanvas { part })
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

fn scaled_frame(renderer: &Renderer, bounds: Rectangle) -> Frame {
    let mut frame = Frame::new(renderer, bounds.size());
    let s = bounds.width.min(bounds.height) / 24.0;
    frame.translate(Vector::new(
        (bounds.width - 24.0 * s) / 2.0,
        (bounds.height - 24.0 * s) / 2.0,
    ));
    frame.scale(s);
    frame
}

fn stroke(color: Color, width: f32) -> Stroke<'static> {
    Stroke::default()
        .with_color(color)
        .with_width(width)
        .with_line_cap(LineCap::Round)
}

impl<Message> canvas::Program<Message> for IconCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let color = tone_color(self.tone, &theme.palette());
        let mut frame = scaled_frame(renderer, bounds);
        let s = stroke(color, 1.5);
        match self.icon {
            Icon::Undo => {
                let tail = Path::new(|b| {
                    b.move_to(Point::new(20.0, 17.0));
                    b.bezier_curve_to(
                        Point::new(20.0, 11.0),
                        Point::new(16.0, 8.0),
                        Point::new(10.0, 8.0),
                    );
                    b.line_to(Point::new(5.0, 8.0));
                });
                let head = Path::new(|b| {
                    b.move_to(Point::new(9.0, 4.0));
                    b.line_to(Point::new(5.0, 8.0));
                    b.line_to(Point::new(9.0, 12.0));
                });
                frame.stroke(&tail, s);
                frame.stroke(&head, s);
            }
            Icon::Redo => {
                let tail = Path::new(|b| {
                    b.move_to(Point::new(4.0, 17.0));
                    b.bezier_curve_to(
                        Point::new(4.0, 11.0),
                        Point::new(8.0, 8.0),
                        Point::new(14.0, 8.0),
                    );
                    b.line_to(Point::new(19.0, 8.0));
                });
                let head = Path::new(|b| {
                    b.move_to(Point::new(15.0, 4.0));
                    b.line_to(Point::new(19.0, 8.0));
                    b.line_to(Point::new(15.0, 12.0));
                });
                frame.stroke(&tail, s);
                frame.stroke(&head, s);
            }
            Icon::Close => {
                let x = Path::new(|b| {
                    b.move_to(Point::new(6.0, 6.0));
                    b.line_to(Point::new(18.0, 18.0));
                    b.move_to(Point::new(18.0, 6.0));
                    b.line_to(Point::new(6.0, 18.0));
                });
                frame.stroke(&x, s);
            }
            Icon::ChevronDown => {
                let p = Path::new(|b| {
                    b.move_to(Point::new(6.0, 9.0));
                    b.line_to(Point::new(12.0, 15.0));
                    b.line_to(Point::new(18.0, 9.0));
                });
                frame.stroke(&p, s);
            }
            Icon::ChevronRight => {
                let p = Path::new(|b| {
                    b.move_to(Point::new(9.0, 6.0));
                    b.line_to(Point::new(15.0, 12.0));
                    b.line_to(Point::new(9.0, 18.0));
                });
                frame.stroke(&p, s);
            }
            Icon::Profiles => {
                for y in [6.0, 12.0, 18.0] {
                    frame.fill(&Path::circle(Point::new(5.0, y), 1.4), color);
                    let line = Path::new(|b| {
                        b.move_to(Point::new(9.0, y));
                        b.line_to(Point::new(20.0, y));
                    });
                    frame.stroke(&line, s);
                }
            }
            Icon::Mapping => {
                let body = Path::rounded_rectangle(
                    Point::new(2.0, 7.0),
                    Size::new(20.0, 10.0),
                    5.0.into(),
                );
                frame.stroke(&body, s);
                frame.fill(&Path::circle(Point::new(8.0, 12.0), 1.8), color);
                frame.fill(&Path::circle(Point::new(16.0, 12.0), 1.8), color);
            }
            Icon::Light => {
                frame.stroke(&Path::circle(Point::new(12.0, 12.0), 4.5), s);
                for k in 0..8 {
                    let a = (k as f32) * std::f32::consts::FRAC_PI_4;
                    let (sin, cos) = a.sin_cos();
                    let ray = Path::new(|b| {
                        b.move_to(Point::new(12.0 + cos * 6.8, 12.0 + sin * 6.8));
                        b.line_to(Point::new(12.0 + cos * 9.2, 12.0 + sin * 9.2));
                    });
                    frame.stroke(&ray, s);
                }
            }
            Icon::Buttons => {
                for (x, y) in [(12.0, 5.0), (18.0, 12.0), (12.0, 19.0), (6.0, 12.0)] {
                    frame.stroke(&Path::circle(Point::new(x, y), 2.6), s);
                }
                frame.fill(&Path::circle(Point::new(12.0, 12.0), 1.3), color);
            }
            Icon::Sticks => {
                frame.stroke(&Path::circle(Point::new(12.0, 12.0), 8.5), s);
                frame.fill(&Path::circle(Point::new(12.0, 12.0), 2.0), color);
                for (x, y) in [(12.0, 2.6), (12.0, 21.4), (2.6, 12.0), (21.4, 12.0)] {
                    frame.fill(&Path::circle(Point::new(x, y), 1.1), color);
                }
            }
            Icon::Triggers => {
                for (x, h) in [(7.0, 13.0), (16.0, 18.0)] {
                    let bar = Path::new(|b| {
                        b.move_to(Point::new(x, 21.0));
                        b.line_to(Point::new(x, 21.0 - h));
                    });
                    frame.stroke(&bar, s);
                    frame.fill(&Path::circle(Point::new(x, 21.0 - h), 2.4), color);
                }
            }
            Icon::Gyro => {
                frame.stroke(&Path::circle(Point::new(12.0, 12.0), 8.0), s);
                let arrow = Path::new(|b| {
                    b.move_to(Point::new(19.5, 8.5));
                    b.line_to(Point::new(20.0, 12.0));
                    b.line_to(Point::new(16.5, 11.0));
                });
                frame.stroke(&arrow, s);
                frame.fill(&Path::circle(Point::new(12.0, 12.0), 1.6), color);
            }
            Icon::Macros => {
                let bolt = Path::new(|b| {
                    b.move_to(Point::new(13.0, 2.5));
                    b.line_to(Point::new(5.5, 13.5));
                    b.line_to(Point::new(10.5, 13.5));
                    b.line_to(Point::new(9.0, 21.5));
                    b.line_to(Point::new(18.5, 10.0));
                    b.line_to(Point::new(13.5, 10.0));
                    b.close();
                });
                frame.stroke(&bolt, s);
            }
            Icon::Rumble => {
                for r in [3.5, 6.5, 9.5] {
                    frame.stroke(&Path::circle(Point::new(12.0, 12.0), r), s);
                }
                frame.fill(&Path::circle(Point::new(12.0, 12.0), 1.8), color);
            }
            Icon::Tester => {
                let wave = Path::new(|b| {
                    b.move_to(Point::new(2.5, 12.0));
                    b.line_to(Point::new(8.0, 12.0));
                    b.line_to(Point::new(10.5, 5.0));
                    b.line_to(Point::new(14.0, 19.0));
                    b.line_to(Point::new(16.5, 12.0));
                    b.line_to(Point::new(21.5, 12.0));
                });
                frame.stroke(&wave, s);
            }
            Icon::Pause => {
                for x in [8.0, 14.5] {
                    let bar = Path::new(|b| {
                        b.move_to(Point::new(x, 5.0));
                        b.line_to(Point::new(x, 19.0));
                    });
                    frame.stroke(&bar, s);
                }
            }
            Icon::Search => {
                frame.stroke(&Path::circle(Point::new(10.5, 10.5), 6.5), s);
                let handle = Path::new(|b| {
                    b.move_to(Point::new(15.5, 15.5));
                    b.line_to(Point::new(21.0, 21.0));
                });
                frame.stroke(&handle, s);
            }
            Icon::Settings => {
                for (y, knob) in [(6.0, 8.0), (12.0, 15.0), (18.0, 10.0)] {
                    let line = Path::new(|b| {
                        b.move_to(Point::new(3.0, y));
                        b.line_to(Point::new(21.0, y));
                    });
                    frame.stroke(&line, s);
                    frame.fill(&Path::circle(Point::new(knob, y), 2.2), color);
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

impl<Message> canvas::Program<Message> for DotCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let r = bounds.width.min(bounds.height) * 0.42;
        frame.fill(
            &Path::circle(Point::new(bounds.width / 2.0, bounds.height / 2.0), r),
            self.color,
        );
        vec![frame.into_geometry()]
    }
}

impl<Message> canvas::Program<Message> for MouseCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let p = theme.palette();
        let outline = theme::mix(p.background, p.text, 0.75);
        let accent = p.primary;
        let mut frame = scaled_frame(renderer, bounds);

        // Mouse body and button separators.
        let body = Path::rounded_rectangle(Point::new(6.0, 3.0), Size::new(12.0, 18.0), 6.0.into());
        frame.stroke(&body, stroke(outline, 1.6));
        let split = Path::new(|b| {
            b.move_to(Point::new(12.0, 3.0));
            b.line_to(Point::new(12.0, 9.5));
            b.move_to(Point::new(6.0, 9.5));
            b.line_to(Point::new(18.0, 9.5));
        });
        frame.stroke(&split, stroke(outline, 1.2));
        let wheel = Path::rounded_rectangle(Point::new(10.6, 4.6), Size::new(2.8, 4.4), 1.4.into());
        frame.stroke(&wheel, stroke(outline, 1.2));

        // Highlight of the selected part.
        let highlight = |frame: &mut Frame, path: Path| frame.fill(&path, accent);
        match self.part {
            Some(MousePart::Left) => highlight(
                &mut frame,
                Path::rounded_rectangle(Point::new(6.8, 3.8), Size::new(4.6, 5.2), 2.5.into()),
            ),
            Some(MousePart::Right) => highlight(
                &mut frame,
                Path::rounded_rectangle(Point::new(12.6, 3.8), Size::new(4.6, 5.2), 2.5.into()),
            ),
            Some(MousePart::Middle) => highlight(
                &mut frame,
                Path::rounded_rectangle(Point::new(10.6, 4.6), Size::new(2.8, 4.4), 1.4.into()),
            ),
            Some(MousePart::Side) => highlight(
                &mut frame,
                Path::rounded_rectangle(Point::new(3.0, 10.0), Size::new(2.4, 4.0), 1.2.into()),
            ),
            Some(MousePart::Extra) => highlight(
                &mut frame,
                Path::rounded_rectangle(Point::new(3.0, 15.0), Size::new(2.4, 4.0), 1.2.into()),
            ),
            Some(MousePart::WheelUp) => {
                highlight(
                    &mut frame,
                    Path::rounded_rectangle(Point::new(10.6, 4.6), Size::new(2.8, 4.4), 1.4.into()),
                );
                let arrow = Path::new(|b| {
                    b.move_to(Point::new(9.0, 2.4));
                    b.line_to(Point::new(12.0, 0.5));
                    b.line_to(Point::new(15.0, 2.4));
                });
                frame.stroke(&arrow, stroke(accent, 1.6));
            }
            Some(MousePart::WheelDown) => {
                highlight(
                    &mut frame,
                    Path::rounded_rectangle(Point::new(10.6, 4.6), Size::new(2.8, 4.4), 1.4.into()),
                );
                let arrow = Path::new(|b| {
                    b.move_to(Point::new(9.0, 21.6));
                    b.line_to(Point::new(12.0, 23.5));
                    b.line_to(Point::new(15.0, 21.6));
                });
                frame.stroke(&arrow, stroke(accent, 1.6));
            }
            None => {}
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_part_covers_all_engine_codes() {
        for code in vdev::MOUSE_BUTTON_NAMES {
            assert!(MousePart::from_code(code).is_some(), "код {code}");
        }
        assert!(MousePart::from_code("BTN_FOO").is_none());
    }
}
