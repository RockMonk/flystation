//! Question-mark help mark with a delayed explanation.
//! Hovering shows the text after about three seconds and moving
//! away hides it. A click shows it immediately; it then stays
//! while the cursor is over the mark and hides two seconds after
//! the cursor leaves. Another click, Esc or scrolling hides it
//! immediately.

use crate::theme;
use crate::widgets::icon::{self, Icon, Tone};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{layout, overlay, renderer, Clipboard, Layout, Shell, Widget};
use iced::widget::{container, text};
use iced::{
    event, keyboard, mouse, window, Element, Point, Rectangle, Renderer, Size, Theme, Vector,
};
use std::time::{Duration, Instant};

pub const HELP_DELAY: Duration = Duration::from_millis(2900);
pub const HELP_HIDE_DELAY: Duration = Duration::from_secs(2);
const TOOLTIP_MAX_W: f32 = 320.0;

pub fn help_tip<Message>(explanation: impl Into<String>) -> Element<'static, Message>
where
    Message: Clone + 'static,
{
    Element::new(HelpTip {
        content: icon::icon::<Message>(Icon::Help, 16.0, Tone::Muted),
        tooltip: container(text(explanation.into()).size(12))
            .padding(10)
            .max_width(TOOLTIP_MAX_W)
            .style(theme::overlay_style)
            .into(),
    })
}

struct HelpTip<Message> {
    content: Element<'static, Message>,
    tooltip: Element<'static, Message>,
}

#[derive(Debug, Default)]
struct HelpState {
    hovered_since: Option<Instant>,
    pinned: bool,
    hide_at: Option<Instant>,
    suppressed: bool,
}

impl HelpState {
    fn visible_at(&self, now: Instant) -> bool {
        (self.pinned && self.hide_at.map(|deadline| now < deadline).unwrap_or(true))
            || self
                .hovered_since
                .map(|since| now.duration_since(since) >= HELP_DELAY)
                .unwrap_or(false)
    }

    fn expire(&mut self, now: Instant) {
        if self.hide_at.is_some_and(|deadline| now >= deadline) {
            self.pinned = false;
            self.hide_at = None;
        }
    }

    fn cursor_over(&mut self, now: Instant) -> Option<Instant> {
        self.expire(now);
        if self.pinned {
            self.hide_at = None;
            return None;
        }
        if self.hovered_since.is_none() && !self.suppressed {
            self.hovered_since = Some(now);
            return Some(now + HELP_DELAY);
        }
        None
    }

    fn cursor_left(&mut self, now: Instant) -> Option<Instant> {
        self.expire(now);
        self.hovered_since = None;
        self.suppressed = false;
        if self.pinned && self.hide_at.is_none() {
            let deadline = now + HELP_HIDE_DELAY;
            self.hide_at = Some(deadline);
            return Some(deadline);
        }
        None
    }

    fn toggle_click(&mut self) {
        if self.pinned {
            self.close();
        } else {
            self.pinned = true;
            self.hide_at = None;
            self.suppressed = false;
        }
    }

    fn close(&mut self) {
        self.pinned = false;
        self.hide_at = None;
        self.hovered_since = None;
        self.suppressed = true;
    }
}

impl<Message> Widget<Message, Theme, Renderer> for HelpTip<Message>
where
    Message: Clone,
{
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content), Tree::new(&self.tooltip)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget(), self.tooltip.as_widget()]);
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(HelpState::default())
    }

    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<HelpState>()
    }

    fn size(&self) -> Size<iced::Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<iced::Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: event::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) -> event::Status {
        let state = tree.state.downcast_mut::<HelpState>();
        let now = Instant::now();
        state.expire(now);
        let over = cursor.position_over(layout.bounds()).is_some();
        if over {
            if let Some(redraw_at) = state.cursor_over(now) {
                shell.request_redraw(window::RedrawRequest::At(redraw_at));
            }
        } else if matches!(
            &event,
            event::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
        ) {
            if let Some(redraw_at) = state.cursor_left(now) {
                shell.request_redraw(window::RedrawRequest::At(redraw_at));
            }
        }
        let mut status = event::Status::Ignored;
        match &event {
            event::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over => {
                state.toggle_click();
                shell.invalidate_layout();
                status = event::Status::Captured;
            }
            event::Event::Mouse(mouse::Event::WheelScrolled { .. }) if state.visible_at(now) => {
                state.close();
                shell.invalidate_layout();
            }
            event::Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) if state.visible_at(now) => {
                state.close();
                shell.invalidate_layout();
            }
            _ => {}
        }
        let content_status = self.content.as_widget_mut().on_event(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if status == event::Status::Captured {
            status
        } else {
            content_status
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.position_over(layout.bounds()).is_some() {
            mouse::Interaction::Help
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        translation: Vector,
    ) -> Option<overlay::Element<'a, Message, Theme, Renderer>> {
        let state = tree.state.downcast_ref::<HelpState>();
        if !state.visible_at(Instant::now()) {
            return None;
        }
        let mut children = tree.children.iter_mut();
        let _content_tree = children.next();
        let tooltip_tree = children.next().expect("tooltip tree");
        Some(overlay::Element::new(Box::new(HelpOverlay {
            position: layout.position() + translation,
            content_bounds: layout.bounds(),
            tooltip: &self.tooltip,
            state: tooltip_tree,
        })))
    }
}

