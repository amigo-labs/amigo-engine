use crate::Game;
use crate::config::EngineConfig;
use crate::context::{DrawContext, DrawSpace, GameContext};
use crate::net::{self, LaunchNet};
use crate::replay::{self, LaunchReplay};
use crate::splash::{self, SplashState};
use crate::stack::GameStack;
use crate::tick::TickOutcome;
use amigo_assets::{AssetManager, HotReloader};
use amigo_core::{Color, RenderVec2};
use amigo_debug::DebugOverlay;
use amigo_input::{ActionBindings, GamepadState};
use amigo_render::mipmap::MipSource;
use amigo_render::renderer::{Renderer, SurfaceError};
use amigo_render::sprite_batcher::SpriteInstance;
use amigo_render::{ArtStyle, ScaleMode};
use std::sync::Arc;
use std::time::Instant;
use tracing::{error, info, info_span, trace, warn};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::KeyCode;
use winit::window::{Window, WindowId};

/// A plugin: a reusable piece of engine behaviour a game adds with
/// [`EngineBuilder::add_plugin`]. It registers events, resources and systems
/// in [`build`](Plugin::build), and gets hooks before and after every tick's
/// `Game::update` and after every frame's `Game::draw`.
///
/// ```no_run
/// # use amigo_engine::prelude::*;
/// struct Score(u32);
/// struct ScorePlugin;
///
/// impl Plugin for ScorePlugin {
///     fn build(&self, ctx: &mut PluginContext) {
///         ctx.insert_resource(Score(0));
///         // A system: runs every tick, after the game's update.
///         ctx.add_system(SystemStage::PostUpdate, |ctx: &mut GameContext| {
///             if ctx.actions.pressed("coin") {
///                 if let Some(score) = ctx.resources.get_mut::<Score>() {
///                     score.0 += 1;
///                 }
///             }
///         });
///     }
///
///     // A draw pass: the score, over the game, in screen space.
///     fn draw(&self, draw: &mut DrawContext) {
///         draw.in_space(DrawSpace::Screen, |d| d.draw_text("score", 4.0, 4.0, Color::WHITE));
///     }
/// }
///
/// Engine::build().add_plugin(ScorePlugin);
/// ```
pub trait Plugin: 'static {
    /// Called once during engine build to register events, resources and
    /// systems.
    fn build(&self, ctx: &mut PluginContext);
    /// Called once after the window and renderer are initialized.
    fn init(&self, _ctx: &mut GameContext) {}
    /// Called every tick after input is read and before `Game::update`: the
    /// place to handle or consume input before the game sees it.
    fn pre_update(&mut self, _ctx: &mut GameContext) {}
    /// Called every tick after `Game::update` (and the scene change it asked
    /// for), before the ECS and event flush.
    fn update(&mut self, _ctx: &mut GameContext) {}
    /// Called every frame after `Game::draw`, with the same draw context: a
    /// plugin's own draw pass, in world or (with `DrawSpace::Screen`) screen
    /// space. Not called in headless mode, which draws nothing.
    fn draw(&self, _ctx: &mut DrawContext) {}
}

/// When a system registered with [`PluginContext::add_system`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SystemStage {
    /// Every tick, after input is read, before `Game::update`.
    PreUpdate,
    /// Every tick, after `Game::update`, before the ECS and event flush.
    PostUpdate,
}

/// A system: a function the engine runs every tick.
pub(crate) type System = Box<dyn FnMut(&mut GameContext)>;

/// Plugins and the systems they registered, as the tick runs them. Within a
/// stage, the plugins' hooks run first, then the systems, each in the order
/// they were added.
#[derive(Default)]
pub(crate) struct Plugins {
    pub(crate) plugins: Vec<Box<dyn Plugin>>,
    pub(crate) pre_update: Vec<System>,
    pub(crate) post_update: Vec<System>,
}

impl Plugins {
    pub(crate) fn run(&mut self, stage: SystemStage, ctx: &mut GameContext) {
        match stage {
            SystemStage::PreUpdate => {
                for plugin in &mut self.plugins {
                    plugin.pre_update(ctx);
                }
                for system in &mut self.pre_update {
                    system(ctx);
                }
            }
            SystemStage::PostUpdate => {
                for plugin in &mut self.plugins {
                    plugin.update(ctx);
                }
                for system in &mut self.post_update {
                    system(ctx);
                }
            }
        }
    }

    pub(crate) fn draw(&self, ctx: &mut DrawContext) {
        for plugin in &self.plugins {
            plugin.draw(ctx);
        }
    }
}

/// Context passed to Plugin::build() for registration.
type EventRegistration = Box<dyn FnOnce(&mut amigo_core::events::EventHub)>;
type ResourceInsertion = Box<dyn FnOnce(&mut amigo_core::resources::Resources)>;

pub struct PluginContext {
    /// Event registrations to apply when GameContext is created.
    pub(crate) event_registrations: Vec<EventRegistration>,
    /// Resource insertions to apply when GameContext is created.
    pub(crate) resource_insertions: Vec<ResourceInsertion>,
    pub(crate) systems: Vec<(SystemStage, System)>,
}

impl PluginContext {
    pub(crate) fn new() -> Self {
        Self {
            event_registrations: Vec::new(),
            resource_insertions: Vec::new(),
            systems: Vec::new(),
        }
    }

    /// Run `system` every tick at `stage`.
    pub fn add_system(
        &mut self,
        stage: SystemStage,
        system: impl FnMut(&mut GameContext) + 'static,
    ) {
        self.systems.push((stage, Box::new(system)));
    }

    /// Register an event type so it can be emitted and read.
    pub fn register_event<T: 'static>(&mut self) {
        self.event_registrations
            .push(Box::new(|hub: &mut amigo_core::events::EventHub| {
                hub.register::<T>();
            }));
    }

    /// Insert a resource that will be available in GameContext.
    pub fn insert_resource<T: 'static>(&mut self, resource: T) {
        self.resource_insertions.push(Box::new(
            move |res: &mut amigo_core::resources::Resources| {
                res.insert(resource);
            },
        ));
    }
}

/// Builder for configuring and launching the engine.
pub struct EngineBuilder {
    config: EngineConfig,
    assets_path: String,
    plugins: Vec<Box<dyn Plugin>>,
    plugin_ctx: PluginContext,
    restore_snapshot: Option<std::path::PathBuf>,
    input_bindings: Option<ActionBindings>,
    launch_replay: LaunchReplay,
    launch_net: LaunchNet,
}

impl EngineBuilder {
    pub fn new() -> Self {
        Self {
            config: EngineConfig::load(),
            assets_path: "assets".to_string(),
            plugins: Vec::new(),
            plugin_ctx: PluginContext::new(),
            // `amigo run --restore-snapshot` and `amigo dev` pass the path this
            // way: the engine never parses argv, since those arguments belong to
            // the game binary.
            restore_snapshot: std::env::var("AMIGO_RESTORE_SNAPSHOT")
                .ok()
                .filter(|p| !p.is_empty())
                .map(std::path::PathBuf::from),
            input_bindings: None,
            // `amigo run --record` / `--replay`, likewise.
            launch_replay: LaunchReplay::from_env(),
            // `amigo run --host` / `--join`, likewise.
            launch_net: LaunchNet::from_env(),
        }
    }

    pub fn title(mut self, title: &str) -> Self {
        self.config.window.title = title.to_string();
        self
    }

    pub fn virtual_resolution(mut self, width: u32, height: u32) -> Self {
        self.config.render.virtual_width = width;
        self.config.render.virtual_height = height;
        self
    }

    pub fn window_size(mut self, width: u32, height: u32) -> Self {
        self.config.window.width = width;
        self.config.window.height = height;
        self
    }

    pub fn assets_path(mut self, path: &str) -> Self {
        self.assets_path = path.to_string();
        self
    }

    /// Enable or disable the default "Powered by Amigo Engine" splash screen.
    /// Enabled by default.
    pub fn splash(mut self, enabled: bool) -> Self {
        self.config.splash.enabled = enabled;
        self
    }

    /// Enable headless mode (no window/renderer). The engine runs simulation
    /// only, controlled via the JSON-RPC API. Implies `api_server: true`.
    pub fn headless(mut self, enabled: bool) -> Self {
        self.config.dev.headless = enabled;
        if enabled {
            self.config.dev.api_server = true;
        }
        self
    }

    pub fn config(mut self, config: EngineConfig) -> Self {
        self.config = config;
        self
    }

    /// Restore a dev snapshot on startup: skip the splash, jump to the recorded
    /// tick and camera, and hand the game blob to `Game::on_dev_restore`.
    ///
    /// This is what `amigo run --restore-snapshot <path>` sets, and what makes
    /// `amigo dev` preserve state across a recompile.
    pub fn restore_snapshot(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.restore_snapshot = Some(path.into());
        self
    }

    /// The game's name, which names its save directory. Overrides `name` in
    /// `amigo.toml`; without either, the window title is used.
    pub fn app_name(mut self, name: &str) -> Self {
        self.config.name = Some(name.to_string());
        self
    }

    /// Default action bindings, for `GameContext::actions`.
    ///
    /// A bindings file (`[input] bindings` in `amigo.toml`, `input.ron` by
    /// default) replaces these when it exists, so a game can ship defaults in
    /// code and let players override them in the file:
    ///
    /// ```no_run
    /// # use amigo_engine::prelude::*;
    /// let mut bindings = ActionBindings::new();
    /// bindings.bind_key("jump", "Space");
    /// bindings.bind_gamepad("jump", "South");
    /// Engine::build().input_bindings(bindings);
    /// ```
    pub fn input_bindings(mut self, bindings: ActionBindings) -> Self {
        self.input_bindings = Some(bindings);
        self
    }

    /// Seed for `GameContext::rng`, overriding `[dev] seed` in `amigo.toml`
    /// and `AMIGO_SEED`.
    pub fn seed(mut self, seed: u64) -> Self {
        self.config.dev.seed = Some(seed);
        self
    }

    /// Record the session's input from launch and write the replay to `path`
    /// on shutdown. `amigo run --record <path>` sets this.
    pub fn record_replay(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.launch_replay.record = Some(path.into());
        self
    }

    /// Play the replay at `path` from launch, in place of live input, and
    /// report the first tick whose state differs from the recording.
    /// `amigo run --replay <path>` sets this.
    pub fn play_replay(mut self, path: impl Into<std::path::PathBuf>) -> Self {
        self.launch_replay.play = Some(path.into());
        self
    }

