//! The task that owns the store of a daemon.
//!
//! It does one thing at a time, on the blocking pool, so neither input nor IPC ever waits for a file:
//!
//! - **Calls** from a [`Task`], in the order they were made.
//! - **Hand edits:** the watcher of `beals-files` notices them, and the files are looked at once they've been quiet for
//!   300 ms (2 s at most). The store's own saves make events as well, which find nothing new.
//! - **A look every 30 s**, in case the watcher missed something. Without a watcher, that alone finds hand edits.
//! - **[`Core::tick`]**, when the app says so.
//!
//! After each, the app gets a [`Core::View`] to publish.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use beals_files::{Fs, Hints, Places, Quiet, RESCAN_EVERY, Watching};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tracing::error;

use crate::store::{Store, View};

/// The soonest the task wakes for [`Core::tick`] after the last time, so a deadline that doesn't move can't keep it
/// spinning.
const MIN_WAKE: Duration = Duration::from_millis(50);

/// What a [`Task`] owns and runs: a [`Store`], or a struct of the app's with one in it.
pub trait Core: Send + 'static {
    /// What the app publishes.
    type View: Send + 'static;

    /// Looks at the files, as [`Store::rescan`] does.
    fn rescan(&mut self);

    fn view(&self) -> Self::View;

    /// When [`Core::tick`] next has something to do, such as a save that waits.
    fn due(&self) -> Option<std::time::Instant> {
        None
    }

    fn tick(&mut self) {}

    /// Runs last, unless a call panicked: for what isn't saved yet.
    fn shutdown(&mut self) {}
}

impl<F: Fs> Core for Store<F> {
    type View = View;

    fn rescan(&mut self) {
        Store::rescan(self);
    }

    fn view(&self) -> View {
        Store::view(self)
    }
}

/// The task has ended: it was shut down, or a call panicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the config store has stopped")]
pub struct Stopped;

/// How the task ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// By [`Task::shutdown`], or because every [`Task`] was dropped.
    Asked,
    /// A call panicked, and the core is gone. Edits are saved before they're answered, so those aren't lost.
    Panicked,
}

type Job<C> = Box<dyn FnOnce(&mut C) + Send>;

enum Command<C> {
    Run(Job<C>),
    Shutdown(oneshot::Sender<()>),
}

/// Calls a [`Core`] that a task owns. A clone calls the same one.
pub struct Task<C>(mpsc::UnboundedSender<Command<C>>);

impl<C> Clone for Task<C> {
    fn clone(&self) -> Self {
        Task(self.0.clone())
    }
}

impl<C> fmt::Debug for Task<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Task").finish_non_exhaustive()
    }
}

impl<C: Core> Task<C> {
    /// One that has ended already: every call fails. For a daemon that goes on when [`open`] failed.
    #[must_use]
    pub fn stopped() -> Task<C> {
        Task(mpsc::unbounded_channel().0)
    }

    /// Runs `work` on the core, and gives back what it returns. The answer comes before what changed is published:
    /// see [`Task::published`].
    ///
    /// # Errors
    ///
    /// [`Stopped`], also if `work` panics. That ends the task.
    pub async fn call<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut C) -> R + Send + 'static,
    ) -> Result<R, Stopped> {
        let (reply, answer) = oneshot::channel();
        self.send(move |core| {
            // If this panics, `reply` is dropped on the way out.
            let _ = reply.send(work(core));
        })?;
        answer.await.map_err(|_| Stopped)
    }

    /// Runs `work` on the core, without waiting for it.
    ///
    /// # Errors
    ///
    /// [`Stopped`]: it won't run.
    pub fn send(&self, work: impl FnOnce(&mut C) + Send + 'static) -> Result<(), Stopped> {
        let command = Command::Run(Box::new(work));
        self.0.send(command).map_err(|_| Stopped)
    }

    /// Returns once every call made before it has run and what it changed is published. At once if the task has ended.
    pub async fn published(&self) {
        let _ = self.call(|_| ()).await;
    }

    /// Runs what was called before, then [`Core::shutdown`], publishes the last view and ends the task. Calls made after
    /// this fail. Returns at once if it had ended already.
    pub async fn shutdown(&self) {
        let (done, finished) = oneshot::channel();
        if self.0.send(Command::Shutdown(done)).is_ok() {
            let _ = finished.await;
        }
    }
}

/// A core whose files are loaded. [`Opened::run`] starts following them.
pub struct Opened<C> {
    core: C,
    watching: Option<Watching>,
    hints: Arc<Hints>,
}

/// Runs `open`, which loads the files, on the blocking pool. Gives its first view, for the channels that the app
/// publishes on, and what to run after that.
///
/// `places` is what to watch ([`Rules::places`](crate::Rules::places)). Listening starts before the files are read, so
/// no change is missed.
///
/// # Errors
///
/// [`Stopped`] if `open` panics.
pub async fn open<C: Core>(
    places: Places,
    open: impl FnOnce() -> C + Send + 'static,
) -> Result<(C::View, Opened<C>), Stopped> {
    let watching = Watching::new(places);
    let hints = watching.hints();
    let watching = refresh(watching, true, false, Instant::now()).await;
    let opened = tokio::task::spawn_blocking(move || {
        let core = open();
        (core.view(), core)
    });
    let (view, core) = opened.await.map_err(|e| {
        // Without the message, which could hold what is in a file.
        error!(
            panicked = e.is_panic(),
            "the config files couldn't be opened"
        );
        Stopped
    })?;
    let opened = Opened {
        core,
        watching,
        hints,
    };
    Ok((view, opened))
}

