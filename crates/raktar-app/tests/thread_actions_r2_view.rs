//! Round 2 GPUI window tests for thread menu, inline rename, delete and saved text rules.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Bounds, Context, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window, point, px, size,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::{install_focus_origin, window_focus_origin};
use raktar_app::control_look_rule::FocusOrigin;
use raktar_app::draft_rows_view::draft_row_id;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::{Draft, SavedThreadTexts, ThreadTextEntry, ThreadTextKey};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::sidebar_discard_host::{thread_discard_id, thread_draft_mark_id};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::{SIDEBAR_ROW_HEIGHT, SIDEBAR_WIDTH, TOP_BAR_HEIGHT, Theme};
use raktar_app::thread_actions_texts::DELETE_FAILED_NOTICE_PREFIX;
use raktar_app::thread_delete_host::DeleteThreadCall;
use raktar_app::thread_delete_model::pick_next_thread_after_delete;
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_host::{RenameThreadCall, TOP_BAR_RENAME_FIELD_ID};
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::top_bar::{TOP_BAR_FREE_DRAG_ID, TOP_BAR_FREE_DRAG_MIN_WIDTH};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_view::WORK_PANEL_TOGGLE_ID;
use raktar_client::{
    CatalogPhase, ConnectionState, DeleteThreadInput, DeleteThreadReply, RenameThreadInput,
    ThreadPhase,
};
use serde_json::{Value, json};
use support::composer::{TempDir, with_main_view as with_main};

const ENV_ONE: &str = "env-1";
const P1: &str = "p1";
const P2: &str = "p2";
const T1: &str = "t1";
const T2: &str = "t2";
const T3: &str = "t3";
const TITLE1: &str = "Alpha Thread";
const TITLE2: &str = "Beta Thread";
const TITLE3: &str = "Gamma Thread";
const MENU_DEL: &str = "menu-entry-1";
const DIALOG_OK: &str = "dialog-confirm";
const BAR_TITLE: &str = "top-bar-thread-title";
const WIN_W: i32 = 1100;
const WIN_H: i32 = 700;
const NARROW_W: f32 = 480.0;
const SCROLL_DN: f32 = -2000.0;
const SCROLL_UP: f32 = 2000.0;
const LONG_COUNT: usize = 32;
const FRAMES: usize = 3;
const ZERO: Duration = Duration::ZERO;
const WRITE_LIMIT: Duration = Duration::from_secs(5);
const WRITE_STEP: Duration = Duration::from_millis(5);
const T_BASE: &str = "2027-01-01T00:00:00Z";

#[derive(Default)]
struct Calls {
    renames: Mutex<Vec<(String, RenameThreadInput)>>,
    deletes: Mutex<Vec<(String, DeleteThreadInput)>>,
}

impl RenameThreadCall for Calls {
    fn start_rename_thread(&self, id: String, input: RenameThreadInput) {
        self.renames.lock().expect("renames").push((id, input));
    }
}

impl DeleteThreadCall for Calls {
    fn start_delete_thread(&self, id: String, input: DeleteThreadInput) {
        self.deletes.lock().expect("deletes").push((id, input));
    }
}

struct Fix {
    dir: TempDir,
    win: AnyWindowHandle,
    vis: VisualTestContext,
    calls: Arc<Calls>,
}

