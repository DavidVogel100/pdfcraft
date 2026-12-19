//! The Measure tool on a 3D model: clicks pick faces, whose surfaces are found again from their
//! triangles (`pdfcraft_prc_render::shapes`), and what lies between them is drawn on the model
//! and listed in the Model Tree panel, in the model's units.

use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, pos2, vec2};
use pdfcraft_prc_render::measure::{Pick, Picked, Reading, arc_length, between, face_at, picked, single};
use pdfcraft_prc_render::{Camera, WorldMesh};

use super::scene::Scene;

/// The measuring colour: drawn over any model colour.
const INK: Color32 = Color32::from_rgb(0xE0, 0x1B, 0x8A);

/// One model's measurement being made: the faces picked (one or two) and what they read; and
/// the measurements made before it, which stay on the model until each is deleted.
#[derive(Clone, Debug, Default)]
pub(crate) struct Measure {
    pub(crate) picks: Vec<Picked>,
    pub(crate) readings: Vec<Reading>,
    /// The edges picked, as the points along them, drawn over the model.
    pub(crate) edges: Vec<Vec<[f64; 3]>>,
    /// Per reading, where the user dragged its label: from the point it measures, on screen.
    pub(crate) moved: Vec<Option<egui::Vec2>>,
    /// The measurements finished before this one, oldest first (each with no `kept` of its own).
    pub(crate) kept: Vec<Measure>,
}

impl Measure {
    /// A click on the model at world point `point`, on mesh `mesh`: the face there is picked,
    /// starting again after two.
    pub(crate) fn pick(&mut self, meshes: &[WorldMesh], mesh: usize, point: [f64; 3]) {
        self.start_again_after_two();
        let face = meshes.get(mesh).and_then(|m| face_at(&m.mesh, point));
        self.picks.push(picked(meshes, Pick { mesh, face, point }));
        self.read();
    }

    /// A click on an edge line at `point`: the edge is picked, as a face would be.
    pub(crate) fn pick_edge(&mut self, edge: &pdfcraft_prc_render::edges::Edge, point: [f64; 3]) {
        self.start_again_after_two();
        self.picks.push(pdfcraft_prc_render::measure::picked_edge(edge, point));
        // The piece measured: one straight or one arc.
        self.edges.push(edge.piece(point).path);
        self.read();
    }

    fn start_again_after_two(&mut self) {
        if self.picks.len() >= 2 {
            self.finish();
        }
    }

    /// The measurement being made is finished: it stays on the model (when it read anything)
    /// and the next click starts a new one.
    pub(crate) fn finish(&mut self) {
        if self.readings.is_empty() {
            self.clear();
            return;
        }
        let done = Measure {
            picks: std::mem::take(&mut self.picks),
            readings: std::mem::take(&mut self.readings),
            edges: std::mem::take(&mut self.edges),
            moved: std::mem::take(&mut self.moved),
            kept: Vec::new(),
        };
        self.kept.push(done);
    }

    /// Every measurement on the model, the one being made last.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Measure> {
        self.kept.iter().chain(std::iter::once(self))
    }

    /// Label `g` (counted across `all`): the measurement it is in (`None` for the one being
    /// made) and its reading there.
    fn find(&self, g: usize) -> Option<(Option<usize>, usize)> {
        let mut first = 0;
        for (s, m) in self.all().enumerate() {
            if g < first + m.readings.len() {
                return Some(((s < self.kept.len()).then_some(s), g - first));
            }
            first += m.readings.len();
        }
        None
    }

    /// Where label `g` was dragged to, and its place within its measurement.
    pub(crate) fn moved_mut(&mut self, g: usize) -> Option<(&mut Option<egui::Vec2>, usize)> {
        let (s, k) = self.find(g)?;
        let m = match s {
            Some(s) => self.kept.get_mut(s)?,
            None => self,
        };
        Some((m.moved.get_mut(k)?, k))
    }

    /// Deletes label `g`'s reading; a measurement left with none goes with it.
    pub(crate) fn remove(&mut self, g: usize) {
        let Some((s, k)) = self.find(g) else { return };
        let m = match s {
            Some(s) => &mut self.kept[s],
            None => &mut *self,
        };
        m.readings.remove(k);
        if k < m.moved.len() {
            m.moved.remove(k);
        }
        if m.readings.is_empty() {
            match s {
                Some(s) => {
                    self.kept.remove(s);
                }
                None => self.clear(),
            }
        }
    }

    /// How many labels there are, across every measurement.
    pub(crate) fn count(&self) -> usize {
        self.all().map(|m| m.readings.len()).sum()
    }

    fn read(&mut self) {
        self.readings = match self.picks.as_slice() {
            [a] => single(a).into_iter().chain(arc_length(a)).collect(),
            [a, b] => {
                let mut out = between(a, b);
                // Each hole's own size too, as a drawing gives both.
                out.extend(single(a));
                out.extend(single(b));
                out
            }
            _ => Vec::new(),
        };
        self.moved = vec![None; self.readings.len()];
    }

    /// Drops the measurement being made (those kept stay).
    pub(crate) fn clear(&mut self) {
        self.picks.clear();
        self.readings.clear();
        self.edges.clear();
        self.moved.clear();
    }

    /// Drops every measurement.
    pub(crate) fn clear_all(&mut self) {
        self.clear();
        self.kept.clear();
    }
}

