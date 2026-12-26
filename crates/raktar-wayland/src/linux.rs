//! Linux Wayland activation using a foreign display and surface handle.

use std::ffi::c_void;
use std::fmt;
use std::io::ErrorKind;
use std::os::fd::{AsFd, BorrowedFd};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use raw_window_handle::{DisplayHandle, RawDisplayHandle, RawWindowHandle, WindowHandle};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use wayland_backend::client::{Backend, ObjectId, WaylandError};
use wayland_client::protocol::{wl_callback, wl_registry, wl_surface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;

use crate::time_limit::remaining_timeout;
use crate::token::is_valid_token;

const MIN_XDG_ACTIVATION_VERSION: u32 = 1;
const XDG_ACTIVATION_VERSION: u32 = 1;
const SYNC_TIMEOUT: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivateError {
    InvalidToken,
    NotWayland,
    InvalidSurface,
    UnsupportedProtocol,
    TimedOut,
    ProtocolFailure,
    IoFailure,
}

impl fmt::Display for ActivateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidToken => "invalid activation token",
            Self::NotWayland => "window or display handle is not Wayland",
            Self::InvalidSurface => "Wayland surface handle is not valid",
            Self::UnsupportedProtocol => "compositor does not expose xdg_activation_v1",
            Self::TimedOut => "Wayland registry sync timed out",
            Self::ProtocolFailure => "Wayland protocol error",
            Self::IoFailure => "Wayland connection IO error",
        })
    }
}

impl std::error::Error for ActivateError {}

#[derive(Default)]
struct ActivationRegistryState {
    activation_global: Option<(u32, u32)>,
    sync_done: bool,
}

impl ActivationRegistryState {
    fn record_global(&mut self, name: u32, interface: &str, version: u32) {
        if interface == xdg_activation_v1::XdgActivationV1::interface().name
            && version >= MIN_XDG_ACTIVATION_VERSION
        {
            self.activation_global = Some((name, version.min(XDG_ACTIVATION_VERSION)));
        }
    }

