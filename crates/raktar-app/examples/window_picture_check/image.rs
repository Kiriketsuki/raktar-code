//! RGB image buffer, window cropping, colour counting and pixel difference rules.

use std::collections::HashSet;
use std::fmt;

use raktar_app::theme::{WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH};

const UNIQUE_COLOR_CAP: usize = 512;
const DIFF_CHANNEL_THRESHOLD: u8 = 4;
const WINDOW_MIN_WIDTH_PX: u32 = WINDOW_MIN_WIDTH as u32;
const WINDOW_MIN_HEIGHT_PX: u32 = WINDOW_MIN_HEIGHT as u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn from_hex(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as u8,
            g: ((hex >> 8) & 0xFF) as u8,
            b: (hex & 0xFF) as u8,
        }
    }

    pub const fn is_close(self, other: Self, tolerance: u8) -> bool {
        self.r.abs_diff(other.r) <= tolerance
            && self.g.abs_diff(other.g) <= tolerance
            && self.b.abs_diff(other.b) <= tolerance
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckError {
    message: String,
}

impl CheckError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbImage {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl RgbImage {
    pub fn from_rgb(width: u32, height: u32, rgb: Vec<u8>) -> Result<Self, CheckError> {
        let expected = checked_byte_len(width, height, 3)?;
        if rgb.len() != expected {
            return Err(CheckError::new(format!(
                "RGB byte length {} does not match {}x{}",
                rgb.len(),
                width,
                height
            )));
        }
        Ok(Self { width, height, rgb })
    }

    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Self, CheckError> {
        let expected = checked_byte_len(width, height, 4)?;
        if rgba.len() != expected {
            return Err(CheckError::new(format!(
                "RGBA byte length {} does not match {}x{}",
                rgba.len(),
                width,
                height
            )));
        }
        let rgb_len = checked_byte_len(width, height, 3)?;
        let mut rgb = Vec::with_capacity(rgb_len);
        let (pixels, _) = rgba.as_chunks::<4>();
        for &[r, g, b, _] in pixels {
            rgb.push(r);
            rgb.push(g);
            rgb.push(b);
        }
        Ok(Self { width, height, rgb })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.rgb
    }

    pub fn pixel(&self, x: u32, y: u32) -> Option<Rgb> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize)
            .checked_mul(self.width as usize)?
            .checked_add(x as usize)?
            .checked_mul(3)?;
        let &[r, g, b] = self.rgb.get(index..index + 3)? else {
            return None;
        };
        Some(Rgb { r, g, b })
    }

    pub fn crop_window(&self, rect: WindowRect) -> Result<(Self, u32, u32), CheckError> {
        self.crop_window_min(rect, WINDOW_MIN_WIDTH_PX, WINDOW_MIN_HEIGHT_PX)
    }

    pub fn crop_window_min(
        &self,
        rect: WindowRect,
        min_width: u32,
        min_height: u32,
    ) -> Result<(Self, u32, u32), CheckError> {
        let iw = i64::from(self.width);
        let ih = i64::from(self.height);
        let left = i64::from(rect.x).clamp(0, iw) as u32;
        let top = i64::from(rect.y).clamp(0, ih) as u32;
        let right = (i64::from(rect.x) + i64::from(rect.width)).clamp(0, iw) as u32;
        let bottom = (i64::from(rect.y) + i64::from(rect.height)).clamp(0, ih) as u32;
        let cw = right.saturating_sub(left);
        let ch = bottom.saturating_sub(top);
        if cw < min_width || ch < min_height {
            return Err(CheckError::new(format!(
                "window crop too small: ({left},{top})-({right},{bottom}) in {}x{}",
                self.width, self.height
            )));
        }
        let cropped = self.crop_region(left, top, cw, ch)?;
        Ok((cropped, left, top))
    }

    pub fn crop_region(&self, left: u32, top: u32, cw: u32, ch: u32) -> Result<Self, CheckError> {
        let mut out = Vec::with_capacity(checked_byte_len(cw, ch, 3)?);
        let row_bytes = (cw as usize)
            .checked_mul(3)
            .ok_or_else(|| CheckError::new("row byte size overflow"))?;
        let stride = (self.width as usize)
            .checked_mul(3)
            .ok_or_else(|| CheckError::new("image stride overflow"))?;
        let left_bytes = (left as usize)
            .checked_mul(3)
            .ok_or_else(|| CheckError::new("crop offset overflow"))?;
        for y in top..top + ch {
            let start = (y as usize)
                .checked_mul(stride)
                .and_then(|v| v.checked_add(left_bytes))
                .ok_or_else(|| CheckError::new("crop index overflow"))?;
            let end = start
                .checked_add(row_bytes)
                .ok_or_else(|| CheckError::new("crop slice overflow"))?;
            let row = self
                .rgb
                .get(start..end)
                .ok_or_else(|| CheckError::new("crop out of bounds"))?;
            out.extend_from_slice(row);
        }
        Ok(Self {
            width: cw,
            height: ch,
            rgb: out,
        })
    }
}

fn checked_byte_len(width: u32, height: u32, channels: usize) -> Result<usize, CheckError> {
    if width == 0 || height == 0 {
        return Err(CheckError::new("image dimension must be greater than zero"));
    }
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(channels))
        .ok_or_else(|| CheckError::new("image byte size overflow"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorCount {
    pub unique_at_most: usize,
    pub exceeded_cap: bool,
}

impl ColorCount {
    pub fn has_multiple(self) -> bool {
        self.exceeded_cap || self.unique_at_most > 1
    }

    pub fn display_text(self) -> String {
        if self.exceeded_cap {
            format!(">{UNIQUE_COLOR_CAP}")
        } else {
            self.unique_at_most.to_string()
        }
    }
}

pub fn count_colors(image: &RgbImage) -> ColorCount {
    let mut seen: HashSet<[u8; 3]> = HashSet::new();
    let (pixels, _) = image.as_bytes().as_chunks::<3>();
    for &pixel in pixels {
        seen.insert(pixel);
        if seen.len() > UNIQUE_COLOR_CAP {
            return ColorCount {
                unique_at_most: UNIQUE_COLOR_CAP + 1,
                exceeded_cap: true,
            };
        }
    }
    ColorCount {
        unique_at_most: seen.len(),
        exceeded_cap: false,
    }
}

pub fn measure_window_diff(before: &RgbImage, after: &RgbImage) -> (f64, usize) {
    let total = (before.width() as usize).saturating_mul(before.height() as usize);
    if before.width() != after.width() || before.height() != after.height() {
        return (100.0, total);
    }
    // LIGHT_SIDEBAR (240, 241, 243) and LIGHT_BACKGROUND (247, 247, 248) differ by 7 on red.
    let (before_pixels, _) = before.as_bytes().as_chunks::<3>();
    let (after_pixels, _) = after.as_bytes().as_chunks::<3>();
    let mut changed = 0usize;
    for (&[ar, ag, ab], &[br, bg, bb]) in before_pixels.iter().zip(after_pixels.iter()) {
        if ar.abs_diff(br) > DIFF_CHANNEL_THRESHOLD
            || ag.abs_diff(bg) > DIFF_CHANNEL_THRESHOLD
            || ab.abs_diff(bb) > DIFF_CHANNEL_THRESHOLD
        {
            changed += 1;
        }
    }
    let percent = if total > 0 {
        (changed as f64 * 100.0) / total as f64
    } else {
        0.0
    };
    (percent, changed)
}