/// The model's unit, for showing lengths: millimetres per unit, and whether the file says so
/// (else the unit is assumed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Units {
    pub(crate) mm_per_unit: f64,
    pub(crate) stated: bool,
}

impl Units {
    pub(crate) fn of(scene: &Scene) -> Units {
        scene.units.map_or(Units { mm_per_unit: 1.0, stated: false }, |u| Units { mm_per_unit: u.mm_per_unit, stated: u.from_cad_file })
    }

    /// `value` model units as the model's own unit, with the other in brackets: inches with
    /// millimetres for an inch model, else millimetres with inches.
    pub(crate) fn length(&self, value: f64) -> String {
        let mm = value * self.mm_per_unit;
        let inches = mm / 25.4;
        let assumed = if self.stated { "" } else { "?" };
        if (self.mm_per_unit - 25.4).abs() < 1e-9 {
            format!("{inches:.3} in{assumed} ({mm:.2} mm)")
        } else {
            format!("{mm:.2} mm{assumed} ({inches:.3} in)")
        }
    }
}

/// A reading as the panel and the label say it: "Ø 0.750 in (19.05 mm)", "≈ 2.100 in …".
pub(crate) fn text(r: &Reading, units: Units) -> String {
    match *r {
        Reading::Diameter { value, .. } => format!("Ø {}", units.length(value)),
        Reading::Radius { value, .. } => format!("R {}", units.length(value)),
        Reading::Distance { value, exact: true, .. } => units.length(value),
        Reading::Distance { value, exact: false, .. } => format!("≈ {}", units.length(value)),
        Reading::Angle { degrees, .. } => format!("{degrees:.2}°"),
        Reading::ArcLength { value, .. } => units.length(value),
    }
}

/// What a reading is, for the panel.
pub(crate) fn kind(r: &Reading) -> &'static str {
    match r {
        Reading::Diameter { .. } => tl!("Diameter"),
        Reading::Radius { .. } => tl!("Radius"),
        Reading::Distance { exact: true, .. } => tl!("Distance"),
        Reading::Distance { exact: false, .. } => tl!("Distance between the points picked"),
        Reading::Angle { .. } => tl!("Angle"),
        Reading::ArcLength { .. } => tl!("Arc length"),
    }
}

/// Where a reading's label sits by default, from the point it measures: beside it, the readings
/// of one measurement one under another.
pub(crate) fn default_offset(k: usize) -> egui::Vec2 {
    vec2(8.0, -8.0 + 24.0 * k as f32)
}

/// The labels drawn: each one's card, and the × that deletes it (shown on the one hovered).
#[derive(Clone, Debug, Default)]
pub(crate) struct Labels {
    pub(crate) cards: Vec<(usize, Rect)>,
    pub(crate) delete: Option<(usize, Rect)>,
}

