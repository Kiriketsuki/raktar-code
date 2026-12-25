mod support;

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Entity, FocusHandle, Hsla, Modifiers, Pixels,
    TestAppContext, VisualTestContext, Window, div, point, px, rgb,
};
use raktar_app::control_look::{
    control_focus_handle, focus_mark_visible, focus_origin_watcher, handle_window_tab,
    install_focus_origin,
};
use raktar_app::control_look_rule::ControlKind;
use raktar_app::dialog::{Dialog, DialogEvent, DialogView};
use raktar_app::file_preview_view::{FILE_PREVIEW_COPY_ID, FILE_PREVIEW_WRAP_ID};
use raktar_app::main_window::{AppRuntime, MainWindow, install_quit_observer, open_main_window};
use raktar_app::menu::{MenuEntry, MenuView};
use raktar_app::notice_view::{NoticeHost, StandingNoticeView};
use raktar_app::notices::{Notice, NoticeKind};
use raktar_app::picker_list::{PickerEntry, PickerListView};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::theme::{Palette, Theme, palette_for};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::WorkPanelTab;
use raktar_app::work_panel_view::{WORK_PANEL_PANEL_ID, WORK_PANEL_TOGGLE_ID};
use raktar_client::{CatalogPhase, FileContentResult, ThreadPhase};

const COLOR_TOLERANCE: f32 = 0.01;
const MIN_ALPHA: f32 = 0.9;
const ORIGIN_TOLERANCE: f32 = 2.0;
const EXTRA_DIALOG_TABS: usize = 4;
const WORK_PANEL_TAB_LIMIT: usize = 40;
const DISABLED_TAB_LIMIT: usize = 20;
const WIDE_WINDOW_WIDTH: i32 = 1400;
const NARROW_WINDOW_WIDTH: i32 = 1100;
const WINDOW_HEIGHT: i32 = 800;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-keys-overlay-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct DialogHarness {
    dialog: Entity<DialogView>,
    background: FocusHandle,
}

impl Render for DialogHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .on_key_down(|event, window, cx| {
                if handle_window_tab(event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(focus_origin_watcher())
            .child(div().id("dialog-bg").track_focus(&self.background))
            .child(self.dialog.clone())
    }
}

struct ListHarness<V: 'static> {
    list: Entity<V>,
    background: FocusHandle,
}

impl<V: Render + 'static> Render for ListHarness<V> {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .on_key_down(|event, window, cx| {
                if handle_window_tab(event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(focus_origin_watcher())
            .child(div().id("list-bg").track_focus(&self.background))
            .child(self.list.clone())
    }
}

struct ViewHarness<V: 'static> {
    root_focus: FocusHandle,
    view: Entity<V>,
}

impl<V: Render + 'static> Render for ViewHarness<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.focused(cx).is_none() {
            window.focus(&self.root_focus, cx);
        }
        div()
            .size_full()
            .relative()
            .track_focus(&self.root_focus)
            .on_key_down(|event, window, cx| {
                if handle_window_tab(event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(focus_origin_watcher())
            .child(self.view.clone())
    }
}

fn is_focused(cx: &mut VisualTestContext, handle: &FocusHandle) -> bool {
    cx.update(|window, _| handle.is_focused(window))
}

fn focused_handle(cx: &mut VisualTestContext) -> Option<FocusHandle> {
    cx.update(|window, app| window.focused(app))
}

fn borderless_mark_visible(cx: &mut VisualTestContext, kind: ControlKind) -> bool {
    cx.update(|window, app| {
        window
            .focused(app)
            .is_some_and(|handle| focus_mark_visible(&handle, kind, window, app))
    })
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
                && quad.border_color.a > MIN_ALPHA;
            let dx = (quad.bounds.origin.x.0 - bounds.origin.x.as_f32() * scale).abs();
            let dy = (quad.bounds.origin.y.0 - bounds.origin.y.as_f32() * scale).abs();
            matches_color && dx <= ORIGIN_TOLERANCE && dy <= ORIGIN_TOLERANCE
        })
    })
}

fn click_bounds(visual: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    let x = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.0;
    let y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.0;
    visual.simulate_click(point(px(x), px(y)), Modifiers::none());
    support::draw(visual);
}

fn active_palette(visual: &mut VisualTestContext) -> Palette {
    visual.update(|_, app| palette_for(app))
}

fn toggle_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-alt-b"
    } else {
        "ctrl-alt-b"
    }
}

fn with_main_view<R>(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    change: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
) -> R {
    visual
        .update_window(window, |root, window, cx| {
            let view = root
                .downcast::<MainWindow>()
                .map_err(|_| ())
                .expect("main view");
            view.update(cx, |view, cx| change(view, window, cx))
        })
        .expect("update main window")
}

