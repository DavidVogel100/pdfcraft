//! The solver on small made-up assemblies: a base fixed in place and parts mated to it, each
//! dragged the way a user would, checked against what the mates allow.

use std::collections::HashSet;

use pdfcraft_prc_render::{Bounds, Place};

use super::{Assembly, Drag, Track};
use crate::tools::view3d_ui::mates::Mates;
use crate::tools::view3d_ui::measure::Units;
use crate::tools::view3d_ui::scene::{Node, Scene, dot, norm_of, sub};

const MM: Units = Units { mm_per_unit: 1.0, stated: true };

/// An assembly "Top" (configuration "Default") holding `parts` (name, middle).
fn scene(parts: &[(&str, [f64; 3])]) -> Scene {
    let mut s = Scene::default();
    s.nodes.push(Node { name: "Top".into(), ..Node::default() });
    s.nodes.push(Node { name: "Default".into(), parent: Some(0), ..Node::default() });
    s.nodes[0].children.push(1);
    s.centres = vec![None, None];
    for (name, c) in parts {
        let k = s.nodes.len();
        s.nodes.push(Node { name: (*name).into(), parent: Some(1), ..Node::default() });
        s.nodes[1].children.push(k);
        s.centres.push(Some(*c));
    }
    s.bounds = Some(Bounds { min: [-50.0; 3], max: [50.0; 3] });
    s
}

fn build(s: &Scene, json: &str, fixed: &[&str]) -> Assembly {
    let mates = Mates::read("t.mates.json", json, s).unwrap();
    assert!(mates.missing.is_empty(), "{:?}", mates.missing);
    let fixed: HashSet<usize> = fixed.iter().map(|f| s.nodes.iter().position(|n| n.name == *f).unwrap()).collect();
    Assembly::build(s, &mates, &fixed, MM)
}

fn body(a: &Assembly, s: &Scene, name: &str) -> usize {
    let node = s.nodes.iter().position(|n| n.name == name).unwrap();
    a.body_of(s, node).unwrap()
}

/// Drags `local` on body `b` towards `target`, seen along -z (a top view), in small steps as the
/// pointer moves.
fn drag(a: &Assembly, poses: &mut Vec<Place>, b: usize, local: [f64; 3], target: [f64; 3], view: [f64; 3]) {
    let mut track = Track::default();
    let start = poses.get(b).map_or(local, |p| p.apply(local));
    for k in 1..=10 {
        let t = k as f64 / 10.0;
        let at = [0, 1, 2].map(|i| start[i] + (target[i] - start[i]) * t);
        a.solve(poses, Some(&Drag { body: b, local, target: at, view }), None, &mut track);
    }
    assert!(a.unmet(poses, &track).is_empty(), "every mate still met: {:?}", a.unmet(poses, &track));
}

fn close(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
    norm_of(sub(a, b)) < tol
}

/// A pin concentric with a hole along z: it slides along z and turns, nothing else.
#[test]
fn a_concentric_pin_slides_along_its_axis_only() {
    let s = scene(&[("Base-1", [0.0; 3]), ("Pin-1", [0.0, 0.0, 5.0])]);
    let a = build(
        &s,
        r#"{"format":"pdfcraft-mates","mates":[{"name":"Concentric1","type":"MateConcentric","entities":[
            {"component":"Base-1","kind":"cylinder","point":[0,0,0],"direction":[0,0,1],"radius":3},
            {"component":"Pin-1","kind":"cylinder","point":[0,0,5],"direction":[0,0,1],"radius":3}]}]}"#,
        &["Base-1"],
    );
    let pin = body(&a, &s, "Pin-1");
    let mut poses = vec![Place::IDENTITY; a.bodies.len()];
    // Pulled sideways and up, seen from the front (along +y): only the rise along z happens.
    drag(&a, &mut poses, pin, [0.0, 0.0, 5.0], [20.0, 0.0, 15.0], [0.0, 1.0, 0.0]);
    let p = poses[pin].apply([0.0, 0.0, 5.0]);
    assert!(close(p, [0.0, 0.0, 15.0], 1e-3), "{p:?}");
    assert!(close(poses[pin].rotate([0.0, 0.0, 1.0]), [0.0, 0.0, 1.0], 1e-6));
}

