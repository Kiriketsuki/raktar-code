mod support;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    ClickEvent, Context, Entity, FocusHandle, Hsla, Modifiers, Role, TestAppContext,
    VisualTestContext, Window, div, px, rgb, size,
};
use raktar_app::OpenPartsState;
use raktar_app::catalog_data::CatalogData;
use raktar_app::chooser_texts;
use raktar_app::composer_texts;
use raktar_app::control_look::{
    ControlLook, apply_control_look, control_focus_handle, focus_mark_visible,
    focus_origin_watcher, handle_window_tab, install_focus_origin, window_focus_origin,
};
use raktar_app::control_look_rule::ControlKind;
use raktar_app::main_window::open_main_window;
use raktar_app::shared_texts::DISABLED_DESCRIPTION;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::stop_texts;
use raktar_app::storage::FileStateStore;
use raktar_app::text_field::{FieldMode, TextConfig, TextFieldProps, TextFieldView, TextModel};
use raktar_app::theme::{Palette, Theme, palette_for};
use raktar_app::welcome_gate_texts;
use raktar_app::welcome_gate_view::WELCOME_START_PRIMARY_ID;
use raktar_client::CatalogPhase;
use serde_json::{Value, json};
use support::agent::{agent_environment, apply_environment};
use support::composer::{
    BIG_CHARS, OTHER_THREAD_ID, RecordingSendCall, THREAD_ID, TempDir, composer_focused,
    connected_snapshot, install_runtime, live_catalog, open_window, reconnecting_snapshot,
    set_composer_text, setup_thread, thread_route, with_main_view,
};
use support::stop::open_running_thread;

const FIELD_WIDTH: f32 = 240.0;
const NARROW_WINDOW_WIDTH: f32 = 500.0;
const NARROW_WINDOW_HEIGHT: f32 = 600.0;
const WRAP_COMPOSER: &str = "wrap-composer";
const WRAP_NORMAL: &str = "wrap-normal";
const WRAP_DISABLED: &str = "wrap-disabled";
const NEXT_BUTTON_ID: &str = "next-button";
const COLOR_TOLERANCE: f32 = 0.01;
const QUAD_POS_TOLERANCE: f32 = 2.0;
const MAX_TAB_STEPS: usize = 32;
const TAB_TRAP_STEPS: usize = 6;
const LOCKED_MODEL_ARIA_LABEL: &str = "Model 1. A started thread keeps its model.";

struct FieldHarness {
    root_focus: FocusHandle,
    composer: Entity<TextFieldView>,
    normal: Entity<TextFieldView>,
    disabled: Entity<TextFieldView>,
    next_focus: FocusHandle,
    button_clicks: Rc<Cell<usize>>,
}

impl FieldHarness {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        open_parts: Entity<OpenPartsState>,
        button_clicks: Rc<Cell<usize>>,
    ) -> Self {
        install_focus_origin(cx);
        let composer_parts = open_parts.clone();
        let composer = cx.new(|field_cx| {
            let model = TextModel::new(TextConfig::multi_line());
            let props = TextFieldProps::new("Composer")
                .width(FIELD_WIDTH)
                .composer_mode(true);
            TextFieldView::new(window, field_cx, composer_parts, model, props)
        });
        let normal_parts = open_parts.clone();
        let normal = cx.new(|field_cx| {
            let model = TextModel::new(TextConfig::single_line());
            let props = TextFieldProps::new("Normal field").width(FIELD_WIDTH);
            TextFieldView::new(window, field_cx, normal_parts, model, props)
        });
        let disabled = cx.new(|field_cx| {
            let mut config = TextConfig::single_line();
            config.mode = FieldMode::Disabled;
            let model = TextModel::new(config);
            let props = TextFieldProps::new("Disabled field").width(FIELD_WIDTH);
            TextFieldView::new(window, field_cx, open_parts, model, props)
        });
        Self {
            root_focus: cx.focus_handle(),
            composer,
            normal,
            disabled,
            next_focus: control_focus_handle(cx),
            button_clicks,
        }
    }
}

