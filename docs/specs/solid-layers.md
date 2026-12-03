---
status: todo
created: 2026-12-03
size: M
crates: [amigo_core, amigo_editor, amigo_tilemap]
design: [tooling/editor.md, ../adrs/0015-solid-layers.md, tile-box-movement.md]
---

# Solid tile layers in the level format and the editor

## Context

Which cells of a level block movement is agreed by layer name in game code (`collision_from_layer("walls")`); the level file does not say and the editor cannot show or change it. ADR-0015 decides: a tile layer carries a `solid` flag. This spec builds the flag, the queries a game needs to move a box through such a level (`tile-box-movement.md`), and the editor control.

## Scope

### In scope

- `solid` on `LayerData` and `TileLayerData`, read and written by the `.amigo` format.
- `LoadedLevel::is_solid`, `solid_grid`, `has_solid_layers`.
- The editor: a checkbox for the selected layer's flag, undoable, and a mark on solid layers in the layer list.

### Out of scope

- Slopes, one-way platforms, a paintable collision grid — ADR-0015 leaves room for them; no game needs them yet.
- Drawing a collision overlay on the canvas — backlog.
- Changing `collision_from_layer` or the auto-path tool's choice of layer.

## Acceptance criteria

- [ ] AC-01 (always): The engine reads a layer's `solid` flag from an `.amigo` file; a layer without the field is not solid.
- [ ] AC-02 (always): The engine writes `solid: true` for a solid layer and leaves the field out for a layer that is not, so a level without solid layers is saved as before.
- [ ] AC-03 (always): `LoadedLevel::is_solid(column, row)` is true exactly when the cell lies outside the level or at least one solid layer has a tile other than 0 there. Layers that are not solid never count, whatever they hold; hidden solid layers count.
- [ ] AC-04 (always): `LoadedLevel::solid_grid()` returns `width × height` values, row by row, equal to `is_solid` for every cell, and `has_solid_layers()` says whether any layer is flagged.
- [ ] AC-05 (always): A box moves through a loaded level with `move_box` and `|c, r| level.is_solid(c, r)` and is stopped by tiles of solid layers only.
- [ ] AC-06 (event): When the editor command that sets a layer's flag is executed, the flag changes, the level counts as modified, and undo restores the old value; redo sets it again. A command for a layer that does not exist, or whose expected old value does not match, is refused and changes nothing.
- [ ] AC-07 (always): The editor's level summary (the `editor` property) names the solid layers as `solid_layers`.
- [ ] AC-08 (state, manual: needs a window): While a layer is selected the properties panel shows a "Solid" checkbox with its flag; ticking it changes the flag, and solid layers are marked in the layer list.

## Technical notes

- `#[serde(default, skip_serializing_if = "is_false")]` on both structs.
- `EditorCommand::SetLayerSolid { layer, old, new }` with constructor `EditorCommand::set_layer_solid(level, layer, solid)` that returns `None` when nothing changes.
- `is_solid` takes `i32` so it can be passed straight to `tile_move`; it does not allocate. `solid_grid` allocates once and is meant for load time.
- Not simulation state. No prelude name is added; `TileLayerData` (element of `LoadedLevel::layers`) gains a field, see ADR-0015.

## Edge cases

| Case | Expected |
| ---- | -------- |
| No layer is solid | `is_solid` is true only outside the level; `has_solid_layers()` is false |
| A solid layer whose own `width`/`height` differ from the level's | cells outside the layer's own grid are free on that layer |
| Level with zero width or height | every cell is outside, so solid |
| Undo after the level was reloaded with fewer layers | the command is refused |

## Assumptions

| Assumption | Reason | Risk |
| ---------- | ------ | ---- |
| Outside the level is solid | Every game here treats the level edge as a wall; a game that wants an open edge checks bounds first | Surprising for side-scrollers with pits; they can ignore `is_solid` below the map |
| Hidden layers still block | `visible` is an editor and rendering concern | A designer hides a layer and wonders why it blocks |

## Open questions

- none

## Evidence

| AC    | Test | Status | Commit |
| ----- | ---- | ------ | ------ |
| AC-01 | `ac01_the_flag_is_read_and_defaults_to_not_solid` (crates/amigo_core/tests/solid_layers.rs) | built |        |
| AC-02 | `ac02_only_solid_layers_write_the_field` (crates/amigo_core/tests/solid_layers.rs), `solid_a_saved_and_reopened_level_keeps_its_flag` (crates/amigo_editor/src/session.rs) | built |        |
| AC-03 | `ac03_a_cell_is_solid_outside_the_level_or_under_a_solid_layers_tile`, `a_solid_layer_smaller_than_the_level_is_free_outside_its_own_grid` (crates/amigo_core/tests/solid_layers.rs) | built |        |
| AC-04 | `ac04_the_grid_matches_is_solid_and_reports_whether_any_layer_is_flagged` (crates/amigo_core/tests/solid_layers.rs) | built |        |
| AC-05 | `ac05_a_box_moves_through_the_level_and_stops_at_solid_tiles_only` (crates/amigo_core/tests/solid_layers.rs), doc test of `LoadedLevel::is_solid` | built |        |
| AC-06 | `solid_ac06_setting_a_layers_flag_is_undoable_and_marks_the_level_modified`, `solid_ac06_a_command_that_does_not_fit_the_level_is_refused` (crates/amigo_editor/src/session.rs) | built |        |
| AC-07 | `solid_ac07_the_summary_names_the_solid_layers` (crates/amigo_editor/src/session.rs) | built |        |
| AC-08 | manual: Claude checked in a virtual 1080p window (Xvfb, lavapipe) through Threadwalker, 2026-12-03: the properties panel shows "Solid" for the selected layer, solid layers read `mauer [solid]` in the list; unticking `dach` and saving removed the field from the file, the running game reloaded the level and the player walked across the former roof. Not checked on a real monitor | built |        |

## Decisions

- 2026-12-03: Flag on the layer rather than a collision grid; ADR-0015.
- 2026-12-03 (spec-build): Tests were red first in both crates (the field and the command did not exist).
- 2026-12-03 (spec-build): The summary keeps `layers` as a list of names and adds `solid_layers`, so API clients that read `layers` are not broken.