impl<C: Core> Opened<C> {
    /// Starts the task. `publish` gets a view after every call and look, also if nothing changed. It runs in the
    /// async task, so it must not block.
    ///
    /// `publish`, and with it the senders of the app's channels, is kept as long as there's a [`Task`], also after a
    /// panic: receivers then keep their last value. The handle ends at once, and says how. A daemon should watch it.
    pub fn run(self, publish: impl FnMut(C::View) + Send + 'static) -> (Task<C>, JoinHandle<End>) {
        let (commands, received) = mpsc::unbounded_channel();
        let task = tokio::spawn(run(self, received, publish));
        (Task(commands), task)
    }
}

async fn run<C: Core>(
    opened: Opened<C>,
    mut commands: mpsc::UnboundedReceiver<Command<C>>,
    mut publish: impl FnMut(C::View) + Send + 'static,
) -> End {
    let Opened {
        core,
        mut watching,
        hints,
    } = opened;
    // Always there between calls. Only a call that panicked leaves it empty, and ends the task.
    let mut slot = Some(core);
    // A look soon after the start: folders made while opening need watching, and a file could have been edited after
    // it was read and before it was watched.
    let mut quiet = Quiet::default();
    quiet.note(Instant::now());
    let mut next_look = Instant::now() + RESCAN_EVERY;
    let mut earliest = Instant::now();
    let asked = loop {
        let due = slot.as_ref().and_then(Core::due);
        let due = due.map(|due| Instant::from_std(due).max(earliest));
        // A reset the watcher asked for too soon after the last waits for its turn.
        let reset_at = watching.as_ref().and_then(Watching::reset_due_at);
        let wake = [quiet.due_at(), due, reset_at].into_iter().flatten();
        let wake = wake.fold(next_look, Instant::min);
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Run(job)) => {
                    if !step(&mut slot, job, &mut publish).await {
                        break None;
                    }
                }
                Some(Command::Shutdown(done)) => break Some(Some(done)),
                None => break Some(None),
            },
            () = hints.arrived() => quiet.note(Instant::now()),
            () = tokio::time::sleep_until(wake) => {
                let now = Instant::now();
                let is_settled = quiet.take_if_due(now);
                let is_periodic = now >= next_look;
                let looks = is_settled || is_periodic || reset_at.is_some_and(|at| now >= at);
                if looks {
                    next_look = now + RESCAN_EVERY;
                    if let Some(old) = watching.take() {
                        watching = refresh(old, is_periodic, hints.take_reset(), now).await;
                    }
                }
                let job: Job<C> = Box::new(move |core| {
                    if looks {
                        core.rescan();
                    }
                    core.tick();
                });
                if !step(&mut slot, job, &mut publish).await {
                    break None;
                }
                earliest = Instant::now() + MIN_WAKE;
            }
        }
    };
    let (Some(done), Some(mut core)) = (asked, slot) else {
        // Off this task: dropping a watcher can wait for its thread.
        drop(tokio::task::spawn_blocking(move || drop(watching)));
        // Each command fails as it's dropped.
        tokio::spawn(async move {
            let _publish = publish;
            while commands.recv().await.is_some() {}
        });
        return End::Panicked;
    };
    // Whatever was queued behind this fails now, rather than waiting for the last save.
    drop(commands);
    let last = tokio::task::spawn_blocking(move || {
        // The watcher goes first, so the last save's own events find nobody.
        drop(watching);
        core.shutdown();
        core.view()
    });
    let end = match last.await {
        Ok(view) => {
            publish(view);
            End::Asked
        }
        Err(e) => {
            error!(
                panicked = e.is_panic(),
                "the last save of the config failed; what wasn't saved is lost"
            );
            End::Panicked
        }
    };
    if let Some(done) = done {
        let _ = done.send(());
    }
    end
}

/// Runs `job` on the core on the blocking pool, puts the core back and publishes its view. Says whether that worked: if
/// the job panicked, `slot` stays empty.
async fn step<C: Core>(
    slot: &mut Option<C>,
    job: Job<C>,
    publish: &mut (impl FnMut(C::View) + Send),
) -> bool {
    let Some(mut core) = slot.take() else {
        return false;
    };
    let done = tokio::task::spawn_blocking(move || {
        job(&mut core);
        (core.view(), core)
    });
    match done.await {
        Ok((view, core)) => {
            *slot = Some(core);
            publish(view);
            true
        }
        Err(e) => {
            // Without the message, which could hold what is in a file.
            error!(
                panicked = e.is_panic(),
                "a call to the config store failed, so it has stopped"
            );
            false
        }
    }
}

/// Puts the watches right, on the blocking pool. `None` if that panicked: the regular look finds hand edits then.
async fn refresh(
    mut watching: Watching,
    is_periodic: bool,
    resets: bool,
    now: Instant,
) -> Option<Watching> {
    let done = tokio::task::spawn_blocking(move || {
        watching.refresh(is_periodic, resets, now);
        watching
    });
    let done = done.await.inspect_err(|e| {
        error!(
            panicked = e.is_panic(),
            "the file watcher failed; hand edits to the config are found by the regular look only"
        );
    });
    done.ok()
}
