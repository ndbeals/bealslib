//! What waits for a watch's callback. The connection's thread puts it in and never waits for the app.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

pub(super) struct Mailbox<T>(Mutex<Inbox<T>>, Condvar);

struct Inbox<T> {
    waiting: VecDeque<T>,
    ended: bool,
}

impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        let inbox = Inbox {
            waiting: VecDeque::new(),
            ended: false,
        };
        Mailbox(Mutex::new(inbox), Condvar::new())
    }
}

impl<T> Mailbox<T> {
    fn lock(&self) -> MutexGuard<'_, Inbox<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next item, once there is one; `None` after the end.
    pub(super) fn next(&self) -> Option<T> {
        let mut inbox = self
            .1
            .wait_while(self.lock(), |inbox| {
                inbox.waiting.is_empty() && !inbox.ended
            })
            .unwrap_or_else(PoisonError::into_inner);
        inbox.waiting.pop_front()
    }

    /// Nothing more comes; what waits is still delivered.
    pub(super) fn end(&self) {
        self.lock().ended = true;
        self.1.notify_all();
    }

    /// Nothing more is delivered.
    pub(super) fn close(&self) {
        let dropped = {
            let mut inbox = self.lock();
            inbox.ended = true;
            std::mem::take(&mut inbox.waiting)
        };
        self.1.notify_all();
        drop(dropped);
    }
}

impl<T: PartialEq> Mailbox<T> {
    /// Adds `item`, once and last if the same one waits already, so a slow callback can't make this grow
    /// without end. False after the end.
    pub(super) fn send(&self, item: T) -> bool {
        let mut inbox = self.lock();
        if inbox.ended {
            return false;
        }
        inbox.waiting.retain(|waiting| *waiting != item);
        inbox.waiting.push_back(item);
        self.1.notify_all();
        true
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use super::*;

    #[test]
    fn an_item_that_comes_again_while_it_waits_is_delivered_once_and_last() {
        let mailbox = Mailbox::default();
        for item in [1, 2, 1] {
            assert!(mailbox.send(item));
        }
        assert_eq!((mailbox.next(), mailbox.next()), (Some(2), Some(1)));
    }

    #[test]
    fn what_waits_is_still_delivered_after_the_end() {
        let mailbox = Mailbox::default();
        mailbox.send(1);
        mailbox.end();
        assert!(!mailbox.send(2));
        assert_eq!((mailbox.next(), mailbox.next()), (Some(1), None));
    }

    #[test]
    fn closing_drops_what_waits_and_wakes_the_reader() {
        let mailbox = Arc::new(Mailbox::default());
        mailbox.send(1);
        mailbox.close();
        assert_eq!(mailbox.next(), None);

        let mailbox = Arc::new(Mailbox::<u8>::default());
        let reader = thread::spawn({
            let mailbox = Arc::clone(&mailbox);
            move || mailbox.next()
        });
        mailbox.close();
        assert_eq!(reader.join().unwrap(), None);
    }
}
