//! Pure hit-testing and edge-scroll geometry for timeline text selection.

use std::fmt;

use super::{
    EDGE_SCROLL_MAX_OUTSIDE_PX, EDGE_SCROLL_MAX_STEP_PX, EDGE_SCROLL_MIN_STEP_PX, EDGE_SCROLL_SCALE,
};

/// Describes the painted bounds of one selectable block or inline piece.
#[derive(Clone, PartialEq)]
pub struct PaintedBlockRect {
    pub row_id: String,
    pub row_order: usize,
    pub block_index: usize,
    pub piece_offset: usize,
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

impl fmt::Debug for PaintedBlockRect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PaintedBlockRect")
            .field("row_id", &self.row_id)
            .field("row_order", &self.row_order)
            .field("block_index", &self.block_index)
            .field("piece_offset", &self.piece_offset)
            .field("top", &self.top)
            .field("bottom", &self.bottom)
            .field("left", &self.left)
            .field("right", &self.right)
            .finish()
    }
}

/// Tells where the pointer landed relative to a matched block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitBlockSide {
    Before,
    Inside,
    After,
}

/// Names the block chosen by pointer hit testing.
#[derive(Clone, PartialEq, Eq)]
pub struct BlockHit {
    pub row_id: String,
    pub block_index: usize,
    pub piece_offset: usize,
    pub side: HitBlockSide,
}

impl fmt::Debug for BlockHit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlockHit")
            .field("row_id", &self.row_id)
            .field("block_index", &self.block_index)
            .field("piece_offset", &self.piece_offset)
            .field("side", &self.side)
            .finish()
    }
}

/// Maps a pointer position to the nearest painted block.
pub fn hit_test_blocks(
    rects: &[PaintedBlockRect],
    pointer_x: f32,
    pointer_y: f32,
) -> Option<BlockHit> {
    let first_raw = rects.first()?;
    let mut ordered: Vec<&PaintedBlockRect> = rects.iter().collect();
    ordered.sort_by_key(|rect| (rect.row_order, rect.block_index, rect.piece_offset));

    if let Some(hit) = match_vertical_band(&ordered, pointer_x, pointer_y) {
        return Some(hit);
    }

    let min_top = rects
        .iter()
        .fold(first_raw.top, |acc, rect| acc.min(rect.top));
    let max_bottom = rects
        .iter()
        .fold(first_raw.bottom, |acc, rect| acc.max(rect.bottom));

    if pointer_y < min_top {
        return ordered
            .first()
            .map(|rect| make_hit(rect, HitBlockSide::Before));
    }
    if pointer_y > max_bottom {
        return ordered
            .last()
            .map(|rect| make_hit(rect, HitBlockSide::After));
    }

    let gap_match = ordered
        .iter()
        .rev()
        .find(|rect| rect.bottom <= pointer_y)
        .copied();
    match gap_match {
        Some(rect) => Some(make_hit(rect, HitBlockSide::After)),
        None => ordered
            .first()
            .map(|rect| make_hit(rect, HitBlockSide::Before)),
    }
}

/// Computes the vertical edge scroll step while dragging outside the viewport.
pub fn edge_scroll_delta(pointer_y: f32, viewport_top: f32, viewport_bottom: f32) -> f32 {
    if viewport_bottom <= viewport_top || !pointer_y.is_finite() {
        return 0.0;
    }
    if pointer_y < viewport_top {
        let outside = (viewport_top - pointer_y).min(EDGE_SCROLL_MAX_OUTSIDE_PX);
        let step =
            (EDGE_SCROLL_MIN_STEP_PX + outside * EDGE_SCROLL_SCALE).min(EDGE_SCROLL_MAX_STEP_PX);
        -step
    } else if pointer_y > viewport_bottom {
        let outside = (pointer_y - viewport_bottom).min(EDGE_SCROLL_MAX_OUTSIDE_PX);
        (EDGE_SCROLL_MIN_STEP_PX + outside * EDGE_SCROLL_SCALE).min(EDGE_SCROLL_MAX_STEP_PX)
    } else {
        0.0
    }
}

fn horizontal_distance(rect: &PaintedBlockRect, pointer_x: f32) -> f32 {
    if pointer_x < rect.left {
        rect.left - pointer_x
    } else if pointer_x > rect.right {
        pointer_x - rect.right
    } else {
        0.0
    }
}

fn match_vertical_band(
    ordered: &[&PaintedBlockRect],
    pointer_x: f32,
    pointer_y: f32,
) -> Option<BlockHit> {
    let vertical_matches: Vec<&PaintedBlockRect> = ordered
        .iter()
        .copied()
        .filter(|rect| pointer_y >= rect.top && pointer_y <= rect.bottom)
        .collect();
    if let Some(exact) = vertical_matches
        .iter()
        .copied()
        .find(|rect| pointer_x >= rect.left && pointer_x <= rect.right)
    {
        return Some(make_hit(exact, HitBlockSide::Inside));
    }
    vertical_matches
        .into_iter()
        .min_by(|a, b| {
            horizontal_distance(a, pointer_x).total_cmp(&horizontal_distance(b, pointer_x))
        })
        .map(|rect| make_hit(rect, HitBlockSide::Inside))
}

fn make_hit(rect: &PaintedBlockRect, side: HitBlockSide) -> BlockHit {
    BlockHit {
        row_id: rect.row_id.clone(),
        block_index: rect.block_index,
        piece_offset: rect.piece_offset,
        side,
    }
}
