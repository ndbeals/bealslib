//! One exporter's output: each whole line goes to every sink.

use std::io::{self, Write};

use crate::daily::Daily;

/// Buffers what an exporter writes up to each `\n`, then hands the whole line to every sink, so a
/// sink never sees half a line. A sink that fails doesn't stop the others; the write fails only
/// when every sink did.
pub(crate) struct Tee {
    file: Option<Daily>,
    /// The start of a line whose end hasn't been written yet.
    line: Vec<u8>,
}

impl Tee {
    pub(crate) fn new(file: Option<Daily>) -> Tee {
        Tee {
            file,
            line: Vec::new(),
        }
    }

    fn emit(&mut self, line: &[u8]) -> io::Result<()> {
        let mut failed = None;
        let mut sinks = 0;
        let mut ok = 0;
        if let Some(file) = &mut self.file {
            sinks += 1;
            match file.write_all(line) {
                Ok(()) => ok += 1,
                Err(e) => failed = Some(e),
            }
        }
        match failed {
            Some(e) if ok < sinks => Err(e),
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

    fn tee(dir: &std::path::Path) -> Tee {
        Tee::new(Some(Daily::new(dir, "x".into()).unwrap()))
    }

    fn read(dir: &std::path::Path) -> String {
        let path = std::fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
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
        let mut tee = Tee::new(None);
        assert_eq!(tee.write(b"x\n").unwrap(), 2);
    }
}
