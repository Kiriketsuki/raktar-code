//! Shared GPUI fixture and helpers for thread action window tests.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, Bounds, Context, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, Window, point, px,
};
use jiff::Timestamp;
use raktar_app::catalog_data::{CatalogData, ProjectRow, ThreadData, ThreadRow};
use raktar_app::control_look::install_focus_origin;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::{SavedThreadTexts, ThreadTextEntry, ThreadTextKey};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::DevicePreferences;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::{ShellEvent, ShellHandle, ShellSnapshot};
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::{
    SCROLL_BAR_HIT_WIDTH, SIDEBAR_ROW_HEIGHT, SIDEBAR_WIDTH, TOP_BAR_HEIGHT, Theme,
};
use raktar_app::thread_delete_host::DeleteThreadCall;
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_host::RenameThreadCall;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::top_bar::{TOP_BAR_FREE_DRAG_ID, TOP_BAR_FREE_DRAG_MIN_WIDTH};
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{
    CatalogPhase, ClientError, ConnectionState, DeleteThreadInput, DeleteThreadReply,
    RenameThreadInput, ThreadPhase,
};
use serde_json::Value;

use super::composer::{TempDir, with_main_view as with_main};

pub const ENV_ONE: &str = "env-1";
pub const P1: &str = "p1";
pub const T1: &str = "t1";
pub const T2: &str = "t2";
pub const TH_C: &str = "th-c";
pub const TITLE1: &str = "Alpha Thread";
pub const TITLE2: &str = "Beta Thread";
pub const TITLE3: &str = "Gamma Thread";
pub const MENU_DEL: &str = "menu-entry-1";
pub const DIALOG_OK: &str = "dialog-confirm";
pub const BAR_TITLE: &str = "top-bar-thread-title";
pub const WIN_W: i32 = 1100;
pub const WIN_H: i32 = 700;
pub const NARROW_W: f32 = 480.0;
pub const SCROLL_DN: f32 = -2000.0;
pub const SCROLL_UP: f32 = 2000.0;
pub const LONG_COUNT: usize = 32;
pub const FRAMES: usize = 3;
pub const ZERO: Duration = Duration::ZERO;
pub const WRITE_LIMIT: Duration = Duration::from_secs(5);
pub const WRITE_STEP: Duration = Duration::from_millis(5);
pub const T_BASE: &str = "2027-01-01T00:00:00Z";

