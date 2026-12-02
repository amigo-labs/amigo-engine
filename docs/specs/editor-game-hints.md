---
status: todo
created: 2026-12-02
size: M
crates: [amigo_editor, amigo_engine, amigo_render]
design: [tooling/editor.md]
---

# The editor knows the game's level, entity types and tiles

## Context

The editor overlay (`tooling/editor.md`) edits `.amigo` levels inside the running game. A game that moved its first two levels into `.amigo` files (Threadwalker, 2026-12) hit three gaps that make the editor guesswork:

- The entity tool takes a free-text type with four fixed presets (`spawn`, `goal`, `light`, `emitter`). The types the game actually reads (`player_spawn`, `erinnerung`, `nest_echo`) have to be typed from memory.
- The tile palette always shows 32 numbered colour swatches, whatever the tileset holds: a 7-tile sheet shows 25 tiles that do not exist, and none looks like its tile.
- The editor opens the alphabetically first level file, not the one the game is playing.

## Scope

### In scope

- Entity type buttons from the level being edited and from the game.
- A palette with one swatch per tile of the level's tileset, drawn with the tile's image when the game has loaded the tileset.
- A game can name the level it is playing; the editor opens that one.
- Two calls on `GameContext` that work with and without the `editor` feature.

### Out of scope

- Per-type entity properties, icons or validation — because the level format has no schema for them yet; backlog.
- Collision data in the level format — its own spec.
- Reloading the editor's level while it is open because the game changed worlds — the editor is modal, the game does not tick while it is open.

## Acceptance criteria

- [ ] AC-01 (always): The engine offers, for the entity tool, the entity types already placed in the open level, each once, sorted by name.
- [ ] AC-02 (always): The engine offers the types a game declared with `GameContext::set_editor_entity_types` first, in the declared order, then the level's types, then the built-in presets (`spawn`, `goal`, `light`, `emitter`); a type that appears in more than one group is offered once, at its first place. Empty and whitespace-only names are left out.
- [ ] AC-03 (always): With a tileset whose pixel size is known, the engine lays the tile palette out as the tileset is: `columns` from the level's `tileset_columns` metadata, else texture width / tile size; rows from texture height / tile size; one swatch per cell, numbered from 1 row by row, plus the empty tile 0. A tile's UV rectangle is its cell of the texture.
- [ ] AC-04 (always): Without a known tileset size, or with a tile size of 0 or larger than the texture, the palette is the 32 numbered colour swatches as before.
- [ ] AC-05 (event): When the editor is opened and the game named a level with `GameContext::set_editor_level`, the engine switches the editor to `levels/<name>.amigo` if that file exists and is not the one already open. With unsaved changes it keeps the open level and says so in the status line; a missing file is reported in the status line and nothing changes.
- [ ] AC-06 (always): `set_editor_level` and `set_editor_entity_types` exist and compile without the `editor` feature and do nothing visible there.
- [ ] AC-07 (state, manual: needs a window and a GPU): While the paint tool is active and the game has loaded the level's tileset, the palette shows the tile images, a click selects the tile, and the entity tool shows the type buttons.

## Technical notes

- The hints live in `GameContext::resources` as `EditorHints`, so a game sets them from `init` or when it changes worlds; the engine applies them when F9 opens the editor.
- The palette image is the tileset's wgpu texture registered with egui-wgpu (`register_native_texture`, nearest filtering); the engine caches the registration per tileset texture.
- Not simulation state: nothing here touches `Fix`/`SimVec2`. No prelude type changes; two methods are added to `GameContext`.

## Edge cases

| Case | Expected |
| ---- | -------- |
| Level has no entities and the game declared nothing | only the four presets |
| Tileset texture not a multiple of the tile size | whole cells only, the remainder is ignored |
| `tileset_columns` larger than the texture is wide | columns from the texture width |
| More than 65 535 cells | the palette stops at tile 65 535 |
| Game names the level that is already open | nothing happens, no status message |

## Assumptions

| Assumption | Reason | Risk |
| ---------- | ------ | ---- |
| Hints are applied when the editor opens, not continuously | The game does not run while the editor is open | A game that changes level while the editor is open sees the old one until F9 is pressed twice |
| Unsaved changes win over the game's level | Losing edits silently is worse than editing the wrong level | The user has to save or revert first |

## Open questions

- none

## Evidence

| AC    | Test | Status | Commit |
| ----- | ---- | ------ | ------ |
| AC-01 | `ac01_entity_choices_list_the_levels_types_once_and_sorted` (crates/amigo_editor/src/session.rs) | built |        |
| AC-02 | `ac02_game_types_come_first_then_level_then_presets_without_repeats` (crates/amigo_editor/src/session.rs) | built |        |
| AC-03 | `ac03_palette_is_laid_out_as_the_tileset` (crates/amigo_editor/src/session.rs) | built |        |
| AC-04 | `ac04_no_layout_without_a_usable_tileset` (crates/amigo_editor/src/session.rs) | built |        |
| AC-05 | `ac05_follow_level_switches_unless_unsaved_or_missing` (crates/amigo_editor/src/session.rs) | built |        |
| AC-06 | `editor_hints_are_stored_whatever_the_features` (crates/amigo_engine/src/context.rs), run with and without `--features editor`; doc test of `set_editor_level` | built |        |
| AC-07 | manual: Claude checked in a 1080p window (Xvfb + lavapipe) through Threadwalker, 2026-12-02: the palette shows the 7 tiles of one level and the 8 of another in their colours, the entity tool lists the game's three or four types before the presets, and F9 opens the level of the world being played. Clicking a palette tile and a real monitor were not checked | built |        |

## Decisions

- 2026-12-02: Written without a clarification pass; the three gaps and their order were named by the user after the Threadwalker pilot ("close the editor gaps, then continue").
- 2026-12-02 (spec-build): The red run was against stubs that returned nothing, so all five editor tests failed on their assertions before the logic existed.
- 2026-12-02 (spec-build): The palette image is read through an `Rgba8Unorm` view of the sprite texture (declared in the texture's `view_formats`). egui 0.37 treats what it samples as gamma-encoded; through the sRGB view the tiles came out far too dark. Found in the window, not by a test.
- 2026-12-02 (spec-build): In an image palette, tile 0 sits alone in the first row so the rows below match the tileset; palettes wider than eight columns wrap at eight.
- 2026-12-02 (spec-build): `PaletteLayout::uv` needs the texture size for a sheet whose cells do not cover it, so the session's `tile_uv` and `uv_in` carry it; AC-03's ragged-edge case is tested through `uv_in`.
