//! Unit tests and sim4-style variable-height simulations for timeline_scroll_model.

use super::*;
use crate::theme::SCROLL_THUMB_MIN_HEIGHT;

const PART: f32 = 500.0;
const OVERDRAW: f32 = 48.0;
const TRACK_STEPS: usize = 440;
const PAGE_STEP_PX: f32 = 450.0;
const PAGE_SHARE_TOLERANCE_PX: f32 = 10.0;

struct SimList {
    heights: Vec<f32>,
    prefix: Vec<f32>,
    table: RowHeightTable,
    y: f32,
}

impl SimList {
    fn new(heights: Vec<f32>) -> Self {
        let mut prefix = Vec::with_capacity(heights.len() + 1);
        prefix.push(0.0);
        for &h in &heights {
            prefix.push(prefix.last().copied().unwrap_or(0.0) + h);
        }
        let mut table = RowHeightTable::new();
        table.sync_ids((0..heights.len()).map(|i| format!("r{i}")).collect());
        let mut sim = Self {
            heights,
            prefix,
            table,
            y: 0.0,
        };
        sim.see();
        sim
    }

    fn max_y(&self) -> f32 {
        (self.prefix.last().copied().unwrap_or(0.0) - PART).max(0.0)
    }

    fn see(&mut self) {
        let start = self
            .prefix
            .partition_point(|&v| v <= (self.y - OVERDRAW).max(0.0))
            .saturating_sub(1);
        let mut i = start;
        while let (Some(&top), Some(&height)) = (self.prefix.get(i), self.heights.get(i)) {
            if top >= self.y + PART + OVERDRAW {
                break;
            }
            self.table.record_height(i, height);
            i += 1;
        }
    }

    fn go(&mut self, next_y: f32) {
        self.y = next_y.clamp(0.0, self.max_y());
        self.see();
    }

    fn place(&self) -> BarPlace {
        let n = self.heights.len();
        let top_ix = self
            .prefix
            .partition_point(|&v| v <= self.y)
            .saturating_sub(1)
            .min(n.saturating_sub(1));
        let top_prefix = self.prefix.get(top_ix).copied().unwrap_or(0.0);
        let offset = (self.y - top_prefix).max(0.0);
        let at_end = self.y >= self.max_y() - ROW_END_PIXEL_EPSILON;
        self.table.bar_place(
            PART,
            top_ix,
            offset,
            self.heights.get(top_ix).copied(),
            at_end,
        )
    }

    fn apply(&mut self, target: TimelineDragTarget, drag: &mut TimelineDragModel) {
        match target {
            TimelineDragTarget::Start => self.go(0.0),
            TimelineDragTarget::End => self.go(self.max_y()),
            TimelineDragTarget::Offset {
                item_ix,
                offset_in_item,
            } => {
                let ix = item_ix.min(self.heights.len().saturating_sub(1));
                let row_top = self.prefix.get(ix).copied().unwrap_or(0.0);
                let row_h = self.heights.get(ix).copied().unwrap_or(0.0);
                self.go(row_top + offset_in_item.min(row_h));
                if let Some((row, part)) = drag.take_pending_correction()
                    && let Some(real_h) = self.table.known_height(row)
                {
                    let c_top = self.prefix.get(row).copied().unwrap_or(0.0);
                    let c_h = self.heights.get(row).copied().unwrap_or(0.0);
                    self.go(c_top + (part * real_h).min(c_h));
                }
            }
        }
    }
}

fn mixed_heights(count: usize, choices: &[f32]) -> Vec<f32> {
    let mut seed = 1_u64;
    (0..count)
        .map(|_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let idx = ((seed >> 33) as usize) % choices.len().max(1);
            choices.get(idx).copied().unwrap_or(50.0)
        })
        .collect()
}