impl Render for FieldHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = palette_for(cx);
        let origin = window_focus_origin(window, cx);
        if window.focused(cx).is_none() {
            window.focus(&self.root_focus, cx);
        }
        let clicks = self.button_clicks.clone();
        let next_button = apply_control_look(
            div()
                .id(NEXT_BUTTON_ID)
                .debug_selector(|| NEXT_BUTTON_ID.to_string())
                .role(Role::Button)
                .aria_label("Next")
                .px(px(12.0))
                .py(px(6.0))
                .border_1()
                .border_color(rgb(palette.border))
                .on_click(move |_: &ClickEvent, _, _| clicks.set(clicks.get() + 1))
                .child("Next"),
            Some(&self.next_focus),
            ControlLook::button(palette, origin, true),
        );
        div()
            .id("keys-composer-root")
            .track_focus(&self.root_focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .bg(rgb(palette.background))
            .on_key_down(|event, window, cx| {
                if handle_window_tab(event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(focus_origin_watcher())
            .child(
                div()
                    .id(WRAP_COMPOSER)
                    .debug_selector(|| WRAP_COMPOSER.to_string())
                    .w(px(FIELD_WIDTH))
                    .child(self.composer.clone()),
            )
            .child(
                div()
                    .id(WRAP_NORMAL)
                    .debug_selector(|| WRAP_NORMAL.to_string())
                    .w(px(FIELD_WIDTH))
                    .child(self.normal.clone()),
            )
            .child(
                div()
                    .id(WRAP_DISABLED)
                    .debug_selector(|| WRAP_DISABLED.to_string())
                    .w(px(FIELD_WIDTH))
                    .child(self.disabled.clone()),
            )
            .child(next_button)
    }
}

fn is_focused(cx: &mut VisualTestContext, handle: &FocusHandle) -> bool {
    cx.update(|window, _| handle.is_focused(window))
}

fn has_focus_mark_quad(
    cx: &mut VisualTestContext,
    selector: &'static str,
    palette: Palette,
) -> bool {
    let Some(bounds) = cx.debug_bounds(selector) else {
        return false;
    };
    let mark = Hsla::from(rgb(palette.focus_mark));
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let matches_color = (quad.border_color.h - mark.h).abs() < COLOR_TOLERANCE
                && (quad.border_color.s - mark.s).abs() < COLOR_TOLERANCE
                && (quad.border_color.l - mark.l).abs() < COLOR_TOLERANCE
                && quad.border_color.a > 0.9;
            let dx = (quad.bounds.origin.x.0 - bounds.origin.x.as_f32() * scale).abs();
            let dy = (quad.bounds.origin.y.0 - bounds.origin.y.as_f32() * scale).abs();
            matches_color && dx <= QUAD_POS_TOLERANCE && dy <= QUAD_POS_TOLERANCE
        })
    })
}

fn mark_visible(cx: &mut VisualTestContext, handle: &FocusHandle, kind: ControlKind) -> bool {
    cx.update(|window, app| focus_mark_visible(handle, kind, window, app))
}

fn draw_settled(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        support::draw(visual);
    }
}

fn open_field_harness(cx: &mut TestAppContext) -> (Entity<FieldHarness>, &mut VisualTestContext) {
    cx.update(|app| app.set_global(Theme::light()));
    let open_parts = support::open_parts(cx);
    let clicks = Rc::new(Cell::new(0));
    let (view, visual) =
        cx.add_window_view(move |window, cx| FieldHarness::new(window, cx, open_parts, clicks));
    support::activate(visual);
    draw_settled(visual);
    (view, visual)
}

fn field_handles(
    view: &Entity<FieldHarness>,
    visual: &mut VisualTestContext,
) -> (FocusHandle, FocusHandle, FocusHandle, FocusHandle) {
    view.read_with(visual, |v, cx| {
        (
            v.composer.read_with(cx, |f, _| f.focus_handle().clone()),
            v.normal.read_with(cx, |f, _| f.focus_handle().clone()),
            v.disabled.read_with(cx, |f, _| f.focus_handle().clone()),
            v.next_focus.clone(),
        )
    })
}

