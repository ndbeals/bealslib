//! `org_kde_plasma_window_management`: KDE Plasma 6. KDE calls it an implementation detail that may change.
//!
//! KWin shows it to every program outside a sandbox since 6.8, and before that only to those whose
//! `.desktop` file asks for it.

use std::collections::{HashMap, HashSet};

use wayland_client::globals::GlobalList;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols_plasma::plasma_virtual_desktop::client::org_kde_plasma_virtual_desktop::{
    self as desktop, OrgKdePlasmaVirtualDesktop as Desktop,
};
use wayland_protocols_plasma::plasma_virtual_desktop::client::org_kde_plasma_virtual_desktop_management::{
    self as desktops, OrgKdePlasmaVirtualDesktopManagement as Desktops,
};
use wayland_protocols_plasma::plasma_window_management::client::org_kde_plasma_stacking_order::{
    self as stacking, OrgKdePlasmaStackingOrder as Stacking,
};
use wayland_protocols_plasma::plasma_window_management::client::org_kde_plasma_window::{
    self as handle, OrgKdePlasmaWindow as Handle,
};
use wayland_protocols_plasma::plasma_window_management::client::org_kde_plasma_window_management::{
    self as manager, OrgKdePlasmaWindowManagement as Manager,
};

use super::{Open, new_id};
use crate::WindowId;

pub(super) const NAME: &str = "plasma-window-management";

/// What this protocol needs besides the `Model`.
#[derive(Default)]
pub(super) struct Plasma {
    /// The stacking order names windows by KWin's own ids.
    ids: HashMap<String, WindowId>,
    /// The stacking order as it comes in, the bottom one first.
    order: Vec<WindowId>,
    /// Those whose first details are complete.
    started: HashSet<WindowId>,
}

/// Asks for the windows, or says why it can't.
pub(super) fn bind(globals: &GlobalList, queue: &QueueHandle<Open>) -> Result<(), String> {
    // 13 names windows by uuid; 17 has its own request for the stacking order.
    if let Ok(manager) = globals.bind::<Manager, _, _>(queue, 13..=17, ()) {
        if manager.version() >= 17 {
            manager.get_stacking_order(queue, ());
        }
        // Without it, only the desktops stay unknown.
        let _ = globals.bind::<Desktops, _, _>(queue, 1..=1, ());
        return Ok(());
    }
    let name = Manager::interface().name;
    let on_kwin = globals.contents().with_list(|all| {
        all.iter()
            .any(|global| global.interface == "org_kde_plasma_shell")
    });
    Err(if on_kwin {
        format!(
            "KWin doesn't show {name} to this program. Before Plasma 6.8 the program's .desktop file \
             needs X-KDE-Wayland-Interfaces={name}; since then only sandboxed programs are refused"
        )
    } else {
        format!("the compositor lacks {name}")
    })
}

impl Dispatch<Manager, ()> for Open {
    fn event(
        open: &mut Self,
        manager: &Manager,
        event: manager::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::WindowWithUuid { uuid, .. } => {
                let id = new_id();
                manager.get_window_by_uuid(uuid.clone(), queue, id);
                open.plasma.ids.insert(uuid, id);
                open.model.opened(id);
            }
            // Up to version 16.
            manager::Event::StackingOrderUuidChanged { uuids } => {
                let front_first = uuids.split(';').rev();
                let ids = &open.plasma.ids;
                let order: Vec<_> = front_first.filter_map(|id| ids.get(id).copied()).collect();
                open.model.restack(&order);
            }
            manager::Event::StackingOrderChanged2 => {
                manager.get_stacking_order(queue, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<Desktops, ()> for Open {
    fn event(
        _: &mut Self,
        desktops: &Desktops,
        event: desktops::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let desktops::Event::DesktopCreated { desktop_id, .. } = event {
            desktops.get_virtual_desktop(desktop_id.clone(), queue, desktop_id);
        }
    }
}

impl Dispatch<Desktop, String> for Open {
    fn event(
        open: &mut Self,
        _: &Desktop,
        event: desktop::Event,
        id: &String,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            desktop::Event::Activated => open.model.show_desktop(id.clone(), true),
            desktop::Event::Deactivated | desktop::Event::Removed => {
                open.model.show_desktop(id.clone(), false);
            }
            _ => {}
        }
    }
}

impl Dispatch<Stacking, ()> for Open {
    fn event(
        open: &mut Self,
        _: &Stacking,
        event: stacking::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            stacking::Event::Window { uuid } => {
                let id = open.plasma.ids.get(&uuid).copied();
                open.plasma.order.extend(id);
            }
            stacking::Event::Done => {
                let mut order = std::mem::take(&mut open.plasma.order);
                order.reverse();
                open.model.restack(&order);
            }
            _ => {}
        }
    }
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
            handle::Event::InitialState => {
                open.plasma.started.insert(*id);
                open.model.done(*id);
            }
            handle::Event::Unmapped => {
                open.plasma.started.remove(id);
                open.plasma.ids.retain(|_, known| known != id);
                open.model.closed(*id);
                window.destroy();
            }
            event => {
                let Some(next) = open.model.next(*id) else {
                    return;
                };
                match event {
                    handle::Event::TitleChanged { title } => next.title = title,
                    handle::Event::AppIdChanged { app_id } => next.app_id = app_id,
                    handle::Event::PidChanged { pid } => {
                        next.pid = (pid != 0).then_some(pid);
                        next.exe = next.pid.and_then(exe);
                    }
                    handle::Event::StateChanged { flags } => {
                        let has = |flag: manager::State| flags & flag as u32 != 0;
                        next.activated = has(manager::State::Active);
                        next.minimized = has(manager::State::Minimized);
                        next.maximized = has(manager::State::Maximized);
                        next.fullscreen = has(manager::State::Fullscreen);
                        next.hidden = has(manager::State::Skipswitcher);
                        next.wants_attention = has(manager::State::DemandsAttention);
                    }
                    handle::Event::VirtualDesktopEntered { id } => {
                        next.desktops.insert(id);
                    }
                    handle::Event::VirtualDesktopLeft { is } => {
                        next.desktops.remove(&is);
                    }
                    _ => return,
                }
                // Only the first details have an end of their own; a later change stands alone.
                if open.plasma.started.contains(id) {
                    open.model.done(*id);
                }
            }
        }
    }
}

/// The program of a process. A program replaced since it started, as by an update, still has its path.
fn exe(pid: u32) -> Option<std::path::PathBuf> {
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let replaced = exe.to_str().and_then(|exe| exe.strip_suffix(" (deleted)"));
    Some(replaced.map(Into::into).unwrap_or(exe))
}
