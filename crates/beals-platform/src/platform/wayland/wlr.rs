//! `wlr-foreign-toplevel-management`: Sway, Hyprland, labwc, niri, river, Wayfire.

use wayland_client::globals::GlobalList;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self as handle, ZwlrForeignToplevelHandleV1 as Handle,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self as manager, ZwlrForeignToplevelManagerV1 as Manager,
};

use super::{Open, new_id};
use crate::WindowId;

pub(super) const NAME: &str = "wlr-foreign-toplevel";

/// Asks for the windows, or says why it can't.
pub(super) fn bind(globals: &GlobalList, queue: &QueueHandle<Open>) -> Result<(), String> {
    // Version 3 only adds a window's parent.
    let bound = globals.bind::<Manager, _, _>(queue, 1..=2, ());
    bound
        .map(drop)
        .map_err(|_| format!("the compositor lacks {}", Manager::interface().name))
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