/// Draws every measurement in `m` (picks and readings) over the model shown in `r`, drawn by
/// `camera` into a picture `size` pixels big; label `hovered` outlined with its ×; without
/// `with_kept`, only the measurement being made. Where each label is, for dragging and deleting it.
pub(crate) fn paint(painter: &egui::Painter, r: Rect, size: [u32; 2], camera: &Camera, m: &Measure, units: Units, hovered: Option<usize>, with_kept: bool) -> Labels {
    let to_screen = |p: [f64; 3]| -> Option<Pos2> {
        let [x, y] = camera.project(p, size[0], size[1])?;
        let (w, h) = (f64::from(size[0].max(1)), f64::from(size[1].max(1)));
        Some(pos2(r.left() + (x / w) as f32 * r.width(), r.top() + (y / h) as f32 * r.height()))
    };
    let stroke = Stroke::new(2.0, INK);
    let mut out = Labels::default();
    // Dimensioning shows only the measurement being made: the labels counted on past the others.
    let skip = if with_kept { 0 } else { m.kept.len() };
    let mut g: usize = m.kept.iter().take(skip).map(|k| k.readings.len()).sum();
    for set in m.all().skip(skip) {
        // Picked edges, along their length.
        for path in &set.edges {
            let points: Vec<Pos2> = path.iter().filter_map(|&p| to_screen(p)).collect();
            if points.len() >= 2 {
                painter.add(egui::Shape::line(points, Stroke::new(3.0, INK)));
            }
        }
        for p in &set.picks {
            if let Some(at) = to_screen(p.pick.point) {
                painter.circle(at, 4.0, Color32::WHITE, stroke);
            }
        }
        for (k, reading) in set.readings.iter().enumerate() {
            let (from, to, label_at) = match *reading {
                Reading::Diameter { centre, at, .. } | Reading::Radius { centre, at, .. } => (Some(centre), Some(at), at),
                Reading::Distance { from, to, .. } => (Some(from), Some(to), [0, 1, 2].map(|k| (from[k] + to[k]) / 2.0)),
                Reading::Angle { at, .. } | Reading::ArcLength { at, .. } => (None, None, at),
            };
            if let (Some(a), Some(b)) = (from.and_then(to_screen), to.and_then(to_screen)) {
                painter.line_segment([a, b], stroke);
                painter.circle_filled(a, 2.5, INK);
                painter.circle_filled(b, 2.5, INK);
            }
            if let Some(at) = to_screen(label_at) {
                // Beside the point, one under another, until dragged away: then a leader with an
                // arrow points back at what it measures.
                let moved = set.moved.get(k).copied().flatten();
                let offset = moved.unwrap_or(default_offset(k));
                let hover = hovered == Some(g);
                let (card, x) = label(painter, r, at + offset, &text(reading, units), moved.map(|_| at), hover);
                out.cards.push((g, card));
                if let Some(x) = x {
                    out.delete = Some((g, x));
                }
            }
            g += 1;
        }
    }
    out
}

/// A reading's value in a small card at `at`, kept inside the view `area` (moved in from an
/// edge it would run past), with a leader from the card to `points_to` when it has been moved
/// away. Hovered, it is outlined and has a × at its end that deletes it. The card (× included)
/// and the ×.
fn label(painter: &egui::Painter, area: Rect, at: Pos2, text: &str, points_to: Option<Pos2>, hovered: bool) -> (Rect, Option<Rect>) {
    let galley = painter.layout_no_wrap(text.to_owned(), crate::theme::semibold(12.0), Color32::WHITE);
    let x_side = if hovered { 18.0 } else { 0.0 };
    let size = galley.size() + vec2(x_side, 0.0);
    let inner = area.shrink(4.0);
    let x = at.x.min(inner.right() - size.x).max(inner.left());
    let y = at.y.min(inner.bottom() - size.y).max(inner.top());
    let at = pos2(x, y);
    let card = Rect::from_min_size(at, size).expand(4.0);
    if let Some(tip) = points_to {
        // From the card's nearest edge to the point, an arrowhead at the point.
        let from = pos2(tip.x.clamp(card.left(), card.right()), tip.y.clamp(card.top(), card.bottom()));
        let d = tip - from;
        if d.length() > 10.0 {
            let dir = d.normalized();
            painter.line_segment([from, tip - dir * 6.0], Stroke::new(1.5, INK));
            let back = tip - dir * 10.0;
            let side = vec2(-dir.y, dir.x) * 4.0;
            painter.add(egui::Shape::convex_polygon(vec![tip, back + side, back - side], INK, Stroke::NONE));
        }
    }
    painter.rect_filled(card, CornerRadius::same(3), INK);
    painter.galley(at, galley, Color32::WHITE);
    if !hovered {
        return (card, None);
    }
    painter.rect_stroke(card.expand(1.0), CornerRadius::same(4), Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
    painter.rect_stroke(card.expand(3.0), CornerRadius::same(5), Stroke::new(1.0, INK), egui::StrokeKind::Outside);
    let cross = Rect::from_center_size(pos2(card.right() - 11.0, card.center().y), vec2(16.0, 16.0));
    painter.rect_filled(cross, CornerRadius::same(3), Color32::from_black_alpha(70));
    let c = cross.center();
    let line = Stroke::new(1.8, Color32::WHITE);
    painter.line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], line);
    painter.line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], line);
    (card, Some(cross))
}

