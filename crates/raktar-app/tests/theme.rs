use std::cell::Cell;

use gpui::WindowAppearance;
use raktar_app::preferences::AppearanceMode;
use raktar_app::theme::{
    DARK_PALETTE, LIGHT_PALETTE, ResolvedAppearance, SystemAppearance, SystemAppearanceSource,
    Theme,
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
