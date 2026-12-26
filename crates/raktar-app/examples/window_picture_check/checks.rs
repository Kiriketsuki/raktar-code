//! Pure view, window-size and log rules backed directly by raktar_app::theme constants.

use raktar_app::theme::{
    ERROR_DIALOG_HEIGHT, ERROR_DIALOG_WIDTH, LIGHT_PALETTE, SIDEBAR_WIDTH, TOP_BAR_HEIGHT,
    WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH,
};

use crate::image::{
    CheckError, ColorCount, Rgb, RgbImage, WindowRect, count_colors, measure_window_diff,
};

const COLOR_TOLERANCE: u8 = 3;
pub(crate) const ERROR_DIALOG_WIDTH_MARGIN: u32 = 40;
pub(crate) const ERROR_DIALOG_HEIGHT_MARGIN: u32 = 60;
const BUTTON_MIN_HEIGHT: u32 = 24;
const BUTTON_MAX_HEIGHT: u32 = 50;
const BUTTON_SCAN_TOP_OFFSET: u32 = 114;
const BUTTON_SCAN_BOTTOM_LIMIT: u32 = 600;
const BUTTON_HALF_SPAN: i32 = 100;
const BUTTON_SAMPLE_STEP: i32 = 10;
const BUTTON_MIN_HITS: usize = 18;
const SIDEBAR_SAMPLE_LEFT: u32 = 20;
const SIDEBAR_SAMPLE_RIGHT_INSET: u32 = 26;
const SIDEBAR_SAMPLE_TOP_OFFSET: u32 = 84;
const SIDEBAR_SAMPLE_BOTTOM_INSET: u32 = 60;
const SIDEBAR_SAMPLE_BOTTOM_CAP: u32 = 600;
const SIDEBAR_BORDER_TOP_OFFSET: u32 = 24;
const SIDEBAR_BORDER_BOTTOM_INSET: u32 = 40;
const SIDEBAR_BORDER_BOTTOM_CAP: u32 = 700;
const SIDEBAR_BORDER_SCAN_BEFORE: u32 = 4;
const SIDEBAR_BORDER_SCAN_AFTER: u32 = 4;
const MAIN_AREA_LEFT_GAP: u32 = 24;
const MAIN_AREA_RIGHT_INSET: u32 = 20;
const MAIN_AREA_TOP_OFFSET: u32 = 24;
const MAIN_AREA_BOTTOM_INSET: u32 = 40;
const SAMPLE_GRID_STEP: u32 = 10;
const SIDEBAR_FILL_PRESENT_MIN: f64 = 0.80;
const SIDEBAR_FILL_ABSENT_MAX: f64 = 0.10;
const SIDEBAR_BORDER_PRESENT_MIN: f64 = 0.80;
const SIDEBAR_BORDER_ABSENT_MAX: f64 = 0.50;
const MAIN_BG_PRESENT_MIN: f64 = 0.50;
const HOME_DIFF_MIN_PERCENT: f64 = 1.0;

const BAD_LOG_MARKERS: [&str; 3] = ["event=error_window", "panic location=", "panicked at"];

pub const LIGHT_BACKGROUND: Rgb = Rgb::from_hex(LIGHT_PALETTE.background);
pub const LIGHT_SIDEBAR: Rgb = Rgb::from_hex(LIGHT_PALETTE.sidebar);
pub const LIGHT_BORDER: Rgb = Rgb::from_hex(LIGHT_PALETTE.border);
#[cfg(test)]
pub const LIGHT_PANEL: Rgb = Rgb::from_hex(LIGHT_PALETTE.panel);

pub const TOP_BAR_HEIGHT_PX: u32 = TOP_BAR_HEIGHT as u32;
pub const SIDEBAR_WIDTH_PX: u32 = SIDEBAR_WIDTH as u32;
const WINDOW_MIN_WIDTH_PX: u32 = WINDOW_MIN_WIDTH as u32;
const WINDOW_MIN_HEIGHT_PX: u32 = WINDOW_MIN_HEIGHT as u32;
pub const ERROR_DIALOG_WIDTH_PX: u32 = ERROR_DIALOG_WIDTH as u32;
pub const ERROR_DIALOG_HEIGHT_PX: u32 = ERROR_DIALOG_HEIGHT as u32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarMetrics {
    pub fill_ratio: f64,
    pub border_ratio: f64,
}

pub fn measure_sidebar(crop: &RgbImage) -> SidebarMetrics {
    SidebarMetrics {
        fill_ratio: measure_sidebar_fill(crop),
        border_ratio: measure_sidebar_border(crop),
    }
}

fn measure_sidebar_fill(crop: &RgbImage) -> f64 {
    let w = crop.width();
    let h = crop.height();
    let y_top = (TOP_BAR_HEIGHT_PX + SIDEBAR_SAMPLE_TOP_OFFSET).min(h.saturating_sub(1));
    let y_limit = h
        .saturating_sub(SIDEBAR_SAMPLE_BOTTOM_INSET)
        .min(SIDEBAR_SAMPLE_BOTTOM_CAP);
    let y_bot = y_limit.max(y_top + SAMPLE_GRID_STEP).min(h);
    let x_right = SIDEBAR_WIDTH_PX
        .saturating_sub(SIDEBAR_SAMPLE_RIGHT_INSET)
        .min(w);
    let mut hits = 0usize;
    let mut total = 0usize;
    let mut y = y_top;
    while y < y_bot {
        let mut x = SIDEBAR_SAMPLE_LEFT;
        while x < x_right {
            total += 1;
            if crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_SIDEBAR, COLOR_TOLERANCE))
            {
                hits += 1;
            }
            x += SAMPLE_GRID_STEP;
        }
        y += SAMPLE_GRID_STEP;
    }
    ratio(hits, total)
}

