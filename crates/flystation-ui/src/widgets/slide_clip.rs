//! A fixed-height viewport that clips its child and shifts it vertically.
//! Used by the status-bar notification: the toast slides up from below the
//! bar, rests in place, and slides out above it.

use iced::advanced::widget::{self, Operation, Tree};
use iced::advanced::Renderer as _;
use iced::advanced::{layout, renderer, Clipboard, Layout, Shell, Widget};
use iced::{event, mouse, Element, Length, Rectangle, Renderer, Size, Theme, Vector};

pub fn slide_clip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
    offset_y: f32,
) -> Element<'a, Message> {
    Element::new(SlideClip {
        content: content.into(),
        height,
        offset_y,
    })
}

struct SlideClip<'a, Message> {
    content: Element<'a, Message>,
    height: f32,
    offset_y: f32,
}

impl<'a, Message> Widget<Message, Theme, Renderer> for SlideClip<'a, Message>
where
    Message: 'a,
{
    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(
        &self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.resolve(Length::Fill, Length::Fixed(self.height), Size::ZERO);
        let child_limits = layout::Limits::new(Size::ZERO, Size::new(size.width, self.height));
        let child = self
            .content
            .as_widget()
            .layout(&mut tree.children[0], renderer, &child_limits);
        let child = child.translate(Vector::new(0.0, self.offset_y));
        layout::Node::with_children(size, vec![child])
    }

    fn operate(
        &self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds(), &mut |operation| {
            // The widget always has exactly one child by construction
            // (see `layout`); guard anyway so a layout mismatch never panics.
            if let Some(child_layout) = layout.children().next() {
                self.content.as_widget().operate(
                    &mut tree.children[0],
                    child_layout,
                    renderer,
                    operation,
                );
            }
        });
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
        let pointer_event = matches!(event, event::Event::Mouse(_) | event::Event::Touch(_));
        if pointer_event && cursor.position_over(layout.bounds()).is_none() {
            return event::Status::Ignored;
        }
        let Some(child_layout) = layout.children().next() else {
            return event::Status::Ignored;
        };
        self.content.as_widget_mut().on_event(
            &mut tree.children[0],
            event,
            child_layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        )
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.position_over(layout.bounds()).is_none() {
            return mouse::Interaction::None;
        }
        let Some(child_layout) = layout.children().next() else {
            return mouse::Interaction::None;
        };
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            child_layout,
            cursor,
            viewport,
            renderer,
        )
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
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let cursor = if cursor.position_over(bounds).is_some() {
            cursor
        } else {
            mouse::Cursor::Unavailable
        };
        let Some(child_layout) = layout.children().next() else {
            return;
        };
        renderer.with_layer(clip, |renderer| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child_layout,
                cursor,
                &clip,
            );
        });
    }
}

impl<'a, Message> From<SlideClip<'a, Message>> for Element<'a, Message>
where
    Message: 'a,
{
    fn from(widget: SlideClip<'a, Message>) -> Self {
        Self::new(widget)
    }
}
