---
status: todo
created: 2026-12-03
size: M
crates: [amigo_editor, amigo_engine]
design: [tooling/editor.md, solid-layers.md]
---

# Adding and removing tile layers in the editor, and drawing a level layer

## Context

The editor paints on the layers a level file already has; it cannot add one. A designer who wants a fence layer on top of the ground has to edit the RON by hand. And a game that loads a level has no call that draws one of its layers: `draw_tilemap_sprite` takes a `TileLayer` at the world origin, while games like Threadwalker hold `TileLayerData` and draw with their own camera offset, so every world re-implements the loop for the layers it knows and ignores the rest. Together with the `solid` flag (`solid-layers.md`) this is what keeps a layer added in the editor from simply showing up and blocking in the game.

## Scope

### In scope

- Editor commands to add a named, empty tile layer and to remove a layer, both undoable.
- The properties panel: a name field with an "Add layer" button, and "Remove layer" for the selected layer.
- `DrawContext::draw_level_layer`: draws one `TileLayerData` from a tileset at an offset, culled to the view.

### Out of scope

- Renaming and reordering layers — backlog; the order of the file is the draw order.
- Per-layer tilesets — the level has one tileset (metadata `tileset`).
- An API command for layers (`editor.add_layer`) — backlog.

## Acceptance criteria

- [ ] AC-01 (event): When the add-layer command is executed with a name, the engine appends a layer of that name with `width × height` empty tiles, visible and not solid, selects it, and counts the level as modified. Undo removes it again; redo brings it back.
- [ ] AC-02 (unwanted): If the name is empty after trimming or a layer of that name exists, then the engine refuses the command with a message that says why and changes nothing.
- [ ] AC-03 (event): When the remove-layer command is executed for a layer, the engine removes it with its tiles; undo restores it at the same position with the same tiles and flags.
- [ ] AC-04 (unwanted): If the level has only one layer, then the engine refuses to remove it and says so.
- [ ] AC-05 (always): After adding, removing, undoing or redoing, the selected layer is a layer that exists.
- [ ] AC-06 (always): `DrawContext::draw_level_layer(layer, tile_size, tileset, origin)` draws, for every cell of the layer with a tile id `n > 0` that overlaps the view, the `n`-th cell of the tileset (numbered from 1, row by row, `texture width / tile_size` cells per row) as a `tile_size` square at `origin + cell × tile_size`.
- [ ] AC-07 (always): `draw_level_layer` draws nothing for a hidden layer, an unknown tileset, a tile size of 0, or a tile id beyond the tileset's last cell, and never panics on a layer whose `tiles` is shorter than `width × height`.
- [ ] AC-08 (state, manual: needs a window): While the editor is open the properties panel offers "Add layer" with a name field and "Remove layer"; a layer added there can be painted on and is saved with the level.

## Technical notes

- `EditorCommand::AddLayer { index, layer }` and `RemoveLayer { index, layer }`, inverse of each other, like `AddPath` / `RemovePath`. `EditorSession::add_layer(name)` and `remove_layer(index)` build and execute them and fix the selection.
- `draw_level_layer` uses the tileset's texture as a grid, which also fits an Aseprite strip (one frame per tile, side by side).
- Not simulation state. Prelude: one method added to `DrawContext`, nothing changes.

## Edge cases

| Case | Expected |
| ---- | -------- |
| Name with surrounding spaces | trimmed |
| Removing the selected last layer of several | the selection moves to the new last layer |
| `origin` far outside the view | nothing is drawn, no cell is visited beyond the view |
| Tileset texture narrower than one tile | nothing is drawn |

## Assumptions

| Assumption | Reason | Risk |
| ---------- | ------ | ---- |
| A level keeps at least one layer | The paint tools and the layer list assume a selected layer | A level meant to hold only entities carries an empty layer |

## Open questions

- none

## Evidence

| AC    | Test | Status | Commit |
| ----- | ---- | ------ | ------ |
| AC-01 | `layers_ac01_adding_a_layer_appends_selects_and_undoes` (crates/amigo_editor/src/session.rs) | built |        |
| AC-02 | `layers_ac02_empty_and_duplicate_names_are_refused` (crates/amigo_editor/src/session.rs) | built |        |
| AC-03 | `layers_ac03_removing_a_layer_is_undone_with_tiles_and_flags` (crates/amigo_editor/src/session.rs) | built |        |
| AC-04 | `layers_ac04_ac05_the_last_layer_stays_and_the_selection_stays_valid` (crates/amigo_editor/src/session.rs) | built |        |
| AC-05 | `layers_ac04_ac05_the_last_layer_stays_and_the_selection_stays_valid`, `layers_ac01_adding_a_layer_appends_selects_and_undoes` (crates/amigo_editor/src/session.rs) | built |        |
| AC-06 | `layers_ac06_a_level_layer_is_drawn_from_the_tileset_grid_at_an_offset`, `layers_ac06_only_cells_in_view_are_drawn` (crates/amigo_engine/tests/sprites_and_tilemaps.rs) | built |        |
| AC-07 | `layers_ac07_nothing_is_drawn_for_what_cannot_be_drawn` (crates/amigo_engine/tests/sprites_and_tilemaps.rs) | built |        |
| AC-08 | manual: Claude checked in a virtual 1080p window (Xvfb, lavapipe) through Threadwalker, 2026-12-03: the panel shows the name field, "Add layer" and "Remove layer"; a layer `zaun` was added (it became the selected layer), three tiles painted on it, "Solid" ticked, saved; the file holds the layer and the running game drew it and stopped the player at it. "Remove layer" was not clicked in the window (covered by tests). Not checked on a real monitor | built |        |

## Decisions

- 2026-12-03: `draw_level_layer` takes an offset instead of relying on the engine camera, because the first user draws in its own design coordinates.
- 2026-12-03 (spec-build): Tests were red first in both crates (the methods did not exist).
