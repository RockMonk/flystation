//! Two-handle range slider on canvas (user request 2026-12-19): the
//! deadzone editor needs an INNER and an OUTER boundary on one rail —
//! left handle = inner deadzone, right handle = outer deadzone. iced 0.13
//! has no built-in range slider; the interaction pattern follows
//! curve_view (canvas::Program with a drag state).
//!
//! Visuals match theme::slider_style: 4 px rail, accent fill for the
//! working range between the handles, circular handles with an accent
//! outline. The dead segments (0..inner and outer..1) are tinted with the
//! danger color so the "dead" parts of the travel are visible.

use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path};
use iced::{Point, Rectangle, Renderer, Size, Theme};

/// Range slider message: a handle moved to a value, or the drag ended
/// (commit the transient series as one undo step, like slider on_release).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RangeEdit {
    InnerChanged(f32),
    OuterChanged(f32),
    Released,
}

/// Which handle is being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    Inner,
    Outer,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeSlider {
    pub inner: f32,
    pub outer: f32,
}

/// Horizontal inset so the handles are never clipped at the ends.
const INSET: f32 = 9.0;
/// Handle radius (grab threshold is a bit larger).
const HANDLE_R: f32 = 6.5;
/// Minimum gap between the handles (the engine validates outer > inner).
pub const MIN_GAP: f32 = 0.01;

impl RangeSlider {
    fn rail_w(bounds: Rectangle) -> f32 {
        (bounds.width - INSET * 2.0).max(10.0)
    }

    fn x_of(bounds: Rectangle, v: f32) -> f32 {
        INSET + v.clamp(0.0, 1.0) * Self::rail_w(bounds)
    }

    /// Stepped value under the cursor x.
    pub fn value_from_x(bounds: Rectangle, x: f32) -> f32 {
        let t = ((x - INSET) / Self::rail_w(bounds)).clamp(0.0, 1.0);
        // Divide (not multiply by 0.01) so two-decimal values land exactly
        // on their f32 literals.
        (t * 100.0).round() / 100.0
    }

    /// Inner handle limit: 0.0..=0.9 and at least MIN_GAP below the outer.
    pub fn clamp_inner(v: f32, outer: f32) -> f32 {
        v.clamp(0.0, 0.9).min((outer - MIN_GAP).max(0.0))
    }

    /// Outer handle limit: at least MIN_GAP above the inner, at most 1.0.
    pub fn clamp_outer(v: f32, inner: f32) -> f32 {
        v.clamp(0.0, 1.0).max((inner + MIN_GAP).min(1.0))
    }

    /// Nearest handle to the cursor (both are always grabbable; a click
    /// anywhere on the rail grabs the nearer one and moves it).
    fn handle_at(&self, bounds: Rectangle, p: Point) -> Handle {
        let di = (p.x - Self::x_of(bounds, self.inner)).abs();
        let do_ = (p.x - Self::x_of(bounds, self.outer)).abs();
        if di <= do_ {
            Handle::Inner
        } else {
            Handle::Outer
        }
    }

    fn moved(&self, bounds: Rectangle, handle: Handle, x: f32) -> RangeEdit {
        let v = Self::value_from_x(bounds, x);
        match handle {
            Handle::Inner => RangeEdit::InnerChanged(Self::clamp_inner(v, self.outer)),
            Handle::Outer => RangeEdit::OuterChanged(Self::clamp_outer(v, self.inner)),
        }
    }
}

