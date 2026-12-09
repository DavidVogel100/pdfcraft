//! "How to use" balloons: a short tour of the 3D model's controls, each balloon pointing at the
//! real thing (the model, the Model Tree, Section view, Explode, the Mates folder) with a picture
//! of the mouse button to use. It opens by itself the first time a model is shown, and again
//! from the "How to use" button at the top of the Model Tree.

use egui::{Align2, Color32, CornerRadius, Id, LayerId, Order, Rect, Shape, Stroke, pos2, vec2};

use super::{Load, View3d};
use crate::icons;
use crate::theme::{self, Tokens};

/// What a balloon points at.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Spot {
    Model,
    Tree,
    Section,
    Explode,
    Mates,
    Help,
}

/// The mouse picture on a balloon: which button is used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mouse {
    None,
    Left,
    Wheel,
    ShiftLeft,
    Right,
}

struct Step {
    spot: Spot,
    mouse: Mouse,
    title: &'static str,
    body: &'static str,
}

/// Every balloon, in order. Those about mates are left out when the model has none.
const STEPS: [Step; 9] = [
    Step {
        spot: Spot::Model,
        mouse: Mouse::Left,
        title: "Turn the model",
        body: "Hold the left mouse button down on the model and move the mouse. The model turns with it.",
    },
    Step {
        spot: Spot::Model,
        mouse: Mouse::Wheel,
        title: "Zoom in and out",
        body: "Roll the mouse wheel over the model. Double-click the model to go back to where it started.",
    },
    Step {
        spot: Spot::Model,
        mouse: Mouse::ShiftLeft,
        title: "Slide the model",
        body: "Hold the Shift key, then hold the left mouse button down and move the mouse.",
    },
    Step {
        spot: Spot::Model,
        mouse: Mouse::Right,
        title: "Move a part",
        body: "Hold the RIGHT mouse button down on a part and move the mouse. The part moves the way it moves in the real assembly: it slides, turns, or stays put, and the parts joined to it follow. Parts with no mates stay put.",
    },
    Step {
        spot: Spot::Tree,
        mouse: Mouse::Left,
        title: "The list of parts",
        body: "Click a part's name and it lights up blue on the model. Click a part on the model and its name is picked here. The eye at the end of a row hides or shows that part.",
    },
    Step {
        spot: Spot::Section,
        mouse: Mouse::Left,
        title: "Look inside",
        body: "Tick Section view to cut the model open. Drag the slider to move the cut.",
    },
    Step {
        spot: Spot::Explode,
        mouse: Mouse::Left,
        title: "Take it apart",
        body: "Tick Explode to spread the parts out. Untick it and they go back together.",
    },
    Step {
        spot: Spot::Mates,
        mouse: Mouse::Left,
        title: "How the parts fit",
        body: "The Mates folder, at the end of the list, shows how the parts are joined. Put parts back returns every part to where it started. Moving parts never changes the file.",
    },
    Step {
        spot: Spot::Help,
        mouse: Mouse::None,
        title: "See this again",
        body: "Click How to use, at the top of this panel, whenever you want these tips again.",
    },
];

/// The tour: which balloon is showing, if any.
#[derive(Default)]
pub(crate) struct Tour {
    step: Option<usize>,
    /// Checked once per document whether it should open by itself.
    asked: bool,
}

fn spot_id(spot: Spot) -> Id {
    Id::new(("view3d-tour-spot", spot))
}

fn seen_id() -> Id {
    Id::new("view3d-tour-seen")
}

/// Records where `spot` was drawn this frame, for its balloon.
pub(crate) fn mark(ui: &egui::Ui, spot: Spot, rect: Rect) {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| d.insert_temp(spot_id(spot), (rect, pass)));
}

/// Where `spot` was drawn this frame or the one before.
fn spot_rect(ctx: &egui::Context, spot: Spot) -> Option<Rect> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<(Rect, u64)>(spot_id(spot))).filter(|(_, at)| at.saturating_add(1) >= pass).map(|(r, _)| r)
}

/// The steps this document shows (none about mates when it has none).
fn steps(view: &View3d) -> Vec<usize> {
    let mates = view.models.values().any(|m| m.mates.mates.is_some());
    (0..STEPS.len()).filter(|&k| mates || !(STEPS[k].spot == Spot::Mates || STEPS[k].mouse == Mouse::Right)).collect()
}

/// The "How to use" button, at the top of the Model Tree.
pub(crate) fn help_controls(ui: &mut egui::Ui, t: &Tokens, view: &mut View3d) {
    if !view.models.values().any(|m| matches!(m.load, Load::Ready(_))) {
        return;
    }
    ui.add_space(4.0);
    let row = ui.horizontal(|ui| {
        ui.add(icons::image("circle-help", 16.0, t.accent_text));
        let open = view.tour.step.is_some();
        let resp = ui
            .add(egui::Button::new(egui::RichText::new(tl!("How to use")).font(theme::medium(13.0))).selected(open))
            .on_hover_text(tl!("Show how to turn, zoom, move parts and look inside, one tip at a time"));
        if resp.clicked() {
            view.tour.step = if open { None } else { steps(view).first().copied() };
        }
    });
    mark(ui, Spot::Help, row.response.rect);
    ui.add_space(4.0);
    ui.separator();
}

