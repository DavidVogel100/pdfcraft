//! The Help card: a small window over the 3D view that is always there while a model is shown.
//! It can be dragged anywhere and folded to its title bar, but not closed, so it can't be lost.
//! A button for each thing the viewer does shows a moving picture of it being done, the steps
//! under it, and outlines the control in the panel it uses. While measuring, it shows the
//! measuring steps, each ticked as it is done.

use egui::{Align2, Color32, CornerRadius, Id, Pos2, Rect, Shape, Stroke, pos2, vec2};

use super::tour::{self, Mouse, Spot};
use super::{Load, View3d};
use crate::theme::{self, Tokens};

/// What the card shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Topic {
    #[default]
    Turn,
    Zoom,
    Slide,
    Move,
    Measure,
    Inside,
    Apart,
    Reset,
}

const TOPICS: [Topic; 8] = [Topic::Turn, Topic::Zoom, Topic::Slide, Topic::Move, Topic::Measure, Topic::Inside, Topic::Apart, Topic::Reset];

impl Topic {
    fn name(self) -> &'static str {
        match self {
            Topic::Turn => tl!("Turn"),
            Topic::Zoom => tl!("Zoom"),
            Topic::Slide => tl!("Slide"),
            Topic::Move => tl!("Move a part"),
            Topic::Measure => tl!("Measure"),
            Topic::Inside => tl!("Look inside"),
            Topic::Apart => tl!("Take apart"),
            Topic::Reset => tl!("Start over"),
        }
    }

    fn steps(self) -> Vec<&'static str> {
        match self {
            Topic::Turn => vec![tl!("Hold the LEFT mouse button down on the model."), tl!("Move the mouse. The model turns with it.")],
            Topic::Zoom => vec![tl!("Point at the model."), tl!("Roll the mouse wheel: away from you to zoom in, toward you to zoom out.")],
            Topic::Slide => vec![tl!("Hold the Shift key down."), tl!("Hold the LEFT mouse button down on the model and move the mouse.")],
            Topic::Move => vec![
                tl!("Hold the RIGHT mouse button down on a part."),
                tl!("Move the mouse. The part moves the way it does in the real assembly."),
                tl!("Click Put parts back, by the Mates folder, to put every part back."),
            ],
            // Measuring has its own steps, ticked as they are done (`measure_steps`).
            Topic::Measure => vec![],
            Topic::Inside => vec![tl!("Tick Section view in the panel (outlined)."), tl!("Drag the slider under it to move the cut.")],
            Topic::Apart => vec![tl!("Tick Explode in the panel (outlined)."), tl!("Drag the slider to spread the parts. Untick it to put them back.")],
            Topic::Reset => vec![tl!("Double-click the model."), tl!("It goes back to the view it opened on.")],
        }
    }

    /// The control in the panel it uses, outlined while it is shown.
    fn spot(self) -> Option<Spot> {
        match self {
            Topic::Measure => Some(Spot::Measure),
            Topic::Inside => Some(Spot::Section),
            Topic::Apart => Some(Spot::Explode),
            Topic::Move => Some(Spot::Mates),
            _ => None,
        }
    }

    fn mouse(self) -> Mouse {
        match self {
            Topic::Turn | Topic::Measure | Topic::Inside | Topic::Apart | Topic::Reset => Mouse::Left,
            Topic::Zoom => Mouse::Wheel,
            Topic::Slide => Mouse::ShiftLeft,
            Topic::Move => Mouse::Right,
        }
    }
}

/// The card's state: the topic picked, and the measuring it last saw (to follow it).
#[derive(Default)]
pub(crate) struct Help {
    pub(crate) topic: Topic,
    was_measuring: bool,
}

fn card_id() -> Id {
    Id::unique("view3d-help")
}

/// Folds the card to its title bar (`open` false) or opens it, as its ▼ does.
pub(crate) fn set_open(ctx: &egui::Context, open: bool) {
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ctx, card_id().with("collapsing"), true);
    state.set_open(open);
    state.store(ctx);
}

