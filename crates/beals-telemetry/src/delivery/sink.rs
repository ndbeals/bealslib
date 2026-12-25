//! The spool as an exporter's output.

use std::io;
use std::sync::{Arc, mpsc};

use super::{Signal, Spool, warn};

/// Puts each line in the spool as one body for the drain.
pub(crate) struct SpoolSink {
    spool: Arc<Spool>,
    signal: Signal,
    wake: mpsc::Sender<()>,
    /// Whether this stretch of failures was already warned about.
    reported: bool,
}

impl SpoolSink {
    pub(crate) fn new(spool: Arc<Spool>, signal: Signal, wake: mpsc::Sender<()>) -> SpoolSink {
        SpoolSink {
            spool,
            signal,
            wake,
            reported: false,
        }
    }

    /// Stores `line` without its `\n` and wakes the drain. Warns on the first failure of a
    /// stretch, not on each (a full disk would otherwise fill the log).
    pub(crate) fn put(&mut self, line: &[u8]) -> io::Result<()> {
        let body = line.strip_suffix(b"\n").unwrap_or(line);
        if body.is_empty() {
            return Ok(());
        }
        match self.spool.put(self.signal, body) {
            Ok(()) => {
                self.reported = false;
                // Nobody listens when this process doesn't drain.
                let _ = self.wake.send(());
                Ok(())
            }
            Err(e) => {
                if !self.reported {
                    self.reported = true;
                    warn(&format!("cannot spool a {} body: {e}", self.signal.name()));
                }
                Err(io::Error::other(e))
            }
        }
    }
}
