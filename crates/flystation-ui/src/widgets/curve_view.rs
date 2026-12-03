//! Предпросмотр кривой отклика на canvas (этап 6.4): график
//! Curve::apply_unsigned на входе 0.0..=1.0.

use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};
use input_engine::analog::Curve;

#[derive(Debug, Clone)]
pub struct CurveView {
    pub curve: Curve,
}

impl canvas::Program<String> for CurveView {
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
        let inset = 10.0;
        let w = (bounds.width - inset * 2.0).max(10.0);
        let h = (bounds.height - inset * 2.0).max(10.0);
        let plot = Path::rectangle(Point::new(inset, inset), Size::new(w, h));
        frame.fill(&plot, Color::from_rgb(0.16, 0.17, 0.20));
        frame.stroke(
            &plot,
            canvas::Stroke::default()
                .with_color(Color::from_rgb(0.45, 0.47, 0.52))
                .with_width(1.0),
        );
        let diagonal = Path::line(Point::new(inset, inset + h), Point::new(inset + w, inset));
        frame.stroke(
            &diagonal,
            canvas::Stroke::default()
                .with_color(Color::from_rgb(0.35, 0.37, 0.42))
                .with_width(1.0),
        );
        let curve_path = Path::new(|builder| {
            const STEPS: usize = 40;
            for i in 0..=STEPS {
                let x = i as f32 / STEPS as f32;
                let y = self.curve.apply_unsigned(x);
                let px = inset + x * w;
                let py = inset + h - y * h;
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
                .with_color(Color::from_rgb(0.35, 0.60, 0.95))
                .with_width(2.0),
        );
        vec![frame.into_geometry()]
    }
}
