//! The assembly solver: how the mates move the parts, as SOLIDWORKS moves them while a part is
//! dragged. Each top-level component is a rigid body (a sub-assembly moves as one); fixed
//! components and the assembly's own planes are the ground. Every mate becomes a few equations
//! on the bodies' places, and a drag asks for the point pressed to follow the pointer: a damped
//! Gauss-Newton search (Levenberg-Marquardt) finds the places that meet the mates exactly and
//! the drag as nearly as they allow, moving the bodies not dragged as little as it can. Limit
//! mates only act once crossed.
//!
//! Places are rigid moves from where the model has each part ([`Place`]), so the mates' sides,
//! read in the assembly's coordinates as modelled, are moved by their body's place.

use std::collections::{HashMap, HashSet};

use pdfcraft_prc_render::Place;

use super::mates::{Mate, Mates, body_component};
use super::measure::Units;
use super::scene::{Scene, add, cross, dot, normalize, scale, sub};

/// The most search steps one solve takes; a drag solves again every frame from where it is.
const MAX_STEPS: usize = 30;
/// How much more a mate counts than the drag, and the drag than keeping still.
const MATE_WEIGHT: f64 = 1.0e3;
const STILL_WEIGHT: f64 = 1.0e-3;
/// A mate counts as met within this share of the model's size (and radians).
const MET: f64 = 1.0e-5;

/// What a mate's side is, for its equations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Point,
    Axis,
    Plane,
    Sphere,
}

/// One side of a mate: its body (`None`: the ground), and where it is as modelled.
#[derive(Clone, Copy, Debug)]
struct Side {
    body: Option<usize>,
    kind: Kind,
    p: [f64; 3],
    d: [f64; 3],
    r: f64,
}

/// What a mate asks, compiled from its type.
#[derive(Clone, Debug)]
enum Rule {
    Coincident,
    Concentric,
    Parallel,
    Perpendicular,
    /// The side's radius added or taken, as modelled.
    Tangent,
    /// A distance (world units), measured as [`measure`] does.
    Distance(f64),
    /// An angle (degrees); the second side's direction flipped when the mate measures it so.
    Angle(f64, bool),
    Lock,
    LimitDistance(f64, f64),
    LimitAngle(f64, f64, bool),
    /// The middle between sides 2 and 3 kept on the middle between sides 0 and 1.
    Width,
    /// Sides 0 and 1 mirrored by plane side 2.
    Symmetric,
    /// Concentric sides 0, 1 and coincident sides 2, 3.
    Hinge,
    /// The second gear turns `ratio` times the first, the other way (the same way when reversed).
    Gear(f64),
    /// The rack (side 0) moves `per_turn` (world units) for each turn of the pinion (side 1).
    RackPinion(f64),
    /// Side 1 moves `per_turn` along side 0's axis for each turn relative to it.
    Screw(f64),
    /// Side 1 moves `ratio` times as far along itself as side 0 does along its own.
    Coupler(f64),
}

#[derive(Clone, Debug)]
struct Equation {
    mate: usize,
    rule: Rule,
    sides: Vec<Side>,
    /// The sign a signed distance had as modelled, so the faces keep their side.
    sign: f64,
    /// For tangency: the radii added (outside) or taken (inside), as modelled.
    outside: bool,
}

/// The bodies and the mates between them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Assembly {
    /// Per body, its node (a top-level component).
    pub(crate) bodies: Vec<usize>,
    fixed: Vec<bool>,
    /// Per body, the middle of what it draws, as modelled (world).
    centres: Vec<[f64; 3]>,
    equations: Vec<Equation>,
    /// The model's size (world units): what the mates' turns are weighed against.
    size: f64,
    /// Mates the solver does not model yet, by index: they are listed, the parts they join kept
    /// by their other mates.
    pub(crate) unsupported: Vec<usize>,
    /// Mates not met with the parts where the model has them (one pointing at a part suppressed
    /// or changed since, say), by index: as in SOLIDWORKS, a mate in error moves nothing.
    pub(crate) broken: Vec<usize>,
    /// Per body, the equations that touch it.
    touches: Vec<Vec<usize>>,
    /// The flexible sub-assemblies and fixed components (nodes): what a part's body is.
    flexible: HashSet<usize>,
    fixed_nodes: HashSet<usize>,
}

/// A part being dragged: its body, the point pressed (as modelled), and where it should be.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Drag {
    pub(crate) body: usize,
    pub(crate) local: [f64; 3],
    pub(crate) target: [f64; 3],
    /// The view's direction: the drag leaves the depth free.
    pub(crate) view: [f64; 3],
}

/// Angles measured last, so a part turning past half a turn keeps counting (gears, screws).
#[derive(Clone, Debug, Default)]
pub(crate) struct Track {
    last: HashMap<(usize, usize), f64>,
}