/// Draws the Help card while a model is shown. `area` is where the pages are, for where the
/// card first opens (its bottom-left corner); after that it stays where it is dragged.
pub(crate) fn show(ctx: &egui::Context, area: Rect, view: &mut View3d) {
    if !view.models.values().any(|m| matches!(m.load, Load::Ready(_)) && m.screen.is_some()) {
        return;
    }
    let t = Tokens::get(ctx);
    // Turning Measure on shows how to measure.
    if view.measuring && !view.help.was_measuring {
        view.help.topic = Topic::Measure;
    }
    view.help.was_measuring = view.measuring;
    let mates = view.models.values().any(|m| m.mates.mates.is_some());
    let mut start_tour = false;
    let mut start_measuring = false;
    let window = egui::Window::new(egui::RichText::new(tl!("Help")).font(theme::semibold(14.0)))
        .id(card_id())
        .collapsible(true)
        .resizable(false)
        .pivot(Align2::LEFT_BOTTOM)
        .default_pos(area.left_bottom() + vec2(16.0, -44.0))
        .default_width(300.0)
        .constrain(true);
    let shown = window.show(ctx, |ui| {
        ui.set_width(300.0);
        // The topics, two rows of four.
        let topics: Vec<Topic> = TOPICS.iter().copied().filter(|&k| mates || k != Topic::Move).collect();
        egui::Grid::new("view3d-help-topics").spacing(vec2(4.0, 4.0)).show(ui, |ui| {
            for (n, &k) in topics.iter().enumerate() {
                let picked = view.help.topic == k;
                let text = egui::RichText::new(k.name()).font(theme::medium(12.0));
                let text = if picked { text.color(Color32::WHITE) } else { text };
                let button = egui::Button::new(text).min_size(vec2(70.0, 26.0));
                let button = if picked { button.fill(t.accent) } else { button };
                if ui.add(button).clicked() {
                    view.help.topic = k;
                }
                if n % 4 == 3 {
                    ui.end_row();
                }
            }
        });
        ui.add_space(6.0);
        let topic = view.help.topic;
        // The moving picture: the mouse to use beside a model being worked.
        let (r, _) = ui.allocate_exact_size(vec2(300.0, 96.0), egui::Sense::hover());
        let painter = ui.painter_at(r);
        painter.rect_filled(r, CornerRadius::same(6), t.pasteboard);
        let time = ui.input(|i| i.time) as f32;
        let mouse_at = Rect::from_min_size(r.left_top() + vec2(8.0, 18.0), vec2(if topic.mouse() == Mouse::ShiftLeft { 76.0 } else { 48.0 }, 58.0));
        tour::paint_mouse(&painter, mouse_at, topic.mouse(), &t);
        let stage = Rect::from_min_max(pos2(mouse_at.right() + 8.0, r.top() + 6.0), r.right_bottom() - vec2(6.0, 6.0));
        animate(&painter, stage, topic, time, &t);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        ui.add_space(6.0);
        if topic == Topic::Measure {
            start_measuring = measure_steps(ui, &t, view);
        } else {
            for (n, step) in topic.steps().into_iter().enumerate() {
                step_row(ui, &t, n + 1, step, None);
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            start_tour = ui.button(tl!("Show me around")).on_hover_text(tl!("A tip beside each control, one at a time")).clicked();
        });
    });
    // The control the topic uses, outlined in the panel, pulsing.
    if let Some(shown) = &shown
        && shown.inner.is_some()
        && let Some(spot) = view.help.topic.spot()
        && let Some(target) = tour::spot_rect(ctx, spot)
    {
        let time = ctx.input(|i| i.time) as f32;
        let glow = 0.55 + 0.45 * (time * 3.0).sin().abs();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("view3d-help-spot")));
        painter.rect_stroke(target.expand(3.0), CornerRadius::same(6), Stroke::new(2.5, t.accent.gamma_multiply(glow)), egui::StrokeKind::Outside);
    }
    if start_measuring {
        view.measuring = true;
        view.noting = false;
    }
    if start_tour {
        tour::start(view);
    }
}

/// One numbered step, ticked when `done` says so.
fn step_row(ui: &mut egui::Ui, t: &Tokens, n: usize, text: &str, done: Option<bool>) {
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
        let done = done.unwrap_or(false);
        ui.painter().circle_filled(r.center(), 9.0, if done { Color32::from_rgb(0x2E, 0x9E, 0x5B) } else { t.accent });
        let mark = if done { "✓".to_owned() } else { n.to_string() };
        ui.painter().text(r.center(), Align2::CENTER_CENTER, mark, theme::semibold(11.0), Color32::WHITE);
        let text = egui::RichText::new(text).font(theme::regular(13.0));
        let text = if done { text.color(t.text_muted) } else { text.color(t.text) };
        ui.add(egui::Label::new(text).wrap());
    });
}

