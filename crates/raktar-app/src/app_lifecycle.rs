//! App quit, close and background poll duties of the desktop shell.

use gpui::{App, Bounds, Pixels, Window, WindowBounds};

use crate::main_window::{AppRuntime, duration_ms};

/// Register the quit flush and server stop at the synchronous part of App::on_app_quit.
pub fn install_quit_observer(cx: &mut App) {
    cx.on_app_quit(|cx| {
        shutdown_app(cx);
        async {}
    })
    .detach();
}

fn shutdown_app(cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let runtime = cx.global_mut::<AppRuntime>();
    if let Some(shell) = runtime.shell.take()
        && shell.shutdown().is_err()
    {
        // Quit cannot report a failed worker join to the person.
    }
    if let Some(record) = runtime.placement.flush_on_quit() {
        let saved = match runtime.store.as_ref() {
            Some(store) => store.save_window_placement(&record),
            None => Ok(()),
        };
        if let Err(_error) = saved {
            // No window remains to report a failed placement write during quit.
        } else {
            runtime.placement.mark_saved();
        }
    }
    let now_ms = duration_ms(runtime.started.elapsed());
    runtime.state_writer.shutdown(now_ms);
}

pub(crate) fn poll_placement(now: std::time::Duration, cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let runtime = cx.global_mut::<AppRuntime>();
    let Some(record) = runtime.placement.take_due_record(now) else {
        return;
    };
    match runtime.store.as_ref() {
        Some(store) => match store.save_window_placement(&record) {
            Ok(()) => runtime.placement.mark_saved(),
            Err(_error) => runtime.placement.retry_after_failure(now),
        },
        None => runtime.placement.mark_saved(),
    }
}

pub(crate) fn poll_state_writer(now: std::time::Duration, cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let now_ms = duration_ms(now);
    cx.global_mut::<AppRuntime>().state_writer.poll(now_ms);
}

pub(crate) fn save_placement_on_close(window: &mut Window, cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let (bounds, maximized) = window_bounds_of(window);
    let runtime = cx.global_mut::<AppRuntime>();
    let record = runtime.placement.close_record(bounds, maximized);
    if let Some(store) = runtime.store.as_ref() {
        match store.save_window_placement(&record) {
            Ok(()) => runtime.placement.mark_saved(),
            Err(_error) => runtime
                .placement
                .retry_after_failure(runtime.started.elapsed()),
        }
    }
}

pub(crate) fn flush_state_on_close(cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let runtime = cx.global_mut::<AppRuntime>();
    let now_ms = duration_ms(runtime.started.elapsed());
    runtime.state_writer.flush_now(now_ms);
}

pub(crate) fn window_bounds_of(window: &Window) -> (crate::window_placement::Rect, bool) {
    match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (window_rect(bounds), false),
        WindowBounds::Maximized(bounds) => (window_rect(bounds), true),
        // Fullscreen waits for a later part of spec 08. Its restore bounds save as normal bounds.
        WindowBounds::Fullscreen(bounds) => (window_rect(bounds), false),
    }
}

fn window_rect(bounds: Bounds<Pixels>) -> crate::window_placement::Rect {
    crate::window_placement::Rect {
        x: bounds.origin.x.as_f32().round() as i32,
        y: bounds.origin.y.as_f32().round() as i32,
        width: bounds.size.width.as_f32().round() as i32,
        height: bounds.size.height.as_f32().round() as i32,
    }
}