/// Concentric plus coincident faces: a hinge. Dragging a point off the axis turns the part
/// about the axis; it does not rise.
#[test]
fn a_hinged_lever_turns_about_its_pin() {
    let s = scene(&[("Base-1", [0.0; 3]), ("Lever-1", [10.0, 0.0, 1.0])]);
    let a = build(
        &s,
        r#"{"format":"pdfcraft-mates","mates":[
            {"name":"Concentric1","type":"MateConcentric","entities":[
              {"component":"Base-1","kind":"cylinder","point":[0,0,0],"direction":[0,0,1],"radius":2},
              {"component":"Lever-1","kind":"cylinder","point":[0,0,0],"direction":[0,0,1],"radius":2}]},
            {"name":"Coincident1","type":"MateCoincident","entities":[
              {"component":"Base-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]},
              {"component":"Lever-1","kind":"plane","point":[5,5,0],"direction":[0,0,-1]}]}]}"#,
        &["Base-1"],
    );
    let lever = body(&a, &s, "Lever-1");
    let mut poses = vec![Place::IDENTITY; a.bodies.len()];
    // The end of the lever, at (20, 0), pulled round to (0, 20), seen from above.
    drag(&a, &mut poses, lever, [20.0, 0.0, 1.0], [0.0, 20.0, 1.0], [0.0, 0.0, -1.0]);
    let end = poses[lever].apply([20.0, 0.0, 1.0]);
    assert!(close(end, [0.0, 20.0, 1.0], 0.05), "{end:?}");
    let on_axis = poses[lever].apply([0.0, 0.0, 0.0]);
    assert!(close(on_axis, [0.0; 3], 1e-3), "{on_axis:?}");
}

/// A limit distance between parallel faces: the part slides, and stops at the limit.
#[test]
fn a_limit_distance_stops_the_slide() {
    let s = scene(&[("Base-1", [0.0; 3]), ("Slide-1", [0.0, 0.0, 10.0])]);
    let a = build(
        &s,
        r#"{"format":"pdfcraft-mates","mates":[
            {"name":"Concentric1","type":"MateConcentric","entities":[
              {"component":"Base-1","kind":"cylinder","point":[0,0,0],"direction":[0,0,1],"radius":2},
              {"component":"Slide-1","kind":"cylinder","point":[0,0,10],"direction":[0,0,1],"radius":2}]},
            {"name":"LimitDistance1","type":"MateLimitDistanceDim","value":10,"min":-10,"max":20,"entities":[
              {"component":"Base-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]},
              {"component":"Slide-1","kind":"plane","point":[0,0,10],"direction":[0,0,-1]}]}]}"#,
        &["Base-1"],
    );
    let slide = body(&a, &s, "Slide-1");
    let mut poses = vec![Place::IDENTITY; a.bodies.len()];
    drag(&a, &mut poses, slide, [0.0, 0.0, 10.0], [0.0, 0.0, 80.0], [0.0, 1.0, 0.0]);
    let z = poses[slide].apply([0.0, 0.0, 10.0])[2];
    assert!((z - 30.0).abs() < 0.05, "stopped at the 30 limit: {z}");
    drag(&a, &mut poses, slide, [0.0, 0.0, 10.0], [0.0, 0.0, -40.0], [0.0, 1.0, 0.0]);
    let z = poses[slide].apply([0.0, 0.0, 10.0])[2];
    assert!(z.abs() < 0.05, "stopped at the 0 limit: {z}");
    assert!((a.value(1, &poses).unwrap() - z).abs() < 1e-6);
}

/// Two gears on fixed axles, 2 : 1: turning the first turns the second twice as far, the
/// other way.
#[test]
fn gears_turn_together_at_their_ratio() {
    let s = scene(&[("Frame-1", [0.0; 3]), ("Big-1", [0.0; 3]), ("Small-1", [30.0, 0.0, 0.0])]);
    let axle = |c: &str, x: f64| format!(r#"{{"name":"C{c}","type":"MateConcentric","entities":[
        {{"component":"Frame-1","kind":"cylinder","point":[{x},0,0],"direction":[0,0,1],"radius":1}},
        {{"component":"{c}-1","kind":"cylinder","point":[{x},0,0],"direction":[0,0,1],"radius":1}}]}},
        {{"name":"F{c}","type":"MateCoincident","entities":[
        {{"component":"Frame-1","kind":"plane","point":[{x},0,0],"direction":[0,0,1]}},
        {{"component":"{c}-1","kind":"plane","point":[{x},0,0],"direction":[0,0,-1]}}]}}"#);
    let json = format!(
        r#"{{"format":"pdfcraft-mates","mates":[{},{},
        {{"name":"Gear1","type":"MateGear","params":{{"ratio_numerator":20,"ratio_denominator":10}},"entities":[
          {{"component":"Big-1","kind":"cylinder","point":[0,0,0],"direction":[0,0,1],"radius":20}},
          {{"component":"Small-1","kind":"cylinder","point":[30,0,0],"direction":[0,0,1],"radius":10}}]}}]}}"#,
        axle("Big", 0.0),
        axle("Small", 30.0)
    );
    let a = build(&s, &json, &["Frame-1"]);
    assert!(a.unsupported.is_empty());
    let (big, small) = (body(&a, &s, "Big-1"), body(&a, &s, "Small-1"));
    let mut poses = vec![Place::IDENTITY; a.bodies.len()];
    // A quarter turn of the big gear: its point at (20, 0) to (0, 20).
    drag(&a, &mut poses, big, [20.0, 0.0, 0.0], [0.0, 20.0, 0.0], [0.0, 0.0, -1.0]);
    let x = poses[small].rotate([1.0, 0.0, 0.0]);
    // Half a turn the other way: +x points to -x.
    assert!(close(x, [-1.0, 0.0, 0.0], 0.02), "{x:?}");
    assert!(close(poses[small].apply([30.0, 0.0, 0.0]), [30.0, 0.0, 0.0], 1e-3));
}

