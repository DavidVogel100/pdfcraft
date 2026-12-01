# Model tree plan — remove this file before the PR

Agreed by David with KenM76 on storytold/pdfcraft#6194 (noted 2026-11-30).

## 1. Picking: use Ken's, drop ours

Ken's #6414 makes picking return the deepest `ModelNode` index into
`PrcFile::model_tree` for the part under the cursor. Once it lands:

- the Model Tree (click a part, it turns blue and is picked in the tree),
  the mates right-drag (`node_at` in `view3d_ui.rs`) and measuring all use
  that index;
- our own picking code is removed.

## 2. Lights in the tree (build after Ken's lights are merged)

Ken ports PRC scene lights into prc-render. Each light records its node, and
the renderer's options get a per-node on/off switch:

- a group off turns off every light in its subtree;
- a part off turns off only that part's lights.

We promised the tree side:

- a light checkbox beside the eye, on rows that carry a light or contain one;
- "Lights off" / "Lights on" in the row's right-click menu.

## 3. Packaging

The basic in-page viewer goes up as its own PR after #6194 merges. The PR
chat ("3DPDF support in pdfcraft") packages it, not this branch.