impl Assembly {
    /// The bodies of `scene` and its mates' equations. `fixed` names the components the CAD
    /// program fixed in place.
    pub(crate) fn build(scene: &Scene, mates: &Mates, fixed: &HashSet<usize>, units: Units) -> Assembly {
        let per = units.mm_per_unit.max(1e-12);
        let fixed_nodes = fixed.iter().chain(&mates.fixed).copied().collect();
        let mut a = Assembly { flexible: mates.flexible.iter().copied().collect(), fixed_nodes, ..Assembly::default() };
        let mut body_of: HashMap<usize, usize> = HashMap::new();
        let mut body = |a: &mut Assembly, node: usize| -> usize {
            let top = body_component(scene, node, &a.flexible, &a.fixed_nodes);
            *body_of.entry(top).or_insert_with(|| {
                a.bodies.push(top);
                a.fixed.push(fixed.contains(&top));
                a.centres.push(scene.centres.get(top).copied().flatten().unwrap_or([0.0; 3]));
                a.bodies.len() - 1
            })
        };
        a.size = scene.bounds.map_or(1.0, |b| (0..3).map(|k| b.max[k] - b.min[k]).fold(0.0, f64::max)).max(1e-9);
        for (k, m) in mates.mates.iter().enumerate() {
            if m.suppressed {
                continue;
            }
            let Some(nodes) = mates.nodes.get(k) else { continue };
            let mut sides = Vec::new();
            let mut lost = false;
            for (e, ent) in m.entities.iter().enumerate() {
                let node = nodes.get(e).copied().flatten();
                // A side naming a component the model lacks can't be placed; one naming none (or
                // the assembly itself) is the ground.
                let named = ent.component.as_deref().is_some_and(|c| c.rsplit('/').next().is_some_and(super::mates::is_component));
                if named && node.is_none() {
                    lost = true;
                    break;
                }
                let Some(p) = ent.point else {
                    lost = true;
                    break;
                };
                let d = ent.direction.and_then(normalize).unwrap_or([0.0; 3]);
                let r = ent.radius.unwrap_or(0.0) / per;
                let has_dir = d != [0.0; 3];
                let kind = match ent.kind.as_str() {
                    "plane" => Kind::Plane,
                    "point" => Kind::Point,
                    "sphere" => Kind::Sphere,
                    "line" | "cylinder" | "cone" | "circle" | "ellipse" => Kind::Axis,
                    // SOLIDWORKS' other kinds: a round edge (an axis with its radius), else a
                    // point such as a vertex, whose direction says nothing.
                    _ if has_dir && r > 0.0 => Kind::Axis,
                    _ => Kind::Point,
                };
                let b = node.map(|n| body(&mut a, n));
                sides.push(Side { body: b, kind, p: p.map(|c| c / per), d, r });
            }
            if lost || sides.len() < 2 {
                a.unsupported.push(k);
                continue;
            }
            // A round edge coincident with a face (or another round edge) lies in it: its own
            // plane (its centre, its axis as the normal) coincides, not its axis.
            if m.kind.contains("Coincident") && sides.len() == 2 {
                let round = |e: usize| m.entities[e].kind == "circle";
                for (e, other) in [(0, 1), (1, 0)] {
                    if round(e) && (sides[other].kind == Kind::Plane || round(other)) {
                        sides[e].kind = Kind::Plane;
                    }
                }
            }
            match rule_of(m, &sides, per) {
                Some(rule) => {
                    let mut eq = Equation { mate: k, rule, sides, sign: 1.0, outside: true };
                    settle(&mut eq);
                    a.equations.push(eq);
                }
                None => a.unsupported.push(k),
            }
        }
        // A mate the model as saved doesn't meet would pull its parts out of place: set aside.
        let here = vec![Place::IDENTITY; a.bodies.len()];
        let broken = a.unmet(&here, &Track::default());
        if !broken.is_empty() {
            a.equations.retain(|eq| !broken.contains(&eq.mate));
            a.broken = broken;
        }
        a.touches = vec![Vec::new(); a.bodies.len()];
        for (i, eq) in a.equations.iter().enumerate() {
            for b in eq.sides.iter().filter_map(|s| s.body) {
                if let Some(t) = a.touches.get_mut(b)
                    && !t.contains(&i)
                {
                    t.push(i);
                }
            }
        }
        a
    }

    /// The body `node` moves with, if any mate names it.
    pub(crate) fn body_of(&self, scene: &Scene, node: usize) -> Option<usize> {
        let top = body_component(scene, node, &self.flexible, &self.fixed_nodes);
        self.bodies.iter().position(|&b| b == top)
    }

    pub(crate) fn is_fixed(&self, body: usize) -> bool {
        self.fixed.get(body).copied().unwrap_or(true)
    }