fn open_main(
    cx: &mut TestAppContext,
    name: &str,
    width: i32,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    let placement = Placement {
        x: 0,
        y: 0,
        width,
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(Theme::light());
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(placement),
            Some(store),
            Instant::now(),
        ));
        install_quit_observer(app);
    });
    cx.update(open_main_window);
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.welcome_start_without_agent(cx);
        view.poll_at(Duration::ZERO, cx);
    });
    support::draw(&mut visual);
    (dir, window, visual)
}

fn thread_route(thread_id: &str) -> Route {
    Route::Thread {
        environment_id: "env-1".to_string(),
        thread_id: thread_id.to_string(),
    }
}

fn sample_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Work".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow::plain("t1", "p1", "Alpha")].into(),
    }
}

fn sample_thread_data() -> ThreadData {
    ThreadData {
        environment_id: None,
        thread_id: "t1".to_string(),
        revision: 0,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn preview_read_number(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    file_path: &str,
) -> u64 {
    let state = with_main_view(visual, window, |view, _window, _cx| {
        view.current_work_panel_state()
    });
    state
        .tabs()
        .iter()
        .find_map(|tab| match tab {
            WorkPanelTab::Preview {
                file_path: path,
                preview,
                ..
            } if path == file_path => Some(preview.read_number),
            _ => None,
        })
        .expect("preview tab")
}

#[gpui::test]
fn b60_b61_b63_dialog_tab_cycle_focus_mark_and_busy_trap(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let parts = support::open_parts(cx);
    let dialog = cx.update(|cx| cx.new(|cx| DialogView::new(cx, parts)));
    let background = cx.update(control_focus_handle);
    let dialog_for_view = dialog.clone();
    let bg_for_view = background.clone();
    let (_, visual) = cx.add_window_view(move |_window, _cx| DialogHarness {
        dialog: dialog_for_view,
        background: bg_for_view,
    });
    support::activate(visual);
    let mut events = visual.events::<DialogEvent, DialogView>(&dialog);
    visual.update(|window, cx| window.focus(&background, cx));
    dialog.update_in(visual, |dialog, window, cx| {
        dialog.open(
            Dialog::new("Delete", "Confirm action.", "Confirm"),
            window,
            cx,
        )
    });
    support::draw(visual);

    support::press(visual, "tab");
    support::draw(visual);
    let cancel_handle = focused_handle(visual).expect("cancel handle");
    assert_ne!(cancel_handle, background);
    assert!(borderless_mark_visible(visual, ControlKind::Button));

    support::press(visual, "tab");
    support::draw(visual);
    let confirm_handle = focused_handle(visual).expect("confirm handle");
    assert_ne!(confirm_handle, cancel_handle);
    assert_ne!(confirm_handle, background);
    assert!(borderless_mark_visible(visual, ControlKind::Button));

    for step in 0..EXTRA_DIALOG_TABS {
        support::press(visual, "tab");
        support::draw(visual);
        assert!(!is_focused(visual, &background));
        let expected = if step % 2 == 0 {
            &cancel_handle
        } else {
            &confirm_handle
        };
        assert!(is_focused(visual, expected));
        assert!(borderless_mark_visible(visual, ControlKind::Button));
    }

    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(is_focused(visual, &cancel_handle));
    assert!(borderless_mark_visible(visual, ControlKind::Button));

    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &confirm_handle));
    assert!(borderless_mark_visible(visual, ControlKind::Button));

    let confirm_bounds = visual
        .debug_bounds("dialog-confirm")
        .expect("confirm bounds");
    click_bounds(visual, confirm_bounds);
    assert_eq!(events.try_recv().ok(), Some(DialogEvent::Confirmed));
    assert!(is_focused(visual, &confirm_handle));
    assert!(!borderless_mark_visible(visual, ControlKind::Button));

    dialog.update_in(visual, |dialog, window, cx| {
        dialog.set_busy(true, window, cx)
    });
    support::draw(visual);
    for _ in 0..EXTRA_DIALOG_TABS {
        support::press(visual, "tab");
        support::draw(visual);
        assert!(!is_focused(visual, &background));
        assert!(!is_focused(visual, &cancel_handle));
        assert!(!is_focused(visual, &confirm_handle));
    }
    let confirm_bounds = visual.debug_bounds("dialog-confirm").expect("busy confirm");
    click_bounds(visual, confirm_bounds);
    assert!(events.try_recv().is_err());
}

