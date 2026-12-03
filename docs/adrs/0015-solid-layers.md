# ADR-0015: Collision Is a Flag on a Tile Layer

- Status: accepted
- Date: 2026-12-03

## Context

The `.amigo` level format has tile layers, entities, paths and zones, and no
collision data. Games agree with their level designer by convention which
layer is solid: `LoadedLevel::collision_from_layer("walls")`, any tile other
than 0. The convention lives in game code, so the editor cannot show or
change it, and a designer who adds a second wall layer has to ask for a code
change. Threadwalker's six levels each hard-code one to three such layer
names.

`amigo_editor::collision_editor` holds an unused editor state for a separate
per-cell grid with slopes and one-way tiles (`CollisionType`). Nothing writes
it to a level and nothing reads it.

## Decision

A tile layer carries a flag `solid`. A cell of a level is solid when any
solid layer has a tile other than 0 there; outside the level everything is
solid.

- `LayerData` and `TileLayerData` get `solid: bool`, default `false`, and the
  field is left out of a saved file while it is `false`: every existing level
  loads unchanged and is written back byte for byte.
- `LoadedLevel::is_solid(column, row)` answers for signed cell indices, so it
  plugs into `amigo_core::tile_move` as the `solid` rule. `solid_grid()`
  returns the flat grid, `has_solid_layers()` says whether any layer is
  flagged.
- The editor shows the flag as a checkbox on the selected layer and changes
  it with an undoable command.
- `collision_from_layer` stays for games that pick a layer by name.

## Alternatives

- **A separate collision grid per level** (what `collision_editor` sketches).
  More expressive (slopes, one-way), but a second thing to paint and keep in
  step with the picture, and no game here needs more than solid or free yet.
  It can be added later next to the flag; the flag then means "solid unless
  the grid says otherwise".
- **Per-tile properties in the tileset** ("tile 5 is solid"). Right for large
  tilesets, but the format has no tileset document yet, only a sprite name in
  the metadata.
- **A naming convention** (`collision`, `walls`). That is today's state with
  a blessed name; the editor still could not show it.

## Consequences

- A designer decides in the editor what blocks; game code asks the level.
- Game-specific kinds of cell (spikes, water, doors that open) stay the
  game's business: it combines `is_solid` with its own rules.
- Struct literals of `LayerData` and `TileLayerData` need the new field. Both
  are constructed in a handful of places inside the engine; neither is in the
  prelude by name, but `TileLayerData` is the element type of
  `LoadedLevel::layers`, which is.
