//! Which windows a task switcher would show, and what is read about them (alt-tab
//! `list/model.rs`, `list/thread.rs` `facts`, `windows.rs`).
#![allow(unsafe_code)]

use std::cell::OnceCell;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::time::SystemTime;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::{
    APTTYPE, APTTYPEQUALIFIER, APTTYPEQUALIFIER_IMPLICIT_MTA, APTTYPEQUALIFIER_NA_ON_IMPLICIT_MTA,
    CLSCTX_ALL, CoCreateInstance, CoGetApartmentType,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
    GetWindow, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};
use windows::core::BOOL;

use super::process::{Process, app_of};
use super::{size_u32, window_id};
use crate::{App, ProcessEntry, Unsupported, Window, WindowId};

const WS_EX_TOOLWINDOW: u32 = 0x80;
const WS_EX_APPWINDOW: u32 = 0x40000;
const CLOAKED_SHELL: u32 = 2;

/// What the listing rule looks at for one window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub class: String,
    pub style: u32,
    pub ex_style: u32,
    pub visible: bool,
    /// `DWMWA_CLOAKED`'s value: 0, or `DWM_CLOAKED_APP` (1) / SHELL (2) / INHERITED (4) bits.
    pub cloaked: u32,
    pub owner_class: Option<String>,
    pub minimized: bool,
    /// None when the desktop is unknown.
    pub desktop_current: Option<bool>,
    pub own_process: bool,
}

/// The listing rule: visible, (`WS_EX_APPWINDOW`, or not owned and not `WS_EX_TOOLWINDOW`), not this
/// process, and not cloaked, except cloaked only by the shell (2) for another desktop.
#[must_use]
pub fn listed(facts: &Facts) -> bool {
    let shown = facts.cloaked == 0
        || (facts.cloaked == CLOAKED_SHELL && facts.desktop_current == Some(false));
    let eligible = facts.ex_style & WS_EX_APPWINDOW != 0
        || (facts.owner_class.is_none() && facts.ex_style & WS_EX_TOOLWINDOW == 0);
    facts.visible && eligible && shown && !facts.own_process
}

/// What the listing rule looks at for `window`. A closed window reads as invisible, with no owner.
/// The desktop is read only if the calling thread initialised COM itself: sharing the multithreaded
/// apartment of another thread isn't enough.
#[must_use]
pub fn facts(window: WindowId) -> Facts {
    facts_on(window, own_com().and_then(Desktops::new).as_ref())
}

/// The desktop is only read for visible windows, since the rule never lists the others and it
/// costs a call to another process.
fn facts_on(window: WindowId, desktops: Option<&Desktops>) -> Facts {
    let mut facts = facts_but_desktop(window);
    if facts.visible {
        facts.desktop_current = desktops.and_then(|d| d.on_current(raw(window)));
    }
    facts
}

/// `listed(&facts(window))` for the focus watch, which can't wait for Explorer on every change: it
/// asks for the desktop only when the rule needs it.
#[cfg_attr(
    not(any(test, feature = "focus")),
    expect(dead_code, reason = "the focus watch's filter uses it")
)]
pub(crate) fn listed_now(window: WindowId) -> bool {
    listed_asking(facts_but_desktop(window), || {
        Desktops::new(own_com()?)?.on_current(raw(window))
    })
}

/// `listed` for facts without the desktop, which `desktop` reads if the rule needs it: only for a
/// window the shell cloaked.
fn listed_asking(mut facts: Facts, desktop: impl FnOnce() -> Option<bool>) -> bool {
    if facts.visible && facts.cloaked == CLOAKED_SHELL {
        facts.desktop_current = desktop();
    }
    listed(&facts)
}

