//! End-to-end window replacement tests across server identity change via `LocalConnectionShell`.
//! Covers review cases: open thread with t1 on B, open thread with t1 absent on B,
//! open draft of A across change, and late `ProjectCreate` / `SendMessage` replies of A.

#[path = "support/identity_relay.rs"]
mod identity_relay;
mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext, px, size};
use identity_relay::{
    POLL_STEP, PROJECT_TITLE, RealServer, SwitchRelay, THREAD_ID, WAIT_LIMIT,
    create_switch_launcher, distinct_port, free_port, insert_unsent, lock_tests, make_draft,
    run_future, seed_server_thread, spawn_shell_from_launcher, start_raw_client,
    wait_client_identity,
};
use raktar_app::add_step;
use raktar_app::add_step_model::{ProjectCreateCall, ProjectCreateRequest};
use raktar_app::local_state::SavedThreadTexts;
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::route_view::{Route, RouteResult};
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_app::startup_secret::StartupSecret;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::thread_list_view::thread_row_id;
use raktar_app::thread_rename_model::RenameTarget;
use raktar_app::welcome_gate_view::WELCOME_RELOAD_ID;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ClientError, CreateProjectInput, ThreadPhase};
use support::composer;

const WIN_W: i32 = 1_100;
const WIN_H: i32 = 720;
const TITLE_A: &str = "Server A Thread";
const TITLE_B: &str = "Server B Thread";
const MSG_ID_A: &str = "msg-win-a";
const MSG_ID_B: &str = "msg-win-b";
const ROW_TEXT_A: &str = "Open thread row from server A";
const ROW_TEXT_B: &str = "Open thread row from server B";
const UNSENT_A: &str = "Unsent composer text on A";
const UNSENT_B: &str = "Unsent composer text on B";
const DRAFT_ID_A: &str = "draft-open-a";
const DRAFT_TEXT_A: &str = "Draft text owned by project A";
const PROJ_A: &str = "proj-only-a";
const PROJ_B: &str = "proj-only-b";

struct LiveWindowRig {
    // Stop visual context, relay, and real servers before TempDir fields drop and remove folders.
    visual: VisualTestContext,
    relay: SwitchRelay,
    _server_a: RealServer,
    server_b: RealServer,
    _home_a: composer::TempDir,
    _home_b: composer::TempDir,
    _ws_a: composer::TempDir,
    _ws_b: composer::TempDir,
    _shell_home: composer::TempDir,
    app_dir: composer::TempDir,
    env_a: String,
    env_b: String,
    window: AnyWindowHandle,
}

fn read_identity(base_url: &str, secret: StartupSecret) -> String {
    let (client, updates) = start_raw_client(base_url, secret);
    let identity = wait_client_identity(&updates);
    client.shutdown().expect("shutdown identity client");
    identity
}

fn seed_project_only(
    base_url: &str,
    secret: StartupSecret,
    workspace: &Path,
    cmd_project: &str,
    project_id: &str,
) -> String {
    let (client, updates) = start_raw_client(base_url, secret);
    let identity = wait_client_identity(&updates);
    let input = CreateProjectInput {
        project_id: project_id.to_string(),
        title: PROJECT_TITLE.to_string(),
        workspace_root: workspace.to_string_lossy().into_owned(),
        create_folder: true,
    };
    run_future(client.create_project(cmd_project, input), "project").expect("create project");
    client.shutdown().expect("shutdown project client");
    identity
}

