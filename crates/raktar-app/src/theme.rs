use gpui::{App, Font, Global, Hsla, SharedString, font, rgb};

use crate::code_tokenizer::TokenKind;
use crate::font_choice::{ChosenFonts, choose_linux_fonts};
use crate::preferences::AppearanceMode;

const LOG_EVENT_LINUX_FONTS: &str = "linux_fonts";
const LOG_VALUE_DEFAULT: &str = "default";
const LOG_VALUE_NONE: &str = "none";

const LIGHT_BACKGROUND: u32 = 0xF7F7F8;
const LIGHT_PANEL: u32 = 0xFFFFFF;
const LIGHT_SIDEBAR: u32 = 0xF0F1F3;
const LIGHT_BORDER: u32 = 0xD8DADF;
const LIGHT_FOREGROUND: u32 = 0x1F2328;
const LIGHT_MUTED_FOREGROUND: u32 = 0x6E7781;
const LIGHT_ACCENT: u32 = 0x2A63D9;
const LIGHT_DANGER: u32 = 0xB42318;
const LIGHT_CODE_BACKGROUND: u32 = 0xF0F1F3;
const LIGHT_SELECTION_BACKGROUND: u32 = 0xE8F0FF;
const LIGHT_CODE_KEYWORD: u32 = 0x7A2E8E;
const LIGHT_CODE_STRING: u32 = 0x1A6B3C;
const LIGHT_CODE_NUMBER: u32 = 0x9A4D00;
const LIGHT_CODE_COMMENT: u32 = 0x5C6570;
const LIGHT_CODE_TYPE: u32 = 0x0B6570;
const LIGHT_CODE_FUNCTION: u32 = 0x1F5FBF;
const LIGHT_CODE_CONSTANT: u32 = 0xA0246B;
const LIGHT_CODE_OPERATOR: u32 = 0x5A4A00;
const LIGHT_CODE_PUNCTUATION: u32 = 0x5C6570;
const LIGHT_SCROLL_THUMB: u32 = 0x767B84;
const LIGHT_FOCUS_MARK: u32 = 0x1D4ED8;
const LIGHT_HOVER_BACKGROUND: u32 = 0xE6E9EE;
const LIGHT_DIFF_ADDED_BACKGROUND: u32 = 0xE6FFEC;
const LIGHT_DIFF_REMOVED_BACKGROUND: u32 = 0xFFEBE9;
const LIGHT_DIFF_HUNK_BACKGROUND: u32 = 0xEEF4FF;
const LIGHT_DIFF_ADDED_FOREGROUND: u32 = 0x1A6B3C;
const LIGHT_DIFF_REMOVED_FOREGROUND: u32 = 0xB42318;

const DARK_BACKGROUND: u32 = 0x16181D;
const DARK_PANEL: u32 = 0x1F2229;
const DARK_SIDEBAR: u32 = 0x121419;
const DARK_BORDER: u32 = 0x343842;
const DARK_FOREGROUND: u32 = 0xE6E8EB;
const DARK_MUTED_FOREGROUND: u32 = 0x9AA0AA;
const DARK_ACCENT: u32 = 0x6E9BFF;
const DARK_DANGER: u32 = 0xFF7B72;
const DARK_CODE_BACKGROUND: u32 = 0x121419;
const DARK_SELECTION_BACKGROUND: u32 = 0x22304A;
const DARK_CODE_KEYWORD: u32 = 0xC792EA;
const DARK_CODE_STRING: u32 = 0xA5D6A7;
const DARK_CODE_NUMBER: u32 = 0xF2A65A;
const DARK_CODE_COMMENT: u32 = 0x9AA0AA;
const DARK_CODE_TYPE: u32 = 0x7FDBCA;
const DARK_CODE_FUNCTION: u32 = 0x82AAFF;
const DARK_CODE_CONSTANT: u32 = 0xFF9E64;
const DARK_CODE_OPERATOR: u32 = 0xD9C27A;
const DARK_CODE_PUNCTUATION: u32 = 0xB0B6C0;
const DARK_SCROLL_THUMB: u32 = 0x8E949E;
const DARK_FOCUS_MARK: u32 = 0x8AB4FF;
const DARK_HOVER_BACKGROUND: u32 = 0x2B303B;
const DARK_DIFF_ADDED_BACKGROUND: u32 = 0x162B1E;
const DARK_DIFF_REMOVED_BACKGROUND: u32 = 0x321C1E;
const DARK_DIFF_HUNK_BACKGROUND: u32 = 0x1B263B;
const DARK_DIFF_ADDED_FOREGROUND: u32 = 0x7EE787;
const DARK_DIFF_REMOVED_FOREGROUND: u32 = 0xFF7B72;

