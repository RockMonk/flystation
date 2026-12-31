//! Vector diagram of the Vader 4 Pro (UI 2.0, stage 6c.1): flat vector
//! silhouette with grips, top view and back view (M1–M4). Buttons are
//! clickable zones with live labels; pressed ones from LiveState
//! are highlighted with the accent, the selected one with a ring, mapped ones
//! with an assignment badge. Sticks show live deflection,
//! triggers show live fill, the hat shows direction highlighting.
//!
//! Positions refined by the user on 2026-12-05/06: C/Z on a line
//! parallel to A–B (below and slightly right of A/B, by the right grip), shifted
//! left; the D-pad at the same height as the right stick and right of the left one;
//! on the back view M1/M3 are the right side (M1 outermost), M2/M4 the left
//! (M2 outermost). The diagram is drawn in a 640×400 system and scales
//! to the available widget size (scale-to-fit ≤ 1, centered).

use std::cell::RefCell;

use crate::theme;
use flystation_ipc::LiveState;
use iced::alignment::{Horizontal, Vertical};
use iced::mouse;
use iced::widget::canvas::{self, Cache, Event, Frame, Geometry, Path, Text};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector};

/// Visible area of the diagram: the left/right/bottom margins were reduced
/// by a factor of 2.4 (user feedback 2026-12-06) so the pad takes more space
/// in the card. Button coordinates stay in the original 640×400 system;
/// the widget shows a 524×373 window with offset (58, 0).
pub const PAD_WIDTH: f32 = 524.0;
pub const PAD_HEIGHT: f32 = 373.0;
pub const PAD_ORIGIN_X: f32 = 58.0;
pub const PAD_ORIGIN_Y: f32 = 0.0;
/// D-pad center: aligned in height with the right stick (user feedback
/// 2026-12-06) and shifted right so it does not interfere with the left stick.
pub const DPAD_CENTER: (f32, f32) = (260.0, 228.0);

