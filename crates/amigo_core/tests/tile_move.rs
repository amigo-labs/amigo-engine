//! Feature spec `docs/specs/tile-box-movement.md`.

use amigo_core::math::Fix;
use amigo_core::tile_move::{BoxMove, GridScalar, box_overlaps_solid, move_box};

const TILE: u32 = 32;

/// A 6 × 6 room: walls all around, one pillar at (3, 3).
fn room(column: i32, row: i32) -> bool {
    !(1..5).contains(&column) || !(1..5).contains(&row) || (column, row) == (3, 3)
}

fn fx(v: f32) -> Fix {
    Fix::from_num(v)
}

#[test]
fn ac01_a_box_overlaps_when_any_cell_in_its_range_is_solid() {
    let half = (10.0_f32, 10.0_f32);
    // Free floor in cell (1, 1).
    assert!(!box_overlaps_solid((48.0, 48.0), half, TILE, room));
    // Left edge at x = 31.5 reaches into the wall column 0.
    assert!(box_overlaps_solid((41.5, 48.0), half, TILE, room));
    // The right edge exactly on the pillar's left edge (x = 96) already counts.
    assert!(box_overlaps_solid((86.0, 112.0), half, TILE, room));
    assert!(!box_overlaps_solid((85.9, 112.0), half, TILE, room));
    // The left edge exactly on a wall's right edge (x = 32) is free.
    assert!(!box_overlaps_solid((42.0, 48.0), half, TILE, room));
}

#[test]
fn ac01_a_box_taller_than_a_tile_is_tested_in_every_row_it_spans() {
    // Only the middle row of a three-row span is solid: corners alone miss it.
    let solid = |column: i32, row: i32| (column, row) == (2, 2);
    assert!(box_overlaps_solid(
        (80.0_f32, 80.0),
        (4.0, 40.0),
        TILE,
        solid
    ));
    assert!(box_overlaps_solid(
        (80.0_f32, 80.0),
        (40.0, 4.0),
        TILE,
        solid
    ));
    assert!(!box_overlaps_solid(
        (48.0_f32, 80.0),
        (4.0, 40.0),
        TILE,
        solid
    ));
}

#[test]
fn ac02_cells_are_floored_also_below_zero_for_both_scalars() {
    for (v, cell) in [
        (0.0, 0),
        (31.5, 0),
        (32.0, 1),
        (-0.5, -1),
        (-32.0, -1),
        (-32.5, -2),
        (95.75, 2),
    ] {
        assert_eq!(v.cell(TILE), cell, "f32 {v}");
        assert_eq!(fx(v).cell(TILE), cell, "Fix {v}");
    }
    // A tile size of 0 counts as 1.
    assert_eq!(5.5_f32.cell(0), 5);
    assert_eq!(fx(-5.5).cell(0), -6);
}

#[test]
fn ac03_ac04_x_moves_first_then_y_at_the_new_x() {
    let half = (10.0_f32, 10.0_f32);
    // Free in both directions.
    assert_eq!(
        move_box((48.0, 48.0), (4.0, 3.0), half, TILE, room),
        BoxMove {
            x: 52.0,
            y: 51.0,
            blocked_x: false,
            blocked_y: false
        }
    );
    // Against the left wall: x stays, y moves.
    assert_eq!(
        move_box((43.0, 48.0), (-4.0, 3.0), half, TILE, room),
        BoxMove {
            x: 43.0,
            y: 51.0,
            blocked_x: true,
            blocked_y: false
        }
    );
    // Against the top wall: x moves, y stays.
    assert_eq!(
        move_box((48.0, 43.0), (4.0, -4.0), half, TILE, room),
        BoxMove {
            x: 52.0,
            y: 43.0,
            blocked_x: false,
            blocked_y: true
        }
    );
    // y is tested at the x that resulted: the box starts left of the pillar's
    // column and above its row. Only after x moved does y run into it.
    let m = move_box((84.0, 80.0), (20.0, 8.0), half, TILE, room);
    assert_eq!((m.x, m.y), (104.0, 80.0));
    assert!(!m.blocked_x && m.blocked_y);
}

