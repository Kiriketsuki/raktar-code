use gpui::{App, Global, Subscription, Window, WindowAppearance};

use crate::preferences::{AppearanceMode, DevicePreferences};
use crate::theme::{SystemAppearance, SystemAppearanceSource, Theme};

struct AppearanceSubscription {
    _subscription: Subscription,
}

impl Global for AppearanceSubscription {}

impl SystemAppearance {
    pub fn from_window_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
        }
    }
}

impl SystemAppearanceSource for App {
    fn current(&self) -> SystemAppearance {
        SystemAppearance::from_window_appearance(self.window_appearance())
    }
}

impl SystemAppearanceSource for Window {
    fn current(&self) -> SystemAppearance {
        SystemAppearance::from_window_appearance(self.appearance())
    }
}

fn set_window_appearance_override(app: &App, mode: AppearanceMode) {
    let appearance = match mode {
        AppearanceMode::System => None,
        AppearanceMode::Light => Some(WindowAppearance::Light),
        AppearanceMode::Dark => Some(WindowAppearance::Dark),
    };
    app.set_window_appearance(appearance);
}

pub fn apply_theme(app: &mut App, preferences: &DevicePreferences) {
    set_window_appearance_override(app, preferences.appearance_mode);
    let theme = Theme::from_source(preferences.appearance_mode, app);
    app.set_global(theme);
    app.refresh_windows();
}

pub fn install_appearance_observer(window: &mut Window, cx: &mut App) {
    let subscription = window.observe_window_appearance(|window, cx| {
        refresh_theme_from_window(window, cx);
    });
    cx.set_global(AppearanceSubscription {
        _subscription: subscription,
    });
}

fn refresh_theme_from_window(window: &Window, cx: &mut App) {
    let preferences = match cx.try_global::<DevicePreferences>() {
        Some(preferences) => *preferences,
        None => DevicePreferences::default(),
    };
    let theme = Theme::from_source(preferences.appearance_mode, window);
    cx.set_global(theme);
    cx.refresh_windows();
}