    /// Host a two-player network game on `addr` (`"7777"` for every
    /// interface, or `"192.168.1.5:7777"`). The game starts when the other
    /// player joins. `amigo run --host <port>` sets this.
    pub fn host(mut self, addr: &str) -> Self {
        self.launch_net.host = Some(addr.to_string());
        self
    }

    /// Join the network game hosted at `addr` (`"192.168.1.5:7777"`).
    /// `amigo run --join <addr>` sets this.
    pub fn join(mut self, addr: &str) -> Self {
        self.launch_net.join = Some(addr.to_string());
        self
    }

    /// Add a plugin to the engine. Its `build` runs now.
    pub fn add_plugin(mut self, plugin: impl Plugin) -> Self {
        plugin.build(&mut self.plugin_ctx);
        self.plugins.push(Box::new(plugin));
        self
    }

    pub fn build(mut self) -> Engine {
        let mut plugins = Plugins {
            plugins: self.plugins,
            ..Default::default()
        };
        for (stage, system) in std::mem::take(&mut self.plugin_ctx.systems) {
            match stage {
                SystemStage::PreUpdate => plugins.pre_update.push(system),
                SystemStage::PostUpdate => plugins.post_update.push(system),
            }
        }
        Engine {
            config: self.config,
            assets_path: self.assets_path,
            plugins,
            plugin_ctx: self.plugin_ctx,
            restore_snapshot: self.restore_snapshot,
            input_bindings: self.input_bindings,
            launch_replay: self.launch_replay,
            launch_net: self.launch_net,
        }
    }
}

impl Default for EngineBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// The main engine struct. Call `run()` with your Game implementation to start.
pub struct Engine {
    config: EngineConfig,
    assets_path: String,
    plugins: Plugins,
    plugin_ctx: PluginContext,
    restore_snapshot: Option<std::path::PathBuf>,
    input_bindings: Option<ActionBindings>,
    launch_replay: LaunchReplay,
    launch_net: LaunchNet,
}

impl Engine {
    pub fn build() -> EngineBuilder {
        EngineBuilder::new()
    }

    #[cfg(test)]
    pub(crate) fn into_plugins(self) -> Plugins {
        self.plugins
    }

    pub fn run<G: Game>(mut self, game: G) {
        amigo_debug::init_logging();
        info!("Amigo Engine starting: {}", self.config.window.title);

        let bindings = load_input_bindings(
            self.input_bindings.take(),
            std::path::Path::new(&self.config.input.bindings),
        );

        #[cfg(feature = "api")]
        if self.config.dev.headless {
            self.run_headless(game, bindings);
            return;
        }

        #[cfg(not(feature = "api"))]
        if self.config.dev.headless {
            error!(
                "Headless mode requires amigo_engine's 'api' feature: add \
                 `features = [\"api\"]` to the amigo_engine dependency, or run \
                 with `--features amigo_engine/api`"
            );
            return;
        }

        let event_loop = match EventLoop::new() {
            Ok(el) => el,
            Err(e) => {
                error!("Failed to create a window event loop: {e}");
                error!(
                    "No display seems to be available. On a headless machine, run with `amigo run --headless` (requires the 'api' feature)."
                );
                return;
            }
        };
        event_loop.set_control_flow(ControlFlow::Poll);

        let mut app = EngineApp {
            config: self.config,
            assets_path: self.assets_path,
            stack: GameStack::new(Box::new(game)),
            plugins: self.plugins,
            plugin_ctx: Some(self.plugin_ctx),
            state: None,
            restore_snapshot: self.restore_snapshot,
            input_bindings: Some(bindings),
            launch_replay: self.launch_replay,
            launch_net: self.launch_net,
        };

        event_loop.run_app(&mut app).expect("Event loop failed");
    }

