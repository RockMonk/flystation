//! Схема пада Vader 4 Pro на canvas (этап 6.3): вид сверху и сзади
//! (M1–M4), клик выбирает кнопку, нажатые кнопки из LiveState
//! подсвечиваются. Координаты — в условной сетке 640x360, canvas
//! создаётся именно такого размера.

use iced::alignment::{Horizontal, Vertical};
use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Text};
use iced::{Color, Point, Rectangle, Renderer, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadView {
    #[default]
    Top,
    Back,
}

/// Позиция и радиус кнопки на схеме: (x, y, r).
pub fn button_pos(name: &str, view: PadView) -> Option<(f32, f32, f32)> {
    let pos = match (view, name) {
        (PadView::Top, "LT") => (70.0, 36.0, 22.0),
        (PadView::Top, "LB") => (70.0, 84.0, 20.0),
        (PadView::Top, "RT") => (570.0, 36.0, 22.0),
        (PadView::Top, "RB") => (570.0, 84.0, 20.0),
        (PadView::Top, "LS") => (185.0, 150.0, 26.0),
        (PadView::Top, "RS") => (420.0, 215.0, 26.0),
        (PadView::Top, "BACK") => (255.0, 105.0, 13.0),
        (PadView::Top, "START") => (385.0, 105.0, 13.0),
        (PadView::Top, "GUIDE") => (320.0, 150.0, 14.0),
        (PadView::Top, "Y") => (505.0, 120.0, 19.0),
        (PadView::Top, "X") => (465.0, 160.0, 19.0),
        (PadView::Top, "B") => (545.0, 160.0, 19.0),
        (PadView::Top, "A") => (505.0, 200.0, 19.0),
        (PadView::Top, "C") => (285.0, 235.0, 15.0),
        (PadView::Top, "Z") => (355.0, 235.0, 15.0),
        (PadView::Back, "M1") => (205.0, 180.0, 24.0),
        (PadView::Back, "M2") => (255.0, 235.0, 24.0),
        (PadView::Back, "M3") => (435.0, 180.0, 24.0),
        (PadView::Back, "M4") => (385.0, 235.0, 24.0),
        (PadView::Back, "LT") => (70.0, 36.0, 22.0),
        (PadView::Back, "RT") => (570.0, 36.0, 22.0),
        (PadView::Back, "LB") => (70.0, 84.0, 20.0),
        (PadView::Back, "RB") => (570.0, 84.0, 20.0),
        _ => return None,
    };
    Some(pos)
}

#[derive(Debug, Clone)]
pub struct PadDiagram {
    pub pressed: Vec<String>,
    pub selected: Option<String>,
    pub view: PadView,
}

impl canvas::Program<String> for PadDiagram {
    type State = ();

    fn update(
        &self,
        _state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<String>) {
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
            if let Some(p) = cursor.position_in(bounds) {
                for (name, _) in input_engine::engine::ALL_BUTTONS {
                    if let Some((x, y, r)) = button_pos(name, self.view) {
                        let dx = p.x - x;
                        let dy = p.y - y;
                        if dx * dx + dy * dy <= r * r {
                            return (canvas::event::Status::Captured, Some(name.to_string()));
                        }
                    }
                }
            }
        }
        (canvas::event::Status::Ignored, None)
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let body = Path::rounded_rectangle(
            Point::new(40.0, 60.0),
            iced::Size::new(560.0, 240.0),
            60.0.into(),
        );
        frame.fill(&body, Color::from_rgb(0.16, 0.17, 0.20));
        frame.stroke(
            &body,
            canvas::Stroke::default()
                .with_color(Color::from_rgb(0.45, 0.47, 0.52))
                .with_width(2.0),
        );
        for (name, _) in input_engine::engine::ALL_BUTTONS {
            let Some((x, y, r)) = button_pos(name, self.view) else {
                continue;
            };
            let center = Point::new(x, y);
            let circle = Path::circle(center, r);
            let is_pressed = self.pressed.iter().any(|b| b == name);
            let is_selected = self.selected.as_deref() == Some(name);
            let fill = if is_pressed {
                Color::from_rgb(0.20, 0.65, 0.30)
            } else if is_selected {
                Color::from_rgb(0.25, 0.45, 0.85)
            } else {
                Color::from_rgb(0.28, 0.30, 0.35)
            };
            frame.fill(&circle, fill);
            if is_selected {
                frame.stroke(
                    &circle,
                    canvas::Stroke::default()
                        .with_color(Color::WHITE)
                        .with_width(2.0),
                );
            }
            frame.fill_text(Text {
                content: name.to_string(),
                position: center,
                color: Color::WHITE,
                size: 13.0.into(),
                horizontal_alignment: Horizontal::Center,
                vertical_alignment: Vertical::Center,
                ..Text::default()
            });
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if let Some(p) = cursor.position_in(bounds) {
            for (name, _) in input_engine::engine::ALL_BUTTONS {
                if let Some((x, y, r)) = button_pos(name, self.view) {
                    let dx = p.x - x;
                    let dy = p.y - y;
                    if dx * dx + dy * dy <= r * r {
                        return mouse::Interaction::Pointer;
                    }
                }
            }
        }
        mouse::Interaction::default()
    }
}
