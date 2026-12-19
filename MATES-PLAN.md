# Mates plan (feature 6) — remove this file before the PR

Agreed with David 2026-11-23. First assembly: the pinch valve
(`Pinch Valve Assembly (Large).SLDASM`).

## Why a sidecar

A 3D PDF holds meshes and part names, never mates. So each CAD program gets a
small exporter that writes the mates as JSON, and that file rides inside the
PDF as an embedded file (`<assembly>.mates.json`).

## Order

1. SOLIDWORKS: `tools/cad-mates/solidworks/export-mates.ps1`. It attaches to
   the running SOLIDWORKS (COM), reads the active assembly's top-level mates and
   writes `<assembly>.mates.json` next to the assembly. Run it with
   `export-mates.cmd` while the assembly is open.
2. pdfcraft: "Attach mates…" in the Model Tree puts the JSON into the PDF; the
   viewer reads it back from the embedded file.
3. Viewer, first version:
   - a Mates folder under each part in the Model Tree (like SOLIDWORKS);
     clicking a mate highlights its axis or plane;
   - drag a part and it moves only the way its mates leave free: turning about
     one axis (concentric + coincident, hinge) or sliding along one line
     (concentric alone, slider, slot), stopped at limit mates;
   - parts the mates fully fix, and fixed components, stay put.
4. Later: chains (linkages, gears, rack and pinion, cams), which need a real
   constraint solver; mates inside flexible sub-assemblies.
5. Fusion 360 (Python add-in script, joints) and FreeCAD (macro, Assembly
   workbench joints) write the same JSON. Do not forget these two.

## Done 2026-11-25 (David OK'd it, sent to the reactor builder)

Mates list under the Model Tree, picked mate drawn, limit distance mates slide
by right-drag or a slider. Tested on the reactor assembly.

## Every mate, solved as SOLIDWORKS solves it (asked 2026-11-29)

David: "add all missing mates; it should work in the viewer just as though it
is in SOLIDWORKS". So the viewer gets a real assembly solver:

1. Renderer: each mesh can be placed by a turn and a shift (`Look.places`),
   not only shifted, so parts can rotate. Edges, picking and the section
   follow it.
2. Bodies: each top-level component moves as one rigid body (a rigid
   sub-assembly as a whole). Ground: fixed components and the assembly's own
   planes and origin.
3. Solver (`view3d_ui/solver.rs`): 6 unknowns per body (small turn, shift),
   damped Gauss-Newton on every mate's equations, the bodies not dragged held
   near where they are, so only what the mates force to move moves. Limit
   mates are inequalities (active only when crossed).
4. Mates, by SOLIDWORKS' own type:
   - Standard: Coincident, Concentric, Parallel, Perpendicular, Tangent,
     Distance, Angle, Lock (every pair of point / line / plane / cylinder /
     sphere / cone the exporter gives).
   - Advanced: Limit distance, Limit angle, Width, Symmetric, Profile center,
     Linear/linear coupler, Path (with the path sampled by the exporter).
   - Mechanical: Hinge, Slot, Gear, Rack and pinion, Screw, Cam (cam face
     sampled by the exporter), Universal joint.
   The exporter writes what the geometry alone cannot say: gear ratio and
   reverse, screw pitch, rack-and-pinion travel per turn, coupler ratio,
   width/symmetric roles, slot shape, path and cam samples.
5. Dragging, as in SOLIDWORKS: right-drag a part and the point pressed follows
   the pointer across the view; the solver moves that part and every part its
   mates carry with it, and stops at limits. A part with no mates moves
   freely. Mates that can't all be met are reported, as SOLIDWORKS does.
6. Tests: each mate type on small made-up assemblies; the reactor by picture.

## Agreed 2026-12-09: safer moving, flexible sub-assemblies, more mate types

David: "I don't think I want the user moving individual parts around. They
could destroy the PDF." (Moving never changes the file, but an unmated part
dragged off looks wrecked.) Decided:

1. **Only mated parts move.** A right-drag moves a part only as its mates
   allow. A part with no mates stays put, like a fixed one (this changes item
   5 above: unmated parts no longer move freely). A **Put parts back** button
   by the Mates folder, shown once anything has moved, returns every part to
   where the model has it. Explode keeps its own Put back.
2. **Sub-assemblies follow SOLIDWORKS.** A Rigid sub-assembly moves as one
   block; a Flexible one lets its own parts move by its own mates.
   - Exporter: writes `"flexible": true` on flexible sub-assembly components
     (`Component2.Solving`), and the mates inside each flexible sub-assembly
     (walked from its own document), with names as `Sub-1/Part-1` and points
     moved into the top assembly by each part's own placement there.
   - Solver: a part's body is its top component, unless that is flexible:
     then the child under it, and so on down.
3. **More mate types**, next: Slot, Profile center, Universal joint, Path,
   Cam (the exporter samples the path and the cam face).
4. Then the Fusion 360 and FreeCAD exporters (still not forgotten), and a
   faster export.

No PR yet: the whole viewer goes up after #6194, as agreed.

## JSON (version 1)

Lengths in mm, assembly coordinates, the same frame the PRC uses.

```json
{
  "format": "pdfcraft-mates", "version": 1,
  "source": "SOLIDWORKS 2024", "assembly": "Pinch Valve Assembly (Large)",
  "components": [
    { "name": "Pinch Valve Pusher-1", "file": "Pinch Valve Pusher.SLDPRT",
      "fixed": false, "suppressed": false,
      "transform": [r11,r12,r13,r21,r22,r23,r31,r32,r33,tx,ty,tz,scale] }
  ],
  "mates": [
    { "name": "Concentric3", "type": "MateConcentric", "type_id": 1,
      "alignment": "aligned", "suppressed": false,
      "value": null, "min": null, "max": null,
      "entities": [
        { "component": "Pinch Valve Pusher-1", "kind": "cylinder",
          "point": [x,y,z], "direction": [x,y,z], "radius": 6.0, "radius2": 0 }
      ] }
  ]
}
```

`type` is SOLIDWORKS' own feature type name (MateCoincident, MateConcentric,
MateDistanceDim, MateLock, MateSlot, MateHinge, …); `kind` is point, line,
circle, plane, cylinder, sphere, cone or other. Values are mm or degrees.

Matching to the PDF: component names (`Pusher-1`, `Sub-1/Part-1`) are compared
with PRC part names; a part the viewer cannot match is listed, not guessed.

## Help card and measurements that stay (agreed 18 Dec 2026)

David's client could not remember which button does what, and lost each
measurement when he started the next one. Agreed and built (3c9ae2bf8):

- An always-there Help card over the pages while a model is shown: dragged
  anywhere, folds to its title bar, has no close button. Topic buttons (Turn,
  Zoom, Slide, Move a part, Measure, Look inside, Take apart, Start over), each
  with a small moving picture (the mouse button to use beside a drawn model) and
  numbered steps. The panel control the topic uses pulses. Measure ticks its
  steps as they are done and has Start measuring. "Show me around" starts the
  tip tour, which no longer opens by itself.
- Measurements stay until deleted: point at a label and press Delete, or click
  its ×; the Measure panel lists them, with Delete all. Dimensioning keeps its
  one-at-a-time behaviour.
- A document with a 3D model opens with the tools pane closed.

Still open: the pictures are drawn animations, not clips of the real screen;
see what the client gets stuck on next and add it to the card.