/// Opens the tour the first time a model is shown, and draws the balloon showing.
pub(crate) fn show(ctx: &egui::Context, t: &Tokens, view: &mut View3d) {
    let model = view.models.values().filter(|m| matches!(m.load, Load::Ready(_))).find_map(|m| m.screen);
    if !view.tour.asked && model.is_some() {
        view.tour.asked = true;
        let seen = ctx.data_mut(|d| d.get_persisted::<bool>(seen_id())).unwrap_or(false);
        if !seen {
            view.tour.step = steps(view).first().copied();
        }
    }
    let Some(k) = view.tour.step else { return };
    let list = steps(view);
    let Some(at) = list.iter().position(|&s| s == k) else {
        view.tour.step = None;
        return;
    };
    let step = &STEPS[k];
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        finish(ctx, view);
        return;
    }
    let target = match step.spot {
        Spot::Model => model,
        spot => spot_rect(ctx, spot),
    };
    // The balloon: beside a control in the panel (pointing right at it), or over the top of
    // the model (pointing down into it). With its target not on screen, in the middle.
    let screen = ctx.content_rect();
    let width = 300.0;
    // The balloon's size, as last drawn.
    let size = ctx.memory(|m| m.area_rect(Id::new("view3d-tour"))).map_or(vec2(width + 30.0, 170.0), |r| r.size());
    let (pivot, pos, tip) = match (step.spot, target) {
        // Off the model, so the press the tip asks for isn't on the balloon: above it, else
        // below; with no room (a model filling the view), in its top-left corner, not over the
        // Model Tree beside it.
        (Spot::Model, Some(r)) => {
            let gap = 12.0;
            let x = r.center().x.clamp(screen.left() + size.x / 2.0 + 8.0, screen.right() - size.x / 2.0 - 8.0);
            if r.top() - gap - size.y >= screen.top() + 60.0 {
                (Align2::CENTER_BOTTOM, pos2(x, r.top() - gap), None)
            } else if r.bottom() + gap + size.y <= screen.bottom() - 8.0 {
                (Align2::CENTER_TOP, pos2(x, r.bottom() + gap), None)
            } else {
                (Align2::LEFT_TOP, pos2(r.left() + 16.0, r.top() + 16.0), None)
            }
        }
        (_, Some(r)) => {
            let y = r.center().y.clamp(screen.top() + 60.0, screen.bottom() - 60.0);
            (Align2::RIGHT_CENTER, pos2(r.left() - 14.0, y), Some(pos2(r.left() - 2.0, y)))
        }
        (_, None) => (Align2::CENTER_CENTER, screen.center(), None),
    };
    let mut next = None;
    let mut close = false;
    let area = egui::Area::new(Id::new("view3d-tour")).order(Order::Foreground).pivot(pivot).fixed_pos(pos).constrain(true).show(ctx, |ui| {
        egui::Frame::new()
            .fill(t.card)
            .stroke(Stroke::new(1.5, t.accent))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::same(14))
            .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(60) })
            .show(ui, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    if step.mouse != Mouse::None {
                        let wide = if step.mouse == Mouse::ShiftLeft { 80.0 } else { 56.0 };
                        let (r, _) = ui.allocate_exact_size(vec2(wide, 64.0), egui::Sense::hover());
                        paint_mouse(ui.painter(), r, step.mouse, t);
                        ui.add_space(6.0);
                    }
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(tl!(step.title)).font(theme::semibold(15.0)).color(t.text));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if icons::button(ui, "x", 22.0, false, tl!("Close the tips")).clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(2.0);
                        ui.label(egui::RichText::new(tl!(step.body)).font(theme::regular(13.0)).color(t.text));
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let count = crate::i18n::fmt(tl!("Tip {n} of {all}"), &[("n", &(at + 1).to_string()), ("all", &list.len().to_string())]);
                    ui.label(egui::RichText::new(count).font(theme::regular(12.0)).color(t.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let last = at + 1 == list.len();
                        let label = if last { tl!("Done") } else { tl!("Next") };
                        let go = ui.add(egui::Button::new(egui::RichText::new(label).font(theme::medium(13.0)).color(Color32::WHITE)).fill(t.accent));
                        if go.clicked() {
                            next = Some(list.get(at + 1).copied());
                        }
                        if at > 0 && ui.button(tl!("Back")).clicked() {
                            next = Some(Some(list[at - 1]));
                        }
                    });
                });
            });
    });
    let balloon = area.response.rect;
    // What the balloon points at: outlined, with a pointer from the balloon's side to it.
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("view3d-tour-pointer")));
    if let Some(r) = target {
        painter.rect_stroke(r.expand(3.0), CornerRadius::same(6), Stroke::new(2.5, t.accent), egui::StrokeKind::Outside);
        if let Some(tip) = tip {
            let base = balloon.right() - 1.0;
            let y = tip.y.clamp(balloon.top() + 14.0, balloon.bottom() - 14.0);
            let points = vec![pos2(base, y - 9.0), pos2(tip.x.max(base + 4.0), tip.y), pos2(base, y + 9.0)];
            painter.add(Shape::convex_polygon(points, t.card, Stroke::new(1.5, t.accent)));
        }
    }
    if close {
        finish(ctx, view);
    } else if let Some(n) = next {
        match n {
            Some(n) => view.tour.step = Some(n),
            None => finish(ctx, view),
        }
    }
}