fn open_window_with_shell(
    cx: &mut TestAppContext,
    app_dir: &Path,
    shell: ShellHandle,
) -> (AnyWindowHandle, VisualTestContext) {
    let placement = Placement {
        x: 0,
        y: 0,
        width: WIN_W,
        height: WIN_H,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            Some(shell),
            PlacementTracker::new(placement),
            Some(FileStateStore::new(app_dir)),
            Instant::now(),
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    visual.simulate_resize(size(px(WIN_W as f32), px(WIN_H as f32)));
    support::activate(&mut visual);
    support::draw(&mut visual);
    (window, visual)
}

fn start_rig(
    cx: &mut TestAppContext,
    prefix: &str,
    seed_a: impl FnOnce(&str, StartupSecret, &Path) -> String,
    seed_b: impl FnOnce(&str, StartupSecret, &Path) -> String,
    prep_store: impl FnOnce(&Path, &str, &str),
) -> LiveWindowRig {
    let home_a = composer::TempDir::new(&format!("{prefix}-ha"));
    let home_b = composer::TempDir::new(&format!("{prefix}-hb"));
    let ws_a = composer::TempDir::new(&format!("{prefix}-wa"));
    let ws_b = composer::TempDir::new(&format!("{prefix}-wb"));
    let shell_home = composer::TempDir::new(&format!("{prefix}-sh"));
    let app_dir = composer::TempDir::new(&format!("{prefix}-app"));
    let port_a = free_port();
    let port_b = distinct_port(port_a);
    let launcher = create_switch_launcher(shell_home.path());
    let secret = launcher.startup_secret();
    let server_a = RealServer::start(home_a.path(), port_a, &secret);
    let server_b = RealServer::start(home_b.path(), port_b, &secret);
    let env_a = seed_a(&server_a.base_url(), secret.clone(), ws_a.path());
    let env_b = seed_b(&server_b.base_url(), secret, ws_b.path());
    assert_ne!(env_a, env_b);
    prep_store(app_dir.path(), &env_a, &env_b);
    let shell = spawn_shell_from_launcher(launcher);
    let relay = SwitchRelay::bind_first(shell_home.path(), port_a);
    let (window, visual) = open_window_with_shell(cx, app_dir.path(), shell);
    LiveWindowRig {
        _home_a: home_a,
        _home_b: home_b,
        _ws_a: ws_a,
        _ws_b: ws_b,
        _shell_home: shell_home,
        app_dir,
        _server_a: server_a,
        server_b,
        relay,
        env_a,
        env_b,
        window,
        visual,
    }
}

impl LiveWindowRig {
    fn wait_until(
        &mut self,
        label: &str,
        mut done: impl FnMut(&mut VisualTestContext, AnyWindowHandle) -> bool,
    ) {
        let started = Instant::now();
        let deadline = started + WAIT_LIMIT;
        loop {
            let now = started.elapsed();
            composer::with_main_view(&mut self.visual, self.window, |view, _, cx| {
                view.poll_at(now, cx);
            });
            support::draw(&mut self.visual);
            if done(&mut self.visual, self.window) {
                return;
            }
            if Instant::now() >= deadline {
                let status = composer::with_main_view(&mut self.visual, self.window, |v, _, _| {
                    let conn = v.connection_view();
                    format!(
                        "state={:?} reason={:?} id={:?} env={:?} cat={:?}",
                        conn.state,
                        conn.reason,
                        conn.identity,
                        v.environment_identity(),
                        v.route_view().catalog().phase
                    )
                });
                panic!("timed out waiting for {label} ({status})");
            }
            thread::sleep(POLL_STEP);
        }
    }

    fn dismiss_welcome(&mut self) {
        composer::with_main_view(&mut self.visual, self.window, |view, _, cx| {
            view.welcome_start_without_agent(cx);
        });
        support::draw(&mut self.visual);
    }

    fn wait_live_env(&mut self, server_label: &str, expected_env: &str, require_t1: bool) {
        let expected = expected_env.to_string();
        let label = format!("live environment and catalog on {server_label}");
        self.wait_until(&label, |vis, win| {
            composer::with_main_view(vis, win, |view, _, _| {
                let id_ok = view.connection_identity() == Some(expected.as_str());
                let env_ok = view.environment_identity() == Some(expected.as_str());
                let cat_ok = view.route_view().catalog().phase == CatalogPhase::Live
                    && (!require_t1 || view.route_view().catalog().thread(THREAD_ID).is_some());
                id_ok && env_ok && cat_ok
            })
        });
        self.dismiss_welcome();
    }

    fn open_thread_a_and_wait(&mut self) {
        let env_a = self.env_a.clone();
        composer::with_main_view(&mut self.visual, self.window, |view, win, cx| {
            view.open_route(
                Route::Thread {
                    environment_id: env_a.clone(),
                    thread_id: THREAD_ID.to_string(),
                },
                win,
                cx,
            );
        });
        let expected = self.env_a.clone();
        self.wait_until("thread A live", |vis, win| {
            composer::with_main_view(vis, win, |view, _, _| {
                view.route_view().thread().is_some_and(|d| {
                    d.thread_id == THREAD_ID
                        && d.phase == ThreadPhase::Live
                        && d.environment_id.as_deref() == Some(expected.as_str())
                })
            })
        });
    }
}

fn seed_both_t1_rig(cx: &mut TestAppContext) -> LiveWindowRig {
    start_rig(
        cx,
        "stay-t1-both",
        |url, sec, ws| {
            seed_server_thread(
                url,
                sec,
                ws,
                "pa",
                "ta",
                TITLE_A,
                Some((MSG_ID_A, ROW_TEXT_A)),
            )
        },
        |url, sec, ws| {
            seed_server_thread(
                url,
                sec,
                ws,
                "pb",
                "tb",
                TITLE_B,
                Some((MSG_ID_B, ROW_TEXT_B)),
            )
        },
        |dir, env_a, env_b| {
            let store = FileStateStore::new(dir);
            let mut texts = SavedThreadTexts::default();
            insert_unsent(&mut texts, env_a, UNSENT_A);
            insert_unsent(&mut texts, env_b, UNSENT_B);
            store.save_thread_texts(&texts).expect("save texts");
        },
    )
}

fn settle_writes(visual: &mut VisualTestContext, window: AnyWindowHandle) {
    let settled = composer::wait_for(|| {
        let pending = composer::with_main_view(visual, window, |v, _, cx| {
            v.poll_state_writes_due(cx);
            v.state_writes_pending(cx)
        });
        visual.run_until_parked();
        !pending
    });
    assert!(settled, "state writes did not settle");
}

/// Review test 1: stay on open thread t1 of A across the change when t1 exists on B too.
/// Window starts new with no row or text of A; clicking t1 loads the thread and text of B.
#[gpui::test]
fn b161_open_thread_t1_on_both_servers_replaces_window_and_click_loads_b(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let mut rig = seed_both_t1_rig(cx);
    rig.wait_live_env("server A", &rig.env_a.clone(), true);
    rig.open_thread_a_and_wait();
    assert!(support::a11y_tree(&mut rig.visual).contains(ROW_TEXT_A));
    assert_eq!(
        composer::composer_text(&mut rig.visual, rig.window).as_deref(),
        Some(UNSENT_A)
    );

    rig.relay.switch_to(rig.server_b.port());
    rig.wait_live_env("server B", &rig.env_b.clone(), true);
    let route_after =
        composer::with_main_view(&mut rig.visual, rig.window, |v, _, _| v.route().clone());
    assert!(!matches!(route_after, Route::Thread { .. }));
    let tree_after = support::a11y_tree(&mut rig.visual);
    assert!(!tree_after.contains(ROW_TEXT_A) && !tree_after.contains(UNSENT_A));

    let bounds = support::bounds_of(&mut rig.visual, &thread_row_id(THREAD_ID)).expect("row t1");
    rig.visual
        .simulate_click(bounds.center(), Modifiers::none());
    let env_b = rig.env_b.clone();
    rig.wait_until("clicked thread B live", |vis, win| {
        composer::with_main_view(vis, win, |v, _, _| {
            v.route_view().thread().is_some_and(|d| {
                d.thread_id == THREAD_ID
                    && d.phase == ThreadPhase::Live
                    && d.environment_id.as_deref() == Some(env_b.as_str())
            })
        })
    });
    let tree_b = support::a11y_tree(&mut rig.visual);
    assert!(tree_b.contains(ROW_TEXT_B) && !tree_b.contains(ROW_TEXT_A));
    assert_eq!(
        composer::composer_text(&mut rig.visual, rig.window).as_deref(),
        Some(UNSENT_B)
    );
    cx.update(|app| app.shutdown());
}

/// Review test 2: stay on open thread t1 of A across the change when t1 is absent on B.
/// Window shows home, not loading, with no row or text of A.
#[gpui::test]
fn b161_open_thread_t1_absent_on_b_shows_home_not_loading(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let mut rig = start_rig(
        cx,
        "stay-t1-absent",
        |url, sec, ws| {
            seed_server_thread(
                url,
                sec,
                ws,
                "pa",
                "ta",
                TITLE_A,
                Some((MSG_ID_A, ROW_TEXT_A)),
            )
        },
        |url, sec, _| read_identity(url, sec),
        |_, _, _| {},
    );
    rig.wait_live_env("server A", &rig.env_a.clone(), true);
    rig.open_thread_a_and_wait();
    assert!(support::a11y_tree(&mut rig.visual).contains(ROW_TEXT_A));

    rig.relay.switch_to(rig.server_b.port());
    rig.wait_live_env("server B", &rig.env_b.clone(), false);

    let (route, result) = composer::with_main_view(&mut rig.visual, rig.window, |v, _, _| {
        (v.route().clone(), v.route_view().result())
    });
    assert_eq!(route, Route::Home);
    assert_ne!(result, RouteResult::Loading);
    assert!(!support::a11y_tree(&mut rig.visual).contains(ROW_TEXT_A));
    cx.update(|app| app.shutdown());
}

/// Review test 3: stay on an open draft of A across the change; no draft with a project of A remains.
#[gpui::test]
fn b161_open_draft_of_a_is_removed_with_no_project_a_draft_on_b(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let mut rig = start_rig(
        cx,
        "open-draft-a",
        |url, sec, ws| seed_project_only(url, sec, ws, "pa", PROJ_A),
        |url, sec, ws| seed_project_only(url, sec, ws, "pb", PROJ_B),
        |dir, env_a, _| {
            let mut drafts = BTreeMap::new();
            drafts.insert(
                DRAFT_ID_A.to_string(),
                make_draft(DRAFT_ID_A, env_a, PROJ_A, DRAFT_TEXT_A),
            );
            FileStateStore::new(dir)
                .save_drafts(&drafts)
                .expect("save draft A");
        },
    );
    rig.wait_live_env("server A", &rig.env_a.clone(), false);
    composer::with_main_view(&mut rig.visual, rig.window, |view, win, cx| {
        view.open_route(
            Route::Draft {
                draft_id: DRAFT_ID_A.to_string(),
            },
            win,
            cx,
        );
    });
    support::draw(&mut rig.visual);
    assert_eq!(
        composer::composer_text(&mut rig.visual, rig.window).as_deref(),
        Some(DRAFT_TEXT_A)
    );

    rig.relay.switch_to(rig.server_b.port());
    rig.wait_live_env("server B", &rig.env_b.clone(), false);
    settle_writes(&mut rig.visual, rig.window);
    let saved = FileStateStore::new(rig.app_dir.path()).load_state();
    assert!(
        saved.drafts.values().all(|d| d.project_id != PROJ_A),
        "draft of A remained"
    );
    assert!(!support::a11y_tree(&mut rig.visual).contains(DRAFT_TEXT_A));
    cx.update(|app| app.shutdown());
}

struct RecordingProjectCall {
    ids: Mutex<Vec<String>>,
}

impl ProjectCreateCall for RecordingProjectCall {
    fn start_project_create(&self, request: ProjectCreateRequest) {
        self.ids
            .lock()
            .expect("project ids")
            .push(request.command_id);
    }
}

fn apply_late_replies(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    old_project_cmd: String,
    old_send_cmd: String,
) {
    composer::with_main_view(visual, window, |view, _, cx| {
        view.apply_shell_event(
            ShellEvent::ProjectCreate {
                command_id: old_project_cmd,
                result: Ok("proj-late-from-a".to_string()),
            },
            Duration::ZERO,
            cx,
        );
        view.apply_shell_event(
            ShellEvent::SendMessage {
                command_id: old_send_cmd,
                result: Err(ClientError::runtime("stale send failure from A")),
            },
            Duration::ZERO,
            cx,
        );
    });
    support::draw(visual);
}

/// Review test 4: late `ProjectCreate` and `SendMessage` answers of A find no command id in the new window.
#[gpui::test]
fn b161_late_project_create_and_send_message_answers_do_nothing_in_new_window(
    cx: &mut TestAppContext,
) {
    let _guard = lock_tests();
    let (dir, window, mut visual) = composer::open_window(cx, "late-answers", |_| {});
    let project_call = Arc::new(RecordingProjectCall {
        ids: Mutex::new(Vec::new()),
    });
    let send_call = Arc::new(composer::RecordingSendCall::new(dir.path()));
    composer::setup_thread(
        &mut visual,
        window,
        serde_json::json!({
            "thread": {"thread_id": THREAD_ID, "provider": "local", "model": "m0", "permission_mode": "unrestricted"},
            "runs": [], "items": [], "position": 1
        }),
    );
    support::agent::apply_environment(
        &mut visual,
        window,
        support::agent::agent_environment("ready", 2),
    );
    let old_send_cmd = start_in_flight_send(&mut visual, window, &send_call);
    let old_project_cmd = start_in_flight_project(&mut visual, window, dir.path(), &project_call);
    send_snapshot_at(&mut visual, window, "env-2", Duration::ZERO);
    let route_before = composer::with_main_view(&mut visual, window, |v, _, _| v.route().clone());
    apply_late_replies(&mut visual, window, old_project_cmd, old_send_cmd);
    let (route_after, notices, add_open, early) =
        composer::with_main_view(&mut visual, window, |v, _, cx| {
            (
                v.route().clone(),
                v.notice_ids(cx),
                v.add_step().read(cx).is_open(),
                v.timeline_early_message_id(cx),
            )
        });
    assert_eq!(route_after, route_before);
    assert!(
        notices.is_empty(),
        "late answers raised notices: {notices:?}"
    );
    assert!(!add_open && early.is_none());
    assert_eq!(
        composer::composer_text(&mut visual, window).as_deref(),
        Some("")
    );
    assert_eq!(send_call.requests().len(), 1);
    assert_eq!(project_call.ids.lock().expect("ids").len(), 1);
}

fn open_and_type_rename(rig: &mut LiveWindowRig, target: RenameTarget, text: &str) {
    composer::with_main_view(&mut rig.visual, rig.window, |v, win, cx| {
        v.start_thread_rename(THREAD_ID, target, win, cx);
    });
    support::draw(&mut rig.visual);
    support::draw(&mut rig.visual);
    let focused = composer::with_main_view(&mut rig.visual, rig.window, |v, win, cx| {
        let field = v.thread_rename_field().expect("rename field");
        field.read(cx).focus_handle().is_focused(win)
    });
    assert!(focused, "rename field must exist and hold focus");
    rig.visual.simulate_input(text);
    support::draw(&mut rig.visual);
}

/// Review 2 test 1: gate in app_lifecycle blocks rename commands and composer saves until replace_root.
#[gpui::test]
fn b161_pending_replacement_gate_blocks_rename_and_composer_writes(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let mut rig = seed_both_t1_rig(cx);
    rig.wait_live_env("server A", &rig.env_a.clone(), true);
    rig.open_thread_a_and_wait();
    composer::with_main_view(&mut rig.visual, rig.window, |v, _, cx| {
        v.replace_composer_text("typed on A", cx);
    });
    open_and_type_rename(&mut rig, RenameTarget::TopBar, "Leaked Title A");
    composer::with_main_view(&mut rig.visual, rig.window, |v, win, cx| {
        v.apply_shell_event(
            support::connected_snapshot("env-pending-b"),
            Duration::ZERO,
            cx,
        );
        v.replace_composer_text("leaked after switch", cx);
        v.open_route(Route::Home, win, cx);
    });
    support::draw(&mut rig.visual);
    settle_writes(&mut rig.visual, rig.window);
    let saved = FileStateStore::new(rig.app_dir.path()).load_state();
    assert!(!saved.thread_texts.environments.contains_key(&rig.env_a));

    rig.wait_live_env("server A", &rig.env_a.clone(), true);
    let title_unchanged = composer::with_main_view(&mut rig.visual, rig.window, |v, _, _| {
        v.route_view()
            .catalog()
            .thread(THREAD_ID)
            .map(|t| t.title.clone())
    });
    assert_eq!(title_unchanged.as_deref(), Some(TITLE_A));
    open_and_type_rename(&mut rig, RenameTarget::SidebarRow, "After Replace Title");
    support::press(&mut rig.visual, "enter");
    rig.wait_until("rename after replacement applied", |vis, win| {
        composer::with_main_view(vis, win, |v, _, _| {
            v.route_view()
                .catalog()
                .thread(THREAD_ID)
                .is_some_and(|t| t.title == "After Replace Title")
        })
    });
    cx.update(|app| app.shutdown());
}

fn send_snapshot_at(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    env_id: &str,
    now: Duration,
) {
    composer::with_main_view(visual, window, |v, _, cx| {
        v.apply_shell_event(support::connected_snapshot(env_id), now, cx);
    });
    support::draw(visual);
}

fn poll_at_and_draw(visual: &mut VisualTestContext, window: AnyWindowHandle, now: Duration) {
    composer::with_main_view(visual, window, |v, _, cx| v.poll_at(now, cx));
    support::draw(visual);
}

/// Review 2 test 2: WelcomeGateHost uses runtime_now(cx), so replacement at 5s does not show Reload at once.
#[gpui::test]
fn b161_replaced_window_welcome_gate_uses_runtime_now_at_five_seconds(cx: &mut TestAppContext) {
    let _guard = lock_tests();
    let dir = composer::TempDir::new("welcome-5s");
    let placement = Placement {
        x: 0,
        y: 0,
        width: WIN_W,
        height: WIN_H,
        maximized: false,
    };
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None,
            PlacementTracker::new(placement),
            Some(FileStateStore::new(dir.path())),
            Instant::now() - Duration::from_secs(5),
        ));
        install_quit_observer(app);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    let at_5s = Duration::from_secs(5);
    send_snapshot_at(&mut visual, window, "env-1", at_5s);
    send_snapshot_at(&mut visual, window, "env-2", at_5s);
    poll_at_and_draw(&mut visual, window, at_5s);
    assert!(
        visual.debug_bounds(WELCOME_RELOAD_ID).is_none(),
        "reload must not show at once at 5s"
    );
    poll_at_and_draw(&mut visual, window, Duration::from_secs(10));
    assert!(
        visual.debug_bounds(WELCOME_RELOAD_ID).is_some(),
        "reload must show after 4s delay"
    );
}