/// `facts` with the desktop unknown.
fn facts_but_desktop(window: WindowId) -> Facts {
    let hwnd = raw(window);
    // SAFETY: a plain query, checked by Windows: a closed window gives 0.
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) }.cast_unsigned();
    // SAFETY: as above.
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) }.cast_unsigned();
    // SAFETY: a plain query; a closed window is not minimized.
    let minimized = unsafe { IsIconic(hwnd) }.as_bool();
    // SAFETY: a plain query; a closed window has no owner.
    let owner = unsafe { GetWindow(hwnd, GW_OWNER) }
        .ok()
        .filter(|owner| !owner.is_invalid());
    Facts {
        class: class(hwnd),
        style,
        ex_style,
        visible: visible(hwnd),
        cloaked: cloaked(hwnd),
        owner_class: owner.map(class),
        minimized,
        desktop_current: None,
        own_process: pid_of(window) == Some(std::process::id()),
    }
}

/// `app_windows` on Windows: the listing rule over every top-level window, in z-order.
pub(crate) fn app_windows() -> Result<Vec<Window>, Unsupported> {
    let desktops = own_com().and_then(Desktops::new);
    let windows = top_level().map_err(|e| Unsupported {
        tried: vec![("EnumWindows", e.to_string())],
    })?;
    // Read after the windows were listed, so it has the process of each one that is still open.
    let processes = OnceCell::new();
    let read = |window: WindowId| {
        // Most top-level windows are invisible, and the rule never lists those.
        if !visible(raw(window)) {
            return None;
        }
        let facts = facts_on(window, desktops.as_ref());
        if !listed(&facts) {
            return None;
        }
        let (app, started) = read_app(window, &processes)?;
        Some(Window {
            id: window,
            app,
            title: title(window),
            minimized: facts.minimized,
            on_current_desktop: facts.desktop_current,
            started,
        })
    };
    Ok(windows.into_iter().filter_map(read).collect())
}

/// The window at the end of `window`'s chain of owners (itself if it has none); the null window
/// once `window` has closed.
#[cfg_attr(
    not(feature = "focus"),
    expect(dead_code, reason = "the focus watch's filter uses it")
)]
pub(crate) fn root_owner(window: WindowId) -> WindowId {
    // SAFETY: a plain query.
    window_id(unsafe { GetAncestor(raw(window), GA_ROOTOWNER) }.0 as isize)
}

/// The app that owns `window`, or `None` once the window has closed. Its AUMID is read only if the
/// calling thread initialised COM itself.
#[cfg_attr(
    not(any(test, feature = "focus")),
    expect(dead_code, reason = "the focus watch uses it")
)]
pub(crate) fn app_of_window(window: WindowId) -> Option<App> {
    read_app(window, &OnceCell::new()).map(|(app, _)| app)
}

/// `app_of_window`, and the process's start time. Both are read before the pid is checked again:
/// a window that outlives them means its process did too, so the pid wasn't reused in between.
/// `processes` is as for `app_of`.
fn read_app(
    window: WindowId,
    processes: &OnceCell<Vec<ProcessEntry>>,
) -> Option<(App, Option<SystemTime>)> {
    let pid = pid_of(window)?;
    let process = Process::query(pid).ok();
    let mut app = app_of(pid, process.as_ref(), processes);
    let started = process.and_then(|p| p.started().ok());
    if pid_of(window) != Some(pid) {
        return None;
    }
    app.id = own_com().and_then(|com| app_id(window, com));
    Some((app, started))
}

fn raw(window: WindowId) -> HWND {
    HWND(super::hwnd(window) as *mut c_void)
}

/// `None` once the window has closed.
fn pid_of(window: WindowId) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: `pid` is a live local; a closed window leaves it 0.
    unsafe { GetWindowThreadProcessId(raw(window), Some(&raw mut pid)) };
    (pid != 0).then_some(pid)
}

/// Shows that the calling thread initialised COM itself, which the desktop and AUMID reads need. The
/// marker keeps it on that thread.
pub(super) struct OwnCom(PhantomData<*const ()>);