/// The measuring steps, each ticked once done. Whether Start measuring was clicked.
fn measure_steps(ui: &mut egui::Ui, t: &Tokens, view: &View3d) -> bool {
    let measuring = view.measuring && !view.explode.apart();
    let picks = view.models.values().map(|m| m.measure.picks.len()).max().unwrap_or(0);
    let any = view.models.values().any(|m| m.measure.count() > 0);
    let mut start = false;
    if view.explode.apart() {
        ui.label(egui::RichText::new(tl!("Untick Explode first: parts are measured where they belong.")).color(t.text_muted));
    }
    step_row(ui, t, 1, tl!("Turn Measure on (outlined in the panel), or click Start measuring here."), Some(measuring));
    if !measuring && !view.explode.apart() {
        ui.indent("view3d-help-start", |ui| {
            let go = egui::Button::new(egui::RichText::new(tl!("Start measuring")).font(theme::medium(13.0)).color(Color32::WHITE)).fill(t.accent);
            start = ui.add(go).clicked();
        });
    }
    step_row(ui, t, 2, tl!("Click a face or an edge of the model. A hole shows its size."), Some(measuring && (picks >= 1 || any)));
    step_row(ui, t, 3, tl!("Click a second face to measure between the two."), Some(measuring && (picks >= 2 || any)));
    step_row(
        ui,
        t,
        4,
        tl!("Every measurement stays on the model. To delete one, point at its pink label and press Delete, or click its ×."),
        None,
    );
    start
}

/// A box drawn turned by `yaw` and tipped by `pitch` (radians), `size` across, its middle at
/// `at`: the faces toward the viewer, shaded. The corners on screen, for marks on its faces.
fn paint_box(painter: &egui::Painter, at: Pos2, size: egui::Vec2, depth: f32, yaw: f32, pitch: f32, color: Color32) -> [Pos2; 8] {
    let (w, h, d) = (size.x / 2.0, size.y / 2.0, depth / 2.0);
    let corners = [[-w, -h, -d], [w, -h, -d], [w, h, -d], [-w, h, -d], [-w, -h, d], [w, -h, d], [w, h, d], [-w, h, d]];
    let (sy, cy, sp, cp) = (yaw.sin(), yaw.cos(), pitch.sin(), pitch.cos());
    let turned = corners.map(|[x, y, z]| {
        let (x, z) = (x * cy + z * sy, -x * sy + z * cy);
        let (y, z) = (y * cp - z * sp, y * sp + z * cp);
        [x, y, z]
    });
    let screen = turned.map(|[x, y, _]| at + vec2(x, y));
    // Each face: its corners, outward; drawn when it faces the viewer (z toward -).
    let faces: [([usize; 4], f32); 6] = [
        ([0, 1, 2, 3], 0.85),
        ([5, 4, 7, 6], 0.85),
        ([4, 0, 3, 7], 0.7),
        ([1, 5, 6, 2], 0.7),
        ([4, 5, 1, 0], 1.0),
        ([3, 2, 6, 7], 0.55),
    ];
    let mut shown: Vec<(f32, [usize; 4], f32)> = faces
        .iter()
        .filter_map(|&(f, shade)| {
            let (a, b, c) = (turned[f[0]], turned[f[1]], turned[f[2]]);
            let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - a[0], c[1] - a[1]]);
            let facing = u[0] * v[1] - u[1] * v[0];
            (facing < 0.0).then(|| (f.iter().map(|&k| turned[k][2]).sum::<f32>(), f, shade))
        })
        .collect();
    shown.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, f, shade) in shown {
        let fill = Color32::from_rgb((f32::from(color.r()) * shade) as u8, (f32::from(color.g()) * shade) as u8, (f32::from(color.b()) * shade) as u8);
        painter.add(Shape::convex_polygon(f.iter().map(|&k| screen[k]).collect(), fill, Stroke::new(1.0, Color32::from_black_alpha(90))));
    }
    screen
}