/// The Measure and Dimension switches, what each shown model's measurement reads (with Keep,
/// onto the dimension layer being worked on), and that layer's dimensions, under the section
/// view.
pub(crate) fn measure_controls(ui: &mut egui::Ui, t: &crate::theme::Tokens, info: &pdfcraft_render::DocInfo, view: &mut super::View3d) {
    if !view.models.values().any(|m| matches!(m.load, super::Load::Ready(_))) {
        return;
    }
    if view.explode.apart() {
        // Measurements are of parts where the model places them.
        view.measuring = false;
        view.dimensioning = false;
        view.noting = false;
        ui.horizontal(|ui| {
            ui.add(crate::icons::image("ruler", 16.0, t.text_faint));
            ui.label(egui::RichText::new(tl!("Turn Explode off to measure, dimension or write notes.")).color(t.text_muted));
        });
        ui.add_space(4.0);
        ui.separator();
        return;
    }
    let (was, was_dimensioning, was_noting) = (view.measuring, view.dimensioning, view.noting);
    let row = ui.horizontal(|ui| {
        ui.add(crate::icons::image("ruler", 16.0, t.icon));
        ui.add(crate::widgets::checkbox(&mut view.measuring, egui::RichText::new(tl!("Measure")).font(crate::theme::medium(13.0))));
        ui.add_space(12.0);
        ui.add(crate::widgets::checkbox(&mut view.dimensioning, egui::RichText::new(tl!("Dimension")).font(crate::theme::medium(13.0))))
            .on_hover_text(tl!("Keep measurements on the selected part as dimensions, saved in the PDF"));
        ui.add_space(12.0);
        ui.add(crate::widgets::checkbox(&mut view.noting, egui::RichText::new(tl!("Note")).font(crate::theme::medium(13.0))))
            .on_hover_text(tl!("Write notes on the selected part, saved in the PDF"));
    });
    super::tour::mark(ui, super::tour::Spot::Measure, row.response.rect);
    // Noting and measuring take turns: a click either adds a note or measures.
    if view.noting && !was_noting {
        view.measuring = false;
        view.dimensioning = false;
        for m in view.models.values_mut() {
            m.dims_node = None;
            m.measure.clear();
        }
    }
    if (view.measuring && !was) || (view.dimensioning && !was_dimensioning) {
        view.noting = false;
    }
    if view.dimensioning && !was_dimensioning {
        view.measuring = true;
        for m in view.models.values_mut() {
            // Follow the part selected now, again.
            m.dims_node = None;
        }
    }
    if !view.measuring {
        view.dimensioning = false;
    }
    if view.measuring {
        let mut any = false;
        let mut edit = None;
        for model in &info.annots_3d {
            let Some(m) = view.models.get_mut(&(model.page, model.index)) else { continue };
            let super::Load::Ready(scene) = &m.load else { continue };
            let scene = std::sync::Arc::clone(scene);
            let units = Units::of(&scene);
            let frame = m.isolated_frame(&scene).map(|(_, f)| f);
            let keeping = view.dimensioning && m.active.is_some();
            if view.dimensioning && m.active.is_none() {
                any = true;
                ui.label(egui::RichText::new(tl!("Click a part, in the picture or the tree, to dimension it.")).color(t.text_muted));
            }
            // Dimensioning, the measurement being made is listed with Keep; else every
            // measurement is, under Measurements on the model.
            if !m.measure.picks.is_empty() && (keeping || m.measure.readings.is_empty()) {
                any = true;
                let mut keep = None;
                for (k, r) in m.measure.readings.iter().enumerate() {
                    ui.label(egui::RichText::new(kind(r)).color(t.text_muted).font(crate::theme::regular(12.0)));
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(text(r, units)).font(crate::theme::semibold(14.0)));
                        if keeping && ui.small_button(tl!("Keep")).on_hover_text(tl!("Keep it as a dimension on this part")).clicked() {
                            keep = Some(k);
                        }
                    });
                }
                if let [only] = m.measure.picks.as_slice()
                    && m.measure.readings.is_empty()
                {
                    // What the face picked is, when it has no size of its own to read.
                    let what = match only.fit.map(|f| f.shape) {
                        Some(pdfcraft_prc_render::shapes::Shape::Plane { .. }) => tl!("A flat face."),
                        _ => tl!("No simple shape here: a second click measures the distance between the points."),
                    };
                    ui.label(egui::RichText::new(what).font(crate::theme::medium(13.0)));
                    ui.label(egui::RichText::new(tl!("Click a second face to measure between them.")).color(t.text_muted));
                }
                if keeping && ui.button(tl!("Drop")).clicked() {
                    m.measure.clear();
                }
                if let (Some(k), Some(frame), Some(camera), Some(active)) = (keep, frame, m.camera, m.active)
                    && let Some(r) = m.measure.readings.get(k)
                {
                    let dim = super::dims::dim_of(r, &frame, &camera, units);
                    edit = Some(m.layers_edit(model.page, model.index, |l| {
                        if let Some(layer) = l.get_mut(active) {
                            layer.dims.push(dim);
                        }
                    }));
                    m.dim_picked = m.layers.get(active).and_then(|l| l.dims.len().checked_sub(1));
                    m.measure.clear();
                }
            }
            if !view.dimensioning && m.measure.count() > 0 {
                any = true;
                kept_controls(ui, t, &mut m.measure, units);
            }
            if keeping {
                any = true;
                if let Some(e) = layer_controls(ui, t, m, &scene, (model.page, model.index), units) {
                    edit = Some(e);
                }
            }
        }
        if edit.is_some() {
            view.edit = edit;
        }
        if !any {
            ui.label(egui::RichText::new(tl!("Click a face of the model to measure it.")).color(t.text_muted));
        }
    }
    if view.noting {
        let mut edit = None;
        for model in &info.annots_3d {
            let Some(m) = view.models.get_mut(&(model.page, model.index)) else { continue };
            let super::Load::Ready(scene) = &m.load else { continue };
            let scene = std::sync::Arc::clone(scene);
            if m.active.is_none() {
                ui.label(egui::RichText::new(tl!("Click a part, in the picture or the tree, to write notes on it.")).color(t.text_muted));
                continue;
            }
            if let Some(e) = notes_controls(ui, t, m, &scene, (model.page, model.index)) {
                edit = Some(e);
            }
        }
        if edit.is_some() {
            view.edit = edit;
        }
    }
    ui.add_space(4.0);
    ui.separator();
}