/// `None` too for a thread that only borrows COM: one that didn't initialise it can still use it
/// while another keeps a multithreaded apartment alive (an implicit MTA), but that other thread
/// could end COM under an interface pointer held here.
pub(super) fn own_com() -> Option<OwnCom> {
    let (mut kind, mut qualifier) = (APTTYPE::default(), APTTYPEQUALIFIER::default());
    // SAFETY: both pointers are live locals the call writes to.
    let has_com = unsafe { CoGetApartmentType(&raw mut kind, &raw mut qualifier) }.is_ok();
    // The second is the same thread inside a call to an object of the neutral apartment.
    let borrowed = [
        APTTYPEQUALIFIER_IMPLICIT_MTA,
        APTTYPEQUALIFIER_NA_ON_IMPLICIT_MTA,
    ];
    (has_com && !borrowed.contains(&qualifier)).then_some(OwnCom(PhantomData))
}

/// Every top-level window, in z-order.
fn top_level() -> windows::core::Result<Vec<WindowId>> {
    let mut windows: Vec<WindowId> = Vec::new();
    // SAFETY: `add_window` gets the live list it needs, uses it only during this call, and runs on
    // this thread, which doesn't touch the list meanwhile.
    unsafe { EnumWindows(Some(add_window), LPARAM(&raw mut windows as isize)) }?;
    Ok(windows)
}

/// # Safety
/// `windows` points to a live `Vec<WindowId>` that nothing else uses during the call.
unsafe extern "system" fn add_window(window: HWND, windows: LPARAM) -> BOOL {
    // SAFETY: the caller promises it: `top_level` passes its list, and waits for EnumWindows.
    let windows = unsafe { &mut *(windows.0 as *mut Vec<WindowId>) };
    windows.push(window_id(window.0 as isize));
    true.into()
}

/// False for a closed window.
fn visible(window: HWND) -> bool {
    // SAFETY: a plain query, checked by Windows.
    unsafe { IsWindowVisible(window) }.as_bool()
}

/// For logs, because titles are private. Empty for a closed window.
fn class(window: HWND) -> String {
    let mut buffer = [0; 256];
    // SAFETY: the buffer is live; a closed window gives 0.
    let len = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(len).unwrap_or(0)])
}

/// `DWMWA_CLOAKED`'s value: 0 if the window isn't cloaked, or if it can't be read.
fn cloaked(window: HWND) -> u32 {
    let mut cloaked = 0u32;
    // SAFETY: the buffer has the right size for this attribute.
    let result = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_u32::<u32>(),
        )
    };
    if result.is_ok() { cloaked } else { 0 }
}

/// Private: never log it. Empty for a closed window.
fn title(window: WindowId) -> String {
    let mut buffer = [0; 1024];
    // SAFETY: the buffer is live. For other apps' windows this reads a saved copy of the title, so
    // it doesn't wait for a hung app.
    let len = unsafe { GetWindowTextW(raw(window), &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(len).unwrap_or(0)])
}

/// The window's AUMID, if it has one.
fn app_id(window: WindowId, _: OwnCom) -> Option<String> {
    // SAFETY: `OwnCom`: no other thread can end COM while `store` lives; a closed window just fails.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(raw(window)) }.ok()?;
    // SAFETY: `store` is a live interface, and the key is a static the call only reads.
    let value = unsafe { store.GetValue(&PKEY_AppUserModel_ID) }.ok()?;
    // Dropping `value` frees the string (`windows` 0.101.0 calls PropVariantClear). Its release
    // notes say that `Drop` was removed, so check it again on each `windows` bump.
    Some(value.to_string()).filter(|id| !id.is_empty())
}

/// Made for each use: one kept for longer would go stale when Explorer restarts.
struct Desktops(IVirtualDesktopManager);

