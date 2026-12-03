---
status: todo
created: 2026-12-03
size: S
crates: [amigo_core, amigo_engine]
design: [engine/physics.md, conventions.md]
---

# Moving a box through a tile grid

## Context

The engine can say whether one tile is solid (`LoadedLevel::collision_from_layer`, `DynamicTileWorld::is_solid`) but not move a box through a grid of them. Threadwalker carries the same twenty lines in five worlds (Kabinett, Meer, Sporenwolke, Meridian, Kippfels): test the four corners of a box against a "is this cell solid" rule, one axis after the other. One of the five copies tests both axes from the old position and lets the box end up inside a corner.

That game computes in `f32` (its ADR-003: single player, no replays); the engine's own simulation computes in `Fix` (ADR-0001). The building block has to serve both.

## Scope

### In scope

- `amigo_core::tile_move`: does a box overlap a solid cell, and move a box by a delta, axis by axis.
- One implementation for `f32` and `Fix` coordinates.
- The grid is a caller-supplied rule `solid(column, row) -> bool`, so a game decides what is solid (a layer, several layers, doors that open).

### Out of scope

- Sliding to the exact contact point, slopes, one-way platforms — because no caller needs them yet; a box that would overlap simply does not move on that axis, as in the code this replaces.
- Collision data in the `.amigo` format and in the editor — its own spec.
- Using this from `PlatformerController` or the physics world.

## Acceptance criteria

- [ ] AC-01 (always): The engine reports that a box overlaps a solid cell exactly when one of the cells between the cell of its top-left corner and the cell of its bottom-right corner, both included, is solid. A corner that lies exactly on a cell's edge belongs to the cell that starts there.
- [ ] AC-02 (always): The engine finds the cell of a coordinate by flooring, so negative coordinates fall into negative cells (−0.5 with tile size 32 is cell −1), identically for `f32` and `Fix`.
- [ ] AC-03 (always): Moving a box by `(dx, dy)` first applies `dx` if the box does not overlap a solid cell at the new x, then applies `dy` at the x that resulted; an axis whose move would overlap leaves that coordinate unchanged.
- [ ] AC-04 (always): The result of a move says for each axis whether it was blocked.
- [ ] AC-05 (always): A diagonal move into an inner corner, where each axis alone is free but both together overlap, moves along x only.
- [ ] AC-06 (always): For coordinates that are exactly representable in both, the `Fix` and the `f32` variant return the same cells and the same moves.
- [ ] AC-07 (always): `box_overlaps_solid`, `move_box`, `BoxMove` and `GridScalar` are reachable through `amigo_engine::prelude`.
- [ ] AC-08 (always, performance): 100 000 `move_box` calls on a 64 × 64 grid finish in under 50 ms in a release build.

## Technical notes

- Trait `GridScalar` (implemented for `f32` and `Fix`): `Copy + PartialOrd + Add + Sub` plus `cell(self, tile_size: u32) -> i32`. `Fix` divides its raw bits with `div_euclid`, so no fixed-point division rounds a boundary.
- A tile size of 0 is treated as 1.
- A box larger than a tile is covered because every cell in the range is tested, not only the corners.
- No state, no allocation: usable in the frame hot path; no `Result`.
- Prelude: four additions, nothing existing changes.

## Edge cases

| Case | Expected |
| ---- | -------- |
| Box already overlapping at its start | each axis is tested on its own; an axis that leads to a free position moves |
| Zero delta | position unchanged, an axis counts as blocked only if the box overlaps where it stands |
| Negative half extents | treated as the cell range being empty on that axis only if min > max; callers pass non-negative extents |
| Delta larger than a tile | only the end position is tested (no sweep); callers with fast bodies step in smaller deltas |

## Assumptions

| Assumption | Reason | Risk |
| ---------- | ------ | ---- |
| No sweep | The replaced code has none and moves at most a few pixels per tick | Tunnelling for fast bodies |
| x before y | Four of the five existing copies do it this way | A game that wants y first swaps the calls itself with `box_overlaps_solid` |

## Open questions

- none

## Evidence

| AC    | Test | Status | Commit |
| ----- | ---- | ------ | ------ |
| AC-01 | `ac01_a_box_overlaps_when_any_cell_in_its_range_is_solid`, `ac01_a_box_taller_than_a_tile_is_tested_in_every_row_it_spans` (crates/amigo_core/tests/tile_move.rs) | built |        |
| AC-02 | `ac02_cells_are_floored_also_below_zero_for_both_scalars` (crates/amigo_core/tests/tile_move.rs) | built |        |
| AC-03 | `ac03_ac04_x_moves_first_then_y_at_the_new_x` (crates/amigo_core/tests/tile_move.rs) | built |        |
| AC-04 | `ac03_ac04_x_moves_first_then_y_at_the_new_x`, `a_box_that_starts_inside_can_leave_along_a_free_axis` (crates/amigo_core/tests/tile_move.rs) | built |        |
| AC-05 | `ac05_a_diagonal_move_into_an_inner_corner_moves_along_x_only` (crates/amigo_core/tests/tile_move.rs) | built |        |
| AC-06 | `ac06_fix_and_f32_agree_on_exactly_representable_values` (crates/amigo_core/tests/tile_move.rs) | built |        |
| AC-07 | `a_box_moves_through_a_loaded_levels_collision_layer` (crates/amigo_engine/tests/levels.rs) | built |        |
| AC-08 | `ac08_a_hundred_thousand_moves_are_fast` (crates/amigo_core/tests/tile_move.rs); the 50 ms limit applies with `--release`, a debug run allows 1 s | built |        |

## Decisions

- 2026-12-03: Generic over the coordinate type instead of `Fix` only, because the first user computes in `f32` (Threadwalker ADR-003, point 3). Simulation code keeps using the `Fix` variant; nothing here stores state.
- 2026-12-03 (spec-build): The tests were red first (the module did not exist), then green. The first version of the AC-08 test never reached a wall; its deltas now drift.
