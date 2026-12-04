---
status: draft
last_updated: 2026-08-03
---
<!-- Counts below are derived from each spec's own `status:` frontmatter, which is
     the source of truth. When this table and a spec file disagree, the file wins. -->

# Amigo Engine -- Spec Overview

## Vision

Amigo is a **Modern Pixel Art Game Engine** built in Pure Rust. It treats pixel art as an aesthetic choice, not a technical limitation. No artificial color limits, no forced palette constraints, no layer caps. The engine enables the kind of games that define modern pixel art: Celeste's particle effects and screen shake, Dead Cells' skeletal animation, Hyper Light Drifter's dynamic lighting -- all built on a pixel grid with the full power of modern GPUs.

### Core Principles

- **Pixel art is aesthetic, not limitation.** Unlimited colors, alpha transparency, blend modes, shader effects. The pixel grid is the only constraint.
- **One language, one toolchain.** Pure Rust. Game logic in Rust, data in RON/TOML (hot-reloadable). The Rust compiler is the feedback loop. No scripting layer.
- **Opinionated defaults, escape hatches when needed.** `draw_sprite("player", pos)` works out of the box. Typed handles exist for performance-critical paths.
- **Multiplayer-ready from day 1.** Client-Server architecture even in singleplayer. Deterministic simulation via Fixed-Point arithmetic. Serializable game state and command-based input.
- **AI-native development.** First-class IPC interface for AI agents (Claude Code). The engine can be observed, controlled, and debugged programmatically. Screenshot-based visual feedback, headless simulation, and a persistent command API allow AI to build levels, balance gameplay, run playtests, and debug issues autonomously.

### First Game

Tower Defense with 6 thematic worlds: Pirates of the Caribbean, Lord of the Rings, Dune, Matrix, Game of Thrones, Stranger Things. Each world has unique pixel art tilesets, tower types, enemy types, and atmospheric effects.

### Target Genres

The engine supports all classic 2D pixel art genres: Tower Defense, Platformer/Jump'n'Run, RPG/Adventure, Shmup/Shoot'em Up, Beat'em Up, Puzzle, Fighting Games, Run'n'Gun, Metroidvania.

## Tech Stack

### Language & Toolchain

| Component    | Choice                       | Rationale                                         |
| ------------ | ---------------------------- | ------------------------------------------------- |
| Language     | Rust (latest stable)         | Performance, safety, compiler feedback for AI dev |
| Build        | Cargo                        | Standard Rust toolchain                           |
| Data Format  | RON (primary), TOML (config) | Rust-native, readable, hot-reloadable             |
| Linker (dev) | mold                         | Fast incremental builds (1-3s)                    |

### Core Dependencies (Crates)

| Crate                 | Purpose                                             |
| --------------------- | --------------------------------------------------- |
| `wgpu`                | GPU rendering (Vulkan/DX12/Metal/WebGPU)            |
| `winit`               | Window creation, event loop, input                  |
| `gilrs`               | Gamepad input                                       |
| `kira`                | Audio (playback, mixing, spatial, crossfade)        |
| `fixed` (I16F16)      | Fixed-point arithmetic for deterministic simulation |
| `thiserror`           | Ergonomic custom error types                        |
| `tracing`             | Structured logging + Tracy integration              |
| `serde` + `ron`       | Serialization (state, commands, assets, saves)      |
| `notify`              | Filesystem watcher for hot reload                   |
| `bumpalo`             | Arena allocator for per-frame temp data             |
| `tracy-client`        | Performance profiling                               |
| `asefile`             | Aseprite file parsing                               |
| `fontdue`             | TTF font rasterization for Pixel UI                 |
| `image`               | Image loading/processing                            |
| `rustc-hash`          | Fast deterministic hashing (FxHashMap)              |

### Target Platforms (Phase 1)

| Platform | Backend         | Priority |
| -------- | --------------- | -------- |
| Windows  | DX12 via wgpu   | Primary  |
| Linux    | Vulkan via wgpu | Primary  |
| macOS    | Metal via wgpu  | Later    |
| Web/WASM | WebGPU via wgpu | Later    |

## Architecture