#[derive(Default)]
pub struct Calls {
    pub renames: Mutex<Vec<(String, RenameThreadInput)>>,
    pub deletes: Mutex<Vec<(String, DeleteThreadInput)>>,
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

pub struct Fix {
    pub dir: TempDir,
    pub win: AnyWindowHandle,
    pub vis: VisualTestContext,
    pub calls: Arc<Calls>,
}

impl Fix {
    pub fn with<R>(
        &mut self,
        f: impl FnOnce(&mut MainWindow, &mut Window, &mut Context<MainWindow>) -> R,
    ) -> R {
        with_main(&mut self.vis, self.win, f)
    }
    pub fn draw(&mut self) {
        for _ in 0..FRAMES {
            super::draw(&mut self.vis);
        }
    }
    pub fn bounds(&mut self, id: &str) -> Option<Bounds<Pixels>> {
        super::bounds_of(&mut self.vis, id)
    }
    pub fn click_pos(&mut self, pos: Point<Pixels>, btn: MouseButton) {
        send_click(&mut self.vis, pos, btn, 1);
        self.draw();
    }
    pub fn click_id(&mut self, id: &str, btn: MouseButton) {
        let pos = self.bounds(id).expect("element bounds").center();
        self.click_pos(pos, btn);
    }
    pub fn click_row(&mut self, id: &str, btn: MouseButton) {
        self.click_id(&thread_row_id(id), btn);
    }
    pub fn dbl_title(&mut self) {
        let pos = self.bounds(BAR_TITLE).expect("bar title").center();
        send_click(&mut self.vis, pos, MouseButton::Left, 1);
        send_click(&mut self.vis, pos, MouseButton::Left, 2);
        self.draw();
    }
    pub fn press(&mut self, key: &'static str) {
        super::press(&mut self.vis, key);
        self.draw();
    }
    pub fn open_thread(&mut self, env: &str, id: &str, title: &str, proj: Option<Value>) {
        let mut data = tdata(id, title, proj);
        data.environment_id = Some(env.to_string());
        self.with(|v, w, cx| {
            v.open_route(route(env, id), w, cx);
            v.apply_thread_data(Some(data), cx);
        });
        self.draw();
    }
    pub fn cat(&mut self, rows: Vec<ThreadRow>) {
        self.with(|v, _, cx| v.apply_catalog_data(catalog(rows), cx));
        self.draw();
    }
    pub fn reconnect(&mut self, env: &str) {
        self.with(|v, _, cx| {
            set_conn(v, None, ConnectionState::Reconnecting, cx);
            set_conn(v, Some(env), ConnectionState::Connected, cx);
        });
    }
    pub fn switch_env(&mut self, env: &str) {
        let same = self.with(|v, _, _| v.connection_identity() == Some(env));
        self.reconnect(env);
        if !same {
            let calls = self.calls.clone();
            self.with(|v, _, cx| {
                v.welcome_start_without_agent(cx);
                v.set_rename_call(calls.clone());
                v.set_delete_call(calls);
            });
        }
        self.cat(base_rows());
    }
    pub fn start_ren(&mut self, id: &str, target: RenameTarget) {
        self.with(|v, w, cx| v.start_thread_rename(id, target, w, cx));
        self.draw();
    }
    pub fn req_del(&mut self, id: &str, confirm: bool) {
        self.with(|v, w, cx| {
            v.set_confirm_before_delete(confirm);
            v.request_thread_delete(id, w, cx);
        });
        self.draw();
    }
    pub fn del_reply(&mut self, cmd: String, cursor: i64) {
        self.del_res(cmd, Ok(DeleteThreadReply { cursor }));
    }
    pub fn del_res(&mut self, cmd: String, result: Result<DeleteThreadReply, ClientError>) {
        let ev = ShellEvent::DeleteThread {
            command_id: cmd,
            result,
        };
        self.with(|v, _, cx| v.apply_shell_event(ev, ZERO, cx));
        self.draw();
    }
    pub fn scroll(&mut self, dy: f32) {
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
    pub fn flags(&mut self) -> (bool, bool, bool) {
        self.with(|v, _, cx| {
            (
                v.is_row_menu_open(),
                v.is_thread_rename_open(),
                v.is_delete_dialog_open(cx),
            )
        })
    }
    pub fn renames(&self) -> Vec<(String, RenameThreadInput)> {
        self.calls.renames.lock().expect("renames").clone()
    }
    pub fn deletes(&self) -> Vec<(String, DeleteThreadInput)> {
        self.calls.deletes.lock().expect("deletes").clone()
    }
    pub fn row_focused(&mut self, id: &str) -> bool {
        self.with(|v, w, _| {
            v.thread_row_focus_handle(id)
                .is_some_and(|h| h.is_focused(w))
        })
    }
    pub fn focused_element_id(&mut self) -> Option<String> {
        let tree = super::a11y_tree(&mut self.vis);
        let root: Value = serde_json::from_str(&tree).ok()?;
        let key = root.get("gpui_focus")?.as_str()?;
        root.get("nodes")?
            .get(key)?
            .get("element_id")?
            .as_str()
            .map(super::normalize_element_id)
            .map(str::to_string)
    }
    pub fn saved(&self, env: &str, id: &str) -> Option<String> {
        let key = ThreadTextKey::new(env, id);
        FileStateStore::new(self.dir.path())
            .load_state()
            .thread_texts
            .unsent_text(&key)
            .map(str::to_string)
    }
    pub fn wait_writes(&mut self) {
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
    pub fn assert_drag_clear(&mut self, sel: &str) {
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

pub fn ts(s: &str) -> Timestamp {
    s.parse().expect("timestamp")
}
pub fn row(id: &str, proj: &str, title: &str, created: Option<&str>) -> ThreadRow {
    ThreadRow {
        thread_id: id.into(),
        project_id: proj.into(),
        title: title.into(),
        created_at: created.map(ts),
        updated_at: created.map(ts),
        ..ThreadRow::default()
    }
}
pub fn base_rows() -> Vec<ThreadRow> {
    vec![
        row(T1, P1, TITLE1, Some("2027-01-01T00:00:00Z")),
        row(T2, P1, TITLE2, Some("2027-01-02T00:00:00Z")),
        row(TH_C, P1, TITLE3, Some("2027-01-03T00:00:00Z")),
    ]
}
pub fn catalog(rows: Vec<ThreadRow>) -> CatalogData {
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
pub fn route(env: &str, id: &str) -> Route {
    Route::Thread {
        environment_id: env.into(),
        thread_id: id.into(),
    }
}
pub fn tdata(id: &str, title: &str, proj: Option<Value>) -> ThreadData {
    ThreadData {
        environment_id: Some(ENV_ONE.to_string()),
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
pub fn set_conn(
    v: &mut MainWindow,
    env: Option<&str>,
    state: ConnectionState,
    cx: &mut Context<MainWindow>,
) {
    let view = LocalConnectionView {
        state,
        identity: env.map(str::to_string),
        ..LocalConnectionView::initial()
    };
    let snap = ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    };
    v.apply_shell_event(ShellEvent::Snapshot(snap), ZERO, cx);
}
pub fn seed_texts(env: &str, ids: &[&str]) -> SavedThreadTexts {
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
pub fn send_click(
    vis: &mut VisualTestContext,
    pos: Point<Pixels>,
    button: MouseButton,
    count: usize,
) {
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
pub fn overlap_center(a: Bounds<Pixels>, b: Bounds<Pixels>) -> Option<Point<Pixels>> {
    let left = a.origin.x.max(b.origin.x);
    let right = a.right().min(b.right());
    let top = a.origin.y.max(b.origin.y);
    let bottom = a.bottom().min(b.bottom());
    (left < right && top < bottom).then(|| point((left + right) / 2.0, (top + bottom) / 2.0))
}
pub fn find_overlapping_menu_delete(
    fix: &mut Fix,
    count: usize,
    ok_bounds: Bounds<Pixels>,
) -> Point<Pixels> {
    for i in 0..count {
        let Some(rb) = fix.bounds(&thread_row_id(&format!("t-{i:02}"))) else {
            continue;
        };
        fix.click_pos(
            point(rb.right() - px(SCROLL_BAR_HIT_WIDTH + 8.0), rb.center().y),
            MouseButton::Right,
        );
        if let Some(hit) = fix
            .bounds(MENU_DEL)
            .and_then(|d| overlap_center(d, ok_bounds))
        {
            return hit;
        }
        fix.press("escape");
    }
    panic!("MENU_DEL did not overlap DIALOG_OK at any row")
}
pub fn open_fix(cx: &mut TestAppContext, name: &str, rows: Vec<ThreadRow>) -> Fix {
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
pub fn open_fix_with(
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
    super::activate(&mut vis);
    let calls = Arc::new(Calls::default());
    let mut fix = Fix {
        dir,
        win,
        vis,
        calls: calls.clone(),
    };
    fix.with(|v, _, cx| {
        set_conn(v, Some(ENV_ONE), ConnectionState::Connected, cx);
        v.welcome_start_without_agent(cx);
        v.set_rename_call(calls.clone());
        v.set_delete_call(calls);
        v.apply_catalog_data(catalog(rows), cx);
        v.poll_at(ZERO, cx);
    });
    fix.draw();
    fix
}