#[test]
fn ac05_a_diagonal_move_into_an_inner_corner_moves_along_x_only() {
    // The pillar (3, 3) spans 96..128. A box at (84, 84) with half 10 touches
    // neither side. Moving (+3, +3): x alone is free (right edge 97 > 96 but
    // rows 74..94 are above the pillar), y alone is free (columns 74..94 are
    // left of it), both together overlap.
    let (pos, half, delta) = ((84.0_f32, 84.0_f32), (10.0, 10.0), (3.0, 3.0));
    assert!(!box_overlaps_solid(
        (pos.0 + delta.0, pos.1),
        half,
        TILE,
        room
    ));
    assert!(!box_overlaps_solid(
        (pos.0, pos.1 + delta.1),
        half,
        TILE,
        room
    ));
    assert!(box_overlaps_solid(
        (pos.0 + delta.0, pos.1 + delta.1),
        half,
        TILE,
        room
    ));
    let m = move_box(pos, delta, half, TILE, room);
    assert_eq!((m.x, m.y), (87.0, 84.0));
    assert!(!m.blocked_x && m.blocked_y);
    assert!(!box_overlaps_solid((m.x, m.y), half, TILE, room));
}

#[test]
fn ac06_fix_and_f32_agree_on_exactly_representable_values() {
    let half = (10.0_f32, 10.0_f32);
    let half_fix = (fx(10.0), fx(10.0));
    let mut pos = (48.0_f32, 48.0_f32);
    let mut pos_fix = (fx(48.0), fx(48.0));
    // A walk that hits walls, the pillar and corners; steps are multiples of 1/4.
    let steps = [
        (2.75, 0.0),
        (2.75, 1.5),
        (0.0, 3.25),
        (-1.25, 3.25),
        (4.0, -2.5),
        (-6.0, -6.0),
    ];
    for i in 0..400 {
        let (dx, dy) = steps[i % steps.len()];
        let m = move_box(pos, (dx, dy), half, TILE, room);
        let f = move_box(pos_fix, (fx(dx), fx(dy)), half_fix, TILE, room);
        assert_eq!((fx(m.x), fx(m.y)), (f.x, f.y), "step {i}");
        assert_eq!((m.blocked_x, m.blocked_y), (f.blocked_x, f.blocked_y));
        pos = (m.x, m.y);
        pos_fix = (f.x, f.y);
        assert!(!box_overlaps_solid(pos, half, TILE, room));
    }
    assert_ne!(pos, (48.0, 48.0), "the walk went somewhere");
}

#[test]
fn a_box_that_starts_inside_can_leave_along_a_free_axis() {
    // Overlapping the left wall; moving right frees it.
    let half = (10.0_f32, 10.0_f32);
    let m = move_box((38.0, 48.0), (6.0, 0.0), half, TILE, room);
    assert_eq!((m.x, m.blocked_x), (44.0, false));
    // Zero delta where it overlaps: both axes report blocked, nothing moves.
    let m = move_box((38.0, 48.0), (0.0, 0.0), half, TILE, room);
    assert_eq!(
        (m.x, m.y, m.blocked_x, m.blocked_y),
        (38.0, 48.0, true, true)
    );
}

/// AC-08. Debug builds are several times slower; the limit is for release.
#[test]
fn ac08_a_hundred_thousand_moves_are_fast() {
    let solid = |column: i32, row: i32| {
        !(1..63).contains(&column) || !(1..63).contains(&row) || (column * 7 + row * 13) % 11 == 0
    };
    let half = (fx(10.0), fx(10.0));
    let mut pos = (fx(48.0), fx(48.0));
    let start = std::time::Instant::now();
    let mut blocked = 0u32;
    for i in 0..100_000u32 {
        // Drifts right and down, so the box keeps running into pillars.
        let delta = (fx(((i % 7) as f32) - 2.0), fx(((i % 5) as f32) - 1.0));
        let m = move_box(pos, delta, half, TILE, solid);
        blocked += u32::from(m.blocked_x) + u32::from(m.blocked_y);
        pos = (m.x, m.y);
    }
    let elapsed = start.elapsed();
    assert!(blocked > 0);
    let limit_ms = if cfg!(debug_assertions) { 1000 } else { 50 };
    assert!(
        elapsed.as_millis() < limit_ms,
        "{elapsed:?} for 100 000 moves"
    );
}