    fn remove_global(&mut self, name: u32) {
        if self.activation_global.is_some_and(|(id, _)| id == name) {
            self.activation_global = None;
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for ActivationRegistryState {
    fn event(
        state: &mut Self,
        _registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => state.record_global(name, &interface, version),
            wl_registry::Event::GlobalRemove { name } => state.remove_global(name),
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for ActivationRegistryState {
    fn event(
        state: &mut Self,
        _callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_callback::Event::Done { .. }) {
            state.sync_done = true;
        }
    }
}

impl Dispatch<xdg_activation_v1::XdgActivationV1, ()> for ActivationRegistryState {
    fn event(
        _state: &mut Self,
        _proxy: &xdg_activation_v1::XdgActivationV1,
        _event: xdg_activation_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

/// Request Wayland window activation using a launcher token.
pub fn activate_window(
    window: WindowHandle<'_>,
    display: DisplayHandle<'_>,
    token: &str,
) -> Result<(), ActivateError> {
    if !is_valid_token(token) {
        return Err(ActivateError::InvalidToken);
    }
    let deadline = Instant::now() + SYNC_TIMEOUT;
    let (display_ptr, surface_ptr) = extract_wayland_pointers(window.as_raw(), display.as_raw())?;
    let (conn, surface) = borrow_wayland_handles(display_ptr, surface_ptr)?;
    let mut queue = conn.new_event_queue::<ActivationRegistryState>();
    let qh = queue.handle();
    let wl_display = conn.display();
    let registry = wl_display.get_registry(&qh, ());
    let _sync = wl_display.sync(&qh, ());
    let mut state = ActivationRegistryState::default();
    wait_for_sync(&conn, &mut queue, &mut state, deadline)?;
    let Some((name, version)) = state.activation_global else {
        return Err(ActivateError::UnsupportedProtocol);
    };
    let activation: xdg_activation_v1::XdgActivationV1 = registry.bind(name, version, &qh, ());
    activation.activate(token.to_string(), &surface);
    activation.destroy();
    flush_bounded(&conn, deadline)?;
    Ok(())
}

fn extract_wayland_pointers(
    window: RawWindowHandle,
    display: RawDisplayHandle,
) -> Result<(NonNull<c_void>, NonNull<c_void>), ActivateError> {
    match (display, window) {
        (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) => {
            Ok((display.display, window.surface))
        }
        _ => Err(ActivateError::NotWayland),
    }
}

fn borrow_wayland_handles(
    display_ptr: NonNull<c_void>,
    surface_ptr: NonNull<c_void>,
) -> Result<(Connection, wl_surface::WlSurface), ActivateError> {
    // SAFETY: `display_ptr` came from a `DisplayHandle<'_>` borrowed from the live caller
    // window for the whole synchronous call. The caller's Wayland platform owns `wl_display`,
    // and `from_foreign_display` uses a private event queue with `owns_display = false` so
    // dropping `backend` before returning never closes the display.
    #[allow(unsafe_code)]
    let backend = unsafe { Backend::from_foreign_display(display_ptr.as_ptr().cast()) };
    // SAFETY: `surface_ptr` came from a `WindowHandle<'_>` borrowed from the live caller
    // window for the whole synchronous call. The caller owns the `wl_surface` proxy,
    // `ObjectId::from_ptr` checks its interface against `wl_surface`, and dropping this
    // borrowed id before returning never destroys the proxy.
    #[allow(unsafe_code)]
    let surface_id = unsafe {
        ObjectId::from_ptr(
            wl_surface::WlSurface::interface(),
            surface_ptr.as_ptr().cast(),
        )
    }
    .map_err(|_| ActivateError::InvalidSurface)?;
    let conn = Connection::from_backend(backend);
    let surface = wl_surface::WlSurface::from_id(&conn, surface_id)
        .map_err(|_| ActivateError::InvalidSurface)?;
    Ok((conn, surface))
}

fn wait_for_sync(
    conn: &Connection,
    queue: &mut EventQueue<ActivationRegistryState>,
    state: &mut ActivationRegistryState,
    deadline: Instant,
) -> Result<(), ActivateError> {
    while !state.sync_done {
        queue
            .dispatch_pending(state)
            .map_err(|_| ActivateError::ProtocolFailure)?;
        if state.sync_done {
            return Ok(());
        }
        flush_bounded(conn, deadline)?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        if let Err(err) = poll_fd_until(guard.connection_fd(), PollFlags::IN, deadline) {
            drop(guard);
            return Err(err);
        }
        match guard.read() {
            Ok(_) => {}
            Err(WaylandError::Io(err))
                if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
            Err(err) => return Err(map_wayland_error(err)),
        }
    }
    Ok(())
}

fn flush_bounded(conn: &Connection, deadline: Instant) -> Result<(), ActivateError> {
    loop {
        match conn.flush() {
            Ok(()) => return Ok(()),
            Err(WaylandError::Io(err)) if err.kind() == ErrorKind::Interrupted => {
                if remaining_timeout(Instant::now(), deadline).is_none() {
                    return Err(ActivateError::TimedOut);
                }
            }
            Err(WaylandError::Io(err)) if err.kind() == ErrorKind::WouldBlock => {
                poll_fd_until(conn.as_fd(), PollFlags::OUT, deadline)?;
            }
            Err(err) => return Err(map_wayland_error(err)),
        }
    }
}

fn poll_fd_until(
    fd: BorrowedFd<'_>,
    interest: PollFlags,
    deadline: Instant,
) -> Result<(), ActivateError> {
    loop {
        let Some(remaining) = remaining_timeout(Instant::now(), deadline) else {
            return Err(ActivateError::TimedOut);
        };
        let timeout = Timespec::try_from(remaining).map_err(|_| ActivateError::IoFailure)?;
        let mut fds = [PollFd::new(&fd, interest | PollFlags::ERR | PollFlags::HUP)];
        match poll(&mut fds, Some(&timeout)) {
            Err(Errno::INTR) => continue,
            Err(_) => return Err(ActivateError::IoFailure),
            Ok(0) => return Err(ActivateError::TimedOut),
            Ok(_) => {
                let revents = fds.first().map_or(PollFlags::empty(), PollFd::revents);
                if revents.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL) {
                    return Err(ActivateError::IoFailure);
                }
                if revents.intersects(interest) {
                    return Ok(());
                }
            }
        }
    }
}

fn map_wayland_error(error: WaylandError) -> ActivateError {
    match error {
        WaylandError::Protocol(_) => ActivateError::ProtocolFailure,
        WaylandError::Io(_) => ActivateError::IoFailure,
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::NonNull;

    use raw_window_handle::{
        RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
        XlibDisplayHandle, XlibWindowHandle,
    };
    use wayland_client::Proxy;
    use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1;

    use super::{ActivateError, ActivationRegistryState, extract_wayland_pointers};

    #[test]
    fn non_wayland_handles_return_not_wayland_error() {
        let xlib_win = RawWindowHandle::Xlib(XlibWindowHandle::new(1));
        let xlib_disp = RawDisplayHandle::Xlib(XlibDisplayHandle::new(None, 0));
        assert_eq!(
            extract_wayland_pointers(xlib_win, xlib_disp),
            Err(ActivateError::NotWayland)
        );

        let wl_win = RawWindowHandle::Wayland(WaylandWindowHandle::new(NonNull::dangling()));
        assert_eq!(
            extract_wayland_pointers(wl_win, xlib_disp),
            Err(ActivateError::NotWayland)
        );

        let wl_disp = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(NonNull::dangling()));
        assert_eq!(
            extract_wayland_pointers(xlib_win, wl_disp),
            Err(ActivateError::NotWayland)
        );
    }

    #[test]
    fn registry_state_rejects_version_zero_and_handles_global_remove() {
        let iface = xdg_activation_v1::XdgActivationV1::interface().name;
        let mut state = ActivationRegistryState::default();
        state.record_global(7, iface, 0);
        assert_eq!(state.activation_global, None);
        state.record_global(8, iface, 3);
        assert_eq!(state.activation_global, Some((8, 1)));
        state.remove_global(9);
        assert_eq!(state.activation_global, Some((8, 1)));
        state.remove_global(8);
        assert_eq!(state.activation_global, None);
    }

    #[test]
    fn activate_error_debug_and_display_hold_no_secret_payload() {
        let debug = format!("{:?}", ActivateError::InvalidToken);
        assert_eq!(debug, "InvalidToken");
        assert!(!ActivateError::TimedOut.to_string().is_empty());
    }
}
