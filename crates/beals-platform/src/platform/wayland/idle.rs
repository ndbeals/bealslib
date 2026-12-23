//! `ext-idle-notify`: Sway, KWin and most others. It doesn't tell when the last input was, only when there has
//! been none for a given time. So one short notification runs all the time, and the time since is counted here.

use std::time::{Duration, Instant};

use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self as notification, ExtIdleNotificationV1 as Notification,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1 as Notifier;

use super::Open;

pub(super) const NAME: &str = "ext-idle-notify";

/// How long without input counts as idle. Shorter would wake this process in every pause while typing.
const STEP: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Idle {
    /// The last input, while there has been none for `STEP`.
    last_input: Option<Instant>,
}

impl Idle {
    pub(super) fn time(&self) -> Duration {
        self.last_input
            .map_or(Duration::ZERO, |last| last.elapsed())
    }
}

/// Asks to be told, or says why it can't.
pub(super) fn bind(globals: &GlobalList, queue: &QueueHandle<Open>) -> Result<(), String> {
    let lacks = |name| move |_| format!("the compositor lacks {name}");
    let notifier: Notifier = globals
        .bind(queue, 1..=2, ())
        .map_err(lacks(Notifier::interface().name))?;
    // shortcut: only the first seat, until someone has two.
    let seat: WlSeat = globals
        .bind(queue, 1..=1, ())
        .map_err(lacks(WlSeat::interface().name))?;
    let step = STEP.as_millis() as u32;
    if notifier.version() >= 2 {
        // Input alone, as on Windows. The other one also counts a video that keeps the screen on.
        notifier.get_input_idle_notification(step, &seat, queue, ());
    } else {
        notifier.get_idle_notification(step, &seat, queue, ());
    }
    Ok(())
}

delegate_noop!(Open: Notifier);
delegate_noop!(Open: ignore WlSeat);

impl Dispatch<Notification, ()> for Open {
    fn event(
        open: &mut Self,
        _: &Notification,
        event: notification::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            notification::Event::Idled => open.idle.last_input = Instant::now().checked_sub(STEP),
            notification::Event::Resumed => open.idle.last_input = None,
            _ => {}
        }
    }
}