impl Fix {
    fn with<R>(
        &mut self,
        f: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
    ) -> R {
        with_main(&mut self.vis, self.win, f)
    }
    fn draw(&mut self) {
        for _ in 0..FRAMES {
            support::draw(&mut self.vis);
        }
    }
    fn bounds(&mut self, id: &str) -> Option<Bounds<Pixels>> {
        support::bounds_of(&mut self.vis, id)
    }
    fn click_pos(&mut self, pos: Point<Pixels>, btn: MouseButton) {
        send_click(&mut self.vis, pos, btn, 1);
        self.draw();
    }
    fn click_id(&mut self, id: &str, btn: MouseButton) {
        let pos = self.bounds(id).expect("element bounds").center();
        self.click_pos(pos, btn);
    }
    fn click_row(&mut self, id: &str, btn: MouseButton) {
        self.click_id(&thread_row_id(id), btn);
    }
    fn dbl_title(&mut self) {
        let pos = self.bounds(BAR_TITLE).expect("bar title").center();
        send_click(&mut self.vis, pos, MouseButton::Left, 1);
        send_click(&mut self.vis, pos, MouseButton::Left, 2);
        self.draw();
    }
    fn press(&mut self, key: &'static str) {
        support::press(&mut self.vis, key);
        self.draw();
    }
    fn open_thread(&mut self, env: &str, id: &str, title: &str, proj: Option<Value>) {
        self.with(|v, w, cx| {
            v.open_route(route(env, id), w, cx);
            v.apply_thread_data(Some(tdata(id, title, proj)), cx);
        });
        self.draw();
    }
    fn cat(&mut self, rows: Vec<ThreadRow>) {
        self.with(|v, _, cx| v.apply_catalog_data(catalog(rows), cx));
        self.draw();
    }
    fn switch_env(&mut self, env: &str) {
        self.with(|v, _, cx| {
            set_conn(v, env, ConnectionState::Connected, cx);
            v.apply_catalog_data(catalog(base_rows()), cx);
        });
        self.draw();
    }
    fn start_ren(&mut self, id: &str, target: RenameTarget) {
        self.with(|v, w, cx| v.start_thread_rename(id, target, w, cx));
        self.draw();
    }
    fn req_del(&mut self, id: &str, confirm: bool) {
        self.with(|v, w, cx| {
            v.set_confirm_before_delete(confirm);
            v.request_thread_delete(id, w, cx);
        });
        self.draw();
    }
    fn del_reply(&mut self, cmd: String, cursor: i64) {
        let ev = ShellEvent::DeleteThread {
            command_id: cmd,
            result: Ok(DeleteThreadReply { cursor }),
        };
        self.with(|v, _, cx| v.apply_shell_event(ev, ZERO, cx));
        self.draw();
    }
    fn scroll(&mut self, dy: f32) {
        let pos = point(
            px(SIDEBAR_WIDTH / 2.0),
            px(TOP_BAR_HEIGHT + SIDEBAR_ROW_HEIGHT * 2.0),
        );
        let delta = ScrollDelta::Pixels(point(px(0.0), px(dy)));
        self.vis.simulate_event(ScrollEvent {
            position: pos,
            delta,
            ..Default::default()
        });
        self.draw();
    }
    fn flags(&mut self) -> (bool, bool, bool) {
        self.with(|v, _, cx| {
            (
                v.is_row_menu_open(),
                v.is_thread_rename_open(),
                v.is_delete_dialog_open(cx),
            )
        })
    }
    fn renames(&self) -> Vec<(String, RenameThreadInput)> {
        self.calls.renames.lock().expect("renames").clone()
    }
    fn deletes(&self) -> Vec<(String, DeleteThreadInput)> {
        self.calls.deletes.lock().expect("deletes").clone()
    }
    fn row_focused(&mut self, id: &str) -> bool {
        self.with(|v, w, _| {
            v.thread_row_focus_handle(id)
                .is_some_and(|h| h.is_focused(w))
        })
    }
    fn saved(&self, env: &str, id: &str) -> Option<String> {
        let key = ThreadTextKey::new(env, id);
        FileStateStore::new(self.dir.path())
            .load_state()
            .thread_texts
            .unsent_text(&key)
            .map(str::to_string)
    }
    fn wait_writes(&mut self) {
        let deadline = Instant::now() + WRITE_LIMIT;
        loop {
            let pending = self.with(|v, _, cx| {
                v.poll_state_writes_due(cx);
                v.state_writes_pending(cx)
            });
            self.vis.run_until_parked();
            if !pending {
                self.draw();
                return;
            }
            assert!(Instant::now() < deadline, "state writes timed out");
            std::thread::sleep(WRITE_STEP);
        }
    }
    fn assert_drag_clear(&mut self, sel: &str) {
        let t = self.bounds(sel).expect("target bounds");
        let d = self.bounds(TOP_BAR_FREE_DRAG_ID).expect("free drag");
        let hit = t.origin.x.as_f32() < d.right().as_f32()
            && t.right().as_f32() > d.origin.x.as_f32()
            && t.origin.y.as_f32() < d.bottom().as_f32()
            && t.bottom().as_f32() > d.origin.y.as_f32();
        assert!(!hit, "{sel} overlapped drag: {t:?} vs {d:?}");
        assert!(
            d.size.width.as_f32() >= TOP_BAR_FREE_DRAG_MIN_WIDTH,
            "drag narrow: {d:?}"
        );
    }
}