```
+-----------------------------------------------------------+
|                     Game Code (Rust)                        |
|          Scenes, Systems, Game Logic, AI                    |
+-----------------------------------------------------------+
|                  Data Files (RON/TOML)                      |
|        Tower stats, wave configs, level data                |
+----------+------------------------------------------------+
| Editor   |              Engine Core                         |
| (own UI, |  +---------+----------+------+------------+     |
|  feature |  |Renderer | Audio    | Net  | AI API     |     |
|  flag)   |  |(Batcher)| (kira)   |(UDP) | (IPC)      |     |
|          |  +---------+----------+------+------------+     |
|          |  |Tilemap  | Input    |Colli-| Pixel UI   |     |
|          |  |System   | System   |sion  | System     |     |
|          |  +---------+----------+------+------------+     |
|          |  |Camera   |Animation |Assets| Commands   |     |
|          |  |System   |System    |      | & State    |     |
|          |  +---------+----------+------+------------+     |
|          |  |  ECS (SparseSet) + Core Types & Math    |     |
|          |  |  (Fixed-Point, SimVec2, Rect, Color)    |     |
|          |  +------------------------------------------+    |
+----------+------------------------------------------------+
|                    wgpu / winit / gilrs                      |
+-----------------------------------------------------------+
```

### Module Structure (Cargo Workspace)

```
amigo-engine/                   # github.com/amigo-labs/amigo-engine
+-- Cargo.toml                  # Workspace root
+-- crates/
|   +-- amigo_core/              # Math, types, Fixed-Point, SparseSet ECS
|   +-- amigo_render/            # wgpu renderer, sprite batcher, camera
|   +-- amigo_ui/                # Pixel-native UI system (Game HUD + Editor widgets)
|   +-- amigo_audio/             # kira wrapper, audio manager
|   +-- amigo_input/             # Keyboard, mouse, gamepad abstraction
|   +-- amigo_tilemap/           # Tilemap system, collision layers
|   +-- amigo_animation/         # Sprite animation, Aseprite integration
|   +-- amigo_assets/            # Asset loading, hot reload, atlas packing
|   +-- amigo_net/               # Networking, transport trait, commands
|   +-- amigo_scene/             # Scene/state machine
|   +-- amigo_editor/            # Level editor (feature flag: "editor")
|   +-- amigo_api/               # AI/IPC interface (feature flag: "api")
|   +-- amigo_debug/             # Debug overlay, Tracy integration
|   +-- amigo_engine/            # Ties everything together, public API
|   +-- amigo_scene/             # Scene stack (the engine drives Game as a scene)
|   +-- amigo_reflect/           # Runtime reflection + derive macro (amigo_reflect_derive)
|   +-- amigo_tidal_parser/      # TidalCycles mini-notation
|   +-- amigo_audio_pipeline/    # Audio-to-Tidal conversion
|   +-- amigo_steering/          # Steering behaviours
+-- tools/
|   +-- amigo_cli/               # CLI: pack, build, release, new project
|   +-- amigo_mcp/               # MCP server wrapping amigo_api for Claude Code
|   +-- amigo_artgen/            # MCP server for AI art generation (ComfyUI)
|   +-- amigo_audiogen/          # MCP server for AI audio generation (ACE-Step, AudioGen)
|   +-- amigo_comfyui/           # Shared ComfyUI client + process lifecycle
+-- assets/
    +-- ...
```

### Client-Server Architecture

```
Singleplayer:
  Client --fn calls--> Server    (same process, zero overhead)

Multiplayer:
  Client A --UDP--> Server --UDP--> Client B
                          --UDP--> Client C
```

All player input becomes serializable Commands. The server validates and applies them. This separation enables multiplayer, replays, save/load, and AI control through the same interface.

## Dependency Graph