/// Every measurement on the model, each with a × that deletes it, and Delete all: they stay
/// until deleted here or by hovering a label on the model and pressing Delete.
fn kept_controls(ui: &mut egui::Ui, t: &crate::theme::Tokens, measure: &mut Measure, units: Units) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(tl!("Measurements on the model")).font(crate::theme::semibold(13.0)));
    let texts: Vec<String> = measure.all().flat_map(|m| m.readings.iter().map(|r| text(r, units))).collect();
    let mut delete = None;
    for (g, text) in texts.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(text).font(crate::theme::medium(13.0)));
            if crate::icons::button(ui, "x", 20.0, false, tl!("Delete this measurement")).clicked() {
                delete = Some(g);
            }
        });
    }
    if let Some(g) = delete {
        measure.remove(g);
    }
    ui.label(
        egui::RichText::new(tl!("They stay until you delete them: point at one on the model and press Delete, or click its ×."))
            .color(t.text_muted)
            .font(crate::theme::regular(12.0)),
    );
    if texts.len() > 1 && ui.button(tl!("Delete all")).clicked() {
        measure.clear_all();
    }
}

/// The notes layer being worked on: the note being written, its notes (one picked to change its
/// text or delete it) and its saved view. The edit made.
fn notes_controls(
    ui: &mut egui::Ui,
    t: &crate::theme::Tokens,
    m: &mut super::Model,
    scene: &super::Scene,
    (page, index): (usize, usize),
) -> Option<pdfcraft_engine::Edit> {
    let active = m.active?;
    let layer = m.layers.get(active)?;
    let copies = super::dims::copies(scene, &layer.part);
    ui.add_space(6.0);
    let title = crate::i18n::fmt(tl!("Notes on {part}"), &[("part", &layer.part)]);
    ui.label(egui::RichText::new(title).font(crate::theme::semibold(13.0)));
    if copies > 1 {
        let shared = crate::i18n::fmt(tl!("Shared by all {n} copies"), &[("n", &copies.to_string())]);
        ui.label(egui::RichText::new(shared).color(t.text_muted).font(crate::theme::regular(12.0)));
    }
    let mut edit = None;
    // The note being written.
    if let Some((place, text)) = m.note_draft.as_mut() {
        let leader = matches!(place, pdfcraft_engine::NotePlace3d::Leader { .. });
        ui.label(egui::RichText::new(if leader { tl!("New note on the part") } else { tl!("New note on the sheet") }).color(t.text_muted));
        let field = ui.add(crate::widgets::block(text).desired_rows(3).desired_width(f32::INFINITY).id_salt("view3d-new-note"));
        if !field.has_focus() && text.is_empty() {
            field.request_focus();
        }
        let (mut add, mut cancel) = (false, false);
        ui.horizontal(|ui| {
            add = ui.add_enabled(!text.trim().is_empty(), egui::Button::new(tl!("Add note"))).clicked();
            cancel = ui.button(tl!("Cancel")).clicked();
        });
        if add {
            let note = pdfcraft_engine::Note3d { text: text.trim_end().to_owned(), place: *place };
            m.note_draft = None;
            edit = Some(m.layers_edit(page, index, |l| {
                if let Some(layer) = l.get_mut(active) {
                    layer.notes.push(note);
                }
            }));
            m.note_picked = m.layers.get(active).and_then(|l| l.notes.len().checked_sub(1));
        } else if cancel {
            m.note_draft = None;
        }
    } else {
        ui.label(egui::RichText::new(tl!("Click the part for a note pointing at it, or beside it for a note on the sheet.")).color(t.text_muted));
    }
    let notes: Vec<String> =
        m.layers.get(active).map(|l| l.notes.iter().map(|n| n.text.lines().next().unwrap_or_default().to_owned()).collect()).unwrap_or_default();
    let mut delete = None;
    for (k, first_line) in notes.iter().enumerate() {
        ui.horizontal(|ui| {
            let shown =
                if first_line.chars().count() > 34 { format!("{}…", first_line.chars().take(33).collect::<String>()) } else { first_line.clone() };
            if ui.selectable_label(m.note_picked == Some(k), shown).clicked() {
                m.note_picked = if m.note_picked == Some(k) { None } else { Some(k) };
                m.note_text = m.note_picked.and_then(|p| m.layers.get(active)?.notes.get(p).map(|n| (p, n.text.clone())));
            }
            if crate::icons::button(ui, "x", 20.0, false, tl!("Delete this note")).clicked() {
                delete = Some(k);
            }
        });
    }
    if let Some(k) = delete {
        m.note_picked = None;
        m.note_text = None;
        return Some(m.layers_edit(page, index, |l| {
            if let Some(layer) = l.get_mut(active)
                && k < layer.notes.len()
            {
                layer.notes.remove(k);
            }
        }));
    }
    // The picked note's text, changed in place and kept with Save.
    if let Some(k) = m.note_picked {
        if m.note_text.as_ref().is_none_or(|(n, _)| *n != k) {
            m.note_text = m.layers.get(active).and_then(|l| l.notes.get(k)).map(|n| (k, n.text.clone()));
        }
        if let Some((_, text)) = m.note_text.as_mut() {
            ui.add(crate::widgets::block(text).desired_rows(3).desired_width(f32::INFINITY).id_salt(("view3d-note", k)));
            let changed = m.layers.get(active).and_then(|l| l.notes.get(k)).is_some_and(|n| n.text != *text);
            if ui.add_enabled(changed && !text.trim().is_empty(), egui::Button::new(tl!("Save note"))).clicked() {
                let text = text.trim_end().to_owned();
                edit = Some(m.layers_edit(page, index, |l| {
                    if let Some(note) = l.get_mut(active).and_then(|layer| layer.notes.get_mut(k)) {
                        note.text = text;
                    }
                }));
            }
        }
    }
    // The layer's view, as for dimensions.
    let frame = m.isolated_frame(scene).map(|(_, f)| f);
    let saved = m.layers.get(active).and_then(|l| l.view);
    let (mut go, mut save) = (false, false);
    ui.horizontal(|ui| {
        go = saved.is_some() && ui.button(tl!("Go to saved view")).clicked();
        save = ui.button(tl!("Save this view")).on_hover_text(tl!("The layer opens on the view as it is now")).clicked();
    });
    if let (true, Some(v), Some(f)) = (go, saved, frame) {
        m.camera = Some(f.camera(&v));
    }
    if let (true, Some(c), Some(f)) = (save, m.camera, frame) {
        let v = f.save_view(&c);
        edit = Some(m.layers_edit(page, index, |l| {
            if let Some(layer) = l.get_mut(active) {
                layer.view = Some(v);
            }
        }));
    }
    edit
}