/// The tour closed: it doesn't open by itself again.
fn finish(ctx: &egui::Context, view: &mut View3d) {
    view.tour.step = None;
    ctx.data_mut(|d| d.insert_persisted(seen_id(), true));
}

/// A mouse seen from above in `r`, the button to use filled in the accent colour, with "Shift +"
/// beside it when Shift is held.
fn paint_mouse(painter: &egui::Painter, r: Rect, mouse: Mouse, t: &Tokens) {
    let shift = mouse == Mouse::ShiftLeft;
    let body = if shift {
        Rect::from_min_size(pos2(r.right() - 34.0, r.top() + 4.0), vec2(32.0, 50.0))
    } else {
        Rect::from_center_size(pos2(r.center().x, r.top() + 29.0), vec2(32.0, 50.0))
    };
    let line = Stroke::new(1.5, t.text_muted);
    let split = body.top() + 20.0;
    let mid = body.center().x;
    let fill = t.accent;
    let soft = t.accent_soft;
    // The button used.
    let left = Rect::from_min_max(body.min, pos2(mid, split));
    let right = Rect::from_min_max(pos2(mid, body.top()), pos2(body.right(), split));
    match mouse {
        Mouse::Left | Mouse::ShiftLeft => {
            painter.rect_filled(left, CornerRadius { nw: 15, ne: 0, sw: 0, se: 0 }, fill);
        }
        Mouse::Right => {
            painter.rect_filled(right, CornerRadius { nw: 0, ne: 15, sw: 0, se: 0 }, fill);
        }
        Mouse::Wheel | Mouse::None => {}
    }
    painter.rect_stroke(body, CornerRadius::same(15), line, egui::StrokeKind::Inside);
    painter.line_segment([pos2(body.left(), split), pos2(body.right(), split)], line);
    painter.line_segment([pos2(mid, body.top()), pos2(mid, split)], line);
    let wheel = Rect::from_center_size(pos2(mid, body.top() + 11.0), vec2(6.0, 11.0));
    painter.rect(wheel, CornerRadius::same(3), if mouse == Mouse::Wheel { fill } else { soft }, line, egui::StrokeKind::Inside);
    if mouse == Mouse::Wheel {
        // Up and down arrows beside the wheel.
        for (y, d) in [(body.top() + 2.0, -1.0), (body.top() + 20.0, 1.0)] {
            let x = body.right() + 7.0;
            painter.add(Shape::convex_polygon(vec![pos2(x - 4.0, y), pos2(x + 4.0, y), pos2(x, y + 5.0 * d)], fill, Stroke::NONE));
        }
    }
    if shift {
        let key = Rect::from_min_size(pos2(r.left(), body.center().y - 10.0), vec2(38.0, 20.0));
        painter.rect(key, CornerRadius::same(4), t.card, line, egui::StrokeKind::Inside);
        painter.text(key.center(), Align2::CENTER_CENTER, tl!("Shift"), theme::medium(11.0), t.text);
        painter.text(pos2(key.right() + 2.0, key.center().y), Align2::LEFT_CENTER, "+", theme::medium(12.0), t.text_muted);
    }
    // Motion lines under the mouse: it moves while the button is held.
    if matches!(mouse, Mouse::Left | Mouse::ShiftLeft | Mouse::Right) {
        let y = body.bottom() + 6.0;
        let (a, b) = (pos2(body.left() + 2.0, y), pos2(body.right() - 2.0, y));
        painter.line_segment([a, b], Stroke::new(1.5, fill));
        for (tip, d) in [(a, 1.0), (b, -1.0)] {
            painter.add(Shape::convex_polygon(vec![tip, pos2(tip.x + 5.0 * d, y - 3.5), pos2(tip.x + 5.0 * d, y + 3.5)], fill, Stroke::NONE));
        }
    }
}
