//! Reading `.amigo` levels from game code, and the reload event.

use amigo_engine::prelude::*;

fn assets_with_level(name: &str, contents: &str) -> std::path::PathBuf {
    let assets = std::env::temp_dir().join(format!("amigo_levels_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&assets);
    std::fs::create_dir_all(assets.join("levels")).unwrap();
    std::fs::write(
        assets.join("levels").join(format!("{name}.amigo")),
        contents,
    )
    .unwrap();
    assets
}

/// What `amigo new` and the editor write: no per-layer size, no zones.
#[test]
fn games_load_the_levels_the_editor_writes() {
    let mut level = amigo_core::level::AmigoLevel::new("Level 1", 3, 2, 16);
    level.layers[0].tiles = vec![1, 0, 1, 0, 0, 1];
    level.entities.push(amigo_core::level::EntityPlacement {
        entity_type: "player_spawn".into(),
        x: 16.0,
        y: 0.0,
        properties: Default::default(),
    });
    let text = ron::ser::to_string_pretty(&level, ron::ser::PrettyConfig::default()).unwrap();
    let assets = assets_with_level("level_01", &text);

    let ctx = GameContext::new(320.0, 180.0, assets.to_str().unwrap());
    let loaded: LoadedLevel = ctx.load_level("level_01").expect("level loads");
    assert_eq!(loaded.tile_at_layer("ground", 2, 1), 1);
    assert_eq!(loaded.find_entity("player_spawn").map(|e| e.x), Some(16.0));
    let tiles = TileLayer::from_level(&loaded.layers[0]);
    assert_eq!(tiles.get(0, 0), TileId(1));

    let err = ctx.load_level("level_99").unwrap_err();
    assert!(err.contains("level_99.amigo"), "{err}");
}

#[test]
fn level_reloaded_is_a_registered_event() {
    let mut ctx = GameContext::new(320.0, 180.0, "assets");
    ctx.events.emit(LevelReloaded {
        name: "level_01".into(),
        path: "assets/levels/level_01.amigo".into(),
    });
    assert!(!ctx.level_reloaded("level_01"), "readable after the flush");
    ctx.events.flush();
    assert!(ctx.level_reloaded("level_01"));
    ctx.events.flush();
    assert!(!ctx.level_reloaded("level_01"), "one tick only");
}

/// Feature spec `docs/specs/tile-box-movement.md`, AC-07: a game moves a box
/// through a loaded level's solid layer with what the prelude offers.
#[test]
fn a_box_moves_through_a_loaded_levels_collision_layer() {
    let level = amigo_engine::amigo_core::level_loader::load_level_from_str(
        r#"(name: "room", width: 4, height: 3, tile_size: 16,
            layers: [(name: "walls", tiles: [1,1,1,1, 1,0,0,1, 1,1,1,1], visible: true)],
            entities: [])"#,
    )
    .expect("level parses");
    let walls = level.collision_from_layer("walls");
    let width = level.width as i32;
    let solid = |column: i32, row: i32| {
        column < 0
            || row < 0
            || column >= width
            || walls
                .get((row * width + column) as usize)
                .copied()
                .unwrap_or(true)
    };
    let half = (4.0_f32, 4.0_f32);
    assert!(!box_overlaps_solid(
        (24.0, 24.0),
        half,
        level.tile_size,
        solid
    ));
    // Two free cells wide: 12 pixels to the right fit, 12 more do not.
    let step: BoxMove<f32> = move_box((24.0, 24.0), (12.0, 0.0), half, level.tile_size, solid);
    assert_eq!((step.x, step.blocked_x), (36.0, false));
    let step = move_box(
        (step.x, step.y),
        (12.0, -12.0),
        half,
        level.tile_size,
        solid,
    );
    assert_eq!((step.x, step.y), (36.0, 24.0));
    assert!(step.blocked_x && step.blocked_y);
    // The same with simulation coordinates.
    let fix = |v: i32| Fix::from_num(v);
    let step = move_box(
        (fix(24), fix(24)),
        (fix(12), fix(0)),
        (fix(4), fix(4)),
        level.tile_size,
        solid,
    );
    assert_eq!(step.x, fix(36));
    assert_eq!(fix(36).cell(level.tile_size), 2);
}
