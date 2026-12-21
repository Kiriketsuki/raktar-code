use gpui::Global;

use crate::preferences::AppearanceMode;

const LIGHT_BACKGROUND: u32 = 0xF7F7F8;
const LIGHT_PANEL: u32 = 0xFFFFFF;
const LIGHT_SIDEBAR: u32 = 0xF0F1F3;
const LIGHT_BORDER: u32 = 0xD8DADF;
const LIGHT_FOREGROUND: u32 = 0x1F2328;
const LIGHT_MUTED_FOREGROUND: u32 = 0x6E7781;
const LIGHT_ACCENT: u32 = 0x2A63D9;

const DARK_BACKGROUND: u32 = 0x16181D;
const DARK_PANEL: u32 = 0x1F2229;
const DARK_SIDEBAR: u32 = 0x121419;
const DARK_BORDER: u32 = 0x343842;
const DARK_FOREGROUND: u32 = 0xE6E8EB;
const DARK_MUTED_FOREGROUND: u32 = 0x9AA0AA;
const DARK_ACCENT: u32 = 0x6E9BFF;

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
}

pub const LIGHT_PALETTE: Palette = Palette {
    background: LIGHT_BACKGROUND,
    panel: LIGHT_PANEL,
    sidebar: LIGHT_SIDEBAR,
    border: LIGHT_BORDER,
    foreground: LIGHT_FOREGROUND,
    muted_foreground: LIGHT_MUTED_FOREGROUND,
    accent: LIGHT_ACCENT,
};

pub const DARK_PALETTE: Palette = Palette {
    background: DARK_BACKGROUND,
    panel: DARK_PANEL,
    sidebar: DARK_SIDEBAR,
    border: DARK_BORDER,
    foreground: DARK_FOREGROUND,
    muted_foreground: DARK_MUTED_FOREGROUND,
    accent: DARK_ACCENT,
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

pub fn resolve_appearance(mode: AppearanceMode, system: SystemAppearance) -> ResolvedAppearance {
    match mode {
        AppearanceMode::System => resolved_from_system(system),
        AppearanceMode::Light => ResolvedAppearance::Light,
        AppearanceMode::Dark => ResolvedAppearance::Dark,
    }
}

fn resolved_from_system(system: SystemAppearance) -> ResolvedAppearance {
    match system {
        SystemAppearance::Light => ResolvedAppearance::Light,
        SystemAppearance::Dark => ResolvedAppearance::Dark,
    }
}
