//! Pure tests for the unified key-press routing order (H4, H5, B219, B222).

use raktar_app::binding_dispatch::{KeyModifiers, ShortcutAction};
use raktar_app::key_routing::{
    KeyActor, KeyPressInfo, KeyRouteDecision, KeyRouteInput, route_key_press,
};
use raktar_app::shortcuts::Platform;

const ALL_ACTORS: [KeyActor; 8] = [
    KeyActor::Composer,
    KeyActor::ProviderField,
    KeyActor::RenameField,
    KeyActor::FocusedButton,
    KeyActor::Chooser,
    KeyActor::Dialog,
    KeyActor::RowMenu,
    KeyActor::OpenSettings,
];

fn plain_key(key: &str) -> KeyPressInfo<'_> {
    KeyPressInfo {
        key,
        modifiers: KeyModifiers::default(),
        prefer_character_input: false,
        is_held: false,
        platform: Platform::Other,
    }
}

fn altgr_key(key: &str) -> KeyPressInfo<'_> {
    KeyPressInfo {
        key,
        modifiers: KeyModifiers {
            control: true,
            alt: true,
            ..KeyModifiers::default()
        },
        prefer_character_input: true,
        is_held: false,
        platform: Platform::Other,
    }
}

fn primary_c() -> KeyPressInfo<'static> {
    KeyPressInfo {
        key: "c",
        modifiers: KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
        prefer_character_input: false,
        is_held: false,
        platform: Platform::Other,
    }
}

fn primary_b() -> KeyPressInfo<'static> {
    KeyPressInfo {
        key: "b",
        modifiers: KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
        prefer_character_input: false,
        is_held: false,
        platform: Platform::Other,
    }
}

fn route(
    actor: KeyActor,
    key: KeyPressInfo<'_>,
    matched_shortcut: Option<ShortcutAction>,
    shortcut_allowed: bool,
) -> KeyRouteDecision {
    route_key_press(KeyRouteInput {
        recording: false,
        composition_open: false,
        actor,
        open_part_handles_escape: matches!(
            actor,
            KeyActor::Chooser | KeyActor::Dialog | KeyActor::RowMenu | KeyActor::OpenSettings
        ),
        key,
        matched_shortcut,
        shortcut_allowed,
    })
}

#[test]
fn stage1_recording_wins_over_every_actor_and_key() {
    let keys = [
        plain_key("enter"),
        plain_key("space"),
        plain_key("escape"),
        plain_key("tab"),
        plain_key("a"),
        altgr_key("b"),
        primary_c(),
    ];
    for actor in ALL_ACTORS {
        for key in keys {
            let decision = route_key_press(KeyRouteInput {
                recording: true,
                composition_open: false,
                actor,
                open_part_handles_escape: true,
                key,
                matched_shortcut: Some(ShortcutAction::SidebarShowHide),
                shortcut_allowed: true,
            });
            assert_eq!(decision, KeyRouteDecision::Record);
        }
    }
}

#[test]
fn stage2_composition_and_text_field_character_keys_pass_to_control() {
    for actor in [
        KeyActor::Composer,
        KeyActor::ProviderField,
        KeyActor::RenameField,
    ] {
        assert_eq!(
            route(
                actor,
                altgr_key("b"),
                Some(ShortcutAction::WorkPanelShowHide),
                true
            ),
            KeyRouteDecision::PassToControl
        );
        assert_eq!(
            route(actor, plain_key("a"), Some(ShortcutAction::NewThread), true),
            KeyRouteDecision::PassToControl
        );
        let composing = route_key_press(KeyRouteInput {
            recording: false,
            composition_open: true,
            actor,
            open_part_handles_escape: false,
            key: primary_b(),
            matched_shortcut: Some(ShortcutAction::SidebarShowHide),
            shortcut_allowed: true,
        });
        assert_eq!(composing, KeyRouteDecision::PassToControl);
    }
}

#[test]
fn stage3_all_eight_actors_with_seven_keys_matrix() {
    let seven = [
        ("enter", plain_key("enter")),
        ("space", plain_key("space")),
        ("escape", plain_key("escape")),
        ("tab", plain_key("tab")),
        ("letter", plain_key("a")),
        ("altgr", altgr_key("b")),
        ("primary+c", primary_c()),
    ];
    for actor in ALL_ACTORS {
        for (name, key) in seven {
            let allowed = !matches!(
                actor,
                KeyActor::Chooser | KeyActor::Dialog | KeyActor::RowMenu | KeyActor::OpenSettings
            );
            let matched = if name == "escape" {
                Some(ShortcutAction::StopWork)
            } else {
                Some(ShortcutAction::NewThread)
            };
            let decision = route(actor, key, matched, allowed);
            let expected = match (actor, name) {
                (KeyActor::Composer, "escape") => {
                    KeyRouteDecision::RunShortcut(ShortcutAction::StopWork)
                }
                (KeyActor::FocusedButton, "escape") => {
                    KeyRouteDecision::RunShortcut(ShortcutAction::StopWork)
                }
                (KeyActor::FocusedButton, "letter" | "altgr" | "primary+c") => {
                    KeyRouteDecision::RunShortcut(ShortcutAction::NewThread)
                }
                _ => KeyRouteDecision::PassToControl,
            };
            assert_eq!(decision, expected, "actor={actor:?} key={name}");
        }
    }
}

#[test]
fn stage3_copyable_text_and_focused_button_never_double_fire_with_shortcut() {
    assert_eq!(
        route(
            KeyActor::FocusedButton,
            plain_key("enter"),
            Some(ShortcutAction::SidebarShowHide),
            true
        ),
        KeyRouteDecision::PassToControl
    );
    assert_eq!(
        route(
            KeyActor::FocusedButton,
            plain_key("space"),
            Some(ShortcutAction::NewThread),
            true
        ),
        KeyRouteDecision::PassToControl
    );
    assert_eq!(
        route(
            KeyActor::CopyableText,
            primary_c(),
            Some(ShortcutAction::SidebarShowHide),
            true
        ),
        KeyRouteDecision::PassToControl
    );
    assert_eq!(
        route(
            KeyActor::MainWindow,
            plain_key("enter"),
            Some(ShortcutAction::NewThread),
            true
        ),
        KeyRouteDecision::RunShortcut(ShortcutAction::NewThread)
    );
}

#[test]
fn stage4_blocked_shortcut_passes_key_and_b222_sidebar_runs_over_settings() {
    assert_eq!(
        route(
            KeyActor::OpenSettings,
            primary_b(),
            Some(ShortcutAction::SidebarShowHide),
            true
        ),
        KeyRouteDecision::RunShortcut(ShortcutAction::SidebarShowHide)
    );
    assert_eq!(
        route(
            KeyActor::OpenSettings,
            primary_b(),
            Some(ShortcutAction::NewThread),
            false
        ),
        KeyRouteDecision::PassToControl
    );
    assert_eq!(
        route(
            KeyActor::ProviderField,
            primary_b(),
            Some(ShortcutAction::SidebarShowHide),
            true
        ),
        KeyRouteDecision::RunShortcut(ShortcutAction::SidebarShowHide)
    );
    assert_eq!(
        route(
            KeyActor::Composer,
            primary_b(),
            Some(ShortcutAction::SidebarShowHide),
            true
        ),
        KeyRouteDecision::RunShortcut(ShortcutAction::SidebarShowHide)
    );
}