#[gpui::test]
fn b61_composer_field_shows_no_focus_mark_and_tab_moves_next(cx: &mut TestAppContext) {
    let (view, visual) = open_field_harness(cx);
    let palette = visual.update(|_, app| palette_for(app));
    let (composer_focus, normal_focus, _, _) = field_handles(&view, visual);

    // Tab into the composer field: no focus mark border, cursor only.
    support::press(visual, "tab");
    draw_settled(visual);
    assert!(is_focused(visual, &composer_focus));
    assert!(!mark_visible(
        visual,
        &composer_focus,
        ControlKind::ComposerField
    ));
    assert!(!has_focus_mark_quad(visual, WRAP_COMPOSER, palette));

    // Tab inside the composer moves focus to the next control.
    support::press(visual, "tab");
    draw_settled(visual);
    assert!(!is_focused(visual, &composer_focus));
    assert!(is_focused(visual, &normal_focus));

    // Clicking the composer focuses it without a focus mark border.
    let composer_bounds = visual.debug_bounds(WRAP_COMPOSER).expect("composer bounds");
    visual.simulate_click(composer_bounds.center(), Modifiers::none());
    draw_settled(visual);
    assert!(is_focused(visual, &composer_focus));
    assert!(!has_focus_mark_quad(visual, WRAP_COMPOSER, palette));
}

#[gpui::test]
fn b61_regular_text_field_shows_focus_mark_on_tab_and_click(cx: &mut TestAppContext) {
    let (view, visual) = open_field_harness(cx);
    let palette = visual.update(|_, app| palette_for(app));
    let (_, normal_focus, _, next_focus) = field_handles(&view, visual);

    // Focus by Tab.
    support::press(visual, "tab");
    support::press(visual, "tab");
    draw_settled(visual);
    assert!(is_focused(visual, &normal_focus));
    assert!(mark_visible(visual, &normal_focus, ControlKind::TextField));
    assert!(has_focus_mark_quad(visual, WRAP_NORMAL, palette));

    // Move away with pointer click on button, then click the regular field.
    let next_bounds = visual.debug_bounds(NEXT_BUTTON_ID).expect("next bounds");
    visual.simulate_click(next_bounds.center(), Modifiers::none());
    draw_settled(visual);
    assert!(is_focused(visual, &next_focus));

    let normal_bounds = visual.debug_bounds(WRAP_NORMAL).expect("normal bounds");
    visual.simulate_click(normal_bounds.center(), Modifiers::none());
    draw_settled(visual);
    assert!(is_focused(visual, &normal_focus));
    assert!(mark_visible(visual, &normal_focus, ControlKind::TextField));
    assert!(has_focus_mark_quad(visual, WRAP_NORMAL, palette));
}

#[gpui::test]
fn b60_b63_disabled_text_field_skipped_by_tab_and_click_does_not_focus(cx: &mut TestAppContext) {
    let (view, visual) = open_field_harness(cx);
    let (composer_focus, normal_focus, disabled_focus, next_focus) = field_handles(&view, visual);

    // Forward Tab skips disabled field: composer -> normal -> next -> composer.
    support::press(visual, "tab");
    draw_settled(visual);
    assert!(is_focused(visual, &composer_focus));

    support::press(visual, "tab");
    draw_settled(visual);
    assert!(is_focused(visual, &normal_focus));

    support::press(visual, "tab");
    draw_settled(visual);
    assert!(is_focused(visual, &next_focus));
    assert!(!is_focused(visual, &disabled_focus));

    // Shift+Tab skips disabled field backward: next -> normal.
    support::press(visual, "shift-tab");
    draw_settled(visual);
    assert!(is_focused(visual, &normal_focus));
    assert!(!is_focused(visual, &disabled_focus));

    // Pointer click on disabled field does not focus it.
    let disabled_bounds = visual.debug_bounds(WRAP_DISABLED).expect("disabled bounds");
    visual.simulate_click(disabled_bounds.center(), Modifiers::none());
    draw_settled(visual);
    assert!(!is_focused(visual, &disabled_focus));
}