fn sweep_drag(heights: Vec<f32>, from_end: bool) -> (f32, usize) {
    let mut sim = SimList::new(heights);
    if from_end {
        sim.go(sim.max_y());
    }
    let start_place = sim.place();
    let thumb = scroll_bar_model::thumb(
        start_place.part_height,
        start_place.content_height,
        start_place.offset,
    )
    .expect("thumb");
    let grab_y = thumb.top + thumb.height / 2.0;
    let travel = (PART - thumb.height).max(0.0);
    let mut drag =
        TimelineDragModel::begin_thumb_grab(&sim.table, start_place, grab_y).expect("grab");
    let mut prev_y = sim.y;
    let mut max_back = 0.0_f32;
    let mut seen = vec![false; sim.heights.len()];
    let dir = if from_end { -1.0 } else { 1.0 };
    for step in 0..=TRACK_STEPS {
        let frac = if from_end {
            (TRACK_STEPS - step) as f32 / TRACK_STEPS as f32
        } else {
            step as f32 / TRACK_STEPS as f32
        };
        let pointer_y = frac * travel + thumb.height / 2.0;
        if let Some((target, _)) = drag.move_pointer(pointer_y, &sim.table) {
            sim.apply(target, &mut drag);
        }
        let delta = (sim.y - prev_y) * dir;
        if delta < 0.0 {
            max_back = max_back.max(-delta);
        }
        prev_y = sim.y;
        let first = sim
            .prefix
            .partition_point(|&v| v <= sim.y)
            .saturating_sub(1);
        let mut ix = first;
        while let (Some(&top), Some(flag)) = (sim.prefix.get(ix), seen.get_mut(ix)) {
            if top >= sim.y + PART {
                break;
            }
            *flag = true;
            ix += 1;
        }
    }
    (max_back, seen.into_iter().filter(|&v| v).count())
}

#[test]
fn table_remembers_prunes_hides_fit_rows_and_shows_single_giant_row() {
    let mut table = RowHeightTable::new();
    table.sync_ids(vec!["a".into(), "b".into()]);
    table.record_height(0, 60.0);
    table.record_height(1, 60.0);
    let fit = table.bar_place(PART, 0, 0.0, Some(60.0), true);
    assert_eq!(fit.total, 0.0);
    assert!(scroll_bar_model::thumb(fit.part_height, fit.content_height, fit.offset).is_none());

    table.sync_ids(vec!["fill".into(), "zero".into()]);
    table.record_height(0, PART);
    table.record_height(1, 0.0);
    let zero_tail = table.bar_place(PART, 0, 0.0, Some(PART), true);
    assert_eq!(zero_tail.total, 0.0);

    table.sync_ids(vec!["giant".into()]);
    table.record_height(0, 10_000.0);
    let giant_end = table.bar_place(PART, 1, 0.0, None, true);
    assert_eq!(giant_end.fraction, 1.0);
    let thumb = scroll_bar_model::thumb(
        giant_end.part_height,
        giant_end.content_height,
        giant_end.offset,
    )
    .expect("giant thumb");
    assert!(thumb.height >= SCROLL_THUMB_MIN_HEIGHT);
    assert!((thumb.top + thumb.height - PART).abs() < 0.01);
}

