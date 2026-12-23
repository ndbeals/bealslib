//! `wlr-foreign-toplevel-management`: Sway, Hyprland, labwc, niri, river, Wayfire.

use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};

use wayland_client::globals::{BindError, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self as handle, ZwlrForeignToplevelHandleV1 as Handle,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self as manager, ZwlrForeignToplevelManagerV1 as Manager,
};

use super::Open;
use crate::WindowId;
use crate::backend::Failed;

pub(super) const NAME: &str = "wlr-foreign-toplevel";

/// Connects and reads the windows there are.
pub(super) fn connect(stream: UnixStream) -> Result<(EventQueue<Open>, Open), Failed> {
    let now = |e: &dyn std::fmt::Display| Failed::Now(e.to_string());
    let connection = Connection::from_socket(stream).map_err(|e| now(&e))?;
    let (globals, mut queue) = registry_queue_init::<Open>(&connection).map_err(|e| now(&e))?;
    // Version 3 only adds a window's parent.
    globals
        .bind::<Manager, _, _>(&queue.handle(), 1..=2, ())
        .map_err(|e| match e {
            BindError::NotPresent | BindError::UnsupportedVersion => Failed::ForGood(format!(
                "the compositor lacks {}",
                Manager::interface().name
            )),
        })?;
    let mut open = Open::default();
    queue.roundtrip(&mut open).map_err(|e| now(&e))?;
    open.deliver();
    Ok((queue, open))
}

/// Never the protocol's own number, which the compositor uses again.
fn new_id() -> WindowId {
    static LAST: AtomicU64 = AtomicU64::new(0);
    WindowId(LAST.fetch_add(1, Ordering::Relaxed) + 1)
}

impl Dispatch<WlRegistry, GlobalListContents> for Open {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<Manager, ()> for Open {
    fn event(
        open: &mut Self,
        _: &Manager,
        event: manager::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::Toplevel { toplevel } => {
                if let Some(id) = toplevel.data::<WindowId>() {
                    open.model.opened(*id);
                }
            }
            manager::Event::Finished => open.finished = true,
            _ => {}
        }
    }

    event_created_child!(Open, Manager, [
        manager::EVT_TOPLEVEL_OPCODE => (Handle, new_id()),
    ]);
}

impl Dispatch<Handle, WindowId> for Open {
    fn event(
        open: &mut Self,
        window: &Handle,
        event: handle::Event,
        id: &WindowId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            handle::Event::Done => open.model.done(*id),
            handle::Event::Closed => {
                open.model.closed(*id);
                window.destroy();
            }
            event => {
                let Some(next) = open.model.next(*id) else {
                    return;
                };
                match event {
                    handle::Event::Title { title } => next.title = title,
                    handle::Event::AppId { app_id } => next.app_id = app_id,
                    handle::Event::State { state } => {
                        // An array of native-endian u32s.
                        let has = |wanted: handle::State| {
                            let wanted = (wanted as u32).to_ne_bytes();
                            state.as_chunks::<4>().0.contains(&wanted)
                        };
                        next.activated = has(handle::State::Activated);
                        next.minimized = has(handle::State::Minimized);
                        next.maximized = has(handle::State::Maximized);
                        next.fullscreen = has(handle::State::Fullscreen);
                    }
                    _ => {}
                }
            }
        }
    }
}
