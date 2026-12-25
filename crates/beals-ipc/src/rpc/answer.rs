//! What a call says about the daemon.

use super::Client;
use jsonrpsee::core::ClientError;
use tokio::time::{Instant, timeout_at};

/// What a call gave, or didn't give in time. Everything that asks whether the daemon is gone, hangs or refuses
/// reads it from this, so that an odd error means the same everywhere.
#[derive(Debug)]
pub(crate) enum Answer<T> {
    Given(T),
    /// The daemon's own error, or an answer that can't be read: it does answer.
    Refused(ClientError),
    /// The connection is over. How that shows is chance: an end of the stream, a reset or a broken pipe.
    Gone,
    /// None came in time.
    Hung,
}

impl<T> Answer<T> {
    pub(crate) fn of(client: &Client, result: Result<T, ClientError>) -> Self {
        match result {
            Ok(value) => Answer::Given(value),
            Err(error @ ClientError::Call(_)) => Answer::Refused(error),
            Err(ClientError::RestartNeeded(_)) => Answer::Gone,
            Err(_) if !client.is_connected() => Answer::Gone,
            Err(ClientError::RequestTimeout) => Answer::Hung,
            Err(error) => Answer::Refused(error),
        }
    }

    /// What `call` gives until `deadline`.
    pub(crate) async fn by(
        client: &Client,
        deadline: Instant,
        call: impl Future<Output = Result<T, ClientError>>,
    ) -> Self {
        match timeout_at(deadline, call).await {
            Ok(result) => Answer::of(client, result),
            Err(_) => Answer::Hung,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CONNECT_TIMEOUT;
    use crate::rpc::{LineError, connect};
    use crate::testing::serve_for_test;
    use jsonrpsee::RpcModule;
    use jsonrpsee::types::ErrorObjectOwned;
    use std::io::{Error, ErrorKind};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio_util::codec::LinesCodecError;

    #[tokio::test]
    async fn each_error_has_one_meaning() {
        let (endpoint, _shutdown) = serve_for_test(RpcModule::new(()));
        let client = connect(&endpoint.endpoint, CONNECT_TIMEOUT, None)
            .await
            .unwrap();
        let of = |error| match Answer::<()>::of(&client, Err(error)) {
            Answer::Given(()) => "given",
            Answer::Refused(_) => "refused",
            Answer::Gone => "gone",
            Answer::Hung => "hung",
        };
        let reset = || Error::from(ErrorKind::ConnectionReset);
        for ended in [
            LineError::Closed,
            LineError::Codec(LinesCodecError::Io(reset())),
            LineError::Io(ErrorKind::BrokenPipe.into()),
        ] {
            let ended = ClientError::Transport(ended.into());
            assert_eq!(of(ClientError::RestartNeeded(Arc::new(ended))), "gone");
        }
        let own = ErrorObjectOwned::owned(-32000, "no", None::<()>);
        assert_eq!(of(ClientError::Call(own)), "refused");
        let unreadable = serde_json::from_str::<u32>("[]").unwrap_err();
        assert_eq!(of(ClientError::ParseError(unreadable)), "refused");
        assert_eq!(of(ClientError::RequestTimeout), "hung");

        let never = std::future::pending::<Result<(), _>>();
        let late = Answer::by(&client, Instant::now() + Duration::from_millis(20), never).await;
        assert!(matches!(late, Answer::Hung), "{late:?}");
    }
}