#[gpui::test]
fn b60_open_chooser_popup_traps_tab_inside_popup(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (_dir, window, mut visual) = open_window(cx, "keys-composer-trap", |_| {});
    let projection = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m0",
            "permission_mode": "ask_first"
        },
        "runs": [],
        "items": [],
        "position": 1
    });
    setup_thread(&mut visual, window, projection);
    apply_environment(&mut visual, window, agent_environment("ready", 4));
    let palette = visual.update(|_, app| palette_for(app));

    let chooser_bounds = visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("chooser button");
    visual.simulate_click(chooser_bounds.center(), Modifiers::none());
    draw_settled(&mut visual);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );

    for step in 0..TAB_TRAP_STEPS {
        if step % 2 == 0 {
            support::press(&mut visual, "tab");
        } else {
            support::press(&mut visual, "shift-tab");
        }
        draw_settled(&mut visual);
        assert!(
            visual
                .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
                .is_some()
        );
        assert!(!composer_focused(&mut visual, window));
        assert!(!has_focus_mark_quad(
            &mut visual,
            chooser_texts::CHOOSER_CONTROL_ID,
            palette,
        ));
        assert!(!has_focus_mark_quad(
            &mut visual,
            chooser_texts::MODE_CONTROL_ID,
            palette,
        ));
        assert!(!has_focus_mark_quad(&mut visual, "composer-send", palette));
    }
}

#[gpui::test]
fn b60_b63_disabled_send_button_skipped_by_tab_and_click_does_nothing(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (dir, window, mut visual) = open_window(cx, "keys-composer-send-disabled", |_| {});
    let send_call = Arc::new(RecordingSendCall::new(dir.path()));
    let send_call_handle = send_call.clone();
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_send_call(send_call_handle);
    });
    let projection = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m0",
            "permission_mode": "ask_first"
        },
        "runs": [],
        "items": [],
        "position": 1
    });
    setup_thread(&mut visual, window, projection);
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    let palette = visual.update(|_, app| palette_for(app));

    assert!(visual.debug_bounds("composer-send").is_some());
    for _ in 0..MAX_TAB_STEPS {
        support::press(&mut visual, "tab");
        draw_settled(&mut visual);
        assert!(!has_focus_mark_quad(&mut visual, "composer-send", palette));
    }

    let send_bounds = visual.debug_bounds("composer-send").expect("send bounds");
    visual.simulate_click(send_bounds.center(), Modifiers::none());
    draw_settled(&mut visual);
    assert!(send_call.requests().is_empty());
    assert!(!has_focus_mark_quad(&mut visual, "composer-send", palette));
}

#[gpui::test]
fn b60_b63_disabled_chooser_button_skipped_by_tab_and_click_does_nothing(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (_dir, window, mut visual) = open_window(cx, "keys-composer-chooser-disabled", |_| {});
    let projection = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "permission_mode": "ask_first"
        },
        "runs": [],
        "items": [],
        "position": 1
    });
    setup_thread(&mut visual, window, projection);
    let palette = visual.update(|_, app| palette_for(app));

    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
            .is_some()
    );
    for _ in 0..MAX_TAB_STEPS {
        support::press(&mut visual, "tab");
        draw_settled(&mut visual);
        assert!(!has_focus_mark_quad(
            &mut visual,
            chooser_texts::CHOOSER_CONTROL_ID,
            palette,
        ));
    }

    let chooser_bounds = visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("chooser bounds");
    visual.simulate_click(chooser_bounds.center(), Modifiers::none());
    draw_settled(&mut visual);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_none()
    );
    assert!(!has_focus_mark_quad(
        &mut visual,
        chooser_texts::CHOOSER_CONTROL_ID,
        palette,
    ));
}

fn aria_description_for_label(tree: &str, label: &str) -> Option<String> {
    let root: Value = serde_json::from_str(tree).ok()?;
    root.get("nodes")?.as_object()?.values().find_map(|node| {
        let aria = node.get("aria")?;
        if aria.get("label")?.as_str() != Some(label) {
            return None;
        }
        aria.get("description")?.as_str().map(str::to_string)
    })
}