/// Only mated parts move: a part with no mates, or held only by a mate not modelled, stays put,
/// as does a fixed one.
#[test]
fn only_parts_held_by_mates_move() {
    let s = scene(&[("Base-1", [0.0; 3]), ("Loose-1", [10.0, 0.0, 0.0]), ("Odd-1", [20.0, 0.0, 0.0]), ("Pin-1", [0.0, 0.0, 5.0])]);
    let a = build(
        &s,
        r#"{"format":"pdfcraft-mates","mates":[
            {"name":"Odd1","type":"MateNoSuchType","entities":[
                {"component":"Base-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]},
                {"component":"Odd-1","kind":"plane","point":[20,0,0],"direction":[0,0,1]}]},
            {"name":"Coincident1","type":"MateCoincident","entities":[
                {"component":"Base-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]},
                {"component":"Pin-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]}]}]}"#,
        &["Base-1"],
    );
    let node = |n: &str| s.nodes.iter().position(|x| x.name == n).unwrap();
    assert_eq!(a.body_of(&s, node("Loose-1")), None, "no mate names it");
    assert!(!a.movable(body(&a, &s, "Odd-1")), "only a mate not modelled holds it");
    assert!(!a.movable(body(&a, &s, "Base-1")), "fixed");
    assert!(a.movable(body(&a, &s, "Pin-1")));
    let _ = dot;
}

/// A distance mate holds its distance: the part slides along the face but not away from it.
#[test]
fn a_distance_mate_keeps_its_gap() {
    let s = scene(&[("Base-1", [0.0; 3]), ("Block-1", [0.0, 0.0, 15.0])]);
    let a = build(
        &s,
        r#"{"format":"pdfcraft-mates","mates":[{"name":"Distance1","type":"MateDistanceDim","value":10,"entities":[
            {"component":"Base-1","kind":"plane","point":[0,0,5],"direction":[0,0,1]},
            {"component":"Block-1","kind":"plane","point":[0,0,15],"direction":[0,0,-1]}]}]}"#,
        &["Base-1"],
    );
    let block = body(&a, &s, "Block-1");
    let mut poses = vec![Place::IDENTITY; a.bodies.len()];
    drag(&a, &mut poses, block, [0.0, 0.0, 15.0], [12.0, 0.0, 40.0], [0.0, 1.0, 0.0]);
    let p = poses[block].apply([0.0, 0.0, 15.0]);
    assert!((p[0] - 12.0).abs() < 0.05 && (p[2] - 15.0).abs() < 1e-3, "{p:?}");
}

/// A washer's round edge coincident with a plate's top face: it slides across the face, but
/// stays on it and doesn't tip (as an axis it would have had to lie in the face).
#[test]
fn a_round_edge_on_a_face_slides_across_it_flat() {
    let s = scene(&[("Plate-1", [0.0; 3]), ("Washer-1", [0.0, 0.0, 1.0])]);
    let a = build(
        &s,
        r#"{"format":"pdfcraft-mates","mates":[{"name":"Coincident1","type":"MateCoincident","entities":[
            {"component":"Plate-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]},
            {"component":"Washer-1","kind":"circle","point":[0,0,0],"direction":[0,0,1],"radius":4}]}]}"#,
        &["Plate-1"],
    );
    assert!(a.unmet(&vec![Place::IDENTITY; a.bodies.len()], &Track::default()).is_empty(), "met as modelled");
    let washer = body(&a, &s, "Washer-1");
    let mut poses = vec![Place::IDENTITY; a.bodies.len()];
    // Pulled across and up, seen from the front: it slides across, and doesn't lift.
    drag(&a, &mut poses, washer, [0.0, 0.0, 1.0], [15.0, 0.0, 10.0], [0.0, 1.0, 0.0]);
    let p = poses[washer].apply([0.0, 0.0, 0.0]);
    assert!(p[0] > 10.0 && p[2].abs() < 1e-3, "{p:?}");
    assert!(close(poses[washer].rotate([0.0, 0.0, 1.0]), [0.0, 0.0, 1.0], 1e-6));
}

