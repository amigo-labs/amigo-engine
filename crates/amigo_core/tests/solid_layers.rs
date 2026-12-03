//! Feature spec `docs/specs/solid-layers.md`.

use amigo_core::level::{AmigoLevel, LayerData, level_from_str, save_level};
use amigo_core::level_loader::{LoadedLevel, load_level_from_str};
use amigo_core::tile_move::move_box;

/// 4 × 3: a floor everywhere, a wall ring with a gap at (3, 1), a rug at (1, 1).
const LEVEL: &str = r#"(
    name: "room", width: 4, height: 3, tile_size: 16,
    layers: [
        (name: "floor", tiles: [1,1,1,1, 1,1,1,1, 1,1,1,1]),
        (name: "walls", tiles: [2,2,2,2, 2,0,0,0, 2,2,2,2], solid: true),
        (name: "rug",   tiles: [0,0,0,0, 0,3,0,0, 0,0,0,0], solid: false),
    ],
)"#;

fn level() -> LoadedLevel {
    load_level_from_str(LEVEL).expect("level parses")
}

#[test]
fn ac01_the_flag_is_read_and_defaults_to_not_solid() {
    let l = level();
    let flags: Vec<(&str, bool)> = l
        .layers
        .iter()
        .map(|l| (l.name.as_str(), l.solid))
        .collect();
    assert_eq!(flags, [("floor", false), ("walls", true), ("rug", false)]);
    let doc = level_from_str(LEVEL).expect("level parses");
    let flags: Vec<bool> = doc.layers.iter().map(|l| l.solid).collect();
    assert_eq!(flags, [false, true, false]);
}

#[test]
fn ac02_only_solid_layers_write_the_field() {
    let dir = std::env::temp_dir().join(format!("amigo_solid_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("room.amigo");
    let mut doc = AmigoLevel::new("room", 2, 1, 16);
    doc.layers.push(LayerData {
        name: "walls".into(),
        tiles: vec![1, 0],
        visible: true,
        solid: true,
    });
    save_level(&path, &doc).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("solid").count(), 1, "{text}");
    assert!(text.contains("solid: true"), "{text}");
    let back = level_from_str(&text).unwrap();
    assert_eq!(back.layers, doc.layers);

    // Without a solid layer the file has no trace of the field.
    doc.layers[1].solid = false;
    save_level(&path, &doc).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("solid"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ac03_a_cell_is_solid_outside_the_level_or_under_a_solid_layers_tile() {
    let mut l = level();
    // The wall ring.
    assert!(l.is_solid(0, 0) && l.is_solid(3, 0) && l.is_solid(0, 1) && l.is_solid(2, 2));
    // Free floor, the gap, and the rug (a tile on a layer that is not solid).
    assert!(!l.is_solid(2, 1));
    assert!(!l.is_solid(3, 1));
    assert!(!l.is_solid(1, 1));
    // Outside.
    for (c, r) in [(-1, 1), (4, 1), (1, -1), (1, 3), (i32::MIN, i32::MAX)] {
        assert!(l.is_solid(c, r), "({c},{r})");
    }
    // A hidden solid layer still blocks.
    l.layers[1].visible = false;
    assert!(l.is_solid(0, 0));
    // The floor becomes solid too: now everything is.
    l.layers[0].solid = true;
    assert!(l.is_solid(2, 1));
}

#[test]
fn ac04_the_grid_matches_is_solid_and_reports_whether_any_layer_is_flagged() {
    let mut l = level();
    assert!(l.has_solid_layers());
    let grid = l.solid_grid();
    assert_eq!(
        grid,
        [
            true, true, true, true, //
            true, false, false, false, //
            true, true, true, true,
        ]
    );
    for (i, &solid) in grid.iter().enumerate() {
        assert_eq!(solid, l.is_solid(i as i32 % 4, i as i32 / 4));
    }
    l.layers[1].solid = false;
    assert!(!l.has_solid_layers());
    assert_eq!(l.solid_grid(), vec![false; 12]);
    assert!(!l.is_solid(0, 0), "nothing inside is solid");
    assert!(l.is_solid(-1, 0), "outside still is");
}

#[test]
fn ac05_a_box_moves_through_the_level_and_stops_at_solid_tiles_only() {
    let l = level();
    let solid = |c: i32, r: i32| l.is_solid(c, r);
    let half = (4.0_f32, 4.0_f32);
    // From the rug cell to the right, across the floor, into the gap.
    let m = move_box((24.0, 24.0), (28.0, 0.0), half, l.tile_size, solid);
    assert_eq!((m.x, m.blocked_x), (52.0, false));
    // Through the gap the level ends: blocked by the outside.
    let m = move_box((m.x, m.y), (12.0, 0.0), half, l.tile_size, solid);
    assert!(m.blocked_x);
    // Up into the wall ring: blocked.
    let m = move_box((24.0, 24.0), (0.0, -8.0), half, l.tile_size, solid);
    assert!(m.blocked_y);
}

#[test]
fn a_solid_layer_smaller_than_the_level_is_free_outside_its_own_grid() {
    let mut l = level();
    l.layers[1].width = 2;
    l.layers[1].height = 1;
    l.layers[1].tiles = vec![1, 1];
    assert!(l.is_solid(0, 0) && l.is_solid(1, 0));
    assert!(!l.is_solid(2, 0) && !l.is_solid(0, 1));
}
