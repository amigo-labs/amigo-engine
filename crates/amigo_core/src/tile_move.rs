//! Moving an axis-aligned box through a grid of solid and free tiles.
//!
//! The grid is whatever the caller says it is: a rule `solid(column, row)`,
//! so a game can read one layer, several, or a door that opens. Coordinates
//! are generic over [`GridScalar`], implemented for [`Fix`] (simulation,
//! ADR-0001) and for `f32` (games that do not need determinism). Nothing here
//! keeps state or allocates.
//!
//! A move is tested at its end position only, x before y. An axis that would
//! end overlapping a solid cell does not move at all: there is no sliding to
//! the contact point and no sweep, so a body faster than a tile per call has
//! to be stepped in smaller deltas.
//!
//! ```
//! use amigo_core::tile_move::move_box;
//!
//! // A wall in column 3; the box is 20 × 20 around its centre.
//! let solid = |column: i32, _row: i32| column == 3;
//! let moved = move_box((80.0_f32, 48.0), (10.0, 4.0), (10.0, 10.0), 32, solid);
//! assert_eq!((moved.x, moved.y), (80.0, 52.0));
//! assert!(moved.blocked_x && !moved.blocked_y);
//! ```

use crate::math::Fix;
use std::ops::{Add, Sub};

/// A coordinate type a tile grid can be addressed with.
pub trait GridScalar: Copy + PartialOrd + Add<Output = Self> + Sub<Output = Self> {
    /// Index of the tile this coordinate falls into, floored: with a tile
    /// size of 32, `-0.5` is in cell `-1` and `32.0` in cell `1`. A tile size
    /// of 0 counts as 1.
    fn cell(self, tile_size: u32) -> i32;
}

impl GridScalar for f32 {
    fn cell(self, tile_size: u32) -> i32 {
        (self / tile_size.max(1) as f32).floor() as i32
    }
}

impl GridScalar for Fix {
    fn cell(self, tile_size: u32) -> i32 {
        // On the raw bits, so no fixed-point division rounds a tile edge.
        let tile = i64::from(tile_size.max(1)) << Fix::FRAC_NBITS;
        i64::from(self.to_bits()).div_euclid(tile) as i32
    }
}

/// Where a box ended after [`move_box`], and which axes were stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxMove<S> {
    /// Centre of the box after the move.
    pub x: S,
    /// Centre of the box after the move.
    pub y: S,
    /// The move along x would have ended in a solid cell and was not made.
    pub blocked_x: bool,
    /// The move along y would have ended in a solid cell and was not made.
    pub blocked_y: bool,
}

/// Whether the box around `center` with the half extents `half` overlaps a
/// solid cell.
///
/// Every cell from the one holding the top-left corner to the one holding
/// the bottom-right corner is tested, so a box larger than a tile is covered
/// too. A corner exactly on a tile edge belongs to the tile that starts
/// there: a box whose right edge is at `x = 96` already touches column 3 of a
/// 32-pixel grid.
pub fn box_overlaps_solid<S: GridScalar>(
    center: (S, S),
    half: (S, S),
    tile_size: u32,
    solid: impl Fn(i32, i32) -> bool,
) -> bool {
    let columns = (center.0 - half.0).cell(tile_size)..=(center.0 + half.0).cell(tile_size);
    let rows = (center.1 - half.1).cell(tile_size)..=(center.1 + half.1).cell(tile_size);
    rows.into_iter()
        .any(|row| columns.clone().any(|column| solid(column, row)))
}

/// Moves the box around `center` by `delta`: first along x, then along y from
/// the x that resulted. An axis whose move would overlap a solid cell keeps
/// its coordinate and is reported as blocked.
pub fn move_box<S: GridScalar>(
    center: (S, S),
    delta: (S, S),
    half: (S, S),
    tile_size: u32,
    solid: impl Fn(i32, i32) -> bool,
) -> BoxMove<S> {
    let wanted_x = center.0 + delta.0;
    let blocked_x = box_overlaps_solid((wanted_x, center.1), half, tile_size, &solid);
    let x = if blocked_x { center.0 } else { wanted_x };
    let wanted_y = center.1 + delta.1;
    let blocked_y = box_overlaps_solid((x, wanted_y), half, tile_size, &solid);
    let y = if blocked_y { center.1 } else { wanted_y };
    BoxMove {
        x,
        y,
        blocked_x,
        blocked_y,
    }
}
