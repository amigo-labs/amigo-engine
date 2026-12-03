// ---------------------------------------------------------------------------
// Public API stability markers (ADR-0013)
// ---------------------------------------------------------------------------
// Types and functions re-exported through `amigo_engine::prelude` are
// considered **stable public API**.  Breaking changes to these require a
// major version bump.
//
// Items behind `#[doc(hidden)]` or in modules *not* listed in the prelude
// are **internal** and may change without notice between minor versions.
//
// Feature-gated modules (`audio`, `editor`, `api`) follow the same contract
// once enabled — their public surface is stable within a major version.
// ---------------------------------------------------------------------------

//! # Amigo Engine
//!
//! A modern 2D pixel art game engine in Rust, built on fixed-point math,
//! ECS, and wgpu rendering.
//!
//! ## Quick Start
//!
//! ```rust,no_run
//! use amigo_engine::prelude::*;
//!
//! struct MyGame;
//!
//! impl Game for MyGame {
//!     fn update(&mut self, ctx: &mut GameContext) -> SceneAction {
//!         SceneAction::Continue
//!     }
//!     fn draw(&self, ctx: &mut DrawContext) {
//!         ctx.draw_text("Hello!", 10.0, 10.0, Color::WHITE);
//!     }
//! }
//!
//! fn main() {
//!     Engine::build()
//!         .title("My Game")
//!         .virtual_resolution(480, 270)
//!         .build()
//!         .run(MyGame);
//! }
//! ```
//!
//! ## Feature Flags
//!
//! | Flag | Description |
//! |------|-------------|
//! | `audio` | Audio playback via kira (default) |
//! | `editor` | egui editor overlay |
//! | `api` | JSON-RPC API + headless mode |
//! | `tracy` | Tracy profiler integration |
//!
//! ## Sub-crates / modules
//!
//! | Crate               | Purpose                                         |
//! |---------------------|-------------------------------------------------|
//! | [`amigo_core`]      | Fixed-point math, ECS, save system, scheduling  |
//! | [`amigo_render`]    | wgpu renderer, camera, particles, lighting      |
//! | [`amigo_input`]     | Keyboard, mouse, and gamepad input              |
//! | [`amigo_assets`]    | Asset loading, Aseprite import, hot-reloading   |
//! | [`amigo_tilemap`]   | Tilemap data structures and utilities           |
//! | [`amigo_animation`] | Sprite animation state machine                  |
//! | [`amigo_scene`]     | Scene stack and transitions                     |
//! | [`amigo_ui`]        | Immediate-mode pixel UI (HUD, menus)            |
//! | [`amigo_net`]       | Networking and multiplayer transport             |
//! | [`amigo_debug`]     | Debug overlay, FPS counter, system profiling     |
//! | [`amigo_audio`]     | Audio playback (behind `audio` feature flag)     |
//!
//! The [`engine`], [`config`], and [`context`] modules live in this crate
//! and provide the main loop, configuration, and per-frame contexts.

#[cfg(feature = "api")]
pub mod api_bridge;
pub mod config;
pub mod context;
#[cfg(feature = "editor")]
mod editor_preview;
pub mod engine;
pub mod net;
pub mod replay;
pub mod splash;
pub mod stack;
mod tick;
pub mod timestep;
pub mod ui_bridge;

// Re-export all sub-crates for convenient access
pub use amigo_animation;
pub use amigo_assets;
pub use amigo_core;
pub use amigo_debug;
pub use amigo_input;
pub use amigo_net;
pub use amigo_render;
pub use amigo_scene;
pub use amigo_tilemap;
pub use amigo_ui;

#[cfg(feature = "audio")]
pub use amigo_audio;

pub use config::EngineConfig;
pub use context::{DrawContext, DrawSpace, EditorHints, GameContext, LevelReloaded, SpriteEntry};
pub use engine::{Engine, EngineBuilder, Plugin, PluginContext, SystemStage};
pub use stack::GameStack;

/// The scene action a [`Game`] returns from `update`.
///
/// [`amigo_scene::SceneAction`] is generic over the trait object it constructs;
/// games construct other games, so this is the specialization they use.
/// `SceneAction::Continue` and `SceneAction::Quit` work through the alias, and
/// `Push`/`Replace` take any `Fn() -> Box<dyn Game> + Send`:
///
/// ```rust,no_run
/// use amigo_engine::prelude::*;
/// # struct PauseMenu;
/// # impl Game for PauseMenu {
/// #     fn update(&mut self, _: &mut GameContext) -> SceneAction { SceneAction::Continue }
/// #     fn draw(&self, _: &mut DrawContext) {}
/// # }
/// # fn on_pause_pressed() -> SceneAction {
/// SceneAction::Push(Box::new(|| Box::new(PauseMenu) as Box<dyn Game>))
/// # }
/// ```
pub type SceneAction = amigo_scene::SceneAction<dyn Game>;

