//! One call, with its types erased: how it starts and how it gets its answer.

use super::CallError;
use crate::rpc::Client;
use jsonrpsee::core::ClientError;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::oneshot;

/// Where the answer of a call goes. The first one counts.
pub(super) struct Slot<T>(Mutex<Option<oneshot::Sender<Result<T, CallError>>>>);

impl<T> Slot<T> {
    pub(super) fn new() -> (Arc<Slot<T>>, oneshot::Receiver<Result<T, CallError>>) {
        let (sender, answer) = oneshot::channel();
        (Arc::new(Slot(Mutex::new(Some(sender)))), answer)
    }

    fn give(&self, answer: Result<T, CallError>) {
        let sender = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(sender) = sender {
            // Fails if nobody waits for it any more.
            let _ = sender.send(answer);
        }
    }
}

/// A [`Slot`] that can only be told of a failure.
pub(super) trait Fail: Send + Sync {
    fn fail(&self, error: CallError);
}

impl<T: Send> Fail for Slot<T> {
    fn fail(&self, error: CallError) {
        self.give(Err(error));
    }
}

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum How {
    /// The daemon answered, with an error or not.
    Answered,
    /// jsonrpsee gave up waiting.
    Unanswered,
    /// The connection ended first.
    Cut,
}

pub(super) struct Ended {
    pub(super) how: How,
    /// The answer waits for the event with this revision.
    pub(super) revision: Option<u64>,
    pub(super) slot: Arc<dyn Fail>,
    pub(super) give: Box<dyn FnOnce() + Send>,
}

pub(super) type Running = Pin<Box<dyn Future<Output = Ended>>>;

/// A call that hasn't started.
pub(super) struct Call {
    pub(super) change: bool,
    pub(super) slot: Arc<dyn Fail>,
    pub(super) start: Box<dyn FnOnce(Arc<Client>) -> Running + Send>,
}

impl Call {
    pub(super) fn new<T, F, Fut>(change: bool, slot: Arc<Slot<T>>, call: F) -> Call
    where
        T: Send + 'static,
        F: FnOnce(Arc<Client>) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(T, Option<u64>), ClientError>> + 'static,
    {
        Call {
            change,
            slot: slot.clone(),
            start: Box::new(move |client| {
                Box::pin(async move {
                    let result = call(client.clone()).await;
                    let mut revision = None;
                    let (how, answer) = match result {
                        Ok((value, at)) => {
                            revision = at;
                            (How::Answered, Ok(value))
                        }
                        Err(e @ ClientError::Call(_)) => (How::Answered, Err(CallError::Failed(e))),
                        Err(ClientError::RestartNeeded(_)) => (How::Cut, Err(CallError::Lost)),
                        Err(_) if !client.is_connected() => (How::Cut, Err(CallError::Lost)),
                        Err(ClientError::RequestTimeout) => {
                            (How::Unanswered, Err(CallError::NoAnswer))
                        }
                        Err(e) => (How::Answered, Err(CallError::Failed(e))),
                    };
                    Ended {
                        how,
                        revision,
                        slot: slot.clone(),
                        give: Box::new(move || slot.give(answer)),
                    }
                })
            }),
        }
    }
}
