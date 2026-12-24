use std::cell::Cell;

use gpui::WindowAppearance;
use raktar_app::code_tokenizer::TokenKind;
use raktar_app::preferences::AppearanceMode;
use raktar_app::theme::{
    DARK_PALETTE, LIGHT_PALETTE, ResolvedAppearance, SystemAppearance, SystemAppearanceSource,
    Theme, code_color,
};

struct FakeAppearanceSource(Cell<SystemAppearance>);

impl FakeAppearanceSource {
    fn new(current: SystemAppearance) -> Self {
        Self(Cell::new(current))
    }

    fn set(&self, current: SystemAppearance) {
        self.0.set(current);
    }
}

impl SystemAppearanceSource for FakeAppearanceSource {
    fn current(&self) -> SystemAppearance {
        self.0.get()
    }
}

fn brightness(color: u32) -> u32 {
    let red = (color >> 16) & 0xFF;
    let green = (color >> 8) & 0xFF;
    let blue = color & 0xFF;
    red + green + blue
}

fn channel_luminance(channel: u32) -> f64 {
    let value = channel as f64 / 255.0;
    if value <= 0.03928 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(color: u32) -> f64 {
    let red = channel_luminance((color >> 16) & 0xFF);
    let green = channel_luminance((color >> 8) & 0xFF);
    let blue = channel_luminance(color & 0xFF);
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn contrast_ratio(first: u32, second: u32) -> f64 {
    let first = relative_luminance(first);
    let second = relative_luminance(second);
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

#[test]
fn system_mode_follows_the_operating_system_appearance() {
    assert_eq!(
        Theme::resolve(AppearanceMode::System, SystemAppearance::Light).appearance,
        ResolvedAppearance::Light
    );
    assert_eq!(
        Theme::resolve(AppearanceMode::System, SystemAppearance::Dark).appearance,
        ResolvedAppearance::Dark
    );
}

#[test]
fn light_and_dark_modes_ignore_the_operating_system_appearance() {
    assert_eq!(
        Theme::resolve(AppearanceMode::Light, SystemAppearance::Dark).appearance,
        ResolvedAppearance::Light
    );
    assert_eq!(
        Theme::resolve(AppearanceMode::Dark, SystemAppearance::Light).appearance,
        ResolvedAppearance::Dark
    );
}

#[test]
fn theme_reads_the_light_and_dark_palettes() {
    let light = Theme::light();
    let dark = Theme::dark();
    assert_eq!(light.palette, LIGHT_PALETTE);
    assert_eq!(dark.palette, DARK_PALETTE);
    assert_ne!(light.palette, dark.palette);
    assert!(brightness(LIGHT_PALETTE.background) > brightness(DARK_PALETTE.background));
    assert!(brightness(LIGHT_PALETTE.foreground) < brightness(DARK_PALETTE.foreground));
}

#[test]
fn theme_from_source_follows_os_changes_when_mode_is_system() {
    let source = FakeAppearanceSource::new(SystemAppearance::Light);
    assert_eq!(
        Theme::from_source(AppearanceMode::System, &source).appearance,
        ResolvedAppearance::Light
    );
    source.set(SystemAppearance::Dark);
    assert_eq!(
        Theme::from_source(AppearanceMode::System, &source).appearance,
        ResolvedAppearance::Dark
    );
}

#[test]
fn fixed_modes_stay_fixed_when_the_os_appearance_changes() {
    let source = FakeAppearanceSource::new(SystemAppearance::Light);
    let light = Theme::from_source(AppearanceMode::Light, &source);
    let dark = Theme::from_source(AppearanceMode::Dark, &source);
    source.set(SystemAppearance::Dark);
    assert_eq!(
        Theme::from_source(AppearanceMode::Light, &source).appearance,
        light.appearance
    );
    source.set(SystemAppearance::Light);
    assert_eq!(
        Theme::from_source(AppearanceMode::Dark, &source).appearance,
        dark.appearance
    );
}

#[test]
fn gpui_window_appearances_map_to_system_appearances() {
    assert_eq!(
        SystemAppearance::from_window_appearance(WindowAppearance::Light),
        SystemAppearance::Light
    );
    assert_eq!(
        SystemAppearance::from_window_appearance(WindowAppearance::VibrantLight),
        SystemAppearance::Light
    );
    assert_eq!(
        SystemAppearance::from_window_appearance(WindowAppearance::Dark),
        SystemAppearance::Dark
    );
    assert_eq!(
        SystemAppearance::from_window_appearance(WindowAppearance::VibrantDark),
        SystemAppearance::Dark
    );
}

#[test]
fn b49_code_colours_have_enough_contrast_in_both_palettes() {
    let kinds = [
        TokenKind::Plain,
        TokenKind::Keyword,
        TokenKind::String,
        TokenKind::Number,
        TokenKind::Comment,
        TokenKind::Type,
        TokenKind::Function,
        TokenKind::Constant,
        TokenKind::Operator,
        TokenKind::Punctuation,
    ];
    for palette in [LIGHT_PALETTE, DARK_PALETTE] {
        for background in [palette.code_background, palette.selection_background] {
            for kind in kinds {
                let ratio = contrast_ratio(code_color(palette, kind), background);
                assert!(ratio >= 4.5, "kind {kind:?} has ratio {ratio}");
            }
        }
    }
    assert_ne!(LIGHT_PALETTE.code_background, DARK_PALETTE.code_background);
    assert_ne!(
        LIGHT_PALETTE.selection_background,
        DARK_PALETTE.selection_background
    );
}

#[test]
fn b66_scroll_thumb_has_enough_contrast_in_both_palettes() {
    for palette in [LIGHT_PALETTE, DARK_PALETTE] {
        for ground in [
            palette.background,
            palette.panel,
            palette.sidebar,
            palette.code_background,
        ] {
            let ratio = contrast_ratio(palette.scroll_thumb, ground);
            assert!(ratio >= 3.0, "thumb {ratio} against {ground:#x}");
        }
    }
    assert_ne!(LIGHT_PALETTE.scroll_thumb, DARK_PALETTE.scroll_thumb);
}