struct HelpOverlay<'a, 'b, Message> {
    position: Point,
    content_bounds: Rectangle,
    tooltip: &'b Element<'a, Message, Theme, Renderer>,
    state: &'b mut Tree,
}

impl<Message> overlay::Overlay<Message, Theme, Renderer> for HelpOverlay<'_, '_, Message> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let tooltip_layout = self.tooltip.as_widget().layout(
            self.state,
            renderer,
            &layout::Limits::new(
                Size::ZERO,
                Size::new(
                    (bounds.width - 16.0).max(0.0),
                    (bounds.height - 16.0).max(0.0),
                ),
            ),
        );
        let size = tooltip_layout.bounds().size();
        let x = self.position.x + (self.content_bounds.width - size.width) / 2.0;
        let max_x = (bounds.width - size.width - 8.0).max(8.0);
        let x = x.clamp(8.0, max_x);
        let below = self.position.y + self.content_bounds.height + 6.0;
        let y = if below + size.height <= bounds.height - 8.0 {
            below
        } else {
            (self.position.y - size.height - 6.0).max(8.0)
        };
        tooltip_layout.translate(Vector::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.tooltip.as_widget().draw(
            self.state,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &Rectangle::with_size(Size::INFINITY),
        );
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.tooltip
            .as_widget()
            .operate(self.state, layout, renderer, operation);
    }

    fn is_over(&self, _layout: Layout<'_>, _renderer: &Renderer, _cursor_position: Point) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_waits_for_delay_unless_pinned() {
        let now = Instant::now();
        let mut state = HelpState {
            hovered_since: Some(now),
            ..HelpState::default()
        };
        assert!(!state.visible_at(now + Duration::from_millis(1000)));
        assert!(state.visible_at(now + HELP_DELAY));
        state.hovered_since = None;
        state.pinned = true;
        assert!(state.visible_at(now));
    }

    #[test]
    fn hover_help_hides_when_cursor_leaves() {
        let now = Instant::now();
        let mut state = HelpState::default();
        assert_eq!(state.cursor_over(now), Some(now + HELP_DELAY));
        assert!(state.visible_at(now + HELP_DELAY));
        assert_eq!(state.cursor_left(now + HELP_DELAY), None);
        assert!(!state.visible_at(now + HELP_DELAY));
    }

    #[test]
    fn clicked_help_hides_two_seconds_after_cursor_leaves() {
        let now = Instant::now();
        let mut state = HelpState::default();
        state.toggle_click();
        assert!(state.visible_at(now));

        let deadline = state
            .cursor_left(now)
            .expect("leaving starts the hide timer");
        assert_eq!(deadline, now + HELP_HIDE_DELAY);
        assert!(state.visible_at(deadline - Duration::from_millis(1)));
        assert!(!state.visible_at(deadline));

        // Returning before the deadline cancels the hide timer.
        assert_eq!(state.cursor_over(now + Duration::from_secs(1)), None);
        assert_eq!(state.hide_at, None);
        assert!(state.visible_at(now + Duration::from_secs(10)));

        // Leaving again starts a fresh two-second timer.
        let second_deadline = state
            .cursor_left(now + Duration::from_secs(10))
            .expect("leaving again restarts the hide timer");
        assert_eq!(second_deadline, now + Duration::from_secs(12));
        assert!(state.visible_at(second_deadline - Duration::from_millis(1)));
        assert!(!state.visible_at(second_deadline));
    }
}