/// The Game trait that all games implement.
///
/// A `Game` is also a scene: returning [`amigo_scene::SceneAction::Push`],
/// `Pop` or `Replace` from [`Game::update`] drives the engine's [`GameStack`],
/// so menus, pause overlays and level transitions are separate `Game` impls
/// rather than one hand-rolled state enum.
pub trait Game: 'static {
    /// Called once per instance, the first time it becomes the active game.
    fn init(&mut self, _ctx: &mut GameContext) {}

    /// Called when this game becomes the active top of the stack, right after
    /// [`Game::init`].
    fn on_enter(&mut self, _ctx: &mut GameContext) {}

    /// Called when another game is pushed on top of this one.
    fn on_pause(&mut self, _ctx: &mut GameContext) {}

    /// Called when the game above this one is popped.
    fn on_resume(&mut self, _ctx: &mut GameContext) {}

    /// Called when this game is popped or replaced, before it is dropped.
    fn on_exit(&mut self, _ctx: &mut GameContext) {}

    /// Update game logic (called at fixed timestep, 60 ticks/sec).
    fn update(&mut self, ctx: &mut GameContext) -> SceneAction;

    /// Render the game (called every frame, with interpolation alpha).
    fn draw(&self, ctx: &mut DrawContext);

    /// A name for this scene, used in dev snapshots and debug output.
    ///
    /// Defaults to the implementing type's name. Override it if you want a name
    /// that survives refactoring, since dev snapshots record it.
    fn scene_id(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    /// Called by `amigo dev` before recompile to capture game-specific state.
    /// Return a JSON blob that will be passed to `on_dev_restore` after restart.
    /// Default returns null (no game-specific state to save).
    fn on_dev_snapshot(&self, _ctx: &GameContext) -> serde_json::Value {
        serde_json::Value::Null
    }

    /// Called by `amigo dev` after recompile to restore game-specific state.
    /// The `state` parameter is whatever `on_dev_snapshot` returned previously.
    /// A replay recorded mid-session restores its starting state this way too.
    fn on_dev_restore(&mut self, _ctx: &mut GameContext, _state: &serde_json::Value) {}

    /// A hash of the simulation state after a tick, for replays.
    ///
    /// A recording stores one per tick, and playback compares them to find
    /// the first tick where the replayed game went a different way. The
    /// engine always mixes in the tick, `ctx.rng` and the entity count, so
    /// the default `None` still catches many desyncs; hashing positions,
    /// health and the like catches them on the tick they happen.
    ///
    /// ```rust
    /// use amigo_engine::prelude::*;
    /// # struct Player { pos: SimVec2, hp: i32 }
    /// # struct MyGame { player: Player }
    /// # impl MyGame {
    /// fn state_hash(&self, _ctx: &GameContext) -> Option<u64> {
    ///     let mut h = StateHasher::new();
    ///     h.write_i32(self.player.pos.x.to_bits());
    ///     h.write_i32(self.player.pos.y.to_bits());
    ///     h.write_i32(self.player.hp);
    ///     Some(h.finish_crc64())
    /// }
    /// # }
    /// ```
    fn state_hash(&self, _ctx: &GameContext) -> Option<u64> {
        None
    }
}

/// Prelude with commonly used types.
pub mod prelude {
    pub use crate::net::{NetEvent, NetStatus};
    pub use crate::{
        DrawContext, DrawSpace, Engine, EngineBuilder, EngineConfig, Game, GameContext, GameStack,
        LevelReloaded, Plugin, PluginContext, SceneAction, SystemStage,
    };
    pub use amigo_animation::*;
    pub use amigo_assets::{AssetError, AssetHandle, AssetManager, AssetState, HandleAllocator};
    pub use amigo_core::ecs::{self, Component, SparseSet, join, join_mut, join3, join4};
    pub use amigo_core::events::EventHub;
    pub use amigo_core::level_loader::{EntityDef, LoadedLevel, PathDef, ZoneDef};
    pub use amigo_core::math::{IVec2, vec2};
    pub use amigo_core::resources::Resources;
    pub use amigo_core::save::{SaveConfig, SaveError, SaveManager, SlotInfo};
    pub use amigo_core::scheduler::{CallbackId, TickScheduler};
    pub use amigo_core::tile_move::{BoxMove, GridScalar, box_overlaps_solid, move_box};
    pub use amigo_core::{Biome, Era, Mood, MusicStyle, Palette, VisualStyle, WorldContext};
    pub use amigo_core::{
        CollisionShape, CollisionWorld, FlowField, PathFollower, PathRequest, SpatialHash,
        Walkable, WaypointPath, find_path,
    };
    pub use amigo_core::{
        Color, EntityId, Fix, Rect, RenderVec2, SimRect, SimRng, SimVec2, TimeInfo, World,
    };
    pub use amigo_debug::DebugOverlay;
    pub use amigo_input::{
        ActionBindings, ActionState, GamepadAxis, GamepadButton, GamepadId, GamepadState,
        InputBinding, InputState,
    };
    pub use amigo_net::checksum::StateHasher;
    pub use amigo_net::lobby::{LobbyManager, Room, RoomConfig, RoomId, RoomPhase};
    pub use amigo_net::stats::{ConnectionQuality, NetStats};
    pub use amigo_net::{LocalTransport, PlayerId, Transport};
    pub use amigo_render::lighting::{AmbientLight, LightingState, PointLight};
    pub use amigo_render::particles::{EmitterConfig, EmitterShape, ParticleSystem};
    pub use amigo_render::post_process::{PostEffect, PostProcessPipeline};
    pub use amigo_render::post_shader::ShaderError;
    // `draw_sprite_ex` hands out a `&mut SpriteInstance`, so games need the type
    // in scope to write a closure against it.
    pub use amigo_render::sprite_batcher::{QuadGeometry, SpriteInstance};
    pub use amigo_render::{
        ArtStyle, BlendMode, Camera, CameraMode, Easing, FontError, FontId, FontManager,
        SamplerMode, ScaleMode, TextAlign, TextMetrics, TextStyle, Viewport, ViewportInfo,
    };
    pub use amigo_scene::SceneFactory;
    pub use amigo_tilemap::*;
    pub use amigo_ui::{UiContext, UiDrawCommand};
    pub use winit::event::MouseButton;
    pub use winit::keyboard::KeyCode;

    #[cfg(feature = "audio")]
    pub use amigo_audio::{
        AudioManager, Bus, Fade, LoopMode, PlaySettings, Position, SoundHandle, SoundState,
    };

    #[cfg(feature = "api")]
    pub use crate::api_bridge::ApiInbox;
}