```mermaid
graph TD
    core[engine/core]
    rendering[engine/rendering]
    audio[engine/audio]
    input[engine/input]
    tilemap[engine/tilemap]
    pathfinding[engine/pathfinding]
    animation[engine/animation]
    camera[engine/camera]
    ui[engine/ui]
    networking[engine/networking]
    memperf[engine/memory-performance]
    plugin[engine/plugin-system]
    dyntile[engine/dynamic-tilemap]
    chunks[engine/chunks]
    lighting[engine/lighting]
    liquids[engine/liquids]
    particles[engine/particles]
    inventory[engine/inventory]
    crafting[engine/crafting]
    agents[engine/agents]
    simulation[engine/simulation]
    saveload[engine/save-load]
    renderext[engine/rendering-extensions]
    audioplay[engine/audio-playback]
    fmt[assets/format]
    pipeline[assets/pipeline]
    atlas[assets/atlas]
    cli[tooling/cli]
    editor[tooling/editor]
    debug[tooling/debug]
    artgen[ai-pipelines/artgen]
    audiogen[ai-pipelines/audiogen]
    agentapi[ai-pipelines/agent-api]
    amigotoml[config/amigo-toml]
    datafmt[config/data-formats]
    artaudiodef[config/art-audio-defaults]
    devworkflow[tooling/dev-workflow]

    rendering --> core
    audio --> core
    input --> core
    tilemap --> core
    pathfinding --> tilemap
    animation --> core
    camera --> core
    ui --> core
    ui --> rendering
    networking --> core
    plugin --> core
    dyntile --> core
    dyntile --> tilemap
    chunks --> core
    chunks --> tilemap
    lighting --> core
    lighting --> rendering
    lighting --> tilemap
    liquids --> core
    liquids --> dyntile
    liquids --> chunks
    particles --> core
    particles --> rendering
    inventory --> core
    crafting --> core
    crafting --> inventory
    agents --> core
    agents --> pathfinding
    simulation --> core
    saveload --> core
    saveload --> chunks
    renderext --> rendering
    renderext --> camera
    renderext --> particles
    renderext --> atlas
    audioplay --> audio
    pipeline --> fmt
    atlas --> fmt
    cli --> core
    editor --> core
    editor --> ui
    debug --> core
    artgen --> fmt
    audiogen --> audio
    agentapi --> core
    artaudiodef --> amigotoml
    artaudiodef --> artgen
    artaudiodef --> audiogen
    devworkflow --> core
    devworkflow --> cli
    devworkflow --> agentapi
```

## Status Table

Status values: **draft** = outline, not fully worked out yet · **spec** = fully
specified, not yet implemented · **partial** = the types exist but are not wired
into anything that runs them · **done** = implemented *and* reachable from a game.

`partial` exists because `done` was previously used for "the types exist", which
is not the same thing: several subsystems were marked done while nothing in the
engine ever called them.

