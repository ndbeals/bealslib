//! Line framing: one JSON-RPC message per `\n`-terminated line; the server accepts at most
//! [`MAX_MESSAGE_BYTES`], the client reads any length.

use tokio_util::bytes::BytesMut;
use tokio_util::codec::{Decoder, LinesCodec, LinesCodecError};

/// Longest accepted line (excluding the `\n`); a longer one is skipped and answered with an error.
pub const MAX_MESSAGE_BYTES: usize = 1 << 20;

/// The server's codec: lines of at most [`MAX_MESSAGE_BYTES`], so a client can't make it buffer
/// without end.
#[must_use]
pub fn line_codec() -> LinesCodec {
    LinesCodec::new_with_max_length(MAX_MESSAGE_BYTES)
}

/// [`line_codec`], with `None` for a line that is too long. As an item, because `FramedRead` takes an error for
/// the end of the stream; the codec itself skips the rest of the line and goes on.
pub(super) struct RequestLines(LinesCodec);

impl RequestLines {
    pub(super) fn new() -> Self {
        RequestLines(line_codec())
    }
}

fn too_long_as_item(
    line: Result<Option<String>, LinesCodecError>,
) -> Result<Option<Option<String>>, LinesCodecError> {
    match line {
        Err(LinesCodecError::MaxLineLengthExceeded) => Ok(Some(None)),
        line => line.map(|line| line.map(Some)),
    }
}

impl Decoder for RequestLines {
    type Item = Option<String>;
    type Error = LinesCodecError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        too_long_as_item(self.0.decode(src))
    }

    fn decode_eof(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        too_long_as_item(self.0.decode_eof(src))
    }
}

/// The client's codec: no limit, because the server is trusted and a response can be one line
/// that grows with its data (a limit here would drop the connection).
#[must_use]
pub fn client_line_codec() -> LinesCodec {
    LinesCodec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_merged_and_partial_lines() {
        let mut codec = line_codec();
        let mut buf = BytesMut::from(&b"{\"a\":1}\n{\"b\":2}\n{\"c\""[..]);
        assert_eq!(
            codec.decode(&mut buf).unwrap().as_deref(),
            Some(r#"{"a":1}"#)
        );
        assert_eq!(
            codec.decode(&mut buf).unwrap().as_deref(),
            Some(r#"{"b":2}"#)
        );
        assert_eq!(codec.decode(&mut buf).unwrap(), None);
        buf.extend_from_slice(b":3}\n");
        assert_eq!(
            codec.decode(&mut buf).unwrap().as_deref(),
            Some(r#"{"c":3}"#)
        );
        assert_eq!(codec.decode(&mut buf).unwrap(), None);
    }

    #[test]
    fn client_codec_accepts_lines_over_the_server_limit() {
        let mut buf = BytesMut::from(&vec![b'x'; MAX_MESSAGE_BYTES + 1][..]);
        buf.extend_from_slice(b"\n");
        let line = client_line_codec().decode(&mut buf).unwrap().unwrap();
        assert_eq!(line.len(), MAX_MESSAGE_BYTES + 1);
    }

    #[test]
    fn rejects_lines_over_the_limit() {
        let mut codec = line_codec();
        let mut buf = BytesMut::from(&vec![b'x'; MAX_MESSAGE_BYTES + 1][..]);
        assert!(codec.decode(&mut buf).is_err());
    }

    /// A line of exactly the limit (excluding the `\n`) is accepted.
    #[test]
    fn accepts_a_line_at_the_limit() {
        let mut buf = BytesMut::from(&vec![b'x'; MAX_MESSAGE_BYTES][..]);
        buf.extend_from_slice(b"\n");
        let line = line_codec().decode(&mut buf).unwrap().unwrap();
        assert_eq!(line.len(), MAX_MESSAGE_BYTES);
    }
}