/// The pointer arrow at `at`, pressed (a ring around its tip) when `down`.
fn paint_pointer(painter: &egui::Painter, at: Pos2, down: bool, t: &Tokens) {
    if down {
        painter.circle_stroke(at, 7.0, Stroke::new(2.0, t.accent));
    }
    let points = vec![at, at + vec2(0.0, 16.0), at + vec2(4.5, 12.0), at + vec2(8.0, 19.0), at + vec2(10.5, 18.0), at + vec2(7.0, 11.0), at + vec2(12.0, 11.0)];
    painter.add(Shape::closed_line(points.clone(), Stroke::new(1.0, Color32::BLACK)));
    painter.add(Shape::convex_polygon(vec![at, at + vec2(0.0, 16.0), at + vec2(12.0, 11.0)], Color32::WHITE, Stroke::NONE));
    painter.add(Shape::line(points.into_iter().chain(std::iter::once(at)).collect(), Stroke::new(1.2, Color32::BLACK)));
}

/// A tick box with `label`, ticked when `on`, at `at`.
fn paint_tick(painter: &egui::Painter, at: Pos2, label: &str, on: bool, t: &Tokens) {
    let b = Rect::from_min_size(at, vec2(13.0, 13.0));
    painter.rect(b, CornerRadius::same(3), if on { t.accent } else { Color32::WHITE }, Stroke::new(1.2, t.text_muted), egui::StrokeKind::Inside);
    if on {
        painter.add(Shape::line(vec![b.left_center() + vec2(3.0, 0.0), b.center_bottom() + vec2(-1.0, -3.0), b.right_top() + vec2(-2.5, 3.0)], Stroke::new(2.0, Color32::WHITE)));
    }
    painter.text(b.right_center() + vec2(5.0, 0.0), Align2::LEFT_CENTER, label, theme::medium(11.0), t.text);
}

/// A loop from 0 to 1 every `seconds`.
fn phase(time: f32, seconds: f32) -> f32 {
    (time / seconds).fract()
}

/// Up from 0 to 1 and back over a loop, eased.
fn swing(p: f32) -> f32 {
    0.5 - 0.5 * (p * std::f32::consts::TAU).cos()
}