| Spec                                                      | Status | Crate             | Depends on                    |
| --------------------------------------------------------- | ------ | ----------------- | ----------------------------- |
| [engine/core](engine/core.md)                             | done   | amigo_core        | --                            |
| [engine/rendering](engine/rendering.md)                   | done   | amigo_render      | engine/core                   |
| [engine/audio](engine/audio.md)                           | done   | amigo_audio       | engine/core                   |
| [engine/input](engine/input.md)                           | done   | amigo_input       | engine/core                   |
| [engine/tilemap](engine/tilemap.md)                       | done   | amigo_tilemap     | engine/core                   |
| [engine/pathfinding](engine/pathfinding.md)               | done   | amigo_core        | engine/tilemap                |
| [engine/animation](engine/animation.md)                   | done   | amigo_animation   | engine/core                   |
| [engine/camera](engine/camera.md)                         | done   | amigo_render      | engine/core                   |
| [engine/ui](engine/ui.md)                                 | done   | amigo_ui          | engine/core, engine/rendering |
| [engine/networking](engine/networking.md)                 | done   | amigo_net, amigo_engine | engine/core, engine/replays |
| [engine/memory-performance](engine/memory-performance.md) | done   | amigo_core        | --                            |
| [engine/plugin-system](engine/plugin-system.md)           | done   | amigo_engine      | engine/core                   |
| [engine/dynamic-tilemap](engine/dynamic-tilemap.md)       | done   | amigo_tilemap     | engine/core, engine/tilemap   |
| [engine/chunks](engine/chunks.md)                         | done   | amigo_tilemap     | engine/core, engine/tilemap   |
| [engine/lighting](engine/lighting.md)                     | done   | amigo_render, amigo_tilemap | engine/core, engine/tilemap, engine/rendering |
| [engine/liquids](engine/liquids.md)                       | done   | amigo_tilemap     | engine/core, engine/dynamic-tilemap, engine/chunks |
| [engine/particles](engine/particles.md)                   | done   | amigo_render      | engine/core, engine/rendering |
| [engine/inventory](engine/inventory.md)                   | done   | amigo_core        | engine/core                   |
| [engine/crafting](engine/crafting.md)                     | done   | amigo_core        | engine/core, engine/inventory |
| [engine/agents](engine/agents.md)                         | done   | amigo_core        | engine/core, engine/pathfinding |
| [engine/simulation](engine/simulation.md)                 | done   | amigo_core        | engine/core                   |
| [engine/save-load](engine/save-load.md)                   | done   | amigo_core        | engine/core, engine/chunks    |
| [assets/format](assets/format.md)                         | done   | amigo_assets      | --                            |
| [assets/pipeline](assets/pipeline.md)                     | done   | amigo_assets      | assets/format                 |
| [assets/atlas](assets/atlas.md)                           | done   | amigo_assets      | assets/format                 |
| [tooling/cli](tooling/cli.md)                             | done   | amigo_cli         | engine/core                   |
| [tooling/setup](tooling/setup.md)                         | done   | amigo_cli         | tooling/cli                   |
| [tooling/editor](tooling/editor.md)                       | done    | amigo_editor      | engine/core, engine/ui        |
| [tooling/debug](tooling/debug.md)                         | done   | amigo_debug       | engine/core                   |
| [ai-pipelines/artgen](ai-pipelines/artgen.md)             | done    | amigo_artgen      | assets/format                 |
| [ai-pipelines/audiogen](ai-pipelines/audiogen.md)         | done    | amigo_audiogen    | engine/audio                  |
| [artgen-backend-abstraction](artgen-backend-abstraction.md) | done | amigo_artgen, amigo_comfyui | ai-pipelines/artgen     |
| [amigo-theme](amigo-theme.md) | todo | amigo_render, amigo_editor | tooling/editor |
| [editor-game-hints](editor-game-hints.md) | todo | amigo_editor, amigo_engine, amigo_render | tooling/editor |
| [tile-box-movement](tile-box-movement.md) | todo | amigo_core, amigo_engine | engine/physics |
| [solid-layers](solid-layers.md) | todo | amigo_core, amigo_editor | tooling/editor, tile-box-movement |
| [editor-layers](editor-layers.md) | todo | amigo_editor, amigo_engine | tooling/editor, solid-layers |
| [ai-pipelines/agent-api](ai-pipelines/agent-api.md)       | done   | amigo_api         | engine/core                   |
| [ai-pipelines/tidal-pipeline](ai-pipelines/tidal-pipeline.md) | done  | amigo_audio_pipeline | engine/audio, ai-pipelines/audiogen |
| [config/amigo-toml](config/amigo-toml.md)                 | done   | --                | --                            |
| [config/data-formats](config/data-formats.md)             | done   | --                | --                            |
| [config/art-audio-defaults](config/art-audio-defaults.md) | done   | amigo_artgen, amigo_audiogen | config/amigo-toml, ai-pipelines/artgen, ai-pipelines/audiogen |
| [tooling/dev-workflow](tooling/dev-workflow.md)            | done   | amigo_cli, amigo_api, amigo_engine | engine/core, tooling/cli, ai-pipelines/agent-api |
| [engine/fog-of-war](engine/fog-of-war.md)                 | done   | amigo_core        | engine/core                   |
| [engine/steering](engine/steering.md)                     | done   | amigo_steering    | engine/core                   |
| [engine/spline](engine/spline.md)                         | done   | amigo_core        | engine/core                   |
| [engine/tween](engine/tween.md)                           | done   | amigo_core        | engine/core                   |
| [engine/positional-audio](engine/positional-audio.md)     | done   | amigo_audio       | engine/audio, engine/camera   |
| [engine/bullet-patterns](engine/bullet-patterns.md)       | done   | amigo_core        | engine/core, engine/particles |
| [engine/procedural](engine/procedural.md)                 | done   | amigo_core        | engine/core, engine/dynamic-tilemap |
| [engine/dialogue](engine/dialogue.md)                     | done   | amigo_core        | engine/core, engine/ui        |
| [engine/localization](engine/localization.md)             | done   | amigo_core        | assets/format                 |
| [engine/timeline](engine/timeline.md)                     | done   | amigo_core        | engine/tween, engine/camera   |
| [engine/behavior-tree](engine/behavior-tree.md)           | done   | amigo_core        | engine/core, engine/agents    |
| [engine/minimap](engine/minimap.md)                       | done   | amigo_render, amigo_engine | engine/camera, engine/fog-of-war |
| [engine/state-rewind](engine/state-rewind.md)             | done   | amigo_core        | engine/save-load, engine/simulation |
| [engine/replays](engine/replays.md)                       | done   | amigo_engine, amigo_input | engine/input, engine/simulation, ai-pipelines/agent-api |
| [engine/achievements](engine/achievements.md)             | done   | amigo_core        | engine/save-load, engine/ui   |
| [engine/physics](engine/physics.md)                       | done   | amigo_core        | engine/core                   |
| [engine/font-rendering](engine/font-rendering.md)         | done   | amigo_render      | engine/assets, engine/ui      |
| [engine/gpu-instancing](engine/gpu-instancing.md)         | done   | amigo_render     | engine/rendering              |
| [engine/modding](engine/modding.md)                       | done   | amigo_assets      | assets/format                 |
| [engine/accessibility](engine/accessibility.md)           | done   | amigo_render      | engine/rendering, engine/input, engine/ui |
| [engine/rendering-extensions](engine/rendering-extensions.md) | done | amigo_render, amigo_engine, amigo_assets | engine/rendering, engine/camera, engine/font-rendering, engine/particles, assets/atlas |
| [engine/audio-playback](engine/audio-playback.md)         | done   | amigo_audio, amigo_engine | engine/audio            |
| [gametypes/platformer](gametypes/platformer.md)           | done   | amigo_core        | engine/physics, engine/tween  |
| [gametypes/roguelike](gametypes/roguelike.md)             | done   | amigo_core        | engine/procedural, engine/save-load |
| [gametypes/shmup](gametypes/shmup.md)                     | done   | amigo_core        | engine/bullet-patterns        |
| [gametypes/rts](gametypes/rts.md)                         | done   | amigo_core        | engine/pathfinding, engine/fog-of-war |
| [gametypes/metroidvania](gametypes/metroidvania.md)       | done   | amigo_core        | engine/minimap, engine/fog-of-war |
| [gametypes/visual-novel](gametypes/visual-novel.md)       | done   | amigo_core        | engine/dialogue, engine/tween |
| [gametypes/puzzle](gametypes/puzzle.md)                   | done   | amigo_core        | engine/state-rewind           |
| [gametypes/city-builder](gametypes/city-builder.md)       | done   | amigo_core        | engine/chunks, engine/procedural |
| [gametypes/top-down-adventure](gametypes/top-down-adventure.md) | done | amigo_core    | engine/dialogue, engine/inventory, engine/tilemap |
| [gametypes/action-rpg](gametypes/action-rpg.md)           | done   | amigo_core        | engine/pathfinding, engine/inventory |
| [gametypes/turn-based-rpg](gametypes/turn-based-rpg.md)   | done   | amigo_core        | engine/core                   |
| [gametypes/tower-defense](gametypes/tower-defense.md)     | done   | amigo_core        | engine/pathfinding            |
| [gametypes/bullet-hell](gametypes/bullet-hell.md)         | done   | amigo_core        | gametypes/shmup, engine/bullet-patterns |
| [gametypes/arcade-shooter](gametypes/arcade-shooter.md)   | done   | amigo_core        | gametypes/shmup               |
| [gametypes/farming-sim](gametypes/farming-sim.md)         | done   | amigo_core        | engine/crafting, engine/save-load |
| [gametypes/fighting](gametypes/fighting.md)               | done   | amigo_core        | engine/input                  |
| [gametypes/sandbox-survival](gametypes/sandbox-survival.md) | done | amigo_core        | engine/procedural, engine/crafting, engine/chunks |
| [gametypes/god-sim](gametypes/god-sim.md)                 | done   | amigo_core        | engine/agents, engine/simulation |
| [gametypes/social-deduction](gametypes/social-deduction.md) | done | amigo_core        | engine/simulation, engine/fog-of-war |
| [gametypes/deckbuilder](gametypes/deckbuilder.md)         | done   | amigo_core        | engine/procedural, engine/save-load |
| [gametypes/auto-battler](gametypes/auto-battler.md)       | done   | amigo_core        | engine/simulation             |
| [gametypes/idle](gametypes/idle.md)                       | done   | amigo_core        | engine/save-load              |