impl canvas::Program<RangeEdit> for RangeSlider {
    /// The handle being dragged.
    type State = Option<Handle>;

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<RangeEdit>) {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = cursor.position_in(bounds) {
                    let handle = self.handle_at(bounds, p);
                    *state = Some(handle);
                    return (
                        canvas::event::Status::Captured,
                        Some(self.moved(bounds, handle, p.x)),
                    );
                }
                (canvas::event::Status::Ignored, None)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(handle) = *state {
                    if let Some(p) = cursor.position_in(bounds) {
                        return (
                            canvas::event::Status::Captured,
                            Some(self.moved(bounds, handle, p.x)),
                        );
                    }
                }
                (canvas::event::Status::Ignored, None)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.is_some() {
                    *state = None;
                    return (canvas::event::Status::Captured, Some(RangeEdit::Released));
                }
                (canvas::event::Status::Ignored, None)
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
        if state.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if let Some(p) = cursor.position_in(bounds) {
            let near_handle = (p.x - Self::x_of(bounds, self.inner)).abs() <= HANDLE_R + 5.0
                || (p.x - Self::x_of(bounds, self.outer)).abs() <= HANDLE_R + 5.0;
            if near_handle || (p.x >= INSET && p.x <= bounds.width - INSET) {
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
        let empty = if dark {
            crate::theme::BORDER
        } else {
            crate::theme::mix(p.background, p.text, 0.18)
        };
        let dead = crate::theme::mix(p.background, p.danger, 0.30);
        let rail_h = 4.0;
        let cy = bounds.height / 2.0;
        let w = Self::rail_w(bounds);
        let xi = Self::x_of(bounds, self.inner);
        let xo = Self::x_of(bounds, self.outer);
        let mut frame = Frame::new(renderer, bounds.size());
        // Base rail.
        let rail = Path::rectangle(Point::new(INSET, cy - rail_h / 2.0), Size::new(w, rail_h));
        frame.fill(&rail, empty);
        // Dead segments: 0..inner and outer..1.
        if xi > INSET {
            frame.fill(
                &Path::rectangle(
                    Point::new(INSET, cy - rail_h / 2.0),
                    Size::new(xi - INSET, rail_h),
                ),
                dead,
            );
        }
        if xo < INSET + w {
            frame.fill(
                &Path::rectangle(
                    Point::new(xo, cy - rail_h / 2.0),
                    Size::new(INSET + w - xo, rail_h),
                ),
                dead,
            );
        }
        // Working range between the handles — accent, like the slider fill.
        if xo > xi {
            frame.fill(
                &Path::rectangle(
                    Point::new(xi, cy - rail_h / 2.0),
                    Size::new(xo - xi, rail_h),
                ),
                p.primary,
            );
        }
        // Handles: circles with an accent outline; the active one is filled.
        let hovered = cursor
            .position_in(bounds)
            .map(|pt| self.handle_at(bounds, pt));
        for (handle, x) in [(Handle::Inner, xi), (Handle::Outer, xo)] {
            let active = *state == Some(handle) || (state.is_none() && hovered == Some(handle));
            let center = Point::new(x, cy);
            let circle = Path::circle(center, HANDLE_R);
            frame.fill(&circle, if active { p.primary } else { p.background });
            frame.stroke(
                &circle,
                canvas::Stroke::default()
                    .with_color(p.primary)
                    .with_width(if *state == Some(handle) { 2.0 } else { 1.5 }),
            );
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Rectangle {
        Rectangle::new(Point::ORIGIN, Size::new(220.0, 24.0))
    }

    #[test]
    fn value_from_x_is_stepped_and_clamped() {
        let b = bounds();
        assert_eq!(RangeSlider::value_from_x(b, 0.0), 0.0);
        assert_eq!(RangeSlider::value_from_x(b, -50.0), 0.0);
        assert_eq!(RangeSlider::value_from_x(b, 500.0), 1.0);
        // Midpoint of the rail ~ 0.5.
        let mid = RangeSlider::value_from_x(b, INSET + RangeSlider::rail_w(b) / 2.0);
        assert!((mid - 0.5).abs() < 0.011, "{mid}");
        // Values land on the 0.01 grid.
        let v = RangeSlider::value_from_x(b, 73.0);
        assert!((v * 100.0 - (v * 100.0).round()).abs() < 1e-3, "{v}");
    }

    #[test]
    fn handles_keep_min_gap_and_ranges() {
        // Inner cannot cross the outer (min gap) nor exceed 0.9.
        assert!((RangeSlider::clamp_inner(0.5, 0.3) - 0.29).abs() < 1e-6);
        assert_eq!(RangeSlider::clamp_inner(0.95, 1.0), 0.9);
        assert_eq!(RangeSlider::clamp_inner(-0.2, 1.0), 0.0);
        // Outer cannot cross the inner nor exceed 1.0.
        assert!((RangeSlider::clamp_outer(0.1, 0.3) - 0.31).abs() < 1e-6);
        assert_eq!(RangeSlider::clamp_outer(1.5, 0.2), 1.0);
        // With inner at its 0.9 maximum the outer still has room.
        assert!(RangeSlider::clamp_outer(0.9, 0.9) > 0.9);
    }

    #[test]
    fn press_picks_nearest_handle_and_moves_it() {
        let s = RangeSlider {
            inner: 0.2,
            outer: 0.8,
        };
        let b = bounds();
        // Near the inner handle.
        let pi = Point::new(RangeSlider::x_of(b, 0.2) + 2.0, 12.0);
        assert_eq!(s.handle_at(b, pi), Handle::Inner);
        // Near the outer handle.
        let po = Point::new(RangeSlider::x_of(b, 0.8) - 2.0, 12.0);
        assert_eq!(s.handle_at(b, po), Handle::Outer);
        // A rail click left of both moves the inner handle there.
        let edit = s.moved(b, Handle::Inner, RangeSlider::x_of(b, 0.1));
        assert_eq!(edit, RangeEdit::InnerChanged(0.1));
        // Dragging the inner past the outer is clamped to outer - gap.
        let edit = s.moved(b, Handle::Inner, RangeSlider::x_of(b, 0.95));
        match edit {
            RangeEdit::InnerChanged(v) => assert!((v - 0.79).abs() < 1e-6, "{v}"),
            _ => panic!("wrong message"),
        }
        // Dragging the outer below the inner is clamped to inner + gap.
        let edit = s.moved(b, Handle::Outer, RangeSlider::x_of(b, 0.05));
        assert!(
            (match edit {
                RangeEdit::OuterChanged(v) => v,
                _ => panic!("wrong message"),
            } - 0.21)
                .abs()
                < 1e-6
        );
    }
}
