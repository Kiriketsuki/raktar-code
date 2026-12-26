//! Window-size, color and home view rules used by window_picture_check.

use raktar_app::theme::{
    ERROR_DIALOG_HEIGHT, ERROR_DIALOG_WIDTH, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH,
};

#[cfg(test)]
pub use crate::checks_shared::{BadLogHit, LIGHT_SIDEBAR};
pub use crate::checks_shared::{
    LIGHT_BACKGROUND, LIGHT_BORDER, SIDEBAR_WIDTH_PX, SidebarMetrics, TOP_BAR_HEIGHT_PX,
    check_welcome, find_bad_log_line, measure_sidebar,
};
pub(crate) use crate::checks_shared::{bool_label, ratio};
use crate::image::{
    CheckError, ColorCount, RgbImage, WindowRect, count_colors, measure_window_diff,
};
#[cfg(test)]
pub use crate::walk_shared::LIGHT_PANEL;

const COLOR_TOLERANCE: u8 = 3;
pub(crate) const ERROR_DIALOG_WIDTH_MARGIN: u32 = 40;
pub(crate) const ERROR_DIALOG_HEIGHT_MARGIN: u32 = 60;
const MAIN_AREA_LEFT_GAP: u32 = 24;
const MAIN_AREA_RIGHT_INSET: u32 = 20;
const MAIN_AREA_TOP_OFFSET: u32 = 24;
const MAIN_AREA_BOTTOM_INSET: u32 = 40;
const SAMPLE_GRID_STEP: u32 = 10;
const SIDEBAR_FILL_PRESENT_MIN: f64 = 0.80;
const SIDEBAR_BORDER_PRESENT_MIN: f64 = 0.80;
const MAIN_BG_PRESENT_MIN: f64 = 0.50;
const HOME_DIFF_MIN_PERCENT: f64 = 1.0;

const WINDOW_MIN_WIDTH_PX: u32 = WINDOW_MIN_WIDTH as u32;
const WINDOW_MIN_HEIGHT_PX: u32 = WINDOW_MIN_HEIGHT as u32;
pub const ERROR_DIALOG_WIDTH_PX: u32 = ERROR_DIALOG_WIDTH as u32;
pub const ERROR_DIALOG_HEIGHT_PX: u32 = ERROR_DIALOG_HEIGHT as u32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MainAreaMetrics {
    pub background_ratio: f64,
    pub colors: ColorCount,
}

pub fn measure_main_area(crop: &RgbImage) -> Result<MainAreaMetrics, CheckError> {
    let w = crop.width();
    let h = crop.height();
    let x0 = (SIDEBAR_WIDTH_PX + MAIN_AREA_LEFT_GAP).min(w.saturating_sub(1));
    let x1 = w.saturating_sub(MAIN_AREA_RIGHT_INSET).max(x0 + 1).min(w);
    let y0 = (TOP_BAR_HEIGHT_PX + MAIN_AREA_TOP_OFFSET).min(h.saturating_sub(1));
    let y1 = h.saturating_sub(MAIN_AREA_BOTTOM_INSET).max(y0 + 1).min(h);
    let region = crop.crop_region(x0, y0, x1 - x0, y1 - y0)?;
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = 0u32;
    while y < region.height() {
        let mut x = 0u32;
        while x < region.width() {
            total += 1;
            if region
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_BACKGROUND, COLOR_TOLERANCE))
            {
                hits += 1;
            }
            x += SAMPLE_GRID_STEP;
        }
        y += SAMPLE_GRID_STEP;
    }
    Ok(MainAreaMetrics {
        background_ratio: ratio(hits, total),
        colors: count_colors(&region),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSizeReport {
    pub width: u32,
    pub height: u32,
    pub error_size: bool,
    pub too_small: bool,
}

impl WindowSizeReport {
    pub fn ok(self) -> bool {
        !self.error_size && !self.too_small
    }

    pub fn format_line(self) -> String {
        format!(
            "window_size={}x{} error_size={} too_small={}",
            self.width,
            self.height,
            bool_label(self.error_size),
            bool_label(self.too_small)
        )
    }
}

pub fn check_window_size(width: u32, height: u32) -> WindowSizeReport {
    let error_size = width <= ERROR_DIALOG_WIDTH_PX + ERROR_DIALOG_WIDTH_MARGIN
        && height <= ERROR_DIALOG_HEIGHT_PX + ERROR_DIALOG_HEIGHT_MARGIN;
    let too_small = width < WINDOW_MIN_WIDTH_PX || height < WINDOW_MIN_HEIGHT_PX;
    WindowSizeReport {
        width,
        height,
        error_size,
        too_small,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorReport {
    pub width: u32,
    pub height: u32,
    pub colors: ColorCount,
}

impl ColorReport {
    pub fn ok(self) -> bool {
        self.colors.has_multiple()
    }

    pub fn format_line(self) -> String {
        format!(
            "window_size={}x{} unique_colors={}",
            self.width,
            self.height,
            self.colors.display_text()
        )
    }
}

pub fn check_colors(image: &RgbImage, rect: WindowRect) -> Result<ColorReport, CheckError> {
    let (crop, _, _) = image.crop_window(rect)?;
    Ok(ColorReport {
        width: crop.width(),
        height: crop.height(),
        colors: count_colors(&crop),
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HomeReport {
    pub ok: bool,
    pub colors: ColorCount,
    pub sidebar: SidebarMetrics,
    pub main_area: MainAreaMetrics,
    pub changed_pixels: usize,
    pub changed_percent: f64,
}

impl HomeReport {
    pub fn format_line(self) -> String {
        format!(
            "home_ok={} unique_colors={} sidebar_fill={:.2} sidebar_border={:.2} main_bg={:.2} main_colors={} changed_pixels={} changed_percent={:.2}",
            bool_label(self.ok),
            self.colors.display_text(),
            self.sidebar.fill_ratio,
            self.sidebar.border_ratio,
            self.main_area.background_ratio,
            self.main_area.colors.display_text(),
            self.changed_pixels,
            self.changed_percent
        )
    }
}

pub fn check_home(
    before: &RgbImage,
    after: &RgbImage,
    rect: WindowRect,
) -> Result<HomeReport, CheckError> {
    let (before_crop, _, _) = before.crop_window(rect)?;
    let (after_crop, _, _) = after.crop_window(rect)?;
    let colors = count_colors(&after_crop);
    let sidebar = measure_sidebar(&after_crop);
    let main_area = measure_main_area(&after_crop)?;
    let (changed_percent, changed_pixels) = measure_window_diff(&before_crop, &after_crop);
    let ok = colors.has_multiple()
        && sidebar.fill_ratio >= SIDEBAR_FILL_PRESENT_MIN
        && sidebar.border_ratio >= SIDEBAR_BORDER_PRESENT_MIN
        && main_area.background_ratio >= MAIN_BG_PRESENT_MIN
        && main_area.colors.has_multiple()
        && changed_percent >= HOME_DIFF_MIN_PERCENT;
    Ok(HomeReport {
        ok,
        colors,
        sidebar,
        main_area,
        changed_pixels,
        changed_percent,
    })
}