## AI Pipelines

AI-assisted asset generation:

- **Art Generation**: See [ai-pipelines/artgen](ai-pipelines/artgen.md) (ComfyUI integration, post-processing, style definitions)
- **Audio Generation**: See [ai-pipelines/audiogen](ai-pipelines/audiogen.md) (ACE-Step music gen, AudioGen SFX, adaptive music system, stem-based vertical layering)

## Implementation Phases

### Phase 1: Engine Foundation (4-6 weeks)

Window, sprite rendering, sprite batcher, virtual resolution, input, tilemap, basic camera, game loop (fixed timestep), scene machine, Lightweight ECS (SparseSet + Change Tracking), Pixel UI (Tier 1: Game HUD), RON/TOML config loading, asset hot reload, `tracing` logging.

### Phase 2: Game Systems (4-6 weeks)

Command system, serializable GameState, Aseprite loading, animations, AABB + spatial hash collision, waypoint pathfinding, tower/enemy/projectile systems, tower targeting (switchable priority), wave system, gold/lives, atmosphere manager (transitions, interpolation), adaptive music engine (vertical layering, bar clock, layer rules, horizontal transitions, stingers), SFX manager with variants, gamepad.

### Phase 3: Polish & Content (4-6 weeks)

6 worlds (tilesets, themes, atmosphere presets, music), multiple tower/enemy types per world, upgrades, particles, lighting, post-processing, camera polish, music crossfading, dynamic atmosphere logic, menus, save/load (slot system).