fn start_in_flight_send(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    send_call: &Arc<composer::RecordingSendCall>,
) -> String {
    composer::with_main_view(visual, window, |view, _, _| {
        view.set_send_call(send_call.clone());
    });
    visual.simulate_input("late send text");
    support::draw(visual);
    support::press(visual, "enter");
    support::draw(visual);
    let calls = composer::wait_send_calls(visual, window, send_call, 1);
    calls[0].0.clone()
}

fn start_in_flight_project(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    folder: &Path,
    project_call: &Arc<RecordingProjectCall>,
) -> String {
    let path_text = folder.to_string_lossy().into_owned();
    composer::with_main_view(visual, window, |view, win, cx| {
        view.add_step()
            .update(cx, |step, _| step.set_call(project_call.clone()));
        add_step::open_add_project(view, win, cx);
        view.add_step()
            .update(cx, |step, cx| step.set_path_text(&path_text, win, cx));
    });
    support::draw(visual);
    support::press(visual, "enter");
    support::draw(visual);
    let deadline = Instant::now() + WAIT_LIMIT;
    while project_call.ids.lock().expect("ids").is_empty() {
        composer::with_main_view(visual, window, |view, _, cx| {
            view.poll_at(Duration::from_millis(50), cx);
        });
        support::draw(visual);
        assert!(Instant::now() < deadline, "project create did not start");
        thread::sleep(POLL_STEP);
    }
    project_call.ids.lock().expect("ids")[0].clone()
}