fn ts(s: &str) -> Timestamp {
    s.parse().expect("timestamp")
}
fn row(id: &str, proj: &str, title: &str, created: Option<&str>) -> ThreadRow {
    ThreadRow {
        thread_id: id.into(),
        project_id: proj.into(),
        title: title.into(),
        created_at: created.map(ts),
        updated_at: created.map(ts),
        ..ThreadRow::default()
    }
}
fn base_rows() -> Vec<ThreadRow> {
    vec![
        row(T1, P1, TITLE1, Some("2027-01-01T00:00:00Z")),
        row(T2, P1, TITLE2, Some("2027-01-02T00:00:00Z")),
        row(T3, P1, TITLE3, Some("2027-01-03T00:00:00Z")),
    ]
}
fn catalog(rows: Vec<ThreadRow>) -> CatalogData {
    let p = ProjectRow {
        project_id: P1.into(),
        title: "Harbor".into(),
        workspace_root: String::new(),
        updated_at: Some(ts(T_BASE)),
    };
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![p].into(),
        threads: rows.into(),
    }
}
fn route(env: &str, id: &str) -> Route {
    Route::Thread {
        environment_id: env.into(),
        thread_id: id.into(),
    }
}
fn tdata(id: &str, title: &str, proj: Option<Value>) -> ThreadData {
    ThreadData {
        thread_id: id.into(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(title.into()),
        note: None,
        projection: proj.map(Arc::new),
        item_overrides: None,
    }
}
fn set_conn(v: &mut MainWindow, env: &str, state: ConnectionState, cx: &mut Context<MainWindow>) {
    let view = LocalConnectionView {
        state,
        identity: Some(env.into()),
        ..LocalConnectionView::initial()
    };
    let snap = ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    };
    v.apply_shell_event(ShellEvent::Snapshot(snap), ZERO, cx);
}
fn seed_texts(env: &str, ids: &[&str]) -> SavedThreadTexts {
    let entry = |id: &str| ThreadTextEntry {
        text: format!("unsent-{id}"),
        message_id: None,
        notice_offered: false,
        sent_this_run: false,
    };
    let map = ids
        .iter()
        .map(|id| ((*id).to_string(), vec![entry(id)]))
        .collect();
    SavedThreadTexts {
        environments: BTreeMap::from([(env.to_string(), map)]),
    }
}
fn send_click(vis: &mut VisualTestContext, pos: Point<Pixels>, button: MouseButton, count: usize) {
    let modifiers = gpui::Modifiers::none();
    vis.simulate_event(MouseDownEvent {
        button,
        position: pos,
        modifiers,
        click_count: count,
        first_mouse: false,
    });
    vis.simulate_event(MouseUpEvent {
        button,
        position: pos,
        modifiers,
        click_count: count,
    });
}
fn open_fix(cx: &mut TestAppContext, name: &str, rows: Vec<ThreadRow>) -> Fix {
    open_fix_with(cx, name, rows, |_| {})
}
fn install_app(cx: &mut TestAppContext, store: FileStateStore) {
    let pl = Placement {
        x: 0,
        y: 0,
        width: WIN_W,
        height: WIN_H,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(DevicePreferences::defaults());
        app.set_global(Theme::light());
        install_focus_origin(app);
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(pl),
            Some(store),
            Instant::now(),
        ));
        open_main_window(app);
    });
    cx.run_until_parked();
}
fn open_fix_with(
    cx: &mut TestAppContext,
    name: &str,
    rows: Vec<ThreadRow>,
    prep: impl FnOnce(&FileStateStore),
) -> Fix {
    let dir = TempDir::new(name);
    let store = FileStateStore::new(dir.path());
    prep(&store);
    install_app(cx, store);
    let win = cx.windows()[0];
    let mut vis = VisualTestContext::from_window(win, cx);
    support::activate(&mut vis);
    let calls = Arc::new(Calls::default());
    let mut fix = Fix {
        dir,
        win,
        vis,
        calls: calls.clone(),
    };
    fix.with(|v, _, cx| {
        set_conn(v, ENV_ONE, ConnectionState::Connected, cx);
        v.welcome_start_without_agent(cx);
        v.set_rename_call(calls.clone());
        v.set_delete_call(calls);
        v.apply_catalog_data(catalog(rows), cx);
        v.poll_at(ZERO, cx);
    });
    fix.draw();
    fix
}

