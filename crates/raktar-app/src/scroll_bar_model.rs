//! Pure scroll bar geometry and drag state of spec 08 B66.

use crate::theme::SCROLL_THUMB_MIN_HEIGHT;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollThumb {
    pub top: f32,
    pub height: f32,
}

impl ScrollThumb {
    pub fn contains(self, y: f32) -> bool {
        y.is_finite() && y >= self.top && y <= self.top + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollBarDrag {
    part: f32,
    content: f32,
    height: f32,
    grab: f32,
}

fn geometry(part_height: f32, content_height: f32) -> Option<(f32, f32, f32)> {
    if !part_height.is_finite() || !content_height.is_finite() {
        return None;
    }
    if part_height <= 0.0 || content_height <= part_height {
        return None;
    }
    if part_height < SCROLL_THUMB_MIN_HEIGHT {
        return None;
    }
    let sized = part_height * part_height / content_height;
    let height = if sized.is_finite() {
        sized.clamp(SCROLL_THUMB_MIN_HEIGHT, part_height)
    } else {
        part_height
    };
    Some((part_height, content_height, height))
}

fn clamp_step(value: f32, max: f32) -> f32 {
    if value.is_nan() || value <= 0.0 {
        0.0
    } else if value >= max {
        max
    } else {
        value
    }
}

fn clamp_y(y: f32, part: f32) -> f32 {
    if y.is_nan() { 0.0 } else { y.clamp(0.0, part) }
}

pub fn thumb(part_height: f32, content_height: f32, offset: f32) -> Option<ScrollThumb> {
    let (part, content, height) = geometry(part_height, content_height)?;
    let max = content - part;
    let travel = part - height;
    let offset = clamp_step(offset, max);
    let top = if max > 0.0 && travel > 0.0 {
        clamp_step(offset / max * travel, travel)
    } else {
        0.0
    };
    Some(ScrollThumb { top, height })
}

pub fn offset_for_track_press(
    part_height: f32,
    content_height: f32,
    pointer_y: f32,
) -> Option<f32> {
    let (part, content, height) = geometry(part_height, content_height)?;
    let max = content - part;
    let travel = part - height;
    if travel <= 0.0 {
        return Some(0.0);
    }
    let y = clamp_y(pointer_y, part);
    let top = clamp_step(y - height / 2.0, travel);
    Some(clamp_step(top / travel * max, max))
}

fn drag_from(
    part_height: f32,
    content_height: f32,
    offset: f32,
    pointer_y: f32,
) -> Option<ScrollBarDrag> {
    let (part, content, height) = geometry(part_height, content_height)?;
    let thumb = thumb(part, content, offset)?;
    let y = clamp_y(pointer_y, part);
    Some(ScrollBarDrag {
        part,
        content,
        height,
        grab: clamp_step(y - thumb.top, thumb.height),
    })
}

impl ScrollBarDrag {
    pub fn grab(
        part_height: f32,
        content_height: f32,
        offset: f32,
        pointer_y: f32,
    ) -> Option<Self> {
        let drag = drag_from(part_height, content_height, offset, pointer_y)?;
        let thumb = thumb(part_height, content_height, offset)?;
        thumb
            .contains(clamp_y(pointer_y, drag.part))
            .then_some(drag)
    }

    pub fn after_track_press(
        part_height: f32,
        content_height: f32,
        offset: f32,
        pointer_y: f32,
    ) -> Option<Self> {
        drag_from(part_height, content_height, offset, pointer_y)
    }

    pub const fn part_height(self) -> f32 {
        self.part
    }

    pub fn thumb_at(self, offset: f32) -> ScrollThumb {
        let max = (self.content - self.part).max(0.0);
        let travel = (self.part - self.height).max(0.0);
        let top = if max > 0.0 && travel > 0.0 {
            clamp_step(clamp_step(offset, max) / max * travel, travel)
        } else {
            0.0
        };
        ScrollThumb {
            top,
            height: self.height,
        }
    }

    pub fn offset_for_pointer(self, pointer_y: f32) -> f32 {
        let travel = (self.part - self.height).max(0.0);
        if travel <= 0.0 || self.content <= self.part {
            return 0.0;
        }
        let y = if pointer_y.is_nan() { 0.0 } else { pointer_y };
        let top = clamp_step(y - self.grab, travel);
        let max = self.content - self.part;
        let offset = top / travel * max;
        if offset.is_finite() {
            offset.clamp(0.0, max)
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b66_thumb_hides_and_keeps_a_named_minimum_height() {
        assert!(thumb(0.0, 100.0, 0.0).is_none());
        assert!(thumb(200.0, 200.0, 0.0).is_none());
        assert_eq!(SCROLL_THUMB_MIN_HEIGHT, 24.0);
        let huge = thumb(200.0, 1_000_000.0, 0.0).expect("thumb");
        assert_eq!(huge.height, SCROLL_THUMB_MIN_HEIGHT);
        let end = thumb(200.0, 400.0, 200.0).expect("thumb");
        assert_eq!((end.top, end.height), (100.0, 100.0));
    }

    #[test]
    fn b66_track_press_counts_with_the_thumb_height() {
        let (part, content) = (200.0, 1_000.0);
        assert_eq!(offset_for_track_press(part, content, 0.0), Some(0.0));
        assert_eq!(offset_for_track_press(part, content, part), Some(800.0));
        let middle = offset_for_track_press(part, content, part / 2.0).expect("press");
        let thumb = thumb(part, content, middle).expect("thumb");
        assert!((thumb.top + thumb.height / 2.0 - part / 2.0).abs() < 0.01);
    }

    #[test]
    fn b66_grab_and_track_press_do_not_jump() {
        let drag = ScrollBarDrag::grab(200.0, 1_000.0, 400.0, 93.0).expect("grab");
        assert!((drag.offset_for_pointer(93.0) - 400.0).abs() < 0.01);
        assert_eq!(drag.offset_for_pointer(193.0), 800.0);
        assert_eq!(drag.offset_for_pointer(-500.0), 0.0);
        let offset = offset_for_track_press(200.0, 1_000.0, 150.0).expect("press");
        let pressed = ScrollBarDrag::after_track_press(200.0, 1_000.0, offset, 150.0);
        let pressed = pressed.expect("drag");
        assert!((pressed.offset_for_pointer(150.0) - offset).abs() < 0.01);
        assert!(ScrollBarDrag::grab(200.0, 1_000.0, 400.0, 10.0).is_none());
    }

    #[test]
    fn b66_shorter_content_and_bad_numbers_are_safe() {
        let drag = ScrollBarDrag::grab(200.0, 1_000.0, 400.0, 93.0).expect("grab");
        assert!(thumb(200.0, 150.0, 400.0).is_none());
        assert_eq!(drag.thumb_at(400.0).height, 40.0);
        assert_eq!(
            drag.thumb_at(400.0).height,
            thumb(200.0, 1_000.0, 400.0).expect("thumb").height
        );
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -10.0] {
            assert!(thumb(value, 400.0, 0.0).is_none());
            assert!(thumb(200.0, value, 0.0).is_none());
            assert!(thumb(200.0, 400.0, value).is_some());
            assert!(offset_for_track_press(200.0, 400.0, value).is_some());
            assert!(drag.offset_for_pointer(value).is_finite());
            assert!(drag.thumb_at(value).top.is_finite());
        }
    }

    #[test]
    fn b66_small_parts_hide_the_bar_without_panics() {
        let content = 10_000.0;
        for half in 1..=60 {
            let part = half as f32 * 0.5;
            let thumb = thumb(part, content, 100.0);
            let press = offset_for_track_press(part, content, part / 2.0);
            let grab = ScrollBarDrag::grab(part, content, 100.0, part / 2.0);
            let dragged = ScrollBarDrag::after_track_press(part, content, 100.0, part / 2.0);
            if part < SCROLL_THUMB_MIN_HEIGHT {
                assert!(thumb.is_none() && press.is_none());
                assert!(grab.is_none() && dragged.is_none());
                continue;
            }
            let thumb = thumb.expect("thumb");
            assert!(thumb.height <= part);
            assert!(press.is_some_and(f32::is_finite));
            if let Some(drag) = dragged {
                assert!(drag.offset_for_pointer(part).is_finite());
                assert!(drag.thumb_at(100.0).top.is_finite());
            }
        }
    }
}
