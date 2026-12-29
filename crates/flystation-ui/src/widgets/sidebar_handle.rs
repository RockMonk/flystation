//! Drag handle on the right edge of the left navigation panel.
//! Dragging resizes the panel (the app clamps the width), a double
//! click toggles between the compact and full widths. The handle
//! reports the desired panel width, computed from the drag start so
//! it does not need to know where the panel sits in the window.

use iced::mouse;
use iced::widget::canvas::{self, Event, Frame, Geometry, Path};
use iced::{Element, Length, Point, Rectangle, Renderer, Size, Theme};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SidebarHandleMessage {
    /// Panel width while dragging (unclamped; the app clamps).
    Resize(f32),
    /// Drag finished: persist the width.
    Released,
    /// Double click: toggle compact/full.
    Toggle,
}

pub struct SidebarHandle {
    /// Current panel width, the base for drag deltas.
    pub width: f32,
}

#[derive(Default)]
pub struct HandleState {
    drag: Option<(f32, f32)>,
    last_press: Option<Instant>,
}

pub fn sidebar_handle(width: f32) -> Element<'static, SidebarHandleMessage> {
    canvas::Canvas::new(SidebarHandle { width })
        .width(Length::Fixed(8.0))
        .height(Length::Fill)
        .into()
}

impl canvas::Program<SidebarHandleMessage> for SidebarHandle {
    type State = HandleState;

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<SidebarHandleMessage>) {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if cursor.position_in(bounds).is_none() {
                    return (canvas::event::Status::Ignored, None);
                }
                let now = Instant::now();
                let double = state
                    .last_press
                    .map(|t| now.duration_since(t) < Duration::from_millis(350))
                    .unwrap_or(false);
                state.last_press = Some(now);
                if double {
                    state.drag = None;
                    return (
                        canvas::event::Status::Captured,
                        Some(SidebarHandleMessage::Toggle),
                    );
                }
                if let Some(p) = cursor.position() {
                    state.drag = Some((p.x, self.width));
                }
                (canvas::event::Status::Captured, None)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let (Some((start_x, start_w)), Some(p)) = (state.drag, cursor.position()) {
                    return (
                        canvas::event::Status::Captured,
                        Some(SidebarHandleMessage::Resize(start_w + (p.x - start_x))),
                    );
                }
                (canvas::event::Status::Ignored, None)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.drag.take().is_some() {
                    return (
                        canvas::event::Status::Captured,
                        Some(SidebarHandleMessage::Released),
                    );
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
        if state.drag.is_some() || cursor.position_in(bounds).is_some() {
            mouse::Interaction::ResizingHorizontally
        } else {
            mouse::Interaction::None
        }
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
        let active = state.drag.is_some() || cursor.position_in(bounds).is_some();
        let mut frame = Frame::new(renderer, bounds.size());
        let cx = bounds.width / 2.0;
        let color = if active {
            p.primary
        } else {
            crate::theme::mix(p.background, p.text, 0.22)
        };
        frame.fill(
            &Path::rectangle(
                Point::new(cx - if active { 1.0 } else { 0.5 }, 0.0),
                Size::new(if active { 2.0 } else { 1.0 }, bounds.height),
            ),
            color,
        );
        if active {
            let cy = bounds.height / 2.0;
            for dy in [-14.0, 0.0, 14.0] {
                frame.fill(&Path::circle(Point::new(cx, cy + dy), 2.0), p.primary);
            }
        }
        vec![frame.into_geometry()]
    }
}