#[gpui::test]
fn d1_environment_identity_change_closes_menu_rename_and_dialog_and_blocks_cross_env_delete(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fix(cx, "r2-d1", base_rows());
    fix.click_row(T1, MouseButton::Right);
    assert!(fix.flags().0);
    fix.switch_env("env-2");
    assert!(!fix.flags().0);

    fix.start_ren(T1, RenameTarget::SidebarRow);
    fix.vis.simulate_input("Stale");
    fix.switch_env("env-3");
    assert!(!fix.flags().1 && fix.renames().is_empty());

    fix.req_del(T1, true);
    assert!(fix.flags().2);
    fix.switch_env("env-4");
    assert!(!fix.flags().2);

    fix.req_del(T1, false);
    let old_cmd = fix.deletes()[0].0.clone();
    fix.switch_env("env-5");
    fix.del_reply(old_cmd, 7);
    assert_eq!(fix.deletes().len(), 1);
    assert!(fix.with(|v, _, _| v.route_view().catalog().thread(T1).is_some()));
}

#[gpui::test]
fn d2_lost_connection_delete_resolves_on_reconnect_catalog_and_allows_retry(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T2]);
    let mut fix = open_fix_with(cx, "r2-d2", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.req_del(T1, false);
    fix.with(|v, _, cx| {
        set_conn(v, ENV_ONE, ConnectionState::Reconnecting, cx);
        set_conn(v, ENV_ONE, ConnectionState::Connected, cx);
    });
    fix.cat(base_rows());
    assert!(
        fix.with(|v, _, cx| v.notice_ids(cx))
            .iter()
            .any(|id| id.starts_with(DELETE_FAILED_NOTICE_PREFIX))
    );
    fix.req_del(T1, false);
    assert_eq!(fix.deletes().len(), 2);

    fix.open_thread(ENV_ONE, T2, TITLE2, None);
    fix.req_del(T2, false);
    fix.with(|v, _, cx| {
        set_conn(v, ENV_ONE, ConnectionState::Reconnecting, cx);
        set_conn(v, ENV_ONE, ConnectionState::Connected, cx);
    });
    let rem = vec![base_rows()[0].clone(), base_rows()[2].clone()];
    fix.cat(rem.clone());
    fix.cat(rem);
    fix.wait_writes();
    assert_eq!(fix.saved(ENV_ONE, T2), None);
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, T3));
}

#[gpui::test]
fn d3_delete_focus_preserves_moved_user_focus_and_mouse_delete_has_no_keyboard_mark(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T2, T3]);
    let mut fix = open_fix_with(cx, "r2-d3", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.open_thread(ENV_ONE, T2, TITLE2, None);
    fix.req_del(T1, false);
    fix.with(|v, w, cx| {
        let h = v
            .composer_view()
            .expect("comp")
            .read_with(cx, |c, cx| c.focus_handle(cx));
        w.focus(&h, cx);
    });
    fix.cat(base_rows()[1..].to_vec());
    assert!(fix.with(|v, w, cx| {
        v.composer_view()
            .is_some_and(|c| c.read_with(cx, |c, cx| c.focus_handle(cx).is_focused(w)))
    }));

    fix.click_row(T2, MouseButton::Right);
    fix.click_id(MENU_DEL, MouseButton::Left);
    fix.click_id(DIALOG_OK, MouseButton::Left);
    let extra = row("t0", P1, "Zero", Some("2027-01-04T00:00:00Z"));
    fix.cat(vec![extra, base_rows()[2].clone()]);
    assert_ne!(
        fix.vis.update(|w, cx| window_focus_origin(w, cx)),
        FocusOrigin::Keyboard
    );
    assert!(fix.bounds(&thread_discard_id(T3)).is_none());
    assert!(fix.row_focused(T3));
}