#[test]
fn sim4_lists_drag_monotonically_and_reach_rows() {
    let mut nine_short_giant = vec![50.0; 9];
    nine_short_giant.push(10_000.0);
    let mut giant_nine_short = vec![10_000.0];
    giant_nine_short.extend(vec![50.0; 9]);
    let mut twenty_ten = vec![25.0; 20];
    twenty_ten.extend(vec![400.0; 10]);
    let mut hundred_giant = mixed_heights(100, &[30.0, 60.0, 400.0]);
    hundred_giant.push(10_000.0);
    hundred_giant.extend(mixed_heights(100, &[30.0, 60.0, 400.0]));

    // At y = 0 on 20x25+10x400, frozen total is 785.714 px < prefix[21] (900 px),
    // so w < 1 stays in rows 0..=20 (seeing 0..=21) and w = 1 jumps to 28..=29: 24/30 (80%),
    // matching sim4.py. From end, all 30/30 (100%) are reached.
    let cases: [(&str, Vec<f32>, usize, usize); 10] = [
        ("240 even", vec![50.0; 240], 90, 90),
        ("9x50+1x10000", nine_short_giant, 90, 90),
        ("10000+9x50", giant_nine_short, 90, 90),
        ("20x25+10x400", twenty_ten, 80, 90),
        ("3 rows 1 giant", vec![60.0, 10_000.0, 60.0], 90, 90),
        ("2 giants", vec![10_000.0, 10_000.0], 90, 90),
        ("10x60", vec![60.0; 10], 90, 90),
        (
            "300 mixed",
            mixed_heights(300, &[30.0, 60.0, 120.0, 400.0, 3_000.0]),
            0,
            0,
        ),
        ("100+giant+100", hundred_giant, 90, 90),
        (
            "10k mixed",
            mixed_heights(10_000, &[30.0, 60.0, 120.0, 400.0]),
            0,
            0,
        ),
    ];
    for (name, heights, min_top_pct, min_end_pct) in cases {
        let count = heights.len();
        for (from_end, min_pct) in [(false, min_top_pct), (true, min_end_pct)] {
            let (max_back, seen) = sweep_drag(heights.clone(), from_end);
            assert!(
                max_back <= PART * 2.0,
                "{name} from_end={from_end}: large backward jump {max_back}"
            );
            if min_pct > 0 {
                assert!(
                    seen * 100 >= count * min_pct,
                    "{name} from_end={from_end}: saw {seen}/{count}"
                );
            }
        }
    }
}

#[test]
fn pageup_from_end_moves_thumb_by_share_in_240_and_10k_lists() {
    for (name, heights) in [
        ("240 even", vec![50.0; 240]),
        (
            "10k mixed",
            mixed_heights(10_000, &[30.0, 60.0, 120.0, 400.0]),
        ),
    ] {
        let mut sim = SimList::new(heights);
        sim.go(sim.max_y());
        let f0 = sim.place().fraction;
        sim.go(sim.y - PAGE_STEP_PX);
        let f1 = sim.place().fraction;
        let moved_track = (f0 - f1) * TRACK_STEPS as f32;
        let true_track = PAGE_STEP_PX / sim.max_y() * TRACK_STEPS as f32;
        assert!(
            (moved_track - true_track).abs() <= PAGE_SHARE_TOLERANCE_PX,
            "{name}: moved_track={moved_track}, true_track={true_track}"
        );
    }
}

#[test]
fn reanchor_and_pending_scroll_rules_stay_exact() {
    let mut sim = SimList::new(vec![50.0; 240]);
    sim.go(sim.max_y() / 2.0);
    let place = sim.place();
    let thumb = scroll_bar_model::thumb(place.part_height, place.content_height, place.offset)
        .expect("thumb");
    let mut drag =
        TimelineDragModel::begin_thumb_grab(&sim.table, place, thumb.top + thumb.height / 2.0)
            .expect("grab");
    let thumb_before = drag.thumb();
    sim.table
        .sync_ids((0..260).map(|i| format!("r{i}")).collect());
    drag.reanchor(&sim.table, sim.place());
    assert_eq!(drag.thumb(), thumb_before);

    assert!(pending_scroll_for_kind(PersonScrollKind::MovedUp, true).stop_follow_now);
    assert!(!pending_scroll_for_kind(PersonScrollKind::MovedUp, false).stop_follow_now);
    assert!(pending_scroll_for_kind(PersonScrollKind::MovedUp, false).decide_follow);
    assert!(!pending_scroll_for_kind(PersonScrollKind::AtEnd, false).decide_follow);
    assert!(pending_scroll_for_kind(PersonScrollKind::MovedDown, false).decide_follow);
    assert!(!pending_scroll_for_kind(PersonScrollKind::AtEnd, false).check_older_history);
    assert!(!pending_scroll_for_kind(PersonScrollKind::MovedDown, false).check_older_history);

    let observe = PendingPersonScroll::observe_top_only();
    assert!(!observe.decide_follow);
    assert!(!observe.stop_follow_now);
    assert!(!observe.check_older_history);
}

