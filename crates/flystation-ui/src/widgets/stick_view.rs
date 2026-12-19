//! Stick visualizer on canvas (stage 6.4): circle, inner/outer deadzone
//! and the current deflection dot from LiveState.

use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Theme};

#[derive(Debug, Clone, Copy)]
pub struct StickView {
    pub x: i16,
    pub y: i16,
    pub deadzone: f32,
    /// Outer deadzone (user request 2026-12-19): the ring where deflection
    /// becomes full scale. 1.0 — no outer zone (the ring is not drawn).
    pub outer_deadzone: f32,
}

impl canvas::Program<String> for StickView {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let center = frame.center();
        let radius = (bounds.width.min(bounds.height) / 2.0 - 6.0).max(10.0);
        let outer = Path::circle(center, radius);
        frame.fill(&outer, Color::from_rgb(0.16, 0.17, 0.20));
        frame.stroke(
            &outer,
            canvas::Stroke::default()
                .with_color(Color::from_rgb(0.45, 0.47, 0.52))
                .with_width(2.0),
        );
        let dz_radius = radius * self.deadzone.clamp(0.0, 0.9);
        if dz_radius > 1.0 {
            let dz = Path::circle(center, dz_radius);
            frame.fill(&dz, Color::from_rgba(1.0, 1.0, 1.0, 0.08));
            frame.stroke(
                &dz,
                canvas::Stroke::default()
                    .with_color(Color::from_rgb(0.55, 0.57, 0.62))
                    .with_width(1.0),
            );
        }
        // Outer deadzone ring: deflections at/above it are full scale.
        let oz_radius = radius * self.outer_deadzone.clamp(0.0, 1.0);
        if self.outer_deadzone < 1.0 && oz_radius > dz_radius + 1.0 {
            let oz = Path::circle(center, oz_radius);
            frame.stroke(
                &oz,
                canvas::Stroke::default()
                    .with_color(Color::from_rgb(0.80, 0.45, 0.45))
                    .with_width(1.0),
            );
        }
        let cross_h = Path::line(
            Point::new(center.x - radius, center.y),
            Point::new(center.x + radius, center.y),
        );
        let cross_v = Path::line(
            Point::new(center.x, center.y - radius),
            Point::new(center.x, center.y + radius),
        );
        let cross_stroke = canvas::Stroke::default()
            .with_color(Color::from_rgb(0.35, 0.37, 0.42))
            .with_width(1.0);
        frame.stroke(&cross_h, cross_stroke);
        frame.stroke(&cross_v, cross_stroke);
        let px = center.x + (self.x as f32 / 32768.0) * radius;
        let py = center.y + (self.y as f32 / 32768.0) * radius;
        let mag = ((self.x as f32 / 32768.0).powi(2) + (self.y as f32 / 32768.0).powi(2)).sqrt();
        let dot_color = if mag >= self.outer_deadzone {
            // Full scale reached (outer deadzone) — bright accent.
            Color::from_rgb(0.25, 0.85, 0.95)
        } else if mag > self.deadzone {
            Color::from_rgb(0.20, 0.65, 0.30)
        } else {
            Color::from_rgb(0.60, 0.62, 0.66)
        };
        frame.fill(&Path::circle(Point::new(px, py), 6.0), dot_color);
        vec![frame.into_geometry()]
    }
}