#[gpui::test]
fn d5_top_bar_title_and_rename_field_sit_outside_free_drag_and_narrow_keeps_drag_width(
    cx: &mut TestAppContext,
) {
    let long_title = "Very long thread title ".repeat(12);
    let mut fix = open_fix(cx, "r2-d5", vec![row(T1, P1, &long_title, Some(T_BASE))]);
    fix.open_thread(ENV_ONE, T1, &long_title, None);
    fix.assert_drag_clear(BAR_TITLE);
    fix.dbl_title();
    fix.assert_drag_clear(TOP_BAR_RENAME_FIELD_ID);
    fix.press("escape");

    fix.vis
        .simulate_resize(size(px(NARROW_W), px(WIN_H as f32)));
    fix.draw();
    fix.assert_drag_clear(BAR_TITLE);
    fix.dbl_title();
    fix.assert_drag_clear(TOP_BAR_RENAME_FIELD_ID);
}

#[gpui::test]
fn d6_top_bar_rename_blur_to_any_button_cancels_by_mouse_and_tab(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d6", base_rows());
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.dbl_title();
    fix.vis.simulate_input("Mouse Cancel");
    fix.click_id(WORK_PANEL_TOGGLE_ID, MouseButton::Left);
    assert!(!fix.flags().1 && fix.renames().is_empty());

    fix.dbl_title();
    fix.vis.simulate_input("Tab Cancel");
    fix.press("tab");
    assert!(!fix.flags().1 && fix.renames().is_empty());
}

#[gpui::test]
fn d7_retiring_thread_closes_menu_row_rename_and_dialog_and_keeps_saved_text(
    cx: &mut TestAppContext,
) {
    let seeded = seed_texts(ENV_ONE, &[T1]);
    let mut fix = open_fix_with(cx, "r2-d7", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    let mut retired = base_rows();
    retired[0].retired = true;

    fix.click_row(T1, MouseButton::Right);
    assert!(fix.flags().0);
    fix.cat(retired.clone());
    assert!(!fix.flags().0);

    fix.cat(base_rows());
    fix.start_ren(T1, RenameTarget::SidebarRow);
    assert!(fix.flags().1);
    fix.cat(retired.clone());
    assert!(!fix.flags().1);

    fix.cat(base_rows());
    fix.req_del(T1, true);
    assert!(fix.flags().2);
    fix.cat(retired);
    assert!(!fix.flags().2);
    fix.wait_writes();
    assert_eq!(fix.saved(ENV_ONE, T1).as_deref(), Some("unsent-t1"));
}

#[gpui::test]
fn d8_scrolled_out_rename_commits_on_focus_change_and_route_change(cx: &mut TestAppContext) {
    let rows: Vec<_> = (0..LONG_COUNT)
        .map(|i| {
            row(
                &format!("t-{i:02}"),
                P1,
                &format!("Thread {i:02}"),
                Some(T_BASE),
            )
        })
        .collect();
    let mut fix = open_fix(cx, "r2-d8", rows);
    fix.start_ren("t-00", RenameTarget::SidebarRow);
    fix.vis.simulate_input("Scroll Focus");
    fix.scroll(SCROLL_DN);
    assert!(fix.bounds(&thread_row_id("t-00")).is_none());
    fix.with(|v, w, cx| {
        let h = v.new_thread_button_focus().clone();
        w.focus(&h, cx);
    });
    fix.draw();
    assert!(!fix.flags().1 && fix.renames().len() == 1);
    assert_eq!(fix.renames()[0].1.title, "Scroll Focus");

    fix.scroll(SCROLL_UP);
    fix.start_ren("t-00", RenameTarget::SidebarRow);
    fix.vis.simulate_input("Scroll Route");
    fix.scroll(SCROLL_DN);
    fix.open_thread(ENV_ONE, "t-01", "Thread 01", None);
    assert!(!fix.flags().1 && fix.renames().len() == 2);
    assert_eq!(fix.renames()[1].1.title, "Scroll Route");
}

#[gpui::test]
fn d9_second_rename_commits_first_open_rename(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d9", base_rows());
    fix.start_ren(T1, RenameTarget::SidebarRow);
    fix.vis.simulate_input("First Rename");
    fix.start_ren(T2, RenameTarget::SidebarRow);
    assert_eq!(fix.renames().len(), 1);
    assert_eq!(fix.renames()[0].1.thread_id, T1);
    assert_eq!(fix.renames()[0].1.title, "First Rename");
    let val = fix.with(|v, _, cx| v.thread_rename_field().expect("field").read(cx).value());
    assert!(fix.flags().1 && val == TITLE2);
}

#[gpui::test]
fn d11_double_click_delete_below_pointer_and_held_key_never_confirm_dialog(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fix(cx, "r2-d11", base_rows());
    fix.req_del(T1, true);
    let ok_pos = fix.bounds(DIALOG_OK).expect("ok").center();
    fix.press("escape");

    fix.click_row(T1, MouseButton::Right);
    let del_pos = fix.bounds(MENU_DEL).expect("del").center();
    send_click(&mut fix.vis, del_pos, MouseButton::Left, 1);
    send_click(&mut fix.vis, ok_pos, MouseButton::Left, 2);
    support::key_down(&mut fix.vis, "enter", true);
    support::key_up(&mut fix.vis, "enter");
    fix.draw();
    assert!(fix.flags().2 && fix.deletes().is_empty());

    fix.click_pos(ok_pos, MouseButton::Left);
    assert_eq!(fix.deletes().len(), 1);
}

#[gpui::test]
fn d12_menu_closed_by_missing_row_focuses_nearest_visible_row(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d12", base_rows());
    fix.click_row(T2, MouseButton::Right);
    assert!(fix.flags().0);
    fix.cat(vec![base_rows()[0].clone(), base_rows()[2].clone()]);
    assert!(!fix.flags().0);
    let on_root = fix.with(|v, w, _| v.root_focus().is_focused(w));
    assert!(!on_root && (fix.row_focused(T1) || fix.row_focused(T3)));
}

#[gpui::test]
fn d13_narrow_window_open_thread_delete_closes_sidebar_overlay(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d13", base_rows());
    fix.vis
        .simulate_resize(size(px(NARROW_W), px(WIN_H as f32)));
    fix.draw();
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    fix.with(|v, w, cx| {
        v.toggle_sidebar(w, cx);
        assert!(v.sidebar_frame().overlay_open());
    });
    fix.req_del(T1, false);
    let cmd = fix.deletes()[0].0.clone();
    fix.cat(base_rows()[1..].to_vec());
    fix.del_reply(cmd, 2);
    assert!(!fix.with(|v, _, _| v.sidebar_frame().overlay_open()));
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, T3));
}