// Removing the directional guard (`!moved_down` / `moved_down`) on `TIMELINE_DRAG_END_EPSILON`
// in `timeline_scroll_model.rs::target_for_thumb_top` makes this test fail.
#[test]
fn reanchor_at_track_ends_does_not_snap_backward_on_small_move() {
    let mut sim = SimList::new(vec![50.0; 100]);
    sim.go(0.0);
    let mut drag =
        TimelineDragModel::begin_thumb_grab(&sim.table, sim.place(), 10.0).expect("grab at top");
    sim.go(1_000.0);
    drag.reanchor(&sim.table, sim.place());
    let (target_down, moved_down) = drag
        .move_pointer(10.3, &sim.table)
        .expect("small move down off w0=0");
    assert!(moved_down);
    assert!(
        matches!(target_down, TimelineDragTarget::Offset { item_ix, .. } if item_ix > 0),
        "small move down off reanchored w0=0 snapped backward to Start: {target_down:?}"
    );

    let mut end_sim = SimList::new(vec![50.0; 100]);
    end_sim.go(end_sim.max_y());
    let end_place = end_sim.place();
    let end_thumb = scroll_bar_model::thumb(
        end_place.part_height,
        end_place.content_height,
        end_place.offset,
    )
    .expect("end thumb");
    let grab_y = end_thumb.top + end_thumb.height / 2.0;
    let mut end_drag =
        TimelineDragModel::begin_thumb_grab(&end_sim.table, end_place, grab_y).expect("grab");
    end_sim.go(end_sim.max_y() - 200.0);
    end_drag.reanchor(&end_sim.table, end_sim.place());
    let (target_up, moved_down) = end_drag
        .move_pointer(grab_y - 0.3, &end_sim.table)
        .expect("small move up off w0=1");
    assert!(!moved_down);
    assert!(
        matches!(target_up, TimelineDragTarget::Offset { .. }),
        "small move up off reanchored w0=1 snapped forward to End: {target_up:?}"
    );
}

const Y_AT_EPSILON_PX: f32 = 1e-3;

fn assert_y_at_matches_prefix_sums(table: &RowHeightTable, label: &str) {
    let prefix = table.prefix_sums();
    assert_eq!(prefix.len(), table.len().saturating_add(1), "{label}");
    for (index, &expected) in prefix.iter().enumerate() {
        let actual = table.y_at(index, 0.0, None);
        assert!(
            (actual - expected).abs() <= Y_AT_EPSILON_PX,
            "{label} index={index}: y_at={actual} prefix={expected}"
        );
    }
    let avg = table.average_height();
    for index in 0..table.len() {
        let eff = table.effective_height(index);
        let offset = eff * 0.25;
        let expected = prefix.get(index).copied().unwrap_or(0.0) + offset;
        let actual = table.y_at(index, offset, Some(eff));
        assert!(
            (actual - expected).abs() <= Y_AT_EPSILON_PX,
            "{label} fractional index={index} avg={avg}: y_at={actual} expected={expected}"
        );
    }
}

#[test]
fn y_at_matches_prefix_sums_across_table_edits() {
    let mut table = RowHeightTable::new();
    assert_y_at_matches_prefix_sums(&table, "empty");

    table.sync_ids(vec!["a".into()]);
    assert_y_at_matches_prefix_sums(&table, "one unmeasured");
    assert!(table.record_height(0, 84.0));
    assert_y_at_matches_prefix_sums(&table, "one measured");

    table.sync_ids(vec![
        "top1".into(),
        "top2".into(),
        "a".into(),
        "tail".into(),
    ]);
    assert_y_at_matches_prefix_sums(&table, "insert at top with mixed heights");
    assert!(table.record_height(0, 32.0));
    assert!(table.record_height(3, 140.0));
    assert_y_at_matches_prefix_sums(&table, "after recording inserted rows");

    table.sync_ids(vec!["top2".into(), "tail".into()]);
    assert_y_at_matches_prefix_sums(&table, "after removal");

    assert!(table.record_height(1, 220.0));
    assert_y_at_matches_prefix_sums(&table, "after height change");
}