/// The moving picture for `topic` in `r` at `time` seconds.
fn animate(painter: &egui::Painter, r: Rect, topic: Topic, time: f32, t: &Tokens) {
    let steel = Color32::from_rgb(0x9A, 0xA7, 0xB8);
    let brass = Color32::from_rgb(0xD9, 0xA4, 0x41);
    let mid = r.center();
    let ink = Color32::from_rgb(0xE0, 0x1B, 0x8A);
    match topic {
        Topic::Turn => {
            let s = swing(phase(time, 4.0));
            paint_box(painter, mid, vec2(60.0, 44.0), 44.0, -0.9 + 1.8 * s, 0.45, steel);
            paint_pointer(painter, mid + vec2(-50.0 + 100.0 * s, 26.0), true, t);
        }
        Topic::Zoom => {
            let s = swing(phase(time, 3.0));
            let k = 0.6 + 0.7 * s;
            paint_box(painter, mid, vec2(60.0, 44.0) * k, 44.0 * k, 0.6, 0.45, steel);
            paint_pointer(painter, mid + vec2(8.0, 8.0), false, t);
        }
        Topic::Slide => {
            let s = swing(phase(time, 4.0));
            let off = vec2(-40.0 + 80.0 * s, 0.0);
            paint_box(painter, mid + off, vec2(50.0, 38.0), 38.0, 0.6, 0.45, steel);
            paint_pointer(painter, mid + off + vec2(4.0, 6.0), true, t);
        }
        Topic::Move => {
            // A block on a rail: the block slides along it, the rail stays.
            let s = swing(phase(time, 4.0));
            paint_box(painter, mid + vec2(0.0, 22.0), vec2(150.0, 14.0), 30.0, 0.35, 0.5, steel);
            let at = mid + vec2(-50.0 + 100.0 * s, 0.0);
            paint_box(painter, at, vec2(30.0, 26.0), 26.0, 0.35, 0.5, brass);
            paint_pointer(painter, at + vec2(2.0, -2.0), true, t);
        }
        Topic::Measure => {
            // A click on one face, then the other, then the size between them.
            let p = phase(time, 5.0);
            let c = paint_box(painter, mid, vec2(80.0, 40.0), 40.0, 0.55, 0.4, steel);
            let face = |a: usize, b: usize, cc: usize, d: usize| pos2((c[a].x + c[b].x + c[cc].x + c[d].x) / 4.0, (c[a].y + c[b].y + c[cc].y + c[d].y) / 4.0);
            // The two end faces, facing the viewer or not, are what the picks show.
            let (a, b) = (face(4, 0, 3, 7), face(1, 5, 6, 2));
            let pointer = if p < 0.25 {
                a + (b - a) * 0.0 + vec2(-40.0, 30.0) * (1.0 - p / 0.25)
            } else if p < 0.5 {
                a + (b - a) * ((p - 0.25) / 0.25)
            } else {
                b + vec2(10.0, 20.0) * ((p - 0.5) / 0.5).min(1.0)
            };
            let first = p >= 0.2;
            let second = p >= 0.45;
            if first {
                painter.circle(a, 4.0, Color32::WHITE, Stroke::new(2.0, ink));
            }
            if second {
                painter.circle(b, 4.0, Color32::WHITE, Stroke::new(2.0, ink));
                painter.line_segment([a, b], Stroke::new(2.0, ink));
                let label = painter.layout_no_wrap("2.000 in".to_owned(), theme::semibold(11.0), Color32::WHITE);
                let at = pos2((a.x + b.x) / 2.0 - label.size().x / 2.0, (a.y + b.y) / 2.0 - 24.0);
                painter.rect_filled(Rect::from_min_size(at, label.size()).expand(3.0), CornerRadius::same(3), ink);
                painter.galley(at, label, Color32::WHITE);
            }
            let down = (0.17..0.22).contains(&p) || (0.42..0.47).contains(&p);
            paint_pointer(painter, pointer, down, t);
        }
        Topic::Inside => {
            // Section view ticked: the front half cut away, the cut moving.
            let p = phase(time, 5.0);
            let on = p > 0.15;
            paint_tick(painter, r.left_top() + vec2(4.0, 4.0), tl!("Section view"), on, t);
            let s = if on { swing((p - 0.15) / 0.85) } else { 0.0 };
            let depth = if on { 50.0 * (0.25 + 0.6 * s) } else { 50.0 };
            let c = paint_box(painter, mid + vec2(0.0, 10.0), vec2(80.0, 50.0), depth, 0.0, 0.0, steel);
            if on {
                // The cut face, with the hole through it.
                let face = Rect::from_two_pos(c[0], c[2]);
                painter.rect_filled(face, CornerRadius::ZERO, Color32::from_rgb(0xC8, 0x5A, 0x5A));
                painter.circle_filled(face.center(), 12.0, t.pasteboard);
                painter.circle_stroke(face.center(), 12.0, Stroke::new(1.0, Color32::from_black_alpha(90)));
            } else {
                painter.circle_filled(Rect::from_two_pos(c[0], c[2]).center(), 3.0, Color32::from_black_alpha(60));
            }
        }
        Topic::Apart => {
            let p = phase(time, 5.0);
            let on = (0.15..0.85).contains(&p);
            paint_tick(painter, r.left_top() + vec2(4.0, 4.0), tl!("Explode"), on, t);
            let s = if on { swing((p - 0.15) / 0.7) } else { 0.0 };
            let gap = 28.0 * s;
            paint_box(painter, mid + vec2(-gap - 22.0, 10.0), vec2(40.0, 40.0), 40.0, 0.55, 0.4, steel);
            paint_box(painter, mid + vec2(gap + 22.0, 10.0), vec2(40.0, 40.0), 40.0, 0.55, 0.4, brass);
        }
        Topic::Reset => {
            // Turned away, a double-click, and it is back as it opened.
            let p = phase(time, 4.0);
            let back = p > 0.55;
            let yaw = if back { 0.6 } else { 0.6 + 1.6 * (p / 0.55).min(1.0) * 0.6 };
            paint_box(painter, mid, vec2(60.0, 44.0), 44.0, yaw, if back { 0.45 } else { 0.1 }, steel);
            let down = (0.45..0.5).contains(&p) || (0.52..0.57).contains(&p);
            paint_pointer(painter, mid + vec2(6.0, 4.0), down, t);
            if (0.45..0.7).contains(&p) {
                painter.text(mid + vec2(24.0, -6.0), Align2::LEFT_CENTER, tl!("double-click"), theme::semibold(11.0), t.accent);
            }
        }
    }
}