fn assert_aria_has_disabled(tree: &str, label: &str) {
    let desc = aria_description_for_label(tree, label)
        .unwrap_or_else(|| panic!("missing description for {label:?}"));
    assert!(
        desc.contains(DISABLED_DESCRIPTION),
        "expected Disabled in description for {label:?}, got {desc:?}"
    );
}

fn open_chooser_popup(visual: &mut VisualTestContext) {
    let chooser_bounds = visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("chooser button");
    visual.simulate_click(chooser_bounds.center(), Modifiers::none());
    draw_settled(visual);
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_MODE_CONTROL_ID)
            .is_some()
    );
}

#[gpui::test]
fn b60_b61_narrow_chooser_tab_reaches_mode_header_and_opens_modes(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (_dir, window, mut visual) = open_window(cx, "keys-composer-mode-header", |_| {});
    visual.simulate_resize(size(px(NARROW_WINDOW_WIDTH), px(NARROW_WINDOW_HEIGHT)));
    let projection = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m0",
            "permission_mode": "unrestricted"
        },
        "runs": [],
        "items": [],
        "position": 1
    });
    setup_thread(&mut visual, window, projection);
    apply_environment(&mut visual, window, agent_environment("ready", 4));
    let palette = visual.update(|_, app| palette_for(app));

    assert!(
        visual
            .debug_bounds(chooser_texts::MODE_CONTROL_ID)
            .is_none()
    );
    open_chooser_popup(&mut visual);
    verify_mode_header_tab_cycle(&mut visual, window, palette);
    choose_accept_edits_from_mode_header(&mut visual);
}

fn choose_accept_edits_from_mode_header(visual: &mut VisualTestContext) {
    support::press(visual, "enter");
    draw_settled(visual);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_some());
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_none()
    );
    support::press(visual, "up");
    draw_settled(visual);
    support::press(visual, "enter");
    draw_settled(visual);
    assert!(visual.debug_bounds(chooser_texts::MODE_LIST_ID).is_none());
    assert!(
        visual
            .debug_bounds(chooser_texts::MODE_CONTROL_ID)
            .is_some()
    );
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(chooser_texts::PERMISSION_MODE_ACCEPT_EDITS));
}

fn verify_mode_header_tab_cycle(
    visual: &mut VisualTestContext,
    window: gpui::AnyWindowHandle,
    palette: Palette,
) {
    support::press(visual, "tab");
    draw_settled(visual);
    assert!(has_focus_mark_quad(
        visual,
        chooser_texts::CHOOSER_MODE_CONTROL_ID,
        palette,
    ));
    assert!(!composer_focused(visual, window));
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );

    support::press(visual, "tab");
    draw_settled(visual);
    assert!(!has_focus_mark_quad(
        visual,
        chooser_texts::CHOOSER_MODE_CONTROL_ID,
        palette,
    ));
    assert!(!composer_focused(visual, window));
    assert!(
        visual
            .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
            .is_some()
    );

    support::press(visual, "shift-tab");
    draw_settled(visual);
    assert!(has_focus_mark_quad(
        visual,
        chooser_texts::CHOOSER_MODE_CONTROL_ID,
        palette,
    ));
    assert!(!composer_focused(visual, window));
}

#[gpui::test]
fn b60_chooser_tab_skips_disabled_mode_header_when_mode_unknown(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (_dir, window, mut visual) = open_window(cx, "keys-composer-mode-disabled", |_| {});
    visual.simulate_resize(size(px(NARROW_WINDOW_WIDTH), px(NARROW_WINDOW_HEIGHT)));
    with_main_view(&mut visual, window, |view, window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
        view.apply_catalog_data(live_catalog(&[THREAD_ID, OTHER_THREAD_ID]), cx);
        view.open_route(thread_route(THREAD_ID), window, cx);
    });
    draw_settled(&mut visual);
    apply_environment(&mut visual, window, agent_environment("ready", 4));
    let palette = visual.update(|_, app| palette_for(app));

    open_chooser_popup(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert_aria_has_disabled(&tree, chooser_texts::PERMISSION_MODE_LABEL);
    for step in 0..TAB_TRAP_STEPS {
        let key = if step % 2 == 0 { "tab" } else { "shift-tab" };
        support::press(&mut visual, key);
        draw_settled(&mut visual);
        assert!(
            visual
                .debug_bounds(chooser_texts::CHOOSER_LIST_ID)
                .is_some()
        );
        assert!(!has_focus_mark_quad(
            &mut visual,
            chooser_texts::CHOOSER_MODE_CONTROL_ID,
            palette,
        ));
        assert!(!composer_focused(&mut visual, window));
    }
}