#[gpui::test]
fn b60_b63_menu_and_picker_trap_tab_and_mark_disabled_rows(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let parts = support::open_parts(cx);
    let menu = cx.update(|cx| cx.new(|cx| MenuView::new(cx, parts.clone())));
    let background = cx.update(control_focus_handle);
    let menu_for_view = menu.clone();
    let bg_for_view = background.clone();
    let (_, visual) = cx.add_window_view(move |_window, _cx| ListHarness {
        list: menu_for_view,
        background: bg_for_view,
    });
    support::activate(visual);
    visual.update(|window, cx| window.focus(&background, cx));
    let menu_entries = vec![
        MenuEntry::new("Rename"),
        MenuEntry::new("Archive").disabled(),
    ];
    menu.update_in(visual, |menu, window, cx| {
        menu.open(menu_entries, window, cx)
    });
    support::draw(visual);
    support::press(visual, "tab");
    support::draw(visual);
    assert!(menu.read_with(visual, |menu, _| menu.is_open()));
    assert!(!is_focused(visual, &background));
    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(menu.read_with(visual, |menu, _| menu.is_open()));
    assert!(!is_focused(visual, &background));
    // U7: held Enter in MenuView chooses nothing.
    support::key_down(visual, "enter", true);
    support::key_up(visual, "enter");
    support::draw(visual);
    assert!(menu.read_with(visual, |menu, _| menu.is_open()));
    assert!(support::a11y_tree(visual).contains("\"description\": \"Disabled\""));

    let picker_parts = support::open_parts(cx);
    let picker = cx.update(|cx| cx.new(|cx| PickerListView::new(cx, picker_parts)));
    let picker_bg = cx.update(control_focus_handle);
    let picker_for_view = picker.clone();
    let picker_bg_for_view = picker_bg.clone();
    let (_, visual) = cx.add_window_view(move |_window, _cx| ListHarness {
        list: picker_for_view,
        background: picker_bg_for_view,
    });
    support::activate(visual);
    visual.update(|window, cx| window.focus(&picker_bg, cx));
    let picker_entries = vec![
        PickerEntry::new("Local"),
        PickerEntry::new("Away").disabled(),
    ];
    picker.update_in(visual, |picker, window, cx| {
        picker.open(picker_entries, Some(0), window, cx)
    });
    support::draw(visual);
    support::press(visual, "tab");
    support::draw(visual);
    assert!(picker.read_with(visual, |picker, _| picker.is_open()));
    assert!(!is_focused(visual, &picker_bg));
    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(picker.read_with(visual, |picker, _| picker.is_open()));
    assert!(!is_focused(visual, &picker_bg));
}

#[gpui::test]
fn b60_b61_notice_host_and_standing_notice_focus_marks(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let host_slot = Rc::new(std::cell::RefCell::new(None));
    let host_capture = host_slot.clone();
    let (_, visual) = cx.add_window_view(move |window, cx| {
        let host = cx.new(|cx| NoticeHost::new(window, cx));
        *host_capture.borrow_mut() = Some(host.clone());
        ViewHarness {
            root_focus: cx.focus_handle(),
            view: host,
        }
    });
    let host = host_slot.borrow().clone().expect("notice host");
    support::activate(visual);
    let palette = active_palette(visual);
    host.update_in(visual, |host, window, cx| {
        let notice = Notice::timed("n1", NoticeKind::Info, "Saved").with_copy("Copied value");
        host.push(notice, window, cx);
    });
    support::draw(visual);

    support::press(visual, "tab");
    support::draw(visual);
    let copy_handle = focused_handle(visual).expect("copy handle");
    assert!(borderless_mark_visible(visual, ControlKind::Button));
    support::press(visual, "tab");
    support::draw(visual);
    let close_handle = focused_handle(visual).expect("close handle");
    assert_ne!(close_handle, copy_handle);
    assert!(borderless_mark_visible(visual, ControlKind::Button));

    let copy_bounds = visual.debug_bounds("notice-copy-0").expect("copy bounds");
    click_bounds(visual, copy_bounds);
    assert!(is_focused(visual, &copy_handle));
    assert!(!borderless_mark_visible(visual, ControlKind::Button));

    let clicks = Rc::new(Cell::new(0));
    let clicks_in = clicks.clone();
    let retry_focus = cx.update(control_focus_handle);
    let standing = cx.update(|cx| {
        cx.new(|_| {
            StandingNoticeView::new(NoticeKind::Error, "Offline").with_retry(
                retry_focus,
                "Retry",
                "Retry connection",
                move |_, _, _| clicks_in.set(clicks_in.get() + 1),
            )
        })
    });
    let (_, visual) = cx.add_window_view(move |_window, cx| ViewHarness {
        root_focus: cx.focus_handle(),
        view: standing,
    });
    support::activate(visual);
    support::draw(visual);
    support::press(visual, "tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(
        visual,
        "standing-notice-retry",
        palette
    ));
    let retry_bounds = visual
        .debug_bounds("standing-notice-retry")
        .expect("retry bounds");
    click_bounds(visual, retry_bounds);
    assert_eq!(clicks.get(), 1);
    assert!(!has_focus_mark_quad(
        visual,
        "standing-notice-retry",
        palette
    ));
}