    /// Whether a drag may move `body`: not fixed, and held by a mate the solver models. A part
    /// with no mates (or only ones not modelled or set aside) stays put, so a client can't pull
    /// the model apart (David, 9 Dec 2026).
    pub(crate) fn movable(&self, body: usize) -> bool {
        !self.is_fixed(body) && self.touches.get(body).is_some_and(|t| !t.is_empty())
    }

    /// The current value of mate `mate`'s distance or angle, as the Mates list shows it
    /// (world units or degrees), when it has one.
    pub(crate) fn value(&self, mate: usize, poses: &[Place]) -> Option<f64> {
        let eq = self.equations.iter().find(|e| e.mate == mate)?;
        match eq.rule {
            Rule::Distance(_) | Rule::LimitDistance(..) => Some(distance(eq, poses)),
            Rule::Angle(_, flip) | Rule::LimitAngle(_, _, flip) => Some(angle(eq, poses, flip)),
            _ => None,
        }
    }

    /// The limits of a limit mate (world units or degrees).
    pub(crate) fn limits(&self, mate: usize) -> Option<(f64, f64)> {
        let eq = self.equations.iter().find(|e| e.mate == mate)?;
        match eq.rule {
            Rule::LimitDistance(lo, hi) | Rule::LimitAngle(lo, hi, _) => Some((lo, hi)),
            _ => None,
        }
    }

    /// Mates not met by `poses` (beyond rounding), by index: what SOLIDWORKS would flag.
    pub(crate) fn unmet(&self, poses: &[Place], track: &Track) -> Vec<usize> {
        let mut out = Vec::new();
        let mut rows = Vec::new();
        let mut track = track.clone();
        for eq in &self.equations {
            rows.clear();
            self.rows(eq, poses, &mut track, None, &mut rows);
            if rows.iter().any(|r| r.abs() > MET * self.size.max(1.0) * MATE_WEIGHT) {
                out.push(eq.mate);
            }
        }
        out
    }