#[gpui::test]
fn b70_disabled_welcome_primary_reports_disabled_description(cx: &mut TestAppContext) {
    let dir = TempDir::new("keys-composer-r8-welcome");
    install_runtime(cx, FileStateStore::new(dir.path()));
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    let empty = CatalogData {
        phase: CatalogPhase::Live,
        projects: Vec::new().into(),
        threads: Vec::new().into(),
    };
    let warning_env = match agent_environment("warning", 1) {
        raktar_app::environment_data::EnvironmentViewData::Live(parts) => {
            let mut updated = (*parts).clone();
            updated.startup_report = Arc::new(Some(json!({
                "start_folder": "/work",
                "start_folder_name": "work"
            })));
            raktar_app::environment_data::EnvironmentViewData::Live(Arc::new(updated))
        }
        other => other,
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        view.apply_catalog_data(empty, cx);
        view.apply_shell_event(ShellEvent::Environment(warning_env), Duration::ZERO, cx);
        view.poll_at(Duration::ZERO, cx);
    });
    draw_settled(&mut visual);
    assert!(visual.debug_bounds(WELCOME_START_PRIMARY_ID).is_some());
    let tree = support::a11y_tree(&mut visual);
    assert_aria_has_disabled(&tree, welcome_gate_texts::START_PRIMARY_ARIA_LABEL);
}

#[gpui::test]
fn b70_disabled_composer_stop_reports_disabled_description(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (_dir, window, mut visual, _calls) = open_running_thread(cx, "keys-composer-r8-stop");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
    });
    draw_settled(&mut visual);
    let tree = support::a11y_tree(&mut visual);
    assert_aria_has_disabled(&tree, stop_texts::STOP_ARIA_LABEL);
    let desc = aria_description_for_label(&tree, stop_texts::STOP_ARIA_LABEL)
        .expect("stop disabled description");
    assert!(
        desc.contains(stop_texts::STOP_DISABLED_CONNECTION),
        "missing stop reason in {desc:?}"
    );
}

#[gpui::test]
fn b70_disabled_send_and_locked_model_row_report_disabled_description(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (_dir, window, mut visual) = open_window(cx, "keys-composer-r8-send-model", |_| {});
    let projection = json!({
        "thread": {
            "thread_id": THREAD_ID,
            "provider": "local",
            "model": "m0",
            "permission_mode": "ask_first"
        },
        "runs": [],
        "items": [],
        "position": 1
    });
    setup_thread(&mut visual, window, projection);
    apply_environment(&mut visual, window, agent_environment("ready", 2));
    set_composer_text(&mut visual, window, &"a".repeat(BIG_CHARS));

    let send_tree = support::a11y_tree(&mut visual);
    assert_aria_has_disabled(&send_tree, composer_texts::SEND_ARIA_LABEL);
    let send_desc = aria_description_for_label(&send_tree, composer_texts::SEND_ARIA_LABEL)
        .expect("send disabled description");
    assert!(
        send_desc.contains("character over"),
        "missing over-limit reason in {send_desc:?}"
    );

    let chooser_bounds = visual
        .debug_bounds(chooser_texts::CHOOSER_CONTROL_ID)
        .expect("chooser button");
    visual.simulate_click(chooser_bounds.center(), Modifiers::none());
    draw_settled(&mut visual);

    let list_tree = support::a11y_tree(&mut visual);
    assert_aria_has_disabled(&list_tree, LOCKED_MODEL_ARIA_LABEL);
    let row_desc = aria_description_for_label(&list_tree, LOCKED_MODEL_ARIA_LABEL)
        .expect("model row disabled description");
    assert!(
        row_desc.contains(chooser_texts::MODEL_LOCKED_REASON),
        "missing locked reason in {row_desc:?}"
    );
}