fn measure_sidebar_border(crop: &RgbImage) -> f64 {
    let w = crop.width();
    let h = crop.height();
    let y_top = (TOP_BAR_HEIGHT_PX + SIDEBAR_BORDER_TOP_OFFSET).min(h.saturating_sub(1));
    let y_limit = h
        .saturating_sub(SIDEBAR_BORDER_BOTTOM_INSET)
        .min(SIDEBAR_BORDER_BOTTOM_CAP);
    let y_bot = y_limit.max(y_top + SAMPLE_GRID_STEP).min(h);
    let x_start = SIDEBAR_WIDTH_PX.saturating_sub(SIDEBAR_BORDER_SCAN_BEFORE);
    let x_end = (SIDEBAR_WIDTH_PX + SIDEBAR_BORDER_SCAN_AFTER + 1).min(w);
    let mut best = 0.0_f64;
    for dx in x_start..x_end {
        let mut hits = 0usize;
        let mut total = 0usize;
        let mut y = y_top;
        while y < y_bot {
            total += 1;
            if crop
                .pixel(dx, y)
                .is_some_and(|p| p.is_close(LIGHT_BORDER, COLOR_TOLERANCE))
            {
                hits += 1;
            }
            y += SAMPLE_GRID_STEP;
        }
        best = best.max(ratio(hits, total));
    }
    best
}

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

pub fn find_welcome_buttons(crop: &RgbImage) -> (u32, Vec<(u32, u32)>) {
    let w = crop.width();
    let h = crop.height();
    let cx = w / 2;
    let y_start = (TOP_BAR_HEIGHT_PX + BUTTON_SCAN_TOP_OFFSET).min(h);
    let y_end = BUTTON_SCAN_BOTTOM_LIMIT.min(h);
    let mut lines = Vec::new();
    for y in y_start..y_end {
        if has_button_border_line(crop, cx, y) {
            lines.push(y);
        }
    }
    (cx, pair_button_lines(&lines))
}

fn has_button_border_line(crop: &RgbImage, cx: u32, y: u32) -> bool {
    if !crop
        .pixel(cx, y)
        .is_some_and(|p| p.is_close(LIGHT_BORDER, COLOR_TOLERANCE))
    {
        return false;
    }
    let mut hits = 0usize;
    let mut dx = -BUTTON_HALF_SPAN;
    while dx <= BUTTON_HALF_SPAN {
        let px = cx as i32 + dx;
        if let Ok(x) = u32::try_from(px)
            && crop
                .pixel(x, y)
                .is_some_and(|p| p.is_close(LIGHT_BORDER, COLOR_TOLERANCE))
        {
            hits += 1;
        }
        dx += BUTTON_SAMPLE_STEP;
    }
    hits >= BUTTON_MIN_HITS
}

fn pair_button_lines(lines: &[u32]) -> Vec<(u32, u32)> {
    let mut boxes = Vec::new();
    let mut idx = 0usize;
    while let (Some(&top), Some(&bottom)) = (lines.get(idx), lines.get(idx + 1)) {
        let height = bottom.saturating_sub(top);
        if (BUTTON_MIN_HEIGHT..=BUTTON_MAX_HEIGHT).contains(&height) {
            boxes.push((top, bottom));
            idx += 2;
        } else {
            idx += 1;
        }
    }
    boxes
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
pub struct WelcomeReport {
    pub ok: bool,
    pub width: u32,
    pub height: u32,
    pub colors: ColorCount,
    pub sidebar: SidebarMetrics,
    pub button_count: usize,
    pub second_button_center: Option<(u32, u32)>,
}

impl WelcomeReport {
    pub fn format_status_line(self) -> String {
        format!(
            "welcome_ok={} window_size={}x{} unique_colors={} sidebar_fill={:.2} sidebar_border={:.2} buttons={}",
            bool_label(self.ok),
            self.width,
            self.height,
            self.colors.display_text(),
            self.sidebar.fill_ratio,
            self.sidebar.border_ratio,
            self.button_count
        )
    }
}

pub fn check_welcome(image: &RgbImage, rect: WindowRect) -> Result<WelcomeReport, CheckError> {
    let (crop, left, top) = image.crop_window(rect)?;
    let colors = count_colors(&crop);
    let sidebar = measure_sidebar(&crop);
    let (cx, boxes) = find_welcome_buttons(&crop);
    let ok = colors.has_multiple()
        && sidebar.fill_ratio <= SIDEBAR_FILL_ABSENT_MAX
        && sidebar.border_ratio <= SIDEBAR_BORDER_ABSENT_MAX
        && boxes.len() >= 2;
    let second_button_center = if ok {
        boxes
            .get(1)
            .map(|(btn_top, btn_bottom)| (left + cx, top + (btn_top + btn_bottom) / 2))
    } else {
        None
    };
    Ok(WelcomeReport {
        ok,
        width: crop.width(),
        height: crop.height(),
        colors,
        sidebar,
        button_count: boxes.len(),
        second_button_center,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadLogHit {
    pub line_number: usize,
    pub marker: &'static str,
}

pub fn find_bad_log_line(text: &str) -> Option<BadLogHit> {
    for (idx, line) in text.lines().enumerate() {
        for marker in BAD_LOG_MARKERS {
            if line.contains(marker) {
                return Some(BadLogHit {
                    line_number: idx + 1,
                    marker,
                });
            }
        }
    }
    None
}

fn ratio(hits: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        hits as f64 / total as f64
    }
}

const fn bool_label(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}