    /// Moves the bodies so the mates are met and, with a drag, its point follows the pointer as
    /// nearly as they allow; `drive` holds a distance or angle mate at a value (the Mates list's
    /// slider). Only bodies joined to the one moved can move. `poses` (per body) are updated.
    pub(crate) fn solve(&self, poses: &mut Vec<Place>, drag: Option<&Drag>, drive: Option<(usize, f64)>, track: &mut Track) {
        poses.resize(self.bodies.len(), Place::IDENTITY);
        // The bodies that can move: those reached from the one moved through mates, short of
        // the ground and fixed bodies.
        let start: Vec<usize> = match (drag, drive) {
            (Some(d), _) => vec![d.body],
            (None, Some((mate, _))) => self.equations.iter().filter(|e| e.mate == mate).flat_map(|e| e.sides.iter().filter_map(|s| s.body)).collect(),
            (None, None) => (0..self.bodies.len()).collect(),
        };
        let mut free: Vec<usize> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        let mut stack: Vec<usize> = start.into_iter().filter(|&b| !self.is_fixed(b)).collect();
        while let Some(b) = stack.pop() {
            if !seen.insert(b) {
                continue;
            }
            free.push(b);
            for &e in self.touches.get(b).map_or(&[][..], Vec::as_slice) {
                for o in self.equations[e].sides.iter().filter_map(|s| s.body) {
                    if !seen.contains(&o) && !self.is_fixed(o) {
                        stack.push(o);
                    }
                }
            }
        }
        if free.is_empty() {
            return;
        }
        free.sort_unstable();
        let eqs: Vec<usize> = {
            let mut v: Vec<usize> = free.iter().flat_map(|&b| self.touches[b].iter().copied()).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let base = poses.clone();
        let n = free.len() * 6;
        let mut x = vec![0.0; n];
        let size = self.size.max(1e-9);
        // The residuals at `x`: the mates, the drag, the drive, and keeping still.
        let f = |x: &[f64], out: &mut Vec<f64>| {
            out.clear();
            let placed = self.apply(&base, &free, x);
            let mut t = track.clone();
            for &e in &eqs {
                self.rows(&self.equations[e], &placed, &mut t, None, out);
            }
            if let Some((mate, value)) = drive {
                for eq in self.equations.iter().filter(|e| e.mate == mate) {
                    let now = match eq.rule {
                        Rule::Distance(_) | Rule::LimitDistance(..) => distance(eq, &placed),
                        Rule::Angle(_, flip) | Rule::LimitAngle(_, _, flip) => angle(eq, &placed, flip) * size / 57.3,
                        _ => continue,
                    };
                    let want = match eq.rule {
                        Rule::Angle(..) | Rule::LimitAngle(..) => value * size / 57.3,
                        _ => value,
                    };
                    out.push((now - want) * MATE_WEIGHT);
                }
            }
            if let Some(d) = drag {
                let at = placed.get(d.body).map_or(d.local, |p| p.apply(d.local));
                let off = sub(at, d.target);
                let across = sub(off, scale(d.view, dot(off, d.view)));
                out.extend(across);
            }
            for (i, v) in x.iter().enumerate() {
                let w = if i % 6 < 3 { size } else { 1.0 };
                out.push(v * w * STILL_WEIGHT);
            }
        };
        let mut r = Vec::new();
        f(&x, &mut r);
        let mut cost = r.iter().map(|v| v * v).sum::<f64>();
        let mut mu = 1e-3;
        let mut jac = vec![0.0; r.len() * n];
        let mut r2 = Vec::new();
        for _ in 0..MAX_STEPS {
            // The Jacobian, by forward differences.
            let rows = r.len();
            jac.resize(rows * n, 0.0);
            for j in 0..n {
                let h = if j % 6 < 3 { 1e-7 } else { 1e-7 * size };
                let keep = x[j];
                x[j] = keep + h;
                f(&x, &mut r2);
                x[j] = keep;
                for i in 0..rows {
                    jac[i * n + j] = (r2.get(i).copied().unwrap_or(0.0) - r[i]) / h;
                }
            }
            // (JᵀJ + μ·diag) δ = −Jᵀr
            let mut a = vec![0.0; n * n];
            let mut g = vec![0.0; n];
            for i in 0..rows {
                let row = &jac[i * n..(i + 1) * n];
                for p in 0..n {
                    if row[p] == 0.0 {
                        continue;
                    }
                    g[p] += row[p] * r[i];
                    for q in p..n {
                        a[p * n + q] += row[p] * row[q];
                    }
                }
            }
            for p in 0..n {
                for q in 0..p {
                    a[p * n + q] = a[q * n + p];
                }
            }
            let mut improved = false;
            for _ in 0..8 {
                let mut m = a.clone();
                for p in 0..n {
                    m[p * n + p] += mu * (1.0 + a[p * n + p]);
                }
                let Some(step) = cholesky_solve(&mut m, &g.iter().map(|v| -v).collect::<Vec<_>>(), n) else {
                    mu *= 10.0;
                    continue;
                };
                let trial: Vec<f64> = x.iter().zip(&step).map(|(a, b)| a + b).collect();
                f(&trial, &mut r2);
                let c2 = r2.iter().map(|v| v * v).sum::<f64>();
                if c2 < cost {
                    let moved = step.iter().map(|v| v.abs()).fold(0.0, f64::max);
                    x = trial;
                    std::mem::swap(&mut r, &mut r2);
                    cost = c2;
                    mu = (mu / 3.0).max(1e-12);
                    improved = moved > 1e-12 * size;
                    break;
                }
                mu *= 4.0;
            }
            if !improved {
                break;
            }
        }
        *poses = self.apply(&base, &free, &x);
        // Angles counted on from where the parts now are.
        let mut rows = Vec::new();
        for &e in &eqs {
            self.rows(&self.equations[e], poses, track, Some(()), &mut rows);
        }
    }

    /// `base` with the free bodies moved by `x`: per body a small turn (about its middle) and a
    /// shift.
    fn apply(&self, base: &[Place], free: &[usize], x: &[f64]) -> Vec<Place> {
        let mut out = base.to_vec();
        for (i, &b) in free.iter().enumerate() {
            let Some(old) = out.get(b).copied() else { continue };
            let w = [x[6 * i], x[6 * i + 1], x[6 * i + 2]];
            let t = [x[6 * i + 3], x[6 * i + 4], x[6 * i + 5]];
            let c = old.apply(self.centres[b]);
            let r = rotation(w);
            let turn = mat_mul(r, old.turn);
            let shift = add(add(mat_vec(r, sub(old.shift, c)), c), t);
            out[b] = Place { turn, shift };
        }
        out
    }

    /// Mate `eq`'s equations at `poses`, weighted; `keep` stores the angles measured in `track`.
    fn rows(&self, eq: &Equation, poses: &[Place], track: &mut Track, keep: Option<()>, out: &mut Vec<f64>) {
        let size = self.size.max(1e-9);
        let w = MATE_WEIGHT;
        let s: Vec<(Kind, [f64; 3], [f64; 3], f64)> = eq.sides.iter().map(|x| at(x, poses)).collect();
        let dir = |v: [f64; 3]| v.map(|c| c * size * w);
        let len = |v: f64| v * w;
        match &eq.rule {
            Rule::Coincident => coincident(s[0], s[1], &mut |r: Row| push(r, out, &dir, &len)),
            Rule::Concentric => concentric(s[0], s[1], &mut |r: Row| push(r, out, &dir, &len)),
            Rule::Parallel => {
                // A face and an edge: the edge runs along the face.
                if (s[0].0 == Kind::Plane) != (s[1].0 == Kind::Plane) {
                    out.push(dot(s[0].2, s[1].2) * size * w);
                } else {
                    out.extend(dir(cross(s[0].2, s[1].2)));
                }
            }
            Rule::Perpendicular => {
                // A face and an edge: the edge stands square to the face.
                if (s[0].0 == Kind::Plane) != (s[1].0 == Kind::Plane) {
                    out.extend(dir(cross(s[0].2, s[1].2)));
                } else {
                    out.push(dot(s[0].2, s[1].2) * size * w);
                }
            }
            Rule::Tangent => tangent(eq, s[0], s[1], &mut |r: Row| push(r, out, &dir, &len)),
            Rule::Distance(v) => {
                shape(s[0], s[1], &mut |r: Row| push(r, out, &dir, &len));
                out.push(len(distance(eq, poses) - v));
            }
            Rule::LimitDistance(lo, hi) => {
                shape(s[0], s[1], &mut |r: Row| push(r, out, &dir, &len));
                let d = distance(eq, poses);
                out.push(len(d - d.clamp(*lo, *hi)));
            }
            Rule::Angle(v, flip) => out.push((angle(eq, poses, *flip) - v).to_radians() * size * w),
            Rule::LimitAngle(lo, hi, flip) => {
                let a = angle(eq, poses, *flip);
                out.push((a - a.clamp(*lo, *hi)).to_radians() * size * w);
            }
            Rule::Lock => {
                let (a, b) = (eq.sides[0].body, eq.sides[1].body);
                let c = eq.sides[0].p;
                for p in [c, add(c, [size, 0.0, 0.0]), add(c, [0.0, size, 0.0])] {
                    let pa = a.and_then(|k| poses.get(k)).map_or(p, |q| q.apply(p));
                    let pb = b.and_then(|k| poses.get(k)).map_or(p, |q| q.apply(p));
                    out.extend(sub(pa, pb).map(len));
                }
            }
            Rule::Width => {
                if s.len() >= 4 {
                    let n = s[0].2;
                    // The middles measured along the width's normal, each plane's own point being
                    // anywhere on it.
                    let w_mid = (dot(s[0].1, n) + dot(s[1].1, n)) / 2.0;
                    let t_mid = (dot(s[2].1, n) + dot(s[3].1, n)) / 2.0;
                    out.push(len(t_mid - w_mid));
                }
            }
            Rule::Symmetric => {
                if s.len() >= 3 {
                    let (n, q) = (s[2].2, s[2].1);
                    let mirror = |p: [f64; 3]| sub(p, scale(n, 2.0 * dot(sub(p, q), n)));
                    let flip = |v: [f64; 3]| sub(v, scale(n, 2.0 * dot(v, n)));
                    match (s[0].0, s[1].0) {
                        (Kind::Plane, Kind::Plane) => {
                            out.extend(dir(cross(flip(s[0].2), s[1].2)));
                            out.push(len(dot(sub(mirror(s[0].1), s[1].1), s[1].2)));
                        }
                        (Kind::Axis, Kind::Axis) => {
                            out.extend(dir(cross(flip(s[0].2), s[1].2)));
                            out.extend(cross(sub(mirror(s[0].1), s[1].1), s[1].2).map(len));
                        }
                        _ => out.extend(sub(mirror(s[0].1), s[1].1).map(len)),
                    }
                }
            }
            Rule::Hinge => {
                if s.len() >= 4 {
                    concentric(s[0], s[1], &mut |r: Row| push(r, out, &dir, &len));
                    coincident(s[2], s[3], &mut |r: Row| push(r, out, &dir, &len));
                } else {
                    concentric(s[0], s[1], &mut |r: Row| push(r, out, &dir, &len));
                }
            }
            Rule::Gear(ratio) => {
                let ta = self.turned(eq, 0, poses, track, keep);
                let tb = self.turned(eq, 1, poses, track, keep);
                out.push((tb + ratio * ta) * size * w);
            }
            Rule::RackPinion(per_turn) => {
                let x = travel(&eq.sides[0], poses);
                let t = self.turned(eq, 1, poses, track, keep);
                out.push(len(x - per_turn * t / std::f64::consts::TAU));
            }
            Rule::Screw(per_turn) => {
                concentric(s[0], s[1], &mut |r: Row| push(r, out, &dir, &len));
                let along = travel(&eq.sides[1], poses) - travel(&eq.sides[0], poses);
                let t = self.turned(eq, 1, poses, track, keep) - self.turned(eq, 0, poses, track, keep);
                out.push(len(along - per_turn * t / std::f64::consts::TAU));
            }
            Rule::Coupler(ratio) => {
                let xa = travel(&eq.sides[0], poses);
                let xb = travel(&eq.sides[1], poses);
                out.push(len(xb - ratio * xa));
            }
        }
    }

    /// How far side `k`'s body has turned about the side's own axis (radians), counted on from
    /// the last angle kept so it passes half a turn smoothly.
    fn turned(&self, eq: &Equation, k: usize, poses: &[Place], track: &mut Track, keep: Option<()>) -> f64 {
        let Some(side) = eq.sides.get(k) else { return 0.0 };
        let Some(place) = side.body.and_then(|b| poses.get(b)) else { return 0.0 };
        let a = side.d;
        let any = if a[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let Some(u) = normalize(cross(a, any)) else { return 0.0 };
        let ru = place.rotate(u);
        let ra = place.rotate(a);
        let w = sub(ru, scale(ra, dot(ru, ra)));
        let raw = dot(cross(u, w), ra).atan2(dot(u, w));
        let key = (eq.mate, k);
        let last = track.last.get(&key).copied().unwrap_or(0.0);
        let tau = std::f64::consts::TAU;
        let v = raw + tau * ((last - raw) / tau).round();
        if keep.is_some() {
            track.last.insert(key, v);
        }
        v
    }
}

/// One equation's row, before weighting: on directions (unitless) or lengths.
enum Row {
    Dir([f64; 3]),
    Dir1(f64),
    Len(f64),
    Len3([f64; 3]),
}

fn push(r: Row, out: &mut Vec<f64>, dir: &dyn Fn([f64; 3]) -> [f64; 3], len: &dyn Fn(f64) -> f64) {
    match r {
        Row::Dir(v) => out.extend(dir(v)),
        Row::Dir1(v) => out.push(dir([v, 0.0, 0.0])[0]),
        Row::Len(v) => out.push(len(v)),
        Row::Len3(v) => out.extend(v.map(len)),
    }
}

/// A side placed: its kind, point, direction and radius.
fn at(s: &Side, poses: &[Place]) -> (Kind, [f64; 3], [f64; 3], f64) {
    match s.body.and_then(|b| poses.get(b)) {
        Some(p) => (s.kind, p.apply(s.p), p.rotate(s.d), s.r),
        None => (s.kind, s.p, s.d, s.r),
    }
}

/// How far side `s`'s body has moved along the side's own direction.
fn travel(s: &Side, poses: &[Place]) -> f64 {
    let Some(p) = s.body.and_then(|b| poses.get(b)) else { return 0.0 };
    dot(sub(p.apply(s.p), s.p), s.d)
}

type Placed = (Kind, [f64; 3], [f64; 3], f64);

/// Point `q` off line (`p`, `d`): the miss, as a vector.
fn off_line(q: [f64; 3], p: [f64; 3], d: [f64; 3]) -> [f64; 3] {
    cross(sub(q, p), d)
}

fn coincident(a: Placed, b: Placed, row: &mut dyn FnMut(Row)) {
    use Kind::{Axis, Plane, Point, Sphere};
    let (a, b) = order(a, b);
    match (a.0, b.0) {
        (Plane, Plane) => {
            row(Row::Dir(cross(a.2, b.2)));
            row(Row::Len(dot(sub(b.1, a.1), a.2)));
        }
        (Plane, Axis) => {
            row(Row::Dir1(dot(a.2, b.2)));
            row(Row::Len(dot(sub(b.1, a.1), a.2)));
        }
        (Plane, Point | Sphere) => row(Row::Len(dot(sub(b.1, a.1), a.2))),
        (Axis, Axis) => {
            row(Row::Dir(cross(a.2, b.2)));
            row(Row::Len3(off_line(b.1, a.1, a.2)));
        }
        (Axis, Point | Sphere) => row(Row::Len3(off_line(b.1, a.1, a.2))),
        _ => row(Row::Len3(sub(b.1, a.1))),
    }
}

fn concentric(a: Placed, b: Placed, row: &mut dyn FnMut(Row)) {
    use Kind::{Axis, Plane};
    let (a, b) = order(a, b);
    match (a.0, b.0) {
        (Plane, _) => coincident(a, b, row),
        (Axis, Axis) => {
            row(Row::Dir(cross(a.2, b.2)));
            row(Row::Len3(off_line(b.1, a.1, a.2)));
        }
        (Axis, _) => row(Row::Len3(off_line(b.1, a.1, a.2))),
        _ => row(Row::Len3(sub(b.1, a.1))),
    }
}

/// What a distance mate keeps besides its distance: faces parallel, an axis along a face.
fn shape(a: Placed, b: Placed, row: &mut dyn FnMut(Row)) {
    use Kind::{Axis, Plane};
    let (a, b) = order(a, b);
    match (a.0, b.0) {
        (Plane, Plane) | (Axis, Axis) => row(Row::Dir(cross(a.2, b.2))),
        (Plane, Axis) => row(Row::Dir1(dot(a.2, b.2))),
        _ => {}
    }
}

fn tangent(eq: &Equation, a: Placed, b: Placed, row: &mut dyn FnMut(Row)) {
    use Kind::{Axis, Plane, Point, Sphere};
    let (a, b) = order(a, b);
    match (a.0, b.0) {
        (Plane, Plane) => coincident(a, b, row),
        (Plane, Axis) => {
            row(Row::Dir1(dot(a.2, b.2)));
            row(Row::Len(eq.sign * dot(sub(b.1, a.1), a.2) - b.3));
        }
        (Plane, Sphere | Point) => row(Row::Len(eq.sign * dot(sub(b.1, a.1), a.2) - b.3)),
        (Axis, Axis) => {
            row(Row::Dir(cross(a.2, b.2)));
            let d = norm(off_line(b.1, a.1, a.2));
            row(Row::Len(d - if eq.outside { a.3 + b.3 } else { (a.3 - b.3).abs() }));
        }
        (Axis, Sphere | Point) => {
            let d = norm(off_line(b.1, a.1, a.2));
            row(Row::Len(d - if eq.outside { a.3 + b.3 } else { (a.3 - b.3).abs() }));
        }
        _ => {
            let d = norm(sub(b.1, a.1));
            row(Row::Len(d - if eq.outside { a.3 + b.3 } else { (a.3 - b.3).abs() }));
        }
    }
}

/// The pair in a fixed order: planes, then axes, then points and spheres.
fn order(a: Placed, b: Placed) -> (Placed, Placed) {
    let rank = |k: Kind| match k {
        Kind::Plane => 0,
        Kind::Axis => 1,
        Kind::Sphere => 2,
        Kind::Point => 3,
    };
    if rank(b.0) < rank(a.0) { (b, a) } else { (a, b) }
}

fn norm(v: [f64; 3]) -> f64 {
    dot(v, v).sqrt()
}

/// A distance mate's distance now, as SOLIDWORKS measures it: between parallel faces along the
/// first face's normal (keeping the side it had), between axes and points straight across.
fn distance(eq: &Equation, poses: &[Place]) -> f64 {
    use Kind::{Axis, Plane};
    let (a, b) = order(at(&eq.sides[0], poses), at(&eq.sides[1], poses));
    match (a.0, b.0) {
        (Plane, _) => eq.sign * dot(sub(b.1, a.1), a.2),
        (Axis, _) => norm(off_line(b.1, a.1, a.2)),
        _ => norm(sub(b.1, a.1)),
    }
}

/// An angle mate's angle now (degrees), between the sides' directions.
fn angle(eq: &Equation, poses: &[Place], flip: bool) -> f64 {
    let a = at(&eq.sides[0], poses).2;
    let b = at(&eq.sides[1], poses).2;
    let b = if flip { scale(b, -1.0) } else { b };
    norm(cross(a, b)).atan2(dot(a, b)).to_degrees()
}

/// The sign a signed distance has as modelled, and whether a tangency adds the radii.
fn settle(eq: &mut Equation) {
    let none: [Place; 0] = [];
    let (a, b) = order(at(&eq.sides[0], &none), at(&eq.sides[1], &none));
    if a.0 == Kind::Plane {
        let s = dot(sub(b.1, a.1), a.2);
        eq.sign = if s < 0.0 { -1.0 } else { 1.0 };
    }
    let d = match (a.0, b.0) {
        (Kind::Axis, _) => norm(off_line(b.1, a.1, a.2)),
        _ => norm(sub(b.1, a.1)),
    };
    eq.outside = (d - (a.3 + b.3)).abs() <= (d - (a.3 - b.3).abs()).abs();
    if let Rule::Angle(v, _) = eq.rule {
        let now = angle(eq, &none, false);
        let flipped = angle(eq, &none, true);
        eq.rule = Rule::Angle(v, (flipped - v).abs() < (now - v).abs());
    }
    if let Rule::LimitAngle(lo, hi, _) = eq.rule {
        let now = angle(eq, &none, false);
        let flipped = angle(eq, &none, true);
        let inside = |a: f64| a >= lo - 1e-6 && a <= hi + 1e-6;
        eq.rule = Rule::LimitAngle(lo, hi, !inside(now) && inside(flipped));
    }
}

/// The rule a mate's type asks for; `None` for types not modelled yet (Cam, Path, Slot,
/// Universal joint, Profile center, …).
fn rule_of(m: &Mate, sides: &[Side], per: f64) -> Option<Rule> {
    let t = m.kind.trim_start_matches("Mate");
    let num = |k: &str| m.params.get(k).and_then(serde_json::Value::as_f64);
    let flag = |k: &str| m.params.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
    // A limit, from SOLIDWORKS' variations about the value as modelled.
    let limits = |scale: f64| {
        let v = m.value? / scale;
        let (lo, hi) = (m.min? / scale, m.max? / scale);
        Some((v + lo.min(hi), v + hi.max(lo)))
    };
    Some(match t {
        "Coincident" => Rule::Coincident,
        "Concentric" => Rule::Concentric,
        "Parallel" => Rule::Parallel,
        "Perpendicular" => Rule::Perpendicular,
        "Tangent" => Rule::Tangent,
        "Lock" => Rule::Lock,
        "DistanceDim" | "Distance" => Rule::Distance(m.value? / per),
        "AngleDim" | "Angle" => Rule::Angle(m.value?, false),
        "LimitDistanceDim" | "LimitDistance" => {
            let (lo, hi) = limits(per)?;
            Rule::LimitDistance(lo, hi)
        }
        "LimitAngleDim" | "LimitAngle" => {
            let (lo, hi) = limits(1.0)?;
            Rule::LimitAngle(lo, hi, false)
        }
        "Width" if sides.len() >= 4 => Rule::Width,
        "Symmetric" if sides.len() >= 3 => Rule::Symmetric,
        "Hinge" => Rule::Hinge,
        "Gear" => {
            // Teeth (or diameters) of the first over the second: the second turns that many
            // times the first, the other way unless reversed.
            let ratio = match (num("ratio_numerator"), num("ratio_denominator")) {
                (Some(a), Some(b)) if b != 0.0 => a / b,
                _ => {
                    let (ra, rb) = (sides[0].r, sides[1].r);
                    if ra > 0.0 && rb > 0.0 { ra / rb } else { 1.0 }
                }
            };
            Rule::Gear(if flag("reverse") { -ratio } else { ratio })
        }
        "RackPinion" => {
            let per_turn = num("distance_per_revolution").map(|d| d / per).or_else(|| num("pitch_diameter").map(|d| d / per * std::f64::consts::PI)).unwrap_or_else(|| std::f64::consts::TAU * sides[1].r);
            Rule::RackPinion(if flag("reverse") { -per_turn } else { per_turn })
        }
        "Screw" => {
            let per_turn = num("distance_per_revolution").map(|d| d / per).or_else(|| num("revolutions_per_distance").filter(|r| *r != 0.0).map(|r| 1.0 / r / per))?;
            Rule::Screw(if flag("reverse") { -per_turn } else { per_turn })
        }
        "LinearCoupler" => {
            let ratio = match (num("ratio_numerator"), num("ratio_denominator")) {
                (Some(a), Some(b)) if b != 0.0 => a / b,
                _ => 1.0,
            };
            Rule::Coupler(if flag("reverse") { -ratio } else { ratio })
        }
        _ => return None,
    })
}

/// Rodrigues' rotation by vector `w` (axis × angle in radians).
fn rotation(w: [f64; 3]) -> [[f64; 3]; 3] {
    let t = norm(w);
    if t < 1e-15 {
        return [[1.0, -w[2], w[1]], [w[2], 1.0, -w[0]], [-w[1], w[0], 1.0]];
    }
    let k = scale(w, 1.0 / t);
    let (s, c) = t.sin_cos();
    let v = 1.0 - c;
    [
        [c + k[0] * k[0] * v, k[0] * k[1] * v - k[2] * s, k[0] * k[2] * v + k[1] * s],
        [k[1] * k[0] * v + k[2] * s, c + k[1] * k[1] * v, k[1] * k[2] * v - k[0] * s],
        [k[2] * k[0] * v - k[1] * s, k[2] * k[1] * v + k[0] * s, c + k[2] * k[2] * v],
    ]
}

fn mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut o = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            o[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    o
}

fn mat_vec(a: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    a.map(|row| dot(row, v))
}

/// Solves the symmetric positive definite `a` (n × n, overwritten) x = `b`; `None` when it is
/// not positive definite.
fn cholesky_solve(a: &mut [f64], b: &[f64], n: usize) -> Option<Vec<f64>> {
    for j in 0..n {
        let mut d = a[j * n + j];
        for k in 0..j {
            d -= a[j * n + k] * a[j * n + k];
        }
        if d <= 0.0 || !d.is_finite() {
            return None;
        }
        let d = d.sqrt();
        a[j * n + j] = d;
        for i in j + 1..n {
            let mut s = a[i * n + j];
            for k in 0..j {
                s -= a[i * n + k] * a[j * n + k];
            }
            a[i * n + j] = s / d;
        }
    }
    let mut y = vec![0.0; n];
    for i in 0..n {
        let mut s = b[i];
        for k in 0..i {
            s -= a[i * n + k] * y[k];
        }
        y[i] = s / a[i * n + i];
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let mut s = y[i];
        for k in i + 1..n {
            s -= a[k * n + i] * x[k];
        }
        x[i] = s / a[i * n + i];
    }
    Some(x)
}

#[cfg(test)]
mod tests;