/// A mate the model as saved doesn't meet (faces 5 apart said to touch, as when it points at a
/// part changed since) is set aside: it moves nothing, and the part stays where it is.
#[test]
fn a_mate_not_met_as_saved_is_set_aside() {
    let s = scene(&[("Base-1", [0.0; 3]), ("Block-1", [0.0, 0.0, 5.0])]);
    let a = build(
        &s,
        r#"{"format":"pdfcraft-mates","mates":[{"name":"Coincident1","type":"MateCoincident","entities":[
            {"component":"Base-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]},
            {"component":"Block-1","kind":"plane","point":[0,0,5],"direction":[0,0,-1]}]}]}"#,
        &["Base-1"],
    );
    assert_eq!(a.broken, vec![0]);
    let poses = vec![Place::IDENTITY; a.bodies.len()];
    assert!(a.unmet(&poses, &Track::default()).is_empty());
}

/// A flexible sub-assembly's own parts move by its own mates: an arm on a pin turns while the
/// sub-assembly's fixed base stays locked to the frame. Set rigid, the arm is part of the one
/// block, which the lock holds still.
#[test]
fn a_flexible_sub_assembly_moves_inside_a_rigid_one_does_not() {
    let mut s = Scene::default();
    let mut add = |s: &mut Scene, name: &str, parent: Option<usize>, centre: Option<[f64; 3]>| {
        let k = s.nodes.len();
        s.nodes.push(Node { name: name.into(), parent, ..Node::default() });
        if let Some(p) = parent {
            s.nodes[p].children.push(k);
        }
        s.centres.push(centre);
        k
    };
    let top = add(&mut s, "Top", None, None);
    let cfg = add(&mut s, "Default", Some(top), None);
    add(&mut s, "Frame-1", Some(cfg), Some([0.0, 0.0, -5.0]));
    let sub = add(&mut s, "Sub-1", Some(cfg), Some([0.0; 3]));
    add(&mut s, "Base-1", Some(sub), Some([0.0; 3]));
    add(&mut s, "Arm-1", Some(sub), Some([10.0, 0.0, 0.0]));
    s.bounds = Some(Bounds { min: [-50.0; 3], max: [50.0; 3] });
    let mates = |flexible: bool| {
        format!(
            r#"{{"format":"pdfcraft-mates","components":[
                {{"name":"Frame-1","fixed":true}},{{"name":"Sub-1","flexible":{flexible}}},{{"name":"Sub-1/Base-1","fixed":true}},{{"name":"Sub-1/Arm-1"}}],
            "mates":[
                {{"name":"Lock1","type":"MateLock","entities":[
                    {{"component":"Frame-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]}},
                    {{"component":"Sub-1/Base-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]}}]}},
                {{"name":"Concentric1","type":"MateConcentric","entities":[
                    {{"component":"Sub-1/Base-1","kind":"cylinder","point":[0,0,0],"direction":[0,0,1],"radius":2}},
                    {{"component":"Sub-1/Arm-1","kind":"cylinder","point":[0,0,0],"direction":[0,0,1],"radius":2}}]}},
                {{"name":"Coincident1","type":"MateCoincident","entities":[
                    {{"component":"Sub-1/Base-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]}},
                    {{"component":"Sub-1/Arm-1","kind":"plane","point":[0,0,0],"direction":[0,0,1]}}]}}]}}"#
        )
    };
    let node = |n: &str| s.nodes.iter().position(|x| x.name == n).unwrap();
    let (arm, base) = (node("Arm-1"), node("Base-1"));

    let a = build(&s, &mates(true), &["Frame-1"]);
    let (b_arm, b_base) = (a.body_of(&s, arm).unwrap(), a.body_of(&s, base).unwrap());
    assert_ne!(b_arm, b_base, "flexible: the arm is a body of its own");
    assert_eq!(a.bodies[b_base], sub, "the base, fixed inside, moves with the sub-assembly");
    assert!(a.movable(b_arm));
    let mut poses = vec![Place::IDENTITY; a.bodies.len()];
    drag(&a, &mut poses, b_arm, [10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, -1.0]);
    assert!(close(poses[b_arm].apply([10.0, 0.0, 0.0]), [0.0, 10.0, 0.0], 1.0), "the arm turned on its pin (a drag lags a little)");
    assert!(close(poses[b_base].apply([5.0, 0.0, 0.0]), [5.0, 0.0, 0.0], 1e-3), "the sub-assembly stayed locked");

    let a = build(&s, &mates(false), &["Frame-1"]);
    assert_eq!(a.body_of(&s, arm), a.body_of(&s, base), "rigid: one block");
    assert_eq!(a.bodies[a.body_of(&s, arm).unwrap()], sub);
}