#[gpui::test]
fn d14_b27_missing_times_equal_times_and_own_project_exclusion(_cx: &mut TestAppContext) {
    let missing = catalog(vec![
        row(T1, P1, "D", None),
        row("a", P1, "A", None),
        row("z", P1, "Z", None),
    ]);
    assert_eq!(
        pick_next_thread_after_delete(T1, P1, &missing).as_deref(),
        Some("z")
    );
    let equal = catalog(vec![
        row(T1, P1, "D", Some(T_BASE)),
        row("m", P1, "M", Some(T_BASE)),
        row("q", P1, "Q", Some(T_BASE)),
    ]);
    assert_eq!(
        pick_next_thread_after_delete(T1, P1, &equal).as_deref(),
        Some("q")
    );
    let other = catalog(vec![
        row(T1, P1, "D", Some("2027-01-01T00:00:00Z")),
        row(T2, P2, "O", Some("2027-01-09T00:00:00Z")),
    ]);
    assert_eq!(pick_next_thread_after_delete(T1, P1, &other), None);
}

#[gpui::test]
fn d14_no_menu_and_no_f2_on_draft_row(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d14-draft", base_rows());
    let draft = Draft {
        draft_id: "d1".into(),
        environment_id: ENV_ONE.into(),
        project_id: P1.into(),
        created_at_ms: 1000,
        text: "Draft body".into(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    };
    fix.with(|v, _, cx| v.seed_picture_drafts(vec![draft], cx));
    fix.draw();
    fix.click_id(&draft_row_id("d1"), MouseButton::Right);
    assert!(!fix.flags().0);
    fix.with(|v, w, cx| {
        let h = v.draft_row_focus_handle("d1").expect("draft focus");
        w.focus(&h, cx);
    });
    fix.press("f2");
    assert!(!fix.flags().1);
    fix.press("shift-f10");
    assert!(!fix.flags().0);
}

#[gpui::test]
fn d14_sidebar_rename_blur_to_button_commits(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d14-btn", base_rows());
    fix.start_ren(T1, RenameTarget::SidebarRow);
    fix.vis.simulate_input("Button Commit");
    fix.click_id(WORK_PANEL_TOGGLE_ID, MouseButton::Left);
    assert!(!fix.flags().1 && fix.renames().len() == 1);
    assert_eq!(fix.renames()[0].1.title, "Button Commit");
}

#[gpui::test]
fn d14_delete_thread_with_running_work_and_waiting_approval(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d14-run", base_rows());
    let body = json!({"request_id": "req-1", "kind": "command", "detail": "run", "reason": null, "paths_unknown": false, "started_at": T_BASE});
    let req = json!({"item_id": "request:req-1", "thread_id": T1, "run_id": "r1", "ordinal": 1, "type": "approval_request", "status": "pending", "body": body, "updated_at": T_BASE});
    let proj = json!({"thread": {"thread_id": T1, "title": TITLE1}, "runs": [{"run_id": "r1", "user_message_id": "m1", "status": "running"}], "pending_requests": [req], "items": []});
    fix.open_thread(ENV_ONE, T1, TITLE1, Some(proj));
    fix.click_row(T1, MouseButton::Right);
    fix.click_id(MENU_DEL, MouseButton::Left);
    fix.click_id(DIALOG_OK, MouseButton::Left);
    assert_eq!(fix.deletes().len(), 1);
    fix.cat(base_rows()[1..].to_vec());
    assert_eq!(fix.with(|v, _, _| v.route().clone()), route(ENV_ONE, T3));
}

#[gpui::test]
fn d15_scope_loss_closes_menu_and_closed_menu_never_traps_tab(cx: &mut TestAppContext) {
    let mut fix = open_fix(cx, "r2-d15", base_rows());
    fix.click_row(T1, MouseButton::Right);
    assert!(fix.flags().0);
    fix.with(|v, w, cx| {
        v.set_state_operate(false, w, cx);
        let h = v.thread_row_focus_handle(T1).expect("row handle");
        w.focus(&h, cx);
    });
    fix.draw();
    assert!(!fix.flags().0);
    fix.press("tab");
    assert!(!fix.row_focused(T1));
}

#[gpui::test]
fn d16_right_click_sets_pointer_focus_without_keyboard_discard_mark(cx: &mut TestAppContext) {
    let seeded = seed_texts(ENV_ONE, &[T1]);
    let mut fix = open_fix_with(cx, "r2-d16", base_rows(), move |s| {
        s.save_thread_texts(&seeded).expect("seed")
    });
    fix.click_row(T1, MouseButton::Right);
    assert!(fix.flags().0);
    assert_eq!(
        fix.vis.update(|w, cx| window_focus_origin(w, cx)),
        FocusOrigin::Pointer
    );
    assert!(fix.bounds(&thread_discard_id(T1)).is_none());
    fix.press("escape");
    assert!(!fix.flags().0 && fix.row_focused(T1));
    assert!(fix.bounds(&thread_discard_id(T1)).is_none());
}

#[gpui::test]
fn d17_d19_open_thread_delete_empties_composer_and_clears_sidebar_draft_mark(
    cx: &mut TestAppContext,
) {
    let mut fix = open_fix(cx, "r2-d17-d19", base_rows());
    fix.open_thread(ENV_ONE, T1, TITLE1, None);
    support::composer::set_composer_text(&mut fix.vis, fix.win, "Composer Draft");
    fix.wait_writes();
    assert!(fix.bounds(&thread_draft_mark_id(T1)).is_some());
    assert_eq!(fix.saved(ENV_ONE, T1).as_deref(), Some("Composer Draft"));

    fix.with(|v, _, _| v.set_next_delete_navigation_error(Some("stay".into())));
    fix.req_del(T1, false);
    let cmd = fix.deletes()[0].0.clone();
    fix.del_reply(cmd, 4);
    fix.wait_writes();
    assert_eq!(
        support::composer::composer_text(&mut fix.vis, fix.win).as_deref(),
        Some("")
    );
    assert!(fix.bounds(&thread_draft_mark_id(T1)).is_none());
    assert_eq!(fix.saved(ENV_ONE, T1), None);
}