### Phase 4: Editor (3-5 weeks)

Editor plugin (feature flag), extended Pixel UI with editor widgets, tile painter, entity placement, path editor, undo/redo, .amigo format, edit-while-playing, wave editor UI.

### Phase 5: AI API + Asset Pipelines (3-4 weeks)

IPC server (amigo_api), JSON-RPC protocol, screenshot export, headless mode, event streaming. MCP server wrapper (amigo_mcp). Art generation pipeline (amigo_artgen): ComfyUI client, workflow builder, post-processing (palette clamp, outline, AA removal). Audio generation pipeline (amigo_audiogen): ACE-Step client, AudioGen client, stem generation, loop trimming, adaptive music config generation. Claude Code integration testing with all three MCP servers.

### Phase 6: Multiplayer (3-5 weeks)

Transport trait, deterministic verification (CRC), lockstep protocol, UDP networking, lobby, co-op mode, network debug overlay, replay system.

### Phase 7: AI Editor Features (3-5 weeks)

Auto-pathing, wave balancing, auto-decoration, AI playtesting (simulation + heatmaps), LLM integration (optional).

### Phase 8: Release (2-3 weeks)

amigo CLI (pack, build, release), typed asset handles (build script), release optimization, CI/CD, Steam/itch.io integration.

## Key Decisions