/// Scale and centering offset of the visible area for the widget bounds:
/// fit entirely, never upscale beyond 1:1, center.
fn fit_transform(bounds: Rectangle) -> (f32, Vector) {
    let s = (bounds.width / PAD_WIDTH)
        .min(bounds.height / PAD_HEIGHT)
        .min(1.0);
    (
        s,
        Vector::new(
            (bounds.width - PAD_WIDTH * s) / 2.0,
            (bounds.height - PAD_HEIGHT * s) / 2.0,
        ),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadView {
    #[default]
    Top,
    Back,
}

/// Vader 4 Pro buttons absent in XInput mode (Xbox layout):
/// rear M1–M4, extra C/Z and Capture.
pub const XINPUT_HIDDEN_BUTTONS: [&str; 8] = ["M1", "M2", "M3", "M4", "C", "Z", "CAPTURE", "FN"];

/// true if the button is absent in XInput mode.
pub fn is_xinput_hidden(name: &str) -> bool {
    XINPUT_HIDDEN_BUTTONS.contains(&name)
}

/// Vader 4 Pro buttons absent on the Switch Pro Controller:
/// rear M1–M4 and extra C/Z. The Switch Pro does have Capture.
pub const SWITCH_HIDDEN_BUTTONS: [&str; 7] = ["M1", "M2", "M3", "M4", "C", "Z", "FN"];

/// true if the button is absent on the Switch Pro Controller.
pub fn is_switch_hidden(name: &str) -> bool {
    SWITCH_HIDDEN_BUTTONS.contains(&name)
}

/// Live state for the diagram: normalized axes (-1..1) and
/// triggers (0..1), hat as a string from LiveState.
#[derive(Debug, Clone, PartialEq)]
pub struct PadLive {
    pub hat: String,
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub lt: f32,
    pub rt: f32,
}

impl PadLive {
    pub fn from_live(live: &LiveState) -> Self {
        Self {
            hat: live.hat.clone(),
            lx: live.lx as f32 / 32768.0,
            ly: live.ly as f32 / 32768.0,
            rx: live.rx as f32 / 32768.0,
            ry: live.ry as f32 / 32768.0,
            lt: live.lt as f32 / 255.0,
            rt: live.rt as f32 / 255.0,
        }
    }
}

/// Position and radius of a button's clickable zone: (x, y, r).
pub fn button_pos(name: &str, view: PadView) -> Option<(f32, f32, f32)> {
    let pos = match (view, name) {
        (PadView::Top, "LT") => (197.0, 38.0, 22.0),
        (PadView::Top, "RT") => (443.0, 38.0, 22.0),
        (PadView::Top, "LB") => (197.0, 70.0, 19.0),
        (PadView::Top, "RB") => (443.0, 70.0, 19.0),
        (PadView::Top, "LS") => (202.0, 148.0, 30.0),
        (PadView::Top, "RS") => (372.0, 228.0, 28.0),
        (PadView::Top, "BACK") => (289.0, 112.0, 10.0),
        (PadView::Top, "START") => (359.0, 112.0, 10.0),
        (PadView::Top, "GUIDE") => (324.0, 156.0, 13.0),
        (PadView::Top, "CAPTURE") => (289.0, 156.0, 10.0),
        // FN (V1 byte 8 bit 0, audit stage 3): zone below GUIDE in the center.
        // The exact physical location is not verified — the zone is clickable,
        // the label is drawn there too.
        (PadView::Top, "FN") => (324.0, 196.0, 10.0),
        (PadView::Top, "Y") => (432.0, 112.0, 17.0),
        (PadView::Top, "X") => (396.0, 148.0, 17.0),
        (PadView::Top, "B") => (468.0, 148.0, 17.0),
        (PadView::Top, "A") => (432.0, 184.0, 17.0),
        (PadView::Top, "C") => (472.0, 232.0, 12.0),
        (PadView::Top, "Z") => (498.0, 206.0, 12.0),
        (PadView::Top, "DPAD_UP") => (DPAD_CENTER.0, DPAD_CENTER.1 - 15.0, 12.0),
        (PadView::Top, "DPAD_DOWN") => (DPAD_CENTER.0, DPAD_CENTER.1 + 15.0, 12.0),
        (PadView::Top, "DPAD_LEFT") => (DPAD_CENTER.0 - 15.0, DPAD_CENTER.1, 12.0),
        (PadView::Top, "DPAD_RIGHT") => (DPAD_CENTER.0 + 15.0, DPAD_CENTER.1, 12.0),
        (PadView::Back, "M1") => (240.0, 185.0, 22.0),
        (PadView::Back, "M2") => (400.0, 185.0, 22.0),
        (PadView::Back, "M3") => (287.0, 242.0, 22.0),
        (PadView::Back, "M4") => (353.0, 242.0, 22.0),
        (PadView::Back, "LT") => (197.0, 38.0, 22.0),
        (PadView::Back, "RT") => (443.0, 38.0, 22.0),
        (PadView::Back, "LB") => (197.0, 70.0, 19.0),
        (PadView::Back, "RB") => (443.0, 70.0, 19.0),
        _ => return None,
    };
    Some(pos)
}

#[derive(Debug, Clone)]
pub struct PadDiagram {
    pub pressed: Vec<String>,
    pub selected: Option<String>,
    pub view: PadView,
    /// Assignment badges: (button name, short action label).
    pub mapped: Vec<(String, String)>,
    pub live: Option<PadLive>,
    /// true — XInput mode: M1–M4 and C/Z are not drawn and not clickable.
    pub xinput: bool,
    /// true — Switch Pro: M1–M4 and C/Z are absent, CAPTURE exists.
    pub switch_pro: bool,
    /// true — Sony (DS4/DualSense/Edge): C/Z and FN are absent;
    /// M1–M4 only on the Edge (`sony_edge`).
    pub sony: bool,
    /// true — DualSense Edge: the rear paddles M1–M4 are drawn on the back view.
    pub sony_edge: bool,
    /// Whether the input model has C/Z (Apex 4 does not).
    pub has_cz: bool,
    /// Assignment badge color = active layer color (Base is cyan,
    /// Shift 1–4 use the palette). Set by the caller from theme::layer_color.
    pub badge_color: Color,
    /// false — view only (Overview): clicks and hover are ignored.
    pub interactive: bool,
}

impl PadDiagram {
    /// Cursor in the 640×400 diagram coordinates (inverse of fit_transform
    /// and the visible-area offset).
    fn cursor_in_pad(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Point> {
        let (s, off) = fit_transform(bounds);
        if s <= f32::EPSILON {
            return None;
        }
        cursor.position_in(bounds).map(|p| {
            Point::new(
                (p.x - off.x) / s + PAD_ORIGIN_X,
                (p.y - off.y) / s + PAD_ORIGIN_Y,
            )
        })
    }

    fn hit(&self, p: Point) -> Option<String> {
        for (name, _) in input_engine::engine::ALL_BUTTONS {
            if self.hidden_button(name) {
                continue;
            }
            if let Some((x, y, r)) = button_pos(name, self.view) {
                let dx = p.x - x;
                let dy = p.y - y;
                if dx * dx + dy * dy <= (r + 2.0) * (r + 2.0) {
                    return Some(name.to_string());
                }
            }
        }
        None
    }

    /// The button is absent on the device: hidden in the output modes,
    /// on models without C/Z (Apex 4) and on Sony without paddles.
    fn hidden_button(&self, name: &str) -> bool {
        (self.xinput && is_xinput_hidden(name))
            || (self.switch_pro && is_switch_hidden(name))
            || (self.sony
                && (matches!(name, "C" | "Z" | "CAPTURE" | "FN")
                    || (!self.sony_edge && matches!(name, "M1" | "M2" | "M3" | "M4"))))
            || (!self.has_cz && matches!(name, "C" | "Z"))
    }
}

/// Pad silhouette with grips (shared by both views).
fn body_path() -> Path {
    Path::new(|b| {
        b.move_to(Point::new(160.0, 92.0));
        b.bezier_curve_to(
            Point::new(160.0, 62.0),
            Point::new(205.0, 52.0),
            Point::new(245.0, 56.0),
        );
        b.line_to(Point::new(395.0, 56.0));
        b.bezier_curve_to(
            Point::new(435.0, 52.0),
            Point::new(480.0, 62.0),
            Point::new(480.0, 92.0),
        );
        b.bezier_curve_to(
            Point::new(505.0, 120.0),
            Point::new(535.0, 190.0),
            Point::new(538.0, 250.0),
        );
        b.bezier_curve_to(
            Point::new(541.0, 312.0),
            Point::new(512.0, 354.0),
            Point::new(472.0, 350.0),
        );
        b.bezier_curve_to(
            Point::new(436.0, 346.0),
            Point::new(424.0, 310.0),
            Point::new(404.0, 286.0),
        );
        b.bezier_curve_to(
            Point::new(384.0, 270.0),
            Point::new(356.0, 266.0),
            Point::new(320.0, 266.0),
        );
        b.bezier_curve_to(
            Point::new(284.0, 266.0),
            Point::new(256.0, 270.0),
            Point::new(236.0, 286.0),
        );
        b.bezier_curve_to(
            Point::new(216.0, 310.0),
            Point::new(204.0, 346.0),
            Point::new(168.0, 350.0),
        );
        b.bezier_curve_to(
            Point::new(128.0, 354.0),
            Point::new(99.0, 312.0),
            Point::new(102.0, 250.0),
        );
        b.bezier_curve_to(
            Point::new(105.0, 190.0),
            Point::new(135.0, 120.0),
            Point::new(160.0, 92.0),
        );
        b.close();
    })
}

fn label(content: &str, x: f32, y: f32, size: f32, color: Color) -> Text {
    Text {
        content: content.to_string(),
        position: Point::new(x, y),
        color,
        size: size.into(),
        horizontal_alignment: Horizontal::Center,
        vertical_alignment: Vertical::Center,
        ..Text::default()
    }
}

/// Quantized live input: the diagram only moves in 1/256 steps and
/// triggers in 1/16 steps, so finer changes must not bust the cache.
#[derive(Debug, Clone, PartialEq)]
pub struct PadLiveKey {
    pub hat: String,
    pub lx: i32,
    pub ly: i32,
    pub rx: i32,
    pub ry: i32,
    pub lt: i32,
    pub rt: i32,
}

impl PadLiveKey {
    pub fn from_live(live: &PadLive) -> Self {
        let q = |v: f32, steps: f32| (v * steps).round() as i32;
        Self {
            hat: live.hat.clone(),
            lx: q(live.lx, 256.0),
            ly: q(live.ly, 256.0),
            rx: q(live.rx, 256.0),
            ry: q(live.ry, 256.0),
            rt: q(live.rt, 16.0),
            lt: q(live.lt, 16.0),
        }
    }

    /// True when the pad is at rest: no hat direction, sticks centered,
    /// triggers released. Used to back off the live poll interval.
    pub fn is_rest(&self) -> bool {
        self.hat.is_empty()
            && self.lx == 0
            && self.ly == 0
            && self.rx == 0
            && self.ry == 0
            && self.lt == 0
            && self.rt == 0
    }
}

/// Quantization step (px) for the cached diagram size. During a window
/// resize the widget bounds change on every compositor configure event;
/// rebuilding the whole vector diagram (silhouette, ~25 buttons, text
/// shaping) for each 1px step makes the window lag behind the cursor.
/// Quantizing the key to an 8px grid keeps the diagram at its previous
/// size within the bucket, so a drag only rebuilds every ~8px.
const SIZE_QUANTUM: f32 = 8.0;

fn quantize_size(v: f32) -> f32 {
    (v / SIZE_QUANTUM).round() * SIZE_QUANTUM
}

/// Everything that can change a pixel of the diagram. When the key is
/// unchanged, `draw` returns the cached geometry instead of rebuilding
/// every path and text glyph.
#[derive(Debug, Clone, PartialEq)]
struct PadCacheKey {
    palette: (Color, Color, Color, Color, Color),
    width: f32,
    height: f32,
    view: PadView,
    xinput: bool,
    switch_pro: bool,
    sony: bool,
    sony_edge: bool,
    has_cz: bool,
    interactive: bool,
    badge_color: Color,
    selected: Option<String>,
    mapped: Vec<(String, String)>,
    pressed: Vec<String>,
    live: Option<PadLiveKey>,
    hovered: Option<String>,
}

/// Canvas state: hovered button plus the geometry cache. `draw` takes
/// `&State`, so the cache lives behind a `RefCell`. `Size` is the exact
/// size the cached geometry was built for — it is passed back to
/// `Cache::draw` on a hit so the underlying cache does not see a size
/// change and keeps serving the stored geometry.
pub struct PadDiagramState<Renderer: iced::advanced::graphics::geometry::Renderer> {
    hovered: Option<String>,
    cache: Option<(PadCacheKey, Size, Cache<Renderer>)>,
}

impl<Renderer: iced::advanced::graphics::geometry::Renderer> Default for PadDiagramState<Renderer> {
    fn default() -> Self {
        Self {
            hovered: None,
            cache: None,
        }
    }
}

impl canvas::Program<String> for PadDiagram {
    type State = RefCell<PadDiagramState<Renderer>>;

    fn update(
        &self,
        state: &mut Self::State,
        event: Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<String>) {
        if !self.interactive {
            return (canvas::event::Status::Ignored, None);
        }
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                state.borrow_mut().hovered =
                    self.cursor_in_pad(bounds, cursor).and_then(|p| self.hit(p));
                (canvas::event::Status::Captured, None)
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                state.borrow_mut().hovered = None;
                (canvas::event::Status::Captured, None)
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = self.cursor_in_pad(bounds, cursor) {
                    if let Some(name) = self.hit(p) {
                        return (canvas::event::Status::Captured, Some(name));
                    }
                }
                (canvas::event::Status::Ignored, None)
            }
            _ => (canvas::event::Status::Ignored, None),
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let p = theme.palette();
        let key = PadCacheKey {
            palette: (p.background, p.text, p.primary, p.success, p.danger),
            width: quantize_size(bounds.width),
            height: quantize_size(bounds.height),
            view: self.view,
            xinput: self.xinput,
            switch_pro: self.switch_pro,
            sony: self.sony,
            sony_edge: self.sony_edge,
            has_cz: self.has_cz,
            interactive: self.interactive,
            badge_color: self.badge_color,
            selected: self.selected.clone(),
            mapped: self.mapped.clone(),
            pressed: self.pressed.clone(),
            live: self.live.as_ref().map(PadLiveKey::from_live),
            hovered: state.borrow().hovered.clone(),
        };

        let mut state = state.borrow_mut();
        if let Some((cached_key, cached_size, cache)) = &state.cache {
            if *cached_key == key {
                // Cache hit: return the stored geometry without
                // rebuilding any path or text. Pass the size the
                // geometry was built for so iced's own cache does not
                // invalidate it while dragging the window edge.
                return vec![cache.draw(renderer, *cached_size, |_| {})];
            }
        }
        let hovered = state.hovered.clone();
        let size = bounds.size();
        let entry = state
            .cache
            .get_or_insert_with(|| (key.clone(), size, Cache::new()));
        entry.0 = key;
        entry.1 = size;
        let cache = &mut entry.2;
        cache.clear();
        let geometry = cache.draw(renderer, size, |frame| {
            self.draw_into(frame, renderer, theme, bounds, &hovered);
        });
        vec![geometry]
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.interactive && state.borrow().hovered.is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

impl PadDiagram {
    fn draw_into(
        &self,
        frame: &mut Frame,
        _renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        hovered: &Option<String>,
    ) {
        let p = theme.palette();
        let dark = theme::palette_is_dark(&p);
        let body = theme::mix(p.background, p.text, if dark { 0.10 } else { 0.12 });
        let body_edge = theme::mix(p.background, p.text, if dark { 0.24 } else { 0.36 });
        let cap = theme::mix(p.background, p.text, if dark { 0.17 } else { 0.21 });
        let cap_edge = theme::mix(p.background, p.text, if dark { 0.30 } else { 0.44 });
        let glyph = theme::mix(p.background, p.text, if dark { 0.88 } else { 0.94 });
        let muted = theme::mix(p.background, p.text, if dark { 0.55 } else { 0.68 });
        let accent = p.primary;
        let on_accent = if dark {
            theme::ON_ACCENT_DARK
        } else {
            theme::ON_ACCENT_LIGHT
        };

        // The visible area 524×373 (margins trimmed) is fitted into bounds;
        // button coordinates stay in the original 640×400 system.
        let (s, off) = fit_transform(bounds);
        frame.translate(off);
        frame.scale(s);
        frame.translate(Vector::new(-PAD_ORIGIN_X, -PAD_ORIGIN_Y));

        // Body silhouette.
        let body_shape = body_path();
        frame.fill(&body_shape, body);
        frame.stroke(
            &body_shape,
            canvas::Stroke::default()
                .with_color(body_edge)
                .with_width(2.0),
        );

        // Shoulder buttons: LT/RT (triggers) and LB/RB (bumpers).
        for (name, rx, ry, rw, rh) in [
            ("LT", 150.0, 24.0, 95.0, 28.0),
            ("RT", 395.0, 24.0, 95.0, 28.0),
            ("LB", 152.0, 58.0, 91.0, 24.0),
            ("RB", 397.0, 58.0, 91.0, 24.0),
        ] {
            let rect = Path::rounded_rectangle(Point::new(rx, ry), Size::new(rw, rh), 8.0.into());
            let pressed = self.pressed.iter().any(|b| b == name);
            let hovered = hovered.as_deref() == Some(name);
            let is_trigger = matches!(name, "LT" | "RT");
            let trigger_v = if is_trigger {
                self.live
                    .as_ref()
                    .map(|live| if name == "LT" { live.lt } else { live.rt })
                    .unwrap_or(if pressed { 1.0 } else { 0.0 })
            } else {
                0.0
            };
            let fill = if pressed && !is_trigger {
                accent
            } else if hovered {
                theme::mix(cap, p.text, 0.08)
            } else {
                cap
            };
            frame.fill(&rect, fill);
            frame.stroke(
                &rect,
                canvas::Stroke::default()
                    .with_color(cap_edge)
                    .with_width(1.5),
            );
            // Live trigger fill: proportional to travel even on a digital
            // press. In DInput the LT/RT bit is set early, and without this
            // the trigger would just look fully highlighted.
            if is_trigger && trigger_v > 0.01 {
                let fill_h = (rh - 6.0) * trigger_v.clamp(0.0, 1.0);
                let bar = Path::rounded_rectangle(
                    Point::new(rx + 3.0, ry + rh - 3.0 - fill_h),
                    Size::new(rw - 6.0, fill_h),
                    4.0.into(),
                );
                let bar_color = if pressed {
                    accent
                } else {
                    theme::mix(cap, accent, 0.55)
                };
                frame.fill(&bar, bar_color);
            }
            let text_color = if pressed && (!is_trigger || trigger_v >= 0.5) {
                on_accent
            } else {
                glyph
            };
            frame.fill_text(label(name, rx + rw / 2.0, ry + rh / 2.0, 11.0, text_color));
            if self.selected.as_deref() == Some(name) {
                frame.stroke(
                    &rect,
                    canvas::Stroke::default().with_color(accent).with_width(2.5),
                );
            }
        }

        let colors = PadColors {
            bg: p.background,
            text: p.text,
            cap,
            cap_edge,
            glyph,
            muted,
            accent,
            on_accent,
            dark,
        };
        if self.view == PadView::Top {
            self.draw_top(frame, hovered, &colors);
        } else {
            self.draw_back(frame, hovered, &colors);
        }

        // Assignment badges on top of the buttons.
        for (name, badge) in &self.mapped {
            if (self.xinput && is_xinput_hidden(name))
                || (self.switch_pro && is_switch_hidden(name))
            {
                continue;
            }
            let Some((x, y, r)) = button_pos(name, self.view) else {
                continue;
            };
            let w = (badge.chars().count() as f32 * 6.0 + 10.0).max(18.0);
            let bx = x + r * 0.6;
            let by = y - r * 0.95;
            let rect = Path::rounded_rectangle(
                Point::new(bx - w / 2.0, by - 8.0),
                Size::new(w, 15.0),
                7.0.into(),
            );
            frame.fill(&rect, theme::mix(p.background, self.badge_color, 0.30));
            frame.stroke(
                &rect,
                canvas::Stroke::default()
                    .with_color(self.badge_color)
                    .with_width(1.0),
            );
            let mut badge_text = label(badge, bx, by, 9.0, glyph);
            badge_text.font = theme::MONO;
            frame.fill_text(badge_text);
        }

        // Hover tooltip: «A → Space» at the button under the cursor (the
        // read-only view in "Overview" is not interactive — no tooltip).
        if self.interactive {
            if let Some(name) = hovered.as_ref() {
                if let Some((x, y, r)) = button_pos(name, self.view) {
                    let tip = match self.mapped.iter().find(|(n, _)| n == name) {
                        Some((_, badge)) => format!("{name} → {badge}"),
                        None => name.clone(),
                    };
                    let w = (tip.chars().count() as f32 * 6.5 + 16.0).max(28.0);
                    let tx = x - w / 2.0;
                    let ty = (y - r - 34.0).max(6.0);
                    let tip_rect =
                        Path::rounded_rectangle(Point::new(tx, ty), Size::new(w, 19.0), 6.0.into());
                    frame.fill(&tip_rect, theme::mix(p.background, p.text, 0.16));
                    frame.stroke(
                        &tip_rect,
                        canvas::Stroke::default()
                            .with_color(self.badge_color)
                            .with_width(1.0),
                    );
                    let mut tip_text = label(&tip, x, ty + 10.0, 10.0, p.text);
                    tip_text.font = theme::MONO;
                    frame.fill_text(tip_text);
                }
            }
        }
    }
}

/// Diagram colors derived from the theme: one source for all elements.
struct PadColors {
    bg: Color,
    text: Color,
    cap: Color,
    cap_edge: Color,
    glyph: Color,
    muted: Color,
    accent: Color,
    on_accent: Color,
    dark: bool,
}

/// Parameters of a round button on the diagram.
struct RoundButton<'a> {
    name: &'a str,
    x: f32,
    y: f32,
    r: f32,
    glyph: Option<(Color, f32)>,
}

impl PadDiagram {
    fn draw_top(&self, frame: &mut Frame, hovered: &Option<String>, c: &PadColors) {
        // Sticks: ring and cap with live deflection.
        for (name, ax, ay) in [("LS", 202.0, 148.0), ("RS", 372.0, 228.0)] {
            let r = if name == "LS" { 30.0 } else { 28.0 };
            let center = Point::new(ax, ay);
            let outer = Path::circle(center, r);
            frame.fill(
                &outer,
                theme::mix(c.bg, c.text, if c.dark { 0.07 } else { 0.11 }),
            );
            frame.stroke(
                &outer,
                canvas::Stroke::default()
                    .with_color(c.cap_edge)
                    .with_width(2.0),
            );
            let (dx, dy) = match (&self.live, name) {
                (Some(live), "LS") => (live.lx, live.ly),
                (Some(live), _) => (live.rx, live.ry),
                _ => (0.0, 0.0),
            };
            let cap_center = Point::new(ax + dx * r * 0.28, ay + dy * r * 0.28);
            let inner = Path::circle(cap_center, r * 0.70);
            let pressed = self.pressed.iter().any(|b| b == name);
            let fill = if pressed {
                c.accent
            } else if hovered.as_deref() == Some(name) {
                theme::mix(c.cap, c.text, 0.08)
            } else {
                c.cap
            };
            frame.fill(&inner, fill);
            frame.stroke(
                &inner,
                canvas::Stroke::default()
                    .with_color(c.cap_edge)
                    .with_width(1.5),
            );
            if self.selected.as_deref() == Some(name) {
                frame.stroke(
                    &outer,
                    canvas::Stroke::default()
                        .with_color(c.accent)
                        .with_width(2.5),
                );
            }
            frame.fill_text(label(name, ax, ay + r + 11.0, 10.0, c.muted));
        }

        // D-pad: the hat highlights the active direction.
        let (cx, cy) = DPAD_CENTER;
        let hat = self
            .live
            .as_ref()
            .map(|l| l.hat.to_lowercase())
            .unwrap_or_default();
        let arms = [
            ("DPAD_UP", "up", cx - 11.0, cy - 32.0, 22.0, 34.0),
            ("DPAD_DOWN", "down", cx - 11.0, cy - 2.0, 22.0, 34.0),
            ("DPAD_LEFT", "left", cx - 32.0, cy - 11.0, 34.0, 22.0),
            ("DPAD_RIGHT", "right", cx - 2.0, cy - 11.0, 34.0, 22.0),
        ];
        for (name, dir, x, y, w, h) in arms {
            let rect = Path::rounded_rectangle(Point::new(x, y), Size::new(w, h), 6.0.into());
            let active = hat.contains(dir) || self.pressed.iter().any(|b| b == name);
            let selected = self.selected.as_deref() == Some(name);
            let hovered_arm = hovered.as_deref() == Some(name);
            let fill = if active {
                c.accent
            } else if hovered_arm {
                theme::mix(c.cap, c.text, 0.08)
            } else {
                c.cap
            };
            frame.fill(&rect, fill);
            frame.stroke(
                &rect,
                canvas::Stroke::default()
                    .with_color(if selected { c.accent } else { c.cap_edge })
                    .with_width(if selected { 2.5 } else { 1.5 }),
            );
        }
        let center_sq = Path::rounded_rectangle(
            Point::new(cx - 11.0, cy - 11.0),
            Size::new(22.0, 22.0),
            4.0.into(),
        );
        frame.fill(&center_sq, c.cap);

        // ABXY: recognizable muted glyph colors.
        let abxy = [
            (
                "Y",
                432.0,
                112.0,
                Color::from_rgb(0.85, 0.77, 0.54),
                Color::from_rgb(0.54, 0.48, 0.20),
            ),
            (
                "X",
                396.0,
                148.0,
                Color::from_rgb(0.54, 0.66, 0.85),
                Color::from_rgb(0.25, 0.37, 0.62),
            ),
            (
                "B",
                468.0,
                148.0,
                Color::from_rgb(0.85, 0.54, 0.54),
                Color::from_rgb(0.64, 0.29, 0.29),
            ),
            (
                "A",
                432.0,
                184.0,
                Color::from_rgb(0.50, 0.75, 0.50),
                Color::from_rgb(0.24, 0.49, 0.24),
            ),
        ];
        for (name, x, y, light_glyph, dark_glyph) in abxy {
            let glyph_color = if c.dark { light_glyph } else { dark_glyph };
            self.draw_round_button(
                frame,
                hovered,
                &RoundButton {
                    name,
                    x,
                    y,
                    r: 17.0,
                    glyph: Some((glyph_color, 14.0)),
                },
                c,
            );
        }

        // Back / Start / Guide.
        for (name, x, y) in [("BACK", 289.0, 112.0), ("START", 359.0, 112.0)] {
            self.draw_round_button(
                frame,
                hovered,
                &RoundButton {
                    name,
                    x,
                    y,
                    r: 9.0,
                    glyph: None,
                },
                c,
            );
            frame.fill_text(label(name, x, y + 18.0, 8.0, c.muted));
        }
        let guide = Point::new(324.0, 156.0);
        let guide_pressed = self.pressed.iter().any(|b| b == "GUIDE");
        let guide_outer = Path::circle(guide, 13.0);
        frame.fill(&guide_outer, if guide_pressed { c.accent } else { c.cap });
        frame.stroke(
            &guide_outer,
            canvas::Stroke::default()
                .with_color(c.cap_edge)
                .with_width(1.5),
        );
        frame.fill(
            &Path::circle(guide, 5.0),
            if guide_pressed { c.on_accent } else { c.muted },
        );
        if self.selected.as_deref() == Some("GUIDE") {
            frame.stroke(
                &Path::circle(guide, 16.0),
                canvas::Stroke::default()
                    .with_color(c.accent)
                    .with_width(2.5),
            );
        }

        // FN — Flydigi V1 only (not XInput/Switch Pro/Sony), below Home in the center.
        if !self.xinput && !self.switch_pro && !self.sony {
            if let Some((x, y, r)) = button_pos("FN", PadView::Top) {
                self.draw_round_button(
                    frame,
                    hovered,
                    &RoundButton {
                        name: "FN",
                        x,
                        y,
                        r,
                        glyph: None,
                    },
                    c,
                );
                frame.fill_text(label("FN", x, y + r + 11.0, 8.0, c.muted));
            }
        }

        // Capture — Switch Pro only, left of Home.
        if self.switch_pro {
            if let Some((x, y, r)) = button_pos("CAPTURE", PadView::Top) {
                self.draw_round_button(
                    frame,
                    hovered,
                    &RoundButton {
                        name: "CAPTURE",
                        x,
                        y,
                        r,
                        glyph: None,
                    },
                    c,
                );
                frame.fill_text(label("CAPTURE", x, y + r + 11.0, 8.0, c.muted));
            }
        }

        // C/Z — by the right grip, on a line parallel to A–B
        // (confirmed by the user 2026-12-05, shifted left on the 6th).
        // In XInput mode, on Sony and on Apex 4 there is no C/Z — do not draw.
        for name in ["C", "Z"]
            .into_iter()
            .filter(|_| !self.xinput && !self.switch_pro && !self.sony && self.has_cz)
        {
            let Some((x, y, _)) = button_pos(name, PadView::Top) else {
                continue;
            };
            self.draw_round_button(
                frame,
                hovered,
                &RoundButton {
                    name,
                    x,
                    y,
                    r: 11.0,
                    glyph: Some((c.glyph, 10.0)),
                },
                c,
            );
        }
    }

    fn draw_back(&self, frame: &mut Frame, hovered: &Option<String>, c: &PadColors) {
        // In XInput, Switch Pro and Sony without paddles there is no back view.
        if self.xinput || self.switch_pro || (self.sony && !self.sony_edge) {
            return;
        }
        // The back view mirrors the sides: physical right M1/M3 are
        // on the left of the image, left M2/M4 on the right; M1/M2 outermost.
        for (name, x, y) in [
            ("M1", 240.0, 185.0),
            ("M2", 400.0, 185.0),
            ("M3", 287.0, 242.0),
            ("M4", 353.0, 242.0),
        ] {
            self.draw_round_button(
                frame,
                hovered,
                &RoundButton {
                    name,
                    x,
                    y,
                    r: 22.0,
                    glyph: Some((c.glyph, 12.0)),
                },
                c,
            );
        }
    }

    fn draw_round_button(
        &self,
        frame: &mut Frame,
        hovered: &Option<String>,
        btn: &RoundButton<'_>,
        c: &PadColors,
    ) {
        let center = Point::new(btn.x, btn.y);
        let circle = Path::circle(center, btn.r);
        let pressed = self.pressed.iter().any(|b| b == btn.name);
        let fill = if pressed {
            c.accent
        } else if hovered.as_deref() == Some(btn.name) {
            theme::mix(c.cap, Color::WHITE, 0.08)
        } else {
            c.cap
        };
        frame.fill(&circle, fill);
        frame.stroke(
            &circle,
            canvas::Stroke::default()
                .with_color(c.cap_edge)
                .with_width(1.5),
        );
        if self.selected.as_deref() == Some(btn.name) {
            frame.stroke(
                &Path::circle(center, btn.r + 3.5),
                canvas::Stroke::default()
                    .with_color(c.accent)
                    .with_width(2.5),
            );
        }
        if let Some((glyph_color, glyph_size)) = btn.glyph {
            frame.fill_text(label(
                btn.name,
                btn.x,
                btn.y,
                glyph_size,
                if pressed { c.on_accent } else { glyph_color },
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cz_are_right_of_right_stick_and_below_ab() {
        let (cx, cy, _) = button_pos("C", PadView::Top).unwrap();
        let (zx, zy, _) = button_pos("Z", PadView::Top).unwrap();
        let (rsx, _, _) = button_pos("RS", PadView::Top).unwrap();
        let (ax, ay, _) = button_pos("A", PadView::Top).unwrap();
        let (bx, by, _) = button_pos("B", PadView::Top).unwrap();
        assert!(cx > rsx && zx > rsx, "C/Z правее правого стика");
        assert!(cy > ay && zy > by, "C/Z ниже A и B");
        assert!(cx > ax && zx > bx, "C/Z правее A и B");
        // The C–Z line is parallel to A–B: both vectors go up-right
        // at 45° (dx = -dy), Z above C.
        assert!(zy < cy, "Z выше C, как B выше A");
        assert!((zx - cx) > 0.0 && (cy - zy) > 0.0);
        assert!(((zx - cx) - (cy - zy)).abs() < 2.0, "C–Z параллельна A–B");
        assert!(((bx - ax) - (ay - by)).abs() < 2.0, "A–B под 45°");
    }

    #[test]
    fn dpad_is_aligned_with_right_stick() {
        let (_, rsy, _) = button_pos("RS", PadView::Top).unwrap();
        let (lsx, _, _) = button_pos("LS", PadView::Top).unwrap();
        assert_eq!(DPAD_CENTER.1, rsy, "крестовина на высоте правого стика");
        assert!(DPAD_CENTER.0 > lsx, "крестовина правее левого стика");
    }

    #[test]
    fn size_quantization_absorbs_small_resize_steps() {
        // 1px resize steps within one 8px bucket keep the same cache key.
        assert_eq!(quantize_size(528.0), quantize_size(530.0));
        assert_eq!(quantize_size(528.0), 528.0);
        assert_ne!(quantize_size(528.0), quantize_size(536.0));
    }

    #[test]
    fn fit_transform_centers_and_never_upscales() {
        let (s, off) = fit_transform(Rectangle::new(
            Point::ORIGIN,
            Size::new(PAD_WIDTH, PAD_HEIGHT),
        ));
        assert!((s - 1.0).abs() < 1e-6);
        assert!(off.x.abs() < 1e-6 && off.y.abs() < 1e-6);
        // Half size — scale 0.5, no offset.
        let (s, off) = fit_transform(Rectangle::new(
            Point::ORIGIN,
            Size::new(PAD_WIDTH / 2.0, PAD_HEIGHT / 2.0),
        ));
        assert!((s - 0.5).abs() < 1e-6);
        assert!(off.x.abs() < 1e-6 && off.y.abs() < 1e-6);
        // Wide bounds: scale by height, center horizontally.
        let (s, off) = fit_transform(Rectangle::new(Point::ORIGIN, Size::new(1000.0, PAD_HEIGHT)));
        assert!((s - 1.0).abs() < 1e-6);
        assert!((off.x - (1000.0 - PAD_WIDTH) / 2.0).abs() < 1e-6);
        // Never upscale beyond 1:1.
        let (s, _) = fit_transform(Rectangle::new(Point::ORIGIN, Size::new(1280.0, 800.0)));
        assert!((s - 1.0).abs() < 1e-6);
    }

    #[test]
    fn back_buttons_mirror_held_sides() {
        let (m1x, m1y, _) = button_pos("M1", PadView::Back).unwrap();
        let (m2x, m2y, _) = button_pos("M2", PadView::Back).unwrap();
        let (m3x, m3y, _) = button_pos("M3", PadView::Back).unwrap();
        let (m4x, m4y, _) = button_pos("M4", PadView::Back).unwrap();
        // The right side (M1/M3) on the back view is on the left of the image.
        assert!(m1x < m2x && m3x < m4x && m1x < m4x && m3x < m2x);
        // M1/M2 outermost (farther from the center), M3/M4 inner.
        assert!(m1x < m3x, "M1 крайняя правая");
        assert!(m2x > m4x, "M2 крайняя левая");
        assert_eq!(m1y, m2y, "крайние на одной высоте");
        assert_eq!(m3y, m4y, "внутренние на одной высоте");
    }

    #[test]
    fn all_buttons_have_a_click_zone() {
        for (name, _) in input_engine::engine::ALL_BUTTONS {
            let covered = button_pos(name, PadView::Top).is_some()
                || button_pos(name, PadView::Back).is_some();
            assert!(covered, "кнопка {name} без зоны на схеме");
        }
    }

    #[test]
    fn rear_buttons_only_on_back_view() {
        for name in ["M1", "M2", "M3", "M4"] {
            assert!(button_pos(name, PadView::Top).is_none());
            assert!(button_pos(name, PadView::Back).is_some());
        }
    }

    #[test]
    fn xinput_hides_rear_and_cz_buttons() {
        for name in ["M1", "M2", "M3", "M4", "C", "Z"] {
            assert!(is_xinput_hidden(name), "{name} должна скрываться в XInput");
        }
        for name in [
            "A", "B", "X", "Y", "LB", "RB", "LS", "RS", "START", "BACK", "GUIDE", "LT", "RT",
        ] {
            assert!(!is_xinput_hidden(name), "{name} есть в XInput");
        }
    }

    #[test]
    fn pad_live_normalizes_axes_and_triggers() {
        let live = LiveState {
            buttons: vec![],
            hat: "up".into(),
            lx: 32767,
            ly: -32768,
            rx: 0,
            ry: 16384,
            lt: 255,
            rt: 0,
            gyro: [0.0; 3],
            accel: [0.0; 3],
            battery: None,
            active_layer: "base".into(),
            timestamp_ms: 0,
            radial_menu: None,
        };
        let pl = PadLive::from_live(&live);
        assert!((pl.lx - 1.0).abs() < 0.001);
        assert!((pl.ly + 1.0).abs() < 0.001);
        assert!((pl.ry - 0.5).abs() < 0.001);
        assert!((pl.lt - 1.0).abs() < 0.001);
        assert_eq!(pl.rt, 0.0);
    }
}