pub const WINDOW_DEFAULT_WIDTH: i32 = 1100;
pub const WINDOW_DEFAULT_HEIGHT: i32 = 780;
pub const WINDOW_MIN_WIDTH: i32 = 400;
pub const WINDOW_MIN_HEIGHT: i32 = 360;
pub const TOP_BAR_HEIGHT: f32 = 36.0;
pub const WINDOW_CONTROL_WIDTH: f32 = 46.0;
pub const WINDOW_CONTROL_FONT_SIZE: f32 = 14.0;
pub const TRAFFIC_LIGHT_INSET_X: f32 = 12.0;
pub const TRAFFIC_LIGHT_INSET_Y: f32 = 12.0;
pub const APP_ICON_SIZE: f32 = 56.0;
pub const APP_ICON_FONT_SIZE: f32 = 28.0;
pub const TEXT_SIZE_BODY: f32 = 14.0;
pub const TEXT_SIZE_HEADING: f32 = 18.0;
pub const MAIN_CONTENT_PADDING: f32 = 24.0;
pub const CONTENT_GAP: f32 = 8.0;
pub const CONTROL_PADDING_X: f32 = 12.0;
pub const CONTROL_PADDING_Y: f32 = 6.0;
pub const ERROR_DIALOG_WIDTH: f32 = 520.0;
pub const ERROR_DIALOG_HEIGHT: f32 = 260.0;
pub const ERROR_DIALOG_PADDING: f32 = 20.0;
pub const LETTER_TILE_SIZE: f32 = 20.0;
pub const LETTER_TILE_FONT_SIZE: f32 = 11.0;
pub const LETTER_TILE_RADIUS: f32 = 4.0;
pub const TOP_BAR_TEXT_SIZE: f32 = 13.0;
pub const TOP_BAR_GAP: f32 = 6.0;
pub const LETTER_TILE_FOREGROUND: u32 = 0xFFFFFF;
pub const LETTER_TILE_COLORS: [u32; 8] = [
    0x2A63D9, 0x1F8A70, 0xB42318, 0x8A4FD2, 0xC26A00, 0x0E7490, 0xA21CAF, 0x4D5B88,
];
pub const LETTER_TILE_COLOR_COUNT: usize = LETTER_TILE_COLORS.len();
pub const NOTICE_RIGHT_GAP: f32 = 12.0;
pub const NOTICE_MAX_WIDTH: f32 = 360.0;
pub const NOTICE_TOP: f32 = TOP_BAR_HEIGHT + CONTENT_GAP;
pub const PANEL_WIDTH: f32 = 240.0;
pub const DIALOG_WIDTH: f32 = 360.0;
pub const ADD_STEP_PANEL_WIDTH: f32 = 520.0;
pub const TIMELINE_COLUMN_MAX_WIDTH: f32 = 736.0;
pub const TIMELINE_SIDE_MARGIN: f32 = 48.0;
pub const TIMELINE_NARROW_WINDOW: f32 = 640.0;
pub const TIMELINE_NARROW_MARGIN: f32 = 12.0;
pub const TIMELINE_MESSAGE_BOX_FRACTION: f32 = 0.8;
pub const TIMELINE_MESSAGE_FOLD_THRESHOLD: f32 = 352.0;
pub const TIMELINE_MESSAGE_FOLD_HEIGHT: f32 = 176.0;
pub const TIMELINE_APPROVAL_TEXT_MAX_HEIGHT: f32 = 160.0;
pub const TIMELINE_TOOL_DETAIL_MAX_HEIGHT: f32 = 160.0;
pub const TIMELINE_TOOL_ICON_WIDTH: f32 = 20.0;
#[cfg(target_os = "windows")]
pub const CODE_FONT_FAMILY: &str = "Consolas";
#[cfg(target_os = "macos")]
pub const CODE_FONT_FAMILY: &str = "Menlo";
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
pub const CODE_FONT_FAMILY: &str = "monospace";