/// The dimension layer being worked on: its dimensions (one picked to set its tolerance or
/// delete it) and its saved view. The edit made.
fn layer_controls(
    ui: &mut egui::Ui,
    t: &crate::theme::Tokens,
    m: &mut super::Model,
    scene: &super::Scene,
    (page, index): (usize, usize),
    units: Units,
) -> Option<pdfcraft_engine::Edit> {
    let active = m.active?;
    let layer = m.layers.get(active)?;
    let mut edit = None;
    let copies = super::dims::copies(scene, &layer.part);
    ui.add_space(6.0);
    let title = crate::i18n::fmt(tl!("Dimensions on {part}"), &[("part", &layer.part)]);
    ui.label(egui::RichText::new(title).font(crate::theme::semibold(13.0)));
    if copies > 1 {
        let shared = crate::i18n::fmt(tl!("Shared by all {n} copies"), &[("n", &copies.to_string())]);
        ui.label(egui::RichText::new(shared).color(t.text_muted).font(crate::theme::regular(12.0)));
    }
    if layer.dims.is_empty() {
        ui.label(egui::RichText::new(tl!("Measure, then Keep, to add dimensions.")).color(t.text_muted));
    }
    let mut delete = None;
    let texts: Vec<String> = layer.dims.iter().map(|d| super::dims::dim_text(d, units)).collect();
    for (k, text) in texts.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.selectable_label(m.dim_picked == Some(k), text).clicked() {
                m.dim_picked = if m.dim_picked == Some(k) { None } else { Some(k) };
            }
            if crate::icons::button(ui, "x", 20.0, false, tl!("Delete this dimension")).clicked() {
                delete = Some(k);
            }
        });
    }
    if let Some(k) = delete {
        m.dim_picked = None;
        return Some(m.layers_edit(page, index, |l| {
            if let Some(layer) = l.get_mut(active)
                && k < layer.dims.len()
            {
                layer.dims.remove(k);
            }
        }));
    }
    // The picked dimension's tolerance and decimal places, kept when a change is finished.
    if let Some(d) = m.dim_picked.and_then(|k| m.layers.get_mut(active)?.dims.get_mut(k)) {
        let mut done = false;
        let step = 10f64.powi(-i32::from(d.places));
        let suffix = if d.kind == pdfcraft_engine::DimKind3d::Angle { "°" } else { "" };
        ui.horizontal(|ui| {
            ui.label(tl!("Tolerance"));
            ui.label("+");
            let plus = ui.add(egui::DragValue::new(&mut d.plus).range(0.0..=1e6).speed(step).max_decimals(6).suffix(suffix));
            ui.label("−");
            let minus = ui.add(egui::DragValue::new(&mut d.minus).range(0.0..=1e6).speed(step).max_decimals(6).suffix(suffix));
            done |= [plus, minus].iter().any(|r| (r.changed() && !r.dragged()) || r.drag_stopped());
        });
        ui.horizontal(|ui| {
            ui.label(tl!("Decimal places"));
            let places = ui.add(egui::DragValue::new(&mut d.places).range(0..=6).speed(0.05));
            done |= (places.changed() && !places.dragged()) || places.drag_stopped();
        });
        if done {
            edit = Some(m.layers_edit(page, index, |_| {}));
        }
    }
    // The layer's view: the camera it opens on.
    let frame = m.isolated_frame(scene).map(|(_, f)| f);
    let saved = m.layers.get(active).and_then(|l| l.view);
    let (mut go, mut save) = (false, false);
    ui.horizontal(|ui| {
        go = saved.is_some() && ui.button(tl!("Go to saved view")).clicked();
        save = ui.button(tl!("Save this view")).on_hover_text(tl!("The layer opens on the view as it is now")).clicked();
    });
    if let (true, Some(v), Some(f)) = (go, saved, frame) {
        m.camera = Some(f.camera(&v));
    }
    if let (true, Some(c), Some(f)) = (save, m.camera, frame) {
        let v = f.save_view(&c);
        edit = Some(m.layers_edit(page, index, |l| {
            if let Some(layer) = l.get_mut(active) {
                layer.view = Some(v);
            }
        }));
    }
    edit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_read_in_the_models_unit_with_the_other_beside() {
        let inch = Units { mm_per_unit: 25.4, stated: true };
        assert_eq!(inch.length(0.75), "0.750 in (19.05 mm)");
        let mm = Units { mm_per_unit: 1.0, stated: true };
        assert_eq!(mm.length(19.05), "19.05 mm (0.750 in)");
        let assumed = Units { mm_per_unit: 1.0, stated: false };
        assert_eq!(assumed.length(10.0), "10.00 mm? (0.394 in)");
        let r = Reading::Distance { value: 2.1, from: [0.0; 3], to: [0.0; 3], exact: false };
        assert_eq!(text(&r, inch), "≈ 2.100 in (53.34 mm)");
        assert_eq!(text(&Reading::Diameter { value: 0.5, centre: [0.0; 3], at: [0.0; 3] }, inch), "Ø 0.500 in (12.70 mm)");
    }

    fn dia(value: f64) -> Reading {
        Reading::Diameter { value, centre: [0.0; 3], at: [0.0; 3] }
    }

    fn values(m: &Measure) -> Vec<f64> {
        m.all()
            .flat_map(|s| s.readings.iter().map(|r| match *r {
                Reading::Diameter { value, .. } => value,
                _ => -1.0,
            }))
            .collect()
    }

    #[test]
    fn measurements_stay_until_each_is_deleted() {
        let mut m = Measure::default();
        // A first measurement of two readings, finished, then a second being made.
        m.readings = vec![dia(1.0), dia(2.0)];
        m.moved = vec![None, None];
        m.finish();
        assert!(m.readings.is_empty() && m.kept.len() == 1, "the first stays on the model");
        m.readings = vec![dia(3.0)];
        m.moved = vec![None];
        assert_eq!(values(&m), [1.0, 2.0, 3.0]);
        assert_eq!(m.count(), 3);
        // Label 1 (the first measurement's second reading) dragged, then deleted.
        let (slot, k) = m.moved_mut(1).unwrap();
        assert_eq!(k, 1);
        *slot = Some(vec2(5.0, 5.0));
        m.remove(1);
        assert_eq!(values(&m), [1.0, 3.0]);
        // Its last reading deleted, the first measurement goes.
        m.remove(0);
        assert!(m.kept.is_empty());
        assert_eq!(values(&m), [3.0]);
        // A finish with nothing read keeps nothing.
        m.clear();
        m.finish();
        assert!(m.kept.is_empty());
        m.readings = vec![dia(4.0)];
        m.finish();
        m.readings = vec![dia(5.0)];
        m.clear_all();
        assert_eq!(m.count(), 0);
    }
}