impl Desktops {
    /// `None` if virtual desktops aren't available.
    fn new(_: OwnCom) -> Option<Self> {
        // SAFETY: `OwnCom`: no other thread can end COM while this lives, and this thread doesn't:
        // each `Desktops` is dropped before the function that made it returns.
        unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) }
            .ok()
            .map(Desktops)
    }

    fn on_current(&self, window: HWND) -> Option<bool> {
        // SAFETY: a plain query; a closed window fails.
        let result = unsafe { self.0.IsWindowOnCurrentVirtualDesktop(window) };
        result.ok().map(BOOL::as_bool)
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    use super::super::hook::Com;
    use super::*;

    fn plain() -> Facts {
        Facts {
            visible: true,
            ..Facts::default()
        }
    }

    /// A hidden window this test makes, so it never shows or takes focus.
    fn hidden_window() -> HWND {
        // SAFETY: a built-in class and plain arguments; each test destroys it.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap()
    }

    #[test]
    fn listed_follows_the_basic_rules() {
        assert!(listed(&plain()));
        assert!(!listed(&Facts {
            visible: false,
            ..plain()
        }));
        assert!(!listed(&Facts {
            ex_style: 0x80,
            ..plain()
        }));
        assert!(!listed(&Facts {
            owner_class: Some("X".into()),
            ..plain()
        }));
        assert!(listed(&Facts {
            owner_class: Some("X".into()),
            ex_style: 0x40000,
            ..plain()
        }));
    }

    #[test]
    fn cloaked_windows_count_only_on_another_desktop() {
        assert!(listed(&Facts {
            cloaked: 2,
            desktop_current: Some(false),
            ..plain()
        }));
        assert!(!listed(&Facts {
            cloaked: 2,
            desktop_current: Some(true),
            ..plain()
        }));
        assert!(!listed(&Facts {
            cloaked: 1,
            desktop_current: Some(false),
            ..plain()
        }));
    }

    #[test]
    fn the_desktop_is_asked_for_only_when_it_decides() {
        for visible in [true, false] {
            for cloaked in 0..=7 {
                for desktop in [None, Some(true), Some(false)] {
                    let facts = Facts {
                        visible,
                        cloaked,
                        ..plain()
                    };
                    let full = Facts {
                        desktop_current: desktop.filter(|_| visible),
                        ..facts.clone()
                    };
                    let mut asked = false;
                    let got = listed_asking(facts, || {
                        asked = true;
                        desktop
                    });
                    assert_eq!(got, listed(&full), "{full:?}");
                    assert_eq!(asked, visible && cloaked == 2, "{full:?}");
                }
            }
        }
    }

    #[test]
    fn our_own_windows_are_never_listed() {
        assert!(!listed(&Facts {
            own_process: true,
            ..plain()
        }));
    }

    /// Another thread's COM ends when that thread says so, whatever this one still holds.
    #[test]
    fn only_com_of_this_thread_counts() {
        let _mta = Com::init(COINIT_MULTITHREADED).unwrap();
        assert!(own_com().is_some());
        let borrowed = std::thread::spawn(|| {
            let borrowed = own_com().is_some();
            let _sta = Com::init(COINIT_APARTMENTTHREADED).unwrap();
            assert!(own_com().is_some());
            borrowed
        });
        assert!(!borrowed.join().unwrap());
    }

    #[test]
    fn our_hidden_window_is_not_listed() {
        let window = hidden_window();
        let id = window_id(window.0 as isize);
        let facts = facts(id);
        let listed_now = listed_now(id);
        let processes = OnceCell::new();
        let read = read_app(id, &processes);
        let found = top_level().unwrap().contains(&id);
        // SAFETY: this thread made the window.
        unsafe { DestroyWindow(window) }.unwrap();
        assert!(found);
        assert_eq!(facts.class, "Static");
        assert!(facts.own_process && !facts.visible && facts.owner_class.is_none());
        assert_eq!(facts.desktop_current, None);
        assert!(!listed(&facts) && !listed_now);
        let (app, started) = read.unwrap();
        assert_eq!(app.exe, std::env::current_exe().ok());
        assert!(started.is_some() && processes.get().is_none());
    }

    #[test]
    fn a_closed_window_reads_as_unlisted() {
        let window = hidden_window();
        let id = window_id(window.0 as isize);
        assert_eq!(
            app_of_window(id).and_then(|a| a.pid),
            Some(std::process::id())
        );
        // SAFETY: this thread made the window.
        unsafe { DestroyWindow(window) }.unwrap();
        let facts = facts(id);
        assert!(!facts.visible);
        assert!(!listed(&facts));
        assert_eq!(app_of_window(id), None);
    }
}
