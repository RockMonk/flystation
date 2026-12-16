//! Response curve preview on canvas: plot of Curve::apply_unsigned
//! over the input 0.0..=1.0. For a custom curve the points are drawn and
//! can be dragged vertically with the mouse (user feedback
//! 2026-12-06): the endpoints (0,0) and (1,1) are fixed, interior points
//! move up/down, x is fixed.

use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};
use input_engine::analog::Curve;

/// Curve editor message: point i moved to value y.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CurveEdit {
    PointMoved(usize, f32),
}

#[derive(Debug, Clone)]
pub struct CurveView {
    pub curve: Curve,
    pub editable: bool,
}

const INSET: f32 = 10.0;

impl CurveView {
    fn plot_size(bounds: Rectangle) -> (f32, f32) {
        (
            (bounds.width - INSET * 2.0).max(10.0),
            (bounds.height - INSET * 2.0).max(10.0),
        )
    }

    /// Index of the point under the cursor (interior only, endpoints are fixed).
    fn point_at(&self, bounds: Rectangle, p: Point) -> Option<usize> {
        let Curve::Custom { points } = &self.curve else {
            return None;
        };
        if !self.editable || points.len() < 3 {
            return None;
        }
        let (w, h) = Self::plot_size(bounds);
        let n = points.len();
        for (i, _) in points.iter().enumerate().skip(1).take(n - 2) {
            let x = i as f32 / (n - 1) as f32;
            let px = INSET + x * w;
            let py = INSET + h - points[i].1 * h;
            if (p.x - px).hypot(p.y - py) <= 9.0 {
                return Some(i);
            }
        }
        None
    }

    fn value_at(bounds: Rectangle, p: Point) -> f32 {
        let (_, h) = Self::plot_size(bounds);
        ((INSET + h - p.y) / h).clamp(0.0, 1.0)
    }
}

impl canvas::Program<CurveEdit> for CurveView {
    /// Index of the point being dragged.
    type State = Option<usize>;

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<CurveEdit>) {
        if !self.editable {
            return (canvas::event::Status::Ignored, None);
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = cursor.position_in(bounds) {
                    if let Some(i) = self.point_at(bounds, p) {
                        *state = Some(i);
                        return (
                            canvas::event::Status::Captured,
                            Some(CurveEdit::PointMoved(i, Self::value_at(bounds, p))),
                        );
                    }
                }
                (canvas::event::Status::Ignored, None)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(i) = *state {
                    if let Some(p) = cursor.position_in(bounds) {
                        return (
                            canvas::event::Status::Captured,
                            Some(CurveEdit::PointMoved(i, Self::value_at(bounds, p))),
                        );
                    }
                }
                (canvas::event::Status::Ignored, None)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                *state = None;
                (canvas::event::Status::Captured, None)
            }
            _ => (canvas::event::Status::Ignored, None),
        }
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.editable && state.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if let Some(p) = cursor.position_in(bounds) {
            if self.point_at(bounds, p).is_some() {
                return mouse::Interaction::Grab;
            }
        }
        mouse::Interaction::default()
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let p = theme.palette();
        let dark = crate::theme::palette_is_dark(&p);
        let plot_bg = if dark {
            Color::from_rgb(0.16, 0.17, 0.20)
        } else {
            Color::from_rgb(0.93, 0.94, 0.95)
        };
        let grid = crate::theme::mix(p.background, p.text, if dark { 0.35 } else { 0.45 });
        let curve_color = p.primary;
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = Self::plot_size(bounds);
        let plot = Path::rectangle(Point::new(INSET, INSET), Size::new(w, h));
        frame.fill(&plot, plot_bg);
        frame.stroke(
            &plot,
            canvas::Stroke::default().with_color(grid).with_width(1.0),
        );
        let diagonal = Path::line(Point::new(INSET, INSET + h), Point::new(INSET + w, INSET));
        frame.stroke(
            &diagonal,
            canvas::Stroke::default().with_color(grid).with_width(1.0),
        );
        let curve_path = Path::new(|builder| {
            const STEPS: usize = 40;
            for i in 0..=STEPS {
                let x = i as f32 / STEPS as f32;
                let y = self.curve.apply_unsigned(x);
                let px = INSET + x * w;
                let py = INSET + h - y * h;
                if i == 0 {
                    builder.move_to(Point::new(px, py));
                } else {
                    builder.line_to(Point::new(px, py));
                }
            }
        });
        frame.stroke(
            &curve_path,
            canvas::Stroke::default()
                .with_color(curve_color)
                .with_width(2.0),
        );
        // Custom curve points: draggable interior, fixed endpoints.
        if let Curve::Custom { points } = &self.curve {
            if self.editable {
                let n = points.len();
                let hovered = cursor
                    .position_in(bounds)
                    .and_then(|pt| self.point_at(bounds, pt));
                for (i, (_, y)) in points.iter().enumerate() {
                    let x = i as f32 / (n - 1).max(1) as f32;
                    let center = Point::new(INSET + x * w, INSET + h - y * h);
                    let active = *state == Some(i) || hovered == Some(i);
                    let locked = i == 0 || i == n - 1;
                    let r = if active { 6.0 } else { 4.5 };
                    let color = if locked { grid } else { curve_color };
                    frame.fill(&Path::circle(center, r), color);
                    frame.stroke(
                        &Path::circle(center, r),
                        canvas::Stroke::default()
                            .with_color(p.background)
                            .with_width(1.5),
                    );
                }
            }
        }
        vec![frame.into_geometry()]
    }
}