#[gpui::test]
fn b60_b61_work_panel_and_file_preview_tab_and_focus_marks(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "panel-preview-keys", WIDE_WINDOW_WIDTH);
    let palette = active_palette(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route("t1"), window, cx);
        view.apply_catalog_data(sample_catalog(), cx);
        view.apply_thread_data(Some(sample_thread_data()), cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, toggle_key());
    support::draw(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_work_panel_preview("src/main.rs", None, window, cx);
    });
    support::draw(&mut visual);
    let read_id = preview_read_number(&mut visual, window, "src/main.rs");
    let file_result = FileContentResult {
        file_path: "src/main.rs".to_string(),
        contents: "fn main() {}\n".to_string(),
        size_in_bytes: 13,
        is_truncated: false,
        is_read_only: None,
    };
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_work_panel_preview_result(read_id, Ok(file_result), cx);
    });
    support::draw(&mut visual);

    let tab_handle = focused_handle(&mut visual).expect("active tab focus");
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    let close_handle = focused_handle(&mut visual).expect("tab close focus");
    assert_ne!(close_handle, tab_handle);
    assert!(borderless_mark_visible(&mut visual, ControlKind::Button));

    let mut saw_wrap = false;
    let mut saw_copy = false;
    let mut saw_toggle = false;
    let mut saw_tab_mark = false;
    for _ in 0..WORK_PANEL_TAB_LIMIT {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
        if has_focus_mark_quad(&mut visual, FILE_PREVIEW_WRAP_ID, palette) {
            saw_wrap = true;
        }
        if has_focus_mark_quad(&mut visual, FILE_PREVIEW_COPY_ID, palette) {
            saw_copy = true;
        }
        if has_focus_mark_quad(&mut visual, WORK_PANEL_TOGGLE_ID, palette) {
            saw_toggle = true;
        }
        if is_focused(&mut visual, &tab_handle)
            && borderless_mark_visible(&mut visual, ControlKind::Row)
        {
            saw_tab_mark = true;
        }
        if saw_wrap && saw_copy && saw_toggle && saw_tab_mark {
            break;
        }
    }
    assert!(
        saw_wrap && saw_copy && saw_toggle && saw_tab_mark,
        "expected marks wrap={saw_wrap} copy={saw_copy} toggle={saw_toggle} tab={saw_tab_mark}"
    );

    let wrap_bounds = visual
        .debug_bounds(FILE_PREVIEW_WRAP_ID)
        .expect("wrap button bounds");
    click_bounds(&mut visual, wrap_bounds);
    assert!(!has_focus_mark_quad(
        &mut visual,
        FILE_PREVIEW_WRAP_ID,
        palette
    ));
    let has_focus = with_main_view(&mut visual, window, |view, window, _cx| {
        view.work_panel_has_focus(window)
    });
    assert!(
        has_focus,
        "work_panel_has_focus must report true when a file preview control is focused"
    );
    with_main_view(&mut visual, window, |view, window, cx| {
        view.close_active_work_panel_tab(window, cx);
    });
    support::draw(&mut visual);
    let after_close = focused_handle(&mut visual);
    assert!(
        after_close.is_some(),
        "closing a preview tab while its control has focus must move focus"
    );
}

#[gpui::test]
fn b60_b63_disabled_work_panel_toggle_is_skipped_and_ignores_click(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_main(cx, "disabled-toggle-keys", NARROW_WINDOW_WIDTH);
    let palette = active_palette(&mut visual);
    with_main_view(&mut visual, window, |view, window, cx| {
        view.open_route(thread_route("t1"), window, cx);
        view.apply_thread_data(Some(sample_thread_data()), cx);
    });
    support::draw(&mut visual);
    let toggle_focus = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.work_panel_toggle_focus().clone()
    });
    for _ in 0..DISABLED_TAB_LIMIT {
        support::press(&mut visual, "tab");
        support::draw(&mut visual);
        assert!(!is_focused(&mut visual, &toggle_focus));
        assert!(!has_focus_mark_quad(
            &mut visual,
            WORK_PANEL_TOGGLE_ID,
            palette
        ));
    }
    let bounds = visual
        .debug_bounds(WORK_PANEL_TOGGLE_ID)
        .expect("toggle bounds");
    click_bounds(&mut visual, bounds);
    assert!(visual.debug_bounds(WORK_PANEL_PANEL_ID).is_none());
    assert!(!is_focused(&mut visual, &toggle_focus));
}