| Decision              | Choice                                                  | Rationale                                                                                     |
| --------------------- | ------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| Engine Name           | **Amigo Engine**                                        | Org: amigo-labs, Repo: amigo-engine, CLI: amigo                                               |
| Language              | Pure Rust                                               | Type safety, compiler feedback, AI-dev friendly                                               |
| Rendering             | wgpu, fixed pipeline with configurable stages        | No render graph, built-in + custom shaders per stage                                          |
| Scripting             | None                                                    | One language, one toolchain, compiler catches errors                                          |
| ECS                   | Lightweight, SparseSet + Change Tracking                | Cache-friendly, flexible for multi-genre, no macro magic                                      |
| ECS Storage           | Hybrid: hot components static, rest dynamic         | Best of both: zero-overhead core, flexible extensions                                         |
| Arithmetic            | Fixed-Point Q16.16                                      | Deterministic simulation for multiplayer + replays                                            |
| Audio                 | kira                                                    | Tweening, spatial, streaming, crossfade                                                       |
| UI (game)             | Own Pixel UI, two tiers                                 | Game HUD (always) + widget tier (feature flag), rendered through the sprite batcher            |
| UI (editor)           | egui                                                    | Superseded "no egui": the editor is an egui app. See below                                     |
| Text Rendering        | TTF rasterizer (fontdue)                                | Unicode gratis, no font tools needed, pixel-fonts available                                   |
| Sprites               | Aseprite native                                         | No manual export, tag-based animations                                                        |
| Sprite Sorting        | Z-index only, Y-sort is game logic                      | Engine sorts by Z, game sets Z based on Y if needed                                           |
| Atlas Pipeline        | Dev: loose files, Release: packed                       | Fast iteration in dev, optimal draw calls in release                                          |
| Asset Loading         | Synchronous at startup                                  | No async handle-checking, cartridge-style, instant access                                     |
| Tilemap               | Orthogonal + Isometric, chunk streaming                 | First-class, auto-tiling, supports TD to Diablo-style                                         |
| Pathfinding           | A\* (dynamic) + Waypoints (TD) + Flow Fields (opt-in)   | Engine-level, covers all genres                                                               |
| Level Design          | Integrated editor (.amigo format)                       | Live preview, edit-while-playing, AI features                                                 |
| Networking            | Client-Server from day 1                                | Multiplayer-ready, enables replays + save/load                                                |
| AI Interface          | amigo_api (JSON-RPC) + amigo_mcp (MCP wrapper)          | Claude Code uses native MCP tools, scripts use JSON-RPC                                       |
| Art Pipeline          | amigo_artgen MCP + external ComfyUI                     | Krita-style: engine is client, ComfyUI is backend, post-processing in Rust                    |
| Audio Pipeline        | amigo_audiogen MCP + ACE-Step + AudioGen                | Local GPU, dual mode (quick split / clean per-stem), royalty-free                             |
| Adaptive Music        | Vertical layering + horizontal re-sequencing + stingers | Core melody conditioning, bar-synced transitions, per-world hybrid genres                     |
| Sound Style           | Hybrid (per world different genre + SFX style)          | Caribbean=shanty, LotR=orchestral, Dune=ambient, Matrix=synthwave, GoT=medieval, ST=80s synth |
| Transport             | Hand-rolled UDP + JSON, `Transport` trait               | `laminar` was the original plan; the implementation is its own reliability layer (ADR-0003)     |
| Plugin System         | Feature Flags + Plugin Trait (World + Resources split)  | Compile-time modularity + clean lifecycle, no borrow issues                                   |
| Commands <-> ECS      | Commands = high-level API, ECS = implementation         | Commands travel over network/replay, ECS is internal                                          |
| Event System          | Double-buffer, events live one tick                     | Deterministic, no stale events, no memory growth                                              |
| Particles             | CPU-based, sprite batcher, RON templates                | No GPU compute needed for pixel art particle counts                                           |
| Error Handling        | `thiserror` + `Result` for init/assets                  | Graceful fallbacks in game loop, panics only for bugs                                         |
| Logging               | `tracing` crate                                         | Structured logging, Tracy integration, env-configurable                                       |
| Config                | TOML (engine), RON (input + game data)                  | Three clear layers, hot-reloadable game data                                                  |
| Save/Load             | Engine slot system (autosave, quicksave, rotation)      | Platform-aware paths, compression, corruption check                                           |
| Window/Event Loop     | winit ApplicationHandler internally                     | Clean Game trait API externally, headless mode bypasses winit                                 |
| Screen Transitions    | Game logic, not engine                                  | Engine provides tools (shaders, scene stack), game composes                                   |
| Gamepad Hot-Plug      | Engine fires event, game decides                        | No auto-pause, game-specific handling                                                         |
| Memory Pre-Allocation | Capacity hints per SparseSet                            | No reallocation in hot path, graceful growth if exceeded                                      |
| Query Caching         | Not now, optimize when Tracy shows need                 | Avoid premature complexity                                                                    |
| Memory Budget         | No hard limits, debug overlay logs usage                | Pixel art has no memory pressure, monitor for leaks                                           |
| Distribution          | Windows + Linux                                         | Primary targets, cross-compile from WSL2                                                      |
| Profiling             | Tracy from day 1                                        | Real profiling > guessing                                                                     |
| Editor                | In-engine (own Pixel UI), feature flag                  | Zero release overhead, consistent pixel art aesthetic                                         |
| Camera                | Pre-built patterns                                      | Follow, deadzone, room-lock, shake built-in                                                   |
| From Bevy             | State-scoped cleanup, Tick Scheduler                    | Improved: sync assets, no macros, better error msgs                                           |