/// Tab stop width in columns, matching the four-space tab stop of GPUI 0.3.0.
/// Windows: `gpui_platform_windows-0.3.0/src/direct_write.rs:481`.
/// macOS: `gpui_platform_apple-0.3.0/src/text_system.rs:632`.
/// Linux: `gpui_renderer_wgpu-0.3.0/src/cosmic_text_system.rs:736`.
pub const CODE_TAB_WIDTH: usize = 4;
pub const TIMELINE_END_BAND: f32 = 48.0;
pub const TIMELINE_HISTORY_TOP_BAND: f32 = 96.0;
pub const TIMELINE_ROW_HEIGHT_HINT: f32 = 48.0;
pub const TIMELINE_FOOTER_HEIGHT: f32 = 38.0;
pub const TIMELINE_GAP: f32 = 12.0;
pub const TIMELINE_COPY_FEEDBACK_SECONDS: u64 = 2;
pub const TIMELINE_TEXT_LINE_HEIGHT: f32 = 20.0;
pub const TIMELINE_MESSAGE_PADDING_X: f32 = 12.0;
pub const TIMELINE_MESSAGE_PADDING_Y: f32 = 8.0;
pub const TIMELINE_SCROLL_INSET: f32 = 12.0;
pub const SCROLL_BAR_WIDTH: f32 = 6.0;
pub const SCROLL_BAR_HIT_WIDTH: f32 = 16.0;
pub const SCROLL_THUMB_MIN_HEIGHT: f32 = 24.0;
pub const SCROLL_KEY_LINE_HEIGHT: f32 = 20.0;
pub const TEXT_FIELD_LINE_HEIGHT: f32 = 20.0;
pub const TEXT_FIELD_PADDING_X: f32 = 8.0;
pub const TEXT_FIELD_PADDING_Y: f32 = 6.0;
pub const TEXT_FIELD_BORDER_WIDTH: f32 = 1.0;
pub const TEXT_FIELD_MIN_LINES: usize = 2;
pub const TEXT_FIELD_DEFAULT_WIDTH: f32 = 320.0;
pub const TEXT_FIELD_MAX_HEIGHT: f32 = 208.0;
pub const TEXT_FIELD_FONT_SIZE: f32 = 14.0;
pub const TEXT_FIELD_CARET_WIDTH: f32 = 1.0;
pub const TEXT_FIELD_MARK_THICKNESS: f32 = 1.0;
pub const TEXT_FIELD_MIN_CONTENT_WIDTH: f32 = 1.0;
pub const TEXT_FIELD_SELECTION_OPACITY: f32 = 0.25;
pub const COMPOSER_ROW_HEIGHT: f32 = 32.0;
pub const COMPOSER_STATUS_HEIGHT: f32 = 20.0;
pub const COMPOSER_GAP: f32 = 4.0;
pub const COMPOSER_BANNER_HEIGHT: f32 = 36.0;
pub const DRAFT_COMPOSER_MIN_WINDOW_HEIGHT: f32 = 544.0;
pub const DRAFT_COMPOSER_MIDDLE_OFFSET: f32 = 80.0;
pub const DRAFT_COMPOSER_LOW_OFFSET: f32 = 192.0;
pub const COMPOSER_SEND_WIDTH: f32 = 72.0;
pub const COMPOSER_MODE_MAX_WIDTH: f32 = 220.0;
pub const COMPOSER_CHOOSER_MAX_WIDTH: f32 = 300.0;
pub const COMPOSER_ROW_GAP: f32 = 8.0;
pub const COMPOSER_ROW_PADDING_X: f32 = 8.0;
pub const CHOOSER_LIST_MAX_HEIGHT: f32 = 360.0;
pub const CHOOSER_LIST_MIN_HEIGHT: f32 = 80.0;
pub const SIDEBAR_WIDTH: f32 = 256.0;
pub const SIDEBAR_OVERLAY_RIGHT_GAP: f32 = 12.0;
pub const SIDEBAR_DOCK_MIN_WIDTH: i32 = 768;
pub const SIDEBAR_PART_PADDING_X: f32 = 12.0;
pub const SIDEBAR_PART_PADDING_Y: f32 = 8.0;
pub const SIDEBAR_PART_HEIGHT: f32 = 39.0;
pub const SIDEBAR_DRAFT_PROJECT_MAX_WIDTH: f32 = 96.0;
pub const SIDEBAR_ROW_HEIGHT: f32 = 32.0;
pub const SIDEBAR_ROW_PADDING_X: f32 = 12.0;
pub const SIDEBAR_ROW_GAP: f32 = 8.0;
pub const SIDEBAR_STATUS_FONT_SIZE: f32 = 12.0;
pub const SIDEBAR_OPEN_BAR_WIDTH: f32 = 2.0;
pub const SIDEBAR_DISCARD_SIZE: f32 = 22.0;
pub const SIDEBAR_DISCARD_GAP: f32 = 4.0;
pub const WORK_PANEL_WIDTH: i32 = 540;
pub const WORK_PANEL_CHAT_MIN_WIDTH: i32 = 360;
pub const WORK_PANEL_OVERLAY_MAX_WINDOW_WIDTH: i32 = 980;
pub const WORK_PANEL_NARROW_WINDOW_WIDTH: i32 = 760;
pub const WORK_PANEL_OVERLAY_PERCENT: i32 = 42;
pub const WORK_PANEL_OVERLAY_MIN_WIDTH: i32 = 320;
pub const WORK_PANEL_OVERLAY_MAX_WIDTH: i32 = 448;
pub const WORK_PANEL_NARROW_PERCENT: i32 = 88;
pub const WORK_PANEL_NARROW_MAX_WIDTH: i32 = 384;
pub const WORK_PANEL_HEADER_HEIGHT: f32 = 39.0;
pub const WORK_PANEL_TAB_HEIGHT: f32 = 32.0;
pub const WORK_PANEL_BODY_PADDING: f32 = 12.0;
pub const DIFF_LINE_HEIGHT: f32 = 18.0;
pub const DIFF_LINE_NUMBER_WIDTH: f32 = 40.0;
pub const DIFF_SIGN_WIDTH: f32 = 16.0;
pub const DIFF_OVERDRAW: f32 = 80.0;
pub const DIFF_SPLIT_SIDE_MIN_WIDTH: f32 = 220.0;
pub const SETTINGS_MODAL_MIN_WIDTH: f32 = 640.0;
pub const SETTINGS_NARROW_WIDTH: f32 = 768.0;
pub const SETTINGS_WIDE_MARGIN_WIDTH: f32 = 1024.0;
pub const SETTINGS_MARGIN: f32 = 24.0;
pub const SETTINGS_WIDE_MARGIN: f32 = 40.0;
pub const SETTINGS_MAX_WIDTH: f32 = 1280.0;
pub const SETTINGS_MAX_HEIGHT: f32 = 960.0;
pub const SETTINGS_NAV_WIDTH: f32 = 240.0;
pub const SETTINGS_NAV_STRIP_WIDTH: f32 = 56.0;
pub const SETTINGS_HEADER_HEIGHT: f32 = 44.0;
pub const SETTINGS_CONTENT_PADDING: f32 = 16.0;
pub const SETTINGS_NAV_ITEM_HEIGHT: f32 = 32.0;
pub const SETTINGS_SEARCH_OVERLAY_WIDTH: f32 = 300.0;
pub const SETTINGS_SEARCH_OVERLAY_MAX_HEIGHT: f32 = 420.0;
pub const SETTINGS_SEARCH_RESULTS_GAP: f32 = 4.0;
pub const SETTINGS_SEARCH_DESCRIPTION_FONT_SIZE: f32 = 12.0;
pub const PROVIDERS_ARGUMENT_WIDTH: f32 = 280.0;
pub const PROVIDERS_HALF_FIELD_WIDTH: f32 = 210.0;
pub const PROVIDERS_NAME_WIDTH: f32 = 100.0;
pub const PROVIDERS_VALUE_WIDTH: f32 = 140.0;
pub const PROVIDERS_RECORD_WIDTH: f32 = 220.0;
pub const PROVIDERS_RECORD_BELOW_WIDTH: f32 = 700.0;
pub const PROVIDERS_SENSITIVE_CONTROL_WIDTH: f32 = 92.0;
pub const PROVIDERS_REMOVE_CONTROL_WIDTH: f32 = 80.0;
pub const MACOS_TRAFFIC_LIGHTS_WIDTH: f32 = 68.0;
pub const OVERLAY_DIM_RGBA: u32 = 0x00000080;
pub const MESSAGE_BLOCK_GAP: f32 = 8.0;
pub const TABLE_CELL_PADDING_X: f32 = 8.0;
pub const TABLE_CELL_PADDING_Y: f32 = 4.0;
pub const TABLE_CELL_BORDER_WIDTH: f32 = 1.0;
pub const LIST_MARKER_GAP: f32 = 6.0;
pub const STRIKETHROUGH_THICKNESS: f32 = 1.0;
pub const LINK_PILL_PADDING_X: f32 = 4.0;
pub const LINK_PILL_RADIUS: f32 = 3.0;
pub const LINK_HINT_MAX_WIDTH: f32 = 560.0;
pub const RULE_THICKNESS: f32 = 1.0;
pub const DISABLED_CONTROL_OPACITY: f32 = 0.55;
pub const FOCUS_MARK_RING_SPREAD: f32 = 1.0;
pub const FOCUS_MARK_BORDERLESS_SPREAD: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SystemAppearance {
    #[default]
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResolvedAppearance {
    #[default]
    Light,
    Dark,
}

pub trait SystemAppearanceSource {
    fn current(&self) -> SystemAppearance;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub background: u32,
    pub panel: u32,
    pub sidebar: u32,
    pub border: u32,
    pub foreground: u32,
    pub muted_foreground: u32,
    pub accent: u32,
    pub danger: u32,
    pub code_background: u32,
    pub selection_background: u32,
    pub code_keyword: u32,
    pub code_string: u32,
    pub code_number: u32,
    pub code_comment: u32,
    pub code_type: u32,
    pub code_function: u32,
    pub code_constant: u32,
    pub code_operator: u32,
    pub code_punctuation: u32,
    pub scroll_thumb: u32,
    pub focus_mark: u32,
    pub hover_background: u32,
    pub diff_added_background: u32,
    pub diff_removed_background: u32,
    pub diff_hunk_background: u32,
    pub diff_added_foreground: u32,
    pub diff_removed_foreground: u32,
}

pub const LIGHT_PALETTE: Palette = Palette {
    background: LIGHT_BACKGROUND,
    panel: LIGHT_PANEL,
    sidebar: LIGHT_SIDEBAR,
    border: LIGHT_BORDER,
    foreground: LIGHT_FOREGROUND,
    muted_foreground: LIGHT_MUTED_FOREGROUND,
    accent: LIGHT_ACCENT,
    danger: LIGHT_DANGER,
    code_background: LIGHT_CODE_BACKGROUND,
    selection_background: LIGHT_SELECTION_BACKGROUND,
    code_keyword: LIGHT_CODE_KEYWORD,
    code_string: LIGHT_CODE_STRING,
    code_number: LIGHT_CODE_NUMBER,
    code_comment: LIGHT_CODE_COMMENT,
    code_type: LIGHT_CODE_TYPE,
    code_function: LIGHT_CODE_FUNCTION,
    code_constant: LIGHT_CODE_CONSTANT,
    code_operator: LIGHT_CODE_OPERATOR,
    code_punctuation: LIGHT_CODE_PUNCTUATION,
    scroll_thumb: LIGHT_SCROLL_THUMB,
    focus_mark: LIGHT_FOCUS_MARK,
    hover_background: LIGHT_HOVER_BACKGROUND,
    diff_added_background: LIGHT_DIFF_ADDED_BACKGROUND,
    diff_removed_background: LIGHT_DIFF_REMOVED_BACKGROUND,
    diff_hunk_background: LIGHT_DIFF_HUNK_BACKGROUND,
    diff_added_foreground: LIGHT_DIFF_ADDED_FOREGROUND,
    diff_removed_foreground: LIGHT_DIFF_REMOVED_FOREGROUND,
};

pub const DARK_PALETTE: Palette = Palette {
    background: DARK_BACKGROUND,
    panel: DARK_PANEL,
    sidebar: DARK_SIDEBAR,
    border: DARK_BORDER,
    foreground: DARK_FOREGROUND,
    muted_foreground: DARK_MUTED_FOREGROUND,
    accent: DARK_ACCENT,
    danger: DARK_DANGER,
    code_background: DARK_CODE_BACKGROUND,
    selection_background: DARK_SELECTION_BACKGROUND,
    code_keyword: DARK_CODE_KEYWORD,
    code_string: DARK_CODE_STRING,
    code_number: DARK_CODE_NUMBER,
    code_comment: DARK_CODE_COMMENT,
    code_type: DARK_CODE_TYPE,
    code_function: DARK_CODE_FUNCTION,
    code_constant: DARK_CODE_CONSTANT,
    code_operator: DARK_CODE_OPERATOR,
    code_punctuation: DARK_CODE_PUNCTUATION,
    scroll_thumb: DARK_SCROLL_THUMB,
    focus_mark: DARK_FOCUS_MARK,
    hover_background: DARK_HOVER_BACKGROUND,
    diff_added_background: DARK_DIFF_ADDED_BACKGROUND,
    diff_removed_background: DARK_DIFF_REMOVED_BACKGROUND,
    diff_hunk_background: DARK_DIFF_HUNK_BACKGROUND,
    diff_added_foreground: DARK_DIFF_ADDED_FOREGROUND,
    diff_removed_foreground: DARK_DIFF_REMOVED_FOREGROUND,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub appearance: ResolvedAppearance,
    pub palette: Palette,
}

impl Global for Theme {}

impl Theme {
    pub const fn light() -> Self {
        Self {
            appearance: ResolvedAppearance::Light,
            palette: LIGHT_PALETTE,
        }
    }

    pub const fn dark() -> Self {
        Self {
            appearance: ResolvedAppearance::Dark,
            palette: DARK_PALETTE,
        }
    }

    pub const fn for_resolved(appearance: ResolvedAppearance) -> Self {
        match appearance {
            ResolvedAppearance::Light => Self::light(),
            ResolvedAppearance::Dark => Self::dark(),
        }
    }

    pub fn resolve(mode: AppearanceMode, system: SystemAppearance) -> Self {
        Self::for_resolved(resolve_appearance(mode, system))
    }

    pub fn from_source<S: SystemAppearanceSource + ?Sized>(
        mode: AppearanceMode,
        source: &S,
    ) -> Self {
        Self::resolve(mode, source.current())
    }
}

pub fn palette_for(cx: &App) -> Palette {
    match cx.try_global::<Theme>() {
        Some(theme) => theme.palette,
        None => LIGHT_PALETTE,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppFonts {
    text_family: Option<SharedString>,
    code_family: Option<SharedString>,
}

impl Global for AppFonts {}

impl AppFonts {
    pub fn from_chosen(chosen: ChosenFonts) -> Self {
        Self {
            text_family: chosen.text.map(SharedString::from),
            code_family: chosen.code.map(SharedString::from),
        }
    }
}

pub fn ensure_app_fonts(cx: &mut App) {
    if !cx.has_global::<AppFonts>() {
        let fonts = detect_app_fonts(cx);
        cx.set_global(fonts);
    }
}

pub fn set_app_fonts(cx: &mut App, chosen: ChosenFonts) {
    cx.set_global(AppFonts::from_chosen(chosen));
}

pub fn text_font_family(cx: &App) -> Option<SharedString> {
    cx.try_global::<AppFonts>()
        .and_then(|fonts| fonts.text_family.clone())
}

pub fn text_font(cx: &App) -> Font {
    match text_font_family(cx) {
        Some(family) => font(family),
        None => Font::default(),
    }
}

pub fn code_font(cx: &App) -> Font {
    match cx
        .try_global::<AppFonts>()
        .and_then(|fonts| fonts.code_family.clone())
    {
        Some(family) => font(family),
        None => default_code_font(),
    }
}

pub fn default_code_font() -> Font {
    font(CODE_FONT_FAMILY)
}

pub fn resolve_linux_app_fonts(installed: &[String], elapsed_us: u128) -> AppFonts {
    let chosen = choose_linux_fonts(installed);
    let elapsed_us_str = elapsed_us.to_string();
    crate::app_log_writer::log_event(
        LOG_EVENT_LINUX_FONTS,
        &[
            ("text", chosen.text_canonical.unwrap_or(LOG_VALUE_DEFAULT)),
            ("code", chosen.code_canonical.unwrap_or(LOG_VALUE_DEFAULT)),
            ("fallback", chosen.fallback_slot().unwrap_or(LOG_VALUE_NONE)),
            ("elapsed_us", &elapsed_us_str),
        ],
    );
    AppFonts::from_chosen(chosen)
}

#[cfg(target_os = "linux")]
fn detect_app_fonts(cx: &App) -> AppFonts {
    let start = std::time::Instant::now();
    let installed = cx.text_system().all_font_names();
    let elapsed_us = start.elapsed().as_micros();
    resolve_linux_app_fonts(&installed, elapsed_us)
}

#[cfg(not(target_os = "linux"))]
fn detect_app_fonts(_cx: &App) -> AppFonts {
    AppFonts::default()
}

pub fn selected_text_background(palette: Palette) -> Hsla {
    Hsla::from(rgb(palette.accent)).opacity(TEXT_FIELD_SELECTION_OPACITY)
}

pub const fn code_color(palette: Palette, kind: TokenKind) -> u32 {
    match kind {
        TokenKind::Plain => palette.foreground,
        TokenKind::Keyword => palette.code_keyword,
        TokenKind::String => palette.code_string,
        TokenKind::Number => palette.code_number,
        TokenKind::Comment => palette.code_comment,
        TokenKind::Type => palette.code_type,
        TokenKind::Function => palette.code_function,
        TokenKind::Constant => palette.code_constant,
        TokenKind::Operator => palette.code_operator,
        TokenKind::Punctuation => palette.code_punctuation,
    }
}

pub fn letter_tile_color(index: usize) -> u32 {
    let safe = index % LETTER_TILE_COLOR_COUNT.max(1);
    LETTER_TILE_COLORS
        .get(safe)
        .copied()
        .unwrap_or(LETTER_TILE_FOREGROUND)
}

pub fn resolve_appearance(mode: AppearanceMode, system: SystemAppearance) -> ResolvedAppearance {
    match mode {
        AppearanceMode::System => resolved_from_system(system),
        AppearanceMode::Light => ResolvedAppearance::Light,
        AppearanceMode::Dark => ResolvedAppearance::Dark,
    }
}

pub fn control_backgrounds(palette: Palette) -> [u32; 6] {
    [
        palette.background,
        palette.panel,
        palette.sidebar,
        palette.code_background,
        palette.selection_background,
        palette.hover_background,
    ]
}

fn resolved_from_system(system: SystemAppearance) -> ResolvedAppearance {
    match system {
        SystemAppearance::Light => ResolvedAppearance::Light,
        SystemAppearance::Dark => ResolvedAppearance::Dark,
    }
}

#[cfg(test)]
mod tests {
    use super::{AppFonts, resolve_linux_app_fonts};
    use crate::font_choice::ChosenFonts;
    use gpui::SharedString;

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn app_fonts_from_chosen_maps_both_families() {
        let chosen = ChosenFonts {
            text: Some("dejavu sans".to_string()),
            code: Some("JetBrains Mono".to_string()),
            text_canonical: Some("DejaVu Sans"),
            code_canonical: Some("JetBrains Mono"),
        };
        assert_eq!(
            AppFonts::from_chosen(chosen),
            AppFonts {
                text_family: Some(SharedString::from("dejavu sans")),
                code_family: Some(SharedString::from("JetBrains Mono")),
            }
        );
    }

    #[test]
    fn resolve_linux_app_fonts_handles_full_match() {
        let installed = names(&["Inter", "Ubuntu Mono", "DejaVu Sans"]);
        assert_eq!(
            resolve_linux_app_fonts(&installed, 42),
            AppFonts {
                text_family: Some(SharedString::from("Inter")),
                code_family: Some(SharedString::from("Ubuntu Mono")),
            }
        );
    }

    #[test]
    fn resolve_linux_app_fonts_handles_partial_fallback() {
        let text_only = names(&["Noto Sans"]);
        assert_eq!(
            resolve_linux_app_fonts(&text_only, 15),
            AppFonts {
                text_family: Some(SharedString::from("Noto Sans")),
                code_family: None,
            }
        );

        let code_only = names(&["DEJAVU SANS MONO"]);
        assert_eq!(
            resolve_linux_app_fonts(&code_only, 16),
            AppFonts {
                text_family: None,
                code_family: Some(SharedString::from("DEJAVU SANS MONO")),
            }
        );
    }

    #[test]
    fn resolve_linux_app_fonts_handles_full_fallback() {
        assert_eq!(resolve_linux_app_fonts(&[], 0), AppFonts::default());
        let unrelated = names(&["Unknown Family"]);
        assert_eq!(resolve_linux_app_fonts(&unrelated, 7), AppFonts::default());
    }
}