    /// Run the engine in headless mode: simulation only, no window or renderer.
    /// Controlled entirely via the JSON-RPC API server.
    #[cfg(feature = "api")]
    fn run_headless<G: Game>(mut self, game: G, bindings: ActionBindings) {
        use amigo_api::handler::new_shared_state;
        use amigo_api::server::ApiServer;
        use std::sync::atomic::{AtomicBool, Ordering};

        info!("Starting in HEADLESS mode (no window/renderer)");
        info!("API server on port {}", self.config.dev.api_port);

        let vw = self.config.render.virtual_width as f32;
        let vh = self.config.render.virtual_height as f32;
        let mut game_ctx = GameContext::new(vw, vh, &self.assets_path);
        // No speakers at a headless machine: every audio call works, nothing
        // is heard, and no output device is opened.
        #[cfg(feature = "audio")]
        {
            game_ctx.audio = amigo_audio::AudioManager::new_silent(&self.assets_path);
            apply_audio_config(&mut game_ctx.audio, &self.config.audio);
        }
        // No window: the layout is that of the configured one.
        game_ctx.set_viewport_info(amigo_render::ViewportInfo::compute(
            ScaleMode::from_str_config(&self.config.render.scale_mode).unwrap_or_default(),
            ArtStyle::from_str_config(&self.config.render.art_style),
            (
                self.config.render.virtual_width,
                self.config.render.virtual_height,
            ),
            (self.config.window.width, self.config.window.height),
            1.0,
        ));
        // No gamepad backend headless: there is no player at the machine,
        // and agents drive input over the API.
        game_ctx.bindings = bindings;
        game_ctx.save = amigo_core::save::SaveManager::new(self.config.save_config());
        game_ctx.reseed(self.config.dev.resolve_seed());
        info!("Simulation seed {}", game_ctx.seed());

        // Apply plugin registrations
        let plugin_ctx = self.plugin_ctx;
        for reg in plugin_ctx.event_registrations {
            reg(&mut game_ctx.events);
        }
        for ins in plugin_ctx.resource_insertions {
            ins(&mut game_ctx.resources);
        }

        // Initialize plugins
        for plugin in &self.plugins.plugins {
            plugin.init(&mut game_ctx);
        }

        // No window to draw it in, but the `editor.*` API commands work.
        #[cfg(feature = "editor")]
        open_editor_session(&mut game_ctx);

        // Initialize the game (there is no splash in headless mode). A
        // network game starts once the other player is there.
        let mut stack = GameStack::new(Box::new(game));
        let mut control = crate::api_bridge::ApiControl::default();
        let networked = self.launch_net.requested();
        if networked {
            net::launch(&mut game_ctx, &self.launch_net, self.config.net.input_delay);
            if self.restore_snapshot.is_some() {
                warn!("Not restoring the dev snapshot: a network game starts fresh on both sides");
            }
        }
        let mut root_pending = networked && !net::poll_connect(&mut game_ctx);
        if !root_pending {
            replay::enter_root(
                &mut game_ctx,
                &mut stack,
                &self.launch_replay,
                !networked && self.restore_snapshot.is_some(),
            );
        }
        if let Some(path) = self.restore_snapshot.as_ref().filter(|_| !networked) {
            match crate::api_bridge::load_dev_snapshot(path) {
                Ok(snapshot) => crate::api_bridge::apply_dev_snapshot(
                    &snapshot,
                    &mut game_ctx,
                    &mut stack,
                    &mut control,
                ),
                Err(e) => warn!(
                    "Could not restore dev snapshot from {}: {e}. Starting fresh.",
                    path.display()
                ),
            }
            replay::after_restore(&mut game_ctx, &stack, &self.launch_replay);
        }

        // Start the API server
        let shared_state = new_shared_state();
        let _api_server = match ApiServer::start(self.config.dev.api_port, shared_state.clone()) {
            Ok(server) => server,
            Err(e) => {
                error!("Failed to start API server: {}", e);
                return;
            }
        };

        info!("Headless engine ready. Waiting for commands via JSON-RPC...");

        // Signal handling for graceful shutdown
        let running = Arc::new(AtomicBool::new(true));
        {
            let running = running.clone();
            // A failed registration means Ctrl+C will kill the process
            // outright instead of shutting down cleanly — worth saying so.
            if let Err(e) = ctrlc::set_handler(move || {
                running.store(false, Ordering::Relaxed);
            }) {
                warn!("Could not install the Ctrl+C handler, shutdown will not be graceful: {e}");
            }
        }

        let tick_duration = amigo_core::TimeInfo::TICK_DURATION;

        // Main headless loop: process API commands, run ticks on demand
        while running.load(Ordering::Relaxed) {
            crate::api_bridge::drain_api_commands(
                &shared_state,
                &mut game_ctx,
                &mut stack,
                &mut control,
            );

            if control.quit {
                info!("Headless: quit command received");
                break;
            }

            // Waiting for the other player: nothing runs yet, but the API
            // answers (status, quit).
            if root_pending {
                if net::poll_connect(&mut game_ctx) {
                    replay::enter_root(&mut game_ctx, &mut stack, &self.launch_replay, false);
                    root_pending = false;
                } else {
                    crate::api_bridge::publish_snapshot(&shared_state, &game_ctx, &control);
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    continue;
                }
            }
            net::frame(&mut game_ctx);

            // Headless only advances when asked to; `paused` additionally
            // suppresses those requests so a client can freeze the simulation
            // without racing its own pending ticks.
            let ticks_requested = if control.paused {
                0
            } else {
                std::mem::take(&mut control.pending_ticks)
            };
            let mut quit = false;

            // Execute requested ticks at max CPU speed
            let mut ran = 0u64;
            if ticks_requested > 0 {
                let start = Instant::now();
                game_ctx.time.frame_dt = tick_duration as f32;
                for done in 0..ticks_requested {
                    match crate::tick::run_tick(&mut game_ctx, &mut stack, &mut self.plugins) {
                        TickOutcome::Ran => {
                            game_ctx.time.elapsed += tick_duration;
                            ran += 1;
                        }
                        // Waiting for the other player's input: keep the
                        // rest of the request for the next round.
                        TickOutcome::Stalled => {
                            control.pending_ticks += ticks_requested - done;
                            break;
                        }
                        TickOutcome::Quit => {
                            quit = true;
                            break;
                        }
                    }
                }
                if ran > 0 {
                    let elapsed = start.elapsed();
                    info!(
                        "Headless: executed {} ticks in {:.1}ms ({:.0} ticks/sec)",
                        ran,
                        elapsed.as_secs_f64() * 1000.0,
                        ran as f64 / elapsed.as_secs_f64().max(0.000001),
                    );
                }

                if quit {
                    break;
                }
            }

            #[cfg(feature = "audio")]
            game_ctx.audio.maintain();

            // Handle screenshot requests (no GPU in headless — return error)
            {
                let mut state = amigo_api::lock_or_recover(&shared_state);
                let requests = state.drain_screenshot_requests();
                for req in &requests {
                    state.screenshot_results.push(serde_json::json!({
                        "ok": false,
                        "error": "Screenshots not available in headless mode (no GPU renderer)",
                        "path": req.path,
                    }));
                }
            }

            // Update shared state snapshot for API queries
            {
                let mut state = amigo_api::lock_or_recover(&shared_state);
                state.snapshot.tick = game_ctx.time.tick;
                state.snapshot.entity_count = game_ctx.world.entity_count();
            }
            crate::api_bridge::publish_snapshot(&shared_state, &game_ctx, &control);

            // If nothing ran, sleep briefly to avoid busy-waiting (a stalled
            // network tick retries in a millisecond).
            if ran == 0 {
                let ms = if ticks_requested > 0 { 1 } else { 5 };
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
        }

        replay::save_on_exit(&mut game_ctx);
        net::shutdown(&mut game_ctx);
        info!("Headless engine shutting down");
    }
}

/// Load sprites into `assets`, preferring a packed archive over loose files.
///
/// `amigo pack` writes `<assets>/packed/game.pak`, but nothing ever read it back:
/// `AssetManager::load_from_pak` had no caller, so a packed release build still
/// needed the loose `assets/` tree beside the binary. Returns whether the pak was
/// used, which also decides whether hot reload can run.
pub fn load_assets(assets: &mut AssetManager, assets_path: &str) -> bool {
    let pak_path = std::path::Path::new(assets_path)
        .join("packed")
        .join("game.pak");

    if pak_path.exists() {
        match assets.load_from_pak(&pak_path) {
            Ok(_reader) => {
                info!(
                    "Loaded {} sprite(s) from {}",
                    assets.sprite_names().len(),
                    pak_path.display()
                );
                // The reader also holds audio, data, levels and fonts. Those
                // paths are not wired to the pak yet, so it is dropped here
                // rather than pretending otherwise.
                return true;
            }
            Err(e) => {
                warn!(
                    "Could not read {}: {e}. Falling back to loose files.",
                    pak_path.display()
                );
            }
        }
    }

    if let Err(e) = assets.load_sprites() {
        error!("Failed to load sprites: {}", e);
    }
    false
}

/// Upload a sprite's or a sheet's image with the mip levels it may have, and
/// return the entries to register.
fn upload_sprite(
    assets: &AssetManager,
    renderer: &mut Renderer,
    name: &str,
) -> Option<crate::context::SpriteEntry> {
    let sprite = assets.sprite(name)?;
    if sprite.sheet.is_some() {
        return None;
    }
    let source = if sprite.frames.len() == 1 {
        MipSource::SingleImage
    } else {
        MipSource::MultiFrame
    };
    let texture = renderer.load_texture_mipped(&sprite.image, name, source);
    Some(crate::context::SpriteEntry {
        texture,
        size: (sprite.width, sprite.height),
        frames: sprite.frames.clone(),
        atlas: false,
    })
}

/// Upload an atlas sheet once and return an entry for every sprite on it.
fn upload_sheet(
    assets: &AssetManager,
    renderer: &mut Renderer,
    key: &str,
) -> Vec<(String, crate::context::SpriteEntry)> {
    let Some(sheet) = assets.sheet(key) else {
        return Vec::new();
    };
    let source = if sheet.mip_levels > 0 {
        MipSource::PaddedSheet {
            levels: sheet.mip_levels,
        }
    } else {
        MipSource::MultiFrame
    };
    let texture = renderer.load_texture_mipped(&sheet.image, key, source);
    sheet
        .sprites
        .iter()
        .filter_map(|name| {
            let sprite = assets.sprite(name)?;
            Some((
                name.clone(),
                crate::context::SpriteEntry {
                    texture,
                    size: sheet.image.dimensions(),
                    frames: sprite.frames.clone(),
                    atlas: true,
                },
            ))
        })
        .collect()
}

/// Upload every loaded sprite and sheet and register them so games can draw
/// them by name.
fn upload_all_sprites(game_ctx: &mut GameContext, renderer: &mut Renderer) {
    let mut entries = Vec::new();
    for key in game_ctx
        .assets
        .sheets()
        .iter()
        .map(|s| s.key.clone())
        .collect::<Vec<_>>()
    {
        entries.extend(upload_sheet(&game_ctx.assets, renderer, &key));
    }
    for name in game_ctx.assets.sprite_names().to_vec() {
        if let Some(entry) = upload_sprite(&game_ctx.assets, renderer, &name) {
            entries.push((name, entry));
        }
    }
    for (name, entry) in entries {
        game_ctx.register_sprite(name, entry);
    }
}

/// Handle one hot-reload file change: a PNG or Aseprite file under
/// `<assets>/sprites/` is re-read, re-uploaded to the GPU, and re-registered
/// under its sprite name; a change to an atlas manifest or its sheet image
/// reloads all of that manifest's sprites. Old textures stay resident until
/// shutdown — acceptable for dev mode. Other asset types are not
/// live-reloadable yet and get a visible warning instead of being silently
/// ignored.
fn reload_changed_asset(
    path: &std::path::Path,
    renderer: &mut Renderer,
    game_ctx: &mut GameContext,
) {
    if let Some(manifest) = game_ctx.assets.atlas_for_path(path) {
        match game_ctx.assets.load_atlas_file(&manifest) {
            Ok(key) => {
                for (name, entry) in upload_sheet(&game_ctx.assets, renderer, &key) {
                    game_ctx.register_sprite(name, entry);
                }
                info!("Hot reload: atlas '{key}' reloaded");
            }
            Err(e) => warn!("Hot reload: {e}"),
        }
        return;
    }
    let reloaded = game_ctx
        .assets
        .reload_sprite(path)
        .map(|sprite| sprite.name.clone());
    if let Some(name) = reloaded {
        if let Some(entry) = upload_sprite(&game_ctx.assets, renderer, &name) {
            game_ctx.register_sprite(name.clone(), entry);
        }
        info!("Hot reload: sprite '{}' reloaded", name);
    } else {
        warn!(
            "Hot reload: '{}' changed but is not a reloadable sprite (restart to apply)",
            path.display()
        );
    }
}

/// Whether egui's claim on an event keeps it from the game: only while the
/// editor is open. Closed, it draws nothing, yet egui-winit still reports
/// keys such as Tab (focus navigation) as consumed.
#[cfg(feature = "editor")]
fn egui_takes_event(editor_active: bool, consumed: bool) -> bool {
    editor_active && consumed
}

/// The editor's session, kept in `ctx.resources` so the window loop, the
/// headless loop and the API bridge share one.
#[cfg(feature = "editor")]
fn editor_session(ctx: &mut GameContext) -> Option<&mut amigo_editor::EditorSession> {
    ctx.resources.get_mut::<amigo_editor::EditorSession>()
}

/// Applies the theme picked in View ▸ Theme to the egui context, once per
/// pick: a game that sets its own visuals in between keeps them.
#[cfg(feature = "editor")]
fn sync_editor_theme(
    ctx: &amigo_render::egui_integration::egui::Context,
    shown: &mut amigo_editor::EditorTheme,
    picked: amigo_editor::EditorTheme,
) {
    use amigo_render::egui_theme::{self, ThemeMode};
    if *shown == picked {
        return;
    }
    let mode = match picked {
        amigo_editor::EditorTheme::Dark => ThemeMode::Dark,
        amigo_editor::EditorTheme::Light => ThemeMode::Light,
    };
    egui_theme::apply(ctx, mode);
    *shown = picked;
}

/// Open the first level under `assets/levels/` for editing.
#[cfg(feature = "editor")]
fn open_editor_session(ctx: &mut GameContext) {
    let session = amigo_editor::EditorSession::open(ctx.assets.base_path().join("levels"));
    if let Some(status) = &session.status {
        info!("Editor: {status}");
    }
    ctx.resources.insert(session);
}

/// The level being edited, over the game: its tiles drawn with the level's
/// tileset when it names one the game has loaded (coloured squares
/// otherwise), then the grid, zones, paths, entities, selection and cursor.
#[cfg(feature = "editor")]
fn draw_editor_overlay(
    draw: &mut DrawContext,
    session: &amigo_editor::EditorSession,
    game_ctx: &GameContext,
    view: amigo_core::Rect,
) {
    let level = &session.level;
    let tileset = session
        .tileset()
        .filter(|name| game_ctx.find_sprite_texture(name).is_some());
    if let Some(tileset) = tileset {
        let ts = level.tile_size.max(1) as f32;
        let columns = level
            .metadata
            .get("tileset_columns")
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        for layer in level.layers.iter().filter(|l| l.visible) {
            let mut tiles =
                amigo_tilemap::TileLayer::new(layer.name.clone(), level.width, level.height);
            tiles.tiles = layer
                .tiles
                .iter()
                .map(|&t| amigo_tilemap::TileId(u32::from(t)))
                .collect();
            draw.draw_tilemap_sprite(&tiles, ts, ts, tileset, columns);
        }
    }
    for item in session.overlay_items(view, tileset.is_none()) {
        match item {
            amigo_editor::OverlayItem::Rect(rect, color) => draw.draw_rect(rect, color),
            amigo_editor::OverlayItem::Line {
                a,
                b,
                thickness,
                color,
            } => draw.draw_line(
                RenderVec2::new(a.0, a.1),
                RenderVec2::new(b.0, b.1),
                thickness,
                color,
            ),
        }
    }
}

/// Hand the editor what the game told it: the entity types it reads, and the
/// level it is playing (docs/specs/editor-game-hints.md).
#[cfg(feature = "editor")]
fn apply_editor_hints(ctx: &mut GameContext) {
    let hints = ctx.editor_hints();
    let Some(session) = editor_session(ctx) else {
        return;
    };
    session.ui.game_entity_types = hints.entity_types;
    if let Some(level) = hints.level
        && session.follow_level(&level) == amigo_editor::FollowLevel::Switched
    {
        info!("Editor: follows the game to {level}");
    }
}

/// The size of the open level's tileset and, once per tileset texture, its
/// registration with egui, for the tile palette.
#[cfg(feature = "editor")]
fn sync_editor_tileset(
    game_ctx: &mut GameContext,
    renderer: &amigo_render::Renderer,
    egui: &mut amigo_render::egui_integration::EguiRenderer,
    registered: &mut Option<(amigo_render::TextureId, u64)>,
) {
    let tileset = editor_session(game_ctx)
        .filter(|s| s.state.active)
        .and_then(|s| s.tileset().map(str::to_string));
    let found = tileset.and_then(|name| game_ctx.find_sprite_texture(&name));
    let image = found.and_then(|(texture, _, _)| {
        if let Some((known, id)) = *registered
            && known == texture
        {
            return Some(id);
        }
        let gpu_texture = &renderer.textures.get(&texture)?.gpu_texture;
        let id = egui.register_texture(&renderer.device, gpu_texture);
        *registered = Some((texture, id));
        Some(id)
    });
    if let Some(session) = editor_session(game_ctx) {
        session.ui.tileset_px = found.map(|(_, w, h)| (w, h));
        session.ui.tileset_image = image;
    }
}

/// F9: open or close the editor. Opening releases everything the game held,
/// since the game stops seeing input until it closes.
#[cfg(feature = "editor")]
fn toggle_editor(ctx: &mut GameContext, pointer: &mut amigo_editor::PointerState) {
    let Some(session) = editor_session(ctx) else {
        return;
    };
    session.state.toggle();
    session.finish_stroke();
    session.state.cursor_tile = None;
    let active = session.state.active;
    *pointer = amigo_editor::PointerState::default();
    if active {
        ctx.input.release_all();
        apply_editor_hints(ctx);
        info!("Editor opened (F9 closes it)");
    } else {
        info!("Editor closed");
    }
}

/// Run a file action from the editor UI. A save tells the game through
/// [`crate::LevelReloaded`].
#[cfg(feature = "editor")]
pub(crate) fn run_editor_action(ctx: &mut GameContext, action: amigo_editor::EditorAction) {
    let Some(session) = editor_session(ctx) else {
        return;
    };
    if let amigo_editor::EditorAction::SaveEmitter(index) = action {
        let result = crate::editor_preview::save_emitter(session, index);
        session.status = Some(match result {
            Ok(path) => format!("Saved {}", path.display()),
            Err(e) => e,
        });
        return;
    }
    let result = session.perform(action);
    let status = session.status.clone();
    match result {
        Ok(Some(saved)) => {
            info!("Editor: saved {}", saved.display());
            ctx.emit_level_reloaded(&saved);
        }
        Ok(None) => {
            if let Some(status) = status {
                info!("Editor: {status}");
            }
        }
        Err(e) => warn!("Editor: {e}"),
    }
}

/// Whether the GPU lacks some of `page`: it is new, or gained glyphs since its
/// last upload.
fn page_needs_upload(page: &amigo_render::FontPage) -> bool {
    page.dirty || !page.is_uploaded()
}

/// The texture ids of the font pages [`upload_font_pages`] would upload now.
#[cfg(test)]
pub(crate) fn pending_font_pages(
    fonts: &amigo_render::FontManager,
) -> Vec<amigo_render::TextureId> {
    let mut pending = Vec::new();
    for atlas in fonts.all_atlases() {
        for page in atlas.pages().iter() {
            if page_needs_upload(page) {
                pending.push(page.texture_id);
            }
        }
    }
    pending
}

/// Upload every new or changed font page under its own id. Runs after all of
/// a frame's drawing and before the batch is built, so every glyph quad of
/// the frame points at a texture that exists and contains it.
fn upload_font_pages(fonts: &amigo_render::FontManager, renderer: &mut Renderer) {
    for atlas in fonts.all_atlases() {
        let mut pages = atlas.pages();
        for page in pages.iter_mut() {
            if page_needs_upload(page) {
                renderer.upload_font_page(page);
            }
        }
    }
}

/// The action bindings a game starts with: `defaults` (from
/// `EngineBuilder::input_bindings`), replaced by the file at `path` when it
/// exists. A file that fails to parse is reported and ignored rather than
/// leaving the game with no controls.
fn load_input_bindings(defaults: Option<ActionBindings>, path: &std::path::Path) -> ActionBindings {
    let bindings = match std::fs::read_to_string(path) {
        Ok(text) => match ActionBindings::from_ron(&text) {
            Ok(bindings) => {
                info!("Loaded input bindings from {}", path.display());
                bindings
            }
            Err(e) => {
                error!(
                    "Ignoring input bindings in '{}': {e}. Using the defaults.",
                    path.display()
                );
                defaults.unwrap_or_default()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => defaults.unwrap_or_default(),
        Err(e) => {
            warn!(
                "Could not read '{}': {e}. Using the default input bindings.",
                path.display()
            );
            defaults.unwrap_or_default()
        }
    };
    for (action, input) in bindings.unknown_inputs() {
        warn!("Input binding {input:?} for action '{action}' matches no input and will never fire");
    }
    bindings
}

/// React to a frame the surface could not provide. The frame is skipped
/// either way; the sprites queued for it were already dropped.
fn recover_from_surface_error(renderer: &mut Renderer, err: SurfaceError) {
    match err {
        // A minimized or hidden window reports these every frame; logging
        // them as errors would flood the log until it is shown again.
        SurfaceError::Timeout | SurfaceError::Occluded => trace!("skipped frame: {err}"),
        SurfaceError::Outdated | SurfaceError::Lost => {
            let (w, h) = renderer.window_size();
            renderer.resize(w, h);
        }
        SurfaceError::Validation => error!("render error: {err}"),
    }
}

/// Apply `[audio]` from `amigo.toml`: master, music and sfx volumes. Ambient
/// starts at 1.0.
#[cfg(feature = "audio")]
pub(crate) fn apply_audio_config(
    audio: &mut amigo_audio::AudioManager,
    config: &crate::config::AudioConfig,
) {
    use amigo_audio::{Bus, Fade};
    audio.set_master_volume(config.master_volume, Fade::NONE);
    audio.set_bus_volume(Bus::Music, config.music_volume, Fade::NONE);
    audio.set_bus_volume(Bus::Sfx, config.sfx_volume, Fade::NONE);
    audio.set_bus_volume(Bus::Ambient, 1.0, Fade::NONE);
}

/// Recompute the window layout for the game: under `ScaleMode::Expand` the
/// virtual width follows the window's shape, which the camera takes on
/// before the next `update`.
fn refresh_viewport(
    game_ctx: &mut GameContext,
    renderer: &Renderer,
    window: &Window,
    configured: (u32, u32),
) {
    let mode = renderer.scale_mode();
    let size = window.inner_size();
    let base = if mode == ScaleMode::Expand {
        configured
    } else {
        (
            game_ctx.camera.virtual_width.round().max(1.0) as u32,
            game_ctx.camera.virtual_height.round().max(1.0) as u32,
        )
    };
    let info = amigo_render::ViewportInfo::compute(
        mode,
        renderer.art_style,
        base,
        (size.width, size.height),
        window.scale_factor(),
    );
    if mode == ScaleMode::Expand {
        game_ctx.camera.virtual_width = info.virtual_size.0;
        game_ctx.camera.virtual_height = info.virtual_size.1;
    }
    game_ctx.set_viewport_info(info);
}

/// The F8 overlay's lines for a network game.
fn net_overlay_lines(status: &net::NetStatus) -> Vec<String> {
    if status.mode == net::NetMode::Off {
        return vec!["net: single player".into()];
    }
    let mut lines = vec![format!(
        "net: {:?} as {} (player {})",
        status.mode,
        status.role.as_deref().unwrap_or("?"),
        status.local_player
    )];
    if let Some(peer) = &status.peer {
        lines.push(format!("peer {peer}"));
    }
    lines.push(format!(
        "rtt {} ms  delay {}  stalls {}",
        status.rtt_ms.map_or("-".into(), |r| r.to_string()),
        status.input_delay,
        status.stalled_ticks
    ));
    if let Some(tick) = status.desync_tick {
        lines.push(format!("DESYNC at tick {tick}"));
    }
    if let Some(reason) = &status.reason {
        lines.push(reason.clone());
    }
    lines
}

/// "Waiting for player 2", drawn while a network game has not started.
fn render_waiting_screen(state: &mut EngineState, message: &str) {
    state.sprite_draw_list.clear();
    let camera = &state.renderer.camera;
    let view = camera.view_rect();
    let mut draw = DrawContext::new(
        &mut state.sprite_draw_list,
        &state.game_ctx,
        camera.effective_position(),
        camera.virtual_width,
        camera.virtual_height,
        1.0,
        state.renderer.white_texture_id,
    )
    .with_view(view);
    let (w, _) = draw.measure_text(message);
    draw.draw_text(
        message,
        view.x + (view.w - w) / 2.0,
        view.y + view.h / 2.0,
        Color::WHITE,
    );
    upload_font_pages(&state.game_ctx.fonts, &mut state.renderer);
    for sprite in &state.sprite_draw_list {
        state.renderer.batcher.push(sprite.clone());
    }
    if let Err(e) = state.renderer.render() {
        recover_from_surface_error(&mut state.renderer, e);
    }
}

struct EngineState {
    window: Arc<Window>,
    renderer: Renderer,
    game_ctx: GameContext,
    debug: DebugOverlay,
    hot_reloader: Option<HotReloader>,
    sprite_draw_list: Vec<SpriteInstance>,
    /// The game's screen-space draws (`DrawSpace::Screen`), rebuilt each
    /// frame and drawn in the UI pass before the widgets.
    screen_draw_list: Vec<SpriteInstance>,
    /// Sprites for the screen-space UI pass, rebuilt each frame.
    ui_draw_list: Vec<SpriteInstance>,
    last_frame: Instant,
    accumulator: f64,
    splash: Option<SplashState>,
    #[cfg(feature = "api")]
    api_state: Option<ApiEngineState>,
    #[cfg(feature = "api")]
    api_control: crate::api_bridge::ApiControl,
    #[cfg(feature = "editor")]
    egui: amigo_render::egui_integration::EguiRenderer,
    /// Left mouse button over the viewport, for the editor's tools. The
    /// session itself lives in `game_ctx.resources`, so the API bridge and
    /// game code reach it the same way.
    #[cfg(feature = "editor")]
    editor_pointer: amigo_editor::PointerState,
    /// The theme the egui context shows; `EguiRenderer::new` starts dark.
    #[cfg(feature = "editor")]
    editor_theme: amigo_editor::EditorTheme,
    /// The tileset texture registered with egui for the palette, and its id.
    #[cfg(feature = "editor")]
    editor_tileset: Option<(amigo_render::TextureId, u64)>,
    #[cfg(feature = "editor")]
    modifiers: winit::keyboard::ModifiersState,
    /// The root game's `init` waits for the other player of a network game.
    root_pending: bool,
}

#[cfg(feature = "api")]
struct ApiEngineState {
    shared_state: amigo_api::handler::SharedState,
    _server: amigo_api::server::ApiServer,
}

struct EngineApp {
    config: EngineConfig,
    assets_path: String,
    stack: GameStack,
    plugins: Plugins,
    plugin_ctx: Option<PluginContext>,
    state: Option<EngineState>,
    /// Dev snapshot to restore once the contexts exist, from
    /// `EngineBuilder::restore_snapshot`.
    restore_snapshot: Option<std::path::PathBuf>,
    /// Resolved action bindings, moved into the context on startup.
    input_bindings: Option<ActionBindings>,
    /// Replay to record or play from launch.
    launch_replay: LaunchReplay,
    /// Network game to host or join from launch.
    launch_net: LaunchNet,
}

impl ApplicationHandler for EngineApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        let window_attrs = Window::default_attributes()
            .with_title(&self.config.window.title)
            .with_inner_size(winit::dpi::LogicalSize::new(
                self.config.window.width,
                self.config.window.height,
            ));

        let window = Arc::new(
            event_loop
                .create_window(window_attrs)
                .expect("Failed to create window"),
        );

        let mut renderer = pollster::block_on(Renderer::new(
            window.clone(),
            self.config.render.virtual_width,
            self.config.render.virtual_height,
        ));

        let vw = self.config.render.virtual_width as f32;
        let vh = self.config.render.virtual_height as f32;
        let mut game_ctx = GameContext::new(vw, vh, &self.assets_path);
        #[cfg(feature = "audio")]
        {
            game_ctx.audio.open_device();
            apply_audio_config(&mut game_ctx.audio, &self.config.audio);
        }

        // `[render] scale_mode` and `art_style` were parsed and never read:
        // every window stretched the virtual resolution, and the pixel snap
        // landed on the renderer's own camera, which the game's camera
        // replaces for every frame.
        let scale_mode =
            ScaleMode::from_str_config(&self.config.render.scale_mode).unwrap_or_else(|| {
                warn!(
                    "Unknown render.scale_mode {:?}; using \"pixel_perfect\" \
                     (expected \"pixel_perfect\", \"fit\", \"stretch\" or \"expand\")",
                    self.config.render.scale_mode
                );
                ScaleMode::PixelPerfect
            });
        let art_style = ArtStyle::from_str_config(&self.config.render.art_style);
        renderer.set_scale_mode(scale_mode);
        renderer.set_art_style(art_style);
        game_ctx.camera.pixel_snap = art_style.pixel_snap();
        refresh_viewport(
            &mut game_ctx,
            &renderer,
            &window,
            (
                self.config.render.virtual_width,
                self.config.render.virtual_height,
            ),
        );

        // GameContext::new leaves gamepads disabled so tests touch no device
        // API; a windowed game has a player who may hold one.
        game_ctx.gamepad = GamepadState::new();
        game_ctx.bindings = self.input_bindings.take().unwrap_or_default();
        game_ctx.save = amigo_core::save::SaveManager::new(self.config.save_config());
        game_ctx.reseed(self.config.dev.resolve_seed());
        info!("Simulation seed {}", game_ctx.seed());
        let networked = self.launch_net.requested();
        if networked {
            net::launch(&mut game_ctx, &self.launch_net, self.config.net.input_delay);
            if self.restore_snapshot.take().is_some() {
                warn!("Not restoring the dev snapshot: a network game starts fresh on both sides");
            }
        }

        let packed = load_assets(&mut game_ctx.assets, &self.assets_path);

        // Hot reload only makes sense against loose files: a pak is a build
        // artifact, and watching it would reload the whole archive per write.
        let hot_reloader = if self.config.dev.hot_reload && !packed {
            HotReloader::new(std::path::PathBuf::from(&self.assets_path))
        } else {
            if packed && self.config.dev.hot_reload {
                info!("Hot reload disabled: assets are served from game.pak");
            }
            None
        };

        // Font pages take their texture ids from the renderer, so a page made
        // during `Game::draw` already has its final id.
        game_ctx.fonts.set_texture_ids(renderer.texture_ids());
        game_ctx
            .textures_mut()
            .set_texture_ids(renderer.texture_ids());
        // Load built-in pixel font at 7px (native size)
        if let Err(e) = game_ctx.fonts.load_builtin(7.0) {
            error!("Failed to load built-in font: {}", e);
        }

        // Upload loaded sprites and sheets to GPU and register them so games
        // can draw them by name via DrawContext::draw_sprite.
        upload_all_sprites(&mut game_ctx, &mut renderer);

        // Apply plugin registrations (events, resources)
        if let Some(plugin_ctx) = self.plugin_ctx.take() {
            for reg in plugin_ctx.event_registrations {
                reg(&mut game_ctx.events);
            }
            for ins in plugin_ctx.resource_insertions {
                ins(&mut game_ctx.resources);
            }
        }

        // Initialize plugins
        for plugin in &self.plugins.plugins {
            plugin.init(&mut game_ctx);
        }

        // Upload font atlas textures to GPU
        upload_font_pages(&game_ctx.fonts, &mut renderer);

        // A restored dev session skips the splash: `amigo dev` restarts the
        // process on every source change, and sitting through the logo each time
        // is the opposite of what the dev loop is for.
        let skip_splash = self.restore_snapshot.is_some();
        let mut root_pending = false;
        let splash = if self.config.splash.enabled && !skip_splash {
            Some(SplashState::new())
        } else if networked {
            // Starts in the first frame the other player is there.
            root_pending = true;
            None
        } else {
            // No splash — init game immediately. Snapshots are restored
            // only with the `api` feature.
            replay::enter_root(
                &mut game_ctx,
                &mut self.stack,
                &self.launch_replay,
                cfg!(feature = "api") && self.restore_snapshot.is_some(),
            );
            None
        };

        // Start API server if configured
        #[cfg(feature = "api")]
        let api_state = if self.config.dev.api_server {
            let shared = amigo_api::handler::new_shared_state();
            match amigo_api::server::ApiServer::start(self.config.dev.api_port, shared.clone()) {
                Ok(server) => {
                    info!("API server started on port {}", self.config.dev.api_port);
                    Some(ApiEngineState {
                        shared_state: shared,
                        _server: server,
                    })
                }
                Err(e) => {
                    error!("Failed to start API server: {}", e);
                    None
                }
            }
        } else {
            None
        };

        #[cfg(feature = "editor")]
        let egui = amigo_render::egui_integration::EguiRenderer::new(
            &renderer.device,
            renderer.surface_config.format,
            &window,
        );
        #[cfg(feature = "editor")]
        {
            open_editor_session(&mut game_ctx);
            info!("Editor ready: F9 opens it");
        }

        info!("Engine initialized successfully");

        self.state = Some(EngineState {
            window,
            renderer,
            game_ctx,
            debug: DebugOverlay::new(),
            hot_reloader,
            sprite_draw_list: Vec::new(),
            screen_draw_list: Vec::new(),
            ui_draw_list: Vec::new(),
            last_frame: Instant::now(),
            accumulator: 0.0,
            splash,
            #[cfg(feature = "api")]
            api_state,
            #[cfg(feature = "api")]
            api_control: crate::api_bridge::ApiControl::default(),
            #[cfg(feature = "editor")]
            egui,
            #[cfg(feature = "editor")]
            editor_pointer: Default::default(),
            #[cfg(feature = "editor")]
            editor_theme: Default::default(),
            #[cfg(feature = "editor")]
            editor_tileset: None,
            #[cfg(feature = "editor")]
            modifiers: Default::default(),
            root_pending,
        });

        // Restore a dev snapshot, now that the game has been initialized (the
        // splash was skipped above, so the root game's init already ran).
        #[cfg(feature = "api")]
        if let Some(path) = self.restore_snapshot.take() {
            let Some(state) = &mut self.state else { return };
            match crate::api_bridge::load_dev_snapshot(&path) {
                Ok(snapshot) => crate::api_bridge::apply_dev_snapshot(
                    &snapshot,
                    &mut state.game_ctx,
                    &mut self.stack,
                    &mut state.api_control,
                ),
                Err(e) => warn!(
                    "Could not restore dev snapshot from {}: {e}. Starting fresh.",
                    path.display()
                ),
            }
            replay::after_restore(&mut state.game_ctx, &self.stack, &self.launch_replay);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(state) = &mut self.state else { return };

        // While the editor is open, keys and buttons drive it instead of the
        // game (releases of what the game holds still reach it).
        #[cfg(feature = "editor")]
        let editor_active = editor_session(&mut state.game_ctx).is_some_and(|s| s.state.active);
        #[cfg(not(feature = "editor"))]
        let editor_active = false;

        // egui sees every event, so its modifier and pointer state is current
        // when the editor opens; whether that takes the event from the game
        // is `egui_takes_event`.
        #[cfg(feature = "editor")]
        let egui_consumed = if matches!(event, WindowEvent::KeyboardInput { .. }) {
            // Keys are egui's only while a text field is being typed into.
            // Otherwise they are shortcuts, and egui does not see them: Tab
            // would move its focus onto a button, and Space or Enter would
            // then press that button on top of the shortcut.
            let typing = state.egui.wants_text_input();
            if typing {
                state.egui.handle_window_event(&state.window, &event);
            }
            egui_takes_event(editor_active, typing)
        } else {
            egui_takes_event(
                editor_active,
                state.egui.handle_window_event(&state.window, &event),
            )
        };
        #[cfg(not(feature = "editor"))]
        let egui_consumed = false;

        match event {
            WindowEvent::CloseRequested => {
                info!("Window close requested");
                event_loop.exit();
            }

            WindowEvent::Resized(size) => {
                state.renderer.resize(size.width, size.height);
                refresh_viewport(
                    &mut state.game_ctx,
                    &state.renderer,
                    &state.window,
                    (
                        self.config.render.virtual_width,
                        self.config.render.virtual_height,
                    ),
                );
            }

            // Releases that happen while another window has focus never
            // arrive, so held keys stuck down until pressed again.
            WindowEvent::Focused(false) => {
                state.game_ctx.input.release_all();
            }

            #[cfg(feature = "editor")]
            WindowEvent::ModifiersChanged(modifiers) => {
                state.modifiers = modifiers.state();
            }

            WindowEvent::KeyboardInput { event, .. } => {
                // A release reaches the game even when egui took it, if the
                // game saw the press: dropping it left that key held. A
                // release whose press egui had is still egui's alone.
                let ends_game_press = event.state == ElementState::Released
                    && matches!(
                        event.physical_key,
                        winit::keyboard::PhysicalKey::Code(code)
                            if state.game_ctx.input.held(code)
                    );
                if (!egui_consumed && !editor_active) || ends_game_press {
                    state
                        .game_ctx
                        .input
                        .handle_key_event(event.physical_key, event.state);
                }

                #[cfg(feature = "editor")]
                if event.state == ElementState::Pressed
                    && let winit::keyboard::PhysicalKey::Code(code) = event.physical_key
                {
                    if code == KeyCode::F9 {
                        if !event.repeat {
                            toggle_editor(&mut state.game_ctx, &mut state.editor_pointer);
                        }
                    } else if editor_active && !egui_consumed && !event.repeat {
                        let (ctrl, shift) = (
                            state.modifiers.control_key() || state.modifiers.super_key(),
                            state.modifiers.shift_key(),
                        );
                        let action = editor_session(&mut state.game_ctx)
                            .and_then(|s| s.handle_key(code, ctrl, shift));
                        if let Some(action) = action {
                            run_editor_action(&mut state.game_ctx, action);
                        }
                    }
                }

                // Debug overlay toggle (always active, even when egui has focus)
                if event.state == ElementState::Pressed
                    && let winit::keyboard::PhysicalKey::Code(code) = event.physical_key
                {
                    match code {
                        KeyCode::F1 => state.debug.toggle(),
                        KeyCode::F2 => state.debug.show_grid = !state.debug.show_grid,
                        KeyCode::F3 => state.debug.show_collision = !state.debug.show_collision,
                        KeyCode::F4 => state.debug.show_paths = !state.debug.show_paths,
                        KeyCode::F5 => state.debug.show_entity_ids = !state.debug.show_entity_ids,
                        KeyCode::F6 => state.debug.show_tile_ids = !state.debug.show_tile_ids,
                        KeyCode::F7 => state.debug.show_audio_debug = !state.debug.show_audio_debug,
                        KeyCode::F8 => {
                            state.debug.show_network_debug = !state.debug.show_network_debug
                        }
                        _ => {}
                    }
                }
            }

            WindowEvent::CursorMoved { position, .. } => {
                if !egui_consumed {
                    state
                        .game_ctx
                        .input
                        .handle_mouse_move(position.x as f32, position.y as f32);

                    // The scene is drawn into the renderer's viewport, which
                    // may be letterboxed, so window positions go through it
                    // to land on virtual pixels.
                    let camera = &mut state.game_ctx.camera;
                    let virtual_size = (camera.virtual_width, camera.virtual_height);
                    let ui_pos = state.renderer.viewport().window_to_virtual(
                        RenderVec2::new(position.x as f32, position.y as f32),
                        virtual_size,
                    );
                    state.game_ctx.input.set_mouse_ui_pos(ui_pos);
                    // Edge-pan and free-pan camera modes read this; nothing
                    // ever called it before.
                    camera.set_mouse_normalized(
                        ui_pos.x / virtual_size.0.max(1.0),
                        ui_pos.y / virtual_size.1.max(1.0),
                    );
                    let world_pos =
                        camera.screen_to_world(ui_pos.x, ui_pos.y, virtual_size.0, virtual_size.1);
                    state.game_ctx.input.set_mouse_world_pos(world_pos);
                }
            }

            WindowEvent::MouseInput {
                state: btn_state,
                button,
                ..
            } => {
                let ends_game_press =
                    btn_state == ElementState::Released && state.game_ctx.input.mouse_held(button);
                if (!egui_consumed && !editor_active) || ends_game_press {
                    state.game_ctx.input.handle_mouse_button(button, btn_state);
                }
                #[cfg(feature = "editor")]
                if button == winit::event::MouseButton::Left {
                    let down = btn_state == ElementState::Pressed;
                    // A press on a panel is egui's; a release always ends
                    // the stroke.
                    if !down || (editor_active && !egui_consumed) {
                        state.editor_pointer.pressed |= down && !state.editor_pointer.held;
                        state.editor_pointer.held = down;
                    }
                }
            }

            WindowEvent::MouseWheel { delta, .. } => {
                if !egui_consumed && !editor_active {
                    let scroll = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_, y) => y,
                        winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32 / 120.0,
                    };
                    state.game_ctx.input.handle_scroll(scroll);
                }
            }

            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = now.duration_since(state.last_frame).as_secs_f64();
                state.last_frame = now;

                // Cap dt to prevent spiral of death
                let dt = dt.min(0.25);

                // ── Splash screen phase ──────────────────────────────
                if let Some(ref mut splash_state) = state.splash {
                    let finished = splash_state.tick(dt);
                    let splash_alpha = splash_state.alpha();

                    state.sprite_draw_list.clear();
                    let vw = state.renderer.camera.virtual_width;
                    let vh = state.renderer.camera.virtual_height;
                    let white_tex = state.renderer.white_texture_id;
                    splash::render_splash(
                        &mut state.sprite_draw_list,
                        white_tex,
                        vw,
                        vh,
                        splash_alpha,
                    );

                    for sprite in &state.sprite_draw_list {
                        state.renderer.batcher.push(sprite.clone());
                    }

                    if let Err(e) = state.renderer.render() {
                        recover_from_surface_error(&mut state.renderer, e);
                    }

                    if finished {
                        state.splash = None;
                        if self.launch_net.requested() {
                            state.root_pending = true;
                        } else {
                            // A restored snapshot skips the splash, so none
                            // follows.
                            replay::enter_root(
                                &mut state.game_ctx,
                                &mut self.stack,
                                &self.launch_replay,
                                false,
                            );
                        }
                    }
                    return;
                }

                // ── Waiting for the other player ─────────────────────
                if state.root_pending {
                    if net::poll_connect(&mut state.game_ctx) {
                        state.root_pending = false;
                        replay::enter_root(
                            &mut state.game_ctx,
                            &mut self.stack,
                            &self.launch_replay,
                            false,
                        );
                    } else {
                        let message = state
                            .game_ctx
                            .net
                            .waiting_message()
                            .unwrap_or_else(|| "Connecting...".into());
                        render_waiting_screen(state, &message);
                        return;
                    }
                }

                // ── Normal game loop ─────────────────────────────────
                let _frame_span = info_span!("frame").entered();

                // Execute queued API commands. This has to happen while the
                // camera still lives on the GameContext (it is swapped into the
                // renderer further down) and before the tick, so a client's
                // pause/step lands on this frame rather than the next.
                #[cfg(feature = "api")]
                if let Some(ref api) = state.api_state {
                    crate::api_bridge::drain_api_commands(
                        &api.shared_state,
                        &mut state.game_ctx,
                        &mut self.stack,
                        &mut state.api_control,
                    );
                    if state.api_control.quit {
                        info!("Quit requested over the API");
                        event_loop.exit();
                        return;
                    }
                }

                // Simulation time control from the API: `set_speed` scales the
                // accumulator, `pause` stops feeding it, and `tick`/`debug.step`
                // request ticks that run even while paused.
                #[cfg(feature = "api")]
                let (sim_paused, sim_speed, forced_ticks) = {
                    let c = &mut state.api_control;
                    (c.paused, c.speed, std::mem::take(&mut c.pending_ticks))
                };
                #[cfg(not(feature = "api"))]
                let (sim_paused, sim_speed, forced_ticks) = (false, 1.0f32, 0u64);

                let tick_duration = amigo_core::TimeInfo::TICK_DURATION;
                let budget = crate::timestep::tick_budget(
                    dt,
                    state.accumulator,
                    tick_duration,
                    sim_speed,
                    sim_paused,
                    forced_ticks,
                );
                state.accumulator = budget.accumulator;

                state.game_ctx.time.frame_dt = dt as f32;
                state.game_ctx.time.elapsed += dt;
                refresh_viewport(
                    &mut state.game_ctx,
                    &state.renderer,
                    &state.window,
                    (
                        self.config.render.virtual_width,
                        self.config.render.virtual_height,
                    ),
                );

                // Gamepads: drain this frame's events once. Like keyboard
                // presses they stay visible until a tick consumes them.
                state.game_ctx.gamepad.update();

                // Network game: read and send even if no tick runs.
                net::frame(&mut state.game_ctx);

                // Hot reload: re-upload changed sprite textures.
                if let Some(reloader) = &state.hot_reloader {
                    let mut levels = Vec::new();
                    for path in reloader.poll_changes() {
                        // The temporary file an atomic level save renames
                        // into place.
                        if path.extension().is_some_and(|e| e == "tmp") {
                            continue;
                        }
                        if path.extension().is_some_and(|e| e == "amigo") {
                            // One event per file however many writes the
                            // watcher reported.
                            if !levels.contains(&path) {
                                levels.push(path);
                            }
                        } else {
                            reload_changed_asset(&path, &mut state.renderer, &mut state.game_ctx);
                        }
                    }
                    for path in levels {
                        info!("Hot reload: level '{}' changed", path.display());
                        state.game_ctx.emit_level_reloaded(&path);
                    }
                }

                // Fixed timestep simulation. `tick_budget` above already decided
                // how many ticks this frame gets, from elapsed time plus any API
                // step request.
                let total = budget.total();
                for done in 0..total {
                    match crate::tick::run_tick(
                        &mut state.game_ctx,
                        &mut self.stack,
                        &mut self.plugins,
                    ) {
                        TickOutcome::Ran => {}
                        // Waiting for the other player: try again next
                        // frame. Ticks asked for over the API are kept.
                        TickOutcome::Stalled => {
                            #[cfg(feature = "api")]
                            {
                                let left = (total - done).min(budget.forced);
                                state.api_control.pending_ticks += u64::from(left);
                            }
                            #[cfg(not(feature = "api"))]
                            let _ = done;
                            break;
                        }
                        TickOutcome::Quit => {
                            event_loop.exit();
                            return;
                        }
                    }
                }

                state.game_ctx.time.alpha = budget.alpha;

                // Free the slots of finished sounds; apply volumes the game
                // wrote directly.
                #[cfg(feature = "audio")]
                state.game_ctx.audio.maintain();

                // Camera: game code sets target/shake/zoom on GameContext.camera.
                // Swap it into the renderer for update + render, then swap back.
                std::mem::swap(&mut state.game_ctx.camera, &mut state.renderer.camera);
                state.renderer.camera.update(dt as f32);
                // The world position under a resting cursor changes whenever
                // the camera moves; mapping it only on CursorMoved left it
                // pointing at where the camera used to be.
                {
                    let camera = &state.renderer.camera;
                    let ui_pos = state.game_ctx.input.mouse_ui_pos();
                    let world_pos = camera.screen_to_world(
                        ui_pos.x,
                        ui_pos.y,
                        camera.virtual_width,
                        camera.virtual_height,
                    );
                    state.game_ctx.input.set_mouse_world_pos(world_pos);
                }

                // Editor tools act where the cursor is now, after the camera
                // moved, unless the cursor is over an egui panel.
                #[cfg(feature = "editor")]
                {
                    let over_panel = state.egui.wants_pointer_input();
                    let world = state.game_ctx.input.mouse_world_pos();
                    let pointer = amigo_editor::PointerState {
                        world: (world.x, world.y),
                        shift: state.modifiers.shift_key(),
                        ..state.editor_pointer
                    };
                    state.editor_pointer.pressed = false;
                    if let Some(session) = editor_session(&mut state.game_ctx)
                        && session.state.active
                    {
                        if over_panel {
                            session.finish_stroke();
                            session.state.cursor_tile = None;
                        } else {
                            session.pointer(pointer);
                        }
                    }
                }

                // The editor's live preview of light and emitter entities.
                #[cfg(feature = "editor")]
                let game_light_count = {
                    let session = state
                        .game_ctx
                        .resources
                        .get::<amigo_editor::EditorSession>()
                        .filter(|s| s.state.active);
                    let count = state.game_ctx.lighting.lights.len();
                    if let Some(session) = session {
                        let ts = session.level.tile_size as f32;
                        let lights: Vec<_> = session
                            .level
                            .entities
                            .iter()
                            .filter_map(|e| crate::editor_preview::light(e, ts))
                            .collect();
                        state.game_ctx.lighting.lights.extend(lights);
                    }
                    let session = state
                        .game_ctx
                        .resources
                        .get::<amigo_editor::EditorSession>()
                        .filter(|s| s.state.active);
                    crate::editor_preview::sync_emitters(&mut state.game_ctx.particles, session);
                    count
                };

                // Lighting: hand this frame's lights to the renderer. Swapped
                // rather than cloned — a game with many lights should not pay for
                // a per-frame Vec copy.
                std::mem::swap(&mut state.game_ctx.lighting, &mut state.renderer.lighting);

                // Post-processing: shaders registered or replaced since the
                // last frame are compiled now, and the stack is only copied
                // when the game changed it, so an unchanged stack costs one
                // comparison per frame instead of a Vec clone.
                {
                    let renderer = &mut state.renderer;
                    renderer
                        .post_process
                        .sync_shaders(&renderer.device, state.game_ctx.post_shaders());
                    renderer.post_process.set_virtual_size(
                        renderer.camera.virtual_width,
                        renderer.camera.virtual_height,
                    );
                    renderer
                        .post_process
                        .set_time(state.game_ctx.time.elapsed as f32);
                }
                if state.renderer.post_process.effects() != state.game_ctx.post_effects.as_slice() {
                    state
                        .renderer
                        .post_process
                        .set_effects(state.game_ctx.post_effects.clone());
                }

                // Render
                state.sprite_draw_list.clear();
                state.screen_draw_list.clear();
                let restore_camera;
                {
                    let _draw_span = info_span!("game_draw").entered();
                    let alpha = state.game_ctx.time.alpha;
                    let white_tex = state.renderer.white_texture_id;

                    let mut draw_ctx = DrawContext::new(
                        &mut state.sprite_draw_list,
                        &state.game_ctx,
                        state.renderer.camera.effective_position(),
                        state.renderer.camera.virtual_width,
                        state.renderer.camera.virtual_height,
                        alpha,
                        white_tex,
                    )
                    .with_camera(&state.renderer.camera)
                    .with_screen_list(&mut state.screen_draw_list)
                    .with_render_scale(state.renderer.render_scale())
                    .with_art_style(state.renderer.art_style);
                    if let Some(active) = self.stack.top() {
                        active.draw(&mut draw_ctx);
                    }
                    // Plugins draw over the game, each with a fresh space
                    // and z.
                    draw_ctx.set_space(DrawSpace::World);
                    draw_ctx.set_parallax(1.0, 1.0);
                    draw_ctx.set_z(0);
                    self.plugins.draw(&mut draw_ctx);
                    // A camera set from `draw` holds for this frame's
                    // projection, and for everything drawn after the game.
                    let overrides = draw_ctx.frame_overrides();
                    draw_ctx.set_space(DrawSpace::World);
                    draw_ctx.set_parallax(1.0, 1.0);
                    draw_ctx.set_z(0);
                    restore_camera = overrides.apply(&mut state.renderer.camera);

                    // The level being edited, over the game: tile preview,
                    // grid, entity markers and cursor.
                    #[cfg(feature = "editor")]
                    if let Some(session) = state
                        .game_ctx
                        .resources
                        .get::<amigo_editor::EditorSession>()
                        && session.state.active
                    {
                        draw_editor_overlay(
                            &mut draw_ctx,
                            session,
                            &state.game_ctx,
                            state.renderer.camera.view_rect(),
                        );
                    }
                }

                // Collect particle sprites
                let white_tex = state.renderer.white_texture_id;
                state
                    .game_ctx
                    .particles
                    .collect_sprites(&mut state.sprite_draw_list, white_tex);

                // Debug overlay text. `DebugOverlay::overlay_lines()` had no
                // caller anywhere, so F1-F8 flipped flags that nothing read out:
                // the overlay was invisible however many times you pressed them.
                state.debug.update(
                    dt,
                    state.game_ctx.world.entity_count(),
                    state.renderer.draw_call_count(),
                );
                let mut overlay_lines = state.debug.overlay_lines();
                // F8: the network session, which the debug crate cannot see.
                if state.debug.visible && state.debug.show_network_debug {
                    overlay_lines.extend(
                        net_overlay_lines(&state.game_ctx.net_status())
                            .into_iter()
                            .map(|line| (line, Color::new(0.6, 0.9, 1.0, 1.0))),
                    );
                }
                let show_entity_ids = state.debug.visible && state.debug.show_entity_ids;
                if !overlay_lines.is_empty() || show_entity_ids {
                    let mut draw_ctx = DrawContext::new(
                        &mut state.sprite_draw_list,
                        &state.game_ctx,
                        state.renderer.camera.effective_position(),
                        state.renderer.camera.virtual_width,
                        state.renderer.camera.virtual_height,
                        state.game_ctx.time.alpha,
                        white_tex,
                    )
                    .with_camera(&state.renderer.camera)
                    .with_screen_list(&mut state.screen_draw_list);

                    // The text panel is screen space, so it neither scrolls
                    // with the camera nor goes through post-processing.
                    draw_ctx.in_space(DrawSpace::Screen, |draw| {
                        let (x, mut y) = (4.0, 4.0);
                        let line_height = 9.0;
                        for (text, color) in &overlay_lines {
                            draw.draw_text(text, x, y, *color);
                            y += line_height;
                        }
                    });

                    // F5: entity ids at their positions. This is the one visual
                    // debug layer the engine can draw from its own data — grid,
                    // collision and paths all need tilemap/collision state that
                    // lives in game code, so those flags stay for games to read.
                    if show_entity_ids {
                        let view = draw_ctx.view_rect();
                        for (id, pos) in state.game_ctx.world.positions.iter() {
                            let (px, py) = (pos.0.x.to_num::<f32>(), pos.0.y.to_num::<f32>());
                            if px < view.x
                                || py < view.y
                                || px > view.x + view.w
                                || py > view.y + view.h
                            {
                                continue; // offscreen
                            }
                            draw_ctx.draw_text(&id.index().to_string(), px, py, Color::YELLOW);
                        }
                    }
                }

                // Push sprites to batcher
                for sprite in &state.sprite_draw_list {
                    state.renderer.batcher.push(sprite.clone());
                }

                // UI goes into its own batch, drawn after post-processing in
                // screen space (conventions A.6): the game's screen-space
                // draws first, then the `ctx.ui` widgets, so at equal z the
                // stable sort puts widgets on top. `UiDrawCommand` had no
                // consumer before, so every widget a game built drew nothing.
                state.ui_draw_list.clear();
                crate::ui_bridge::emit_ui_sprites(
                    state.game_ctx.ui.draw_commands(),
                    &state.game_ctx,
                    &mut state.ui_draw_list,
                    white_tex,
                );
                for sprite in state.screen_draw_list.iter().chain(&state.ui_draw_list) {
                    state.renderer.ui_batcher.push(sprite.clone());
                }

                // Glyphs first used this frame, by the game, the overlay or
                // the UI, and textures made this frame go up before the batch
                // is built.
                upload_font_pages(&state.game_ctx.fonts, &mut state.renderer);
                for (id, image) in state.game_ctx.textures().take_pending() {
                    state
                        .renderer
                        .upload_texture(id, &image, amigo_render::SamplerMode::Nearest);
                }

                // Process screenshot requests from API (before render clears batcher)
                #[cfg(feature = "api")]
                if let Some(ref api) = state.api_state {
                    let requests = {
                        let mut s = amigo_api::lock_or_recover(&api.shared_state);
                        s.drain_screenshot_requests()
                    };
                    for req in &requests {
                        let result = state.renderer.capture_screenshot(&req.path);
                        let mut s = amigo_api::lock_or_recover(&api.shared_state);
                        match result {
                            Ok(()) => {
                                s.screenshot_results.push(serde_json::json!({
                                    "ok": true,
                                    "path": req.path,
                                }));
                            }
                            Err(e) => {
                                s.screenshot_results.push(serde_json::json!({
                                    "ok": false,
                                    "error": e,
                                }));
                            }
                        }
                    }
                }

                // (The debug overlay is updated before it is drawn, above.)

                // Render frame
                let _render_span = info_span!("gpu_render").entered();

                #[cfg(feature = "editor")]
                {
                    // Render sprites first, then overlay egui on top
                    match state.renderer.begin_frame() {
                        Ok(frame) => {
                            // Submit sprite pass
                            state
                                .renderer
                                .queue
                                .submit(std::iter::once(frame.encoder.finish()));

                            // Render egui overlay on top
                            let (sw, sh) = state.renderer.window_size();
                            let screen_desc =
                                amigo_render::egui_integration::egui_wgpu::ScreenDescriptor {
                                    size_in_pixels: [sw, sh],
                                    pixels_per_point: state.window.scale_factor() as f32,
                                };
                            let mut editor_action = None;
                            sync_editor_tileset(
                                &mut state.game_ctx,
                                &state.renderer,
                                &mut state.egui,
                                &mut state.editor_tileset,
                            );
                            let mut session = editor_session(&mut state.game_ctx);
                            state.egui.render(
                                &state.renderer.device,
                                &state.renderer.queue,
                                &state.window,
                                &frame.view,
                                screen_desc,
                                |ui| {
                                    if let Some(session) = session.as_deref_mut()
                                        && session.state.active
                                    {
                                        editor_action =
                                            amigo_editor::egui_ui::draw_editor_panels(ui, session);
                                    }
                                },
                            );
                            if let Some(session) = session.as_deref() {
                                sync_editor_theme(
                                    state.egui.context(),
                                    &mut state.editor_theme,
                                    session.ui.theme,
                                );
                            }
                            if let Some(action) = editor_action {
                                run_editor_action(&mut state.game_ctx, action);
                            }

                            state.renderer.queue.present(frame.output);
                            state.renderer.batcher.clear();
                        }
                        Err(e) => recover_from_surface_error(&mut state.renderer, e),
                    }
                }

                #[cfg(not(feature = "editor"))]
                if let Err(e) = state.renderer.render() {
                    recover_from_surface_error(&mut state.renderer, e);
                }

                // Update API snapshot after frame
                #[cfg(feature = "api")]
                if let Some(ref api) = state.api_state {
                    let mut s = amigo_api::lock_or_recover(&api.shared_state);
                    s.snapshot.tick = state.game_ctx.time.tick;
                    s.snapshot.fps = state.debug.fps() as f32;
                    s.snapshot.entity_count = state.game_ctx.world.entity_count();
                    s.snapshot.draw_calls = state.renderer.draw_call_count();
                }

                // Swap camera and lights back so game code sees them next tick,
                // without the position `draw` overrode for this frame.
                state.renderer.camera.position = restore_camera;
                std::mem::swap(&mut state.game_ctx.camera, &mut state.renderer.camera);
                std::mem::swap(&mut state.game_ctx.lighting, &mut state.renderer.lighting);
                #[cfg(feature = "editor")]
                state.game_ctx.lighting.lights.truncate(game_light_count);

                // Publish pause/speed/camera for `engine.status` and `camera.get`.
                // After the swap-back, so the camera reported is the updated one.
                #[cfg(feature = "api")]
                if let Some(ref api) = state.api_state {
                    crate::api_bridge::publish_snapshot(
                        &api.shared_state,
                        &state.game_ctx,
                        &state.api_control,
                    );
                }

                // Mark frame end for Tracy profiler
                amigo_debug::frame_mark();
            }

            _ => {}
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &mut self.state {
            replay::save_on_exit(&mut state.game_ctx);
            net::shutdown(&mut state.game_ctx);
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{load_input_bindings, pending_font_pages};

    // Regression: with the `editor` feature built in, egui claimed Tab (focus
    // navigation) and other keys even while the editor was closed, so the
    // game never saw them.
    #[cfg(feature = "editor")]
    #[test]
    fn a_closed_editor_takes_no_event_from_the_game() {
        use super::egui_takes_event;
        assert!(
            !egui_takes_event(false, true),
            "closed editor, egui claims it"
        );
        assert!(!egui_takes_event(false, false));
        assert!(
            egui_takes_event(true, true),
            "open editor keeps what egui claims"
        );
        assert!(!egui_takes_event(true, false));
    }

    #[cfg(feature = "audio")]
    #[test]
    fn the_audio_config_sets_the_volumes() {
        let mut audio = amigo_audio::AudioManager::new_silent("assets");
        let config = crate::config::AudioConfig {
            master_volume: 0.8,
            sfx_volume: 0.3,
            music_volume: 0.6,
        };
        super::apply_audio_config(&mut audio, &config);
        assert_eq!(audio.bus_volume(amigo_audio::Bus::Sfx), 0.3);
        assert_eq!(audio.bus_volume(amigo_audio::Bus::Music), 0.6);
        assert_eq!(audio.bus_volume(amigo_audio::Bus::Ambient), 1.0);
        assert_eq!(audio.master_volume(), 0.8);
    }
    use crate::context::{DrawContext, GameContext};
    use amigo_core::RenderVec2;
    use amigo_render::TextureId;

    fn mark_all_uploaded(ctx: &GameContext) {
        for atlas in ctx.fonts.all_atlases() {
            for page in atlas.pages().iter_mut() {
                page.mark_uploaded();
            }
        }
    }

    fn draw_text(ctx: &GameContext, text: &str, px: f32) -> Vec<amigo_render::SpriteInstance> {
        let mut sprites = Vec::new();
        let mut draw = DrawContext::new(
            &mut sprites,
            ctx,
            RenderVec2::ZERO,
            320.0,
            180.0,
            0.0,
            TextureId(0),
        );
        let style = amigo_render::TextStyle {
            size_px: Some(px),
            ..Default::default()
        };
        draw.draw_text_ex(text, RenderVec2::ZERO, &style);
        sprites
    }

    #[test]
    fn a_glyph_first_used_in_draw_is_queued_for_upload() {
        let mut ctx = GameContext::new(320.0, 180.0, "assets");
        ctx.fonts
            .load_font(epaint_default_fonts::HACK_REGULAR, 12.0)
            .expect("font");
        mark_all_uploaded(&ctx);
        assert!(pending_font_pages(&ctx.fonts).is_empty());

        let sprites = draw_text(&ctx, "ß", 12.0);
        assert_eq!(sprites.len(), 1);
        let pending = pending_font_pages(&ctx.fonts);
        assert_eq!(pending, vec![sprites[0].texture_id]);
    }

    #[test]
    fn a_page_filled_mid_frame_keeps_earlier_quads_valid() {
        let mut ctx = GameContext::new(320.0, 180.0, "assets");
        ctx.fonts
            .load_font(epaint_default_fonts::HACK_REGULAR, 12.0)
            .expect("font");
        mark_all_uploaded(&ctx);

        let early = draw_text(&ctx, "Ab", 150.0);
        let alphabet: String = ('a'..='z').chain('À'..='ÿ').collect();
        let late = draw_text(&ctx, &alphabet, 150.0);
        let again = draw_text(&ctx, "Ab", 150.0);
        for (a, b) in early.iter().zip(&again) {
            assert_eq!(a.texture_id, b.texture_id);
            assert_eq!(
                (a.uv_x, a.uv_y, a.uv_w, a.uv_h),
                (b.uv_x, b.uv_y, b.uv_w, b.uv_h)
            );
        }
        let pending = pending_font_pages(&ctx.fonts);
        let mut pages: Vec<TextureId> = early.iter().chain(&late).map(|s| s.texture_id).collect();
        pages.dedup();
        assert!(pages.len() >= 2, "the alphabet needed a second page");
        for page in pages {
            assert!(pending.contains(&page), "{page:?} not queued");
        }
    }
    use amigo_input::{ActionBindings, InputBinding};

    fn temp_file(name: &str, contents: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("amigo_input_{name}_{}.ron", std::process::id()));
        std::fs::write(&path, contents).expect("write temp bindings");
        path
    }

    fn defaults() -> ActionBindings {
        let mut bindings = ActionBindings::new();
        bindings.bind_key("jump", "Space");
        bindings
    }

    #[test]
    fn missing_file_keeps_the_builder_defaults() {
        let path = std::env::temp_dir().join("amigo_input_definitely_absent.ron");
        let _ = std::fs::remove_file(&path);
        let bindings = load_input_bindings(Some(defaults()), &path);
        assert_eq!(
            bindings.get_bindings("jump"),
            [InputBinding::Key("Space".to_string())]
        );
        assert!(load_input_bindings(None, &path).bindings.is_empty());
    }

    #[test]
    fn a_bindings_file_replaces_the_defaults() {
        let path = temp_file("override", r#"(bindings: { "jump": [Key("W")] })"#);
        let bindings = load_input_bindings(Some(defaults()), &path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            bindings.get_bindings("jump"),
            [InputBinding::Key("W".to_string())]
        );
    }

    #[test]
    fn a_broken_bindings_file_falls_back_to_the_defaults() {
        let path = temp_file("broken", "(bindings: { jump: Key(W) ");
        let bindings = load_input_bindings(Some(defaults()), &path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            bindings.get_bindings("jump"),
            [InputBinding::Key("Space".to_string())]
        );
    }

    // amigo-theme AC-10: a pick in View ▸ Theme reaches the egui context.
    #[cfg(feature = "editor")]
    #[test]
    fn a_theme_pick_switches_the_egui_context() {
        use amigo_editor::EditorTheme;
        use amigo_render::egui_integration::egui;
        use amigo_render::egui_theme::{self, ThemeMode};

        let ctx = egui::Context::default();
        egui_theme::apply(&ctx, ThemeMode::Dark);
        let mut shown = EditorTheme::Dark;

        super::sync_editor_theme(&ctx, &mut shown, EditorTheme::Light);
        assert_eq!(shown, EditorTheme::Light);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(egui_theme::shows(&ctx, ThemeMode::Light));

        // No new pick: visuals a game set in between stay.
        ctx.set_visuals(egui::Visuals::dark());
        super::sync_editor_theme(&ctx, &mut shown, EditorTheme::Light);
        assert_eq!(ctx.global_style().visuals, egui::Visuals::dark());

        super::sync_editor_theme(&ctx, &mut shown, EditorTheme::Dark);
        assert_eq!(ctx.theme(), egui::Theme::Dark);
        assert!(egui_theme::shows(&ctx, ThemeMode::Dark));
    }
}
