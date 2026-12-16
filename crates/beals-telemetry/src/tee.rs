//! One exporter's output: each whole line goes to every sink.

use std::io::{self, Write};
#[cfg(feature = "delivery")]
use std::sync::{Arc, mpsc};

use crate::daily::Daily;
#[cfg(feature = "delivery")]
use crate::delivery::{Signal, Spool, warn};

/// Puts each line in the spool as one body for the drain.
#[cfg(feature = "delivery")]
pub(crate) struct SpoolSink {
    spool: Arc<Spool>,
    signal: Signal,
    wake: mpsc::Sender<()>,
    /// Whether this stretch of failures was already warned about.
    reported: bool,
}

#[cfg(feature = "delivery")]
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
    fn put(&mut self, line: &[u8]) -> io::Result<()> {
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

/// Buffers what an exporter writes up to each `\n`, then hands the whole line to every sink, so a
/// sink never sees half a line. A sink that fails doesn't stop the others; the write fails only
/// when every sink did.
pub(crate) struct Tee {
    file: Option<Daily>,
    #[cfg(feature = "delivery")]
    spool: Option<SpoolSink>,
    /// The start of a line whose end hasn't been written yet.
    line: Vec<u8>,
}

impl Tee {
    pub(crate) fn new(
        file: Option<Daily>,
        #[cfg(feature = "delivery")] spool: Option<SpoolSink>,
    ) -> Tee {
        Tee {
            file,
            #[cfg(feature = "delivery")]
            spool,
            line: Vec::new(),
        }
    }

    fn emit(&mut self, line: &[u8]) -> io::Result<()> {
        let (mut sinks, mut failures, mut first) = (0, 0, None);
        let mut tally = |result: io::Result<()>| {
            sinks += 1;
            if let Err(e) = result {
                failures += 1;
                first.get_or_insert(e);
            }
        };
        if let Some(file) = &mut self.file {
            tally(file.write_all(line));
        }
        #[cfg(feature = "delivery")]
        if let Some(spool) = &mut self.spool {
            tally(spool.put(line));
        }
        match first {
            Some(e) if failures == sinks => Err(e),
            _ => Ok(()),
        }
    }
}

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut result = Ok(());
        for piece in buf.split_inclusive(|&b| b == b'\n') {
            self.line.extend_from_slice(piece);
            if piece.ends_with(b"\n") {
                let line = std::mem::take(&mut self.line);
                // A line that couldn't be written is dropped; the first error is reported.
                let written = self.emit(&line);
                result = result.and(written);
            }
        }
        result.map(|()| buf.len())
    }

    /// Whole lines are already with the sinks.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare(file: Option<Daily>) -> Tee {
        #[cfg(feature = "delivery")]
        return Tee::new(file, None);
        #[cfg(not(feature = "delivery"))]
        Tee::new(file)
    }

    fn tee(dir: &std::path::Path) -> Tee {
        bare(Some(Daily::new(dir, "x".into()).unwrap()))
    }

    fn read(dir: &std::path::Path) -> String {
        let path = std::fs::read_dir(dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_line_is_passed_on_only_when_whole() {
        let dir = tempfile::tempdir().unwrap();
        let mut tee = tee(dir.path());
        tee.write_all(b"{\"a\":").unwrap();
        assert_eq!(read(dir.path()), "");
        tee.write_all(b"1}\n{\"b\":2}\n{\"c\"").unwrap();
        assert_eq!(read(dir.path()), "{\"a\":1}\n{\"b\":2}\n");
        tee.write_all(b":3}\n").unwrap();
        assert_eq!(read(dir.path()), "{\"a\":1}\n{\"b\":2}\n{\"c\":3}\n");
    }

    #[test]
    fn without_sinks_a_write_succeeds_and_goes_nowhere() {
        let mut tee = bare(None);
        assert_eq!(tee.write(b"x\n").unwrap(), 2);
    }

    #[cfg(feature = "delivery")]
    mod spooled {
        use super::*;
        use crate::delivery::WARNED;

        fn spool(dir: &std::path::Path, max_bytes: u64) -> Arc<Spool> {
            Arc::new(Spool::open(dir.join("spool"), max_bytes).unwrap())
        }

        fn sink(spool: &Arc<Spool>) -> SpoolSink {
            SpoolSink::new(spool.clone(), Signal::Traces, mpsc::channel().0)
        }

        fn bodies(spool: &Spool) -> Vec<Vec<u8>> {
            spool
                .pending()
                .unwrap()
                .iter()
                .map(|e| Spool::read(e).unwrap())
                .collect()
        }

        #[test]
        fn each_line_goes_to_the_file_and_the_spool_as_one_body() {
            let dir = tempfile::tempdir().unwrap();
            let data = tempfile::tempdir().unwrap();
            let spool = spool(data.path(), 1 << 20);
            let (wake, woken) = mpsc::channel();
            let file = Daily::new(dir.path(), "x".into()).unwrap();
            let sink = SpoolSink::new(spool.clone(), Signal::Logs, wake);
            let mut tee = Tee::new(Some(file), Some(sink));
            tee.write_all(b"{\"a\":1}\n{\"b\"").unwrap();
            tee.write_all(b":2}\n").unwrap();
            assert_eq!(
                bodies(&spool),
                [b"{\"a\":1}".to_vec(), b"{\"b\":2}".to_vec()]
            );
            assert_eq!(spool.pending().unwrap()[0].signal, Signal::Logs);
            assert_eq!(woken.try_iter().count(), 2);
            assert_eq!(read(dir.path()), "{\"a\":1}\n{\"b\":2}\n");
        }

        #[test]
        fn spool_failure_keeps_the_file() {
            let dir = tempfile::tempdir().unwrap();
            let data = tempfile::tempdir().unwrap();
            let spool = spool(data.path(), 1);
            let file = Daily::new(dir.path(), "x".into()).unwrap();
            let mut tee = Tee::new(Some(file), Some(sink(&spool)));
            tee.write_all(b"{\"a\":1}\n").unwrap();
            assert_eq!(read(dir.path()), "{\"a\":1}\n");
            assert_eq!(bodies(&spool), [] as [std::vec::Vec<u8>; 0]);
            assert_eq!(spool.refused(), 1);
        }

        #[test]
        fn the_write_fails_when_every_sink_did() {
            let data = tempfile::tempdir().unwrap();
            let spool = spool(data.path(), 1);
            let mut tee = Tee::new(None, Some(sink(&spool)));
            assert!(tee.write_all(b"{\"a\":1}\n").is_err());
        }

        #[test]
        fn reported_resets_after_success() {
            // Room for one byte: a longer body is refused, a short one fits.
            let data = tempfile::tempdir().unwrap();
            let spool = spool(data.path(), 10);
            let mut tee = Tee::new(None, Some(sink(&spool)));
            WARNED.with(|w| w.borrow_mut().clear());
            let long = b"aaaaaaaaaaaa\n";
            assert!(tee.write_all(long).is_err());
            assert!(tee.write_all(long).is_err());
            let warned = || WARNED.with(|w| w.borrow().len());
            assert_eq!(warned(), 1, "one warning per stretch");
            tee.write_all(b"a\n").unwrap();
            assert!(tee.write_all(long).is_err());
            assert!(tee.write_all(long).is_err());
            assert_eq!(warned(), 2);
        }
    }
}
